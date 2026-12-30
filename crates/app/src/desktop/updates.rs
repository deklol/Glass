use super::{Desktop, Duration, Instant};
use glass_platform::updates::{self, Request, Status};

const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

impl Desktop {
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
        self.updates.start(request);
        self.next_update = Instant::now() + INTERVAL;
    }

    // Use the existing one-second clock. No resident service, periodic disk reads
    // or network checks when manual mode is selected.
    pub(super) fn poll_update(&mut self, now: Instant) -> bool {
        if self.updates.poll() {
            match self.updates.status() {
                // Setup owns the exit request after the user confirms uninstall.
                Status::SetupOpened => self.banner("Review your options in Glass Setup."),
                Status::SetupUnavailable => {
                    self.banner("Setup could not open. Glass is still running.");
                    if self.panel == "settings" {
                        self.review_removal = true;
                        self.block_click = Some(now + Duration::from_millis(350));
                    }
                }
                Status::Staged(version) | Status::ReviewRequired(version) => {
                    self.banner(format!("Glass {version} verified. See Settings → About."))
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
            || mode == "Download" && now < self.next_update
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
        ("Download" | "Install when idle", _) if due => Some(Request::Stage),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
