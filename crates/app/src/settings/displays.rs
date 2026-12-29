//! Use a stable, opaque monitor key on disk. Windows handles and names are
//! session data and can change when a monitor reconnects or becomes primary.
use super::{Kind, Row, Settings};
use glass_platform::{Display, Monitor};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const ALIGN: &[&str] = &["Default", "Left", "Centre", "Right"];
const WINDOWS: &[&str] = &["Default", "All", "This display"];

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Profile {
    align: Option<String>,
    windows: Option<String>,
    scale: Option<i32>,
    pills: BTreeMap<String, bool>,
}

fn row(key: impl Into<String>, label: impl Into<String>, kind: Kind) -> Row {
    Row {
        key: key.into(),
        label: label.into(),
        kind,
        unavailable: None,
    }
}

fn label(index: usize, m: &Monitor) -> String {
    let primary = if m.display.primary { " · Primary" } else { "" };
    format!(
        "{} · {} · {} × {}{primary}",
        index + 1,
        m.name,
        m.width,
        m.height
    )
}

impl Settings {
    pub(super) fn valid_profiles(&self) -> bool {
        self.profiles.iter().all(|(key, p)| {
            key.len() == 32
                && key
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
                && p.scale.is_none_or(|n| (75..=130).contains(&n))
                && p.align.as_deref().is_none_or(|s| ALIGN[1..].contains(&s))
                && p.windows
                    .as_deref()
                    .is_none_or(|s| WINDOWS[1..].contains(&s))
                && p.pills.keys().all(|id| self.pill_name(id).is_some())
        })
    }

    pub(crate) fn set_monitors(&mut self, monitors: Vec<Monitor>) -> bool {
        if self.monitors.as_ref() == monitors.as_slice() {
            return false;
        }
        self.monitors = monitors.into();
        true
    }

    pub(crate) fn connected(&self, key: &str) -> bool {
        self.monitors.iter().any(|m| m.key == key)
    }

    fn monitor(&self, screen: Display) -> Option<&Monitor> {
        self.monitors.iter().find(|m| m.display.id == screen.id)
    }

    fn profile(&self, screen: Option<Display>) -> Option<&Profile> {
        if self.profiles.is_empty() {
            return None;
        }
        self.profiles.get(&self.monitor(screen?)?.key)
    }

    pub(crate) fn display_scale(&self, screen: Option<Display>) -> i32 {
        self.profile(screen)
            .and_then(|p| p.scale)
            .unwrap_or_else(|| self.number("scale"))
    }

    pub(crate) fn display_align(&self, screen: Option<Display>) -> &str {
        self.profile(screen)
            .and_then(|p| p.align.as_deref())
            .unwrap_or_else(|| self.text("align"))
    }

    pub(crate) fn local_windows(&self, screen: Display) -> bool {
        match self
            .profile(Some(screen))
            .and_then(|p| p.windows.as_deref())
        {
            Some("This display") => true,
            Some("All") => false,
            _ => {
                self.text("screenMode") == "Only its own"
                    || !screen.primary && self.text("screenMode") == "All on main"
            }
        }
    }

    fn default_on(&self, id: &str, screen: Display) -> bool {
        let role = if self.monitors.len() > 1 {
            Some(screen.primary)
        } else {
            None
        };
        self.role_visible(id, role)
    }

    pub(crate) fn visible_on(&self, id: &str, screen: Option<Display>, role: Option<bool>) -> bool {
        if !self.provider_enabled(id) {
            return false;
        }
        if let Some(screen) = screen
            && let Some(on) = self.profile(Some(screen)).and_then(|p| p.pills.get(id))
        {
            return *on;
        }
        self.role_visible(id, role)
    }

    pub(super) fn any_display(&self, id: &str) -> bool {
        if self.monitors.is_empty() {
            return self.shows_pill(id, None);
        }
        self.provider_enabled(id)
            && self.monitors.iter().any(|m| {
                (m.display.primary || self.enabled("both"))
                    && self
                        .profiles
                        .get(&m.key)
                        .and_then(|p| p.pills.get(id))
                        .copied()
                        .unwrap_or_else(|| self.default_on(id, m.display))
            })
    }

    pub(super) fn clear_placement(&mut self, id: &str) {
        for p in self.profiles.values_mut() {
            p.pills.remove(id);
        }
    }

    pub(super) fn custom_placement(&self, id: &str) -> bool {
        self.profiles.values().any(|p| p.pills.contains_key(id))
    }

    pub(crate) fn reset_display(&mut self, key: &str) {
        if self.connected(key) {
            self.profiles.remove(key);
        }
    }

    pub(super) fn screen_value(&self, field: &str) -> Option<&str> {
        let (key, name) = field.strip_prefix("screen.")?.split_once('.')?;
        let profile = self.profiles.get(key);
        Some(
            match name {
                "align" => profile.and_then(|p| p.align.as_deref()),
                "windows" => profile.and_then(|p| p.windows.as_deref()),
                _ => return None,
            }
            .unwrap_or("Default"),
        )
    }

    pub(super) fn set_screen_value(&mut self, field: &str, value: &str) {
        let Some((key, name)) = field
            .strip_prefix("screen.")
            .and_then(|s| s.split_once('.'))
        else {
            return;
        };
        if !self.connected(key) {
            return;
        }
        let choice = (value != "Default").then(|| value.to_owned());
        match name {
            "align" if ALIGN.contains(&value) => {
                self.profiles.entry(key.into()).or_default().align = choice
            }
            "windows" if WINDOWS.contains(&value) => {
                self.profiles.entry(key.into()).or_default().windows = choice
            }
            _ => {}
        }
    }

    pub(super) fn screen_size(&self, field: &str) -> Option<i32> {
        let key = field.strip_prefix("screen.")?.strip_suffix(".scale")?;
        Some(
            self.profiles
                .get(key)
                .and_then(|p| p.scale)
                .unwrap_or_else(|| self.number("scale")),
        )
    }

    pub(super) fn set_screen_size(&mut self, field: &str, value: i32) {
        if let Some(key) = field
            .strip_prefix("screen.")
            .and_then(|s| s.strip_suffix(".scale"))
            && self.connected(key)
        {
            self.profiles.entry(key.into()).or_default().scale = Some(value.clamp(75, 130));
        }
    }

    pub(super) fn display_pill(&self, field: &str) -> Option<bool> {
        let (key, id) = field.strip_prefix("displayPill.")?.split_once('.')?;
        let m = self.monitors.iter().find(|m| m.key == key)?;
        Some(
            self.profiles
                .get(key)
                .and_then(|p| p.pills.get(id))
                .copied()
                .unwrap_or_else(|| self.default_on(id, m.display)),
        )
    }

    pub(super) fn toggle_display_pill(&mut self, field: &str) {
        if let Some((key, id)) = field
            .strip_prefix("displayPill.")
            .and_then(|s| s.split_once('.'))
            && self.pill_name(id).is_some()
            && let Some(on) = self.display_pill(field)
        {
            self.profiles
                .entry(key.into())
                .or_default()
                .pills
                .insert(id.into(), !on);
        }
    }

    pub(super) fn display_directory(&self, rows: &mut Vec<Row>) {
        if self.monitors.is_empty() {
            rows.push(row(
                "",
                "Connected displays appear in desktop mode.",
                Kind::Note,
            ));
        }
        for (i, m) in self.monitors.iter().enumerate() {
            rows.push(row(
                format!("editDisplay:{}", m.key),
                label(i, m),
                Kind::Action,
            ));
        }
    }

    pub(crate) fn display_rows(&self, key: &str, tray: bool) -> Vec<Row> {
        let mut rows = vec![row("settings:Displays", "Displays", Kind::Action)];
        let Some((index, m)) = self.monitors.iter().enumerate().find(|(_, m)| m.key == key) else {
            return rows;
        };
        rows.push(row("", label(index, m), Kind::Heading));
        rows.push(row(
            format!("screen.{key}.scale"),
            "Bar and menu size",
            Kind::Range(75, 130),
        ));
        rows.push(row(
            format!("screen.{key}.align"),
            "Alignment",
            Kind::Choice(ALIGN),
        ));
        rows.push(row(
            format!("screen.{key}.windows"),
            "Running windows",
            Kind::Choice(WINDOWS),
        ));
        rows.push(row(
            format!("resetDisplay:{key}"),
            "Use global settings",
            Kind::Action,
        ));
        rows.push(row("", "Pills on this display", Kind::Heading));
        rows.push(row("", "These choices override Show on for this display. Changing Show on under Pills resets that pill on every display.",Kind::Note));
        for id in self.visible_order(tray) {
            if let Some(name) = self.pill_name(id) {
                let mut item = row(format!("displayPill.{key}.{id}"), name, Kind::Toggle);
                if !self.provider_enabled(id) {
                    item.unavailable = Some("Enable this plugin first");
                }
                rows.push(item);
            }
        }
        rows.push(row("settings:Pills", "Pills", Kind::Action));
        rows
    }
}
