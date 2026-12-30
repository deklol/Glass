//! Session-only app names and Windows display logos for generic alerts. No startup access, history scan,
//! notification content, interaction with the source app or Windows dismissal.

use std::{
    cell::OnceCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, TryRecvError, sync_channel},
    },
    time::{Duration, Instant},
};
use windows::{
    ApplicationModel::{AppDisplayInfo, Package},
    Foundation::{Size, TypedEventHandler},
    Storage::Streams::{DataReader, IRandomAccessStreamWithContentType},
    UI::Notifications::{
        Management::{
            UserNotificationListener as Listener, UserNotificationListenerAccessStatus as Access,
        },
        UserNotificationChangedEventArgs, UserNotificationChangedKind,
    },
    Win32::{
        Foundation::{LPARAM, WPARAM},
        System::{
            SystemInformation::GetSystemTimePreciseAsFileTime, Threading::GetCurrentThreadId,
        },
        UI::WindowsAndMessaging::PostThreadMessageW,
    },
};
use windows_future::{AsyncStatus, IAsyncOperation};

const UNAVAILABLE: &str = "Windows notification access is unavailable for this build.";
const DENIED: &str = "Windows did not grant notification access.";
const REVOKED: &str = "Windows notification access ended. Listening stopped.";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    Off,
    Pending,
    Listening,
}

#[derive(Default)]
enum State {
    #[default]
    Off,
    Pending {
        listener: Listener,
        request: IAsyncOperation<Access>,
        started: Instant,
    },
    Listening(Subscription),
}

#[derive(Default)]
pub struct Alerts {
    state: State,
}

impl Alerts {
    pub fn status(&self) -> Status {
        match self.state {
            State::Off => Status::Off,
            State::Pending { .. } => Status::Pending,
            State::Listening(_) => Status::Listening,
        }
    }

    /// Call on the UI apartment only in response to an explicit opt-in.
    pub fn enable(&mut self) -> Result<(), String> {
        if self.status() != Status::Off {
            return Ok(());
        }
        Package::Current()
            .map_err(|_| "Notification access requires a packaged build of Glass.")?;
        let listener = Listener::Current().map_err(|_| UNAVAILABLE)?;
        let request = listener.RequestAccessAsync().map_err(|_| UNAVAILABLE)?;
        self.state = State::Pending {
            listener,
            request,
            started: Instant::now(),
        };
        Ok(())
    }

    pub fn disable(&mut self) {
        if let State::Pending { request, .. } = &self.state {
            let _ = request.Cancel();
        }
        self.state = State::Off;
    }

    /// Retrieve the matching in-memory logo handle once. This is independent
    /// of the displayed name, which can be shared by unrelated applications.
    pub fn take_icon(&mut self) -> Option<Logo> {
        if let State::Listening(subscription) = &mut self.state {
            subscription.icon.take()
        } else {
            None
        }
    }

    pub fn loading_icon(&self) -> bool {
        matches!(&self.state, State::Listening(s) if !s.loading.is_empty())
    }

    /// Never wait for consent or artwork. Pair only the display name with a
    /// fixed generic message. Clear any displayed alerts on access loss.
    pub fn poll(&mut self) -> Result<Option<String>, String> {
        match self.advance() {
            Ok(name) => Ok(name),
            Err(reason) => {
                self.disable();
                Err(reason.into())
            }
        }
    }

    fn advance(&mut self) -> Result<Option<String>, &'static str> {
        match &mut self.state {
            State::Off => Ok(None),
            State::Listening(subscription) => subscription.next(),
            State::Pending {
                listener,
                request,
                started,
            } => {
                if started.elapsed() >= Duration::from_secs(120) {
                    return Err("Notification permission request timed out.");
                }
                match request.Status().map_err(|_| UNAVAILABLE)? {
                    AsyncStatus::Started => return Ok(None),
                    AsyncStatus::Completed => {}
                    _ => return Err(DENIED),
                }
                if request.GetResults().map_err(|_| UNAVAILABLE)? != Access::Allowed {
                    return Err(DENIED);
                }
                self.state = State::Listening(Subscription::start(listener.clone())?);
                Ok(None)
            }
        }
    }
}

impl Drop for Alerts {
    fn drop(&mut self) {
        self.disable();
    }
}

fn allowed(listener: &Listener) -> bool {
    listener.GetAccessStatus().ok() == Some(Access::Allowed)
}

/// Shared only within the UI apartment. The display logo comes directly from
/// Windows app metadata. Glass never opens a path or URI from an alert.
#[derive(Clone, Default)]
pub struct Logo(Rc<OnceCell<Arc<[u8]>>>);

impl Logo {
    pub fn image(&self) -> Option<&Arc<[u8]>> {
        self.0.get()
    }
}

enum Read {
    Opening(IAsyncOperation<IRandomAccessStreamWithContentType>),
    Loading(DataReader, IAsyncOperation<u32>, u32),
}

struct LogoRead {
    started: Instant,
    icon: Logo,
    read: Read,
}

fn logo_size(bytes: u64) -> Option<u32> {
    (1..=32 * 1024).contains(&bytes).then_some(bytes as u32)
}

impl LogoRead {
    fn start(info: &AppDisplayInfo) -> Option<Self> {
        let reference = info
            .GetLogo(Size {
                Width: 42.,
                Height: 42.,
            })
            .ok()?;
        Some(Self {
            started: Instant::now(),
            icon: Logo::default(),
            read: Read::Opening(reference.OpenReadAsync().ok()?),
        })
    }

    // A missing icon should never block or suppress a notification.
    fn pending(&mut self) -> Option<bool> {
        if Rc::strong_count(&self.icon.0) == 1 || self.started.elapsed() >= Duration::from_secs(4) {
            return None;
        }
        if let Read::Opening(open) = &self.read {
            if open.Status().ok()? == AsyncStatus::Started {
                return Some(true);
            }
            let stream = open.GetResults().ok()?;
            let count = logo_size(stream.Size().ok()?)?;
            let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).ok()?).ok()?;
            let job = reader.LoadAsync(count).ok()?;
            self.read = Read::Loading(reader, job, count);
        }
        let Read::Loading(reader, job, count) = &self.read else {
            return None;
        };
        if job.Status().ok()? == AsyncStatus::Started {
            return Some(true);
        }
        if job.GetResults().ok()? != *count {
            return None;
        }
        let mut bytes = crate::files::image_buffer(*count as usize);
        reader.ReadBytes(Arc::get_mut(&mut bytes)?).ok()?;
        self.icon.0.set(bytes).ok()?;
        Some(false)
    }
}

impl Drop for LogoRead {
    fn drop(&mut self) {
        if self.icon.image().is_none() {
            let _ = match &self.read {
                Read::Opening(job) => job.Cancel(),
                Read::Loading(_, job, _) => job.Cancel(),
            };
        }
    }
}

struct Subscription {
    listener: Listener,
    token: i64,
    stopped: Arc<AtomicBool>,
    added: Receiver<u32>,
    seen: Seen,
    icon: Option<Logo>,
    loading: Vec<LogoRead>,
}

fn queue_alert(send: &std::sync::mpsc::SyncSender<u32>, id: u32, wake: impl FnOnce()) {
    // Each wake consumes one ID. If a Windows modal loop swallows a wake,
    // the normal desktop tick still drains the bounded queue.
    if send.try_send(id).is_ok() {
        wake();
    }
}

#[test]
fn only_queued_alerts_wake_the_ui_and_preserve_arrival_order() {
    let (tx, rx) = sync_channel(2);
    let mut wakes = 0;
    for id in [8, 4, 9] {
        queue_alert(&tx, id, || wakes += 1);
    }
    assert_eq!(wakes, 2);
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [8, 4]);
    drop(rx);
    queue_alert(&tx, 1, || panic!("subscription ended"));
}

impl Subscription {
    fn start(listener: Listener) -> Result<Self, &'static str> {
        if !allowed(&listener) {
            return Err(DENIED);
        }
        let (send, added) = sync_channel(32);
        // SAFETY: Grant completion runs on the UI thread. No handle is retained.
        let ui = unsafe { GetCurrentThreadId() };
        let stopped = Arc::new(AtomicBool::new(false));
        let closed = stopped.clone();
        let seen = Seen::new(now());
        // Each grant owns its own queue. A late callback can neither access
        // the UI nor enqueue on a later grant. Only new IDs cross the callback.
        let handler = TypedEventHandler::<Listener, UserNotificationChangedEventArgs>::new(
            move |sender, event| {
                if closed.load(Ordering::Acquire) {
                    return Ok(());
                }
                if !sender.as_ref().is_some_and(allowed) {
                    closed.store(true, Ordering::Release);
                    return Ok(());
                }
                if let Some(event) = event.as_ref()
                    && event.ChangeKind().ok() == Some(UserNotificationChangedKind::Added)
                    && let Ok(id) = event.UserNotificationId()
                {
                    queue_alert(&send, id, || {
                        // SAFETY: Pure wake-up, no content or pointers cross threads.
                        let _ = unsafe {
                            PostThreadMessageW(
                                ui,
                                crate::window::ALERT_CHANGE,
                                WPARAM(0),
                                LPARAM(0),
                            )
                        };
                    });
                }
                Ok(())
            },
        );
        let token = listener
            .NotificationChanged(&handler)
            .map_err(|_| UNAVAILABLE)?;
        Ok(Self {
            listener,
            token,
            stopped,
            added,
            seen,
            icon: None,
            loading: Vec::new(),
        })
    }

    fn check(&self) -> Result<(), &'static str> {
        if self.stopped.load(Ordering::Acquire) || !allowed(&self.listener) {
            return Err(REVOKED);
        }
        Ok(())
    }

    fn next(&mut self) -> Result<Option<String>, &'static str> {
        self.check()?;
        self.icon = None;
        self.loading.retain_mut(|logo| logo.pending() == Some(true));
        let id = match self.added.try_recv() {
            Ok(id) => id,
            Err(TryRecvError::Empty) => return Ok(None),
            Err(TryRecvError::Disconnected) => return Err(REVOKED),
        };
        // The notification can already have been dismissed. An ID by itself
        // never proves identity, age or current permission.
        let label = self.listener.GetNotification(id).ok().and_then(|item| {
            if item.Id().ok()? != id
                || !self
                    .seen
                    .accept(id, item.CreationTime().ok()?.UniversalTime, now())
            {
                return None;
            }
            let info = item.AppInfo().ok()?.DisplayInfo().ok()?;
            let name = display_name(&info.DisplayName().ok()?.to_string_lossy())?;
            if self.loading.len() < 4
                && let Some(read) = LogoRead::start(&info)
            {
                self.icon = Some(read.icon.clone());
                self.loading.push(read);
            }
            Some(name)
        });
        self.check()?;
        Ok(label)
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        let _ = self.listener.RemoveNotificationChanged(self.token);
    }
}

fn now() -> i64 {
    // SAFETY: Windows returns a value in the same 100 ns UTC units and epoch
    // as UserNotification.CreationTime, without retaining any caller data.
    let stamp = unsafe { GetSystemTimePreciseAsFileTime() };
    (i64::from(stamp.dwHighDateTime) << 32) | i64::from(stamp.dwLowDateTime)
}

struct Seen {
    floor: i64,
    recent: BTreeSet<(i64, u32)>,
}

impl Seen {
    fn new(start: i64) -> Self {
        Self {
            floor: start,
            recent: BTreeSet::new(),
        }
    }

    fn accept(&mut self, id: u32, created: i64, current: i64) -> bool {
        if created <= self.floor || created > current || !self.recent.insert((created, id)) {
            return false;
        }
        // Advance the time boundary when evicting IDs. A delayed duplicate
        // must not look new, but Windows can reuse an ID for a later alert.
        if self.recent.len() > 128
            && let Some((oldest, _)) = self.recent.pop_first()
        {
            self.floor = oldest;
        }
        true
    }
}

fn display_name(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().any(|c| c.is_control() ||
        matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        return None;
    }
    Some(name.chars().take(60).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logo_budget_is_bounded_and_distinct_per_notification() {
        assert_eq!(logo_size(0), None);
        assert_eq!(logo_size(32 * 1024), Some(32 * 1024));
        assert_eq!(logo_size(32 * 1024 + 1), None);
        assert_eq!(logo_size(u64::MAX), None);
        let a = Logo::default();
        let other = Logo::default();
        let handle = a.clone();
        a.0.set(Arc::from([1, 2, 3])).unwrap();
        assert_eq!(**handle.image().unwrap(), [1, 2, 3]);
        assert!(other.image().is_none());
    }

    #[test]
    fn default_and_repeated_disables_are_inert() {
        let mut alerts = Alerts::default();
        assert_eq!(alerts.status(), Status::Off);
        alerts.disable();
        alerts.disable();
        assert_eq!(alerts.poll(), Ok(None));
    }

    #[test]
    fn ignore_existing_duplicate_and_future_items_but_allow_id_reuse() {
        let mut seen = Seen::new(100);
        assert!(!seen.accept(9, 99, 110));
        assert!(!seen.accept(9, 100, 110));
        assert!(!seen.accept(9, 111, 110));
        assert!(seen.accept(9, 105, 110));
        assert!(seen.accept(8, 105, 110));
        assert!(seen.accept(7, 101, 110));
        assert!(!seen.accept(9, 105, 110));
        assert!(seen.accept(9, 106, 110));
        assert!(!Seen::new(111).accept(9, 106, 112));
    }

    #[test]
    fn eviction_cannot_replay_an_old_alert() {
        let mut seen = Seen::new(1);
        for t in 2..=250 {
            assert!(seen.accept(3, t, 250));
        }
        assert_eq!(seen.recent.len(), 128);
        assert!(!seen.accept(3, 2, 251));
    }

    #[test]
    fn only_a_short_single_line_application_label_is_returned() {
        assert_eq!(display_name("  Player  ").as_deref(), Some("Player"));
        assert_eq!(display_name(&"é".repeat(100)).unwrap().chars().count(), 60);
        for name in [" ", "one\ntwo", "a\u{202e}b", "a\u{2066}b", "x\0y"] {
            assert!(display_name(name).is_none());
        }
    }
}
