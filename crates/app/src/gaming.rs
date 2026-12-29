//! Gaming mode is a temporary visibility filter. Session state and the user's
//! normal bar order and widget visibility are deliberately outside this list.
use crate::settings::{ISLANDS, WIDGETS};
use glass_ui::view::{Rect, View};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Serialize, Deserialize)]
pub struct Gaming {
    hidden: BTreeSet<String>,
}

fn modules() -> impl Iterator<Item = &'static str> {
    ISLANDS
        .into_iter()
        .map(|(id, _)| id)
        .chain(WIDGETS.into_iter().map(|(id, _, _)| id))
}

impl Default for Gaming {
    fn default() -> Self {
        Self {
            hidden: modules().map(str::to_owned).collect(),
        }
    }
}

impl Gaming {
    pub fn restore(&mut self, value: &Value) {
        if let Ok(mut settings) = serde_json::from_value::<Self>(value.clone()) {
            settings
                .hidden
                .retain(|id| modules().any(|known| id == known));
            *self = settings;
        }
    }

    pub fn save(&self) -> Value {
        serde_json::json!(self)
    }

    /// Selection only. The caller gates the filter on the switch and detector.
    pub fn hides(&self, id: &str) -> bool {
        self.hidden.contains(id)
    }

    /// Takes the suffix of a gaming action and reports a preference change.
    pub fn command(&mut self, action: &str) -> bool {
        match action {
            "all" if self.hidden.len() < modules().count() => *self = Self::default(),
            "none" if !self.hidden.is_empty() => self.hidden.clear(),
            id if modules().any(|known| id == known) => {
                if !self.hidden.remove(id) {
                    self.hidden.insert(id.into());
                }
            }
            _ => return false,
        }
        true
    }

    pub fn draw(&self, v: &mut View, r: Rect, scroll: f32, enabled: bool, active: bool) -> f32 {
        let body = r.inset(16.);
        let w = body.width;
        v.tool(body.at(0., 0., 32., 32.), '\u{e72b}', "settings:General");
        v.text(
            body.at(39., 0., w - 174., 32.),
            "Gaming mode",
            19.,
            v.ink,
            true,
        );
        let state = match (enabled, active) {
            (false, _) => "Off",
            (true, false) => "On",
            (true, true) => "Active",
        };
        let toggle = body.at(w - 138., 0., 96., 32.);
        v.center(toggle.at(0., 0., 51., 32.), state, 13., v.ink, false);
        let rail = toggle.at(55., 5., 39., 22.);
        v.toggle(rail, "game", enabled, true);
        v.button_hit(toggle, "toggle:game", 10.);
        v.tool(body.at(w - 32., 0., 32., 32.), '\u{e711}', "close");
        for (i, text) in [
            "Full-screen apps and videos hide selected items.",
            "Items stay hidden until every detected app exits.",
        ]
        .into_iter()
        .enumerate()
        {
            v.text(
                body.at(4., 42. + 20. * i as f32, w - 8., 20.),
                text,
                13.,
                v.dim,
                false,
            );
        }
        let total = modules().count();
        v.text(
            body.at(4., 90., w - 148., 32.),
            format!("Hide {} of {total}", self.hidden.len()),
            14.,
            v.ink,
            true,
        );
        v.button(
            body.at(w - 136., 90., 64., 32.),
            "All",
            "gaming:all",
            self.hidden.len() == total,
        );
        v.button(
            body.at(w - 68., 90., 68., 32.),
            "None",
            "gaming:none",
            self.hidden.is_empty(),
        );

        let viewport = body.at(0., 127., w, (body.height - 127.).max(0.));
        let columns = if w >= 332. { 2 } else { 1 };
        let height = 2. * 30.
            + (ISLANDS.len().div_ceil(columns) + WIDGETS.len().div_ceil(columns)) as f32 * 36.;
        let limit = (height - viewport.height).max(0.);
        let mut y = viewport.y - scroll.clamp(0., limit);
        v.clip(Some(viewport));
        for (heading, items) in [
            ("Bar", ISLANDS.as_slice()),
            (
                "Desktop widgets",
                WIDGETS.map(|(id, label, _)| (id, label)).as_slice(),
            ),
        ] {
            v.text(
                Rect::new(body.x + 4., y, w - 8., 30.),
                heading,
                13.,
                v.dim,
                true,
            );
            y += 30.;
            let pitch = (w + 6.) / columns as f32;
            for (i, &(id, label)) in items.iter().enumerate() {
                let cell = Rect::new(
                    body.x + (i % columns) as f32 * pitch,
                    y + (i / columns) as f32 * 36.,
                    pitch - 6.,
                    32.,
                );
                let checked = self.hides(id);
                let check = cell.at(9., 8., 16., 16.);
                v.rect(cell, 10., v.ink, if v.over(cell) { 0.11 } else { 0.055 });
                if checked {
                    v.rect(check, 4., v.accent, 1.);
                    v.icon(check, '\u{e73e}', 11., 0x181716);
                } else {
                    v.outline(check, 4., v.dim, 0.68, 1.);
                }
                v.text(
                    cell.at(33., 0., cell.width - 38., 32.),
                    label,
                    13.,
                    v.ink,
                    false,
                );
                v.button_hit(cell, format!("gaming:{id}"), 10.);
            }
            y += items.len().div_ceil(columns) as f32 * 36.;
        }
        v.clip(Some(r));
        if limit > 0. {
            let thumb = viewport.height * viewport.height / height;
            let pos = (viewport.height - thumb) * scroll.clamp(0., limit) / limit;
            v.rect(viewport.at(w + 5., pos, 3., thumb), 2., v.dim, 0.52);
        }
        limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_round_trips_without_detector_or_visibility_state() {
        let mut gaming = Gaming::default();
        assert!(gaming.command("none"));
        assert!(!gaming.command("none"));
        assert!(gaming.command("calendar"));
        assert!(gaming.command("hardware"));
        assert!(!gaming.command("unknown"));
        let saved = gaming.save();
        assert_eq!(
            saved,
            serde_json::json!({"hidden": ["calendar", "hardware"]})
        );
        let mut restored = Gaming::default();
        restored.restore(&saved);
        assert!(restored.hides("calendar"));
        assert!(restored.hides("hardware"));
        assert!(!restored.hides("apps"));
        assert!(restored.command("all"));
        assert!(modules().all(|id| restored.hides(id)));
        assert!(!restored.command("all"));
    }

    #[test]
    fn empty_selection_is_distinct_from_defaults_and_invalid_data() {
        let mut gaming = Gaming::default();
        gaming.restore(&serde_json::json!({"hidden": []}));
        gaming.restore(&serde_json::json!({"hidden": true}));
        assert!(!modules().any(|id| gaming.hides(id)));
        gaming.restore(&serde_json::json!({"hidden": ["unknown", "paper", "paper"]}));
        assert_eq!(gaming.save(), serde_json::json!({"hidden": ["paper"]}));
    }

    #[test]
    fn every_module_is_reachable_and_the_toggle_stays_above_scrolling_items() {
        for (width, height) in [(500., 576.), (374., 410.)] {
            let mut view = View::new(width, height, (-1., -1.), false);
            let rect = Rect::new(0., 0., width, height);
            view.layer("panel:gaming", rect);
            let gaming = Gaming::default();
            let limit = gaming.draw(&mut view, rect, 0., false, false);
            let toggle = view
                .hits
                .iter()
                .find(|hit| hit.action == "toggle:game")
                .unwrap()
                .rect;
            let _ = gaming.draw(&mut view, rect, limit, true, true);
            for id in modules() {
                let action = format!("gaming:{id}");
                assert!(
                    view.hits
                        .iter()
                        .any(|hit| hit.action == action && hit.rect.y >= toggle.y + toggle.height)
                );
            }
        }
    }
}
