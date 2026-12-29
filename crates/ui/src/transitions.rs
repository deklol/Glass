//! Short transitions inside an existing surface. Keep one state per visible
//! control and sample all its properties from the same frame time.
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    time::Instant,
};

#[derive(Clone, Copy)]
pub(crate) enum Curve {
    Ease,
    Motion,
    Popup,
}

impl Curve {
    pub(crate) fn at(self, t: f32) -> f32 {
        if t <= 0. || t >= 1. {
            return t.clamp(0., 1.);
        }
        let (x1, y1, x2) = match self {
            Self::Ease => (0.25, 0.1, 0.25),
            Self::Motion => (0.16, 0.8, 0.2),
            Self::Popup => (0.2, 0.75, 0.2),
        };
        let bezier = |p: f32, a: f32, b: f32| {
            let q = 1. - p;
            p * (3. * q * (q * a + p * b) + p * p)
        };
        // Invert the CSS time axis. The curves are strictly increasing.
        let (mut low, mut high) = (0., 1.);
        for _ in 0..15 {
            let mid = (low + high) * 0.5;
            if bezier(mid, x1, x2) < t {
                low = mid
            } else {
                high = mid
            }
        }
        bezier((low + high) * 0.5, y1, 1.)
    }
}

struct State {
    origin: f32,
    goal: f32,
    start: Instant,
    duration_ms: f32,
    seen: bool,
}

impl State {
    fn value(&self, now: Instant, curve: Curve) -> f32 {
        if self.duration_ms <= 0. {
            return self.goal;
        }
        let t = now.duration_since(self.start).as_secs_f32() * 1000. / self.duration_ms;
        if t >= 1. {
            return self.goal;
        }
        self.origin + (self.goal - self.origin) * curve.at(t)
    }
}

#[derive(Default)]
pub(crate) struct Transitions {
    states: HashMap<u64, State>,
    frame: Option<Instant>,
    pub(crate) active: bool,
}

impl Transitions {
    pub fn begin(&mut self) {
        self.frame = Some(Instant::now());
        self.active = false;
        self.states
            .retain(|_, state| std::mem::take(&mut state.seen));
    }

    pub fn sample(&mut self, identity: impl Hash, on: bool, duration_ms: f32, curve: Curve) -> f32 {
        self.interpolate(identity, f32::from(on), duration_ms, curve, true)
    }

    pub fn fixed(&mut self, identity: impl Hash, goal: f32, millis: f32) -> f32 {
        self.interpolate(identity, goal, millis, Curve::Ease, false)
    }

    fn interpolate(
        &mut self,
        identity: impl Hash,
        goal: f32,
        duration_ms: f32,
        curve: Curve,
        shorten: bool,
    ) -> f32 {
        let mut hash = DefaultHasher::new();
        identity.hash(&mut hash);
        let now = *self.frame.get_or_insert_with(Instant::now);
        let state = self.states.entry(hash.finish()).or_insert(State {
            origin: goal,
            goal,
            start: now,
            duration_ms: 0.,
            seen: true,
        });
        state.seen = true;
        if duration_ms <= 0. {
            state.goal = goal;
            state.duration_ms = 0.;
            return goal;
        }
        let value = state.value(now, curve);
        if state.goal != goal {
            state.origin = value;
            state.goal = goal;
            state.start = now;
            // A reversal only travels the remaining fraction of the distance.
            state.duration_ms = if shorten {
                duration_ms * (value - goal).abs()
            } else {
                duration_ms
            };
        }
        self.active |= value != goal;
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn css_timing_uses_the_curve_x_axis() {
        assert!((Curve::Ease.at(0.5) - 0.8024).abs() < 0.0002);
        assert!(Curve::Motion.at(0.5) > Curve::Ease.at(0.5));
        for curve in [Curve::Ease, Curve::Motion] {
            assert_eq!(curve.at(0.), 0.);
            assert_eq!(curve.at(1.), 1.);
        }
    }

    #[test]
    fn small_filter_changes_still_take_the_full_transition_time() {
        let start = Instant::now();
        let mut values = Transitions {
            frame: Some(start),
            ..Default::default()
        };
        assert_eq!(values.fixed("brightness", 1., 200.), 1.);
        assert_eq!(values.fixed("brightness", 0.95, 200.), 1.);
        values.frame = Some(start + Duration::from_millis(100));
        let shown = values.fixed("brightness", 0.95, 200.);
        assert!((0.95..1.).contains(&shown) && shown > 0.95);
        values.frame = Some(start + Duration::from_millis(200));
        assert_eq!(values.fixed("brightness", 0.95, 200.), 0.95);
    }

    #[test]
    fn reverses_from_the_visible_value_and_releases_hidden_controls() {
        let start = Instant::now();
        let mut values = Transitions {
            frame: Some(start),
            ..Default::default()
        };
        assert_eq!(values.sample("button", false, 150., Curve::Ease), 0.);
        assert_eq!(values.sample("button", true, 150., Curve::Ease), 0.);
        values.frame = Some(start + Duration::from_millis(75));
        let shown = values.sample("button", true, 150., Curve::Ease);
        assert_eq!(values.sample("button", false, 150., Curve::Ease), shown);
        values.frame = Some(start + Duration::from_millis(100));
        assert!(values.sample("button", false, 150., Curve::Ease) < shown);
        assert_eq!(values.sample("button", true, 0., Curve::Ease), 1.);
        values.begin();
        values.begin();
        assert!(!values.active && values.states.is_empty());
    }
}
