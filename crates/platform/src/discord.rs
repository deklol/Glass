//! Opted-in Discord desktop connection. Credentials and portraits live only in memory.
mod auth;
mod pictures;
mod pipe;
mod presence;
mod roster;
mod session;

pub use presence::Presence;
pub use roster::{Member, Profile, Snapshot};
pub const REDIRECT_URI: &str = "http://127.0.0.1/callback";
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::WindowsAndMessaging::PostThreadMessageW,
};

pub fn valid_application(id: &str) -> bool {
    application_id(id).is_some()
}

fn application_id(id: &str) -> Option<u64> {
    if !(17..=20).contains(&id.len()) || id.starts_with(['0', '+']) {
        return None;
    }
    id.parse().ok()
}
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Debug)]
enum Action {
    Mic,
    Deafen,
    Leave,
    Mute(String),
    Volume(String, u16),
}

#[derive(Default)]
struct Inbox {
    latest: Option<Arc<Snapshot>>,
    notices: VecDeque<String>,
    commands: VecDeque<(String, Action)>,
}

impl Inbox {
    fn replace(&mut self, snapshot: &Arc<Snapshot>) -> bool {
        if !snapshot.in_voice
            || self
                .latest
                .as_ref()
                .is_some_and(|last| last.channel_id != snapshot.channel_id)
        {
            self.commands.clear();
            self.notices.clear();
        }
        self.latest.replace(Arc::clone(snapshot)).is_none()
    }
}

struct Shared {
    application: String,
    ui: u32,
    stop: AtomicBool,
    expanded: AtomicBool,
    inbox: Mutex<Inbox>,
}

impl Shared {
    fn publish(&self, snapshot: &Arc<Snapshot>, notice: Option<String>) {
        let Ok(mut inbox) = self.inbox.lock() else {
            return;
        };
        let wake = inbox.replace(snapshot);
        if let Some(text) = notice {
            if inbox.notices.len() == 12 {
                inbox.notices.pop_front();
            }
            inbox.notices.push_back(text);
        }
        drop(inbox);
        if wake && !self.stop.load(Ordering::Acquire) {
            // SAFETY: Only wakes the originating UI thread. No pointers or RPC data in messages.
            let _ = unsafe {
                PostThreadMessageW(self.ui, crate::window::VOICE_CHANGE, WPARAM(0), LPARAM(0))
            };
        }
    }
}

struct Worker {
    shared: Arc<Shared>,
    handle: thread::JoinHandle<()>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        self.handle.thread().unpark();
    }
}

struct Notice {
    text: String,
    since: Instant,
    hold: std::cell::Cell<Duration>,
}

impl Notice {
    const NORMAL: Duration = Duration::from_millis(2300);

    fn expired(&self, now: Instant, queued: bool) -> bool {
        let hold = if queued {
            Self::NORMAL
        } else {
            self.hold.get()
        };
        now.saturating_duration_since(self.since) >= hold
    }
}

#[derive(Default)]
pub struct Voice {
    current: Arc<Snapshot>,
    worker: Option<Worker>,
    notice: Option<Notice>,
    // Keep the ID even after refused consent so a tick cannot restart the worker.
    linked: Option<u64>,
    // A host wake-up may drain the inbox before Settings consumes the result.
    pending: bool,
}

impl Snapshot {
    pub fn desktop_process(&self) -> Option<u32> {
        self.desktop_pid.filter(|&pid| self.connected && pid != 0)
    }
    pub fn elapsed(&self) -> String {
        duration(self.start.map_or(0, |t| t.elapsed().as_secs()))
    }
}

impl Voice {
    pub fn pending(&self) -> bool {
        self.pending
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.current
    }
    pub fn label(&self) -> &str {
        self.notice.as_ref().map_or("", |n| &n.text)
    }

    /// A long name needs time for the initial pause and one outward pass.
    /// Use the largest requirement across monitors, without extending on every frame.
    pub fn allow_label_scroll(&self, travel_seconds: f32) {
        if let Some(n) = &self.notice
            && travel_seconds > 0.
        {
            let hold = Duration::from_secs_f32((2.4 + travel_seconds).min(12.));
            n.hold.set(n.hold.get().max(hold));
        }
    }

    pub fn poll(&mut self) -> bool {
        let Some(worker) = &self.worker else {
            return false;
        };
        // Check first so finishing between the inbox read and this tick's end
        // cannot discard a final consent error published by the worker.
        let finished = worker.handle.is_finished();
        let mut changed = false;
        if let Ok(mut inbox) = worker.shared.inbox.lock() {
            if let Some(next) = inbox.latest.take() {
                if next.channel_id != self.current.channel_id || !next.in_voice {
                    self.notice = None;
                }
                self.current = next;
                changed = true;
            }
            let now = Instant::now();
            if self
                .notice
                .as_ref()
                .is_none_or(|n| n.expired(now, !inbox.notices.is_empty()))
            {
                changed |= self.notice.is_some() || !inbox.notices.is_empty();
                self.notice = inbox.notices.pop_front().map(|text| Notice {
                    text,
                    since: now,
                    hold: Notice::NORMAL.into(),
                });
            }
        }
        if finished {
            self.worker = None;
            if self.current.connecting || self.current.connected {
                self.current = Arc::new(Snapshot::status(
                    "Connection stopped. Reconnect to Discord.",
                ));
            }
            changed = true;
        }
        changed
    }

    pub fn sync(&mut self, enabled: bool, expanded: bool, application: &str) -> bool {
        let requested = enabled.then(|| application_id(application)).flatten();
        if self.linked != requested {
            // An ID edited during consent cannot inherit that request.
            if requested.is_some() && !self.pending {
                self.start(application, false);
            } else {
                *self = Self::default()
            }
            return true;
        }
        if let Some(w) = &self.worker {
            w.shared.expanded.store(expanded, Ordering::Relaxed);
        }
        let changed = self.poll();
        if self.pending && !self.current.connecting {
            self.pending = false;
            return true;
        }
        changed
    }

    pub fn connect(&mut self, application: &str) -> Result<()> {
        let Some(id) = application_id(application) else {
            return Err("Enter the Discord application ID in Settings first.");
        };
        if self.linked != Some(id) || (!self.current.connecting && !self.pending) {
            self.start(application, true);
            if self.worker.is_none() {
                return Err(self.current.status);
            }
        }
        Ok(())
    }

    fn start(&mut self, application: &str, interactive: bool) {
        self.worker = None;
        self.linked = application_id(application);
        self.pending = false;
        self.notice = None;
        self.current = Arc::new(Snapshot {
            connecting: true,
            status: "Connecting to Discord…",
            ..Default::default()
        });
        let shared = Arc::new(Shared {
            application: application.into(),
            // SAFETY: This is called only by the desktop event loop.
            ui: unsafe { GetCurrentThreadId() },
            stop: AtomicBool::new(false),
            expanded: AtomicBool::new(false),
            inbox: Mutex::default(),
        });
        let state = Arc::clone(&shared);
        match thread::Builder::new()
            .name("Glass Discord".into())
            .spawn(move || session::run(&state, interactive))
        {
            Ok(handle) => {
                self.worker = Some(Worker { shared, handle });
                self.pending = interactive;
            }
            Err(_) => {
                self.current = Arc::new(Snapshot::status("Could not start Discord connection."));
            }
        }
    }

    pub fn command(&mut self, command: &str) -> Result<()> {
        match command {
            "cancel" if self.pending || self.current.connecting => {
                // Retain the attempted ID so an approved silent retry stays stopped.
                self.worker = None;
                self.pending = false;
                self.notice = None;
                self.current = Arc::new(Snapshot::status("Discord connection cancelled."));
                Ok(())
            }
            "unlink" => {
                *self = Self::default();
                Ok(())
            }
            "mic" => self.send(Action::Mic),
            "deafen" => self.send(Action::Deafen),
            "leave" => self.send(Action::Leave),
            _ if let Some(id) = command.strip_prefix("mute:") => self.send(Action::Mute(id.into())),
            _ => Err("Unavailable Discord action."),
        }
    }

    pub fn step_volume(&mut self, id: &str, delta: i32) -> Result<()> {
        let member = self
            .current
            .members
            .iter()
            .find(|m| m.id == id)
            .ok_or("This person has left.")?;
        self.volume(
            id,
            (i32::from(member.volume).saturating_add(delta)).clamp(0, 200) as u16,
        )
    }

    pub fn volume(&mut self, id: &str, value: u16) -> Result<()> {
        self.send(Action::Volume(id.into(), value.min(200)))
    }

    fn send(&mut self, action: Action) -> Result<()> {
        let unavailable = "Discord voice is disconnected.";
        let state = &self.current;
        let worker = self
            .worker
            .as_ref()
            .filter(|_| state.in_voice)
            .ok_or(unavailable)?;
        let mut inbox = worker.shared.inbox.lock().map_err(|_| unavailable)?;
        if inbox
            .latest
            .as_ref()
            .is_some_and(|next| !next.in_voice || next.channel_id != state.channel_id)
        {
            return Err(unavailable);
        }
        if let Action::Volume(id, _) | Action::Mute(id) = &action
            && !state.members.iter().any(|m| m.id == *id && !m.me)
        {
            return Err("This person has left.");
        }
        if let Action::Volume(id, level) = &action {
            // Coalesce only adjacent drags on the same participant.
            if let Some((channel, Action::Volume(prev, last))) = inbox.commands.back_mut()
                && channel == &state.channel_id
                && id == prev
            {
                *last = *level;
                return Ok(());
            }
        }
        if inbox.commands.len() >= 16 {
            return Err("Discord is busy. Try again.");
        }
        inbox.commands.push_back((state.channel_id.clone(), action));
        Ok(())
    }
}

fn duration(seconds: u64) -> String {
    let minutes = seconds / 60;
    if minutes < 60 {
        format!("{minutes}:{:02}", seconds % 60)
    } else {
        format!("{}:{:02}:{:02}", minutes / 60, minutes % 60, seconds % 60)
    }
}

#[test]
fn interactive_result_survives_an_early_host_poll_and_is_consumed_once() {
    let id = "123456789012345678";
    for connected in [false, true] {
        let mut voice = Voice {
            linked: application_id(id),
            pending: true,
            current: Arc::new(Snapshot {
                connected,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(voice.pending());
        assert!(voice.sync(true, false, id));
        assert!(!voice.pending());
        assert_eq!(voice.snapshot().connected, connected);
        assert!(!voice.sync(true, false, id));
        assert!(voice.command("cancel").is_err());
        assert_eq!(voice.snapshot().connected, connected);
    }
}

#[test]
fn cancellation_stops_retries_and_id_edits_discard_even_a_queued_approval() {
    let id = "123456789012345678";
    let mut voice = Voice {
        linked: application_id(id),
        pending: true,
        current: Arc::new(Snapshot {
            connected: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut edited = Voice {
        linked: voice.linked,
        pending: true,
        current: voice.current.clone(),
        ..Default::default()
    };
    assert!(edited.sync(true, false, "123456789012345679"));
    assert!(!edited.pending() && !edited.snapshot().connected && edited.worker.is_none());
    voice.command("cancel").unwrap();
    assert!(!voice.pending() && !voice.snapshot().connected);
    assert!(!voice.sync(true, false, id));
    assert!(voice.worker.is_none());
    voice.command("unlink").unwrap();
    assert!(voice.linked.is_none());
}

#[test]
fn consent_failure_stays_stopped_until_manual_connect_or_id_change() {
    let id = "123456789012345678";
    let mut voice = Voice {
        linked: application_id(id),
        current: Arc::new(Snapshot::status("Consent refused")),
        ..Default::default()
    };
    assert_ne!(voice.linked, application_id("123456789012345679"));
    assert!(!voice.sync(true, false, id));
    assert!(voice.worker.is_none());
    assert_eq!(voice.snapshot().status, "Consent refused");
    assert!(voice.sync(false, false, id));
    assert!(voice.linked.is_none());
    assert!(!voice.sync(true, false, "invalid"));
}

#[test]
fn reconnect_forgets_controls_and_notifications_before_rejoining_the_same_channel() {
    let mut inbox = Inbox::default();
    let channel = Arc::new(Snapshot {
        connected: true,
        in_voice: true,
        channel_id: "22".into(),
        ..Default::default()
    });
    inbox.replace(&channel);
    inbox.commands.push_back(("22".into(), Action::Leave));
    inbox.notices.push_back("Guest joined".into());
    inbox.replace(&Arc::new(Snapshot::status("Disconnected")));
    inbox.replace(&channel);
    assert!(inbox.commands.is_empty() && inbox.notices.is_empty());
}

#[test]
fn long_labels_receive_reading_time_without_blocking_new_events() {
    let now = Instant::now();
    let voice = Voice {
        notice: Some(Notice {
            text: "Guest left".into(),
            since: now,
            hold: Notice::NORMAL.into(),
        }),
        ..Default::default()
    };
    voice.allow_label_scroll(5.);
    voice.allow_label_scroll(2.);
    let notice = voice.notice.as_ref().unwrap();
    assert!(!notice.expired(now + Duration::from_secs(7), false));
    assert!(notice.expired(now + Duration::from_secs(8), false));
    assert!(notice.expired(now + Duration::from_secs(3), true));
}

#[test]
fn elapsed_carries_hours_without_wrapping_at_midnight() {
    assert_eq!(duration(3599), "59:59");
    assert_eq!(duration(3600), "1:00:00");
    assert_eq!(duration(90061), "25:01:01");
}

#[test]
#[ignore = "requires an authorized local Discord app, contacts only Discord and reads voice state"]
fn connected_desktop_smoke() {
    let mut voice = Voice::default();
    let id = std::env::var("GLASS_DISCORD_CLIENT_ID").expect("test needs a Discord application ID");
    assert!(valid_application(&id));
    voice.start(&id, false);
    let until = Instant::now() + Duration::from_secs(25);
    while Instant::now() < until {
        voice.poll();
        let s = voice.snapshot();
        if s.connected
            && (!s.in_voice
                || s.members
                    .iter()
                    .all(|m| m.hash.is_empty() || m.avatar.is_some()))
        {
            break;
        }
        if voice.worker.is_none() {
            break;
        }
        thread::sleep(Duration::from_millis(80));
    }
    let s = voice.snapshot();
    assert!(s.connected, "Connection failed. {}", s.status);
    let expected = s.members.iter().filter(|m| !m.hash.is_empty()).count();
    let loaded = s.members.iter().filter(|m| m.avatar.is_some()).count();
    println!(
        "Voice channel active {}. Participants {}. Custom portraits {loaded}/{expected}.",
        s.in_voice,
        s.members.len()
    );
    assert!(expected == 0 || loaded > 0);
    voice.command("unlink").unwrap();
    assert!(!voice.snapshot().connected && voice.snapshot().members.is_empty());
}
