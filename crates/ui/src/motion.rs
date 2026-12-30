//! The preview samples each spring at 54 intervals and forces the last key
//! to its resting value. The compositor interpolates between the keys.
use std::time::Duration;

#[derive(Clone, Copy)]
pub struct Spring {
    frequency: f32,
    damping: f32,
}

pub const SINK: Spring = Spring::new(24., 1.);
pub const FOLLOW: Spring = Spring::new(22., 0.82);
pub const PRESS: Spring = Spring::new(32., 1.);
pub const BOUNCE: Spring = Spring::new(25., 0.42);
pub const PANEL: Spring = Spring::new(15., 0.78);
pub const START_OPEN: Spring = Spring::new(42., 0.86);
pub const RETREAT: Spring = Spring::new(19., 1.);
pub const SWING: Spring = Spring::new(13., 0.5);
pub const STEPS: usize = 54;
pub const ENTER_MS: i64 = 140;
pub const PREVIEW_MS: f32 = 340.;

/// Depth of the two shoulders of the opening sheet. DWM crops the source
/// rectangle inside the curve while the centre rises ahead of the corners.
pub fn preview_shoulder(t: f32) -> f32 {
    let s = (1. - t / 0.45).clamp(0., 1.);
    0.71 * s * s * (3. - 2. * s)
}

/// Horizontal expansion leads the rise. A single damped crest gives the
/// glass a little compliance without stretching the DWM source picture.
pub fn preview_frame(t: f32) -> (f32, f32, f32) {
    let t = t.clamp(0., 1.);
    let width = 1. - 0.68 * (1. - t).powi(4) * (1. + 1.4 * t);
    let height = 1. - 0.83 * (1. - t).powi(5) * (1. + 3. * t) * (3.85 * t).cos();
    let opacity = 1. - (1. - 2.15 * t).max(0.).powi(3);
    (width, height, opacity)
}

/// A detached tray rises from the arrow itself. Remove the preview's initial
/// size on both axes, keeping the original timing, crest and opacity.
pub fn preview_from_point(t: f32) -> (f32, f32, f32) {
    let (x, y, alpha) = preview_frame(t);
    let (x0, y0, _) = preview_frame(0.);
    ((x - x0) / (1. - x0), (y - y0) / (1. - y0), alpha)
}

pub const EXIT_MS: i64 = 112;
pub const TILT_MS: i64 = 180;
pub const PRESS_SCALE: f32 = 0.955;
pub const LIFT: f32 = -3.;

pub fn popup_progress(t: f32) -> f32 {
    crate::transitions::Curve::Popup.at(t)
}

pub fn tilt_progress(t: f32) -> f32 {
    crate::transitions::Curve::Motion.at(t)
}

impl Spring {
    pub fn calm(self, calm: bool) -> Self {
        if calm {
            Self::new(self.frequency, 1.)
        } else {
            self
        }
    }
    const fn new(frequency: f32, damping: f32) -> Self {
        Self { frequency, damping }
    }

    pub fn duration(self) -> Duration {
        Duration::from_secs_f32(7.6 / (self.frequency * self.damping))
    }

    pub fn samples(self) -> [f32; STEPS + 1] {
        let damping = self.damping;
        let wave = (1. - damping * damping).sqrt();
        std::array::from_fn(|i| {
            if i == STEPS {
                return 1.;
            }
            let time = 7.6 * i as f32 / (damping * STEPS as f32);
            let residual = if wave == 0. {
                1. + time
            } else {
                let (sin, cos) = (wave * time).sin_cos();
                cos + damping * sin / wave
            };
            1. - (-damping * time).exp() * residual
        })
    }
}

/// Coordinates along a bar and outwards towards its physical screen edge.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum BarEdge {
    Left,
    Right,
    Top,
    #[default]
    Bottom,
}

impl BarEdge {
    pub fn new(position: &str) -> Self {
        match position {
            "Left" => Self::Left,
            "Right" => Self::Right,
            "Top" => Self::Top,
            _ => Self::Bottom,
        }
    }

    pub fn axes(self, x: f32, y: f32) -> (f32, f32) {
        match self {
            Self::Left | Self::Right => (y, x),
            Self::Top | Self::Bottom => (x, y),
        }
    }

    pub fn offset(self, along: f32, out: f32) -> (f32, f32) {
        let sign = if matches!(self, Self::Left | Self::Top) {
            -1.
        } else {
            1.
        };
        self.axes(along, sign * out)
    }

    pub fn distance(self, origin: (f32, f32), group: crate::interaction::Rect) -> f32 {
        let point = self.axes(origin.0, origin.1).0;
        let start = self.axes(group.x, group.y).0;
        let length = self.axes(group.width, group.height).0;
        (start - point).max(point - start - length).max(0.)
    }
}

/// Geometry for one island in the preview's edge wave. A launcher's icons
/// share the group transform and rise independently inside it.
#[derive(Clone, Copy, PartialEq)]
pub struct Wave {
    pub centre: (f32, f32),
    half_width: f32,
    pub distance: f32,
    pub nearest: f32,
    pub farthest: f32,
    pub shift: f32,
    pub edge: BarEdge,
    pub origin: f32,
    pub travel: Option<f32>,
}

impl Wave {
    pub fn new(x: f32, group: crate::interaction::Rect, range: (f32, f32), top: bool) -> Self {
        let edge = if top { BarEdge::Top } else { BarEdge::Bottom };
        Self::from_edge(edge, (x, 0.), group, range)
    }

    pub fn from_edge(
        edge: BarEdge,
        pointer: (f32, f32),
        group: crate::interaction::Rect,
        range: (f32, f32),
    ) -> Self {
        let centre = (group.x + group.width * 0.5, group.y + group.height * 0.5);
        let origin = edge.axes(pointer.0, pointer.1).0;
        Self {
            centre,
            half_width: edge.axes(group.width, group.height).0 * 0.5,
            distance: edge.distance(pointer, group),
            nearest: range.0,
            farthest: range.1,
            shift: ((origin - edge.axes(centre.0, centre.1).0) * 0.24).clamp(-150., 150.),
            edge,
            origin,
            travel: None,
        }
    }

    pub fn distance(x: f32, r: crate::interaction::Rect) -> f32 {
        BarEdge::Bottom.distance((x, 0.), r)
    }

    /// The pointer can move far from the reveal edge during the hide delay.
    /// All children, including individual icons, use the parent island width.
    pub fn retarget(&mut self, x: f32) {
        if self.travel.is_some() {
            return;
        }
        self.origin = x;
        let delta = x - self.edge.axes(self.centre.0, self.centre.1).0;
        self.distance = (delta.abs() - self.half_width).max(0.);
        self.shift = (delta * 0.24).clamp(-150., 150.);
    }

    pub fn dock(edge: BarEdge, travel: f32) -> Self {
        Self {
            centre: (0., 0.),
            half_width: 0.,
            distance: 0.,
            nearest: 0.,
            farthest: 0.,
            shift: 0.,
            edge,
            origin: 0.,
            travel: Some(travel),
        }
    }

    pub fn delay(self, show: bool) -> f32 {
        if self.travel.is_some() {
            return 0.;
        }
        if show {
            (self.distance - self.nearest) / 8.
        } else {
            (self.farthest - self.distance) / 20.
        }
        .clamp(0., 120.)
    }

    pub fn spring(self, show: bool) -> Spring {
        if self.travel.is_some() {
            return Spring::new(29., 0.95);
        }
        if show {
            arrival(self.distance, 600.)
        } else {
            SINK
        }
    }

    pub fn frame(self, show: bool, progress: f32) -> (f32, f32, f32, f32) {
        let t = if show { 1. - progress } else { progress };
        if let Some(travel) = self.travel {
            let (dx, dy) = self.edge.offset(0., travel * t);
            return (dx, dy, 1., (1. - t).clamp(0., 1.));
        }
        let size = if show {
            0.66 - 0.36 * (1. - self.distance / 600.).max(0.)
        } else {
            0.72
        };
        let along = if show { self.shift } else { self.shift * 0.6 };
        let (dx, dy) = self.edge.offset(along, 76.);
        (
            dx * t,
            dy * t,
            (1. - (1. - size) * t).max(0.1),
            (1. - t).clamp(0., 1.),
        )
    }
}

pub fn arrival(distance: f32, falloff: f32) -> Spring {
    let proximity = (1. - distance / falloff).clamp(0., 1.);
    Spring::new(23. + 4. * proximity, 0.78 - 0.24 * proximity)
}

pub fn lens(distance: f32, radius: f32, peak: f32) -> f32 {
    let proximity = (1. - distance.abs() / radius).clamp(0., 1.);
    1. + (peak - 1.) * proximity * proximity * (3. - 2. * proximity)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Hop {
    Launch,
    Opened,
    Activate,
    Minimize,
}

pub const HOP_POSES: [(f32, f32, f32, f32); 6] = [
    (0., 0., 1., 1.),
    (0.08, 0., 1.08, 0.84),
    (0.36, 1., 0.95, 1.08),
    (0.64, 0., 1.10, 0.87),
    (0.8, 0.16, 0.99, 1.03),
    (1., 0., 1., 1.),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_rises_from_a_point_without_retiming_the_preview() {
        assert_eq!(preview_from_point(0.), (0., 0., 0.));
        assert_eq!(preview_from_point(1.), (1., 1., 1.));
        let (x0, y0, _) = preview_frame(0.);
        for i in 0..=STEPS {
            let t = i as f32 / STEPS as f32;
            let (x, y, alpha) = preview_from_point(t);
            let (width, height, opacity) = preview_frame(t);
            assert!((0.0..=1.0).contains(&x) && y >= 0.);
            assert!((width - (x0 + x * (1. - x0))).abs() < 1e-6);
            assert!((height - (y0 + y * (1. - y0))).abs() < 1e-6);
            assert_eq!(alpha, opacity);
        }
    }

    #[test]
    fn rail_wave_uses_vertical_distances_and_enters_from_the_active_edge() {
        let r = crate::interaction::Rect::new(20., 90., 48., 300.);
        let left = Wave::from_edge(BarEdge::Left, (18., 440.), r, (0., 600.));
        let mut right = Wave::from_edge(BarEdge::Right, (1400., 440.), r, (0., 600.));
        assert_eq!(left.distance, 50.);
        assert_eq!(left.distance, right.distance);
        assert_eq!(left.frame(true, 0.).0, -76.);
        assert_eq!(right.frame(true, 0.).0, 76.);
        assert_eq!(left.frame(true, 0.).1, right.frame(true, 0.).1);
        right.retarget(70.);
        assert_eq!(right.distance, 20.);
        assert!(right.shift < 0.);
    }

    #[test]
    fn wave_reverses_the_stagger_and_mirrors_the_edge() {
        let r = crate::interaction::Rect::new(100., 0., 200., 48.);
        let near = Wave::new(200., r, (0., 600.), false);
        let far = Wave::new(900., r, (0., 600.), true);
        assert_eq!(near.delay(true), 0.);
        assert_eq!(near.delay(false), 30.);
        assert_eq!(far.delay(true), 75.);
        assert_eq!(far.delay(false), 0.);
        assert_eq!(near.frame(true, 0.).1, 76.);
        assert_eq!(far.frame(false, 1.).1, -76.);
        assert_eq!(near.frame(true, 1.), (0., 0., 1., 1.));
        assert!(near.spring(true).calm(true).samples().is_sorted());
    }

    #[test]
    fn hide_uses_the_latest_pointer_and_parent_edges() {
        let r = crate::interaction::Rect::new(150., 0., 300., 48.);
        let mut wave = Wave::new(0., r, (0., 1000.), true);
        for x in [145., 155., 1500.] {
            wave.retarget(x);
            let reference = Wave::new(x, r, (0., 1000.), true);
            assert_eq!(wave.distance, reference.distance);
            assert_eq!(wave.frame(false, 1.), reference.frame(false, 1.));
        }
        assert_eq!(wave.frame(false, 1.), (90., -76., 0.72, 0.));
        assert_eq!(wave.delay(false), 0.);
    }

    #[test]
    fn live_compositor_interpolation_matches_the_reference_wave_from_rest() {
        let r = crate::interaction::Rect::new(150., 0., 300., 48.);
        for origin in [200., 650., 1800.] {
            for show in [false, true] {
                let wave = Wave::new(origin, r, (0., 1800.), false);
                let start = wave.frame(show, 0.);
                let end = wave.frame(show, 1.);
                for t in wave.spring(show).samples() {
                    let frame = wave.frame(show, t);
                    let interpolate = |a: f32, b: f32| a + (b - a) * t;
                    assert!((frame.0 - interpolate(start.0, end.0)).abs() < 0.0001);
                    assert!((frame.1 - interpolate(start.1, end.1)).abs() < 0.0001);
                    assert!((frame.2 - interpolate(start.2, end.2)).abs() < 0.0001);
                    assert!((frame.3 - interpolate(start.3, end.3).clamp(0., 1.)).abs() < 0.0001);
                }
            }
        }
    }

    #[test]
    fn magnification_falls_off_smoothly_on_both_sides() {
        assert_eq!(lens(0., 92., 1.5), 1.5);
        assert_eq!(lens(-46., 92., 1.5), 1.25);
        assert_eq!(lens(46., 92., 1.5), 1.25);
        assert_eq!(lens(99., 92., 1.5), 1.);
    }

    #[test]
    fn every_curve_starts_and_settles_exactly() {
        for spring in [
            FOLLOW,
            PRESS,
            BOUNCE,
            SWING,
            PANEL,
            START_OPEN,
            SINK,
            RETREAT,
            arrival(0., 400.),
            arrival(600., 600.),
        ] {
            let samples = spring.samples();
            assert!(samples.iter().all(|n| n.is_finite()));
            assert_eq!(samples[0], 0.);
            assert_eq!(samples[STEPS], 1.);
        }
    }

    #[test]
    fn start_reaches_readable_size_within_the_first_tenth_of_a_second() {
        for calm in [true, false] {
            let curve = START_OPEN.calm(calm);
            assert!(curve.duration() < Duration::from_millis(220));
            let tick = (0.1 * STEPS as f32 / curve.duration().as_secs_f32()).floor() as usize;
            assert!(curve.samples()[tick] > 0.90);
        }
    }

    #[test]
    fn press_is_critical_and_release_has_overshoot() {
        assert!(PRESS.samples().is_sorted());
        assert!(BOUNCE.samples().iter().any(|&value| value > 1.1));
    }
}
