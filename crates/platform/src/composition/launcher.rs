//! One pointer input drives every application face. Only entering and leaving
//! the strip starts a timeline. Press, hop and reflow use separate visuals.

use super::*;

pub(super) fn closed(model: &Model, closed_ids: &[isize]) -> bool {
    !closed_ids.is_empty()
        && matches!(model.effect, Effect::Launcher { .. })
        && model
            .key
            .strip_prefix("launcher:")
            .and_then(|key| key.parse::<isize>().ok())
            .is_some_and(|id| id > 0 && closed_ids.contains(&id))
}

fn app_name(model: &Model) -> Option<&str> {
    if !model.key.starts_with("launcher:") {
        return None;
    }
    model.items.iter().find_map(|item| match &item.paint {
        glass_ui::view::Paint::AppIcon(_, name, ..)
        | glass_ui::view::Paint::CustomIcon(name, _)
            if !name.is_empty() =>
        {
            Some(name.as_str())
        }
        _ => None,
    })
}

pub(super) fn returned(model: &Model, next: &[Cached]) -> bool {
    app_name(model).is_some_and(|name| {
        next.iter().any(|item| {
            item.retiring.is_none()
                && app_name(&item.model).is_some_and(|app| name.eq_ignore_ascii_case(app))
        })
    })
}

pub(super) fn sink(
    c: &Compositor,
    layer: &Layer,
    edge: BarEdge,
    speed: f32,
    calm: bool,
) -> Result<Duration> {
    if !calm {
        return droplet::drain(c, layer, edge, speed);
    }
    let icon = &layer.visual;
    let size = icon.Size()?;
    let duration = transitions::span(120., speed);
    let fade = c.CreateScalarKeyFrameAnimation()?;
    fade.SetDuration(duration)?;
    let linear = c.CreateLinearEasingFunction()?;
    let shrink = c.CreateVector3KeyFrameAnimation()?;
    shrink.SetDuration(duration)?;
    icon.SetCenterPoint(Vector3::new(size.X * 0.5, size.Y * 0.5, 0.))?;
    shrink.InsertKeyFrameWithEasingFunction(1., zoom(0.82), &linear)?;
    fade.InsertKeyFrameWithEasingFunction(1., 0., &linear)?;
    icon.StartAnimation(h!("Scale"), &shrink)?;
    icon.StartAnimation(h!("Opacity"), &fade)?;
    Ok(transitions::elapsed(duration))
}

pub(super) fn magnifies(m: &Model) -> bool {
    matches!(m.effect, Effect::Launcher { .. }) && m.key != "launcher:0"
}

// An exact 2:1 reduction at rest leaves room for 170% magnification and the
// 110% hop. Layout, clipping and hit testing stay at the original pixel size.
pub(super) fn density(effect: Effect) -> f32 {
    if matches!(effect, Effect::Launcher { .. }) {
        2.
    } else {
        1.
    }
}

pub(super) fn texture_size(size: Size, effect: Effect) -> Size {
    let factor = density(effect);
    Size {
        Width: size.Width * factor,
        Height: size.Height * factor,
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
struct State {
    x: f32,
    radius: f32,
    gain: f32,
    inside: bool,
}

impl State {
    fn next(self, input: Option<LauncherLens>, scale: f32) -> Self {
        let Some(input) = input
            .filter(|i| i.radius.is_finite() && i.radius > 0. && i.peak.is_finite() && i.peak > 1.)
        else {
            return Self {
                x: self.x,
                ..Self::default()
            };
        };
        let x = input.pointer.filter(|v| v.is_finite());
        Self {
            x: x.map_or(self.x, |x| x * scale),
            radius: input.radius * scale,
            gain: input.peak - 1.,
            inside: x.is_some(),
        }
    }

    fn factor(self, centre: f32) -> f32 {
        if self.inside {
            lens(self.x - centre, self.radius, 1. + self.gain)
        } else {
            1.
        }
    }
}

struct Binding {
    inputs: CompositionPropertySet,
    strength: ScalarKeyFrameAnimation,
    expression: ExpressionAnimation,
}

impl Binding {
    fn new(c: &Compositor, layout: LauncherLayout) -> Result<Self> {
        let inputs = c.CreatePropertySet()?;
        inputs.InsertScalar(h!("Pointer"), 0.)?;
        inputs.InsertScalar(h!("Strength"), 0.)?;
        inputs.InsertVector2(h!("Profile"), Vector2::new(1., 0.))?;
        let strength = c.CreateScalarKeyFrameAnimation()?;
        let ease =
            c.CreateCubicBezierEasingFunction(Vector2::new(0.2, 0.75), Vector2::new(0.2, 1.))?;
        strength.InsertExpressionKeyFrameWithEasingFunction(1., h!("goal"), &ease)?;

        // Sample the current icon centre during both island arrival and reflow.
        // Profile stores inverse reach and peak gain in composition pixels.
        let a = if layout.vertical() { "Y" } else { "X" };
        let centre = format!(
            "(island.Offset.{a} + island.CenterPoint.{a} + (icon.Offset.{a} + icon.CenterPoint.{a} - island.CenterPoint.{a}) * island.Scale.{a})"
        );
        let p = format!("Max(0.0, 1.0 - Abs(data.Pointer - {centre}) * data.Profile.X)");
        let expression = c.CreateExpressionAnimationWithExpression(&HSTRING::from(format!(
            "Vector3(1.0,1.0,1.0) + Vector3(1.0,1.0,0.0) * data.Strength * data.Profile.Y * {p} * {p} * (3.0 - 2.0 * {p})"
        )))?;
        expression.SetReferenceParameter(h!("data"), &inputs)?;
        Ok(Self {
            inputs,
            strength,
            expression,
        })
    }

    fn bind(&self, layer: &Layer) -> Result<()> {
        self.expression
            .SetReferenceParameter(h!("icon"), &layer.visual)?;
        self.expression
            .SetReferenceParameter(h!("island"), &layer.host)?;
        layer.face.StartAnimation(h!("Scale"), &self.expression)?;
        self.expression.ClearParameter(h!("icon"))?;
        self.expression.ClearParameter(h!("island"))
    }

    fn update(&self, old: State, next: State, speed: f32) -> Result<()> {
        if old.x != next.x {
            self.inputs.InsertScalar(h!("Pointer"), next.x)?;
        }
        if next.gain == 0. {
            self.inputs.StopAnimation(h!("Strength"))?;
            return self.inputs.InsertScalar(h!("Strength"), 0.);
        }
        if old.radius != next.radius || old.gain != next.gain {
            self.inputs
                .InsertVector2(h!("Profile"), Vector2::new(next.radius.recip(), next.gain))?;
        }
        if old.inside != next.inside {
            self.strength
                .SetDuration(transitions::span(ENTER_MS as f32, speed))?;
            self.strength
                .SetScalarParameter(h!("goal"), f32::from(next.inside))?;
            self.inputs.StartAnimation(h!("Strength"), &self.strength)?;
        }
        Ok(())
    }
}

pub(super) struct Lens {
    pub(super) layout: LauncherLayout,
    state: State,
    binding: Option<Binding>,
    detach: bool,
}

fn failed(error: &windows::core::Error) {
    crate::diagnostics::record("graphics.lens_failed", i64::from(error.code().0));
}

impl Lens {
    pub(super) fn new(c: &Compositor, layout: LauncherLayout) -> Self {
        Self {
            layout,
            state: State::default(),
            binding: Binding::new(c, layout).inspect_err(failed).ok(),
            detach: false,
        }
    }

    fn apply(&mut self, change: impl FnOnce(&Binding) -> Result<()>) {
        if let Some(binding) = &self.binding
            && let Err(error) = change(binding)
        {
            failed(&error);
            self.binding = None;
            self.detach = true;
        }
    }

    pub(super) fn bind(&mut self, layer: &Layer) {
        self.apply(|binding| binding.bind(layer));
    }

    pub(super) fn update(&mut self, input: Option<LauncherLens>, scale: f32, speed: f32) -> bool {
        let next = self.state.next(input, scale);
        let old = std::mem::replace(&mut self.state, next);
        if old != next {
            self.apply(|binding| binding.update(old, next, speed));
        }
        old.gain != next.gain
    }

    pub(super) fn move_to(&mut self, x: f32) {
        if self.state.inside && x.is_finite() && self.state.x != x {
            self.state.x = x;
            self.apply(|binding| binding.inputs.InsertScalar(h!("Pointer"), x));
        }
    }

    // If the compositor refuses expressions, keep the same reach and peak by
    // applying the Rust function to the retained visuals. Never redraw icons.
    pub(super) fn fallback(&mut self, cache: &[Cached], scale: f32, strip: usize) {
        if self.binding.is_some() {
            return;
        }
        for item in cache.iter().filter(|entry| {
            !entry.closing_app
                && magnifies(&entry.model)
                && LauncherLens::strip(&entry.model) == strip
        }) {
            if self.detach {
                let _ = item.layer.face.StopAnimation(h!("Scale"));
            }
            let r = item.model.bounds;
            let centre = self.layout.axis(r.x + r.width * 0.5, r.y + r.height * 0.5);
            let factor = self.state.factor(centre * scale);
            let _ = item.layer.face.SetScale(zoom(factor));
        }
        self.detach = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(pointer: Option<f32>) -> LauncherLens {
        LauncherLens {
            layout: LauncherLayout::Row,
            bounds: Rect::new(0., 0., 440., 44.),
            radius: 92.,
            peak: 1.4,
            pointer,
        }
    }

    #[test]
    fn crossing_slots_keeps_strength_and_exit_holds_the_last_position() {
        let mut lens = Lens {
            layout: LauncherLayout::Row,
            state: State::default(),
            binding: None,
            detach: false,
        };
        assert!(lens.update(Some(input(Some(130.))), 1.5, 1.));
        assert!(lens.state.inside);
        assert_eq!(lens.state.x, 195.);
        assert_eq!(lens.state.radius, 138.);
        lens.move_to(258.);
        assert_eq!(lens.state.factor(258.), 1.4);
        assert!((lens.state.factor(327.) - 1.2).abs() < 0.0001);
        assert_eq!(lens.state.factor(396.), 1.);
        assert!(!lens.update(Some(input(None)), 1.5, 1.));
        lens.move_to(510.);
        assert_eq!(lens.state.x, 258.);
        assert!(!lens.state.inside);
        assert_eq!(lens.state.factor(258.), 1.);
        assert!(lens.update(None, 1.5, 1.));
        assert_eq!(lens.state.gain, 0.);
    }

    #[test]
    fn peak_stays_inside_both_edges_without_moving_the_resting_slot() {
        let peak = 1.7;
        for y in [0., 3., 240., 553., 556.] {
            let r = Rect::new(15., y, 44., 44.);
            let top = r.y - LauncherLayout::Row.pivot(r, 800., 600., peak).1 * (peak - 1.);
            assert!(top >= 0. && top + r.height * peak <= 600.001);
        }
        let r = Rect::new(10., 17., 26., 26.);
        assert!((LauncherLayout::Row.pivot(r, 800., 600., 1.4).1 * 0.4 - 6.76).abs() < 0.0001);
    }

    #[test]
    fn returning_apps_keep_their_identity_across_artwork_changes() {
        use glass_ui::view::Paint;
        let mut v = View::new(600., 100., (0., 0.), true);
        let r = Rect::new(6., 10., 26., 26.);
        v.layer("launcher:7", r);
        v.app_icon(r, 7, "Browser");
        let model = &mut v.layers[0];
        assert_eq!(app_name(model), Some("Browser"));
        model.items[0].paint = Paint::CustomIcon("Browser".into(), [1u8].into());
        assert_eq!(app_name(model), Some("Browser"));
        model.items[0].paint = Paint::AppIcon(7.into(), String::new(), false, 0);
        assert!(app_name(model).is_none());
    }

    #[test]
    fn only_closed_taskbar_windows_sink() {
        let mut v = View::new(600., 100., (0., 0.), true);
        v.layer("launcher:7", Rect::new(6., 10., 26., 26.));
        v.effect(Effect::Launcher {
            button_height: 44.,
            hop: None,
            open: false,
            zoom: 1.,
            pressed: false,
        });
        let model = &mut v.layers[0];
        assert!(closed(model, &[7, 9]));
        assert!(!closed(model, &[]));
        assert!(!closed(model, &[8]));
        for other in [
            "marker:7",
            "dock:7",
            "launcher:0",
            "launcher:-2",
            "launcher:example-7",
        ] {
            model.key = other.into();
            assert!(!closed(model, &[0, -2, 7]));
        }
    }

    #[test]
    fn launcher_resting_positions_snap_at_native_and_fractional_dpi() {
        let effect = Effect::Launcher {
            button_height: 44.,
            hop: None,
            open: false,
            zoom: 1.,
            pressed: false,
        };
        let rect = Rect::new(1119.5, 1403., 26., 26.);
        for scale in [1., 1.25, 1.5, 2.] {
            let point = layer_offset(effect, rect, scale, 0.);
            assert_eq!(point, pixel_origin(rect.x, rect.y, scale));
            let next = layer_offset(effect, rect.at(42., 0., 26., 26.), scale, 0.);
            assert!((next.X - point.X - 42. * scale).abs() <= 0.5);
        }
    }

    #[test]
    fn only_launchers_oversample_and_start_keeps_its_own_hover() {
        let mut v = View::new(600., 100., (20., 30.), true);
        v.layer("launcher:0", Rect::new(6., 10., 26., 26.));
        v.effect(Effect::Launcher {
            button_height: 44.,
            hop: None,
            open: false,
            zoom: 1.,
            pressed: false,
        });
        let model = &mut v.layers[0];
        assert!(!magnifies(model));
        model.key = "launcher:5".into();
        assert!(magnifies(model));
        let size = Size {
            Width: 26.,
            Height: 26.,
        };
        assert_eq!(texture_size(size, model.effect).Width, 52.);
        assert_eq!(LauncherLens::strip(model), LauncherLens::BAR);
        model.key = "dock:Firefox".into();
        assert!(magnifies(model));
        assert_eq!(LauncherLens::strip(model), LauncherLens::DOCK);
        assert_eq!(texture_size(size, model.effect).Width, 52.);
        assert_eq!(texture_size(size, Effect::Fixed).Width, 26.);
    }
}
