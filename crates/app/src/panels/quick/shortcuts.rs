use super::{Desktop, Rect, View, scroll_area, tile_fill};
use crate::settings::Settings;

pub(super) const HEIGHT: f32 = 456.;
#[derive(Clone, Copy)]
pub(super) struct Tile {
    id: &'static str,
    pub(super) label: &'static str,
    glyph: char,
    pub(super) action: &'static str,
}

const fn tile(id: &'static str, label: &'static str, glyph: char, action: &'static str) -> Tile {
    Tile {
        id,
        label,
        glyph,
        action,
    }
}

pub(super) const TILES: [Tile; 12] = [
    tile("night", "Night light", '\u{E708}', "system:night"),
    tile("focus", "Focus", '\u{E916}', "home:focus"),
    tile("colour", "Pick colour", '\u{EF3C}', "pickColor"),
    tile("mixer", "Mixer", '\u{E9E9}', "quick:Mixer"),
    tile("airplane", "Airplane", '\u{E709}', "system:air"),
    tile("snip", "Snip", '\u{E722}', "system:snip"),
    tile("timer", "Timer", '\u{E823}', "home"),
    tile("power", "Power", '\u{E7E8}', "system:power"),
    tile("player", "Player", '\u{E768}', "player"),
    tile("calendar", "Calendar", '\u{E787}', "calendar"),
    tile("hardware", "Hardware", '\u{E950}', "hardware"),
    tile("clipboard", "Clipboard", '\u{E77F}', "history"),
];

impl Tile {
    pub(super) fn draw(
        self,
        v: &mut View,
        button: Rect,
        cmd: &str,
        selected: bool,
        hint: Option<&str>,
    ) {
        let Self { glyph, label, .. } = self;
        let height = button.height;
        let r = v.press_rect(button, cmd, 0.968);
        let color = tile_fill(v, r, 13., cmd, selected);
        let hover = v.fade(&format!("shortcut:{cmd}"), v.over(button));
        v.rect(r, 13., 0xffffff, if selected { 0. } else { hover * 0.06 });
        let top = if hint.is_some() {
            4.
        } else {
            (height - 40.) / 2.
        };
        v.icon(r.at(0., top, r.width, 18.), glyph, 18., color);
        v.center(
            r.at(1., top + 22., r.width - 2., 16.),
            label,
            11.8,
            color,
            false,
        );
        if let Some(hint) = hint {
            v.center(
                r.at(1., top + 37., r.width - 2., 13.),
                hint,
                10.5,
                color,
                false,
            );
        }
        v.button_hit(button, cmd, 13.);
    }
}
pub(super) type Order = [usize; 8];
pub(super) const DEFAULT: Order = [0, 1, 2, 3, 4, 5, 6, 7];

fn saved_order(value: &serde_json::Value) -> Option<Order> {
    let saved = value.as_array()?;
    if saved.len() != DEFAULT.len() {
        return None;
    }
    let mut order = DEFAULT;
    for (slot, item) in saved.iter().enumerate() {
        let key = item.as_str()?;
        let id = TILES.iter().position(|tile| tile.id == key)?;
        if order[..slot].contains(&id) {
            return None;
        }
        order[slot] = id;
    }
    Some(order)
}

pub(super) fn order(settings: &Settings) -> Order {
    settings
        .extra("quickTiles")
        .and_then(saved_order)
        .unwrap_or(DEFAULT)
}

pub(crate) fn valid_shortcuts(value: &serde_json::Value) -> bool {
    saved_order(value).is_some()
}

impl Desktop {
    pub(crate) fn edit_shortcuts(&mut self, command: &str, index: Option<usize>) {
        if self.panel != "quick:Edit" {
            return;
        }
        let mut slots = order(&self.cfg);
        match (command, index) {
            ("tileSlot", Some(slot)) if slot < slots.len() => {
                self.selected = slot;
                return;
            }
            ("tilePick", Some(id)) if id < TILES.len() && self.selected < slots.len() => {
                if let Some(old) = slots.iter().position(|&other| other == id) {
                    slots.swap(self.selected, old);
                } else {
                    slots[self.selected] = id;
                }
            }
            ("tileReset", None) => slots = DEFAULT,
            _ => return,
        }
        self.cfg.set_extra(
            "quickTiles",
            serde_json::json!(slots.map(|id| TILES[id].id)),
        );
        self.changed = true;
    }
}

pub(super) fn edit_button(v: &mut View, r: Rect) {
    v.tool(r, '\u{E70F}', "quick:Edit");
    if v.collect_access {
        v.labels
            .insert("quick:Edit".into(), "Edit quick settings shortcuts".into());
    }
}

pub(super) fn editor(d: &mut Desktop, v: &mut View, viewport: Rect) {
    let body = scroll_area(d, v, viewport, HEIGHT);
    let width = body.width;
    let slots = order(&d.cfg);
    let active = d.selected.min(slots.len() - 1);
    v.text(
        body.at(0., 0., width - 82., 32.),
        "Quick shortcuts",
        18.,
        v.ink,
        true,
    );
    v.button(body.at(width - 76., 0., 76., 32.), "Done", "quick", true);
    v.text(
        body.at(0., 40., width, 20.),
        "Select a position",
        13.,
        v.dim,
        true,
    );
    v.text(
        body.at(0., 200., width, 22.),
        "Choose a shortcut · Existing shortcuts swap places",
        12.,
        v.dim,
        false,
    );
    let cell = (width - 18.) / 4.;
    for (key, top, items) in [
        ("tileSlot", 68., slots.as_slice()),
        (
            "tilePick",
            230.,
            &std::array::from_fn::<_, { TILES.len() }, _>(|i| i)[..],
        ),
    ] {
        for (i, &id) in items.iter().enumerate() {
            let label = TILES[id].label;
            let cmd = format!("{key}:{i}");
            let r = body.at(
                (i % 4) as f32 * (cell + 6.),
                top + (i / 4) as f32 * 62.,
                cell,
                56.,
            );
            let selected = if key == "tileSlot" {
                i == active
            } else {
                id == slots[active]
            };
            TILES[id].draw(v, r, &cmd, selected, None);
            if v.collect_access {
                let text = if key == "tileSlot" {
                    format!("Position {} · {label}", i + 1)
                } else {
                    format!("Use {label} at position {}", active + 1)
                };
                v.labels.insert(cmd.clone(), text);
                v.checked.insert(cmd.clone(), selected);
            }
        }
    }
    v.button(
        body.at(0., 424., width, 32.),
        "Restore default shortcuts",
        "tileReset",
        false,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::view::Application;

    #[test]
    #[ignore = "offscreen preview sliders with disconnected volume"]
    fn trial_quick_wheel_only_changes_the_targeted_preview_slider() {
        let mut d = Desktop::new();
        d.cfg = Settings::default();
        d.overlay = false;
        d.devices.preview = true;
        d.devices.set_volume(50);
        d.brightness = 65;
        d.open("quick");
        let mut v = View::new(1280., 900., (-1., -1.), true);
        d.draw(&mut v);
        for (key, level, brightness) in [("exampleLevel", 52, 65), ("brightness", 52, 67)] {
            let r = d.actions.iter().find(|h| h.action == key).unwrap().rect;
            d.event(glass_ui::view::Event::Wheel(
                1.,
                r.x + r.width * 0.5,
                r.y + r.height * 0.5,
            ));
            assert_eq!(d.devices.volume().unwrap().percent, level);
            assert_eq!(d.brightness, brightness);
        }
    }

    #[test]
    #[ignore = "offscreen shortcut editing with synthetic settings"]
    fn trial_shortcuts_swap_and_ignore_unknown_or_duplicate_commands() {
        let mut d = Desktop::new();
        d.cfg = Settings::default();
        d.overlay = true;
        d.command("quick:Edit");
        let mut v = View::new(1280., 800., (-1., -1.), true);
        v.collect_access = true;
        d.draw(&mut v);
        assert_eq!(
            d.actions
                .iter()
                .filter(|h| h.action.starts_with("tileSlot:"))
                .count(),
            8
        );
        assert_eq!(
            d.actions
                .iter()
                .filter(|h| h.action.starts_with("tilePick:"))
                .count(),
            TILES.len()
        );
        assert!(!d.actions.iter().any(|h| h.action == "system:snip"));
        d.command("tileSlot:4");
        d.command("tilePick:2");
        assert_eq!(order(&d.cfg), [0, 1, 4, 3, 2, 5, 6, 7]);
        d.command("tilePick:9");
        d.command("tilePick:99");
        d.command("quick");
        d.command("tileReset");
        assert_eq!(order(&d.cfg), [0, 1, 4, 3, 9, 5, 6, 7]);
        d.draw(&mut v);
        assert!(d.actions.iter().any(|h| h.action == "calendar"));
        assert!(!d.actions.iter().any(|h| h.action == "pickColor"));
        for invalid in [vec!["power"; 8], vec!["quit"; 8], vec!["calendar"]] {
            d.cfg.set_extra("quickTiles", serde_json::json!(invalid));
            assert_eq!(order(&d.cfg), DEFAULT);
        }
    }
}
