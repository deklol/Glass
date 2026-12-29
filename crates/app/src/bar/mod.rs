pub mod memory;
mod metrics;
mod player;
pub(crate) mod start_icon;

use metrics::Status;
pub(crate) use player::AudioPulse;
use player::Pill;

use crate::desktop::Desktop;
use glass_platform::sources::{LocalTime, Track};
use glass_ui::{
    motion::Wave,
    view::{Effect, LauncherLens, Rect, View},
};
use std::hash::{DefaultHasher, Hash, Hasher};

pub fn rate(value: u64) -> String {
    if value >= 1 << 20 {
        format!("{:.1} MB/s", value as f64 / 1_048_576.)
    } else {
        format!("{:.0} KB/s", value as f64 / 1024.)
    }
}

pub fn clock(t: &LocalTime, format: &str) -> String {
    if format == "24 h" {
        format!("{:02}:{:02}", t.hour, t.minute)
    } else {
        format!(
            "{}:{:02} {}",
            (t.hour + 11) % 12 + 1,
            t.minute,
            if t.hour < 12 { "AM" } else { "PM" }
        )
    }
}

fn status_date(t: &LocalTime) -> [String; 2] {
    use crate::widgets::calendar::{DAYS, Date};
    let Some(date) = Date::new(t.year, t.month, t.day) else {
        return ["—".into(), String::new()];
    };
    let suffix = match date.day {
        1 | 21 | 31 => "st",
        2 | 22 => "nd",
        3 | 23 => "rd",
        _ => "th",
    };
    [
        format!("{} {}{suffix}", DAYS[date.weekday()], date.day),
        format!("{} {}", date.month_name(), date.year),
    ]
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
        if cfg.enabled("both") && cfg.local_windows(display) {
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
    windows: &'a [glass_platform::sources::Window],
    app: &'a str,
) -> impl Iterator<Item = &'a glass_platform::sources::Window> + Clone {
    let scope = Scope::for_bar(&d.cfg, d.display);
    windows
        .iter()
        .filter(move |w| scope.includes(w.secondary, w.display) && w.app.eq_ignore_ascii_case(app))
}

fn launcher_items<'a>(
    pins: &'a crate::desktop::Pins,
    windows: &'a [glass_platform::sources::Window],
    apps: &crate::desktop::AppNames,
    scope: Scope,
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
            .filter(|w| visible(w) && w.app.eq_ignore_ascii_case(name))
            .min_by_key(|w| !w.foreground)
        {
            items.push((w.id, w.app.as_str()));
        } else if let Some(i) = apps.position(name) {
            items.push((-(i as isize) - 1, name.as_str()));
        } else if let Some(w) = windows.iter().find(|w| w.app.eq_ignore_ascii_case(name)) {
            // A live-only pin can still focus its window on the other screen.
            items.push((w.id, w.app.as_str()));
        }
    }
    for w in windows {
        if !visible(w) || pins.hidden.iter().any(|n| n.eq_ignore_ascii_case(&w.app)) {
            continue;
        }
        if let Some(item) = items
            .iter_mut()
            .find(|(_, app)| app.eq_ignore_ascii_case(&w.app))
        {
            if w.foreground {
                *item = (w.id, &w.app);
            }
        } else {
            items.push((w.id, &w.app));
        }
    }
    items
}

fn media_visible(d: &Desktop) -> bool {
    d.cfg.enabled("media")
        && d.toast.is_none()
        && d.shot.is_none()
        && d.meter.is_none()
        && !d.home.has_timer()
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
    revision((&t.source, &t.title, &t.artist, t.playing, controls))
}

fn launcher_inset(cfg: &crate::settings::Settings) -> f32 {
    let size = cfg.number("iconSize") as f32;
    let slot = (cfg.number("slot") as f32).max(size + 5.);
    let edge = size.min(cfg.number("size") as f32 - 6.);
    (cfg.number("padding") as f32 - (slot - edge) * 0.5).max(0.)
}

fn geometry(
    d: &Desktop,
    view: &View,
    primary: Option<bool>,
    launcher_count: usize,
    pill: &Pill,
    status: &Status,
    meters: &mut metrics::Meters,
) -> Vec<(String, Rect)> {
    let cfg = &d.cfg;
    let num = |key| cfg.number(key) as f32;
    let pad = num("padding");
    let slot = num("slot").max(num("iconSize") + 5.);
    let mut parts = Vec::new();
    let tray = d.tray_count();
    for id in cfg.visible_order(tray > 0) {
        if (id == "chatgpt" && !d.codex_running)
            || d.suppressed(id)
            || !cfg.visible_on(id, d.display, primary)
        {
            continue;
        }
        let w = match id {
            "apps" => slot * (launcher_count + 1) as f32 + 2. * launcher_inset(cfg),
            "memory" | "cpu" | "disk" | "network" => meters.width(d, id, pad),
            "hardware" => d.monitor.pill_width(pad),
            "chatgpt" => d.chatgpt.pill_width(num("size"), pad),
            "gmail" => 72. + 2. * pad,
            "discord" => crate::panels::discord::pill_width(d, num("size"), pad),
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
        parts.push((id.to_owned(), w, h));
    }
    fit(parts, cfg, view, status.width(true), d.display)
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
) -> Vec<(String, Rect)> {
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
        parts.retain(|p| p.0 != id);
    }
    if width < 840. && total(&parts) * minimum > avail {
        parts.retain(|p| p.0 != "pill")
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
    parts
        .into_iter()
        .map(|(name, width, height)| {
            let rect = Rect::new(x, center - height * zoom * 0.5, width * zoom, height * zoom);
            x += (width + gap) * zoom;
            (name, rect)
        })
        .collect()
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

pub fn draw(d: &mut Desktop, v: &mut View) {
    if let Some(display) = d.display
        && glass_platform::sources::Window::coverage(&d.windows, display.id)
            == glass_platform::sources::Coverage::WorkArea
    {
        taskbar_glass(&d.cfg, v);
    }
    let primary = match d.display {
        Some(screen) => glass_platform::sources::has_other_screen().then_some(screen.primary),
        None => Some(d.cfg.text("role") != "Second screen"),
    };
    let visible = |id| d.cfg.visible_on(id, d.display, primary) && !d.suppressed(id);
    let launcher_visible = visible("apps");
    let apps = if launcher_visible {
        launcher_items(
            &d.pins,
            &d.windows,
            &d.apps,
            Scope::for_bar(&d.cfg, d.display),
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
        Status::new(&d.time, d.cfg.text("clock"), inset, d.cfg.compact_layout())
    } else {
        Status::default()
    };
    let pill = if visible("pill") {
        Pill::new(d, v.width, inset)
    } else {
        Pill::default()
    };
    let mut meters = metrics::Meters::default();
    d.bar = geometry(
        d,
        v,
        primary,
        apps.len() + sample_count,
        &pill,
        &status,
        &mut meters,
    );
    // With every pill hidden, keep its display controls reachable.
    if d.bar.is_empty()
        && d.cfg.visible_order(d.tray_count() > 0).all(|id| {
            !d.cfg.visible_on(id, d.display, primary) || (id == "chatgpt" && !d.codex_running)
        })
    {
        let edge = (d.cfg.number("edge") as f32).max(2.);
        let y = if d.top() { edge } else { v.height - edge - 32. };
        let button = Rect::new((v.width - 32.) / 2., y, 32., 32.);
        v.layer("bar:recover", button);
        v.tool(button, '\u{e713}', "settings:Pills");
    }
    d.layout =
        (!d.panel.is_empty() && d.panel != "overflow").then(|| crate::panels::placement(d, v));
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
    let origin = d.reveal_x.unwrap_or(v.width * 0.5);
    let range = d
        .bar
        .iter()
        .map(|(_, r)| Wave::distance(origin, *r))
        .fold((f32::INFINITY, 0f32), |(min, max), d| {
            (min.min(d), max.max(d))
        });
    for (index, (name, original)) in d.bar.iter().enumerate() {
        let start = v.layers.len();
        let Some(r) = layout
            .as_ref()
            .map_or(Some(*original), |groups| groups[index])
        else {
            continue;
        };
        let cfg = &d.cfg;
        let scale = r.height
            / (if name == "pill" && !cfg.enabled("equal") {
                cfg.number("pillHeight")
                    .max(if d.toast.is_some() { 62 } else { 0 })
            } else {
                cfg.number("size")
            }) as f32;
        let action = match name.as_str() {
            "apps" => "start".to_owned(),
            "pill" if matches!(d.toast, Some(("Gmail", ..))) => "openGmail".into(),
            "pill" if d.toast.is_some() => "notifications".into(),
            "pill" if d.shot.is_some() => "editShot".into(),
            "pill" => media_destination(cfg.enabled("media"), d.home.has_timer()).into(),
            "hardware" => "hardware".into(),
            "chatgpt" => "openChatGPT".into(),
            "discord" => "openDiscord".into(),
            "gmail" => "openGmail".into(),
            "tray" => "trayQuick".into(),
            "status" => "clockHome".into(),
            _ if cfg.custom_pill(name).is_some() => format!("customPill:{name}"),
            _ => format!("widget:{name}"),
        };
        let hover = v.over(r) && name != "apps";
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
            top: d.top(),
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
        v.glass(r, radius, opacity, d.shadow());
        if name == "pill"
            && v.motion
            && !v.calm
            && opacity > 0.
            && cfg.enabled("mediaPulse")
            && cfg.number("mediaPulseStrength") > 0
            && media_visible(d)
        {
            v.media_glow = Some(glass_ui::view::MediaGlow {
                color: v.effects.glow.unwrap_or(v.accent),
                radius,
                intensity: cfg.number("mediaPulseStrength") as f32 * 0.01,
            });
        }
        v.blur = saved_blur;
        v.hit(r, action);
        match name.as_str() {
            "apps" => launcher(d, v, r, scale, &apps, sample_count),
            "ai" | "github" | "weather" => crate::insights::pill(d, v, r, name, scale),
            "memory" | "disk" | "cpu" | "network" => {
                v.page(r, scale, |v, r| meters.draw(d, v, r, name));
            }
            "status" => v.page(r, scale, |v, r| status.draw(d, v, r)),
            "pill" => v.page(r, scale, |v, r| pill.draw(d, v, r)),
            "hardware" => v.page(r, scale, |v, r| d.monitor.pill(v, r, inset)),
            "gmail" => v.page(r, scale, |v, r| crate::panels::gmail::pill(d, v, r, inset)),
            "discord" => v.page(r, scale, |v, r| {
                crate::panels::discord::pill(d, v, r, inset)
            }),
            "chatgpt" => v.page(r, scale, |v, r| {
                d.chatgpt.pill(v, r, d.apps.position("ChatGPT"), inset)
            }),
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
        let wave = Wave::new(origin, r, range, d.top());
        for layer in &mut v.layers[start..] {
            layer.wave = Some(wave);
        }
        if name == "pill"
            && v.motion
            && !v.calm
            && d.toast.is_none()
            && let Some(shot) = &d.shot
            && shot.started.elapsed().as_secs_f32() < 0.56 / v.speed
        {
            let to = pill.shot_rect(r, scale);
            v.layer("shot-flight", shot.from);
            v.layers.last_mut().unwrap().revision = revision(shot.started).max(1);
            d.home.draw_picture(v, shot.from, &shot.image);
            v.effect(Effect::Flight { to });
        }
    }
}

#[derive(Clone, Copy)]
enum Tile<'a> {
    Start,
    Sample(&'a str, &'a str, char, u32, bool),
    App(isize, &'a str),
}

fn launcher(
    d: &Desktop,
    v: &mut View,
    r: Rect,
    scale: f32,
    apps: &[(isize, &str)],
    sample_count: usize,
) {
    let cfg = &d.cfg;
    let slot = (cfg.number("slot").max(cfg.number("iconSize") + 5)) as f32 * scale;
    let size = cfg.number("iconSize") as f32 * scale;
    let padding = launcher_inset(cfg) * scale;
    let count = (((r.width - padding * 2.) / slot + 0.01).floor() as usize).saturating_sub(1);
    if cfg.enabled("magnify") {
        v.launcher_lenses[LauncherLens::BAR] = LauncherLens::new(v, r, scale, cfg.number("zoom"));
    }
    let first_layer = v.layers.len();
    let skip = d
        .app_scroll
        .min((apps.len() + sample_count).saturating_sub(count));
    let mid = r.y + r.height * 0.5;
    let overflow = v.width < 540. && skip + count < apps.len() + sample_count;
    let examples = d
        .samples
        .icons()
        .map(|(id, name, glyph, color, active)| Tile::Sample(id, name, glyph, color, active));
    let items = examples.chain(apps.iter().map(|&(id, name)| Tile::App(id, name)));
    for (i, tile) in std::iter::once(Tile::Start)
        .chain(items.skip(skip).take(count + usize::from(overflow)))
        .enumerate()
    {
        let x = r.x + padding + slot * (i as f32 + 0.5);
        let hit = Rect::new(x - slot * 0.5, r.y, slot, r.height);
        let start = matches!(tile, Tile::Start);
        let zoom = if start && v.over(hit) && !v.suppress_lens {
            1.16
        } else {
            1.
        };
        let (key, action, marker) = match tile {
            Tile::Start => ("0".to_owned(), "start".to_owned(), None),
            Tile::Sample(id, name, _, _, active) => {
                let action = format!("sample:toggle:{id}");
                if v.collect_access {
                    v.labels.insert(action.clone(), format!("{name} preview"));
                }
                (format!("example-{id}"), action, Some(active))
            }
            Tile::App(id, _) if id < 0 => (id.to_string(), format!("launch:{}", -id - 1), None),
            Tile::App(id, _) => {
                let visible = d.windows.iter().find(|w| w.id == id).is_some_and(|w| {
                    Scope::for_bar(cfg, d.display).includes(w.secondary, w.display)
                });
                let active = d.windows.iter().any(|w| w.foreground && w.id == id);
                (
                    id.to_string(),
                    format!("activate:{id}"),
                    visible.then_some(active),
                )
            }
        };
        let edge = if start {
            size * 0.85
        } else {
            size.min(r.height - 6. * scale)
        };
        let icon = Rect::new(x - edge / 2., mid - edge / 2., edge, edge);
        if let Some(active) = marker {
            let indicator = if active && cfg.afterglow() {
                20.
            } else if active {
                15.
            } else {
                4.
            } * scale;
            let marker = Rect::new(
                x - indicator * 0.5,
                r.y + r.height - 6. * scale,
                indicator,
                3. * scale,
            );
            v.layer(format!("marker:{key}"), marker);
            v.rect(
                marker,
                1.5 * scale,
                if active {
                    v.effects.indicator.unwrap_or_else(|| v.accent_text())
                } else {
                    v.dim
                },
                1.,
            );
        }
        v.layer(format!("launcher:{key}"), icon);
        v.effect(Effect::Launcher {
            button_height: r.height,
            hop: d
                .hop
                .filter(|(target, _, _)| match tile {
                    Tile::App(id, _) => *target == id,
                    Tile::Sample(id, ..) => super::desktop::samples::hop_id(id) == Some(*target),
                    Tile::Start => false,
                })
                .map(|(_, seq, kind)| (seq, kind)),
            open: start && d.panel == "start",
            zoom,
            pressed: v.pressed == Some(hit),
        });
        if let Tile::Sample(id, _, glyph, color, _) = tile {
            v.icon(icon, glyph, size * 0.84, color);
            if let Some(layer) = v
                .layers
                .iter_mut()
                .find(|l| l.key.strip_prefix("sample:") == Some(id))
            {
                layer.effect = Effect::SampleWindow {
                    from: (icon.x, icon.y),
                };
            }
        } else if let Tile::App(id, name) = tile {
            // Keep the live HWND for click, drag and activity. Use the same
            // high-resolution launcher art when a window has no class icon.
            let image = if id > 0 {
                d.apps.position(name).map_or(id, |i| -(i as isize) - 1)
            } else {
                id
            };
            v.app_icon(icon, image, name)
        } else {
            start_icon::draw(v, icon, cfg.text("startIcon"));
        }
        v.hit(hit.intersection(r), action);
    }
    if overflow {
        let end = r.x + r.width;
        for layer in &mut v.layers[first_layer..] {
            layer.fade_right = Some((end - 20. * scale, end));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let placed = fit(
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
        let placed = fit(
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
        let placed = fit(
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
                fit(vec![("apps".into(), 300., 44.)], cfg, v, 82., None)[0].1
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
        assert_eq!(at(840.)[1].0, "pill");
        let middle = at(839.);
        assert_eq!(middle.len(), 2);
        assert_eq!(middle[1].0, "status");
        let narrow = at(500.);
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
                launcher_items(&pins, &[], &apps, scope),
                [(-3, "Player"), (-1, "Browser")]
            );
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
    fn playback_position_does_not_restart_pill_entry() {
        let mut track = Track {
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
        };
        let first = track_revision(&track, true);
        track.position = 1;
        assert_eq!(first, track_revision(&track, true));
        assert_ne!(first, track_revision(&track, false));
        track.playing = false;
        assert_ne!(first, track_revision(&track, true));
        track.playing = true;
        track.source = "Browser".into();
        assert_ne!(first, track_revision(&track, true));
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
        assert_eq!(status_date(&time), ["Wednesday 9th", "December 2026"]);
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
            assert!(status_date(&time)[0].ends_with(label));
        }
    }

    #[test]
    fn midnight_noon_and_transfer_rates() {
        let mut time = LocalTime::default();
        assert_eq!(status_date(&time), ["—", ""]);
        assert_eq!(
            status_date(&LocalTime {
                year: 2024,
                month: 2,
                day: 29,
                ..time
            }),
            ["Thursday 29th", "February 2024"]
        );
        assert_eq!(clock(&time, "12 h"), "12:00 AM");
        time.hour = 12;
        assert_eq!(clock(&time, "12 h"), "12:00 PM");
        assert_eq!(rate(1048576), "1.0 MB/s");
    }
}
