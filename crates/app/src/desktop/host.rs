//! Desktop mode shares one settings store, media session and set of samplers.
use super::{Desktop, Surface, View};
use crate::panels::{preferences::Account, switcher};
use crate::settings::PAGES;
use glass_platform::{Display, GlowSource, Host, Overlay, SetupPage, sources::GlowLevels};
use std::mem;

impl Desktop {
    pub(crate) fn playback_glow(&self, voice: &glass_platform::discord::Snapshot) -> GlowSource {
        let playing = self.track.as_ref().is_some_and(|track| track.playing);
        // Gate the entire call, including gaps between speaking events. A paused
        // player must never switch to other app meters or a wider loopback stream.
        if voice.in_voice && !playing {
            return GlowSource::Unresolved;
        }
        let process = if self.local.active() {
            Some(std::process::id())
        } else {
            self.media.playing_process()
        };
        glow_source(
            self.cfg.enabled("mediaBands"),
            self.cfg.enabled("mediaFollowPlayer"),
            playing,
            process,
            voice.desktop_process(),
        )
    }

    pub(crate) fn set_overlay(&mut self, enabled: bool) {
        self.file_hover.reset();
        if self.panel != "shot" {
            self.open("");
        }
        self.fullscreen = false;
        self.overlay = enabled;
        self.opener = None;
        self.hover.clear();
        self.pointer = (-1., -1.);
        self.samples.command("clear");
        if enabled {
            self.devices.preview = false;
            self.banner("Desktop mode · Ctrl + Alt + Shift + G returns to the window");
        }
    }

    pub(crate) fn toggle_fullscreen(&mut self) {
        if self.overlay {
            self.set_overlay(false);
        } else {
            self.fullscreen = !self.fullscreen;
        }
    }
}

fn initial_index(count: usize, current: Option<usize>, reverse: bool) -> usize {
    if reverse {
        let last = count.saturating_sub(1);
        last.saturating_sub(usize::from(current == Some(last)))
    } else {
        usize::from(count > 1 && current == Some(0))
    }
}

#[test]
fn first_step_skips_the_actual_foreground_even_with_a_stale_list() {
    assert_eq!(initial_index(3, Some(0), false), 1);
    assert_eq!(initial_index(3, Some(1), false), 0);
    assert_eq!(initial_index(3, Some(2), true), 1);
    assert_eq!(initial_index(3, Some(0), true), 2);
    assert_eq!(initial_index(1, Some(0), false), 0);
    assert_eq!(initial_index(0, None, true), 0);
}

fn glow_source(
    analyze: bool,
    follow: bool,
    playing: bool,
    process: Option<u32>,
    discord: Option<u32>,
) -> GlowSource {
    if !analyze {
        GlowSource::Meter
    } else if follow && playing {
        process
            .filter(|pid| Some(*pid) != discord)
            .map_or(GlowSource::Unresolved, GlowSource::Process)
    } else {
        // Without a verified Discord tree, use separated session levels.
        discord.map_or(GlowSource::Meter, GlowSource::ExceptDiscord)
    }
}

#[test]
fn only_a_playing_app_can_replace_the_filtered_glow_source() {
    let desktop = Some(51);
    let route =
        |analyze, follow, playing, process| glow_source(analyze, follow, playing, process, desktop);
    assert_eq!(route(true, true, true, Some(42)), GlowSource::Process(42));
    assert_eq!(
        route(true, true, false, Some(42)),
        GlowSource::ExceptDiscord(51)
    );
    assert_eq!(route(true, true, true, None), GlowSource::Unresolved);
    assert_eq!(route(true, true, true, desktop), GlowSource::Unresolved);
    assert_eq!(
        route(true, false, true, Some(42)),
        GlowSource::ExceptDiscord(51)
    );
    assert_eq!(route(false, true, true, Some(42)), GlowSource::Meter);
    assert_eq!(
        glow_source(true, true, false, None, None),
        GlowSource::Meter
    );
    assert_eq!(
        glow_source(true, true, true, Some(42), None),
        GlowSource::Process(42)
    );
}

impl Host for Desktop {
    fn can_open_setup(&self) -> bool {
        self.overlay
            && !self.quit
            && !self.suspended
            && !self.game
            && !self.review_removal
            && !self.pin_volume
            && !self.widgets.active()
            && self.menu.is_none()
            && self.pressed.is_none()
            && self.edit.is_empty()
            && (self.panel.is_empty()
                || self.panel == "settings"
                    && PAGES.get(self.page) == Some(&"Accounts")
                    && self.query.is_empty())
    }

    fn open_setup(&mut self, page: SetupPage) {
        if !self.can_open_setup() {
            return;
        }
        let account = match page {
            SetupPage::Accounts => None,
            SetupPage::Spotify => Some(Account::Spotify),
            SetupPage::Discord => Some(Account::Discord),
            SetupPage::Gmail => Some(Account::Gmail),
            SetupPage::SkipWelcome => {
                if self.welcome_open && self.panel == "settings" && self.selected_account.is_none()
                {
                    self.open("");
                }
                return;
            }
        };
        self.open_accounts(account);
        if account.is_some() {
            self.pending_focus = Some("accountBack".into());
        }
    }

    fn voice_changed(&mut self) -> bool {
        self.discord.poll()
    }

    fn alert_changed(&mut self) -> bool {
        self.poll_alerts()
    }
    fn observed_windows(&mut self) -> &mut [glass_platform::sources::Window] {
        &mut self.windows
    }

    fn request_windows(&mut self) {
        self.refresh_switcher();
    }

    fn glow_source(&self) -> GlowSource {
        self.playback_glow(self.discord.snapshot())
    }

    fn sample_glow(&mut self, media: bool, discord: bool) -> GlowLevels {
        self.voice_glow_visible = discord;
        let discord = discord && self.discord.snapshot().receiving_speech();
        self.pulse_visible = media || discord;
        let sample = if self.pulse_visible {
            self.media.sample_levels(media)
        } else {
            None
        };
        let now = std::time::Instant::now();
        let update = |pulse: &mut crate::bar::AudioPulse, visible, level| {
            if visible {
                pulse.level(level, now)
            } else {
                *pulse = Default::default();
                None
            }
        };
        GlowLevels {
            media: update(&mut self.media_pulse, media, sample.and_then(|s| s.media)),
            // A different communications endpoint may have no session on the
            // default device. Use the remote speaking event as a soft indicator
            // only then. A measured zero (including mute) remains silent.
            discord: update(
                &mut self.discord_pulse,
                discord,
                sample.and_then(|s| s.discord),
            )
            .or_else(|| (discord && sample.is_some_and(|s| s.discord.is_none())).then_some(0.28)),
        }
    }

    fn overlay(&self) -> Option<Overlay> {
        self.overlay.then(|| Overlay {
            all: self.cfg.multiple_bars(),
        })
    }

    fn windowed(&mut self, reason: &str) {
        self.set_overlay(false);
        self.banner(reason);
    }

    fn warn(&mut self, reason: &str) {
        self.banner(reason);
    }

    fn reveal_edge(&self, display: Option<Display>) -> Option<glass_ui::view::RevealEdges> {
        let hidden = if display == self.display {
            self.hidden
        } else {
            self.should_hide_bar(display)
        };
        (hidden
            && self.cfg.display_bar(display)
            && !self.game_active
            && self.panel.is_empty()
            && !self.widgets.active())
        .then(|| self.bar_edges(display))
    }

    fn set_monitors(&mut self, monitors: Vec<glass_platform::Monitor>) {
        if !self.cfg.set_monitors(monitors) {
            return;
        }
        if self
            .selected_display
            .as_ref()
            .is_some_and(|key| !self.cfg.connected(key))
        {
            self.selected_display = None;
            self.scroll = 0.;
        }
        self.settings_search = Default::default();
        self.actions.clear();
        self.focus = None;
        self.pressed = None;
    }

    fn bind_display(&mut self, display: Option<Display>) {
        self.file_hover.reset();
        self.display = display;
        self.hidden = self.panel.is_empty() && self.should_hide_bar(display);
        self.reveal_origin = None;
        self.tray_hint_dismissed = false;
        self.focus = None;
        self.actions.clear();
        self.hover.clear();
        self.tooltip = None;
        self.pointer = (-1., -1.);
        self.pressed = None;
    }

    fn reset_backdrop(&mut self) {
        self.backdrop_available = true;
    }

    fn editing_widgets(&self) -> bool {
        self.widgets.active()
    }

    fn can_follow_pointer(&self) -> bool {
        self.pressed.is_none()
            && self.menu.is_none()
            && self.panel.is_empty()
            && !self.widgets.active()
            && !self.pin_volume
    }

    fn blur(&mut self) {
        self.mixer_close = None;
        self.opener = None;
        self.focus = None;
        self.pending_focus = None;
        if self.overlay {
            self.menu = None;
            self.volume = false;
            self.pin_volume = false;
            self.tooltip = None;
            if transient_panel(&self.panel) {
                self.open("");
            }
        }
    }

    fn alt_tab_enabled(&self) -> bool {
        // A detected game only changes module visibility. Keep the user's
        // switcher preference throughout the game and after tabbing away.
        self.cfg.enabled("altKey")
            && !self.suspended
            && !self.game
            && self.panel != "shot"
            && self.windows.iter().any(|window| {
                !self.cfg.enabled("switchHere")
                    || self
                        .display
                        .is_none_or(|display| window.display == Some(display.id))
            })
    }

    fn switch(&mut self, reverse: bool, foreground: isize) {
        self.menu = None;
        if self.switching() {
            let count = switcher::count(self);
            if count > 0 {
                let step = if reverse { count - 1 } else { 1 };
                self.selected = (self.selected + step) % count;
            }
        } else {
            self.open("switch");
            let count = switcher::count(self);
            let current = switcher::filtered(self).position(|w| w.id == foreground);
            self.selected = initial_index(count, current, reverse);
        }
        self.scroll = switcher::scroll_to_selected(self);
    }

    fn switch_target(&self) -> Option<&glass_platform::sources::Window> {
        if !self.switching() || self.menu.is_some() || self.pressed.is_some() {
            return None;
        }
        switcher::filtered(self).nth(self.selected)
    }

    fn finish_switch(&mut self, activated: Option<isize>) {
        if let Some(id) = activated {
            self.window_activated(id);
        }
        if self.switching() {
            self.open("");
        }
    }

    fn switching(&self) -> bool {
        self.panel == "switch"
    }

    fn draw_companion(&mut self, v: &mut View, screen: Display) {
        // Only the active surface owns panel placement, editing and pointer state.
        // Draw with the same bar and widget code, without cloning the Desktop.
        let display = self.display.replace(screen);
        // Resolve visibility before taking the active panel out of the layout.
        let hide_peer = self.should_hide_bar(Some(screen));
        let hidden = mem::replace(&mut self.hidden, hide_peer);
        let panel = mem::take(&mut self.panel);
        let bar = mem::take(&mut self.bar);
        let app_scroll = self.app_scroll;
        let layout = self.layout.take();
        let menu = self.menu.take();
        let focus_base = mem::take(&mut self.focus_base);
        let press = self.pressed.take();
        let focus = self.focus.take();
        let size = mem::replace(&mut self.size, (v.width, v.height));
        let light_mode = self.light_mode;
        self.cfg.paint_display(Some(screen));
        self.prepare_view(v);
        self.draw_base(v, Surface::Companion);
        self.replace_icons(v);
        if v.collect_access {
            self.describe_controls(v);
        }
        self.cfg.paint_display(None);
        self.light_mode = light_mode;
        self.size = size;
        self.menu = menu;
        self.focus_base = focus_base;
        self.focus = focus;
        self.pressed = press;
        self.layout = layout;
        self.bar = bar;
        self.app_scroll = app_scroll;
        self.panel = panel;
        self.hidden = hidden;
        self.display = display;
    }
}

fn transient_panel(panel: &str) -> bool {
    matches!(
        panel,
        "switch"
            | "start"
            | "home"
            | "calendar"
            | "player"
            | "hardware"
            | "chatgpt"
            | "discord"
            | "gmail"
            | "quick"
            | "history"
            | "overflow"
    ) || panel.starts_with("quick:")
        || panel.starts_with("widget:")
}

#[test]
fn leaving_glass_closes_bar_panels_but_preserves_work_in_editors() {
    for panel in [
        "start",
        "switch",
        "home",
        "player",
        "hardware",
        "chatgpt",
        "discord",
        "gmail",
        "history",
        "quick",
        "quick:Mixer",
        "widget:cpu",
    ] {
        assert!(transient_panel(panel));
    }
    for editor in ["", "settings", "shot", "clips"] {
        assert!(!transient_panel(editor));
    }
}
