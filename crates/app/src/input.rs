use crate::{
    desktop::{Desktop, Pins, Press, Shot},
    drag::{Drag, Source},
    panels::{menu, mixer, player, preferences, start, switcher},
    settings::PAGES,
};
use glass_platform::{
    catalog,
    files::{self, FileKind},
    guardian::tray::Anchor,
    session,
    sources::{self, Transport, Volume},
};
use glass_ui::{
    motion::Hop,
    view::{Event, Hit, Key, target},
};
use std::time::{Duration, Instant};

mod access;
mod fields;
mod file_hover;
pub(crate) use file_hover::FileHover;

fn confirmed_power(menu: Option<&str>, label: &str) -> Option<session::Action> {
    let pending = menu?.strip_prefix("reviewPower:")?;
    session::Action::parse(pending).filter(|op| op.label() == label)
}

fn toggle(list: &mut Vec<String>, name: &str) {
    if let Some(index) = list.iter().position(|s| s.eq_ignore_ascii_case(name)) {
        list.remove(index);
    } else {
        list.push(name.into())
    }
}

impl Pins {
    fn toggle_bar(&mut self, name: &str) {
        self.hidden.retain(|app| !app.eq_ignore_ascii_case(name));
        toggle(&mut self.bar, name);
    }
}

pub(crate) fn next_focus(hits: &[Hit], cursor: Option<usize>, reverse: bool) -> Option<usize> {
    let count = hits.len();
    let start = cursor.unwrap_or(if reverse { 0 } else { count.saturating_sub(1) });
    (1..=count)
        .map(|step| {
            if reverse {
                (start + count - step) % count
            } else {
                (start + step) % count
            }
        })
        .find(|&i| access::focusable(&hits[i].action))
}

fn preview_exit(event: &Event, action: &str, held: &mut bool) -> bool {
    match event {
        Event::Key(Key::Escape | Key::Enter | Key::Space, false, _) => true,
        Event::Down(hit, ..) => {
            *held = hit.as_ref().is_some_and(|h| h.action == action);
            false
        }
        Event::Up(hit, ..) => {
            std::mem::take(held) && hit.as_ref().is_some_and(|h| h.action == action)
        }
        Event::Cancel => {
            *held = false;
            false
        }
        _ => false,
    }
}

fn seek_position(unit: f32, duration: u32) -> Option<u32> {
    (unit.is_finite() && duration > 0)
        .then(|| (unit.clamp(0., 1.) * duration as f32).round() as u32)
}

fn auto_hide(mode: &str, maximized: bool) -> bool {
    mode == "Always" || mode == "When in the way" && maximized
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VolumeTarget {
    Player,
    System,
}

fn wheel_target(flyout: bool, over_player: bool, over_status: bool) -> Option<VolumeTarget> {
    if flyout || over_player {
        Some(VolumeTarget::Player)
    } else {
        over_status.then_some(VolumeTarget::System)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum MixerTarget {
    Session(u64),
    Example(usize),
}

fn mixer_id(command: &str) -> Option<MixerTarget> {
    match command.split_once(':')? {
        ("mixLevel", id) => Some(MixerTarget::Session(id.parse().ok()?)),
        ("exampleMixLevel", id) => Some(MixerTarget::Example(id.parse().ok()?)),
        _ => None,
    }
}

fn range(command: &str) -> Option<(i32, i32, &str)> {
    let mut p = command.strip_prefix("range:")?.splitn(3, ':');
    Some((p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?))
}

// Both targets have passed through the bar's page transform and any panel
// displacement. Use those final hit regions for mouse, keyboard and UIA alike.
pub(crate) fn tray_edge(hits: &[Hit], top: bool) -> Option<(f32, f32, f32)> {
    let bounds = |name| {
        hits.iter()
            .find(|hit| hit.action == name)
            .map(|hit| hit.rect)
    };
    let button = bounds("hiddenIcons")?;
    let pill = bounds("clockHome")?;
    let x = button.x + button.width * 0.5;
    let y = button.y + button.height * 0.5;
    pill.contains(x, y)
        .then_some((x, y, if top { pill.y + pill.height } else { pill.y }))
}

fn text_target(action: &str) -> bool {
    matches!(
        action,
        "query"
            | "wd:input"
            | "wd:news:label"
            | "wd:news:address"
            | "home:find"
            | "home:task"
            | "home:newClip"
    ) || ["edit:", "home:minutes:", "home:event:"]
        .iter()
        .any(|prefix| action.starts_with(prefix))
}

impl Desktop {
    pub(crate) fn open_accounts(&mut self, account: Option<preferences::Account>) {
        self.command("settings:Accounts");
        self.selected_account = account;
    }

    pub(crate) fn command_focused(&self) -> bool {
        self.focus
            .and_then(|i| self.actions.get(i))
            .is_some_and(|h| !text_target(&h.action))
    }

    pub(crate) fn open(&mut self, panel: &str) {
        if matches!(panel, "chatgpt" | "widget:ai") && !self.cfg.enabled(crate::plugins::CODEX.key)
        {
            self.banner("Enable Codex in Plugins first.");
            return;
        }
        if panel == "gmail" {
            self.gmail.acknowledge();
            self.toast.take_if(|(title, ..)| *title == "Gmail");
        }
        self.review_removal = false;
        self.layout_review = None;
        self.welcome_open = false;
        self.selected_account = None;
        self.account_guide = None;
        self.selected_pill = None;
        self.selected_display = None;
        if !cfg!(test) && panel == "settings" && self.panel != panel {
            self.sign_in.refresh();
        }
        if !(self.panel.split(':').next() == Some("quick")
            && panel.split(':').next() == Some("quick"))
        {
            self.panel_source = None;
        }
        self.mixer_close = None;
        self.save_field();
        self.field.clear();
        self.pending_focus = None;
        if self.panel != panel {
            if self.panel == "overflow" {
                self.tray_buttons.clear();
            }
            self.cancel_sample_shot();
            let event = match panel {
                "" => "panel.closed",
                "start" => "panel.start",
                "settings" => "panel.settings",
                "player" => "panel.player",
                "chatgpt" => "panel.chatgpt",
                "switch" => "panel.switch",
                "quick:Mixer" => "panel.mixer",
                _ if panel.starts_with("quick:") => "panel.quick",
                _ => "panel.other",
            };
            glass_platform::diagnostics::record(event, 0);
            self.home.reset_scroll();
        }
        if !panel.is_empty() {
            self.page_revision = self.page_revision.wrapping_add(1).max(1);
        }
        self.media
            .show_mixer(panel == "quick:Mixer" && !self.devices.preview);
        if self.panel == "player" {
            self.player.leave();
        }
        if self.panel == "shot" {
            self.home.command("home:discardSketch")
        }
        self.widgets.command("wd:done");
        self.home.command("home:blur");
        self.home.seek_preview = None;
        self.pressed = None;
        self.panel = panel.into();
        if panel == "player" && self.cfg.enabled(crate::plugins::SPOTIFY.key) {
            self.player
                .enter(self.media.spotify_only() && !self.local.active());
        }
        self.clip_history = (panel == "history")
            .then(|| Box::new(crate::panels::history::History::open(&self.cfg)));
        self.settings_search = Default::default();
        self.start_search = Default::default();
        self.start_page = Default::default();
        self.switch_filter = Default::default();
        self.chatgpt.sync(
            &self.cfg,
            panel,
            false,
            self.codex_running,
            self.gaming.during(&self.cfg, self.game_active || self.game),
        );
        if panel == "clips" {
            self.home.command("home:find")
        }
        self.query.clear();
        self.selected = if panel == "switch" && switcher::count(self) > 1 {
            1
        } else {
            0
        };
        self.scroll = 0.;
        if panel == "switch" {
            self.refresh_switcher();
            self.scroll = switcher::scroll_to_selected(self);
        }
        self.focus = None;
        self.tooltip = None;
        self.menu = None;
        self.pin_volume = false;
        self.volume = false;
        if !self.should_hide_bar(self.display) || panel == "start" {
            self.hidden = false;
        }
        self.last_seen = Instant::now();
        if panel == "home" {
            self.toast = None
        }
    }

    // A rejected edit must never send a pending Connect click to the previous ID.
    fn save_field(&mut self) -> bool {
        let key = std::mem::take(&mut self.edit);
        if key.is_empty() {
            return true;
        }
        self.field.clear();
        if key == "gmailApp" {
            let value = self.draft.value.trim();
            if self.cfg.text(&key) == value {
                return true;
            }
            if self.cfg.enabled("gmailLink") || self.gmail.busy() || self.gmail.connected() {
                self.banner("Disconnect Gmail before changing its client ID.");
                return false;
            }
            if !value.is_empty() && !glass_platform::gmail::valid_client_id(value) {
                self.banner(
                    "Use the public Desktop app client ID ending in .apps.googleusercontent.com.",
                );
                return false;
            }
            self.cfg.set_text(&key, value);
            self.changed = true;
            return true;
        }
        if matches!(key.as_str(), "discordApp" | "spotifyApp") {
            let value = self.draft.value.trim();
            if self.cfg.text(&key) == value {
                return true;
            }
            self.cfg.set_text(&key, value);
            if self.cfg.text(&key) != value {
                self.banner(if key == "discordApp" {
                    "Use the numeric Discord application ID."
                } else {
                    "Use the 32-character Spotify client ID."
                });
                return false;
            }
            if key == "discordApp" && self.cfg.enabled("discordLink") {
                self.cfg.toggle("discordLink");
                let _ = self.discord.command("unlink");
            } else if key == "spotifyApp"
                && let Err(reason) = self.disconnect_spotify()
            {
                self.changed = true;
                self.banner(reason);
                return false;
            }
            self.changed = true;
            return true;
        }
        if crate::settings::colour_field(&key) {
            let value = self.draft.value.trim();
            if value.is_empty() {
                self.cfg.reset_colour(&key);
            } else if glass_ui::style::parse_hex(value).is_some() {
                self.cfg.set_text(&key, value);
            } else {
                self.banner("Use a six-digit colour like #4285FF, or clear the field to reset it.");
                return false;
            }
            self.changed = true;
            return true;
        }
        self.cfg.set_text(&key, &self.draft.value);
        if self.cfg.text(&key) != self.draft.value {
            self.banner("Check the value and try again");
            return false;
        }
        self.changed = true;
        true
    }

    fn widget_change(&mut self) {
        self.changed = true;
        self.home.set_agenda(self.widgets.agenda());
    }

    fn apply_widget_background(&mut self) {
        if let Some(value) = self.cfg.extra("desktops") {
            self.widgets.restore(value)
        }
        self.changed = true;
    }

    pub fn volume_focused(&self) -> bool {
        self.panel.is_empty()
            && !self.volume_dismissed
            && self
                .focus
                .and_then(|i| self.actions.get(i))
                .is_some_and(|hit| {
                    matches!(
                        hit.action.as_str(),
                        "speaker" | "playerVolume" | "playerMute"
                    )
                })
    }

    pub fn player_volume(&self) -> Option<Volume> {
        self.track.as_ref()?;
        if self.local.active() {
            self.local.volume()
        } else {
            self.media.player_volume()
        }
    }

    fn seek(&mut self, seconds: u32) {
        let sent = if self.local.active() {
            self.local.seek(seconds)
        } else {
            self.media.seek(seconds)
        };
        if !sent {
            self.banner("Seeking unavailable")
        }
    }

    fn volume_level(&mut self, player: bool, level: f32) {
        let percent = level.round().clamp(0., 100.) as u8;
        let sent = if !player && self.devices.preview {
            self.devices.set_volume(percent);
            true
        } else if !player {
            self.media.set_system_volume(percent)
        } else if self.local.active() {
            self.local.set_volume(percent)
        } else {
            self.media.set_player_volume(percent)
        };
        if !sent {
            self.banner("Volume control unavailable")
        } else if !player && self.panel.is_empty() {
            self.meter = Some((
                percent,
                Instant::now() + std::time::Duration::from_millis(1500),
            ));
            self.last_seen = Instant::now();
        }
    }

    fn adjust(&mut self, hit: &Hit, x: f32, y: f32) {
        let r = hit.rect;
        let unit = ((x - r.x) / r.width).clamp(0., 1.);
        match hit.action.as_str() {
            action if let Some(id) = action.strip_prefix("discord:volume:") => {
                if let Err(message) = self.discord.volume(id, (unit * 200.).round() as u16) {
                    self.banner(message);
                }
            }
            "seek" => {
                self.home.seek_preview = self
                    .track
                    .as_ref()
                    .filter(|t| t.can_seek)
                    .and_then(|t| seek_position(unit, t.duration));
            }
            "master" => self.volume_level(false, unit * 100.),
            "exampleLevel" if self.devices.preview => {
                self.devices.set_volume((unit * 100.).round() as u8)
            }
            "brightness" => self.brightness = 10 + (90. * unit).round() as u8,
            "appLevel" => self.volume_level(true, unit * 100.),
            cmd if cmd.starts_with("wd:range:") => {
                self.widgets.adjust(hit, x);
                self.changed = true;
            }
            "playerVolume" => self.volume_level(true, (1. - (y - r.y) / r.height) * 100.),
            cmd if let Some(id) = mixer_id(cmd) => {
                self.set_mixer_level(id, unit * 100.);
            }
            cmd => {
                if let Some((min, max, key)) = range(cmd) {
                    if key.starts_with("opacity:") && self.cfg.enabled("unifiedOpacity") {
                        return;
                    }
                    self.cfg
                        .set_number(key, min + ((max - min) as f32 * unit).round() as i32);
                    if key.starts_with("opacity:") {
                        self.apply_widget_background()
                    }
                    self.changed = true;
                }
            }
        }
    }

    fn mixer_volume(&self, target: MixerTarget) -> Option<Volume> {
        if self.panel != "quick:Mixer" {
            return None;
        }
        match target {
            MixerTarget::Example(i) if self.devices.preview => {
                Some(self.example_mix.row(i)?.volume)
            }
            MixerTarget::Session(id) if !self.devices.preview => self
                .media
                .mixer_rows()?
                .iter()
                .find(|r| r.id == id)
                .map(|r| r.volume),
            _ => None,
        }
    }

    fn set_mixer_level(&mut self, target: MixerTarget, value: f32) {
        if self.panel != "quick:Mixer" {
            return;
        }
        match target {
            MixerTarget::Example(i) if self.devices.preview => {
                self.changed |= self.example_mix.adjust(i, Some(value));
            }
            MixerTarget::Session(id)
                if !self.devices.preview
                    && !self
                        .media
                        .set_app_volume(id, value.round().clamp(0., 100.) as u8) =>
            {
                self.banner("That audio session is no longer available");
            }
            _ => {}
        }
    }

    fn step_mixer_level(&mut self, target: MixerTarget, delta: f32) {
        if let Some(v) = self.mixer_volume(target) {
            self.set_mixer_level(target, f32::from(v.percent) + delta);
        }
    }

    fn custom_icon(&mut self, name: &str) -> Result<(), String> {
        if self.apps.position(name).is_none() && !self.windows.iter().any(|w| w.matches_app(name)) {
            return Err("That app is no longer available.".into());
        }
        let Some(path) = files::choose(FileKind::Picture)? else {
            return Ok(());
        };
        let icon = files::checked_picture(&path)?;
        let retained = self
            .custom_icons
            .iter()
            .filter(|(key, _)| !key.eq_ignore_ascii_case(name))
            .map(|(_, image)| image.len())
            .sum::<usize>();
        if retained + icon.len() > 16 * 1024 * 1024 {
            return Err(
                "Custom icons have a 16 MiB session limit. Choose a smaller picture.".into(),
            );
        }
        self.custom_icons
            .retain(|key, _| !key.eq_ignore_ascii_case(name));
        self.custom_icons.insert(name.to_owned(), icon);
        Ok(())
    }

    pub(crate) fn show_shot(&mut self, image: std::sync::Arc<[u8]>) {
        let (w, h) = self.size;
        let from = self.panel_bounds.unwrap_or(glass_ui::view::Rect::new(
            w * 0.3,
            h * 0.22,
            w * 0.4,
            h * 0.45,
        ));
        let started = Instant::now();
        self.shot = Some(Shot {
            image,
            from,
            started,
            expires: started
                + Duration::from_millis(self.cfg.number("seconds") as u64 * 1000 + 560),
        });
        self.toast = None;
        self.open("")
    }

    fn file(&mut self, cmd: &str) -> Result<(), String> {
        if cmd == "exportLayout" {
            if let Some(folder) = files::choose_layout_folder()? {
                let name = crate::settings::PortableLayout::export(&self.cfg, &folder)?;
                self.banner(format!("Saved {name}"));
            }
            return Ok(());
        }
        if cmd == "loadAudio" {
            let paths = files::choose_audio()?;
            if paths.is_empty() {
                return Ok(());
            }
            self.local.open_queue(&paths)?;
            self.home.local_audio = true;
            self.track = self.local.current(&self.media);
            if self.panel != "player" {
                self.open("home");
            }
            self.banner(format!("Local audio loaded · {}", paths.len()));
            return Ok(());
        }
        let kind = match cmd {
            "browseExe" if !self.catalog_ready() => {
                return Err("The app list is still loading".into());
            }
            "browseExe" => FileKind::App,
            "importLayout" => FileKind::Layout,
            "importPill" => FileKind::Pill,
            "loadEdition" => FileKind::Edition,
            _ => FileKind::Picture,
        };
        let Some(path) = files::choose(kind)? else {
            return Ok(());
        };
        match cmd {
            "importLayout" => {
                let layout = crate::settings::PortableLayout::read(&path)?;
                self.command("settings:General");
                self.layout_review = Some(Box::new(layout));
            }
            "browseExe" => {
                let mut saved = self
                    .cfg
                    .extra("localApps")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!({}));
                let (index, name) = catalog::add(&path, &mut saved)
                    .ok_or("Cannot save app. Check the name, local file, shortcut arguments or 128-app limit.")?;
                if index == self.apps.len() {
                    let mut apps = std::mem::take(&mut self.apps).to_vec();
                    apps.push(name.clone());
                    self.set_apps(apps);
                }
                if self.apps.get(index) != Some(&name) {
                    return Err("The app list changed. Reopen the chooser.".into());
                }
                self.cfg.set_extra("localApps", saved);
                self.widgets.command(&format!("wd:add:{name}"));
                self.widgets.command("wd:done");
                self.widget_change();
            }
            "importPill" => {
                use std::io::Read;
                let (file, size) = files::open_file(&path, kind)?;
                let limit = crate::extensions::MAX_BYTES as u64;
                if size > limit {
                    return Err("Choose a pill file no larger than 4 KB.".into());
                }
                let mut bytes = Vec::with_capacity(size as usize);
                file.take(limit + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|_| "Glass could not read this pill file.")?;
                let (id, new) = self.cfg.import_pill(&bytes)?;
                if new {
                    self.gaming.imported(id, &self.cfg);
                }
                self.changed = true;
                self.command("settings:Pills");
                self.selected_pill = Some(id);
                self.banner(if new {
                    "Pill imported. It appears where there is room on the bar."
                } else {
                    "Pill updated. Your display settings were kept."
                });
            }
            "loadEdition" => {
                self.widgets.load_edition(&path)?;
                self.widgets.command("wd:done");
            }
            "importPicture" => {
                self.home.add_picture(files::checked_picture(&path)?)?;
                self.open("clips");
                self.banner("Picture added to Stash")
            }
            _ => self.custom_wallpaper(files::checked_picture(&path)?),
        }
        Ok(())
    }

    fn hop(&mut self, id: isize, kind: Hop) {
        let sequence = self.hop.map_or(1, |(_, seq, _)| seq.wrapping_add(1));
        self.hop = Some((id, sequence, kind));
    }

    pub(crate) fn window_activated(&mut self, id: isize) {
        if let Some(window) = self.windows.iter().find(|window| window.id == id)
            && window.has_app_name()
        {
            self.widgets.launched(&window.app);
            self.changed = true;
        }
        self.hop(id, Hop::Activate);
    }

    // Only called after a matching pointer press and release on the confirmation.
    fn confirm_mixer_close(&mut self, arg: &str) {
        let Some(prompt) = self.mixer_close.take() else {
            return;
        };
        if self.panel != "quick:Mixer"
            || self.devices.preview
            || self.menu.is_some()
            || arg.parse::<u64>().ok() != Some(prompt.id)
        {
            return;
        }
        let current = self
            .media
            .mixer_rows()
            .is_some_and(|rows| prompt.valid(&rows));
        if !current || !self.media.force_close_app(prompt.id) {
            self.banner("Could not request force close. Check the app and try again.");
        }
        self.block_click = Some(Instant::now() + Duration::from_millis(350));
    }

    fn use_notification_icon(&mut self, index: usize, context: bool) {
        if self.panel != "overflow" {
            return;
        }
        if self.tray_buttons.invoke(index, context) {
            self.open("");
        } else {
            self.banner("Icon unavailable. Try Open Windows tray.");
        }
    }

    pub(crate) fn command(&mut self, action: &str) {
        let reviewed = std::mem::take(&mut self.review_removal);
        let layout = self.layout_review.take();
        if self.panel == "settings" {
            self.settings_search = Default::default();
        }
        if self.panel.is_empty() && self.menu.is_none() && self.focus.is_some() {
            self.opener = Some(action.into());
        }
        let previous_menu = self.menu.take();
        let menu_key = previous_menu.as_ref().map(|(key, ..)| key.as_str());
        self.menu_scroll = 0.;
        self.focus = None;
        let (key, arg) = action.split_once(':').unwrap_or((action, ""));
        let index = arg.parse::<usize>().ok();
        match key {
            "startAll" if self.panel == "start" => start::show_all(self),
            "startTasks" if self.panel == "start" => {
                self.open("home");
                self.home.command("home:tasks");
            }
            "startPhotos" if self.panel == "start" => {
                self.open("");
                if self.overlay {
                    self.command("system:pictures");
                }
            }
            "startFolder" | "startPin" if self.panel == "start" => {
                start::folders::command(self, key, arg);
            }
            "menuStart" | "menuSearch" | "menuClips" => {
                self.open(if key == "menuClips" { "clips" } else { "start" });
                self.panel_source = Some("menubar");
            }
            "close" => self.open(""),
            "notificationCentre" => {
                self.open("");
                if !self.overlay || !self.hidden_icons.open_notifications() {
                    self.banner("Press Win+N to open Windows Notification Centre.");
                }
            }
            "hiddenIcons" => {
                if self.panel == "overflow" {
                    self.open("");
                } else {
                    self.open("overflow");
                    if !self.tray_buttons.refresh() {
                        self.banner("Cannot load icons. Try Open Windows tray.");
                    }
                }
                self.tray_hint_dismissed = true;
                self.hint_due = false;
            }
            "notifyIcon" => {
                if let Some(index) = index {
                    self.use_notification_icon(index, false);
                }
            }
            "windowsTray" if self.panel == "overflow" => {
                let top = self.top();
                let anchor = tray_edge(&self.actions, top).and_then(|(x, y, edge)| {
                    let display = self.display?;
                    let center = display.screen_point(self.size, (x, y))?;
                    let (_, edge_y) = display.screen_point(self.size, (x, edge))?;
                    Some(Anchor {
                        center,
                        edge_y,
                        top,
                    })
                });
                self.open("");
                self.tray_hint_dismissed = true;
                self.hint_due = false;
                if !self.hidden_icons.open(anchor, self.tray_motion) {
                    self.banner("Could not start the Windows hidden icons request.");
                }
            }
            "customPill" | "pillRow" => {
                let (id, row) = arg.split_once(':').unzip();
                let id = id.unwrap_or(arg);
                if let Some(pill) = self.cfg.custom_pill(id)
                    && let Some(slot) = self.cfg.pill_id(id)
                    && self.cfg.pill_active(id)
                {
                    let target = match key {
                        "pillRow" if self.panel == slot && self.panel_source == Some(slot) => {
                            let Some(dest) = row
                                .and_then(|s| s.parse().ok())
                                .and_then(|i| pill.destination(i))
                            else {
                                return;
                            };
                            dest
                        }
                        "customPill" if row.is_none() => {
                            if pill.has_panel() {
                                slot
                            } else {
                                pill.action()
                            }
                        }
                        _ => return,
                    };
                    let source = Some(slot);
                    let panel = if target == "settings:Pills" {
                        "settings"
                    } else {
                        target
                    };
                    if self.panel == panel && self.panel_source == source {
                        self.open("");
                    } else {
                        if target == "settings:Pills" {
                            self.command(target);
                        } else {
                            self.open(target);
                        }
                        self.panel_source = source;
                    }
                }
            }
            "clockHome" | "trayQuick" => {
                let (page, source) = if key == "clockHome" {
                    let panel = match self.cfg.text("clockClick") {
                        "Calendar" => "calendar",
                        "Quick settings" => "quick",
                        _ => "home",
                    };
                    (panel, "status")
                } else {
                    ("quick:Tray", "tray")
                };
                if self.panel == page && self.panel_source == Some(source) {
                    self.open("");
                } else {
                    self.open(page);
                    self.panel_source = Some(source);
                }
            }
            "quit" => self.quit = true,
            "history" if arg.is_empty() => self.open("history"),
            "history" if self.panel == "history" => {
                if let Some(history) = &mut self.clip_history {
                    self.changed |= history.command(arg, &mut self.cfg, &mut self.scroll);
                }
            }
            "changeStartup" if self.panel == "settings" => self.sign_in.toggle(),
            "uninstall" if self.panel == "settings" && glass_platform::packaged() == Some(true) => {
                self.open("settings");
                self.remove_via_setup = sources::CloseRequests::needs_setup_for_removal();
                self.review_removal = true;
                self.block_click = Some(Instant::now() + Duration::from_millis(350));
            }
            "cancelRemoval" => {}
            "manageSetup"
                if reviewed
                    && self.panel == "settings"
                    && glass_platform::guardian::installed_desktop() =>
            {
                use glass_platform::updates::{Request, Status};
                if matches!(self.updates.status(), Status::Pending(_)) {
                    self.banner("Wait for the current update check to finish.");
                } else {
                    self.banner("Verifying Glass Setup…");
                    self.updates.start(Request::Manage);
                }
            }
            "exitForSetup"
                if reviewed
                    && self.remove_via_setup
                    && self.panel == "settings"
                    && glass_platform::packaged() == Some(true) =>
            {
                self.quit = true;
            }
            "confirmRemoval"
                if reviewed
                    && !self.remove_via_setup
                    && self.panel == "settings"
                    && glass_platform::packaged() == Some(true) =>
            {
                if sources::CloseRequests::needs_setup_for_removal() {
                    self.remove_via_setup = true;
                    self.review_removal = true;
                    self.banner("Use Glass Setup to check administrator close permission.");
                } else if catalog::system_page("system:installed") {
                    self.quit = true;
                } else {
                    glass_platform::diagnostics::failure("settings.installed", 0);
                    self.banner("Windows could not open Installed apps. Glass is still running.");
                }
            }
            "desktop" => self.set_overlay(!self.overlay),
            "fullscreen" => self.toggle_fullscreen(),
            "night" => self.night = !self.night,
            "game" | "suspend" => {
                if self.overlay {
                    self.set_overlay(false);
                }
                self.open("");
                self.preview_held = false;
                self.opener = None;
                self.hover.clear();
                self.widgets.command("wd:release");
                self.game = key == "game";
                self.suspended = !self.game;
                if self.suspended && !self.local.pause() {
                    self.stop_local();
                }
            }
            "stopGame" | "resume" => {
                self.preview_held = false;
                self.game = false;
                self.suspended = false;
                self.last_seen = Instant::now();
                if key == "resume" {
                    self.command("reveal")
                }
            }
            "player" | "hardware" | "gaming" if arg.is_empty() => {
                self.open(if self.panel == key { "" } else { key });
            }
            "gaming" => self.changed |= self.gaming.command(arg, &self.cfg),
            "guideBack" if self.panel == "guide" => {
                if let Some(guide) = self.account_guide.take() {
                    guide.back(self);
                }
            }
            "setupAccount" | "manageAccount"
                if self.panel == "settings" || self.account_guide.is_some() =>
            {
                if let Some(account) = preferences::Account::parse(arg) {
                    self.open_accounts(Some(account));
                }
            }
            "accountBack" if self.panel == "settings" => self.open_accounts(None),
            "accountDone" if self.panel == "settings" => self.open(""),
            "openGmail" if self.cfg.pill_active("gmail") => {
                self.open(if self.panel == "gmail" { "" } else { "gmail" });
            }
            "gmail" if arg == "cancel" && self.panel == "settings" => {
                if self.gmail.interactive() && !self.cfg.enabled("gmailLink") {
                    match self.gmail_action("disconnect") {
                        Ok(()) => {
                            self.banner("Gmail sign-in stopped. You can close the browser tab.")
                        }
                        Err(reason) => self.banner(reason),
                    }
                }
            }
            "gmail" if matches!(self.panel.as_str(), "settings" | "gmail") => {
                if let Err(reason) = self.gmail_action(arg) {
                    self.banner(reason);
                }
            }
            "openDiscord" if self.cfg.pill_active("discord") => {
                self.open(if self.panel == "discord" {
                    ""
                } else {
                    "discord"
                });
            }
            "accounts" if matches!(self.panel.as_str(), "settings" | "player" | "guide") => {
                match arg {
                    "spotify" | "discord" | "gmail" | "codex" => {
                        preferences::AccountGuide::open(self, arg)
                    }
                    "cancel" if self.panel == "settings" && self.player.spotify.authorizing() => {
                        if let Err(reason) = self.player.spotify.cancel_sign_in() {
                            self.banner(reason);
                        }
                    }
                    "disconnect" if self.panel == "settings" => match self.disconnect_spotify() {
                        Ok(()) => self.banner("Spotify disconnected on this PC."),
                        Err(reason) => self.banner(reason),
                    },
                    "library" if !self.cfg.enabled(crate::plugins::SPOTIFY.key) => {
                        self.banner("Enable Spotify in Plugins first.")
                    }
                    "library"
                        if self.panel == "settings"
                            && (self.selected_account == Some(preferences::Account::Spotify)
                                || self.cfg.default_client("spotifyApp").is_some())
                            && !self.cfg.enabled("spotifyLink")
                            && !self.player.spotify.connected() =>
                    {
                        if self.selected_account != Some(preferences::Account::Spotify) {
                            self.open_accounts(Some(preferences::Account::Spotify));
                        }
                        if self.player.spotify.busy() {
                            return;
                        }
                        if !self.overlay || !self.writable || cfg!(test) {
                            self.banner("Use Glass on the desktop with writable settings to connect Spotify.");
                        } else if let Err(reason) = self.player.start_sign_in(&mut self.cfg) {
                            self.banner(reason);
                        } else {
                            self.changed = true;
                        }
                    }
                    "library" => {
                        self.open("player");
                        let action = if self.cfg.enabled("spotifyLink")
                            || self.player.spotify.connected()
                            || self.player.spotify.busy()
                        {
                            "library"
                        } else {
                            "setup"
                        };
                        if let Err(reason) = player::command(self, action) {
                            self.banner(reason);
                        } else if action == "setup"
                            && !self.query.is_empty()
                            && let Err(reason) = player::command(self, "connect")
                        {
                            self.banner(reason);
                        }
                    }
                    _ => {}
                }
            }
            "discord" if self.panel == "discord" || self.panel == "settings" => {
                let result = match arg {
                    "connect" => {
                        if !self.cfg.enabled(crate::plugins::DISCORD.key)
                            || self.discord.pending()
                            || self.cfg.enabled("island:discord")
                                && !self.cfg.pill_active("discord")
                        {
                            return;
                        }
                        if self.panel == "settings"
                            && self.selected_account != Some(preferences::Account::Discord)
                            && self.cfg.default_client("discordApp").is_some()
                        {
                            self.open_accounts(Some(preferences::Account::Discord));
                        }
                        let id = self.cfg.sign_in_client("discordApp");
                        if id.is_empty() {
                            self.open_accounts(Some(preferences::Account::Discord));
                            self.banner(
                                "Add your application ID. Open the Discord guide for help.",
                            );
                            return;
                        }
                        if !self.overlay || !self.writable || cfg!(test) {
                            self.banner("Use Glass on the desktop with writable settings to connect Discord.");
                            return;
                        }
                        self.discord.connect(id)
                    }
                    "unlink" if self.panel == "settings" => self.discord.command(arg),
                    "cancel" if self.discord.pending() || self.discord.snapshot().connecting => {
                        self.discord.command(arg)
                    }
                    "unlink" | "cancel" => return,
                    _ if self.panel == "discord" => self.discord.command(arg),
                    _ => return,
                };
                if let Err(reason) = result {
                    self.banner(reason);
                    return;
                }
                if arg == "unlink" && self.cfg.enabled("discordLink") {
                    self.cfg.toggle("discordLink");
                    self.changed = true;
                    self.open_accounts(Some(preferences::Account::Discord));
                }
            }
            "openChatGPT" if self.codex_running && self.cfg.pill_active("chatgpt") => {
                self.open(if self.panel == "chatgpt" {
                    ""
                } else {
                    "chatgpt"
                });
            }
            "chatgpt" if self.panel == "chatgpt" && self.cfg.enabled(crate::plugins::CODEX.key) => {
                match self.chatgpt.command(arg) {
                    Ok(()) if arg.starts_with("open:") => self.open(""),
                    Ok(()) => {}
                    Err(message) => self.banner(message),
                }
            }
            "hardware" => {
                if let Some(index) = index {
                    self.scroll = self.monitor.expand(index);
                }
            }
            "music" if self.panel == "player" => {
                if let Err(message) = player::command(self, arg) {
                    self.banner(message);
                }
            }
            "switch" | "start" | "home" | "calendar" | "quick" | "clips" | "guide" | "widget"
                if key != "home" || arg.is_empty() =>
            {
                if self.panel == action {
                    self.open("")
                } else {
                    self.open(action)
                }
            }
            "device" => self.device_command(arg),
            "tileSlot" | "tilePick" | "tileReset" => self.edit_shortcuts(key, index),
            "pickColor" if self.panel == "quick" && arg.is_empty() => {
                let initial =
                    crate::settings::colours::preview(&self.cfg, "accent", self.light_mode);
                match files::pick_color(initial) {
                    Ok(Some(rgb)) => {
                        let value = format!("#{rgb:06X}");
                        if glass_platform::clipboard::copy_selection(&value) {
                            self.banner(format!("Copied {value}"));
                        } else {
                            self.banner("Could not copy the colour");
                        }
                    }
                    Ok(None) => {}
                    Err(message) => self.banner(message),
                }
            }
            "pickColor" | "pickStripColor" if self.panel == "settings" => {
                let field = match (key, arg) {
                    ("pickStripColor", _) => "stripColor",
                    (_, "") => "accent",
                    (_, id) if crate::settings::colour_field(id) => id,
                    _ => return,
                };
                let rgb = crate::settings::colours::preview(&self.cfg, field, self.light_mode);
                match files::pick_color(rgb) {
                    Ok(Some(color)) => {
                        self.cfg.set_text(field, &format!("#{color:06x}"));
                        self.changed = true;
                    }
                    Ok(None) => {}
                    Err(message) => {
                        self.banner(message);
                    }
                }
            }
            "resetColour" if self.panel == "settings" && crate::settings::colour_field(arg) => {
                self.cfg.reset_colour(arg);
                self.changed = true;
            }
            "clearColours" if self.panel == "settings" => {
                crate::settings::colours::clear(&mut self.cfg);
                self.changed = true;
            }
            "installNotice" | "dismissUpdate" | "muteUpdates" => {
                self.handle_update_prompt(key, arg)
            }
            "checkUpdate" | "stageUpdate" | "reviewUpdate" | "applyUpdate"
                if self.panel == "settings" =>
            {
                self.request_update(key);
            }
            "author" if self.panel == "settings" => {
                if glass_platform::public_web::open_author_profile(arg) {
                    self.open("");
                } else {
                    self.banner("Could not open the author’s page in your browser.");
                }
            }
            "openReleases" if self.panel == "settings" => {
                let releases = glass_platform::public_web::PublicUrl::parse(
                    "https://github.com/deklol/Glass/releases",
                );
                if let Some(url) = releases
                    && url.open().is_ok()
                {
                    self.open("");
                } else {
                    self.banner("Could not open the Glass releases page in your browser.");
                }
            }
            "copyPill" if self.panel == "settings" => {
                if glass_platform::clipboard::copy_selection(crate::extensions::TEMPLATE) {
                    self.banner("Pill template copied. Save it as a .json file to customise it.");
                } else {
                    self.banner("Clipboard busy. Try copying the template again.");
                }
            }
            "cancelLayout" => {}
            "applyLayout" if self.panel == "settings" => {
                if let Some(layout) = layout {
                    match layout.apply(&mut self.cfg) {
                        Ok(()) => {
                            self.changed = true;
                            self.banner("Layout applied");
                        }
                        Err(reason) => self.banner(reason),
                    }
                }
            }
            "importPill" | "exportLayout" | "importLayout" if self.panel == "settings" => {
                if let Err(message) = self.file(action) {
                    self.banner(message);
                }
            }
            "pairFeed" | "copyFeed" | "unpairFeed"
                if self.panel == "settings"
                    && self.selected_pill == Some(arg)
                    && self.query.is_empty() =>
            {
                if let Err(reason) = self.feed_action(key, arg) {
                    self.banner(reason);
                }
            }
            "removePill"
                if self.panel == "settings"
                    && self.selected_pill == Some(arg)
                    && self.query.is_empty() =>
            {
                if self.cfg.remove_pill(arg) {
                    self.gaming.forget(arg);
                    self.changed = true;
                    self.command("settings:Pills");
                    self.banner("Pill removed. Your JSON file is unchanged.");
                }
            }
            "editDisplay" if self.panel == "settings" && self.cfg.connected(arg) => {
                self.command("settings:Displays");
                self.selected_display = Some(arg.to_owned());
            }
            "resetDisplay"
                if self.panel == "settings" && self.selected_display.as_deref() == Some(arg) =>
            {
                self.cfg.reset_display(arg);
                self.changed = true;
            }
            "configurePill" => {
                if let Some(id) = self.cfg.pill_id(arg) {
                    self.command("settings:Pills");
                    self.selected_pill = Some(id);
                }
            }
            "allPills" if self.panel == "settings" => self.command("settings:Pills"),
            "dockMissing" => self.banner(format!("{arg} · Unavailable")),
            "wd" if let Some(date) = arg.strip_prefix("events:") => {
                self.open("home");
                if self.home.focus_date(date) {
                    if !self.cfg.enabled("calendar") {
                        self.cfg.toggle("calendar");
                        self.changed = true;
                    }
                    self.pending_focus = Some(format!("home:event:{date}"));
                } else {
                    self.banner("This date is unavailable");
                }
            }
            "wd" => {
                if !self.panel.is_empty() {
                    self.open("")
                }
                self.widgets.command(action);
                self.widget_change();
            }
            "home" => {
                self.home.command(action);
                if matches!(arg, "extendTimer" | "pause" | "stop") {
                    self.changed |= self.cfg.enabled("resumeTimer");
                    return;
                }
                if matches!(arg, "clockMode" | "watch" | "split" | "resetWatch") {
                    return;
                }
                if arg.starts_with("clip:") {
                    self.open("clips")
                }
                if arg.starts_with("timer:") && self.panel == "start" {
                    self.open("")
                }
                self.widgets.set_agenda(self.home.agenda());
                self.changed = true;
            }
            "settings" | "page" => {
                let page = if key == "page" {
                    index
                } else {
                    PAGES.iter().position(|name| *name == arg)
                };
                self.page = page.filter(|i| *i < PAGES.len()).unwrap_or(0);
                let height = if self.panel == "settings" {
                    self.panel_bounds
                        .map_or(620., |r| r.height / self.panel_zoom)
                } else {
                    ((self.size.1 - 90.) / (self.cfg.display_scale(self.display) as f32 / 100.))
                        .clamp(160., 620.)
                };
                self.nav_scroll = preferences::reveal_page(self.page, height, self.nav_scroll);
                self.cfg.set_extra("desktops", self.widgets.save());
                self.open("settings")
            }
            "edit" | "query" => self.focus_field(action),
            "text" => self.text_command(arg),
            "searchFiles" if self.panel == "start" && self.overlay && self.cfg.enabled("files") => {
                if catalog::search_files(&self.query) {
                    self.open("");
                } else {
                    self.banner("File Explorer could not open this search.")
                }
            }
            "picture" if self.panel == "widget:wallpaper" => {
                self.choose_wallpaper(arg);
                self.open("");
            }
            "pickStartPicture" if self.panel == "settings" => {
                let picture = files::choose(FileKind::Picture)
                    .and_then(|path| path.as_deref().map(files::checked_picture).transpose());
                match picture {
                    Ok(Some(image)) => match self.cfg.set_start_picture(image) {
                        Ok(()) => self.changed = true,
                        Err(reason) => self.banner(reason),
                    },
                    Ok(None) => {}
                    Err(reason) => self.banner(reason),
                }
            }
            "clearStartPicture" if self.panel == "settings" => {
                self.cfg.clear_start_picture();
                self.changed = true;
            }
            "set" => {
                if let Some((k, s)) = arg.split_once(':') {
                    if k == "wallpaper" {
                        self.choose_wallpaper(s);
                        return;
                    }
                    self.cfg.set_text(k, s);
                    self.changed = true;
                }
            }
            "toggle"
                if arg == "gmailAlerts"
                    && (self.cfg.enabled("gmailLink")
                        || self.gmail.connected()
                        || self.gmail.busy()
                        || self.gmail.remembered()) =>
            {
                self.banner("Disconnect Gmail first, then change alerts and reconnect.");
            }
            "toggle" => {
                self.cfg.toggle(arg);
                if crate::plugins::find(arg).is_some() {
                    self.stop_plugin(arg);
                }
                self.changed = true
            }
            "resetOpacity" => {
                self.cfg.reset_opacity(arg);
                self.apply_widget_background()
            }
            "reset" | "preset" => {
                self.cfg.preset(if key == "reset" { "reset" } else { arg });
                self.changed = true;
            }
            "alertsOn" => {
                use glass_platform::alerts::Status;
                match self.alerts.enable() {
                    Err(reason) => self.banner(reason),
                    Ok(()) if self.alerts.status() == Status::Listening => {
                        self.banner("Windows alerts on for this session")
                    }
                    Ok(()) => self.banner("Waiting for Windows permission"),
                }
            }
            "alertsOff" => {
                self.stop_alerts();
                self.banner("Windows alerts off · Cleared from Glass");
            }
            "usageDetails"
                if self.panel == "widget:ai"
                    && self.codex_running
                    && self.cfg.enabled(crate::plugins::CODEX.key) =>
            {
                self.open("chatgpt")
            }
            "forecast" if self.panel == "widget:weather" => self.insights.select_forecast(arg),
            "refreshPublic" if self.panel.strip_prefix("widget:") == Some(arg) => {
                if let Err(message) = self.insights.refresh(&self.cfg, arg) {
                    self.banner(message);
                }
            }
            "notification" => {
                self.open("");
                self.notify("Glass", "Test notification from Glass")
            }
            "notifications" => {
                self.open("home");
                self.home.command("home:notifications")
            }
            "clearRecent" => {
                self.pins.recent.clear();
                self.changed = true;
                self.banner("Recent apps cleared");
            }
            "clearClips" => {
                self.shot = None;
                self.home.command("home:clearClips");
                self.banner("Stash cleared")
            }
            "sample" if !self.overlay => {
                if arg.starts_with("show:") || arg.starts_with("close:") {
                    self.tooltip = None;
                }
                if arg == "open" {
                    if self.overlay {
                        self.set_overlay(false);
                    }
                    self.app_scroll = 0;
                    self.open("");
                }
                if let Some((op, id)) = arg.split_once(':')
                    && matches!(op, "toggle" | "min" | "show")
                    && let Some(target) = crate::desktop::samples::hop_id(id)
                {
                    let minimize =
                        op == "min" || op == "toggle" && self.samples.active() == Some(id);
                    self.hop(
                        target,
                        if minimize {
                            Hop::Minimize
                        } else {
                            Hop::Activate
                        },
                    );
                }
                self.samples.command(arg);
            }
            "clearWindows" => {
                self.samples.command("clear");
                self.banner("Temporary windows closed. Your Windows apps are unchanged.");
            }
            "clear" => {
                self.query.clear();
                self.selected = 0;
                self.scroll = 0.;
                if matches!(self.panel.as_str(), "settings" | "player") {
                    self.draft.begin("");
                    self.focus_field("query");
                }
            }
            "answer" => self.banner(format!("Result · {arg}")),
            "copyAnswer"
                if self.panel == "start"
                    && self
                        .start_search
                        .command(self.selected)
                        .as_deref()
                        .is_some_and(|s| s.strip_prefix("answer:") == Some(arg)) =>
            {
                self.banner(if glass_platform::clipboard::copy_selection(arg) {
                    "Result copied"
                } else {
                    "Could not copy the result"
                });
            }
            "reveal" => {
                self.open("");
                if self.cfg.enabled("animate") {
                    self.replay_at = Some(
                        Instant::now()
                            + std::time::Duration::from_secs_f32(0.35 / self.motion_speed()),
                    );
                }
            }
            "speaker" => {
                self.volume_dismissed = false;
                self.pin_volume = !self.pin_volume
            }
            "exampleMixMute" if self.panel == "quick:Mixer" && self.devices.preview => {
                if let Some(i) = index {
                    self.example_mix.adjust(i, None);
                }
            }
            "mixClose" if self.panel == "quick:Mixer" && !self.devices.preview => {
                self.mixer_close = self
                    .media
                    .mixer_rows()
                    .and_then(|rows| mixer::ClosePrompt::new(&rows, arg.parse().ok()?));
                if self.mixer_close.is_some() {
                    self.pending_focus = Some("mixCancel".into());
                } else {
                    self.banner("That app is no longer available to close.");
                }
            }
            "mixCancel" => self.mixer_close = None,
            "mixForce" => self.banner("Click Force close to confirm, or press Escape to cancel."),
            "mixMute" if self.panel == "quick:Mixer" && !self.devices.preview => {
                let target = arg.parse::<u64>().ok().and_then(|id| {
                    let rows = self.media.mixer_rows()?;
                    rows.iter()
                        .find(|row| row.id == id)
                        .map(|row| (id, !row.volume.muted))
                });
                if !target.is_some_and(|(id, mute)| self.media.mute_app(id, mute)) {
                    self.banner("That audio session is no longer available");
                }
            }
            "playerMute" => {
                let sent = if let Some(vol) = self.player_volume() {
                    if self.local.active() {
                        self.local.toggle_mute()
                    } else {
                        self.media.mute_player(!vol.muted)
                    }
                } else {
                    false
                };
                if !sent {
                    self.banner("Player volume unavailable")
                }
            }
            "mute" => {
                if !self
                    .media
                    .system_volume()
                    .is_some_and(|vol| self.media.mute_system(!vol.muted))
                {
                    self.banner("System audio unavailable")
                }
            }
            "play" | "prev" | "next" => {
                let cmd = match key {
                    "prev" => Transport::Previous,
                    "next" => Transport::Next,
                    _ => Transport::Toggle,
                };
                let ok = if self.local.active() {
                    self.local.control(cmd)
                } else {
                    self.media.control(cmd)
                };
                if !ok {
                    self.banner("Playback control unavailable")
                }
            }
            "activate" | "preview" | "min" | "closeApp" | "hide" | "moveScreen" | "dropWindow" => {
                let id = arg.parse().ok();
                let Some(window) = self.windows.iter().find(|w| Some(w.id) == id) else {
                    if key == "closeApp" {
                        self.refresh_switcher();
                    }
                    self.banner("Window no longer available");
                    return;
                };
                if key == "hide" {
                    if window.icon_name().is_none() {
                        self.banner("Windows could not identify the app to hide");
                        return;
                    }
                    if !self.pins.hidden.contains(&window.app) {
                        self.pins.hidden.push(window.app.clone());
                    }
                    self.pins
                        .bar
                        .retain(|name| !name.eq_ignore_ascii_case(&window.app));
                    self.cfg
                        .set_extra("hidden", serde_json::json!(&self.pins.hidden));
                    self.changed = true;
                    return;
                }
                let accepted = match key {
                    "min" => sources::minimize(window),
                    "closeApp" => {
                        // A queued request can still prompt to save. Refresh from
                        // Windows without removing the window optimistically.
                        if let Err(reason) = self.close_requests.request(window) {
                            self.banner(reason);
                        }
                        self.refresh_switcher();
                        return;
                    }
                    "moveScreen" => sources::move_to_next_screen(window),
                    "dropWindow" => sources::drop_at_pointer(window),
                    _ => sources::activate(window),
                };
                if accepted && key != "moveScreen" {
                    if matches!(key, "activate" | "preview") {
                        self.window_activated(window.id);
                    } else {
                        self.hop(
                            window.id,
                            if key == "min" {
                                Hop::Minimize
                            } else {
                                Hop::Activate
                            },
                        );
                    }
                    self.open("")
                }
                if !accepted {
                    self.banner("Windows could not complete that action")
                }
            }
            "restoreApps" => {
                self.pins.hidden.clear();
                self.cfg.set_extra("hidden", serde_json::json!([]));
                self.changed = true
            }
            "runAdmin" | "properties" => {
                let Some(target) = menu_key
                    .filter(|key| *key == arg)
                    .and_then(|key| menu::program_target(key, &self.windows, self.apps.len()))
                    .filter(|target| target.is_program())
                else {
                    self.banner("App unavailable. Reopen its menu.");
                    return;
                };
                let op = if key == "runAdmin" {
                    catalog::ProgramAction::RunAsAdministrator
                } else {
                    catalog::ProgramAction::Properties
                };
                match self.program_requests.request(target, op) {
                    Ok(()) => self.open(""),
                    Err(reason) => self.banner(reason),
                }
            }
            "launch" | "newWindow" | "pin" | "pinStart" | "tray" => {
                let Some(i) = index.filter(|i| *i < self.apps.len()) else {
                    return;
                };
                let name = &self.apps[i];
                match key {
                    "pin" => self.pins.toggle_bar(name),
                    "pinStart" => {
                        self.pins.toggle_start(name);
                        self.start_search.pin_slots = None;
                        if !self.start_page.root() {
                            start::folders::go(self, Default::default());
                        }
                    }
                    "tray" => {
                        toggle(&mut self.pins.tray, name);
                        self.cfg
                            .set_extra("tray", serde_json::json!(&self.pins.tray))
                    }
                    _ => {
                        let mode = if key == "newWindow" {
                            catalog::Launch::FirefoxWindow
                        } else {
                            catalog::Launch::Default
                        };
                        if !catalog::launch(i, mode) {
                            self.banner("App unavailable or changed since discovery");
                            return;
                        }
                        self.widgets.launched(name);
                        self.pins.recent.retain(|n| n != name);
                        self.pins.recent.insert(0, name.clone());
                        self.pins.recent.truncate(9);
                        if self
                            .pins
                            .bar
                            .iter()
                            .any(|pin| pin.eq_ignore_ascii_case(name))
                            && !self.hidden
                        {
                            self.pending_launch = Some((name.clone(), Instant::now()));
                        }
                        self.hop(-(i as isize) - 1, Hop::Launch);
                        self.open("");
                    }
                }
                self.changed = true;
            }
            "power" => self.menu = Some(("power".into(), self.pointer.0, self.pointer.1)),
            "reviewPower"
                if matches!(menu_key, Some("power" | "startTools"))
                    && session::available()
                    && session::Action::parse(arg).is_some() =>
            {
                self.menu = Some((action.into(), self.pointer.0, self.pointer.1));
            }
            "cancelPower" => {}
            "confirmPower" => {
                let Some(op) = confirmed_power(menu_key, arg) else {
                    self.banner("Power request expired. Reopen the power menu.");
                    return;
                };
                self.open("");
                if op.ends_session() && glass_ui::view::Application::finish(self).is_err() {
                    self.banner("Cancelled. Glass could not save changes.");
                } else if let Err(reason) = op.request() {
                    self.banner(reason);
                }
            }
            "tipPrevious" | "tipNext" if self.tooltip.is_some() => {
                if let Some(page) = index {
                    self.tip_page = page;
                }
            }
            "dismissTray" => self.tooltip = None,
            "icon" => {
                if let Err(message) = self.custom_icon(arg) {
                    self.banner(message)
                }
            }
            "original" => self
                .custom_icons
                .retain(|key, _| !key.eq_ignore_ascii_case(arg)),
            "hideApp" => {
                if !self.pins.hidden.iter().any(|n| n.eq_ignore_ascii_case(arg)) {
                    self.pins.hidden.push(arg.to_owned());
                }
                self.pins.bar.retain(|name| !name.eq_ignore_ascii_case(arg));
                self.cfg
                    .set_extra("hidden", serde_json::json!(&self.pins.hidden));
                self.changed = true;
            }
            "pinName" | "pinStartName" => {
                if key == "pinName" {
                    self.pins.toggle_bar(arg)
                } else {
                    self.pins.toggle_start(arg);
                    self.start_search.pin_slots = None;
                }
                self.changed = true;
            }
            "demoTray" if index.and_then(|i| self.devices.tray_entry(i)).is_some() => {
                self.menu = Some((action.into(), self.pointer.0, self.pointer.1));
            }
            "trayApp" => {
                if index.is_some_and(|i| i < self.apps.len()) {
                    self.menu = Some((action.to_owned(), self.pointer.0, self.pointer.1));
                }
            }
            "annotate" => {
                self.home.command(&format!("home:annotate:{arg}"));
                self.open("shot")
            }
            "editShot" => {
                if let Some(shot) = self.shot.take() {
                    if self.home.annotate_picture(&shot.image) {
                        self.open("shot")
                    } else {
                        self.banner("That picture has left Stash")
                    }
                }
            }
            "saveSketch" => match self.home.save_sketch() {
                Ok(image) => self.show_shot(image),
                Err(message) => self.banner(message),
            },
            "stopAudio" => self.stop_local(),
            "browseExe" | "loadEdition" | "customWall" | "loadAudio" | "importPicture" => {
                if let Err(reason) = self.file(action) {
                    self.banner(reason)
                }
            }
            "sampleShot" if self.overlay => self.command("system:snip"),
            "sampleShot" => self.sample_shot(),
            "system" | "explorer" | "taskManager" => {
                if !catalog::system_page(action) {
                    self.banner("Windows could not open this control")
                }
            }
            "seek" | "master" | "exampleLevel" | "brightness" | "playerVolume" | "appLevel"
            | "volumeInside" | "range" | "inkSurface" | "inside" => {}
            _ => self.banner("Unavailable in this build"),
        }
        // A settings command may have changed the active display's hide policy.
        // Reconcile before its first paint, even while the panel owns input.
        self.reveal_fixed_bar();
    }

    pub(crate) fn sync_theme_visibility(&mut self) {
        // The dock state belongs to the outgoing theme, including its edge.
        self.hidden = self.panel.is_empty()
            && self.should_hide_bar(self.display)
            && !self.at_edge(self.pointer.0, self.pointer.1);
        self.reveal_origin = None;
    }

    fn reveal_fixed_bar(&mut self) -> bool {
        if !self.hidden || self.should_hide_bar(self.display) {
            return false;
        }
        self.hidden = false;
        self.reveal_origin = None;
        true
    }

    pub(crate) fn bar_edges(
        &self,
        screen: Option<glass_platform::Display>,
    ) -> glass_ui::view::RevealEdges {
        let position = self.cfg.display_position(screen);
        // A split menu is already visible. Only the launcher's own edge wakes it.
        glass_ui::view::RevealEdges::new(position, false)
    }

    pub(crate) fn should_hide_bar(&self, screen: Option<glass_platform::Display>) -> bool {
        // Settings owns input, so the usual reveal edge is unavailable.
        // Keep the launchers visible while the user compares layouts.
        if self.panel == "settings" {
            return false;
        }
        let mode = self.cfg.display_hide(screen);
        let covered = mode == "When in the way"
            && match screen {
                Some(display) => self
                    .windows
                    .iter()
                    .any(|w| w.display == Some(display.id) && w.maximized),
                None => self.samples.maximized() || self.windows.iter().any(|w| w.maximized),
            };
        auto_hide(mode, covered)
    }

    fn at_edge(&self, x: f32, y: f32) -> bool {
        self.bar_edges(self.display).contains(self.size, (x, y), 6.)
    }

    fn over_bar(&self, x: f32, y: f32) -> bool {
        let frosted = crate::bar::themes::frosted_header(self);
        let split = crate::bar::themes::split(self.cfg.display_theme(self.display)) || frosted;
        self.bar.iter().any(|(name, r)| {
            (!split || !crate::bar::themes::upper(frosted, name)) && r.contains(x, y)
        })
    }

    fn launcher_name(&self, cmd: &str) -> Option<&str> {
        let (kind, id) = cmd.split_once(':')?;
        match kind {
            "launch" => self.apps.get(id.parse::<usize>().ok()?).map(String::as_str),
            "activate" => {
                let window = id.parse::<isize>().ok()?;
                self.windows
                    .iter()
                    .find(|w| w.id == window)
                    .and_then(|w| w.icon_name())
            }
            _ => None,
        }
    }

    pub(crate) fn pinned_slot(&self, cmd: &str) -> Option<usize> {
        let name = self.launcher_name(cmd)?;
        self.pins
            .bar
            .iter()
            .position(|n| n.eq_ignore_ascii_case(name))
    }

    fn move_pointer(&mut self, x: f32, y: f32) -> bool {
        let resumed = std::mem::take(&mut self.suppress_lens);
        let (old_x, old_y) = self.pointer;
        let was_hidden = self.hidden;
        let left_bar = self.over_bar(old_x, old_y);
        self.pointer = (x, y);
        let hit = target(&self.actions, x, y);
        let hover = hit.map_or("", |h| h.action.as_str());
        if self.tray_hint_dismissed && hover != "hiddenIcons" {
            // A focus transfer sends the same sentinel as a real pointer exit.
            // Check physical position only on that ambiguous transition.
            self.tray_hint_dismissed = (x, y) == (-1., -1.)
                && self.display.is_some_and(|display| {
                    self.actions
                        .iter()
                        .find(|h| h.action == "hiddenIcons")
                        .is_some_and(|h| display.pointer_over(self.size, h.rect))
                });
        }
        // Card headers and gutters share the inert "inside" action. Invalidate
        // only when crossing a card boundary, without adding clickable areas.
        let changed = self.hover != hover
            || (hover == "inside"
                && self.tooltip.is_some()
                && self.actions.iter().any(|h| {
                    h.action.starts_with("preview:") && {
                        let edges = h.rect.inset(-10.);
                        let inside = |px| px >= edges.x && px < edges.x + edges.width;
                        inside(x) != inside(old_x)
                    }
                }));
        if changed {
            self.hint_due = !hover.is_empty();
            self.hover_at = Instant::now();
            self.hover = hover.into();
        }
        let over_player = self.panel.is_empty()
            && matches!(
                hover,
                "speaker" | "volumeInside" | "playerVolume" | "playerMute"
            );
        if changed && hover == "speaker" {
            self.volume_dismissed = false;
        }
        let volume_was_visible = self.volume;
        self.volume = over_player && !self.volume_dismissed;
        if !self.game && (self.at_edge(x, y) || self.over_bar(x, y)) {
            if self.hidden {
                self.reveal_origin = Some((x, y));
                self.hidden = false;
            }
            self.last_seen = Instant::now();
        } else if left_bar || self.at_edge(old_x, old_y) {
            self.last_seen = Instant::now();
        }
        let Some(mut p) = self.pressed.take() else {
            if changed && hover.starts_with("activate:") && self.cfg.number("previewDelay") == 0 {
                self.check_deadlines();
            }
            return resumed
                || changed
                || self.volume != volume_was_visible
                || was_hidden != self.hidden
                || left_bar != self.over_bar(x, y);
        };
        let cmd = p.hit.action.as_str();
        let dist = (x - p.start.0).hypot(y - p.start.1);
        p.hold_cancelled |= dist > 7.;
        if let Some(arg) = cmd.strip_prefix("sample:")
            && arg.starts_with("drag:")
            && (p.dragged || dist >= 3.)
        {
            self.samples.drag(arg, x - p.last.0, y - p.last.1);
            p.dragged = true;
        } else if cmd == "inkSurface" {
            self.home.point(p.hit.rect, x, y, false)
        } else if range(cmd).is_some()
            || cmd.starts_with("discord:volume:")
            || cmd.starts_with("wd:range:")
            || mixer_id(cmd).is_some()
            || matches!(
                cmd,
                "master" | "exampleLevel" | "brightness" | "playerVolume" | "appLevel" | "seek"
            )
        {
            self.adjust(&p.hit, x, y)
        } else if self.widgets.editing()
            && (cmd.starts_with("wd:move:") || cmd.starts_with("wd:resize:"))
        {
            self.widgets
                .drag(cmd, x - p.last.0, y - p.last.1, self.size.0, self.size.1);
            p.dragged = true;
            self.changed = true;
        } else if let Some(drag) = &mut p.drag
            && (p.dragged || dist >= drag.threshold())
        {
            drag.follow(self, &p.hit, (x, y), x - p.last.0);
            p.dragged = true;
        }
        p.last = (x, y);
        self.pressed = Some(p);
        true
    }

    pub fn check_deadlines(&mut self) -> bool {
        if self.game || self.suspended {
            self.file_hover.reset();
            return false;
        }
        if self.advance_file_hover(Instant::now(), sources::activate) {
            return true;
        }
        let mut dirty = self.hint_due && self.hover_at.elapsed().as_millis() >= 550;
        self.hint_due &= !dirty;
        dirty |= self.reveal_fixed_bar();
        if let Some(p) = &mut self.pressed
            && !p.dragged
            && !p.hold_cancelled
            && p.time.elapsed().as_millis() >= 470
            && self.panel.is_empty()
            && !self.widgets.active()
            && !self
                .bar
                .iter()
                .any(|(_, r)| r.contains(p.start.0, p.start.1))
            && (p.start.0 - p.last.0).hypot(p.start.1 - p.last.1) <= 7.
            && let Some(id) = self
                .widgets
                .at(p.start.0, p.start.1, self.size.0, self.size.1)
        {
            self.widgets.command("wd:edit");
            p.hit.action = format!("wd:move:{id}");
            p.drag = None;
            self.widgets.grab(&p.hit.action);
            self.block_click = Some(Instant::now() + Duration::from_millis(350));
            p.dragged = true;
            dirty = true;
        }
        if self.panel.is_empty()
            && self.menu.is_none()
            && self.pressed.is_none()
            && !self.widgets.active()
        {
            if !self.hidden
                && self.should_hide_bar(self.display)
                && !self.over_bar(self.pointer.0, self.pointer.1)
                && !self.at_edge(self.pointer.0, self.pointer.1)
                && !self.volume
                && !self.pin_volume
                && !self.volume_focused()
                && self.tooltip.is_none()
                && self.toast.is_none()
                && self.shot.is_none()
                && self.last_seen.elapsed().as_millis() >= 700
            {
                self.hidden = true;
                dirty = true;
            }
            let delay = self.hover_at.elapsed().as_millis();
            let id = if let Some(id) = self.hover.strip_prefix("activate:") {
                id.parse()
                    .ok()
                    .filter(|&id| match self.cfg.text("previewMode") {
                        "Off" => self.tooltip == Some(id),
                        "Multiple windows" => self.group_neighbour(id, false).is_some(),
                        _ => true,
                    })
            } else if let Some(name) = self.hover.strip_prefix("sample:toggle:") {
                crate::desktop::samples::hop_id(name)
            } else if !self.cfg.enabled("labels") {
                None
            } else if self.hover == "start" {
                Some(0)
            } else {
                self.hover
                    .strip_prefix("launch:")
                    .and_then(|i| i.parse::<isize>().ok())
                    .map(|i| -i - 1)
            };
            let over_launcher = self
                .panel_rect("apps")
                .is_some_and(|r| r.contains(self.pointer.0, self.pointer.1));
            let mut wait = if id.is_some_and(|id| id > 0) {
                self.cfg.number("previewDelay") as u128
            } else {
                450
            };
            if id != Some(0) && self.tooltip.is_some() {
                wait = wait.min(60);
            }
            if id.is_some() && over_launcher && self.tooltip != id && delay >= wait {
                self.tooltip = id;
                self.tip_page = 0;
                dirty = true
            } else if self.tooltip.is_some()
                && self.tooltip != id
                && delay >= 260
                && !self
                    .tip_bounds
                    .is_some_and(|r| r.contains(self.pointer.0, self.pointer.1))
                && !self.hover.starts_with("closeApp:")
            {
                self.tooltip = None;
                dirty = true;
            }
        }
        dirty
    }

    // Foreground changes reorder the Windows list. Walk a stable order so a
    // three-window group cannot get stuck alternating between the first two.
    fn group_neighbour(&self, id: isize, reverse: bool) -> Option<isize> {
        let source = self.windows.iter().find(|w| w.id == id)?;
        crate::bar::preview_group(self, &self.windows, source)
            .map(|w| w.id)
            .filter(|&other| other != id)
            .min_by_key(|&other| {
                if reverse {
                    id.wrapping_sub(other) as usize
                } else {
                    other.wrapping_sub(id) as usize
                }
            })
    }

    fn grouped_click(&mut self, action: &str, x: f32, y: f32) -> bool {
        if !self.panel.is_empty() || !self.panel_rect("apps").is_some_and(|r| r.contains(x, y)) {
            return false;
        }
        let mode = self.cfg.text("groupClick");
        if mode == "Activate" {
            return false;
        }
        let Some(id) = action
            .strip_prefix("activate:")
            .and_then(|s| s.parse().ok())
        else {
            return false;
        };
        let Some(next) = self.group_neighbour(id, false) else {
            return false;
        };
        if mode == "Show previews" {
            self.tooltip = Some(id);
            self.tip_page = 0;
        } else {
            self.command(&format!("activate:{next}"));
        }
        true
    }

    fn step_quick_slider(&mut self, delta: i32, brightness: bool) {
        if brightness {
            // The preview brightness is local to the window.
            self.brightness = (i32::from(self.brightness) + delta).clamp(10, 100) as u8;
        } else if let Some(level) = self.devices.volume().or_else(|| self.media.system_volume()) {
            self.volume_level(false, f32::from(level.percent) + delta as f32);
        }
    }

    fn wheel(&mut self, delta: f32) {
        if !delta.is_finite() || delta == 0. {
            return;
        }
        if let Some(history) = &mut self.clip_history {
            history.cancel();
        }
        self.mixer_close = None;
        if self.panel == "settings"
            && let Some(bounds) = self.panel_bounds
            && bounds.contains(self.pointer.0, self.pointer.1)
            && self.pointer.0 < bounds.x + preferences::sidebar(self.size.0) * self.panel_zoom
        {
            let limit = preferences::nav_limit(bounds.height / self.panel_zoom);
            self.nav_scroll = (self.nav_scroll - delta * 38.).clamp(0., limit);
            return;
        }
        if matches!(self.panel.as_str(), "home" | "calendar" | "clips")
            && let Some(r) = self.panel_bounds
            && self.home.scroll(
                delta,
                r.x + (self.pointer.0 - r.x) / self.panel_zoom,
                r.y + (self.pointer.1 - r.y) / self.panel_zoom,
            )
        {
            return;
        }
        if self.widgets.active() {
            self.widgets.scroll(
                delta,
                self.pointer.0,
                self.pointer.1,
                self.size.0,
                self.size.1,
            );
            return;
        }
        if matches!(self.panel.as_str(), "quick" | "quick:Mixer" | "quick:Sound")
            && matches!(
                self.hover.as_str(),
                "master" | "exampleLevel" | "brightness"
            )
        {
            self.step_quick_slider(
                (delta * 2.).round().clamp(-100., 100.) as i32,
                self.hover == "brightness",
            );
            return;
        }
        if self.panel == "discord"
            && let Some(id) = self.hover.strip_prefix("discord:volume:")
        {
            if let Err(message) = self.discord.step_volume(id, (delta * 3.).round() as i32) {
                self.banner(message);
            }
            return;
        }
        if self.panel == "quick:Mixer"
            && let Some(id) = mixer_id(&self.hover)
        {
            self.step_mixer_level(id, delta * 3.);
            return;
        }
        let over = |id| {
            self.panel.is_empty()
                && self
                    .panel_rect(id)
                    .is_some_and(|r| r.contains(self.pointer.0, self.pointer.1))
        };
        if over("apps")
            && self.cfg.enabled("wheelWindows")
            && self.menu.is_none()
            && let Some(id) = self
                .hover
                .strip_prefix("activate:")
                .and_then(|s| s.parse().ok())
            && let Some(next) = self.group_neighbour(id, delta > 0.)
        {
            self.command(&format!("activate:{next}"));
            return;
        }
        let player_slider =
            self.panel == "player" && matches!(self.hover.as_str(), "appLevel" | "playerMute");
        if let Some(target) =
            wheel_target(self.volume || player_slider, over("pill"), over("status"))
        {
            match target {
                VolumeTarget::Player => {
                    if let Some(volume) = self.player_volume() {
                        self.volume_level(true, f32::from(volume.percent) + delta * 3.)
                    } else {
                        self.banner("No unique app volume available");
                    }
                }
                VolumeTarget::System => {
                    if let Some(volume) =
                        self.devices.volume().or_else(|| self.media.system_volume())
                    {
                        self.volume_level(false, f32::from(volume.percent) + delta * 2.)
                    }
                }
            }
        } else if !self.panel.is_empty() {
            self.scroll = (self.scroll - delta * 45.).clamp(0., self.max_scroll)
        } else if self
            .panel_rect("apps")
            .is_some_and(|b| b.contains(self.pointer.0, self.pointer.1))
        {
            self.app_scroll = self
                .app_scroll
                .saturating_add_signed(-delta.round() as isize)
                .min(self.windows.len() + self.pins.bar.len() + self.samples.count())
        } else {
            self.widgets.scroll(
                delta,
                self.pointer.0,
                self.pointer.1,
                self.size.0,
                self.size.1,
            )
        }
    }

    fn submit_field(&mut self) {
        if self.widgets.typing() {
            self.widgets.key('\r');
            self.widget_change();
        } else if self.home.typing() {
            self.home.key('\r');
            self.widgets.set_agenda(self.home.agenda());
            self.changed = true;
        }
    }

    fn key(&mut self, k: Key, ctrl: bool, shift: bool) {
        if k == Key::Escape {
            if self.pressed.is_some() {
                self.input(Event::Cancel);
                self.tooltip = None;
                self.suppress_lens = true;
            } else if self.menu.as_ref().is_some_and(|(key, ..)| key == "text") {
                self.menu = None;
                self.pending_focus = Some(self.field.clone());
            } else if !self.edit.is_empty() {
                self.edit.clear();
                self.field.clear();
                self.focus = None
            } else if self.pin_volume || self.volume || self.volume_focused() {
                self.pin_volume = false;
                self.volume_dismissed = true;
                self.volume = false;
                self.focus = self
                    .focus
                    .and_then(|_| self.actions.iter().position(|h| h.action == "speaker"));
            } else if self.menu.take().is_some() {
                self.tooltip = None
            } else if self.clip_history.as_mut().is_some_and(|h| h.cancel()) {
                self.focus = None;
            } else if self.review_removal {
                self.command("cancelRemoval")
            } else if self.layout_review.is_some() {
                self.command("cancelLayout")
            } else if self.panel == "start" && !self.start_page.root() {
                self.command("startFolder:back")
            } else if !self.query.is_empty()
                && (self.panel == "settings"
                    || self.panel == "player"
                        && self.player.accepts_text()
                        && self.player.submit() != Some("connect"))
            {
                self.command("clear")
            } else if self.panel == "player" && self.player.browsing_tracks() {
                self.command("music:library")
            } else if self.panel == "guide" && self.account_guide.is_some() {
                self.command("guideBack")
            } else if self.panel == "settings" && self.selected_display.is_some() {
                self.command("settings:Displays");
            } else if self.panel == "settings" && self.selected_account.is_some() {
                self.open_accounts(None);
            } else if self.panel == "settings" && self.selected_pill.is_some() {
                self.command("allPills")
            } else if self.mixer_close.take().is_some() {
                self.focus = None;
            } else if self.widgets.active() {
                self.widgets.command("wd:done")
            } else if self.panel.starts_with("quick:") {
                self.open("quick")
            } else if !self.panel.is_empty() {
                self.open("")
            } else {
                self.samples.dismiss();
                self.fullscreen = false;
                self.tooltip = None
            }
            return;
        }
        if self.menu.is_some() {
            match k {
                Key::Up | Key::Down | Key::Tab => {
                    self.focus = next_focus(
                        &self.actions,
                        self.focus,
                        k == Key::Up || k == Key::Tab && shift,
                    );
                }
                Key::Enter | Key::Space => {
                    if let Some(i) = self
                        .focus
                        .or_else(|| next_focus(&self.actions, None, false))
                        && let Some(hit) = self.actions.get(i)
                    {
                        self.command(&hit.action.clone());
                    }
                }
                Key::Other(33 | 34) => {
                    let step = (self.size.1 * 0.8).max(32.);
                    self.menu_scroll = (self.menu_scroll
                        + if k == Key::Other(33) { -step } else { step })
                    .clamp(0., self.menu_limit);
                    self.focus = None;
                }
                _ => {}
            }
            return;
        }
        if matches!(k, Key::Other(93)) || k == Key::Other(121) && shift {
            if let Some(h) = self.focus.and_then(|i| self.actions.get(i)).cloned() {
                let r = h.rect;
                self.input(Event::Context(Some(h), r.x, r.y + r.height));
            }
            return;
        }
        if self.panel == "start" && ctrl && !shift && start::folders::reorder(self, k) {
            return;
        }
        if self.panel == "start"
            && self.menu.is_none()
            && !ctrl
            && !shift
            && !self.command_focused()
            && start::navigate_list(self, k)
        {
            return;
        }
        if k == Key::Right
            && !ctrl
            && !shift
            && self.panel == "start"
            && self.start_page.root()
            && self.field == "query"
            && !self.command_focused()
            && self.draft.at_end()
            && !self.query.trim().is_empty()
            && start::app_menu(self)
        {
            return;
        }
        if self.field_key(k, ctrl, shift) {
            return;
        }
        if k == Key::Tab && !self.edit.is_empty() {
            self.save_field();
        }
        if ctrl {
            match k {
                Key::Other(87) if self.panel == "switch" && self.menu.is_none() && !shift => {
                    let selected = switcher::filtered(self)
                        .nth(self.selected)
                        .map(|window| window.id);
                    if let Some(id) = selected {
                        self.command(&format!("closeApp:{id}"));
                    }
                }
                Key::Other(70) if self.panel == "settings" => {
                    self.focus_field("query");
                    self.text_command("all");
                }
                Key::Other(191) if self.cfg.enabled("startKey") => self.command("start"),
                Key::Other(190) if self.cfg.enabled("quickKey") => self.command("quick"),
                Key::Other(89) if shift && self.cfg.enabled("clipsKey") => self.command("clips"),
                _ => {}
            }
            return;
        }
        if k == Key::Other(112) {
            if !self.cfg.enabled("showTools") {
                self.cfg.toggle("showTools");
                self.changed = true
            }
            return;
        }
        if k == Key::Backspace {
            return;
        }
        if self.menu.is_none() && self.panel.is_empty() && matches!(k, Key::Other(33 | 34)) {
            let focused = self.focus.and_then(|i| self.actions.get(i)).map(|h| h.rect);
            if self
                .widgets
                .page(k == Key::Other(34), focused, self.size.0, self.size.1)
            {
                self.focus = None;
            }
            return;
        }
        if self.menu.is_none() && !self.panel.is_empty() && matches!(k, Key::Other(33 | 34)) {
            self.mixer_close = None;
            // Page Up / Page Down also reach rows outside the current hit list.
            let height = self.panel_bounds.map_or(0., |p| p.height / self.panel_zoom);
            let page = match self.panel.as_str() {
                "discord" => crate::panels::discord::page_step(height, self.discord.snapshot()),
                "quick" => height - 36.,
                "quick:Tray" => height - 76.,
                "quick:Mixer" => mixer::list_height(height),
                _ => height - 78.,
            }
            .max(1.);
            let delta = if k == Key::Other(33) { -page } else { page };
            self.scroll = (self.scroll + delta).clamp(0., self.max_scroll);
            self.focus = None;
            return;
        }
        if k == Key::Enter
            && self.panel == "player"
            && !self.command_focused()
            && let Some(action) = self.player.submit()
        {
            self.command(&format!("music:{action}"));
            return;
        }
        if k == Key::Enter
            && !self.command_focused()
            && (!self.edit.is_empty() || self.home.typing() || self.widgets.typing())
        {
            if !self.edit.is_empty() {
                self.save_field();
            } else {
                self.submit_field()
            }
            return;
        }
        if self.panel == "switch" && self.menu.is_none() {
            let count = switcher::count(self);
            if count == 0 {
                return;
            }
            let columns = switcher::columns(self.size.0, count);
            let step = if matches!(k, Key::Up | Key::Down) {
                columns
            } else {
                1
            };
            if matches!(k, Key::Tab | Key::Up | Key::Down | Key::Left | Key::Right) {
                let next = if shift || matches!(k, Key::Left | Key::Up) {
                    count - step
                } else {
                    step
                };
                self.selected = (self.selected + next) % count;
                self.scroll = switcher::scroll_to_selected(self);
            } else if matches!(k, Key::Enter | Key::Delete | Key::Other(49..=57)) {
                let i = if let Key::Other(n) = k {
                    (n - 49) as usize
                } else {
                    self.selected
                };
                let target = switcher::filtered(self).nth(i).map(|window| window.id);
                if let Some(id) = target {
                    let action = if k == Key::Delete {
                        "closeApp"
                    } else {
                        "activate"
                    };
                    self.command(&format!("{action}:{id}"))
                }
            }
            return;
        }
        if self.panel == "start"
            && matches!(k, Key::Up | Key::Down | Key::Enter)
            && self.start_page.root()
            && !self.query.trim().is_empty()
            && self.menu.is_none()
            && !self.command_focused()
        {
            start::prepare_search(self);
            if matches!(k, Key::Up | Key::Down) {
                self.selected = self
                    .selected
                    .saturating_add_signed(if k == Key::Up { -1 } else { 1 })
                    .min(self.start_search.len().saturating_sub(1));
                self.scroll = start::scroll_to_selected(self);
                return;
            }
            if let Some(cmd) = self.start_search.command(self.selected) {
                self.command(&cmd);
                return;
            }
        }
        if self.panel == "settings"
            && (k == Key::Tab
                || matches!(k, Key::Enter | Key::Down)
                    && self.field == "query"
                    && !self.command_focused()
                    && !self.query.trim().is_empty())
            && let Some(action) = preferences::tab_target(self, shift && k == Key::Tab)
        {
            if k != Key::Tab && action.starts_with("page:") {
                return;
            }
            self.focus_field(&action);
            self.pending_focus = Some(action);
            return;
        }
        if k == Key::Tab && !self.actions.is_empty() {
            let base = self.focus_base.min(self.actions.len());
            self.focus = next_focus(
                &self.actions[base..],
                self.focus.and_then(|i| i.checked_sub(base)),
                shift,
            )
            .map(|i| base + i);
            if let Some(hit) = self.focus.and_then(|i| self.actions.get(i))
                && text_target(&hit.action)
            {
                self.focus_field(&hit.action.clone());
            }
            self.volume_dismissed = false;
        } else if let Some(item) = self.focus.and_then(|i| self.actions.get(i)) {
            let cmd = item.action.clone();
            if self.panel == "settings"
                && matches!(k, Key::Up | Key::Down)
                && let Some(i) = cmd
                    .strip_prefix("page:")
                    .and_then(|s| s.parse::<usize>().ok())
            {
                let step = if k == Key::Up { PAGES.len() - 1 } else { 1 };
                let action = format!("page:{}", (i + step) % PAGES.len());
                self.command(&action);
                self.pending_focus = Some(action);
                return;
            }
            if matches!(k, Key::Left | Key::Right)
                && let Some((_, _, key)) = range(&cmd)
            {
                let step = if key == "pillWidth" { 5 } else { 1 };
                self.cfg.set_number(
                    key,
                    self.cfg.number(key) + if k == Key::Left { -step } else { step },
                );
                if key.starts_with("opacity:") {
                    self.apply_widget_background();
                }
                self.changed = true;
            } else if matches!(k, Key::Left | Key::Right | Key::Down | Key::Up) {
                let direction = if matches!(k, Key::Left | Key::Down) {
                    -1
                } else {
                    1
                };
                match cmd.as_str() {
                    action if let Some(key) = action.strip_prefix("wd:range:") => {
                        let suffix = if direction < 0 { ":-" } else { "" };
                        self.widgets.command(&format!("wd:option:{key}{suffix}"));
                        self.widget_change();
                    }
                    action if let Some(id) = action.strip_prefix("discord:volume:") => {
                        if let Err(message) = self.discord.step_volume(id, direction) {
                            self.banner(message);
                        }
                    }
                    action if let Some(id) = mixer_id(action) => {
                        self.step_mixer_level(id, direction as f32)
                    }
                    "seek" => {
                        if let Some(t) = &self.track
                            && t.can_seek
                        {
                            let seconds =
                                t.position.saturating_add_signed(direction).min(t.duration);
                            self.seek(seconds);
                        }
                    }
                    "master" | "exampleLevel" | "brightness" => {
                        self.step_quick_slider(direction, cmd == "brightness");
                    }
                    "playerVolume" | "appLevel" => {
                        if let Some(v) = self.player_volume() {
                            self.volume_level(true, f32::from(v.percent) + direction as f32);
                        }
                    }
                    _ => {}
                }
            } else if matches!(k, Key::Space | Key::Enter) {
                let panel = self.panel.clone();
                self.command(&cmd);
                if self.pending_focus.is_none()
                    && !panel.is_empty()
                    && panel == self.panel
                    && self.menu.is_none()
                {
                    self.pending_focus = Some(cmd);
                }
            }
        }
    }

    pub fn input(&mut self, event: Event) -> bool {
        if matches!(
            event,
            Event::Cancel | Event::FileDrag(None) | Event::Down(..)
        ) {
            self.file_hover.reset();
        }
        // First use may be dismissed by Setup only until the user takes over.
        if self.welcome_open
            && !matches!(
                event,
                Event::Move(..)
                    | Event::FileDrag(_)
                    | Event::Cancel
                    | Event::Tick
                    | Event::FullscreenUnavailable
                    | Event::BackdropUnavailable
            )
        {
            self.welcome_open = false;
        }
        if matches!(event, Event::Key(Key::Other(122), false, false)) {
            self.toggle_fullscreen();
            return true;
        }
        // A simulated game or paused preview must never dispatch input to
        // the normal desktop, even if its previous hit list is still live.
        if (self.game || self.suspended)
            && !matches!(
                event,
                Event::BackdropUnavailable | Event::FullscreenUnavailable
            )
        {
            let exit = if self.game { "stopGame" } else { "resume" };
            if let Event::Access(hit, action) = &event {
                return hit.action == exit && self.access(hit, action.clone());
            }
            if preview_exit(&event, exit, &mut self.preview_held) {
                self.command(exit);
                return true;
            }
            match event {
                Event::Key(Key::Tab, false, _) => self.focus = Some(0),
                Event::Down(..) | Event::Up(..) | Event::Cancel => self.focus = None,
                Event::Move(x, y) if self.suspended => {
                    let over = target(&self.actions, x, y).is_some();
                    let changed =
                        over != target(&self.actions, self.pointer.0, self.pointer.1).is_some();
                    self.pointer = (x, y);
                    return changed;
                }
                _ => return false,
            }
            return true;
        }
        match event {
            Event::Access(hit, action) => return self.access(&hit, action),
            Event::Move(x, y) => return self.move_pointer(x, y),
            Event::FileDrag(point) => return self.file_drag(point),
            Event::Down(hit, x, y, previous) => {
                self.pointer = (x, y);
                if self.block_click.is_some_and(|until| Instant::now() < until) {
                    return false;
                }
                self.block_click = None;
                if !hit
                    .as_ref()
                    .is_some_and(|h| h.action == "mixCancel" || h.action.starts_with("mixForce:"))
                {
                    self.mixer_close = None;
                }
                self.opener = None;
                self.pending_focus = None;
                if let Some(h) = &hit
                    && text_target(&h.action)
                {
                    self.focus_field(&h.action);
                    return true;
                }
                if self.menu.as_ref().is_none_or(|(key, ..)| key != "text") && !self.save_field() {
                    return true;
                }
                self.focus = None;
                if !self.volume {
                    self.pin_volume = false
                }
                let Some(hit) = hit else {
                    if self.menu.take().is_none() {
                        self.open("")
                    }
                    return true;
                };
                if hit.action == "inkSurface" {
                    self.home.point(hit.rect, x, y, true)
                }
                self.widgets.grab(&hit.action);
                self.adjust(&hit, x, y);
                let widget_press = self
                    .actions
                    .get(..self.widget_hits)
                    .is_some_and(|hits| hits.contains(&hit));
                let drag = Drag::begin(self, &hit, x, y);
                // Locking the layout disables dragging only, never click-to-minimise.
                let minimize = self.panel.is_empty()
                    && self.panel_rect("apps").is_some_and(|r| r.contains(x, y))
                    && hit
                        .action
                        .strip_prefix("activate:")
                        .and_then(|s| s.parse().ok())
                        .is_some_and(|id| {
                            previous == Some(id)
                                || self
                                    .windows
                                    .iter()
                                    .any(|w| w.id == id && sources::is_foreground(w))
                        });
                self.pressed = Some(Press {
                    minimize,
                    drag,
                    widget_press,
                    hold_cancelled: !widget_press,
                    ripple_pending: !matches!(
                        hit.action.as_str(),
                        "prev" | "play" | "next" | "playerMute"
                    ),
                    hit,
                    start: (x, y),
                    last: (x, y),
                    time: Instant::now(),
                    dragged: false,
                });
            }
            Event::Up(hit, x, y) => {
                if let Some(p) = self.pressed.take() {
                    if p.dragged {
                        self.suppress_lens = true;
                        let delay = if p.drag.is_some() { 120 } else { 150 };
                        let now = Instant::now();
                        self.block_click = Some(
                            self.block_click
                                .unwrap_or(now)
                                .max(now + Duration::from_millis(delay)),
                        );
                        if let Some(drag) = &p.drag {
                            self.dropped = drag.key(self);
                            if let Source::StartPin(from) = drag.source {
                                start::folders::drop_pin(self, from, hit.as_ref(), x);
                            }
                            if let Source::Preview(id) = drag.source {
                                self.tooltip = None;
                                self.command(&format!("dropWindow:{id}"));
                            } else if let Source::SamplePreview(name) = drag.source {
                                self.tooltip = None;
                                self.samples.place_preview(name, x, y);
                            }
                        }
                    }
                    self.widgets.command("wd:release");
                    if mixer_id(&p.hit.action).is_some()
                        || p.hit.action.starts_with("discord:volume:")
                        || p.hit.action.starts_with("wd:range:")
                        || matches!(
                            p.hit.action.as_str(),
                            "master" | "exampleLevel" | "brightness" | "playerVolume" | "appLevel"
                        )
                    {
                        self.adjust(&p.hit, x, y);
                    } else if p.hit.action == "seek" {
                        self.adjust(&p.hit, x, y);
                        if let Some(seconds) = self.home.seek_preview.take() {
                            self.seek(seconds);
                        }
                    } else if !p.dragged
                        && hit.as_ref().is_some_and(|h| h.action == p.hit.action)
                        && (p.start.0 - x).hypot(p.start.1 - y) < 9.
                    {
                        if let Some(arg) = p.hit.action.strip_prefix("mixForce:") {
                            self.confirm_mixer_close(arg);
                        } else if self.grouped_click(&p.hit.action, x, y) {
                            return true;
                        } else if p.minimize
                            && let Some(id) = p.hit.action.strip_prefix("activate:")
                        {
                            self.command(&format!("min:{id}"))
                        } else {
                            self.command(&p.hit.action);
                        }
                    }
                }
            }
            Event::Context(hit, x, y) => {
                if let Some(index) = hit
                    .as_ref()
                    .and_then(|h| h.action.strip_prefix("notifyIcon:")?.parse().ok())
                {
                    self.use_notification_icon(index, true);
                    return true;
                }
                self.opener = None;
                self.focus = None;
                self.pending_focus = None;
                self.mixer_close = None;
                if let Some(h) = &hit
                    && text_target(&h.action)
                {
                    self.text_menu(&h.action, x, y);
                    return true;
                }
                if hit
                    .as_ref()
                    .is_some_and(|h| h.action.starts_with("sample:"))
                {
                    return false;
                }
                self.tooltip = None;
                if self.panel.is_empty()
                    && self.menu.is_none()
                    && hit.as_ref().is_some_and(|h| {
                        self.actions
                            .get(..self.widget_hits)
                            .is_some_and(|hits| hits.contains(h))
                    })
                    && let Some(id) = self.widgets.at(x, y, self.size.0, self.size.1)
                    && !(id == "quick"
                        && hit
                            .as_ref()
                            .and_then(|h| self.launcher_name(&h.action))
                            .is_some())
                    && !self.bar.iter().any(|(_, r)| r.contains(x, y))
                {
                    self.command(&format!("wd:settings:{id}"))
                } else {
                    let key = match hit.map(|h| h.action).as_deref() {
                        Some(s) if s.starts_with("startPin:") && self.panel == "start" => {
                            let Some(key) = start::folders::context(self, s) else {
                                return false;
                            };
                            key
                        }
                        Some("start" | "menuStart") => "startTools".into(),
                        Some("power") => "power".into(),
                        Some(s) if s.starts_with("activate:") => {
                            let Some(key) = menu::window_key(s, &self.windows) else {
                                return false;
                            };
                            key
                        }
                        Some(s)
                            if s.starts_with("launch:")
                                || s.starts_with("demoTray:")
                                || s.starts_with("trayApp:") =>
                        {
                            s.to_owned()
                        }
                        _ => self
                            .bar
                            .iter()
                            .find(|(_, r)| r.contains(x, y))
                            .map_or_else(|| "bar".into(), |(id, _)| format!("group:{id}")),
                    };
                    self.menu_scroll = 0.;
                    self.focus = None;
                    self.menu = Some((key, x, y))
                }
            }
            Event::Middle(hit) => {
                self.mixer_close = None;
                if let Some(hit) = hit {
                    let close = self.cfg.enabled("middle");
                    if let Some(id) = hit.action.strip_prefix("sample:toggle:") {
                        let op = if close { "close" } else { "show" };
                        self.command(&format!("sample:{op}:{id}"));
                    } else if let Some(id) = hit.action.strip_prefix("activate:")
                        && close
                    {
                        self.command(&format!("closeApp:{id}"));
                    } else if hit.action.starts_with("activate:")
                        || hit.action.starts_with("launch:") && !close
                    {
                        self.command(&hit.action);
                    }
                }
            }
            Event::Wheel(delta, x, y) => {
                self.move_pointer(x, y);
                if self.menu.is_none() {
                    self.wheel(delta)
                } else {
                    self.menu_scroll = (self.menu_scroll - delta * 35.).clamp(0., self.menu_limit);
                }
            }
            Event::Text(c) if self.menu.is_none() => self.insert_char(c),
            Event::Text(_) => return false,
            Event::Caret(position, extend) => {
                if self.menu.is_some() || self.field.is_empty() {
                    return false;
                }
                self.draft.place(position, extend);
            }
            Event::Horizontal(delta, x, y) => {
                if self.menu.is_some() || !self.panel.is_empty() {
                    return false;
                }
                if self.panel_rect("apps").is_some_and(|r| r.contains(x, y))
                    && !self.widgets.active()
                {
                    self.app_scroll = self
                        .app_scroll
                        .saturating_add_signed(delta.round() as isize);
                } else {
                    return self
                        .widgets
                        .wheel_horizontal(delta, x, y, self.size.0, self.size.1);
                }
            }
            Event::Pan(dx, dy, x, y) => {
                let Some(press) = self.pressed.as_ref() else {
                    return false;
                };
                let eligible = if self.widgets.editing() {
                    matches!(
                        press.hit.action.as_str(),
                        "wd:done" | "wd:arrange" | "wd:snap"
                    ) || press.hit.action.starts_with("wd:restore:")
                } else {
                    // The initial row may already have scrolled out of the view.
                    press.widget_press
                };
                if self.menu.is_some() || !self.panel.is_empty() || press.dragged || !eligible {
                    return false;
                }
                if let Some(p) = self.pressed.as_mut() {
                    p.hold_cancelled = true;
                    p.drag = None;
                }
                self.widgets.pan(dx, dy, x, y, self.size.0, self.size.1);
            }
            Event::Key(k, ctrl, shift) => self.key(k, ctrl, shift),
            Event::Cancel => {
                self.home.seek_preview = None;
                self.pressed = None;
                self.widgets.command("wd:release");
            }
            Event::FullscreenUnavailable => {
                self.fullscreen = false;
                self.banner("Full screen unavailable. Press F11 to try again.");
            }
            Event::BackdropUnavailable => {
                self.backdrop_available = false;
                self.banner("Windows could not create the blur effect. Using tint only.");
            }
            Event::Tick => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "synthetic window order and display selection"]
    fn trial_group_cycle_and_switcher_follow_windows_across_displays() {
        use glass_platform::{Display, Host, sources::Window};
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        d.windows = [3, 1, 2]
            .map(|id| {
                let mut w = Window::fixture();
                w.id = id;
                w.app = "Firefox".into();
                w.display = Some(if id == 1 { 1 } else { 2 });
                w
            })
            .into();
        assert_eq!(d.group_neighbour(1, false), Some(2));
        d.windows.reverse();
        assert_eq!(d.group_neighbour(2, false), Some(3));
        assert_eq!(d.group_neighbour(3, false), Some(1));
        assert_eq!(d.group_neighbour(1, true), Some(3));
        if !d.cfg.enabled("switchHere") {
            d.cfg.toggle("switchHere");
        }
        d.query = "fire".into();
        for (id, count) in [(1, 1), (2, 2), (3, 0), (1, 1)] {
            d.display = Some(Display {
                id,
                primary: id == 1,
            });
            assert_eq!(switcher::count(&d), count);
            if count == 0 {
                assert!(!d.alt_tab_enabled());
            }
        }
    }

    #[test]
    #[ignore = "offscreen keyboard and dashboard controls with synthetic data"]
    fn trial_start_shortcuts_and_custom_popout_use_native_actions() {
        use glass_ui::view::{Application, View};
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        d.set_apps(vec!["Text Editor".into()]);
        let draw = |d: &mut Desktop| {
            let mut v = View::new(1920., 1080., (-1., -1.), false);
            v.collect_access = true;
            d.draw(&mut v);
            v
        };
        d.open("start");
        d.focus_field("query");
        for ch in "editor".chars() {
            d.input(Event::Text(ch));
        }
        draw(&mut d);
        d.input(Event::Key(Key::Left, false, false));
        d.input(Event::Key(Key::Right, false, false));
        assert!(d.menu.is_none());
        d.input(Event::Key(Key::Right, false, false));
        assert_eq!(d.menu.as_ref().map(|m| m.0.as_str()), Some("launch:0"));
        draw(&mut d);
        d.input(Event::Key(Key::Escape, false, false));
        assert_eq!(d.query, "editor");
        d.open("");
        let (id, _) = d
            .cfg
            .import_pill(include_bytes!("../../../examples/dashboard.json"))
            .unwrap();
        let open = format!("customPill:{id}");
        let route = format!("pillRow:{id}:2");
        d.command(&route);
        assert!(d.panel.is_empty());
        d.command(&open);
        assert_eq!(d.panel, id);
        let v = draw(&mut d);
        assert!(d.actions.iter().any(|h| h.action == route));
        assert!(
            v.accessible
                .iter()
                .any(|item| item.hit.action == route && item.name.contains("Audio"))
        );
        assert!(
            !d.actions
                .iter()
                .any(|h| h.action == format!("pillRow:{id}:3"))
        );
        d.command(&format!("pillRow:{id}:999"));
        assert_eq!(d.panel, id);
        d.command(&route);
        assert_eq!(d.panel, "quick:Mixer");
        assert_eq!(d.panel_source, Some(id));
    }

    #[test]
    fn account_guides_stay_local_and_restore_the_caller_without_consent() {
        use glass_ui::view::{Rect, View};
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        d.cfg.toggle("manualClients");
        for (name, destination, text) in [
            (
                "spotify",
                "setupAccount:spotify",
                glass_platform::spotify::REDIRECT_URI,
            ),
            (
                "discord",
                "setupAccount:discord",
                "http://127.0.0.1/callback",
            ),
            ("gmail", "setupAccount:gmail", "gmail.metadata"),
            ("codex", "settings:Codex", "UserPromptSubmit"),
        ] {
            d.open("guide");
            d.command(&format!("accounts:{name}"));
            let area = Rect::new(0., 0., 460., 2000.);
            let mut v = View::new(area.width, area.height, (-1., -1.), false);
            v.collect_access = true;
            v.layer("guide", area);
            v.clip(Some(area));
            d.account_guide.as_ref().unwrap().draw(&d, &mut v, area);
            assert_eq!(v.current_clip(), Some(area));
            assert!(
                v.accessible.iter().any(|item| item.name.contains(text)),
                "{name}"
            );
            assert!(v.hits.iter().any(|hit| hit.action == "guideBack"));
            assert!(v.hits.iter().any(|hit| hit.action == destination));
            d.command(destination);
            assert!(d.account_guide.is_none());
            assert_eq!(d.panel, "settings");
            assert_eq!(d.selected_account, preferences::Account::parse(name));
            d.query = "setup guide".into();
            d.command(&format!("accounts:{name}"));
            d.input(Event::Key(Key::Escape, false, false));
            assert!(d.account_guide.is_none());
            assert_eq!(d.query, "setup guide");
            assert_eq!(d.selected_account, preferences::Account::parse(name));
        }
        d.open("player");
        d.command("music:setup");
        d.query = "partial".into();
        d.command("accounts:spotify");
        d.command("guideBack");
        assert_eq!(d.panel, "player");
        assert_eq!(d.player.submit(), Some("connect"));
        assert_eq!(d.query, "partial");
        assert!(!d.discord.pending() && !d.player.spotify.busy() && !d.gmail.busy());
    }

    #[test]
    fn installed_setup_routes_existing_accounts_without_starting_authorisation() {
        use glass_platform::{Host, SetupPage};
        use preferences::Account;

        let mut d = Desktop::new();
        d.overlay = true;
        d.cfg.set_text("discordApp", "123456789012345678");
        d.cfg.toggle("discordLink");
        for (page, account) in [
            (SetupPage::Spotify, Account::Spotify),
            (SetupPage::Discord, Account::Discord),
            (SetupPage::Gmail, Account::Gmail),
        ] {
            d.open_setup(page);
            assert_eq!(d.panel, "settings");
            assert_eq!(PAGES[d.page], "Accounts");
            assert_eq!(d.selected_account, Some(account));
            assert_eq!(d.pending_focus.as_deref(), Some("accountBack"));
            d.open_setup(SetupPage::SkipWelcome);
            assert_eq!(d.selected_account, Some(account));
            d.command("accountBack");
            assert_eq!(d.selected_account, None);
            d.open_setup(page);
            d.command("accountDone");
            assert!(d.panel.is_empty());
        }
        assert!(d.cfg.enabled("discordLink") && !d.cfg.enabled("plugin.gmail"));
        assert_eq!(d.cfg.text("discordApp"), "123456789012345678");
        assert!(!d.cfg.enabled("spotifyLink") && !d.cfg.enabled("gmailLink"));
        assert!(!d.discord.pending() && !d.player.spotify.busy() && !d.gmail.busy());
    }

    #[test]
    fn bundled_account_actions_keep_consent_in_settings_and_never_link_on_navigation() {
        use preferences::Account;
        let mut d = Desktop::new();
        for (account, id, action) in [
            (Account::Spotify, "spotifyApp", "accounts:library"),
            (Account::Discord, "discordApp", "discord:connect"),
        ] {
            d.open_accounts(None);
            if d.cfg.default_client(id).is_some() {
                d.command(action);
                assert_eq!(d.panel, "settings");
                assert_eq!(d.selected_account, Some(account));
            }
            assert!(d.cfg.text(id).is_empty());
            assert!(!d.player.spotify.busy() && !d.discord.pending());
            assert!(!d.cfg.enabled("spotifyLink") && !d.cfg.enabled("discordLink"));
        }
    }

    #[test]
    fn setup_skip_dismisses_only_the_untouched_first_use_offer() {
        use glass_platform::{Host, SetupPage};

        let mut d = Desktop::new();
        d.overlay = true;
        d.open_accounts(None);
        d.welcome_open = true;
        d.input(Event::Cancel);
        d.open_setup(SetupPage::SkipWelcome);
        assert!(d.panel.is_empty());
        d.open_accounts(None);
        d.welcome_open = true;
        d.input(Event::Wheel(-1., 0., 0.));
        d.open_setup(SetupPage::SkipWelcome);
        assert_eq!(d.panel, "settings");
        d.open_setup(SetupPage::Accounts);
        d.open_setup(SetupPage::SkipWelcome);
        assert_eq!(d.panel, "settings");
        d.focus_field("edit:githubUser");
        d.draft.begin("unsaved");
        d.open_setup(SetupPage::Gmail);
        assert_eq!(d.edit, "githubUser");
        assert_eq!(d.draft.value, "unsaved");
        assert!(d.selected_account.is_none());
        d.input(Event::Key(Key::Escape, false, false));
        d.command("settings:About");
        d.review_removal = true;
        d.open_setup(SetupPage::Spotify);
        assert!(d.review_removal);
        assert_eq!(PAGES[d.page], "About");
    }

    #[test]
    fn a_power_confirmation_requires_its_own_live_review_menu() {
        for previous in [
            None,
            Some("power"),
            Some("reviewPower:Lock"),
            Some("cancelPower"),
        ] {
            assert_eq!(confirmed_power(previous, "Restart"), None);
        }
        assert_eq!(
            confirmed_power(Some("reviewPower:unknown"), "unknown"),
            None
        );
        assert_eq!(
            confirmed_power(Some("reviewPower:Restart"), "Restart"),
            Some(session::Action::Restart)
        );
    }

    #[test]
    fn tray_anchor_uses_transformed_button_center_and_outer_pill_edge() {
        use glass_ui::view::Rect;
        let mut hits = [
            Hit {
                action: "clockHome".into(),
                rect: Rect::new(514., 32., 290., 55.),
            },
            Hit {
                action: "hiddenIcons".into(),
                rect: Rect::new(530.25, 37., 30., 45.),
            },
        ];
        assert_eq!(tray_edge(&hits, true), Some((545.25, 59.5, 87.)));
        assert_eq!(tray_edge(&hits, false), Some((545.25, 59.5, 32.)));
        assert_eq!(tray_edge(&hits[..1], false), None);
        hits[1].rect.x = 950.;
        assert_eq!(tray_edge(&hits, true), None);
    }

    #[test]
    #[ignore = "offscreen menu with a synthetic window and Windows text metrics"]
    fn trial_pointer_program_menu_names_its_verbs_and_rejects_stale_commands() {
        use glass_ui::view::{Application, View};
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        d.overlay = true;
        let window = sources::Window::fixture();
        let command = format!("activate:{}", window.id);
        d.pins.bar = vec![window.app.clone()];
        d.pins.hidden.clear();
        d.windows.push(window);
        let draw = |d: &mut Desktop| {
            let mut view = View::new(1920., 1080., (-1., -1.), true);
            view.collect_access = true;
            d.draw(&mut view);
            view
        };
        draw(&mut d);
        let icon = d
            .actions
            .iter()
            .find(|h| h.action == command)
            .unwrap()
            .clone();
        let rect = icon.rect;
        d.input(Event::Context(Some(icon), rect.x, rect.y));
        let menu = draw(&mut d);
        let key = d.menu.as_ref().unwrap().0.clone();
        for (label, verb) in [
            ("Run as administrator", "runAdmin"),
            ("Properties", "properties"),
        ] {
            assert!(
                menu.accessible.iter().any(|item| {
                    item.name == label && item.hit.action == format!("{verb}:{key}")
                })
            );
        }
        d.windows.clear();
        d.command(&format!("runAdmin:{key}"));
        assert!(d.notice.is_some() && !d.program_requests.pending());
    }

    #[test]
    #[ignore = "offscreen Glass notification panel and real read-only Explorer list"]
    fn live_pointer_notification_panel_is_themed_and_native_is_explicit() {
        check_notification_panel(true);
    }

    #[test]
    #[ignore = "offscreen Glass notification panel with synthetic icons"]
    fn trial_pointer_notification_panel_is_themed_and_native_is_explicit() {
        check_notification_panel(false);
    }

    fn check_notification_panel(explorer: bool) {
        use glass_ui::view::{Application, Effect, View};
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        let draw = |d: &mut Desktop| {
            let mut v = View::new(2560., 1440., (-1., -1.), true);
            v.collect_access = true;
            d.draw(&mut v);
            v
        };
        draw(&mut d);
        if explorer {
            d.command("hiddenIcons");
        } else {
            d.tray_buttons = glass_platform::guardian::tray::TrayButtons::fixture();
            d.open("overflow");
        }
        assert_eq!(d.panel, "overflow");
        let until = Instant::now() + Duration::from_secs(6);
        while d.tray_buttons.pending() {
            assert!(Instant::now() < until);
            if let Some(status) = d.tray_buttons.poll() {
                status.unwrap();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let v = draw(&mut d);
        let count = d.tray_buttons.items().len();
        assert!(count > 0 && !d.hidden_icons.pending());
        assert_eq!(
            d.actions
                .iter()
                .filter(|h| h.action.starts_with("notifyIcon:"))
                .count(),
            count
        );
        assert!(v.accessible.iter().any(|a| a.name == "Open Windows tray"));
        let layer = v.layers.iter().find(|l| l.key == "panel:overflow").unwrap();
        use glass_ui::view::Paint;
        assert!(!layer.items.iter().any(|item| matches!(&item.paint,
            Paint::Text { value,.. } if value == "Hidden icons" || value == "Open Windows tray"
        )));
        assert!(
            layer
                .items
                .iter()
                .any(|item| matches!(item.paint, Paint::WindowsMark))
        );
        let fallback = d
            .actions
            .iter()
            .position(|h| h.action == "windowsTray")
            .unwrap();
        let cell = d.actions[fallback].rect;
        assert!((cell.width - cell.height).abs() <= 1.);
        assert!((layer.bounds.x + layer.bounds.width - cell.x - cell.width - 12.).abs() < 1.);
        assert!((layer.bounds.y + layer.bounds.height - cell.y - cell.height - 12.).abs() < 1.);
        assert!(
            d.actions
                .iter()
                .filter(|h| h.action.starts_with("notifyIcon:"))
                .all(|h| {
                    let overlap = h.rect.intersection(cell);
                    overlap.width <= 0. || overlap.height <= 0.
                })
        );
        let Effect::Preview {
            pivot_x,
            pivot_y,
            focus: None,
            ..
        } = layer.effect
        else {
            panic!()
        };
        let r = layer.bounds;
        let (x, y, edge) = tray_edge(&d.actions, false).unwrap();
        assert!((r.x + r.width * pivot_x - x).abs() < 0.01);
        assert!((r.y + r.height * pivot_y - y).abs() < 0.01);
        assert!((edge - r.y - r.height - 8.).abs() <= 0.51);
        d.focus = Some(fallback);
        let focused = draw(&mut d);
        let hint = focused
            .layers
            .iter()
            .find(|l| l.key == "tip:hint:windowsTray")
            .unwrap();
        assert!(hint.bounds.y + hint.bounds.height <= r.y);
        assert!(hint.items.iter().any(
            |item| matches!(&item.paint, Paint::Text { value, .. } if value == "Open Windows tray")
        ));
        d.focus = None;
        for cmd in ["windowsTray", "notifyIcon:0"] {
            let tile = d.actions.iter().find(|h| h.action == cmd).unwrap().rect;
            let pointer = (tile.x + tile.width * 0.5, tile.y + tile.height * 0.5);
            d.move_pointer(pointer.0, pointer.1);
            let mut hover = View::new(2560., 1440., pointer, true);
            hover.hits.clone_from(&d.actions);
            d.draw_hint(&mut hover);
            assert!(hover.layers.is_empty());
            d.hover_at = Instant::now() - Duration::from_secs(1);
            d.draw_hint(&mut hover);
            assert!(
                hover
                    .layers
                    .iter()
                    .any(|l| l.key == format!("tip:hint:{cmd}"))
            );
        }
        d.input(Event::Key(Key::Escape, false, false));
        assert!(d.panel.is_empty() && d.tray_buttons.items().is_empty());
        assert!(!d.hidden_icons.pending());
    }

    #[test]
    #[ignore = "offscreen desktop with Windows text metrics"]
    fn trial_pointer_tray_hint_dismissal_ends_on_leave() {
        use glass_ui::view::{Rect, View};
        let mut d = Desktop::new();
        let mut v = View::new(800., 600., (510., 570.), false);
        v.hit(Rect::new(500., 550., 24., 40.), "hiddenIcons");
        d.actions.clone_from(&v.hits);
        d.move_pointer(510., 570.);
        d.tray_hint_dismissed = true;
        d.hover_at = Instant::now() - Duration::from_secs(1);
        d.move_pointer(512., 570.);
        d.draw_hint(&mut v);
        assert!(v.layers.is_empty());
        d.move_pointer(530., 570.);
        d.move_pointer(510., 570.);
        assert!(!d.tray_hint_dismissed);
        d.hover_at = Instant::now() - Duration::from_secs(1);
        d.draw_hint(&mut v);
        assert!(v.layers.iter().any(|l| l.key == "tip:hint:hiddenIcons"));
    }

    #[test]
    #[ignore = "offscreen settings using local Windows services"]
    fn trial_pointer_removal_review_cancels_and_rejects_stale_confirmation() {
        use glass_ui::view::{Application, View};
        let mut d = Desktop::new();
        d.command("settings:General");
        d.review_removal = true;
        let mut v = View::new(1920., 1080., (-1., -1.), false);
        d.draw(&mut v);
        assert!(d.actions.iter().any(|h| h.action == "cancelRemoval"));
        assert!(d.actions.iter().any(|h| h.action == "manageSetup"));
        assert!(d.actions.iter().any(|h| h.action == "confirmRemoval"));
        d.input(Event::Key(Key::Escape, false, false));
        assert!(!d.review_removal);
        d.command("confirmRemoval");
        assert!(!d.quit);
        d.remove_via_setup = true;
        d.command("exitForSetup");
        assert!(!d.quit);
        d.review_removal = true;
        d.draw(&mut v);
        assert!(d.actions.iter().any(|h| h.action == "exitForSetup"));
        assert!(!d.actions.iter().any(|h| h.action == "confirmRemoval"));
        d.review_removal = true;
        d.command("cancelRemoval");
        assert!(!d.review_removal && !d.quit);
        d.review_removal = true;
        d.open("");
        assert!(!d.review_removal && !d.quit);
    }

    #[test]
    #[ignore = "offscreen pill and settings navigation with Windows text metrics"]
    fn trial_pill_routes_colours_and_banner_fallback() {
        use glass_ui::view::{Application, View};
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        let draw = |desktop: &mut Desktop| {
            let mut view = View::new(2560., 1440., (-1., -1.), false);
            view.collect_access = true;
            desktop.draw(&mut view);
        };
        let (id, _) = d
            .cfg
            .import_pill(crate::extensions::TEMPLATE.as_bytes())
            .unwrap();
        let action = format!("customPill:{id}");
        draw(&mut d);
        assert!(d.actions.iter().any(|h| h.action == action));
        d.command(&action);
        assert_eq!(d.panel, "widget:network");
        assert_eq!(d.panel_source, Some(id));
        draw(&mut d);
        assert!(
            d.actions
                .iter()
                .any(|h| h.action == "configurePill:network")
        );
        d.command("configurePill:network");
        assert_eq!(PAGES[d.page], "Pills");
        assert_eq!(d.selected_pill, Some("network"));
        d.command("configurePill:discord");
        draw(&mut d);
        assert!(d.actions.iter().any(|h| h.action == "settings:Accounts"));
        d.command("settings:Accounts");
        assert!(d.selected_pill.is_none());
        assert_eq!(PAGES[d.page], "Accounts");
        d.command("settings:Weather");
        assert_eq!(PAGES[d.page], "Weather");
        d.command("settings:Appearance");
        d.command("set:palette:Lagoon");
        d.focus_field("edit:accent");
        assert!(d.save_field());
        assert!(d.cfg.colour_override("accent").is_none());
        d.focus_field("edit:glowColor");
        d.draft.begin("#52AB71");
        assert!(d.save_field());
        assert_eq!(d.cfg.colour_override("glowColor"), Some("#52AB71"));
        d.command("resetColour:glowColor");
        assert!(d.cfg.colour_override("glowColor").is_none());
        assert_eq!(d.cfg.text("palette"), "Lagoon");
        d.command(&format!("configurePill:{id}"));
        d.command(&format!("removePill:{id}"));
        assert!(d.cfg.custom_pill(id).is_none() && d.selected_pill.is_none());
        d.command("close");
        d.notify("Glass", "visible");
        assert!(d.toast.is_some());
        d.command("set:display.pill:None");
        d.notify("Glass", "hidden");
        assert!(d.toast.is_none());
        assert_eq!(d.notice.as_ref().unwrap().0, "hidden");
    }

    #[test]
    #[ignore = "offscreen plugin settings and synthetic connection flags only"]
    fn trial_codex_plugin_and_gmail_alert_controls() {
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        d.command("settings:Plugins");
        let rows = d.cfg.rows(d.page);
        assert!(
            rows.iter()
                .any(|r| r.key == "toggle:plugin.codex" || r.key == "plugin.codex")
        );
        assert!(
            rows.iter()
                .any(|r| r.key == "settings:Codex" && r.button() == "Open")
        );
        d.command("settings:Codex");
        assert_eq!(PAGES[d.page], "Codex");
        assert!(d.cfg.rows(d.page).iter().any(|r| r.key == "accounts:codex"));
        d.command("toggle:plugin.codex");
        d.open("widget:ai");
        assert_eq!(d.panel, "settings");
        d.open("chatgpt");
        assert_eq!(d.panel, "settings");
        d.command("settings:Accounts");
        assert!(!d.cfg.enabled("gmailAlerts"));
        d.command("toggle:gmailAlerts");
        d.cfg.toggle("gmailLink");
        d.command("toggle:gmailAlerts");
        assert!(d.cfg.enabled("gmailAlerts"));
        d.cfg.toggle("gmailLink");
        d.command("toggle:gmailAlerts");
        assert!(!d.cfg.enabled("gmailAlerts") && !d.gmail.busy());
    }

    #[test]
    #[ignore = "offscreen full bar and settings with synthetic monitor topology and no accounts"]
    fn trial_afterglow_displays_plugins_and_media_actions() {
        use glass_platform::{Display, Host, Monitor};
        use glass_ui::view::{Afterglow, Application, Effect, Paint, View};
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        let screens = (1..=4)
            .map(|id| Monitor {
                display: Display {
                    id,
                    primary: id == 1,
                },
                name: format!("Display {id}"),
                key: format!("{id:032x}"),
                width: 2560,
                height: 1440,
            })
            .collect::<Vec<_>>();
        let key = &screens[2].key;
        d.set_monitors(screens.clone());
        let draw = |d: &mut Desktop| {
            let mut v = View::new(2560., 1440., (-1., -1.), false);
            v.collect_access = true;
            d.draw(&mut v);
            v
        };
        d.command("settings:Displays");
        draw(&mut d);
        for m in &screens {
            assert!(
                d.actions
                    .iter()
                    .any(|h| h.action == format!("editDisplay:{}", m.key))
            );
        }
        d.command(&format!("editDisplay:{key}"));
        draw(&mut d);
        let select = format!("set:screen.{key}.align:Right");
        assert!(d.actions.iter().any(|h| h.action == select));
        d.command(&select);
        assert_eq!(d.cfg.display_align(Some(screens[2].display)), "Right");
        assert_eq!(d.cfg.display_align(Some(screens[3].display)), "Centre");
        d.set_monitors(screens[..2].to_vec());
        assert!(d.selected_display.is_none());
        d.command("settings:Plugins");
        draw(&mut d);
        assert!(d.actions.iter().any(|h| h.action == "toggle:plugin.gmail"));
        d.command("toggle:plugin.gmail");
        d.command("settings:Accounts");
        d.command("gmail:connect");
        assert!(!d.gmail.busy());
        d.command("toggle:plugin.spotify");
        d.command("accounts:library");
        assert_eq!(d.panel, "settings");
        d.command("toggle:plugin.spotify");
        d.command("set:theme:Afterglow");
        let (id, _) = d
            .cfg
            .import_pill(crate::extensions::TEMPLATE.as_bytes())
            .unwrap();
        d.command("close");
        let v = draw(&mut d);
        for name in ["cpu", "apps", "pill", "status", "discord", "gmail", id] {
            let layer = v
                .layers
                .iter()
                .find(|l| l.key == format!("bar:{name}"))
                .unwrap_or_else(|| panic!("missing {name}"));
            assert!(matches!(layer.effect, Effect::Pill { .. }));
            assert_eq!(layer.afterglow, Some(Afterglow::Pill));
            assert!(layer.wave.is_some());
            assert!(
                layer
                    .items
                    .iter()
                    .any(|i| matches!(i.paint, Paint::Fill(_,0x161619,a) if (a-0.89).abs()<0.001)),
                "{name}"
            );
        }
        d.command("openGmail");
        draw(&mut d);
        assert_eq!(d.panel, "gmail");
        assert!(d.actions.iter().any(|h| h.action == "gmail:inbox"));
        assert!(d.actions.iter().any(|h| h.action == "settings:Accounts"));
        d.command("settings:Plugins");
        d.command("toggle:plugin.gmail");
        d.command("close");
        draw(&mut d);
        assert!(!d.actions.iter().any(|h| h.action == "openGmail"));
        d.command("set:theme:Dark");
        assert!(!d.cfg.compact_layout() && d.cfg.pill_active("network"));
    }

    #[test]
    #[ignore = "offscreen Spotify tab and keyboard navigation using synthetic saved playlists"]
    fn trial_spotify_opens_playlists_directly_and_esc_clears_search() {
        use glass_ui::view::{Application, View};
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        let pins = serde_json::json!([
            {"id":"0123456789abcdefghijkl","name":"Morning"},
            {"id":"abcdefghijkl0123456789","name":"Evening"}
        ]);
        d.player = player::Player::restore(Some(&pins));
        let draw = |d: &mut Desktop| {
            let mut v = View::new(1920., 1080., (-1., -1.), false);
            v.collect_access = true;
            d.draw(&mut v);
            assert!(!d.player.spotify.busy());
            assert!(d.actions.iter().all(|h| !matches!(
                h.action.as_str(),
                "music:pinned" | "music:add" | "music:save"
            )));
            d.actions
                .iter()
                .filter(|h| h.action.starts_with("music:external:"))
                .count()
        };
        d.open("player");
        assert_eq!(draw(&mut d), 0);
        let spotify = d
            .actions
            .iter()
            .find(|h| h.action == "music:only")
            .unwrap()
            .clone();
        let (x, y) = (spotify.rect.x + 6., spotify.rect.y + 6.);
        d.input(Event::Down(Some(spotify.clone()), x, y, None));
        d.input(Event::Up(Some(spotify), x, y));
        assert_eq!(draw(&mut d), 2);
        d.focus_field("query");
        for c in "even".chars() {
            d.input(Event::Text(c));
        }
        assert_eq!(draw(&mut d), 1);
        assert!(
            d.actions
                .iter()
                .any(|h| h.action == "music:external:abcdefghijkl0123456789")
        );
        d.input(Event::Key(Key::Escape, false, false));
        assert_eq!(draw(&mut d), 2);
        assert_eq!(d.panel, "player");
        d.command("close");
        d.open("player");
        assert_eq!(draw(&mut d), 2);
        assert_eq!(d.player.save(), pins);
    }

    #[test]
    #[ignore = "offscreen account navigation without authentication"]
    fn guided_spotify_setup_stays_in_accounts_without_desktop_access() {
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        d.cfg
            .set_text("spotifyApp", "abcdef0123456789abcdef0123456789");
        d.open_accounts(Some(preferences::Account::Spotify));
        d.command("accounts:library");
        assert_eq!(d.panel, "settings");
        assert_eq!(d.selected_account, Some(preferences::Account::Spotify));
        assert!(!d.player.spotify.busy() && !d.cfg.enabled("spotifyLink"));
    }

    #[test]
    #[ignore = "offscreen account navigation without authentication"]
    fn trial_account_setup_rejects_bad_edits_and_waits_for_an_id() {
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        d.cfg.toggle("manualClients");
        d.command("settings:Accounts");
        d.command("discord:connect");
        assert_eq!(d.panel, "settings");
        assert!(!d.discord.snapshot().connecting && !d.cfg.enabled("discordLink"));
        d.command("accounts:library");
        assert_eq!(d.panel, "player");
        assert_eq!(d.player.submit(), Some("connect"));
        assert!(d.query.is_empty() && !d.player.spotify.busy());
        d.command("settings:Accounts");
        for (key, id) in [
            ("discordApp", "123456789012345678"),
            ("spotifyApp", "abcdef0123456789abcdef0123456789"),
        ] {
            d.cfg.set_text(key, id);
            d.focus_field(&format!("edit:{key}"));
            d.draft.begin("invalid ID");
            assert!(!d.save_field());
            assert_eq!(d.cfg.text(key), id);
        }
        d.open("player");
        d.command("music:setup");
        assert_eq!(d.query, d.cfg.text("spotifyApp"));
        assert!(!d.player.spotify.busy());
    }

    #[test]
    #[ignore = "offscreen Discord settings with Windows text metrics"]
    fn trial_discord_unlink_only_works_in_settings_and_is_searchable() {
        use glass_ui::view::{Application, View};
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        assert!(!d.cfg.enabled("discordLink"));
        d.cfg.set_text("discordApp", "123456789012345678");
        d.cfg.toggle("discordLink");
        d.open("discord");
        d.command("discord:cancel");
        assert!(d.cfg.enabled("discordLink"));
        d.command("discord:unlink");
        assert!(d.cfg.enabled("discordLink"));
        d.command("settings:Accounts");
        d.command("discord:cancel");
        assert!(d.cfg.enabled("discordLink"));
        d.query = "unlink discord".into();
        let mut view = View::new(1920., 1080., (-1., -1.), false);
        d.draw(&mut view);
        assert!(d.actions.iter().any(|hit| hit.action == "discord:unlink"));
        d.command("discord:unlink");
        assert!(!d.cfg.enabled("discordLink"));
        assert!(d.cfg.pill_active("discord"));
        assert_eq!(d.panel, "settings");
        d.query.clear();
        let mut view = View::new(1920., 1080., (-1., -1.), false);
        view.collect_access = true;
        d.draw(&mut view);
        // The read-only preview cannot sign in. Check that it explains why,
        // then exercise the exact same page with the installed UI capabilities.
        assert!(!d.actions.iter().any(|hit| hit.action == "discord:connect"));
        assert!(
            view.accessible
                .iter()
                .any(|a| a.disabled && a.name.contains("Discord"))
        );
        assert!(!d.actions.iter().any(|hit| hit.action == "discord:unlink"));
        let mut installed = View::new(1920., 1080., (-1., -1.), false);
        let area = glass_ui::view::Rect::new(300., 180., 880., 620.);
        installed.layer("settings", area);
        preferences::draw_installed_settings(&mut d, &mut installed, area);
        assert!(
            installed
                .hits
                .iter()
                .any(|hit| hit.action == "discord:connect")
        );
        assert!(
            !installed
                .hits
                .iter()
                .any(|hit| hit.action == "discord:unlink")
        );
    }

    #[test]
    #[ignore = "offscreen settings using local Windows services"]
    fn trial_pointer_settings_search_uses_real_controls_and_keeps_the_original_page() {
        use glass_ui::view::{Application, Role, View};
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        let draw = |d: &mut Desktop| {
            let mut v = View::new(1920., 1080., (-1., -1.), false);
            v.collect_access = true;
            d.draw(&mut v);
            v
        };
        d.command("settings:Bar");
        let page = d.page;
        let v = draw(&mut d);
        assert!(
            v.accessible
                .iter()
                .any(|a| a.focused && a.role == Role::Edit && a.name == "Search settings")
        );
        d.scroll = d.max_scroll;
        for c in "spotify controls".chars() {
            d.input(Event::Text(c));
        }
        let v = draw(&mut d);
        assert_eq!(d.scroll, 0.);
        assert!(v.accessible.iter().any(|a| a.role == Role::Toggle
            && a.name == "Playback buttons in Now Playing"
            && a.hit.action == "toggle:spotify"));
        d.input(Event::Key(Key::Tab, false, false));
        draw(&mut d);
        assert_eq!(d.actions[d.focus.unwrap()].action, "toggle:spotify");
        let before = d.cfg.enabled("spotify");
        d.input(Event::Key(Key::Enter, false, false));
        draw(&mut d);
        assert_ne!(d.cfg.enabled("spotify"), before);
        d.input(Event::Key(Key::Other(70), true, false));
        draw(&mut d);
        assert_eq!(d.draft.selected(), "spotify controls");
        d.input(Event::Key(Key::Escape, false, false));
        draw(&mut d);
        assert!(d.query.is_empty());
        assert_eq!(d.page, page);
        assert_eq!(d.panel, "settings");
        assert_eq!(d.actions[d.focus.unwrap()].action, "query");
        d.input(Event::Key(Key::Escape, false, false));
        assert!(d.panel.is_empty());
    }

    #[test]
    #[ignore = "offscreen desktop input and layout using local Windows services"]
    fn trial_pointer_panels_use_their_own_pill_without_returning_keyboard_focus() {
        use glass_ui::view::{Application, Effect, View};
        let mut desktop = Desktop::new();
        desktop.cfg = crate::settings::Settings::default();
        assert!(desktop.cfg.enabled("floating"));
        let draw = |d: &mut Desktop| {
            let mut view = View::new(2560., 1440., (-1., -1.), false);
            d.draw(&mut view);
            view
        };
        for (action, owner) in [
            ("start", "apps"),
            ("clockHome", "status"),
            ("player", "pill"),
            ("quick", "status"),
            ("widget:network", "network"),
        ] {
            draw(&mut desktop);
            let hit = desktop
                .actions
                .iter()
                .rev()
                .find(|h| h.action == action)
                .unwrap_or_else(|| panic!("missing {action}"))
                .clone();
            let (x, y) = (hit.rect.x + 2., hit.rect.y + 2.);
            desktop.input(Event::Down(Some(hit.clone()), x, y, None));
            desktop.input(Event::Up(Some(hit), x, y));
            let opened = draw(&mut desktop);
            let panel = opened
                .layers
                .iter()
                .find(|l| l.key.starts_with("panel:"))
                .unwrap_or_else(|| panic!("panel missing for {action}"));
            let pill = desktop.panel_rect(owner).unwrap();
            if action == "player" {
                assert_eq!(panel.key, "panel:player");
                assert!(desktop.actions.iter().any(|h| h.action == "music:only"));
                assert!(desktop.actions.iter().all(|h| !matches!(
                    h.action.as_str(),
                    "music:add" | "music:pinned" | "music:save"
                )));
                assert!(
                    !desktop
                        .actions
                        .iter()
                        .skip(desktop.focus_base)
                        .any(|h| h.action.starts_with("home") || h.action == "clockHome")
                );
            }
            assert!(matches!(panel.effect, Effect::Popup { .. }), "{action}");
            assert!(panel.bounds.y + panel.bounds.height < pill.y, "{action}");
            assert!(
                opened
                    .layers
                    .iter()
                    .any(|layer| layer.key == format!("bar:{owner}") && layer.bounds == pill)
            );
            if action.starts_with("widget:") {
                assert!(
                    (panel.bounds.x + panel.bounds.width / 2. - pill.x - pill.width / 2.).abs()
                        <= 1.
                );
            }
            desktop.open("");
            assert!(
                !draw(&mut desktop)
                    .layers
                    .iter()
                    .any(|l| l.key == "keyboard-focus")
            );
        }
        desktop.focus = desktop.actions.iter().position(|h| h.action == "start");
        assert!(desktop.focus.is_some());
        desktop.command("start");
        desktop.open("");
        assert!(
            draw(&mut desktop)
                .layers
                .iter()
                .any(|l| l.key == "keyboard-focus")
        );
    }
    #[test]
    fn preview_mixer_and_live_session_ids_never_alias() {
        assert_eq!(mixer_id("mixLevel:3"), Some(MixerTarget::Session(3)));
        assert_eq!(mixer_id("exampleMixLevel:3"), Some(MixerTarget::Example(3)));
        assert_eq!(mixer_id("mixMute:3"), None);
        assert_eq!(mixer_id("mixLevel:3:1"), None);
    }

    #[test]
    fn pill_and_flyout_wheel_never_select_the_system_endpoint() {
        for status in [true, false] {
            assert_eq!(
                wheel_target(true, false, status),
                Some(VolumeTarget::Player)
            );
            assert_eq!(
                wheel_target(false, true, status),
                Some(VolumeTarget::Player)
            );
        }
        assert_eq!(wheel_target(false, false, true), Some(VolumeTarget::System));
        assert_eq!(wheel_target(false, false, false), None);
    }
    #[test]
    fn preview_never_routes_live_commands_and_requires_a_matching_release() {
        let mut held = false;
        let hit = |action: &str| {
            Some(Hit {
                action: action.into(),
                rect: glass_ui::view::Rect::new(0., 0., 90., 42.),
            })
        };
        for event in [
            Event::Key(Key::Space, true, false),
            Event::Key(Key::Delete, false, false),
            Event::Wheel(1., 0., 0.),
            Event::Middle(hit("activate:123")),
            Event::Down(hit("activate:123"), 0., 0., None),
            Event::Up(hit("stopGame"), 0., 0.),
            Event::Down(hit("stopGame"), 0., 0., None),
            Event::Cancel,
            Event::Up(hit("stopGame"), 0., 0.),
        ] {
            assert!(!preview_exit(&event, "stopGame", &mut held));
        }
        assert!(!preview_exit(
            &Event::Down(hit("resume"), 0., 0., None),
            "resume",
            &mut held
        ));
        assert!(preview_exit(
            &Event::Up(hit("resume"), 0., 0.),
            "resume",
            &mut held
        ));
        assert!(preview_exit(
            &Event::Key(Key::Escape, false, false),
            "stopGame",
            &mut held
        ));
    }

    #[test]
    fn widget_commands_never_submit_a_field_instead() {
        for input in [
            "wd:input",
            "wd:news:address",
            "home:task",
            "edit:themeCity",
            "home:event:2026-01-01",
        ] {
            assert!(text_target(input));
        }
        for button in [
            "wd:news:load",
            "wd:pin:Editor",
            "wd:news:relay",
            "wd:close",
            "home:stop",
        ] {
            assert!(!text_target(button));
        }
    }

    #[test]
    fn keyboard_skips_inert_regions_and_wraps_both_ways() {
        let hits = ["inside", "speaker", "volumeInside", "playerVolume"].map(|action| Hit {
            rect: glass_ui::view::Rect::new(0., 0., 20., 20.),
            action: action.into(),
        });
        assert_eq!(next_focus(&hits, None, false), Some(1));
        assert_eq!(next_focus(&hits, Some(1), true), Some(3));
        assert_eq!(next_focus(&hits, Some(3), false), Some(1));
        assert_eq!(next_focus(&hits[..1], None, true), None);
        assert_eq!(next_focus(&[], None, false), None);
    }

    #[test]
    fn repinning_restores_a_hidden_window_even_if_catalogue_case_differs() {
        let mut pins = Pins {
            hidden: vec!["firefox".into()],
            ..Default::default()
        };
        pins.toggle_bar("Firefox");
        assert_eq!(pins.bar, ["Firefox"]);
        assert!(pins.hidden.is_empty());
        pins.toggle_bar("firefox");
        assert!(pins.bar.is_empty());
    }

    #[test]
    fn seek_clamps_to_the_current_track() {
        assert_eq!(seek_position(-1., 180), Some(0));
        assert_eq!(seek_position(0.5, 181), Some(91));
        assert_eq!(seek_position(1.8, 180), Some(180));
        assert_eq!(seek_position(0.5, 0), None);
        assert_eq!(seek_position(f32::NAN, 180), None);
    }
    #[test]
    fn hide_policy_honours_maximized_windows() {
        assert!(!auto_hide("Never", true));
        assert!(!auto_hide("When in the way", false));
        assert!(auto_hide("When in the way", true));
        assert!(auto_hide("Always", false));
    }
    #[test]
    fn range_can_name_an_individual_pill() {
        assert_eq!(
            range("range:0:100:opacity:memory"),
            Some((0, 100, "opacity:memory"))
        );
        assert!(range("range:foo:2:x").is_none());
    }
}
