//! A shared particle neighbourhood between the two facing thumbnail edges.
//! Positions are in simulation units. Only the API takes and returns DIPs.

const STEP: f32 = 1. / 240.;
const CELL: f32 = 10.;
const SPACING: f32 = 3.7;

#[derive(Default, Clone)]
struct Site {
    film: f32,
    flux: f32,
    weight: f32,
    request: f32,
}

#[derive(Default)]
struct Parcel {
    site: usize,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    ax: f32,
    ay: f32,
    tug: f32,
    bin: usize,
    next: usize,
}

pub(super) struct Bridge {
    unit: f32,
    width: f32,
    height: f32,
    pitch: f32,
    stride: usize,
    bins: Vec<usize>,
    sites: Vec<Site>,
    fluid: Vec<Parcel>,
    previous: Option<(f32, f32)>,
    wet: bool,
}

impl Bridge {
    pub(super) fn new(gap: f32, height: f32) -> Self {
        let unit = ((gap + 3.) / 47.).min(1.);
        let width = gap / unit;
        let height = height / unit;
        let count = (height / 1.8).round().max(1.) as usize;
        let stride = (width / CELL).ceil() as usize + 2;
        let rows = (height / CELL).ceil() as usize + 2;
        Self {
            unit,
            width,
            height,
            pitch: height / count as f32,
            stride,
            bins: vec![0; rows * stride],
            sites: vec![Site::default(); 2 * count],
            fluid: Vec::with_capacity((2 * count).min(180)),
            previous: None,
            wet: false,
        }
    }

    pub(super) fn active(&self) -> bool {
        self.wet || !self.fluid.is_empty()
    }

    pub(super) fn deposits(&self, mut emit: impl FnMut(f32, f32, f32, f32)) {
        let unit = self.unit;
        for (wall, sites) in self.sites.chunks_exact(self.sites.len() / 2).enumerate() {
            let x = wall as f32 * self.width * unit;
            for (i, site) in sites.iter().enumerate() {
                if site.film > 0.008 {
                    let y = (i as f32 + 0.5) * self.pitch * unit;
                    emit(x, y, 24. * unit, site.film * 0.05);
                }
            }
        }
        for p in &self.fluid {
            emit(
                p.x * unit,
                p.y * unit,
                14. * unit,
                self.sites[p.site].weight * 0.081,
            );
        }
    }

    pub(super) fn advance(&mut self, x: f32, y: f32) {
        let (x, y) = (x / self.unit, y / self.unit);
        let (last_x, last_y) = self.previous.replace((x, y)).unwrap_or((x, y));
        let vx = ((x - last_x) / STEP).clamp(-2400., 2400.);
        let vy = ((y - last_y) / STEP).clamp(-2400., 2400.);
        if !self.active() && (x < -77. || x > self.width + 77.) {
            return;
        }
        self.feed(x, y, vx);
        self.interact();

        let half = self.width * 0.5;
        let offset = (x - half) / 26.;
        let exposure = (1. - offset * offset).max(0.);
        let speed = vx.abs().min(950.);
        let pressure = 6620. + (self.width - 44.) * 540. + speed * (7. + speed * 0.006);
        let shear = (vy * 0.035).clamp(-29., 29.);
        let suction = shear.abs() * (140. + shear.abs() * 4.);
        let limit = 3.5 / (STEP * self.unit);
        self.fluid.retain_mut(|p| {
            let dx = x - p.x;
            let dy = y - p.y;
            let d2 = dx * dx + dy * dy;
            let near = 1. / (1. + d2 / 2200.);
            let (distance, normal) = if p.x <= half {
                (p.x, 1.)
            } else {
                (self.width - p.x, -1.)
            };
            let adhesion =
                (1010. + (5. * dy * dy / (1. + shear * shear * 0.02)).min(1150.)) * distance;
            p.tug = (p.tug * 0.86).max(pressure * near * exposure);
            let outward = 4050. + p.tug + suction * near * exposure - adhesion;

            // Near the walls the film clings. In the open gap the same pointer
            // velocity pulls harder, so the neck can bend ahead of its roots.
            let slip = distance / half;
            let grip = 1. / (1. + d2 / 320.);
            let drag = 11. * grip * slip;
            let shear_force = shear * 2520. * grip * slip * slip;
            p.vx += (p.ax + vx * (1.2 * near + drag) + normal * outward - 43. * p.vx) * STEP;
            p.vy += (p.ay + dy * near * 910. + vy * (5. * near + drag) + shear_force - 43. * p.vy)
                * STEP;
            let scale = (limit / (p.vx * p.vx + p.vy * p.vy + 0.01).sqrt()).min(1.);
            p.vx *= scale;
            p.vy *= scale;
            p.x += p.vx * STEP;
            p.y += p.vy * STEP;
            if p.x < 1.25 || p.x > self.width - 1.25 {
                p.x = p.x.clamp(1.25, self.width - 1.25);
                p.vx = 0.;
            }
            if p.y < 0. || p.y >= self.height {
                self.sites[p.site].weight = 0.;
                return false;
            }
            let site = &mut self.sites[p.site];
            let rate = if site.request > site.weight {
                0.44
            } else {
                0.08
            };
            site.weight += (site.request - site.weight) * rate;
            if site.weight <= 0.003 {
                site.weight = 0.;
            }
            site.weight > 0.
        });
    }

    fn feed(&mut self, x: f32, y: f32, vx: f32) {
        let reach = 59. + (vx.abs() * 0.013).min(18.);
        let count = self.sites.len() / 2;
        self.wet = false;
        for (wall, sites) in self.sites.chunks_exact_mut(count).enumerate() {
            let bank = wall as f32 * self.width;
            let normal = if wall == 0 { 1. } else { -1. };
            let dx = x - bank;
            for i in 0..count {
                let at = (i as f32 + 0.5) * self.pitch;
                let dy = y - at;
                let adjacent = sites[i.saturating_sub(1)].film + sites[(i + 1).min(count - 1)].film;
                let site = &mut sites[i];
                let rate = if site.weight > site.film { 0.16 } else { 0.09 };
                site.flux = (site.weight - site.film) * rate + 0.22 * (adjacent - 2. * site.film);
                site.request = ((reach - (dx * dx + dy * dy).sqrt()) / 29.).clamp(0., 1.);
                // A site owns at most one parcel, including during reversal.
                if site.weight == 0. && site.request > 0. {
                    self.fluid.push(Parcel {
                        site: wall * count + i,
                        x: bank + normal * SPACING,
                        y: at,
                        vx: normal * 20.,
                        ..Parcel::default()
                    });
                }
            }
            for site in sites {
                site.film += site.flux;
                self.wet |= site.film > 0.008;
            }
        }
    }

    fn interact(&mut self) {
        // Empty border cells let each query visit the same nine neighbours.
        // One-based links descend in insertion order, so visit each pair once.
        self.bins.fill(0);
        for (i, p) in self.fluid.iter_mut().enumerate() {
            p.bin = (p.x / CELL) as usize + 1 + ((p.y / CELL) as usize + 1) * self.stride;
            p.next = std::mem::replace(&mut self.bins[p.bin], i + 1);
            p.ax = 0.;
            p.ay = 0.;
        }
        for i in 0..self.fluid.len() {
            let (left, right) = self.fluid.split_at_mut(i + 1);
            let p = &mut left[i];
            let weight = self.sites[p.site].weight;
            for row in [p.bin - self.stride, p.bin, p.bin + self.stride] {
                for &head in &self.bins[row - 1..=row + 1] {
                    let mut link = head;
                    while link > i + 1 {
                        let q = &mut right[link - i - 2];
                        link = q.next;
                        let dx = q.x - p.x;
                        let dy = q.y - p.y;
                        let d2 = dx * dx + dy * dy;
                        if d2 >= CELL * CELL {
                            continue;
                        }
                        let d = (d2 + 0.0001).sqrt();
                        let falloff = 1. - d / CELL;
                        let strength = if d < SPACING { 18000. } else { 840. };
                        let force = strength * (d - SPACING) * falloff / d;
                        let ax = dx * force + (q.vx - p.vx) * falloff * 1.6;
                        let ay = dy * force + (q.vy - p.vy) * falloff * 1.6;
                        let other = self.sites[q.site].weight;
                        p.ax += ax * other;
                        p.ay += ay * other;
                        q.ax -= ax * weight;
                        q.ay -= ay * weight;
                    }
                }
            }
        }
    }
}
