mod apps;
mod badges;
mod host;
pub(crate) use apps::AppNames;
pub(crate) mod samples;
mod updates;
mod wallpaper;

use self::wallpaper::Wallpapers;
use crate::{
    bar,
    gaming::Gaming,
    hardware::Monitor,
    panels::{self, home::Home, player::Player},
    settings::{Settings, Writer},
    widgets::Widgets,
};
use glass_platform::{
    catalog,
    gaming::Detector,
    hardware::{Hardware, Reading},
    sources::{self, LocalTime, Media, Sources, Stats, Track, Window},
};
use glass_ui::view::{Application, Event, Hit, Rect, View};
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

struct Sample {
    feeds: crate::plugins::Feeds,
    codex_detection: Option<u64>,
    collected: Instant,
    stats: Stats,
    hardware: Option<HardwareSample>,
}

enum Request {
    All,
    Windows,
}

struct HardwareSample {
    collected: Instant,
    session: u64,
    reading: Reading,
}

#[derive(Clone, Copy, Default)]
struct Watch {
    badges: bool,
    bell: bool,
    feeds: crate::plugins::FeedKeys,
    meters: sources::MeterDemand,
    codex: bool,
    codex_session: u64,
    gaming: bool,
    hardware: bool,
    game_session: u64,
    hardware_session: u64,
}

impl Watch {
    fn update(&mut self, cfg: &Settings, panel: &str, hidden: Option<&Gaming>) -> bool {
        let active = |id: &str| cfg.needs_pill(id, panel, hidden);
        let hardware = active("hardware");
        let bell = active("status");
        let badges = cfg.enabled("appBadges") && active("apps");
        // Running Codex adds the session pill to layout. Keep just its process
        // detector eligible when crowded, or each redraw would toggle it back on.
        let session = cfg.pill_active("chatgpt") && !hidden.is_some_and(|g| g.hides("chatgpt"));
        let codex = cfg.enabled(crate::plugins::CODEX.key)
            && (session || panel == "chatgpt" || active("ai"));
        let mut meters = sources::MeterDemand {
            battery: active("status") && cfg.text("battery") != "Hidden",
            cpu: hardware || active("cpu"),
            memory: active("memory"),
            disk: active("disk"),
            network: active("network") || active("status"),
        };
        let mut feeds = crate::plugins::FeedKeys::default();
        for (slot, (id, pill)) in cfg.custom_pills().enumerate() {
            if active(id) {
                pill.add_demand(&mut meters, panel == id);
                if pill.needs_feed(panel == id) && cfg.enabled(crate::plugins::LOCAL.key) {
                    feeds[slot] = cfg.feed_key(id);
                }
            }
        }
        let changed = self.configure(cfg.enabled("game"), hardware)
            || self.bell != bell
            || self.badges != badges
            || self.feeds != feeds
            || self.codex != codex
            || self.meters != meters;
        self.bell = bell;
        self.badges = badges;
        self.feeds = feeds;
        self.codex_session = self
            .codex_session
            .wrapping_add(u64::from(self.codex != codex));
        self.codex = codex;
        self.meters = meters;
        changed
    }

    fn configure(&mut self, gaming: bool, hardware: bool) -> bool {
        if self.gaming == gaming && self.hardware == hardware {
            return false;
        }
        self.game_session = self
            .game_session
            .wrapping_add(u64::from(self.gaming != gaming));
        self.hardware_session = self
            .hardware_session
            .wrapping_add(u64::from(self.hardware != hardware));
        self.gaming = gaming;
        self.hardware = hardware;
        true
    }

    fn accepts(self, sample: &HardwareSample) -> bool {
        self.hardware && self.hardware_session == sample.session
    }

    fn codex_running(self, detection: Option<u64>) -> bool {
        self.codex && detection == Some(self.codex_session)
    }
}

#[derive(Default)]
struct Observations {
    badges: Arc<badges::Results>,
    // The bounded channel only wakes the sampler. A queued wakeup always
    // picks up the latest settings, even after a rapid off/on sequence.
    requested: Mutex<Watch>,
    latest: Mutex<Option<Sample>>,
    windows: Mutex<Option<Vec<Window>>>,
    game: AtomicU64,
}

impl Observations {
    fn publish_game(&self, watch: Watch, active: bool) {
        // Publish the detection and its session in the same atomic write.
        let value = (watch.game_session << 1) | u64::from(watch.gaming && active);
        self.game.store(value, Ordering::Release);
    }

    fn game_active(&self, watch: Watch) -> bool {
        watch.gaming && self.game.load(Ordering::Acquire) == ((watch.game_session << 1) | 1)
    }

    fn publish(&self, sample: Sample) {
        *self.latest.lock().unwrap_or_else(|err| err.into_inner()) = Some(sample);
    }

    fn publish_windows(&self, windows: Vec<Window>) {
        // Release the old titles after unlocking the slot.
        let old = self
            .windows
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .replace(windows);
        drop(old);
    }

    fn take(&self) -> Option<Sample> {
        self.latest.try_lock().ok()?.take()
    }
}

struct Observer {
    has_snapshot: bool,
    ask: SyncSender<Request>,
    refresh_until: Option<Instant>,
    observations: Arc<Observations>,
    catalog: Option<Receiver<catalog::Discovery>>,
    due: Instant,
    watch: Watch,
}

impl Observer {
    fn new(cfg: &Settings, pins: &[String], widgets: &Widgets) -> Self {
        if cfg!(test) {
            // No catalogue, process discovery or OS telemetry in offscreen views.
            return Self {
                ask: sync_channel(1).0,
                has_snapshot: false,
                refresh_until: None,
                observations: Arc::default(),
                catalog: None,
                due: Instant::now(),
                watch: Watch::default(),
            };
        }
        let (list, catalog) = sync_channel(1);
        let size = cfg.number("iconSize") as f32 * cfg.number("scale") as f32 / 100.;
        let mut pins = pins
            .iter()
            .take(catalog::Discovery::PIN_LIMIT)
            .map(|name| (name.clone(), size))
            .collect::<Vec<_>>();
        widgets.prepare_dock(&mut pins);
        let saved = cfg.extra("localApps").cloned().unwrap_or_default();
        let _ = thread::Builder::new()
            .name("Glass catalogue".into())
            .spawn(move || {
                let _ = list.send(catalog::Discovery::load(&saved, &pins));
            });
        let (ask, requests) = sync_channel(1);
        let observations = Arc::new(Observations::default());
        let publish = observations.clone();
        let _ = thread::Builder::new()
            .name("Glass observations".into())
            .spawn(move || {
                let mut counters = Sources::default();
                let mut tasks = sources::TaskList::default();
                let mut indicators = badges::Reader::default();
                let mut hardware = None;
                let mut detector = Detector::default();
                let mut codex = glass_platform::codex::DesktopProcess::default();
                let mut watch = Watch::default();
                loop {
                    // A minimised preview has no timer. Continue publishing just
                    // fullscreen visibility without collecting windows or sensors.
                    let request = if watch.gaming {
                        match requests.recv_timeout(Duration::from_millis(500)) {
                            Ok(request) => Some(request),
                            Err(RecvTimeoutError::Disconnected) => break,
                            Err(RecvTimeoutError::Timeout) => None,
                        }
                    } else {
                        let Ok(request) = requests.recv() else { break };
                        Some(request)
                    };
                    let next = *publish
                        .requested
                        .lock()
                        .unwrap_or_else(|err| err.into_inner());
                    if watch.game_session != next.game_session {
                        detector = Detector::default();
                    }
                    if watch.hardware_session != next.hardware_session {
                        hardware = None;
                    }
                    if watch.codex_session != next.codex_session {
                        codex = Default::default();
                    }
                    watch = next;
                    publish.publish_game(watch, detector.sample(watch.gaming));
                    let Some(request) = request else { continue };
                    let windows = tasks.windows();
                    if matches!(request, Request::All) {
                        indicators.sample(watch.badges, watch.bell, &windows, &publish.badges);
                    }
                    publish.publish_windows(windows);
                    if matches!(request, Request::Windows) {
                        continue;
                    }
                    let stats = counters.sample(watch.meters);
                    let collected = Instant::now();
                    let reading = watch.hardware.then(|| {
                        let reading = hardware.get_or_insert_with(Hardware::default).sample();
                        HardwareSample {
                            collected: Instant::now(),
                            session: watch.hardware_session,
                            reading,
                        }
                    });
                    publish.publish(Sample {
                        feeds: watch
                            .feeds
                            .into_iter()
                            .flatten()
                            .filter_map(|key| Some((key, glass_platform::pill_feed::read(key)?)))
                            .collect(),
                        codex_detection: (watch.codex && codex.running())
                            .then_some(watch.codex_session),
                        collected,
                        stats,
                        hardware: reading,
                    });
                }
            });
        let now = Instant::now();
        let mut observer = Self {
            ask,
            has_snapshot: false,
            refresh_until: None,
            watch: Watch::default(),
            observations,
            catalog: Some(catalog),
            due: now,
        };
        observer.update(cfg, "", now, None);
        observer
    }

    fn take_window_changes(&mut self, current: &[Window]) -> Option<Vec<Window>> {
        let next = self.observations.windows.try_lock().ok()?.take()?;
        self.has_snapshot = true;
        // An identical reply still completes the switcher's fast polling burst.
        // Compare after releasing the lock, including placement and Z order.
        self.refresh_until = None;
        (next != current).then_some(next)
    }

    fn update(&mut self, cfg: &Settings, panel: &str, now: Instant, hidden: Option<&Gaming>) {
        if self.watch.update(cfg, panel, hidden) {
            *self
                .observations
                .requested
                .lock()
                .unwrap_or_else(|err| err.into_inner()) = self.watch;
            self.due = now;
        }
        if now >= self.due {
            match self.ask.try_send(Request::All) {
                Ok(()) => {}
                Err(std::sync::mpsc::TrySendError::Full(_)) => return,
                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                    self.observations.publish_game(self.watch, false)
                }
            }
            let fast = self.watch.gaming || panel == "hardware" || panel.starts_with("widget:");
            self.due = now + Duration::from_secs(if fast { 1 } else { 2 });
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Pins {
    pub bar: Vec<String>,
    pub start: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) folders: Vec<panels::start::folders::Folder>,
    pub recent: Vec<String>,
    pub hidden: Vec<String>,
    pub tray: Vec<String>,
}

impl Pins {
    fn references(&self, name: &str) -> bool {
        [&self.bar, &self.start, &self.recent, &self.tray]
            .into_iter()
            .flatten()
            .any(|item| item.eq_ignore_ascii_case(name))
    }
}

#[test]
fn every_saved_launch_reference_keeps_the_file_identity() {
    let pins = Pins {
        bar: vec!["Bar".into()],
        start: vec!["Start".into()],
        folders: vec![],
        recent: vec!["Recent".into()],
        tray: vec!["Tray".into()],
        hidden: vec!["Hidden".into()],
    };
    assert!(
        ["bar", "start", "recent", "tray"]
            .iter()
            .all(|name| pins.references(name))
    );
    assert!(!pins.references("hidden"));
}

pub struct Press {
    pub hit: Hit,
    pub start: (f32, f32),
    pub last: (f32, f32),
    pub time: Instant,
    pub dragged: bool,
    pub ripple_pending: bool,
    pub drag: Option<crate::drag::Drag>,
    pub widget_press: bool,
    pub hold_cancelled: bool,
    pub minimize: bool,
}

type Picture = Arc<[u8]>;

pub struct Shot {
    pub image: Picture,
    pub from: Rect,
    pub started: Instant,
    pub expires: Instant,
}

pub struct Desktop {
    pub cfg: Settings,
    pub backdrop_available: bool,
    pub widgets: Widgets,
    pub samples: samples::Samples,
    pub example_mix: panels::mixer::ExampleMix,
    pub chatgpt: panels::chatgpt::State,
    pub(crate) insights: crate::insights::Insights,
    pub discord: glass_platform::discord::Voice,
    pub gmail: glass_platform::gmail::Gmail,
    pub feeds: crate::plugins::Feeds,
    pub codex_running: bool,
    pub(crate) settings_search: crate::panels::preferences::Search,
    pub(crate) start_search: panels::start::Search,
    pub(crate) start_page: panels::start::folders::Page,
    pub(crate) switch_filter: panels::switcher::Filter,
    pub(crate) sign_in: glass_platform::startup::Startup,
    pub(crate) updates: glass_platform::updates::Updates,
    update_prompt: updates::Prompt,
    next_update: Instant,
    pub(crate) review_removal: bool,
    pub(crate) layout_review: Option<Box<crate::settings::PortableLayout>>,
    pub(crate) selected_pill: Option<&'static str>,
    pub(crate) selected_account: Option<panels::preferences::Account>,
    pub(crate) account_guide: Option<panels::preferences::AccountGuide>,
    pub(crate) welcome_open: bool,
    pub(crate) selected_display: Option<String>,
    pub(crate) light_mode: bool,
    pub(crate) remove_via_setup: bool,
    pub(crate) mixer_close: Option<panels::mixer::ClosePrompt>,
    pub home: Home,
    pub(crate) clip_history: Option<Box<panels::history::History>>,
    pub player: Player,
    pub monitor: Monitor,
    pub gaming: Gaming,
    pub game_active: bool,
    pub pins: Pins,
    pub windows: Vec<Window>,
    pub(crate) badges: badges::Badges,
    pub(crate) file_hover: crate::input::FileHover,
    closed_launchers: Vec<isize>,
    opened_launchers: Vec<isize>,
    opened_at: Option<Instant>,
    pub(crate) pending_launch: Option<(String, Instant)>,
    pub(crate) hidden_icons: glass_platform::guardian::tray::HiddenIcons,
    pub(crate) tray_hint_dismissed: bool,
    pub(crate) tray_motion: Option<f32>,
    pub(crate) tray_buttons: glass_platform::guardian::tray::TrayButtons,
    pub(crate) close_requests: sources::CloseRequests,
    pub(crate) program_requests: catalog::ProgramRequests,
    pub apps: AppNames,
    pub stats: Stats,
    pub sampled_at: Option<Instant>,
    pub history: [Vec<f32>; 3],
    pub time: LocalTime,
    pub startup: Instant,
    pub media: Media,
    pub local: glass_platform::files::LocalPlayer,
    pub wallpaper: Option<Picture>,
    pub custom_picture: bool,
    pub brightness: u8,
    pub night: bool,
    pub devices: panels::quick::Devices,
    wallpapers: Wallpapers,
    pub meter: Option<(u8, Instant)>,
    pub shot: Option<Shot>,
    pub panel_bounds: Option<Rect>,
    pub layout: Option<(Rect, glass_ui::view::Effect, f32)>,
    pub panel_zoom: f32,
    pub page_revision: u64,
    pub tip_bounds: Option<Rect>,
    pub track: Option<Track>,
    pub pulse_visible: bool,
    voice_glow_visible: bool,
    pub media_pulse: bar::AudioPulse,
    pub discord_pulse: bar::AudioPulse,
    pub panel: String,
    pub page: usize,
    pub scroll: f32,
    pub nav_scroll: f32,
    pub app_scroll: usize,
    pub max_scroll: f32,
    pub query: String,
    pub selected: usize,
    pub edit: String,
    pub draft: crate::settings::Draft,
    pub field: String,
    pub hint_due: bool,
    pub bar: Vec<(String, Rect)>,
    pub pointer: (f32, f32),
    pub suppress_lens: bool,
    pub size: (f32, f32),
    pub pressed: Option<Press>,
    pub actions: Vec<Hit>,
    pub focus: Option<usize>,
    pub focus_base: usize,
    pub pending_focus: Option<String>,
    pub widget_hits: usize,
    pub menu: Option<(String, f32, f32)>,
    pub menu_scroll: f32,
    pub menu_limit: f32,
    pub custom_icons: std::collections::BTreeMap<String, Picture>,
    pub dropped: Option<String>,
    pub block_click: Option<Instant>,
    pub opener: Option<String>,
    pub panel_source: Option<&'static str>,
    pub hover: String,
    pub hover_at: Instant,
    pub tooltip: Option<isize>,
    pub tip_page: usize,
    pub volume: bool,
    pub pin_volume: bool,
    pub volume_dismissed: bool,
    pub hidden: bool,
    pub last_seen: Instant,
    pub replay_at: Option<Instant>,
    pub hop: Option<(isize, u64, glass_ui::motion::Hop)>,
    pub reveal_origin: Option<(f32, f32)>,
    pub game: bool,
    pub fullscreen: bool,
    pub overlay: bool,
    pub display: Option<glass_platform::Display>,
    pub toast: Option<(&'static str, String, Instant)>,
    pub alerts: glass_platform::alerts::Alerts,
    pub notice: Option<(String, Instant)>,
    pub quit: bool,
    pub suspended: bool,
    pub preview_held: bool,
    pub changed: bool,
    writer: Writer,
    pub(crate) writable: bool,
    pub(crate) reduced_motion: bool,
    observer: Observer,
}

impl Desktop {
    pub fn new() -> Self {
        let settings = if cfg!(test) {
            Ok(Settings::default())
        } else {
            Settings::load()
        };
        let writable = settings.is_ok();
        let cfg = settings.unwrap_or_else(|_| {
            // An unreadable preference must not silently take over a shortcut.
            let mut fallback = Settings::default();
            if fallback.enabled("altKey") {
                fallback.toggle("altKey");
            }
            fallback
        });
        glass_platform::diagnostics::record("settings.load", i64::from(writable));
        let mut widgets = Widgets::default();
        let mut home = Home::default();
        let mut gaming = Gaming::new(&cfg);
        if let Some(value) = cfg.extra("gaming") {
            gaming.restore(value, &cfg);
        }
        if let Some(values) = cfg.extra("desktops") {
            widgets.restore(values)
        }
        widgets.initialise_dock(glass_platform::guardian::supervised_desktop());
        if let Some(news) = cfg.extra("news") {
            widgets.restore_news(news);
        }
        if !writable {
            widgets.set_read_only();
        } else if !cfg!(test)
            && let Some(folder) = glass_platform::settings_folder()
        {
            widgets.open_news_photos(folder);
        }
        if let Some(values) = cfg.extra("home") {
            home.restore(values);
            if cfg.enabled("resumeTimer") {
                home.restore_timer(values);
            }
        }
        home.set_agenda(widgets.agenda());
        let pins: Pins = cfg
            .extra("home")
            .and_then(|v| v.get("launcher"))
            .or(glass_platform::diagnostics::trial_pins())
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let now = Instant::now();
        let mut desktop = Self {
            observer: Observer::new(&cfg, &pins.bar, &widgets),
            example_mix: panels::mixer::ExampleMix::restore(cfg.extra("home")),
            chatgpt: Default::default(),
            insights: Default::default(),
            discord: Default::default(),
            gmail: Default::default(),
            feeds: Vec::new(),
            codex_running: false,
            settings_search: Default::default(),
            start_search: Default::default(),
            start_page: Default::default(),
            switch_filter: Default::default(),
            sign_in: Default::default(),
            updates: Default::default(),
            update_prompt: Default::default(),
            next_update: now + Duration::from_secs(120),
            review_removal: false,
            layout_review: None,
            selected_pill: None,
            selected_account: None,
            account_guide: None,
            welcome_open: false,
            selected_display: None,
            light_mode: false,
            remove_via_setup: false,
            mixer_close: None,
            player: Player::restore(cfg.extra("player")),
            monitor: Monitor::default(),
            gaming,
            game_active: false,
            wallpapers: Wallpapers::default(),
            meter: None,
            shot: None,
            panel_bounds: None,
            layout: None,
            panel_zoom: 1.,
            page_revision: 0,
            tip_bounds: None,
            cfg,
            backdrop_available: true,
            widgets,
            samples: Default::default(),
            home,
            clip_history: None,
            pins,
            local: Default::default(),
            wallpaper: None,
            custom_picture: false,
            brightness: 84,
            night: false,
            devices: Default::default(),
            windows: Vec::new(),
            badges: Default::default(),
            file_hover: Default::default(),
            closed_launchers: Vec::new(),
            opened_launchers: Vec::new(),
            opened_at: None,
            pending_launch: None,
            hidden_icons: Default::default(),
            tray_hint_dismissed: false,
            tray_motion: None,
            tray_buttons: Default::default(),
            close_requests: Default::default(),
            program_requests: Default::default(),
            apps: Default::default(),
            stats: Stats::default(),
            sampled_at: None,
            history: Default::default(),
            time: sources::local_time(),
            startup: now,
            #[cfg(not(test))]
            media: Media::default(),
            #[cfg(test)]
            media: Media::disconnected(),
            track: None,
            pulse_visible: false,
            voice_glow_visible: false,
            media_pulse: bar::AudioPulse::default(),
            discord_pulse: bar::AudioPulse::default(),
            panel: String::new(),
            page: 0,
            scroll: 0.,
            nav_scroll: 0.,
            app_scroll: 0,
            max_scroll: 0.,
            query: String::new(),
            selected: 0,
            edit: String::new(),
            draft: Default::default(),
            field: String::new(),
            hint_due: false,
            bar: Vec::new(),
            pointer: (-1., -1.),
            suppress_lens: false,
            size: (0., 0.),
            pressed: None,
            actions: Vec::new(),
            focus: None,
            focus_base: 0,
            pending_focus: None,
            widget_hits: 0,
            menu: None,
            menu_scroll: 0.,
            menu_limit: 0.,
            custom_icons: Default::default(),
            dropped: None,
            block_click: None,
            opener: None,
            panel_source: None,
            hover: String::new(),
            hover_at: now,
            tooltip: None,
            tip_page: 0,
            volume: false,
            pin_volume: false,
            volume_dismissed: false,
            hidden: false,
            last_seen: now,
            replay_at: None,
            hop: None,
            reveal_origin: None,
            game: false,
            toast: None,
            alerts: Default::default(),
            notice: (!writable).then(|| {
                (
                    "Settings could not be read. Saving is disabled.".into(),
                    now + Duration::from_secs(10),
                )
            }),
            quit: false,
            suspended: false,
            preview_held: false,
            changed: false,
            fullscreen: false,
            overlay: glass_platform::guardian::supervised_desktop(),
            display: None,
            writer: Writer::default(),
            writable,
            reduced_motion: false,
        };
        if writable
            && glass_platform::guardian::supervised_desktop()
            && !glass_platform::diagnostics::desktop_trial()
            && desktop.cfg.first_open()
        {
            desktop.open_accounts(None);
            desktop.welcome_open = true;
            // The first normal save records that setup was offered, even if skipped.
            desktop.changed = true;
        }
        desktop
    }

    pub fn banner(&mut self, text: impl Into<String>) {
        self.notice = Some((text.into(), Instant::now() + Duration::from_secs(3)));
    }

    pub fn notify(&mut self, title: &'static str, text: &str) {
        if title == "Windows" {
            self.home
                .windows_alert_with_icon(text, self.alerts.take_icon());
        } else {
            self.home.notify_from(title, text);
        }
        if !self.should_hide_bar(self.display) {
            self.hidden = false;
        }
        self.last_seen = Instant::now();
        if self.cfg.enabled("inPill") && self.needs_pill("pill") {
            self.toast = Some((
                title,
                text.to_owned(),
                Instant::now() + Duration::from_secs(self.cfg.number("seconds") as u64),
            ));
        } else {
            self.toast = None;
            if title == "Gmail" {
                self.banner(format!("Gmail · {text}"));
            } else {
                self.banner(text);
            }
        }
    }

    pub fn stop_alerts(&mut self) {
        self.alerts.disable();
        self.home.clear_windows_alerts();
        self.toast.take_if(|(title, ..)| *title == "Windows");
        self.notice
            .take_if(|(text, _)| text.starts_with("New notification · "));
    }

    fn poll_alerts(&mut self) -> bool {
        use glass_platform::alerts::Status;
        let before = self.alerts.status();
        if before == Status::Off {
            return false;
        }
        match self.alerts.poll() {
            Err(reason) => {
                self.stop_alerts();
                self.banner(reason);
            }
            Ok(Some(name)) => self.notify("Windows", &format!("New notification · {name}")),
            Ok(None) if self.alerts.status() == before => return false,
            Ok(None) if self.alerts.status() == Status::Listening => {
                self.banner("Windows alerts on for this session")
            }
            Ok(None) => self.stop_alerts(),
        }
        true
    }

    fn persist(&mut self) -> std::io::Result<()> {
        if cfg!(test) || !self.writable {
            return Ok(());
        }
        self.writer.check()?;
        if let Some(news) = self.widgets.take_news_save() {
            self.cfg.set_extra("news", news);
            self.changed = true;
        }
        if !self.changed {
            return Ok(());
        }
        let mut home = self.home.save();
        if self.cfg.enabled("resumeTimer") {
            self.home.save_timer(&mut home);
        }
        home["launcher"] = serde_json::json!(&self.pins);
        home["trayVolume"] = self.example_mix.save();
        self.cfg.set_extra("home", home);
        self.cfg.set_extra("gaming", self.gaming.save());
        self.cfg.set_extra("player", self.player.save());
        let desktops = self.widgets.save();
        if let Some(mut local) = self.cfg.extra("localApps").cloned()
            && let Some(records) = local.as_object_mut()
        {
            let dock = desktops["dock"]["pins"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s.as_str());
            records.retain(|name, _| {
                self.pins.references(name) || dock.clone().any(|pin| pin.eq_ignore_ascii_case(name))
            });
            self.cfg.set_extra("localApps", local);
        }
        self.cfg.set_extra("desktops", desktops);
        self.cfg
            .set_extra("hidden", serde_json::json!(&self.pins.hidden));
        self.writer.submit(&self.cfg)?;
        self.changed = false;
        Ok(())
    }

    pub fn catalog_ready(&self) -> bool {
        self.observer.catalog.is_none()
    }

    pub(crate) fn stop_codex(&mut self) {
        self.codex_running = false;
        self.chatgpt = Default::default();
        if matches!(self.panel.as_str(), "chatgpt" | "widget:ai") {
            self.open("");
        }
    }

    pub fn stop_local(&mut self) {
        self.local.stop();
        self.home.local_audio = false;
        self.home.seek_preview = None;
        self.track = None;
        self.pressed = None;
        self.pin_volume = false;
        self.volume = false;
    }

    fn refresh_game_visibility(&mut self) -> bool {
        let active = self.observer.observations.game_active(self.observer.watch);
        if self.game_active == active {
            return false;
        }
        self.game_active = active;
        glass_platform::diagnostics::record("gaming.active", i64::from(active));
        // Pills can be removed or repositioned by this change. Do not route
        // a held drag or release to controls from the previous layout.
        if self.pressed.is_some() {
            self.input(Event::Cancel);
        }
        self.focus = None;
        self.hover.clear();
        self.tooltip = None;
        if self.panel.is_empty() {
            self.menu = None;
            self.volume = false;
            self.pin_volume = false;
        }
        true
    }

    pub(crate) fn set_apps(&mut self, names: Vec<String>) {
        self.start_search = Default::default();
        if self.panel == "start" {
            // Catalogue indices in a pending gesture may now describe another app.
            self.menu = None;
            self.pressed = None;
            self.focus = None;
            self.actions.clear();
        }
        self.apps = names.into();
        self.widgets.set_apps(self.apps.clone());
        self.devices.set_icon_catalog(&self.apps);
    }

    pub(crate) fn refresh_switcher(&mut self) {
        // Draw from the current list immediately. One queued request covers
        // repeated opens without altering the meter sampling cadence.
        let _ = self.observer.ask.try_send(Request::Windows);
        self.observer.refresh_until = Some(Instant::now() + Duration::from_millis(200));
    }

    fn speaking_animation(&self) -> bool {
        self.panel == "discord"
            && !self.reduced_motion
            && self.cfg.text("style") != "Calm"
            && self.cfg.enabled("animate")
            && !self.suspended
            && self.discord.snapshot().members.iter().any(|m| m.speaking)
    }

    fn watch_visible(&self) -> bool {
        self.panel == "home" && self.cfg.enabled("timer") && self.home.watch_running()
    }

    fn tick(&mut self) -> bool {
        let now = Instant::now();
        let current = sources::local_time();
        let second = current != self.time;
        self.time = current;
        let watch_changed = self.watch_visible() && self.home.watch_tick(now);
        let mut redraw = self.update_wallpaper() || second || watch_changed;
        redraw |= self.widgets.poll_news_photos();
        redraw |= self.badges.poll(
            self.observer.watch.badges,
            self.observer.watch.bell,
            &self.observer.observations.badges,
            now,
        );
        redraw |= self.poll_alerts();
        redraw |= self.sign_in.poll();
        if second && self.overlay {
            redraw |= self.poll_update(now);
        }
        if let Some(result) = self.tray_buttons.poll() {
            if let Err(message) = result {
                self.banner(message);
            }
            redraw = true;
        }
        if let Some(reason) = self.hidden_icons.poll() {
            self.banner(reason);
            redraw = true;
        }
        if let Some(Err(reason)) = self.program_requests.poll() {
            self.banner(reason);
            redraw = true;
        }
        if let Some(result) = self.close_requests.poll() {
            if !result.is_empty() {
                self.banner(result);
            }
            self.refresh_switcher();
            redraw = true;
        }
        if let Some(history) = &mut self.clip_history {
            redraw |= history.poll();
        }
        if self.shot.as_ref().is_some_and(|s| now >= s.expires) {
            self.shot = None;
            self.last_seen = now;
            redraw = true;
        }
        if self.meter.is_some_and(|(_, until)| now >= until) {
            self.meter = None;
            redraw = true;
        }
        if self.replay_at.is_some_and(|when| now >= when) {
            self.replay_at = None;
            self.last_seen = now;
            self.reveal_origin = Rect::new(0., 0., self.size.0, self.size.1)
                .contains(self.pointer.0, self.pointer.1)
                .then_some(self.pointer);
            redraw = true;
        }
        if self.home.tick() {
            self.changed |= self.cfg.enabled("resumeTimer");
            self.notify("Timer", "Time is up");
            redraw = true
        }
        if self.toast.take_if(|(_, _, until)| now >= *until).is_some() {
            self.last_seen = now;
            redraw = true;
        }
        if self.notice.take_if(|(_, until)| now >= *until).is_some() {
            redraw = true;
        }
        redraw |= self.sync_plugins() || self.speaking_animation();
        redraw |= self.insights.poll(&self.cfg, &self.panel);
        redraw |= self.media.take_mixer_update();
        if self.media.take_failure() {
            self.banner("The audio target changed or refused the command");
            redraw = true;
        }
        if let Some(ref list) = self.observer.catalog {
            match list.try_recv() {
                Ok(discovery) => {
                    let (apps, skipped) = discovery.publish();
                    glass_platform::diagnostics::record("catalog.loaded", apps.len() as i64);
                    self.set_apps(apps);
                    self.observer.catalog = None;
                    if skipped != 0 {
                        self.banner(format!(
                            "{skipped} saved app(s) missing or changed. Browse again to confirm."
                        ));
                    }
                    redraw = true;
                }
                Err(TryRecvError::Disconnected) => {
                    self.observer.catalog = None;
                    glass_platform::diagnostics::record("catalog.failed", 1);
                    self.banner("App discovery unavailable");
                    redraw = true;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        let has_snapshot = self.observer.has_snapshot;
        if self.pressed.is_none()
            && self.menu.is_none()
            && let Some(windows) = self.observer.take_window_changes(&self.windows)
        {
            self.find_closed_launchers(&windows);
            if has_snapshot {
                self.find_opened_launchers(&windows);
            }
            if self.panel == "switch" {
                panels::switcher::replace_windows(self, windows);
            } else {
                // Keep the group attached to the launcher when its active window closes.
                if let Some(id) = self.tooltip.filter(|id| *id > 0)
                    && let Some(old) = self.windows.iter().find(|w| w.id == id)
                {
                    self.tooltip = bar::preview_group(self, &windows, old)
                        .min_by_key(|w| !w.foreground)
                        .map(|w| w.id);
                }
                self.switch_filter = Default::default();
                self.windows = windows;
            }
            redraw = true;
        }
        if self.pressed.is_none()
            && self.menu.is_none()
            && let Some(sample) = self.observer.observations.take()
        {
            self.sampled_at = Some(sample.collected);
            self.codex_running = self.observer.watch.codex_running(sample.codex_detection);
            if !self.codex_running && self.panel == "chatgpt" {
                self.open("");
            }
            self.feeds = sample.feeds;
            self.feeds
                .retain(|(key, _)| self.observer.watch.feeds.contains(&Some(*key)));
            self.stats = sample.stats;
            if let Some(hardware) = sample
                .hardware
                .filter(|reading| self.observer.watch.accepts(reading))
            {
                self.monitor
                    .push(hardware.collected, self.stats.cpu, hardware.reading);
            }
            let net = self.stats.network;
            for (series, value) in self.history.iter_mut().zip([
                self.stats.cpu,
                net.map(|v| v.0 as f32),
                net.map(|v| v.1 as f32),
            ]) {
                if let Some(v) = value {
                    if series.len() == 30 {
                        series.remove(0);
                    }
                    series.push(v);
                } else {
                    series.clear()
                }
            }
            redraw = true;
        }
        if self.local.failed() {
            self.stop_local();
            redraw = true;
            self.banner("Playback failed");
        }
        let player_needed = self.local.active()
            || self.cfg.enabled("media") && self.needs_pill("pill")
            || matches!(self.panel.as_str(), "player" | "home")
            || self.tooltip.is_some_and(|id| id > 0)
            || self.volume
            || self.pin_volume;
        let changed = self.media.observe_player(player_needed);
        if !player_needed {
            self.track = None;
        } else if self.pressed.is_none()
            && self.menu.is_none()
            && (second || changed || self.media.player_changed() && !self.local.active())
        {
            self.track = if self.local.active() {
                self.local.current(&self.media)
            } else {
                self.media.current()
            };
            redraw = true;
        }
        if self.pressed.is_none()
            && let Some((message, seconds)) = self.widgets.poll_news()
        {
            let message = if self.writable {
                message
            } else {
                format!("Session only · {message}")
            };
            self.notice = Some((
                message,
                Instant::now() + Duration::from_secs(seconds.clamp(1, 30)),
            ));
            redraw = true;
        }
        if self.pressed.is_none()
            && let Some(result) = self.widgets.poll_edition()
        {
            if let Err(message) = result {
                self.banner(message)
            }
            redraw = true;
        }
        if self.pressed.is_none()
            && let Err(err) = self.persist()
        {
            self.banner(format!(
                "Changes are temporary. Settings could not be saved · {err}"
            ));
            self.writable = false;
            self.widgets.set_read_only();
            redraw = true;
        }
        redraw | self.check_deadlines()
    }
}

impl Application for Desktop {
    fn cursor(&self, action: &str) -> glass_ui::view::Cursor {
        self.control_cursor(action)
    }

    fn space_is_command(&self) -> bool {
        self.game
            || self.suspended
            || self.menu.is_some()
            || self.command_focused()
            || self.focus.is_some()
                && self.field.is_empty()
                && self.edit.is_empty()
                && !self.home.typing()
                && !self.widgets.typing()
    }
    fn finish(&mut self) -> std::io::Result<()> {
        self.persist().and(self.writer.finish())
    }

    fn hits(&self) -> &[Hit] {
        &self.actions
    }

    fn event(&mut self, event: Event) -> bool {
        let observe = !matches!(event, Event::Move(..) | Event::FileDrag(_) | Event::Text(_));
        let changed = (observe || self.pressed.is_some()) && self.refresh_game_visibility();
        if changed
            && matches!(
                event,
                Event::Access(..)
                    | Event::Down(..)
                    | Event::Context(..)
                    | Event::Middle(_)
                    | Event::Wheel(..)
                    | Event::Horizontal(..)
                    | Event::Pan(..)
                    | Event::Caret(..)
            )
        {
            // The coordinates were hit-tested against the layout being replaced.
            return true;
        }
        let redraw = match event {
            Event::Tick => self.tick(),
            event => self.input(event),
        };
        if observe {
            let monitoring = self.observer.watch.hardware;
            let hidden = self.gaming.during(&self.cfg, self.game_active || self.game);
            self.observer
                .update(&self.cfg, &self.panel, Instant::now(), hidden);
            self.feeds
                .retain(|(key, _)| self.observer.watch.feeds.contains(&Some(*key)));
            if monitoring && !self.observer.watch.hardware {
                self.monitor.clear();
            }
        }
        redraw || changed
    }

    fn interval_ms(&self) -> u32 {
        if self.tray_buttons.pending() {
            return 16;
        }
        if self
            .observer
            .refresh_until
            .is_some_and(|until| Instant::now() < until)
        {
            return 16;
        }
        if self.speaking_animation()
            || (self.pulse_visible && self.media_pulse.active())
            || (self.voice_glow_visible && self.discord.snapshot().receiving_speech())
        {
            return 34;
        }
        let waiting_for_preview = self.tooltip.is_none()
            && self.hover.starts_with("activate:")
            && self.panel.is_empty()
            && self.cfg.text("previewMode") != "Off"
            && self.hover_at.elapsed().as_millis() < self.cfg.number("previewDelay") as u128;
        if waiting_for_preview
            || self.pressed.is_some()
            || self.replay_at.is_some()
            || ((!self.hover.is_empty() || self.tooltip.is_some())
                && self.hover_at.elapsed().as_millis() < 600)
            || (self.cfg.display_hide(self.display) != "Never"
                && !self.hidden
                && self.last_seen.elapsed().as_millis() < 750)
        {
            50
        } else if self.watch_visible() {
            100
        } else if self.pulse_visible
            || self.wallpapers.busy()
            || self.widgets.news_busy()
            || self.alerts.status() == glass_platform::alerts::Status::Pending
            || self.sign_in.status() == glass_platform::startup::Status::Pending
            || self.hidden_icons.pending()
            || self.close_requests.pending()
            || self.program_requests.pending()
            || self.clip_history.as_ref().is_some_and(|h| h.busy())
            || self.alerts.loading_icon()
            || self.panel == "quick:Mixer" && !self.devices.preview
            || self.player.spotify.busy()
            || self.gmail.busy()
            || self.meter.is_some()
            || self.shot.is_some()
            || self.startup.elapsed().as_secs() < 2
        {
            150
        } else {
            1000
        }
    }

    fn fullscreen(&self) -> bool {
        self.fullscreen
    }
    fn quit(&self) -> bool {
        self.quit
    }

    fn draw(&mut self, v: &mut View) {
        // Restore can draw before the first timer tick. This reads only the
        // worker's published bit, independent of the window list and open menus.
        self.refresh_game_visibility();
        self.bar.clear();
        self.widget_hits = 0;
        self.focus_base = 0;
        self.panel_bounds = None;
        self.layout = None;
        self.tip_bounds = None;
        self.size = (v.width, v.height);
        self.cfg.paint_display(self.display);
        self.prepare_view(v);
        if v.theme_changed {
            self.sync_theme_visibility();
        }
        self.tray_motion = (v.motion && !v.calm).then_some(v.speed);
        if self.panel == "start" {
            // The bar places the panel before Start draws its rows.
            panels::start::prepare_search(self);
        }
        self.draw_surface(v);
        self.cfg.paint_display(None);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    Active,
    Companion,
    Game,
}

impl Desktop {
    // Compare before grouping and display filtering. Moving or restoring a
    // window can create a visual without launching another app.
    fn find_opened_launchers(&mut self, next: &[Window]) {
        self.opened_launchers.clear();
        self.opened_at = None;
        if !self.cfg.enabled("animate") || self.reduced_motion {
            return;
        }
        let separate = self.cfg.enabled("separateWindows");
        let now = Instant::now();
        if self
            .pending_launch
            .as_ref()
            .is_some_and(|(_, t)| now.duration_since(*t) > Duration::from_secs(5))
        {
            self.pending_launch = None;
        }
        for win in next {
            if self.windows.iter().any(|w| w.id == win.id) {
                continue;
            }
            if self
                .pending_launch
                .as_ref()
                .is_some_and(|(name, _)| win.matches_app(name))
            {
                self.pending_launch = None;
                continue;
            }
            if !separate
                && win
                    .icon_name()
                    .is_some_and(|name| self.windows.iter().any(|w| w.matches_app(name)))
            {
                continue;
            }
            self.opened_launchers.push(win.id);
        }
        if !self.opened_launchers.is_empty() {
            self.opened_at = Some(now);
        }
    }

    pub(crate) fn newly_opened(&self, id: isize) -> bool {
        self.opened_launchers.contains(&id)
            && self
                .opened_at
                .is_some_and(|at| at.elapsed() < Duration::from_millis(300))
    }

    fn find_closed_launchers(&mut self, next: &[Window]) {
        self.closed_launchers.clear();
        if self
            .windows
            .iter()
            .map(|w| w.id)
            .eq(next.iter().map(|w| w.id))
        {
            return;
        }
        // Check the full list before filtering by display or scrolling the bar.
        // A different window can become the representative of the same app.
        let separate = self.cfg.enabled("separateWindows");
        for old in &self.windows {
            if !next.iter().any(|w| w.id == old.id)
                && !old.icon_name().is_some_and(|name| {
                    let pinned = self
                        .pins
                        .bar
                        .iter()
                        .any(|pin| pin.eq_ignore_ascii_case(name));
                    if separate {
                        pinned && !next.iter().any(|w| w.matches_app(name))
                    } else {
                        pinned || next.iter().any(|w| w.matches_app(name))
                    }
                })
            {
                self.closed_launchers.push(old.id);
            }
        }
    }

    fn prepare_view(&mut self, v: &mut View) {
        v.select_theme(
            self.cfg.text("theme"),
            glass_ui::motion::BarEdge::new(self.cfg.text("position")),
            bar::themes::split(self.cfg.text("theme")) && self.cfg.menu_bottom(self.display),
            self.cfg.text("hide") != "Never",
        );
        v.fullscreen_client = self.display.is_some_and(|display| {
            Window::coverage(&self.windows, display.id) == sources::Coverage::FullScreen
        });
        if v.fullscreen_client {
            self.bar.clear();
            self.layout = None;
        }
        self.reduced_motion = !v.motion;
        v.motion &= self.cfg.enabled("animate");
        if v.motion && !v.fullscreen_client {
            v.closed_launchers.clone_from(&self.closed_launchers);
        }
        v.rotate_live_preview = v.motion && self.cfg.enabled("rotateLive");
        v.pressed = self
            .pressed
            .as_ref()
            .filter(|p| !p.dragged)
            .map(|p| p.hit.rect);
        v.suppress_lens = self.suppress_lens || self.pressed.as_ref().is_some_and(|p| p.dragged);
        v.blur = (self.backdrop_available && self.cfg.text("background") != "Solid")
            .then(|| self.cfg.number("blur") as f32);
        v.title_speed = (v.motion && self.cfg.enabled("scrollTitle"))
            .then(|| self.cfg.number("scrollSpeed") as f32);
        v.calm = self.cfg.text("style") == "Calm";
        v.speed = self.motion_speed();
        let hidden = self.gaming.during(&self.cfg, self.game_active || self.game);
        self.widgets
            .set_suppressed(|id| hidden.is_some_and(|g| g.hides(id)));
        self.light_mode = crate::settings::colours::light(&self.cfg, v.system_light);
        crate::settings::colours::apply(&self.cfg, v);
    }

    fn draw_base(&mut self, v: &mut View, surface: Surface) {
        let primary = self.display.is_none_or(|screen| screen.primary);
        let editing = self.widgets.active();
        let widgets = match surface {
            Surface::Game => true,
            Surface::Active => primary,
            Surface::Companion => primary && !editing,
        };
        let enabled = surface == Surface::Game || self.cfg.display_bar(self.display);
        let hidden = self.hidden;
        let frosted = bar::themes::frosted_header(self);
        let split = bar::themes::split(self.cfg.text("theme")) || frosted;
        let menu_only = hidden && split && self.cfg.display_hide(self.display) != "Never";
        let show_bar = surface == Surface::Game
            || (enabled
                && (surface == Surface::Companion || !editing)
                && !v.fullscreen_client
                && (!hidden || menu_only)
                && self.replay_at.is_none());
        if surface == Surface::Active && !editing {
            self.samples.prepare(&self.cfg);
        }
        // A temporarily hidden bar retains its last reservation. Recompute on
        // the first frame or a display resize, even when the editor is open.
        if !enabled && widgets {
            self.widgets
                .set_viewport(Rect::new(0., 0., v.width, v.height));
        }
        let measure = show_bar
            || (enabled && (split || widgets && self.widgets.needs_viewport(v.width, v.height)));
        // Keep the reservation independent of animation, popup and hover state.
        if self.overlay && enabled && !split && self.cfg.display_hide(self.display) != "Never" {
            v.work_area = Some(Default::default());
        }
        let frame = if measure {
            let mut frame = bar::measure(self, v, &self.pins, &self.windows);
            if self.overlay && enabled {
                v.work_area = frame.work_area(self, v);
            }
            self.cfg.record_overflow(self.display, frame.overflow);
            if widgets {
                self.widgets.set_viewport(frame.widget_viewport(v));
            }
            if menu_only && surface != Surface::Game {
                frame
                    .rects
                    .retain(|(name, _)| bar::themes::upper(frosted, name));
            }
            Some(frame)
        } else {
            None
        };
        if widgets {
            self.widgets.draw(v, &self.cfg, &self.time, &self.windows);
        }
        let mut click = None;
        if surface == Surface::Active {
            click = self
                .pressed
                .as_mut()
                .and_then(|p| std::mem::take(&mut p.ripple_pending).then_some(p.start));
            if editing {
                return;
            }
            self.widget_hits = v.hits.len();
            v.click = click;
            self.samples.paint(v, &self.cfg);
            v.click = None;
            if !self.panel.is_empty() || self.menu.is_some() {
                self.widget_hits = 0;
                // Keep the displaced bar interactive behind a non-modal page.
                v.hits.clear();
            }
        }
        if show_bar && let Some(mut frame) = frame {
            self.bar = std::mem::take(&mut frame.rects);
            // A floating Start menu can wait for this frame's launcher targets.
            // Attached panels must reserve room before the bar is drawn.
            self.layout = (!self.panel.is_empty()
                && self.panel != "overflow"
                && !panels::start_at_button(self))
            .then(|| panels::placement(self, v));
            self.app_scroll = bar::draw(self, v, frame);
        }
        if surface == Surface::Active {
            v.click = click;
        }
    }

    fn draw_surface(&mut self, v: &mut View) {
        if self.game {
            let screen = Rect::new(0., 0., v.width, v.height);
            v.layer("game", screen);
            v.rect(screen, 0., 0x141522, 1.);
            v.center(
                screen,
                "Full-screen game preview    ·    Esc",
                19.,
                0xffffff,
                true,
            );
            self.draw_base(v, Surface::Game);
            v.hits.clear();
            v.clip(None);
            v.hit(screen, "stopGame");
            self.publish_hits(v);
            return;
        }
        if !self.overlay
            && let Some(bytes) = &self.wallpaper
        {
            let r = Rect::new(0., 0., v.width, v.height);
            v.layer("wallpaper", r);
            v.wallpaper(r, bytes.clone(), self.brightness, self.night);
        }
        if self.suspended {
            let r = Rect::new((v.width - 146.).max(4.), 20., 126., 42.);
            v.pressed = self.preview_held.then_some(r);
            v.layer("resume", r);
            v.glass(r, 21., 0.85, self.shadow());
            let face = v.press_rect(r, "resume", 0.968);
            let hover = v.fade("resume", v.over(r));
            v.rect(face, 21., 0xffffff, hover * 0.12);
            v.center(face, "Reopen Glass", 13., v.ink, true);
            v.button_hit(r, "resume", 21.);
            if self.focus.is_some() {
                v.outline(r.inset(1.), 20., v.accent_text(), 1., 2.);
            }
            self.publish_hits(v);
            return;
        }
        self.prepare_field(v);
        self.draw_base(v, Surface::Active);
        if !self.widgets.active() {
            if self.cfg.enabled("showTools")
                && self.panel.is_empty()
                && !(self.overlay && self.game_active)
                && !glass_platform::guardian::supervised_desktop()
            {
                panels::tools(v, self.top(), self.fullscreen)
            }
            panels::draw(self, v);
            self.draw_update_prompt(v);
            if !v.fullscreen_client {
                self.draw_hint(v);
            }
            self.tip_bounds = v
                .layers
                .iter()
                .find(|l| l.key.starts_with("tip:"))
                .map(|l| l.bounds);
        }
        if self.widgets.active() && self.menu.is_some() {
            panels::draw(self, v);
        }
        if let Some((msg, until)) = &self.notice {
            let w = (msg.chars().count() as f32 * 7.3 + 36.).min(v.width - 20.);
            let r = Rect::new((v.width - w) / 2., 68., w, 40.);
            v.layer("notice", r);
            v.layers.last_mut().unwrap().revision =
                until.saturating_duration_since(self.startup).as_nanos() as u64;
            v.effect(glass_ui::view::Effect::Popup {
                quick: false,
                pivot: 0.5,
            });
            v.glass(r, 14., 0.96, 0.65);
            v.center(r, msg.as_str(), 12.5, v.ink, false);
        }
        self.replace_icons(v);
        crate::drag::decorate(self, v);
        self.focus_layer(v);
        self.publish_hits(v);
    }

    fn replace_icons(&self, v: &mut View) {
        if self.custom_icons.is_empty() {
            return;
        }
        let find = |name: &str| {
            self.custom_icons.get(name).or_else(|| {
                self.custom_icons
                    .iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case(name))
                    .map(|(_, image)| image)
            })
        };
        for item in v.layers.iter_mut().flat_map(|layer| &mut layer.items) {
            let glass_ui::view::Paint::AppIcon(source, name, ..) = &mut item.paint else {
                continue;
            };
            let id = source.primary();
            if name.is_empty()
                || id > 0
                    && self
                        .windows
                        .iter()
                        .any(|w| w.id == id && w.icon_name().is_none())
            {
                continue;
            }
            let catalogue = (id < 0)
                .then(|| self.apps.get(id.unsigned_abs() - 1))
                .flatten();
            if let Some(image) = catalogue.and_then(|key| find(key)).or_else(|| find(name)) {
                item.paint = glass_ui::view::Paint::CustomIcon(std::mem::take(name), image.clone());
            }
        }
    }

    fn focus_layer(&mut self, v: &mut View) {
        if let Some(key) = self.pending_focus.take() {
            self.focus = v
                .hits
                .iter()
                .enumerate()
                .skip(self.focus_base)
                .find(|(_, hit)| hit.action == key)
                .map(|(i, _)| i);
        } else if self.panel.is_empty()
            && !self.widgets.active()
            && self.menu.is_none()
            && let Some(opener) = self.opener.take()
        {
            self.focus = v.hits.iter().position(|hit| hit.action == opener);
        } else if let Some(i) = self.focus
            && let Some(previous) = self.actions.get(i)
            && v.hits
                .get(i)
                .is_none_or(|current| current.action != previous.action)
        {
            self.focus = v
                .hits
                .iter()
                .enumerate()
                .skip(self.focus_base)
                .find(|(_, h)| h.action == previous.action)
                .map(|(index, _)| index);
        }
        if let Some(f) = self.focus.and_then(|i| v.hits.get(i)) {
            let r = f.rect;
            let field = f.action == self.field;
            v.layer("keyboard-focus", r);
            if field {
                v.rect(
                    r.at(2., r.height - 2., r.width - 4., 2.),
                    1.,
                    v.accent_text(),
                    1.,
                );
            } else {
                v.outline(r.inset(1.), 9., v.accent_text(), 1., 2.);
            }
        }
    }
}

impl Desktop {
    fn publish_hits(&mut self, v: &mut View) {
        if v.collect_access {
            self.describe_controls(v);
        }
        self.actions.clear();
        std::mem::swap(&mut self.actions, &mut v.hits);
        // Layout can move a different launcher under a stationary pointer,
        // or game visibility can clear hover while the bar survives.
        let (x, y) = v.cursor;
        if self.overlay
            && !self.game
            && !self.suspended
            && !self.suppress_lens
            && glass_platform::Host::can_follow_pointer(self)
            && self.panel_rect("apps").is_some_and(|r| r.contains(x, y))
            && launcher_changed(&self.actions, (x, y), &self.hover)
        {
            self.input(Event::Move(x, y));
        }
    }

    pub fn motion_speed(&self) -> f32 {
        match self.cfg.text("speed") {
            "Relaxed" => 0.72,
            "Snappy" => 1.4,
            _ => 1.,
        }
    }
    pub fn top(&self) -> bool {
        if bar::themes::split(self.cfg.display_theme(self.display)) {
            return !self.cfg.menu_bottom(self.display);
        }
        self.cfg.display_position(self.display) == "Top" || bar::themes::frosted_header(self)
    }

    pub fn suppressed(&self, id: &str) -> bool {
        self.gaming
            .during(&self.cfg, self.game_active || self.game)
            .is_some_and(|g| g.hides(id))
    }

    pub(crate) fn needs_pill(&self, id: &str) -> bool {
        self.cfg.needs_pill(
            id,
            &self.panel,
            self.gaming.during(&self.cfg, self.game_active || self.game),
        )
    }
    pub fn tray_count(&self) -> usize {
        if self.devices.preview {
            self.devices.tray_count()
        } else {
            self.pins.tray.len()
        }
    }
    pub fn shadow(&self) -> f32 {
        self.cfg.number("shadow") as f32 / 100.
    }
    pub fn panel_rect(&self, id: &str) -> Option<Rect> {
        self.bar.iter().find(|(name, _)| name == id).map(|v| v.1)
    }
}

fn launcher_changed(actions: &[Hit], (x, y): (f32, f32), previous: &str) -> bool {
    glass_ui::view::target(actions, x, y).map_or("", |hit| hit.action.as_str()) != previous
}

#[cfg(test)]
mod observation_tests {
    use super::*;

    #[test]
    fn offscreen_desktop_has_no_catalogue_sampler_or_settings_writer() {
        let mut d = Desktop::new();
        assert!(d.catalog_ready() && d.windows.is_empty() && d.apps.is_empty());
        assert!(matches!(
            d.observer.ask.try_send(Request::All),
            Err(std::sync::mpsc::TrySendError::Disconnected(_))
        ));
        d.changed = true;
        d.persist().unwrap();
        assert!(d.changed && d.cfg.extra("home").is_none());
    }

    #[test]
    #[ignore = "offscreen first frame of Start and locked launcher click"]
    fn trial_start_first_frame_uses_current_targets_and_lock_only_blocks_movement() {
        let mut d = Desktop::new();
        d.cfg = Settings::default();
        d.overlay = true;
        d.cfg.set_text("startPlace", "Start button");
        let mut window = Window::fixture();
        window.id = 42;
        window.app = "Firefox".into();
        d.windows = vec![window];
        d.pins.bar = vec!["Firefox".into()];
        if !d.cfg.enabled("lockLayout") {
            d.cfg.toggle("lockLayout");
        }
        let mut last_center = None;
        for width in [2560., 1600.] {
            d.open("start");
            let mut v = View::new(width, 1080., (-1., -1.), true);
            d.draw(&mut v);
            let start = d.actions.iter().find(|h| h.action == "start").unwrap().rect;
            let center = start.x + start.width * 0.5;
            let panel = d.panel_bounds.unwrap();
            assert!((panel.x + panel.width * 0.5 - center).abs() <= 1.);
            assert_ne!(last_center, Some(center));
            last_center = Some(center);
            d.open("");
            d.draw(&mut View::new(width, 1080., (-1., -1.), true));
            // The desktop dock can expose a second target for the same window.
            let rail = d.panel_rect("apps").unwrap();
            let hit = d
                .actions
                .iter()
                .find(|h| {
                    h.action == "activate:42"
                        && rail.contains(
                            h.rect.x + h.rect.width * 0.5,
                            h.rect.y + h.rect.height * 0.5,
                        )
                })
                .unwrap()
                .clone();
            let r = hit.rect;
            d.input(Event::Down(
                Some(hit),
                r.x + r.width * 0.5,
                r.y + r.height * 0.5,
                Some(42),
            ));
            let press = d.pressed.as_ref().unwrap();
            assert!(press.minimize, "active launcher click should minimise");
            assert!(press.drag.is_none(), "locked launcher cannot move");
            d.input(Event::Cancel);
        }
    }

    #[test]
    #[ignore = "offscreen clock routing and calendar layout"]
    fn trial_calendar_only_and_stopwatch_use_the_same_home_state() {
        let mut d = Desktop::new();
        d.cfg = Settings::default();
        d.overlay = true;
        d.time.year = 2026;
        d.time.month = 12;
        d.time.day = 29;
        d.cfg.set_text("clockClick", "Calendar");
        for (width, height) in [(1920., 1080.), (720., 1200.)] {
            d.open("");
            d.command("clockHome");
            assert_eq!(d.panel, "calendar");
            let mut view = View::new(width, height, (-1., -1.), true);
            view.collect_access = true;
            d.draw(&mut view);
            assert!(
                d.actions
                    .iter()
                    .any(|hit| hit.action.starts_with("home:day:"))
            );
            assert!(
                !d.actions
                    .iter()
                    .any(|hit| matches!(hit.action.as_str(), "home:clockMode" | "home:stash"))
            );
            assert!(d.max_scroll <= 1., "unexpected scroll {}", d.max_scroll);
            d.command("clockHome");
            assert!(d.panel.is_empty());
        }
        d.cfg.set_text("clockClick", "Home");
        d.command("clockHome");
        d.command("home:clockMode");
        d.command("home:watch");
        assert!(d.watch_visible());
        d.open("");
        assert!(!d.watch_visible());
        d.cfg.set_text("clockClick", "Quick settings");
        d.command("clockHome");
        assert_eq!(d.panel, "quick");
    }

    #[test]
    #[ignore = "two offscreen displays and native text layout"]
    fn trial_theme_switch_reveals_each_launcher_until_settings_closes() {
        use glass_platform::{Display, Host};
        let appearance = crate::settings::PAGES
            .iter()
            .position(|p| *p == "Appearance")
            .unwrap();
        let themes = Settings::default()
            .rows(appearance)
            .into_iter()
            .find_map(|row| match row.kind {
                crate::settings::Kind::Choice(items) if row.key == "theme" => Some(items),
                _ => None,
            })
            .unwrap();
        assert!(themes.contains(&"Linux") && themes.contains(&"Mac") && themes.contains(&"Dark"));
        for primary in [true, false] {
            let mut d = Desktop::new();
            d.cfg = Settings::default();
            d.overlay = true;
            if !d.cfg.enabled("both") {
                d.cfg.toggle("both");
            }
            d.windows = vec![Window::fixture()];
            d.windows[0].app = "Firefox".into();
            d.windows[0].id = 42;
            d.pins.bar = vec!["Firefox".into()];
            let windows = d.windows.as_ptr();
            let active = Display { id: 1, primary };
            let peer = Display {
                id: 2,
                primary: !primary,
            };
            let view = |main| {
                let (w, h) = if main { (2560., 1440.) } else { (1920., 1080.) };
                View::new(w, h, (-1., -1.), true)
            };
            let mut first = view(primary);
            let mut other = view(!primary);
            let draw = |d: &mut Desktop, first: &mut View, other: &mut View| {
                for frame in [&mut *first, &mut *other] {
                    frame.reset(frame.width, frame.height, (-1., -1.), true);
                }
                d.draw(first);
                d.draw_companion(other, peer);
            };
            let select = |d: &mut Desktop, to: &str| {
                let choice = format!("set:theme:{to}");
                let hit = d
                    .actions
                    .iter()
                    .find(|hit| hit.action == choice)
                    .unwrap()
                    .clone();
                let x = hit.rect.x + hit.rect.width / 2.;
                let y = hit.rect.y + hit.rect.height / 2.;
                d.input(Event::Down(Some(hit.clone()), x, y, None));
                d.input(Event::Up(Some(hit), x, y));
            };
            for &from in themes {
                for &to in themes.iter().filter(|&&name| name != from) {
                    d.open("");
                    d.cfg.set_text("theme", from);
                    d.bind_display(Some(active));
                    draw(&mut d, &mut first, &mut other);
                    if matches!(from, "Linux" | "Mac") {
                        assert!(d.hidden && d.panel_rect("apps").is_none());
                    }
                    d.command("settings:Appearance");
                    draw(&mut d, &mut first, &mut other);
                    select(&mut d, to);
                    assert_eq!(d.cfg.text("theme"), to);
                    assert_eq!(d.panel, "settings");
                    draw(&mut d, &mut first, &mut other);
                    assert_eq!(d.windows.as_ptr(), windows);
                    assert_eq!(d.windows[0].id, 42);
                    let visible = |frame: &View, name: &str| {
                        let launch = frame
                            .layers
                            .iter()
                            .find(|l| l.key == "bar:apps")
                            .unwrap_or_else(|| {
                                panic!("{from} to {to}, {name}, primary={primary} missing launcher")
                            });
                        if to == "Linux" {
                            assert!(launch.bounds.x < 100.);
                        } else {
                            assert!(launch.bounds.y > frame.height - 100.);
                        }
                        assert!(frame.layers.iter().any(|l| l.key.starts_with("launcher:")));
                    };
                    assert!(first.theme_changed && other.theme_changed);
                    visible(&first, "active");
                    visible(&other, "peer");
                    assert!(!d.hidden);
                    let work = (first.work_area, other.work_area);
                    d.last_seen = Instant::now() - Duration::from_secs(2);
                    d.check_deadlines();
                    draw(&mut d, &mut first, &mut other);
                    visible(&first, "active repaint");
                    visible(&other, "peer repaint");
                    assert!(!first.theme_changed && !other.theme_changed);
                    // Switch back and forward with Settings still open and no
                    // intervening timer, edge hover or monitor rebind.
                    for next in [from, to] {
                        select(&mut d, next);
                        draw(&mut d, &mut first, &mut other);
                        assert_eq!(d.cfg.text("theme"), next);
                        assert!(first.theme_changed && other.theme_changed);
                        assert_eq!(d.windows.as_ptr(), windows);
                        for frame in [&first, &other] {
                            assert!(frame.layers.iter().any(|l| l.key == "bar:apps"));
                        }
                    }
                    visible(&first, "active rapid switch");
                    visible(&other, "peer rapid switch");
                    assert_eq!((first.work_area, other.work_area), work);
                    d.open("");
                    d.last_seen = Instant::now() - Duration::from_secs(2);
                    d.check_deadlines();
                    draw(&mut d, &mut first, &mut other);
                    assert_eq!((first.work_area, other.work_area), work);
                    for (frame, screen) in [(&first, active), (&other, peer)] {
                        let hidden = d.should_hide_bar(Some(screen));
                        assert_eq!(frame.layers.iter().any(|l| l.key == "bar:apps"), !hidden);
                        assert_eq!(d.reveal_edge(Some(screen)).is_some(), hidden);
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "split bar placement with native offline layout"]
    fn trial_split_launcher_positions_keep_menu_and_reveal_edges_separate() {
        use glass_platform::{Display, Host};
        for theme in ["Mac", "Linux"] {
            let mut d = Desktop::new();
            d.overlay = true;
            d.cfg = Settings::default();
            d.cfg.set_text("theme", theme);
            d.bind_display(Some(Display {
                id: 1,
                primary: true,
            }));
            d.open("");
            let (w, h) = (1366., 768.);
            let mut v = View::new(w, h, (-1., -1.), true);
            let draw = |d: &mut Desktop, v: &mut View| {
                v.reset(w, h, d.pointer, true);
                d.draw(v);
            };
            for menu in ["Bottom", "Top"] {
                d.cfg.set_text("menuEdge", menu);
                for (edge, x, y) in [
                    ("Top", w / 2., 1.),
                    ("Left", 1., h / 2.),
                    ("Bottom", w / 2., h - 1.),
                    ("Right", w - 1., h / 2.),
                ] {
                    d.cfg.set_text("position", edge);
                    let bottom = edge == "Top" || (edge != "Bottom" && menu == "Bottom");
                    d.input(Event::Move(w / 2., h / 2.));
                    d.cfg.set_text("hide", "Always");
                    draw(&mut d, &mut v);
                    let area = v.work_area.unwrap();
                    assert_eq!(d.top(), !bottom);
                    assert!(d.panel_rect("apps").is_none(), "{theme} {edge} {menu}");
                    let shelf = v
                        .layers
                        .iter()
                        .find(|l| l.key == "theme-shelf")
                        .unwrap()
                        .bounds;
                    assert_eq!(shelf.y, if bottom { h - shelf.height } else { 0. });
                    assert_eq!(area.left + area.right, 0.);
                    assert_eq!(area.top + area.bottom, shelf.height);
                    assert_eq!(area.bottom > 0., bottom);
                    d.input(Event::Move(x, y));
                    draw(&mut d, &mut v);
                    assert_eq!(v.work_area, Some(area));
                    let apps = d.panel_rect("apps").unwrap();
                    assert!(apps.y >= area.top && apps.y + apps.height <= h - area.bottom);
                    assert!(match edge {
                        "Left" => apps.x < w / 2.,
                        "Right" => apps.x > w / 2.,
                        "Top" => apps.y < h / 2.,
                        _ => apps.y > h / 2.,
                    });
                    d.panel = "quick".into();
                    let (popup, _, _) = crate::panels::placement(&d, &v);
                    assert!(if bottom {
                        popup.y + popup.height <= shelf.y
                    } else {
                        popup.y >= shelf.height
                    });
                    d.open("");
                    d.cfg.set_text("hide", "Never");
                    draw(&mut d, &mut v);
                    let fixed = v.work_area.unwrap();
                    assert!(match edge {
                        "Top" => fixed.top >= apps.y + apps.height,
                        "Bottom" => fixed.bottom >= h - apps.y,
                        "Left" => fixed.left >= apps.x + apps.width,
                        _ => fixed.right >= w - apps.x,
                    });
                }
            }
        }
    }

    #[test]
    #[ignore = "synthetic desktop and pointer with offline Windows text metrics"]
    fn trial_dock_reveals_without_moving_maximised_windows() {
        use glass_platform::{Display, Host};
        for theme in ["Mac", "Drive", "Clean", "Minimalist", "Linux"] {
            let mut d = Desktop::new();
            d.cfg = Settings::default();
            d.cfg.set_text("theme", theme);
            d.overlay = true;
            d.open("");
            d.bind_display(Some(Display {
                id: 1,
                primary: true,
            }));
            for (w, h) in [(1920., 1080.), (2560., 1440.), (1280., 720.)] {
                let draw = |d: &mut Desktop| {
                    let mut v = View::new(w, h, d.pointer, true);
                    v.reserved = (0., 48.);
                    d.draw(&mut v);
                    v
                };
                let first = draw(&mut d);
                let area = first.work_area.expect("requested area");
                assert_eq!(area.bottom, 0., "{theme}");
                if matches!(theme, "Mac" | "Linux") {
                    let shelf = first
                        .layers
                        .iter()
                        .find(|l| l.key == "theme-shelf")
                        .unwrap();
                    assert_eq!(area.top, shelf.bounds.height, "{theme}");
                    assert!(shelf.wave.is_none());
                } else {
                    assert_eq!(area.top, 0.);
                }
                if theme == "Linux" {
                    assert!(d.hidden && d.panel_rect("apps").is_none());
                    assert_eq!((area.left, area.right), (0., 0.));
                    d.input(Event::Move(w / 2., h - 1.));
                    assert!(d.hidden);
                    d.input(Event::Move(1., h / 2.));
                    let visible = draw(&mut d);
                    assert_eq!(visible.work_area, Some(area));
                    let rail = d.panel_rect("apps").unwrap();
                    assert!(rail.x >= 8. && rail.y > area.top);
                    let wave = visible
                        .layers
                        .iter()
                        .find(|l| l.key == "bar:apps")
                        .unwrap()
                        .wave
                        .unwrap();
                    assert!(wave.frame(true, 0.).0 <= -rail.x - rail.width);
                    assert_eq!(2. * rail.y + rail.height, h);
                    assert!(rail.height < h - 2. * area.top);
                    d.samples.command("open");
                    assert_eq!(draw(&mut d).work_area, Some(area));
                    let extended = d.panel_rect("apps").unwrap();
                    assert!(extended.height > rail.height && extended.y > area.top);
                    assert_eq!(2. * extended.y + extended.height, h);
                    d.samples.command("clear");
                    d.input(Event::Move(w / 2., h / 2.));
                    d.last_seen = Instant::now() - Duration::from_secs(1);
                    d.check_deadlines();
                    assert!(d.hidden);
                    assert_eq!(draw(&mut d).work_area, Some(area));
                    continue;
                }
                assert!(d.hidden && d.panel_rect("apps").is_none(), "{theme}");
                d.input(Event::Move(w / 2., 1.));
                assert!(d.hidden);
                d.input(Event::Move(w / 2., h - 1.));
                let visible = draw(&mut d);
                assert_eq!(visible.work_area, Some(area));
                let dock = d.panel_rect("apps").unwrap();
                let wave = visible.layers.iter().find_map(|l| l.wave).unwrap();
                assert!(wave.travel.unwrap() >= h - dock.y);
                assert_eq!(wave.frame(true, 1.), (0., 0., 1., 1.));
                assert_eq!(wave.frame(false, 1.).1, wave.travel.unwrap());
                for layer in &visible.layers {
                    if layer.key.starts_with("launcher:") || layer.key == "bar:apps" {
                        assert!(layer.wave == Some(wave), "{theme} {}", layer.key);
                    }
                }
                if theme == "Minimalist" {
                    assert!(
                        visible
                            .layers
                            .iter()
                            .any(|l| l.key == "theme-shelf" && l.wave == Some(wave))
                    );
                    assert!(d.cfg.opacity("bar") >= 90);
                }
                d.input(Event::Move(w / 2., h / 2.));
                d.last_seen = Instant::now() - Duration::from_secs(1);
                d.check_deadlines();
                assert!(d.hidden, "{theme}");
                assert_eq!(draw(&mut d).work_area, Some(area));
            }
        }
    }

    #[test]
    #[ignore = "synthetic Start catalogue and native offscreen paint"]
    fn render_start_and_theme_modes() {
        use glass_platform::{Display, Host};
        let mut items = Vec::new();
        for (i, (theme, mode)) in [
            ("Frosted", "Light"),
            ("Frosted", "Dark"),
            ("Metro", "Light"),
            ("Metro", "Dark"),
        ]
        .into_iter()
        .enumerate()
        {
            let mut d = Desktop::new();
            d.overlay = false;
            d.cfg = Settings::default();
            d.cfg.set_text("theme", theme);
            d.cfg.set_text("themeMode", mode);
            d.cfg.set_text("name", "Alex");
            if d.cfg.enabled("showTools") {
                d.cfg.toggle("showTools");
            }
            d.samples.command("open");
            let names: Vec<String> = [
                "Paint",
                "Photos",
                "Calculator",
                "Calendar",
                "Files",
                "Store",
                "Music",
                "Terminal",
                "Settings",
                "Clock",
                "Browser",
                "Mail",
                "Editor",
                "Weather",
                "Notes",
                "Search",
                "Maps",
            ]
            .into_iter()
            .map(String::from)
            .collect();
            d.pins.start = names[..8].to_vec();
            d.pins.recent = names[8..].to_vec();
            d.set_apps(names);
            d.stats.disk = Some((32 << 30, 128 << 30));
            d.open("");
            d.bind_display(Some(Display {
                id: 1,
                primary: true,
            }));
            let draw = |d: &mut Desktop| {
                let mut v = View::new(1600., 960., (-1., -1.), true);
                v.system_light = mode == "Dark";
                d.draw(&mut v);
                v
            };
            let hidden = draw(&mut d);
            let header = theme == "Frosted" && mode == "Light";
            assert_eq!(d.light_mode, mode == "Light");
            assert_eq!(hidden.layers.iter().any(|l| l.key == "menu-strip"), header);
            assert!(d.panel_rect("apps").is_none());
            d.input(Event::Move(800., 959.));
            let visible = draw(&mut d);
            for layer in &visible.layers {
                if layer.key == "theme-shelf"
                    || layer.key == "menu-strip"
                    || layer.key.starts_with("bar:")
                {
                    assert!(
                        !layer.items.iter().any(|item| {
                            matches!(
                                item.paint,
                                glass_ui::view::Paint::Rim(..) | glass_ui::view::Paint::Outline(..)
                            ) && item.rect.width >= layer.bounds.width - 1.
                                && item.rect.height >= layer.bounds.height - 1.
                        }),
                        "{theme} {mode} {} has an outer rim",
                        layer.key
                    );
                }
            }
            assert!(d.panel_rect("apps").unwrap().height >= 68.);
            assert!(!d.actions.iter().any(|h| h.action == "dockSearch"));
            let slots: Vec<_> = visible
                .layers
                .iter()
                .filter(|l| l.key.starts_with("launcher:"))
                .take(2)
                .map(|l| l.bounds)
                .collect();
            assert_eq!(slots.len(), 2);
            assert!(
                slots[1].x > slots[0].x
                    && slots[1].x - slots[0].x <= d.cfg.number("slot") as f32 + 8.,
                "unused space after Start in {theme} {mode}"
            );
            d.open("start");
            let view = draw(&mut d);
            let panel = d.panel_bounds.unwrap();
            let target = |name: &str| {
                d.actions
                    .iter()
                    .skip(d.focus_base)
                    .find(|h| h.action == name)
                    .unwrap_or_else(|| panic!("missing {name} in {theme}"))
                    .rect
            };
            for action in [
                "startAll",
                "calendar",
                "startTasks",
                "player",
                "widget:disk",
                "widget:weather",
                "power",
                "startPin:7",
                "launch:16",
            ] {
                let r = target(action);
                assert!(
                    r.x >= panel.x
                        && r.y >= panel.y
                        && r.x + r.width <= panel.x + panel.width + 0.1
                        && r.y + r.height <= panel.y + panel.height + 0.1,
                    "{action} {r:?} {panel:?}"
                );
            }
            assert_eq!(target("query").y > target("startPin:0").y, theme == "Metro");
            let offset_x = (i % 2) as f32 * 800.;
            let offset_y = (i / 2) as f32 * 1050.;
            for layer in view.layers.into_iter().filter(|l| l.key == "panel:start") {
                for mut item in layer.items {
                    let dx = offset_x + 80.;
                    let dy = offset_y + 8.;
                    item.rect.x += dx;
                    item.rect.y += dy;
                    if let Some(c) = &mut item.clip {
                        c.x += dx;
                        c.y += dy;
                    }
                    items.push(item);
                }
            }
            {
                for layer in visible.layers.into_iter().skip(visible.desktop_layers) {
                    if layer.key.starts_with("sample") {
                        continue;
                    }
                    let dx = layer.bounds.x;
                    let dy = layer.bounds.y
                        + offset_y
                        + if layer.bounds.y < 80. {
                            746.
                        } else {
                            -55. + (i % 2) as f32 * 104.
                        };
                    for mut item in layer.items {
                        item.rect.x += dx;
                        item.rect.y += dy;
                        if let Some(c) = &mut item.clip {
                            c.x += dx;
                            c.y += dy;
                        }
                        items.push(item);
                    }
                }
            }
            d.command("startAll");
            assert!(d.scroll > 0.);
            draw(&mut d);
            assert!(d.actions.iter().any(|h| h.action == "launch:0"));
            d.command("startTasks");
            assert_eq!(d.panel, "home");
        }
        let pixels = glass_platform::render_fixture(&items, 1600, 2100).unwrap();
        assert_eq!(pixels.len(), 1600 * 2100 * 4);
        if let Some(path) = std::env::var_os("GLASS_THEME_FIXTURES") {
            std::fs::write(
                std::path::Path::new(&path).join("start-themes.bgra"),
                pixels,
            )
            .unwrap();
        }
    }

    #[test]
    #[ignore = "offline native bar raster, no windows"]
    fn render_theme_shelves() {
        let mut items = Vec::new();
        for (index, theme) in ["Mac", "Drive", "Clean", "Minimalist", "Linux"]
            .into_iter()
            .enumerate()
        {
            let mut d = Desktop::new();
            d.cfg = Settings::default();
            d.cfg.set_text("theme", theme);
            d.overlay = true;
            d.open("");
            d.hidden = false;
            if d.cfg.enabled("showTools") {
                d.cfg.toggle("showTools");
            }
            d.samples.command("open");
            let mut v = View::new(1600., 800., (-1., -1.), false);
            d.draw(&mut v);
            for layer in v.layers.into_iter().skip(v.desktop_layers) {
                let mut x = layer.bounds.x;
                let mut y = layer.bounds.y;
                if layer.key.starts_with("sample") {
                    continue;
                }
                if y > 650. {
                    y += index as f32 * 90. - 710.;
                } else if y < 85. {
                    y += if theme == "Linux" { 440. } else { 370. };
                } else if theme == "Linux" {
                    x += 1600.;
                } else {
                    continue;
                }
                for mut item in layer.items {
                    item.rect.x += x;
                    item.rect.y += y;
                    if let Some(c) = &mut item.clip {
                        c.x += x;
                        c.y += y;
                    }
                    items.push(item);
                }
            }
        }
        let pixels = glass_platform::render_fixture(&items, 1700, 800).unwrap();
        assert_eq!(pixels.len(), 1700 * 800 * 4);
        if let Some(path) = std::env::var_os("GLASS_THEME_FIXTURES") {
            std::fs::write(std::path::Path::new(&path).join("shelves.bgra"), pixels).unwrap();
        }
    }

    #[test]
    #[ignore = "offscreen native layout on two synthetic displays"]
    fn trial_companion_stays_stable_across_windows_work_area_notifications() {
        use glass_platform::{Display, Host};
        for theme in [
            "Dark",
            "Light",
            "System",
            "Afterglow",
            "Mac",
            "Linux",
            "Drive",
            "Minimalist",
            "Clean",
            "Modern",
            "Frosted",
            "Metro",
        ] {
            let mut d = Desktop::new();
            d.overlay = true;
            d.cfg = Settings::default();
            d.cfg.set_text("theme", theme);
            if !d.cfg.enabled("both") {
                d.cfg.toggle("both");
            }
            d.bind_display(Some(Display {
                id: 1,
                primary: true,
            }));
            d.open("");
            let second = Display {
                id: 2,
                primary: false,
            };
            for fixed in [false, true] {
                if fixed {
                    d.cfg.set_text("hide", "Never");
                }
                let mut previous = None;
                for i in 0..8 {
                    let mut first = View::new(2560., 1440., (1280., 1439.), true);
                    d.draw(&mut first);
                    let mut v = View::new(1920., 1080., (-1., -1.), true);
                    v.reserved = if i % 2 == 0 { (0., 48.) } else { (0., 0.) };
                    if matches!(theme, "Dark" | "Light" | "Afterglow" | "System") {
                        v.reserved = (0., 48.);
                    }
                    d.draw_companion(&mut v, second);
                    let rects = v
                        .layers
                        .iter()
                        .filter(|l| {
                            l.key.starts_with("bar:")
                                || l.key == "theme-shelf"
                                || l.key == "menu-strip"
                        })
                        .map(|l| (l.key.clone(), l.bounds))
                        .collect::<Vec<_>>();
                    if fixed {
                        assert!(
                            rects.iter().any(|(key, _)| key == "bar:apps"),
                            "{theme} has no visible launcher"
                        );
                    }
                    if matches!(theme, "Mac" | "Linux") {
                        let area = v.work_area.unwrap();
                        assert!(area.top >= 32. && (fixed || area.bottom == 0.));
                    }
                    if let Some(prev) = previous.replace((v.work_area, rects)) {
                        assert_eq!(previous.as_ref().unwrap(), &prev, "{theme} frame {i}");
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "offscreen native layout on two synthetic displays"]
    fn trial_each_display_uses_its_own_theme_edge_and_reveal_region() {
        use glass_platform::{Display, Host, Monitor};
        let mut d = Desktop::new();
        d.overlay = true;
        d.open("");
        let monitor = |id| Monitor {
            display: Display {
                id,
                primary: id == 1,
            },
            key: format!("{id:032x}"),
            name: String::new(),
            width: 1920,
            height: 1080,
        };
        let primary = monitor(1);
        let secondary = monitor(2);
        let main = Some(primary.display);
        let other = Some(secondary.display);
        let secondary_key = |key| format!("screen.{}.{key}", secondary.key);
        d.set_monitors(vec![primary.clone(), secondary.clone()]);
        d.cfg.set_text("position", "Bottom");
        d.cfg.set_text(&secondary_key("bar"), "Show");
        d.cfg.set_text(&secondary_key("theme"), "Mac");
        d.cfg.set_text(&secondary_key("position"), "Right");
        d.cfg.set_text(&secondary_key("hide"), "Never");
        let view = || View::new(1920., 1080., (-1., -1.), false);
        d.bind_display(main);
        let mut first = view();
        d.draw(&mut first);
        assert!(d.panel_rect("apps").unwrap().y > 900.);
        let mut second = view();
        d.draw_companion(&mut second, secondary.display);
        assert_ne!(first.base, second.base);
        assert!(
            second
                .hits
                .iter()
                .any(|hit| hit.action == "start" && hit.rect.x > 1700.)
        );
        assert_eq!(d.cfg.text("theme"), "Dark");
        d.cfg.set_text(&secondary_key("hide"), "Always");
        assert!(d.reveal_edge(main).is_none());
        let edge = d.reveal_edge(other).unwrap();
        assert!(edge.contains((1920., 1080.), (1919., 500.), 5.));
        assert!(!edge.contains((1920., 1080.), (900., 1079.), 5.));
        let mut hidden = view();
        d.draw_companion(&mut hidden, secondary.display);
        assert!(hidden.layers.iter().any(|l| l.key == "menu-strip"));
        assert!(!hidden.layers.iter().any(|l| l.key == "bar:apps"));
        assert!(!hidden.hits.iter().any(|h| h.action == "start"));

        // Change just the companion via the accessible display editor.
        // The main display's theme flag cannot be relied on for this repaint.
        d.command("settings:Displays");
        d.command(&format!("editDisplay:{}", secondary.key));
        first.reset(1920., 1080., (-1., -1.), true);
        first.collect_access = true;
        d.draw(&mut first);
        let select = format!("set:{}:Linux", secondary_key("theme"));
        let hit = d
            .actions
            .iter()
            .find(|h| h.action == select)
            .unwrap()
            .clone();
        assert!(d.input(Event::Access(hit, glass_ui::view::AccessAction::Invoke)));
        first.reset(1920., 1080., (-1., -1.), true);
        hidden.reset(1920., 1080., (-1., -1.), true);
        d.draw(&mut first);
        d.draw_companion(&mut hidden, secondary.display);
        assert!(!first.theme_changed && hidden.theme_changed);
        assert_eq!(d.cfg.display_theme(main), "Dark");
        assert_eq!(d.cfg.display_theme(other), "Linux");
        assert!(
            hidden
                .hits
                .iter()
                .any(|h| h.action == "start" && h.rect.x > 1700.)
        );
        d.open("");
        d.cfg
            .set_text(&format!("screen.{}.bar", primary.key), "Off");
        assert!(!d.cfg.display_bar(main));
        d.cfg.set_text(&secondary_key("bar"), "Off");
        assert!(d.cfg.display_bar(main));
        assert!(d.reveal_edge(other).is_none());
        d.cfg.set_text(&secondary_key("bar"), "Show");
        d.set_monitors(vec![primary]);
        assert!(d.cfg.display_bar(main));
    }

    #[test]
    #[ignore = "offscreen desktop with Windows text metrics and synthetic displays"]
    fn trial_widget_reservation_survives_edit_hide_and_primary_companion_draws() {
        use glass_platform::{Display, Host};
        let mut d = Desktop::new();
        d.overlay = true;
        d.cfg.set_text("theme", "Linux");
        d.cfg.set_text("position", "Left");
        d.cfg.set_text("hide", "Never");
        d.open("");
        let portrait = || View::new(1080., 1920., (-1., -1.), false);
        let clock = |hits: &[Hit]| {
            hits.iter()
                .find(|h| h.action == "wd:move:clock")
                .unwrap()
                .rect
        };
        d.draw(&mut portrait());
        let original = clock(&d.actions);
        let rail = d.panel_rect("apps").unwrap();
        assert!(original.x >= rail.x + rail.width);
        d.widgets.command("wd:edit");
        d.draw(&mut portrait());
        assert_eq!(clock(&d.actions), original);
        assert!(d.bar.is_empty());
        d.widgets.command("wd:done");
        d.hidden = true;
        d.draw(&mut portrait());
        assert_eq!(clock(&d.actions), original);
        assert!(d.bar.is_empty());
        d.hidden = false;
        d.display = Some(Display {
            id: 2,
            primary: false,
        });
        d.draw(&mut View::new(1920., 1080., (-1., -1.), false));
        assert_eq!(d.widget_hits, 0);
        let secondary = d.bar.clone();
        let mut companion = portrait();
        d.draw_companion(
            &mut companion,
            Display {
                id: 1,
                primary: true,
            },
        );
        assert_eq!(clock(&companion.hits), original);
        assert_eq!(d.bar, secondary);
    }

    #[test]
    #[ignore = "offscreen desktop with Windows text metrics and synthetic windows"]
    fn trial_all_theme_edges_keep_controls_and_previews_on_screen() {
        for theme in [
            "Dark",
            "Light",
            "System",
            "Afterglow",
            "Linux",
            "Mac",
            "Minimalist",
            "Drive",
            "Clean",
            "Modern",
            "Frosted",
            "Metro",
        ] {
            for edge in ["Left", "Right", "Top", "Bottom"] {
                let mut d = Desktop::new();
                d.overlay = true;
                d.cfg = Settings::default();
                d.cfg.set_text("theme", theme);
                d.cfg.set_text("position", edge);
                assert_eq!(d.cfg.text("theme"), theme);
                assert_eq!(d.cfg.text("position"), edge);
                let (custom, _) = d
                    .cfg
                    .import_pill(crate::extensions::TEMPLATE.as_bytes())
                    .unwrap();
                d.windows = (1..=3)
                    .map(|id| {
                        let mut w = Window::fixture();
                        w.id = id;
                        w.app = "Firefox".into();
                        w.foreground = id == 1;
                        w.display = None;
                        w
                    })
                    .collect();
                d.pins.bar = vec!["Firefox".into()];
                d.pins.hidden.clear();
                for (width, height) in [
                    (2560., 1440.),
                    (1920., 1080.),
                    (1366., 768.),
                    (1080., 1920.),
                ] {
                    let scenario = format!("{theme} {edge} {width}x{height}");
                    let draw = |d: &mut Desktop| {
                        let mut view = View::new(width, height, (-1., -1.), true);
                        d.draw(&mut view);
                        view
                    };
                    let in_screen = |r: Rect| {
                        assert!(
                            r.width > 0.
                                && r.height > 0.
                                && r.x >= -0.5
                                && r.y >= -0.5
                                && r.x + r.width <= width + 0.5
                                && r.y + r.height <= height + 0.5,
                            "{scenario} {r:?}"
                        );
                    };
                    d.tooltip = None;
                    d.open("");
                    let view = draw(&mut d);
                    let bodies = &d.actions[..d.widget_hits];
                    let mut count = 0;
                    for widget in bodies.iter().filter(|h| h.action.starts_with("wd:move:")) {
                        count += 1;
                        in_screen(widget.rect);
                        for (name, r) in &d.bar {
                            let overlap = r.intersection(widget.rect);
                            assert!(
                                overlap.width <= 0. || overlap.height <= 0.,
                                "{scenario} {name} {r:?} overlaps {} {:?}",
                                widget.action,
                                widget.rect
                            );
                        }
                    }
                    assert_eq!(count, 4, "{scenario}");
                    for (i, (name, r)) in d.bar.iter().enumerate() {
                        in_screen(*r);
                        for (other, s) in &d.bar[..i] {
                            let overlap = r.intersection(*s);
                            assert!(
                                overlap.width <= 1. || overlap.height <= 1.,
                                "{scenario} {name} {r:?} overlaps {other} {s:?}"
                            );
                        }
                    }
                    for id in ["apps", "status", "pill", "discord"] {
                        assert!(d.panel_rect(id).is_some(), "{scenario} {id}");
                    }
                    if width >= 1920. || bar::themes::vertical(&d.cfg) {
                        let plugin = view
                            .layers
                            .iter()
                            .find(|l| l.key == format!("bar:{custom}"))
                            .unwrap_or_else(|| panic!("{scenario} missing template"));
                        assert!(
                            !plugin.items.is_empty() || !plugin.titles.is_empty(),
                            "{scenario}"
                        );
                    }
                    let rail = d.panel_rect("apps").unwrap();
                    for key in [
                        "start",
                        "hiddenIcons",
                        "quick",
                        "notificationCentre",
                        "clockHome",
                        "activate:1",
                    ] {
                        let hit = d
                            .actions
                            .iter()
                            .rev()
                            .find(|h| h.action == key)
                            .unwrap_or_else(|| panic!("{scenario} {key}"));
                        in_screen(hit.rect);
                    }
                    d.tooltip = Some(1);
                    let preview = draw(&mut d);
                    assert_eq!(preview.previews.len(), 3, "{scenario}");
                    let tip = d.tip_bounds.unwrap();
                    in_screen(tip);
                    if bar::themes::vertical(&d.cfg) {
                        assert!(
                            tip.x + tip.width <= rail.x || tip.x >= rail.x + rail.width,
                            "{scenario} {tip:?} {rail:?}"
                        );
                    }
                    d.tooltip = None;
                    for panel in [
                        "start",
                        "player",
                        "quick",
                        "quick:Edit",
                        "calendar",
                        "discord",
                    ] {
                        d.panel = panel.to_string();
                        let (bounds, _, _) = crate::panels::placement(&d, &view);
                        in_screen(bounds);
                    }
                    d.open("quick:Edit");
                    draw(&mut d);
                    let tiles: Vec<_> = d
                        .actions
                        .iter()
                        .filter(|hit| {
                            hit.action.starts_with("tilePick:")
                                || hit.action.starts_with("tileSlot:")
                        })
                        .collect();
                    assert_eq!(tiles.len(), 20, "{scenario}");
                    for (index, tile) in tiles.iter().enumerate() {
                        in_screen(tile.rect);
                        for other in &tiles[..index] {
                            let overlap = tile.rect.intersection(other.rect);
                            assert!(overlap.width <= 0. || overlap.height <= 0., "{scenario}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "offscreen desktop with Windows text metrics"]
    fn trial_framework_menu_projects_pointer_targets_and_account_panels_follow_gap() {
        use glass_ui::view::Effect;
        let mut d = Desktop::new();
        d.overlay = true;
        d.cfg.toggle("plugin.gmail");
        if !d.cfg.pill_active("gmail") {
            d.cfg.toggle("island:gmail");
        }
        for scale in [75, 100, 130] {
            let zoom = scale as f32 / 100.;
            d.cfg.set_number("scale", scale);
            d.menu = Some(("text".into(), 2530., 1400.));
            let mut v = View::new(2560., 1440., (-1., -1.), true);
            d.draw(&mut v);
            let menu = v.layers.iter().find(|l| l.key == "menu").unwrap().bounds;
            let copy = d
                .actions
                .iter()
                .find(|h| h.action == "text:copy")
                .unwrap()
                .rect;
            assert!((menu.width - 224. * zoom).abs() < 0.01);
            assert!((copy.height - 34. * zoom).abs() < 0.01);
            assert!((copy.x - menu.x - 6. * zoom).abs() < 0.01);
            assert!((copy.y - menu.y - 40. * zoom).abs() < 0.01);
            assert!(menu.x + menu.width <= 2560. && menu.y + menu.height <= 1440.);
            d.menu = None;
            for id in ["discord", "gmail"] {
                for gap in [false, true] {
                    if d.cfg.enabled("floating") != gap {
                        d.cfg.toggle("floating");
                    }
                    d.open(id);
                    let mut view = View::new(2560., 1440., (-1., -1.), true);
                    d.draw(&mut view);
                    let anchor = d.panel_rect(id).unwrap();
                    let panel = view
                        .layers
                        .iter()
                        .find(|l| l.key == format!("panel:{id}"))
                        .unwrap();
                    if gap {
                        assert!(matches!(panel.effect, Effect::Popup { .. }));
                        assert!(panel.bounds.y + panel.bounds.height < anchor.y);
                    } else {
                        assert!(
                            matches!(panel.effect, Effect::Attached { anchor: actual } if actual == anchor)
                        );
                    }
                    d.open("");
                }
            }
        }
    }

    #[test]
    #[ignore = "offscreen desktop with Windows text metrics"]
    fn trial_framework_marquee_uses_one_clock_for_both_axes() {
        let mut d = Desktop::new();
        d.overlay = true;
        let (id, _) = d.cfg.import_pill(br#"{"version":1,"name":"Clock","text":"A long heading with {time}","detail":"A long subheading with {date}"}"#).unwrap();
        d.cfg.set_text("taskbarDate", "YYYY-MM-DD");
        d.cfg.set_text("taskbarTime", "24 h seconds");
        d.cfg.set_number("scrollSpeed", 37);
        d.time = sources::LocalTime {
            year: 2028,
            month: 2,
            day: 29,
            hour: 13,
            minute: 4,
            second: 1,
        };
        for edge in ["Top", "Bottom", "Left", "Right"] {
            d.cfg.set_text("position", edge);
            let mut v = View::new(2560., 1440., (-1., -1.), true);
            d.draw(&mut v);
            let layer = v
                .layers
                .iter()
                .find(|l| l.key == format!("bar:{id}"))
                .unwrap();
            assert_eq!(layer.titles.len(), 2, "{edge}");
            assert!(layer.titles.iter().all(|t| t.speed == 37.));
            assert!(layer.titles[0].text.ends_with("13:04:01"));
            assert!(layer.titles[1].text.ends_with("2028-02-29"));
        }
    }

    #[test]
    #[ignore = "offscreen desktop with Windows text metrics"]
    fn trial_discord_popup_and_bar_recovery_when_all_pills_are_hidden() {
        let mut d = Desktop::new();
        d.cfg = Settings::default();
        d.overlay = true;
        let draw = |d: &mut Desktop| {
            let mut view = View::new(1920., 1080., (-1., -1.), false);
            d.draw(&mut view);
        };
        draw(&mut d);
        assert!(d.actions.iter().any(|a| a.action == "openDiscord"));
        d.open("discord");
        draw(&mut d);
        assert!(d.actions.iter().any(|a| a.action == "discord:connect"));
        d.open("");
        for id in d.cfg.order().to_vec() {
            d.cfg.set_text(&format!("display.{id}"), "None");
        }
        draw(&mut d);
        assert!(d.bar.is_empty());
        assert!(d.actions.iter().any(|a| a.action == "settings:Pills"));
        d.cfg.set_text("display.discord", "All");
        draw(&mut d);
        assert!(d.actions.iter().any(|a| a.action == "openDiscord"));
    }

    #[test]
    #[ignore = "offscreen desktop with Windows text metrics"]
    fn trial_pointer_targets_stay_put_as_meter_digits_and_units_change() {
        let mut d = Desktop::new();
        d.cfg = Settings::default();
        let gb = 1_u64 << 30;
        for (width, scale) in [(1920., 97), (2560., 100)] {
            d.cfg.set_number("scale", scale);
            let mut reference = None;
            for n in [9_u64, 10, 99, 100, 0, 1] {
                d.stats.cpu = Some(n as f32);
                d.stats.memory = Some((100 * gb, (100 - n) * gb));
                d.stats.disk = Some((n * gb, 256 * gb));
                d.stats.network = Some((n << 10, if n < 10 { n << 10 } else { n << 20 }));
                d.time.hour = if n == 9 { 9 } else { 10 };
                let mut view = View::new(width, 1080., (-1., -1.), false);
                d.draw(&mut view);
                let network = view.layers.iter().find(|l| l.key == "bar:network").unwrap();
                for item in &network.items {
                    if let glass_ui::view::Paint::Text {
                        value,
                        size,
                        bold,
                        icon: false,
                        ..
                    } = &item.paint
                    {
                        let needed = glass_platform::text_width(value, *size, *bold);
                        assert!(
                            item.rect.width >= needed + 1.,
                            "{value} needs rounding room at {scale}%"
                        );
                    }
                }
                let start = d.actions.iter().find(|h| h.action == "start").unwrap().rect;
                let layout = (d.bar.clone(), start);
                assert_eq!(
                    &layout,
                    reference.get_or_insert_with(|| layout.clone()),
                    "reading {n}"
                );
            }
        }
    }

    #[test]
    #[ignore = "offscreen application with synthetic window identities"]
    fn trial_launch_animation_ignores_reorders_and_already_bounced_pins() {
        let mut d = Desktop::new();
        d.cfg = Settings::default();
        let window = |id, app: &str| {
            let mut w = Window::fixture();
            w.id = id;
            w.app = app.to_owned();
            w
        };
        d.windows = vec![window(1, "Browser"), window(2, "Files")];
        d.pending_launch = Some(("Music".into(), Instant::now()));
        let next = [
            window(2, "Files"),
            window(1, "Browser"),
            window(3, "Music"),
            window(4, "browser"),
            window(5, "Editor"),
        ];
        d.find_opened_launchers(&next);
        assert_eq!(d.opened_launchers, [5]);
        assert!(d.newly_opened(5));
        d.cfg.toggle("separateWindows");
        d.find_opened_launchers(&next);
        assert_eq!(d.opened_launchers, [3, 4, 5]);
        d.windows = next.to_vec();
        d.find_opened_launchers(&next);
        assert!(d.opened_launchers.is_empty());
    }

    #[test]
    #[ignore = "offscreen application with synthetic window identities"]
    fn trial_close_animation_tracks_only_the_last_unpinned_window() {
        let mut d = Desktop::new();
        let template = Window::fixture();
        d.pins.bar = vec!["Pinned".into()];
        d.windows = ["pinned", "Browser", "browser", "Player", "Editor"]
            .into_iter()
            .enumerate()
            .map(|(index, name)| {
                let mut w = template.clone();
                w.id = index as isize + 1;
                w.app = name.into();
                w
            })
            .collect();
        let mut next = vec![d.windows[2].clone(), d.windows[4].clone()];
        next[1].display = Some(99);
        d.find_closed_launchers(&next);
        assert_eq!(d.closed_launchers, [4]);
        d.cfg.toggle("separateWindows");
        d.find_closed_launchers(&next);
        assert_eq!(d.closed_launchers, [2, 4]);
        d.cfg.toggle("separateWindows");
        d.windows = next;
        d.find_closed_launchers(&[]);
        assert_eq!(d.closed_launchers, [3, 5]);
        d.windows.clear();
        d.find_closed_launchers(&[]);
        assert!(d.closed_launchers.is_empty());
    }

    #[test]
    #[ignore = "offscreen taskbar with synthetic window identities"]
    fn trial_framework_caption_only_launchers_keep_titles_and_individual_targets() {
        let mut d = Desktop::new();
        d.cfg = Settings::default();
        d.overlay = true;
        d.apps = vec!["Firefox".to_owned()].into();
        d.pins.bar = vec!["Firefox".into()];
        d.pins.hidden.clear();
        d.windows = (71..=72)
            .map(|id| {
                let mut window = Window::caption_fixture("Firefox");
                window.id = id;
                window
            })
            .collect();
        let draw = |d: &mut Desktop| {
            let mut view = View::new(1920., 1080., d.pointer, true);
            view.collect_access = true;
            d.draw(&mut view);
            view
        };
        let launchers = draw(&mut d);
        for id in [71, 72] {
            let hit = launchers
                .accessible
                .iter()
                .find(|a| a.hit.action == format!("activate:{id}"))
                .unwrap();
            assert_eq!(hit.name, "Switch to Firefox");
            let rect = hit.hit.rect;
            d.input(Event::Move(
                rect.x + rect.width * 0.5,
                rect.y + rect.height * 0.5,
            ));
            d.hover_at = Instant::now() - Duration::from_millis(600);
            d.check_deadlines();
            let hover = draw(&mut d);
            assert_eq!(hover.previews.len(), 1);
            assert_eq!(hover.previews[0].window, id);
            let layer = hover
                .layers
                .iter()
                .find(|l| l.key == format!("tip:{id}"))
                .unwrap();
            assert!(layer.items.iter().any(|item| matches!(
                &item.paint, glass_ui::view::Paint::Text { value, .. } if value == "Firefox"
            )));
            for (command, label) in [
                ("preview", "Switch to Firefox"),
                ("closeApp", "Close Firefox"),
            ] {
                assert!(
                    hover
                        .accessible
                        .iter()
                        .any(|a| a.hit.action == format!("{command}:{id}") && a.name == label)
                );
            }
            d.input(Event::Move(-1., -1.));
            d.tooltip = None;
        }
        d.open("switch");
        let switcher = draw(&mut d);
        assert_eq!(
            switcher
                .previews
                .iter()
                .map(|p| p.window)
                .collect::<Vec<_>>(),
            [71, 72]
        );
    }

    #[test]
    #[ignore = "offscreen taskbar with synthetic window identities"]
    fn trial_grouped_previews_follow_one_launcher_and_keep_independent_targets() {
        let mut d = Desktop::new();
        d.cfg = Settings::default();
        d.overlay = true;
        let template = Window::fixture();
        d.windows = (1..=3)
            .map(|id| {
                let mut w = template.clone();
                w.app = if id == 3 { "Other" } else { "Firefox" }.into();
                w.title = format!("Test {id}");
                w.id = id;
                w.foreground = id == 2;
                w.secondary = Some(id == 1);
                w.display = None;
                w
            })
            .collect();
        d.pins.bar = vec!["Firefox".into()];
        d.pins.hidden.clear();
        for width in [1920., 2560.] {
            let draw = |d: &mut Desktop| {
                let mut view = View::new(width, 1080., d.pointer, true);
                d.draw(&mut view);
                view
            };
            draw(&mut d);
            let icon = d
                .actions
                .iter()
                .find(|h| h.action == "activate:2")
                .unwrap()
                .rect;
            d.input(Event::Move(icon.x + 8., icon.y + 8.));
            d.cfg.set_text("previewMode", "Off");
            d.hover_at = Instant::now() - Duration::from_millis(1000);
            d.check_deadlines();
            assert!(d.tooltip.is_none());
            d.cfg.set_text("previewMode", "Multiple windows");
            d.cfg.set_number("previewDelay", 900);
            d.hover_at = Instant::now() - Duration::from_millis(600);
            d.check_deadlines();
            assert!(d.tooltip.is_none());
            assert!(
                d.interval_ms() <= 50,
                "a long preview delay must not fall back to the idle timer"
            );
            d.cfg.set_number("previewDelay", 0);
            d.input(Event::Move(-1., -1.));
            d.input(Event::Move(icon.x + 8., icon.y + 8.));
            assert_eq!(d.tooltip, Some(2));
            let view = draw(&mut d);
            assert_eq!(view.previews.len(), 2);
            let pair = &view.previews;
            assert_eq!(pair[0].bounds.y, pair[1].bounds.y);
            assert!(pair[0].bounds.x + pair[0].bounds.width < pair[1].bounds.x);
            for tile in [&pair[0], &pair[1], &pair[0]] {
                d.input(Event::Move(tile.bounds.x + 24., tile.bounds.y + 24.));
                let hover = draw(&mut d);
                assert!(hover.layers.iter().any(|m| matches!(m.effect,
                    glass_ui::view::Effect::Preview {focus:Some(rect),..}
                        if (rect.x + m.bounds.x - tile.bounds.x + 6.).abs() < 0.01)));
                assert_eq!(hover.previews, *pair);
            }
            for id in [1, 2] {
                let card = pair.iter().find(|p| p.window == id).unwrap();
                let hit = d
                    .actions
                    .iter()
                    .find(|h| h.action == format!("preview:{id}"))
                    .unwrap();
                assert_eq!(hit.rect, card.bounds);
                assert!(
                    d.actions
                        .iter()
                        .any(|h| h.action == format!("closeApp:{id}")
                            && h.rect.x > card.bounds.x
                            && h.rect.x < card.bounds.x + card.bounds.width)
                );
            }
            d.cfg.set_text("screenMode", "Only its own");
            let one = draw(&mut d);
            assert_eq!(one.previews.len(), 1);
            assert_eq!(one.previews[0].window, 2);
            d.cfg = Settings::default();
            d.input(Event::Move(-1., -1.));
            d.tooltip = None;
        }
    }

    #[test]
    #[ignore = "offscreen bar on both display roles using real Windows task metadata"]
    fn live_pointer_inactive_bar_recovers_labels_and_live_preview_without_activation() {
        check_inactive_bar(sources::TaskList::default().windows());
    }

    #[test]
    #[ignore = "offscreen bar on both display roles with synthetic previews"]
    fn trial_pointer_inactive_bar_recovers_labels_and_live_preview_without_activation() {
        let windows = (1..=11)
            .map(|id| {
                let mut w = Window::fixture();
                w.id = id;
                w.title = format!("Window {id}");
                w
            })
            .collect();
        check_inactive_bar(windows);
    }

    fn check_inactive_bar(windows: Vec<Window>) {
        use glass_platform::{Display, Host};
        let mut d = Desktop::new();
        d.cfg = Settings::default();
        d.overlay = true;
        d.windows = windows;
        assert!(!d.windows.is_empty(), "requires a visible application");
        for (primary, w, h) in [(true, 2560., 1440.), (false, 1920., 1080.)] {
            d.bind_display(Some(Display {
                id: if primary { 1 } else { 2 },
                primary,
            }));
            d.draw(&mut View::new(w, h, (-1., -1.), true));
            for live in [false, true] {
                let hit = d
                    .actions
                    .iter()
                    .rev()
                    .find(|hit| {
                        if live {
                            hit.action.starts_with("activate:")
                        } else {
                            hit.action == "start"
                        }
                    })
                    .expect("missing launcher control");
                let point = (
                    hit.rect.x + hit.rect.width * 0.5,
                    hit.rect.y + hit.rect.height * 0.5,
                );
                d.blur();
                d.input(Event::Move(-1., -1.));
                d.input(Event::Move(point.0, point.1));
                d.hover_at = Instant::now() - Duration::from_millis(600);
                assert!(d.check_deadlines());
                let mut view = View::new(w, h, point, true);
                d.draw(&mut view);
                assert!(d.tip_bounds.is_some());
                if live {
                    let anchor = d.windows.iter().find(|w| Some(w.id) == d.tooltip).unwrap();
                    let group = bar::preview_group(&d, &d.windows, anchor);
                    let limit = if primary || group.clone().count() <= 10 {
                        10
                    } else {
                        9
                    };
                    let expected: Vec<_> = group.take(limit).map(|w| w.id).collect();
                    assert!(!expected.is_empty());
                    assert_eq!(
                        view.previews.iter().map(|p| p.window).collect::<Vec<_>>(),
                        expected
                    );
                } else {
                    assert!(view.previews.is_empty());
                }
                assert!(d.focus.is_none() && d.panel.is_empty());
            }
        }
    }

    #[test]
    fn unchanged_window_reply_ends_fast_polling_without_a_redraw() {
        let now = Instant::now();
        let mut observer = Observer {
            ask: sync_channel(1).0,
            has_snapshot: false,
            refresh_until: Some(now + Duration::from_millis(200)),
            observations: Arc::default(),
            catalog: None,
            due: now,
            watch: Watch::default(),
        };
        assert!(observer.take_window_changes(&[]).is_none());
        assert!(observer.refresh_until.is_some());
        observer.observations.publish_windows(Vec::new());
        assert!(observer.take_window_changes(&[]).is_none());
        assert!(observer.refresh_until.is_none());
    }

    #[test]
    fn launcher_reflow_recovers_stale_hover_without_restarting_dwell() {
        let point = (65., 15.);
        let mut v = View::new(200., 44., point, false);
        v.hit(Rect::new(0., 0., 200., 44.), "start");
        v.hit(Rect::new(50., 0., 50., 44.), "activate:4");
        assert!(launcher_changed(&v.hits, point, ""));
        assert!(launcher_changed(&v.hits, point, "launch:1"));
        assert!(!launcher_changed(&v.hits, point, "activate:4"));
    }

    #[test]
    fn disabled_codex_rejects_stale_panels_and_old_process_detections_after_reenable() {
        let mut cfg = Settings::default();
        let mut watch = Watch::default();
        watch.update(&cfg, "", None);
        let previous = Some(watch.codex_session);
        assert!(watch.codex_running(previous));
        cfg.toggle(crate::plugins::CODEX.key);
        assert!(watch.update(&cfg, "chatgpt", None));
        assert!(!watch.codex_running(previous) && !watch.codex);
        watch.update(&cfg, "widget:ai", None);
        assert!(!watch.codex);
        cfg.toggle(crate::plugins::CODEX.key);
        assert!(watch.update(&cfg, "widget:ai", None));
        assert!(watch.codex && !watch.codex_running(previous));
        assert!(watch.codex_running(Some(watch.codex_session)));
    }

    #[test]
    fn gaming_releases_builtin_pill_sources_and_restores_open_panels() {
        let mut cfg = Settings::default();
        cfg.toggle("island:hardware");
        let gaming = Gaming::new(&cfg);
        let mut watch = Watch::default();
        watch.update(&cfg, "", None);
        assert!(watch.hardware && watch.codex && watch.meters.network);
        assert!(watch.update(&cfg, "", Some(&gaming)));
        assert_eq!(watch.meters, sources::MeterDemand::default());
        assert!(!watch.hardware && !watch.codex);
        assert!(watch.update(&cfg, "widget:network", Some(&gaming)));
        assert!(watch.meters.network && !watch.meters.cpu);
        assert!(watch.update(&cfg, "hardware", Some(&gaming)));
        assert!(watch.hardware && watch.meters.cpu && !watch.meters.network);
        assert!(watch.update(&cfg, "chatgpt", Some(&gaming)));
        assert!(watch.codex && !watch.hardware);
        assert!(watch.update(&cfg, "", None));
        assert!(watch.hardware && watch.codex && watch.meters.network);
    }

    #[test]
    fn hidden_pills_release_samplers_but_open_panels_keep_their_sources() {
        let mut cfg = Settings::default();
        cfg.toggle("island:hardware");
        let mut watch = Watch::default();
        assert!(watch.update(&cfg, "", None));
        assert!(watch.hardware && watch.codex && watch.meters.cpu);
        assert!(watch.meters.memory && watch.meters.disk && watch.meters.network);
        for id in ["memory", "cpu", "disk", "network", "hardware", "chatgpt"] {
            cfg.set_text(&format!("display.{id}"), "None");
        }
        assert!(watch.update(&cfg, "", None));
        assert!(!watch.hardware && !watch.codex);
        assert!(
            watch.meters.network,
            "the status connection icon still needs network data"
        );
        cfg.set_text("display.status", "None");
        assert!(watch.update(&cfg, "", None));
        assert_eq!(watch.meters, sources::MeterDemand::default());
        assert!(!watch.update(&cfg, "", None));
        assert!(watch.update(&cfg, "widget:network", None));
        assert!(watch.meters.network && !watch.meters.cpu);
        assert!(watch.update(&cfg, "hardware", None));
        assert!(watch.hardware && watch.meters.cpu && !watch.meters.network);
        assert!(watch.update(&cfg, "chatgpt", None));
        assert!(watch.codex && !watch.hardware && !watch.meters.cpu);
        cfg.set_text("display.disk", "Secondary");
        assert!(watch.update(&cfg, "", None));
        assert!(watch.meters.disk && !watch.codex);
        cfg.toggle("island:disk");
        assert!(watch.update(&cfg, "", None));
        assert!(!watch.meters.disk);
        let (id, _) = cfg
            .import_pill(crate::extensions::TEMPLATE.as_bytes())
            .unwrap();
        assert!(watch.update(&cfg, "", None));
        assert!(watch.meters.network);
        cfg.set_text(&format!("display.{id}"), "None");
        assert!(!watch.update(&cfg, "widget:network", None));
        assert!(watch.update(&cfg, "", None));
        assert_eq!(watch.meters, sources::MeterDemand::default());
    }

    #[test]
    fn local_snapshots_stop_when_hidden_unpaired_or_suppressed() {
        let mut cfg = Settings::default();
        let (id, _) = cfg
            .import_pill(br#"{"version":1,"name":"Jobs","text":"{value}"}"#)
            .unwrap();
        let key =
            glass_platform::pill_feed::Key::parse("aabbccdd11223344aabbccdd11223344").unwrap();
        cfg.set_feed_key(id, Some(key));
        let mut watch = Watch::default();
        watch.update(&cfg, "", None);
        assert!(!watch.feeds.contains(&Some(key)));
        cfg.toggle("plugin.local");
        assert!(watch.update(&cfg, "", None));
        assert!(watch.feeds.contains(&Some(key)));
        assert!(watch.update(&cfg, "", Some(&Gaming::new(&cfg))));
        assert!(!watch.feeds.contains(&Some(key)));
        cfg.set_text(&format!("display.{id}"), "None");
        watch.update(&cfg, "", None);
        assert!(!watch.feeds.contains(&Some(key)));
        cfg.set_text(&format!("display.{id}"), "All");
        watch.update(&cfg, "", None);
        assert!(watch.feeds.contains(&Some(key)));
        cfg.set_feed_key(id, None);
        assert!(watch.update(&cfg, "", None));
        assert!(!watch.feeds.contains(&Some(key)));
    }

    fn sample(cpu: f32, watch: Watch, at: Instant) -> Sample {
        Sample {
            feeds: Vec::new(),
            codex_detection: None,
            collected: at,
            stats: Stats {
                cpu: Some(cpu),
                ..Default::default()
            },
            hardware: watch.hardware.then_some(HardwareSample {
                collected: at,
                session: watch.hardware_session,
                reading: Reading::default(),
            }),
        }
    }

    #[test]
    fn switch_refresh_does_not_replace_or_repeat_a_meter_sample() {
        let observations = Observations::default();
        observations.publish(sample(42., Watch::default(), Instant::now()));
        observations.publish_windows(Vec::new());
        observations.publish_windows(Vec::new());
        assert_eq!(observations.take().unwrap().stats.cpu, Some(42.));
        assert!(observations.windows.try_lock().unwrap().take().is_some());
        assert!(observations.windows.try_lock().unwrap().take().is_none());
        assert!(observations.take().is_none());
    }

    #[test]
    fn fullscreen_updates_do_not_wait_for_the_menu_or_a_window_sample() {
        let observations = Observations::default();
        let mut watch = Watch::default();
        watch.configure(true, false);
        observations.publish(sample(10., watch, Instant::now()));
        observations.publish_game(watch, true);
        assert!(observations.game_active(watch));
        observations.publish_game(watch, false);
        assert!(!observations.game_active(watch));
        observations.publish_game(watch, true);
        let _ = observations.take();
        assert!(observations.game_active(watch));
        observations.publish_game(watch, false);
        assert!(!observations.game_active(watch));
        assert!(observations.take().is_none());
    }

    #[test]
    fn old_detections_cannot_restore_suppression_after_rapid_off_on() {
        let observations = Observations::default();
        let mut watch = Watch::default();
        watch.configure(true, false);
        let previous = watch;
        observations.publish_game(previous, true);
        watch.configure(false, false);
        assert!(!observations.game_active(watch));
        watch.configure(true, false);
        observations.publish_game(previous, true);
        assert!(!observations.game_active(watch));
        observations.publish_game(watch, true);
        watch.configure(true, true);
        assert!(observations.game_active(watch));
    }

    #[test]
    fn delayed_reader_gets_latest_measurement_with_its_original_time_and_session() {
        let observations = Observations::default();
        let mut watch = Watch::default();
        watch.configure(false, true);
        let start = Instant::now();
        let next = start + Duration::from_secs(2);
        observations.publish(sample(10., watch, start));
        observations.publish(sample(20., watch, next));
        let latest = observations.take().unwrap();
        assert_eq!(latest.stats.cpu, Some(20.));
        let reading = latest.hardware.unwrap();
        assert_eq!(reading.collected, next);
        assert!(watch.accepts(&reading));
        watch.configure(true, true);
        assert!(watch.accepts(&reading));
        watch.configure(true, false);
        assert!(!watch.accepts(&reading));
        watch.configure(true, true);
        assert!(!watch.accepts(&reading));
    }
}
