//! Built-ins own their integrations. A user template can only consume an
//! explicitly paired, bounded local snapshot. It cannot register a provider.
use crate::{
    desktop::Desktop, extensions::SLOTS, panels::preferences::Account, settings::Settings,
};
use glass_platform::{
    clipboard, gmail,
    pill_feed::{self, Key, Snapshot},
};
use glass_ui::view::{Rect, View};

pub(crate) struct Plugin {
    pub key: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub default_on: bool,
    pub account: Option<Account>,
    pub settings_link: Option<(&'static str, &'static str)>,
    pills: &'static [Pill],
    sync: Option<fn(&mut Desktop, bool) -> bool>,
    stop: fn(&mut Desktop),
}

/// The bar owns scale, colour, hit testing and animation on both axes.
pub(crate) struct Pill {
    pub id: &'static str,
    pub action: &'static str,
    pub side_length: f32,
    pub width: fn(&Desktop, f32, f32) -> f32,
    pub draw: fn(&Desktop, &mut View, Rect, f32, bool),
}

pub(crate) fn pill(id: &str) -> Option<&'static Pill> {
    registration(id).map(|(_, pill)| pill)
}

fn registration(id: &str) -> Option<(&'static Plugin, &'static Pill)> {
    ALL.into_iter().find_map(|plugin| {
        plugin
            .pills
            .iter()
            .find(|pill| pill.id == id)
            .map(|pill| (plugin, pill))
    })
}

pub const SPOTIFY: Plugin = Plugin {
    key: "plugin.spotify",
    name: "Spotify",
    // Now Playing remains available through Windows without Spotify access.
    sync: Some(|d, _| d.cfg.enabled(SPOTIFY.key) && d.poll_spotify()),
    stop: Desktop::stop_spotify,
    account: Some(Account::Spotify),
    settings_link: None,
    default_on: true,
    pills: &[],
    description: "Browse and play playlists in Now Playing. Windows media controls work independently.",
};
pub const DISCORD: Plugin = Plugin {
    key: "plugin.discord",
    name: "Discord",
    account: Some(Account::Discord),
    settings_link: None,
    default_on: true,
    sync: Some(Desktop::sync_discord),
    stop: |d| d.discord = Default::default(),
    pills: &[Pill {
        id: "discord",
        action: "openDiscord",
        side_length: 94.,
        width: crate::panels::discord::pill_width,
        draw: |d, v, r, pad, side| {
            if side {
                crate::panels::discord::side_pill(d, v, r)
            } else {
                crate::panels::discord::pill(d, v, r, pad)
            }
        },
    }],
    description: "Show your Discord profile and status. In a call, see participants and who’s speaking.",
};
pub const GMAIL: Plugin = Plugin {
    key: "plugin.gmail",
    name: "Gmail",
    account: Some(Account::Gmail),
    settings_link: None,
    default_on: false,
    sync: Some(Desktop::sync_gmail),
    stop: Desktop::stop_gmail,
    pills: &[Pill {
        id: "gmail",
        action: "openGmail",
        side_length: 64.,
        width: |_, _, pad| 72. + 2. * pad,
        draw: |d, v, r, pad, side| crate::panels::gmail::pill(d, v, r, if side { 2. } else { pad }),
    }],
    description: "See unread mail and optionally get new email alerts. Connect in Accounts.",
};
pub const CODEX: Plugin = Plugin {
    key: "plugin.codex",
    name: "Codex",
    account: None,
    settings_link: Some(("settings:Codex", "Codex setup and usage")),
    default_on: true,
    sync: Some(Desktop::sync_codex),
    stop: Desktop::stop_codex,
    pills: &[
        Pill {
            id: "chatgpt",
            action: "openChatGPT",
            side_length: 80.,
            width: |d, height, pad| d.chatgpt.pill_width(height, pad),
            draw: |d, v, r, pad, side| {
                d.chatgpt.pill(
                    v,
                    r,
                    d.apps.position("ChatGPT"),
                    if side { 4. } else { pad },
                )
            },
        },
        Pill {
            id: "ai",
            action: "widget:ai",
            side_length: 64.,
            width: |d, _, _| crate::insights::pill_width(&d.cfg, "ai"),
            draw: |d, v, r, _, _| crate::insights::pill(d, v, r, "ai", 1.),
        },
    ],
    description: "Use the local Codex app for session status and AI limits. No second login. Live activity needs optional hooks.",
};
pub const LOCAL: Plugin = Plugin {
    key: "plugin.local",
    name: "Local pill data",
    settings_link: None,
    // Read only the paired files requested by the shared sampler.
    sync: None,
    stop: |d| d.feeds.clear(),
    account: None,
    default_on: false,
    pills: &[],
    description: "Display text from a local helper. Pair a compatible custom pill under Pills → Customise. Glass never starts helpers.",
};

pub const ALL: [&Plugin; 5] = [&SPOTIFY, &DISCORD, &GMAIL, &CODEX, &LOCAL];

pub fn find(key: &str) -> Option<&'static Plugin> {
    key.starts_with("plugin.")
        .then(|| ALL.into_iter().find(|p| p.key == key))
        .flatten()
}

pub type FeedKeys = [Option<Key>; SLOTS.len()];
pub type Feeds = Vec<(Key, Snapshot)>;

impl Settings {
    pub fn provider_enabled(&self, id: &str) -> bool {
        registration(id).is_none_or(|(plugin, _)| self.enabled(plugin.key))
    }

    fn finish_discord_consent(&mut self, connected: bool) -> bool {
        if !connected || self.enabled("discordLink") {
            return false;
        }
        self.pin_client("discordApp");
        self.toggle("discordLink");
        true
    }
}

impl Desktop {
    pub fn sync_plugins(&mut self) -> bool {
        let running = self.overlay && self.writable && !cfg!(test);
        let mut changed = false;
        for sync in ALL.iter().filter_map(|plugin| plugin.sync) {
            // Every provider must advance even if another one requested a redraw.
            changed |= sync(self, running);
        }
        changed
    }

    fn sync_codex(&mut self, _: bool) -> bool {
        self.chatgpt.sync(
            &self.cfg,
            &self.panel,
            !self.game_active && !self.suspended,
            self.codex_running,
            self.gaming.during(&self.cfg, self.game_active || self.game),
        )
    }

    fn sync_gmail(&mut self, running: bool) -> bool {
        let mut changed = false;
        let available = running && self.cfg.enabled(GMAIL.key);
        let visible = self.needs_pill("gmail");
        let configured = self.cfg.pill_active("gmail");
        // Finish in-flight requests, then suspend refresh without losing session-only grants.
        if available && !visible && configured && !self.gmail.busy() {
            return false;
        }
        let wanted =
            available && (visible || self.gmail.interactive() || self.gmail.busy() && configured);
        if wanted {
            let busy = self.gmail.busy();
            if !self.gmail.active() && self.cfg.enabled("gmailLink") {
                self.gmail
                    .resume(self.cfg.text("gmailApp"), self.cfg.enabled("gmailAlerts"));
                changed |= self.gmail.active();
            }
            let interactive = self.gmail.interactive();
            if self.gmail.poll() {
                self.remember_gmail(self.gmail.remembered());
                let arrivals = self.gmail.take_arrivals();
                if arrivals > 0 && self.cfg.enabled("gmailAlerts") {
                    self.notify_gmail(arrivals);
                }
                if interactive && self.panel == "settings" {
                    self.banner(self.gmail.message());
                }
                changed = true;
            }
            changed |=
                busy != self.gmail.busy() && matches!(self.panel.as_str(), "gmail" | "settings");
        } else if self.gmail.active() {
            self.stop_gmail();
            changed = true;
        }
        changed
    }

    fn sync_discord(&mut self, running: bool) -> bool {
        let pending = self.discord.pending();
        let active = running
            && self.cfg.enabled(DISCORD.key)
            && (pending || self.cfg.enabled("discordLink") && self.needs_pill("discord"));
        let id = if pending {
            self.cfg.sign_in_client("discordApp")
        } else {
            self.cfg.text("discordApp")
        };
        let changed = self.discord.sync(active, self.panel == "discord", id);
        if pending && !self.discord.pending() {
            self.settings_search = Default::default();
            let result = self.discord.snapshot();
            self.changed |= self.cfg.finish_discord_consent(result.connected);
            if !result.connected && !result.status.is_empty() {
                self.banner(result.status);
            }
        }
        changed
    }

    fn notify_gmail(&mut self, arrivals: u32) {
        let message = match arrivals {
            0 => return,
            1 => "1 new email".to_owned(),
            n => format!("{n} new emails"),
        };
        self.notify("Gmail", &message);
    }

    fn clear_gmail_alerts(&mut self) {
        self.home.clear_alerts_from("Gmail");
        self.toast.take_if(|(title, ..)| *title == "Gmail");
        self.notice
            .take_if(|(text, _)| text.starts_with("Gmail · "));
    }

    pub fn stop_plugin(&mut self, key: &str) {
        if let Some(plugin) = find(key)
            && !self.cfg.enabled(plugin.key)
        {
            (plugin.stop)(self);
        }
    }

    fn stop_spotify(&mut self) {
        self.player.leave();
        self.player.spotify = Default::default();
        if self.media.spotify_only() {
            self.media.select_spotify(false);
            self.track = self.media.current();
        }
    }

    fn stop_gmail(&mut self) {
        self.gmail.pause();
        self.clear_gmail_alerts();
    }

    fn remember_gmail(&mut self, remembered: bool) {
        if self.cfg.enabled("gmailLink") != remembered {
            self.cfg.toggle("gmailLink");
            self.settings_search = Default::default();
            self.changed = true;
        }
    }

    pub fn gmail_action(&mut self, action: &str) -> Result<(), &'static str> {
        let settings = self.panel == "settings";
        match action {
            "disconnect" if settings => {
                self.remember_gmail(false);
                self.clear_gmail_alerts();
                self.gmail.disconnect()?;
                self.banner("Disconnected on this PC. Revoke access in your Google Account.");
            }
            "console" if settings => {
                if !gmail::open_console() {
                    return Err("Could not open Google Cloud.");
                }
            }
            _ if !self.cfg.enabled(GMAIL.key) => return Err("Enable Gmail under Plugins first."),
            "connect" if settings => {
                if !self.overlay || !self.writable || cfg!(test) {
                    return Err("Use installed Glass with writable settings to connect Gmail.");
                }
                if !self.cfg.pill_active("gmail") {
                    return Err("Show the Gmail pill on a display under Pills first.");
                }
                self.gmail.connect(
                    self.cfg.sign_in_client("gmailApp"),
                    self.cfg.enabled("gmailAlerts"),
                )?;
                self.cfg.pin_client("gmailApp");
                self.banner(self.gmail.message());
            }
            "refresh" if self.panel == "gmail" => self.gmail.refresh()?,
            "inbox" if self.panel == "gmail" => {
                if !gmail::open_inbox() {
                    return Err("Could not open Gmail.");
                }
                self.gmail.acknowledge();
                self.open("");
            }
            _ => return Err("This Gmail action is unavailable."),
        }
        Ok(())
    }

    pub fn feed_action(&mut self, action: &str, id: &str) -> Result<(), String> {
        if !self.cfg.custom_pill(id).is_some_and(|p| p.uses_feed()) {
            return Err("Choose a pill that uses local data.".into());
        }
        if !self.writable && action != "copyFeed" {
            return Err("Pairing changes require writable settings.".into());
        }
        let current = self.cfg.feed_key(id);
        if action == "unpairFeed" && current.is_some() {
            self.cfg.set_feed_key(id, None);
            self.feeds.retain(|(key, _)| Some(*key) != current);
            self.changed = true;
            self.banner("Unpaired. The helper and its file are unchanged.");
            return Ok(());
        }
        if !self.cfg.enabled(LOCAL.key) {
            return Err("Enable Local pill data under Plugins first.".into());
        }
        let key = match (action, current) {
            ("pairFeed", None) => pill_feed::new_id()?,
            ("copyFeed", Some(key)) => key,
            _ => return Err("Check the current pairing and try again.".into()),
        };
        let path = pill_feed::location(key)?;
        if !clipboard::copy_selection(path.to_str().ok_or("Cannot copy this folder name.")?) {
            return Err("Could not copy the path. The pairing is unchanged.".into());
        }
        if current.is_none() {
            self.cfg.set_feed_key(id, Some(key));
            self.changed = true;
        }
        self.banner("Path copied. Give it to your local helper.");
        Ok(())
    }

    pub fn pill_snapshot(&self, id: &str) -> Option<&Snapshot> {
        if self.feeds.is_empty() || !self.cfg.enabled(LOCAL.key) {
            return None;
        }
        let pair = self.cfg.feed_key(id)?;
        self.feeds
            .iter()
            .find(|(key, _)| *key == pair)
            .map(|(_, value)| value)
    }
}

#[test]
fn each_provider_and_pill_has_one_registration() {
    let mut keys = std::collections::BTreeSet::new();
    let mut ids = std::collections::BTreeSet::new();
    for provider in ALL {
        assert!(keys.insert(provider.key));
        for item in provider.pills {
            assert!(ids.insert(item.id));
            assert_eq!(pill(item.id).unwrap().action, item.action);
            assert!(!item.action.is_empty() && item.side_length > 0.);
            let mut cfg = Settings::default();
            assert_eq!(cfg.provider_enabled(item.id), provider.default_on);
            cfg.toggle(provider.key);
            assert_ne!(cfg.provider_enabled(item.id), provider.default_on);
        }
    }
    assert!(SLOTS.into_iter().all(|id| pill(id).is_none()));
    assert!(
        pill("pill").is_none(),
        "Windows media is independent of Spotify"
    );
}

#[test]
fn only_successful_first_consent_changes_discord_reconnection() {
    let mut cfg = Settings::default();
    assert!(!cfg.finish_discord_consent(false));
    assert!(cfg.text("discordApp").is_empty() && !cfg.enabled("discordLink"));
    let app = "123456789012345678";
    cfg.set_text("discordApp", app);
    assert!(cfg.finish_discord_consent(true));
    assert!(!cfg.finish_discord_consent(false));
    assert!(!cfg.finish_discord_consent(true));
    assert_eq!(cfg.text("discordApp"), app);
    assert!(cfg.enabled("discordLink") && cfg.pill_active("discord"));
}
