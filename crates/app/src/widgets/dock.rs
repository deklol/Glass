use super::{Kind, Layout, Rect, Settings, View, Widgets, Window};
use glass_ui::view::{Effect, LauncherLens};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

const DEFAULT_PINS: [&str; 6] = [
    "Firefox",
    "File Explorer",
    "Discord",
    "Spotify",
    "Steam",
    "ChatGPT",
];

pub(super) fn missing_label(name: &str) -> String {
    if !glass_platform::guardian::supervised_desktop() && DEFAULT_PINS.contains(&name) {
        format!("{name} · Preview only")
    } else {
        format!("{name} · Unavailable")
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Options {
    pub pins: Vec<String>,
    pub size: u8,
    pub space: u8,
    pub padding: u8,
    pub zoom: u8,
    pub motion: bool,
    seeded: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            pins: Vec::new(),
            size: 37,
            space: 14,
            padding: 13,
            zoom: 144,
            motion: true,
            seeded: false,
        }
    }
}

impl Options {
    pub fn validate(&mut self) {
        self.size = self.size.clamp(18, 66);
        self.space = self.space.clamp(2, 38);
        self.padding = self.padding.min(28);
        self.zoom = self.zoom.clamp(100, 175);
        let mut seen = HashSet::new();
        self.pins.retain(|name| {
            !name.trim().is_empty()
                && name.chars().count() <= 128
                && seen.insert(name.to_lowercase())
        });
        self.seeded |= !self.pins.is_empty();
    }

    pub fn toggle(&mut self, name: &str) {
        self.seeded = true;
        if let Some(index) = self.pins.iter().position(|n| n.eq_ignore_ascii_case(name)) {
            self.pins.remove(index);
        } else {
            self.pins.push(name.to_owned());
        }
    }

    fn dimensions(&self, r: Rect) -> (f32, f32, f32) {
        let icon = (self.size as f32).min(r.height * 0.85);
        let gap = self.space as f32;
        let pad = self.padding as f32;
        if r.width < 385. {
            (
                icon.min(r.width * 0.113),
                gap.min(r.width * 0.023),
                pad.min(r.width * 0.03),
            )
        } else {
            (icon, gap, pad)
        }
    }
}

struct Slots {
    size: f32,
    start: f32,
    pitch: f32,
    count: usize,
    first: usize,
    add: Option<f32>,
}

#[derive(Clone, Copy)]
struct Strip {
    rect: Rect,
    size: f32,
    pitch: f32,
    padding: f32,
    pins: usize,
    limit: f32,
}

impl Strip {
    fn new(dock: &Options, rect: Rect) -> Self {
        let (size, gap, padding) = dock.dimensions(rect);
        let pitch = (size + gap).max(1.);
        let pins = dock.pins.len();
        let extra = padding * 2. + pins as f32 * pitch + size - rect.width;
        Self {
            rect,
            size,
            pitch,
            padding,
            pins,
            limit: extra.max(0.) / pitch,
        }
    }

    fn snap(self, offset: f32) -> f32 {
        let offset = offset.clamp(0., self.limit);
        if offset == 0. || offset == self.limit {
            return offset;
        }
        let middle = (self.rect.width - self.size - 2. * self.padding) / (2. * self.pitch);
        let shift = (middle + offset).round() - middle - offset;
        // Only a nearby icon centre should attract the released strip.
        if shift.abs() <= 0.3 {
            (offset + shift).clamp(0., self.limit)
        } else {
            offset
        }
    }

    fn visible(self, offset: f32) -> Slots {
        let Self {
            rect,
            size,
            pitch,
            padding,
            pins,
            limit,
        } = self;
        let left = if limit == 0. {
            (rect.width - size - pins as f32 * pitch) * 0.5
        } else {
            padding - offset.clamp(0., limit) * pitch
        };
        let first = (((-left - size) / pitch).floor() + 1.).max(0.) as usize;
        let end = ((rect.width - left) / pitch).ceil().max(0.) as usize;
        let count = end.min(pins).saturating_sub(first);
        Slots {
            size,
            pitch,
            first,
            count,
            start: rect.x + left + first as f32 * pitch,
            add: (end > pins).then_some(rect.x + left + pins as f32 * pitch),
        }
    }
}

impl Slots {
    fn index(&self, x: f32) -> Option<usize> {
        let pos = ((x - self.start - self.size * 0.5) / self.pitch).round();
        (pos >= 0. && pos < self.count as f32).then(|| self.first + pos as usize)
    }
}

#[derive(Clone, Copy)]
enum Choice {
    Pin(usize),
    Installed(usize),
    Running(usize),
}

pub(super) struct Choices {
    query: String,
    ranked: bool,
    pins: Vec<String>,
    bar: Option<Vec<serde_json::Value>>,
    custom: Vec<String>,
    running: Vec<String>,
    rows: Box<[(Choice, u32)]>,
}

impl Choices {
    fn name<'a>(&'a self, source: Choice, apps: &'a [String]) -> &'a String {
        match source {
            Choice::Pin(i) => &self.pins[i],
            Choice::Installed(i) => &apps[i],
            Choice::Running(i) => &self.running[i],
        }
    }
}

impl Widgets {
    /// Count successful Glass launches only. Window discovery is not usage.
    pub fn launched(&mut self, name: &str) {
        if name.trim().is_empty() || name.chars().count() > 128 {
            return;
        }
        let count = self.prefs.usage.entry(name.to_lowercase()).or_default();
        *count = count.saturating_add(1);
        self.choices = None;
    }

    /// On the desktop, wait for app discovery before creating any shortcuts.
    pub fn initialise_dock(&mut self, desktop: bool) {
        if desktop {
            self.seed_pins();
            return;
        }
        let dock = &mut self.prefs.dock;
        if !dock.seeded && dock.pins.is_empty() {
            dock.pins.extend(DEFAULT_PINS.map(String::from));
            dock.seeded = true;
        }
    }

    /// Preserve the catalog order. Its indices are valid only for the supplied session.
    pub(crate) fn set_apps(&mut self, names: impl Into<crate::desktop::AppNames>) {
        self.choices = None;
        self.apps = names.into();
        self.seed_pins();
    }

    pub(crate) fn prepare_dock(&self, pins: &mut Vec<(String, f32)>) {
        let quick = &self.prefs.quick;
        if !quick.visible() {
            return;
        }
        let dock = &self.prefs.dock;
        let size = f32::from(dock.size);
        for name in dock
            .pins
            .iter()
            .take(glass_platform::catalog::Discovery::PIN_LIMIT)
        {
            if let Some((_, edge)) = pins
                .iter_mut()
                .find(|(pin, _)| pin.eq_ignore_ascii_case(name))
            {
                *edge = edge.max(size);
            } else {
                pins.push((name.clone(), size));
            }
        }
    }

    pub(super) fn seed_pins(&mut self) {
        let dock = &mut self.prefs.dock;
        if dock.seeded || self.apps.is_empty() || !dock.pins.is_empty() {
            return;
        }
        for label in DEFAULT_PINS {
            if let Some(index) = self.apps.unique(label) {
                dock.pins.push(self.apps[index].clone());
            }
        }
        dock.seeded = true;
    }

    pub(super) fn shift_pin(&mut self, arg: &str) {
        let Some((from, to)) = arg.split_once(':') else {
            return;
        };
        let (Ok(from), Ok(to)) = (from.parse::<usize>(), to.parse::<usize>()) else {
            return;
        };
        let pins = &mut self.prefs.dock.pins;
        if from < pins.len() && to < pins.len() {
            pins.swap(from, to);
        }
    }

    fn slots(&self, r: Rect) -> Slots {
        Strip::new(&self.prefs.dock, r).visible(self.dock_visible)
    }

    pub(super) fn reset_dock_scroll(&mut self) {
        self.dock_scroll = 0;
        self.pan_remainder.0 = 0.;
        self.dock_visible = 0.;
        self.dock_panning = false;
    }

    pub fn reorder_pin(&mut self, from_x: f32, to_x: f32, width: f32, height: f32) {
        if self.active() || !self.prefs.quick.visible() {
            return;
        }
        let layout = Layout::new(self, width, height, self.stack_scroll);
        let slots = self.slots(layout.bounds[Kind::Quick as usize]);
        let Some(source) = self.moving_pin.or_else(|| slots.index(from_x)) else {
            return;
        };
        let range = slots.first..(slots.first + slots.count);
        if !range.contains(&source) {
            return;
        }
        // Insert before the first sibling whose centre is still to the right.
        let target = slots.first
            + range
                .filter(|&i| {
                    i != source
                        && to_x
                            >= slots.start
                                + slots.size * 0.5
                                + (i - slots.first) as f32 * slots.pitch
                })
                .count();
        self.moving_pin = Some(target);
        if source != target {
            let pins = &mut self.prefs.dock.pins;
            let moving = pins.remove(source);
            pins.insert(target, moving);
        }
    }

    pub fn dragged_pin_name(&self) -> Option<&str> {
        self.prefs
            .dock
            .pins
            .get(self.moving_pin?)
            .map(String::as_str)
    }

    pub(super) fn dock_label(&self, x: f32, width: f32, height: f32) -> Option<&str> {
        let layout = Layout::new(self, width, height, self.stack_scroll);
        let slot = self.slots(layout.bounds[Kind::Quick as usize]).index(x)?;
        self.prefs.dock.pins.get(slot).map(String::as_str)
    }

    pub(super) fn pan_dock(&mut self, rect: Rect, dx: f32) -> bool {
        self.dock_panning = true;
        self.scroll_dock(rect, -dx / Strip::new(&self.prefs.dock, rect).pitch)
    }

    pub(super) fn scroll_dock(&mut self, rect: Rect, delta: f32) -> bool {
        let limit = Strip::new(&self.prefs.dock, rect).limit;
        let before = (self.dock_scroll as f32 + self.pan_remainder.0).clamp(0., limit);
        let position = (before + delta).clamp(0., limit);
        self.dock_scroll = position.round() as usize;
        self.pan_remainder.0 = position - self.dock_scroll as f32;
        position != before
    }

    pub(super) fn draw_dock(&mut self, view: &mut View, r: Rect, windows: &[Window]) {
        let dock = &self.prefs.dock;
        let strip = Strip::new(dock, r);
        let offset = self.dock_scroll as f32 + self.pan_remainder.0;
        let dragging = self.moving_pin.is_some();
        let goal = if dragging {
            self.dock_visible
        } else if self.dock_panning {
            offset
        } else {
            strip.snap(offset)
        };
        let duration = if self.edit || self.dock_panning || dragging || !dock.motion {
            0.
        } else {
            120.
        };
        self.dock_visible = view
            .position("dock:scroll", goal, duration)
            .clamp(0., strip.limit);
        let Slots {
            size,
            start,
            pitch,
            first,
            count,
            add,
        } = strip.visible(self.dock_visible);
        let outer = view.current_clip();
        let centre_y = r.y + r.height * 0.5;
        let animate = !self.edit && dock.motion && view.motion;
        if animate && !dragging && !self.dock_panning && count > 0 {
            view.launcher_lenses[LauncherLens::DOCK] =
                LauncherLens::new(view, r, 1., i32::from(dock.zoom));
        }
        for (index, pin) in dock.pins.iter().skip(first).take(count).enumerate() {
            let centre = start + pitch * index as f32 + size * 0.5;
            let target = Rect::new(centre - size * 0.5, centre_y - size * 0.5, size, size);
            let icon = target;
            if !self.edit {
                view.layer(format!("dock:{pin}"), target);
            }
            view.clip(Some(r));
            if animate {
                view.effect(Effect::Launcher {
                    button_height: r.height,
                    hop: None,
                    open: false,
                    zoom: 1.,
                    pressed: view.pressed == Some(target.intersection(r)),
                });
            }
            if let Some(window) = windows.iter().find(|w| w.matches_app(pin)) {
                let image = self.apps.window_icon(window);
                view.app_icon(icon, image, pin);
                view.hit(target, format!("activate:{}", window.id));
            } else if let Some(i) = self.apps.unique(pin) {
                view.app_icon(icon, -(i as isize) - 1, pin);
                view.hit(target, format!("launch:{i}"));
            } else {
                view.icon(icon, '\u{e8a9}', size * 0.7, view.ink);
                let action = format!("dockMissing:{pin}");
                if view.collect_access {
                    view.labels.insert(action.clone(), missing_label(pin));
                }
                view.hit(target, action);
            }
        }
        view.clip(outer);
        let Some(x) = add else { return };
        let add = Rect::new(x, centre_y - size * 0.5, size, size);
        if !self.edit {
            view.layer("dock:add-button", add)
        }
        view.clip(Some(r));
        let hover = !self.edit && view.over(add) && view.over(r);
        if animate || !hover {
            view.rect(add, size * 0.5, view.ink, 0.08);
            view.outline(add.inset(0.5), (size - 1.) * 0.5, view.ink, 0.16, 1.);
            view.icon(add, '\u{e710}', size.min(18.), view.ink);
        }
        if animate {
            view.layer("dock:add-highlight", add);
            view.clip(Some(r));
            view.effect(Effect::Highlight { active: hover });
        }
        if animate || hover {
            view.rect(add, size * 0.5, view.accent, 1.);
            view.outline(add.inset(0.5), (size - 1.) * 0.5, 0x181716, 0.16, 1.);
            view.icon(add, '\u{e710}', size.min(18.), 0x181716);
        }
        view.hit(add, "wd:choose");
        view.clip(outer);
    }

    fn prepare_choices(&mut self, windows: &[Window], settings: &Settings) {
        let ranked = !self.all_apps && self.input.is_empty();
        let bar = settings
            .extra("home")
            .filter(|_| ranked)
            .and_then(|v| v["launcher"]["bar"].as_array());
        let custom = settings.extra("localApps").and_then(|v| v.as_object());
        let custom_names = || custom.into_iter().flat_map(|files| files.keys());
        // Exclude per-document title fallbacks. Window IDs and visibility still
        // come from the current frame, even if the eligible names stay identical.
        let running = || windows.iter().filter(|w| w.has_app_name()).map(|w| &w.app);
        let pins = &self.prefs.dock.pins;
        if let Some(cache) = &self.choices
            && cache.query == self.input
            && cache.ranked == ranked
            && cache.pins == *pins
            && cache.bar.as_ref() == bar
            && cache.custom.iter().eq(custom_names())
            && cache.running.iter().eq(running())
        {
            return;
        }

        let mut cache = Choices {
            query: self.input.clone(),
            ranked,
            pins: pins.clone(),
            bar: bar.cloned(),
            custom: custom_names().cloned().collect(),
            running: running().cloned().collect(),
            rows: Box::new([]),
        };
        let query = self.input.to_lowercase();
        let mut names = HashMap::new();
        let candidates = (0..pins.len())
            .map(Choice::Pin)
            .chain((0..self.apps.len()).map(Choice::Installed))
            .chain((0..cache.running.len()).map(Choice::Running));
        for source in candidates {
            let name = cache.name(source, &self.apps);
            if name.is_empty() || name.chars().count() > 128 {
                continue;
            }
            let lower = name.to_lowercase();
            if lower.contains(&query) {
                names.entry(lower).or_insert(source);
            }
        }
        // A folded name has one winner, so the final sort key is unique.
        let mut ordered: Vec<_> = names
            .into_iter()
            .map(|(lower, source)| {
                let name = cache.name(source, &self.apps);
                let opens = self.prefs.usage.get(&lower).copied().unwrap_or(0);
                let rank = if ranked { opens } else { 0 };
                let pinned = ranked
                    && bar.map_or_else(
                        || matches!(source, Choice::Pin(_)),
                        |pins| {
                            pins.iter()
                                .filter_map(|p| p.as_str())
                                .any(|p| p.eq_ignore_ascii_case(name))
                        },
                    );
                let added = custom.is_some_and(|files| files.contains_key(name.as_str()));
                ((Reverse(rank), !pinned, !added, lower), (source, opens))
            })
            .collect();
        ordered.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        cache.rows = ordered.into_iter().map(|(_, row)| row).collect();
        self.choices = Some(Box::new(cache));
    }

    pub(super) fn draw_chooser(
        &mut self,
        view: &mut View,
        area: Rect,
        windows: &[Window],
        settings: &Settings,
    ) {
        let field = area.at(0., 0., area.width, 38.);
        let empty = self.input.is_empty();
        self.input_field(
            view,
            field.at(0., 0., field.width - if empty { 0. } else { 40. }, 38.),
            "Search installed apps or EXE names",
        );
        if !empty {
            if view.collect_access {
                view.labels
                    .insert("wd:clearSearch".into(), "Clear app search".into());
            }
            view.tool(
                field.at(field.width - 36., 1., 36., 36.),
                '\u{e711}',
                "wd:clearSearch",
            );
        }
        let tab = ((area.width - 96.) * 0.5).clamp(65., 104.);
        if view.collect_access {
            view.checked.insert("wd:catalog:all".into(), self.all_apps);
            view.checked
                .insert("wd:catalog:used".into(), !self.all_apps);
        }
        view.button(
            area.at(0., 44., tab, 32.),
            "Most used",
            "wd:catalog:used",
            !self.all_apps,
        );
        view.button(
            area.at(tab + 4., 44., tab, 32.),
            "All apps",
            "wd:catalog:all",
            self.all_apps,
        );
        view.button(
            area.at(area.width - 86., 44., 86., 32.),
            "Browse…",
            "browseExe",
            false,
        );
        self.prepare_choices(windows, settings);
        let cache = self.choices.as_ref().unwrap();
        let choices = &cache.rows;
        let dock = &self.prefs.dock;
        let top = if area.height >= 185. {
            view.text(
                area.at(0., 80., area.width, 24.),
                "Counts reflect Glass opens. Browse adds an app without running it.",
                12.,
                view.dim,
                false,
            );
            109.
        } else {
            84.
        };
        let rows = ((area.height - top) / 43.).floor().max(1.) as usize;
        self.panel_scroll = self.panel_scroll.min(choices.len().saturating_sub(rows));
        let skip = self.panel_scroll;
        // Enter must target the exact row the user can see, including running
        // apps and existing pins that have no current catalog match.
        let first = choices
            .get(skip)
            .map(|&(source, _)| cache.name(source, &self.apps));
        if self.first_choice.as_ref() != first {
            self.first_choice = first.cloned();
        }
        if choices.is_empty() {
            view.center(
                area.at(0., top, area.width, (area.height - top).max(1.)),
                "No matches. Choose Browse to add a file.",
                14.,
                view.dim,
                false,
            );
            return;
        }
        for (index, &(source, opens)) in choices.iter().skip(skip).take(rows).enumerate() {
            let name = cache.name(source, &self.apps);
            let row = area.at(0., top + index as f32 * 43., area.width, 40.);
            let position = dock
                .pins
                .iter()
                .position(|pin| pin.eq_ignore_ascii_case(name));
            let window = windows.iter().find(|w| w.matches_app(name));
            let id = window
                .map(|w| self.apps.window_icon(w))
                .or_else(|| self.apps.unique(name).map(|i| (-(i as isize) - 1).into()));
            if view.over(row) || position.is_some() {
                view.rect(row, 10., view.ink, 0.08);
            }
            let icon = row.at(8., 8., 24., 24.);
            if let Some(id) = id {
                view.app_icon(icon, id, name);
            } else {
                view.icon(icon, '\u{e783}', 16., view.dim);
            }
            let label = if id.is_none() {
                missing_label(name)
            } else if opens > 0 {
                format!("{name} · {opens} opens")
            } else {
                name.to_owned()
            };
            view.text(
                row.at(42., 0., row.width - 158., row.height),
                label,
                14.,
                view.ink,
                true,
            );
            let check = if position.is_some() {
                '\u{e73e}'
            } else {
                '\u{e710}'
            };
            view.icon(
                row.at(row.width - 35., 0., 30., 40.),
                check,
                14.,
                view.accent,
            );
            let action = format!("wd:pin:{name}");
            if view.collect_access {
                view.labels.insert(action.clone(), name.clone());
                view.checked.insert(action.clone(), position.is_some());
            }
            view.hit(row, action);
            if let Some(i) = position {
                for (offset, glyph) in [(-1, '\u{e76b}'), (1, '\u{e76c}')] {
                    if let Some(other) = i
                        .checked_add_signed(offset)
                        .filter(|&n| n < dock.pins.len())
                    {
                        let x = row.width - if offset == -1 { 104. } else { 70. };
                        let action = format!("wd:shift:{i}:{other}");
                        if view.collect_access {
                            let direction = if offset == -1 { "left" } else { "right" };
                            view.labels
                                .insert(action.clone(), format!("Move {name} {direction}"));
                        }
                        view.tool(row.at(x, 4., 32., 32.), glyph, action);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_search_keeps_the_catalog_tab_and_resets_the_enter_target() {
        let mut widgets = Widgets::default();
        widgets.set_apps(vec!["Alpha".into(), "Beta".into()]);
        widgets.command("wd:choose");
        widgets.command("wd:catalog:all");
        widgets.key('b');
        let area = Rect::new(0., 0., 390., 225.);
        let mut view = View::new(390., 225., (-1., -1.), false);
        view.layer("chooser", area);
        widgets.draw_chooser(&mut view, area, &[], &Settings::default());
        assert!(view.hits.iter().any(|hit| hit.action == "wd:clearSearch"));
        assert_eq!(widgets.first_choice.as_deref(), Some("Beta"));
        widgets.command("wd:clearSearch");
        assert!(widgets.all_apps && widgets.input.is_empty());
        assert!(widgets.first_choice.is_none());
        assert_eq!(widgets.panel_scroll, 0);
    }

    #[test]
    fn saved_bar_pins_break_usage_ties_only_in_most_used() {
        let mut settings = Settings::default();
        settings.set_extra("home", serde_json::json!({"launcher":{"bar":["Beta"]}}));
        let mut widgets = Widgets::default();
        widgets.set_apps(vec!["Alpha".into(), "Beta".into()]);
        widgets.command("wd:choose");
        let first = |widgets: &mut Widgets| {
            let mut view = View::new(400., 225., (-1., -1.), false);
            let r = Rect::new(0., 0., 400., 225.);
            view.layer("chooser", r);
            widgets.draw_chooser(&mut view, r, &[], &settings);
            widgets.first_choice.clone().unwrap()
        };
        assert_eq!(first(&mut widgets), "Beta");
        widgets.command("wd:catalog:all");
        assert_eq!(first(&mut widgets), "Alpha");
        widgets.command("wd:catalog:used");
        widgets.launched("Alpha");
        assert_eq!(first(&mut widgets), "Alpha");
    }

    #[test]
    fn chooser_rechecks_saved_priorities_catalogue_and_direct_search_edits() {
        let mut widgets = Widgets::default();
        widgets.set_apps(vec!["Alpha".into(), "Beta".into(), "Zulu".into()]);
        widgets.command("wd:add:Beta");
        widgets.command("wd:choose");
        let first = |w: &mut Widgets, settings: &Settings| {
            let mut view = View::new(400., 225., (-1., -1.), false);
            let area = Rect::new(0., 0., 400., 225.);
            view.layer("chooser", area);
            w.draw_chooser(&mut view, area, &[], settings);
            w.first_choice.clone().unwrap()
        };
        let mut settings = Settings::default();
        assert_eq!(first(&mut widgets, &settings), "Beta");
        settings.set_extra("home", serde_json::json!({"launcher":{"bar":[]}}));
        assert_eq!(first(&mut widgets, &settings), "Alpha");
        settings.set_extra("home", serde_json::json!({"launcher":{"bar":["ZULU"]}}));
        assert_eq!(first(&mut widgets, &settings), "Zulu");
        widgets.command("wd:catalog:all");
        assert_eq!(first(&mut widgets, &settings), "Alpha");
        settings.set_extra(
            "localApps",
            serde_json::json!({"Beta":{"source":"Beta.exe","target":[1,2,3,4]}}),
        );
        assert_eq!(first(&mut widgets, &settings), "Beta");
        assert!(widgets.replace_field("wd:input", "ZU"));
        assert_eq!(first(&mut widgets, &settings), "Zulu");
        assert!(widgets.replace_field("wd:input", "A"));
        assert_eq!(first(&mut widgets, &settings), "Beta");
        settings.set_extra("localApps", serde_json::json!({}));
        assert_eq!(first(&mut widgets, &settings), "Alpha");
        widgets.set_apps(vec!["Zero".into(), "Beta".into(), "Zulu".into()]);
        assert_eq!(first(&mut widgets, &settings), "Beta");
        widgets.command("wd:close");
        assert!(widgets.choices.is_none());
    }

    #[test]
    fn chooser_reuses_ranked_names_but_resolves_icons_from_current_windows() {
        use glass_ui::view::Paint;

        let mut widgets = Widgets::default();
        widgets.set_apps(vec!["Éditor".into(), "éditeur".into()]);
        widgets.command("wd:choose");
        widgets.command("wd:pin:ÉDITOR");
        let mut running = Window::fixture();
        running.app = "Éditor".into();
        let fallback = Window::caption_fixture("Track 1");
        let draw = |w: &mut Widgets, windows: &[Window]| {
            let mut view = View::new(400., 300., (-1., -1.), false);
            let area = Rect::new(0., 0., 400., 300.);
            view.layer("chooser", area);
            w.draw_chooser(&mut view, area, windows, &Settings::default());
            view.layers[0]
                .items
                .iter()
                .find_map(|item| match &item.paint {
                    Paint::AppIcon(source, name, ..) if name == "ÉDITOR" => Some(source.primary()),
                    _ => None,
                })
        };
        assert_eq!(draw(&mut widgets, std::slice::from_ref(&running)), Some(-1));
        let cache = widgets.choices.as_ref().unwrap();
        assert_eq!(cache.rows.len(), 2);
        let rows = cache.rows.as_ptr();
        running.id = 86;
        assert_eq!(draw(&mut widgets, &[fallback, running]), Some(-1));
        assert_eq!(widgets.choices.as_ref().unwrap().rows.as_ptr(), rows);
        let extra = Window::fixture();
        assert_eq!(draw(&mut widgets, &[extra]), Some(-1));
        assert_eq!(widgets.choices.as_ref().unwrap().rows.len(), 3);
        assert_eq!(draw(&mut widgets, &[]), Some(-1));
        assert_eq!(widgets.choices.as_ref().unwrap().rows.len(), 2);
        assert!(widgets.choices.as_ref().unwrap().running.is_empty());
        widgets.command("wd:pin:ÉDITOR");
        assert_eq!(draw(&mut widgets, &[]), None);
        assert_eq!(widgets.first_choice.as_deref(), Some("éditeur"));

        // A portable tool without a catalogue entry still follows the live
        // window when the cached list of names does not change.
        widgets.set_apps(Vec::<String>::new());
        let mut portable = Window::fixture();
        portable.app = "ÉDITOR".into();
        assert_eq!(
            draw(&mut widgets, std::slice::from_ref(&portable)),
            Some(portable.id)
        );
        portable.id = 91;
        assert_eq!(draw(&mut widgets, &[portable]), Some(91));
    }

    #[test]
    fn browse_adds_only_a_known_app_once_and_usage_survives_restart() {
        let mut widgets = Widgets::default();
        widgets.set_apps(vec!["Alpha".into(), "Beta".into()]);
        widgets.command("wd:add:Unknown");
        widgets.command("wd:add:Beta");
        widgets.command("wd:add:BETA");
        assert_eq!(widgets.prefs.dock.pins, ["Beta"]);
        widgets.launched("Alpha");
        widgets.launched("ALPHA");
        let mut restored = Widgets::default();
        restored.restore(&widgets.save());
        assert_eq!(restored.prefs.usage.get("alpha"), Some(&2));
        assert_eq!(restored.prefs.dock.pins, ["Beta"]);
    }

    #[test]
    fn enter_follows_first_visible_pin_usage_and_scrolled_catalog_rows() {
        let mut widgets = Widgets::default();
        widgets.set_apps(vec!["Alpha".into(), "Beta".into(), "Gamma".into()]);
        widgets.command("wd:add:Beta");
        widgets.command("wd:choose");
        let area = Rect::new(0., 0., 400., 127.);
        let choose = |widgets: &mut Widgets, expected: &str| {
            let mut view = View::new(400., 127., (-1., -1.), false);
            view.layer("chooser", area);
            widgets.draw_chooser(&mut view, area, &[], &Settings::default());
            assert!(view.hits.iter().any(|hit| hit.action == "browseExe"));
            let first = view
                .hits
                .iter()
                .find(|hit| hit.action.starts_with("wd:pin:"))
                .unwrap();
            assert_eq!(first.action, format!("wd:pin:{expected}"));
            widgets.key('\r');
        };
        choose(&mut widgets, "Beta");
        assert!(widgets.prefs.dock.pins.is_empty());
        widgets.launched("Gamma");
        choose(&mut widgets, "Gamma");
        assert_eq!(widgets.prefs.dock.pins, ["Gamma"]);
        widgets.command("wd:catalog:all");
        widgets.scroll(-1., 10., 90., 400., 127.);
        choose(&mut widgets, "Beta");
        assert_eq!(widgets.prefs.dock.pins, ["Gamma", "Beta"]);
    }

    #[test]
    fn pin_identity_survives_reordered_catalog_and_empty_selection() {
        let mut widgets = Widgets::default();
        widgets.set_apps(vec!["Firefox".into(), "Steam".into()]);
        widgets.command("wd:shift:0:1");
        assert_eq!(widgets.prefs.dock.pins, ["Steam", "Firefox"]);
        widgets.set_apps(vec!["Steam".into(), "Firefox".into()]);
        assert_eq!(widgets.apps.unique("Firefox"), Some(1));
        widgets.command("wd:pin:Steam");
        widgets.command("wd:pin:Firefox");
        widgets.set_apps(vec!["Firefox".into()]);
        assert!(widgets.prefs.dock.pins.is_empty());
    }

    #[test]
    fn duplicate_catalog_labels_do_not_guess_a_launch_target() {
        let mut widgets = Widgets::default();
        widgets.set_apps(vec!["Editor".into(), "editor".into()]);
        assert_eq!(widgets.apps.unique("Editor"), None);
    }

    #[test]
    fn dock_scroll_accumulates_trackpad_motion_and_counts_swiped_slots() {
        let mut widgets = Widgets::default();
        widgets.prefs.dock.pins = (0..20).map(|n| format!("App {n}")).collect();
        let area = Rect::new(0., 0., 400., 90.);
        let pitch = widgets.slots(area).pitch;
        assert!(widgets.scroll_dock(area, 0.25));
        assert_eq!(widgets.dock_scroll, 0);
        assert!(widgets.scroll_dock(area, 0.3));
        assert_eq!(widgets.dock_scroll, 1);
        widgets.command("wd:release");
        assert!(widgets.pan_dock(area, -3. * pitch));
        assert_eq!(widgets.dock_scroll, 4);
        assert!(widgets.pan_dock(area, 100. * pitch));
        assert_eq!(widgets.dock_scroll, 0);
        assert!(!widgets.pan_dock(area, pitch));
        assert!(widgets.pan_dock(area, -pitch));
        assert_eq!(widgets.dock_scroll, 1);
    }

    #[test]
    fn desktop_dock_waits_for_unique_apps_and_respects_saved_choices() {
        let mut widgets = Widgets::default();
        widgets.initialise_dock(true);
        assert!(widgets.prefs.dock.pins.is_empty());
        widgets.set_apps(vec!["Steam".into(), "Firefox".into(), "firefox".into()]);
        assert_eq!(widgets.prefs.dock.pins, ["Steam"]);

        widgets.prefs.reset(Kind::Quick);
        widgets.initialise_dock(true);
        assert_eq!(widgets.prefs.dock.pins, ["Steam"]);
        widgets.command("wd:pin:Steam");
        let mut restored = Widgets::default();
        restored.restore(&widgets.save());
        restored.initialise_dock(true);
        restored.set_apps(vec!["Steam".into(), "Firefox".into()]);
        assert!(restored.prefs.dock.pins.is_empty());

        widgets.command("wd:pin:Steam");
        let mut restored = Widgets::default();
        restored.restore(&widgets.save());
        restored.initialise_dock(true);
        restored.set_apps(vec!["Firefox".into()]);
        assert_eq!(restored.prefs.dock.pins, ["Steam"]);
    }

    #[test]
    fn preview_labels_follow_reference_order_without_resolving_missing_targets() {
        let mut widgets = Widgets::default();
        widgets.initialise_dock(false);
        widgets.set_apps(vec!["Steam".into(), "Firefox".into()]);
        assert_eq!(widgets.prefs.dock.pins, DEFAULT_PINS);
        let mut v = View::new(600., 90., (-1., -1.), true);
        v.collect_access = true;
        widgets.draw_dock(&mut v, Rect::new(0., 0., 600., 90.), &[]);
        assert_eq!(v.hits[0].action, "launch:1");
        assert_eq!(v.hits[1].action, "dockMissing:File Explorer");
        assert_eq!(v.labels["dockMissing:Discord"], "Discord · Preview only");
        assert_eq!(v.hits[4].action, "launch:0");
        assert_eq!(v.hits.last().unwrap().action, "wd:choose");
        for name in DEFAULT_PINS {
            widgets.command(&format!("wd:pin:{name}"));
        }
        let mut restored = Widgets::default();
        restored.restore(&widgets.save());
        restored.initialise_dock(false);
        assert!(restored.prefs.dock.pins.is_empty());
        restored.command("wd:reset:quick");
        assert_eq!(restored.prefs.dock.pins, DEFAULT_PINS);
    }

    #[test]
    fn fractional_swipes_clip_hits_and_reach_the_last_add_button() {
        let mut widgets = Widgets::default();
        widgets.prefs.dock.pins = (0..22).map(|i| format!("Item {i}")).collect();
        let area = Rect::new(20., 5., 400., 76.);
        let mut v = View::new(500., 100., (-1., -1.), false);
        let strip = Strip::new(&widgets.prefs.dock, area);
        assert!(widgets.pan_dock(area, -strip.pitch * 0.5));
        widgets.draw_dock(&mut v, area, &[]);
        assert_eq!(v.hits[0].rect.x, area.x);
        assert!(v.hits[0].rect.width < strip.size);
        assert!(!v.hits.iter().any(|h| h.action == "wd:choose"));
        assert!(
            v.hits
                .iter()
                .all(|h| h.rect.x >= area.x && h.rect.x + h.rect.width <= area.x + area.width)
        );
        assert!(v.current_clip().is_none());
        assert!(widgets.pan_dock(area, -4000.));
        widgets.command("wd:release");
        v.reset(500., 100., (-1., -1.), false);
        widgets.draw_dock(&mut v, area, &[]);
        let last = v.hits.last().unwrap();
        assert_eq!(last.action, "wd:choose");
        assert!((last.rect.x + last.rect.width + strip.padding - area.x - area.width).abs() < 0.01);
        let centred = (area.width - strip.size - 2. * strip.padding) / (2. * strip.pitch);
        let aligned = 6. - centred;
        assert!((strip.snap(aligned + 0.1) - aligned).abs() < 0.001);
        assert_eq!(strip.snap(aligned + 0.4), aligned + 0.4);
    }

    #[test]
    fn unresolved_pins_have_named_actions_separate_from_the_picker() {
        let mut widgets = Widgets::default();
        widgets.set_apps(vec!["Editor".into(), "EDITOR".into()]);
        widgets.command("wd:pin:Editor");
        widgets.command("wd:pin:Missing: App");
        let mut view = View::new(600., 90., (-1., -1.), true);
        view.collect_access = true;
        widgets.draw_dock(&mut view, Rect::new(0., 0., 600., 90.), &[]);
        let actions: Vec<_> = view.hits.iter().map(|hit| hit.action.as_str()).collect();
        assert_eq!(
            actions,
            [
                "dockMissing:Editor",
                "dockMissing:Missing: App",
                "wd:choose"
            ]
        );
        assert_eq!(view.labels[actions[0]], "Editor · Unavailable");
        assert!(widgets.prefs.usage.is_empty());
    }

    #[test]
    fn dock_press_and_lens_are_independent_and_the_add_button_never_zooms() {
        let mut widgets = Widgets::default();
        widgets.set_apps(vec!["Firefox".into()]);
        let area = Rect::new(0., 0., 600., 90.);
        let mut v = View::new(600., 90., (-1., -1.), true);
        widgets.draw_dock(&mut v, area, &[]);
        let pin = v.hits[0].rect;
        let add = v.hits.last().unwrap().rect;
        let centre = |r: Rect| (r.x + r.width * 0.5, r.y + r.height * 0.5);
        v.reset(600., 90., centre(pin), true);
        v.pressed = Some(pin);
        widgets.draw_dock(&mut v, area, &[]);
        let lens = v.launcher_lenses[LauncherLens::DOCK].unwrap();
        assert_eq!(lens.pointer, Some(centre(pin).0));
        assert_eq!(lens.radius, 92.);
        assert!((lens.peak - 1.44).abs() < 0.001);
        assert_eq!(v.hits[0].rect, pin);
        assert!(matches!(
            v.layers[0].effect,
            Effect::Launcher {
                zoom: 1.,
                pressed: true,
                ..
            }
        ));
        v.reset(600., 90., centre(add), true);
        widgets.draw_dock(&mut v, area, &[]);
        let lens = v.launcher_lenses[LauncherLens::DOCK].unwrap();
        assert_eq!(lens.pointer, Some(centre(add).0));
        assert!(glass_ui::motion::lens(centre(pin).0 - centre(add).0, lens.radius, lens.peak) > 1.);
        assert!(matches!(
            v.layers[0].effect,
            Effect::Launcher { pressed: false, .. }
        ));
        assert!(matches!(
            v.layers.last().unwrap().effect,
            Effect::Highlight { active: true }
        ));
        v.reset(600., 90., centre(add), false);
        widgets.draw_dock(&mut v, area, &[]);
        assert!(v.launcher_lenses[LauncherLens::DOCK].is_none());
        assert!(
            v.layers
                .iter()
                .all(|layer| matches!(layer.effect, Effect::Fixed))
        );
        assert!(v.hits.iter().any(|h| h.action == "wd:choose"));
    }

    #[test]
    fn dock_zoom_is_independent_and_disabled_during_drag_pan_or_suppression() {
        let mut widgets = Widgets::default();
        widgets.set_apps(vec!["Firefox".into()]);
        widgets.prefs.dock.zoom = 158;
        widgets.prefs.dock.size = 41;
        let area = Rect::new(0., 0., 600., 90.);
        let mut view = View::new(600., 200., (280., 40.), true);
        let bar = LauncherLens::new(&view, Rect::new(0., 150., 600., 50.), 1., 140);
        view.launcher_lenses[LauncherLens::BAR] = bar;
        widgets.draw_dock(&mut view, area, &[]);
        assert_eq!(view.hits[0].rect.width, 41.);
        assert_eq!(view.launcher_lenses[LauncherLens::BAR], bar);
        assert_eq!(
            view.launcher_lenses[LauncherLens::DOCK],
            LauncherLens::new(&view, area, 1., 158)
        );
        for case in ["drag", "pan", "suppressed", "off", "no zoom"] {
            view.reset(600., 200., (280., 40.), true);
            view.suppress_lens = case == "suppressed";
            widgets.moving_pin = (case == "drag").then_some(0);
            widgets.dock_panning = case == "pan";
            widgets.prefs.dock.motion = case != "off";
            widgets.prefs.dock.zoom = if case == "no zoom" { 100 } else { 158 };
            widgets.draw_dock(&mut view, area, &[]);
            assert!(view.launcher_lenses[LauncherLens::DOCK].is_none(), "{case}");
            assert_eq!(view.hits[0].rect.width, 41.);
        }
    }

    #[test]
    fn drag_reorders_only_pinned_slots_and_never_the_add_control() {
        let mut widgets = Widgets::default();
        widgets.set_apps(vec!["Firefox".into(), "Steam".into(), "Spotify".into()]);
        let r = Layout::new(&widgets, 1920., 1080., 0.).bounds[Kind::Quick as usize];
        let slots = widgets.slots(r);
        let x = slots.start + slots.size * 0.5;
        widgets.reorder_pin(x, x + 0.8 * slots.pitch, 1920., 1080.);
        assert_eq!(widgets.prefs.dock.pins[0], "Firefox");
        widgets.reorder_pin(x, x + 2. * slots.pitch, 1920., 1080.);
        assert_eq!(widgets.prefs.dock.pins, ["Spotify", "Steam", "Firefox"]);
        widgets.reorder_pin(x, x + 3. * slots.pitch, 1920., 1080.);
        assert_eq!(widgets.prefs.dock.pins, ["Spotify", "Steam", "Firefox"]);
        assert_eq!(widgets.dragged_pin_name(), Some("Firefox"));
        widgets.command("wd:release");
        assert_eq!(widgets.dragged_pin_name(), None);
    }
}
