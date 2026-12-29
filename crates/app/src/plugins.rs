//! Built-ins own their integrations. A user template can only consume an
//! explicitly paired, bounded local snapshot. It cannot register a provider.
use crate::{desktop::Desktop, extensions::SLOTS, settings::Settings};
use glass_platform::{
    clipboard, gmail,
    pill_feed::{self, Key, Snapshot},
};

#[derive(Clone, Copy)]
pub(crate) struct Plugin {
    pub key: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub default_on: bool,
    pills: &'static [&'static str],
}

pub const SPOTIFY: Plugin = Plugin {
    key: "plugin.spotify",
    name: "Spotify",
    default_on: true,
    pills: &[],
    description: "Browse and play playlists in Now Playing. Windows media controls work independently.",
};
pub const DISCORD: Plugin = Plugin {
    key: "plugin.discord",
    name: "Discord",
    default_on: true,
    pills: &["discord"],
    description: "See your voice channel, participants and who is speaking. Requires Discord desktop.",
};
pub const GMAIL: Plugin = Plugin {
    key: "plugin.gmail",
    name: "Gmail",
    default_on: false,
    pills: &["gmail"],
    description: "See unread mail and optionally get new email alerts. Connect in Accounts.",
};
pub const CODEX: Plugin = Plugin {
    key: "plugin.codex",
    name: "Codex",
    default_on: true,
    pills: &["chatgpt", "ai"],
    description: "Use the local Codex app for session status and AI limits. No second login. Live activity needs optional hooks.",
};
pub const LOCAL: Plugin = Plugin {
    key: "plugin.local",
    name: "Local pill data",
    default_on: false,
    pills: &[],
    description: "Display text from a local helper. Pair a compatible custom pill under Pills → Customise. Glass never starts helpers.",
};

pub const ALL: [Plugin; 5] = [SPOTIFY, DISCORD, GMAIL, CODEX, LOCAL];

pub fn find(key: &str) -> Option<Plugin> {
    key.starts_with("plugin.")
        .then(|| ALL.into_iter().find(|p| p.key == key))
        .flatten()
}

pub type FeedKeys = [Option<Key>; SLOTS.len()];
pub type Feeds = Vec<(Key, Snapshot)>;

impl Settings {
    pub fn provider_enabled(&self, id: &str) -> bool {
        ALL.iter()
            .find(|p| p.pills.contains(&id))
            .is_none_or(|p| self.enabled(p.key))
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
        let mut changed = self.cfg.enabled(SPOTIFY.key) && self.poll_spotify();
        let running = self.overlay && self.writable && !cfg!(test);
        changed |= self.sync_discord(running);

        let wanted = running
            && self.cfg.enabled(GMAIL.key)
            && (self.gmail.interactive()
                || self.cfg.pill_active("gmail") && !self.suppressed("gmail"));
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
            self.gmail.pause();
            self.clear_gmail_alerts();
            changed = true;
        }
        changed
    }

    fn sync_discord(&mut self, running: bool) -> bool {
        let pending = self.discord.pending();
        let active = running
            && self.cfg.enabled(DISCORD.key)
            && (pending
                || self.cfg.enabled("discordLink")
                    && self.cfg.pill_active("discord")
                    && !self.suppressed("discord"));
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
        if self.cfg.enabled(key) {
            return;
        }
        if key == SPOTIFY.key {
            self.player.leave();
            self.player.spotify = Default::default();
            if self.media.spotify_only() {
                self.media.select_spotify(false);
                self.track = self.media.current();
            }
        } else if key == DISCORD.key {
            self.discord = Default::default();
        } else if key == CODEX.key {
            self.stop_codex();
        } else if key == GMAIL.key {
            self.gmail.pause();
            self.clear_gmail_alerts();
        } else if key == LOCAL.key {
            self.feeds.clear();
        }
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
