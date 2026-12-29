//! Per-channel filters retain only integrator state and short-window energy.
//! The UI gets a bounded stream of scalar levels, never audio samples.
use std::f32::consts::{PI, SQRT_2};

const CHANNELS: usize = 8;
const FLOOR: f32 = 0.0006;

/// Time is measured in 10 ms of audio, independent of Windows packet sizes.
/// Three regular attacks establish a cadence. It can help confirm a weak hit,
/// but never generates a pulse in the absence of an actual rise.
#[derive(Default)]
#[cfg_attr(test, derive(Debug, PartialEq))]
struct Cadence {
    elapsed: u8,
    period: u8,
    locked: bool,
    started: bool,
}

impl Cadence {
    fn tick(&mut self) {
        self.elapsed = self.elapsed.saturating_add(1);
        if self.elapsed > 120 || (self.locked && self.elapsed > self.period + 4) {
            *self = Self::default();
        }
    }

    fn expected(&self) -> bool {
        self.locked && self.elapsed.abs_diff(self.period) <= 4
    }

    fn hit(&mut self) {
        if self.started && (24..=120).contains(&self.elapsed) {
            self.locked = self.elapsed.abs_diff(self.period) <= 4;
            self.period = if self.locked {
                (self.period + self.elapsed).div_ceil(2)
            } else {
                self.elapsed
            };
        }
        self.started = true;
        self.elapsed = 0;
    }
}

/// Follow energy on every 10 ms window. The beat detector contributes a
/// small accent and can never gate sustained sound or an unexpected kick.
#[derive(Default)]
#[cfg_attr(test, derive(Debug, PartialEq))]
struct Response {
    level: f32,
    body: f32,
    sent: f32,
    ticks: u8,
}

impl Response {
    fn follow(&mut self, [bass, mid, high]: [f32; 3], accent: Option<f32>) -> Option<f32> {
        // Decide audibility before applying the bass preference. Keep a softer
        // closing threshold so consonants don't chatter across the noise gate.
        let rms = (bass * bass + mid * mid + high * high).sqrt();
        let gate = if self.sent > 0. { 0.0003 } else { 0.00045 };
        if rms <= gate {
            self.level *= 0.87;
            self.body *= 0.95;
            if self.level < 0.001 {
                *self = Self::default();
            }
            // The compositor handles the final fade even if WASAPI stops.
            self.sent = 0.;
            return None;
        }
        let energy = (bass * bass + 0.25 * mid * mid + 0.08 * high * high).sqrt();
        let power = energy / (energy + 0.14);
        // Lift quiet syllables without compressing loud kicks into a plateau.
        let quiet = 0.14 * rms / (rms + 0.0007) * (0.012 / (energy + 0.012));
        let level = 0.45 * power.sqrt() + 0.55 * power + quiet;
        let rise = (level - self.body).max(0.);
        self.body += 0.055 * (level - self.body);
        let target = (level + rise * (0.32 + accent.unwrap_or_default() * 0.18)).min(1.);
        // Fast attack, slower release. The slower path also damps the RMS
        // ripple from bass notes whose period exceeds our analysis window.
        let rate = if target > self.level {
            0.94
        } else if self.level - target > 0.1 {
            0.24
        } else {
            0.18
        };
        self.level += rate * (target - self.level);
        self.ticks += 1;
        let change = self.level - self.sent;
        if self.sent > 0.
            && change < 0.04
            && self.ticks < 4
            && (self.ticks < 2 || change.abs() < 0.02)
        {
            return None;
        }
        self.sent = self.level;
        self.ticks = 0;
        Some(self.level)
    }
}

/// Two-pole Butterworth crossover. Compute the coefficients once per endpoint.
#[cfg_attr(test, derive(Debug, PartialEq))]
struct Crossover {
    gain: f32,
    scale: f32,
}

impl Crossover {
    fn new(hz: f32, rate: u32) -> Self {
        let gain = (PI * hz / rate as f32).tan();
        Self {
            gain,
            scale: (1. + gain * (SQRT_2 + gain)).recip(),
        }
    }

    fn split(&self, input: f32, state: &mut [f32; 2]) -> (f32, f32) {
        let high = (input - (SQRT_2 + self.gain) * state[0] - state[1]) * self.scale;
        let band = state[0] + self.gain * high;
        let low = state[1] + self.gain * band;
        *state = [2. * band - state[0], 2. * low - state[1]];
        (low, high)
    }
}

#[cfg_attr(test, derive(Debug, PartialEq))]
pub(super) struct Bands {
    bass: Crossover,
    treble: Crossover,
    filters: [[[f32; 2]; 2]; CHANNELS],
    channels: usize,
    window: u32,
    frames: u32,
    energy: [f32; 3],
    envelope: [f32; 3],
    cooldown: [u8; 3],
    bass_presence: f32,
    cadence: Cadence,
    recent_bass: [f32; 6],
    response: Response,
}

impl Bands {
    pub(super) fn new(sample_rate: u32, channels: usize) -> Self {
        let rate = sample_rate.clamp(8000, 768000);
        Self {
            bass: Crossover::new(200., rate),
            treble: Crossover::new(3000., rate),
            filters: Default::default(),
            channels,
            window: (rate + 50) / 100,
            frames: 0,
            energy: [0.; 3],
            envelope: [0.; 3],
            cooldown: [0; 3],
            bass_presence: 0.,
            cadence: Cadence::default(),
            recent_bass: [0.; 6],
            response: Response::default(),
        }
    }

    /// A silent WASAPI packet can still finish an attack or a filter tail.
    /// Once both are empty, only window boundaries affect the detector.
    pub(super) fn advance_silence(&mut self, frames: usize) -> bool {
        if self.energy != [0.; 3] || self.filters != [[[0.; 2]; 2]; CHANNELS] {
            return false;
        }
        let window = self.window as usize;
        let total = self.frames as usize + frames;
        self.frames = (total % window) as u32;
        for _ in 0..total / window {
            let hit = self.follow([0.; 3]);
            debug_assert!(hit.is_none());
        }
        true
    }

    pub(super) fn frame(&mut self, frame: &[f32]) -> Option<f32> {
        let levels = self.measure(frame)?;
        self.follow(levels)
    }

    fn follow(&mut self, levels: [f32; 3]) -> Option<f32> {
        let accent = self.onset(levels);
        self.response.follow(levels, accent)
    }

    fn measure(&mut self, frame: &[f32]) -> Option<[f32; 3]> {
        if frame.len() != self.channels || !(1..=CHANNELS).contains(&self.channels) {
            return None;
        }
        for (&sample, [bass, treble]) in frame.iter().zip(&mut self.filters) {
            let sample = if sample.is_finite() {
                sample.clamp(-1., 1.)
            } else {
                0.
            };
            let (low, rest) = self.bass.split(sample, bass);
            let (mid, high) = self.treble.split(rest, treble);
            // Sum power after filtering so opposite stereo phases cannot cancel.
            self.energy[0] += low * low;
            self.energy[1] += mid * mid;
            self.energy[2] += high * high;
        }
        self.frames += 1;
        if self.frames < self.window {
            return None;
        }
        self.frames = 0;
        let count = self.window as f32 * self.channels as f32;
        let levels = std::mem::take(&mut self.energy).map(|e| (e / count).sqrt());
        if levels.iter().all(|&v| v < 1e-12) {
            // Avoid spending cycles on subnormal filter tails during silence.
            self.filters = Default::default();
        }
        Some(levels)
    }

    fn onset(&mut self, levels: [f32; 3]) -> Option<f32> {
        self.cadence.tick();
        // Compare with a short local maximum. A sustained low note can vary
        // within a single RMS window simply because of the carrier phase.
        // Leave 20 ms between the reference and this window so a rounded
        // attack cannot keep raising its own detection threshold.
        let previous = self.recent_bass[..4].iter().copied().fold(0., f32::max);
        self.recent_bass.rotate_left(1);
        self.recent_bass[5] = levels[0];
        // Keep following every band even while the light is fading.
        let loudest = levels.into_iter().fold(0., f32::max);
        let mut attacks = [0.; 3];
        for ((level, peak), attack) in levels.into_iter().zip(&mut self.envelope).zip(&mut attacks)
        {
            let rise = (level - 1.15 * *peak - FLOOR).max(0.);
            *attack = rise / (level + *peak + 2. * FLOOR + 0.08 * loudest);
            *peak = if level < FLOOR {
                0.
            } else {
                level.max(*peak * 0.92)
            };
        }
        let bass = levels[0] / (loudest + FLOOR);
        let release = if loudest < FLOOR { 0.68 } else { 0.93 };
        self.bass_presence = bass.max(self.bass_presence * release);
        self.cooldown = self.cooldown.map(|ticks| ticks.saturating_sub(1));

        // A fill never spends the kick's cooldown. A simultaneous hit becomes
        // one bass pulse, even if the snare or cymbal has sharper contrast.
        let distinct_bass =
            bass >= 0.2 || (bass >= 0.12 && attacks[0] > attacks[1].max(attacks[2]));
        let expected = self.cadence.expected();
        let rising = levels[0] > previous * (if expected { 1.12 } else { 1.21 }) + 2. * FLOOR;
        let kick =
            attacks[0] >= 0.13 || (previous >= FLOOR && rising && levels[0] >= 0.2 * loudest);
        if self.cooldown[0] == 0 && distinct_bass && kick && (!self.cadence.locked || expected) {
            self.cadence.hit();
            self.cooldown = [10, 12, 12];
            return Some(0.55 + 0.18 * attacks[0].sqrt());
        }

        if self.cadence.locked {
            return None;
        }

        // Fade support back in as bass recedes. Avoid repeated bright pulses
        // from fast hi-hats while leaving room for a distinct midrange hit.
        let room = (1. - 1.6 * self.bass_presence).max(0.);
        let band = if attacks[1] >= attacks[2] * 0.8 { 1 } else { 2 };
        if self.cooldown[band] != 0 || attacks[band] * room < 0.18 {
            return None;
        }
        self.cooldown[band] = 25;
        let other = 3 - band;
        self.cooldown[other] = self.cooldown[other].max(12);
        let gain = if band == 1 { 0.32 } else { 0.23 };
        Some(0.12 + gain * room * attacks[band].sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Retain independent onset tests alongside the continuous output tests.
    fn attack(bands: &mut Bands, frame: &[f32]) -> Option<f32> {
        let levels = bands.measure(frame)?;
        bands.onset(levels)
    }

    #[test]
    fn steady_kicks_survive_a_continuous_bass_line_and_quieter_passages() {
        // Continuous 50 Hz test carrier, a short gain step every beat, and a
        // bright off-beat transient. No playback device is used.
        for (rate, bpm) in [(44100, 90), (48000, 120), (44100, 128), (48000, 174)] {
            let mut bands = Bands::new(rate, 2);
            let period = rate * 60 / bpm;
            let mut hits = Vec::new();
            for frame in 0..period * 24 {
                let offset = frame % period;
                let boost = if frame / period < 5 { 0.15 } else { 0.025 };
                let gain = if offset < rate / 14 { 0.1 + boost } else { 0.1 };
                let t = frame as f32 * (2. * PI / rate as f32);
                let mut sample = gain * (50. * t).sin();
                if (period / 2..period / 2 + rate / 50).contains(&offset) {
                    sample += 0.3 * (6000. * t).sin();
                }
                if let Some(hit) = attack(&mut bands, &[sample, -sample]) {
                    hits.push((frame + 1, hit));
                }
            }
            assert_eq!(hits.len(), 24, "{bpm} bpm {hits:?}");
            for (i, (frame, strength)) in hits.into_iter().enumerate() {
                let lag = frame.checked_sub(i as u32 * period).unwrap();
                assert!(lag <= rate * 20 / 1000, "{bpm} bpm {i}: {lag} samples late");
                assert!(strength > 0.5, "{bpm} bpm {i}: {strength}");
            }
        }
    }

    #[test]
    fn rounded_attacks_remain_visible_and_a_constant_low_note_stays_dark() {
        let mut bands = Bands::new(48000, 1);
        let mut hits = 0;
        for i in 0..22500 * 12 {
            let age = (i % 22500) as f32 / 48.;
            let gain = 0.1 + 0.085 * (age / 30.).min(1.) * (-age / 95.).exp();
            let x = gain * (2. * PI * 55. * (i as f32 / 48000.)).sin();
            if attack(&mut bands, &[x]).is_some() {
                assert_eq!(hits, i / 22500);
                assert!(age <= 35.);
                hits += 1;
            }
        }
        assert_eq!(hits, 12);
        for hz in [24., 33., 40., 55.] {
            let mut bands = Bands::new(48000, 2);
            assert_eq!(tone(&mut bands, hz, 0.15, 1500).len(), 1);
        }
    }

    #[test]
    fn avoid_offbeat_triggers_and_never_pulse_without_audio() {
        let mut bands = Bands::new(48000, 1);
        let mut hits = Vec::new();
        for i in 0..750 {
            let kick = i < 500 && i % 50 == 0;
            let fill = (150..500).contains(&i) && i % 50 == 44;
            let bass = if kick {
                0.6
            } else if fill {
                0.12
            } else {
                0.
            };
            if bands.onset([bass, 0., 0.]).is_some() {
                hits.push(i);
            }
        }
        assert_eq!(hits, (0..500).step_by(50).collect::<Vec<_>>());
        assert!(bands.onset([0., 0.45, 0.]).is_some());
    }

    fn tone(bands: &mut Bands, hz: f32, gain: f32, ms: usize) -> Vec<f32> {
        (0..ms * 48)
            .filter_map(|i| {
                let sample = gain * (2. * PI * hz * i as f32 / 48000.).sin();
                attack(bands, &[sample, -sample])
            })
            .collect()
    }

    #[test]
    fn sustained_opposite_phase_tones_trigger_once_in_the_expected_band() {
        for (index, hz) in [67., 800., 9000.].into_iter().enumerate() {
            let mut bands = Bands::new(48000, 2);
            let hits = tone(&mut bands, hz, 0.01, 1000);
            assert_eq!(hits.len(), 1, "{hz} Hz");
            assert!((0.2..=0.75).contains(&hits[0]));
            assert!(bands.envelope[index] > 0.005);
        }
    }

    #[test]
    fn quiet_bursts_survive_a_loud_kick_and_silence_stays_dark() {
        let mut bands = Bands::new(48000, 2);
        for hz in [80., 900., 7500.] {
            let gain = if hz == 80. { 0.9 } else { 0.005 };
            assert_eq!(tone(&mut bands, hz, gain, 50).len(), 1);
            assert!(tone(&mut bands, hz, 0., 80).is_empty());
        }
        assert!(tone(&mut bands, 700., 0.0002, 500).is_empty());
    }

    #[test]
    fn invalid_frames_and_low_level_noise_do_not_trigger_or_poison_filters() {
        let mut bands = Bands::new(48000, 2);
        assert_eq!(bands.frame(&[1.]), None);
        assert_eq!(bands.frame(&[f32::NAN, f32::INFINITY]), None);
        let mut noise = 1_u32;
        for _ in 0..4799 {
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            let sample = noise as i32 as f32 * (0.0003 / i32::MAX as f32);
            assert_eq!(bands.frame(&[sample, sample]), None);
        }
        assert_eq!(tone(&mut bands, 700., 0.01, 20).len(), 1);
    }

    #[test]
    fn bass_dominates_and_a_treble_accent_cannot_block_the_next_kick() {
        let mut bands = Bands::new(48000, 2);
        let accent = bands.onset([0., 0., 0.45]).unwrap();
        let kick = bands.onset([0.45, 0., 0.]).expect("kick after treble");
        assert!(kick > accent * 1.7);
        for i in 0..60 {
            let snare = if i % 15 == 14 { 0.5 } else { 0. };
            assert_eq!(bands.onset([0.45, snare, snare]), None);
        }
        for _ in 0..35 {
            bands.onset([0., 0.01, 0.]);
        }
        let mid = bands
            .onset([0., 0.45, 0.])
            .expect("fill once bass subsides");
        assert!(mid > accent && mid < kick);
    }

    #[test]
    fn upper_band_flurries_stay_quiet_but_a_steady_kick_pattern_survives() {
        let mut bands = Bands::new(48000, 2);
        let mut kicks = 0;
        let mut fills = 0;
        for i in 0..200 {
            let kick = i % 40 == 0;
            let hat = i % 10 == 9;
            if let Some(strength) =
                bands.onset([if kick { 0.5 } else { 0. }, 0., if hat { 0.5 } else { 0. }])
            {
                if kick {
                    assert!(strength > 0.55);
                    kicks += 1;
                } else {
                    assert!(strength < 0.4);
                    fills += 1;
                }
            }
        }
        assert_eq!(kicks, 5);
        assert!((1..=5).contains(&fills));
    }

    #[test]
    fn cross_band_attacks_merge_and_rearm_after_one_hundred_ms() {
        let mut bands = Bands::new(44100, 1);
        assert!(bands.onset([0.2, 0.3, 0.4]).is_some());
        for _ in 0..8 {
            assert_eq!(bands.onset([0.; 3]), None);
        }
        assert_eq!(bands.onset([0., 0., 0.3]), None);
        assert!(bands.onset([0.04, 0., 0.3]).is_some());
    }
}
