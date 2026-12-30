//! Only the private, unattached test visual is eligible for readback.
//! No window, monitor, playback device or desktop session is a source.
use super::*;
use windows::{
    Graphics::Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem},
    Win32::{
        Graphics::Direct3D11::*,
        System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess,
        UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW},
    },
};

// Read the blue channel on a transparent background at the edge and 6 px inward.
fn sample(
    frame: &Direct3D11CaptureFrame,
    staging: &mut Option<ID3D11Texture2D>,
) -> Result<(u8, u8)> {
    let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
    // SAFETY: Keep the frame alive while copying its own BGRA texture. Map only
    // a CPU-readable staging copy and read two in-bounds bytes before Unmap.
    unsafe {
        let source: ID3D11Texture2D = access.GetInterface()?;
        let device = source.GetDevice()?;
        let context = device.GetImmediateContext()?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        source.GetDesc(&mut desc);
        assert_eq!((desc.Width, desc.Height), (216, 44));
        // The private pool has one fixed format and size throughout the trial.
        // Keep texture allocation off the timed path after the first readback.
        if staging.is_none() {
            desc.Usage = D3D11_USAGE_STAGING;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.BindFlags = 0;
            desc.MiscFlags = 0;
            device.CreateTexture2D(&desc, None, Some(staging))?;
        }
        let copy = staging.as_ref().expect("created staging texture");
        context.CopyResource(copy, &source);
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(copy, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
        let pixel = map.pData.cast::<u8>().add(108 * 4);
        let result = (*pixel, *pixel.add(6 * map.RowPitch as usize));
        context.Unmap(copy, 0);
        Ok(result)
    }
}

#[test]
#[ignore = "GPU compositor test of an isolated synthetic pill, no visible window"]
fn trial_glow_pixels_follow_interruptions() -> Result<()> {
    tests::with_renderer(|renderer| {
        for intensity in [0.5, 0.8, 1.0] {
            eprintln!("Testing brightness {intensity}");
            check_envelope(renderer, intensity)?;
        }
        Ok(())
    })
}

// A continuous generated passage. Two kicks over sustained backing, soft
// vowel harmonics and consonant noise, a wideband impact, then speech again.
fn passage(ms: usize, i: usize) -> f32 {
    let frame = ms * 48 + i;
    let phase = std::f32::consts::TAU * frame as f32 / 48000.;
    let tone = |hz: f32| (phase * hz).sin();
    let bits = (frame as u32).wrapping_mul(0x9e3779b9);
    let noise = (bits ^ bits.rotate_left(15)) as i32 as f32 / i32::MAX as f32;
    match ms {
        0..1000 => {
            let kick = if ms % 500 < 70 { 0.4 } else { 0.025 };
            kick * tone(65.) + 0.028 * tone(330.) + 0.014 * tone(660.) + 0.006 * noise
        }
        1600..1700 => {
            let decay = (1700 - ms) as f32 / 100.;
            decay * (0.65 * tone(80.) + 0.3 * noise)
        }
        _ if ms % 200 < 140 => 0.004 * (tone(185.) + 0.55 * tone(740.) + 0.35 * tone(2220.)),
        _ => 0.0018 * noise,
    }
}

fn check_envelope(renderer: &Renderer, intensity: f32) -> Result<()> {
    let c = &renderer.compositor;
    let painter = &renderer.painter;
    let area = Rect::new(0., 0., 216., 44.);
    let style = glass_ui::view::MediaGlow {
        color: 0xffffff,
        radius: 22.,
        intensity,
    };
    let mut layer = Layer::new(c, painter, area, 1., true, Effect::Fixed, true)?;
    layer.sync_glow(c, painter, Some(style), area, 1., false)?;
    let glow = layer.glow.as_ref().unwrap();
    let item = GraphicsCaptureItem::CreateFromVisual(&layer.face)?;
    let device = painter.capture_device()?;
    // Serialize the test pool's copies with immediate-context readback.
    let access: IDirect3DDxgiInterfaceAccess = device.cast()?;
    // SAFETY: This device belongs only to the isolated test renderer.
    unsafe {
        let d3d: ID3D11Device = access.GetInterface()?;
        let guard: ID3D11Multithread = d3d.GetImmediateContext()?.cast()?;
        let _ = guard.SetMultithreadProtected(true);
    }
    // The compositor's dispatcher also drives the visual under test. Deliver the
    // capture on its own worker so measuring it cannot starve that dispatcher.
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &device,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        2,
        item.Size()?,
    )?;
    let session = pool.CreateCaptureSession(&item)?;
    session.SetIsCursorCaptureEnabled(false)?;
    session.StartCapture()?;
    let mut feed = crate::sources::test_envelope();
    let start = Instant::now();
    let mut tick = 0;
    let mut frames = Vec::with_capacity(3300);
    let mut staging = None;
    let mut readbacks = Vec::with_capacity(1600);
    let mut pixels = (0, 0);
    let mut dropped_at = None;
    while start.elapsed() < Duration::from_millis(6500) {
        // SAFETY: Pump just the dispatcher of this dedicated test thread.
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
        }
        let ms = start.elapsed().as_millis() as usize;
        // A packet is only available once its last sample has arrived.
        while tick + 10 <= ms {
            let gain = match tick {
                400..480 | 800..880 | 1470..1550 | 2040..2120 | 2430..2510 => 0.5,
                970..1420 => 0.,
                _ => 0.035,
            };
            // Drop a real update. Stop delivery again until black, then
            // simulate a shorter interruption that ends partway into a fade.
            let signal = match tick {
                2700..2840 | 3540..3660 => (0.08, 200.),
                2840..3180 => (0.0016, 5700.),
                3180..3500 => (0.0012, 1300.),
                3500..3540 | 3660.. => (0., 0.),
                _ => (gain, 100.),
            };
            let level = feed(&|i| {
                if tick >= 4100 {
                    passage(tick - 4100, i)
                } else {
                    signal.0 * (std::f32::consts::TAU * i as f32 * signal.1 / 48000.).sin()
                }
            });
            if let Some(level) = level {
                if dropped_at.is_none() && tick >= 650 {
                    dropped_at = Some(tick + 10);
                } else if !(1660..2040).contains(&tick) && !(2300..2430).contains(&tick) {
                    glow.update(style.response(level))?;
                }
            }
            tick += 10;
        }
        // Drain at most the two pool slots. Keep every observation, including
        // late frames, and use wall time for the original response deadlines.
        for _ in 0..2 {
            match pool.TryGetNextFrame() {
                Ok(frame) => {
                    pixels = sample(&frame, &mut staging)?;
                    let received = start.elapsed().as_millis() as usize;
                    readbacks.push(received);
                    frames.push((received, pixels));
                    frame.Close()?;
                }
                Err(e) if e.code() == windows::Win32::Foundation::S_OK => break,
                Err(e) => return Err(e),
            }
        }
        frames.push((start.elapsed().as_millis() as usize, pixels));
        std::thread::sleep(Duration::from_millis(2));
    }
    session.Close()?;
    pool.Close()?;
    device.Close()?;
    let range = |start, end| {
        frames
            .iter()
            .filter(move |(t, _)| (start..end).contains(t))
            .map(|(_, p)| *p)
    };
    eprintln!("Dropped update at {} ms", dropped_at.unwrap());
    if std::env::var_os("GLASS_TEST_GLOW_TRACE").is_some() {
        let mut previous = None;
        for (ms, (edge, inner)) in &frames {
            if previous.replace((edge, inner)) != Some((edge, inner)) {
                eprintln!("glow {ms} {edge} {inner}");
            }
        }
    }
    let baseline = range(250, 390).max().unwrap();
    assert!(baseline.0 > 8);
    eprintln!("Steady edge and inner light {baseline:?}");
    for hit in [400, 800, 1470, 2040, 2430] {
        let peak = range(hit, hit + 120).max().unwrap();
        assert!(
            peak.0 > baseline.0 * 2 && peak.1 > baseline.1 * 2,
            "hit {hit} ms, peak {peak:?}, baseline {baseline:?}, received frames {:?}",
            &readbacks[readbacks.partition_point(|&t| t < hit)
                ..readbacks.partition_point(|&t| t < hit + 120)]
        );
        let first = frames
            .iter()
            .find(|(t, p)| *t >= hit && p.0 > baseline.0 * 2)
            .unwrap();
        eprintln!(
            "Synthetic hit {hit} to drawn rise {} ms, peak {peak:?}",
            first.0 - hit
        );
    }
    assert!(range(300, 950).all(|p| p.0 > 5));
    assert!(range(630, 790).all(|p| p.0 >= baseline.0 * 3 / 4));
    assert!(range(2300, 2510).all(|p| p.0 > 0));
    assert!(range(1300, 1410).chain(range(1960, 2030)).all(|p| p.0 <= 2));
    let floor = range(2800, 3630).min().unwrap().0;
    eprintln!("Minimum rim through soft syllables and a 40 ms break {floor}");
    assert!(f32::from(floor) >= 10. * intensity);
    assert!(range(3580, 3700).any(|p| p.0 > baseline.0));
    assert!(range(4020, 4090).all(|p| p.0 <= 2));
    for hit in [4100, 4600, 5700] {
        let rise = frames
            .iter()
            .find(|(t, p)| *t >= hit && p.0 > baseline.0 * 2)
            .unwrap()
            .0
            - hit;
        eprintln!("Mixed passage hit {hit} to drawn rise {rise} ms");
        assert!(rise < 120);
    }
    let dialogue = range(5310, 5690).chain(range(6060, 6430));
    let minimum = dialogue.clone().min().unwrap().0;
    eprintln!("Minimum rim before and after impact {minimum}");
    assert!(f32::from(minimum) >= 10. * intensity);
    assert!(dialogue.max().unwrap().0 < baseline.0);
    Ok(())
}
