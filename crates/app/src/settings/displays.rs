//! Use a stable, opaque monitor key on disk. Windows handles and names are
//! session data and can change when a monitor reconnects or becomes primary.
use super::{Kind, Row, Settings};
use glass_platform::{Display, Monitor};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Fitting a crowded bar may temporarily omit a pill without changing preferences.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Overflow([f32; super::ISLANDS.len() + crate::extensions::SLOTS.len()]);

impl Overflow {
    fn index(id: &str) -> Option<usize> {
        super::ISLANDS
            .iter()
            .map(|&(key, _)| key)
            .chain(crate::extensions::SLOTS)
            .position(|key| key == id)
    }

    pub fn omit(&mut self, id: &str, width: f32) {
        if let Some(index) = Self::index(id) {
            self.0[index] = width;
        }
    }
}

#[test]
fn fitting_is_per_monitor_and_does_not_change_stored_preferences() {
    let mut cfg = Settings::default();
    let display = |id| Display {
        id,
        primary: id == 1,
    };
    cfg.set_monitors(
        (1..=2)
            .map(|id| Monitor {
                display: display(id),
                key: format!("{id:032x}"),
                name: String::new(),
                width: 1920,
                height: 1080,
            })
            .collect(),
    );
    cfg.set_text("display.pill", "All");
    if !cfg.enabled("both") {
        cfg.toggle("both");
    }
    let saved = serde_json::to_value(&cfg).unwrap();
    let mut crowded = Overflow::default();
    crowded.omit("pill", 312.);
    cfg.record_overflow(Some(display(1)), crowded);
    assert!(cfg.needs_pill("pill", "", None));
    // A source still in use on the other display supplies a real caption.
    assert_eq!(cfg.fitted_width(Some(display(1)), "pill", 98.), 98.);
    assert_eq!(cfg.fitted_width(Some(display(2)), "pill", 98.), 98.);
    cfg.record_overflow(Some(display(2)), crowded);
    assert!(!cfg.needs_pill("pill", "", None));
    assert_eq!(cfg.fitted_width(Some(display(1)), "pill", 98.), 312.);
    assert_eq!(serde_json::to_value(&cfg).unwrap(), saved);
    cfg.record_overflow(None, crowded);
    assert!(!cfg.needs_pill("pill", "", None));
    cfg.record_overflow(Some(display(1)), crowded);
    assert!(cfg.needs_pill("pill", "", None));
    cfg.record_overflow(Some(display(2)), crowded);
    assert!(cfg.pill_active("pill"));
    cfg.set_number("pillWidth", 190);
    assert_eq!(cfg.fitted_width(Some(display(2)), "pill", 190.), 190.);
    assert!(cfg.needs_pill("pill", "", None));
}

const ALIGN: &[&str] = &["Default", "Left", "Centre", "Right"];
const WINDOWS: &[&str] = &["Default", "All", "This display"];
const BAR: &[&str] = &["Default", "Show", "Off"];
const EDGES: &[&str] = &inherited::<{ super::schema::EDGES.len() + 1 }>(super::schema::EDGES);
const MENU_EDGES: &[&str] =
    &inherited::<{ super::schema::MENU_EDGES.len() + 1 }>(super::schema::MENU_EDGES);
const HIDE: &[&str] =
    &inherited::<{ super::schema::HIDE_MODES.len() + 1 }>(super::schema::HIDE_MODES);
const THEMES: &[&str] = &inherited::<{ super::themes::NAMES.len() + 1 }>(super::themes::NAMES);

const fn inherited<const N: usize>(names: &[&'static str]) -> [&'static str; N] {
    let mut options = ["Default"; N];
    let mut i = 0;
    while i < names.len() {
        options[i + 1] = names[i];
        i += 1;
    }
    options
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Presentation {
    pub theme: Option<&'static str>,
    pub position: Option<&'static str>,
    pub hide: Option<&'static str>,
}

fn selected(options: &'static [&'static str], choice: Option<&str>) -> Option<&'static str> {
    let value = choice?;
    options.iter().copied().find(|&item| item == value)
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Profile {
    #[serde(skip_serializing_if = "Option::is_none")]
    bar: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    theme: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    position: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    menu_edge: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hide: Option<String>,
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
                && p.bar.as_deref().is_none_or(|s| BAR[1..].contains(&s))
                && p.theme.as_deref().is_none_or(|s| THEMES[1..].contains(&s))
                && p.position
                    .as_deref()
                    .is_none_or(|s| EDGES[1..].contains(&s))
                && p.menu_edge
                    .as_deref()
                    .is_none_or(|s| MENU_EDGES[1..].contains(&s))
                && p.hide.as_deref().is_none_or(|s| HIDE[1..].contains(&s))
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
        self.overflow.clear();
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

    fn presentation(&self, screen: Option<Display>) -> Presentation {
        let Some(profile) = self.profile(screen) else {
            return Presentation::default();
        };
        Presentation {
            theme: selected(THEMES, profile.theme.as_deref()),
            position: selected(EDGES, profile.position.as_deref()),
            hide: selected(HIDE, profile.hide.as_deref()),
        }
    }

    pub(crate) fn paint_display(&mut self, screen: Option<Display>) {
        self.painting = self.presentation(screen);
    }

    pub(crate) fn display_theme(&self, screen: Option<Display>) -> &str {
        self.profile(screen)
            .and_then(|profile| profile.theme.as_deref())
            .unwrap_or_else(|| self.global_theme())
    }

    pub(crate) fn theme_position(&self, theme: &str) -> &str {
        self.theme_value(theme, "position")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(if theme == "Linux" { "Left" } else { "Bottom" })
    }

    fn position_for<'a>(&'a self, profile: Option<&'a Profile>) -> &'a str {
        let theme = profile
            .and_then(|p| p.theme.as_deref())
            .unwrap_or_else(|| self.global_theme());
        profile
            .and_then(|p| p.position.as_deref())
            .unwrap_or_else(|| self.theme_position(theme))
    }

    pub(crate) fn display_position(&self, screen: Option<Display>) -> &str {
        self.position_for(self.profile(screen))
    }

    pub(super) fn can_place_menu(&self, screen: Option<Display>) -> bool {
        crate::bar::themes::split(self.display_theme(screen))
            && matches!(self.display_position(screen), "Left" | "Right")
    }

    // Horizontal launchers must leave their reveal edge clear. Keep a side
    // launcher's preferred menu edge saved while the launcher is horizontal.
    pub(crate) fn menu_bottom(&self, screen: Option<Display>) -> bool {
        match self.display_position(screen) {
            "Top" => true,
            "Bottom" => false,
            _ => {
                self.profile(screen)
                    .and_then(|p| p.menu_edge.as_deref())
                    .or_else(|| {
                        self.theme_value(self.display_theme(screen), "menuEdge")
                            .and_then(serde_json::Value::as_str)
                    })
                    == Some("Bottom")
            }
        }
    }

    pub(crate) fn vertical_alignment(&self, field: &str) -> bool {
        let profile = field
            .strip_prefix("screen.")
            .and_then(|s| s.strip_suffix(".align"))
            .and_then(|key| self.profiles.get(key));
        matches!(self.position_for(profile), "Left" | "Right")
    }

    pub(super) fn theme_hide(&self, theme: &str, edge: &str) -> &str {
        self.theme_value(theme, "hide")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(match (theme, edge) {
                (_, "Left" | "Right") => "Always",
                ("Mac" | "Drive" | "Clean" | "Minimalist" | "Frosted" | "Metro", "Bottom") => {
                    "Always"
                }
                _ => "Never",
            })
    }

    pub(crate) fn display_hide(&self, screen: Option<Display>) -> &str {
        self.profile(screen)
            .and_then(|p| p.hide.as_deref())
            .unwrap_or_else(|| {
                self.theme_hide(self.display_theme(screen), self.display_position(screen))
            })
    }

    fn bar_requested(&self, screen: Display) -> bool {
        match self.profile(Some(screen)).and_then(|p| p.bar.as_deref()) {
            Some("Off") => false,
            Some("Show") => true,
            _ => screen.primary || self.enabled("both"),
        }
    }

    // A disconnected or disabled last bar must never strand the display editor.
    pub(crate) fn display_bar(&self, screen: Option<Display>) -> bool {
        screen.is_none_or(|s| {
            self.bar_requested(s)
                || (s.primary && !self.monitors.iter().any(|m| self.bar_requested(m.display)))
        })
    }

    pub(crate) fn multiple_bars(&self) -> bool {
        self.enabled("both")
            || self
                .monitors
                .iter()
                .any(|m| !m.display.primary && self.bar_requested(m.display))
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
        self.role_visible(id, role, self.display_theme(Some(screen)))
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
        self.role_visible(id, role, self.display_theme(screen))
    }

    pub(crate) fn record_overflow(&mut self, screen: Option<Display>, omitted: Overflow) {
        let id = screen.map(|s| s.id);
        // A windowed preview is the only surface, even on a multi-display PC.
        if !self.overflow.is_empty() && self.overflow.contains_key(&None) != screen.is_none() {
            self.overflow.clear();
        }
        if omitted.0.iter().all(|&width| width == 0.) {
            self.overflow.remove(&id);
        } else {
            self.overflow.insert(id, omitted);
        }
    }

    // A suspended source can lose its caption. Keep its last measured width until
    // it fits, so removing the caption cannot repeatedly restart the same worker.
    pub(crate) fn fitted_width(&self, screen: Option<Display>, id: &str, measured: f32) -> f32 {
        let Some(omitted) = self.overflow.get(&screen.map(|s| s.id)) else {
            return measured;
        };
        let previous = Overflow::index(id).map_or(0., |i| omitted.0[i]);
        if previous > measured && !self.needs_pill(id, "", None) {
            previous
        } else {
            measured
        }
    }

    pub(crate) fn needs_pill(
        &self,
        id: &str,
        panel: &str,
        hidden: Option<&crate::gaming::Gaming>,
    ) -> bool {
        if panel.strip_prefix("widget:").unwrap_or(panel) == id {
            return self.provider_enabled(id);
        }
        if hidden.is_some_and(|g| g.hides(id)) || !self.order.iter().any(|key| key == id) {
            return false;
        }
        if self.overflow.is_empty() {
            return self.any_display(id);
        }
        let Some(index) = Overflow::index(id) else {
            return self.any_display(id);
        };
        if let Some(window) = self.overflow.get(&None) {
            return window.0[index] == 0. && self.any_display(id);
        }
        self.any_display_matching(id, |screen| {
            self.overflow.get(&screen).is_none_or(|m| m.0[index] == 0.)
        })
    }

    pub(super) fn any_display(&self, id: &str) -> bool {
        self.any_display_matching(id, |_| true)
    }

    fn any_display_matching(&self, id: &str, include: impl Fn(Option<isize>) -> bool) -> bool {
        if self.monitors.is_empty() {
            return include(None) && self.shows_pill(id, None);
        }
        self.provider_enabled(id)
            && self.monitors.iter().any(|m| {
                include(Some(m.display.id))
                    && self.display_bar(Some(m.display))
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
            self.overflow.clear();
        }
    }

    pub(super) fn screen_value(&self, field: &str) -> Option<&str> {
        let (key, name) = field.strip_prefix("screen.")?.split_once('.')?;
        let profile = self.profiles.get(key);
        Some(
            match name {
                "bar" => profile.and_then(|p| p.bar.as_deref()),
                "theme" => profile.and_then(|p| p.theme.as_deref()),
                "position" => profile.and_then(|p| p.position.as_deref()),
                "menuEdge" => profile.and_then(|p| p.menu_edge.as_deref()),
                "hide" => profile.and_then(|p| p.hide.as_deref()),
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
            "bar" if BAR.contains(&value) => {
                self.profiles.entry(key.into()).or_default().bar = choice
            }
            "theme" if THEMES.contains(&value) => {
                self.profiles.entry(key.into()).or_default().theme = choice
            }
            "position" if EDGES.contains(&value) => {
                self.profiles.entry(key.into()).or_default().position = choice
            }
            "menuEdge" if MENU_EDGES.contains(&value) => {
                self.profiles.entry(key.into()).or_default().menu_edge = choice
            }
            "hide" if HIDE.contains(&value) => {
                self.profiles.entry(key.into()).or_default().hide = choice
            }
            "align" if ALIGN.contains(&value) => {
                self.profiles.entry(key.into()).or_default().align = choice
            }
            "windows" if WINDOWS.contains(&value) => {
                self.profiles.entry(key.into()).or_default().windows = choice
            }
            _ => return,
        }
        self.overflow.clear();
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
            self.overflow.clear();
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

    pub(crate) fn append_display_search(&self, rows: &mut Vec<Row>, tray: bool) {
        for (index, monitor) in self.monitors.iter().enumerate() {
            self.display_controls(rows, monitor, label(index, monitor), tray, true);
        }
    }

    pub(crate) fn display_rows(&self, key: &str, tray: bool) -> Vec<Row> {
        let mut rows = vec![row("settings:Displays", "Displays", Kind::Action)];
        if let Some((index, m)) = self.monitors.iter().enumerate().find(|(_, m)| m.key == key) {
            self.display_controls(&mut rows, m, label(index, m), tray, false);
            rows.push(row("settings:Pills", "Pills", Kind::Action));
        }
        rows
    }

    fn display_controls(
        &self,
        rows: &mut Vec<Row>,
        monitor: &Monitor,
        name: String,
        tray: bool,
        search: bool,
    ) {
        let key = &monitor.key;
        let pills = "Pills on this display";
        let pills = if search {
            format!("{name} · {pills}")
        } else {
            pills.to_owned()
        };
        rows.push(row("", name, Kind::Heading));
        let screen = Some(monitor.display);
        let split = crate::bar::themes::split(self.display_theme(screen));
        for (field, title, options) in [
            ("bar", "Taskbar on this display", BAR),
            ("theme", "Display theme", THEMES),
            (
                "position",
                if split {
                    "Launcher edge"
                } else {
                    "Screen edge"
                },
                EDGES,
            ),
            ("menuEdge", "Menu bar edge", MENU_EDGES),
            ("align", "Alignment", ALIGN),
            (
                "hide",
                if split {
                    "Hide the launcher"
                } else {
                    "Hide the taskbar"
                },
                HIDE,
            ),
        ] {
            if field == "menuEdge" && !self.can_place_menu(screen) {
                continue;
            }
            rows.push(row(
                format!("screen.{key}.{field}"),
                title,
                Kind::Choice(options),
            ));
        }
        if !search {
            rows.push(row("", "Default follows the shared settings. If all bars are off, the primary display keeps a bar so you can return here.", Kind::Note));
        }
        rows.push(row(
            format!("screen.{key}.scale"),
            "Bar and menu size",
            Kind::Range(75, 130),
        ));

        rows.push(row(
            format!("screen.{key}.windows"),
            "Running windows",
            Kind::Choice(WINDOWS),
        ));
        // A reset requires opening the correct display first.
        if !search {
            rows.push(row(
                format!("resetDisplay:{key}"),
                "Use global settings",
                Kind::Action,
            ));
        }
        rows.push(row("", pills, Kind::Heading));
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
    }
}
