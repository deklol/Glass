//! Temporary Guide examples. All identities, screen assignments and playback
//! state belong to this view and never resolve to a Windows handle or session.
use crate::{
    panels::switcher::{ASPECT, tip_bounds},
    settings::Settings,
};
use glass_ui::view::{Effect, Rect, View};

const APPS: [&str; 11] = [
    "firefox", "files", "chat", "player", "generic", "terminal", "nvidia", "security", "steam",
    "battle", "whatsapp",
];
const GUIDE_COUNT: usize = 6;

// Keep preview animation keys separate from positive HWNDs and negative catalogue indices.
pub(crate) fn hop_id(id: &str) -> Option<isize> {
    APPS.iter()
        .position(|&app| id == app)
        .map(|i| isize::MIN + i as isize)
}
const TRACKS: [(&str, u32); 3] = [
    ("Into the mountains", 0xb27b58),
    ("Last light on the water", 0x628ac7),
    ("After dark", 0x945fa9),
];

pub(crate) fn details(id: &str) -> (&'static str, &'static str, char, u32) {
    match id {
        "firefox" => ("Firefox", "New Tab", '\u{e774}', 0xf57c33),
        "files" => ("File Explorer", "Home", '\u{e8b7}', 0xffc850),
        "chat" => ("Discord", "Friends", '\u{e8f2}', 0x8794ff),
        "player" => ("Spotify", "Now playing", '\u{e8d6}', 0x1ed760),
        "terminal" => ("Terminal", "Windows PowerShell", '\u{e756}', 0x84b9ff),
        "generic" => ("ChatGPT", "New chat", '\u{e11f}', 0x4dcfb0),
        "nvidia" => ("NVIDIA App", "Graphics", '\u{e7f4}', 0x76b900),
        "security" => (
            "Windows Security",
            "Security at a glance",
            '\u{ea18}',
            0x37a5ff,
        ),
        "steam" => ("Steam", "Library", '\u{e7fc}', 0x5aa5de),
        "battle" => ("Battle.net", "Games", '\u{e774}', 0x2497ff),
        "whatsapp" => ("WhatsApp", "Chats", '\u{e717}', 0x28cf68),
        _ => ("App", "Preview", '\u{e8a9}', 0xababab),
    }
}

#[derive(Default)]
struct Example {
    id: &'static str,
    position: Option<(f32, f32)>,
    second: Option<bool>,
    minimized: bool,
    maximized: bool,
    revision: u64,
}

#[derive(Clone, Copy, Default)]
struct Screen {
    width: f32,
    height: f32,
    filter: Option<bool>,
    header_top: f32,
    header_bottom: f32,
}

impl Screen {
    fn shows(self, window: &Example) -> bool {
        self.filter
            .zip(window.second)
            .is_none_or(|(role, screen)| role == screen)
    }

    fn place(self, x: f32, y: f32) -> Rect {
        let w = (self.width * 0.94).min(640.);
        Rect::new(
            x.clamp(0., (self.width - w).max(0.)),
            y.clamp(
                self.header_top,
                (self.header_bottom - 50.).max(self.header_top),
            ),
            w,
            (self.height * 0.75).min(436.),
        )
    }

    fn bounds(self, window: &mut Example, cfg: &Settings, depth: f32) -> Rect {
        if window.maximized {
            let edge = if cfg.enabled("reserve") && cfg.text("hide") == "Never" {
                cfg.number("size") as f32 + 18.
            } else {
                5.
            };
            let top = if cfg.text("position") == "Top" {
                edge
            } else {
                5.
            };
            return Rect::new(5., top, self.width - 10., self.height - edge - 5.);
        }
        let (x, y) = window.position.unwrap_or_else(|| {
            let x =
                (self.width * 0.5 - 315. + depth * 24.).clamp(12., (self.width - 664.).max(12.));
            let y =
                (self.height * 0.5 - 230. + depth * 20.).clamp(50., (self.height - 500.).max(50.));
            (x, y)
        });
        let r = self.place(x, y);
        window.position = Some((r.x, r.y));
        r
    }
}

#[derive(Default)]
pub(crate) struct Samples {
    windows: Vec<Example>, // back to front
    icon_order: Option<[&'static str; APPS.len()]>,
    screen: Screen,
    revision: u64,
    switching: bool,
    player: Player,
}

#[derive(Clone, Copy, Default)]
struct Player {
    track: usize,
    paused: bool,
}

impl Player {
    fn glyph(self) -> char {
        if self.paused { '\u{e768}' } else { '\u{e769}' }
    }

    fn transport(&mut self, op: &str) {
        match op {
            "play" => self.paused = !self.paused,
            "next" => self.track = (self.track + 1) % TRACKS.len(),
            "prev" => self.track = (self.track + TRACKS.len() - 1) % TRACKS.len(),
            _ => {}
        }
    }
}

impl Samples {
    fn has_icon(&self, id: &str) -> bool {
        self.windows
            .iter()
            .any(|w| w.id == id && self.screen.shows(w))
    }

    pub(crate) fn icons(
        &self,
    ) -> impl Iterator<Item = (&'static str, &'static str, char, u32, bool)> + '_ {
        let active = self.active();
        self.icon_order
            .as_ref()
            .unwrap_or(&APPS)
            .iter()
            .copied()
            .filter(move |id| self.has_icon(id))
            .map(move |id| {
                let (name, _, glyph, color) = details(id);
                (id, name, glyph, color, active == Some(id))
            })
    }

    pub(crate) fn icon_slot(&self, id: &str) -> Option<(usize, &'static str)> {
        self.icons()
            .enumerate()
            .find_map(|(slot, (name, ..))| (name == id).then_some((slot, name)))
    }

    /// Reorder only the visible examples. Hidden and closed examples keep
    /// their slots. Neither the preview z order nor real pins participate.
    pub(crate) fn reorder_icon(&mut self, from: usize, to: usize) {
        if from == to {
            return;
        }
        let mut slots = [0; APPS.len()];
        let order = self.icon_order.as_ref().unwrap_or(&APPS);
        let mut count = 0;
        for (i, &id) in order.iter().enumerate() {
            if self.has_icon(id) {
                slots[count] = i;
                count += 1;
            }
        }
        if from >= count || to >= count {
            return;
        }
        let order = self.icon_order.get_or_insert(APPS);
        let mut current = from;
        while current != to {
            let next = if current < to {
                current + 1
            } else {
                current - 1
            };
            order.swap(slots[current], slots[next]);
            current = next;
        }
    }

    pub(crate) fn count(&self) -> usize {
        self.windows.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    pub(crate) fn maximized(&self) -> bool {
        self.windows.iter().any(|w| self.visible(w) && w.maximized)
    }

    pub(crate) fn dismiss(&mut self) -> bool {
        std::mem::take(&mut self.switching)
    }

    fn visible(&self, w: &Example) -> bool {
        !w.minimized && self.screen.shows(w)
    }

    pub(crate) fn active(&self) -> Option<&'static str> {
        self.windows.iter().rfind(|w| self.visible(w)).map(|w| w.id)
    }

    fn raise(&mut self, index: usize) {
        let mut window = self.windows.remove(index);
        self.revision = self.revision.wrapping_add(1).max(1);
        window.revision = self.revision;
        window.minimized = false;
        self.windows.push(window);
    }

    pub(crate) fn tray(&mut self, id: &'static str, open: bool) {
        if !APPS.contains(&id) {
            return;
        }
        let existing = self.windows.iter().position(|w| w.id == id);
        if open {
            let index = existing.unwrap_or_else(|| {
                self.windows.push(Example {
                    id,
                    ..Default::default()
                });
                self.windows.len() - 1
            });
            self.windows[index].second = None;
            self.raise(index);
        } else if let Some(index) = existing {
            self.windows.remove(index);
        }
        self.switching = false;
    }

    pub(crate) fn command(&mut self, arg: &str) {
        match arg {
            "open" => {
                for &id in &APPS[..GUIDE_COUNT] {
                    if !self.windows.iter().any(|w| w.id == id) {
                        self.windows.push(Example {
                            id,
                            minimized: true,
                            ..Default::default()
                        });
                    }
                }
                self.switching = false;
                if let Some(index) = self.windows.iter().position(|w| w.id == "firefox") {
                    self.windows[index].second = None;
                    self.raise(index);
                }
                return;
            }
            "clear" => {
                self.windows.clear();
                self.icon_order = None;
                self.player = Player::default();
                self.switching = false;
                return;
            }
            "dismiss" => {
                self.switching = false;
                return;
            }
            _ => {}
        }
        let Some((op, id)) = arg.split_once(':') else {
            return;
        };
        let Some(index) = self
            .windows
            .iter()
            .position(|w| w.id == id && self.screen.shows(w))
        else {
            return;
        };
        if let Some(transport) = op.strip_prefix("tip-") {
            if id == "player" {
                // A thumbnail transport never focuses or restores its window.
                self.player.transport(transport);
            }
            return;
        }
        let active = self.active() == Some(id);
        let w = &mut self.windows[index];
        if w.minimized && !matches!(op, "toggle" | "show" | "close") {
            return;
        }
        match op {
            "close" => {
                self.windows.remove(index);
            }
            "min" => w.minimized = true,
            "toggle" if active => w.minimized = true,
            "toggle" | "show" => self.raise(index),
            "drag" | "focus" if !active => self.raise(index),
            "screen" => w.second = Some(!w.second.unwrap_or_default()),
            "switch" => {
                self.switching = true;
                return;
            }
            "max" | "prev" | "play" | "next" => {
                match op {
                    "max" => w.maximized = !w.maximized,
                    _ if id != "player" => return,
                    _ => self.player.transport(op),
                }
                if !active {
                    self.raise(index);
                }
            }
            _ => return,
        }
        self.switching = false;
    }

    pub(crate) fn drag(&mut self, arg: &str, dx: f32, dy: f32) {
        let id = arg.strip_prefix("drag:").unwrap_or(arg);
        if !dx.is_finite() || !dy.is_finite() || self.switching {
            return;
        }
        let Some(i) = self
            .windows
            .iter()
            .position(|w| w.id == id && self.visible(w) && !w.maximized)
        else {
            return;
        };
        let Some((x, y)) = self.windows[i].position else {
            return;
        };
        let r = self.screen.place(x + dx, y + dy);
        self.windows[i].position = Some((r.x, r.y));
        if self.active() != Some(id) {
            self.raise(i);
        }
    }

    pub(crate) fn place_preview(&mut self, id: &str, x: f32, y: f32) {
        if !x.is_finite() || !y.is_finite() || self.switching {
            return;
        }
        let Some(i) = self
            .windows
            .iter()
            .position(|w| w.id == id && self.screen.shows(w))
        else {
            return;
        };
        let screen = self.screen;
        let size = screen.place(0., 0.);
        let left = (x - size.width * 0.5).clamp(5., (screen.width - size.width - 5.).max(5.));
        let top = (y - 44.).clamp(5., (screen.height - size.height - 6.).max(5.));
        let target = screen.place(left, top);
        self.windows[i].position = Some((target.x, target.y));
        self.windows[i].maximized = false;
        self.raise(i);
    }

    /// Only a reserved preview key may reach this branch. A stale key must
    /// still be consumed before any lookup in Windows or the app catalogue.
    pub(crate) fn tooltip(&self, v: &mut View, key: isize, cfg: &Settings) -> bool {
        let Some(id) = key
            .checked_sub(isize::MIN)
            .and_then(|slot| APPS.get(slot as usize).copied())
        else {
            return false;
        };
        if self.switching || !self.has_icon(id) {
            return true;
        }
        let Some(anchor) =
            v.hits.iter().rev().find_map(|h| {
                (h.action.strip_prefix("sample:toggle:") == Some(id)).then_some(h.rect)
            })
        else {
            return true;
        };
        let (name, _, glyph, color) = details(id);
        let music = id == "player";
        let mut r = tip_bounds(v.width, anchor, name, true, music);
        if crate::bar::themes::vertical(cfg) {
            r = crate::bar::themes::beside(
                (v.width, v.height),
                anchor,
                anchor.y + anchor.height * 0.5,
                r,
            );
        }
        v.layer(format!("tip:{key}"), r);
        v.preview_motion(r, anchor);
        let opacity =
            (cfg.number("tint") as f32 / 100.).max(if v.light_surface() { 0.76 } else { 0.77 });
        let shadow = cfg.number("shadow") as f32 / 100.;
        v.glass(r, 18., opacity, shadow);
        v.hit(r, "inside");
        v.icon(r.at(10., 6., 17., 32.), glyph, 17., color);
        v.text(
            r.at(35., 6., r.width - 85., 32.),
            format!("{name}   Preview"),
            13.,
            v.ink,
            true,
        );
        let close = format!("sample:close:{id}");
        let show = format!("sample:show:{id}");
        if v.collect_access {
            v.labels
                .insert(close.clone(), format!("Close {name} preview"));
            v.labels
                .insert(show.clone(), format!("Show {name} preview"));
        }
        v.tool(r.at(r.width - 42., 6., 32., 32.), '\u{e711}', close);
        let preview = r.at(10., 41., r.width - 20., (r.width - 20.) / ASPECT);
        miniature(v, preview, id, self.player);
        v.hit(preview, show);
        v.preview_focus(r);
        if music {
            for (i, (op, icon, label)) in [
                ("prev", '\u{e892}', "Previous track"),
                (
                    "play",
                    self.player.glyph(),
                    if self.player.paused { "Play" } else { "Pause" },
                ),
                ("next", '\u{e893}', "Next track"),
            ]
            .into_iter()
            .enumerate()
            {
                let rect = r.at(
                    (r.width - 112.) * 0.5 + 40. * i as f32,
                    r.height - 42.,
                    32.,
                    32.,
                );
                let action = format!("sample:tip-{op}:player");
                if op == "play" {
                    v.rect(rect, 16., v.accent, 1.);
                }
                if v.collect_access {
                    v.labels
                        .insert(action.clone(), format!("{label} in player preview"));
                }
                v.tool(rect, icon, action);
            }
        }
        true
    }

    // The launcher counts visible samples before the desktop is painted.
    pub(super) fn prepare(&mut self, cfg: &Settings) {
        if self.is_empty() {
            return;
        }
        self.screen.filter = crate::bar::screen_filter(cfg);
        let second = cfg.enabled("both") && cfg.text("role") == "Second screen";
        for w in &mut self.windows {
            w.second.get_or_insert(second);
        }
    }

    #[cfg(test)]
    pub(crate) fn draw(&mut self, v: &mut View, cfg: &Settings) {
        self.prepare(cfg);
        self.paint(v, cfg);
    }

    pub(super) fn paint(&mut self, v: &mut View, cfg: &Settings) {
        if self.is_empty() {
            return;
        }
        let top = cfg.text("position") == "Top";
        let tools = cfg
            .enabled("showTools")
            .then(|| crate::panels::tools_rect(v, top));
        let bar = if cfg.text("hide") == "Never" {
            (cfg.number("size") + cfg.number("edge") + 4) as f32
        } else {
            0.
        };
        self.screen = Screen {
            width: v.width,
            height: v.height,
            filter: self.screen.filter,
            header_top: if top { bar } else { 0. },
            header_bottom: if top {
                tools.map_or(v.height, |t| t.y)
            } else {
                v.height - bar
            },
        };
        let mut ids = [""; APPS.len()];
        let mut count = 0;
        for (id, ..) in self.icons() {
            ids[count] = id;
            count += 1;
        }
        if count == 0 || v.width < 264. || v.height < 230. {
            self.switching = false;
            return;
        }
        let ids = &ids[..count];
        let shadow = cfg.number("shadow") as f32 / 100.;
        let opacity = if cfg.text("background") == "Solid" {
            1.
        } else {
            (cfg.number("tint") as f32 / 100.).max(if v.light_surface() { 0.76 } else { 0.77 })
        };
        let mut depth = 0.;
        for window in &mut self.windows {
            if window.minimized {
                continue;
            }
            if !ids.contains(&window.id) {
                continue;
            }
            let bounds = self.screen.bounds(window, cfg, depth);
            depth += 1.;
            v.layer(format!("sample:{}", window.id), bounds);
            // The launcher resolves the exact source icon after bar fitting.
            // An off-screen or hidden icon falls back to the selected edge.
            v.effect(Effect::SampleWindow {
                from: (v.width * 0.5, if top { 0. } else { v.height }),
            });
            if let Some(layer) = v.layers.last_mut() {
                layer.revision = window.revision;
            }
            v.glass(bounds, 17., opacity, shadow);
            frame(v, bounds, window, self.player, tools);
        }
        if self.switching {
            chooser(v, ids, self.active(), self.player, opacity, shadow);
        }
    }
}

fn frame(v: &mut View, r: Rect, w: &Example, player: Player, tools: Option<Rect>) {
    let id = w.id;
    let action = |op: &str| format!("sample:{op}:{id}");
    let (name, _, icon, color) = details(id);
    v.hit(r, action("focus"));
    let mut head = r.at(0., 0., r.width, 45.);
    let mut foot = r.at(0., r.height - 49., r.width, 49.);
    // On small screens the preview toolbar needs its own row.
    if let Some(tools) = tools {
        for row in [&mut head, &mut foot] {
            let overlap = row.intersection(tools);
            if overlap.width > 0. && overlap.height > 0. {
                if tools.x - r.x >= 300. {
                    row.width = tools.x - r.x;
                } else if tools.y < v.height * 0.5 {
                    row.y = tools.y + tools.height;
                } else {
                    row.y = tools.y - row.height;
                }
            }
        }
    }
    v.hit(head.at(0., 0., head.width - 108., 45.), action("drag"));
    v.icon(head.at(16., 6., 19., 32.), icon, 19., color);
    v.text(
        head.at(43., 6., head.width - 157., 32.),
        format!("{name}   Preview"),
        13.,
        v.ink,
        true,
    );
    let zoom = if w.maximized { '\u{e923}' } else { '\u{e922}' };
    for (distance, op, glyph) in [
        (106., "min", '\u{e921}'),
        (74., "max", zoom),
        (42., "close", '\u{e711}'),
    ] {
        let b = head.at(head.width - distance, 6., 32., 32.);
        if op == "close" && v.over(b) {
            v.rect(b, 10., 0xc72d2d, 1.);
            v.icon(b, glyph, 13., 0xffffff);
            v.button_hit(b, action(op), 10.);
        } else {
            v.tool(b, glyph, action(op));
        }
    }
    let body_top = head.y + head.height;
    miniature(
        v,
        Rect::new(r.x + 10., body_top, r.width - 20., foot.y - body_top),
        id,
        player,
    );
    let width = foot.width;
    let y = foot.y - r.y + 7.;
    let screen = if w.second == Some(true) {
        "Second screen"
    } else {
        "First screen"
    };
    let media = if id == "player" { 96. } else { 0. };
    let label = r.at(10., y, (width - 99. - media).min(220.), 32.);
    let caption = if label.width >= 184. {
        format!("Simulated window · {screen}")
    } else {
        screen.into()
    };
    let cmd = action("screen");
    let face = v.button_face(label, &cmd, false);
    v.text(
        face.at(5., 0., face.width - 10., 32.),
        caption,
        12.,
        v.dim,
        false,
    );
    if v.collect_access {
        v.labels
            .insert(cmd.clone(), format!("Move {name} preview from {screen}"));
    }
    v.button_hit(label, cmd, 10.);
    if id == "player" {
        for (distance, op, glyph) in [
            (181., "prev", '\u{e892}'),
            (149., "play", player.glyph()),
            (117., "next", '\u{e893}'),
        ] {
            v.tool(r.at(width - distance, y, 32., 32.), glyph, action(op));
        }
    }
    v.button(
        r.at(width - 80., y, 70., 32.),
        "Switch",
        action("switch"),
        false,
    );
}

fn chooser(
    v: &mut View,
    ids: &[&str],
    active: Option<&str>,
    player: Player,
    opacity: f32,
    shadow: f32,
) {
    let columns = ids.len().min(if v.width < 560. { 2 } else { 3 });
    let rows = ids.len().div_ceil(columns);
    let w = ((v.width - 48.) / columns as f32).min(228.);
    let h = ((v.height - 112.) / rows as f32).min(w * 0.72);
    let width = w * columns as f32 + 20.;
    let height = h * rows as f32 + 56.;
    let panel = Rect::new(
        (v.width - width) * 0.5,
        (v.height - height) * 0.5,
        width,
        height,
    );
    v.layer("examples:switch", panel);
    v.hit(Rect::new(0., 0., v.width, v.height), "sample:dismiss");
    v.glass(panel, 18., opacity, shadow);
    v.text(
        panel.at(17., 5., width - 62., 35.),
        "Example windows",
        15.,
        v.ink,
        true,
    );
    v.tool(
        panel.at(width - 42., 6., 32., 32.),
        '\u{e711}',
        "sample:dismiss",
    );
    for (i, &id) in ids.iter().enumerate() {
        let r = panel
            .at(
                10. + (i % columns) as f32 * w,
                46. + (i / columns) as f32 * h,
                w,
                h,
            )
            .inset(2.);
        let action = format!("sample:show:{id}");
        let face = v.button_face(r, &action, active == Some(id));
        let (name, ..) = details(id);
        if h >= 80. {
            miniature(
                v,
                face.at(5., 5., face.width - 10., face.height - 31.),
                id,
                player,
            );
        }
        v.center(
            face.at(0., face.height - 26., face.width, 26.),
            name,
            12.,
            v.ink,
            true,
        );
        if v.collect_access {
            v.labels
                .insert(action.clone(), format!("Show {name} preview"));
        }
        v.button_hit(r, action, 10.);
    }
}

fn miniature(v: &mut View, r: Rect, id: &str, player: Player) {
    const INK: u32 = 0xf2f2f2;
    let (name, title, glyph, color) = details(id);
    let clip = v.current_clip();
    v.clip(Some(clip.map_or(r, |outer| outer.intersection(r))));
    let w = r.width;
    let size = (r.height * 0.039).clamp(9., 17.);
    let strip = (r.height * 0.12).max(size + 2.);
    let pad = 0.03 * w;
    let radius = 9_f32.min(strip * 0.5);
    let b = r.at(0., strip, w, r.height - strip);
    let h = b.height;
    let bg = match id {
        "terminal" => 0x09090a,
        "firefox" | "generic" => 0x26242e,
        "chat" => 0x303036,
        "player" => 0x16362e,
        _ => 0x1b1c20,
    };
    v.rect(r, radius, bg, 1.);
    v.rect(r.at(0., 0., w, strip), radius, 0x313136, 1.);
    v.rect(r.at(0., strip - radius, w, radius), 0., 0x313136, 1.);
    v.icon(r.at(pad, 0., strip, strip), glyph, strip * 0.7, color);
    v.text(
        r.at(pad + strip + 5., 0., w * 0.78 - strip, strip),
        title,
        size,
        INK,
        false,
    );
    let dot = (0.0185 * w).min(strip * 0.6);
    for i in 0..3 {
        let x = w - pad - dot - i as f32 * (dot + 7.);
        v.rect(r.at(x, (strip - dot) * 0.5, dot, dot), dot * 0.5, INK, 0.56);
    }
    match id {
        "files" => {
            let folders = [
                "Desktop",
                "Documents",
                "Downloads",
                "Pictures",
                "Videos",
                "Music",
            ];
            for (i, folder) in folders.iter().enumerate() {
                let cell = b.at(
                    (i % 3) as f32 * w / 3.,
                    (i / 3) as f32 * h * 0.5,
                    w / 3.,
                    h * 0.5,
                );
                v.icon(
                    cell.at(0., 0., cell.width, h * 0.4),
                    glyph,
                    (r.height * 0.17).min(w * 0.22),
                    color,
                );
                v.center(
                    cell.at(0., h * 0.33, cell.width, h * 0.16),
                    *folder,
                    size,
                    INK,
                    false,
                );
            }
        }
        "terminal" => {
            for (line, text) in [
                (0., "Microsoft Windows"),
                (1., "Desktop preview"),
                (3., "> _"),
            ] {
                v.text(
                    b.at(size, size + line * size * 1.3, w - 2. * size, size * 1.3),
                    text,
                    size,
                    INK,
                    false,
                );
            }
        }
        "player" => {
            let (track, tint) = TRACKS[player.track];
            let side = (w * 0.28).min(h * 0.82);
            let art = b.at(w * 0.05, (h - side) * 0.5, side, side);
            v.rect(art, 4., tint, 1.);
            v.icon(art, glyph, side * 0.42, INK);
            v.text(
                b.at(side + w * 0.11, 0., w * 0.48, h),
                track,
                size,
                INK,
                true,
            );
            v.icon(b.at(w * 0.88, 0., w * 0.1, h), player.glyph(), size, INK);
        }
        "chat" => {
            v.rect(b.at(0., 0., w * 0.29, h), radius, 0x18191e, 1.);
            v.icon(b.at(pad, 0., w * 0.2, h * 0.4), glyph, size * 1.8, color);
            v.text(
                b.at(pad, h * 0.4, w * 0.25, size * 1.4),
                "Friends",
                size,
                INK,
                true,
            );
            for (i, label) in ["Online", "All", "Pending"].iter().enumerate() {
                v.text(
                    b.at((0.33 + 0.22 * i as f32) * w, 0., w * 0.2, h * 0.4),
                    *label,
                    size,
                    INK,
                    false,
                );
            }
        }
        _ => {
            v.icon(
                b.at(0., h * 0.17, w, h * 0.3),
                glyph,
                r.height * 0.24,
                color,
            );
            v.center(b.at(0., h * 0.5, w, h * 0.13), name, size * 1.5, INK, true);
            let q = b.at(w * 0.18, h * 0.68, w * 0.64, (h * 0.13).max(12.));
            v.rect(q, 7., 0x44434d, 1.);
            let firefox = id == "firefox";
            let x = if firefox { size * 2.6 } else { size };
            let hint = match id {
                "firefox" => "Search or enter address",
                "generic" => "Ask anything",
                _ => "Preview only",
            };
            if firefox {
                v.icon(q.at(0., 0., x, q.height), '\u{e721}', size, 0xd1d1dd);
            }
            v.text(
                q.at(x, 0., q.width - x, q.height),
                hint,
                size,
                0xd1d1dd,
                false,
            );
        }
    }
    v.clip(clip);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(samples: &mut Samples, cfg: &Settings) -> View {
        let mut v = View::new(1280., 800., (-1., -1.), false);
        samples.draw(&mut v, cfg);
        assert!(v.previews.is_empty());
        assert!(v.hits.iter().all(|h| h.action.starts_with("sample:")));
        v
    }

    #[test]
    fn sample_tips_own_their_actions_even_for_minimized_windows() {
        let cfg = Settings::default();
        let mut s = Samples::default();
        s.command("open");
        let key = hop_id("player").unwrap();
        for top in [false, true] {
            let mut v = View::new(390., 650., (-1., -1.), true);
            let anchor = Rect::new(335., if top { 12. } else { 586. }, 40., 44.);
            v.hit(anchor, "sample:toggle:player");
            assert!(s.tooltip(&mut v, key, &cfg));
            let layer = v.layers.last().unwrap();
            assert_eq!(layer.key, format!("tip:{key}"));
            assert!(layer.bounds.x + layer.bounds.width <= 384.);
            assert_eq!(layer.bounds.y > anchor.y, top);
            assert!(v.previews.is_empty());
            for action in ["show", "close", "tip-play", "tip-prev", "tip-next"] {
                assert!(
                    v.hits
                        .iter()
                        .any(|h| h.action == format!("sample:{action}:player"))
                );
            }
        }
        s.command("tip-play:player");
        s.command("tip-prev:player");
        assert!(s.player.paused);
        assert_eq!(s.player.track, 2);
        assert_eq!(s.active(), Some("firefox"));
        s.command("close:player");
        s.command("tip-next:player");
        assert_eq!(s.player.track, 2);
        let mut v = View::new(640., 480., (0., 0.), true);
        v.hit(Rect::new(10., 400., 40., 40.), "sample:toggle:player");
        assert!(s.tooltip(&mut v, key, &cfg));
        for other in [0, -1, 1, isize::MIN + APPS.len() as isize] {
            assert!(!s.tooltip(&mut v, other, &cfg));
        }
        assert!(v.layers.is_empty());
    }

    #[test]
    fn sample_preview_drop_restores_within_the_screen_and_rejects_stale_ids() {
        let mut s = Samples::default();
        s.command("open");
        view(&mut s, &Settings::default());
        s.place_preview("files", 640., 144.);
        assert_eq!(s.active(), Some("files"));
        assert_eq!(s.windows.last().unwrap().position, Some((320., 100.)));
        s.command("max:files");
        s.place_preview("files", 3000., 3000.);
        assert!(!s.maximized());
        assert_eq!(s.windows.last().unwrap().position, Some((635., 358.)));
        s.command("close:files");
        s.place_preview("files", 640., 144.);
        s.place_preview("player", f32::NAN, 10.);
        assert_eq!(s.active(), Some("firefox"));
    }

    #[test]
    fn filtered_icons_reorder_independently_of_hidden_examples_and_focus() {
        let mut s = Samples::default();
        s.command("open");
        s.screen.filter = Some(false);
        s.command("show:files");
        s.command("screen:files");
        assert_eq!(s.active(), Some("firefox"));
        assert!(s.icon_slot("files").is_none());
        s.reorder_icon(0, 1);
        s.reorder_icon(0, usize::MAX);
        assert_eq!(s.icon_slot("chat"), Some((0, "chat")));
        assert_eq!(s.active(), Some("firefox"));
        s.screen.filter = None;
        assert_eq!(s.icon_slot("files"), Some((1, "files")));
        assert_eq!(s.icon_slot("firefox"), Some((2, "firefox")));
        s.command("clear");
        s.command("open");
        assert_eq!(s.icon_slot("firefox"), Some((0, "firefox")));
    }

    #[test]
    fn examples_are_opt_in_and_switch_only_within_the_preview() {
        let cfg = Settings::default();
        let mut s = Samples::default();
        assert!(view(&mut s, &cfg).layers.is_empty());
        s.command("open");
        s.command("open");
        assert_eq!(s.windows.len(), 6);
        assert_eq!(s.icons().count(), 6);
        s.command("switch:firefox");
        let v = view(&mut s, &cfg);
        for &id in &APPS[..GUIDE_COUNT] {
            assert!(
                v.hits
                    .iter()
                    .any(|h| h.action == format!("sample:show:{id}"))
            );
        }
        s.command("show:player");
        assert!(!s.dismiss());
        s.command("prev:player");
        s.command("play:player");
        s.command("next:firefox");
        assert!(s.player.paused);
        assert_eq!(s.player.track, 2);
        s.command("toggle:player");
        assert_eq!(s.active(), Some("firefox"));
        s.command("toggle:player");
        assert_eq!(s.active(), Some("player"));
        s.command("close:player");
        assert!(!s.icons().any(|(id, ..)| id == "player"));
        s.command("show:player");
        assert_eq!(s.active(), Some("firefox"));
        s.command("clear");
        assert!(s.is_empty());
        assert!(view(&mut s, &cfg).layers.is_empty());
        assert!(!s.player.paused);
    }

    #[test]
    fn drag_keeps_header_reachable_and_maximize_preserves_restore_bounds() {
        let mut s = Samples::default();
        let mut cfg = Settings::default();
        s.command("open");
        let initial = view(&mut s, &cfg);
        let first = &initial.layers[0];
        assert_eq!(first.key, "sample:firefox");
        assert!(matches!(first.effect, Effect::SampleWindow { .. }));
        assert_ne!(first.revision, 0);
        s.drag("drag:firefox", 5000., -500.);
        s.drag("drag:firefox", f32::NAN, 4.);
        let moved = view(&mut s, &cfg);
        assert_eq!(moved.layers[0].revision, first.revision);
        let normal = Rect::new(640., 0., 640., 436.);
        assert_eq!(moved.layers[0].bounds, normal);
        s.command("max:firefox");
        assert!(s.maximized());
        s.drag("drag:firefox", -100., 8.);
        cfg.set_text("position", "Top");
        let edge = cfg.number("size") as f32 + 18.;
        assert_eq!(
            view(&mut s, &cfg).layers[0].bounds,
            Rect::new(5., edge, 1270., 795. - edge)
        );
        cfg.set_text("hide", "Always");
        assert_eq!(
            view(&mut s, &cfg).layers[0].bounds,
            Rect::new(5., 5., 1270., 790.)
        );
        s.command("min:firefox");
        assert!(!s.maximized());
        s.command("show:firefox");
        s.command("max:firefox");
        let restored = view(&mut s, &cfg);
        assert_eq!(restored.layers[0].bounds, normal);
        assert!(restored.layers[0].revision > first.revision);
    }

    #[test]
    fn screen_filter_does_not_destroy_or_raise_hidden_examples() {
        let mut cfg = Settings::default();
        cfg.set_text("screenMode", "Only its own");
        let mut s = Samples::default();
        s.command("open");
        view(&mut s, &cfg);
        s.command("screen:firefox");
        s.command("show:firefox");
        assert_eq!(s.active(), None);
        cfg.set_text("role", "Second screen");
        view(&mut s, &cfg);
        assert_eq!(s.active(), Some("firefox"));
        s.command("switch:firefox");
        assert!(s.dismiss());
        assert!(!s.dismiss());
    }

    #[test]
    fn preview_tools_leave_header_and_player_controls_reachable() {
        for width in [390., 1280.] {
            for position in ["Top", "Bottom"] {
                let mut cfg = Settings::default();
                cfg.set_text("position", position);
                cfg.set_text("role", "Second screen");
                cfg.set_text("screenMode", "Only its own");
                let mut s = Samples::default();
                s.command("open");
                s.command("show:player");
                s.command("max:player");
                let mut v = View::new(width, 520., (-1., -1.), true);
                s.draw(&mut v, &cfg);
                let tools = crate::panels::tools_rect(&v, position == "Top");
                for op in ["close", "max", "next", "switch"] {
                    let action = format!("sample:{op}:player");
                    let hit = v.hits.iter().find(|h| h.action == action).unwrap();
                    let intersection = tools.intersection(hit.rect);
                    assert!(intersection.width <= 0. || intersection.height <= 0.);
                }
            }
        }
    }
}
