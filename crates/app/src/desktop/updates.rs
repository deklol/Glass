use super::{Desktop, Duration, Instant};
use glass_platform::updates::{self, Request, Status, Version};

const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Default)]
pub(super) enum Prompt {
    #[default]
    Inactive,
    Offered {
        version: Version,
        until: Option<Instant>,
    },
    Installing(Version),
}

fn offered_version(status: Status) -> Option<Version> {
    match status {
        Status::Available(version) | Status::Staged(version) | Status::ReviewRequired(version) => {
            Some(version)
        }
        _ => None,
    }
}

impl Prompt {
    fn offer(status: Status, enabled: bool) -> Self {
        match offered_version(status) {
            Some(version) if enabled => Self::Offered {
                version,
                until: None,
            },
            _ => Self::Inactive,
        }
    }

    // Installation consent is for exactly the version displayed on the button.
    fn install(self, status: Status, selected: &str, now: Instant) -> Option<Request> {
        let Self::Offered {
            version,
            until: Some(end),
        } = self
        else {
            return None;
        };
        if now >= end
            || offered_version(status) != Some(version)
            || Version::parse(selected) != Some(version)
        {
            return None;
        }
        match status {
            Status::Available(_) => Some(Request::Stage),
            Status::Staged(_) => Some(Request::Apply {
                version,
                idle: false,
            }),
            Status::ReviewRequired(_) => Some(Request::Review(version)),
            _ => None,
        }
    }

    fn verified(&self, status: Status) -> Option<Request> {
        let Self::Installing(version) = self else {
            return None;
        };
        match status {
            Status::Staged(found) if found == *version => Some(Request::Apply {
                version: found,
                idle: false,
            }),
            Status::ReviewRequired(found) if found == *version => Some(Request::Review(found)),
            _ => None,
        }
    }
}

impl Desktop {
    pub(super) fn draw_update_prompt(&mut self, v: &mut glass_ui::view::View) {
        let Prompt::Offered { version, until } = &mut self.update_prompt else {
            return;
        };
        let status = self.updates.status();
        if offered_version(status) != Some(*version) || !self.cfg.enabled("updateAlerts") {
            self.update_prompt = Prompt::Inactive;
            return;
        }
        if v.fullscreen_client
            || self.game_active
            || self.fullscreen
            || !self.panel.is_empty()
            || self.menu.is_some()
            || self.tooltip.is_some()
            || self.shot.is_some()
            || self.notice.is_some()
        {
            return;
        }
        let now = Instant::now();
        let end = until.get_or_insert_with(|| now + Duration::from_secs(30));
        if self.hover.starts_with("installNotice:")
            || matches!(self.hover.as_str(), "muteUpdates" | "dismissUpdate")
        {
            *end = now + Duration::from_secs(30);
        }
        if now >= *end {
            self.update_prompt = Prompt::Inactive;
            return;
        }
        crate::panels::update_prompt::draw(self, v, status);
    }

    pub(crate) fn handle_update_prompt(&mut self, key: &str, arg: &str) {
        if !matches!(self.update_prompt, Prompt::Offered { until: Some(_), .. }) {
            return;
        }
        let prompt = std::mem::take(&mut self.update_prompt);
        if key == "muteUpdates" {
            if self.cfg.enabled("updateAlerts") {
                self.cfg.toggle("updateAlerts");
                self.changed = true;
                self.banner("Update alerts off. Turn them on in Settings → About.");
            }
        } else if key == "installNotice"
            && self.overlay
            && glass_platform::guardian::installed_desktop()
        {
            let status = self.updates.status();
            let Some(request) = prompt.install(status, arg, Instant::now()) else {
                self.banner("Update changed. Check again in Settings → About.");
                return;
            };
            if let Some(version) = offered_version(status) {
                self.update_prompt = Prompt::Installing(version);
                if request == Request::Stage {
                    self.banner(format!("Downloading and verifying Glass {version}…"));
                }
                self.start_notice_request(request);
            }
            self.next_update = Instant::now() + INTERVAL;
        }
    }

    fn start_notice_request(&mut self, request: Request) {
        self.updates.start(request);
        if let Status::Error(reason) = self.updates.status() {
            self.update_prompt = Prompt::Inactive;
            self.banner(reason);
        }
    }

    pub(crate) fn request_update(&mut self, key: &str) {
        if !self.overlay || glass_platform::packaged() != Some(true) {
            return;
        }
        let request = match (key, self.updates.status()) {
            (_, Status::Pending(_)) => return,
            ("checkUpdate", _) => Request::Check,
            ("stageUpdate", Status::Available(_)) => Request::Stage,
            ("reviewUpdate", Status::ReviewRequired(version)) => Request::Review(version),
            ("applyUpdate", Status::Staged(version)) => Request::Apply {
                version,
                idle: false,
            },
            _ => return,
        };
        self.update_prompt = Prompt::Inactive;
        self.updates.start(request);
        self.next_update = Instant::now() + INTERVAL;
    }

    // Use the existing one-second clock. No resident service, periodic disk reads
    // or network checks when manual mode is selected.
    pub(super) fn poll_update(&mut self, now: Instant) -> bool {
        if self.updates.poll() {
            let status = self.updates.status();
            let previous = std::mem::take(&mut self.update_prompt);
            let installing = matches!(previous, Prompt::Installing(_));
            if let Some(request) = previous.verified(status) {
                self.update_prompt = previous;
                self.start_notice_request(request);
                return true;
            }
            self.update_prompt = Prompt::offer(status, self.cfg.enabled("updateAlerts"));
            match status {
                // Setup owns the exit request after the user confirms uninstall.
                Status::SetupOpened => self.banner("Review your options in Glass Setup."),
                Status::SetupUnavailable => {
                    self.banner("Setup could not open. Glass is still running.");
                    if self.panel == "settings" {
                        self.review_removal = true;
                        self.block_click = Some(now + Duration::from_millis(350));
                    }
                }
                Status::Error(reason) if installing => self.banner(reason),
                Status::Current if installing => self.banner("Glass is already up to date."),
                Status::Staged(_) | Status::ReviewRequired(_) if installing => {
                    self.banner("The release changed. Check again in Settings → About.");
                }
                _ => {}
            }
            return true;
        }
        let status = self.updates.status();
        if !self.writable
            || self.suspended
            || self.game_active
            || self.game
            || self.quit
            || matches!(status, Status::Pending(_))
            || now < self.next_update && !matches!(status, Status::Staged(_))
        {
            return false;
        }
        let mode = self.cfg.text("updatePolicy");
        if mode == "Manual"
            || mode != "Install when idle" && now < self.next_update
            || !glass_platform::guardian::installed_desktop()
        {
            return false;
        }
        let ready = || {
            self.panel.is_empty()
                && self.menu.is_none()
                && self.edit.is_empty()
                && !self.home.has_timer()
                && !self.changed
                && !self.local.active()
                && !self.track.as_ref().is_some_and(|t| t.playing)
                && !self.discord.snapshot().in_voice
                && !self.close_requests.pending()
                && !self.program_requests.pending()
                && !self.widgets.news_busy()
                && !self.player.spotify.busy()
                && !self.gmail.busy()
                && self.shot.is_none()
                && updates::idle()
        };
        let Some(request) = scheduled(mode, status, now >= self.next_update, ready) else {
            return false;
        };
        self.next_update = now + INTERVAL;
        self.updates.start(request);
        true
    }
}

fn scheduled(
    mode: &str,
    status: Status,
    due: bool,
    ready: impl FnOnce() -> bool,
) -> Option<Request> {
    match (mode, status) {
        (_, Status::Pending(_) | Status::Applied(_)) => None,
        ("Install when idle", Status::Staged(version)) if ready() => Some(Request::Apply {
            version,
            idle: true,
        }),
        ("Notify", _) if due => Some(Request::Check),
        ("Download" | "Install when idle", _) if due => Some(Request::Stage),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notify_checks_only_and_consent_cannot_cross_versions() {
        let v = Version::parse("2.1.7").unwrap();
        let other = Version::parse("2.1.8").unwrap();
        let now = Instant::now();
        assert_eq!(
            scheduled("Notify", Status::Ready, true, || panic!()),
            Some(Request::Check)
        );
        assert_eq!(scheduled("Notify", Status::Ready, false, || panic!()), None);
        assert_eq!(
            scheduled("Notify", Status::Staged(v), false, || panic!()),
            None
        );
        let prompt = || Prompt::Offered {
            version: v,
            until: Some(now + Duration::from_secs(1)),
        };
        assert_eq!(
            prompt().install(Status::Available(v), "2.1.7", now),
            Some(Request::Stage)
        );
        assert_eq!(prompt().install(Status::Available(v), "2.1.8", now), None);
        assert_eq!(
            prompt().install(Status::Available(other), "2.1.7", now),
            None
        );
        assert_eq!(
            prompt().install(Status::Staged(v), "2.1.7", now + INTERVAL),
            None
        );
        assert_eq!(
            Prompt::Installing(v).verified(Status::Staged(v)),
            Some(Request::Apply {
                version: v,
                idle: false
            })
        );
        assert_eq!(
            Prompt::Installing(v).verified(Status::ReviewRequired(v)),
            Some(Request::Review(v))
        );
        assert_eq!(Prompt::Installing(v).verified(Status::Staged(other)), None);
        assert_eq!(
            Prompt::Installing(v).verified(Status::Error("offline")),
            None
        );
        assert_eq!(prompt().verified(Status::Staged(v)), None);
    }

    #[test]
    fn mute_is_persistent_in_settings_but_dismiss_is_only_for_this_prompt() {
        let mut d = Desktop::new();
        d.cfg = Default::default();
        let version = Version::parse("2.1.7").unwrap();
        let visible = || Prompt::Offered {
            version,
            until: Some(Instant::now() + INTERVAL),
        };
        d.update_prompt = visible();
        d.command("dismissUpdate");
        assert!(d.cfg.enabled("updateAlerts"));
        assert!(matches!(d.update_prompt, Prompt::Inactive));
        d.update_prompt = visible();
        d.command("muteUpdates");
        assert!(!d.cfg.enabled("updateAlerts") && d.changed);
        assert!(matches!(
            Prompt::offer(Status::Available(version), d.cfg.enabled("updateAlerts")),
            Prompt::Inactive
        ));
        d.command("toggle:updateAlerts");
        assert!(d.cfg.enabled("updateAlerts"));
        assert_eq!(d.cfg.text("updatePolicy"), "Notify");
        assert!(matches!(
            Prompt::offer(Status::Available(version), true),
            Prompt::Offered { until: None, .. }
        ));
    }

    #[test]
    fn automatic_download_never_implies_permission_to_restart() {
        let version = updates::Version::parse("2.1.7").unwrap();
        let staged = Status::Staged(version);
        let review = Status::ReviewRequired(version);
        assert_eq!(
            scheduled("Install when idle", review, false, || panic!()),
            None
        );
        assert_eq!(
            scheduled("Install when idle", review, true, || panic!()),
            Some(Request::Stage)
        );
        assert_eq!(scheduled("Manual", staged, true, || panic!()), None);
        assert_eq!(scheduled("Download", staged, false, || panic!()), None);
        assert_eq!(
            scheduled("Install when idle", staged, false, || false),
            None
        );
        assert_eq!(
            scheduled("Install when idle", staged, false, || true),
            Some(Request::Apply {
                version,
                idle: true
            })
        );
        assert_eq!(
            scheduled("Manual", Status::Current, true, || panic!()),
            None
        );
        assert_eq!(
            scheduled("Download", Status::Ready, true, || panic!()),
            Some(Request::Stage)
        );
        assert_eq!(
            scheduled(
                "Install when idle",
                Status::Pending(Request::Stage),
                true,
                || panic!()
            ),
            None
        );
        assert_eq!(
            scheduled(
                "Install when idle",
                Status::Error("offline"),
                false,
                || panic!()
            ),
            None
        );
    }
}
