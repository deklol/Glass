mod launcher;
pub mod memory;
mod metrics;
mod player;
pub(crate) mod start_icon;
pub(crate) mod themes;

use launcher::launcher;
use metrics::Status;
pub(crate) use player::AudioPulse;
use player::Pill;

use crate::desktop::{Desktop, Pins};
use crate::settings::Overflow;
use glass_platform::sources::{LocalTime, Track, Window};
use glass_ui::{
    motion::{BarEdge, Wave},
    view::{Effect, Rect, View},
};
use std::hash::{DefaultHasher, Hash, Hasher};

pub fn network_rate(value: u64, bits: bool) -> String {
    if bits {
        let mbps = value as f64 / 125_000.;
        return if mbps >= 1000. {
            format!("{:.1} Gbps", mbps / 1000.)
        } else if mbps >= 1. {
            format!("{mbps:.1} Mbps")
        } else {
            format!("{:.0} Kbps", mbps * 1000.)
        };
    }
    rate(value)
}

pub fn rate(value: u64) -> String {
    if value >= 1 << 20 {
        format!("{:.1} MB/s", value as f64 / 1_048_576.)
    } else {
        format!("{:.0} KB/s", value as f64 / 1024.)
    }
}

pub fn clock(t: &LocalTime, format: &str) -> String {
    let hour = (t.hour + 11) % 12 + 1;
    let period = if t.hour < 12 { "AM" } else { "PM" };
    match format {
        "24 h" => format!("{:02}:{:02}", t.hour, t.minute),
        "24 h seconds" => format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second),
        "12 h seconds" => format!("{hour}:{:02}:{:02} {period}", t.minute, t.second),
        _ => format!("{hour}:{:02} {period}", t.minute),
    }
}

pub(crate) fn status_date(t: &LocalTime, format: &str) -> [String; 2] {
    use crate::widgets::calendar::{DAYS, Date};
    if format == "Hidden" {
        return Default::default();
    }
    let Some(date) = Date::new(t.year, t.month, t.day) else {
        return ["—".into(), String::new()];
    };
    let Date { day, month, year } = date;
    let label = match format {
        "DD/MM/YYYY" => format!("{day:02}/{month:02}/{year:04}"),
        "MM/DD/YYYY" => format!("{month:02}/{day:02}/{year:04}"),
        "YYYY-MM-DD" => date.key(),
        "Short" => format!(
            "{} {day} {}",
            &DAYS[date.weekday()][..3],
            &date.month_name()[..3]
        ),
        _ => {
            let suffix = match day {
                1 | 21 | 31 => "st",
                2 | 22 => "nd",
                3 | 23 => "rd",
                _ => "th",
            };
            return [
                format!("{} {day}{suffix}", DAYS[date.weekday()]),
                format!("{} {year}", date.month_name()),
            ];
        }
    };
    [label, String::new()]
}

pub(crate) fn screen_filter(cfg: &crate::settings::Settings) -> Option<bool> {
    let second = cfg.text("role") == "Second screen";
    (cfg.enabled("both")
        && match cfg.text("screenMode") {
            "Only its own" => true,
            "All on main" => second,
            _ => false,
        })
    .then_some(second)
}

#[derive(Clone, Copy)]
enum Scope {
    All,
    Role(bool),
    Display(isize),
}

impl Scope {
    fn for_bar(cfg: &crate::settings::Settings, display: Option<glass_platform::Display>) -> Self {
        let Some(display) = display else {
            return screen_filter(cfg).map_or(Self::All, Self::Role);
        };
        if cfg.multiple_bars() && cfg.local_windows(display) {
            Self::Display(display.id)
        } else {
            Self::All
        }
    }

    fn includes(self, role: Option<bool>, id: Option<isize>) -> bool {
        match self {
            Self::All => true,
            Self::Role(second) => role.is_none_or(|value| second == value),
            Self::Display(display) => id.is_none_or(|value| display == value),
        }
    }
}

pub(crate) fn preview_group<'a>(
    d: &Desktop,
    windows: &'a [Window],
    source: &'a Window,
) -> impl Iterator<Item = &'a Window> + Clone {
    let scope = Scope::for_bar(&d.cfg, d.display);
    let app = source
        .icon_name()
        .filter(|_| !d.cfg.enabled("separateWindows"));
    windows.iter().filter(move |w| {
        scope.includes(w.secondary, w.display)
            && app.map_or_else(|| w.same_target(source), |name| w.matches_app(name))
    })
}

fn launcher_items<'a>(
    pins: &'a crate::desktop::Pins,
    windows: &'a [glass_platform::sources::Window],
    apps: &crate::desktop::AppNames,
    scope: Scope,
    separate: bool,
) -> Vec<(isize, &'a str)> {
    let mut items = Vec::with_capacity(pins.bar.len() + windows.len());
    let visible = |w: &glass_platform::sources::Window| scope.includes(w.secondary, w.display);
    for name in &pins.bar {
        if items
            .iter()
            .any(|(_, app): &(isize, &str)| app.eq_ignore_ascii_case(name))
        {
            continue;
        }
        if let Some(w) = windows
            .iter()
            .filter(|w| visible(w) && w.matches_app(name))
            .min_by_key(|w| {
                if separate {
                    w.id
                } else {
                    isize::from(!w.foreground)
                }
            })
        {
            items.push((w.id, w.app.as_str()));
        } else if let Some(i) = apps.position(name) {
            items.push((-(i as isize) - 1, name.as_str()));
        } else if let Some(w) = windows.iter().find(|w| w.matches_app(name)) {
            // A live-only pin can still focus its window on the other screen.
            items.push((w.id, w.app.as_str()));
        }
    }
    let pinned = items.len();
    for w in windows {
        if !visible(w) {
            continue;
        }
        let Some(name) = w.icon_name() else {
            // Keep each caption-only window switchable by its own HWND.
            items.push((w.id, ""));
            continue;
        };
        if pins.hidden.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            continue;
        }
        if separate {
            if !items[..pinned].iter().any(|item| item.0 == w.id) {
                items.push((w.id, name));
            }
        } else if let Some(item) = items
            .iter_mut()
            .find(|(_, app)| app.eq_ignore_ascii_case(name))
        {
            if w.foreground {
                *item = (w.id, name);
            }
        } else {
            items.push((w.id, name));
        }
    }
    if separate {
        // Do not move an ungrouped icon when its window gains focus.
        items[pinned..].sort_unstable_by_key(|item| item.0);
    }
    items
}

fn audio_glow(
    d: &Desktop,
    v: &mut View,
    name: &str,
    radius: f32,
    voice: &glass_platform::discord::Snapshot,
) {
    if !v.motion || v.calm || !d.cfg.enabled("mediaPulse") {
        return;
    }
    let intensity = d.cfg.number("mediaPulseStrength") as f32 * 0.01;
    if intensity <= 0. {
        return;
    }
    let style = |color| {
        Some(glass_ui::view::MediaGlow {
            color,
            radius,
            intensity,
        })
    };
    match name {
        "pill" if media_visible(d) => v.media_glow = style(v.effects.glow.unwrap_or(v.accent)),
        "discord" if voice.connected && voice.in_voice && !voice.deafened => {
            v.discord_glow = style(crate::panels::discord::green(v));
        }
        _ => {}
    }
}

fn media_visible(d: &Desktop) -> bool {
    d.cfg.enabled("media") && !transient_pill(d)
}

fn transient_pill(d: &Desktop) -> bool {
    d.toast.is_some() || d.shot.is_some() || d.meter.is_some() || d.home.has_timer()
}

fn visible_track(d: &Desktop) -> Option<&Track> {
    d.track.as_ref().filter(|_| media_visible(d))
}

fn media_destination(enabled: bool, timer: bool) -> &'static str {
    if enabled && !timer { "player" } else { "home" }
}

fn revision(value: impl Hash) -> u64 {
    let mut hash = DefaultHasher::new();
    value.hash(&mut hash);
    hash.finish().max(1)
}

fn track_revision(t: &Track, controls: bool) -> u64 {
    // This key starts the entire face's entrance. Paint items and scrolling
    // labels already update independently when playback metadata changes.
    let source = if glass_platform::sources::is_spotify(&t.source) {
        "Spotify"
    } else {
        &t.source
    };
    revision(("player", source, controls, t.volume_only()))
}

fn launcher_inset(cfg: &crate::settings::Settings) -> f32 {
    let size = cfg.number("iconSize") as f32;
    let slot = (cfg.number("slot") as f32).max(size + 5.);
    let edge = size.min(cfg.number("size") as f32 - 6.);
    (cfg.number("padding") as f32 - (slot - edge) * 0.5).max(0.)
}

fn waiting_for_provider(d: &Desktop, id: &str) -> bool {
    match id {
        "chatgpt" => !d.codex_running,
        "discord" => d.cfg.enabled("discordLink") && !d.discord.snapshot().connected,
        _ => false,
    }
}

fn geometry(
    d: &Desktop,
    view: &View,
    primary: Option<bool>,
    launcher_count: usize,
    pill: &Pill,
    status: &Status,
    meters: &mut metrics::Meters,
) -> (Vec<(String, Rect)>, Overflow) {
    let cfg = &d.cfg;
    let num = |key| cfg.number(key) as f32;
    let pad = num("padding");
    let mut parts = Vec::new();
    let tray = d.tray_count();
    for id in cfg.visible_order(tray > 0) {
        if waiting_for_provider(d, id)
            || d.suppressed(id)
            || !cfg.visible_on(id, d.display, primary)
        {
            continue;
        }
        let w = match id {
            "apps" => launcher::length(cfg, launcher_count),
            "memory" | "cpu" | "disk" | "network" => meters.width(d, id, pad),
            "hardware" => d.monitor.pill_width(pad),
            _ if let Some(plugin) = crate::plugins::pill(id) => (plugin.width)(d, num("size"), pad),
            "pill" if themes::on_side(cfg, id) => player::side_length(d),
            "pill" => pill.width,
            "status" => status.width(false),
            "tray" => {
                let pitch = if d.devices.preview { 30. } else { 32. };
                2. * pad + 19. + tray.saturating_sub(1) as f32 * pitch
            }
            "wallpaper" => 30. + 2. * pad,
            "screen" => 23. + 2. * pad + glass_platform::text_width("0000:00", 13., false).ceil(),
            _ if let Some(custom) = cfg.custom_pill(id) => custom.width(pad),
            _ => crate::insights::pill_width(cfg, id),
        };
        let h = if id == "pill" && !cfg.enabled("equal") {
            num("pillHeight").max(if d.toast.is_some() { 62. } else { 0. })
        } else {
            num("size")
        };
        parts.push((id.to_owned(), cfg.fitted_width(d.display, id, w), h));
    }
    if themes::frosted_header(d) {
        let scale = cfg.display_scale(d.display) as f32 / 100.;
        let band = (46. * scale).round();
        let status_part = parts
            .iter()
            .position(|(name, ..)| name == "status")
            .map(|i| parts.remove(i));
        let (mut row, overflow) = fit(parts, cfg, view, status.width(true), d.display);
        row.insert(0, ("menubar".into(), Rect::new(0., 0., view.width, band)));
        if let Some((id, width, _)) = status_part {
            let factor = scale.min((view.width * 0.65) / width.max(1.));
            let w = (width * factor).ceil();
            let h = 38. * factor;
            row.insert(
                1,
                (id, Rect::new(view.width - w - 8., (band - h) * 0.5, w, h)),
            );
        }
        (row, overflow)
    } else if themes::split(cfg.text("theme")) {
        (
            themes::split_layout(&mut parts, cfg, view, d.display),
            Overflow::default(),
        )
    } else if themes::vertical(cfg) {
        (
            themes::side_layout(parts, cfg, view, d.display),
            Overflow::default(),
        )
    } else {
        let (rects, mut overflow) = fit(parts, cfg, view, status.width(true), d.display);
        // A temporary timer or toast does not measure the underlying player.
        if transient_pill(d) {
            overflow.omit("pill", 0.);
        }
        (rects, overflow)
    }
}

fn screen_time(d: &Desktop) -> String {
    let elapsed = d.startup.elapsed().as_secs();
    format!("{}:{:02}", elapsed / 60, elapsed % 60)
}

fn fit(
    mut parts: Vec<(String, f32, f32)>,
    cfg: &crate::settings::Settings,
    view: &View,
    compact_status: f32,
    display: Option<glass_platform::Display>,
) -> (Vec<(String, Rect)>, Overflow) {
    let (width, height) = (view.width, view.height);
    let num = |key| cfg.number(key) as f32;
    let gap = num("spacing");
    let avail = (width - 16.).max(1.);
    let target = cfg.display_scale(display) as f32 / 100.;
    let minimum = target.min(0.84);
    let total =
        |parts: &[(String, f32, f32)]| (parts.iter().map(|p| p.1 + gap).sum::<f32>() - gap).max(1.);
    // Keep portraits and the overflow circle intact. Only the text lane can shrink.
    let over = (total(&parts) - avail / target).max(0.);
    if let Some(voice) = parts.iter_mut().find(|p| p.0 == "discord")
        && voice.1 > 190.
    {
        let floor = (190. + 2. * num("padding")).min(voice.1);
        voice.1 = (voice.1 - over.min(crate::panels::discord::LABEL_SHRINK)).max(floor);
    }
    let mut omitted = Overflow::default();
    for id in crate::extensions::SLOTS.into_iter().rev().chain([
        "gmail",
        "github",
        "screen",
        "wallpaper",
        "ai",
        "chatgpt",
        "tray",
        "weather",
        "network",
        "disk",
        "memory",
        "cpu",
        "hardware",
    ]) {
        if total(&parts) * minimum <= avail {
            break;
        }
        if let Some(index) = parts.iter().position(|part| part.0 == id) {
            omitted.omit(id, parts.remove(index).1);
        }
    }
    if width < 840.
        && total(&parts) * minimum > avail
        && let Some(index) = parts.iter().position(|part| part.0 == "pill")
    {
        omitted.omit("pill", parts.remove(index).1);
    }
    if total(&parts) * minimum > avail {
        let narrow = width < 540.;
        if narrow && let Some(status) = parts.iter_mut().find(|p| p.0 == "status") {
            status.1 = compact_status;
        }
        let full = total(&parts);
        if let Some(apps) = parts.iter_mut().find(|p| p.0 == "apps") {
            let rest = full - apps.1;
            let limit = (avail / minimum - rest - 2.).floor().max(90.);
            if narrow {
                apps.1 += (24. - launcher_inset(cfg)).max(0.);
            }
            apps.1 = apps.1.min(limit);
        }
    }
    // Reduce loose icon spacing before scaling down
    // large docks. On very narrow displays keep the existing scroll path.
    let over = (total(&parts) - avail / target).max(0.);
    if over > 0.
        && matches!(cfg.text("theme"), "Frosted" | "Metro")
        && let Some((_, length, _)) = parts.iter_mut().find(|(id, ..)| id == "apps")
    {
        let floor = 2. * launcher_inset(cfg) + 4. * (num("iconSize") + 5.);
        *length -= over.min((*length - floor).max(0.));
    }
    let w = total(&parts);
    let zoom = target.min(avail / w);
    let h = parts.iter().map(|p| p.2).fold(0_f32, f32::max) * zoom;
    let top = cfg.text("position") == "Top";
    let reserved = if top {
        view.reserved.0
    } else {
        view.reserved.1
    };
    let inset = if reserved > 0. && cfg.enabled("reserve") && cfg.text("hide") == "Never" {
        // Explorer still owns this strip in a portable desktop trial.
        // Align the row to its centre without resizing icons or maximised apps.
        ((reserved - h) / 2.).max(0.)
    } else {
        num("edge") * zoom
    };
    let center = if top {
        inset + h / 2.
    } else {
        height - inset - h / 2.
    };
    let mut x = match cfg.display_align(display) {
        "Left" => 8.,
        "Right" => width - w * zoom - 8.,
        _ => (width - w * zoom) / 2.,
    };
    let rects = parts
        .into_iter()
        .map(|(name, width, height)| {
            let rect = Rect::new(x, center - height * zoom * 0.5, width * zoom, height * zoom);
            x += (width + gap) * zoom;
            (name, rect)
        })
        .collect();
    (rects, omitted)
}

/// Preserve the original coordinates as the closing destination. The panel
/// replaces its owner and moves each neighbour only as far as necessary.
fn make_room(
    bar: &[(String, Rect)],
    anchor: Rect,
    panel: Rect,
    gap: f32,
    width: f32,
) -> Vec<Option<Rect>> {
    let mut layout = Vec::with_capacity(bar.len());
    layout.extend(bar.iter().map(|(_, r)| Some(*r)));
    let Some(index) = bar.iter().position(|(_, r)| *r == anchor) else {
        return layout;
    };
    layout[index] = None;
    let mut left = panel.x;
    for slot in layout[..index].iter_mut().rev() {
        if let Some(r) = slot {
            r.x = r.x.min(left - gap - r.width);
            left = r.x;
            if r.x < 3. {
                *slot = None
            }
        }
    }
    let mut right = panel.x + panel.width;
    for slot in &mut layout[index + 1..] {
        if let Some(r) = slot {
            r.x = r.x.max(right + gap);
            right = r.x + r.width;
            if right > width - 3. {
                *slot = None
            }
        }
    }
    layout
}

fn taskbar_glass(cfg: &crate::settings::Settings, v: &mut View) {
    let top = cfg.text("position") == "Top";
    let height = if top { v.reserved.0 } else { v.reserved.1 };
    if height <= 0. || !cfg.enabled("stripEnabled") {
        return;
    }
    let blur = if v.blur.is_some() {
        cfg.number("stripBlur") as f32 * 0.26
    } else {
        0.
    };
    let alpha = cfg.number("stripTint") as f32 / 100.;
    if blur == 0. && alpha == 0. {
        return;
    }
    let color =
        u32::from_str_radix(cfg.text("stripColor").trim_start_matches('#'), 16).unwrap_or(v.base);
    let y = if top { 0. } else { v.height - height };
    let r = Rect::new(0., y, v.width, height);
    v.layer("taskbar-glass", r);
    v.rect(r, 0., color, alpha);
    if blur > 0.
        && alpha < 1.
        && let Some(layer) = v.layers.last_mut()
    {
        layer.backdrop = Some(glass_ui::view::Backdrop {
            bounds: Rect::new(0., 0., v.width, height),
            radius: 0.,
            deviation: blur,
            saturation: 1.08,
        });
    }
}

pub(crate) struct Frame<'a> {
    pub rects: Vec<(String, Rect)>,
    pub overflow: Overflow,
    apps: Vec<(isize, &'a str)>,
    sample_count: usize,
    primary: Option<bool>,
    inset: f32,
    status: Status,
    pill: Pill,
    meters: metrics::Meters,
    split: bool,
    frosted: bool,
    launcher_edge: BarEdge,
    menu_bottom: bool,
}

impl Frame<'_> {
    fn edge(&self, name: &str) -> BarEdge {
        if self.split && themes::upper(self.frosted, name) {
            if self.menu_bottom {
                BarEdge::Bottom
            } else {
                BarEdge::Top
            }
        } else {
            self.launcher_edge
        }
    }

    pub(crate) fn work_area(&self, d: &Desktop, v: &View) -> Option<glass_ui::view::WorkArea> {
        use glass_ui::view::WorkArea;
        let cfg = &d.cfg;
        let floating = cfg.display_hide(d.display) != "Never";
        if !self.split && floating {
            return Some(WorkArea::default());
        }
        // Preserve Explorer's strip for conventional bottom-aligned layouts.
        if !self.split
            && self.launcher_edge == BarEdge::Bottom
            && !matches!(
                cfg.text("theme"),
                "Clean" | "Drive" | "Minimalist" | "Modern" | "Frosted" | "Metro"
            )
        {
            return None;
        }
        let mut area = WorkArea::default();
        if self.frosted {
            area.top = self.rects.first().map_or(0., |(_, r)| r.height);
        } else if self.split {
            let row = themes::band(cfg, d.display).max(1.);
            let menu = themes::menu_bounds(&self.rects, row, v, self.menu_bottom);
            if self.menu_bottom {
                area.bottom = menu.height;
            } else {
                area.top = menu.height;
            }
        }
        for (id, r) in &self.rects {
            if !floating && (!self.split || !themes::upper(self.frosted, id)) {
                match self.launcher_edge {
                    BarEdge::Left => area.left = area.left.max(r.x + r.width + r.x.min(12.)),
                    BarEdge::Right => {
                        area.right = area
                            .right
                            .max(v.width - r.x + (v.width - r.x - r.width).min(12.))
                    }
                    BarEdge::Top => {
                        area.top = area.top.max(if self.split {
                            r.y + r.height + (r.y - area.top).max(0.)
                        } else {
                            2. * r.y + r.height
                        })
                    }
                    BarEdge::Bottom => {
                        area.bottom = area
                            .bottom
                            .max(v.height - r.y + (v.height - r.y - r.height).max(0.))
                    }
                }
            }
        }
        Some(area)
    }

    pub(crate) fn widget_viewport(&self, v: &View) -> Rect {
        let (mut left, mut top, mut right, mut bottom) = (0_f32, 0_f32, v.width, v.height);
        for (name, r) in &self.rects {
            match self.edge(name) {
                BarEdge::Left => left = left.max(r.x + r.width),
                BarEdge::Right => right = right.min(r.x),
                BarEdge::Top => top = top.max(r.y + r.height),
                BarEdge::Bottom => bottom = bottom.min(r.y),
            }
        }
        Rect::new(left, top, right - left, bottom - top)
    }
}

// Borrow only launcher strings across the desktop and widget paint passes.
pub(crate) fn measure<'a>(
    d: &Desktop,
    v: &View,
    pins: &'a Pins,
    windows: &'a [Window],
) -> Frame<'a> {
    let primary = match d.display {
        Some(screen) => glass_platform::sources::has_other_screen().then_some(screen.primary),
        None => Some(d.cfg.text("role") != "Second screen"),
    };
    let visible = |id| d.cfg.visible_on(id, d.display, primary) && !d.suppressed(id);
    let launcher_visible = visible("apps");
    let apps = if launcher_visible {
        launcher_items(
            pins,
            windows,
            &d.apps,
            Scope::for_bar(&d.cfg, d.display),
            d.cfg.enabled("separateWindows"),
        )
    } else {
        Vec::new()
    };
    let sample_count = if !launcher_visible || d.samples.is_empty() {
        0
    } else {
        d.samples.icons().count()
    };
    let inset = d.cfg.number("padding") as f32;
    let status = if visible("status") {
        Status::new(
            &d.time,
            d.cfg.taskbar_time(),
            d.cfg.text("taskbarDate"),
            inset,
            d.cfg.compact_layout(),
        )
        .with_devices(d.stats.connection, metrics::visible_battery(d))
    } else {
        Status::default()
    };
    let pill = if visible("pill") {
        Pill::new(d, v.width, inset)
    } else {
        Pill::default()
    };
    let mut meters = metrics::Meters::default();
    let (rects, overflow) = geometry(
        d,
        v,
        primary,
        apps.len() + sample_count,
        &pill,
        &status,
        &mut meters,
    );
    Frame {
        rects,
        overflow,
        apps,
        sample_count,
        primary,
        inset,
        status,
        pill,
        meters,
        split: themes::split(d.cfg.text("theme")) || themes::frosted_header(d),
        frosted: themes::frosted_header(d),
        launcher_edge: BarEdge::new(d.cfg.text("position")),
        menu_bottom: themes::split(d.cfg.text("theme")) && d.cfg.menu_bottom(d.display),
    }
}

pub(crate) fn draw(d: &Desktop, v: &mut View, mut frame: Frame<'_>) -> usize {
    let mut app_scroll = d.app_scroll;
    let split = frame.split;
    let vertical = themes::vertical(&d.cfg);
    if !split
        && !vertical
        && d.cfg.display_hide(d.display) == "Never"
        && let Some(display) = d.display
        && (d.cfg.text("stripWhen") == "Always"
            || Window::coverage(&d.windows, display.id)
                == glass_platform::sources::Coverage::WorkArea)
    {
        taskbar_glass(&d.cfg, v);
    }
    // With every pill hidden, keep its display controls reachable.
    if d.bar.is_empty()
        && d.cfg.visible_order(d.tray_count() > 0).all(|id| {
            !d.cfg.visible_on(id, d.display, frame.primary) || waiting_for_provider(d, id)
        })
    {
        let edge = (d.cfg.number("edge") as f32).max(2.);
        let y = if d.top() { edge } else { v.height - edge - 32. };
        let button = Rect::new((v.width - 32.) / 2., y, 32., 32.);
        v.layer("bar:recover", button);
        v.tool(button, '\u{e713}', "settings:Pills");
    }
    // One compositor transform for every piece of a floating dock. The
    // pinned menu and its controls never follow the launcher off screen.
    let dock = (d.cfg.display_hide(d.display) != "Never").then(|| {
        let edge = frame.launcher_edge;
        let distance = d
            .bar
            .iter()
            .filter(|(id, _)| !split || !themes::upper(frame.frosted, id))
            .map(|(_, r)| match edge {
                BarEdge::Left => r.x + r.width,
                BarEdge::Right => v.width - r.x,
                BarEdge::Top => r.y + r.height,
                BarEdge::Bottom => v.height - r.y,
            })
            .fold(0., f32::max);
        Wave::dock(edge, distance + 2.)
    });
    let shelf_start = v.layers.len();
    let shared = themes::shelf(d, v);
    if !split {
        for layer in &mut v.layers[shelf_start..] {
            layer.wave = dock;
        }
    }
    let layout = if let Some((panel, Effect::Attached { anchor }, _)) = d.layout {
        let gap = d
            .bar
            .windows(2)
            .next()
            .map_or(0., |pair| pair[1].1.x - pair[0].1.x - pair[0].1.width);
        Some(make_room(&d.bar, anchor, panel, gap, v.width))
    } else {
        None
    };
    let origin = d.reveal_origin.unwrap_or((v.width * 0.5, v.height * 0.5));
    let range = d
        .bar
        .iter()
        .map(|(name, r)| frame.edge(name).distance(origin, *r))
        .fold((f32::INFINITY, 0f32), |(min, max), d| {
            (min.min(d), max.max(d))
        });
    let inset = frame.inset;
    for (index, (name, original)) in d.bar.iter().enumerate() {
        let start = v.layers.len();
        let Some(r) = layout
            .as_ref()
            .map_or(Some(*original), |groups| groups[index])
        else {
            continue;
        };
        let cfg = &d.cfg;
        if name == "menubar" {
            v.layer("menu-strip", r);
            if frame.frosted {
                v.seamless_glass(r, 0., cfg.opacity("bar") as f32 / 100., 0.);
            } else if !shared {
                v.glass(r, 0., cfg.opacity("bar") as f32 / 100., 0.);
            }
            themes::menu(d, v, r);
            continue;
        }
        let side = vertical && (!split || name == "apps");
        let scale = if side {
            r.width
                / if name == "apps" {
                    cfg.number("size") as f32
                } else {
                    themes::SIDE_WIDTH
                }
        } else if split && themes::upper(frame.frosted, name) {
            r.height / 38.
        } else {
            r.height
                / (if name == "pill" && !cfg.enabled("equal") {
                    cfg.number("pillHeight")
                        .max(if d.toast.is_some() { 62 } else { 0 })
                } else {
                    cfg.number("size")
                }) as f32
        };
        let plugin = crate::plugins::pill(name);
        let action = match name.as_str() {
            "apps" => "start".to_owned(),
            "pill" if matches!(d.toast, Some(("Gmail", ..))) => "openGmail".into(),
            "pill" if d.toast.is_some() => "notifications".into(),
            "pill" if d.shot.is_some() => "editShot".into(),
            "pill" => media_destination(cfg.enabled("media"), d.home.has_timer()).into(),
            "hardware" => "hardware".into(),
            _ if let Some(plugin) = plugin => plugin.action.into(),
            "tray" => "trayQuick".into(),
            "status" => "clockHome".into(),
            _ if cfg.custom_pill(name).is_some() => format!("customPill:{name}"),
            _ => format!("widget:{name}"),
        };
        let hover = v.over(r) && name != "apps" && !shared;
        let pressed = d.pressed.as_ref().is_some_and(|p| {
            r.contains(p.start.0, p.start.1)
                && !p.dragged
                && !matches!(
                    p.hit.action.as_str(),
                    "next" | "prev" | "play" | "speaker" | "playerMute" | "home:pause"
                )
        });
        v.layer(format!("bar:{name}"), r);
        v.effect(Effect::Pill {
            hover,
            pressed: pressed && name != "apps",
            top: frame.edge(name) == BarEdge::Top,
        });
        let saved_blur = v.blur;
        if cfg.text("background") == "Wallpaper" {
            v.blur = None
        }
        let (base, ink, dim) = (v.base, v.ink, v.dim);
        if let Some(tint) = cfg.pill_colour(name) {
            v.base = tint;
            v.ink = glass_ui::style::readable(ink, tint);
            v.dim = glass_ui::style::readable(dim, tint);
        } else if name == "pill"
            && cfg.enabled("album")
            && let Some(tint) = visible_track(d).and_then(|track| track.tint)
        {
            v.base = glass_ui::style::mix(base, tint, 0.26);
        }
        let radius = cfg.number("radius") as f32 * scale;
        let opacity = cfg.opacity(name) as f32 / 100.;
        themes::surface(d, v, name, r, radius, shared);
        if matches!(name.as_str(), "pill" | "discord") && opacity > 0. {
            audio_glow(d, v, name, radius, d.discord.snapshot());
        }
        v.blur = saved_blur;
        v.hit(r, action);
        match name.as_str() {
            "apps" => app_scroll = launcher(d, v, r, scale, &frame.apps, frame.sample_count),
            _ if let Some(plugin) = plugin => {
                v.page(r, scale, |v, r| (plugin.draw)(d, v, r, inset, side));
            }
            _ if side => themes::side_module(d, v, r, name, &mut frame.meters),
            "github" | "weather" => crate::insights::pill(d, v, r, name, scale),
            "memory" | "disk" | "cpu" | "network" => {
                v.page(r, scale, |v, r| frame.meters.draw(d, v, r, name));
            }
            "status" => v.page(r, scale, |v, r| frame.status.draw(d, v, r)),
            "pill" => v.page(r, scale, |v, r| frame.pill.draw(d, v, r)),
            "hardware" => v.page(r, scale, |v, r| d.monitor.pill(v, r, inset)),
            "tray" if d.devices.preview => d.devices.draw_tray(v, r, scale),
            "tray" => v.page(r, scale, |v, r| {
                for (i, app) in d.pins.tray.iter().enumerate() {
                    if let Some(index) = d.apps.exact(app) {
                        let slot = r.at(inset - 6.5 + 32. * i as f32, 0., 32., r.height);
                        let icon = slot.at(6.5, (slot.height - 19.) / 2., 19., 19.);
                        v.app_icon(icon, -(index as isize) - 1, app);
                        v.hit(slot, format!("trayApp:{index}"));
                    }
                }
            }),
            "screen" => v.page(r, scale, |v, r| {
                let pad = cfg.number("padding") as f32;
                v.icon(r.at(pad, 0., 16., r.height), '\u{E823}', 16., v.ink);
                v.center(
                    r.at(pad + 23., 0., r.width - 2. * pad - 23., r.height),
                    screen_time(d),
                    13.,
                    v.ink,
                    false,
                );
            }),
            "wallpaper" => {
                if let Some(image) = &d.wallpaper {
                    let side = 30. * scale;
                    let thumb = r.at((r.width - side) / 2., (r.height - side) / 2., side, side);
                    v.photo(thumb, image.clone(), 9. * scale, 1., 0.5);
                } else {
                    v.icon(r, '\u{EB9F}', 19. * scale, v.ink);
                }
            }
            _ if let Some(custom) = cfg.custom_pill(name) => {
                v.page(r, scale, |v, r| custom.draw(d, v, r, d.pill_snapshot(name)));
            }
            _ => {}
        }
        (v.base, v.ink, v.dim) = (base, ink, dim);
        if !split || !themes::upper(frame.frosted, name) {
            let wave = dock.unwrap_or_else(|| Wave::from_edge(frame.edge(name), origin, r, range));
            for layer in &mut v.layers[start..] {
                layer.wave = Some(wave);
            }
        }
        if name == "pill"
            && v.motion
            && !v.calm
            && d.toast.is_none()
            && let Some(shot) = &d.shot
            && shot.started.elapsed().as_secs_f32() < 0.56 / v.speed
        {
            let to = frame.pill.shot_rect(r, scale);
            v.layer("shot-flight", shot.from);
            v.layers.last_mut().unwrap().revision = revision(shot.started).max(1);
            d.home.draw_picture(v, shot.from, &shot.image);
            v.effect(Effect::Flight { to });
        }
    }
    app_scroll
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discord_speech_uses_its_own_green_glow_and_shared_motion_rules() {
        use glass_platform::discord::{Member, Snapshot};
        let mut d = Desktop::new();
        d.cfg = Default::default();
        let mut voice = Snapshot::default();
        voice.connected = true;
        voice.in_voice = true;
        let mut speaker = Member::default();
        speaker.volume = 100;
        speaker.speaking = true;
        voice.members.push(speaker);
        assert!(voice.receiving_speech());
        voice.members[0].me = true;
        assert!(!voice.receiving_speech());
        voice.members[0].me = false;
        voice.members[0].local_mute = true;
        assert!(!voice.receiving_speech());
        voice.members[0].local_mute = false;
        voice.members[0].volume = 0;
        assert!(!voice.receiving_speech());
        voice.members[0].volume = 100;
        let render = |d: &Desktop, voice: &Snapshot, motion, calm| {
            let mut view = View::new(1366., 768., (-1., -1.), motion);
            view.effects.glow = Some(0xff9900);
            view.calm = calm;
            audio_glow(d, &mut view, "discord", 22., voice);
            audio_glow(d, &mut view, "pill", 22., voice);
            view
        };
        let v = render(&d, &voice, true, false);
        let media = v.media_glow.unwrap();
        let chat = v.discord_glow.unwrap();
        assert_eq!(media.color, 0xff9900);
        assert_eq!(chat.color, crate::panels::discord::green(&v));
        assert_eq!(media.intensity, chat.intensity);
        assert_eq!(media.radius, chat.radius);
        for v in [
            render(&d, &voice, false, false),
            render(&d, &voice, true, true),
        ] {
            assert!(v.media_glow.is_none() && v.discord_glow.is_none());
        }
        voice.deafened = true;
        assert!(!voice.receiving_speech());
        let v = render(&d, &voice, true, false);
        assert!(v.media_glow.is_some() && v.discord_glow.is_none());
        voice.deafened = false;
        voice.in_voice = false;
        assert!(render(&d, &voice, true, false).discord_glow.is_none());
        voice.in_voice = true;
        d.cfg.set_number("mediaPulseStrength", 0);
        let v = render(&d, &voice, true, false);
        assert!(v.media_glow.is_none() && v.discord_glow.is_none());
    }

    #[test]
    fn glass_strip_is_limited_to_the_reserved_edge_and_tint_is_independent() {
        let mut cfg = crate::settings::Settings::default();
        cfg.set_text("stripColor", "#0077ab");
        cfg.set_text("stripColor", "red");
        assert_eq!(cfg.text("stripColor"), "#0077ab");
        let mut v = View::new(1920., 1080., (-1., -1.), true);
        taskbar_glass(&cfg, &mut v);
        assert!(v.layers.is_empty());
        v.reserved = (0., 48.);
        taskbar_glass(&cfg, &mut v);
        let layer = &v.layers[0];
        assert_eq!(layer.bounds, Rect::new(0., 1032., 1920., 48.));
        assert!(
            layer
                .backdrop
                .is_some_and(|b| (b.deviation - 12.48).abs() < 0.001)
        );
        assert!(matches!(
            layer.items[0].paint,
            glass_ui::view::Paint::Fill(_, 0x0077ab, _)
        ));
        assert!(v.hits.is_empty());
        cfg.set_number("stripBlur", 0);
        cfg.set_text("position", "Top");
        v.reserved = (44., 0.);
        taskbar_glass(&cfg, &mut v);
        assert_eq!(v.layers[1].bounds, Rect::new(0., 0., 1920., 44.));
        assert!(v.layers[1].backdrop.is_none());
        cfg.set_number("stripTint", 0);
        taskbar_glass(&cfg, &mut v);
        assert_eq!(v.layers.len(), 2);
    }

    #[test]
    fn default_row_centres_all_seven_groups_with_even_gaps() {
        let cfg = crate::settings::Settings::default();
        let row = cfg
            .order()
            .iter()
            .cloned()
            .zip([139., 140., 136., 177., 514., 310., 182.])
            .map(|(id, width)| (id, width, cfg.number("size") as f32))
            .collect();
        let (placed, _) = fit(
            row,
            &cfg,
            &View::new(2560., 1440., (-1., -1.), false),
            82.,
            None,
        );
        assert_eq!(placed.len(), 7);
        assert_eq!(placed[0].1, Rect::new(457., 1388., 139., 44.));
        assert_eq!(placed[4].1, Rect::new(1081., 1388., 514., 44.));
        assert_eq!(placed[6].1, Rect::new(1921., 1388., 182., 44.));
        for pair in placed.windows(2) {
            assert_eq!(pair[1].1.x - pair[0].1.x - pair[0].1.width, 8.);
        }
    }

    #[test]
    fn packed_bar_preserves_five_discord_avatars_and_a_readable_caption() {
        let cfg = crate::settings::Settings::default();
        let row = vec![("apps".into(), 640., 44.), ("discord".into(), 360., 44.)];
        let (placed, _) = fit(
            row,
            &cfg,
            &View::new(960., 600., (-1., -1.), false),
            82.,
            None,
        );
        let voice = placed[1].1;
        let logical_width = voice.width * 44. / voice.height;
        assert!((logical_width - 346.).abs() < 0.001);
        assert!(voice.x + voice.width <= 952.01);
    }

    #[test]
    fn fit_preserves_an_empty_launchers_intrinsic_width_and_aligns_unequal_heights() {
        let mut cfg = crate::settings::Settings::default();
        cfg.set_text("align", "Right");
        cfg.set_text("position", "Top");
        cfg.set_number("scale", 125);
        let row = vec![("apps".into(), 52., 44.), ("pill".into(), 180., 62.)];
        let (placed, _) = fit(
            row,
            &cfg,
            &View::new(800., 600., (-1., -1.), false),
            82.,
            None,
        );
        assert_eq!(placed[0].1, Rect::new(492., 21.25, 65., 55.));
        assert_eq!(placed[1].1, Rect::new(567., 10., 225., 77.5));
    }

    #[test]
    fn desktop_bar_centres_in_the_real_strip_on_either_edge_and_honours_manual_mode() {
        for (width, height) in [(2560., 1440.), (1920., 1080.)] {
            let mut cfg = crate::settings::Settings::default();
            let mut view = View::new(width, height, (-1., -1.), false);
            let row = |cfg: &crate::settings::Settings, v: &View| {
                fit(vec![("apps".into(), 300., 44.)], cfg, v, 82., None).0[0].1
            };
            view.reserved = (0., 48.);
            let r = row(&cfg, &view);
            assert_eq!(r.y - (height - 48.), 2.);
            assert_eq!(height - (r.y + r.height), 2.);
            cfg.set_text("position", "Top");
            assert_eq!(row(&cfg, &view).y, 8.);
            view.reserved = (48., 0.);
            assert_eq!(row(&cfg, &view).y, 2.);
            cfg.toggle("reserve");
            assert_eq!(row(&cfg, &view).y, 8.);
        }
    }

    #[test]
    fn overflow_drops_media_before_status_and_caps_only_the_launcher() {
        let cfg = crate::settings::Settings::default();
        let at = |width| {
            fit(
                vec![
                    ("network".into(), 177., 44.),
                    ("apps".into(), 1000., 44.),
                    ("pill".into(), 310., 44.),
                    ("status".into(), 182., 44.),
                ],
                &cfg,
                &View::new(width, 600., (-1., -1.), false),
                82.,
                None,
            )
        };
        let (wide, _) = at(840.);
        assert_eq!(wide[1].0, "pill");
        let (middle, omitted) = at(839.);
        let mut fitted = crate::settings::Settings::default();
        fitted.record_overflow(None, omitted);
        assert!(fitted.pill_active("pill") && !fitted.needs_pill("pill", "", None));
        assert!(fitted.needs_pill("pill", "pill", None));
        fitted.record_overflow(None, Overflow::default());
        assert!(fitted.needs_pill("pill", "", None));
        assert_eq!(middle.len(), 2);
        assert_eq!(middle[1].0, "status");
        let (narrow, _) = at(500.);
        let zoom = narrow[0].1.height / 44.;
        assert!((narrow[0].1.width / zoom - 484.).abs() < 0.01);
        assert!((narrow[1].1.width / zoom - 82.).abs() < 0.01);
        assert!(narrow[0].1.x >= 7.99);
    }
    #[test]
    fn two_secondary_monitors_filter_by_identity_and_keep_all_on_main() {
        let mut cfg = crate::settings::Settings::default();
        let scope = |cfg: &crate::settings::Settings, id| {
            Scope::for_bar(
                cfg,
                Some(glass_platform::Display {
                    id,
                    primary: id == 1,
                }),
            )
        };
        cfg.set_text("screenMode", "All on main");
        assert!(scope(&cfg, 1).includes(Some(true), Some(3)));
        assert!(!scope(&cfg, 2).includes(Some(true), Some(3)));
        assert!(scope(&cfg, 3).includes(Some(true), Some(3)));
        cfg.set_text("screenMode", "Only its own");
        assert!(!scope(&cfg, 1).includes(Some(true), Some(2)));
        assert!(scope(&cfg, 1).includes(None, None));
        cfg.toggle("both");
        assert!(scope(&cfg, 1).includes(Some(true), Some(2)));
    }
    #[test]
    fn matching_captions_are_neither_pins_nor_a_preview_group() {
        let mut d = Desktop::new();
        d.pins.bar = vec!["Spotify".into()];
        d.apps = vec!["Spotify".to_owned()].into();
        let mut windows = [
            Window::caption_fixture("Spotify"),
            Window::caption_fixture("Spotify"),
            Window::fixture(),
        ];
        for (index, window) in windows.iter_mut().enumerate() {
            window.id = 71 + index as isize;
            window.app = "Spotify".into();
            window.title = "Spotify".into();
            window.foreground = true;
        }
        assert_eq!(
            launcher_items(&d.pins, &windows[..2], &d.apps, Scope::All, false),
            [(-1, "Spotify"), (71, ""), (72, "")]
        );
        windows[2].title = "Track".into();
        assert_eq!(
            launcher_items(&d.pins, &windows, &d.apps, Scope::All, false),
            [(73, "Spotify"), (71, ""), (72, "")]
        );
        for source in &windows {
            let mut group = preview_group(&d, &windows, source);
            assert_eq!(group.next().map(|w| w.id), Some(source.id));
            assert!(group.next().is_none());
        }
    }

    #[test]
    fn launcher_keeps_pin_order_and_catalogue_indices_across_displays() {
        let pins = crate::desktop::Pins {
            bar: vec![
                "Player".into(),
                "Browser".into(),
                "PLAYER".into(),
                "Unavailable".into(),
            ],
            ..Default::default()
        };
        let apps = vec!["Browser".to_owned(), "Other".into(), "Player".into()].into();
        for scope in [Scope::All, Scope::Display(1), Scope::Display(2)] {
            assert_eq!(
                launcher_items(&pins, &[], &apps, scope, false),
                [(-3, "Player"), (-1, "Browser")]
            );
        }
    }

    #[test]
    fn separate_icons_keep_one_pin_and_independent_previews() {
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        d.cfg.toggle("separateWindows");
        d.pins.bar = vec!["Player".into()];
        let windows: Vec<_> = (1..=3)
            .rev()
            .map(|id| {
                let mut w = Window::fixture();
                w.id = id;
                w.foreground = id == 3;
                w.display = Some(if id == 2 { 2 } else { 1 });
                w
            })
            .collect();
        let ids = |scope, separate| {
            launcher_items(&d.pins, &windows, &d.apps, scope, separate)
                .into_iter()
                .map(|item| item.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(Scope::All, false), [3]);
        assert_eq!(ids(Scope::All, true), [1, 2, 3]);
        assert_eq!(ids(Scope::Display(1), true), [1, 3]);
        for w in &windows {
            assert!(preview_group(&d, &windows, w).eq([w]));
        }
    }

    #[test]
    fn monitor_modes_filter_running_state_only_on_requested_screens() {
        let mut cfg = crate::settings::Settings::default();
        assert_eq!(screen_filter(&cfg), None);
        cfg.set_text("screenMode", "All on main");
        assert_eq!(screen_filter(&cfg), None);
        cfg.set_text("role", "Second screen");
        assert_eq!(screen_filter(&cfg), Some(true));
        cfg.set_text("screenMode", "Only its own");
        cfg.set_text("role", "First screen");
        assert_eq!(screen_filter(&cfg), Some(false));
        cfg.toggle("both");
        assert_eq!(screen_filter(&cfg), None);
    }

    #[test]
    fn every_media_source_and_idle_use_player_while_timer_and_greeting_keep_home() {
        assert_eq!(media_destination(true, false), "player");
        assert_eq!(media_destination(true, true), "home");
        assert_eq!(media_destination(false, false), "home");
    }

    #[test]
    fn idle_voice_call_never_requests_other_playback() {
        use glass_platform::{GlowSource, discord::Snapshot};
        let mut d = Desktop::new();
        d.cfg = Default::default();
        let mut voice = Snapshot::default();
        voice.connected = true;
        for _ in 0..2 {
            for _ in 0..2 {
                voice.in_voice = true;
                d.track = None;
                assert_eq!(d.playback_glow(&voice), GlowSource::Unresolved);
                let mut paused = sample_track();
                paused.playing = false;
                d.track = Some(paused);
                assert_eq!(d.playback_glow(&voice), GlowSource::Unresolved);
                d.track = Some(sample_track());
                // The synthetic player has no process for focused band analysis.
                let focused = d.cfg.enabled("mediaBands") && d.cfg.enabled("mediaFollowPlayer");
                let expected = if focused {
                    GlowSource::Unresolved
                } else {
                    GlowSource::Meter
                };
                assert_eq!(d.playback_glow(&voice), expected);
                d.track.as_mut().unwrap().playing = false;
                assert_eq!(d.playback_glow(&voice), GlowSource::Unresolved);
                voice.in_voice = false;
                d.track = None;
                assert_eq!(d.playback_glow(&voice), GlowSource::Meter);
                d.cfg.toggle("mediaFollowPlayer");
            }
            d.cfg.toggle("mediaBands");
        }
    }

    fn sample_track() -> Track {
        Track {
            title: "Title".into(),
            artist: "Artist".into(),
            source: "Player".into(),
            playing: true,
            position: 0,
            duration: 60,
            can_seek: true,
            artwork: None,
            tint: None,
            can_previous: false,
            can_toggle: true,
            can_next: false,
        }
    }

    #[test]
    #[ignore = "offscreen media frames with Windows text metrics"]
    fn trial_song_changes_repaint_in_place_without_moving_playback_controls() {
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        for source in ["Spotify.exe", "Firefox", "VLC"] {
            for screen in [1024., 2560.] {
                for requested in [0, 245] {
                    d.cfg.set_number("pillWidth", requested);
                    let mut baseline = None;
                    for (index, title) in ["A", "", "A longer title scrolling through the pill"]
                        .into_iter()
                        .enumerate()
                    {
                        d.track = Some(Track {
                            source: source.into(),
                            title: title.into(),
                            position: if index == 0 { 45 } else { 0 },
                            artist: if index == 1 {
                                String::new()
                            } else {
                                "Artist".into()
                            },
                            artwork: (index == 2)
                                .then(|| (&include_bytes!("../../assets/gmail.png")[..]).into()),
                            playing: index != 1,
                            ..sample_track()
                        });
                        let pill = Pill::new(&d, screen, 18.);
                        let mut view = View::new(screen, 1080., (-1., -1.), true);
                        view.title_speed = Some(20.);
                        let area = Rect::new(0., 0., pill.width, 44.);
                        view.layer("bar:pill", area);
                        pill.draw(&d, &mut view, area);
                        let layer = &view.layers[0];
                        if !title.is_empty() {
                            assert_eq!(layer.titles[0].text, title);
                        }
                        let button = view.hits.iter().find(|h| h.action == "play").unwrap();
                        let frame = (layer.revision, pill.width, button.rect);
                        assert_eq!(
                            &frame,
                            baseline.get_or_insert(frame),
                            "{source} song {index}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn player_identity_and_control_mode_own_the_entrance() {
        let mut track = sample_track();
        let first = track_revision(&track, true);
        track.position = 1;
        assert_eq!(first, track_revision(&track, true));
        assert_ne!(first, track_revision(&track, false));
        track.playing = false;
        assert_eq!(first, track_revision(&track, true));
        track.playing = true;
        track.source = "Browser".into();
        assert_ne!(first, track_revision(&track, true));
        track.source = "Spotify.exe".into();
        let spotify = track_revision(&track, true);
        track.source = "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into();
        assert_eq!(spotify, track_revision(&track, true));
    }
    #[test]
    fn attached_panel_preserves_spacing_and_resting_geometry() {
        let bar: Vec<_> = (0..5)
            .map(|i| {
                (
                    i.to_string(),
                    Rect::new(20. + i as f32 * 110., 0., 100., 40.),
                )
            })
            .collect();
        let layout = make_room(&bar, bar[2].1, Rect::new(190., 0., 200., 300.), 10., 580.);
        assert!(layout[0].is_none() && layout[2].is_none() && layout[4].is_none());
        assert_eq!(layout[1].unwrap().x, 80.);
        assert_eq!(layout[3].unwrap().x, 400.);
        assert_eq!(bar[1].1.x, 130.);
    }

    #[test]
    fn status_uses_local_date_and_english_day_endings() {
        let mut time = LocalTime {
            year: 2026,
            month: 12,
            day: 9,
            ..LocalTime::default()
        };
        assert_eq!(
            status_date(&time, "Full"),
            ["Wednesday 9th", "December 2026"]
        );
        for (format, label) in [
            ("Short", "Wed 9 Dec"),
            ("DD/MM/YYYY", "09/12/2026"),
            ("MM/DD/YYYY", "12/09/2026"),
            ("YYYY-MM-DD", "2026-12-09"),
            ("Hidden", ""),
        ] {
            assert_eq!(status_date(&time, format), [label, ""]);
        }
        for (day, label) in [
            (1, "1st"),
            (2, "2nd"),
            (3, "3rd"),
            (11, "11th"),
            (12, "12th"),
            (13, "13th"),
            (21, "21st"),
            (22, "22nd"),
            (23, "23rd"),
            (31, "31st"),
        ] {
            time.day = day;
            assert!(status_date(&time, "Full")[0].ends_with(label));
        }
    }

    #[test]
    fn midnight_noon_and_transfer_rates() {
        let mut time = LocalTime::default();
        assert_eq!(status_date(&time, "Full"), ["—", ""]);
        assert_eq!(status_date(&time, "Hidden"), ["", ""]);
        let leap_day = LocalTime {
            year: 2024,
            month: 2,
            day: 29,
            ..time
        };
        assert_eq!(
            status_date(&leap_day, "Full"),
            ["Thursday 29th", "February 2024"]
        );
        assert_eq!(status_date(&leap_day, "Short"), ["Thu 29 Feb", ""]);
        assert_eq!(status_date(&leap_day, "YYYY-MM-DD"), ["2024-02-29", ""]);
        assert_eq!(clock(&time, "12 h"), "12:00 AM");
        assert_eq!(clock(&time, "24 h"), "00:00");
        assert_eq!(clock(&time, "12 h seconds"), "12:00:00 AM");
        assert_eq!(clock(&time, "24 h seconds"), "00:00:00");
        time.hour = 12;
        time.second = 7;
        assert_eq!(clock(&time, "12 h"), "12:00 PM");
        assert_eq!(clock(&time, "12 h seconds"), "12:00:07 PM");
        assert_eq!(clock(&time, "24 h seconds"), "12:00:07");
        assert_eq!(rate(1048576), "1.0 MB/s");
        assert_eq!(network_rate(1048576, false), "1.0 MB/s");
        assert_eq!(network_rate(1250, true), "10 Kbps");
        assert_eq!(network_rate(125000, true), "1.0 Mbps");
        assert_eq!(network_rate(125000000, true), "1.0 Gbps");
    }
}
