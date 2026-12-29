//! Render only the wet gutter. The outline still follows the entire window,
//! but both banks deposit into this single field before lighting.
use super::{bridge::Bridge, *};
use crate::drawing::PixelStream;

pub(super) const INSET: f32 = 5.;
pub(super) const WIDTH: f32 = GAP + INSET * 2.;
const HZ: f32 = 240.;
const SAMPLE: f32 = 2.;
const PITCH: usize = (WIDTH * SAMPLE) as usize + 2;

const ISO: f32 = 0.46;
const RIM: f32 = 1.65;
const HALO: f32 = 3.;

// Redistribute the original 1.65 DIP stroke across a crisp core and a
// wider shoulder. Distance is already squared by the interface solver.
fn rim_weight(distance2: f32) -> f32 {
    0.8 * falloff(distance2 / (RIM * RIM)) + 0.2 * falloff(distance2 / (HALO * HALO))
}

#[derive(Clone, Copy, Default)]
struct Bank {
    start: f32,
    end: f32,
    amount: f32,
}
impl Bank {
    fn include(&mut self, y: f32, z: f32) {
        if z < 0.1 {
            return;
        }
        if self.amount == 0. {
            self.start = y;
        }
        self.end = y;
        self.amount = self.amount.max((z / 0.36).min(1.));
    }
    fn coverage(&self, y: f32) -> f32 {
        let distance = (self.start - y).max(y - self.end);
        self.amount * ((21. - distance) / 11.).clamp(0., 1.)
    }
}

pub(super) struct Contact {
    pub left: f32,
    pub height: f32,
    fluid: Bridge,
    field: Vec<f32>,
    banks: [Bank; 2],
    distance: Vec<f32>,
    pixels: Vec<u8>,
}

impl Contact {
    fn new(left: f32, height: f32) -> Self {
        let rows = (height * SAMPLE).ceil() as usize;
        Self {
            left,
            height,
            fluid: Bridge::new(WIDTH, height),
            banks: [Bank::default(); 2],
            distance: vec![16.; PITCH * (rows + 2)],
            field: vec![0.; PITCH * (rows + 2)],
            pixels: vec![0; (PITCH - 2) * rows * 4],
        }
    }

    fn deposit(&mut self) {
        let field = &mut self.field;
        field.fill(0.);
        let rows = field.len() / PITCH;
        self.fluid.deposits(|x, y, radius, amount| {
            let x = x * SAMPLE + 0.5;
            let y = y * SAMPLE + 0.5;
            let r = radius * SAMPLE;
            let inv = 1. / (r * r);
            let left = (x - r).ceil() as usize;
            let right = ((x + r).floor() as usize).min(PITCH - 1);
            for v in (y - r).ceil() as usize..=((y + r).floor() as usize).min(rows - 1) {
                let yy = (v as f32 - y).powi(2);
                for u in left..=right {
                    let q = 1. - ((u as f32 - x).powi(2) + yy) * inv;
                    if q > 0. {
                        field[v * PITCH + u] += amount * q * q * q;
                    }
                }
            }
        });
        // There is no straight wall beyond the rounded corners.
        for (j, row) in field.chunks_exact_mut(PITCH).enumerate() {
            let y = (j as f32 - 0.5) / SAMPLE;
            let bank = ((y.min(self.height - y) - 4.) / R).clamp(0., 1.);
            if bank < 1. {
                for f in row {
                    *f *= bank * bank * (3. - 2. * bank);
                }
            }
        }
    }

    // The same ownership mask removes the old straight stroke and halo and
    // hands both banks to the surface renderer. A guard wider than one spline
    // sample prevents a control point outside the wet region leaking back in.
    pub(super) fn ownership(&self, x: f32, y: f32) -> f32 {
        if !self.fluid.active() {
            return 0.;
        }
        let side = usize::from(x > self.left + WIDTH * 0.5);
        let wall = self.left + side as f32 * WIDTH;
        if (x - wall).abs() > 1.5 {
            return 0.;
        }
        self.banks[side].coverage(y)
    }

    fn interface(&mut self) {
        self.deposit();
        self.banks = [Bank::default(); 2];
        for (j, row) in self.field.chunks_exact(PITCH).enumerate() {
            let y = (j as f32 - 0.5) / SAMPLE;
            self.banks[0].include(y, row[1]);
            self.banks[1].include(y, row[PITCH - 2]);
        }
        // A thin boundary coating makes the free interface meet the dry
        // edge tangentially. Do not treat the sides of the bitmap as air.
        for row in self.field.chunks_exact_mut(PITCH) {
            for (i, z) in row.iter_mut().enumerate() {
                let x = (i.min(PITCH - 1 - i) as f32 - 0.5) / SAMPLE;
                *z += (0.82 - x * 0.4).max(0.);
            }
        }
        self.distance.fill(16.);
        let rows = self.field.len() / PITCH;
        for j in 1..rows - 1 {
            let y = (j as f32 - 0.5) / SAMPLE;
            if !self.banks.iter().any(|b| b.coverage(y) > 0.) {
                continue;
            }
            for i in 1..PITCH - 1 {
                let k = j * PITCH + i;
                let z = self.field[k];
                // Find subpixel crossings of the shared interface. Only pixels
                // near a crossing need a metric distance for the optical rim.
                for (skip, du, dv) in [(1, 1., 0.), (PITCH, 0., 1.)] {
                    let other = self.field[k + skip];
                    if (z >= ISO) == (other >= ISO) {
                        continue;
                    }
                    let t = (ISO - z) / (other - z);
                    let x = i as f32 + du * t;
                    let y = j as f32 + dv * t;
                    for v in j.saturating_sub(5)..=(j + 6).min(rows - 1) {
                        let yy = (v as f32 - y).powi(2);
                        for u in i.saturating_sub(5)..=(i + 6).min(PITCH - 1) {
                            let d = &mut self.distance[v * PITCH + u];
                            *d = d.min(((u as f32 - x).powi(2) + yy) / (SAMPLE * SAMPLE));
                        }
                    }
                }
            }
        }
    }

    pub fn shade(&mut self, light: Vector2, accent: u32) {
        self.interface();
        let [_, r, g, b] = accent.to_be_bytes();
        let inv_radius2 = light_radius(self.height).powi(2).recip();
        let f = &self.field;
        self.pixels.fill(0);
        for (j, row) in self.pixels.chunks_exact_mut((PITCH - 2) * 4).enumerate() {
            let y = (j as f32 + 0.5) / SAMPLE;
            let dy = light.Y - y;
            let weight = self.banks.map(|b| b.coverage(y));
            if weight == [0., 0.] {
                continue;
            }
            for (i, out) in row.chunks_exact_mut(4).enumerate() {
                let at = (j + 1) * PITCH + i + 1;
                let z = f[at];
                let inside = z >= ISO;
                let distance2 = self.distance[at];
                if !inside && distance2 >= HALO * HALO {
                    continue;
                }
                let dx = light.X - (i as f32 + 0.5) / SAMPLE;
                let gx = f[at - 1] - f[at + 1];
                let gy = f[at - PITCH] - f[at + PITCH];
                let l2 = dx * dx + dy * dy;
                let align =
                    (dx * gx + dy * gy).powi(2) / ((gx * gx + gy * gy + 0.002) * (l2 + 28.));
                let focus = 1. / (1. + l2 / 290.);
                let (white, opacity) = reflection_strength(l2 * inv_radius2);
                let shine = white * (0.94 + 0.12 * align);
                let rim = opacity * rim_weight(distance2);
                // Blend into the transparent film on each card. Only the free
                // surface has a lit edge, never the boundary of the upload.
                let depth = i.min(PITCH - 3 - i) as f32 / (SAMPLE * 3.5);
                let t = depth.min(1.);
                let body = if inside {
                    (0.5 + 0.14 * focus) * t * t * (3. - 2. * t)
                } else {
                    0.
                };
                let coverage = weight[usize::from(i >= PITCH / 2 - 1)];
                // Composite in premultiplied space once. Multiplying the
                // highlight by its own opacity twice hardens the outer edge.
                let film = body * (1. - rim);
                let alpha = coverage * (film + rim);
                let channel = |tint: u8| {
                    let tint = tint as f32;
                    let base = 30. + tint * (0.22 + 0.16 * focus);
                    let highlight = tint + (255. - tint) * shine;
                    ((base * film + highlight * rim) * coverage).round() as u8
                };
                out[0] = channel(b);
                out[1] = channel(g);
                out[2] = channel(r);
                out[3] = (255. * alpha).round() as u8;
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Flow {
    pub contact: Option<Contact>,
    elapsed: f32,
    remaining: f32,
}

impl Flow {
    pub fn step(
        &mut self,
        card: Rect,
        span: [f32; 2],
        from: Vector2,
        to: Vector2,
        seconds: f32,
    ) -> bool {
        if span[1] <= span[0] {
            return false;
        }
        let stride = card.width + GAP;
        let first = span[0] + card.width - INSET;
        let end = span[1] - GAP - INSET;
        self.elapsed += seconds * HZ;
        let n = self.elapsed.floor() as usize;
        self.elapsed -= n as f32;
        let travel = to - from;
        if travel != Vector2::default() {
            self.remaining = 0.75;
        }
        for j in 1..=n {
            let p = from + travel * (j as f32 / n as f32);
            let left = (first + stride * ((p.X - first - WIDTH / 2.) / stride).round())
                .min(end)
                .max(first);
            if (p.X - left - WIDTH / 2.).abs() < WIDTH * 2.5
                && self
                    .contact
                    .as_ref()
                    .is_none_or(|c| (c.left - left).abs() > 0.1)
            {
                self.contact = Some(Contact::new(left, card.height));
            }
            if let Some(c) = &mut self.contact {
                c.fluid.advance(p.X - c.left, p.Y - card.y);
                if !c.fluid.active() && (p.X - c.left - WIDTH / 2.).abs() >= WIDTH * 2.5 {
                    self.contact = None;
                }
            }
        }
        self.remaining -= seconds;
        self.contact.is_some() && self.remaining > 0.
    }
}

pub(super) struct Patch {
    visual: SpriteVisual,
    surface: CompositionDrawingSurface,
    stream: PixelStream,
    height: i32,
    drawn: bool,
}

impl Patch {
    pub fn new(
        c: &Compositor,
        device: &CompositionGraphicsDevice,
        parent: &ShapeVisual,
        height: f32,
    ) -> Result<Self> {
        let height = (height * SAMPLE).ceil() as i32;
        let surface = device.CreateDrawingSurface(
            Size {
                Width: WIDTH * SAMPLE,
                Height: height as f32,
            },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        let visual = c.CreateSpriteVisual()?;
        visual.SetIsVisible(false)?;
        let brush = c.CreateSurfaceBrushWithSurface(&surface)?;
        brush.SetStretch(CompositionStretch::Fill)?;
        visual.SetBrush(&brush)?;
        parent.Children()?.InsertAtTop(&visual)?;
        Ok(Self {
            visual,
            surface,
            stream: PixelStream::default(),
            height,
            drawn: false,
        })
    }

    pub fn paint(&mut self, surface: &mut Surface, scale: f32, accent: u32) -> Result<()> {
        let (light, _) = surface.reflection();
        let Some(c) = surface.flow.contact.as_mut().filter(|c| c.fluid.active()) else {
            if self.drawn {
                self.visual.SetIsVisible(false)?;
                self.drawn = false;
            }
            return Ok(());
        };
        let origin = Vector2::new(c.left, surface.card.y);
        c.shade(light - origin, accent);
        let height = (c.height * SAMPLE).ceil() as i32;
        if self.height != height {
            self.surface.Resize(windows::Graphics::SizeInt32 {
                Width: PITCH as i32 - 2,
                Height: height,
            })?;
            self.height = height;
        }
        self.visual
            .SetOffset(Vector3::new(origin.X * scale, origin.Y * scale, 0.))?;
        self.visual
            .SetSize(Vector2::new(WIDTH * scale, c.height * scale))?;
        self.stream
            .paint(&self.surface, (PITCH - 2) as u32, height as u32, &c.pixels)?;
        if !self.drawn {
            self.visual.SetIsVisible(true)?;
            self.drawn = true;
        }
        Ok(())
    }
}

#[cfg(test)]
impl Contact {
    pub(super) fn inspect_frame(&self, x: i32, y: i32) {
        if let Some(dir) = std::env::var_os("GLASS_TEST_GUTTER") {
            use std::io::Write;
            let path = std::path::Path::new(&dir).join(format!("frame-{x}-{y}.bgra"));
            std::fs::File::create_new(path)
                .unwrap()
                .write_all(&self.pixels)
                .unwrap();
        }
    }
    fn alpha(&self, x: usize, y: usize) -> u8 {
        self.pixels[4 * (y * (PITCH - 2) + x) + 3]
    }
    pub(super) fn connected_at(&self, y: f32) -> bool {
        let row = (y * SAMPLE).round() as usize;
        (row.saturating_sub(4)..=row + 4).any(|j| {
            // Require connected liquid right through both contact lines,
            // including the transparent blend out to the underlying cards.
            (0..PITCH - 2).all(|i| self.field[(j + 1) * PITCH + i + 1] >= ISO)
                && (5..PITCH - 7).all(|i| self.alpha(i, j) > 90)
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn thickness(c: &Contact, x: usize) -> (usize, f32) {
        let mut n = 0;
        let mut sum = 0;
        for j in 0..(c.height * SAMPLE) as usize {
            if c.alpha(x, j) > 90 {
                n += 1;
                sum += j;
            }
        }
        (n, sum as f32 / n as f32 / SAMPLE)
    }

    fn hold(c: &mut Contact, x: f32, y: f32) {
        for _ in 0..150 {
            c.fluid.advance(x, y);
        }
        c.shade(Vector2::new(x, y), 0xffb484);
    }

    #[test]
    fn feathered_rim_keeps_its_weight_between_pixels() {
        let (_, opacity) = reflection_strength(0.);
        let sample = |x: f32| opacity * rim_weight(x * x);
        assert!(sample(0.) > 0.9 && sample(0.5) < 0.8);
        assert!(sample(1.) > 0.25 && sample(2.) > 0.02);
        assert_eq!(sample(HALO), 0.);
        // Integrate across the 2x surface while the edge moves one texel.
        for phase in 0..=16 {
            let width: f32 = (-6..=6)
                .map(|i| sample((i as f32 + phase as f32 / 16.) / SAMPLE))
                .sum::<f32>()
                / SAMPLE;
            assert!((width - RIM).abs() < 0.01, "{phase}: {width}");
        }
    }

    #[test]
    fn painted_water_thins_at_contact_tracks_shear_and_drains() {
        let mid = WIDTH / 2.;
        let mut c = Contact::new(0., 180.);
        hold(&mut c, 1., 90.);
        assert!(!c.connected_at(90.));
        assert!(thickness(&c, 5).0 > 0 && thickness(&c, 30).0 > 0);
        for y in [30., 90., 150.] {
            hold(&mut c, mid, y);
            assert!(c.connected_at(y));
            let centre = (y * SAMPLE) as usize;
            for col in [0, PITCH - 3] {
                assert!(c.alpha(col, centre) <= 4, "vertical edge at the wet bank");
            }
            let ends = thickness(&c, 8).0.min(thickness(&c, 27).0);
            assert!(thickness(&c, 18).0 * 3 < ends * 2);
            assert!(
                c.pixels
                    .chunks_exact(4)
                    .all(|p| p[..3].iter().all(|&v| v <= p[3]))
            );
        }
        let mut bend = |start: f32| {
            hold(&mut c, mid, start);
            for i in 1..=24 {
                c.fluid.advance(mid, start + (90. - start) * i as f32 / 24.);
            }
            c.shade(Vector2::new(mid, 90.), 0xffb484);
            let neck = thickness(&c, 18);
            assert!(neck.0 > 0);
            neck.1 - 0.5 * (thickness(&c, 8).1 + thickness(&c, 27).1)
        };
        assert!(bend(72.) > 1.);
        assert!(bend(108.) < -1.);
        hold(&mut c, WIDTH - 1., 90.);
        assert!(!c.connected_at(90.));
        hold(&mut c, WIDTH + 70., 90.);
        assert!(!c.fluid.active());
        assert!(c.pixels.iter().all(|&v| v == 0));
    }
}
