pub(crate) mod afterglow;
mod backdrop;
mod curves;
mod droplet;
mod frame;
mod launcher;
mod liquid;
mod transitions;
use crate::drawing::Painter;
use glass_ui::{
    motion::*,
    view::{Effect, LauncherLayout, LauncherLens, Layer as Model, Rect, View},
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::Rc,
    time::{Duration, Instant},
};
pub(crate) use transitions::popout_pivot;
use windows::{
    Foundation::{Size, TimeSpan},
    Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat},
    UI::Composition::{Desktop::DesktopWindowTarget, *},
    Win32::{Foundation::HWND, System::WinRT::Composition::ICompositorDesktopInterop},
    core::{HSTRING, Interface, Result, h},
};
use windows_numerics::{Vector2, Vector3};

fn millis(value: i64) -> TimeSpan {
    TimeSpan {
        Duration: value * 10_000,
    }
}

fn zoom(amount: f32) -> Vector3 {
    Vector3::new(amount, amount, 1.)
}

fn pixel_origin(x: f32, y: f32, scale: f32) -> Vector3 {
    Vector3::new((x * scale).round(), (y * scale).round(), 0.)
}

// Snap resting positions before composition. Lens, entrance and reflow
// animations still interpolate independently using fractional coordinates.
fn layer_offset(effect: Effect, r: Rect, scale: f32, lift: f32) -> Vector3 {
    let (x, y) = (r.x, r.y + lift);
    match effect {
        Effect::Fixed
        | Effect::Launcher { .. }
        | Effect::Highlight { .. }
        | Effect::Pill { .. }
        | Effect::Attached { .. }
        | Effect::Popup { .. }
        | Effect::Preview { .. }
        | Effect::Companion { .. } => pixel_origin(x, y, scale),
        _ => Vector3::new(x * scale, y * scale, 0.),
    }
}

fn spring_step(weight: f32) -> HSTRING {
    HSTRING::from(format!(
        "this.StartingValue + (goal - this.StartingValue) * {weight:.8}"
    ))
}

fn displaced(before: Rect, after: Rect) -> bool {
    (before.x - after.x).abs() >= 0.5 || (before.y - after.y).abs() >= 0.5
}

fn move_selection(before: &Model, after: &Model) -> bool {
    (after.revision == 0 || before.revision != after.revision)
        && displaced(before.bounds, after.bounds)
}

fn taskbar_layer(model: &Model) -> bool {
    model.wave.is_some()
        || model.key.starts_with("bar:")
        || matches!(
            model.key.as_str(),
            "menu-strip" | "theme-shelf" | "taskbar-glass"
        )
}

fn animate_change(before: &Model, after: &Model) -> bool {
    before.effect != after.effect
        || before.bounds != after.bounds
        || (before.revision != after.revision
            && (after.key == "notice"
                || matches!(
                    after.effect,
                    Effect::Selection | Effect::SampleWindow { .. } | Effect::Flight { .. }
                )))
}

/// Map the dock's shared fade into each intersecting face. Moving the complete
/// bar leaves these coordinates unchanged, so the mask can stay cached.
fn local_fade(model: &Model) -> Option<(f32, f32)> {
    let (start, end) = model.fade_right?;
    let r = model.bounds;
    (start < end && r.x + r.width > start && !matches!(model.effect, Effect::Ghost { .. }))
        .then_some((start - r.x, end - r.x))
}

fn spring(compositor: &Compositor, curve: Spring, speed: f32) -> Result<Vector3KeyFrameAnimation> {
    let animation = compositor.CreateVector3KeyFrameAnimation()?;
    animation.SetDuration(transitions::span(
        curve.duration().as_secs_f32() * 1000.,
        speed,
    ))?;
    let linear = compositor.CreateLinearEasingFunction()?;
    // Resolve the starting value in the compositor. Reversing a press does
    // not require a CPU readback or a jump to a previous endpoint.
    for (index, weight) in curve.samples().into_iter().enumerate().skip(1) {
        animation.InsertExpressionKeyFrameWithEasingFunction(
            index as f32 / STEPS as f32,
            &spring_step(weight),
            &linear,
        )?;
    }
    Ok(animation)
}

struct Shadows {
    host: SpriteVisual,
    far: DropShadow,
    near: DropShadow,
    mask: CompositionNineGridBrush,
}

fn shadow_bounds(model: &Model) -> Rect {
    // Widgets reserve extra room for edit handles and animation. Only the
    // glass body should cast a shadow, even when backdrop blur is disabled.
    if let [fill, rim, ..] = &model.items[..]
        && matches!(rim.paint, glass_ui::view::Paint::Rim(..))
    {
        return fill.rect;
    }
    Rect::new(0., 0., model.bounds.width, model.bounds.height)
}

#[derive(Clone, Copy)]
struct Opening {
    until: Instant,
    pivot_y: f32,
}

struct Layer {
    title_travel: f32,
    opening: Option<Opening>,
    preview_rim: Option<Box<liquid::Rim>>,
    glow: Option<Box<Glow>>,
    host: SpriteVisual,
    visual: SpriteVisual,
    content: SpriteVisual,
    face: SpriteVisual,
    surface: Option<CompositionDrawingSurface>,
    frame: Option<Box<frame::Frame>>,
    shadows: Option<Box<Shadows>>,
    underlight: Option<SpriteVisual>,
    frost: Option<SpriteVisual>,
    ripples: VecDeque<(Instant, SpriteVisual)>,
}

struct Feather {
    visual: SpriteVisual,
    surface: CompositionDrawingSurface,
}

impl Feather {
    fn new(
        c: &Compositor,
        painter: &Painter,
        size: Vector2,
        signal: &CompositionPropertySet,
        component: &HSTRING,
    ) -> Result<Self> {
        let surface = painter.device.CreateDrawingSurface(
            Size {
                Width: size.X,
                Height: size.Y,
            },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        let visual = c.CreateSpriteVisual()?;
        visual.SetSize(size)?;
        visual.SetBrush(&c.CreateSurfaceBrushWithSurface(&surface)?)?;
        visual.SetOpacity(0.)?;
        let opacity = c.CreateExpressionAnimationWithExpression(component)?;
        opacity.SetReferenceParameter(h!("signal"), signal)?;
        visual.StartAnimation(h!("Opacity"), &opacity)?;
        Ok(Self { visual, surface })
    }

    fn resize(&self, size: Vector2) -> Result<()> {
        self.surface.Resize(windows::Graphics::SizeInt32 {
            Width: size.X as i32,
            Height: size.Y as i32,
        })?;
        self.visual.SetSize(size)
    }
}

impl crate::sources::GlowLevels {
    fn for_layer(self, key: &str) -> Option<f32> {
        match key {
            "bar:pill" => self.media,
            "bar:discord" => self.discord,
            _ => None,
        }
    }
}

#[test]
fn glow_destination_is_independent_of_order_and_missing_layers() {
    use crate::sources::GlowLevels;
    for media in [None, Some(0.24)] {
        for discord in [None, Some(0.81)] {
            let signals = GlowLevels { media, discord };
            assert_eq!(signals.for_layer("bar:discord"), discord);
            assert_eq!(signals.for_layer("bar:pill"), media);
            assert_eq!(signals.for_layer("panel:discord"), None);
        }
    }
}

struct Glow {
    edge: Feather,
    wash: Feather,
    style: glass_ui::view::MediaGlow,
    signal: CompositionPropertySet,
    follow: Vector2KeyFrameAnimation,
}

impl Glow {
    const FOLLOW_MS: i64 = 16;
    // Cover a missed 40 ms update plus one analysis window of jitter.
    const HOLD_UNTIL_MS: i64 = 90;
    const DURATION_MS: i64 = Self::HOLD_UNTIL_MS + 160;

    fn new(
        c: &Compositor,
        painter: &Painter,
        size: Vector2,
        style: glass_ui::view::MediaGlow,
    ) -> Result<Self> {
        let signal = c.CreatePropertySet()?;
        signal.InsertVector2(h!("Mix"), Vector2::default())?;
        let edge = Feather::new(c, painter, size, &signal, h!("signal.Mix.X"))?;
        let wash = Feather::new(c, painter, size, &signal, h!("signal.Mix.Y"))?;

        // Start from the displayed mix in either direction. Hold across ordinary
        // sample gaps. Only a stalled or silent stream reaches the fade.
        let follow = c.CreateVector2KeyFrameAnimation()?;
        follow.SetDuration(millis(Self::DURATION_MS))?;
        // Show most of the new level on the first available frame. The
        // envelope already smooths release, so only the last part needs easing.
        follow.InsertExpressionKeyFrame(0., h!("this.StartingValue * 0.2 + goal * 0.8"))?;
        let ease =
            c.CreateCubicBezierEasingFunction(Vector2::new(0.24, 0.45), Vector2::new(0.54, 1.))?;
        let release =
            c.CreateCubicBezierEasingFunction(Vector2::new(0.28, 0.), Vector2::new(0.36, 1.))?;
        for at in [Self::FOLLOW_MS, Self::HOLD_UNTIL_MS] {
            follow.InsertExpressionKeyFrameWithEasingFunction(
                at as f32 / Self::DURATION_MS as f32,
                h!("goal"),
                &ease,
            )?;
        }
        follow.InsertKeyFrameWithEasingFunction(1., Vector2::default(), &release)?;
        Ok(Self {
            edge,
            wash,
            style,
            signal,
            follow,
        })
    }

    fn attach(&self, face: &SpriteVisual) -> Result<()> {
        let children = face.Children()?;
        children.InsertAtBottom(&self.edge.visual)?;
        children.InsertAtBottom(&self.wash.visual)
    }

    fn update(&self, opacity: f32) -> Result<()> {
        let Some((edge, wash)) = self.style.opacities(opacity) else {
            return Ok(());
        };
        self.follow
            .SetVector2Parameter(h!("goal"), Vector2::new(edge, wash))?;
        self.signal.StartAnimation(h!("Mix"), &self.follow)
    }
}

impl Layer {
    fn sync_glow(
        &mut self,
        c: &Compositor,
        painter: &Painter,
        style: Option<glass_ui::view::MediaGlow>,
        bounds: Rect,
        scale: f32,
        resized: bool,
    ) -> Result<()> {
        let Some(style) = style else {
            if let Some(glow) = self.glow.take() {
                let children = self.face.Children()?;
                children.Remove(&glow.edge.visual)?;
                children.Remove(&glow.wash.visual)?;
            }
            return Ok(());
        };

        // Keep both textures and their shared animation across track changes.
        // Slider adjustments only affect the next mix, never the texture cache.
        let paint = |glow: &Glow| {
            let (width, height) = (bounds.width, bounds.height);
            painter.paint(&glow.edge.surface, scale, |canvas| {
                canvas.draw(&style.edge_strokes(width, height))
            })?;
            painter.paint(&glow.wash.surface, scale, |canvas| {
                canvas.draw(&style.strokes(width, height))
            })
        };
        if let Some(glow) = &mut self.glow {
            if resized {
                let size = self.face.Size()?;
                glow.edge.resize(size)?;
                glow.wash.resize(size)?;
            }
            if resized || glow.style.color != style.color || glow.style.radius != style.radius {
                paint(glow)?;
            }
            glow.style = style;
        } else {
            let glow = Box::new(Glow::new(c, painter, self.face.Size()?, style)?);
            paint(&glow)?;
            glow.attach(&self.face)?;
            self.glow = Some(glow);
        }
        Ok(())
    }

    fn surface(&self) -> Result<&CompositionDrawingSurface> {
        self.surface
            .as_ref()
            .ok_or_else(|| windows::Win32::Foundation::E_UNEXPECTED.into())
    }

    fn mask_edge(&self, c: &Compositor, fade: Option<(f32, f32)>, scale: f32) -> Result<()> {
        let source = c.CreateSurfaceBrushWithSurface(self.surface()?)?;
        source.SetStretch(CompositionStretch::Fill)?;
        let Some((start, end)) = fade else {
            return self.face.SetBrush(&source);
        };
        let gradient = c.CreateLinearGradientBrush()?;
        gradient.SetMappingMode(CompositionMappingMode::Absolute)?;
        gradient.SetStartPoint(Vector2::new(start * scale, 0.))?;
        gradient.SetEndPoint(Vector2::new(end * scale, 0.))?;
        let stops = gradient.ColorStops()?;
        for (at, alpha) in [(0., 255), (1., 0)] {
            stops.Append(&c.CreateColorGradientStopWithOffsetAndColor(
                at,
                windows::UI::Color {
                    A: alpha,
                    R: 0,
                    G: 0,
                    B: 0,
                },
            )?)?;
        }
        let brush = c.CreateMaskBrush()?;
        brush.SetSource(&source)?;
        brush.SetMask(&gradient)?;
        self.face.SetBrush(&brush)
    }

    fn new(
        compositor: &Compositor,
        painter: &Painter,
        rect: Rect,
        scale: f32,
        wave: bool,
        effect: Effect,
        solid: bool,
    ) -> Result<Self> {
        let size = Size {
            Width: (rect.width * scale).ceil(),
            Height: (rect.height * scale).ceil(),
        };
        let visual = compositor.CreateSpriteVisual()?;
        visual.SetSize(Vector2::new(size.Width, size.Height))?;
        visual.SetOffset(layer_offset(effect, rect, scale, 0.))?;
        visual.SetCenterPoint(Vector3::new(size.Width / 2., size.Height / 2., 0.))?;
        let face = compositor.CreateSpriteVisual()?;
        face.SetSize(visual.Size()?)?;
        let surface = if solid {
            None
        } else {
            let surface = painter.device.CreateDrawingSurface(
                launcher::texture_size(size, effect),
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                DirectXAlphaMode::Premultiplied,
            )?;
            let brush = compositor.CreateSurfaceBrushWithSurface(&surface)?;
            if matches!(effect, Effect::Launcher { .. }) {
                brush.SetStretch(CompositionStretch::Fill)?;
                brush.SetBitmapInterpolationMode(CompositionBitmapInterpolationMode::Linear)?;
            }
            face.SetBrush(&brush)?;
            Some(surface)
        };
        // Launchers have independent press, hop and inner mark/lens transforms.
        // All other controls share the content and drawing visual.
        let content = if matches!(effect, Effect::Launcher { .. }) {
            let button = compositor.CreateSpriteVisual()?;
            button.SetSize(Vector2::new(size.Width, size.Height))?;
            button.SetCenterPoint(Vector3::new(size.Width * 0.5, size.Height * 0.5, 0.))?;
            button.Children()?.InsertAtTop(&face)?;
            button
        } else {
            face.clone()
        };
        visual.Children()?.InsertAtTop(&content)?;
        // The lens samples both transforms. A dock without an arrival wave
        // needs an identity parent so the icon's offset is only applied once.
        let host = if wave || matches!(effect, Effect::Launcher { .. }) {
            let host = compositor.CreateSpriteVisual()?;
            host.Children()?.InsertAtTop(&visual)?;
            host
        } else {
            visual.clone()
        };
        Ok(Self {
            host,
            opening: None,
            title_travel: 0.,
            preview_rim: None,
            glow: None,
            visual,
            content,
            face,
            surface,
            frame: None,
            shadows: None,
            underlight: None,
            frost: None,
            ripples: VecDeque::new(),
        })
    }

    fn viewport(&self) -> &SpriteVisual {
        self.frame.as_ref().map_or(&self.visual, |f| &f.viewport)
    }

    fn resize(&self, bounds: Rect, scale: f32) -> Result<()> {
        let size = Vector2::new(
            (bounds.width * scale).ceil(),
            (bounds.height * scale).ceil(),
        );
        if let Some(surface) = &self.surface {
            surface.Resize(windows::Graphics::SizeInt32 {
                Width: size.X as i32,
                Height: size.Y as i32,
            })?;
        }
        self.face.SetSize(size)?;
        if self.frame.is_none() {
            self.visual.SetSize(size)?;
        }
        self.visual
            .SetCenterPoint(Vector3::new(size.X * 0.5, size.Y * 0.5, 0.))
    }

    fn backdrop(
        &mut self,
        c: &Compositor,
        factory: &CompositionEffectFactory,
        area: glass_ui::view::Backdrop,
        scale: f32,
        overlay: bool,
    ) -> Result<()> {
        let r = area.bounds;
        let size = Vector2::new(r.width * scale, r.height * scale);
        let radius = area.radius * scale;
        let brush = factory.CreateBrush()?;
        // A transparent desktop host has no wallpaper visual to sample.
        let backdrop = if overlay {
            c.CreateHostBackdropBrush()?
        } else {
            c.CreateBackdropBrush()?
        };
        brush.SetSourceParameter(h!("Backdrop"), &backdrop)?;
        let frost = c.CreateSpriteVisual()?;
        frost.SetBrush(&brush)?;
        if let Some(frame) = &self.frame {
            frost.SetRelativeSizeAdjustment(Vector2::new(1., 1.))?;
            frame.viewport.Children()?.InsertAtBottom(&frost)?;
        } else {
            frost.SetSize(size)?;
            frost.SetOffset(Vector3::new(r.x * scale, r.y * scale, 0.))?;
            frost.SetClip(&rounded_clip(c, size, radius)?)?;
            self.visual.Children()?.InsertBelow(&frost, &self.content)?;
        }
        self.frost = Some(frost);
        Ok(())
    }

    // The light is a sibling of the rounded viewport, so it can shine below
    // the glass. Relative sizing follows resizes without a new pixel surface.
    fn sync_underlight(
        &mut self,
        c: &Compositor,
        model: &Model,
        prior: Option<&Model>,
        scale: f32,
        fade: &ScalarKeyFrameAnimation,
    ) -> Result<()> {
        let Some(accent) = model.underlight else {
            if let Some(light) = self.underlight.take() {
                self.visual.Children()?.Remove(&light)?;
            }
            return Ok(());
        };
        let lifted = |m: &Model| matches!(m.effect, Effect::Pill { hover: true, .. });
        let on = lifted(model);
        let fresh = self.underlight.is_none();
        if fresh {
            if !on {
                return Ok(());
            }
            let light = c.CreateSpriteVisual()?;
            light.SetRelativeOffsetAdjustment(Vector3::new(0.05, 1., 0.))?;
            light.SetRelativeSizeAdjustment(Vector2::new(0.9, 0.))?;
            light.SetSize(Vector2::new(0., 8. * scale))?;
            light.SetOpacity(0.)?;
            self.visual.Children()?.InsertAtTop(&light)?;
            self.underlight = Some(light);
        }
        let Some(light) = &self.underlight else {
            return Ok(());
        };
        if fresh || prior.and_then(|p| p.underlight) != Some(accent) {
            let brush = c.CreateRadialGradientBrush()?;
            brush.SetEllipseCenter(Vector2::new(0.5, 0.1))?;
            brush.SetEllipseRadius(Vector2::new(0.5, 0.9))?;
            let stops = brush.ColorStops()?;
            for (at, white, alpha) in [
                (0., 0.78, 0.98),
                (0.22, 0.36, 0.88),
                (0.48, 0.05, 0.52),
                (0.77, 0., 0.14),
                (1., 0., 0.),
            ] {
                let rgb = glass_ui::style::mix(accent, 0xffffff, white);
                stops.Append(
                    &c.CreateColorGradientStopWithOffsetAndColor(at, frame::color(rgb, alpha))?,
                )?;
            }
            light.SetBrush(&brush)?;
        }
        if fresh || prior.is_some_and(lifted) != on {
            fade.SetScalarParameter(h!("goal"), if on { 1. } else { 0. })?;
            light.StartAnimation(h!("Opacity"), fade)?;
        }
        Ok(())
    }

    fn shadow(
        &mut self,
        compositor: &Compositor,
        matte: &mut Option<CompositionSurfaceBrush>,
        model: &Model,
        scale: f32,
    ) -> Result<()> {
        if model.shadow <= 0. {
            if let Some(shadows) = self.shadows.take() {
                self.visual.Children()?.Remove(&shadows.host)?;
            }
            return Ok(());
        }
        let shadows = if let Some(shadows) = &self.shadows {
            shadows
        } else {
            // Use an opaque silhouette. Sampling the painted face would make
            // the shadow depend on tint, glyphs and album artwork.
            let source = match matte {
                Some(source) => source,
                None => matte.insert(frame::Frame::matte(compositor)?),
            };
            let mask = compositor.CreateNineGridBrush()?;
            mask.SetSource(&*source)?;
            mask.SetInsets(64.)?;
            if let Some(frame) = &self.frame {
                frame.animate_corners(compositor, &mask)?;
            }
            let host = compositor.CreateSpriteVisual()?;
            if self.frame.is_some() {
                host.SetRelativeSizeAdjustment(Vector2::new(1., 1.))?;
            }
            let near_host = compositor.CreateSpriteVisual()?;
            near_host.SetRelativeSizeAdjustment(Vector2::new(1., 1.))?;
            host.Children()?.InsertAtTop(&near_host)?;
            self.visual.Children()?.InsertAtBottom(&host)?;
            let far = compositor.CreateDropShadow()?;
            let near = compositor.CreateDropShadow()?;
            for (host, shadow) in [(&host, &far), (&near_host, &near)] {
                shadow.SetMask(&mask)?;
                host.SetShadow(shadow)?;
            }
            self.shadows.insert(Box::new(Shadows {
                host,
                far,
                near,
                mask,
            }))
        };
        let bounds = shadow_bounds(model);
        if self.frame.is_none() {
            shadows
                .host
                .SetOffset(Vector3::new(bounds.x * scale, bounds.y * scale, 0.))?;
            shadows
                .host
                .SetSize(Vector2::new(bounds.width * scale, bounds.height * scale))?;
            shadows.mask.SetInsetScales(model.radius * scale / 64.)?;
        }
        let styles = afterglow::shadows(model.afterglow, bounds.height, model.shadow);
        for (shadow, style) in [&shadows.far, &shadows.near].into_iter().zip(styles) {
            shadow.SetColor(frame::color(style.rgb, 1.))?;
            shadow.SetOffset(Vector3::new(0., style.offset * scale, 0.))?;
            shadow.SetBlurRadius(style.blur_radius * scale)?;
            shadow.SetOpacity(style.opacity)?;
        }
        Ok(())
    }
}

fn rounded_clip(c: &Compositor, size: Vector2, radius: f32) -> Result<CompositionGeometricClip> {
    let rounded = c.CreateRoundedRectangleGeometry()?;
    rounded.SetSize(size)?;
    rounded.SetCornerRadius(Vector2::new(radius, radius))?;
    c.CreateGeometricClipWithGeometry(&rounded)
}

struct Cached {
    layer: Layer,
    model: Model,
    retiring: Option<Instant>,
    closing_app: bool,
}

struct Curves {
    lift: Vector3KeyFrameAnimation,
    expand: Vector3KeyFrameAnimation,
    start_open: Vector3KeyFrameAnimation,
    retreat: Vector3KeyFrameAnimation,
    swing: Vector3KeyFrameAnimation,
    down: Vector3KeyFrameAnimation,
    up: Vector3KeyFrameAnimation,
    launcher: Vector3KeyFrameAnimation,
    highlight: ScalarKeyFrameAnimation,
    tilt: ScalarKeyFrameAnimation,
    speed: f32,
    calm: bool,
}

impl Curves {
    fn new(c: &Compositor, speed: f32, calm: bool) -> Result<Self> {
        let smooth =
            c.CreateCubicBezierEasingFunction(Vector2::new(0.16, 0.8), Vector2::new(0.2, 1.))?;
        let ease =
            c.CreateCubicBezierEasingFunction(Vector2::new(0.25, 0.1), Vector2::new(0.25, 1.))?;
        // StartAnimation snapshots parameters for each target. Pointer moves
        // only change the goal, with no new easing objects or timeline edits.
        let tween = |ms, curve: &CubicBezierEasingFunction| -> Result<_> {
            let timeline = c.CreateVector3KeyFrameAnimation()?;
            timeline.SetDuration(transitions::span(ms, speed))?;
            timeline.InsertExpressionKeyFrameWithEasingFunction(1., h!("goal"), curve)?;
            Ok(timeline)
        };
        let highlight = c.CreateScalarKeyFrameAnimation()?;
        highlight.SetDuration(transitions::span(150., speed))?;
        highlight.InsertExpressionKeyFrameWithEasingFunction(1., h!("goal"), &ease)?;
        let tilt = c.CreateScalarKeyFrameAnimation()?;
        tilt.SetDuration(millis(TILT_MS))?;
        tilt.InsertExpressionKeyFrameWithEasingFunction(1., h!("goal"), &smooth)?;
        Ok(Self {
            lift: spring(c, FOLLOW.calm(calm), speed)?,
            expand: spring(c, PANEL.calm(calm), speed)?,
            start_open: spring(c, START_OPEN.calm(calm), speed)?,
            retreat: spring(c, RETREAT, speed)?,
            swing: spring(c, SWING.calm(calm), speed)?,
            down: spring(c, PRESS, speed)?,
            up: spring(c, BOUNCE.calm(calm), speed)?,
            launcher: tween(110., &smooth)?,
            highlight,
            tilt,
            speed,
            calm,
        })
    }
}

// One renderer per UI session. Windows own their targets independently, so
// hiding desktop widgets never tears down either monitor's compositor.
pub(crate) struct Renderer {
    titles: RefCell<Option<transitions::TitleClock>>,
    painter: Painter,
    compositor: Compositor,
    curves: RefCell<Rc<Curves>>,
    filters: RefCell<Vec<(f32, f32, CompositionEffectFactory)>>,
    matte: RefCell<Option<CompositionSurfaceBrush>>,
}

impl Renderer {
    pub(crate) fn new() -> Result<Rc<Self>> {
        let compositor = Compositor::new()?;
        Ok(Rc::new(Self {
            painter: Painter::new(&compositor)?,
            titles: RefCell::default(),
            filters: RefCell::default(),
            matte: RefCell::default(),
            curves: RefCell::new(Rc::new(Curves::new(&compositor, 1., false)?)),
            compositor,
        }))
    }

    // Each layer needs its own brush and clip. The immutable effect graph
    // and the shadow source belong to the compositor shared by both displays.
    fn filter(&self, deviation: f32, saturation: f32) -> Result<CompositionEffectFactory> {
        if let Some((_, _, factory)) = self
            .filters
            .borrow()
            .iter()
            .find(|(d, s, _)| *d == deviation && *s == saturation)
        {
            return Ok(factory.clone());
        }
        let effect = backdrop::factory(&self.compositor, deviation, saturation)?;
        let mut filters = self.filters.borrow_mut();
        if filters.len() >= 8 {
            filters.remove(0);
        }
        filters.push((deviation, saturation, effect.clone()));
        Ok(effect)
    }

    fn curves(&self, speed: f32, calm: bool) -> Result<Rc<Curves>> {
        let mut cached = self.curves.borrow_mut();
        if cached.speed != speed || cached.calm != calm {
            *cached = Rc::new(Curves::new(&self.compositor, speed, calm)?);
        }
        Ok(cached.clone())
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        let _ = self.compositor.Close();
    }
}

pub struct Scene {
    pub(crate) longest_title: f32,
    selection: Option<usize>,
    target: DesktopWindowTarget,
    root: ContainerVisual,
    curves: Rc<Curves>,
    lenses: [Option<launcher::Lens>; 2],
    cache: Vec<Cached>,
    spare: Vec<Cached>,
    scale: f32,
    motion: bool,
    overlay: bool,
    pub backdrop_failed: bool,
    pub(crate) renderer: Rc<Renderer>,
}

impl Scene {
    // Changing the level never rebuilds either display's layout, text, icons
    // or Direct2D surfaces. Both feathers inherit the pill's clip and motion.
    pub fn update_glow(&self, levels: crate::sources::GlowLevels) -> Result<()> {
        for entry in &self.cache {
            if entry.retiring.is_some() {
                continue;
            }
            if let Some(glow) = &entry.layer.glow
                && let Some(level) = levels.for_layer(&entry.model.key)
            {
                glow.update(glow.style.response(level))?;
            }
        }
        Ok(())
    }

    pub(crate) fn new(hwnd: HWND, overlay: bool, renderer: &Rc<Renderer>) -> Result<Self> {
        let compositor = &renderer.compositor;
        let desktop: ICompositorDesktopInterop = compositor.cast()?;
        // Keep the desktop card below native DWM thumbnail content.
        // SAFETY: The current UI thread owns the dispatcher and window.
        let target = unsafe { desktop.CreateDesktopWindowTarget(hwnd, !overlay) }?;
        let root = compositor.CreateContainerVisual()?;
        target.SetRoot(&root)?;
        Ok(Self {
            target,
            root,
            selection: None,
            longest_title: 0.,
            curves: renderer.curves.borrow().clone(),
            lenses: [None, None],
            renderer: renderer.clone(),
            cache: Vec::new(),
            spare: Vec::new(),
            scale: 0.,
            motion: true,
            overlay,
            backdrop_failed: false,
        })
    }

    pub(crate) fn visible_models(&self) -> impl Iterator<Item = (&Model, Option<f32>, bool)> {
        self.cache.iter().map(|entry| {
            let pivot = entry
                .layer
                .opening
                .filter(|_| entry.retiring.is_none())
                .map(|opening| opening.pivot_y);
            (&entry.model, pivot, entry.retiring.is_none())
        })
    }

    pub(crate) fn hardware(&self) -> bool {
        self.renderer.painter.hardware()
    }

    pub(crate) fn launcher_pointer(&mut self, strip: usize, position: f32) {
        if let Some(lens) = &mut self.lenses[strip] {
            lens.move_to(position * self.scale);
            lens.fallback(&self.cache, self.scale, strip);
        }
    }

    /// Only a live, non-retiring preview ghost may receive a frame. Inherit its
    /// actual animated transform rather than estimating the rotation per tick.
    pub(crate) fn drag_target(&self, window: isize) -> Option<(&SpriteVisual, &Painter)> {
        self.cache.iter().rev().find_map(|entry| {
            (entry.retiring.is_none()
                && matches!(entry.model.effect, Effect::Ghost { .. })
                && entry
                    .model
                    .key
                    .strip_prefix("drag:tip:")?
                    .parse::<isize>()
                    .ok()?
                    == window)
                .then_some((&entry.layer.visual, &self.renderer.painter))
        })
    }

    pub(crate) fn next_retirement(&self) -> Option<Instant> {
        self.cache
            .iter()
            .filter_map(|entry| {
                entry
                    .retiring
                    .or_else(|| entry.layer.opening.map(|opening| opening.until))
            })
            .min()
    }

    // The compositor advances existing animations independently. Reconcile
    // even identical layers while an exit or click still needs cleanup.
    pub(crate) fn widgets_unchanged(&self, view: &View, scale: f32) -> bool {
        self.scale == scale
            && self.motion == view.motion
            && self.curves.speed == view.speed
            && self.curves.calm == view.calm
            && view.ripple.is_none()
            && self.cache.len() == view.layers.len()
            && self.cache.iter().zip(&view.layers).all(|(old, new)| {
                old.retiring.is_none()
                    && old.layer.opening.is_none()
                    && old.layer.ripples.is_empty()
                    && old.model == *new
            })
    }

    pub(crate) fn text_position(&self, x: f32, y: f32) -> Option<u32> {
        self.renderer.painter.text_position(
            self.cache
                .iter()
                .filter(|entry| entry.retiring.is_none())
                .map(|entry| &entry.model),
            x,
            y,
        )
    }

    pub(crate) fn sync_titles(&self, longest: f32) -> Result<()> {
        let mut clock = self.renderer.titles.borrow_mut();
        if let Some(active) = clock.as_mut() {
            active.sync(longest)?;
            if longest == 0. {
                *clock = None;
            }
        }
        Ok(())
    }

    pub fn render(&mut self, view: &mut View, scale: f32) -> Result<()> {
        self.longest_title = 0.;
        view.buffers.begin_paint();
        let c = &self.renderer.compositor;
        let children = self.root.Children()?;
        let now = Instant::now();
        if self.curves.calm != view.calm || self.curves.speed != view.speed {
            self.curves = self.renderer.curves(view.speed, view.calm)?;
        }
        let rebuild = self.scale != scale || self.motion != view.motion;
        let restoring = rebuild && self.scale > 0.;
        if rebuild {
            children.RemoveAll()?;
            self.cache.clear();
            self.scale = scale;
            self.motion = view.motion;
        }
        // Desktop mode splits the strips across two scenes. Allocate only the
        // bindings actually used by this scene. In windowed mode both can coexist.
        let mut peak_changed = [false; 2];
        let mut rebind = [false; 2];
        for (strip, lens) in self.lenses.iter_mut().enumerate() {
            let input = view.launcher_lenses[strip].filter(|_| view.motion);
            if let Some(input) = input
                && lens.as_ref().is_none_or(|old| old.layout != input.layout)
            {
                *lens = Some(launcher::Lens::new(c, input.layout));
                rebind[strip] = true;
            }
            if let Some(lens) = lens {
                peak_changed[strip] = lens.update(input, scale, view.speed) || rebind[strip];
            }
        }
        let mut next = std::mem::take(&mut self.spare);
        next.reserve(view.layers.len());
        let before = self.cache.len();
        self.cache
            .retain(|v| v.retiring.is_none_or(|deadline| deadline > now));
        let mut reorder = before != self.cache.len()
            || before < view.layers.len()
            || self
                .cache
                .iter()
                .zip(&view.layers)
                .any(|(a, b)| a.model.key != b.key);
        let panel_open = view
            .layers
            .iter()
            .any(|layer| layer.key.starts_with("panel:"));
        if view
            .layers
            .first()
            .is_none_or(|layer| layer.key != "wallpaper")
        {
            self.renderer.painter.release_wall();
        }
        let attached = view
            .layers
            .iter()
            .any(|m| matches!(m.effect, Effect::Attached { .. }));
        let showing_bar = attached || view.layers.iter().any(|layer| layer.wave.is_some());
        let had_attached = self
            .cache
            .iter()
            .any(|v| v.retiring.is_none() && matches!(v.model.effect, Effect::Attached { .. }));
        let had_bar = had_attached
            || self
                .cache
                .iter()
                .any(|entry| entry.model.wave.is_some() && entry.retiring.is_none());
        if self.motion
            && had_bar
            && !showing_bar
            && Rect::new(0., 0., view.width, view.height).contains(view.cursor.0, view.cursor.1)
        {
            let mut farthest = 0f32;
            for wave in self
                .cache
                .iter_mut()
                .filter(|v| v.retiring.is_none())
                .filter_map(|v| v.model.wave.as_mut())
            {
                wave.retarget(wave.edge.axes(view.cursor.0, view.cursor.1).0);
                farthest = farthest.max(wave.distance);
            }
            for wave in self.cache.iter_mut().filter_map(|v| v.model.wave.as_mut()) {
                wave.farthest = farthest;
            }
        }
        // In a stable scene the matching item is now at the end each time.
        self.cache.reverse();
        let mut group_drop = None;
        let mut media = None;
        let mut wave_timeline = None;
        let close_shift = if self.motion
            && !view.calm
            && showing_bar
            && !view.closed_launchers.is_empty()
            && self
                .cache
                .iter()
                .any(|v| v.retiring.is_none() && launcher::closed(&v.model, &view.closed_launchers))
        {
            let shift = spring(c, FOLLOW, view.speed)?;
            shift.SetDelayTime(transitions::span(droplet::REFLOW, view.speed))?;
            Some(shift)
        } else {
            None
        };
        let liquid_colour = view.liquid_colour();
        for (index, mut model) in view.layers.drain(..).enumerate() {
            let snap_bar = view.theme_changed && taskbar_layer(&model);
            let r = model.bounds;
            if r.width <= 0. || r.height <= 0. {
                continue;
            }
            if matches!(model.effect, Effect::Pill { .. }) {
                if model.key == "bar:pill" {
                    media = Some(model.effect);
                }
                group_drop = model
                    .wave
                    .filter(|_| model.drop_id != 0)
                    .map(|w| (w, model.drop_id));
            }
            // The five equaliser faces loop independently. Their containing
            // visuals share the media island's lift, press and reflow state.
            let pulse = if let Effect::Pulse { index } = model.effect {
                if let Some(parent) = media {
                    model.effect = parent;
                }
                Some(index)
            } else {
                None
            };
            let mut old = self
                .cache
                .iter()
                .rposition(|v| {
                    v.model.key == model.key
                        || matches!(
                            (v.model.effect, model.effect),
                            (Effect::Attached { .. }, Effect::Attached { .. })
                        )
                })
                .map(|index| self.cache.swap_remove(index));
            // A changed meter often shares a frame with dozens of identical
            // icon faces. Keep their bindings, even while a hop is in flight.
            if model.wave.is_some()
                && !view.theme_changed
                && model.key != "bar:pill"
                && group_drop.is_none()
                && view.ripple.is_none()
                && !peak_changed[LauncherLens::strip(&model)]
                && let Some(entry) = old.take_if(|entry| {
                    entry.retiring.is_none()
                        && entry.layer.ripples.is_empty()
                        && entry.model == model
                })
            {
                view.buffers.recycle(model.items);
                next.push(entry);
                continue;
            }
            let framed = frame::supported(&model);
            let shade = frame::shade(&model, scale);
            let empty = frame::empty_face(&model);
            let brush_only = empty || shade.is_some();
            let resized = old.as_ref().is_some_and(|v| {
                v.model.bounds.width != r.width || v.model.bounds.height != r.height
            });
            if old.as_ref().is_some_and(|v| {
                v.closing_app
                    || (view.theme_changed
                        && v.model.wave.map(|w| w.edge) != model.wave.map(|w| w.edge))
                    || (resized
                        && !framed
                        && !matches!(
                            model.effect,
                            Effect::Selection | Effect::Pill { .. } | Effect::SampleWindow { .. }
                        ))
                    || v.layer.frame.is_some() != framed
                    || v.layer.surface.is_none() != brush_only
                    || matches!(v.model.effect, Effect::Attached { .. })
                        != matches!(model.effect, Effect::Attached { .. })
                    || v.model.wave.is_some() != model.wave.is_some()
                    || matches!(v.model.effect, Effect::Launcher { .. })
                        != matches!(model.effect, Effect::Launcher { .. })
            }) {
                old = None;
                reorder = true;
            }
            let fresh = old.is_none();
            let opening = fresh
                || (model.key == "notice"
                    && old.as_ref().is_some_and(|item| {
                        item.retiring.is_none() && item.model.revision != model.revision
                    }));
            let pivot = popout_pivot(
                &model,
                view.cursor,
                opening && self.motion && !view.calm && !restoring,
            );
            let (mut layer, prior, reopening) = if let Some(mut item) = old {
                // The temporary shoulder must not crop the settled shadow, the
                // next panel size or a reversal. Keep the rounded viewport clip.
                if item.layer.opening.is_some_and(|opening| {
                    opening.until <= now
                        || resized
                        || item.retiring.is_some()
                        || item.model.key != model.key
                }) {
                    item.layer.visual.SetClip(None::<&CompositionClip>)?;
                    item.layer.opening = None;
                }
                if resized {
                    item.layer.resize(r, scale)?;
                }
                (item.layer, Some(item.model), item.retiring.is_some())
            } else {
                let mut layer = Layer::new(
                    c,
                    &self.renderer.painter,
                    r,
                    scale,
                    model.wave.is_some(),
                    model.effect,
                    brush_only,
                )?;
                if framed {
                    layer.frame = Some(Box::new(frame::Frame::new(
                        c,
                        &layer,
                        &model,
                        scale,
                        self.motion && !restoring && !snap_bar && pivot.is_none(),
                    )?));
                }
                reorder = true;
                (layer, None, false)
            };
            if model.key == "panel:switch" {
                let cursor = Vector2::new(view.cursor.0 - r.x, view.cursor.1 - r.y);
                layer.switch_focus(
                    &self.renderer.painter.device,
                    view.switch_grid,
                    cursor,
                    liquid_colour,
                    scale,
                    view.speed,
                )?;
            } else if matches!(model.effect, Effect::Preview { .. }) || layer.preview_rim.is_some()
            {
                let speed = (self.motion && !restoring).then_some(view.speed);
                layer.preview_focus(
                    c,
                    &self.renderer.painter.device,
                    model.effect,
                    liquid_colour,
                    scale,
                    speed,
                )?;
            }
            let bind_rim = if let Some(frame) = &mut layer.frame {
                frame.prepare_resize(c, &layer.visual, layer.shadows.as_deref(), &model, scale)?
            } else {
                false
            };
            let fade = local_fade(&model);
            let strip = LauncherLens::strip(&model);
            if matches!(model.effect, Effect::Launcher { .. })
                && (fresh
                    || resized
                    || peak_changed[strip]
                    || prior.as_ref().is_some_and(|p| p.bounds != r))
            {
                let peak = if launcher::magnifies(&model) {
                    view.launcher_lenses[strip].map_or(1., |lens| lens.peak)
                } else {
                    1.16
                };
                let layout =
                    view.launcher_lenses[strip].map_or(LauncherLayout::Row, |lens| lens.layout);
                let (x, y) = layout.pivot(r, view.width, view.height, peak);
                layer
                    .face
                    .SetCenterPoint(Vector3::new(x * scale, y * scale, 0.))?;
            }
            if self.motion && (fresh || rebind[strip]) && launcher::magnifies(&model) {
                self.lenses[strip]
                    .get_or_insert_with(|| launcher::Lens::new(c, LauncherLayout::Row))
                    .bind(&layer);
            }
            if fade != prior.as_ref().and_then(local_fade) {
                layer.mask_edge(c, fade, scale)?;
            }
            if self.motion
                && let Some(index) = pulse
            {
                if fresh {
                    self.pulse(&layer.face, index)?;
                }
                if let Some(wave) = model.wave
                    && prior.as_ref().is_none_or(|p| {
                        p.bounds != r || p.wave.is_none_or(|w| w.centre != wave.centre)
                    })
                {
                    layer.visual.SetCenterPoint(Vector3::new(
                        (wave.centre.0 - r.x) * scale,
                        (wave.centre.1 - r.y) * scale,
                        0.,
                    ))?;
                }
            }
            if prior.as_ref().is_none_or(|p| p.backdrop != model.backdrop) {
                if let Some(old) = layer.frost.take() {
                    layer.viewport().Children()?.Remove(&old)?;
                }
                if let Some(area) = model.backdrop
                    && !self.backdrop_failed
                {
                    let deviation = area.deviation * scale;
                    let saturation = area.saturation;
                    if self
                        .renderer
                        .filter(deviation, saturation)
                        .and_then(|factory| layer.backdrop(c, &factory, area, scale, self.overlay))
                        .is_err()
                    {
                        self.backdrop_failed = true;
                    }
                }
            }
            if prior.as_ref().is_none_or(|p| {
                p.shadow != model.shadow
                    || p.afterglow != model.afterglow
                    || p.radius != model.radius
                    || (model.shadow > 0. && shadow_bounds(p) != shadow_bounds(&model))
            }) {
                layer.shadow(c, &mut self.renderer.matte.borrow_mut(), &model, scale)?;
            }
            if model.underlight.is_some() || layer.underlight.is_some() {
                layer.sync_underlight(c, &model, prior.as_ref(), scale, &self.curves.highlight)?;
            }
            if snap_bar {
                // Reuse the painted surface, but never inherit a retiring dock's
                // scale, delay or off-screen position on a new theme.
                if !fresh {
                    layer.host.SetOffset(Vector3::default())?;
                    layer.host.SetScale(zoom(1.))?;
                    layer.host.SetOpacity(1.)?;
                    layer
                        .visual
                        .SetOffset(layer_offset(model.effect, r, scale, 0.))?;
                    layer.visual.SetScale(zoom(1.))?;
                    if let Effect::Launcher { open, .. } = model.effect {
                        layer
                            .face
                            .SetRotationAngleInDegrees(if open { 90. } else { 0. })?;
                    }
                    if matches!(model.effect, Effect::Launcher { .. })
                        || model.key.starts_with("marker:")
                    {
                        layer.face.SetOffset(Vector3::default())?;
                    }
                }
            } else if self.motion
                && !restoring
                && (fresh || reopening)
                && let Some(wave) = model.wave
            {
                if !had_bar {
                    self.wave(&layer, wave, true, fresh, &mut wave_timeline)?;
                    if fresh
                        && wave.travel.is_none()
                        && (matches!(model.effect, Effect::Launcher { .. })
                            || model.key.starts_with("marker:"))
                    {
                        self.rise(&layer, wave, r)?;
                    }
                } else if had_attached || reopening {
                    // The returning owner may still be fading behind its panel.
                    if fresh {
                        layer.host.SetOpacity(0.)?;
                    }
                    self.fade_visibility(&layer.host, true)?;
                }
            }
            if prior.as_ref().is_none_or(|p| p.titles != model.titles) {
                layer.face.Children()?.RemoveAll()?;
                if let Some(glow) = &layer.glow {
                    glow.attach(&layer.face)?;
                }
                let mut longest = 0_f32;
                for title in &model.titles {
                    let restart = layer.title_travel == 0.
                        || !prior.as_ref().is_some_and(|p| {
                            p.titles
                                .iter()
                                .any(|old| old.text == title.text && old.bounds.y == title.bounds.y)
                        });
                    let travel =
                        self.marquee(&layer.face, title, model.key.starts_with("bar:"), restart)?;
                    longest = longest.max(travel);
                }
                layer.title_travel = longest;
            }
            self.longest_title = self.longest_title.max(layer.title_travel);
            if matches!(model.key.as_str(), "bar:pill" | "bar:discord") {
                let style = if model.key == "bar:discord" {
                    view.discord_glow
                } else {
                    view.media_glow
                };
                layer.sync_glow(c, &self.renderer.painter, style, r, scale, resized)?;
            }
            if bind_rim
                || resized
                || prior.as_ref().is_none_or(|p| {
                    p.items != model.items
                        || p.afterglow != model.afterglow
                        || p.monochrome != model.monochrome
                })
            {
                let skip = match &layer.frame {
                    Some(frame) => {
                        frame.style(c, &model, prior.as_ref().filter(|_| !bind_rim), scale)?
                    }
                    None => 0,
                };
                if let Some(color) = shade {
                    layer.face.SetBrush(&c.CreateColorBrushWithColor(color)?)?;
                } else if empty {
                    if !fresh
                        && prior
                            .as_ref()
                            .is_some_and(|p| frame::shade(p, scale).is_some())
                    {
                        layer.face.SetBrush(None::<&CompositionBrush>)?;
                    }
                } else {
                    let density = scale * launcher::density(model.effect);
                    self.renderer
                        .painter
                        .paint(layer.surface()?, density, |canvas| {
                            canvas.draw_layer(
                                &model.items[skip..],
                                model.afterglow.filter(|_| skip == 0),
                                model.monochrome,
                            )
                        })?;
                }
            }
            // Treat a theme's geometry as the initial pose. Keep cached paint,
            // lens bindings and ordinary in-theme animation state intact.
            let previous_pose = prior.as_ref().filter(|_| !snap_bar);
            self.layout_frame(
                &layer,
                &model,
                previous_pose,
                reopening,
                panel_open,
                // Open the final layout once. A simultaneous frame expansion
                // and page fade would compound the preview's scale and opacity.
                restoring || snap_bar || pivot.is_some(),
            )?;
            // DPI or preference changes recreate surfaces in place without
            // manufacturing a new open, launch or capture event.
            if let Some((x, y)) = pivot {
                layer.visual.SetCenterPoint(Vector3::new(
                    r.width * scale * x,
                    r.height * scale * y,
                    0.,
                ))?;
                transitions::show_preview(c, &layer.visual, view.speed)?;
                // The height crests after the shoulder flattens. Release both
                // the temporary clip and the HWND headroom on the same redraw.
                layer.opening = Some(Opening {
                    until: Instant::now()
                        + transitions::elapsed(transitions::span(PREVIEW_MS, view.speed)),
                    pivot_y: y,
                });
            } else if restoring && matches!(model.effect, Effect::Flight { .. }) {
                layer.visual.SetOpacity(0.)?;
            } else if !(restoring
                && matches!(
                    model.effect,
                    Effect::SampleWindow { .. }
                        | Effect::Popup { .. }
                        | Effect::Preview { .. }
                        | Effect::Companion { .. }
                        | Effect::Shade
                ))
                && (reopening || previous_pose.is_none_or(|p| animate_change(p, &model)))
            {
                self.animate(
                    &layer,
                    &model,
                    previous_pose,
                    reopening && !snap_bar,
                    fresh || snap_bar,
                    close_shift.as_ref(),
                )?;
            }
            let group =
                group_drop.filter(|(wave, _)| model.wave.is_some_and(|m| m.centre == wave.centre));
            if let Some((_, id)) = group {
                model.drop_id = id;
            }
            self.gesture(&layer, &model, prior.as_ref(), group.map(|(wave, _)| wave))?;
            let click = view
                .ripple
                .filter(|(i, _)| *i == index)
                .map(|(_, wave)| wave);
            if self.motion && (click.is_some() || !layer.ripples.is_empty()) {
                layer.update_ripples(c, scale, view.speed, now, click)?;
            }
            if let Some(previous) = prior {
                view.buffers.recycle(previous.items);
            }
            next.push(Cached {
                model,
                layer,
                retiring: None,
                closing_app: false,
            });
        }
        while let Some(mut item) = self.cache.pop() {
            let sample = matches!(item.model.effect, Effect::SampleWindow { .. });
            if !self.motion
                || view.fullscreen_client
                || (view.theme_changed && taskbar_layer(&item.model))
                // Replacing the newspaper list pops in the new section directly.
                || item.model.key.starts_with("news:section:")
                // Never reveal stale icon placeholders as live previews detach.
                || item.model.key == "panel:switch"
                || (item.model.key.starts_with("tip:")
                    && (panel_open || next.iter().any(|v| {
                        v.model.key.starts_with("tip:") || v.model.key.starts_with("drag:")
                            || v.model.key == "menu"
                    })))
                || (sample
                    && next
                        .iter()
                        .any(|v| matches!(v.model.key.as_str(), "game" | "resume")))
                || (panel_open
                    && (item.model.key.starts_with("panel:")
                        || matches!(item.model.effect, Effect::Shade)))
            {
                continue;
            }
            if item.closing_app && (!showing_bar || launcher::returned(&item.model, &next)) {
                reorder = true;
                continue;
            }
            if item.retiring.is_none() {
                let duration = if let Some(wave) = item.model.wave {
                    if showing_bar
                        && launcher::closed(&item.model, &view.closed_launchers)
                        && next
                            .iter()
                            .any(|v| v.retiring.is_none() && v.model.key == "bar:apps")
                        && !launcher::returned(&item.model, &next)
                    {
                        item.closing_app = true;
                        reorder = true;
                        launcher::sink(c, &item.layer, wave.edge, view.speed, view.calm)?
                    } else if showing_bar {
                        // make_room removes the owner and any neighbours which
                        // would leave the screen. Retain only their visuals under
                        // the incoming panel for the CSS opacity transition.
                        let owner = transitions::owner(&item.model.key);
                        if !attached
                            || next
                                .iter()
                                .any(|v| v.retiring.is_none() && v.model.key == owner)
                        {
                            continue;
                        }
                        self.fade_visibility(&item.layer.host, false)?;
                        transitions::elapsed(self.curves.highlight.Duration()?)
                    } else {
                        self.wave(&item.layer, wave, false, false, &mut wave_timeline)?
                    }
                } else if let Effect::Attached { anchor } = item.model.effect {
                    self.retreat(&item.layer, anchor, item.model.radius)?
                } else if matches!(item.model.effect, Effect::Companion { .. }) {
                    self.companion(&item.layer.visual, false)?;
                    transitions::elapsed(self.companion_duration())
                } else if matches!(item.model.effect, Effect::Shade) {
                    self.fade_visibility(&item.layer.visual, false)?;
                    transitions::elapsed(self.curves.highlight.Duration()?)
                } else if sample
                    || (matches!(
                        item.model.effect,
                        Effect::Popup { .. } | Effect::Preview { .. }
                    ) && item.model.key != "menu")
                {
                    let duration = transitions::span(EXIT_MS as f32, view.speed);
                    popup(c, &item.layer.visual, false, duration)?;
                    transitions::elapsed(duration)
                } else {
                    continue;
                };
                item.retiring = Some(now + duration);
            }
            if item.retiring.is_some_and(|t| t > now) {
                if item.model.wave.is_some() && showing_bar {
                    let index = next
                        .iter()
                        .position(|v| {
                            matches!(v.model.effect, Effect::Attached { .. } | Effect::Shade)
                        })
                        .unwrap_or(next.len());
                    next.insert(index, item);
                } else if sample {
                    // Keep only the visual until vanish ends. Placing it on
                    // top of the bar would obscure the control that restores it.
                    let index = next
                        .iter()
                        .take_while(|v| transitions::below_tray(&v.model))
                        .count();
                    next.insert(index, item);
                } else {
                    next.push(item)
                }
            }
        }
        if reorder || before != next.len() {
            children.RemoveAll()?;
            for item in &next {
                children.InsertAtTop(&item.layer.host)?
            }
        }
        self.spare = std::mem::replace(&mut self.cache, next);
        self.selection = self
            .cache
            .iter()
            .rposition(|item| item.retiring.is_none() && item.layer.preview_rim.is_some());
        self.point_selection(view.cursor);
        self.tick_selection()?;
        for (strip, lens) in self.lenses.iter_mut().enumerate() {
            if let Some(lens) = lens {
                lens.fallback(&self.cache, self.scale, strip);
            }
        }
        // Old models no longer retain the previous page's pictures.
        self.renderer.painter.release_unused_images();
        Ok(())
    }

    fn animate(
        &self,
        layer: &Layer,
        m: &Model,
        prior: Option<&Model>,
        reopening: bool,
        fresh: bool,
        close_shift: Option<&Vector3KeyFrameAnimation>,
    ) -> Result<()> {
        let v = &layer.visual;
        let r = m.bounds;
        let offset = |dy: f32| layer_offset(m.effect, r, self.scale, dy);
        if !self.motion {
            v.SetOffset(offset(0.))?;
            match m.effect {
                Effect::Selection => v.SetOpacity(0.)?,
                Effect::Ghost { tilt } => {
                    v.SetOpacity(0.95)?;
                    v.SetRotationAngleInDegrees(tilt.clamp(-10., 10.))?;
                }
                _ => {}
            }
            if let Effect::Launcher {
                zoom: factor, open, ..
            } = m.effect
            {
                layer.face.SetScale(zoom(factor))?;
                layer
                    .face
                    .SetRotationAngleInDegrees(if open { 90. } else { 0. })?;
            }
            return Ok(());
        }
        let c = &self.renderer.compositor;
        let speed = self.curves.speed;
        let previous = prior.map(|a| a.effect);
        let animate = |target: &SpriteVisual,
                       key: &HSTRING,
                       curve: &Vector3KeyFrameAnimation,
                       goal: Vector3| {
            curve.SetVector3Parameter(h!("goal"), goal)?;
            target.StartAnimation(key, curve)
        };
        let reflow = close_shift
            .filter(|_| m.key.starts_with("launcher:") || m.key.starts_with("marker:"))
            .unwrap_or(&self.curves.lift);
        let follow_island = || {
            if m.wave.is_some() && prior.is_some_and(|p| displaced(p.bounds, r)) {
                animate(v, h!("Offset"), reflow, offset(0.))
            } else {
                v.SetOffset(offset(0.))
            }
        };
        match m.effect {
            Effect::Selection => {
                // With motion enabled this layer is the only selection outline.
                v.SetOpacity(1.)?;
                if prior.is_some_and(|p| move_selection(p, m)) {
                    animate(v, h!("Offset"), &self.curves.lift, offset(0.))?;
                } else {
                    v.StopAnimation(h!("Offset"))?;
                    v.SetOffset(offset(0.))?;
                }
            }
            Effect::Ghost { tilt } => {
                v.SetOffset(offset(0.))?;
                if fresh {
                    v.SetOpacity(0.95)?;
                }
                if previous != Some(m.effect) {
                    self.curves
                        .tilt
                        .SetScalarParameter(h!("goal"), tilt.clamp(-10., 10.))?;
                    v.StartAnimation(h!("RotationAngleInDegrees"), &self.curves.tilt)?;
                }
            }
            Effect::Shade => {
                if fresh {
                    v.SetOpacity(0.)?;
                }
                self.fade_visibility(v, true)?;
            }
            Effect::Companion { pivot } => {
                v.SetOffset(offset(0.))?;
                v.SetCenterPoint(Vector3::new(
                    r.width * self.scale * 0.5,
                    pivot * r.height * self.scale,
                    0.,
                ))?;
                if fresh {
                    v.SetOpacity(0.)?;
                    v.SetScale(zoom(0.95))?;
                }
                if fresh || reopening {
                    self.companion(v, true)?;
                }
            }
            Effect::Pill {
                hover,
                pressed,
                top,
            } => {
                let lift = if !hover {
                    0.
                } else if top {
                    -LIFT
                } else {
                    LIFT
                };
                if prior.is_none() {
                    v.SetOffset(offset(lift))?;
                    v.SetScale(zoom(if pressed { PRESS_SCALE } else { 1. }))?;
                    return Ok(());
                }
                if prior.is_some_and(|p| displaced(p.bounds, r))
                    || !matches!(previous, Some(Effect::Pill { hover: h, top: t, .. }) if h == hover && t == top)
                {
                    animate(v, h!("Offset"), &self.curves.lift, offset(lift))?;
                } else if prior.is_some_and(|p| p.bounds.x != r.x || p.bounds.y != r.y) {
                    v.SetOffset(offset(lift))?;
                }
                if !matches!(previous, Some(Effect::Pill { pressed: p, .. }) if p == pressed) {
                    let spring = if pressed {
                        &self.curves.down
                    } else {
                        &self.curves.up
                    };
                    animate(
                        v,
                        h!("Scale"),
                        spring,
                        zoom(if pressed { PRESS_SCALE } else { 1. }),
                    )?;
                }
            }
            Effect::SampleWindow { from } => {
                self.sample_window(v, m, from, prior, reopening)?;
            }
            Effect::Preview {
                pivot_x, pivot_y, ..
            } => {
                v.SetOffset(offset(0.))?;
                v.SetCenterPoint(Vector3::new(
                    r.width * self.scale * pivot_x,
                    r.height * self.scale * pivot_y,
                    0.,
                ))?;
                if reopening {
                    popup(c, v, true, transitions::span(ENTER_MS as f32, speed))?;
                }
            }
            Effect::Popup { quick, pivot } => {
                v.SetOffset(offset(0.))?;
                v.SetCenterPoint(Vector3::new(
                    r.width * self.scale / 2.,
                    pivot * r.height * self.scale,
                    0.,
                ))?;
                let replacement =
                    m.key == "notice" && prior.is_some_and(|old| old.revision != m.revision);
                if fresh || reopening || replacement {
                    if m.key == "panel:switch" && !self.curves.calm {
                        return transitions::show_switcher(c, v, speed);
                    }
                    if !reopening {
                        v.SetOpacity(if m.key == "panel:switch" { 1. } else { 0. })?;
                        v.SetScale(zoom(0.945))?;
                    }
                    popup(
                        c,
                        v,
                        true,
                        transitions::span((if quick { 84 } else { ENTER_MS }) as f32, speed),
                    )?;
                }
            }
            Effect::Highlight { active } => {
                let opacity = f32::from(active);
                if prior.is_none() {
                    v.SetOpacity(opacity)?;
                } else {
                    if prior.is_some_and(|p| p.bounds != r) {
                        v.SetOffset(offset(0.))?;
                    }
                    if previous != Some(m.effect) {
                        let fade = &self.curves.highlight;
                        fade.SetScalarParameter(h!("goal"), opacity)?;
                        v.StartAnimation(h!("Opacity"), fade)?;
                    }
                }
            }

            Effect::Launcher {
                button_height,
                zoom: factor,
                pressed,
                hop,
                open,
            } => {
                let button = &layer.content;
                let edge = m.wave.map_or(BarEdge::Bottom, |w| w.edge);
                let (dx, dy) = edge.offset(0., button_height);
                let pivot = Vector3::new(
                    (r.width + dx) * self.scale * 0.5,
                    (r.height + dy) * self.scale * 0.5,
                    0.,
                );
                if !matches!(previous, Some(Effect::Launcher { button_height: h, .. }) if h == button_height)
                    || prior.and_then(|p| p.wave).is_some_and(|w| w.edge != edge)
                {
                    v.SetCenterPoint(pivot)?;
                }
                if let Some((_, kind)) = hop
                    && (!fresh || kind == glass_ui::motion::Hop::Opened)
                    && !matches!(previous, Some(Effect::Launcher { hop: current, .. }) if current == hop)
                {
                    button.SetCenterPoint(pivot)?;
                    self.hop(button, kind, edge)?;
                }
                if let Some(Effect::Launcher { open: was_open, .. }) = previous
                    && open != was_open
                {
                    self.rotate_start(&layer.face, open)?;
                } else if previous.is_none() && open {
                    layer.face.SetRotationAngleInDegrees(90.)?;
                }
                // Dock scrolling already interpolates its offset in the UI.
                if !m.key.starts_with("dock:") && prior.is_some_and(|p| displaced(p.bounds, r)) {
                    animate(v, h!("Offset"), reflow, offset(0.))?;
                } else if prior.is_some_and(|p| p.bounds != r) {
                    v.SetOffset(offset(0.))?;
                }
                if pressed != matches!(previous, Some(Effect::Launcher { pressed: true, .. })) {
                    let press = if pressed {
                        &self.curves.down
                    } else {
                        &self.curves.up
                    };
                    animate(v, h!("Scale"), press, zoom(if pressed { 0.8 } else { 1. }))?;
                }
                if m.key == "launcher:0"
                    && !matches!(previous, Some(Effect::Launcher { zoom, .. }) if zoom == factor)
                {
                    animate(
                        &layer.face,
                        h!("Scale"),
                        &self.curves.launcher,
                        zoom(factor),
                    )?;
                }
            }
            Effect::Pulse { .. } => follow_island()?,
            Effect::Flight { to } => {
                // A new capture may reuse both endpoints. A layout change in
                // the middle of a single capture must not restart its flight.
                if prior.is_none_or(|p| m.revision != p.revision) {
                    self.flight(layer, r, to)?;
                }
            }
            Effect::Jiggle { reverse } => {
                v.SetOffset(offset(0.))?;
                if previous != Some(m.effect) {
                    let tilt = c.CreateScalarKeyFrameAnimation()?;
                    let angle = glass_ui::view::WIDGET_TILT;
                    let sign = if reverse { -angle } else { angle };
                    tilt.InsertKeyFrame(0., -sign)?;
                    let ease = c.CreateCubicBezierEasingFunction(
                        Vector2::new(0.42, 0.),
                        Vector2::new(0.58, 1.),
                    )?;
                    tilt.InsertKeyFrameWithEasingFunction(1., sign, &ease)?;
                    tilt.SetDuration(millis(240))?;
                    tilt.SetDirection(AnimationDirection::Alternate)?;
                    tilt.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
                    v.StartAnimation(h!("RotationAngleInDegrees"), &tilt)?;
                }
            }
            Effect::Attached { .. } => {}
            Effect::Fixed => {
                if matches!(previous, Some(Effect::Jiggle { .. })) {
                    v.StopAnimation(h!("RotationAngleInDegrees"))?;
                    v.SetRotationAngleInDegrees(0.)?;
                }

                follow_island()?;
            }
        }
        Ok(())
    }
}

fn popup(c: &Compositor, v: &SpriteVisual, open: bool, duration: TimeSpan) -> Result<()> {
    let opacity = c.CreateScalarKeyFrameAnimation()?;
    let scale = c.CreateVector3KeyFrameAnimation()?;
    scale.SetDuration(duration)?;
    opacity.SetDuration(duration)?;
    let ease: CompositionEasingFunction = if open {
        c.CreateCubicBezierEasingFunction(Vector2::new(0.2, 0.75), Vector2::new(0.2, 1.))?
            .cast()?
    } else {
        c.CreateLinearEasingFunction()?.cast()?
    };
    scale.InsertKeyFrameWithEasingFunction(1., zoom(if open { 1. } else { 0.95 }), &ease)?;
    opacity.InsertKeyFrameWithEasingFunction(1., if open { 1. } else { 0. }, &ease)?;
    v.StartAnimation(h!("Scale"), &scale)?;
    v.StartAnimation(h!("Opacity"), &opacity)
}

impl Drop for Scene {
    fn drop(&mut self) {
        let _ = self.target.Close();
    }
}

#[test]
fn glow_reaches_the_latest_mix_before_the_next_sample_and_holds_across_delays() {
    assert!((14..=16).contains(&Glow::FOLLOW_MS));
    for interval in [20, 33, 40, 60, 80] {
        assert!((Glow::FOLLOW_MS..Glow::HOLD_UNTIL_MS).contains(&interval));
    }
    assert!((140..=200).contains(&(Glow::DURATION_MS - Glow::HOLD_UNTIL_MS)));
}
