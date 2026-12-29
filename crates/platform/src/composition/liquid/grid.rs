//! The same wet gap can run across a row or down a column. Rotate the
//! coordinate system, never the live thumbnails or their input rectangles.
use super::*;
use glass_ui::view::SwitchGrid;

#[derive(Clone, Copy, PartialEq, Debug)]
struct Lane {
    vertical: bool,
    first: Rect,
    last: f32,
}

impl Lane {
    fn point(self, p: Vector2, clip: Rect) -> Vector2 {
        if self.vertical {
            Vector2::new(p.Y - clip.y, clip.x + clip.width - p.X)
        } else {
            p - Vector2::new(clip.x, clip.y)
        }
    }

    fn surface(self, at: Vector2) -> Surface {
        let mut card = self.first;
        let stride = card.width + GAP;
        let slot = ((at.X - card.x - card.width * 0.5) / stride).round();
        card.x = (card.x + stride * slot).clamp(card.x, self.last);
        Surface::new(card, [self.first.x, self.last])
    }
}

fn centre(grid: SwitchGrid, index: usize) -> Vector2 {
    let r = grid.first;
    Vector2::new(
        r.x + r.width * 0.5 + (index % grid.columns) as f32 * (r.width + grid.gap),
        r.y + r.height * 0.5 + (index / grid.columns) as f32 * (r.height + grid.gap),
    )
}

fn lane(grid: SwitchGrid, p: Vector2, vertical: bool) -> Option<Lane> {
    let start = centre(grid, 0);
    let dx = grid.first.width + grid.gap;
    let dy = grid.first.height + grid.gap;
    let x = (p.X - start.X) / dx;
    let y = (p.Y - start.Y) / dy;
    let col = (x + 0.5).floor();
    let row = (y + 0.5).floor();
    if col < 0.
        || row < 0.
        || col >= grid.columns as f32
        || row >= grid.count.div_ceil(grid.columns) as f32
    {
        return None;
    }
    let (col, row) = (col as usize, row as usize);
    if row * grid.columns + col >= grid.count {
        return None;
    }
    let across = grid.columns.min(grid.count - row * grid.columns);
    let down = (grid.count - col).div_ceil(grid.columns);
    let proximity = |z: f32, n: usize| {
        if n < 2 {
            return 0.;
        }
        let edge = z.floor().clamp(0., (n - 2) as f32) + 0.5;
        (0.28 - (z - edge).abs()).max(0.)
    };
    let a = proximity(x, across);
    let b = proximity(y, down);
    // Hysteresis keeps the film on the same axis while crossing a corner.
    let vertical = if vertical {
        down > 1 && a <= b + 0.04
    } else {
        b > a + 0.04
    };
    let (index, stride, cross, count) = if vertical {
        (col, dy, dx, down)
    } else {
        (row * grid.columns, dx, dy, across)
    };
    let mut out = Lane {
        vertical,
        first: grid.first,
        last: 0.,
    };
    let origin = out.point(centre(grid, index), grid.clip);
    let width = stride - GAP;
    let height = cross - GAP;
    out.first = Rect::new(
        origin.X - width * 0.5,
        origin.Y - height * 0.5,
        width,
        height,
    );
    out.last = out.first.x + (count - 1) as f32 * stride;
    Some(out)
}

pub(super) struct GridLens {
    grid: SwitchGrid,
    lane: Lane,
    cursor: Vector2,
    target: Vector2,
    travel: Option<(Vector2, f32)>,
    changed: bool,
}

impl GridLens {
    fn new(grid: SwitchGrid, cursor: Vector2) -> Self {
        let target = centre(grid, grid.selected);
        Self {
            grid,
            lane: lane(grid, target, false).expect("valid selected tile"),
            target,
            cursor,
            travel: None,
            changed: true,
        }
    }

    fn select(&mut self, selected: usize) {
        if self.grid.selected == selected {
            return;
        }
        self.grid.selected = selected;
        let next = centre(self.grid, selected);
        let delta = next - self.target;
        let pitch = self.grid.first;
        // Navigate adjacent windows through their shared edge. A wrap, a
        // reflow or a filter must never sweep through unrelated windows.
        let adjacent = (delta.X.abs() < 0.5 && delta.Y.abs() <= pitch.height + self.grid.gap + 0.5)
            || (delta.Y.abs() < 0.5 && delta.X.abs() <= pitch.width + self.grid.gap + 0.5);
        self.travel = adjacent.then_some((self.target, 0.));
        self.target = next;
        self.changed |= !adjacent;
    }

    pub(super) fn point(&mut self, cursor: Vector2) -> bool {
        if self.cursor == cursor {
            return false;
        }
        self.cursor = cursor;
        let over = self.grid.clip.contains(cursor.X, cursor.Y)
            && lane(self.grid, cursor, self.lane.vertical).is_some();
        let next = if over {
            cursor
        } else {
            centre(self.grid, self.grid.selected)
        };
        if self.target == next {
            return false;
        }
        self.target = next;
        self.travel = None;
        true
    }

    fn next(&mut self, dt: f32) -> Vector2 {
        if let Some((start, elapsed)) = self.travel {
            let t = (elapsed + dt / 0.115).min(1.);
            self.travel = (t < 1.).then_some((start, t));
            let u = 2. * t - 1.;
            // Let the keyboard's pull linger at contact. The fluid solver
            // still determines whether the banks meet and how they separate.
            start + (self.target - start) * (0.5 + u * (0.07 + 0.43 * u * u))
        } else {
            self.target
        }
    }

    pub(super) fn transform(&self, visual: &ShapeVisual, scale: f32) -> Result<()> {
        let clip = self.grid.clip;
        let (size, offset, angle) = if self.lane.vertical {
            (
                Vector2::new(clip.height, clip.width),
                Vector2::new(clip.x + clip.width, clip.y),
                90.,
            )
        } else {
            (
                Vector2::new(clip.width, clip.height),
                Vector2::new(clip.x, clip.y),
                0.,
            )
        };
        visual.SetSize(size * scale)?;
        visual.SetOffset(Vector3::new(offset.X * scale, offset.Y * scale, 0.))?;
        visual.SetRotationAngleInDegrees(angle)
    }

    pub(super) fn advance(&mut self, surface: &mut Surface, dt: f32) -> bool {
        let p = self.next(dt);
        let next = lane(self.grid, p, self.lane.vertical).unwrap_or(self.lane);
        let local = next.point(p, self.grid.clip);
        let reset = self.changed || self.lane != next;
        if reset {
            self.lane = next;
            self.changed = false;
            *surface = next.surface(local);
        }
        surface.pull(local);
        surface.step(dt);
        surface.moving |= self.travel.is_some();
        reset
    }
}

impl Layer {
    pub(in crate::composition) fn switch_focus(
        &mut self,
        device: &CompositionGraphicsDevice,
        input: Option<SwitchGrid>,
        cursor: Vector2,
        accent: u32,
        scale: f32,
        speed: f32,
    ) -> Result<()> {
        let Some(grid) = input.filter(|g| {
            g.columns > 0
                && g.selected < g.count
                && g.clip.width > 0.
                && g.clip.height > 0.
                && g.first.width > 2. * R + GAP
                && g.first.height > 2. * R + GAP
        }) else {
            if let Some(old) = self.preview_rim.take() {
                self.visual.Children()?.Remove(&old.visual)?;
            }
            return Ok(());
        };

        if let Some(rim) = &mut self.preview_rim
            && let Some(lens) = &mut rim.grid
            && rim.accent == accent
            && (rim.patch.is_some() || grid.count == 1)
        {
            rim.speed = speed;
            if (SwitchGrid {
                selected: grid.selected,
                ..lens.grid
            }) != grid
            {
                *lens = GridLens::new(grid, cursor);
            } else if lens.grid.selected == grid.selected {
                return Ok(());
            } else {
                lens.select(grid.selected);
                lens.cursor = cursor;
            }
            if !rim.surface.moving {
                rim.at = Instant::now();
            }
            rim.surface.moving = true;
            return Ok(());
        }
        let c = &self.visual.Compositor()?;
        let lens = GridLens::new(grid, cursor);
        let surface = lens.lane.surface(lens.lane.point(lens.target, grid.clip));
        let mut rim = Box::new(Rim::new(
            c,
            device,
            surface.card,
            accent,
            scale,
            surface.span,
        )?);
        if rim.patch.is_none() && grid.count > 1 {
            rim.patch = Some(water::Patch::new(
                c,
                device,
                &rim.visual,
                surface.card.height,
            )?);
        }
        rim.visual.SetRelativeSizeAdjustment(Vector2::default())?;
        rim.visual.SetClip(&c.CreateInsetClip()?)?;
        lens.transform(&rim.visual, scale)?;
        rim.grid = Some(lens);
        rim.speed = speed;
        rim.visibility(c, true, None)?;
        let children = self.visual.Children()?;
        if let Some(old) = &self.preview_rim {
            children.Remove(&old.visual)?;
        }
        children.InsertAtTop(&rim.visual)?;
        self.preview_rim = Some(rim);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> SwitchGrid {
        SwitchGrid {
            first: Rect::new(21., 65., 256., 180.),
            clip: Rect::new(16., 60., 794., 380.),
            columns: 3,
            gap: 8.,
            count: 5,
            selected: 0,
        }
    }

    #[test]
    fn film_runs_only_between_real_neighbours_and_ignores_empty_slots() {
        let g = layout();
        let start = centre(g, 0);
        let mut lens = GridLens::new(g, start);
        let mut surface = lens.lane.surface(lens.lane.point(start, g.clip));
        for (index, vertical) in [(1, false), (3, true), (1, false)] {
            let p = (start + centre(g, index)) * 0.5;
            assert!(lens.point(p));
            for _ in 0..100 {
                lens.advance(&mut surface, 1. / 120.);
            }
            assert_eq!(lens.lane.vertical, vertical);
            assert_eq!(surface.films.len(), 2);
            let light = surface.reflection().0;
            let c = surface.flow.contact.as_mut().unwrap();
            let y = light.Y - surface.card.y;
            c.shade(Vector2::new(light.X - c.left, y), 0xffb484);
            assert!(c.connected_at(y));
            assert!(!surface.moving);
        }
        assert!(lane(g, centre(g, 5), false).is_none());
        assert!(lens.point(centre(g, 5)));
        assert_eq!(lens.target, start);
        let last = lane(g, centre(g, 4), false).unwrap();
        assert_eq!(last.last - last.first.x, 264.);
    }

    #[test]
    fn keyboard_reclaims_focus_from_a_still_pointer_and_wraps_without_ghost_tiles() {
        let g = layout();
        let start = centre(g, 0);
        let mut lens = GridLens::new(g, start);
        let mut surface = lens.lane.surface(lens.lane.point(start, g.clip));
        for i in [1, 0, 3, 4] {
            lens.select(i);
            assert!(!lens.point(start));
            let mut wet = false;
            for _ in 0..118 {
                lens.advance(&mut surface, 1. / 120.);
                wet |= surface.flow.contact.is_some();
            }
            assert!(wet && !surface.moving);
            assert_eq!(surface.films.len(), 1);
            assert_eq!(lens.target, centre(g, i));
        }
        lens.select(0);
        assert!(lens.travel.is_none());
        lens.advance(&mut surface, 1. / 120.);
        assert_eq!(surface.films[0].slot, 0);
    }
}
