//! Animate the backing and clip. The page stays at its final pixel density.
use super::*;
use glass_ui::view::{Afterglow, Draw, Paint};
use windows::UI::Color;

pub(super) fn supported(m: &Model) -> bool {
    match m.effect {
        Effect::Attached { .. } => true,
        Effect::Popup { .. } => m.key.starts_with("panel:"),
        Effect::Pill { .. } => m.key.starts_with("bar:"),
        _ => false,
    }
}

pub(super) fn color(rgb: u32, alpha: f32) -> Color {
    let [_, r, g, b] = rgb.to_be_bytes();
    Color {
        A: (alpha * 255.).round() as u8,
        R: r,
        G: g,
        B: b,
    }
}

fn packed(c: Color) -> u32 {
    u32::from_be_bytes([0, c.R, c.G, c.B])
}

fn gradient(c: &Compositor, spec: afterglow::Gradient) -> Result<CompositionLinearGradientBrush> {
    let brush = c.CreateLinearGradientBrush()?;
    brush.SetStartPoint(Vector2::new(spec.start_x, 0.))?;
    brush.SetEndPoint(Vector2::new(spec.end_x, 1.))?;
    let stops = brush.ColorStops()?;
    for (offset, rgb, alpha) in spec.stops {
        stops.Append(&c.CreateColorGradientStopWithOffsetAndColor(offset, color(rgb, alpha))?)?;
    }
    Ok(brush)
}

// Let the live image show through the switcher. The lower edge carries a
// little more tint, tapering with low opacity to avoid a solid-looking band.
fn switcher_bottom(fill: Color, light: bool) -> Color {
    let (depth, extra) = if light { (0.96, 15.) } else { (0.8, 20.) };
    let channel = |value: u8| (f32::from(value) * depth).round() as u8;
    let strength = (f32::from(fill.A) / 85.).min(1.);
    Color {
        A: fill
            .A
            .saturating_add((extra * strength).round() as u8)
            .min(247)
            .max(fill.A),
        R: channel(fill.R),
        G: channel(fill.G),
        B: channel(fill.B),
    }
}

/// A uniform dimmer needs a color brush, even on a full 4K desktop.
pub(super) fn shade(m: &Model, scale: f32) -> Option<Color> {
    let [
        Draw {
            rect,
            paint: Paint::Fill(0., rgb, alpha),
            clip: None,
        },
    ] = m.items.as_slice()
    else {
        return None;
    };
    let strip = m.key == "taskbar-glass"
        && m.effect == Effect::Fixed
        && (rect.width * scale).fract() == 0.
        && (rect.height * scale).fract() == 0.;
    ((m.effect == Effect::Shade || strip)
        && m.fade_right.is_none()
        && *rect == Rect::new(0., 0., m.bounds.width, m.bounds.height))
    .then(|| color(*rgb, *alpha))
}

// The frame owns the glass plate, while each icon has its own visual.
// A transparent launcher or tint-free strip has no face pixels to rasterise.
pub(super) fn empty_face(m: &Model) -> bool {
    m.fade_right.is_none()
        && m.titles.is_empty()
        && match m.key.as_str() {
            "bar:apps" if supported(m) => {
                m.items.is_empty() || (m.items.len() == 2 && glass(m).is_some())
            }
            "taskbar-glass" if m.effect == Effect::Fixed => m.items.is_empty(),
            _ => false,
        }
}

/// Only the full-layer glass pair belongs to the frame. At zero opacity
/// neither command exists, and the first item may be part of the player.
fn glass(m: &Model) -> Option<(Color, Color, f32)> {
    let [
        Draw {
            rect,
            paint: Paint::Fill(_, rgb, alpha),
            ..
        },
        Draw {
            rect: edge,
            paint: Paint::Rim(_, rim, opacity, line),
            ..
        },
        ..,
    ] = &m.items[..]
    else {
        return None;
    };
    (*rect == Rect::new(0., 0., m.bounds.width, m.bounds.height)
        && (edge.x - 0.5).abs() < 0.01
        && (edge.y - 0.5).abs() < 0.01
        && edge.width == rect.width - 1.
        && edge.height == rect.height - 1.)
        .then(|| (color(*rgb, *alpha), color(*rim, *opacity), *line))
}

fn profile(r: Rect, radius: f32, scale: f32) -> Vector3 {
    Vector3::new(r.width * scale, r.height * scale, radius.max(0.) * scale)
}

fn goal(m: &Model, scale: f32) -> Vector3 {
    let radius = if matches!(m.effect, Effect::Attached { .. }) {
        24.
    } else {
        m.radius
    };
    profile(m.bounds, radius, scale)
}

fn alignment(m: &Model) -> Vector2 {
    match m.effect {
        Effect::Attached { anchor }
            if anchor.y + anchor.height * 0.5 > m.bounds.y + m.bounds.height * 0.5 =>
        {
            Vector2::new(0., 1.)
        }
        Effect::Pill { .. } => Vector2::new(0.5, 0.5),
        _ => Vector2::new(0., 0.),
    }
}

// The animated viewport has fractional dimensions. Its face is backed by a
// whole-pixel texture. At rest both anchors must describe the same distance.
fn texture_anchor(alignment: Vector2, extent: Vector3) -> Vector2 {
    let ratio = |n: f32| n.max(1.) / n.ceil().max(1.);
    Vector2::new(alignment.X * ratio(extent.X), alignment.Y * ratio(extent.Y))
}

#[derive(Debug, PartialEq)]
enum Resize {
    Expand,
    Follow,
    Retreat,
}

fn extent_delta(current: &Model, previous: &Model) -> f32 {
    let width = current.bounds.width - previous.bounds.width;
    let height = current.bounds.height - previous.bounds.height;
    if height.abs() > width.abs() {
        height
    } else {
        width
    }
}

fn resize(
    effect: Effect,
    delta: f32,
    opening: bool,
    panel_open: bool,
    motion: bool,
) -> Option<Resize> {
    if !motion {
        return None;
    }
    match effect {
        Effect::Attached { .. } if opening => Some(Resize::Expand),
        Effect::Attached { .. } if delta.abs() > 3. => Some(Resize::Follow),
        Effect::Pill { .. } if !panel_open && delta.abs() > 2. => Some(if delta > 0. {
            Resize::Expand
        } else {
            Resize::Retreat
        }),
        _ => None,
    }
}

pub(super) struct Frame {
    pub viewport: SpriteVisual,
    profile: Option<CompositionPropertySet>,
    initial: Vector3,
    geometry: CompositionRoundedRectangleGeometry,
    plate: ShapeVisual,
    shape: CompositionSpriteShape,
}

fn fixed_radius(extent: Vector3) -> f32 {
    extent.Z.min(extent.X.min(extent.Y) * 0.5).max(0.)
}

fn fixed_falloff(extent: Vector3) -> f32 {
    (extent.Z.min(extent.X * 0.5) / extent.Y.max(1.)).clamp(0., 0.5)
}

impl Frame {
    pub fn new(c: &Compositor, layer: &Layer, m: &Model, scale: f32, motion: bool) -> Result<Self> {
        let extent = if let Effect::Attached { anchor } = m.effect
            && motion
        {
            layer
                .visual
                .SetOffset(pixel_origin(anchor.x, anchor.y, scale))?;
            profile(anchor, m.radius, scale)
        } else {
            goal(m, scale)
        };
        let geometry = c.CreateRoundedRectangleGeometry()?;
        let viewport = c.CreateSpriteVisual()?;
        viewport.SetRelativeSizeAdjustment(Vector2::new(1., 1.))?;
        viewport.SetClip(&c.CreateGeometricClipWithGeometry(&geometry)?)?;
        let shape = c.CreateSpriteShapeWithGeometry(&geometry)?;
        let plate = c.CreateShapeVisual()?;
        plate.SetRelativeSizeAdjustment(Vector2::new(1., 1.))?;
        plate.Shapes()?.Append(&shape)?;
        layer.visual.Children()?.Remove(&layer.content)?;
        viewport.Children()?.InsertAtTop(&plate)?;
        viewport.Children()?.InsertAtTop(&layer.content)?;
        layer.visual.Children()?.InsertAtTop(&viewport)?;
        let mut frame = Self {
            viewport,
            profile: None,
            initial: extent,
            geometry,
            plate,
            shape,
        };
        if matches!(m.effect, Effect::Pill { .. }) {
            let size = Vector2::new(extent.X.max(1.), extent.Y.max(1.));
            let radius = fixed_radius(extent);
            layer.visual.SetSize(size)?;
            frame.geometry.SetSize(size)?;
            frame
                .geometry
                .SetCornerRadius(Vector2::new(radius, radius))?;
        } else {
            frame.bind(c, &layer.visual)?;
        }
        Ok(frame)
    }

    // Constant pills don't need eight running expressions. On the first
    // resize bind from the exact resting extent. Keep these bindings for
    // later reversals so the next spring always starts where the last left off.
    fn bind(&mut self, c: &Compositor, visual: &SpriteVisual) -> Result<()> {
        let profile = c.CreatePropertySet()?;
        profile.InsertVector3(h!("extent"), self.initial)?;
        let size = c.CreateExpressionAnimationWithExpression(h!(
            "Vector2(Max(1.0, layout.extent.X), Max(1.0, layout.extent.Y))"
        ))?;
        size.SetReferenceParameter(h!("layout"), &profile)?;
        visual.StartAnimation(h!("Size"), &size)?;
        self.geometry.StartAnimation(h!("Size"), &size)?;
        let radius = c.CreateExpressionAnimationWithExpression(h!(
            "Vector2(1.0, 1.0) * Max(0.0, Min(layout.extent.Z, Min(layout.extent.X, layout.extent.Y) * 0.5))"
        ))?;
        radius.SetReferenceParameter(h!("layout"), &profile)?;
        self.geometry.StartAnimation(h!("CornerRadius"), &radius)?;
        self.profile = Some(profile);
        Ok(())
    }

    pub fn prepare_resize(
        &mut self,
        c: &Compositor,
        visual: &SpriteVisual,
        shadows: Option<&Shadows>,
        m: &Model,
        scale: f32,
    ) -> Result<bool> {
        if self.profile.is_some() || self.initial == goal(m, scale) {
            return Ok(false);
        }
        self.bind(c, visual)?;
        if let Some(shadows) = shadows {
            self.animate_corners(c, &shadows.mask)?;
        }
        Ok(true)
    }

    pub fn style(
        &self,
        c: &Compositor,
        m: &Model,
        prior: Option<&Model>,
        scale: f32,
    ) -> Result<usize> {
        let Some((fill, rim, width)) = glass(m) else {
            self.plate.SetOpacity(0.)?;
            return Ok(0);
        };
        if prior.is_some_and(|p| {
            p.afterglow == m.afterglow
                && (m.afterglow != Some(Afterglow::Pill) || p.bounds.height == m.bounds.height)
                && glass(p) == Some((fill, rim, width))
        }) {
            return Ok(2);
        }
        self.plate.SetOpacity(1.)?;
        if m.afterglow == Some(Afterglow::Pane) {
            let tint = afterglow::pane(packed(fill), f32::from(fill.A) / 255.);
            self.shape.SetFillBrush(&gradient(c, tint)?)?;
        } else if m.key == "panel:switch" && fill.A < 255 {
            let tint = c.CreateLinearGradientBrush()?;
            tint.SetStartPoint(Vector2::new(0., 0.))?;
            tint.SetEndPoint(Vector2::new(0., 1.))?;
            let stops = tint.ColorStops()?;
            let lower = switcher_bottom(fill, rim.A > 128);
            stops.Append(&c.CreateColorGradientStopWithOffsetAndColor(0., fill)?)?;
            stops.Append(&c.CreateColorGradientStopWithOffsetAndColor(1., lower)?)?;
            self.shape.SetFillBrush(&tint)?;
        } else {
            self.shape
                .SetFillBrush(&c.CreateColorBrushWithColor(fill)?)?;
        }
        if let Some(kind) = m.afterglow {
            let stroke = gradient(c, afterglow::rim(kind, packed(rim)))?;
            self.shape.SetStrokeBrush(&stroke)?;
            // The frame clip keeps only the inner half of the stroke.
            self.shape
                .SetStrokeThickness(2. * afterglow::weight(kind, m.bounds.height) * scale)?;
            return Ok(2);
        }
        let stroke = c.CreateLinearGradientBrush()?;
        let bottom = f32::from(rim.A > 128);
        stroke.SetStartPoint(Vector2::new(0., bottom))?;
        stroke.SetEndPoint(Vector2::new(0., 1. - bottom))?;
        let stops = stroke.ColorStops()?;
        let (grey, alpha) = glass_ui::style::rim_edge(rim.A);
        let edge = Color {
            A: alpha,
            R: grey,
            G: grey,
            B: grey,
        };
        stops.Append(&c.CreateColorGradientStopWithOffsetAndColor(0., edge)?)?;
        let corner =
            c.CreateColorGradientStopWithOffsetAndColor(fixed_falloff(self.initial), rim)?;
        // Directional light falls to zero at the vertical tangent of the
        // corner. Track the actual radius throughout a pill-to-panel spring.
        if let Some(profile) = &self.profile {
            let falloff = c.CreateExpressionAnimationWithExpression(h!(
            "Clamp(Min(layout.extent.Z, layout.extent.X * 0.5) / Max(1.0, layout.extent.Y), 0.0, 0.5)"
        ))?;
            falloff.SetReferenceParameter(h!("layout"), profile)?;
            corner.StartAnimation(h!("Offset"), &falloff)?;
        }
        stops.Append(&corner)?;
        stops.Append(&c.CreateColorGradientStopWithOffsetAndColor(1., rim)?)?;
        self.shape.SetStrokeBrush(&stroke)?;
        // A centred stroke clipped to the same outline leaves the inside half.
        self.shape.SetStrokeThickness(2. * width * scale)?;
        Ok(2)
    }

    /// One source per compositor. Nine-grid brushes scale just the corners
    /// without resampling text, artwork or a full panel-sized shadow texture.
    pub fn matte(c: &Compositor) -> Result<CompositionSurfaceBrush> {
        let size = Vector2::new(130., 130.);
        let tile = c.CreateSpriteVisual()?;
        tile.SetSize(size)?;
        tile.SetBrush(&c.CreateColorBrushWithColor(Color {
            A: 255,
            ..Default::default()
        })?)?;
        tile.SetClip(&rounded_clip(c, size, 64.)?)?;
        let surface = c.CreateVisualSurface()?;
        surface.SetSourceSize(size)?;
        surface.SetSourceVisual(&tile)?;
        c.CreateSurfaceBrushWithSurface(&surface)
    }

    pub fn animate_corners(&self, c: &Compositor, grid: &CompositionNineGridBrush) -> Result<()> {
        let Some(profile) = &self.profile else {
            return grid.SetInsetScales(fixed_radius(self.initial) / 64.);
        };
        let radius = c.CreateExpressionAnimationWithExpression(h!(
            "Max(0.0, Min(layout.extent.Z, Min(layout.extent.X, layout.extent.Y) * 0.5)) / 64.0"
        ))?;
        radius.SetReferenceParameter(h!("layout"), profile)?;
        for edge in [
            h!("TopInsetScale"),
            h!("BottomInsetScale"),
            h!("LeftInsetScale"),
            h!("RightInsetScale"),
        ] {
            grid.StartAnimation(edge, &radius)?;
        }
        Ok(())
    }

    fn target(&self, value: Vector3, spring: Option<&Vector3KeyFrameAnimation>) -> Result<()> {
        let Some(profile) = &self.profile else {
            debug_assert_eq!(self.initial, value);
            return Ok(());
        };
        if let Some(spring) = spring {
            spring.SetVector3Parameter(h!("goal"), value)?;
            profile.StartAnimation(h!("extent"), spring)
        } else {
            profile.StopAnimation(h!("extent"))?;
            profile.InsertVector3(h!("extent"), value)
        }
    }
}

impl Scene {
    pub(super) fn layout_frame(
        &self,
        layer: &Layer,
        m: &Model,
        prior: Option<&Model>,
        reopening: bool,
        panel_open: bool,
        restoring: bool,
    ) -> Result<()> {
        let Some(frame) = &layer.frame else {
            return Ok(());
        };
        let motion = self.motion && !restoring;
        let fresh = reopening || prior.is_none_or(|old| old.key != m.key);
        let changed = prior.is_some_and(|old| old.bounds != m.bounds || old.radius != m.radius);
        if fresh || changed {
            let alignment = alignment(m);
            let extent = goal(m, self.scale);
            layer
                .face
                .SetAnchorPoint(texture_anchor(alignment, extent))?;
            layer
                .face
                .SetRelativeOffsetAdjustment(Vector3::new(alignment.X, alignment.Y, 0.))?;
            let delta = prior.map_or(0., |old| extent_delta(m, old));
            let motion =
                resize(m.effect, delta, fresh, panel_open, motion).map(|kind| match kind {
                    Resize::Expand if m.key == "panel:start" => &self.curves.start_open,
                    Resize::Expand => &self.curves.expand,
                    Resize::Follow => &self.curves.lift,
                    Resize::Retreat => &self.curves.retreat,
                });
            if fresh || prior.is_some_and(|old| goal(old, self.scale) != extent) {
                frame.target(extent, motion)?;
            }
            if matches!(m.effect, Effect::Attached { .. }) {
                if reopening {
                    layer.visual.StopAnimation(h!("Opacity"))?;
                    layer.visual.SetOpacity(1.)?;
                }
                self.move_frame(layer, m.bounds, motion)?;
            }
        }
        let media = m.key == "bar:pill";
        if !media && matches!(m.effect, Effect::Pill { .. }) {
            return Ok(());
        }
        let revision = m.revision != 0 && prior.is_none_or(|p| p.revision != m.revision);
        if motion && m.key != "panel:switch" && (revision || fresh && !media) {
            self.page(&layer.face, &m.key, reopening && !revision)?;
        }
        Ok(())
    }

    fn move_frame(
        &self,
        layer: &Layer,
        r: Rect,
        curve: Option<&Vector3KeyFrameAnimation>,
    ) -> Result<()> {
        let origin = pixel_origin(r.x, r.y, self.scale);
        if let Some(curve) = curve {
            curve.SetVector3Parameter(h!("goal"), origin)?;
            layer.visual.StartAnimation(h!("Offset"), curve)
        } else {
            layer.visual.SetOffset(origin)
        }
    }

    pub(super) fn retreat(&self, layer: &Layer, anchor: Rect, radius: f32) -> Result<Duration> {
        let curve = Some(&self.curves.retreat);
        if let Some(frame) = &layer.frame {
            frame.target(profile(anchor, radius, self.scale), curve)?;
        }
        self.move_frame(layer, anchor, curve)?;
        let linear = self.renderer.compositor.CreateLinearEasingFunction()?;
        let fade = self.renderer.compositor.CreateScalarKeyFrameAnimation()?;
        fade.SetDuration(transitions::span(80., self.curves.speed))?;
        fade.InsertKeyFrameWithEasingFunction(1., 0., &linear)?;
        layer.face.StartAnimation(h!("Opacity"), &fade)?;
        // Mirror the HTML's early hide even if no UI message arrives at 290 ms.
        let hide = transitions::span(290., self.curves.speed);
        fade.SetDuration(hide)?;
        fade.InsertKeyFrameWithEasingFunction(0.999, 1., &linear)?;
        layer.visual.StartAnimation(h!("Opacity"), &fade)?;
        Ok(transitions::elapsed(hide))
    }
}

#[cfg(test)]
mod glow_trial;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settled_pill_and_attached_pages_cancel_their_texture_padding() {
        let bounds = Rect::new(83.375, 749.375, 206.25, 40.625);
        for scale in [1., 1.25, 1.5, 2.] {
            let size = profile(bounds, 12., scale);
            for align in [Vector2::new(0.5, 0.5), Vector2::new(0., 1.)] {
                let anchor = texture_anchor(align, size);
                assert!((size.X * align.X - size.X.ceil() * anchor.X).abs() < 0.0001);
                assert!((size.Y * align.Y - size.Y.ceil() * anchor.Y).abs() < 0.0001);
            }
        }
    }

    #[test]
    fn lift_snaps_after_dpi_conversion_but_drag_following_stays_fractional() {
        let bounds = Rect::new(83.375, 749.375, 206.25, 40.625);
        assert_eq!(
            layer_offset(Effect::Fixed, bounds, 1.25, 0.),
            layer_offset(Effect::Highlight { active: true }, bounds, 1.25, 0.)
        );
        let pill = Effect::Pill {
            hover: true,
            pressed: false,
            top: false,
        };
        assert_eq!(
            layer_offset(pill, bounds, 1.25, 2.),
            Vector3::new(104., 939., 0.)
        );
        assert_eq!(
            layer_offset(Effect::Ghost { tilt: 3. }, bounds, 1.25, 0.),
            Vector3::new(83.375 * 1.25, 749.375 * 1.25, 0.)
        );
    }

    fn layer() -> Model {
        let mut view = View::new(960., 640., (-1., -1.), true);
        let bounds = Rect::new(76., 68., 320., 540.);
        view.layer("panel:home", bounds);
        view.glass(bounds, 24., 0.8, 0.65);
        view.layers.pop().unwrap()
    }

    #[test]
    fn switcher_tint_preserves_transparency_and_respects_the_theme() {
        for (rgb, light) in [(0x161619, false), (0xf9f8f5, true)] {
            let top = color(rgb, 0.58);
            let bottom = switcher_bottom(top, light);
            assert!(bottom.A > top.A && bottom.A < 255);
            assert!(bottom.R < top.R && bottom.G < top.G && bottom.B < top.B);
            assert_eq!(switcher_bottom(color(rgb, 0.), light).A, 0);
            assert_eq!(switcher_bottom(color(rgb, 0.99), light).A, 252);
        }
    }

    pub(super) fn with_renderer(run: impl FnOnce(&Renderer) -> Result<()>) -> Result<()> {
        use windows::Win32::System::WinRT::*;
        // SAFETY: This isolated test thread owns its single-threaded apartment
        // and dispatcher until every visual and the compositor have dropped.
        unsafe {
            RoInitialize(RO_INIT_SINGLETHREADED)?;
        }
        let result = crate::window::with_dispatcher(|| {
            let renderer = Renderer::new()?;
            run(&renderer)
        });
        // SAFETY: Balanced with the successful initialization above.
        unsafe {
            RoUninitialize();
        }
        result
    }

    #[test]
    #[ignore = "run alone in release mode, unattached synthetic media pill"]
    fn trial_media_pill_render_cost() -> Result<()> {
        use crate::diagnostics::RenderProbe;
        use glass_ui::view::MediaGlow;

        const FRAMES: usize = 480;
        const SCALE: f32 = 1.25;
        with_renderer(|renderer| {
            let c = &renderer.compositor;
            let painter = &renderer.painter;
            let area = Rect::new(0., 0., 320., 44.);
            let mut view = View::new(area.width, area.height, (-1., -1.), true);
            let mut prior: Option<Model> = None;
            let effect = |hover| Effect::Pill {
                hover,
                pressed: false,
                top: false,
            };
            let mut layer = Layer::new(c, painter, area, SCALE, true, effect(false), false)?;
            let style = MediaGlow {
                color: 0xffb484,
                radius: 22.,
                intensity: 0.8,
            };
            layer.sync_glow(c, painter, Some(style), area, SCALE, false)?;
            let mut draw = |i: usize| -> Result<()> {
                let progress = (i % 120) as f32 / 120.;
                view.reset(area.width, area.height, (-1., -1.), true);
                view.effects.rim = Some(0xffffff);
                view.layer("bar:pill", area);
                view.effect(effect(i % 120 < 60));
                view.glass(area, 22., 0.89, 0.58);
                view.glass_mark(area.at(12., 8., 28., 28.));
                view.text(
                    area.at(48., 4., 212., 16.),
                    "Test track",
                    12.,
                    view.ink,
                    true,
                );
                view.text(
                    area.at(48., 20., 212., 14.),
                    "Synthetic",
                    11.,
                    view.dim,
                    false,
                );
                view.rect(area.at(48., 36., 212. * progress, 2.), 1., view.accent, 1.);
                view.icon(area.at(268., 6., 32., 32.), '\u{e769}', 16., view.ink);
                let model = view.layers.pop().unwrap();
                if layer.frame.is_none() {
                    layer.frame = Some(Box::new(Frame::new(c, &layer, &model, SCALE, true)?));
                    layer.shadow(c, &mut renderer.matte.borrow_mut(), &model, SCALE)?;
                }
                let skip = layer
                    .frame
                    .as_ref()
                    .unwrap()
                    .style(c, &model, prior.as_ref(), SCALE)?;
                layer.sync_underlight(
                    c,
                    &model,
                    prior.as_ref(),
                    SCALE,
                    &renderer.curves.borrow().highlight,
                )?;
                layer
                    .glow
                    .as_ref()
                    .unwrap()
                    .update((1. - progress) * style.intensity)?;
                painter.paint(layer.surface()?, SCALE, |canvas| {
                    canvas.draw(&model.items[skip..])
                })?;
                if let Some(old) = prior.replace(model) {
                    view.buffers.recycle(old.items);
                }
                Ok(())
            };
            let commit = || crate::window::pump_dispatcher(&c.RequestCommitAsync()?);
            for i in 0..24 {
                draw(i)?;
            }
            commit()?;
            // Pace the workload, excluding waits and counter collection from CPU-side
            // layout/draw time. This visual has no HWND and cannot measure presented FPS.
            let mut probe = RenderProbe::new(FRAMES);
            let start = Instant::now();
            for i in 0..FRAMES {
                let tick = Instant::now();
                draw(i)?;
                probe.frame(tick.elapsed());
                if i % 30 == 29 {
                    commit()?;
                }
                let due = Duration::from_secs_f64((i + 1) as f64 / 120.);
                std::thread::sleep(due.saturating_sub(start.elapsed()));
            }
            let metrics = probe.finish(painter.hardware());
            println!("{metrics}");
            assert_eq!(metrics["frame_work_us"]["samples"], FRAMES);
            assert!(metrics["peak_total_working_mib"].is_number());
            assert!(layer.underlight.is_some() && layer.shadows.is_some());
            Ok(())
        })
    }

    #[test]
    #[ignore = "offscreen Windows compositor, synthetic titles on two displays"]
    fn trial_bar_clock_survives_mixed_scales_and_releases_when_idle() -> Result<()> {
        with_renderer(|renderer| {
            let c = &renderer.compositor;
            let commit = || crate::window::pump_dispatcher(&c.RequestCommitAsync()?);
            let mut clock = transitions::TitleClock::new(c)?;
            let bounds = Rect::new(0., 0., 200., 20.);
            let first = Layer::new(
                c,
                &renderer.painter,
                bounds,
                1.,
                false,
                Effect::Fixed,
                false,
            )?;
            let second = Layer::new(
                c,
                &renderer.painter,
                bounds,
                1.5,
                false,
                Effect::Fixed,
                false,
            )?;
            clock.bind(&first.visual, 0., 1., 60., 24., true)?;
            clock.bind(&second.visual, -2., 1.5, 300., 24., true)?;
            clock.sync(300.)?;
            clock.sync(300.)?;
            commit()?;
            drop(second);
            clock.sync(60.)?;
            commit()?;
            drop(first);
            clock.sync(0.)?;
            drop(clock);
            commit()?;
            Ok(())
        })
    }

    #[test]
    #[ignore = "offscreen Alt+Tab composition with synthetic windows"]
    fn trial_switcher_grid_reuses_one_clipped_rim_and_releases_it() -> Result<()> {
        with_renderer(|renderer| {
            let c = &renderer.compositor;
            let bounds = Rect::new(0., 0., 832., 460.);
            let mut grid = glass_ui::view::SwitchGrid {
                first: Rect::new(21., 65., 256., 180.),
                clip: Rect::new(16., 60., 794., 380.),
                gap: 8.,
                columns: 3,
                count: 5,
                selected: 0,
            };
            let effect = Effect::Popup {
                quick: true,
                pivot: 0.5,
            };
            let mut layer = Layer::new(c, &renderer.painter, bounds, 1.25, false, effect, false)?;
            transitions::show_switcher(c, &layer.visual, 1.)?;
            let device = &renderer.painter.device;
            let cursor = Vector2::new(-1., -1.);
            let children = layer.visual.Children()?;
            let count = children.Count()?;
            for selected in [0, 1, 4, 3, 0] {
                grid.selected = selected;
                layer.switch_focus(device, Some(grid), cursor, 0xffba84, 1.25, 1.)?;
                assert_eq!(children.Count()?, count + 1);
                layer.preview_rim.as_mut().unwrap().exercise_grid(1.25)?;
            }
            layer.switch_focus(device, None, cursor, 0xffba84, 1.25, 1.)?;
            assert!(layer.preview_rim.is_none());
            assert_eq!(children.Count()?, count);
            Ok(())
        })
    }

    #[test]
    #[ignore = "offscreen synthetic hover plane and hit testing on Windows"]
    fn trial_preview_lens_passes_hits_and_releases_its_window() -> Result<()> {
        use windows::Win32::{
            Foundation::{LPARAM, WPARAM},
            UI::WindowsAndMessaging::*,
        };
        with_renderer(|renderer| {
            let c = &renderer.compositor;
            let host = crate::thumbnails::hover::Plane::new(HWND::default()).expect("test host");
            let bounds = Rect::new(-20000., -20000., 528., 188.);
            let effect = |x| Effect::Preview {
                pivot_x: 0.5,
                pivot_y: 1.,
                card_span: [4., 268.],
                focus: Some(Rect::new(x, 4., 256., 180.)),
            };
            let mut layer = Layer::new(c, &renderer.painter, bounds, 1., false, effect(4.), false)?;
            layer.preview_focus(
                c,
                &renderer.painter.device,
                effect(4.),
                0xf4b489,
                1.,
                Some(1.),
            )?;
            let lens = layer.preview_rim.as_mut().unwrap();
            lens.mount(c, host.hwnd(), &layer.visual, bounds, 1.)?;
            lens.exercise_contact()?;
            let hwnd = lens.plane_window();
            // SAFETY: Only our offscreen synthetic popup receives WM_NCHITTEST.
            unsafe {
                let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                assert_eq!(style & WS_EX_NOACTIVATE.0, WS_EX_NOACTIVATE.0);
                let result = SendMessageW(hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(LPARAM(0)));
                assert_eq!(result.0, HTTRANSPARENT as isize);
            }
            for x in [268., 4., 268.] {
                layer.preview_focus(
                    c,
                    &renderer.painter.device,
                    effect(x),
                    0xf4b489,
                    1.,
                    Some(1.),
                )?;
                assert_eq!(layer.preview_rim.as_ref().unwrap().plane_window(), hwnd);
            }
            drop(layer);
            // SAFETY: IsWindow checks the released handle without dereferencing it.
            assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
            Ok(())
        })
    }

    #[test]
    #[ignore = "offscreen Windows Composition with synthetic grouped thumbnails"]
    fn trial_preview_rim_reverses_reuses_and_dismisses() -> Result<()> {
        with_renderer(|renderer| {
            let c = &renderer.compositor;
            let effect = |focus| Effect::Preview {
                pivot_x: 0.12,
                pivot_y: 1.,
                card_span: [4., 532.],
                focus,
            };
            let mut layer = Layer::new(
                c,
                &renderer.painter,
                Rect::new(0., 0., 792., 188.),
                1.5,
                false,
                effect(None),
                false,
            )?;
            transitions::show_preview(c, &layer.visual, 1.)?;
            let count = layer.visual.Children()?.Count()?;
            for index in [0, 1, 0, 2, 1] {
                let card = Rect::new(4. + 264. * index as f32, 4., 256., 180.);
                layer.preview_focus(
                    c,
                    &renderer.painter.device,
                    effect(Some(card)),
                    0xf4b489,
                    1.5,
                    Some(1.),
                )?;
                assert_eq!(layer.visual.Children()?.Count()?, count + 1);
                std::thread::sleep(Duration::from_millis(32));
            }
            layer.preview_focus(
                c,
                &renderer.painter.device,
                effect(None),
                0xf4b489,
                1.5,
                Some(1.),
            )?;
            layer.preview_focus(
                c,
                &renderer.painter.device,
                effect(Some(Rect::new(4., 4., 256., 180.))),
                0x5889aa,
                1.5,
                None,
            )?;
            assert_eq!(layer.visual.Children()?.Count()?, count + 1);
            Ok(())
        })
    }

    #[test]
    #[ignore = "offscreen Windows Composition with synthetic app icons"]
    fn trial_closing_app_sinks_toward_the_edge_and_cancels_on_return() -> Result<()> {
        with_renderer(|renderer| {
            let c = &renderer.compositor;
            let r = Rect::new(50., 8., 28., 28.);
            let mut view = View::new(400., 44., (-1., -1.), true);
            for (key, app) in [("launcher:1", "Browser"), ("launcher:8", "browser")] {
                view.layer(key, r);
                view.app_icon(r, 1, app);
            }
            let model = view.layers.pop().unwrap();
            let effect = Effect::Launcher {
                button_height: 44.,
                hop: None,
                open: false,
                zoom: 1.,
                pressed: false,
            };
            let layer = Layer::new(c, &renderer.painter, r, 1.5, true, effect, false)?;
            let mut entry = Cached {
                layer,
                model,
                retiring: None,
                closing_app: false,
            };
            for (edge, calm, ms) in [
                (BarEdge::Bottom, false, 208),
                (BarEdge::Top, false, 208),
                (BarEdge::Left, false, 208),
                (BarEdge::Right, false, 208),
                (BarEdge::Bottom, true, 60),
            ] {
                let duration = launcher::sink(c, &entry.layer, edge, 2., calm)?;
                assert_eq!(duration, Duration::from_millis(ms));
            }
            let old = &view.layers[0];
            assert!(launcher::returned(old, std::slice::from_ref(&entry)));
            entry.retiring = Some(Instant::now());
            assert!(!launcher::returned(old, &[entry]));
            Ok(())
        })
    }

    #[test]
    #[ignore = "offscreen Windows Composition and Direct2D"]
    fn trial_theme_marks_render_at_launcher_and_picker_scales() -> Result<()> {
        with_renderer(|renderer| {
            let rect = Rect::new(0., 0., 56., 28.);
            for scale in [1., 1.25, 2.] {
                let layer = Layer::new(
                    &renderer.compositor,
                    &renderer.painter,
                    rect,
                    scale,
                    false,
                    Effect::Fixed,
                    false,
                )?;
                let mut view = View::new(56., 28., (-1., -1.), false);
                view.layer("marks", rect);
                view.glass_mark(rect.at(0., 0., 28., 28.));
                view.activities_mark(rect.at(30., 2., 24., 24.));
                renderer.painter.paint(layer.surface()?, scale, |canvas| {
                    canvas.draw(&view.layers[0].items)
                })?;
            }
            Ok(())
        })
    }

    #[test]
    #[ignore = "Windows Composition test with synthetic beats and no visible window"]
    fn trial_glow_survives_retrigger_resize_and_recolour() -> Result<()> {
        with_renderer(|renderer| {
            let c = &renderer.compositor;
            let painter = &renderer.painter;
            let mut area = Rect::new(0., 0., 216., 44.);
            let mut style = glass_ui::view::MediaGlow {
                color: 0x66ccff,
                radius: 22.,
                intensity: 0.8,
            };
            let mut layer = Layer::new(c, painter, area, 1.25, true, Effect::Fixed, false)?;
            layer.sync_glow(c, painter, Some(style), area, 1.25, false)?;
            let initial = layer.glow.as_ref().unwrap();
            let edge = initial.edge.visual.clone();
            let wash = initial.wash.visual.clone();
            let textures = (initial.edge.surface.clone(), initial.wash.surface.clone());
            let signal = initial.signal.clone();
            let follow = initial.follow.clone();
            assert_eq!(follow.Duration()?, millis(Glow::DURATION_MS));
            assert_eq!(follow.KeyFrameCount()?, 4);
            for (width, level, intensity) in [
                (216., 1., 0.8),
                (318., 0.2, 0.8),
                (318., 0.2, 0.5),
                (318., 0.6, 0.5),
                (216., 0.8, 1.),
            ] {
                layer
                    .glow
                    .as_ref()
                    .unwrap()
                    .update(level * style.intensity)?;
                let resized = width != area.width;
                area.width = width;
                if resized {
                    layer.resize(area, 1.25)?;
                }
                if style.intensity == intensity {
                    style.color ^= 0x303030;
                }
                style.intensity = intensity;
                layer.sync_glow(c, painter, Some(style), area, 1.25, resized)?;
                let current = layer.glow.as_ref().unwrap();
                assert_eq!(current.edge.visual, edge);
                assert_eq!(current.wash.visual, wash);
                assert_eq!(current.edge.surface, textures.0);
                assert_eq!(current.wash.surface, textures.1);
                assert_eq!(current.signal, signal);
                assert_eq!(current.follow, follow);
                assert_eq!(current.style.intensity, intensity);
                assert_eq!(edge.Size()?, layer.face.Size()?);
                assert_eq!(wash.Size()?, layer.face.Size()?);
                layer.face.Children()?.RemoveAll()?;
                current.attach(&layer.face)?;
                assert_eq!(layer.face.Children()?.Count()?, 2);
            }
            layer.sync_glow(c, painter, None, area, 1.25, false)?;
            assert!(layer.glow.is_none());
            assert_eq!(layer.face.Children()?.Count()?, 0);
            Ok(())
        })
    }

    #[test]
    #[ignore = "Windows Composition hover transitions without a visible window"]
    fn trial_underlight_is_below_the_pill_without_a_shadow_and_reuses_one_visual() -> Result<()> {
        with_renderer(|renderer| {
            let c = &renderer.compositor;
            let mut view = View::new(900., 500., (-1., -1.), true);
            let area = Rect::new(0., 0., 160., 44.);
            view.layer("bar:cpu", area);
            view.effect(Effect::Pill {
                hover: true,
                pressed: false,
                top: false,
            });
            view.glass(area, 22., 0.75, 0.);
            let mut m = view.layers.pop().unwrap();
            let mut layer = Layer::new(
                c,
                &renderer.painter,
                area,
                1.25,
                true,
                m.effect,
                empty_face(&m),
            )?;
            layer.shadow(c, &mut renderer.matte.borrow_mut(), &m, 1.25)?;
            assert!(layer.shadows.is_none());
            let count = layer.visual.Children()?.Count()?;
            let fade = &renderer.curves.borrow().highlight;
            let mut idle = m.clone();
            idle.effect = Effect::Pill {
                hover: false,
                pressed: false,
                top: false,
            };
            layer.sync_underlight(c, &idle, None, 1.25, fade)?;
            assert!(layer.underlight.is_none());
            layer.sync_underlight(c, &m, Some(&idle), 1.25, fade)?;
            let light = layer.underlight.clone().unwrap();
            assert_eq!(light.RelativeOffsetAdjustment()?.Y, 1.);
            assert_eq!(light.Size()?.Y, 10.);
            let brush = light.Brush()?.cast::<CompositionRadialGradientBrush>()?;
            let stops = brush.ColorStops()?;
            assert_eq!(stops.Size()?, 5);
            assert!(stops.GetAt(0)?.Color()?.A > 240);
            assert_eq!(stops.GetAt(4)?.Color()?.A, 0);
            for _ in 0..3 {
                layer.sync_underlight(c, &idle, Some(&m), 1.25, fade)?;
                layer.sync_underlight(c, &m, Some(&idle), 1.25, fade)?;
                assert_eq!(layer.visual.Children()?.Count()?, count + 1);
                assert_eq!(layer.underlight.as_ref(), Some(&light));
            }
            let old = m.clone();
            m.underlight = Some(0x4488aa);
            layer.sync_underlight(c, &m, Some(&old), 1.25, fade)?;
            assert_ne!(
                light.Brush()?.cast::<CompositionRadialGradientBrush>()?,
                brush
            );
            m.underlight = None;
            layer.sync_underlight(c, &m, Some(&old), 1.25, fade)?;
            assert_eq!(layer.visual.Children()?.Count()?, count);
            assert!(layer.underlight.is_none());
            Ok(())
        })
    }

    #[test]
    #[ignore = "offscreen Windows Composition and Direct2D, synthetic glass surfaces"]
    fn trial_afterglow_theme_switch_and_inset_pane() -> Result<()> {
        with_renderer(|renderer| {
            let c = &renderer.compositor;
            let area = Rect::new(0., 0., 320., 72.);
            let mut view = View::new(640., 320., (-1., -1.), true);
            view.base = 0x161619;
            view.effects.rim = Some(0xffffff);
            view.layer("bar:apps", area);
            view.effect(Effect::Pill {
                hover: false,
                pressed: false,
                top: false,
            });
            view.glass(area, 36., 0.89, 0.58);
            let pill = view.layers.pop().unwrap();
            let mut layer =
                Layer::new(c, &renderer.painter, area, 1.25, false, pill.effect, false)?;
            let frame = Frame::new(c, &layer, &pill, 1.25, false)?;
            // Identical draw commands must still change brushes on theme switches.
            let mut legacy = pill.clone();
            legacy.afterglow = None;
            assert_eq!(frame.style(c, &legacy, None, 1.25)?, 2);
            assert_eq!(frame.style(c, &pill, Some(&legacy), 1.25)?, 2);
            assert_eq!(frame.shape.StrokeThickness()?, 4.);
            let rim = frame
                .shape
                .StrokeBrush()?
                .cast::<CompositionLinearGradientBrush>()?;
            let stops = rim.ColorStops()?;
            assert_eq!(stops.Size()?, 3);
            assert_eq!(stops.GetAt(1)?.Offset()?, 0.44);
            assert_eq!(stops.GetAt(1)?.Color()?, color(0xffffff, 0.12));
            layer.frame = Some(Box::new(frame));
            layer.shadow(c, &mut renderer.matte.borrow_mut(), &pill, 1.25)?;
            let far = &layer.shadows.as_ref().unwrap().far;
            assert_eq!(far.Color()?, color(0x060811, 1.));
            assert_eq!(far.Offset()?.Y, 16.25);
            assert_eq!(far.BlurRadius()?, 37.5);
            let frame = layer.frame.as_ref().unwrap();
            frame.style(c, &legacy, Some(&pill), 1.25)?;
            assert_eq!(frame.shape.StrokeThickness()?, 2.5);

            view.layer("widget:trial", area);
            view.widget_glass(area.inset(8.), 20., 0.93, 0.62, false);
            let pane = view.layers.pop().unwrap();
            assert_eq!(pane.afterglow, Some(Afterglow::Pane));
            assert_eq!(frame.style(c, &pane, None, 1.25)?, 0);
            renderer.painter.paint(layer.surface()?, 1.25, |canvas| {
                canvas.draw_glass(&pane.items, pane.afterglow)
            })
        })
    }

    #[test]
    #[ignore = "Windows Composition test with a private dispatcher and no visible window"]
    fn trial_resize_static_launcher_and_reverse_in_place() -> Result<()> {
        with_renderer(|renderer| {
            let c = &renderer.compositor;
            let pill = |width| {
                let mut view = View::new(900., 500., (-1., -1.), true);
                let area = Rect::new(0., 0., width, 44.);
                view.layer("bar:apps", area);
                view.effect(Effect::Pill {
                    hover: false,
                    pressed: false,
                    top: false,
                });
                view.glass(area, 24., 0.75, 0.8);
                view.layers.pop().unwrap()
            };
            let m = pill(380.);
            let mut layer = Layer::new(
                c,
                &renderer.painter,
                m.bounds,
                1.25,
                true,
                m.effect,
                empty_face(&m),
            )?;
            assert!(layer.surface.is_none());
            let frame = Frame::new(c, &layer, &m, 1.25, true)?;
            assert!(frame.profile.is_none());
            assert_eq!(frame.style(c, &m, None, 1.25)?, 2);
            layer.frame = Some(Box::new(frame));
            layer.shadow(c, &mut renderer.matte.borrow_mut(), &m, 1.25)?;
            assert!(layer.shadows.is_some());
            for (width, first) in [(440., true), (380., false), (420., false)] {
                let next = pill(width);
                layer.resize(next.bounds, 1.25)?;
                let frame = layer.frame.as_mut().unwrap();
                assert_eq!(
                    frame.prepare_resize(
                        c,
                        &layer.visual,
                        layer.shadows.as_deref(),
                        &next,
                        1.25
                    )?,
                    first
                );
                assert!(frame.profile.is_some());
                assert_eq!(frame.style(c, &next, None, 1.25)?, 2);
                frame.target(goal(&next, 1.25), Some(&renderer.curves.borrow().expand))?;
            }
            Ok(())
        })
    }

    #[test]
    fn initial_pill_dimensions_preserve_fractional_dpi_and_clamp_corners() {
        for scale in [1., 1.25, 1.5, 2.] {
            let area = Rect::new(0., 0., 230.5, 45.);
            let round = profile(area, 80., scale);
            assert_eq!(fixed_radius(round), 22.5 * scale);
            assert_eq!(fixed_falloff(round), 0.5);
            let flat = profile(area, 9., scale);
            assert_eq!(fixed_radius(flat), 9. * scale);
            assert_eq!(fixed_falloff(flat), 0.2);
            let narrow = profile(Rect::new(0., 0., 20., 40.), 18., scale);
            assert_eq!(fixed_radius(narrow), 10. * scale);
            assert_eq!(fixed_falloff(narrow), 0.25);
        }
    }

    #[test]
    fn surface_free_bar_layers_require_exact_coverage_and_no_extra_art() {
        let mut view = View::new(1920., 1080., (-1., -1.), true);
        let area = Rect::new(0., 1037., 1920., 43.);
        view.layer("taskbar-glass", area);
        assert!(empty_face(&view.layers[0]));
        view.rect(area, 0., 0x224466, 0.4);
        assert!(!empty_face(&view.layers[0]));
        assert!(shade(&view.layers[0], 1.).is_some());
        assert!(shade(&view.layers[0], 1.5).is_none());
        view.layer("bar:apps", area);
        view.effect(Effect::Pill {
            hover: false,
            pressed: false,
            top: false,
        });
        view.glass(area, 16., 0.5, 1.);
        assert!(empty_face(&view.layers[1]));
        view.rect(area, 0., 0x445566, 1.);
        assert!(!empty_face(&view.layers[1]));
    }

    #[test]
    fn only_a_single_full_unclipped_shade_skips_the_drawing_surface() {
        let mut view = View::new(3840., 2160., (-1., -1.), true);
        let area = Rect::new(0., 0., view.width, view.height);
        view.layer("shade", area);
        view.effect(Effect::Shade);
        view.rect(area, 0., 0x06070a, 0.38);
        let mut m = view.layers.pop().unwrap();
        let c = shade(&m, 1.).unwrap();
        assert_eq!((c.R, c.G, c.B, c.A), (6, 7, 10, 97));
        m.items[0].clip = Some(area.inset(8.));
        assert!(shade(&m, 1.).is_none());
        m.items[0].clip = None;
        m.items.push(m.items[0].clone());
        assert!(shade(&m, 1.).is_none());
    }

    #[test]
    fn opening_and_early_reversal_keep_the_page_on_the_bar_edge() {
        let mut m = layer();
        let anchor = Rect::new(95., 564., 180., 44.);
        m.effect = Effect::Attached { anchor };
        m.radius = 9.;
        assert_eq!(alignment(&m), Vector2::new(0., 1.));
        assert_eq!(
            profile(anchor, m.radius, 1.5),
            Vector3::new(270., 66., 13.5)
        );
        assert_eq!(goal(&m, 1.5), Vector3::new(480., 810., 36.));
        assert_eq!(resize(m.effect, 0., true, true, true), Some(Resize::Expand));
        assert_eq!(
            resize(m.effect, 160., false, true, true),
            Some(Resize::Follow)
        );
        assert_eq!(resize(m.effect, -3., false, true, true), None);
        assert_eq!(resize(m.effect, 160., true, true, false), None);
        let mut taller = layer();
        taller.effect = m.effect;
        taller.bounds.height += 80.;
        assert_eq!(
            resize(m.effect, extent_delta(&taller, &m), false, true, true),
            Some(Resize::Follow)
        );
        m.effect = Effect::Attached {
            anchor: Rect { y: 68., ..anchor },
        };
        assert_eq!(alignment(&m), Vector2::new(0., 0.));
    }

    #[test]
    fn launcher_and_meter_resize_reuse_the_glass_frame_and_respect_reduced_motion() {
        let mut m = layer();
        m.effect = Effect::Pill {
            hover: false,
            pressed: false,
            top: false,
        };
        for name in ["bar:apps", "bar:network", "bar:status", "bar:hardware"] {
            m.key = name.into();
            assert!(supported(&m));
            let mut smaller = m.clone();
            smaller.bounds.height -= 12.;
            let delta = extent_delta(&smaller, &m);
            assert_eq!(
                resize(m.effect, delta, false, false, true),
                Some(Resize::Retreat)
            );
            assert_eq!(
                resize(m.effect, -delta, false, false, true),
                Some(Resize::Expand)
            );
            assert_eq!(resize(m.effect, delta, false, false, false), None);
        }
    }

    #[test]
    fn media_retargets_only_visible_width_changes_and_preserves_unbacked_content() {
        let mut m = layer();
        m.key = "bar:pill".into();
        m.effect = Effect::Pill {
            hover: false,
            pressed: false,
            top: false,
        };
        assert!(supported(&m) && glass(&m).is_some());
        assert_eq!(
            resize(m.effect, 3., false, false, true),
            Some(Resize::Expand)
        );
        assert_eq!(
            resize(m.effect, -3., false, false, true),
            Some(Resize::Retreat)
        );
        assert_eq!(resize(m.effect, 2., false, false, true), None);
        assert_eq!(resize(m.effect, 18., false, true, true), None);
        m.items[0].rect.width = 32.;
        assert!(glass(&m).is_none());
        m.items.clear();
        assert!(glass(&m).is_none());
    }

    #[test]
    fn shadow_excludes_widget_handles_at_every_tint_and_without_blur() {
        let mut view = View::new(960., 640., (-1., -1.), true);
        let bounds = Rect::new(76., 68., 320., 60.);
        view.blur = None;
        for tint in [0.02, 0.5, 1.] {
            view.layer("widget:quick", bounds.inset(-48.));
            view.glass(bounds, 30., tint, 0.65);
            let model = view.layers.last().unwrap();
            assert_eq!(shadow_bounds(model), Rect::new(48., 48., 320., 60.));
            assert_eq!(model.shadow, 0.65);
            assert!(model.backdrop.is_none());
        }
    }

    #[test]
    fn selection_requires_a_different_target_and_visible_movement() {
        let mut before = layer();
        before.revision = 3;
        let mut after = before.clone();
        after.bounds.x += 42.;
        assert!(!move_selection(&before, &after));
        after.revision = 4;
        assert!(move_selection(&before, &after));
        after.bounds.x = before.bounds.x + 0.25;
        assert!(!move_selection(&before, &after));
    }
}
