//! Opt-in Gmail unread count and inbox arrival notifications. The application drives poll while a consumer
//! is visible. There is no resident thread, notification relay or message cache.
mod account;
mod history;

use crate::{
    public_web::{GMAIL_INBOX, GOOGLE_CLIENTS, open_account_link},
    service_web::{
        GMAIL_LIMIT, GMAIL_REVOKED, NETWORK, TIMEOUT,
        vault::{GMAIL, GMAIL_ALERTS, commit},
    },
};
use account::{Login, Session, Update};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

type Outcome<T> = Result<T, &'static str>;
const INVALID: &str = "Unexpected Gmail response.";
const SIGN_IN: &str = "Connect Gmail to see the unread count.";
const INTERVAL: Duration = Duration::from_secs(120);
const ALERT_INTERVAL: Duration = Duration::from_secs(30);

pub fn valid_client_id(id: &str) -> bool {
    let Some(key) = id.strip_suffix(".apps.googleusercontent.com") else {
        return false;
    };
    let (project, suffix) = key
        .split_once('-')
        .map_or((key, None), |(p, s)| (p, Some(s)));
    id.len() <= 192
        && !project.is_empty()
        && project.bytes().all(|b| b.is_ascii_digit())
        && suffix.is_none_or(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        })
}

pub fn open_inbox() -> bool {
    open_account_link(GMAIL_INBOX)
}

pub fn open_console() -> bool {
    open_account_link(GOOGLE_CLIENTS)
}

struct Job {
    cancel: Arc<AtomicBool>,
    interactive: bool,
    thread: JoinHandle<Outcome<Update>>,
}

impl Job {
    fn cancel(self) {
        self.cancel.store(true, Ordering::Release);
        self.thread.thread().unpark();
    }
}

#[derive(Default)]
pub struct Gmail {
    client: String,
    session: Option<Session>,
    job: Option<Job>,
    unread: Option<u32>,
    alerts: bool,
    arrivals: u32,
    unseen: bool,
    remembered: bool,
    next: Option<Instant>,
    failures: u8,
    message: &'static str,
}

impl Gmail {
    /// A stored sign-in alone needs no work. Even an expired session can
    /// retain a history cursor and a scheduled retry until the pill pauses.
    pub fn active(&self) -> bool {
        !self.client.is_empty()
            || self.busy()
            || self.session.is_some()
            || self.next.is_some()
            || self.unseen
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn interactive(&self) -> bool {
        self.job.as_ref().is_some_and(|job| job.interactive)
    }

    pub fn connected(&self) -> bool {
        self.session.as_ref().is_some_and(Session::active)
    }

    pub fn remembered(&self) -> bool {
        self.remembered
    }

    pub fn unread(&self) -> Option<u32> {
        self.unread.filter(|_| self.connected())
    }

    /// Drain a completed batch only once, regardless of the number of displays.
    pub fn take_arrivals(&mut self) -> u32 {
        std::mem::take(&mut self.arrivals)
    }

    pub fn unseen(&self) -> bool {
        self.unseen
    }

    pub fn acknowledge(&mut self) {
        self.unseen = false;
    }

    pub fn message(&self) -> &'static str {
        self.message
    }

    /// Only a user action can create a listener or open a browser.
    pub fn connect(&mut self, client_id: &str, alerts: bool) -> Outcome<()> {
        let id = client_id.trim();
        if !valid_client_id(id) {
            return Err("Enter the Google Desktop app client ID.");
        }
        if self.busy() {
            return Err("A Gmail request is still finishing.");
        }
        if self.remembered || self.connected() {
            return Err("Disconnect Gmail before signing in again.");
        }
        let (login, url) = Login::prepare(id, alerts)?;
        self.alerts = alerts;
        self.start(id.to_owned(), Some(login))?;
        if !open_account_link(&url) {
            self.cancel();
            return Err("Could not open the Google sign-in page.");
        }
        self.message = "Check the requested access in your Google sign-in window.";
        Ok(())
    }

    fn start(&mut self, client: String, login: Option<Login>) -> Outcome<()> {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let current = self.session.clone();
        let alerts = self.alerts;
        let interactive = login.is_some();
        let id = client.clone();
        let thread = thread::Builder::new()
            .name("gmail".into())
            .spawn(move || account::check(&id, login, current, alerts, &flag))
            .map_err(|_| "Could not start the Gmail worker.")?;
        self.client = client;
        self.next = None;
        self.job = Some(Job {
            cancel,
            interactive,
            thread,
        });
        Ok(())
    }

    pub fn resume(&mut self, client_id: &str, alerts: bool) {
        // Resume only an uninitialised or paused client. A permanent error
        // stays idle until a manual retry, regardless of frame rate.
        if self.active() || !valid_client_id(client_id) {
            return;
        }
        self.alerts = alerts;
        self.client = client_id.to_owned();
        self.remembered = true;
        if let Err(error) = self.refresh() {
            self.failure(error);
        }
    }

    pub fn refresh(&mut self) -> Outcome<()> {
        if self.busy() {
            return Err("A Gmail request is still finishing.");
        }
        if self.client.is_empty() || (!self.connected() && !self.remembered) {
            return Err(SIGN_IN);
        }
        self.start(self.client.clone(), None)?;
        self.message = "Checking Gmail…";
        Ok(())
    }

    /// Only signal a pill or account change. Open panels track busy state
    /// separately so routine background checks do not redraw the desktop.
    pub fn poll(&mut self) -> bool {
        if let Some(job) = self.job.take_if(|job| job.thread.is_finished()) {
            let result = job.thread.join().unwrap_or(Err("Gmail worker stopped."));
            match result {
                Ok(update) => {
                    let changed = self.accept(update);
                    return changed || job.interactive;
                }
                Err(error) if job.interactive => self.message = error,
                Err(error) => self.failure(error),
            }
            return true;
        }
        if !self.busy() && self.next.is_some_and(|time| time <= Instant::now()) {
            let show_loading = self.unread().is_none();
            if let Err(error) = self.refresh() {
                self.failure(error);
                return true;
            }
            return show_loading;
        }
        false
    }

    fn accept(&mut self, update: Update) -> bool {
        let previous = self.unread();
        let link_changed = self.remembered != update.session.remembered;
        self.alerts = update.session.alerts();
        if self.alerts && !update.reset && update.arrivals > 0 {
            self.arrivals = self.arrivals.saturating_add(update.arrivals);
            self.unseen = true;
        }
        self.remembered = update.session.remembered;
        self.session = Some(update.session);
        match update.count {
            Ok(count) => {
                self.unread = Some(count);
                self.failures = 0;
                let interval = if self.alerts {
                    ALERT_INTERVAL
                } else {
                    INTERVAL
                };
                self.next = Some(Instant::now() + interval);
                self.message = if update.reset {
                    "Gmail history reset. Earlier alerts may be missing."
                } else if self.alerts && self.remembered {
                    "New email alerts on. Checking every 30 seconds."
                } else if self.remembered {
                    "Connected to Gmail."
                } else {
                    "Connected for this session only."
                };
            }
            Err(error) => self.failure(error),
        }
        link_changed || self.arrivals > 0 || previous.is_none() || previous != self.unread()
    }

    fn failure(&mut self, error: &'static str) {
        if matches!(error, GMAIL_REVOKED | SIGN_IN) {
            self.remembered = false;
            self.session = None;
            self.arrivals = 0;
            self.unseen = false;
        }
        self.unread = None;
        self.message = error;
        self.next = matches!(error, NETWORK | TIMEOUT | GMAIL_LIMIT).then(|| {
            let wait = INTERVAL * (1 << self.failures.min(4));
            self.failures = self.failures.saturating_add(1);
            Instant::now() + wait
        });
    }

    fn cancel(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel();
        }
    }

    pub fn pause(&mut self) {
        self.cancel();
        self.client.clear();
        self.arrivals = 0;
        self.unseen = false;
        self.alerts = false;
        self.next = None;
        self.session = None;
        self.unread = None;
        self.failures = 0;
        self.message = if self.remembered {
            "Gmail paused."
        } else {
            SIGN_IN
        };
    }

    /// Removal works even if no Gmail pill is visible or the token expired.
    pub fn disconnect(&mut self) -> Outcome<()> {
        self.pause();
        self.remembered = false;
        self.message = "Disconnected.";
        commit(&AtomicBool::new(false), || {
            let labels = GMAIL.clear();
            let alerts = GMAIL_ALERTS.clear();
            labels.and(alerts)
        })
        .inspect_err(|&error| self.message = error)
    }
}

impl Drop for Gmail {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "123456789012-example.apps.googleusercontent.com";

    #[test]
    fn public_id_is_a_single_field_and_invalid_ids_never_start_io() {
        assert!(valid_client_id(ID));
        let mut gmail = Gmail::default();
        for input in [
            "",
            "id",
            ".apps.googleusercontent.com",
            "12-.apps.googleusercontent.com",
            "1&scope=mail.apps.googleusercontent.com",
            "1-user.apps.googleusercontent.com/extra",
            "123\n.apps.googleusercontent.com",
            &"0".repeat(193),
        ] {
            assert!(gmail.connect(input, false).is_err());
            gmail.resume(input, false);
            assert!(!gmail.busy() && !gmail.connected());
        }
        assert_eq!(gmail.refresh(), Err(SIGN_IN));
    }

    #[test]
    fn transient_failures_back_off_and_hidden_pills_stop_work() {
        let mut gmail = Gmail::default();
        gmail.client.push_str(ID);
        gmail.remembered = true;
        gmail.unread = Some(99);
        let before = Instant::now();
        gmail.failure(NETWORK);
        assert!(gmail.next.unwrap() >= before + INTERVAL);
        assert_eq!(gmail.unread, None);
        gmail.failure(GMAIL_LIMIT);
        assert!(gmail.next.unwrap() >= before + INTERVAL * 2);
        gmail.resume(ID, false);
        assert!(!gmail.busy() && !gmail.poll());
        gmail.pause();
        assert!(gmail.remembered() && gmail.next.is_none() && !gmail.poll());
        gmail.client.push_str(ID);
        gmail.failure(crate::service_web::GMAIL_ACCESS);
        gmail.resume(ID, false);
        assert!(gmail.next.is_none() && !gmail.busy());
        gmail.failure(GMAIL_REVOKED);
        assert!(!gmail.remembered() && !gmail.connected());
    }

    #[test]
    fn background_checks_redraw_only_on_a_pill_or_account_change() {
        let mut gmail = Gmail::default();
        let update = |count, arrivals| Update {
            session: Session::synthetic(true),
            count,
            arrivals,
            reset: false,
        };
        assert!(gmail.accept(update(Ok(7), 0)));
        assert!(!gmail.accept(update(Ok(7), 0)));
        assert!(gmail.accept(update(Ok(7), 1)));
        assert_eq!(gmail.take_arrivals(), 1);
        assert!(!gmail.accept(update(Ok(7), 0)));
        assert!(gmail.accept(update(Ok(6), 0)));
        assert!(gmail.accept(update(Err(NETWORK), 0)));
        assert!(gmail.accept(update(Ok(6), 0)));
        let mut temporary = update(Ok(6), 0);
        temporary.session.remembered = false;
        assert!(gmail.accept(temporary));
    }

    #[test]
    fn hidden_failed_accounts_drop_retries_without_losing_saved_sign_in() {
        let mut gmail = Gmail::default();
        assert!(gmail.accept(Update {
            session: Session::synthetic(true),
            count: Ok(0),
            arrivals: 0,
            reset: false,
        }));
        gmail.pause();
        assert!(!gmail.active());
        gmail.failure(NETWORK);
        assert!(gmail.active() && !gmail.connected() && !gmail.busy());
        gmail.pause();
        assert!(!gmail.active() && gmail.remembered());
        gmail.client.push_str(ID);
        gmail.failure(crate::service_web::GMAIL_ACCESS);
        assert!(gmail.active() && gmail.next.is_none());
        gmail.pause();
        assert!(!gmail.active() && gmail.client.is_empty());
    }

    #[test]
    fn alerts_follow_history_even_when_the_unread_total_does_not_rise() {
        let mut gmail = Gmail::default();
        let update = |alerts, arrivals, reset| Update {
            session: Session::synthetic(alerts),
            count: Ok(7),
            arrivals,
            reset,
        };
        gmail.accept(update(false, 5, false));
        assert_eq!(gmail.take_arrivals(), 0);
        let before = Instant::now();
        gmail.accept(update(true, 0, false));
        assert!(!gmail.unseen());
        assert!(gmail.next.unwrap() >= before + ALERT_INTERVAL);
        assert!(gmail.next.unwrap() < before + INTERVAL);
        gmail.accept(update(true, 2, false));
        assert_eq!(gmail.unread(), Some(7));
        assert_eq!(gmail.take_arrivals(), 2);
        assert_eq!(gmail.take_arrivals(), 0);
        assert!(gmail.unseen());
        gmail.acknowledge();
        gmail.accept(update(true, 1, true));
        assert!(!gmail.unseen());
        assert_eq!(gmail.take_arrivals(), 0);
        gmail.accept(update(true, 1, false));
        gmail.pause();
        assert_eq!(gmail.take_arrivals(), 0);
        assert!(!gmail.unseen());
    }

    #[test]
    fn a_late_worker_cannot_reactivate_a_paused_pill() {
        let mut gmail = Gmail::default();
        let cancelled = Arc::new(AtomicBool::new(false));
        gmail.job = Some(Job {
            cancel: cancelled.clone(),
            interactive: true,
            thread: thread::spawn(|| Err("Late response")),
        });
        assert!(gmail.interactive());
        gmail.pause();
        assert!(!gmail.interactive());
        assert!(cancelled.load(Ordering::Acquire));
        assert!(!gmail.poll() && !gmail.busy() && gmail.unread().is_none());
        assert_ne!(gmail.message(), "Late response");
    }
}
