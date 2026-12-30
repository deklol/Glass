use super::*;
use glass_ui::view::Ripple;

/// The same local pivot drives both the composition visual and any live DWM tiles.
/// The switcher expands from its centre. Newspaper pages stay on the desktop.
pub(crate) fn popout_pivot(layer: &Model, cursor: (f32, f32), motion: bool) -> Option<(f32, f32)> {
    if !motion || layer.key == "panel:switch" || layer.key.starts_with("news:section:") {
        return None;
    }
    let bounds = layer.bounds;
    let at = |x: f32, y: f32| {
        let x = ((x - bounds.x) / bounds.width.max(1.)).clamp(0., 1.);
        (x, f32::from(y > bounds.y + bounds.height * 0.5))
    };
    match layer.effect {
        Effect::Preview {
            pivot_x, pivot_y, ..
        } => Some((pivot_x, pivot_y)),
        Effect::Attached { anchor } => Some(at(
            anchor.x + anchor.width * 0.5,
            anchor.y + anchor.height * 0.5,
        )),
        Effect::Popup { .. }
            if (matches!(layer.key.as_str(), "menu" | "widget:tip")
                || layer.key.starts_with("tip:hint:"))
                && cursor.0 >= 0.
                && cursor.1 >= 0. =>
        {
            Some(at(cursor.0, cursor.1))
        }
        Effect::Popup { pivot, .. } | Effect::Companion { pivot } => Some((0.5, pivot)),
        _ => None,
    }
}

const SHOULDER_END: f32 = 0.45;

pub(super) fn shoulder_duration(speed: f32) -> TimeSpan {
    span(PREVIEW_MS * SHOULDER_END, speed)
}

pub(super) fn show_preview(c: &Compositor, visual: &SpriteVisual, speed: f32) -> Result<()> {
    let size = visual.Size()?;
    let pivot = visual.CenterPoint()?;
    // The overflow arrow is outside the sheet. Ordinary previews retain
    // their nonzero entrance size and the same edge pivot as live DWM tiles.
    let frame = if pivot.Y < 0. || pivot.Y > size.Y {
        preview_from_point
    } else {
        preview_frame
    };
    let crown = pivot.X.clamp(size.X * 0.15, size.X * 0.85);
    let shoulder = c.CreatePathGeometry()?;
    let roll = c.CreatePathKeyFrameAnimation()?;
    roll.SetDuration(shoulder_duration(speed))?;
    let linear = c.CreateLinearEasingFunction()?;
    for i in 0..=12 {
        let t = i as f32 / 12.;
        let w = size.X;
        let d = size.Y * preview_shoulder(t * SHOULDER_END);
        let y = size.Y;
        let points = [
            (0., d),
            (0., 0.54 * d),
            (0.56 * crown, 0.),
            (crown, 0.),
            (crown + 0.44 * (w - crown), 0.),
            (w, 0.54 * d),
            (w, d),
            (w, d),
            (w, y),
            (w, y),
            (w, y),
            (0., y),
            (0., y),
            (0., y),
            (0., d),
            (0., d),
        ];
        let path = curves::path(
            points.map(|(x, v)| Vector2::new(x, if pivot.Y > 0. { v } else { y - v })),
        )?;
        if i == 0 {
            shoulder.SetPath(&path)?;
        }
        roll.InsertKeyFrameWithEasingFunction(t, &path, &linear)?;
    }
    visual.SetClip(&c.CreateGeometricClipWithGeometry(&shoulder)?)?;
    shoulder.StartAnimation(h!("Path"), &roll)?;
    let scale = c.CreateVector3KeyFrameAnimation()?;
    let opacity = c.CreateScalarKeyFrameAnimation()?;
    let duration = span(PREVIEW_MS, speed);
    scale.SetDuration(duration)?;
    opacity.SetDuration(duration)?;
    for i in 0..=STEPS {
        let t = i as f32 / STEPS as f32;
        let (x, y, alpha) = frame(t);
        scale.InsertKeyFrameWithEasingFunction(t, Vector3::new(x, y, 1.), &linear)?;
        opacity.InsertKeyFrameWithEasingFunction(t, alpha, &linear)?;
    }
    visual.StartAnimation(h!("Scale"), &scale)?;
    visual.StartAnimation(h!("Opacity"), &opacity)
}

/// Live Alt+Tab pictures must be fully exposed from the first frame. The
/// caller sets the same central pivot as the DWM projection before entering.
pub(super) fn show_switcher(c: &Compositor, visual: &SpriteVisual, speed: f32) -> Result<()> {
    use crate::thumbnails::{SWITCHER_MS, switcher_scale};
    let scale = c.CreateVector3KeyFrameAnimation()?;
    scale.SetDuration(span(SWITCHER_MS, speed))?;
    let linear = c.CreateLinearEasingFunction()?;
    visual.SetOpacity(1.)?;
    for i in 0..=STEPS {
        let t = i as f32 / STEPS as f32;
        let (x, y) = switcher_scale(t);
        let value = Vector3::new(x, y, 1.);
        if i == 0 {
            visual.SetScale(value)?;
        }
        scale.InsertKeyFrameWithEasingFunction(t, value, &linear)?;
    }
    visual.StartAnimation(h!("Scale"), &scale)
}

pub(super) fn span(ms: f32, speed: f32) -> TimeSpan {
    TimeSpan {
        Duration: (ms * 10_000. / speed).round() as i64,
    }
}

pub(super) fn elapsed(span: TimeSpan) -> Duration {
    Duration::from_nanos(span.Duration as u64 * 100)
}

/// Hold the ends for reading. Alternate playback joins the hold at the end
/// of one leg to the hold at the start of the next.
fn title_timing(distance: f32, speed: f32) -> (TimeSpan, f32) {
    const HOLD_MS: f32 = 1200.;
    let duration = 2. * HOLD_MS + distance * 1000. / speed;
    (span(duration, 1.), HOLD_MS / duration)
}

/// One compositor clock in DIPs for every bar on the UI thread. The
/// outward and return strokes start together, even on different DPI screens.
/// No per-frame Rust timer, text measurement or texture upload is needed.
pub(super) struct TitleClock {
    state: CompositionPropertySet,
    speed: f32,
    distance: f32,
    restart: bool,
}

impl TitleClock {
    pub(super) fn new(c: &Compositor) -> Result<Self> {
        let state = c.CreatePropertySet()?;
        state.InsertScalar(h!("Travel"), 0.)?;
        state.InsertScalar(h!("Longest"), 0.)?;
        Ok(Self {
            state,
            speed: 0.,
            distance: 0.,
            restart: false,
        })
    }

    pub(super) fn bind(
        &mut self,
        line: &SpriteVisual,
        start: f32,
        scale: f32,
        distance: f32,
        speed: f32,
        changed: bool,
    ) -> Result<()> {
        // Each run is clamped separately, so short labels wait at either
        // endpoint without stretching their motion over a longer duration.
        let expression=line.Compositor()?.CreateExpressionAnimationWithExpression(h!(
            "originX - pixelScale * (Min(clock.Travel, extent) - Clamp(clock.Travel - clock.Longest, 0.0, extent))"
        ))?;
        expression.SetReferenceParameter(h!("clock"), &self.state)?;
        expression.SetScalarParameter(h!("originX"), start)?;
        expression.SetScalarParameter(h!("pixelScale"), scale)?;
        expression.SetScalarParameter(h!("extent"), distance)?;
        line.StartAnimation(h!("Offset.X"), &expression)?;
        self.restart |= changed || self.speed != speed;
        self.speed = speed;
        Ok(())
    }

    pub(super) fn sync(&mut self, distance: f32) -> Result<()> {
        if self.distance == distance && !self.restart {
            return Ok(());
        }
        self.state.StopAnimation(h!("Travel"))?;
        self.state.InsertScalar(h!("Travel"), 0.)?;
        self.state.InsertScalar(h!("Longest"), distance)?;
        if distance > 0. {
            let c = self.state.Compositor()?;
            let run = c.CreateScalarKeyFrameAnimation()?;
            let linear = c.CreateLinearEasingFunction()?;
            let (leg, hold) = title_timing(distance, self.speed);
            run.SetDuration(TimeSpan {
                Duration: leg.Duration * 2,
            })?;
            for (t, value) in title_cycle(distance, hold) {
                run.InsertKeyFrameWithEasingFunction(t, value, &linear)?;
            }
            run.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
            self.state.StartAnimation(h!("Travel"), &run)?;
        }
        self.distance = distance;
        self.restart = false;
        Ok(())
    }
}

fn title_cycle(distance: f32, hold: f32) -> [(f32, f32); 6] {
    let pad = hold * 0.5;
    [
        (0., 0.),
        (pad, 0.),
        (0.5 - pad, distance),
        (0.5 + pad, distance),
        (1. - pad, 2. * distance),
        (1., 2. * distance),
    ]
}

/// These visuals share the geometry and visibility of the island they belong to.
pub(super) fn owner(key: &str) -> &str {
    if key.starts_with("launcher:") || key.starts_with("marker:") {
        "bar:apps"
    } else if key.starts_with("equaliser:") {
        "bar:pill"
    } else {
        key
    }
}

pub(super) fn below_tray(model: &Model) -> bool {
    let key = model.key.as_str();
    matches!(model.effect, Effect::SampleWindow { .. })
        || key == "wallpaper"
        || key.starts_with("widget:")
        || key.starts_with("dock:")
        || key.starts_with("news:")
        || key.starts_with("handles:")
}

fn sample_origin(from: (f32, f32), r: Rect, scale: f32) -> Vector3 {
    Vector3::new(
        (from.0 - r.width * 0.5) * scale,
        (from.1 - r.height * 0.5) * scale,
        0.,
    )
}

fn sample_alpha(progress: f32) -> f32 {
    (2. * progress).clamp(0., 1.)
}

fn sample_appears(model: &Model, prior: Option<&Model>, reopening: bool) -> bool {
    reopening || prior.is_none_or(|p| model.revision != 0 && p.revision != model.revision)
}

/// Reuse one pair of timelines across a group's faces in a single render.
/// The sink curve is identical for all groups. StartAnimation snapshots
/// each visual's own delay, starting value and destination.
pub(super) struct WaveAnimation {
    arrival_distance: Option<f32>,
    movement: Vector3KeyFrameAnimation,
    opacity: ScalarKeyFrameAnimation,
    duration: TimeSpan,
    arrival: Option<(Wave, Vector3KeyFrameAnimation)>,
}

impl Layer {
    pub(super) fn update_ripples(
        &mut self,
        c: &Compositor,
        scale: f32,
        speed: f32,
        now: Instant,
        click: Option<Ripple>,
    ) -> Result<()> {
        // A rapid series of clicks may overlap. No new desktop timer is
        // needed to finish a fade. Reclaim transparent clips at the next update.
        const MAX_RIPPLES: usize = 8;
        // Switching motion speed can make a later ripple expire first.
        let children = self.viewport().Children()?;
        for i in (0..self.ripples.len()).rev() {
            if self.ripples[i].0 <= now {
                children.Remove(&self.ripples[i].1)?;
                self.ripples.remove(i);
            }
        }
        let Some(wave) = click else { return Ok(()) };
        if self.ripples.len() == MAX_RIPPLES
            && let Some((_, oldest)) = self.ripples.pop_front()
        {
            children.Remove(&oldest)?;
        }
        let r = wave.bounds;
        let size = Vector2::new(r.width * scale, r.height * scale);
        let mask = c.CreateSpriteVisual()?;
        mask.SetOpacity(0.)?;
        mask.SetSize(size)?;
        mask.SetOffset(Vector3::new(r.x * scale, r.y * scale, 0.))?;
        mask.SetClip(&rounded_clip(c, size, wave.corner * scale)?)?;
        let radius = wave.radius * scale;
        let diameter = Vector2::new(2. * radius, 2. * radius);
        let disk = c.CreateSpriteVisual()?;
        disk.SetSize(diameter)?;
        disk.SetOffset(Vector3::new(
            wave.center.0 * scale - radius,
            wave.center.1 * scale - radius,
            0.,
        ))?;
        disk.SetCenterPoint(Vector3::new(radius, radius, 0.))?;
        disk.SetClip(&rounded_clip(c, diameter, radius)?)?;
        let [_, red, green, blue] = wave.rgb.to_be_bytes();
        disk.SetBrush(&c.CreateColorBrushWithColor(windows::UI::Color {
            A: 255,
            R: red,
            G: green,
            B: blue,
        })?)?;
        mask.Children()?.InsertAtTop(&disk)?;

        let ease =
            c.CreateCubicBezierEasingFunction(Vector2::new(0., 0.), Vector2::new(0.58, 1.))?;
        let grow = c.CreateVector3KeyFrameAnimation()?;
        let fade = c.CreateScalarKeyFrameAnimation()?;
        let duration = span(420., speed);
        grow.SetDuration(duration)?;
        fade.SetDuration(duration)?;
        grow.InsertKeyFrame(0., zoom(0.))?;
        fade.InsertKeyFrame(0., 0.24)?;
        grow.InsertKeyFrameWithEasingFunction(1., zoom(1.), &ease)?;
        fade.InsertKeyFrameWithEasingFunction(1., 0., &ease)?;
        disk.StartAnimation(h!("Scale"), &grow)?;
        mask.StartAnimation(h!("Opacity"), &fade)?;
        children.InsertAtTop(&mask)?;
        self.ripples.push_back((now + elapsed(duration), mask));
        Ok(())
    }
}

impl Scene {
    /// Finish short-lived visuals on the compositor even if the next desktop
    /// tick comes substantially later than the end of the animation.
    pub(super) fn visible_until(&self, v: &SpriteVisual, duration: TimeSpan) -> Result<()> {
        let visible = self.renderer.compositor.CreateScalarKeyFrameAnimation()?;
        visible.SetDuration(duration)?;
        visible.InsertKeyFrame(0., 1.)?;
        visible.InsertKeyFrame(0.999, 1.)?;
        visible.InsertKeyFrame(1., 0.)?;
        v.StartAnimation(h!("Opacity"), &visible)
    }

    pub(super) fn flight(&self, layer: &Layer, from: Rect, to: Rect) -> Result<()> {
        let c = &self.renderer.compositor;
        let duration = span(560., self.curves.speed);
        let ease =
            c.CreateCubicBezierEasingFunction(Vector2::new(0.22, 0.85), Vector2::new(0.22, 1.))?;
        let position = |r: Rect| Vector3::new(r.x * self.scale, r.y * self.scale, 0.);
        let extent = |r: Rect| Vector2::new(r.width * self.scale, r.height * self.scale);
        let movement = c.CreateVector3KeyFrameAnimation()?;
        movement.SetDuration(duration)?;
        movement.InsertKeyFrame(0., position(from))?;
        movement.InsertKeyFrameWithEasingFunction(1., position(to), &ease)?;
        let size = c.CreateVector2KeyFrameAnimation()?;
        size.SetDuration(duration)?;
        size.InsertKeyFrame(0., extent(from))?;
        size.InsertKeyFrameWithEasingFunction(1., extent(to), &ease)?;

        // Resize the crop, preserving the image's aspect ratio all the way
        // from the wide editor to the square thumbnail (object-fit: cover).
        let brush = c.CreateSurfaceBrushWithSurface(layer.surface()?)?;
        brush.SetStretch(CompositionStretch::UniformToFill)?;
        brush.SetHorizontalAlignmentRatio(0.5)?;
        brush.SetVerticalAlignmentRatio(0.5)?;
        layer.face.SetBrush(&brush)?;
        layer.face.SetSize(Vector2::new(0., 0.))?;
        layer.face.SetRelativeSizeAdjustment(Vector2::new(1., 1.))?;
        let clip = c.CreateRoundedRectangleGeometry()?;
        clip.SetSize(extent(from))?;
        let radius = 14. * self.scale;
        clip.SetCornerRadius(Vector2::new(radius, radius))?;
        layer
            .face
            .SetClip(&c.CreateGeometricClipWithGeometry(&clip)?)?;
        clip.StartAnimation(h!("Size"), &size)?;
        layer.visual.StartAnimation(h!("Size"), &size)?;
        layer.visual.StartAnimation(h!("Offset"), &movement)?;
        self.visible_until(&layer.visual, duration)
    }

    pub(super) fn sample_window(
        &self,
        visual: &SpriteVisual,
        model: &Model,
        from: (f32, f32),
        prior: Option<&Model>,
        reopening: bool,
    ) -> Result<()> {
        let r = model.bounds;
        let dest = Vector3::new(r.x * self.scale, r.y * self.scale, 0.);
        if !sample_appears(model, prior, reopening) {
            // Moving the launcher cannot move an open example. A title drag
            // or maximise takes over immediately, even during its entrance.
            if prior.is_some_and(|old| old.bounds != r) {
                visual.StopAnimation(h!("Offset"))?;
                visual.SetOffset(dest)?;
            }
            return Ok(());
        }

        visual.SetCenterPoint(Vector3::new(
            r.width * self.scale * 0.5,
            r.height * self.scale * 0.5,
            0.,
        ))?;
        if !reopening {
            // The animated centre starts at the launcher's upper-left corner.
            visual.SetOffset(sample_origin(from, r, self.scale))?;
            visual.SetScale(zoom(0.2))?;
            visual.SetOpacity(0.)?;
        }
        // Starting a new timeline replaces an in-flight exit. In a reversal,
        // use the compositor's current values instead of jumping to an endpoint.
        let spring = &self.curves.expand;
        spring.SetVector3Parameter(h!("goal"), dest)?;
        visual.StartAnimation(h!("Offset"), spring)?;
        spring.SetVector3Parameter(h!("goal"), zoom(1.))?;
        visual.StartAnimation(h!("Scale"), spring)?;

        let fade = self.renderer.compositor.CreateScalarKeyFrameAnimation()?;
        let linear = self.renderer.compositor.CreateLinearEasingFunction()?;
        fade.SetDuration(spring.Duration()?)?;
        fade.SetScalarParameter(h!("goal"), 1.)?;
        let samples = PANEL.calm(self.curves.calm).samples();
        for (i, progress) in samples.into_iter().enumerate().skip(1) {
            let alpha = sample_alpha(progress);
            fade.InsertExpressionKeyFrameWithEasingFunction(
                i as f32 / STEPS as f32,
                &spring_step(alpha),
                &linear,
            )?;
            if alpha == 1. {
                break;
            }
        }
        fade.InsertKeyFrameWithEasingFunction(1., 1., &linear)?;
        visual.StartAnimation(h!("Opacity"), &fade)
    }

    pub(super) fn gesture(
        &self,
        layer: &Layer,
        m: &Model,
        prior: Option<&Model>,
        group: Option<Wave>,
    ) -> Result<()> {
        let v = &layer.visual;
        if m.dimmed != prior.is_some_and(|p| p.dimmed) {
            let opacity = if m.dimmed { 0.24 } else { 1. };
            if self.motion && m.wave.is_some() {
                let fade = &self.curves.highlight;
                fade.SetScalarParameter(h!("goal"), opacity)?;
                v.StartAnimation(h!("Opacity"), fade)?;
            } else {
                v.SetOpacity(opacity)?;
            }
        }
        if self.motion
            && m.drop_id != 0
            && prior.is_some_and(|old| old.drop_id != m.drop_id)
            && !(m.key.starts_with("dock:") && matches!(m.effect, Effect::Fixed))
        {
            let target = if let Some(wave) = group {
                // A group drop scales every sublayer around the same island centre.
                layer.host.SetCenterPoint(Vector3::new(
                    wave.centre.0 * self.scale,
                    wave.centre.1 * self.scale,
                    0.,
                ))?;
                &layer.host
            } else {
                v
            };
            target.StopAnimation(h!("Scale"))?;
            target.SetScale(zoom(0.92))?;
            self.curves
                .swing
                .SetVector3Parameter(h!("goal"), zoom(1.))?;
            target.StartAnimation(h!("Scale"), &self.curves.swing)?;
        }
        Ok(())
    }

    pub(super) fn fade_visibility(&self, v: &SpriteVisual, open: bool) -> Result<()> {
        let fade = &self.curves.highlight;
        fade.SetScalarParameter(h!("goal"), f32::from(open))?;
        v.StartAnimation(h!("Opacity"), fade)
    }

    pub(super) fn pulse(&self, face: &SpriteVisual, index: u8) -> Result<()> {
        let size = face.Size()?;
        face.SetCenterPoint(Vector3::new(size.X * 0.5, size.Y * 0.5, 0.))?;
        let pulse = self.renderer.compositor.CreateVector3KeyFrameAnimation()?;
        let ease = self
            .renderer
            .compositor
            .CreateCubicBezierEasingFunction(Vector2::new(0.42, 0.), Vector2::new(0.58, 1.))?;
        for (at, y) in [(0., 0.17), (0.47, 0.49), (0.73, 0.96), (1., 0.34)] {
            pulse.InsertKeyFrameWithEasingFunction(at, Vector3::new(1., y, 1.), &ease)?;
        }
        let leg = 530 + 61 * i64::from(index);
        pulse.SetDuration(millis(leg))?;
        pulse.SetDirection(AnimationDirection::Alternate)?;
        pulse.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        face.StartAnimation(h!("Scale"), &pulse)?;
        if let Ok(controller) = face.TryGetAnimationController(h!("Scale")) {
            controller.SetProgress(190. * f32::from(index) / leg as f32)?;
        }
        Ok(())
    }

    pub(super) fn companion_duration(&self) -> TimeSpan {
        span(150., self.curves.speed)
    }

    pub(super) fn companion(&self, v: &SpriteVisual, open: bool) -> Result<()> {
        let c = &self.renderer.compositor;
        let ease =
            c.CreateCubicBezierEasingFunction(Vector2::new(0.25, 0.1), Vector2::new(0.25, 1.))?;
        let smooth =
            c.CreateCubicBezierEasingFunction(Vector2::new(0.16, 0.8), Vector2::new(0.2, 1.))?;
        let fade = c.CreateScalarKeyFrameAnimation()?;
        fade.SetDuration(span(140., self.curves.speed))?;
        fade.InsertKeyFrameWithEasingFunction(1., f32::from(open), &ease)?;
        let scale = c.CreateVector3KeyFrameAnimation()?;
        scale.SetDuration(self.companion_duration())?;
        scale.InsertKeyFrameWithEasingFunction(1., zoom(if open { 1. } else { 0.95 }), &smooth)?;
        v.StartAnimation(h!("Opacity"), &fade)?;
        v.StartAnimation(h!("Scale"), &scale)
    }

    /// Draw once. Taskbar titles follow the shared clock and open panels
    /// keep their own reading cadence.
    pub(super) fn marquee(
        &self,
        parent: &SpriteVisual,
        title: &glass_ui::view::Title,
        bar: bool,
        restart: bool,
    ) -> Result<f32> {
        use glass_ui::view::{Draw, Paint};
        let c = &self.renderer.compositor;
        let crop = title.crop;
        let bounds = title.bounds;
        let width = self.renderer.painter.title_width(title)?.clamp(1., 4096.);
        let excess = ((width - bounds.width) * self.scale).round().max(0.);
        let whole = Rect::new(0., 0., width, bounds.height);
        let line = Layer::new(
            c,
            &self.renderer.painter,
            whole,
            self.scale,
            false,
            Effect::Fixed,
            false,
        )?;
        let label = Draw {
            rect: whole,
            clip: None,
            paint: Paint::Text {
                value: title.text.clone(),
                size: title.size,
                rgb: title.rgb,
                bold: title.bold,
                center: false,
                icon: false,
            },
        };
        self.renderer
            .painter
            .paint(line.surface()?, self.scale, |canvas| canvas.draw(&[label]))?;
        let viewport = c.CreateContainerVisual()?;
        viewport.SetOffset(Vector3::new(
            (crop.x * self.scale).round(),
            (crop.y * self.scale).round(),
            0.,
        ))?;
        viewport.SetSize(Vector2::new(
            crop.width * self.scale,
            crop.height * self.scale,
        ))?;
        viewport.SetClip(&c.CreateInsetClip()?)?;
        let offset = |x: f32| {
            Vector3::new(
                ((bounds.x - crop.x) * self.scale).round() - x,
                ((bounds.y - crop.y) * self.scale).round(),
                0.,
            )
        };
        line.visual.SetOffset(offset(0.))?;
        let distance = excess / self.scale;
        if bar && excess > 0. {
            let mut clock = self.renderer.titles.borrow_mut();
            if clock.is_none() {
                *clock = Some(TitleClock::new(c)?);
            }
            if let Some(clock) = clock.as_mut() {
                clock.bind(
                    &line.visual,
                    offset(0.).X,
                    self.scale,
                    distance,
                    title.speed,
                    restart,
                )?;
            }
        } else if excess > 0. {
            let crawl = c.CreateVector3KeyFrameAnimation()?;
            let linear = c.CreateLinearEasingFunction()?;
            let (leg, hold) = title_timing(distance, title.speed);
            for (at, x) in [(0., 0.), (hold, 0.), (1. - hold, excess), (1., excess)] {
                crawl.InsertKeyFrameWithEasingFunction(at, offset(x), &linear)?;
            }
            crawl.SetDuration(leg)?;
            crawl.SetDirection(AnimationDirection::Alternate)?;
            crawl.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
            line.visual.StartAnimation(h!("Offset"), &crawl)?;
        }
        viewport.Children()?.InsertAtTop(&line.visual)?;
        parent.Children()?.InsertAtTop(&viewport)?;
        Ok(if bar { distance } else { 0. })
    }

    /// Use an outer transform for arrival. Pointer feedback and icon motion
    /// can change without replacing these group keyframes.
    pub(super) fn wave(
        &self,
        layer: &Layer,
        wave: Wave,
        show: bool,
        fresh: bool,
        timeline: &mut Option<WaveAnimation>,
    ) -> Result<Duration> {
        let host = &layer.host;
        let c = &self.renderer.compositor;
        let speed = self.curves.speed;
        let delay = span(wave.delay(show), speed);
        let arrival_distance = show.then_some(wave.distance);
        let animation = if let Some(current) = timeline.as_ref()
            && current.arrival_distance == arrival_distance
            && current.arrival.as_ref().map(|(w, _)| *w) == fresh.then_some(wave)
        {
            current
        } else {
            let curve = wave.spring(show).calm(self.curves.calm);
            let duration = span(curve.duration().as_secs_f32() * 1000., speed);
            let opacity = c.CreateScalarKeyFrameAnimation()?;
            let linear = c.CreateLinearEasingFunction()?;
            opacity.SetDuration(duration)?;
            // New visuals have a known start. Bake the same 54 spring samples
            // directly, avoiding per-visual expression parsing on the first draw.
            // Reversals still start from the compositor's in-flight values.
            let (movement, arrival) = if fresh {
                let movement = c.CreateVector3KeyFrameAnimation()?;
                let scale = c.CreateVector3KeyFrameAnimation()?;
                movement.SetDuration(duration)?;
                scale.SetDuration(duration)?;
                for (i, t) in curve.samples().into_iter().enumerate().skip(1) {
                    let at = i as f32 / STEPS as f32;
                    let (x, y, factor, alpha) = wave.frame(true, t);
                    let offset = Vector3::new(x * self.scale, y * self.scale, 0.);
                    movement.InsertKeyFrameWithEasingFunction(at, offset, &linear)?;
                    scale.InsertKeyFrameWithEasingFunction(at, zoom(factor), &linear)?;
                    opacity.InsertKeyFrameWithEasingFunction(at, alpha, &linear)?;
                }
                (movement, Some((wave, scale)))
            } else {
                opacity.SetScalarParameter(h!("goal"), f32::from(show))?;
                for (i, t) in curve.samples().into_iter().enumerate().skip(1) {
                    opacity.InsertExpressionKeyFrameWithEasingFunction(
                        i as f32 / STEPS as f32,
                        &spring_step(t.clamp(0., 1.)),
                        &linear,
                    )?;
                }
                (spring(c, curve, speed)?, None)
            };
            timeline.insert(WaveAnimation {
                arrival_distance,
                movement,
                opacity,
                duration,
                arrival,
            })
        };
        animation.movement.SetDelayTime(delay)?;
        animation.opacity.SetDelayTime(delay)?;
        host.SetCenterPoint(Vector3::new(
            wave.centre.0 * self.scale,
            wave.centre.1 * self.scale,
            0.,
        ))?;
        let offset = |x, y| Vector3::new(x * self.scale, y * self.scale, 0.);
        if let Some((_, scale)) = &animation.arrival {
            let (x, y, factor, alpha) = wave.frame(show, 0.);
            host.SetOffset(offset(x, y))?;
            host.SetScale(zoom(factor))?;
            host.SetOpacity(alpha)?;
            scale.SetDelayTime(delay)?;
            host.StartAnimation(h!("Scale"), scale)?;
        } else {
            let (x, y, factor, _) = wave.frame(show, 1.);
            animation
                .movement
                .SetVector3Parameter(h!("goal"), zoom(factor))?;
            host.StartAnimation(h!("Scale"), &animation.movement)?;
            animation
                .movement
                .SetVector3Parameter(h!("goal"), offset(x, y))?;
        }
        host.StartAnimation(h!("Offset"), &animation.movement)?;
        host.StartAnimation(h!("Opacity"), &animation.opacity)?;
        Ok(elapsed(animation.duration) + elapsed(delay))
    }

    pub(super) fn rise(&self, layer: &Layer, wave: Wave, r: Rect) -> Result<()> {
        let centre = wave.edge.axes(r.x + r.width * 0.5, r.y + r.height * 0.5).0;
        let distance = (wave.origin - centre).abs();
        let delay = wave.delay(true) + (distance * 0.275).min(120.);
        let curve = arrival(distance, 400.).calm(self.curves.calm);
        // An early click can hop while the icon is still rising.
        self.slide(&layer.face, curve, delay, wave.edge.offset(0., 20.))
    }

    fn slide(&self, v: &SpriteVisual, curve: Spring, delay: f32, start: (f32, f32)) -> Result<()> {
        let a = self.renderer.compositor.CreateVector3KeyFrameAnimation()?;
        let linear = self.renderer.compositor.CreateLinearEasingFunction()?;
        a.SetDelayTime(span(delay, self.curves.speed))?;
        a.SetDuration(span(
            curve.duration().as_secs_f32() * 1000.,
            self.curves.speed,
        ))?;
        let offset = |p: f32| {
            let scale = (1. - p) * self.scale;
            Vector3::new(start.0 * scale, start.1 * scale, 0.)
        };
        v.SetOffset(offset(0.))?;
        for (i, t) in curve.samples().into_iter().enumerate() {
            a.InsertKeyFrameWithEasingFunction(i as f32 / STEPS as f32, offset(t), &linear)?;
        }
        v.StartAnimation(h!("Offset"), &a)
    }

    pub(super) fn hop(&self, v: &SpriteVisual, mode: Hop, edge: BarEdge) -> Result<()> {
        if self.curves.calm {
            return Ok(());
        }
        if mode == Hop::Minimize {
            v.StopAnimation(h!("Scale"))?;
            v.SetScale(zoom(1.))?;
            return self.slide(v, BOUNCE, 0., edge.offset(0., 7.));
        }
        let height: f32 = if matches!(mode, Hop::Launch | Hop::Opened) {
            15.
        } else {
            6.
        };
        let duration = span(520. * (height / 15.).sqrt(), self.curves.speed);
        let c = &self.renderer.compositor;
        let up =
            c.CreateCubicBezierEasingFunction(Vector2::new(0.2, 0.75), Vector2::new(0.45, 1.))?;
        let down =
            c.CreateCubicBezierEasingFunction(Vector2::new(0.55, 0.), Vector2::new(0.8, 0.25))?;
        let movement = c.CreateVector3KeyFrameAnimation()?;
        let scale = c.CreateVector3KeyFrameAnimation()?;
        movement.SetDuration(duration)?;
        scale.SetDuration(duration)?;
        for (i, (at, p, x, y)) in HOP_POSES.into_iter().enumerate() {
            let ease = if matches!(i, 2 | 4) { &up } else { &down };
            let (dx, dy) = edge.offset(0., -p * height * self.scale);
            movement.InsertKeyFrameWithEasingFunction(at, Vector3::new(dx, dy, 0.), ease)?;
            let (x, y) = edge.axes(x, y);
            scale.InsertKeyFrameWithEasingFunction(at, Vector3::new(x, y, 1.), ease)?;
        }
        v.StartAnimation(h!("Offset"), &movement)?;
        v.StartAnimation(h!("Scale"), &scale)
    }

    pub(super) fn rotate_start(&self, v: &SpriteVisual, open: bool) -> Result<()> {
        let curve = if open { START_OPEN } else { RETREAT }.calm(self.curves.calm);
        let a = self.renderer.compositor.CreateScalarKeyFrameAnimation()?;
        a.SetDuration(span(
            curve.duration().as_secs_f32() * 1000.,
            self.curves.speed,
        ))?;
        let linear = self.renderer.compositor.CreateLinearEasingFunction()?;
        a.SetScalarParameter(h!("goal"), if open { 90. } else { 0. })?;
        for (i, t) in curve.samples().into_iter().enumerate().skip(1) {
            a.InsertExpressionKeyFrameWithEasingFunction(
                i as f32 / STEPS as f32,
                &spring_step(t),
                &linear,
            )?;
        }
        v.StartAnimation(h!("RotationAngleInDegrees"), &a)
    }

    pub(super) fn page(&self, v: &SpriteVisual, key: &str, reversing: bool) -> Result<()> {
        let c = &self.renderer.compositor;
        let opacity = c.CreateScalarKeyFrameAnimation()?;
        let translate = c.CreateVector3KeyFrameAnimation()?;
        let (wait, fade, offset, alpha) = match key {
            "panel:start" => (0., 75., 2., 0.3),
            "bar:pill" => (0., 150., 4., 0.),
            _ => (30., 150., 5., 0.),
        };
        let delay = span(if reversing { 0. } else { wait }, self.curves.speed);
        let duration = span(fade, self.curves.speed);
        opacity.SetDelayTime(delay)?;
        opacity.SetDuration(duration)?;
        translate.SetDelayTime(delay)?;
        translate.SetDuration(duration)?;
        let linear = c.CreateLinearEasingFunction()?;
        opacity.InsertKeyFrameWithEasingFunction(1., 1., &linear)?;
        translate.InsertKeyFrameWithEasingFunction(1., Vector3::new(0., 0., 0.), &linear)?;
        if !reversing {
            v.StopAnimation(h!("Opacity"))?;
            v.StopAnimation(h!("Offset"))?;
            v.SetOpacity(alpha)?;
            v.SetOffset(Vector3::new(0., offset * self.scale, 0.))?;
        }
        v.StartAnimation(h!("Opacity"), &opacity)?;
        v.StartAnimation(h!("Offset"), &translate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_opening_uses_owner_edges_without_changing_the_underlying_effect() {
        let mut view = View::new(1024., 768., (175., 90.), true);
        let bounds = Rect::new(100., 100., 300., 400.);
        let popup = Effect::Popup {
            quick: true,
            pivot: 0.5,
        };
        for (key, effect, expected) in [
            ("menu", popup, Some((0.25, 0.))),
            ("tip:hint:mute", popup, Some((0.25, 0.))),
            ("widget:tip", popup, Some((0.25, 0.))),
            ("panel:widget:news", popup, Some((0.5, 0.5))),
            ("notice", popup, Some((0.5, 0.5))),
            (
                "volume-popup",
                Effect::Companion { pivot: 1. },
                Some((0.5, 1.)),
            ),
            (
                "panel:overflow",
                Effect::Preview {
                    pivot_x: 0.8,
                    pivot_y: 1.25,
                    focus: None,
                    card_span: [0., 0.],
                },
                Some((0.8, 1.25)),
            ),
            ("panel:switch", popup, None),
            ("news:section:0", popup, None),
            ("bar:apps", Effect::Fixed, None),
        ] {
            view.layer(key, bounds);
            view.effect(effect);
            let layer = view.layers.last().unwrap();
            assert_eq!(popout_pivot(layer, view.cursor, true), expected, "{key}");
            assert_eq!(popout_pivot(layer, view.cursor, false), None);
        }
        for (x, y, expected) in [
            (155., 100., (0.25, 0.)),
            (305., 460., (0.75, 1.)),
            (400., 460., (1., 1.)),
        ] {
            let anchor = Rect::new(x, y, 40., 40.);
            view.layer("panel:start", bounds);
            view.effect(Effect::Attached { anchor });
            let pivot = popout_pivot(view.layers.last().unwrap(), view.cursor, true);
            assert_eq!(pivot, Some(expected));
            view.layer("tip:7", bounds);
            view.preview_motion(bounds, anchor);
            assert_eq!(
                pivot,
                popout_pivot(view.layers.last().unwrap(), view.cursor, true)
            );
        }
    }

    #[test]
    fn numeric_arrivals_match_the_original_goal_expressions() {
        let r = glass_ui::interaction::Rect {
            x: 160.,
            y: 0.,
            width: 220.,
            height: 44.,
        };
        for x in [-1200., 100., 280., 630., 2000.] {
            for top in [false, true] {
                let wave = Wave::new(x, r, (0., 1400.), top);
                let (dx, dy, start, _) = wave.frame(true, 0.);
                for calm in [false, true] {
                    for t in wave.spring(true).calm(calm).samples() {
                        let (x, y, scale, alpha) = wave.frame(true, t);
                        assert!((x - (dx - dx * t)).abs() < 0.0001);
                        assert!((y - (dy - dy * t)).abs() < 0.0001);
                        assert!((scale - (start + (1. - start) * t)).abs() < 0.00001);
                        assert!((alpha - t.clamp(0., 1.)).abs() < 0.00001);
                    }
                }
            }
        }
    }

    #[test]
    fn unequal_pills_wait_at_both_ends_and_restart_in_lockstep() {
        for speed in [10., 24., 60.] {
            let longest = 300.;
            let (leg, hold) = title_timing(longest, speed);
            let keys = title_cycle(longest, hold);
            let cycle = elapsed(leg).as_secs_f32() * 2.;
            let offset = |length: f32, seconds: f32| {
                let t = (seconds / cycle).fract();
                let pair = keys.windows(2).find(|p| t <= p[1].0).unwrap();
                let [(start, a), (end, b)] = [pair[0], pair[1]];
                let travel = a + (b - a) * (t - start) / (end - start);
                travel.min(length) - (travel - longest).clamp(0., length)
            };
            for (dt, short, long) in [
                (0., 0., 0.),
                (24., 24., 24.),
                (200., 60., 200.),
                (300., 60., 300.),
            ] {
                let time = 1.2 + dt / speed;
                for (len, forward) in [(60., short), (300., long)] {
                    assert!((offset(len, time) - forward).abs() < 0.001);
                    assert!((offset(len, cycle * 0.5 + time) - (len - forward)).abs() < 0.001);
                    assert!(offset(len, cycle).abs() < 0.001);
                }
            }
        }
    }

    #[test]
    fn title_travel_speed_does_not_depend_on_length_or_other_animations() {
        for speed in [10., 24., 60.] {
            for distance in [1., 72., 540., 4032.] {
                let (leg, hold) = title_timing(distance, speed);
                let seconds = elapsed(leg).as_secs_f32();
                assert!((seconds * hold - 1.2).abs() < 0.001);
                let moving = seconds * (1. - 2. * hold);
                assert!((distance / moving - speed).abs() < 0.01);
            }
        }
    }

    #[test]
    fn speed_changes_scripted_durations_including_ripples_and_delays() {
        assert_eq!(elapsed(span(420., 1.4)), Duration::from_millis(300));
        assert_eq!(elapsed(span(560., 1.4)), Duration::from_millis(400));
        assert_eq!(elapsed(span(84., 1.4)), Duration::from_millis(60));
        assert_eq!(elapsed(span(112., 1.)), Duration::from_millis(112));
        assert_eq!(elapsed(span(30., 0.72)).as_micros(), 41_666);
        assert_eq!(elapsed(span(150., 0.72)).as_micros(), 208_333);
    }

    #[test]
    fn overflow_fades_only_at_the_shared_dock_edge_and_releases_on_drag() {
        let mut view = View::new(390., 650., (-1., -1.), true);
        view.layer("launcher:1", Rect::new(152., 20., 28., 28.));
        let mut icon = view.layers.pop().unwrap();
        icon.fade_right = Some((180., 200.));
        assert_eq!(local_fade(&icon), None);
        icon.bounds.x += 18.;
        assert_eq!(local_fade(&icon), Some((10., 30.)));
        icon.bounds.x += 22.;
        assert_eq!(local_fade(&icon), Some((-12., 8.)));
        icon.effect = Effect::Ghost { tilt: 0. };
        assert_eq!(local_fade(&icon), None);
        icon.effect = Effect::Fixed;
        icon.fade_right = None;
        assert_eq!(local_fade(&icon), None);
    }

    #[test]
    fn island_members_follow_their_owner_without_replaying_identical_frames() {
        assert_eq!(owner("marker:7"), "bar:apps");
        assert_eq!(owner("launcher:0"), "bar:apps");
        assert_eq!(owner("equaliser:4"), "bar:pill");
        assert_eq!(owner("bar:status"), "bar:status");
        let mut view = View::new(900., 650., (-1., -1.), true);
        view.layer("shot-flight", Rect::new(20., 30., 500., 400.));
        view.effect(Effect::Flight {
            to: Rect::new(60., 590., 28., 28.),
        });
        let mut before = view.layers.pop().unwrap();
        for (key, effect, replay) in [
            ("shot-flight", before.effect, true),
            (
                "notice",
                Effect::Popup {
                    quick: false,
                    pivot: 0.5,
                },
                true,
            ),
            (
                "panel:home",
                Effect::Popup {
                    quick: false,
                    pivot: 0.5,
                },
                false,
            ),
            ("switch:selection", Effect::Selection, true),
        ] {
            before.key = key.into();
            before.effect = effect;
            let mut after = before.clone();
            assert!(!animate_change(&before, &after));
            after.revision += 1;
            assert_eq!(animate_change(&before, &after), replay);
            assert!(!move_selection(&before, &after));
            after.bounds.x += 0.4;
            assert!(!move_selection(&before, &after));
            after.bounds.x += 0.2;
            assert!(move_selection(&before, &after));
        }
    }

    #[test]
    fn sample_uses_icon_corner_and_full_alpha_after_half_spring_progress() {
        let r = Rect::new(150., 75., 640., 436.);
        assert_eq!(
            sample_origin((110., 510.), r, 1.5),
            Vector3::new(-315., 438., 0.)
        );
        assert_eq!(sample_alpha(0.), 0.);
        assert_eq!(sample_alpha(0.25), 0.5);
        for calm in [false, true] {
            let samples = PANEL.calm(calm).samples();
            let first = samples.iter().position(|p| *p >= 0.5).unwrap();
            assert!(samples[first..].iter().all(|p| sample_alpha(*p) == 1.));
        }
    }

    #[test]
    fn sample_replays_only_on_show_reopen_or_activation() {
        let mut view = View::new(900., 650., (-1., -1.), true);
        view.layer("sample:one", Rect::new(30., 50., 640., 436.));
        view.effect(Effect::SampleWindow { from: (110., 510.) });
        let mut before = view.layers.pop().unwrap();
        before.revision = 1;
        let mut next = before.clone();
        assert!(sample_appears(&next, None, false));
        next.bounds.x += 25.;
        next.bounds.width += 20.;
        next.effect = Effect::SampleWindow { from: (61., 60.) };
        assert!(!sample_appears(&next, Some(&before), false));
        assert!(sample_appears(&next, Some(&before), true));
        next.revision += 1;
        assert!(sample_appears(&next, Some(&before), false));
        assert!(below_tray(&next));
        next.effect = Effect::Fixed;
        for (key, below) in [
            ("widget:clock", true),
            ("dock:add-button", true),
            ("news:section:14", true),
            ("news:footer", true),
            ("examples:tray", false),
            ("bar:apps", false),
            ("panel:home", false),
        ] {
            next.key = key.into();
            assert_eq!(below_tray(&next), below);
        }
    }
}
