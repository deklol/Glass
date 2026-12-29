//! Ordinary overlays use the work area. The supervised desktop trial includes
//! the taskbar strip. Outside the shaped windows, input belongs to the desktop or apps.
use super::*;
use glass_ui::view::{LauncherLens, Layer, Rect};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateRoundRectRgn, DEVMODEW, ENUM_CURRENT_SETTINGS,
    EnumDisplaySettingsW, GetMonitorInfoW, HMONITOR, MONITORINFO, MONITORINFOEXW, RGN_ERROR,
    RGN_OR, SetWindowRgn,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Display {
    pub id: isize,
    pub primary: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Overlay {
    pub all: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GlowSource {
    Meter,
    Output,
    Process(u32),
    Unresolved,
}

pub trait Host: Application {
    fn voice_changed(&mut self) -> bool {
        false
    }
    fn observed_windows(&mut self) -> &mut [crate::sources::Window];
    fn request_windows(&mut self);
    fn glow_source(&self) -> GlowSource;
    fn sample_glow(&mut self, visible: bool, bands: bool) -> Option<f32>;
    fn overlay(&self) -> Option<Overlay>;
    fn windowed(&mut self, reason: &str);
    fn warn(&mut self, reason: &str);
    fn reveal_edge(&self) -> Option<bool>;
    fn bind_display(&mut self, display: Option<Display>);
    fn reset_backdrop(&mut self);
    fn can_follow_pointer(&self) -> bool;
    fn editing_widgets(&self) -> bool;
    fn blur(&mut self);
    fn alt_tab_enabled(&self) -> bool;
    fn switch(&mut self, reverse: bool, foreground: isize);
    fn switch_target(&self) -> Option<&crate::sources::Window>;
    fn finish_switch(&mut self, activated: Option<isize>);
    fn switching(&self) -> bool;
    fn draw_companion(&mut self, v: &mut View, display: Display);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Screen {
    pub display: Display,
    pub work: RECT,
    pub reserved: (i32, i32),
    pub period: Option<Duration>,
}

fn surface_bounds(info: &MONITORINFO) -> RECT {
    if crate::guardian::supervised_desktop() {
        info.rcMonitor
    } else {
        info.rcWork
    }
}

// Surface::create fills these physical bounds. Its client size in DIPs already
// incorporates the actual window DPI, including fractional monitor scaling.
fn project(bounds: RECT, (w, h): (f32, f32), (x, y): (f32, f32)) -> Option<(i32, i32)> {
    let pixel = |start: i32, end: i32, extent: f32, value: f32| {
        let length = end.checked_sub(start)?;
        if length <= 0 || !extent.is_finite() || extent <= 0. || !(0.0..=extent).contains(&value) {
            return None;
        }
        start.checked_add((value * length as f32 / extent).round() as i32)
    };
    Some((
        pixel(bounds.left, bounds.right, w, x)?,
        pixel(bounds.top, bounds.bottom, h, y)?,
    ))
}

impl Display {
    fn bounds(self) -> Option<RECT> {
        crate::sources::screens()?
            .into_iter()
            .find(|(id, _)| id.0 as isize == self.id)
            .map(|(_, info)| surface_bounds(&info))
    }

    pub fn screen_point(self, size: (f32, f32), point: (f32, f32)) -> Option<(i32, i32)> {
        project(self.bounds()?, size, point)
    }

    pub fn pointer_over(self, size: (f32, f32), rect: Rect) -> bool {
        let Some((_, point)) = pointer_window() else {
            return false;
        };
        let Some(bounds) = self.bounds() else {
            return false;
        };
        let Some((left, top)) = project(bounds, size, (rect.x, rect.y)) else {
            return false;
        };
        let Some((right, bottom)) =
            project(bounds, size, (rect.x + rect.width, rect.y + rect.height))
        else {
            return false;
        };
        (left..right).contains(&point.x) && (top..bottom).contains(&point.y)
    }
}

// Read the configured mode only at enumeration or a topology change.
fn display_period(display: HMONITOR) -> Option<Duration> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: The extended struct starts with MONITORINFO. Both sized buffers
    // stay live through the calls and the device name is terminated in bounds.
    unsafe {
        if !GetMonitorInfoW(display, &mut info.monitorInfo).as_bool()
            || info.szDevice[0] == 0
            || !info.szDevice.contains(&0)
            || !EnumDisplaySettingsW(
                windows::core::PCWSTR(info.szDevice.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut mode,
            )
            .as_bool()
        {
            return None;
        }
    }
    let hz = mode.dmDisplayFrequency;
    (24..=1000)
        .contains(&hz)
        .then(|| Duration::from_secs_f64(1. / f64::from(hz)))
}

pub(super) fn screens(all: bool) -> Result<Vec<Screen>> {
    let mut screens: Vec<_> = crate::sources::screens()
        .ok_or(E_FAIL)?
        .into_iter()
        .filter_map(|(id, m)| {
            let primary = m.dwFlags & MONITORINFOF_PRIMARY != 0;
            (primary || all).then_some(Screen {
                display: Display {
                    id: id.0 as isize,
                    primary,
                },
                reserved: if crate::guardian::supervised_desktop() {
                    (
                        m.rcWork.top - m.rcMonitor.top,
                        m.rcMonitor.bottom - m.rcWork.bottom,
                    )
                } else {
                    (0, 0)
                },
                work: surface_bounds(&m),
                period: display_period(id),
            })
        })
        .collect();
    screens.sort_by_key(|s| (!s.display.primary, s.work.left, s.work.top));
    if !screens.first().is_some_and(|s| s.display.primary)
        || screens
            .iter()
            .any(|s| s.work.left >= s.work.right || s.work.top >= s.work.bottom)
    {
        return Err(E_FAIL.into());
    }
    Ok(screens)
}

// The overlay's recovery chord is independent of Alt+Tab.
const RETURN: i32 = 0x4700;

#[derive(Default)]
pub(super) struct ReturnShortcut(bool);

impl ReturnShortcut {
    pub fn new() -> Result<Self> {
        // SAFETY: Thread registration keeps no pointer and belongs to this STA.
        unsafe {
            RegisterHotKey(
                None,
                RETURN,
                MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
                u32::from(VK_G.0),
            )?
        };
        crate::diagnostics::record("return.installed", 1);
        Ok(Self(true))
    }

    pub fn matches(&self, key: usize) -> bool {
        self.0 && key == RETURN as usize
    }
}

impl Drop for ReturnShortcut {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Only release a successful registration on this thread.
            unsafe {
                let released = UnregisterHotKey(None, RETURN).is_ok();
                crate::diagnostics::record("return.released", i64::from(released));
            }
        }
    }
}

/// Esc can give the keyboard back to the exact window that owned it before
/// the global shortcut. Do not restore a minimised window or steal focus back.
pub(super) struct Previous {
    hwnd: HWND,
    owner: crate::sources::WindowOwner,
}

impl Previous {
    pub fn identity(&self) -> (HWND, crate::sources::WindowOwner) {
        (self.hwnd, self.owner)
    }

    pub fn capture() -> Option<Self> {
        // SAFETY: This is a borrowed current window, never an owned handle.
        let hwnd = unsafe { GetForegroundWindow() };
        Some(Self {
            hwnd,
            owner: crate::sources::current_window_owner(hwnd)?,
        })
    }

    pub fn screen(&self) -> isize {
        use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow};
        // SAFETY: A stale handle simply yields no matching monitor.
        unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONULL).0 as isize }
    }

    pub fn restore(self, glass: HWND) -> bool {
        // SAFETY: The window must still belong to the original process and
        // thread and remain an eligible, non-minimised top-level window.
        unsafe {
            if GetForegroundWindow() != glass
                || IsIconic(self.hwnd).as_bool()
                || crate::sources::current_window_owner(self.hwnd) != Some(self.owner)
                || GetForegroundWindow() != glass
            {
                return true;
            }
            SetForegroundWindow(self.hwnd).as_bool()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    bounds: RECT,
    diameter: i32,
}

// Upper bound on the height overshoot of the sampled preview_frame curve.
const PREVIEW_HEADROOM: f32 = 0.023;

fn shape(
    layer: &Layer,
    screen: Rect,
    scale: f32,
    peak: f32,
    opening: Option<f32>,
) -> Option<Shape> {
    let key = layer.key.as_str();
    if matches!(
        key,
        "shade" | "desktop" | "wallpaper" | "game" | "keyboard-focus"
    ) || key.starts_with("marker:")
        || key.starts_with("equaliser:")
        || key.starts_with("news:")
    {
        return None;
    }
    let mut r = layer.bounds;
    let pad = match key {
        "taskbar-glass" => 0.,
        "widget:tools" | "widget:tip" => -16.,
        _ if key.starts_with("widget:") => -42.,
        _ if key.starts_with("drag:") => 4. + r.width.max(r.height) * 0.09,
        _ if key.starts_with("dock:") || key.starts_with("launcher:") => {
            use glass_ui::view::Effect;
            match layer.effect {
                Effect::Launcher { hop: Some(_), .. } => r.height * 0.6,
                Effect::Launcher { zoom, .. } if zoom > 1. => r.height * 0.4 + 6.,
                Effect::Launcher { .. } if peak > 1. && key != "launcher:0" => {
                    // Reserve only the icon's possible scaled pixels while the
                    // compositor moves the lens without rebuilding the mask.
                    let dy = crate::composition::launcher_top(r, screen.height, peak);
                    r = Rect::new(
                        r.x - r.width * (peak - 1.) * 0.5,
                        r.y - dy,
                        r.width * peak,
                        r.height * peak,
                    );
                    0.
                }
                _ => return None,
            }
        }
        _ if key.starts_with("bar:") => {
            // A top bar lifts downwards. Keep the eight-pixel pool of light
            // inside the region for the whole fade, including hover exit.
            if layer.underlight.is_some() {
                r.height +=
                    if matches!(layer.effect, glass_ui::view::Effect::Pill { top: true, .. }) {
                        5.
                    } else {
                        2.
                    };
            }
            6.
        }
        _ => 5.,
    };
    r = r.inset(-pad).intersection(screen);
    if r.width <= 0. || r.height <= 0. {
        return None;
    }
    let mut top = (r.y * scale).floor() as i32;
    let mut bottom = ((r.y + r.height) * scale).ceil() as i32;
    let mut diameter = (2. * layer.radius * scale).round().max(0.) as i32;
    if let Some(pivot_y) = opening {
        let mut crest = PREVIEW_HEADROOM;
        if !(0.0..=1.0).contains(&pivot_y) {
            // A point origin moves farther than a normal preview. Keep the
            // arrow visible even when it sits near a rounded popup corner.
            crest /= 1. - glass_ui::motion::preview_frame(0.).1;
            diameter = 0;
        }
        // The outermost edge is either at the arrow or at maximum overshoot.
        let reach = |fraction: f32| {
            (layer.bounds.height * scale * (-fraction).max(fraction * crest)).ceil() as i32
        };
        top = (top - reach(pivot_y)).max(0);
        bottom = (bottom + reach(1. - pivot_y)).min((screen.height * scale).round() as i32);
    }
    Some(Shape {
        bounds: RECT {
            left: (r.x * scale).floor() as i32,
            top,
            right: ((r.x + r.width) * scale).ceil() as i32,
            bottom,
        },
        diameter,
    })
}

#[derive(Default)]
pub(super) struct Region {
    applied: Option<Vec<Shape>>,
    next: Vec<Shape>,
    bar: BarMotion,
}

// A new native window region otherwise cuts off a shrinking pill at its final
// width before Composition can animate. Keep only the swept strip until rest.
#[derive(Default)]
struct BarMotion {
    last: Option<RECT>,
    moving: Option<(RECT, Instant)>,
}

fn span(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

impl BarMotion {
    fn update(&mut self, bar: Option<RECT>, now: Instant, duration: Duration) -> Option<Shape> {
        let previous = std::mem::replace(&mut self.last, bar);
        self.moving.take_if(|(_, until)| *until <= now);
        match (previous, bar) {
            (Some(old), Some(new)) if old.top < new.bottom && new.top < old.bottom => {
                if old != new {
                    let from = self.moving.map_or(old, |(r, _)| span(old, r));
                    self.moving = Some((span(from, new), now + duration));
                }
            }
            _ => self.moving = None,
        }
        self.moving.map(|(bounds, _)| Shape {
            bounds,
            diameter: 0,
        })
    }
}

impl Region {
    pub fn motion_deadline(&self) -> Option<Instant> {
        self.bar.moving.map(|(_, at)| at)
    }

    pub fn sync(
        &mut self,
        hwnd: HWND,
        view: &View,
        scene: &Scene,
        scale: f32,
        edge: Option<bool>,
    ) -> Result<()> {
        let area = Rect::new(0., 0., view.width, view.height);
        self.next.clear();
        // The renderer also owns outgoing layers until their animation ends.
        let peaks = view
            .launcher_lenses
            .map(|input| input.filter(|l| l.pointer.is_some()).map_or(1., |l| l.peak));
        let mut bar = None;
        for (layer, opening) in scene.visible_models() {
            if let Some(piece) = shape(
                layer,
                area,
                scale,
                peaks[LauncherLens::strip(layer)],
                opening,
            ) {
                if view.motion && layer.key.starts_with("bar:") {
                    bar = Some(bar.map_or(piece.bounds, |old| span(old, piece.bounds)));
                }
                self.next.push(piece);
            }
        }
        let duration = glass_ui::motion::PANEL
            .duration()
            .div_f32(view.speed.max(0.1));
        if let Some(moving) = self.bar.update(bar, Instant::now(), duration) {
            self.next.push(moving);
        }
        if let Some(top) = edge.filter(|_| !view.fullscreen_client) {
            let y = if top {
                0
            } else {
                (view.height * scale).round() as i32 - 2
            };
            self.next.push(Shape {
                bounds: RECT {
                    left: 0,
                    top: y,
                    right: (view.width * scale).round() as i32,
                    bottom: y + 2,
                },
                diameter: 0,
            });
        }
        if self.applied.as_ref() == Some(&self.next) {
            return Ok(());
        }
        // SAFETY: GDI copies each component into the accumulator. On success
        // Windows takes ownership of that accumulator alone. All error paths
        // drop the local regions. A new overlay is never shown without its mask.
        unsafe {
            let union = Owned::new(CreateRectRgn(0, 0, 0, 0));
            if union.is_invalid() {
                return Err(E_FAIL.into());
            }
            for Shape {
                bounds: r,
                diameter,
            } in &self.next
            {
                let piece = Owned::new(CreateRoundRectRgn(
                    r.left,
                    r.top,
                    r.right + 1,
                    r.bottom + 1,
                    *diameter,
                    *diameter,
                ));
                if piece.is_invalid()
                    || CombineRgn(Some(*union), Some(*union), Some(*piece), RGN_OR) == RGN_ERROR
                {
                    return Err(E_FAIL.into());
                }
            }
            if SetWindowRgn(hwnd, Some(*union), true) == 0 {
                return Err(E_FAIL.into());
            }
            std::mem::forget(union);
        }
        std::mem::swap(self.applied.get_or_insert_default(), &mut self.next);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_points_use_the_active_client_size_and_signed_screen_origin() {
        let left = RECT {
            left: -1920,
            top: -180,
            right: 0,
            bottom: 900,
        };
        assert_eq!(
            project(left, (1536., 864.), (1400., 816.)),
            Some((-170, 840))
        );
        let work = RECT {
            left: 2560,
            top: 45,
            right: 4480,
            bottom: 1080,
        };
        assert_eq!(
            project(work, (1280., 690.), (1180., 44.)),
            Some((4330, 111))
        );
        assert_eq!(
            project(work, (1280., 690.), (1180., 650.)),
            Some((4330, 1020))
        );
        assert_eq!(project(work, (0., 0.), (0., 0.)), None);
        assert_eq!(project(work, (1280., 690.), (f32::NAN, 30.)), None);
        assert_eq!(project(work, (1280., 690.), (500., 720.)), None);
    }

    #[test]
    fn masks_exclude_the_desktop_and_clip_scaled_ghosts_to_the_work_area() {
        let area = Rect::new(0., 0., 900., 600.);
        let mut v = View::new(900., 600., (0., 0.), false);
        v.layer("shade", area);
        v.layer("wallpaper", area);
        v.layer("drag:tip:4", Rect::new(-12., 502., 240., 130.));
        let masks: Vec<_> = v
            .layers
            .iter()
            .filter_map(|l| shape(l, area, 1.5, 1., None))
            .collect();
        assert_eq!(masks.len(), 1);
        assert_eq!(masks[0].bounds.left, 0);
        assert_eq!(masks[0].bounds.bottom, 900);
        assert!(masks[0].bounds.right < 450);
    }

    #[test]
    fn region_preserves_the_light_through_top_and_bottom_lifts() {
        use glass_ui::view::{Effect, View};
        let screen = Rect::new(0., 0., 1920., 1080.);
        let mut v = View::new(1920., 1080., (-1., -1.), true);
        for top in [true, false] {
            for hover in [true, false] {
                let r = Rect::new(300., if top { 8. } else { 1025. }, 160., 44.);
                v.layer("bar:cpu", r);
                v.effect(Effect::Pill {
                    hover,
                    pressed: false,
                    top,
                });
                v.glass(r, 22., 0.7, 0.);
                let movement = if hover && top { 3. } else { 0. };
                let bottom = shape(v.layers.last().unwrap(), screen, 1., 1., None)
                    .unwrap()
                    .bounds
                    .bottom;
                assert!(bottom as f32 >= r.y + r.height + movement + 8.);
            }
        }
    }

    #[test]
    fn opening_mask_covers_the_actual_crest_and_returns_to_the_resting_bounds() {
        use glass_ui::motion::{STEPS, preview_frame};
        let screen = Rect::new(0., 0., 1280., 1000.);
        let bounds = Rect::new(150., 100., 420., 700.);
        let mut view = View::new(screen.width, screen.height, (0., 0.), true);
        view.layer("panel:start", bounds);
        for scale in [1., 1.25, 1.5, 2.] {
            let mask = |pivot| {
                shape(&view.layers[0], screen, scale, 1., pivot)
                    .unwrap()
                    .bounds
            };
            let resting = mask(None);
            for pivot in [0., 0.5, 1.] {
                let moving = mask(Some(pivot));
                assert_eq!((moving.left, moving.right), (resting.left, resting.right));
                for frame in 0..=STEPS {
                    let (_, height, _) = preview_frame(frame as f32 / STEPS as f32);
                    let growth = (height - 1.).max(0.) * bounds.height * scale;
                    assert!(moving.top <= resting.top - (growth * pivot).ceil() as i32);
                    assert!(
                        moving.bottom >= resting.bottom + (growth * (1. - pivot)).ceil() as i32
                    );
                }
                if pivot == 0. {
                    assert_eq!(moving.top, resting.top);
                } else if pivot == 1. {
                    assert_eq!(moving.bottom, resting.bottom);
                }
                assert_eq!(mask(None), resting);
            }
        }
        view.layer("panel:settings", screen.inset(6.));
        let clipped = shape(&view.layers[1], screen, 1.25, 1., Some(0.5))
            .unwrap()
            .bounds;
        assert_eq!((clipped.top, clipped.bottom), (0, 1250));
    }

    #[test]
    fn overflow_mask_reaches_the_arrow_and_the_opposite_crest_on_either_bar() {
        use glass_ui::motion::{STEPS, preview_from_point};
        let screen = Rect::new(0., 0., 1280., 1000.);
        let bounds = Rect::new(900., 350., 220., 260.);
        let mut view = View::new(screen.width, screen.height, (0., 0.), true);
        view.layer("panel:overflow", bounds);
        let layer = &mut view.layers[0];
        layer.radius = 18.;
        for scale in [1., 1.25, 1.5, 2.] {
            let mask = |pivot| shape(layer, screen, scale, 1., pivot).unwrap();
            let resting = mask(None);
            for pivot in [-0.75, -0.125, 1.125, 1.75] {
                let moving = mask(Some(pivot));
                let arrow = (bounds.y + pivot * bounds.height) * scale;
                for i in 0..=STEPS {
                    let (_, height, _) = preview_from_point(i as f32 / STEPS as f32);
                    let extent = bounds.height * scale * height;
                    let top = arrow - pivot * extent;
                    assert!(moving.bounds.top <= top.floor() as i32);
                    assert!(moving.bounds.bottom >= (top + extent).ceil() as i32);
                }
                let (_, crest, _) = preview_from_point(0.5);
                let growth = (crest - 1.) * bounds.height * scale;
                if pivot > 1. {
                    assert!(
                        moving.bounds.top <= resting.bounds.top - (growth * pivot).ceil() as i32
                    );
                } else {
                    assert!(
                        moving.bounds.bottom
                            >= resting.bounds.bottom + (growth * (1. - pivot)).ceil() as i32
                    );
                }
                assert_eq!(moving.diameter, 0);
                assert_eq!(mask(None), resting);
                assert!(resting.diameter > 0);
            }
        }
    }

    #[test]
    fn widget_padding_is_not_a_large_invisible_input_target() {
        let mut v = View::new(800., 600., (0., 0.), true);
        let rect = Rect::new(100., 150., 420., 80.);
        v.layer("widget:quick", rect.inset(-48.));
        let area = Rect::new(0., 0., 800., 600.);
        let bounds = shape(&v.layers[0], area, 1., 1., None).unwrap().bounds;
        assert_eq!((bounds.left, bounds.right), (94, 526));
        assert_eq!((bounds.top, bounds.bottom), (144, 236));
    }

    #[test]
    fn stale_or_foreign_hotkeys_never_dispatch() {
        let keys = ReturnShortcut::default();
        for id in [RETURN, RETURN + 1, RETURN + 2, 17] {
            assert!(!keys.matches(id as usize));
        }
    }

    #[test]
    fn shrinking_bar_clips_only_after_settling_and_never_spans_the_desktop() {
        let mut motion = BarMotion::default();
        let now = Instant::now();
        let delay = Duration::from_millis(500);
        let wide = RECT {
            left: 20,
            right: 800,
            top: 720,
            bottom: 768,
        };
        let small = RECT {
            left: 96,
            right: 724,
            ..wide
        };
        assert!(motion.update(Some(wide), now, delay).is_none());
        assert_eq!(motion.update(Some(small), now, delay).unwrap().bounds, wide);
        assert!(motion.update(Some(small), now + delay, delay).is_none());
        let top = RECT {
            top: 0,
            bottom: 48,
            ..wide
        };
        assert!(motion.update(Some(top), now + delay, delay).is_none());
    }
}
