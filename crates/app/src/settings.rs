//! Edited preferences override the same schema that supplies the controls.
pub(crate) mod colours;
mod displays;
pub(crate) use displays::Overflow;
mod draft;
mod pills;
mod portable;
pub(crate) use portable::PortableLayout;
mod schema;
mod themes;
pub(crate) use draft::Draft;
mod storage;
pub(crate) use storage::atomic_write;
#[cfg(test)]
mod tests;

use schema::{Control, control};
pub(crate) use schema::{ISLANDS, WIDGETS};
pub use schema::{PAGES, WALLPAPERS};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
pub use storage::Writer;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Heading,
    Note,
    Toggle,
    Startup(bool),
    Range(i32, i32),
    Choice(&'static [&'static str]),
    Text,
    Action,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub unavailable: Option<&'static str>,
    pub label: String,
    pub key: String,
    pub kind: Kind,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    profiles: BTreeMap<String, displays::Profile>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    appearances: BTreeMap<String, themes::Appearance>,
    #[serde(skip)]
    monitors: Arc<[glass_platform::Monitor]>,
    // Bound only while painting a surface. Edits and snapshots use global settings.
    #[serde(skip)]
    painting: displays::Presentation,
    #[serde(skip)]
    pub(crate) start_picture: Option<Arc<[u8]>>,
    #[serde(skip)]
    overflow: BTreeMap<Option<isize>, Overflow>,
    order: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    custom: BTreeMap<String, crate::extensions::Pill>,
    values: BTreeMap<String, Value>,
    pill_opacity: BTreeMap<String, u8>,
    extra: BTreeMap<String, Value>,
    #[serde(skip)]
    revision: Arc<AtomicU64>,
    #[serde(skip)]
    rejected: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            profiles: BTreeMap::new(),
            appearances: BTreeMap::new(),
            monitors: Arc::default(),
            painting: Default::default(),
            start_picture: None,
            overflow: BTreeMap::new(),
            custom: BTreeMap::new(),
            order: ISLANDS[..6]
                .iter()
                .map(|&(id, _)| id)
                .chain(["chatgpt", "discord", "status"])
                .map(str::to_owned)
                .collect(),
            values: BTreeMap::new(),
            pill_opacity: BTreeMap::new(),
            extra: BTreeMap::new(),
            revision: Arc::default(),
            rejected: None,
        }
    }
}

impl Clone for Settings {
    // An independent copy must still detect a stale write.
    fn clone(&self) -> Self {
        Self {
            revision: Arc::new(AtomicU64::new(self.revision.load(Ordering::Relaxed))),
            ..self.snapshot()
        }
    }
}

fn island(id: &str) -> bool {
    ISLANDS.iter().any(|(name, _)| *name == id) || crate::extensions::SLOTS.contains(&id)
}

fn widget_default(id: &str) -> Option<i32> {
    WIDGETS
        .iter()
        .find(|entry| entry.0 == id)
        .map(|entry| entry.2)
}

pub(crate) fn text_limit(key: &str) -> usize {
    if colour_field(key) {
        7
    } else if key == "gmailApp" {
        192
    } else if key == "githubUser" {
        39
    } else {
        36
    }
}

pub(crate) fn colour_field(key: &str) -> bool {
    matches!(key, "accent" | "stripColor")
        || colours::OVERRIDES.contains(&key)
        || key.strip_prefix("pillColor.").is_some_and(island)
}

fn valid_text(key: &str, value: &str) -> bool {
    match key {
        "discordApp" => {
            return value.is_empty() || glass_platform::discord::valid_application(value);
        }
        "gmailApp" => return value.is_empty() || glass_platform::gmail::valid_client_id(value),
        _ if key.starts_with("feed.") => {
            return glass_platform::pill_feed::Key::parse(value).is_some();
        }
        "spotifyApp" => return value.is_empty() || glass_platform::spotify::valid_client_id(value),
        _ => {}
    }
    if colour_field(key) {
        return glass_ui::style::parse_hex(value).is_some();
    }
    match control(key) {
        Some(Control::Choice(options, _)) => options.contains(&value),
        Some(Control::Text(_)) => {
            let limit = text_limit(key);
            value.encode_utf16().take(limit + 1).count() <= limit
                && !value.contains(char::is_control)
        }
        _ => false,
    }
}

// Build-time public identifiers only. Never consult the launch environment
// or let a publisher change the application attached to a saved grant.
const PUBLIC_CLIENTS: [(&str, Option<&str>); 3] = [
    ("discordApp", option_env!("GLASS_DISCORD_APPLICATION_ID")),
    ("spotifyApp", option_env!("GLASS_SPOTIFY_CLIENT_ID")),
    ("gmailApp", option_env!("GLASS_GOOGLE_CLIENT_ID")),
];

fn published_client(key: &str) -> Option<&'static str> {
    PUBLIC_CLIENTS
        .iter()
        .find(|(field, _)| *field == key)?
        .1
        .filter(|id| !id.is_empty() && valid_text(key, id))
}

impl Settings {
    pub(crate) fn first_open(&self) -> bool {
        self.revision.load(Ordering::Relaxed) == 0
    }

    pub(crate) fn default_client(&self, key: &str) -> Option<&'static str> {
        let id = published_client(key)?;
        let saved = self.text(key);
        (!self.enabled("manualClients") && (saved.is_empty() || saved == id)).then_some(id)
    }

    pub(crate) fn sign_in_client(&self, key: &str) -> &str {
        self.default_client(key).unwrap_or_else(|| self.text(key))
    }

    // Called only after an explicit sign-in request starts successfully.
    // Background reconnection always uses the stored ID, even after an update.
    pub(crate) fn pin_client(&mut self, key: &str) {
        if self.text(key).is_empty()
            && let Some(id) = self.default_client(key)
        {
            self.set_text(key, id);
        }
    }

    // Only snapshots of this editing session share committed revisions.
    fn snapshot(&self) -> Self {
        Self {
            profiles: self.profiles.clone(),
            appearances: self.appearances.clone(),
            monitors: self.monitors.clone(),
            painting: Default::default(),
            start_picture: self.start_picture.clone(),
            overflow: BTreeMap::new(),
            custom: self.custom.clone(),
            order: self.order.clone(),
            values: self.values.clone(),
            pill_opacity: self.pill_opacity.clone(),
            extra: self.extra.clone(),
            revision: self.revision.clone(),
            rejected: self.rejected.clone(),
        }
    }

    pub fn order(&self) -> &[String] {
        &self.order
    }

    /// Example pins are temporary. Live pins also survive a layout reset.
    pub fn visible_order(&self, has_tray: bool) -> impl Iterator<Item = &str> {
        let append_tray = has_tray && !self.enabled("island:tray");
        self.order()
            .iter()
            .map(String::as_str)
            .filter(move |&id| has_tray || id != "tray")
            .chain(append_tray.then_some("tray"))
    }

    pub fn include_tray(&mut self) {
        if !self.enabled("island:tray") {
            self.order.push("tray".into());
        }
    }

    pub fn pill_active(&self, id: &str) -> bool {
        self.order.iter().any(|item| item == id) && self.any_display(id)
    }

    pub fn choice_selected(&self, key: &str, item: &str) -> bool {
        // Keep the preferred display saved while the second bar is disabled.
        if key.starts_with("display.") && !self.multiple_bars() {
            return item
                == if self.text(key) != "None" {
                    "All"
                } else {
                    "None"
                };
        }
        self.text(key).eq_ignore_ascii_case(item)
    }

    pub fn shows_pill(&self, id: &str, primary: Option<bool>) -> bool {
        self.provider_enabled(id) && self.role_visible(id, primary, self.text("theme"))
    }

    fn role_visible(&self, id: &str, primary: Option<bool>, theme: &str) -> bool {
        use std::ops::Bound::{Excluded, Included};
        if self.values.is_empty() && theme != "Afterglow" {
            return true;
        }
        match self
            .values
            .range::<str, _>((Included("display."), Excluded("display/")))
            .find_map(|(key, value)| (key.strip_prefix("display.") == Some(id)).then_some(value))
            .and_then(Value::as_str)
        {
            None if self.compact_hidden(id, theme) => false,
            Some("None") => false,
            Some("Primary") if self.multiple_bars() => primary.unwrap_or(true),
            Some("Secondary") if self.multiple_bars() => !primary.unwrap_or(false),
            _ => true,
        }
    }

    /// Place an enabled group at its final zero-based position.
    pub fn move_island(&mut self, id: &str, index: usize) {
        if let Some(old) = self.order.iter().position(|item| item == id) {
            let item = self.order.remove(old);
            self.order.insert(index.min(self.order.len()), item);
        }
    }

    pub(crate) fn compact_layout(&self) -> bool {
        self.afterglow() && self.enabled("afterglowLayout")
    }

    fn compact_hidden(&self, id: &str, theme: &str) -> bool {
        matches!(id, "memory" | "disk" | "network" | "chatgpt")
            && theme == "Afterglow"
            && self.enabled("afterglowLayout")
    }

    pub(crate) fn afterglow(&self) -> bool {
        self.text("theme") == "Afterglow"
    }

    fn global_theme(&self) -> &str {
        self.values
            .get("theme")
            .and_then(Value::as_str)
            .unwrap_or(themes::NAMES[0])
    }

    fn theme_value(&self, theme: &str, key: &str) -> Option<&Value> {
        if theme != self.global_theme() && themes::appearance_key(key) {
            return self.appearances.get(theme)?.values.get(key);
        }
        self.values.get(key)
    }

    fn value(&self, key: &str) -> Option<&Value> {
        match self.painting.theme {
            Some(theme) => self.theme_value(theme, key),
            None => self.values.get(key),
        }
    }

    pub fn enabled(&self, key: &str) -> bool {
        if matches!(key, "mono" | "floating" | "reserve" | "stripEnabled")
            && self.value(key).is_none()
            && let Some(theme) = themes::design(self.text("theme"))
        {
            return match key {
                "mono" => theme.name == "Minimalist",
                "floating" => true,
                _ => false,
            };
        }
        if key == "album" && self.afterglow() && !self.values.contains_key(key) {
            return false;
        }
        if key == "both" && glass_platform::guardian::supervised_desktop() {
            return true;
        }
        if key.starts_with("displayPill.") {
            return self.display_pill(key).unwrap_or(false);
        }
        if key == "altKey" && glass_platform::diagnostics::trial_alt_tab() == Some(false) {
            return false;
        }
        if let Some(id) = key.strip_prefix("island:") {
            return self.order.iter().any(|item| item == id);
        }
        self.value(key)
            .and_then(Value::as_bool)
            .unwrap_or_else(|| matches!(control(key), Some(Control::Toggle(true))))
    }

    pub fn toggle(&mut self, key: &str) {
        if key.starts_with("displayPill.") {
            self.toggle_display_pill(key);
            return;
        }
        if let Some(id) = key.strip_prefix("island:") {
            if self.pill_name(id).is_none() || matches!(id, "apps" | "pill" | "status" | "tray") {
                return;
            }
            if self.enabled(key) {
                self.order.retain(|item| item != id);
                if id == "discord" {
                    // An explicit marker distinguishes a hidden pill from pre-voice layouts.
                    self.values
                        .entry("discordLink".into())
                        .or_insert(false.into());
                }
            } else {
                self.order.push(id.into());
            }
        } else if matches!(control(key), Some(Control::Toggle(_))) {
            self.values.insert(key.into(), (!self.enabled(key)).into());
            if key == crate::plugins::GMAIL.key
                && self.enabled(key)
                && !self.enabled("island:gmail")
                && !self.values.contains_key("gmailLink")
            {
                self.include_before_status("gmail");
                self.values.insert("gmailLink".into(), false.into());
            }
            if key == "discordLink" && self.enabled(key) {
                self.include_discord();
            }
        }
    }

    pub(super) fn include_discord(&mut self) {
        self.include_before_status("discord");
    }

    fn include_before_status(&mut self, id: &str) {
        if !self.order.iter().any(|item| item == id) {
            let slot = self
                .order
                .iter()
                .position(|id| id == "status")
                .unwrap_or(self.order.len());
            self.order.insert(slot, id.into());
        }
    }

    pub fn text(&self, key: &str) -> &str {
        match key {
            "theme" => return self.painting.theme.unwrap_or(self.global_theme()),
            "position" => {
                if let Some(edge) = self.painting.position {
                    return edge;
                }
                return self.theme_position(self.text("theme"));
            }
            "hide" => {
                return self
                    .painting
                    .hide
                    .unwrap_or_else(|| self.theme_hide(self.text("theme"), self.text("position")));
            }
            _ => {}
        }
        if key.starts_with("screen.") {
            return self.screen_value(key).unwrap_or("");
        }
        if let Some(value) = self.value(key).and_then(Value::as_str) {
            return value;
        }
        match key {
            "clock" if self.compact_layout() || themes::design(self.text("theme")).is_some() => {
                return "24 h";
            }
            "taskbarDate" if self.compact_layout() => return "Hidden",
            "startIcon" => match self.text("theme") {
                "Mac" => return "Glass",
                "Linux" => return "Linux",
                _ => {}
            },
            _ => {}
        }
        if let Some(id) = key.strip_prefix("display.")
            && self.compact_hidden(id, self.text("theme"))
        {
            return "None";
        }
        match control(key) {
            Some(Control::Text(value)) => value,
            Some(Control::Choice(items, index)) => items[index],
            _ => "",
        }
    }

    pub(crate) fn taskbar_time(&self) -> &str {
        match self.text("taskbarTime") {
            "Follow general" => self.text("clock"),
            chosen => chosen,
        }
    }

    pub fn set_text(&mut self, key: &str, value: &str) {
        if matches!(key, "theme" | "position") {
            self.overflow.clear();
        }
        if key.starts_with("screen.") {
            self.set_screen_value(key, value);
            return;
        }
        if let Some(id) = key
            .strip_prefix("display.")
            .or_else(|| key.strip_prefix("pillColor."))
            && self.pill_name(id).is_none()
        {
            return;
        }
        if valid_text(key, value) {
            if key == "startIcon" {
                self.clear_start_picture();
            }
            if let Some(id) = key.strip_prefix("display.") {
                self.clear_placement(id);
            }
            if key == "theme" {
                self.select_theme(value);
            }
            self.values.insert(key.into(), value.into());
        }
    }

    pub(crate) fn clear_start_picture(&mut self) {
        self.start_picture = None;
        self.extra.remove("startPicture");
    }

    pub(crate) fn set_start_picture(&mut self, image: Arc<[u8]>) -> Result<(), &'static str> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        if image.len() > glass_platform::files::START_PICTURE_LIMIT {
            return Err("Choose a Start picture up to 48 KiB.");
        }
        if self.extra.len() >= 64 && !self.extra.contains_key("startPicture") {
            return Err("No room for another saved preference.");
        }
        let encoded = STANDARD.encode(&image);
        let old = self.extra.insert("startPicture".into(), encoded.into());
        if !self.fits_next_save() {
            self.extra.remove("startPicture");
            if let Some(previous) = old {
                self.extra.insert("startPicture".into(), previous);
            }
            return Err("The picture would exceed the settings limit.");
        }
        self.start_picture = Some(image);
        Ok(())
    }

    pub(crate) fn colour_override(&self, key: &str) -> Option<&str> {
        self.value(key)?.as_str()
    }

    pub(crate) fn reset_colour(&mut self, key: &str) {
        if key == "stripColor" || key.starts_with("pillColor.") {
            self.values.remove(key);
        } else {
            colours::reset(self, key);
        }
    }

    pub fn number(&self, key: &str) -> i32 {
        if key.starts_with("screen.") {
            return self.screen_size(key).unwrap_or(0);
        }
        if let Some(id) = key.strip_prefix("opacity:") {
            return self.local_opacity(id);
        }
        if key == "wallpaper" {
            let current = self.text(key);
            return WALLPAPERS
                .iter()
                .position(|name| *name == current)
                .unwrap_or(0) as i32;
        }
        if let Some(value) = self.value(key).and_then(Value::as_i64) {
            return value as i32;
        }
        themes::default_number(self.text("theme"), key)
    }

    pub fn set_number(&mut self, key: &str, value: i32) {
        if key.starts_with("screen.") {
            self.set_screen_size(key, value);
            return;
        }
        if let Some(id) = key.strip_prefix("opacity:") {
            self.set_opacity(id, Some(value.clamp(0, 100)));
            return;
        }
        if key == "wallpaper" {
            self.set_text(key, WALLPAPERS[value.clamp(0, 3) as usize]);
            return;
        }
        let Some(Control::Range(min, max, _)) = control(key) else {
            return;
        };
        if matches!(
            key,
            "size" | "pillHeight" | "pillWidth" | "units" | "padding" | "iconSize"
        ) {
            self.overflow.clear();
        }
        let mut value = value.clamp(min, max);
        match key {
            "pillWidth" => value = (value + 2) / 5 * 5,
            "iconSize" if self.number("size") < value + 4 => {
                self.values.insert("size".into(), (value + 4).into());
            }
            "size" if self.number("iconSize") > value - 4 => {
                self.values.insert("iconSize".into(), (value - 4).into());
            }
            _ => {}
        }
        self.values.insert(key.into(), value.into());
    }

    /// The override changes rendering only. Sliders still show their own values.
    pub fn pane_shadow(&self) -> i32 {
        if self.afterglow() && self.value("shadow").is_none() {
            62
        } else {
            self.number("shadow")
        }
    }

    pub fn pane_opacity(&self, id: &str, stored: i32) -> i32 {
        if widget_default(id) != Some(stored) {
            return stored;
        }
        match (self.text("theme"), id) {
            ("Afterglow" | "Drive" | "Modern" | "Minimalist", "clock") => 0,
            ("Afterglow", _) => 93,
            ("Mac", "clock") => 46,
            ("Mac", "calendar") => 62,
            _ => stored,
        }
    }

    pub fn opacity(&self, id: &str) -> i32 {
        if self.enabled("unifiedOpacity") {
            self.number("sharedOpacity")
        } else {
            self.local_opacity(id)
        }
    }

    fn local_opacity(&self, id: &str) -> i32 {
        if let Some(default) = widget_default(id) {
            let widget = self.extra("desktops").and_then(|all| all.get(id));
            if id == "clock" && widget.is_some_and(|w| w["textOnly"] == true) {
                return 0;
            }
            let value = widget
                .and_then(|w| w["opacity"].as_i64())
                .map_or(default, |v| v.clamp(0, 100) as i32);
            return if widget
                .is_some_and(|w| w["opacitySet"] == true || w["theme"].as_u64().unwrap_or(0) != 0)
            {
                value
            } else {
                self.pane_opacity(id, value)
            };
        }
        let saved = match self.painting.theme {
            Some(theme) if theme != self.global_theme() => {
                self.appearances.get(theme).and_then(|a| a.opacity.get(id))
            }
            _ => self.pill_opacity.get(id),
        };
        if let Some(&value) = saved {
            return i32::from(value);
        }
        match self.text("background") {
            "Solid" => 100,
            "Wallpaper" => 45 + (55 * self.number("tint") + 50) / 100,
            _ => self.number("tint"),
        }
    }

    pub fn reset_opacity(&mut self, id: &str) {
        self.set_opacity(id, None);
    }

    fn set_opacity(&mut self, id: &str, value: Option<i32>) {
        if self.enabled("unifiedOpacity") {
            return;
        }
        if let Some(default) = widget_default(id) {
            let widgets = self.extra.entry("desktops".into()).or_default();
            let widget = &mut widgets[id];
            widget["opacity"] = value.unwrap_or(default).into();
            widget["opacitySet"] = value.is_some().into();
            if id == "clock" {
                widget["textOnly"] = false.into();
            }
        } else if self.pill_name(id).is_some() {
            if let Some(level) = value {
                self.pill_opacity.insert(id.into(), level as u8);
            } else {
                self.pill_opacity.remove(id);
            }
        }
    }

    pub fn preset(&mut self, name: &str) {
        self.overflow.clear();
        let name = name.strip_prefix("preset:").unwrap_or(name);
        if !matches!(name, "equal" | "original" | "reset") {
            return;
        }
        for key in [
            "size",
            "equal",
            "padding",
            "spacing",
            "iconSize",
            "slot",
            "edge",
            "radius",
            "pillHeight",
            "startIcon",
            "align",
            "scale",
            "zoom",
            "pillWidth",
            "shadow",
            "uniform",
        ] {
            self.values.remove(key);
        }
        if name == "original" {
            self.set_number("size", 40);
            self.toggle("equal");
            self.set_number("shadow", 100);
            self.set_text("startIcon", "Four dots");
        } else if name == "reset" {
            self.clear_start_picture();
            self.order = Self::default().order;
            if self.enabled(crate::plugins::GMAIL.key) {
                self.include_before_status("gmail");
            }
            self.order.extend(self.custom.keys().cloned());
            colours::clear(self);
            self.profiles.clear();
            self.appearances.clear();
            self.pill_opacity.clear();
            self.extra.remove("widgets");
            self.values.retain(|key, _| {
                !key.starts_with("display.")
                    && !key.starts_with("pillColor.")
                    && key != "palette"
                    && !matches!(
                        key.as_str(),
                        "accent"
                            | "mono"
                            | "reserve"
                            | "floating"
                            | "switchBlur"
                            | "switchTint"
                            | "stripEnabled"
                            | "stripBlur"
                            | "stripTint"
                            | "stripColor"
                            | "style"
                            | "speed"
                            | "scrollTitle"
                            | "scrollSpeed"
                            | "theme"
                            | "blur"
                            | "tint"
                            | "background"
                            | "position"
                            | "hide"
                            | "animate"
                            | "unifiedOpacity"
                            | "sharedOpacity"
                    )
            });
        }
    }

    pub fn extra(&self, key: &str) -> Option<&Value> {
        self.extra.get(key)
    }

    fn has_items(&self, key: &str) -> bool {
        self.extra(key)
            .and_then(Value::as_array)
            .is_some_and(|items| !items.is_empty())
    }

    pub fn set_extra(&mut self, key: &str, value: Value) {
        if !storage::valid_extra(key, &value)
            || (self.extra.len() >= 64 && !self.extra.contains_key(key))
        {
            self.rejected = Some(key.chars().take(64).collect());
            return;
        }
        if self.rejected.as_deref() == Some(key) {
            self.rejected = None;
        }
        self.extra.insert(key.into(), value);
        // Empty trays stay hidden without forgetting the user's chosen position.
        if key == "tray" && self.has_items(key) {
            self.include_tray();
        }
    }
}
