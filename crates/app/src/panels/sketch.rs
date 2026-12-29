//! Imported pictures and their annotations live only in the current session.
use super::{CLIP_LIMIT, Clip, FULL, Field, Home, LocalTime, Rect, View};
use std::{collections::HashSet, sync::Arc};

const COLOURS: [u32; 4] = [0xff7259, 0xffc348, 0x55dcab, 0xffffff];
const POINT_LIMIT: usize = 4096;
const IMAGE_BUDGET: usize = 32 * 1024 * 1024;
const WIDTH: f32 = 1200.;
const HEIGHT: f32 = 675.;

#[derive(Clone, Copy)]
struct Point {
    x: u16,
    y: u16,
    colour: u8,
    first: bool,
}

#[derive(Clone)]
pub(super) struct Picture {
    id: usize,
    bytes: Arc<[u8]>,
    ink: Arc<Vec<Point>>,
}

pub(super) struct Sketch {
    picture: Picture,
    original_len: usize,
    colour: u8,
}

impl Picture {
    pub(super) fn draw(&self, v: &mut View, r: Rect) {
        if r.width <= 0. || r.height <= 0. || r.y + r.height <= 0. || r.y >= v.height {
            return;
        }
        v.photo(r, self.bytes.clone(), 0., 1., 0.5);
        let tip = 5. * r.width / WIDTH;
        let radius = tip / 2.;
        let mut previous = None;
        for point in self.ink.iter() {
            let x = r.x + f32::from(point.x) * r.width / WIDTH;
            let y = r.y + f32::from(point.y) * r.height / HEIGHT;
            let colour = COLOURS[usize::from(point.colour)];
            if !point.first
                && let Some((px, py)) = previous
            {
                v.line(px, py, x, y, tip, colour);
            }
            // A round tip covers flat line joins and single-point strokes.
            v.rect(
                Rect::new(x - radius, y - radius, tip, tip),
                radius,
                colour,
                1.,
            );
            previous = Some((x, y));
        }
    }
}

impl Home {
    pub fn add_picture(&mut self, bytes: Arc<[u8]>) -> Result<(), &'static str> {
        self.add_image(bytes, None)
    }

    pub fn add_screenshot(
        &mut self,
        bytes: Arc<[u8]>,
        now: &LocalTime,
    ) -> Result<(), &'static str> {
        self.add_image(
            bytes,
            Some(format!("Screenshot {:02}:{:02}", now.hour, now.minute)),
        )
    }

    fn add_image(&mut self, bytes: Arc<[u8]>, label: Option<String>) -> Result<(), &'static str> {
        if bytes.is_empty() {
            return Err("No picture was supplied.");
        }
        if self.clips.len() >= CLIP_LIMIT {
            return Err(FULL);
        }
        // Count shared image data once, including screenshots and annotated copies.
        let mut stored = HashSet::new();
        let total = self
            .clips
            .iter()
            .filter_map(|c| c.picture.as_ref().map(|p| &p.bytes))
            .chain(std::iter::once(&bytes))
            .filter(|image| stored.insert(image.as_ptr()))
            .map(|image| image.len())
            .sum::<usize>();
        if total > IMAGE_BUDGET {
            return Err("Stash holds up to 32 MiB of images. Remove a picture first.");
        }
        self.insert_picture(
            Picture {
                id: 0,
                bytes,
                ink: Arc::default(),
            },
            label,
        );
        Ok(())
    }

    fn insert_picture(&mut self, mut picture: Picture, label: Option<String>) {
        self.picture_id = self.picture_id.saturating_add(1);
        picture.id = self.picture_id;
        self.clips.insert(
            0,
            Clip {
                text: label.unwrap_or_else(|| format!("Picture {}", self.picture_id)),
                picture: Some(picture),
                kept: false,
            },
        );
        self.filter = 0;
        self.selected = 0;
        self.query.clear();
        self.edit(Field::None);
        self.reset_scroll();
    }

    fn latest_picture(&self, image: &Arc<[u8]>) -> Option<(usize, &Picture)> {
        self.clips
            .iter()
            .enumerate()
            .filter_map(|(index, clip)| Some((index, clip.picture.as_ref()?)))
            .filter(|(_, picture)| Arc::ptr_eq(image, &picture.bytes))
            .max_by_key(|(_, picture)| picture.id)
    }

    pub fn draw_picture(&self, v: &mut View, r: Rect, image: &Arc<[u8]>) {
        if let Some((_, picture)) = self.latest_picture(image) {
            // Centre-crop the completed canvas and ink together for a square pill thumbnail.
            let outer = v.current_clip();
            let width = r.width.max(r.height * WIDTH / HEIGHT);
            let height = width * HEIGHT / WIDTH;
            v.clip(Some(outer.map_or(r, |clip| clip.intersection(r))));
            picture.draw(
                v,
                r.at(
                    (r.width - width) * 0.5,
                    (r.height - height) * 0.5,
                    width,
                    height,
                ),
            );
            v.clip(outer);
        } else {
            v.image(r, image.clone());
        }
    }

    pub fn annotate_picture(&mut self, image: &Arc<[u8]>) -> bool {
        let Some((index, _)) = self.latest_picture(image) else {
            return false;
        };
        self.annotate(index);
        true
    }

    pub(super) fn annotate(&mut self, index: usize) {
        self.edit(Field::None);
        self.sketch = self
            .clips
            .get(index)
            .and_then(|clip| clip.picture.as_ref())
            .map(|source| Sketch {
                original_len: source.ink.len(),
                picture: source.clone(),
                colour: self.ink,
            });
    }

    pub fn save_sketch(&mut self) -> Result<Arc<[u8]>, &'static str> {
        if self.clips.len() >= CLIP_LIMIT {
            return Err(FULL);
        }
        let sketch = self
            .sketch
            .take()
            .ok_or("Choose a picture to annotate first.")?;
        let image = Arc::clone(&sketch.picture.bytes);
        self.insert_picture(sketch.picture, None);
        Ok(image)
    }

    pub(super) fn sketch_command(&mut self, action: &str, index: usize) {
        let Some(sketch) = &mut self.sketch else {
            return;
        };
        match action {
            "ink" if index < COLOURS.len() => {
                self.ink = index as u8;
                sketch.colour = self.ink;
            }
            "clearSketch" if sketch.picture.ink.len() > sketch.original_len => {
                Arc::make_mut(&mut sketch.picture.ink).truncate(sketch.original_len);
            }
            "discardSketch" => self.sketch = None,
            "saveSketch" => {
                if let Err(message) = self.save_sketch() {
                    self.notify(message)
                }
            }
            _ => {}
        }
    }

    pub fn point(&mut self, bounds: Rect, x: f32, y: f32, first: bool) {
        let Some(sketch) = &mut self.sketch else {
            return;
        };
        let ink = &mut sketch.picture.ink;
        if ink.len() >= POINT_LIMIT
            || !bounds.width.is_finite()
            || !bounds.height.is_finite()
            || !bounds.x.is_finite()
            || !bounds.y.is_finite()
            || bounds.width <= 0.
            || bounds.height <= 0.
            || !x.is_finite()
            || !y.is_finite()
        {
            return;
        }
        let x = ((x - bounds.x) * WIDTH / bounds.width)
            .round()
            .clamp(3., WIDTH - 3.) as u16;
        let y = ((y - bounds.y) * HEIGHT / bounds.height)
            .round()
            .clamp(3., HEIGHT - 3.) as u16;
        if !first
            && (ink.len() == sketch.original_len
                || ink.last().is_some_and(|p| (p.x, p.y) == (x, y)))
        {
            return;
        }
        Arc::make_mut(ink).push(Point {
            x,
            y,
            colour: sketch.colour,
            first,
        });
    }

    pub fn sketch(&self, v: &mut View, r: Rect) {
        let body = r.inset(18.);
        let w = body.width;
        v.tool(body.at(w - 32., 0., 32., 32.), '\u{e711}', "close");
        let Some(sketch) = &self.sketch else {
            v.center(
                body,
                "Choose a picture from Stash to annotate it.",
                14.,
                v.dim,
                false,
            );
            return;
        };
        v.text(
            body.at(0., 0., w - 80., 32.),
            "Screenshot preview",
            19.,
            v.ink,
            true,
        );
        v.tool(
            body.at(w - 68., 0., 32., 32.),
            '\u{e777}',
            "home:clearSketch",
        );
        let height = (w * HEIGHT / WIDTH).min(body.height - 84.);
        if height <= 0. {
            v.center(body, "Enlarge the preview to draw.", 13., v.dim, false);
            return;
        }
        let width = height * WIDTH / HEIGHT;
        let canvas = body.at((w - width) / 2., 40., width, height);
        sketch.picture.draw(v, canvas);
        v.hit(canvas, "inkSurface");
        let y = body.height - 32.;
        for (i, colour) in COLOURS.into_iter().enumerate() {
            let target = body.at(i as f32 * 34., y, 32., 32.);
            let action = format!("home:ink:{i}");
            let hover = v.fade(&action, v.over(target));
            v.rect(target.inset(5. - 2. * hover), 14., colour, 1.);
            if usize::from(sketch.colour) == i {
                v.outline(target.inset(2.), 14., v.ink, 1., 1.5);
            }
            v.button_hit(target, action, 14.);
        }
        if sketch.picture.ink.len() >= POINT_LIMIT {
            v.text(
                body.at(142., y, w - 288., 32.),
                "Drawing limit reached",
                12.,
                v.dim,
                false,
            );
        }
        if self.clips.len() >= CLIP_LIMIT {
            v.text(body.at(142., y, w - 142., 32.), FULL, 12., v.dim, false);
            return;
        }
        v.button(
            body.at(w - 136., y, 136., 32.),
            "Save to stash",
            "saveSketch",
            true,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::view::Paint;

    #[test]
    fn latest_annotation_is_used_even_after_reordering_shared_pictures() {
        let mut home = Home::default();
        let image: Arc<[u8]> = Arc::from([1_u8]);
        let time = LocalTime {
            hour: 9,
            minute: 5,
            ..Default::default()
        };
        home.add_screenshot(image.clone(), &time).unwrap();
        assert_eq!(home.clips[0].text, "Screenshot 09:05");
        assert!(home.annotate_picture(&image));
        home.command("home:ink:1");
        home.point(Rect::new(0., 0., 1200., 675.), 500., 200., true);
        assert!(Arc::ptr_eq(&home.save_sketch().unwrap(), &image));
        home.command("home:keep:1");
        assert!(home.annotate_picture(&image));
        let sketch = home.sketch.as_ref().unwrap();
        assert_eq!(sketch.original_len, 1);
        assert_eq!(sketch.colour, 1);
    }

    #[test]
    fn refusal_keeps_the_source_and_edit_intact() {
        let mut home = Home::default();
        assert!(home.add_picture(Arc::from([])).is_err());
        let image: Arc<[u8]> = Arc::from([1_u8]);
        for _ in 0..CLIP_LIMIT {
            home.add_picture(image.clone()).unwrap();
        }
        assert!(home.annotate_picture(&image));
        assert_eq!(home.save_sketch(), Err(FULL));
        assert!(home.sketch.is_some());
        assert_eq!(home.clips.len(), CLIP_LIMIT);
        home.command("home:removeClip:1");
        assert!(home.save_sketch().is_ok());
    }

    #[test]
    fn annotations_share_pixels_and_preserve_the_source() {
        let mut home = Home::default();
        home.add_picture(Arc::from([1_u8])).unwrap();
        home.command("home:annotate:0");
        let bounds = Rect::new(20., 10., 600., 337.5);
        home.point(bounds, 320., 110., true);
        home.point(bounds, 420., 210., false);
        home.command("home:saveSketch");
        let copy = home.clips[0].picture.as_ref().unwrap();
        let source = home.clips[1].picture.as_ref().unwrap();
        assert!(Arc::ptr_eq(&copy.bytes, &source.bytes));
        assert!(source.ink.is_empty());
        assert_eq!((copy.ink[0].x, copy.ink[0].y), (600, 200));
        assert_eq!(copy.ink.len(), 2);
        home.command("home:annotate:0");
        home.point(bounds, 40., 50., true);
        home.command("home:clearSketch");
        assert_eq!(home.sketch.as_ref().unwrap().picture.ink.len(), 2);
        home.command("home:discardSketch");
        assert!(home.sketch.is_none());
        assert_eq!(home.clips.len(), 2);
        assert_eq!(home.save(), Home::default().save());
    }

    #[test]
    fn input_bounds_and_stroke_breaks_hold_at_different_sizes() {
        let mut home = Home::default();
        home.add_picture(Arc::from([1_u8])).unwrap();
        home.command("home:annotate:0");
        home.command("home:ink:2");
        let bounds = Rect::new(0., 0., 1200., 675.);
        home.point(bounds, 10., 10., false);
        home.point(bounds, 20., 20., true);
        home.point(bounds, 20., 20., false);
        home.point(bounds, 30., 30., false);
        home.point(bounds, 40., 40., true);
        let mut view = View::new(720., 492., (0., 0.), false);
        home.sketch(&mut view, Rect::new(0., 0., 720., 492.));
        let lines = view.layers[0]
            .items
            .iter()
            .filter(|d| matches!(d.paint, Paint::Line(_, _, _, 0x55dcab)));
        assert_eq!(lines.count(), 1);
        assert!(view.hits.iter().any(|h| h.action == "inkSurface"));
        for _ in 0..POINT_LIMIT {
            home.point(bounds, -1., 900., true);
        }
        let ink = &home.sketch.as_ref().unwrap().picture.ink;
        assert_eq!(ink.len(), POINT_LIMIT);
        assert_eq!((ink.last().unwrap().x, ink.last().unwrap().y), (3, 672));
        home.command("home:clearClips");
        assert!(home.clips.is_empty() && home.sketch.is_none());
    }
}
