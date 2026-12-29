//! A Glass surface for Explorer's hidden notification buttons.
use super::{Desktop, Effect, Rect, View, page_size};
use crate::input::tray_edge;

const CELL: f32 = 40.;
const PAD: f32 = 12.;
const WIDTH: f32 = 5. * CELL + 2. * PAD;

// Reserve the final cell for Explorer, even on a full row.
fn rows_for(count: usize, columns: usize) -> usize {
    count / columns + 1
}

fn bounds(
    screen: (f32, f32),
    size: (f32, f32),
    anchor: (f32, f32, f32),
    top: bool,
) -> (Rect, Effect) {
    let (width, height) = size;
    let (x, y, edge) = anchor;
    let left = (x - width * 0.5)
        .round()
        .clamp(8., (screen.0 - width - 8.).max(8.));
    let origin = if top { edge + 8. } else { edge - height - 8. };
    let r = Rect::new(
        left,
        origin.round().clamp(0., (screen.1 - height).max(0.)),
        width,
        height,
    );
    (
        r,
        Effect::Preview {
            pivot_x: ((x - r.x) / width).clamp(0., 1.),
            pivot_y: (y - r.y) / height,
            card_span: [0., 0.],
            focus: None,
        },
    )
}

pub(super) fn draw(d: &mut Desktop, v: &mut View) {
    let top = d.top();
    let Some(anchor) = tray_edge(&v.hits, top) else {
        d.open("");
        return;
    };
    let items = d.tray_buttons.items();
    // Don't animate an empty panel then resize as soon as UIA answers.
    if items.is_empty() && d.tray_buttons.pending() && d.last_seen.elapsed().as_millis() < 150 {
        return;
    }
    let page = page_size(d, WIDTH, 90.);
    let columns = (((page.width - 2. * PAD) / CELL).floor() as usize).clamp(1, 5);
    let rows = rows_for(items.len(), columns);
    let total = rows as f32 * CELL;
    let size = page.frame(v, total + 2. * PAD);
    let (r, effect) = bounds((v.width, v.height), size, anchor, top);
    let (r, effect) = if crate::bar::themes::on_side(&d.cfg, "status")
        && let Some(rail) = d.panel_rect("status")
    {
        let r = crate::bar::themes::beside((v.width, v.height), rail, anchor.1, r);
        (
            r,
            Effect::Preview {
                pivot_x: ((anchor.0 - r.x) / r.width).clamp(0., 1.),
                pivot_y: (anchor.1 - r.y) / r.height,
                card_span: [0., 0.],
                focus: None,
            },
        )
    } else {
        (r, effect)
    };
    d.panel_bounds = Some(r);
    d.panel_zoom = page.zoom;
    d.focus_base = v.hits.len();
    v.layer("panel:overflow", r);
    v.effect(if v.calm {
        Effect::Popup {
            quick: false,
            pivot: if top { 0. } else { 1. },
        }
    } else {
        effect
    });
    v.glass(
        r,
        20.,
        (d.cfg.number("tint") as f32 / 100.).max(0.77),
        d.shadow(),
    );
    v.hit(r, "inside");
    v.page(r, page.zoom, |v, r| {
        let area = r.inset(PAD);
        let pitch = area.width / columns as f32;
        d.max_scroll = (total - area.height).max(0.);
        d.scroll = d.scroll.clamp(0., d.max_scroll);
        v.clip(Some(area));
        for (i, item) in items.iter().enumerate() {
            let slot = area.at(
                (i % columns) as f32 * pitch,
                (i / columns) as f32 * CELL - d.scroll,
                pitch,
                CELL,
            );
            let hit = slot.intersection(area);
            if hit.height <= 0. {
                continue;
            }
            let action = format!("notifyIcon:{i}");
            let face = v.button_face(slot.inset(1.), &action, false);
            let icon = face.at(
                (face.width - 20.) * 0.5,
                (face.height - 20.) * 0.5,
                20.,
                20.,
            );
            if let Some(png) = &item.image {
                v.image(icon, png.clone());
            } else if item
                .name
                .to_ascii_lowercase()
                .starts_with("safely remove hardware")
            {
                v.icon(face, '\u{E88E}', 17., v.ink);
            } else {
                v.rect(face.inset(5.), 9., v.ink, 0.09);
                let initials: String = item
                    .name
                    .split_whitespace()
                    .filter_map(|s| s.chars().find(|c| c.is_alphanumeric()))
                    .take(2)
                    .collect();
                v.center(
                    face,
                    if initials.is_empty() {
                        "?".into()
                    } else {
                        initials
                    },
                    12.,
                    v.ink,
                    true,
                );
            }
            v.button_hit(slot, action, 10.);
        }
        let slot = area.at(area.width - pitch, total - CELL - d.scroll, pitch, CELL);
        if items.is_empty() && columns >= 3 {
            let message = if d.tray_buttons.pending() {
                "Loading icons…"
            } else {
                "No icons available"
            };
            v.center(
                area.at(0., 0., area.width - pitch, CELL),
                message,
                12.,
                v.dim,
                false,
            );
        }
        if slot.intersection(area).height > 0. {
            let face = v.button_face(slot.inset(1.), "windowsTray", false);
            v.rect(face.inset(3.), 9., v.ink, 0.07);
            v.windows_mark(face.at(
                (face.width - 16.) * 0.5,
                (face.height - 16.) * 0.5,
                16.,
                16.,
            ));
            v.button_hit(slot, "windowsTray", 10.);
        }
        v.clip(None);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explorer_reuses_empty_space_and_never_covers_an_app() {
        for columns in 1..=5 {
            for count in 0..=64 {
                let cells = rows_for(count, columns) * columns;
                assert!(cells > count && cells <= count + columns);
            }
        }
        assert_eq!(rows_for(12, 5), 3);
    }

    #[test]
    fn clamped_glass_tray_still_has_the_arrow_as_its_origin() {
        for (x, y, edge, top) in [
            (16., 23., 46., true),
            (1730., 1057., 1034., false),
            (1910., 1057., 1034., false),
        ] {
            let (r, effect) = bounds((1920., 1080.), (224., 196.), (x, y, edge), top);
            let Effect::Preview {
                pivot_x,
                pivot_y,
                focus,
                ..
            } = effect
            else {
                panic!()
            };
            assert!(focus.is_none());
            assert!((r.x + r.width * pivot_x - x).abs() < 0.01);
            assert!((r.y + r.height * pivot_y - y).abs() < 0.01);
            assert!(r.x >= 8. && r.x + r.width <= 1912.);
            assert_eq!(
                if top {
                    r.y - edge
                } else {
                    edge - r.y - r.height
                },
                8.
            );
        }
    }
}
