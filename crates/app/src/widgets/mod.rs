//! Desktop surfaces. Saved preferences contain no native handles or window titles.
pub(crate) mod calendar;
mod controls;
mod dock;
mod feed;
mod input;
mod layout;
mod paper;
pub(crate) use paper::carry_news_photos;

use crate::settings::Settings;
use calendar::Date;
use glass_platform::sources::{LocalTime, Window};
use glass_ui::view::{Effect, Rect, View, WIDGET_PADDING};
use layout::{EDGE, Layout, Placement};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
enum Kind {
    Clock,
    Calendar,
    Quick,
    Paper,
}

impl Kind {
    const ALL: [Self; 4] = [Self::Clock, Self::Calendar, Self::Quick, Self::Paper];

    fn id(self) -> &'static str {
        match self {
            Self::Clock => "clock",
            Self::Calendar => "calendar",
            Self::Quick => "quick",
            Self::Paper => "paper",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Clock => "Time and date",
            Self::Calendar => "Calendar",
            Self::Quick => "Quick access",
            Self::Paper => "News",
        }
    }

    fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Item {
    hidden: bool,
    #[serde(skip)]
    suppressed: bool,
    placement: Option<Placement>,
    opacity: u8,
    opacity_set: bool,
    shadow: Option<u8>,
    scale: u8,
    theme: u8,
    style: u8,
    accent: Option<u32>,
    custom: bool,
    ink: u32,
    text_only: bool,
}

impl Default for Item {
    fn default() -> Self {
        Self {
            hidden: false,
            suppressed: false,
            placement: None,
            opacity: 58,
            opacity_set: false,
            shadow: None,
            scale: 100,
            theme: 0,
            style: 0,
            accent: None,
            custom: false,
            ink: 0xffffff,
            text_only: false,
        }
    }
}

impl Item {
    fn visible(&self) -> bool {
        !self.hidden && !self.suppressed
    }

    fn new(opacity: u8, accent: Option<u32>) -> Self {
        Self {
            opacity,
            accent,
            ..Self::default()
        }
    }

    fn background(&self, settings: &Settings, kind: Kind) -> u8 {
        if self.opacity_set || self.theme != 0 {
            self.opacity
        } else {
            settings.pane_opacity(kind.id(), i32::from(self.opacity)) as u8
        }
    }

    fn set_opacity(&mut self, level: u8) {
        self.opacity = level;
        self.opacity_set = true;
    }

    fn opacity(&self, settings: &Settings, kind: Kind) -> f32 {
        let percent = if settings.enabled("unifiedOpacity") {
            settings.number("sharedOpacity")
        } else if self.text_only {
            0
        } else {
            i32::from(self.background(settings, kind))
        };
        percent.clamp(0, 100) as f32 / 100.
    }

    fn afterglow(&self, view: &View) -> bool {
        self.theme == 0 && view.effects.rim.is_some()
    }

    fn radius(&self, kind: Kind, theme: &str) -> f32 {
        // Only the dock offers a shape choice. The other styles change content.
        let inherited = if self.theme == 0 { theme } else { "" };
        match (kind, self.style, inherited) {
            (Kind::Quick, 1, _) => 18.,
            (Kind::Quick, 2, _) => 4.,
            (_, _, "Mac") => 25.,
            (_, _, "Linux") => 16.,
            (_, _, "Drive") => 23.,
            (_, _, "Minimalist") => 7.,
            (_, _, "Clean") => 21.,
            (_, _, "Modern") => 14.,
            (Kind::Quick, _, "Afterglow") => 27.,
            (_, _, "Afterglow") => 24.,
            (Kind::Quick, _, _) => 80.,
            _ => 26.,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Preferences {
    clock: Item,
    calendar: Item,
    quick: Item,
    paper: Item,
    snap_to_grid: bool,
    twelve_hour: bool,
    seconds: bool,
    date_format: u8,
    holidays: bool,
    region: u8,
    agenda: BTreeMap<String, Vec<String>>,
    usage: BTreeMap<String, u32>,
    dock: dock::Options,
    news: paper::Options,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            clock: Item::new(62, Some(0xfcce95)),
            calendar: Item::new(66, Some(0xffbb85)),
            quick: Item::new(58, Some(0xffa66b)),
            paper: Item::new(76, None),
            snap_to_grid: false,
            twelve_hour: false,
            seconds: false,
            date_format: 0,
            holidays: true,
            region: 0,
            agenda: BTreeMap::new(),
            usage: BTreeMap::new(),
            dock: dock::Options::default(),
            news: paper::Options::default(),
        }
    }
}

impl Preferences {
    fn item(&self, kind: Kind) -> &Item {
        match kind {
            Kind::Clock => &self.clock,
            Kind::Calendar => &self.calendar,
            Kind::Quick => &self.quick,
            Kind::Paper => &self.paper,
        }
    }

    fn item_mut(&mut self, kind: Kind) -> &mut Item {
        match kind {
            Kind::Clock => &mut self.clock,
            Kind::Calendar => &mut self.calendar,
            Kind::Quick => &mut self.quick,
            Kind::Paper => &mut self.paper,
        }
    }

    fn reset(&mut self, kind: Kind) {
        let defaults = Self::default();
        *self.item_mut(kind) = defaults.item(kind).clone();
        match kind {
            Kind::Clock => {
                self.twelve_hour = false;
                self.seconds = false;
                self.date_format = 0;
            }
            Kind::Calendar => {
                self.region = 0;
                self.holidays = true;
            }
            Kind::Quick => self.dock = defaults.dock,
            Kind::Paper => self.news = defaults.news,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Panel {
    #[default]
    Closed,
    Settings(Kind),
    Events(Date),
    Choose,
    Regions,
    Sources,
    Article(usize, usize),
    Markets,
    Scores,
    Club,
    Header,
    Colour(Kind, bool),
    Source(usize),
    Refresh,
}

#[derive(Default)]
pub struct Widgets {
    prefs: Preferences,
    edit: bool,
    grabbed: Option<Kind>,
    grab_origin: Option<(Rect, f32, f32)>,
    moving_pin: Option<usize>,
    toolbar_scroll: f32,
    toolbar_view: Option<(Rect, f32)>,
    apps: crate::desktop::AppNames,
    choices: Option<Box<dock::Choices>>,
    first_choice: Option<String>,
    all_apps: bool,
    panel: Panel,
    input: String,
    month: Option<Date>,
    calendar_today: Option<Date>,
    calendar_wheel: f32,
    selected: Option<Date>,
    holiday_dates: [BTreeMap<String, String>; 3],
    viewport: Option<Rect>,
    viewport_size: (f32, f32),
    stack_scroll: f32,
    pan_remainder: (f32, f32),
    panel_scroll: usize,
    page_rows: usize,
    settings_scroll: Option<(Kind, usize)>,
    agenda_scroll: usize,
    agenda_view: Option<(Rect, usize)>,
    dock_scroll: usize,
    dock_visible: f32,
    dock_panning: bool,
    news: paper::Edition,
    web: paper::Web,
    edition_loader: Option<paper::Loader>,
}

impl Widgets {
    pub fn set_suppressed(&mut self, hides: impl Fn(&str) -> bool) {
        for kind in Kind::ALL {
            self.prefs.item_mut(kind).suppressed = hides(kind.id());
        }
    }
    pub fn agenda(&self) -> &BTreeMap<String, Vec<String>> {
        &self.prefs.agenda
    }

    pub fn set_agenda(&mut self, agenda: &BTreeMap<String, Vec<String>>) {
        self.prefs.agenda.clone_from(agenda);
    }

    pub fn save(&self) -> Value {
        serde_json::json!(self.prefs)
    }

    pub fn restore(&mut self, value: &Value) {
        let mut saved = value.clone();
        let defaults = Preferences::default();
        for kind in Kind::ALL {
            if let Some(item) = saved.get_mut(kind.id()).and_then(Value::as_object_mut) {
                let missing = defaults.item(kind);
                item.entry("opacity")
                    .or_insert(Value::from(missing.opacity));
                item.entry("accent").or_insert(Value::from(missing.accent));
            }
        }
        if let Ok(mut prefs) = serde_json::from_value::<Preferences>(saved) {
            for kind in Kind::ALL {
                let item = prefs.item_mut(kind);
                item.scale = item.scale.clamp(65, 135);
                item.theme = item.theme.min(2);
                item.style = item.style.min(if kind == Kind::Calendar { 1 } else { 2 });
                item.opacity = item.opacity.min(100);
                item.shadow = item.shadow.map(|x| x.min(140));
                item.text_only &= kind == Kind::Clock;
            }
            prefs.region = prefs.region.min(2);
            prefs.date_format = prefs.date_format.min(4);
            prefs.dock.validate();
            prefs.news.validate();
            self.prefs = prefs;
            self.choices = None;
            self.seed_pins();
        }
    }

    pub fn editing(&self) -> bool {
        self.edit
    }

    pub fn active(&self) -> bool {
        self.edit || self.panel != Panel::Closed
    }

    pub fn typing(&self) -> bool {
        matches!(
            self.panel,
            Panel::Events(_)
                | Panel::Choose
                | Panel::Header
                | Panel::Club
                | Panel::Colour(..)
                | Panel::Source(_)
        )
    }

    pub fn at(&self, x: f32, y: f32, width: f32, height: f32) -> Option<&'static str> {
        if self.panel != Panel::Closed {
            return None;
        }
        let layout = Layout::new(self, width, height, self.stack_scroll);
        self.draw_order(width)
            .into_iter()
            .rev()
            .find(|&kind| {
                self.prefs.item(kind).visible() && layout.bounds[kind as usize].contains(x, y)
            })
            .map(Kind::id)
    }

    pub fn draw(
        &mut self,
        view: &mut View,
        settings: &Settings,
        now: &LocalTime,
        windows: &[Window],
    ) {
        self.viewport_size = (view.width, view.height);
        let layout = Layout::new(self, view.width, view.height, self.stack_scroll);
        let before_widgets = view.hits.len();
        self.agenda_view = None;
        if !self.edit {
            self.toolbar_view = None;
        }
        self.stack_scroll = self.stack_scroll.clamp(0., layout.scroll_limit);
        let theme = settings.text("theme");
        for kind in self.draw_order(view.width) {
            let item = self.prefs.item(kind);
            let bounds = layout.bounds[kind as usize];
            if !item.visible() {
                continue;
            }
            if bounds.y >= view.height || bounds.y + bounds.height <= 0. {
                continue;
            }
            let id = kind.id();
            // The desktop host needs the edit handles in its window region,
            // including when motion is disabled or this widget is held still.
            let prefix = if self.edit { "widget:edit:" } else { "widget:" };
            view.layer(format!("{prefix}{id}"), expand(bounds, WIDGET_PADDING));
            if self.edit && self.grabbed != Some(kind) && view.motion {
                let reverse = matches!(kind, Kind::Calendar | Kind::Paper);
                view.effect(Effect::Jiggle { reverse });
            }
            let previous = (view.ink, view.dim, view.accent, view.base);
            match item.theme {
                1 => (view.ink, view.dim, view.base) = (0x17181c, 0x45454c, 0xfaf9f6),
                2 => (view.ink, view.dim, view.base) = (0xfdfdff, 0xe0e1e3, 0x151519),
                _ => {}
            }
            if item.custom {
                view.ink = item.ink & 0xffffff;
                view.dim = view.ink;
            }
            view.accent = item.accent.unwrap_or(view.accent) & 0xffffff;
            let opacity = item.opacity(settings, kind);
            let radius = item.radius(kind, theme);
            let shadow = item
                .shadow
                .map(i32::from)
                .unwrap_or_else(|| settings.pane_shadow());
            if opacity > 0. {
                view.widget_glass(
                    bounds,
                    radius,
                    opacity,
                    shadow.clamp(0, 140) as f32 / 100.,
                    item.theme != 0,
                );
            }
            let hit_start = view.hits.len();
            let cursor = view.cursor;
            if self.edit || self.panel != Panel::Closed {
                view.cursor = (f32::NEG_INFINITY, f32::NEG_INFINITY);
            }
            view.hit(bounds, format!("wd:move:{id}"));
            match kind {
                Kind::Clock => self.draw_clock(view, bounds, now),
                Kind::Calendar => self.draw_calendar(view, bounds, now, settings.enabled("monday")),
                Kind::Quick => self.draw_dock(view, bounds, windows),
                Kind::Paper => self.draw_news(view, bounds, opacity, &layout.sheet),
            }
            view.cursor = cursor;
            if self.edit {
                view.hits.truncate(hit_start);
                view.hit(bounds, format!("wd:move:{id}"));
                self.edit_handles(view, kind, bounds, radius, previous.2);
            }
            (view.ink, view.dim, view.accent, view.base) = previous;
        }
        // Dialogs and edit controls stay interactive above the desktop layer.
        view.desktop_layers = view.layers.len();
        if self.edit {
            self.edit_toolbar(view);
        }
        if self.panel != Panel::Closed {
            view.hits.truncate(before_widgets);
            self.draw_panel(view, settings, windows);
        } else if view.collect_access && !self.edit {
            for hit in &view.hits[before_widgets..] {
                if let Some(name) = input::control_label(&hit.action) {
                    view.labels.insert(hit.action.clone(), name.to_owned());
                }
            }
        }
    }

    fn open(&mut self, panel: Panel) {
        self.news.invalidate_links();
        if matches!(self.panel, Panel::Source(_)) && self.panel != panel {
            self.leave_source();
        }
        if let Panel::Settings(kind) = self.panel {
            self.settings_scroll = Some((kind, self.panel_scroll));
        }
        if panel == Panel::Closed {
            self.settings_scroll = None;
        }
        self.panel = panel;
        self.page_rows = 1;
        self.choices = None;
        self.first_choice = None;
        self.edit = false;
        self.grabbed = None;
        self.grab_origin = None;
        self.moving_pin = None;
        self.input.clear();
        self.panel_scroll = self
            .settings_scroll
            .filter(|(kind, _)| panel == Panel::Settings(*kind))
            .map_or(0, |(_, offset)| offset);
        if panel == Panel::Header {
            self.input.clone_from(&self.prefs.news.header);
        }
        self.calendar_wheel = 0.;
    }

    pub fn command(&mut self, action: &str) {
        let Some(action) = action.strip_prefix("wd:") else {
            return;
        };
        let (verb, arg) = action.split_once(':').unwrap_or((action, ""));
        match verb {
            "done" | "close" | "backdrop" => self.open(Panel::Closed),
            "release" => {
                self.dock_panning = false;
                self.pan_remainder.1 = 0.;
                self.grabbed = None;
                self.grab_origin = None;
                self.moving_pin = None;
            }
            "edit" => {
                self.open(Panel::Closed);
                self.edit = true;
            }
            "snap" if self.edit => self.prefs.snap_to_grid = !self.prefs.snap_to_grid,
            "arrange" => {
                for kind in Kind::ALL {
                    self.prefs.item_mut(kind).placement = None;
                }
                self.stack_scroll = 0.;
            }
            "remove" | "restore" | "settings" | "reset" => {
                let Some(kind) = Kind::parse(arg) else { return };
                if kind == Kind::Paper && matches!(verb, "remove" | "reset") {
                    self.cancel_edition();
                    self.cancel_refresh();
                } else if kind == Kind::Calendar && verb == "remove" {
                    self.cancel_refresh();
                }
                match verb {
                    "settings" => self.open(Panel::Settings(kind)),
                    "reset" => {
                        self.prefs.reset(kind);
                        if kind == Kind::Quick {
                            self.initialise_dock(glass_platform::guardian::supervised_desktop());
                            self.reset_dock_scroll();
                        }
                    }
                    _ => {
                        self.prefs.item_mut(kind).hidden = verb == "remove";
                        self.open(Panel::Closed);
                        self.edit = true;
                    }
                }
            }
            "option" => self.change_option(arg),
            "colour" => {
                if let Panel::Settings(kind) = self.panel {
                    let ink = arg == "ink";
                    let item = self.prefs.item(kind);
                    let initial = if ink { Some(item.ink) } else { item.accent };
                    self.open(Panel::Colour(kind, ink));
                    if let Some(rgb) = initial {
                        self.input = format!("{rgb:06X}");
                    }
                }
            }
            "swatch" => {
                if matches!(self.panel, Panel::Colour(..)) {
                    self.input = arg.to_owned();
                    self.key('\r');
                }
            }
            "header" => self.open(Panel::Header),
            "regions" if self.panel == Panel::Settings(Kind::Calendar) => self.open(Panel::Regions),
            "region" if self.panel == Panel::Regions => {
                if let Ok(index) = arg.parse::<u8>()
                    && index < 3
                {
                    self.prefs.region = index;
                    self.agenda_scroll = 0;
                    self.open(Panel::Settings(Kind::Calendar));
                }
            }
            "choose" => self.open(Panel::Choose),
            "clearSearch" if self.panel == Panel::Choose => {
                self.input.clear();
                self.first_choice = None;
                self.panel_scroll = 0;
            }
            "catalog" => {
                self.all_apps = arg == "all";
                self.first_choice = None;
                self.panel_scroll = 0;
            }
            "add" if !arg.is_empty() && arg.chars().count() <= 128 => {
                if self.apps.position(arg).is_some()
                    && !self
                        .prefs
                        .dock
                        .pins
                        .iter()
                        .any(|pin| pin.eq_ignore_ascii_case(arg))
                {
                    self.prefs.dock.toggle(arg);
                }
                self.reset_dock_scroll();
            }
            "shift" => self.shift_pin(arg),
            "pin" if !arg.is_empty() && arg.chars().count() <= 128 => {
                self.prefs.dock.toggle(arg);
                self.reset_dock_scroll();
            }
            "today" => {
                self.calendar_wheel = 0.;
                self.selected = None;
                self.month = None;
                self.agenda_scroll = 0;
            }
            "month" | "date" | "events" => {
                let Some(date) = Date::parse(arg) else { return };
                match verb {
                    "month" => {
                        self.calendar_wheel = 0.;
                        self.month = Some(date);
                        self.agenda_scroll = 0;
                    }
                    "date" => self.selected = Some(date),
                    _ => self.open(Panel::Events(date)),
                }
            }
            "submit" => self.key('\r'),
            "delete" => {
                if let Panel::Events(date) = self.panel
                    && let Ok(index) = arg.parse::<usize>()
                    && let Some(items) = self.prefs.agenda.get_mut(&date.key())
                    && index < items.len()
                {
                    items.remove(index);
                    if items.is_empty() {
                        self.prefs.agenda.remove(&date.key());
                    }
                    self.panel_scroll = 0;
                }
            }
            "news" => self.news_command(arg),
            _ => {}
        }
    }

    pub fn key(&mut self, ch: char) {
        if self.loading_source() {
            return;
        }
        if self.editing_feed_url() {
            self.feed_key(ch);
            return;
        }
        if !self.typing() {
            return;
        }
        match ch {
            '\u{8}' => {
                let _ = self.input.pop();
            }
            '\r' | '\n' => match self.panel {
                Panel::Events(date) if !self.input.trim().is_empty() => {
                    let items = self.prefs.agenda.entry(date.key()).or_default();
                    items.push(self.input.trim().to_owned());
                    self.input.clear();
                }
                Panel::Club => self.save_club(),
                Panel::Header => {
                    self.prefs.news.header = self.input.trim().to_owned();
                    self.open(Panel::Settings(Kind::Paper));
                }
                Panel::Colour(kind, ink) => {
                    let value = self.input.trim().trim_start_matches('#');
                    let item = self.prefs.item_mut(kind);
                    if value.is_empty() && !ink {
                        item.accent = None;
                    } else if value.len() == 6
                        && let Ok(rgb) = u32::from_str_radix(value, 16)
                    {
                        if ink {
                            item.ink = rgb
                        } else {
                            item.accent = Some(rgb)
                        }
                    } else {
                        return;
                    }
                    self.open(Panel::Settings(kind));
                }
                Panel::Source(index) => self.feed_enter(index),
                Panel::Choose => {
                    if let Some(name) = self.first_choice.take() {
                        self.prefs.dock.toggle(&name);
                        self.reset_dock_scroll();
                    }
                }
                _ => {}
            },
            c if !c.is_control() && self.input.chars().count() < self.field_limit() => {
                self.input.push(c)
            }
            _ => {}
        }
        self.first_choice = None;
        if !matches!(self.panel, Panel::Settings(_)) {
            self.panel_scroll = 0;
        }
    }

    pub fn grab(&mut self, action: &str) {
        if !self.edit {
            return;
        }
        let Some(("wd:move" | "wd:resize", id)) = action.rsplit_once(':') else {
            return;
        };
        let Some(kind) = Kind::parse(id) else { return };
        if self.prefs.item(kind).visible() {
            self.grabbed = Some(kind);
            self.grab_origin = None;
        }
    }

    pub fn drag(&mut self, action: &str, dx: f32, dy: f32, width: f32, height: f32) {
        if !self.edit
            || ![dx, dy, width, height].into_iter().all(f32::is_finite)
            || width <= 0.
            || height <= 0.
            || (dx == 0. && dy == 0.)
        {
            return;
        }
        if self.grabbed.is_none() {
            self.grab(action);
        }
        let Some(kind) = self.grabbed else { return };
        let resize = action.starts_with("wd:resize:");
        let stacked = self.stacked(kind, width) && resize;
        if self.grab_origin.is_none() {
            let layout = Layout::new(self, width, height, self.stack_scroll);
            let mut initial = layout.bounds[kind as usize];
            if kind == Kind::Paper {
                initial.height = layout.paper_cap;
            }
            self.grab_origin = Some((initial, 0., 0.));
        }
        // Accumulate raw pointer movement. Never feed a snapped or clamped
        // position into the next frame, even after dragging beyond the edge.
        let Some((origin, x, y)) = &mut self.grab_origin else {
            return;
        };
        *x += dx;
        *y += dy;
        let mut r = *origin;
        let align = |value| {
            if self.prefs.snap_to_grid {
                layout::snap(value)
            } else {
                value
            }
        };
        if resize {
            r.width = align(r.x + r.width + *x) - r.x;
            r.height = align(r.y + r.height + *y) - r.y;
            if !stacked {
                r.width = r.width.min(width - r.x - EDGE);
                if kind != Kind::Paper {
                    r.height = r.height.min(height - r.y - EDGE);
                }
            }
        } else {
            r.x = align(r.x + *x);
            r.y = align(r.y + *y);
        }
        let mut rect = layout::constrain(kind, r, Rect::new(0., 0., width, height));
        if kind == Kind::Paper && !stacked {
            let visible = self.sheet(rect).height;
            rect.y = r.y.clamp(EDGE, (height - visible - EDGE).max(EDGE));
        }
        self.prefs.item_mut(kind).placement = Some(Placement::capture(
            rect,
            width,
            height,
            self.narrow(width) && !stacked,
        ));
    }

    pub fn scroll(&mut self, delta: f32, x: f32, y: f32, width: f32, height: f32) {
        if !delta.is_finite() || delta == 0. {
            return;
        }
        let step = -delta.signum() as isize;
        if let Some((toolbar, limit)) = self.toolbar_view
            && self.edit
            && toolbar.contains(x, y)
        {
            self.toolbar_scroll = (self.toolbar_scroll - 85. * delta).clamp(0., limit);
            return;
        }
        if self.panel != Panel::Closed {
            self.panel_scroll = self.panel_scroll.saturating_add_signed(step);
            return;
        }
        let hit = self.at(x, y, width, height);
        let layout = Layout::new(self, width, height, self.stack_scroll);
        if !self.edit {
            let consumed = match hit {
                Some("quick") => self.scroll_dock(layout.bounds[Kind::Quick as usize], -delta),
                Some("paper") => self.news.scroll(delta, x, y),
                Some("calendar") if self.prefs.calendar.style == 0 => {
                    // Leave a route to scroll a narrow stack even if a large calendar fills it.
                    let calendar = layout.bounds[Kind::Calendar as usize];
                    (!self.narrow(width) || y < calendar.y + 52.) && self.scroll_month(delta)
                }
                Some("calendar") => self.scroll_agenda(step, x, y),
                _ => false,
            };
            if consumed {
                return;
            }
        }
        if self.narrow(width) {
            self.stack_scroll = (self.stack_scroll - delta * 55.).clamp(0., layout.scroll_limit);
        }
    }
}

fn expand(rect: Rect, pad: f32) -> Rect {
    Rect::new(
        rect.x - pad,
        rect.y - pad,
        rect.width + 2. * pad,
        rect.height + 2. * pad,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_desktop_content_and_its_children_go_behind_applications() {
        let mut widgets = Widgets::default();
        let mut v = View::new(2560., 1440., (-1., -1.), false);
        let now = LocalTime {
            year: 2026,
            month: 12,
            day: 27,
            ..Default::default()
        };
        let cfg = Settings::default();
        widgets.draw(&mut v, &cfg, &now, &[]);
        assert_eq!(v.desktop_layers, v.layers.len());
        for id in ["clock", "calendar", "quick", "paper"] {
            assert!(v.layers.iter().any(|l| l.key == format!("widget:{id}")));
        }
        widgets.command("wd:settings:clock");
        v.reset(2560., 1440., (-1., -1.), false);
        widgets.draw(&mut v, &cfg, &now, &[]);
        let (desktop, interface) = v.layers.split_at(v.desktop_layers);
        assert!(desktop.iter().any(|l| l.key == "widget:clock"));
        assert!(interface.iter().any(|l| l.key.starts_with("panel:")));
    }

    #[test]
    fn ranges_report_the_shown_widget_and_preserve_an_explicit_shadow() {
        let mut widgets = Widgets::default();
        assert_eq!(widgets.range_value("opacity"), None);
        widgets.command("wd:settings:quick");
        assert_eq!(widgets.range_value("size"), Some((18, 66, 37)));
        assert_eq!(widgets.range_value("zoom"), Some((100, 175, 144)));
        assert_eq!(widgets.range_value("scale"), None);
        assert_eq!(widgets.range_value("shadow:35"), Some((0, 140, 35)));
        widgets.command("wd:option:shadow:35");
        assert_eq!(widgets.range_value("shadow:35"), Some((0, 140, 36)));
        assert_eq!(widgets.range_value("unknown"), None);
        widgets.command("wd:settings:clock");
        assert_eq!(widgets.range_value("size"), None);
        assert_eq!(widgets.range_value("scale"), Some((65, 135, 100)));
        assert_eq!(widgets.range_value("opacity"), Some((0, 100, 62)));
    }

    #[test]
    fn direct_choices_validate_the_active_widget_and_return_to_its_scroll_position() {
        let mut widgets = Widgets::default();
        widgets.command("wd:settings:clock");
        widgets.command("wd:option:format:0");
        widgets.command("wd:option:date:4");
        assert!(widgets.prefs.twelve_hour);
        assert_eq!(widgets.prefs.date_format, 4);
        widgets.command("wd:settings:calendar");
        widgets.command("wd:option:date:1");
        widgets.command("wd:option:style:1");
        widgets.command("wd:option:style:2");
        assert_eq!(widgets.prefs.date_format, 4);
        assert_eq!(widgets.prefs.calendar.style, 1);
        widgets.panel_scroll = 3;
        widgets.command("wd:regions");
        widgets.command("wd:region:3");
        assert!(widgets.panel == Panel::Regions);
        widgets.command("wd:region:2");
        assert!(widgets.panel == Panel::Settings(Kind::Calendar));
        assert_eq!(widgets.prefs.region, 2);
        assert_eq!(widgets.panel_scroll, 3);
        widgets.command("wd:close");
        widgets.command("wd:settings:calendar");
        assert_eq!(widgets.panel_scroll, 0);
    }

    #[test]
    fn game_suppression_does_not_modify_saved_layout_or_reveal_removed_widgets() {
        let mut widgets = Widgets::default();
        widgets.prefs.calendar.hidden = true;
        let before = widgets.save();
        widgets.set_suppressed(|_| true);
        assert!(widgets.at(150., 120., 1920., 1080.).is_none());
        assert_eq!(widgets.save(), before);
        widgets.set_suppressed(|_| false);
        assert_eq!(widgets.at(150., 120., 1920., 1080.), Some("clock"));
        assert!(!widgets.prefs.calendar.visible());
        assert_eq!(widgets.save(), before);
    }

    #[test]
    fn wheel_uses_the_visible_month_and_accumulates_partial_notches() {
        let mut w = Widgets::default();
        let now = LocalTime {
            year: 2026,
            month: 12,
            day: 29,
            ..Default::default()
        };
        let mut view = View::new(1920., 1080., (-1., -1.), false);
        w.draw(&mut view, &Settings::default(), &now, &[]);
        let header = view
            .hits
            .iter()
            .find(|h| h.action == "wd:today")
            .unwrap()
            .rect;
        let wheel =
            |w: &mut Widgets, delta| w.scroll(delta, header.x + 4., header.y + 4., 1920., 1080.);
        wheel(&mut w, -0.5);
        assert!(w.month.is_none());
        wheel(&mut w, -0.5);
        assert_eq!(w.month, Date::parse("2027-01-01"));
        wheel(&mut w, 2.);
        assert_eq!(w.month, Date::parse("2026-11-01"));
        w.command("wd:today");
        w.command("wd:edit");
        wheel(&mut w, -1.);
        assert!(w.month.is_none());
    }

    #[test]
    fn narrow_agenda_scrolls_marked_days_before_the_desktop() {
        let mut widgets = Widgets::default();
        widgets.prefs.calendar.style = 1;
        for day in 1..=28 {
            widgets
                .prefs
                .agenda
                .insert(format!("2028-02-{day:02}"), vec!["Entry".into()]);
        }
        let now = LocalTime {
            year: 2028,
            month: 2,
            day: 1,
            ..Default::default()
        };
        let mut view = View::new(390., 500., (-1., -1.), false);
        widgets.draw(&mut view, &Settings::default(), &now, &[]);
        let (body, limit) = widgets.agenda_view.unwrap();
        let (x, y) = (body.x + 1., body.y + 1.);
        widgets.scroll(-1., x, y, 390., 500.);
        assert_eq!(widgets.agenda_scroll, 1);
        assert_eq!(widgets.stack_scroll, 0.);
        widgets.agenda_scroll = limit;
        widgets.scroll(-1., x, y, 390., 500.);
        assert_eq!(widgets.stack_scroll, 55.);
    }

    #[test]
    fn edit_toolbar_moves_clear_of_upper_right_widget_controls() {
        let mut app = Widgets::default();
        let mut view = View::new(1280., 800., (-1., -1.), false);
        view.hit(Rect::new(1230., 16., 30., 30.), "wd:settings:paper");
        app.edit_toolbar(&mut view);
        let toolbar = app.toolbar_view.unwrap().0;
        assert!(!toolbar.contains(1245., 31.));
        assert!(view.hits.iter().any(|hit| hit.action == "wd:done"));
    }

    #[test]
    fn grid_toggle_is_accessible_persistent_and_off_for_existing_layouts() {
        let mut w = Widgets::default();
        w.command("wd:edit");
        for enabled in [false, true] {
            let mut view = View::new(390., 844., (-1., -1.), false);
            view.collect_access = true;
            w.edit_toolbar(&mut view);
            assert_eq!(view.checked["wd:snap"], enabled);
            assert!(view.hits.iter().any(|hit| hit.action == "wd:snap"));
            let mut saved = w.save();
            let mut restored = Widgets::default();
            restored.restore(&saved);
            assert_eq!(restored.prefs.snap_to_grid, enabled);
            saved.as_object_mut().unwrap().remove("snapToGrid");
            restored.restore(&saved);
            assert!(!restored.prefs.snap_to_grid);
            w.command("wd:snap");
        }
        assert!(!w.prefs.snap_to_grid);
    }

    #[test]
    fn calendar_and_news_layouts_keep_the_same_theme_corners_in_edit_mode() {
        let mut w = Widgets::default();
        let mut cfg = Settings::default();
        cfg.set_text("theme", "Minimalist");
        for (calendar, news) in [(0, 0), (1, 1), (1, 2)] {
            w.prefs.calendar.style = calendar;
            w.prefs.paper.style = news;
            w.command("wd:edit");
            let mut view = View::new(1920., 1080., (-1., -1.), false);
            w.draw(&mut view, &cfg, &LocalTime::default(), &[]);
            for key in ["widget:edit:calendar", "widget:edit:paper"] {
                let layer = view.layers.iter().find(|l| l.key == key).unwrap();
                assert_eq!(layer.radius, 7., "{key}");
            }
        }
        w.prefs.paper.theme = 1;
        assert_eq!(w.prefs.paper.radius(Kind::Paper, "Minimalist"), 26.);
        w.prefs.quick.style = 2;
        assert_eq!(w.prefs.quick.radius(Kind::Quick, "Minimalist"), 4.);
    }

    #[test]
    fn edit_handles_share_their_widget_layer_even_without_motion() {
        let mut w = Widgets::default();
        w.command("wd:edit");
        for motion in [false, true] {
            let mut view = View::new(1920., 1080., (-1., -1.), motion);
            w.draw(&mut view, &Settings::default(), &LocalTime::default(), &[]);
            assert_eq!(view.desktop_layers, Kind::ALL.len());
            for layer in &view.layers[..view.desktop_layers] {
                assert!(layer.key.starts_with("widget:edit:"));
                assert_eq!(matches!(layer.effect, Effect::Jiggle { .. }), motion);
            }
        }
    }

    #[test]
    fn corner_buttons_stay_on_screen_at_both_ends_of_the_tilt() {
        let mut w = Widgets::default();
        w.command("wd:edit");
        for body in [
            Rect::new(8., 8., 420., 76.),
            Rect::new(1282., 252., 630., 820.),
        ] {
            let mut view = View::new(1920., 1080., (-1., -1.), true);
            view.layer("widget:edit:paper", expand(body, WIDGET_PADDING));
            w.edit_handles(&mut view, Kind::Paper, body, 26., 0);
            assert_eq!(view.hits.len(), 3);
            let cx = body.x + body.width * 0.5;
            let cy = body.y + body.height * 0.5;
            for hit in &view.hits {
                let dx = hit.rect.x + 15. - cx;
                let dy = hit.rect.y + 15. - cy;
                for tilt in [-glass_ui::view::WIDGET_TILT, glass_ui::view::WIDGET_TILT] {
                    let (sin, cos) = tilt.to_radians().sin_cos();
                    let x = cx + dx * cos - dy * sin;
                    let y = cy + dx * sin + dy * cos;
                    assert!((15.0..=view.width - 15.).contains(&x));
                    assert!((15.0..=view.height - 15.).contains(&y));
                }
            }
        }
    }

    #[test]
    fn drag_requires_edit_and_recovers_from_off_screen_motion() {
        let mut widgets = Widgets::default();
        let drag = |w: &mut Widgets| w.drag("wd:move:clock", -4000., -4000., 1600., 900.);
        drag(&mut widgets);
        assert!(widgets.prefs.clock.placement.is_none());
        widgets.command("wd:edit");
        drag(&mut widgets);
        assert_eq!(widgets.at(9., 9., 1600., 900.), Some("clock"));
        widgets.command("wd:remove:clock");
        assert_eq!(widgets.at(9., 9., 1600., 900.), None);
        widgets.command("wd:restore:clock");
        assert_eq!(widgets.at(9., 9., 1600., 900.), Some("clock"));
        widgets.command("wd:arrange");
        assert!(widgets.prefs.clock.placement.is_none());
    }

    #[test]
    fn grabbing_stops_jiggle_and_keeps_the_original_pointer_offset_at_edges() {
        let mut widgets = Widgets::default();
        widgets.command("wd:edit");
        widgets.grab("wd:move:clock");
        assert_eq!(widgets.grabbed, Some(Kind::Clock));
        widgets.drag("wd:move:clock", -800., 0., 1600., 900.);
        widgets.drag("wd:move:clock", 200., 0., 1600., 900.);
        assert_eq!(widgets.at(9., 90., 1600., 900.), Some("clock"));
        widgets.command("wd:release");
        assert!(widgets.grabbed.is_none());
    }

    #[test]
    fn slider_and_colour_changes_are_scoped_to_the_selected_widget() {
        let mut widgets = Widgets::default();
        widgets.command("wd:settings:clock");
        let slider = glass_ui::view::Hit {
            rect: Rect::new(50., 20., 100., 25.),
            action: "wd:range:shadow:65".into(),
        };
        widgets.adjust(&slider, 100.);
        assert_eq!(widgets.prefs.clock.shadow, Some(70));
        widgets.adjust(&slider, 300.);
        assert_eq!(widgets.prefs.clock.shadow, Some(140));
        widgets.command("wd:colour:accent");
        widgets.command("wd:swatch:ABCDEF");
        assert_eq!(widgets.prefs.clock.accent, Some(0xabcdef));
        assert!(widgets.prefs.calendar.shadow.is_none());
        widgets.command("wd:option:inherit");
        assert!(widgets.prefs.clock.shadow.is_none());
    }

    #[test]
    fn persistent_state_excludes_transient_panels() {
        let mut widgets = Widgets::default();
        widgets.command("wd:events:2028-02-29");
        for ch in " meeting \r".chars() {
            widgets.key(ch);
        }
        let value = widgets.save();
        let mut restored = Widgets::default();
        restored.restore(&value);
        assert!(!restored.active());
        assert_eq!(restored.prefs.agenda["2028-02-29"], ["meeting"]);
        restored.command("wd:events:2028-02-29");
        restored.command("wd:delete:0");
        assert!(restored.prefs.agenda.is_empty());
    }
}
