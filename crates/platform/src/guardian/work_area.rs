//! Session-only reservations. Only the supervisor changes a monitor's work
//! area. The UI retains a recovery copy on its own HWND if the supervisor dies.
mod reflow;
use super::Window;
use glass_ui::view::WorkArea;
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        Foundation::{
            ERROR_SUCCESS, GetLastError, HANDLE, HWND, LPARAM, RECT, SetLastError, WPARAM,
        },
        Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO},
        UI::{
            HiDpi::*,
            Shell::{
                ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS,
                ABM_WINDOWPOSCHANGED, ABN_POSCHANGED, APPBARDATA, SHAppBarMessage,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const REQUEST: PCWSTR = w!("Glass.Insets");
const ORIGINAL: PCWSTR = w!("Glass.OriginalInsets");
const APPLIED: PCWSTR = w!("Glass.AppliedInsets");

// One atomic, pointer-free value on the x64 desktop build. The marker
// distinguishes a request for the whole screen from an absent request.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Insets([i32; 4]);

impl Insets {
    fn pack(self) -> Option<usize> {
        self.0.into_iter().try_fold(1usize, |bits, n| {
            (0..16384).contains(&n).then_some((bits << 14) | n as usize)
        })
    }

    fn unpack(mut bits: usize) -> Option<Self> {
        let mut values = [0; 4];
        for v in values.iter_mut().rev() {
            *v = (bits & 16383) as i32;
            bits >>= 14;
        }
        (bits == 1).then_some(Self(values))
    }

    fn between(m: RECT, work: RECT) -> Self {
        Self([
            work.left - m.left,
            work.top - m.top,
            m.right - work.right,
            m.bottom - work.bottom,
        ])
    }

    fn rect(self, m: RECT) -> RECT {
        let [l, t, r, b] = self.0;
        RECT {
            left: m.left + l,
            top: m.top + t,
            right: m.right - r,
            bottom: m.bottom - b,
        }
    }
}

fn read(hwnd: HWND, key: PCWSTR) -> Option<Insets> {
    // SAFETY: Static name, integer payload only. Missing windows return zero.
    Insets::unpack(unsafe { GetPropW(hwnd, key) }.0 as usize)
}

fn write(hwnd: HWND, key: PCWSTR, insets: Insets) -> bool {
    let Some(bits) = insets.pack() else {
        return false;
    };
    // SAFETY: Glass overlay property with integer payload, never dereferenced.
    unsafe { SetPropW(hwnd, key, Some(HANDLE(bits as *mut _))).is_ok() }
}

pub(crate) fn publish(hwnd: HWND, area: Option<WorkArea>, scale: f32) -> bool {
    if let Some(a) = area {
        write(
            hwnd,
            REQUEST,
            Insets([a.left, a.top, a.right, a.bottom].map(|v| (v * scale).ceil() as i32)),
        )
    } else {
        // SAFETY: Remove only our own property on the UI thread.
        unsafe {
            let _ = RemovePropW(hwnd, REQUEST);
        }
        read(hwnd, REQUEST).is_none()
    }
}

fn info(id: isize) -> Option<MONITORINFO> {
    let mut m = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: A removed monitor fails the query. Windows fills a sized local struct.
    unsafe { GetMonitorInfoW(HMONITOR(id as *mut _), &mut m) }
        .as_bool()
        .then_some(m)
}

// Apply every monitor's final rectangle before sending one WM_SETTINGCHANGE.
// SendNotifyMessage rejects this message across threads (ERROR_MESSAGE_SYNC_ONLY).
#[derive(Default)]
struct WorkAreaBatch {
    candidates: Vec<reflow::Candidate>,
    changed: bool,
}

fn notify_work_area(target: HWND) -> Result<(), u32> {
    // SAFETY: Windows marshals this system message. No pointer is passed.
    // The timeout is per recipient. Skip hung queues and never wait indefinitely.
    unsafe {
        SetLastError(ERROR_SUCCESS);
        let sent = SendMessageTimeoutW(
            target,
            WM_SETTINGCHANGE,
            WPARAM(SPI_SETWORKAREA.0 as usize),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            60,
            None,
        );
        if sent.0 == 0 {
            return Err(GetLastError().0);
        }
    }
    Ok(())
}

impl Drop for WorkAreaBatch {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        for window in &mut self.candidates {
            window.prepare();
        }
        if self.changed
            && let Err(code) = notify_work_area(HWND_BROADCAST)
        {
            crate::diagnostics::failure("guardian.work_area_notify", i64::from(code));
        }
        for window in &self.candidates {
            window.finish();
        }
    }
}

impl WorkAreaBatch {
    fn capture(displays: impl Iterator<Item = isize> + Clone) -> Self {
        Self {
            candidates: reflow::capture(displays),
            changed: false,
        }
    }

    fn set(&mut self, id: isize, target: RECT) -> bool {
        let mut input = target;
        // SAFETY: Stack input. No profile write or intermediate broadcast.
        if let Err(e) = unsafe {
            SystemParametersInfoW(
                SPI_SETWORKAREA,
                0,
                Some((&raw mut input).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        } {
            crate::diagnostics::failure("guardian.work_area", i64::from(e.code().0));
            return false;
        }
        let Some(actual) = info(id) else { return false };
        if actual.rcWork != target {
            crate::diagnostics::failure(
                "guardian.work_area_readback",
                i64::from(target.bottom - actual.rcWork.bottom),
            );
            return false;
        }
        self.changed = true;
        true
    }
}

fn plan(m: RECT, original: RECT, tray: Option<RECT>, request: Insets) -> Option<RECT> {
    let mut base = Insets::between(m, original);
    base.pack()?;
    // Only reclaim the bottom strip accounted for by the hidden Explorer bar.
    if tray.is_some_and(|r| {
        r.left <= m.left + 2
            && r.right >= m.right - 2
            && (r.top - original.bottom).abs() <= 2
            && r.bottom >= m.bottom - 2
    }) {
        base.0[3] = 0;
    }
    for (value, needed) in base.0.iter_mut().zip(request.0) {
        *value = (*value).max(needed);
    }
    let r = base.rect(m);
    (r.right - r.left >= (m.right - m.left) / 2 && r.bottom - r.top >= (m.bottom - m.top) / 2)
        .then_some(r)
}

pub(crate) fn detach(hwnd: HWND, id: isize) {
    if super::lost_parent()
        && let (Some(m), Some(original), Some(applied)) =
            (info(id), read(hwnd, ORIGINAL), read(hwnd, APPLIED))
        && applied.rect(m.rcMonitor) == m.rcWork
        && original.rect(m.rcMonitor) != m.rcWork
    {
        WorkAreaBatch::capture(std::iter::once(id)).set(id, original.rect(m.rcMonitor));
    }
    // SAFETY: Called before destroying this Glass window.
    unsafe {
        for key in [REQUEST, ORIGINAL, APPLIED] {
            let _ = RemovePropW(hwnd, key);
        }
    }
}

pub(super) struct MonitorDpi(DPI_AWARENESS_CONTEXT);

impl MonitorDpi {
    pub(super) fn enter() -> Self {
        // SAFETY: Only this supervision thread needs physical monitor coordinates.
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}
impl Drop for MonitorDpi {
    fn drop(&mut self) {
        // SAFETY: Restore the same thread's prior DPI context after the final restore.
        unsafe {
            SetThreadDpiAwarenessContext(self.0);
        }
    }
}

struct Saved {
    id: isize,
    monitor: RECT,
    original: RECT,
    applied: RECT,
    reverted_at: Option<Instant>,
    retried: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Recheck {
    Stable,
    Wait,
    Retry,
    Yield,
    Refused,
}

impl Saved {
    // Only correct a return to the exact pre-change rectangle. Another
    // appbar, a changed display or a second refusal ends our claim.
    fn review(&mut self, m: &MONITORINFO, now: Instant) -> Recheck {
        if self.owns(m) {
            self.reverted_at = None;
            return Recheck::Stable;
        }
        if m.rcMonitor != self.monitor || m.rcWork != self.original {
            return Recheck::Yield;
        }
        if self.retried {
            return Recheck::Refused;
        }
        let start = *self.reverted_at.get_or_insert(now);
        if now.duration_since(start) < Duration::from_millis(300) {
            return Recheck::Wait;
        }
        self.retried = true;
        Recheck::Retry
    }

    fn owns(&self, m: &MONITORINFO) -> bool {
        self.monitor == m.rcMonitor && self.applied == m.rcWork
    }

    fn apply(&self, hwnd: HWND, batch: &mut WorkAreaBatch) -> bool {
        // Publish rollback information before the call so an interrupted
        // handoff is recoverable. The UI also checks the actual rectangle.
        if !write(hwnd, APPLIED, Insets::between(self.monitor, self.applied)) {
            return false;
        }
        if batch.set(self.id, self.applied) {
            return true;
        }
        write(hwnd, APPLIED, Insets::between(self.monitor, self.original));
        false
    }

    fn restore(&self, batch: &mut WorkAreaBatch) -> bool {
        !info(self.id).is_some_and(|m| self.owns(&m)) || batch.set(self.id, self.original)
    }
}

// The shaped overlay covers a whole monitor, so it cannot itself be an appbar.
// A non-activating supervisor-owned window represents each fixed edge to Explorer.
// Never register the bottom edge a second time over Explorer's hidden taskbar.
const APPBAR_EVENT: u32 = WM_APP + 93;

struct AppBar {
    hwnd: HWND,
    edge: u32,
    width: i32,
    bounds: RECT,
}

impl AppBar {
    fn attach(monitor: RECT, edge: u32, width: i32) -> Option<Self> {
        // SAFETY: Built-in class on the supervisor thread. Never visible, never takes input.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                None,
                WS_POPUP | WS_DISABLED,
                monitor.left,
                monitor.top,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .ok()?;
        let mut bar = Self {
            hwnd,
            edge,
            width,
            bounds: RECT::default(),
        };
        if bar.send(ABM_NEW, monitor).is_none() || !bar.position(monitor) {
            return None;
        }
        Some(bar)
    }

    fn send(&self, message: u32, rc: RECT) -> Option<RECT> {
        let mut data = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: self.hwnd,
            uCallbackMessage: APPBAR_EVENT,
            uEdge: self.edge,
            rc,
            ..Default::default()
        };
        // SAFETY: The shell copies a sized structure with our own window handle.
        (unsafe { SHAppBarMessage(message, &mut data) } != 0).then_some(data.rc)
    }

    fn position(&mut self, monitor: RECT) -> bool {
        let Some(desired) = edge_rect(monitor, self.edge, self.width) else {
            return false;
        };
        let Some(query) = self.send(ABM_QUERYPOS, desired) else {
            return false;
        };
        let Some(bounds) = edge_rect(query, self.edge, self.width) else {
            return false;
        };
        if bounds == self.bounds {
            return true;
        }
        if bounds.left < monitor.left
            || bounds.top < monitor.top
            || bounds.right > monitor.right
            || bounds.bottom > monitor.bottom
        {
            return false;
        }
        let Some(r) = self.send(ABM_SETPOS, bounds) else {
            return false;
        };
        // SAFETY: Only position our reservation proxy and never activate it.
        if unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
            )
        }
        .is_err()
        {
            return false;
        }
        self.bounds = r;
        self.send(ABM_WINDOWPOSCHANGED, r);
        true
    }

    fn refresh(&mut self, monitor: RECT) {
        let mut msg = MSG::default();
        let mut changed = false;
        // SAFETY: Filter to our callback and this proxy. Leave the emergency shortcut alone.
        while unsafe {
            PeekMessageW(
                &mut msg,
                Some(self.hwnd),
                APPBAR_EVENT,
                APPBAR_EVENT,
                PM_REMOVE,
            )
        }
        .as_bool()
        {
            changed |= msg.wParam.0 == ABN_POSCHANGED as usize;
        }
        if changed && !self.position(monitor) {
            crate::diagnostics::failure("guardian.appbar_position", self.edge.into());
        }
    }
}

impl Drop for AppBar {
    fn drop(&mut self) {
        self.send(ABM_REMOVE, self.bounds);
        // SAFETY: The supervisor creates and owns this window, including on error paths.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn edge_rect(mut rect: RECT, edge: u32, width: i32) -> Option<RECT> {
    if width <= 0 {
        return None;
    }
    match edge {
        ABE_TOP => rect.bottom = rect.top.checked_add(width)?,
        ABE_LEFT => rect.right = rect.left.checked_add(width)?,
        ABE_RIGHT => rect.left = rect.right.checked_sub(width)?,
        _ => return None,
    }
    (rect.right > rect.left && rect.bottom > rect.top).then_some(rect)
}

#[derive(Clone, Copy, PartialEq)]
struct Request {
    id: isize,
    monitor: RECT,
    hwnd: HWND,
    insets: Insets,
    tray: Option<RECT>,
}

impl Request {
    // Compare only geometry supplied by Glass. rcWork is an output, and may
    // be changed independently by Explorer or a third-party desktop toolbar.
    fn matches(&self, id: isize, monitor: RECT, hwnd: HWND, insets: Insets) -> bool {
        self.id == id && self.monitor == monitor && self.hwnd == hwnd && self.insets == insets
    }
}

#[derive(Default)]
pub(super) struct Reservations {
    current: Vec<Request>,
    next: Vec<Request>,
    fixed: Vec<(isize, AppBar)>,
    saved: Vec<Saved>,
}

impl Reservations {
    pub(super) fn restore(&mut self) -> bool {
        let mut batch = WorkAreaBatch::capture(self.current.iter().map(|r| r.id));
        self.saved.retain(|s| !s.restore(&mut batch));
        self.fixed.clear();
        self.current.clear();
        self.saved.is_empty()
    }

    pub(super) fn sync(&mut self, overlays: &[Window], bars: &[Window]) {
        self.next.clear();
        for &window in overlays {
            if !window.ready() {
                continue;
            }
            let Some(insets) = read(window.hwnd, REQUEST) else {
                continue;
            };
            let id = window.display();
            let Some(m) = info(id) else { continue };
            if self.next.iter().any(|r| r.id == id) {
                continue;
            }
            if let Some(prev) = self
                .current
                .iter()
                .find(|r| r.matches(id, m.rcMonitor, window.hwnd, insets))
            {
                self.next.push(*prev);
                continue;
            }
            let tray = bars.iter().find(|b| b.display() == id).and_then(|b| {
                let mut r = RECT::default();
                // SAFETY: Read only the hidden Explorer taskbar's rectangle.
                unsafe { GetWindowRect(b.hwnd, &mut r) }.ok().map(|_| r)
            });
            if plan(m.rcMonitor, m.rcWork, tray, insets).is_some() {
                self.next.push(Request {
                    id,
                    monitor: m.rcMonitor,
                    hwnd: window.hwnd,
                    insets,
                    tray,
                });
            }
        }
        if self.next == self.current {
            let mut retry = None;
            for (id, bar) in &mut self.fixed {
                if let Some(r) = self.current.iter().find(|r| r.id == *id) {
                    bar.refresh(r.monitor);
                }
            }
            let now = Instant::now();
            self.saved.retain_mut(|s| {
                let Some(m) = info(s.id) else { return false };
                match s.review(&m, now) {
                    Recheck::Stable | Recheck::Wait => true,
                    Recheck::Retry => self.current.iter().find(|r| r.id == s.id).is_some_and(|r| {
                        let batch = retry.get_or_insert_with(|| {
                            WorkAreaBatch::capture(self.current.iter().map(|r| r.id))
                        });
                        s.apply(r.hwnd, batch)
                    }),
                    Recheck::Yield => false,
                    Recheck::Refused => {
                        crate::diagnostics::failure(
                            "guardian.work_area_reverted",
                            i64::from(s.applied.bottom - m.rcWork.bottom),
                        );
                        false
                    }
                }
            });
            return;
        }

        let mut batch = WorkAreaBatch::capture(self.current.iter().chain(&self.next).map(|r| r.id));
        // Update fixed edges before reclaiming the hidden Explorer strip.
        // A shell appbar change can recalculate work areas on every screen.
        // Do not chase a rejected request on every supervisor heartbeat.
        self.saved.retain(|s| !s.restore(&mut batch));
        if !self.saved.is_empty() {
            crate::diagnostics::failure("guardian.work_area_restore", 1);
            return;
        }
        self.fixed.retain(|(id, _)| {
            self.current
                .iter()
                .any(|old| old.id == *id && self.next.contains(old))
        });
        for r in &self.next {
            if self.current.contains(r) {
                continue;
            }
            let [left, top, right, _] = r.insets.0;
            for (edge, size) in [(ABE_TOP, top), (ABE_LEFT, left), (ABE_RIGHT, right)] {
                if size > 0 {
                    if let Some(bar) = AppBar::attach(r.monitor, edge, size) {
                        self.fixed.push((r.id, bar));
                    } else {
                        crate::diagnostics::failure("guardian.appbar_register", i64::from(edge));
                    }
                }
            }
        }
        std::mem::swap(&mut self.current, &mut self.next);
        for r in &self.current {
            let Some(m) = info(r.id).filter(|m| m.rcMonitor == r.monitor) else {
                continue;
            };
            let Some(target) = plan(r.monitor, m.rcWork, r.tray, r.insets) else {
                continue;
            };
            if target == m.rcWork {
                continue;
            }
            if !write(r.hwnd, ORIGINAL, Insets::between(r.monitor, m.rcWork)) {
                continue;
            }
            let mut saved = Saved {
                id: r.id,
                monitor: r.monitor,
                original: m.rcWork,
                applied: target,
                reverted_at: None,
                retried: false,
            };
            if !saved.apply(r.hwnd, &mut batch) {
                // A shell update may still be settling. Retry only if Windows
                // continues to report exactly the original reservation.
                saved.reverted_at = Some(Instant::now());
            }
            self.saved.push(saved);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_area_notification_reaches_a_separate_window_thread() {
        // Only address this message-only test window. Never broadcast to the
        // desktop or change a real work area during the offline suite.
        // SAFETY: Built-in class owned, pumped and destroyed by this thread.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("STATIC"),
                None,
                WS_DISABLED,
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .unwrap();
        let handle = hwnd.0 as isize;
        let sender = std::thread::spawn(move || notify_work_area(HWND(handle as *mut _)));
        // SAFETY: PeekMessage dispatches synchronous sends on this window's
        // thread. The sender finishes before the handle can be destroyed.
        unsafe {
            let mut msg = MSG::default();
            while !sender.is_finished() {
                let _ = PeekMessageW(&mut msg, Some(hwnd), 0, 0, PM_REMOVE);
                std::thread::sleep(Duration::from_millis(1));
            }
            DestroyWindow(hwnd).unwrap();
        }
        assert_eq!(sender.join().unwrap(), Ok(()));
    }

    #[test]
    fn fixed_edges_follow_monitor_coordinates_and_reject_invalid_edges() {
        for x in [-1920, 0, 2560] {
            let monitor = RECT {
                left: x,
                top: -180,
                right: x + 1920,
                bottom: 900,
            };
            assert_eq!(
                edge_rect(monitor, ABE_TOP, 36),
                Some(RECT {
                    bottom: -144,
                    ..monitor
                })
            );
            assert_eq!(
                edge_rect(monitor, ABE_LEFT, 82),
                Some(RECT {
                    right: x + 82,
                    ..monitor
                })
            );
            assert_eq!(
                edge_rect(monitor, ABE_RIGHT, 82),
                Some(RECT {
                    left: x + 1838,
                    ..monitor
                })
            );
            assert_eq!(edge_rect(monitor, 3, 48), None);
            assert_eq!(edge_rect(monitor, ABE_TOP, 0), None);
        }
    }

    #[test]
    fn a_changed_work_area_is_not_a_new_layout_request() {
        let monitor = RECT {
            left: 2560,
            top: 0,
            right: 4480,
            bottom: 1080,
        };
        let hwnd = HWND::default();
        let insets = Insets([0, 32, 0, 0]);
        let req = Request {
            id: 2,
            monitor,
            hwnd,
            insets,
            tray: Some(RECT {
                top: 1032,
                ..monitor
            }),
        };
        let mut work = RECT {
            bottom: 1032,
            ..monitor
        };
        for i in 0..50 {
            let area = plan(monitor, work, req.tray, insets).unwrap();
            assert_eq!(area, RECT { top: 32, ..monitor });
            assert!(req.matches(2, monitor, hwnd, insets));
            work = if i % 2 == 0 {
                area
            } else {
                RECT {
                    bottom: 1032,
                    ..monitor
                }
            };
        }
        assert!(!req.matches(2, monitor, hwnd, Insets([82, 36, 0, 0])));
        assert!(!req.matches(2, RECT { left: 0, ..monitor }, hwnd, insets));
    }

    #[test]
    fn two_monitors_can_recover_a_single_shell_reset_without_an_endless_loop() {
        let start = Instant::now();
        for (x, w, h) in [(0, 2560, 1440), (2560, 1920, 1080)] {
            for top in [0, 32, 36, 46] {
                let monitor = RECT {
                    left: x,
                    top: 0,
                    right: x + w,
                    bottom: h,
                };
                let original = RECT {
                    top,
                    bottom: h - 48,
                    ..monitor
                };
                let tray = RECT {
                    top: h - 48,
                    ..monitor
                };
                let applied = plan(monitor, original, Some(tray), Insets([0, top, 0, 0])).unwrap();
                assert_eq!(applied, RECT { top, ..monitor });
                let mut saved = Saved {
                    id: 1,
                    monitor,
                    original,
                    applied,
                    reverted_at: None,
                    retried: false,
                };
                let mut m = MONITORINFO {
                    rcMonitor: monitor,
                    rcWork: applied,
                    ..Default::default()
                };
                assert_eq!(saved.review(&m, start), Recheck::Stable);
                m.rcWork = original;
                assert_eq!(saved.review(&m, start), Recheck::Wait);
                assert_eq!(
                    saved.review(&m, start + Duration::from_millis(300)),
                    Recheck::Retry
                );
                m.rcWork = applied;
                assert_eq!(
                    saved.review(&m, start + Duration::from_secs(1)),
                    Recheck::Stable
                );
                m.rcWork = original;
                assert_eq!(
                    saved.review(&m, start + Duration::from_secs(2)),
                    Recheck::Refused
                );
                m.rcWork.left += 1;
                assert_eq!(
                    saved.review(&m, start + Duration::from_secs(3)),
                    Recheck::Yield
                );
            }
        }
    }

    #[test]
    fn request_roundtrips_and_never_treats_no_property_as_a_request() {
        for a in [
            Insets([0; 4]),
            Insets([96, 48, 0, 0]),
            Insets([0, 52, 112, 61]),
        ] {
            assert_eq!(Insets::unpack(a.pack().unwrap()), Some(a));
        }
        assert_eq!(Insets::unpack(0), None);
        assert_eq!(Insets([0, -1, 0, 0]).pack(), None);
    }

    #[test]
    fn only_the_matching_tray_can_release_the_bottom_strip() {
        for left in [-1920, 0, 2560] {
            let m = RECT {
                left,
                top: -40,
                right: left + 1920,
                bottom: 1040,
            };
            let original = RECT { bottom: 992, ..m };
            let tray = RECT { top: 992, ..m };
            let mac = Insets([0, 40, 0, 0]);
            assert_eq!(
                plan(m, original, Some(tray), mac),
                Some(RECT { top: 0, ..m })
            );
            assert_eq!(
                plan(m, original, None, mac),
                Some(RECT { top: 0, ..original })
            );
            assert_eq!(
                plan(m, original, Some(RECT { top: 980, ..tray }), mac),
                Some(RECT { top: 0, ..original })
            );
            assert_eq!(plan(m, original, Some(tray), Insets([0; 4])), Some(m));
            let linux = Insets([82, 36, 0, 0]);
            let applied = plan(m, original, Some(tray), linux).unwrap();
            assert_eq!(
                applied,
                RECT {
                    top: -4,
                    left: left + 82,
                    ..m
                }
            );
            assert_eq!(plan(m, original, Some(tray), Insets([0, 830, 0, 0])), None);
            let saved = Saved {
                id: 1,
                monitor: m,
                original,
                applied,
                reverted_at: None,
                retried: false,
            };
            let mut now = MONITORINFO {
                rcMonitor: m,
                rcWork: applied,
                ..Default::default()
            };
            assert!(saved.owns(&now));
            now.rcWork.left += 1;
            assert!(!saved.owns(&now));
            now.rcWork = applied;
            now.rcMonitor.top += 1;
            assert!(!saved.owns(&now));
        }
    }
}
