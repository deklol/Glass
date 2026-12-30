//! Gaming mode is a temporary visibility filter. Session state and the user's
//! normal bar order and widget visibility are deliberately outside this list.
use crate::{
    extensions::SLOTS,
    settings::{ISLANDS, Settings, WIDGETS},
};
use glass_ui::view::{Rect, View};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Serialize, Deserialize)]
pub struct Gaming {
    hidden: BTreeSet<String>,
}

fn modules(cfg: &Settings) -> impl Iterator<Item = &'static str> {
    ISLANDS
        .into_iter()
        .map(|(id, _)| id)
        .chain(cfg.custom_pills().map(|(id, _)| id))
        .chain(WIDGETS.into_iter().map(|(id, _, _)| id))
}

impl Gaming {
    pub fn new(cfg: &Settings) -> Self {
        Self {
            hidden: modules(cfg).map(str::to_owned).collect(),
        }
    }

    pub fn restore(&mut self, value: &Value, cfg: &Settings) {
        if let Ok(mut settings) = serde_json::from_value::<Self>(value.clone()) {
            settings
                .hidden
                .retain(|id| modules(cfg).any(|known| id == known));
            *self = settings;
        }
    }

    // Newly imported pills inherit All. A partial selection stays explicit.
    pub fn imported(&mut self, id: &str, cfg: &Settings) {
        if cfg.custom_pill(id).is_some()
            && modules(cfg).all(|known| known == id || self.hides(known))
        {
            self.hidden.insert(id.into());
        }
    }

    pub fn forget(&mut self, id: &str) {
        if SLOTS.contains(&id) {
            self.hidden.remove(id);
        }
    }

    pub fn save(&self) -> Value {
        serde_json::json!(self)
    }

    /// Selection only. The caller gates the filter on the switch and detector.
    pub(crate) fn during(&self, cfg: &Settings, active: bool) -> Option<&Self> {
        (active && cfg.enabled("game")).then_some(self)
    }

    pub fn hides(&self, id: &str) -> bool {
        self.hidden.contains(id)
    }

    /// Takes the suffix of a gaming action and reports a preference change.
    pub fn command(&mut self, action: &str, cfg: &Settings) -> bool {
        match action {
            "all" if self.hidden.len() < modules(cfg).count() => *self = Self::new(cfg),
            "none" if !self.hidden.is_empty() => self.hidden.clear(),
            id if modules(cfg).any(|known| id == known) => {
                if !self.hidden.remove(id) {
                    self.hidden.insert(id.into());
                }
            }
            _ => return false,
        }
        true
    }

    pub fn draw(&self, v: &mut View, r: Rect, scroll: f32, cfg: &Settings, active: bool) -> f32 {
        let enabled = cfg.enabled("game");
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
        let mut custom = [("", ""); SLOTS.len()];
        let mut count = 0;
        for ((slot, pill), item) in cfg.custom_pills().zip(&mut custom) {
            *item = (slot, pill.name());
            count += 1;
        }
        let widgets = WIDGETS.map(|(id, label, _)| (id, label));
        let groups = [
            ("Taskbar pills", ISLANDS.as_slice()),
            ("Custom pills", &custom[..count]),
            ("Desktop widgets", widgets.as_slice()),
        ];
        let total: usize = groups.iter().map(|(_, items)| items.len()).sum();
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
        let height: f32 = groups
            .iter()
            .filter(|(_, items)| !items.is_empty())
            .map(|(_, items)| 30. + items.len().div_ceil(columns) as f32 * 36.)
            .sum();
        let limit = (height - viewport.height).max(0.);
        let mut y = viewport.y - scroll.clamp(0., limit);
        v.clip(Some(viewport));
        for (heading, items) in groups {
            if items.is_empty() {
                continue;
            }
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
                    v.icon(
                        check,
                        '\u{e73e}',
                        11.,
                        glass_ui::style::readable(0x181716, v.accent),
                    );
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
                let action = format!("gaming:{id}");
                if v.collect_access {
                    v.labels
                        .insert(action.clone(), format!("Hide {label} during games"));
                    v.checked.insert(action.clone(), checked);
                }
                v.button_hit(cell, action, 10.);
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
        let cfg = Settings::default();
        let mut gaming = Gaming::new(&cfg);
        assert!(gaming.command("none", &cfg));
        assert!(!gaming.command("none", &cfg));
        assert!(gaming.command("calendar", &cfg));
        assert!(gaming.command("hardware", &cfg));
        assert!(!gaming.command("unknown", &cfg));
        let saved = gaming.save();
        assert_eq!(
            saved,
            serde_json::json!({"hidden": ["calendar", "hardware"]})
        );
        let mut restored = Gaming::new(&cfg);
        restored.restore(&saved, &cfg);
        assert!(restored.hides("calendar"));
        assert!(restored.hides("hardware"));
        assert!(!restored.hides("apps"));
        assert!(restored.command("all", &cfg));
        assert!(modules(&cfg).all(|id| restored.hides(id)));
        assert!(!restored.command("all", &cfg));
    }

    #[test]
    fn empty_selection_is_distinct_from_defaults_and_invalid_data() {
        let cfg = Settings::default();
        let mut gaming = Gaming::new(&cfg);
        gaming.restore(&serde_json::json!({"hidden": []}), &cfg);
        gaming.restore(&serde_json::json!({"hidden": true}), &cfg);
        assert!(!modules(&cfg).any(|id| gaming.hides(id)));
        gaming.restore(
            &serde_json::json!({"hidden": ["unknown", "paper", "paper"]}),
            &cfg,
        );
        assert_eq!(gaming.save(), serde_json::json!({"hidden": ["paper"]}));
    }

    #[test]
    fn imported_pills_follow_all_but_never_inherit_a_deleted_pills_selection() {
        let mut cfg = Settings::default();
        let mut gaming = Gaming::new(&cfg);
        let (id, _) = cfg
            .import_pill(crate::extensions::TEMPLATE.as_bytes())
            .unwrap();
        gaming.imported(id, &cfg);
        assert!(gaming.hides(id));
        assert!(!gaming.command("all", &cfg));
        gaming.command("none", &cfg);
        assert!(gaming.command(id, &cfg));
        let saved = gaming.save();
        let mut restored = Gaming::new(&cfg);
        restored.restore(&saved, &cfg);
        assert!(restored.hides(id));
        assert!(!restored.hides("network"));
        assert!(cfg.remove_pill(id));
        gaming.forget(id);
        assert!(!gaming.command(id, &cfg));
        restored.restore(&saved, &cfg);
        assert!(!restored.hides(id));
        let next = cfg
            .import_pill(br#"{"version":1,"name":"Clock two","text":"{time}"}"#)
            .unwrap();
        assert_eq!(next, (id, true));
        gaming.imported(id, &cfg);
        assert!(!gaming.hides(id));
    }

    #[test]
    fn custom_selection_uses_current_labels_and_is_reachable_on_narrow_panels() {
        let mut cfg = Settings::default();
        for i in 1..=SLOTS.len() {
            let value = serde_json::json!({"version":1,"name":format!("Meter {i}"),"text":"{cpu}"});
            cfg.import_pill(value.to_string().as_bytes()).unwrap();
        }
        let gaming = Gaming::new(&cfg);
        let mut v = View::new(290., 410., (-1., -1.), false);
        let r = Rect::new(0., 0., 290., 410.);
        v.layer("panel:gaming", r);
        v.collect_access = true;
        let limit = gaming.draw(&mut v, r, 0., &cfg, true);
        for scroll in (160..limit.ceil() as usize + 160).step_by(160) {
            gaming.draw(&mut v, r, scroll as f32, &cfg, true);
        }
        for (slot, pill) in cfg.custom_pills() {
            let key = format!("gaming:{slot}");
            assert!(
                v.hits
                    .iter()
                    .any(|hit| hit.action == key && hit.rect.height >= 30.)
            );
            assert_eq!(v.labels[&key], format!("Hide {} during games", pill.name()));
            assert!(v.checked[&key]);
        }
    }

    #[test]
    fn every_module_is_reachable_and_the_toggle_stays_above_scrolling_items() {
        for (width, height) in [(500., 576.), (374., 410.)] {
            let mut cfg = Settings::default();
            let mut view = View::new(width, height, (-1., -1.), false);
            let rect = Rect::new(0., 0., width, height);
            view.layer("panel:gaming", rect);
            let gaming = Gaming::new(&cfg);
            let limit = gaming.draw(&mut view, rect, 0., &cfg, false);
            let toggle = view
                .hits
                .iter()
                .find(|hit| hit.action == "toggle:game")
                .unwrap()
                .rect;
            cfg.toggle("game");
            let _ = gaming.draw(&mut view, rect, limit, &cfg, true);
            for id in modules(&cfg) {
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
