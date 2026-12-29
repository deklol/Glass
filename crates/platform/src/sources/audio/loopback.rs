//! Either the default render mix or one process tree. WASAPI owns every
//! packet, and only a level and timestamp leave the worker that acquired it.
mod process;
use super::{bands::Bands, endpoint};
use std::{mem::size_of, ptr, slice};
use windows::{
    Win32::{
        Foundation::HANDLE,
        Media::Audio::{
            AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_SILENT,
            AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, AUDCLNT_E_BUFFER_ERROR, AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, IAudioCaptureClient,
            IAudioClient, WAVE_FORMAT_PCM, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoTaskMemFree},
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
        },
    },
    core::{GUID, Owned, Result},
};

const FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
const CHANNEL_LIMIT: usize = 8;
// WASAPI's QPC timestamps and stream duration are both in 100 ns units.
const BUFFER_40_MS: i64 = 400_000;
const FLAGS: u32 = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
pub(super) const FRESH_MS: u32 = 100;
const UNITS_PER_MS: u64 = 10_000;
const STALE_100_MS: u64 = FRESH_MS as u64 * UNITS_PER_MS;

#[derive(Clone, Copy)]
struct Format {
    rate: u32,
    channels: usize,
    bytes: usize,
    float: bool,
}

impl Format {
    fn parse(wave: WAVEFORMATEX, subtype: Option<GUID>) -> Option<Self> {
        let tag = wave.wFormatTag;
        let float = match tag {
            3 => true,
            tag if u32::from(tag) == WAVE_FORMAT_PCM => false,
            0xfffe if wave.cbSize >= 22 => match subtype? {
                id if id == FLOAT => true,
                id if id == PCM => false,
                _ => return None,
            },
            _ => return None,
        };
        let channels = usize::from(wave.nChannels);
        let rate = wave.nSamplesPerSec;
        let bytes = usize::from(wave.wBitsPerSample / 8);
        if !(1..=CHANNEL_LIMIT).contains(&channels)
            || !(16_000..=192_000).contains(&rate)
            || !matches!((float, wave.wBitsPerSample), (_, 32) | (false, 16 | 24))
            || usize::from(wave.nBlockAlign) != channels * bytes
        {
            return None;
        }
        Some(Self {
            rate,
            channels,
            bytes,
            float,
        })
    }

    fn sample(self, data: &[u8]) -> f32 {
        match *data {
            [a, b] => f32::from(i16::from_le_bytes([a, b])) / 32768.,
            [a, b, c] => i32::from_le_bytes([0, a, b, c]) as f32 / 2147483648.,
            // Bands::frame normalizes and checks finiteness once per channel.
            [a, b, c, d] if self.float => f32::from_le_bytes([a, b, c, d]),
            [a, b, c, d] => i32::from_le_bytes([a, b, c, d]) as f32 / 2147483648.,
            _ => 0.,
        }
    }

    fn analyze(self, analyzer: &mut Bands, frames: usize, packet: Option<&[u8]>) -> Option<f32> {
        if packet.is_none() && analyzer.advance_silence(frames) {
            return None;
        }
        let mut latest = None;
        let mut frame = [0.; CHANNEL_LIMIT];
        let samples = &mut frame[..self.channels];
        let mut input = packet
            .unwrap_or_default()
            .chunks_exact(self.channels * self.bytes);
        for _ in 0..frames {
            if let Some(bytes) = input.next() {
                for (sample, raw) in samples.iter_mut().zip(bytes.chunks_exact(self.bytes)) {
                    *sample = self.sample(raw);
                }
            }
            if let Some(level) = analyzer.frame(samples) {
                latest = Some(level);
            }
        }
        latest
    }
}

enum Source {
    Endpoint(String),
    Process(Owned<HANDLE>),
}

pub(in crate::sources) struct Loopback {
    reader: IAudioCaptureClient,
    client: IAudioClient,
    source: Source,
    format: Format,
    analyzer: Bands,
    clock_scale: f64,
    last_packet: u64,
}

impl Loopback {
    fn default_output() -> Option<(IAudioClient, Format, Source)> {
        let (device, output) = endpoint()?;
        // SAFETY: The worker owns the MTA and uses this render endpoint and
        // its services on that thread. Free the COM format after Initialize,
        // including on an unsupported format or a failed initialization.
        unsafe {
            let client: IAudioClient = output.Activate(CLSCTX_INPROC_SERVER, None).ok()?;
            let raw = client.GetMixFormat().ok()?;
            let wave = *raw.as_ref()?;
            let extra = size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>();
            let subtype = (wave.wFormatTag == 0xfffe && usize::from(wave.cbSize) >= extra)
                .then(|| (*raw.cast::<WAVEFORMATEXTENSIBLE>()).SubFormat);
            let format = Format::parse(wave, subtype).filter(|_| {
                client
                    .Initialize(AUDCLNT_SHAREMODE_SHARED, FLAGS, BUFFER_40_MS, 0, raw, None)
                    .is_ok()
            });
            CoTaskMemFree(Some(raw.cast()));
            Some((client, format?, Source::Endpoint(device)))
        }
    }

    /// A failed targeted activation never opens the mixed endpoint.
    pub(in crate::sources) fn open(ready: HANDLE, process: Option<u32>) -> Option<Self> {
        let (client, format, source) = match process {
            Some(pid) => process::open(pid)?,
            None => Self::default_output()?,
        };
        // SAFETY: All interfaces stay on the worker's MTA. Its auto-reset
        // event remains live until after this stream has stopped and dropped.
        unsafe {
            let mut frequency = 0;
            QueryPerformanceFrequency(&mut frequency).ok()?;
            client.SetEventHandle(ready).ok()?;
            let reader = client.GetService::<IAudioCaptureClient>().ok()?;
            let analyzer = Bands::new(format.rate, format.channels);
            client.Start().ok()?;
            Some(Self {
                reader,
                client,
                source,
                format,
                analyzer,
                clock_scale: 10_000_000. / frequency as f64,
                last_packet: 0,
            })
        }
    }

    pub(in crate::sources) fn current(&self) -> bool {
        match &self.source {
            Source::Endpoint(device) => endpoint().is_some_and(|(id, _)| *device == id),
            Source::Process(handle) => process::running(handle),
        }
    }

    pub(in crate::sources) fn drain(&mut self) -> Result<Option<(f32, u32)>> {
        let mut latest = None;
        let mut ticks = 0;
        // SAFETY: The counter writes one i64. WASAPI timestamps use 100 ns units.
        unsafe { QueryPerformanceCounter(&mut ticks)? };
        let now = (ticks as f64 * self.clock_scale) as u64;
        // Bound work even if the device continues producing packets.
        for _ in 0..16 {
            let (mut data, mut frames, mut flags, mut at) = (ptr::null_mut(), 0, 0, 0);
            // SAFETY: The worker is the sole reader. Each nonempty packet is
            // borrowed only through this iteration and released on every path.
            unsafe {
                self.reader
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut at))?;
                if frames == 0 {
                    break;
                }
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                if frames > self.format.rate || (!silent && data.is_null()) {
                    self.reader.ReleaseBuffer(frames)?;
                    return Err(AUDCLNT_E_BUFFER_ERROR.into());
                }
                if at == 0 || flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 {
                    at = now;
                }
                if flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0
                    || at.saturating_sub(self.last_packet) > STALE_100_MS
                {
                    self.analyzer = Bands::new(self.format.rate, self.format.channels);
                    latest = None;
                }
                self.last_packet = at;
                let age = now.saturating_sub(at);
                if age < STALE_100_MS {
                    let length = frames as usize * self.format.channels * self.format.bytes;
                    let packet = (!silent).then(|| slice::from_raw_parts(data, length));
                    if let Some(level) =
                        self.format
                            .analyze(&mut self.analyzer, frames as usize, packet)
                    {
                        // Keep the latest envelope, not the loudest old packet.
                        // Charge the age of its first frame against UI freshness.
                        latest = Some((level, (age / UNITS_PER_MS) as u32));
                    }
                }
                self.reader.ReleaseBuffer(frames)?;
            }
        }
        Ok(latest)
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        // SAFETY: Stop before releasing the reader, client and worker event.
        // Device removal can invalidate Stop; dropping both interfaces still closes it.
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn irregular_packets_follow_tempo_changes_and_unexpected_hits_without_waiting_for_the_grid() {
        let mix = Format {
            rate: 48000,
            channels: 1,
            bytes: 4,
            float: true,
        };
        let mut bands = Bands::new(mix.rate, mix.channels);
        let hits = [503, 1003, 1503, 2003, 2378, 2753, 3128, 3321, 3889, 4420];
        let mut delays = [usize::MAX; 10];
        let mut packet = [0_u8; 48 * 17 * 4];
        let mut start = 0;
        let mut last = 0;
        for ms in [7, 13, 5, 17, 8, 10].into_iter().cycle() {
            let end = start + ms;
            let data = &mut packet[..ms * 48 * 4];
            for (i, frame) in data.chunks_exact_mut(4).enumerate() {
                let t = start * 48 + i;
                let kick = hits.iter().any(|&h| (h..h + 65).contains(&(t / 48)));
                let phase = t as f32 * std::f32::consts::TAU / 48000.;
                let x = (if kick { 0.36 } else { 0.035 }) * (63. * phase).sin()
                    + 0.025 * (830. * phase).sin()
                    + 0.018 * (5600. * phase).sin();
                frame.copy_from_slice(&x.to_le_bytes());
            }
            if let Some(level) = mix.analyze(&mut bands, ms * 48, Some(data)) {
                assert!(end - last < 68, "fade began during sustained playback");
                last = end;
                for (&hit, delay) in hits.iter().zip(&mut delays) {
                    if end >= hit && level > 0.55 {
                        *delay = (*delay).min(end - hit);
                    }
                    if (hit - 60..=hit).contains(&end) {
                        assert!(
                            (0.15..0.4).contains(&level),
                            "Unexpected pre-hit level {level} at {end} ms before {hit} ms"
                        );
                    }
                }
            }
            start = end;
            if end >= 4800 {
                break;
            }
        }
        eprintln!("Synthetic input to first strong level (ms): {delays:?}");
        assert!(delays.into_iter().all(|ms| ms <= 30));
    }

    #[test]
    fn continuous_audio_keeps_a_live_level_between_beats_and_tracks_loudness() {
        let mix = Format {
            rate: 44100,
            channels: 2,
            bytes: 2,
            float: false,
        };
        let mut bands = Bands::new(mix.rate, mix.channels);
        let mut last = 0;
        let mut peaks = [0_f32; 12];
        let mut steady = [0_f32; 12];
        for tick in 0..600 {
            let beat = tick / 50;
            let boost = if beat % 2 == 0 { 0.055 } else { 0.28 };
            let gain = 0.05 + if tick % 50 < 7 { boost } else { 0. };
            let mut packet = [0_u8; 441 * 4];
            for (frame, stereo) in packet.chunks_exact_mut(4).enumerate() {
                let phase = std::f32::consts::TAU * frame as f32 / 441.;
                let x = gain * phase.sin() + 0.018 * (phase * 7.).sin();
                let sample = (x * i16::MAX as f32) as i16;
                stereo[..2].copy_from_slice(&sample.to_le_bytes());
                stereo[2..].copy_from_slice(&(-sample).to_le_bytes());
            }
            if let Some(level) = mix.analyze(&mut bands, 441, Some(&packet)) {
                if tick % 50 < 2 {
                    peaks[beat] = peaks[beat].max(level);
                }
                if tick % 50 >= 40 {
                    steady[beat] = steady[beat].max(level);
                }
                assert!(level.is_finite() && (0.01..=1.).contains(&level));
                last = tick;
            }
            assert!(tick - last < 4, "No level update for 40ms at {tick}");
        }
        for (i, (&peak, &floor)) in peaks.iter().zip(&steady).enumerate() {
            assert!(
                floor > 0.08 && peak > floor + 0.1,
                "{i}: {peak} over {floor}"
            );
            if i % 2 != 0 {
                assert!(
                    peak > peaks[i - 1] + 0.12,
                    "Expected stronger hit {peaks:?}"
                );
            }
        }
        mix.analyze(&mut bands, 4410, None);
        assert_eq!(mix.analyze(&mut bands, 4410, None), None);
    }

    #[test]
    fn silent_packets_match_zero_samples_across_tails_cooldowns_and_new_attacks() {
        for (rate, channels) in [(44100, 1), (48000, 2), (192000, 8)] {
            let format = Format {
                rate,
                channels,
                bytes: 4,
                float: true,
            };
            let window = rate as usize / 100;
            let mut fast = Bands::new(rate, channels);
            let mut reference = Bands::new(rate, channels);
            let burst = 0.25_f32.to_le_bytes().repeat(window * channels);
            let zeros = vec![0; window * channels * 4 * 32];
            let mut hits = 0;
            for (frames, sound) in [
                (13, false),
                (window / 2, true),
                (window, false),
                (window * 5, false),
                (window + 13, false),
                (window, true),
                (window * 6, false),
                (window * 26 + 1, false),
                (window, true),
            ] {
                let len = frames * channels * format.bytes;
                let packet = sound.then(|| &burst[..len]);
                let expected =
                    format.analyze(&mut reference, frames, packet.or(Some(&zeros[..len])));
                let actual = format.analyze(&mut fast, frames, packet);
                assert_eq!(actual, expected);
                assert_eq!(fast, reference);
                hits += usize::from(actual.is_some());
            }
            assert!(hits >= 2);
        }
    }

    #[test]
    fn only_decodable_mix_formats_are_accepted() {
        let mut wave = WAVEFORMATEX {
            wFormatTag: 0xfffe,
            nChannels: 2,
            nSamplesPerSec: 48000,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 22,
            ..Default::default()
        };
        let float = Format::parse(wave, Some(FLOAT)).unwrap();
        assert_eq!(float.sample(&0.75_f32.to_le_bytes()), 0.75);
        let mut analyzer = Bands::new(float.rate, float.channels);
        assert!(float.analyze(&mut analyzer, 480, None).is_none());
        assert!(
            float
                .analyze(&mut analyzer, 480, Some(&[0xff; 480 * 8]))
                .is_none()
        );
        assert!(Format::parse(wave, Some(GUID::zeroed())).is_none());
        wave.cbSize = 21;
        assert!(Format::parse(wave, Some(FLOAT)).is_none());
        wave.wFormatTag = 1;
        for bits in [16, 24, 32] {
            wave.wBitsPerSample = bits;
            wave.nBlockAlign = bits / 4;
            let pcm = Format::parse(wave, None).unwrap();
            assert_eq!(pcm.sample(&[0, 0, 0, 128][4 - pcm.bytes..]), -1.);
        }
        wave.nBlockAlign = 2;
        assert!(Format::parse(wave, None).is_none());
        wave.nBlockAlign = 36;
        wave.nChannels = 9;
        assert!(Format::parse(wave, None).is_none());
    }
}
