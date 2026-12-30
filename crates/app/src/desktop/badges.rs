//! Explorer accessibility calls can block. Keep them off both the UI thread
//! and the window sampler and never build a backlog of old task lists.
use super::{Arc, Duration, Instant, Mutex, SyncSender, Window, sync_channel, thread};
use glass_platform::guardian::tray::{TaskButtonStatus, task_button_statuses};

#[derive(Default)]
pub(super) struct Reader {
    worker: Option<SyncSender<(Instant, Vec<Window>)>>,
    next: Option<Instant>,
}

type Reply = Option<(Instant, Vec<TaskButtonStatus>)>;

#[derive(Default)]
pub(super) struct Results(Mutex<Reply>);

const PERIOD: Duration = Duration::from_secs(2);
const MAX_AGE: Duration = Duration::from_secs(6);

impl Reader {
    pub fn sample(&mut self, enabled: bool, windows: &[Window], results: &Arc<Results>) {
        if !enabled || windows.is_empty() {
            *self = Self::default();
            return;
        }
        let now = Instant::now();
        if self.next.is_some_and(|next| now < next) {
            return;
        }
        self.next = Some(now + PERIOD);
        if self.worker.is_none() {
            let (tx, rx) = sync_channel::<(Instant, Vec<Window>)>(1);
            let output = Arc::clone(results);
            let worker = thread::Builder::new()
                .name("Glass app indicators".into())
                .spawn(move || {
                    while let Ok((start, snapshot)) = rx.recv() {
                        if start.elapsed() >= PERIOD {
                            continue;
                        }
                        let rows = task_button_statuses(&snapshot);
                        let mut slot = output.0.lock().unwrap_or_else(|e| e.into_inner());
                        if slot.as_ref().is_none_or(|(at, _)| *at < start) {
                            *slot = Some((start, rows));
                        }
                    }
                });
            if worker.is_err() {
                glass_platform::diagnostics::record("badges.worker_failed", 0);
                return;
            }
            self.worker = Some(tx);
        }
        if let Some(tx) = &self.worker
            && let Err(std::sync::mpsc::TrySendError::Disconnected(_)) =
                tx.try_send((now, windows.to_vec()))
        {
            self.worker = None;
        }
    }
}

#[derive(Default)]
pub(crate) struct Badges {
    rows: Vec<TaskButtonStatus>,
    expires: Option<Instant>,
    stopped: Option<Instant>,
}

impl Badges {
    pub(super) fn poll(&mut self, enabled: bool, results: &Results, now: Instant) -> bool {
        let incoming = results.0.try_lock().ok().and_then(|mut reply| reply.take());
        if enabled
            && let Some((at, rows)) = incoming
            && now < at + MAX_AGE
            && self.stopped.is_none_or(|end| at > end)
        {
            self.expires = Some(at + MAX_AGE);
            if self.rows != rows {
                self.rows = rows;
                return true;
            }
        }
        if !enabled || self.expires.is_some_and(|end| end <= now) {
            let changed = !self.rows.is_empty();
            *self = Self {
                stopped: Some(now),
                ..Default::default()
            };
            return changed;
        }
        false
    }

    pub(crate) fn get(&self, window: &Window) -> Option<&TaskButtonStatus> {
        self.rows
            .iter()
            .find(|row| row.window_id == window.id && row.identity == window.preview_identity())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "offscreen pinned launcher with synthetic taskbar notifications"]
    fn pinned_launcher_updates_and_clears_the_same_badge() {
        use crate::desktop::{Application, Desktop, Settings, View};
        use glass_ui::view::Paint;
        let mut d = Desktop::new();
        d.cfg = Settings::default();
        d.overlay = true;
        let w = Window::fixture();
        d.windows = vec![w.clone()];
        d.pins.bar = vec![w.app.clone()];
        d.pins.hidden.clear();
        let results = Results::default();
        let key = format!("launcher:{}", w.id);
        for count in [Some(4), Some(19), None] {
            let rows = count
                .map(|n| TaskButtonStatus {
                    window_id: w.id,
                    identity: w.preview_identity(),
                    badge: Some(n),
                    progress: None,
                })
                .into_iter()
                .collect();
            let now = Instant::now();
            *results.0.lock().unwrap() = Some((now, rows));
            assert!(d.badges.poll(true, &results, now));
            let mut v = View::new(1920., 1080., d.pointer, true);
            d.draw(&mut v);
            let layer = v.layers.iter().find(|l| l.key == key).unwrap();
            let numbers: Vec<_> = layer
                .items
                .iter()
                .filter_map(|item| match &item.paint {
                    Paint::BadgeText { value, .. } => value.parse::<u32>().ok(),
                    _ => None,
                })
                .collect();
            assert_eq!(numbers, count.as_slice());
        }
    }

    #[test]
    fn badges_expire_on_stalls_and_ignore_reused_handles() {
        let w = Window::fixture();
        let now = Instant::now();
        let results = Results::default();
        let reply = |at, identity| {
            *results.0.lock().unwrap() = Some((
                at,
                vec![TaskButtonStatus {
                    window_id: w.id,
                    identity,
                    badge: Some(42),
                    progress: Some(64),
                }],
            ))
        };
        let mut badges = Badges::default();
        reply(now, w.preview_identity());
        assert!(badges.poll(true, &results, now));
        assert_eq!(badges.get(&w).unwrap().badge, Some(42));
        reply(now, w.preview_identity());
        assert!(!badges.poll(true, &results, now));
        assert!(badges.poll(true, &results, now + MAX_AGE));
        assert!(badges.get(&w).is_none());
        let now = now + MAX_AGE + PERIOD;
        reply(now, w.preview_identity() + 1);
        assert!(badges.poll(true, &results, now));
        assert!(badges.get(&w).is_none());
        reply(now, w.preview_identity());
        assert!(badges.poll(false, &results, now));
        reply(now, w.preview_identity());
        assert!(!badges.poll(true, &results, now));
        assert!(badges.get(&w).is_none());
        reply(now + PERIOD, w.preview_identity());
        assert!(badges.poll(true, &results, now + PERIOD));
    }
}
