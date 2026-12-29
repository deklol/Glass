//! Transport light along occupied preview rims. Free liquid in the facing
//! gutter is solved and lit once for both windows.
mod bridge;
mod grid;
mod water;
use super::*;
use crate::thumbnails::hover::Plane;
use std::f32::consts::PI;

const N: usize = 128;
const HALF: usize = N / 2;
const R: f32 = 14.;
const GAP: f32 = 8.;
const RATE: f32 = 720.;

fn light_radius(height: f32) -> f32 {
    (height * 0.39).clamp(52., 82.)
}

// Compact falloff with a flat slope at the centre and at the cutoff.
// Both the vector rim and the moving water sample the same reflection.
fn falloff(squared_distance: f32) -> f32 {
    (1. - squared_distance).max(0.).powi(3)
}

fn reflection_strength(squared_distance: f32) -> (f32, f32) {
    let light = falloff(squared_distance);
    (0.8 * light, 0.75 + 0.19 * light)
}

struct Border {
    position: Vector2,
    normal: Vector2,
}

impl Border {
    // Sample by distance so cornering speed agrees with straight edges.
    fn sample(card: Rect, i: usize) -> Self {
        let (w, h) = (card.width, card.height);
        let (a, b, c) = (w - 2. * R, h - 2. * R, PI * R * 0.5);
        let d = (i % HALF) as f32 * (a + b + 2. * c) / HALF as f32;
        let (x, y, nx, ny) = if d < a {
            (d + R, 0., 0., -1.)
        } else if d < a + c {
            let (s, k) = ((d - a) / R).sin_cos();
            (w - R + s * R, R - k * R, s, -k)
        } else if d < a + c + b {
            (w, R + d - a - c, 1., 0.)
        } else {
            let (s, k) = ((d - a - c - b) / R).sin_cos();
            (w - R + k * R, h - R + s * R, k, s)
        };
        if i < HALF {
            Self {
                position: Vector2::new(x, y),
                normal: Vector2::new(nx, ny),
            }
        } else {
            Self {
                position: Vector2::new(w - x, h - y),
                normal: Vector2::new(-nx, -ny),
            }
        }
    }
}

struct Film {
    slot: i32,
    pressure: f32,
    supply: f32,
    level: [f32; N],
}

impl Film {
    fn new(slot: i32, level: f32) -> Self {
        Self {
            slot,
            pressure: level,
            supply: level,
            level: [level; N],
        }
    }

    fn transport(&mut self, share: f32, card: Rect, point: Vector2, lag: Vector2, dt: f32) -> bool {
        let (w, h) = (card.width, card.height);
        let y = (point.Y - lag.Y - card.y).clamp(R, h - R);
        let left = point.X < card.x + w * 0.5;
        let half = w + h - 4. * R + PI * R;
        let side = y - R + PI * R * 0.5;
        let contact = if left {
            2. * half - side
        } else {
            w - 2. * R + side
        };
        let pivot = (HALF as f32 * contact / half).round() as usize % N;
        self.pressure += (share - self.pressure) * dt * 62.;
        self.supply += (self.pressure - self.supply) * dt * 62.;
        if (share - self.supply).abs() + (share - self.pressure).abs() < 0.001 {
            self.supply = share;
            self.pressure = share;
        }
        let fast = (lag.X.abs() / w * 1.5).min(0.32);
        let bias = (lag.Y / h * 2.7).clamp(-0.28, 0.28) * if left { -1. } else { 1. };
        let mut residual = 0_f32;
        let previous = &self.level;
        self.level = std::array::from_fn(|i| {
            let d = (i + N - pivot) % N;
            let clockwise = d < HALF;
            let (before, after) = (previous[(i + N - 1) % N], previous[(i + 1) % N]);
            let (up, down) = if clockwise {
                (before, after)
            } else {
                (after, before)
            };
            let fill = if d == 0 { 1. } else { up };
            let drain = if d == HALF { 0. } else { down };
            // Each front can only draw from its upstream neighbour. Eight
            // samples distribute the last part of the film across the tip.
            let available = (HALF + 8) as f32 * self.supply - d.min(N - d) as f32;
            let capacity = (available / 8.).clamp(0., 1.);
            let inflow = (capacity.min(fill) - previous[i]).max(0.);
            let outflow = (capacity.max(drain) - previous[i]).min(0.);
            let speed = (0.76 + fast + if clockwise { bias } else { -bias }).clamp(0.4, 0.99);
            let next = previous[i] + dt * RATE * speed * (inflow + outflow);
            residual = residual.max((next - capacity).abs());
            next
        });
        let moving = residual >= 0.002 || self.supply != share;
        if !moving && share == 1. {
            self.level.fill(1.);
        }
        moving
    }
}

struct Surface {
    card: Rect,
    span: [f32; 2],
    border: [Border; N],
    films: Vec<Film>,
    flow: water::Flow,
    pointer: Vector2,
    previous: Vector2,
    light: Vector2,
    moving: bool,
}

impl Surface {
    fn new(card: Rect, span: [f32; 2]) -> Self {
        let pointer = Vector2::new(card.x + card.width / 2., card.y + card.height / 2.);
        let slot = ((card.x - span[0]) / (card.width + GAP)).round() as i32;
        Self {
            card,
            span,
            pointer,
            previous: pointer,
            light: pointer,
            moving: false,
            border: std::array::from_fn(|i| Border::sample(card, i)),
            flow: water::Flow::default(),
            films: vec![Film::new(slot, 1.)],
        }
    }

    fn pull(&mut self, pointer: Vector2) {
        if self.pointer != pointer {
            self.pointer = pointer;
            self.moving = true;
        }
    }

    fn step(&mut self, seconds: f32) {
        if !self.moving || seconds <= 0. {
            return;
        }
        // Bound advection to less than one sample per substep, even after a stall.
        let seconds = seconds.min(0.064);
        let steps = (seconds * RATE).ceil();
        let dt = seconds / steps;
        let delta = (self.pointer - self.previous) * (1. / steps);
        let w = self.card.width;
        let stride = w + GAP;
        let [first, last] = self.span;
        let end = ((last - first) / stride).round() as i32;
        for j in 1..=steps as usize {
            let point = self.previous + delta * j as f32;
            self.light = self.light + (point - self.light) * (dt * 68.);
            let lag = point - self.light;
            let slot = (((point.X - first - w * 0.5) / stride).round() as i32).clamp(0, end);
            let middle = first + slot as f32 * stride + w * 0.5;
            let direction = if point.X < middle { -1 } else { 1 };
            let neighbour = slot + direction;
            let gap = (point.X - middle - direction as f32 * stride * 0.5).abs();
            let share = if (0..=end).contains(&neighbour) {
                0.5 * (1. - gap / (w * 0.16)).clamp(0., 1.)
            } else {
                0.
            };
            for index in [slot, neighbour] {
                if (index == slot || share > 0.) && !self.films.iter().any(|f| f.slot == index) {
                    self.films.push(Film::new(index, 0.));
                }
            }
            self.moving = lag.X.abs() + lag.Y.abs() > 0.15;
            self.films.retain_mut(|film| {
                let portion = if film.slot == slot {
                    1. - share
                } else if film.slot == neighbour {
                    share
                } else {
                    0.
                };
                let mut rect = self.card;
                rect.x = first + film.slot as f32 * stride;
                let moving = film.transport(portion, rect, point, lag, dt);
                self.moving |= moving;
                moving || portion > 0.
            });
        }
        self.moving |= self
            .flow
            .step(self.card, self.span, self.previous, self.pointer, seconds);
        self.previous = self.pointer;
    }

    fn reflection(&self) -> (Vector2, f32) {
        (
            self.pointer * 0.65 + self.light * 0.35,
            light_radius(self.card.height),
        )
    }

    fn contours(&self, scale: f32, halo: bool) -> Vec<[Vector2; N]> {
        let mut paths = Vec::with_capacity(self.films.len() * 2);
        for film in &self.films {
            let origin = Vector2::new(
                self.span[0] + film.slot as f32 * (self.card.width + GAP),
                self.card.y,
            );
            let right = origin.X + 0.1 < self.span[1];
            let left = film.slot > 0;
            let mut inner = [Vector2::default(); N];
            let outer = std::array::from_fn(|i| {
                let Border { position, normal } = &self.border[i];
                let mut p = origin + *position;
                let facing = (normal.X < 0. && left) || (normal.X > 0. && right);
                if facing {
                    p.X -= normal.X * water::INSET;
                }
                let delta = p - self.light;
                let near = 1.
                    / (1.
                        + (delta.X * delta.X + delta.Y * delta.Y)
                            / (self.card.height.powi(2) * 0.05));

                let owned = if facing {
                    self.flow
                        .contact
                        .as_ref()
                        .map_or(0., |c| c.ownership(p.X, position.Y))
                } else {
                    0.
                };
                let level = film.level[i] * (1. - owned);
                let slope = (film.level[(i + 4) % N] - film.level[(i + N - 4) % N]).abs();
                let width = level * (1.45 + near * 1.3 + slope * 4.2 + if halo { 4. } else { 0. });
                // Lay the facing rim into the open gutter. Only the particle
                // field may connect the two sides, even at maximum bloom.
                let side = if facing { normal.X.abs() } else { 0. };
                let out = level * (if halo { 1.7 } else { 0. }) + side * level * 1.35;
                let inner_limit = if halo { 6.1 } else { 5.35 };
                let inside = (out - width).max(side * water::INSET - inner_limit);
                inner[N - 1 - i] = (p + *normal * inside) * scale;
                (p + *normal * out) * scale
            });
            paths.push(outer);
            paths.push(inner);
        }
        paths
    }
}
struct Overlay {
    // Release the composition target before the owned HWND.
    _target: DesktopWindowTarget,
    plane: Box<Plane>,
}

pub(super) struct Rim {
    grid: Option<grid::GridLens>,
    overlay: Option<Overlay>,
    overlay_failed: bool,
    surface: Surface,
    speed: f32,
    visual: ShapeVisual,
    patch: Option<water::Patch>,
    geometry: CompositionPathGeometry,
    halo: CompositionPathGeometry,
    reflection: CompositionRadialGradientBrush,
    bloom: CompositionRadialGradientBrush,
    accent: u32,
    visible: bool,
    at: Instant,
}

impl Rim {
    fn new(
        c: &Compositor,
        device: &CompositionGraphicsDevice,
        card: Rect,
        accent: u32,
        scale: f32,
        span: [f32; 2],
    ) -> Result<Self> {
        let visual = c.CreateShapeVisual()?;
        visual.SetRelativeSizeAdjustment(Vector2::new(1., 1.))?;
        visual.SetOpacity(0.)?;
        let geometry = c.CreatePathGeometry()?;
        let gradient = |halo: bool| -> Result<CompositionRadialGradientBrush> {
            let brush = c.CreateRadialGradientBrush()?;
            let stops = brush.ColorStops()?;
            for i in 0..=8 {
                let at = i as f32 / 8.;
                let (white, opacity) = reflection_strength(at * at);
                let rgb = glass_ui::style::mix(accent, 0xffffff, white);
                let alpha = if halo { 0.095 + 0.2 * white } else { opacity };
                stops.Append(
                    &c.CreateColorGradientStopWithOffsetAndColor(at, frame::color(rgb, alpha))?,
                )?;
            }
            Ok(brush)
        };
        let reflection = gradient(false)?;
        let bloom = gradient(true)?;
        let halo = c.CreatePathGeometry()?;
        let glow = c.CreateSpriteShapeWithGeometry(&halo)?;
        glow.SetFillBrush(&bloom)?;
        visual.Shapes()?.Append(&glow)?;
        let lens = c.CreateSpriteShapeWithGeometry(&geometry)?;
        lens.SetFillBrush(&reflection)?;
        visual.Shapes()?.Append(&lens)?;
        let surface = Surface::new(card, span);
        let patch = (span[1] > span[0])
            .then(|| water::Patch::new(c, device, &visual, card.height))
            .transpose()?;
        let mut rim = Self {
            patch,
            grid: None,
            overlay: None,
            overlay_failed: false,
            surface,
            speed: 1.,
            visual,
            geometry,
            halo,
            reflection,
            bloom,
            accent,
            visible: false,
            at: Instant::now(),
        };
        rim.paint(scale)?;
        Ok(rim)
    }

    pub(super) fn mount(
        &mut self,
        c: &Compositor,
        host: HWND,
        parent: &SpriteVisual,
        bounds: Rect,
        scale: f32,
    ) -> Result<()> {
        let Some(mut plane) = Plane::new(host) else {
            return Err(windows::core::Error::from(
                windows::Win32::Foundation::E_FAIL,
            ));
        };
        let desktop: ICompositorDesktopInterop = c.cast()?;
        // SAFETY: The same UI dispatcher owns this input-transparent popup,
        // the compositor and the underlying DWM thumbnail windows.
        let target = unsafe { desktop.CreateDesktopWindowTarget(plane.hwnd(), true) }?;
        let root = c.CreateContainerVisual()?;
        root.SetSize(parent.Size()?)?;
        for (property, expression) in [
            (h!("Scale"), h!("card.Scale")),
            (h!("CenterPoint"), h!("card.CenterPoint")),
            (h!("Opacity"), h!("card.Opacity")),
        ] {
            let binding = c.CreateExpressionAnimationWithExpression(expression)?;
            binding.SetReferenceParameter(h!("card"), parent)?;
            root.StartAnimation(property, &binding)?;
        }
        target.SetRoot(&root)?;
        if !plane.position(bounds, scale, true) {
            return Err(windows::core::Error::from(
                windows::Win32::Foundation::E_FAIL,
            ));
        }
        let children = root.Children()?;
        let base = parent.Children()?;
        base.Remove(&self.visual)?;
        if let Err(err) = children.InsertAtTop(&self.visual) {
            base.InsertAtTop(&self.visual)?;
            return Err(err);
        }
        self.overlay = Some(Overlay {
            _target: target,
            plane,
        });
        Ok(())
    }

    #[cfg(test)]
    fn inspect_join(&self, c: &water::Contact, x: i32, y: i32) -> Result<()> {
        let origin = Vector2::new(c.left - 4., self.surface.card.y + 60.);
        let layers = [true, false]
            .map(|halo| curves::sample_film(self.surface.contours(1., halo), origin, 52, 120, 2.));
        let [halo, stroke] = layers;
        let (halo, stroke) = (halo?, stroke?);
        if x == 264 && y == 94 {
            for mask in [&halo, &stroke] {
                for col in [5..15, 37..47] {
                    for j in 58..=61 {
                        assert!(
                            col.clone().all(|i| mask[j * 52 + i] == 0),
                            "vector seam inside the wet contact"
                        );
                    }
                }
            }
        }
        if let Some(dir) = std::env::var_os("GLASS_TEST_GUTTER") {
            use std::io::Write;
            let dir = std::path::Path::new(&dir);
            for (name, data) in [("rim", stroke), ("halo", halo)] {
                std::fs::File::create_new(dir.join(format!("{name}-{x}-{y}.mask")))
                    .unwrap()
                    .write_all(&data)
                    .unwrap();
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn exercise_contact(&mut self) -> Result<()> {
        for (x, y, n) in [
            (256., 94., 78),
            (261., 94., 10),
            (264., 94., 50),
            (264., 103., 12),
            (263., 85., 16),
            (269., 94., 14),
            (272., 94., 44),
        ] {
            let start = self.surface.pointer;
            let delta = Vector2::new(x, y) - start;
            for i in 1..=n {
                self.surface.pull(start + delta * (i as f32 / n as f32));
                self.surface.step(1. / 240.);
                if i % 4 == 0 || i == n {
                    self.paint(1.)?;
                }
            }
            let c = self
                .surface
                .flow
                .contact
                .as_ref()
                .expect("between two pictures");
            if x == 264. && y == 94. {
                assert!(c.connected_at(90.));
            }
            if x == 256. || x == 272. {
                assert!(!c.connected_at(90.));
            }
            self.inspect_join(c, x as i32, y as i32)?;
            c.inspect_frame(x as i32, y as i32);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn exercise_grid(&mut self, scale: f32) -> Result<()> {
        assert!(self.visual.Clip().is_ok());
        for (p, angle) in [
            (Vector2::new(281., 155.), 0.),
            (Vector2::new(149., 249.), 90.),
        ] {
            self.grid.as_mut().unwrap().point(p);
            self.surface.moving = true;
            for _ in 0..14 {
                self.at = Instant::now() - Duration::from_millis(8);
                self.tick(scale)?;
            }
            assert_eq!(self.visual.RotationAngleInDegrees()?, angle);
            assert!(self.surface.flow.contact.is_some());
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn plane_window(&self) -> HWND {
        self.overlay.as_ref().expect("mounted overlay").plane.hwnd()
    }

    fn visibility(&mut self, c: &Compositor, on: bool, speed: Option<f32>) -> Result<()> {
        if self.visible == on {
            return Ok(());
        }
        let alpha = if on { 1. } else { 0. };
        if let Some(speed) = speed {
            let fade = c.CreateScalarKeyFrameAnimation()?;
            fade.SetDuration(transitions::span(if on { 80. } else { 115. }, speed))?;
            fade.InsertKeyFrame(1., alpha)?;
            self.visual.StartAnimation(h!("Opacity"), &fade)?;
        } else {
            self.visual.SetOpacity(alpha)?;
        }
        self.visible = on;
        Ok(())
    }

    fn paint(&mut self, scale: f32) -> Result<()> {
        if let Some(patch) = &mut self.patch {
            patch.paint(&mut self.surface, scale, self.accent)?;
        }
        let (light, radius) = self.surface.reflection();
        for (geometry, brush, halo) in [
            (&self.geometry, &self.reflection, false),
            (&self.halo, &self.bloom, true),
        ] {
            let paths = self.surface.contours(scale, halo);
            // Relative brush coordinates must use the bounds of this film, including
            // the glow. The two paths occupy different bounds during a transfer.
            let (mut low, mut high) = (paths[0][0], paths[0][0]);
            for point in paths.iter().flatten() {
                low.X = low.X.min(point.X);
                low.Y = low.Y.min(point.Y);
                high.X = high.X.max(point.X);
                high.Y = high.Y.max(point.Y);
            }
            let size = high - low;
            let local = light * scale - low;
            brush.SetEllipseCenter(Vector2::new(local.X / size.X, local.Y / size.Y))?;
            brush.SetEllipseRadius(Vector2::new(
                radius * scale / size.X,
                radius * scale / size.Y,
            ))?;
            geometry.SetPath(&curves::film(paths)?)?;
        }
        Ok(())
    }

    fn tick(&mut self, scale: f32) -> Result<()> {
        if self.surface.moving && self.visible {
            let now = Instant::now();
            let dt = (now - self.at).as_secs_f32() * self.speed;
            self.at = now;
            if let Some(lens) = &mut self.grid {
                if lens.advance(&mut self.surface, dt) {
                    lens.transform(&self.visual, scale)?;
                }
            } else {
                self.surface.step(dt);
            }
            self.paint(scale)?;
        }
        Ok(())
    }

    fn follow(
        &mut self,
        c: &Compositor,
        card: Rect,
        span: [f32; 2],
        scale: f32,
        speed: Option<f32>,
    ) -> Result<()> {
        if !self.visible
            || self.surface.card.width != card.width
            || self.surface.card.height != card.height
            || self.surface.span != span
            || speed.is_none()
        {
            self.surface = Surface::new(card, span);
            self.paint(scale)?;
        }
        self.surface.card = card;
        self.speed = speed.unwrap_or_default();
        self.visibility(c, true, speed)
    }
}

impl Layer {
    pub(super) fn preview_focus(
        &mut self,
        c: &Compositor,
        device: &CompositionGraphicsDevice,
        effect: Effect,
        accent: u32,
        scale: f32,
        speed: Option<f32>,
    ) -> Result<()> {
        let Effect::Preview {
            focus: Some(card),
            card_span,
            ..
        } = effect
        else {
            if let Some(rim) = &mut self.preview_rim {
                rim.visibility(c, false, speed)?;
            }
            return Ok(());
        };
        if let Some(rim) = &mut self.preview_rim
            && rim.accent == accent
            && rim.patch.is_some() == (card_span[1] > card_span[0])
        {
            return rim.follow(c, card, card_span, scale, speed);
        }
        let mut rim = Box::new(Rim::new(c, device, card, accent, scale, card_span)?);
        rim.speed = speed.unwrap_or_default();
        rim.visibility(c, true, speed)?;
        let children = self.visual.Children()?;
        if let Some(old) = &self.preview_rim
            && old.overlay.is_none()
        {
            children.Remove(&old.visual)?;
        }
        children.InsertAtTop(&rim.visual)?;
        self.preview_rim = Some(rim);
        Ok(())
    }
}

impl Scene {
    // The live DWM images are owned popups above the bar. Mount the selection
    // only after those windows exist and reuse it throughout this hover.
    pub(crate) fn place_selection(&mut self, host: HWND) {
        for entry in &mut self.cache {
            if entry.retiring.is_some() {
                continue;
            }
            let Some(rim) = entry.layer.preview_rim.as_mut() else {
                continue;
            };
            if let Some(overlay) = &mut rim.overlay {
                if !overlay.plane.position(entry.model.bounds, self.scale, true) {
                    entry.layer.preview_rim = None;
                }
            } else if !rim.overlay_failed
                && rim.visible
                && let Err(err) = rim.mount(
                    &self.renderer.compositor,
                    host,
                    &entry.layer.visual,
                    entry.model.bounds,
                    self.scale,
                )
            {
                // Keep the in-card lens if Windows cannot provide a top plane.
                rim.overlay_failed = true;
                crate::diagnostics::record("thumbnail.lens_plane", err.code().0.into());
            }
        }
    }
}

impl Scene {
    pub(crate) fn point_selection(&mut self, (x, y): (f32, f32)) {
        let Some(item) = self.selection.and_then(|i| self.cache.get_mut(i)) else {
            return;
        };
        let Some(rim) = &mut item.layer.preview_rim else {
            return;
        };
        let r = item.model.bounds;
        if !rim.visible || rim.speed <= 0. {
            return;
        }
        let point = Vector2::new(x - r.x, y - r.y);
        let idle = !rim.surface.moving;
        if let Some(lens) = &mut rim.grid {
            rim.surface.moving |= lens.point(point);
        } else if r.contains(x, y) {
            rim.surface.pull(point);
        }
        if idle && rim.surface.moving {
            rim.at = Instant::now();
        }
    }

    pub(crate) fn selection_moving(&self) -> bool {
        self.selection
            .and_then(|i| self.cache.get(i))
            .and_then(|item| item.layer.preview_rim.as_ref())
            .is_some_and(|rim| rim.visible && rim.surface.moving)
    }
    pub(crate) fn tick_selection(&mut self) -> Result<()> {
        if let Some(item) = self.selection.and_then(|i| self.cache.get_mut(i))
            && let Some(rim) = &mut item.layer.preview_rim
        {
            rim.tick(self.scale)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_edges(s: &Surface) {
        for halo in [false, true] {
            let paths = s.contours(1., halo);
            for (f, pair) in s.films.iter().zip(paths.chunks_exact(2)) {
                let x = s.span[0] + f.slot as f32 * (s.card.width + GAP);
                let y = s.card.y;
                let inset = if halo { 10. } else { 8. };
                for p in pair.iter().flatten() {
                    let dx = (p.X - x).min(x + s.card.width - p.X);
                    let dy = (p.Y - y).min(y + s.card.height - p.Y);
                    assert!(dx >= -8. && dy >= -3. && dx.min(dy) < inset, "{dx} {dy}");
                    assert!(
                        p.X > 0.
                            && p.Y > 0.
                            && p.X < s.span[1] + s.card.width + 4.
                            && p.Y < y + s.card.height + 4.
                    );
                }
            }
        }
    }

    #[test]
    fn lens_responds_to_position_inertia_and_pause() {
        for (w, h) in [(164., 132.), (256., 180.), (256., 218.)] {
            for rate in [60., 120., 240.] {
                let card = Rect::new(4., 4., w, h);
                let mut s = Surface::new(card, [4., 4. + w + GAP]);
                let settle = |s: &mut Surface| {
                    for _ in 0..rate as usize {
                        s.step(1. / rate);
                        check_edges(s);
                    }
                    assert!(!s.moving);
                };
                let centre = w + GAP;
                s.pull(Vector2::new(centre, h * 0.5));
                settle(&mut s);
                assert_eq!(s.films.len(), 2);
                let wet_y = |s: &Surface| {
                    let mass = &s.films[0].level;
                    mass.iter()
                        .zip(&s.border)
                        .map(|(v, p)| v * p.position.Y)
                        .sum::<f32>()
                        / mass.iter().sum::<f32>()
                };
                let held = wet_y(&s);
                let mut contact = s.flow.contact.take().expect("contact at occupied gap");
                contact.shade(
                    s.reflection().0 - Vector2::new(contact.left, card.y),
                    0xf4b489,
                );
                assert!(
                    contact.connected_at(h * 0.5 - card.y),
                    "missing bridge at {w} {h} {rate}"
                );
                s.flow.contact = Some(contact);
                s.pull(Vector2::new(centre, h * 0.9));
                settle(&mut s);
                assert!(wet_y(&s) > held + 3.);
                s.pull(Vector2::new(w * 1.65, h * 0.5));
                for _ in 0..(rate / 24.) as usize {
                    s.step(1. / rate);
                    check_edges(&s);
                }
                let before = s.films[1].level;
                s.pull(Vector2::new(w * 0.4, h * 0.5));
                assert_eq!(s.films[1].level, before);
                s.step(0.001);
                assert!(s.films[1].level.iter().sum::<f32>() > before.iter().sum::<f32>());
                settle(&mut s);
                assert_eq!(s.films.len(), 1);
                assert_eq!(s.films[0].level, [1.; N]);
            }
        }
    }

    #[test]
    fn direct2d_rim_and_glow_leave_both_interiors_clear() -> Result<()> {
        let card = Rect::new(4., 4., 256., 180.);
        let mut s = Surface::new(card, [4., 268.]);
        for (x, y) in [
            (264., 90.),
            (264., 38.),
            (264., 175.),
            (398., 92.),
            (115., 172.),
            (379., 38.),
            (137., 94.),
        ] {
            s.pull(Vector2::new(x, y));
            for _ in 0..24 {
                s.step(1. / 120.);
                for halo in [false, true] {
                    let inset = if halo { 10. } else { 8. };
                    curves::check_clear(
                        s.contours(1., halo),
                        &[
                            card.inset(inset),
                            Rect::new(268., 4., 256., 180.).inset(inset),
                        ],
                    )?;
                }
            }
        }
        Ok(())
    }

    #[test]
    fn glint_fades_gradually_into_the_theme_accent() {
        let stops: [(f32, f32); 9] =
            std::array::from_fn(|i| reflection_strength((i as f32 / 8.).powi(2)));
        assert!(stops[0].0 < 0.9 && stops[0].1 > 0.9);
        assert!(stops[4].0 > 0.25 && stops[8].0 == 0.);
        for &[(white, alpha), (next, opacity)] in stops.array_windows() {
            assert!(white > next && white - next < 0.2);
            assert!(alpha > opacity && alpha - opacity < 0.05);
        }
    }

    #[test]
    fn glint_follows_the_nearest_edge_in_both_axes() {
        let mut s = Surface::new(Rect::new(4., 4., 256., 180.), [4., 268.]);
        for (x, y) in [
            (24., 6.),
            (90., 6.),
            (244., 6.),
            (258., 24.),
            (258., 90.),
            (258., 163.),
            (235., 182.),
            (40., 182.),
            (6., 96.),
        ] {
            let prior = s.reflection().0;
            s.pull(Vector2::new(x, y));
            s.step(1. / 120.);
            let (moving, _) = s.reflection();
            assert!(
                (moving.X - x).abs() <= (prior.X - x).abs() * 0.36 + 0.1
                    && (moving.Y - y).abs() <= (prior.Y - y).abs() * 0.36 + 0.1
            );
            for _ in 0..60 {
                s.step(1. / 120.);
            }
            let (light, radius) = s.reflection();
            assert!((light.X - x).abs() < 0.1 && (light.Y - y).abs() < 0.1 && radius < 90.);
        }
    }

    #[test]
    fn equal_endpoints_keep_distinct_approach_history() {
        let sweep = |y| {
            let mut s = Surface::new(Rect::new(4., 4., 256., 180.), [4., 268.]);
            s.pull(Vector2::new(264., y));
            s.step(0.035);
            s.pull(Vector2::new(264., 94.));
            s.step(0.008);
            s.films[0].level
        };
        let (a, b) = (sweep(12.), sweep(172.));
        assert!(a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f32>() > 8.);
    }

    #[test]
    fn partial_page_and_reversals_keep_light_on_occupied_borders() {
        let mut seed = 42_u32;
        let mut random = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed as f32 / u32::MAX as f32
        };
        for n in [1, 2, 3, 9] {
            let mut s = Surface::new(
                Rect::new(36., 4., 168., 132.),
                [36., 36. + 176. * (n - 1) as f32],
            );
            for i in 0..200 {
                s.pull(Vector2::new(
                    random() * (n as f32 * 176. + 64.),
                    random() * 140.,
                ));
                s.step([0.0042, 0.008, 0.016, 0.031, 0.064][i % 5]);
                check_edges(&s);
                assert!(s.films.iter().all(|f| (0..n).contains(&f.slot)));
            }
            s.pull(Vector2::new(36., 55.));
            for _ in 0..120 {
                s.step(1. / 120.);
            }
            assert!(!s.moving);
            assert_eq!(s.films.len(), 1);
            assert_eq!(s.films[0].level, [1.; N]);
        }
    }
}
