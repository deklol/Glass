//! Codex activity. Hooks carry turn IDs and status only. Titles and limits
//! come from a separate, rate-limited read through the installed Codex CLI.
use glass_platform::{
    codex::{
        self, Limit, Scope, Snapshot, Thread,
        bridge::{Event, Inbox, Kind},
    },
    sources::{at_local_time, local_time},
};
use glass_ui::view::{Rect, View, wrap};
use std::{
    collections::VecDeque,
    sync::mpsc::{Receiver, TryRecvError, sync_channel},
    thread,
    time::{Duration, Instant},
};

const TITLE_LIMIT: f32 = 119.;
pub(crate) const SIZE: (f32, f32) = (464., 584.);
const CACHE: Duration = Duration::from_secs(20);
const LOOKUP_DELAY: Duration = Duration::from_secs(60);
const HISTORY: usize = 32;
const REFRESH: &str = "chatgpt:refresh";
type Response = Result<Snapshot, &'static str>;
type Pending = (Receiver<Response>, codex::SnapshotRequest, Scope);

struct Turn {
    event: Event,
    received: Instant,
    current: bool,
}

#[derive(Default)]
struct ReceiverState {
    inbox: Inbox,
    early: VecDeque<(Event, Instant)>,
}

impl ReceiverState {
    // A prompt can arrive just before process discovery. Keep that short
    // startup window without replaying CLI events from hours before.
    fn poll(&mut self, now: Instant, running: bool) -> Option<Event> {
        while self
            .early
            .front()
            .is_some_and(|(_, at)| now.duration_since(*at).as_secs() >= 5)
        {
            self.early.pop_front();
        }
        if running {
            return self
                .early
                .pop_front()
                .map(|(event, _)| event)
                .or_else(|| self.inbox.poll());
        }
        for _ in 0..16 {
            let Some(event) = self.inbox.poll() else {
                break;
            };
            if self.early.len() == 16 {
                self.early.pop_front();
            }
            self.early.push_back((event, now));
        }
        None
    }
}

fn status_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Start => "Working",
        Kind::Stop => "Replied",
        Kind::Interrupt => "Interrupted",
    }
}

// Keep superseded and expired IDs in the same bounded queue so an async
// delivery cannot restart an already completed turn.
#[derive(Default)]
struct Activity(VecDeque<Turn>);

impl Activity {
    fn record(&mut self, event: Event, now: Instant) -> bool {
        let same_session = |t: &Turn| t.event.session_id == event.session_id;
        let matching = self
            .0
            .iter()
            .position(|t| same_session(t) && t.event.turn_id == event.turn_id);
        let mut current = true;
        if let Some(i) = matching {
            let previous = &self.0[i];
            if !previous.current || previous.event.kind != Kind::Start || event.kind == Kind::Start
            {
                return false;
            }
            self.0.remove(i);
        } else if let Some(previous) = self
            .0
            .iter_mut()
            .rev()
            .find(|t| t.current && same_session(t))
        {
            // Only UUIDv7 carries a chronological millisecond prefix. A stop
            // for an unrelated turn must never finish the one on screen.
            let old = &previous.event.turn_id;
            let new = &event.turn_id;
            let older = old.as_bytes().get(14) == Some(&b'7')
                && new.as_bytes().get(14) == Some(&b'7')
                && new.as_bytes()[..13] < old.as_bytes()[..13];
            current = event.kind == Kind::Start && !older;
            previous.current = !current;
        }
        if self.0.len() == HISTORY {
            self.0.pop_front();
        }
        self.0.push_back(Turn {
            event,
            received: now,
            current,
        });
        current
    }

    fn expire(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for turn in &mut self.0 {
            let timeout = if turn.event.kind == Kind::Start {
                900
            } else {
                90
            };
            if turn.current && now.duration_since(turn.received).as_secs() >= timeout {
                turn.current = false;
                changed = true;
            }
        }
        changed
    }

    fn latest(&self, selected: Option<&str>) -> Option<&Event> {
        // max_by_key picks the last equal item, including events polled together.
        self.0
            .iter()
            .filter(|t| t.current && selected.is_none_or(|id| id == t.event.session_id))
            .max_by_key(|t| t.event.kind == Kind::Start)
            .map(|t| &t.event)
    }
}

#[derive(Default)]
pub(crate) struct State {
    inbox: Option<ReceiverState>,
    activity: Activity,
    lookup: bool,
    pending: Option<Pending>,
    scope: Scope,
    percentages: [Option<u8>; 2],
    snapshot: Option<Snapshot>,
    checked: Option<Instant>,
    stamp: String,
    error: Option<&'static str>,
    selected: Option<String>,
    expanded: bool,
    caption: String,
    open: bool,
    unseen: bool,
}

impl State {
    pub(crate) fn limits(&self) -> [Option<u8>; 2] {
        self.percentages
    }

    // Keep the two readings when the last consumer of thread details closes.
    // A warm limits check alone cannot satisfy a request for recent activity.
    fn select_scope(&mut self, scope: Scope) -> bool {
        if self.scope == scope {
            return false;
        }
        self.scope = scope;
        if scope == Scope::Activity {
            return self.pending.is_none() && self.checked.is_some();
        }
        self.snapshot = None;
        self.selected = None;
        self.expanded = false;
        self.unseen = false;
        self.stamp = String::new();
        self.caption = String::new();
        false
    }

    fn refresh(&mut self) {
        if self.pending.is_some() {
            return;
        }
        self.lookup = false;
        let (send, result) = sync_channel(1);
        let (request, read) = codex::snapshot_request(self.scope);
        self.pending = Some((result, request, self.scope));
        // A failed spawn or interrupted worker disconnects the channel.
        let _ = thread::Builder::new()
            .name("Glass Codex".into())
            .spawn(move || {
                let _ = send.send(read());
            });
    }

    pub(crate) fn sync(
        &mut self,
        cfg: &crate::settings::Settings,
        panel: &str,
        background: bool,
        running: bool,
        hidden: Option<&crate::gaming::Gaming>,
    ) -> bool {
        if !cfg.enabled(crate::plugins::CODEX.key) {
            // A stale panel must not keep a receiver alive or start a new read.
            let subscribed = self.inbox.take().is_some();
            return self.tick(false, false) || subscribed;
        }
        let chat = cfg.needs_pill("chatgpt", panel, hidden);
        let usage = cfg.needs_pill("ai", panel, hidden);
        let open = matches!(panel, "chatgpt" | "widget:ai");
        let enabled = open || chat || usage;
        // Only the selection identifier survives a temporary layout change.
        // accept() validates it against the next activity snapshot.
        let suspended_selection = if !chat && running && cfg.pill_active("chatgpt") {
            self.selected.take()
        } else {
            None
        };
        let mut changed = false;
        if !cfg!(test) && chat && cfg.enabled("codexBridge") {
            self.inbox.get_or_insert_default();
        } else if self.inbox.take().is_some() {
            self.activity = Activity::default();
            self.lookup = false;
            self.update_caption();
            changed = true;
        }
        let now = Instant::now();
        if !enabled || !running {
            if let Some(inbox) = &mut self.inbox {
                inbox.poll(now, false);
            }
            changed |= self.tick(false, false);
            self.selected = suspended_selection;
            return changed;
        }
        let scope = if chat || panel == "chatgpt" {
            Scope::Activity
        } else {
            Scope::Limits
        };
        if self.select_scope(scope) {
            self.refresh();
            changed = true;
        }
        if !chat {
            self.selected = suspended_selection;
        }
        if let Some(inbox) = &mut self.inbox {
            changed |= self.activity.expire(now);
            for _ in 0..16 {
                let Some(event) = inbox.poll(now, true) else {
                    break;
                };
                let start = event.kind == Kind::Start;
                if self.activity.record(event, now) {
                    self.lookup |= start;
                    changed = true;
                }
            }
            if changed {
                self.update_caption();
            }
            // A failed check also sets checked, so this runs at most once
            // per detected desktop start, never as an error retry loop.
            if self.checked.is_none() && self.pending.is_none() {
                self.refresh();
                changed = true;
            }
        }
        if background && usage && self.checked.is_none() && self.pending.is_none() {
            self.refresh();
            changed = true;
        }
        if self.lookup && background && self.pending.is_none() {
            if self.current().is_some()
                || self
                    .activity
                    .latest(None)
                    .is_none_or(|t| t.kind != Kind::Start)
            {
                self.lookup = false;
            } else if self
                .checked
                .is_none_or(|last| last.elapsed() >= LOOKUP_DELAY)
            {
                self.refresh();
                changed = true;
            }
        }
        if background
            && !open
            && self.pending.is_none()
            && let Some(last) = self.checked
            && last.elapsed().as_secs() >= 120
            && let Some(seconds) = match cfg.text("codexRefresh") {
                "2 min" => Some(120),
                "5 min" => Some(300),
                "15 min" => Some(900),
                _ => None,
            }
            && last.elapsed().as_secs() >= seconds
        {
            self.refresh();
            return true;
        }
        self.tick(true, open) || changed
    }

    fn tick(&mut self, enabled: bool, open: bool) -> bool {
        if !enabled {
            let clear = self.open
                || self.checked.is_some()
                || self.pending.is_some()
                || !self.activity.0.is_empty();
            if clear {
                // Stay subscribed across application starts without keeping
                // any previous account data or accepting an old worker reply.
                *self = Self {
                    inbox: self.inbox.take(),
                    ..Self::default()
                };
            }
            return clear;
        }
        let entered = open && !self.open;
        self.unseen &= !open;
        self.open = open;
        self.expanded &= open;
        if entered && self.checked.is_none_or(|at| at.elapsed() >= CACHE) {
            self.refresh();
        }
        let Some((pending, _request, scope)) = &self.pending else {
            return false;
        };
        let result = match pending.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => return entered,
            Err(TryRecvError::Disconnected) => Err("Codex could not complete this check."),
        };
        let scope = *scope;
        self.pending = None;
        if self.accept(scope, result) {
            self.refresh();
        }
        true
    }

    // A request may finish after the panel changes. Only start a follow-up
    // read once the previous worker has closed its own stdio session.
    fn accept(&mut self, scope: Scope, result: Response) -> bool {
        self.checked = Some(Instant::now());
        self.percentages = result.as_ref().map_or([None; 2], |data| {
            [&data.primary, &data.secondary].map(|v| v.as_ref().map(|v| v.used_percent))
        });
        if self.scope == Scope::Limits || scope == Scope::Limits {
            self.error = result.err();
            return self.scope == Scope::Activity;
        }
        match result {
            Ok(mut data) => {
                if !self.open
                    && let Some(previous) = &self.snapshot
                {
                    self.unseen |= data.threads.iter().any(|new| {
                        !previous
                            .threads
                            .iter()
                            .any(|old| old.id == new.id && old.updated_at >= new.updated_at)
                    });
                }
                data.threads
                    .sort_by_key(|t| (!active(t), std::cmp::Reverse(t.updated_at)));
                self.selected
                    .take_if(|id| !data.threads.iter().any(|t| t.id == *id));
                self.expanded &= self.selected.is_some();
                let now = local_time();
                self.stamp = format!("Checked {:02}:{:02}", now.hour, now.minute);
                self.snapshot = Some(data);
                self.update_caption();
                self.error = None;
            }
            Err(message) => {
                self.unseen = false;
                self.snapshot = None;
                self.selected = None;
                self.expanded = false;
                self.caption.clear();
                self.error = Some(message);
            }
        }
        false
    }

    pub(crate) fn command(&mut self, arg: &str) -> Result<(), &'static str> {
        if !self.open {
            return Err("Open the ChatGPT panel first.");
        }
        if arg == "refresh" {
            self.refresh();
            return Ok(());
        }
        if arg == "auto" {
            self.selected = None;
            self.expanded = false;
            self.update_caption();
            return Ok(());
        }
        let (action, id) = arg.split_once(':').ok_or("Unknown Codex action.")?;
        let Some(thread) = self
            .snapshot
            .as_ref()
            .and_then(|s| s.threads.iter().find(|t| t.id == id))
        else {
            return Err("Thread unavailable. Refresh the list.");
        };
        match action {
            "open" if codex::open_thread(&thread.id) => Ok(()),
            "open" => Err("Could not open the thread in Codex."),
            "summary" => {
                self.expanded = self.selected.as_deref() != Some(id) || !self.expanded;
                self.selected = Some(thread.id.clone());
                self.update_caption();
                Ok(())
            }
            _ => Err("Unknown Codex action."),
        }
    }

    fn status(&self) -> &str {
        if self.pending.is_some() {
            "Checking…"
        } else if self.error.is_some() {
            "Unavailable"
        } else if self.unseen {
            "Thread update"
        } else if self.snapshot.is_some() {
            &self.stamp
        } else {
            "Codex activity"
        }
    }

    fn current(&self) -> Option<&Thread> {
        let threads = &self.snapshot.as_ref()?.threads;
        let chosen = self
            .selected
            .as_deref()
            .or_else(|| self.activity.latest(None).map(|t| t.session_id.as_str()));
        match chosen {
            Some(id) => threads.iter().find(|thread| thread.id == id),
            None => threads.first(),
        }
    }

    // Convert the update timestamp once per result or selection, never per frame.
    fn update_caption(&mut self) {
        let Some(thread) = self.current() else {
            self.caption.clear();
            return;
        };
        let label = if self.selected.is_some() {
            "Selected"
        } else {
            "Recent"
        };
        self.caption = u64::try_from(thread.updated_at)
            .ok()
            .filter(|&s| s > 0)
            .and_then(at_local_time)
            .map_or_else(
                || label.to_owned(),
                |t| format!("{label} · {:02}:{:02}", t.hour, t.minute),
            );
    }

    fn pill_text(&self) -> (&str, &str) {
        let live = self.activity.latest(self.selected.as_deref());
        let Some(thread) = self.current() else {
            if let Some(event) = live {
                return ("Codex session", status_label(event.kind));
            }
            return if self.snapshot.is_some() && self.pending.is_none() {
                ("Open Codex", "No recent threads")
            } else {
                ("Choose a thread", self.status())
            };
        };
        let title = if matches!(thread.name.as_str(), "" | "Untitled thread")
            && !thread.project.is_empty()
        {
            &thread.project
        } else {
            &thread.name
        };
        let status = if let Some(event) = live {
            status_label(event.kind)
        } else if self.pending.is_some() {
            "Checking…"
        } else if self.inbox.is_none()
            && active(thread)
            && self.checked.is_some_and(|at| at.elapsed() < CACHE)
        {
            "Working"
        } else if self.unseen && self.selected.is_none() {
            "Threads updated"
        } else {
            &self.caption
        };
        (title, status)
    }

    pub(crate) fn pill_width(&self, height: f32, inset: f32) -> f32 {
        let (title, status) = self.pill_text();
        let compact = height < 36.;
        let text = glass_platform::text_width(title, if compact { 12. } else { 13. }, true).max(
            glass_platform::text_width(status, if compact { 11. } else { 11.5 }, false),
        );
        2. * inset + (height - 8.).clamp(12., 23.) + 8. + text.ceil().min(TITLE_LIMIT)
    }

    pub(crate) fn pill(&self, v: &mut View, r: Rect, icon: Option<usize>, inset: f32) {
        let side = (r.height - 8.).clamp(12., 23.);
        let (title, status) = self.pill_text();
        if v.collect_access {
            v.labels
                .insert("openChatGPT".into(), format!("Codex · {title} · {status}"));
        }
        if r.height > r.width {
            logo(v, r.at((r.width - side) * 0.5, 9., side, side), icon);
            v.media_title(r.at(5., 34., r.width - 10., 15.), title, 11.);
            v.scrolling_text(r.at(5., 50., r.width - 10., 15.), status, 10., v.dim, false);
            return;
        }
        logo(v, r.at(inset, (r.height - side) * 0.5, side, side), icon);
        let text = r.at(
            inset + side + 8.,
            r.height * 0.5,
            r.width - side - 8. - 2. * inset,
            0.,
        );
        let compact = r.height < 36.;
        let h = if compact { 15. } else { 17. };
        v.media_title(
            text.at(0., -h, text.width, h),
            title,
            if compact { 12. } else { 13. },
        );
        v.scrolling_text(
            text.at(0., 0., text.width, h),
            status,
            if compact { 11. } else { 11.5 },
            v.dim,
            false,
        );
    }

    pub(crate) fn draw(&self, v: &mut View, r: Rect, scroll: f32, icon: Option<usize>) -> f32 {
        let body = r.inset(18.);
        let w = body.width;
        logo(v, body.at(0., 6., 26., 26.), icon);
        let show_launch = icon.is_some() && w >= 298.;
        let title_width = w - if show_launch { 202. } else { 116. };
        v.text(
            body.at(36., -2., title_width, 23.),
            "ChatGPT",
            18.,
            v.ink,
            true,
        );
        v.text(
            body.at(36., 20., title_width, 18.),
            self.status(),
            11.5,
            v.dim,
            false,
        );
        if let Some(index) = icon.filter(|_| show_launch) {
            v.button(
                body.at(w - 155., 3., 82., 32.),
                "Open app",
                format!("launch:{index}"),
                false,
            );
        }
        let refresh = body.at(w - 68., 3., 32., 32.);
        if self.pending.is_none() {
            v.tool(refresh, '\u{e72c}', REFRESH);
            if v.collect_access {
                v.labels
                    .insert(REFRESH.into(), "Refresh Codex activity".into());
            }
        } else {
            v.icon(refresh, '\u{e72c}', 15., v.dim);
        }
        v.tool(body.at(w - 32., 3., 32., 32.), '\u{e711}', "close");
        let area = body.at(0., 54., w, (body.height - 54.).max(1.));
        let Some(data) = &self.snapshot else {
            let message = if self.pending.is_some() {
                "Checking Codex usage and threads…"
            } else {
                self.error.unwrap_or("Refresh to check Codex activity.")
            };
            for (i, line) in wrap(message, w - 24., 13.).into_iter().enumerate() {
                v.center(
                    area.at(12., 32. + i as f32 * 19., w - 24., 19.),
                    line,
                    13.,
                    v.dim,
                    false,
                );
            }
            return 0.;
        };
        let expanded = self.current().filter(|_| self.expanded);
        let preview = expanded.map(|t| lines(t, w - 34.)).unwrap_or_default();
        let extra = if expanded.is_some() {
            56. + preview.len() as f32 * 18.
        } else {
            0.
        };
        let height = 244. + data.threads.len().max(1) as f32 * 62. + extra;
        let max = (height - area.height).max(0.);
        let scroll = scroll.clamp(0., max);
        let content = area.at(0., -scroll, w - 6., height);
        let clip = v.current_clip();
        v.clip(Some(area));
        usage(v, content, data);
        let activity = |t: &Thread| self.activity.latest(Some(&t.id)).map(|e| e.kind);
        let active = data
            .threads
            .iter()
            .filter(|t| match activity(t) {
                Some(kind) => kind == Kind::Start,
                None => active(t) && self.inbox.is_none(),
            })
            .count();
        let heading = if active > 0 {
            format!("Codex threads · {active} active")
        } else if self.activity.latest(None).is_none()
            && data.threads.iter().any(|t| !t.activity_known)
        {
            "Recent threads · activity unavailable".to_owned()
        } else {
            "Recent Codex threads".to_owned()
        };
        v.text(
            content.at(2., 207., content.width - 4., 32.),
            heading,
            15.,
            v.ink,
            true,
        );
        if data.threads.is_empty() {
            v.center(
                content.at(0., 244., content.width, 56.),
                "No recent threads reported",
                13.,
                v.dim,
                false,
            );
        }
        let mut y = 244.;
        for thread in &data.threads {
            let selected = Some(thread.id.as_str()) == self.selected.as_deref();
            let height = 62. + if selected { extra } else { 0. };
            if y >= scroll + area.height {
                break;
            }
            if y + height > scroll {
                let row = content.at(0., y, content.width, height - 5.);
                thread_row(
                    v,
                    row,
                    thread,
                    selected,
                    activity(thread),
                    (selected && self.expanded).then_some(preview.as_slice()),
                );
            }
            y += height;
        }
        if max > 0. {
            let h = (area.height * area.height / height)
                .max(20.)
                .min(area.height);
            v.rect(
                area.at(w - 3., (area.height - h) * scroll / max, 3., h),
                1.5,
                v.ink,
                0.2,
            );
        }
        v.clip(clip);
        max
    }
}

pub(super) fn logo(v: &mut View, r: Rect, icon: Option<usize>) {
    if let Some(i) = icon {
        v.app_icon(r, -(i as isize) - 1, "ChatGPT");
    } else {
        v.icon(r, '\u{e8bd}', 19., v.ink);
    }
}

fn active(thread: &Thread) -> bool {
    thread.activity_known && thread.active
}

fn date(seconds: i64) -> Option<String> {
    if seconds <= 0 {
        return None;
    }
    let t = at_local_time(u64::try_from(seconds).ok()?)?;
    Some(format!(
        "{:02}/{:02}/{} · {:02}:{:02}",
        t.day, t.month, t.year, t.hour, t.minute
    ))
}

fn interval(minutes: Option<i64>, fallback: &str) -> String {
    match minutes {
        Some(10080) => "Weekly".to_owned(),
        Some(n) if n > 0 && n % 60 == 0 => format!("{} h", n / 60),
        Some(n) if n > 0 => format!("{n} min"),
        _ => fallback.to_owned(),
    }
}

fn usage(v: &mut View, r: Rect, data: &Snapshot) {
    v.rect(r.at(0., 0., r.width, 198.), 16., v.ink, 0.055);
    v.text(
        r.at(14., 6., r.width - 28., 27.),
        "Codex usage",
        15.,
        v.ink,
        true,
    );
    for (y, label, value) in [
        (37., "Primary", &data.primary),
        (99., "Secondary", &data.secondary),
    ] {
        limit(v, r.at(14., y, r.width - 28., 59.), value.as_ref(), label);
    }
    let resets = data.banked_resets.map_or_else(
        || "Banked resets unavailable".to_owned(),
        |n| format!("Banked resets · {n}"),
    );
    v.text(
        r.at(14., 163., r.width - 28., 25.),
        resets,
        12.,
        v.dim,
        false,
    );
}

fn limit(v: &mut View, r: Rect, value: Option<&Limit>, label: &str) {
    let Some(value) = value else {
        v.text(r, format!("{label} limit unavailable"), 13., v.dim, false);
        return;
    };
    let w = r.width;
    v.text(
        r.at(0., 0., w - 87., 18.),
        interval(value.window_minutes, label),
        13.,
        v.ink,
        true,
    );
    v.center(
        r.at(w - 82., 0., 82., 18.),
        format!("{}% used", value.used_percent),
        12.,
        v.ink,
        true,
    );
    v.rect(r.at(0., 23., w, 5.), 2.5, v.ink, 0.12);
    if value.used_percent > 0 {
        let length = w * f32::from(value.used_percent.min(100)) / 100.;
        v.rect(r.at(0., 23., length, 5.), 2.5, v.accent, 1.);
    }
    let reset = value.resets_at.and_then(date).map_or_else(
        || "Reset time unavailable".to_owned(),
        |s| format!("Resets {s}"),
    );
    v.text(r.at(0., 32., w, 21.), reset, 12., v.dim, false);
}

fn lines(t: &Thread, width: f32) -> Vec<String> {
    let Some(text) = t.preview.as_deref().filter(|s| !s.trim().is_empty()) else {
        return Vec::new();
    };
    let mut rows = wrap(text, width, 12.5);
    if rows.len() > 5 {
        rows.truncate(5);
        rows[4].push('…');
    }
    rows
}

fn thread_row(
    v: &mut View,
    r: Rect,
    thread: &Thread,
    selected: bool,
    activity: Option<Kind>,
    preview: Option<&[String]>,
) {
    let summary = format!("chatgpt:summary:{}", thread.id);
    let open = format!("chatgpt:open:{}", thread.id);
    let face = v.button_face(r, &summary, selected);
    v.rect(face, 10., v.ink, 0.04);
    if !selected {
        v.icon(face.at(7., 14., 18., 28.), '\u{e8bd}', 14., v.dim);
    }
    let w = face.width - 77.;
    v.text(face.at(30., 6., w, 23.), &thread.name, 13.5, v.ink, true);
    let kind = if let Some(kind) = activity {
        status_label(kind)
    } else if selected {
        "Selected"
    } else if active(thread) {
        "Active at check"
    } else {
        "Recent"
    };
    let project = if thread.project.is_empty() {
        "Project unavailable"
    } else {
        &thread.project
    };
    v.text(
        face.at(30., 28., w, 21.),
        format!("{kind} · {project}"),
        12.,
        v.dim,
        false,
    );
    if let Some(rows) = preview {
        let changed = date(thread.updated_at).map_or_else(
            || "Update time unavailable".to_owned(),
            |s| format!("Updated {s}"),
        );
        v.text(
            face.at(14., 54., r.width - 28., 20.),
            changed,
            12.,
            v.dim,
            false,
        );
        v.text(
            face.at(14., 77., r.width - 28., 21.),
            if rows.is_empty() {
                "Preview unavailable"
            } else {
                "Thread preview"
            },
            12.,
            v.ink,
            true,
        );
        for (i, line) in rows.iter().enumerate() {
            v.text(
                face.at(14., 100. + i as f32 * 18., r.width - 28., 18.),
                line,
                12.5,
                v.dim,
                false,
            );
        }
    }
    if v.collect_access {
        v.labels.insert(
            summary.clone(),
            format!("Select and preview {}", thread.name),
        );
        v.labels
            .insert(open.clone(), format!("Open {} in Codex", thread.name));
    }
    v.button_hit(r, summary, 10.);
    if selected {
        v.tool(r.at(2., 14., 28., 28.), '\u{e73e}', "chatgpt:auto");
        if v.collect_access {
            v.labels.insert(
                "chatgpt:auto".into(),
                "Follow active or latest thread".into(),
            );
        }
    }
    v.tool(r.at(r.width - 42., 12., 32., 32.), '\u{e8a7}', open);
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::view::{Paint, target};

    fn synthetic(receiver: Receiver<Response>) -> Pending {
        (
            receiver,
            codex::snapshot_request(Scope::Activity).0,
            Scope::Activity,
        )
    }

    fn ready(snapshot: Snapshot) -> State {
        let (send, receive) = sync_channel(1);
        send.send(Ok(snapshot)).unwrap();
        let mut state = State {
            pending: Some(synthetic(receive)),
            ..Default::default()
        };
        assert!(state.tick(true, true));
        state
    }

    #[test]
    fn temporary_omission_keeps_only_the_selection_until_revalidation() {
        let snapshot = Snapshot {
            threads: vec![Thread {
                id: "a".into(),
                name: "Title".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut state = ready(snapshot.clone());
        state.command("summary:a").unwrap();
        let cfg = crate::settings::Settings::default();
        let hide = crate::gaming::Gaming::new(&cfg);
        state.sync(&cfg, "", false, true, Some(&hide));
        assert!(state.snapshot.is_none() && !state.expanded && state.inbox.is_none());
        assert_eq!(state.selected.as_deref(), Some("a"));
        state.accept(Scope::Activity, Ok(snapshot));
        assert_eq!(state.selected.as_deref(), Some("a"));
        state.accept(Scope::Activity, Ok(Snapshot::default()));
        assert!(state.selected.is_none());
    }

    #[test]
    fn limits_keep_only_percentages_and_reopening_activity_bypasses_a_warm_cache() {
        let snapshot = Snapshot {
            threads: vec![Thread {
                id: "a".into(),
                name: "Example".into(),
                preview: Some("Private".into()),
                ..Default::default()
            }],
            primary: Some(Limit {
                used_percent: 18,
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut state = ready(snapshot.clone());
        state.command("summary:a").unwrap();
        let mut cfg = crate::settings::Settings::default();
        cfg.set_text("display.chatgpt", "None");
        // This panel is already open, so no live request should be needed.
        state.sync(&cfg, "widget:ai", false, true, None);
        assert!(state.scope == Scope::Limits && state.pending.is_none());
        assert!(state.snapshot.is_none() && state.selected.is_none() && !state.expanded);
        assert_eq!(state.limits(), [Some(18), None]);
        // A late full snapshot after switching away cannot restore thread previews.
        assert!(!state.accept(Scope::Activity, Ok(snapshot)));
        assert!(state.snapshot.is_none());
        assert!(state.select_scope(Scope::Activity));
        assert!(!state.select_scope(Scope::Activity));
    }

    #[test]
    fn opening_activity_waits_for_a_pending_limits_check_before_requesting_threads() {
        let mut state = State::default();
        assert!(!state.select_scope(Scope::Limits));
        let (_send, receive) = sync_channel(1);
        state.pending = Some((
            receive,
            codex::snapshot_request(Scope::Limits).0,
            Scope::Limits,
        ));
        assert!(!state.select_scope(Scope::Activity));
        assert!(state.pending.is_some());
        state.pending = None;
        assert!(state.accept(Scope::Limits, Ok(Snapshot::default())));
        assert!(!state.accept(Scope::Activity, Ok(Snapshot::default())));
        assert!(state.snapshot.is_some());
    }

    fn render(state: &State) -> View {
        let r = Rect::new(0., 0., SIZE.0, SIZE.1);
        let mut v = View::new(r.width, r.height, (-1., -1.), false);
        v.layer("panel:chatgpt", r);
        state.draw(&mut v, r, 0., Some(4));
        v
    }

    fn labels(v: &View) -> Vec<&str> {
        v.layers[0]
            .items
            .iter()
            .filter_map(|item| match &item.paint {
                Paint::Text { value, .. } => Some(value.as_str()),
                _ => None,
            })
            .collect()
    }

    fn event(session: &str, turn: &str, kind: Kind) -> Event {
        Event {
            session_id: session.into(),
            turn_id: turn.into(),
            kind,
        }
    }

    #[test]
    fn async_turns_cannot_restart_or_stop_an_unrelated_turn() {
        let mut activity = Activity::default();
        let now = Instant::now();
        let old = "00000000-0001-7000-8000-000000000000";
        let new = "00000000-0002-7000-8000-000000000000";
        assert!(activity.record(event("a", new, Kind::Start), now));
        assert!(!activity.record(event("a", old, Kind::Start), now));
        assert!(!activity.record(event("a", old, Kind::Stop), now));
        assert_eq!(activity.latest(None).unwrap().turn_id, new);
        assert!(activity.record(event("a", new, Kind::Stop), now));
        assert!(!activity.record(event("a", new, Kind::Start), now));
        assert_eq!(activity.latest(None).unwrap().kind, Kind::Stop);
        assert!(activity.record(event("b", old, Kind::Interrupt), now));
        assert!(!activity.record(event("b", old, Kind::Start), now));
        assert_eq!(activity.latest(None).unwrap().kind, Kind::Interrupt);
        assert!(activity.expire(now + Duration::from_secs(90)));
        assert!(activity.latest(None).is_none());
        assert!(!activity.record(event("a", new, Kind::Start), now));
    }

    #[test]
    fn bounded_activity_expires_even_if_a_terminal_hook_never_arrives() {
        let mut activity = Activity::default();
        let now = Instant::now();
        for i in 0..HISTORY * 2 {
            assert!(activity.record(event("a", &i.to_string(), Kind::Start), now));
        }
        assert_eq!(activity.0.len(), HISTORY);
        assert!(!activity.expire(now + Duration::from_secs(899)));
        assert!(activity.expire(now + Duration::from_secs(900)));
        assert!(activity.latest(None).is_none());
    }

    #[test]
    fn hooks_follow_the_right_title_and_selection_survives_parallel_turns() {
        let mut state = ready(Snapshot {
            threads: vec![
                Thread {
                    id: "a".into(),
                    name: "Glass".into(),
                    ..Default::default()
                },
                Thread {
                    id: "b".into(),
                    name: "Calendar".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        let now = Instant::now();
        state.activity.record(event("b", "1", Kind::Start), now);
        assert_eq!(state.pill_text(), ("Calendar", "Working"));
        state.command("summary:a").unwrap();
        assert_eq!(state.pill_text(), ("Glass", "Selected"));
        state.activity.record(event("a", "2", Kind::Start), now);
        state.activity.record(event("a", "2", Kind::Interrupt), now);
        assert_eq!(state.pill_text(), ("Glass", "Interrupted"));
        state.command("auto").unwrap();
        assert_eq!(state.pill_text(), ("Calendar", "Working"));
        state.activity.record(event("b", "1", Kind::Stop), now);
        assert_eq!(state.pill_text(), ("Calendar", "Replied"));
        state
            .activity
            .record(event("unknown", "3", Kind::Start), now);
        assert_eq!(state.pill_text(), ("Codex session", "Working"));
        assert!(state.tick(false, false));
        assert!(state.activity.latest(None).is_none() && state.snapshot.is_none());
    }

    #[test]
    fn pill_follows_confirmed_activity_or_selection_without_a_dot() {
        let mut state = ready(Snapshot {
            threads: vec![
                Thread {
                    id: "recent".into(),
                    name: "Release notes".into(),
                    updated_at: 600,
                    ..Default::default()
                },
                Thread {
                    id: "active".into(),
                    name: "Build Glass".into(),
                    active: true,
                    activity_known: true,
                    updated_at: 500,
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        assert_eq!(state.pill_text(), ("Build Glass", "Working"));
        for height in [32., 44.] {
            let width = state.pill_width(height, 20.);
            assert_eq!(width, state.pill_width(height, 10.) + 20.);
            let mut v = View::new(width, height, (-1., -1.), false);
            let area = Rect::new(0., 0., width, height);
            v.layer("bar:chatgpt", area);
            state.pill(&mut v, area, Some(4), 20.);
            assert_eq!(labels(&v), ["Build Glass", "Working"]);
            assert!(
                !v.layers[0]
                    .items
                    .iter()
                    .any(|item| matches!(item.paint, Paint::Fill(..)))
            );
        }
        state.command("summary:recent").unwrap();
        assert_eq!(state.pill_text().0, "Release notes");
        assert!(state.pill_text().1.starts_with("Selected"));
        state.command("summary:recent").unwrap();
        assert!(!state.expanded);
        assert!(
            render(&state)
                .hits
                .iter()
                .any(|h| h.action == "chatgpt:auto")
        );
        state.tick(true, false);
        assert_eq!(state.pill_text().0, "Release notes");
        state.tick(true, true);
        state.command("auto").unwrap();
        assert_eq!(state.pill_text(), ("Build Glass", "Working"));
        state.checked = Some(Instant::now() - CACHE);
        assert_ne!(state.pill_text().1, "Working");
    }

    #[test]
    fn unknown_activity_uses_recency_and_dropped_selection_reverts_to_auto() {
        let mut state = State::default();
        assert_eq!(state.pill_text().0, "Choose a thread");
        state.tick(true, false);
        assert!(state.pending.is_none());
        let recent = Thread {
            id: "recent".into(),
            name: "Untitled thread".into(),
            project: "Glass".into(),
            updated_at: 20,
            ..Default::default()
        };
        state = ready(Snapshot {
            threads: vec![
                Thread {
                    id: "older".into(),
                    name: "Other work".into(),
                    updated_at: 10,
                    ..Default::default()
                },
                recent.clone(),
            ],
            ..Default::default()
        });
        assert_eq!(state.pill_text().0, "Glass");
        assert!(state.pill_text().1.starts_with("Recent"));
        state.command("summary:older").unwrap();
        let (send, receive) = sync_channel(1);
        send.send(Ok(Snapshot {
            threads: vec![recent],
            ..Default::default()
        }))
        .unwrap();
        state.pending = Some(synthetic(receive));
        assert!(state.tick(true, true));
        assert!(state.selected.is_none() && !state.expanded);
        assert_eq!(state.pill_text().0, "Glass");
    }

    #[test]
    fn updates_mark_newer_activity_once_until_opened() {
        let snapshot = |time| Snapshot {
            threads: vec![Thread {
                id: "one".into(),
                updated_at: time,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut state = ready(snapshot(10));
        for (time, unseen) in [(10, false), (11, true), (11, true)] {
            let (send, receive) = sync_channel(1);
            send.send(Ok(snapshot(time))).unwrap();
            state.pending = Some(synthetic(receive));
            assert!(state.tick(true, false));
            assert_eq!(state.unseen, unseen);
        }
        state.tick(true, true);
        assert!(!state.unseen);
    }

    #[test]
    fn missing_information_is_not_reported_as_zero_or_idle() {
        let mut state = ready(Snapshot {
            threads: vec![Thread {
                id: "a".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        let view = render(&state);
        let labels = labels(&view);
        assert!(labels.contains(&"Banked resets unavailable"));
        assert!(labels.contains(&"Recent threads · activity unavailable"));
        assert!(labels.contains(&"Primary limit unavailable"));
        assert!(!labels.iter().any(|s| s.contains("% used")));
        assert!(state.command("open:stale").is_err());
        assert!(state.tick(false, false));
        assert!(state.snapshot.is_none());
        assert!(!state.tick(true, false));
        assert!(state.pending.is_none());
    }

    #[test]
    fn reported_limits_and_thread_preview_use_distinct_actions() {
        let mut state = ready(Snapshot {
            primary: Some(Limit {
                used_percent: 37,
                window_minutes: Some(300),
                resets_at: None,
            }),
            banked_resets: Some(0),
            threads: vec![Thread {
                id: "a".into(),
                name: "Build".into(),
                project: "Glass".into(),
                preview: Some("Requested changes".into()),
                active: true,
                activity_known: true,
                ..Default::default()
            }],
            ..Default::default()
        });
        let first = render(&state);
        let text = labels(&first);
        assert!(text.contains(&"37% used") && text.contains(&"5 h"));
        assert!(text.contains(&"Banked resets · 0"));
        assert!(text.contains(&"Reset time unavailable"));
        assert!(!text.contains(&"Requested changes"));
        assert!(first.hits.iter().any(|h| h.action == "launch:4"));
        for action in ["chatgpt:open:a", "chatgpt:summary:a"] {
            let r = first.hits.iter().find(|h| h.action == action).unwrap().rect;
            assert_eq!(
                target(&first.hits, r.x + 10., r.y + 10.).unwrap().action,
                action
            );
        }
        state.command("summary:a").unwrap();
        let expanded = render(&state);
        assert!(labels(&expanded).contains(&"Thread preview"));
        assert!(labels(&expanded).contains(&"Requested changes"));
        assert!(date(-1).is_none() && date(0).is_none());
    }

    #[test]
    fn a_failed_worker_clears_stale_account_data_and_no_polling_starts() {
        let mut state = ready(Snapshot::default());
        let (sender, pending) = sync_channel(1);
        state.pending = Some(synthetic(pending));
        drop(sender);
        assert!(state.tick(true, true));
        assert_eq!(state.status(), "Unavailable");
        assert!(state.snapshot.is_none());
        assert!(!state.tick(true, true));
        assert!(state.pending.is_none());
    }

    #[test]
    fn disabled_plugin_discards_an_open_panel_its_cache_and_late_replies() {
        let mut cfg = crate::settings::Settings::default();
        cfg.toggle(crate::plugins::CODEX.key);
        assert!(!cfg.enabled(crate::plugins::CODEX.key));
        let mut state = ready(Snapshot {
            primary: Some(Limit {
                used_percent: 31,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(state.limits(), [Some(31), None]);
        let (send, receive) = sync_channel(1);
        state.pending = Some(synthetic(receive));
        state
            .activity
            .record(event("a", "1", Kind::Start), Instant::now());
        assert!(state.sync(&cfg, "chatgpt", true, true, None));
        assert!(!state.open && state.inbox.is_none() && state.pending.is_none());
        assert!(state.activity.0.is_empty() && state.stamp.is_empty());
        assert!(send.try_send(Ok(Snapshot::default())).is_err());
        assert_eq!(state.limits(), [None; 2]);
        assert!(state.command("refresh").is_err());
        assert!(!state.sync(&cfg, "widget:ai", true, true, None));
    }
}
