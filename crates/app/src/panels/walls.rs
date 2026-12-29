//! The Appearance page and Wallpaper meter share the same in-memory choices.
use crate::{desktop::Desktop, settings::WALLPAPERS};
use glass_ui::view::{Rect, View};
use std::sync::Arc;

const COLUMNS: usize = 3;
const GAP: f32 = 8.;
const STATUS: f32 = 28.;
const BROWSE: usize = WALLPAPERS.len();
const COUNT: usize = BROWSE + 1;

pub(super) enum Target {
    Appearance,
    Meter,
}

#[derive(Default)]
pub(super) struct Pictures<'a> {
    images: [Option<&'a Arc<[u8]>>; COUNT],
    selected: Option<usize>,
}

fn tile_size(width: f32) -> (f32, f32) {
    let w = (width - GAP * (COLUMNS - 1) as f32) / COLUMNS as f32;
    // Five pixels on each edge, seven between the image and its 16px label.
    let h = ((w - 10.) / 1.55 + 33.).max(74.);
    (w, h)
}

pub(super) fn height(width: f32) -> f32 {
    let rows = COUNT.div_ceil(COLUMNS) as f32;
    (tile_size(width).1 * rows + GAP * (rows - 1.) + STATUS).ceil()
}

impl<'a> Pictures<'a> {
    pub(super) fn new(d: &'a Desktop) -> Self {
        let mut pictures = Self::default();
        for (i, name) in WALLPAPERS.iter().enumerate() {
            pictures.images[i] = d.wallpaper_option(name);
        }
        pictures.select(
            d.cfg.text("wallpaper"),
            d.custom_picture,
            d.wallpaper.as_ref(),
        );
        pictures
    }

    fn select(&mut self, name: &str, custom: bool, current: Option<&'a Arc<[u8]>>) {
        // The saved preset stays unchanged while a local picture is active.
        // Never depict it as selected solely because it is stored in settings.
        self.images[BROWSE] = None;
        self.selected = current.and_then(|_| {
            if custom {
                Some(BROWSE)
            } else {
                WALLPAPERS.iter().position(|&s| s == name)
            }
        });
        if let Some(index) = self.selected {
            self.images[index] = self.images[index].or(current);
        }
    }

    fn status(&self) -> &'static str {
        match self.selected {
            Some(BROWSE) => "Local picture · This session only",
            Some(_) => "Applies to the Glass preview only",
            None => "Choose a picture to preview",
        }
    }

    pub(super) fn draw(&self, v: &mut View, area: Rect, target: Target) {
        let (width, height) = tile_size(area.width);
        for (index, image) in self.images.iter().copied().enumerate() {
            let tile = area.at(
                (index % COLUMNS) as f32 * (width + GAP),
                (index / COLUMNS) as f32 * (height + GAP),
                width,
                height,
            );
            if v.current_clip()
                .is_some_and(|clip| tile.intersection(clip).height <= 0.)
            {
                continue;
            }
            let (label, action) = if index == BROWSE {
                ("Browse…", "customWall".into())
            } else {
                let name = WALLPAPERS[index];
                let command = match target {
                    Target::Appearance => "set:wallpaper",
                    Target::Meter => "picture",
                };
                (name, format!("{command}:{name}"))
            };
            let selected = self.selected == Some(index);
            let face = v.button_face(tile, &action, selected);
            let w = face.width - 10.;
            let h = w / 1.55;
            let preview = face.at(5., (face.height - h - 23.) / 2., w, h);
            if let Some(pixels) = image {
                v.photo(preview, Arc::clone(pixels), 9., 1., 0.5);
            } else if index == BROWSE {
                v.icon(preview, '\u{E91B}', 23., v.dim);
            } else {
                v.rect(preview, 9., v.ink, 0.055);
                if h >= 46. && w >= 68. {
                    let top = (h - 40.) / 2.;
                    v.icon(preview.at(0., top, w, 22.), '\u{E91B}', 18., v.dim);
                    v.center(
                        preview.at(0., top + 24., w, 16.),
                        "No preview",
                        11.,
                        v.dim,
                        false,
                    );
                } else {
                    v.icon(preview, '\u{E91B}', 18., v.dim);
                }
            }
            v.center(
                preview.at(-3., h + 7., w + 6., 16.),
                label,
                12.,
                v.ink,
                selected,
            );
            v.button_hit(tile, action, 10.);
        }
        v.text(
            area.at(0., area.height - STATUS, area.width, STATUS),
            self.status(),
            12.,
            v.dim,
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::view::Paint;

    #[test]
    fn presets_keep_their_panel_specific_commands_and_column_spacing() {
        for (target, prefix, width) in [
            (Target::Appearance, "set:wallpaper", 612.),
            (Target::Meter, "picture", 320.),
        ] {
            let area = Rect::new(0., 0., width, height(width));
            let mut v = View::new(width, area.height, (-1., -1.), false);
            v.layer("choices", area);
            Pictures::default().draw(&mut v, area, target);
            assert_eq!(v.hits.len(), COUNT);
            for (i, name) in WALLPAPERS.iter().enumerate() {
                assert_eq!(v.hits[i].action, format!("{prefix}:{name}"));
            }
            assert_eq!(v.hits[BROWSE].action, "customWall");
            let first = v.hits[0].rect;
            assert_eq!(v.hits[1].rect.x, first.width + GAP);
            assert_eq!(v.hits[3].rect.y, first.height + GAP);
            assert!(v.hits[BROWSE].rect.y + first.height <= area.height - STATUS);
            assert!(v.layers[0].items.iter().any(
                |item| matches!(&item.paint, Paint::Text { value, .. } if value == "No preview")
            ));
        }
    }

    #[test]
    fn custom_picture_does_not_replace_or_highlight_the_saved_preset() {
        let preset: Arc<[u8]> = Arc::from([1_u8]);
        let local: Arc<[u8]> = Arc::from([2_u8]);
        let mut choices = Pictures::default();
        choices.images[0] = Some(&preset);
        choices.select(WALLPAPERS[0], true, Some(&local));
        assert_eq!(choices.selected, Some(BROWSE));
        assert!(choices.status().contains("session"));
        assert!(Arc::ptr_eq(choices.images[0].unwrap(), &preset));
        assert!(Arc::ptr_eq(choices.images[BROWSE].unwrap(), &local));
        choices.select(WALLPAPERS[0], false, Some(&preset));
        assert_eq!(choices.selected, Some(0));
        assert!(choices.images[BROWSE].is_none());
        choices.select(WALLPAPERS[0], false, None);
        assert!(choices.selected.is_none());
    }

    #[test]
    fn clipped_choices_draw_only_visible_borrowed_images_and_actions() {
        let picture: Arc<[u8]> = Arc::from([1_u8]);
        let area = Rect::new(0., 0., 320., height(320.));
        let mut v = View::new(320., 60., (0., 0.), false);
        v.layer("choices", area);
        v.clip(Some(Rect::new(0., 0., 320., 60.)));
        let mut pictures = Pictures::default();
        pictures.select(WALLPAPERS[0], false, Some(&picture));
        pictures.draw(&mut v, area, Target::Meter);
        assert_eq!(v.hits.len(), COLUMNS);
        assert!(v.hits.iter().all(|hit| hit.rect.height == 60.));
        assert!(v.layers[0].items.iter().any(|item|
            matches!(&item.paint, Paint::Photo { pixels, .. } if Arc::ptr_eq(pixels, &picture))));
    }
}
