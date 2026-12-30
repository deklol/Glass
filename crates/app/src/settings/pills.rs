//! Each imported pill keeps its slot across reimports, bar moves and monitor changes.
use super::{ISLANDS, Kind, Row, Settings, schema::PILL_DISPLAYS};
use crate::extensions::{Pill, SLOTS};
use glass_platform::pill_feed::Key;
use glass_ui::style::parse_hex;

fn row(key: impl Into<String>, label: impl Into<String>, kind: Kind) -> Row {
    Row {
        key: key.into(),
        label: label.into(),
        kind,
        unavailable: None,
    }
}

impl Settings {
    pub(crate) fn meter_detail_key(id: &str) -> &'static str {
        match id {
            "memory" => "memoryDetail",
            "cpu" => "cpuDetail",
            "disk" => "diskDetail",
            "network" => "networkDetail",
            _ => "",
        }
    }
    pub(crate) fn custom_pills(&self) -> impl Iterator<Item = (&'static str, &Pill)> {
        SLOTS
            .into_iter()
            .filter_map(|id| Some((id, self.custom.get(id)?)))
    }

    pub(crate) fn custom_pill(&self, id: &str) -> Option<&Pill> {
        self.custom.get(id)
    }

    pub(crate) fn pill_id(&self, id: &str) -> Option<&'static str> {
        ISLANDS
            .into_iter()
            .map(|p| p.0)
            .chain(self.custom_pills().map(|p| p.0))
            .find(|&name| name == id)
    }

    pub(crate) fn pill_name(&self, id: &str) -> Option<&str> {
        ISLANDS
            .iter()
            .find(|p| p.0 == id)
            .map(|p| p.1)
            .or_else(|| self.custom.get(id).map(Pill::name))
    }

    pub(crate) fn import_pill(
        &mut self,
        bytes: &[u8],
    ) -> Result<(&'static str, bool), &'static str> {
        let pill = Pill::parse(bytes)?;
        if ISLANDS
            .iter()
            .any(|p| p.1.eq_ignore_ascii_case(pill.name()))
        {
            return Err("Choose a different name from the built-in pills.");
        }
        let prior = self
            .custom_pills()
            .find(|(_, p)| p.name().eq_ignore_ascii_case(pill.name()))
            .map(|p| p.0);
        let id = prior
            .or_else(|| SLOTS.into_iter().find(|&id| !self.custom.contains_key(id)))
            .ok_or("All eight custom pill slots are full. Remove one before adding another.")?;
        self.set_feed_key(id, None);
        self.custom.insert(id.into(), pill);
        if prior.is_none() {
            let index = self
                .order
                .iter()
                .position(|s| s == "status")
                .unwrap_or(self.order.len());
            self.order.insert(index, id.into());
        }
        Ok((id, prior.is_none()))
    }

    pub(crate) fn remove_pill(&mut self, id: &str) -> bool {
        if self.custom.remove(id).is_none() {
            return false;
        }
        self.set_feed_key(id, None);
        self.order.retain(|name| name != id);
        self.remove_pill_appearance(id);
        self.clear_placement(id);
        self.values.remove(&format!("display.{id}"));
        true
    }

    pub(crate) fn feed_key(&self, id: &str) -> Option<Key> {
        use std::ops::Bound::{Excluded, Included};
        self.values
            .range::<str, _>((Included("feed."), Excluded("feed/")))
            .find_map(|(key, value)| (key.strip_prefix("feed.") == Some(id)).then_some(value))
            .and_then(|value| Key::parse(value.as_str()?))
    }

    pub(crate) fn set_feed_key(&mut self, id: &str, key: Option<Key>) {
        let field = format!("feed.{id}");
        if let Some(key) = key {
            if self.custom_pill(id).is_some_and(Pill::uses_feed) {
                self.values.insert(field, key.to_string().into());
            }
        } else {
            self.values.remove(&field);
        }
    }

    pub(super) fn valid_custom_pills(&self) -> bool {
        let mut pairs = std::collections::HashSet::new();
        self.custom.len() <= SLOTS.len()
            && self.custom.iter().all(|(slot, pill)| {
                SLOTS.contains(&slot.as_str())
                    && pill.valid()
                    && !ISLANDS
                        .iter()
                        .any(|p| p.1.eq_ignore_ascii_case(pill.name()))
                    && !self.custom.iter().any(|(other, p)| {
                        other != slot && p.name().eq_ignore_ascii_case(pill.name())
                    })
            })
            && self.values.keys().all(|key| {
                if let Some(id) = key.strip_prefix("feed.") {
                    return self.custom_pill(id).is_some_and(Pill::uses_feed)
                        && self.feed_key(id).is_some_and(|value| pairs.insert(value));
                }
                key.strip_prefix("pillColor.")
                    .or_else(|| key.strip_prefix("display."))
                    .is_none_or(|id| self.pill_name(id).is_some())
            })
    }

    // Avoid formatting a key for every pill on every frame.
    pub(crate) fn pill_colour(&self, id: &str) -> Option<u32> {
        use std::ops::Bound::{Excluded, Included};
        self.values
            .range::<str, _>((Included("pillColor."), Excluded("pillColor/")))
            .find_map(|(key, v)| (key.strip_prefix("pillColor.") == Some(id)).then_some(v))
            .and_then(|v| parse_hex(v.as_str()?))
    }

    pub(super) fn pill_directory(&self, rows: &mut Vec<Row>, tray: bool) {
        let active = self.visible_order(tray);
        let inactive = ISLANDS
            .iter()
            .map(|p| p.0)
            .chain(self.custom_pills().map(|p| p.0))
            .filter(|&id| id != "tray" && !self.order.iter().any(|s| s == id));
        for id in active {
            let Some(name) = self.pill_name(id) else {
                continue;
            };
            let display = match self.text(&format!("display.{id}")) {
                _ if !self.provider_enabled(id) => "Plugin off",
                _ if self.custom_placement(id) => "By display",
                "None" => "Hidden",
                "Primary" if self.multiple_bars() => "Primary display",
                "Secondary" if self.multiple_bars() => "Secondary displays",
                _ if self.multiple_bars() => "All displays",
                _ => "Main display",
            };
            rows.push(row(
                format!("configurePill:{id}"),
                format!("{name} · {display}"),
                Kind::Action,
            ));
        }
        let mut inactive = inactive.peekable();
        if inactive.peek().is_some() {
            rows.push(row("", "Available pills", Kind::Heading));
            for id in inactive {
                if let Some(name) = self.pill_name(id) {
                    rows.push(row(format!("configurePill:{id}"), name, Kind::Action));
                }
            }
        }
    }

    pub(crate) fn pill_rows(&self, id: &str) -> Vec<Row> {
        let Some(name) = self.pill_name(id) else {
            return vec![];
        };
        let mut rows = vec![
            row("allPills", "All pills", Kind::Action),
            row("", name, Kind::Heading),
        ];
        if id == "status" {
            rows.extend(self.taskbar_clock_rows());
        }
        if !matches!(id, "apps" | "pill" | "status" | "tray") {
            rows.push(row(
                format!("island:{id}"),
                format!("Show {name}"),
                Kind::Toggle,
            ));
        }
        if self.order.iter().any(|other| other == id) || id == "tray" {
            if self.custom_placement(id) {
                rows.push(row("","Individual display choices are active. Choosing Show on resets those choices for this pill.",Kind::Note));
            }
            if !self.monitors.is_empty() {
                rows.push(row("settings:Displays", "Displays", Kind::Action));
            }
            let choices = if self.multiple_bars() {
                PILL_DISPLAYS
            } else {
                &["All", "None"]
            };
            rows.push(row(
                format!("display.{id}"),
                "Show on",
                Kind::Choice(choices),
            ));
            rows.push(row(
                format!("opacity:{id}"),
                "Background opacity",
                Kind::Range(0, 100),
            ));
            rows.push(row(
                format!("pillColor.{id}"),
                "Background colour",
                Kind::Text,
            ));
            if self.enabled("unifiedOpacity") {
                rows.push(row("","The global background setting overrides this opacity. Turn it off in Backgrounds to use this slider.",Kind::Note));
            }
            let detail = Self::meter_detail_key(id);
            if !detail.is_empty() {
                rows.push(row(
                    detail,
                    "Meter detail",
                    Kind::Choice(super::schema::METER_DETAILS),
                ));
            }
            if id == "network" {
                rows.push(row(
                    "networkUnit",
                    "Transfer rate",
                    Kind::Choice(super::schema::NETWORK_UNITS),
                ));
            }
            if id == "disk" {
                rows.push(row(
                    "disk",
                    "Disk space",
                    Kind::Choice(&["Free space", "Used"]),
                ));
            }
        }
        if id == "pill" {
            if !self.enabled("media") {
                rows.push(row(
                    "",
                    "Media is turned off. Enable it in Home panel to see playback controls.",
                    Kind::Note,
                ));
            }
            rows.extend(self.media_rows());
        }
        let link = match id {
            "discord" | "gmail" | "github" => Some("Accounts"),
            "weather" => Some("Weather"),
            "chatgpt" | "ai" => Some("Codex"),
            "apps" | "tray" => Some("Bar"),
            "status" => Some("General"),
            _ => None,
        };
        if let Some(page) = link {
            rows.push(row(format!("settings:{page}"), page, Kind::Action));
        }
        if id == "wallpaper" {
            rows.push(row("", "Click the pill to choose a Glass preview image. Your Windows wallpaper stays unchanged.", Kind::Note));
        }
        if !self.provider_enabled(id) {
            rows.push(row("", "Enable this plugin to show the pill.", Kind::Note));
            rows.push(row("settings:Plugins", "Plugins", Kind::Action));
        }
        if self.custom_pill(id).is_some_and(Pill::uses_feed) {
            let paired = self.feed_key(id).is_some();
            if self.enabled(crate::plugins::LOCAL.key) {
                let action = if paired { "copyFeed" } else { "pairFeed" };
                rows.push(row(
                    format!("{action}:{id}"),
                    "Local pill data",
                    Kind::Action,
                ));
            } else {
                rows.push(row(
                    "",
                    "Enable Local pill data to receive text from a helper.",
                    Kind::Note,
                ));
                rows.push(row("settings:Plugins", "Plugins", Kind::Action));
            }
            if paired {
                rows.push(row(
                    format!("unpairFeed:{id}"),
                    "Stop reading this file",
                    Kind::Action,
                ));
            }
        }
        if self.custom.contains_key(id) {
            rows.push(row(
                format!("removePill:{id}"),
                "Remove from Glass",
                Kind::Action,
            ));
            rows.push(row(
                "",
                "Your original JSON file stays on disk.",
                Kind::Note,
            ));
        }
        rows
    }
}
