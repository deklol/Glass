//! Process-lifetime Alt+Tab. A dedicated message loop keeps rendering, COM
//! and file dialogs off the input path. Only switch commands reach the UI.
use super::*;
use std::{
    cell::OnceCell,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
    },
    thread::{self, JoinHandle},
};
use windows::Win32::System::{SystemInformation::GetTickCount64, Threading::GetCurrentThreadId};

// Normal UI timers wake within one second. A minimized host sleeps without a
// timer until input. Its first request starts the same responsiveness check.
struct Health {
    live: AtomicBool,
    deadline: AtomicU64,
}

impl Health {
    fn responsive(&self, now: u64) -> bool {
        let deadline = self.deadline.load(Ordering::Acquire);
        if deadline == u64::MAX {
            let _ = self.deadline.compare_exchange(
                deadline,
                now.saturating_add(2000),
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
        now <= deadline
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Begin { reverse: bool, foreground: isize },
    Step(bool),
    Accept,
    Cancel,
}

#[derive(Default, Clone, Copy)]
struct Gesture {
    held: bool,
    tab: bool,
    escape: bool,
}

impl Gesture {
    fn tab(&mut self, reverse: bool, foreground: isize) -> Command {
        self.tab = true;
        if std::mem::replace(&mut self.held, true) {
            Command::Step(reverse)
        } else {
            Command::Begin {
                reverse,
                foreground,
            }
        }
    }

    fn finish(&mut self, cancel: bool) -> Option<Command> {
        std::mem::take(&mut self.held).then_some(if cancel {
            Command::Cancel
        } else {
            Command::Accept
        })
    }
}

struct Input {
    host: isize,
    ui: u32,
    commands: SyncSender<(Instant, Command)>,
    gesture: Cell<Gesture>,
    health: Arc<Health>,
}

thread_local! {
    static INPUT: OnceCell<Input> = const { OnceCell::new() };
}

fn down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: Inspect modifier state only while resolving this shortcut.
    unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}

fn eligible(flags: KBDLLHOOKSTRUCT_FLAGS, ctrl: bool, win: bool) -> bool {
    flags.contains(LLKHF_ALTDOWN) && !flags.contains(LLKHF_INJECTED) && !ctrl && !win
}

impl Input {
    fn route(&self, key: VIRTUAL_KEY, flags: KBDLLHOOKSTRUCT_FLAGS) -> bool {
        if !self.health.live.load(Ordering::Acquire) || flags.contains(LLKHF_INJECTED) {
            return false;
        }
        let mut gesture = self.gesture.get();
        let up = flags.contains(LLKHF_UP);
        let (command, consume) = match key {
            VK_TAB if up => (None, std::mem::take(&mut gesture.tab)),
            VK_ESCAPE if up => (None, std::mem::take(&mut gesture.escape)),
            VK_TAB if eligible(flags, down(VK_CONTROL), down(VK_LWIN) || down(VK_RWIN)) => {
                let mut ui = GUITHREADINFO {
                    cbSize: size_of::<GUITHREADINFO>() as u32,
                    ..Default::default()
                };
                // SAFETY: Query a sized local buffer and a borrowed host.
                // Native menus, drags and modal dialogs keep system switching.
                let foreground = unsafe {
                    if !self.health.responsive(GetTickCount64())
                        || !IsWindowEnabled(HWND(self.host as *mut _)).as_bool()
                        || GetGUIThreadInfo(self.ui, &mut ui).is_err()
                        || ui.flags.0 & (GUI_INMOVESIZE | GUI_INMENUMODE).0 != 0
                        || (!gesture.held && !ui.hwndCapture.is_invalid())
                    {
                        if gesture.held {
                            self.health.live.store(false, Ordering::Release);
                        }
                        return false;
                    }
                    GetForegroundWindow()
                };
                if foreground.is_invalid() {
                    return false;
                }
                let foreground = foreground.0 as isize;
                (Some(gesture.tab(down(VK_SHIFT), foreground)), true)
            }
            VK_ESCAPE if gesture.held || gesture.escape => {
                gesture.escape = true;
                (gesture.finish(true), true)
            }
            VK_LMENU | VK_RMENU | VK_MENU if up && gesture.held => {
                if (key == VK_LMENU && down(VK_RMENU)) || (key == VK_RMENU && down(VK_LMENU)) {
                    return false;
                }
                // Always propagate modifier releases, even when committing.
                (gesture.finish(false), false)
            }
            VK_TAB if gesture.held => (gesture.finish(true), false),
            _ => return false,
        };
        if let Some(command) = command {
            // Post only a wake-up, never a command decoded from a window message.
            if self.commands.try_send((Instant::now(), command)).is_err()
                // SAFETY: The UI owns this window for the listener's lifetime.
                || unsafe { PostMessageW(Some(HWND(self.host as *mut _)), WM_NULL, WPARAM(0), LPARAM(0)) }.is_err()
            {
                self.health.live.store(false, Ordering::Release);
                return false;
            }
        }
        self.gesture.set(gesture);
        consume
    }
}

unsafe extern "system" fn shortcut(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && l.0 != 0 {
        // SAFETY: For HC_ACTION Windows lends this structure for the callback.
        let event = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
        let key = VIRTUAL_KEY(event.vkCode as u16);
        if matches!(key, VK_TAB | VK_MENU | VK_LMENU | VK_RMENU | VK_ESCAPE)
            && INPUT.with(|slot| {
                slot.get()
                    .is_some_and(|input| input.route(key, event.flags))
            })
        {
            return LRESULT(1);
        }
    }
    // SAFETY: Preserve the unmodified callback arguments for the chain.
    unsafe { CallNextHookEx(None, code, w, l) }
}

struct Listener {
    health: Arc<Health>,
    commands: Receiver<(Instant, Command)>,
    thread: Option<JoinHandle<()>>,
    id: u32,
}

impl Listener {
    fn start(host: HWND) -> Option<Self> {
        let (sender, commands) = sync_channel(32);
        let (ready, started) = sync_channel(1);
        let health = Arc::new(Health {
            live: AtomicBool::new(true),
            deadline: AtomicU64::new(u64::MAX),
        });
        let input = Input {
            host: host.0 as isize,
            // SAFETY: start runs on the STA that owns the host.
            ui: unsafe { GetCurrentThreadId() },
            commands: sender,
            gesture: Cell::default(),
            health: health.clone(),
        };
        let worker = health.clone();
        let thread = thread::Builder::new()
            .name("Glass Alt+Tab".into())
            .spawn(move || {
                INPUT.with(|slot| {
                    let _ = slot.set(input);
                });
                // SAFETY: Create the queue before publishing its thread ID. The
                // low-level callback runs here in Glass. Owned unhooks on exit.
                unsafe {
                    let mut msg = MSG::default();
                    let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                    let Ok(module) = GetModuleHandleW(None) else {
                        return;
                    };
                    let Ok(hook) =
                        SetWindowsHookExW(WH_KEYBOARD_LL, Some(shortcut), Some(module.into()), 0)
                    else {
                        return;
                    };
                    let hook = Owned::new(hook);
                    crate::diagnostics::record("shortcut.installed", 1);
                    if ready.send(GetCurrentThreadId()).is_err() {
                        return;
                    }
                    while worker.live.load(Ordering::Acquire) {
                        // GetMessage blocks until a wake-up and dispatches the
                        // callback on this thread. Quit and errors both unhook.
                        if GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
                            break;
                        }
                    }
                    // Keep the RAII fallback on error, including early returns.
                    let released = UnhookWindowsHookEx(*hook).is_ok();
                    if released {
                        std::mem::forget(hook);
                    }
                    crate::diagnostics::record("shortcut.released", i64::from(released));
                }
            })
            .ok()?;
        let id = started.recv().ok()?;
        Some(Self {
            health,
            commands,
            thread: Some(thread),
            id,
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.health.live.store(false, Ordering::Release);
        let Some(thread) = self.thread.take() else {
            return;
        };
        if thread.is_finished()
            // SAFETY: Wake the installer so it drops its own hook. A stale
            // thread ID only receives a parameterless no-op.
            || unsafe { PostThreadMessageW(self.id, WM_NULL, WPARAM(0), LPARAM(0)) }.is_ok()
        {
            let _ = thread.join();
        }
    }
}

#[derive(Default)]
pub(super) struct Shortcut {
    requested: bool,
    listener: Option<Listener>,
}

impl Shortcut {
    // One attempt per enable. Refusal must never block the ordinary Switch action.
    pub fn sync(&mut self, host: HWND, enabled: bool) -> bool {
        if self.requested == enabled {
            return true;
        }
        self.requested = enabled;
        self.listener = if enabled { Listener::start(host) } else { None };
        !enabled || self.listener.is_some()
    }

    pub fn poll(&mut self, hidden: bool) -> std::result::Result<Option<(Instant, Command)>, ()> {
        let Some(listener) = &self.listener else {
            return Ok(None);
        };
        if listener.health.live.load(Ordering::Acquire) {
            let deadline = if hidden {
                u64::MAX
            } else {
                // SAFETY: The system uptime query has no arguments or ownership.
                unsafe { GetTickCount64() }.saturating_add(2000)
            };
            listener.health.deadline.store(deadline, Ordering::Release);
            match listener.commands.try_recv() {
                Ok((at, action)) if at.elapsed() < Duration::from_millis(500) => {
                    return Ok(Some((at, action)));
                }
                Err(TryRecvError::Empty) => return Ok(None),
                _ => {}
            }
        }
        // A delayed or broken queue must never activate a stale selection.
        self.listener = None;
        Err(())
    }
}

type Target = (isize, u64);

fn selected(app: &impl Host) -> Option<Target> {
    app.switch_target().map(|w| (w.id, w.preview_identity()))
}

fn can_commit(armed: Option<Target>, current: Option<Target>, focused: bool) -> bool {
    focused && armed.is_some() && armed == current
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum OpenError {
    Hidden,
    Desktop,
    Changed,
    Denied,
}

impl OpenError {
    pub fn report(self, shortcut: &mut Shortcut, app: &mut impl Host) {
        let (event, reason) = match self {
            Self::Hidden => ("switch.hidden", "Glass is hidden"),
            Self::Desktop => ("switch.desktop", "Glass is unavailable on this desktop"),
            Self::Changed => {
                diagnostics::record("switch.origin_changed", 0);
                return;
            }
            Self::Denied => ("switch.denied", "Windows denied focus"),
        };
        diagnostics::record(event, 0);
        if self == Self::Denied && app.overlay().is_some() {
            app.warn("Windows denied focus. Glass Alt + Tab is still active.");
            return;
        }
        shortcut.listener = None;
        app.warn(&format!("{reason}. Windows keeps Alt + Tab."));
    }
}

// The desktop bar is a tool window, which need not have a shell application
// view. Check whether DWM actually presents that surface. The ordinary preview
// and every foreign activation still require virtual-desktop membership.
fn check_host(hwnd: HWND, overlay: bool) -> std::result::Result<(), OpenError> {
    if !overlay {
        return crate::sources::on_current_desktop(hwnd)
            .then_some(())
            .ok_or(OpenError::Desktop);
    }
    let mut cloaked = 0u32;
    // SAFETY: The active surface belongs to this UI thread. DWM writes a DWORD
    // into the supplied buffer and does not retain it.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool()
            || IsIconic(hwnd).as_bool()
            || DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&raw mut cloaked).cast(),
                size_of::<u32>() as u32,
            )
            .is_err()
            || cloaked != 0
        {
            return Err(OpenError::Hidden);
        }
    }
    Ok(())
}

type Origin = (HWND, u64);

fn foreground_app() -> Option<Origin> {
    // SAFETY: Borrow only the current foreground window.
    let hwnd = unsafe { GetForegroundWindow() };
    Some((hwnd, crate::sources::window_owner(hwnd)?.identity()))
}

fn passive_origin(
    overlay: bool,
    previous: Option<Origin>,
    current: Option<Origin>,
) -> std::result::Result<Origin, OpenError> {
    let captured = previous.filter(|_| overlay).ok_or(OpenError::Denied)?;
    current
        .filter(|&now| now == captured)
        .ok_or(OpenError::Changed)
}

pub(super) struct Held {
    previous: Option<overlay::Previous>,
    passive: Option<Origin>,
    target: Option<Target>,
    minimized: bool,
}

impl Held {
    pub fn begin(
        hwnd: HWND,
        app: &mut impl Host,
        previous: Option<overlay::Previous>,
        foreground: isize,
        reverse: bool,
    ) -> std::result::Result<Self, OpenError> {
        let overlay = app.overlay().is_some();
        check_host(hwnd, overlay)?;
        // SAFETY: Only restore our own preview. Respect foreground denial.
        unsafe {
            let origin = GetForegroundWindow();
            if origin.0 as isize != foreground {
                return Err(OpenError::Changed);
            }
            let minimized = IsIconic(hwnd).as_bool();
            if minimized {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let mut passive = None;
            if GetForegroundWindow() != hwnd
                && !SetForegroundWindow(hwnd).as_bool()
                && GetForegroundWindow() != hwnd
            {
                if minimized {
                    let _ = ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
                }
                // A topmost bar can display the switcher without keyboard
                // focus. Keep the current app focused until Alt is released.
                let captured = previous.as_ref().map(|app| {
                    let (handle, owner) = app.identity();
                    (handle, owner.identity())
                });
                passive = Some(passive_origin(overlay, captured, foreground_app())?);
                diagnostics::record("switch.passive", 1);
            }
            app.switch(reverse, foreground);
            Ok(Self {
                previous,
                passive,
                target: selected(app),
                minimized,
            })
        }
    }

    pub fn arm(&mut self, app: &impl Host) {
        self.target = selected(app);
    }

    pub fn focused(&self, hwnd: HWND) -> bool {
        match self.passive {
            Some(origin) => foreground_app() == Some(origin),
            // SAFETY: Only this surface may own focus in active mode.
            None => unsafe { GetForegroundWindow() == hwnd },
        }
    }

    pub fn finish(self, hwnd: HWND, app: &mut impl Host, released: Option<Instant>) {
        let accept = released.is_some();
        // A refresh can clamp the highlighted index to a different window.
        // Only an explicit navigation action may arm that new target.
        let focused = self.focused(hwnd);
        let origin = self.passive.map_or(hwnd, |(origin, _)| origin);
        let commit = accept && can_commit(self.target, selected(app), focused);
        let activated = app
            .switch_target()
            .filter(|window| {
                commit
                    && (crate::sources::activate_from(window, Some(origin))
                        || crate::sources::is_foreground(window))
            })
            .map(|window| window.id);
        match (released, activated) {
            (Some(at), Some(_)) => {
                crate::diagnostics::switch(at.elapsed());
                crate::diagnostics::record("switch.activated", 1);
            }
            (Some(_), None) => crate::diagnostics::record("switch.rejected", 0),
            _ => crate::diagnostics::record("switch.cancelled", 0),
        }
        let showing = app.switching();
        if showing
            && commit
            && self.passive.is_some()
            && activated.is_none()
            && foreground_app() == self.passive
        {
            diagnostics::record("switch.awaiting_click", 1);
            app.warn("Click a window to switch. Windows refused keyboard focus.");
            return;
        }
        if showing {
            app.finish_switch(activated);
        }
        if showing
            && activated.is_none()
            && self.passive.is_none()
            && let Some(previous) = self.previous
            && !previous.restore(hwnd)
        {
            app.warn("Windows could not restore the previous focus");
        }
        if self.minimized {
            // SAFETY: Restore only the preview minimized before this gesture.
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
            }
        }
        if accept && showing && focused && activated.is_none() {
            app.warn("Window unavailable or changed. Switch cancelled.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passive_switching_requires_the_same_foreground_app_and_an_overlay() {
        let origin = (HWND_MESSAGE, 123);
        let app = Some(origin);
        assert_eq!(passive_origin(true, app, app), Ok(origin));
        assert_eq!(passive_origin(false, app, app), Err(OpenError::Denied));
        assert_eq!(passive_origin(true, None, app), Err(OpenError::Denied));
        for changed in [None, Some((origin.0, 124)), Some((HWND::default(), 123))] {
            assert_eq!(passive_origin(true, app, changed), Err(OpenError::Changed));
        }
    }

    #[test]
    fn invalid_overlay_never_requests_focus() {
        assert_eq!(check_host(HWND::default(), true), Err(OpenError::Hidden));
    }

    #[test]
    fn release_never_commits_a_recycled_or_disappearing_target() {
        let target = Some((4, 123));
        assert!(can_commit(target, target, true));
        assert!(!can_commit(target, Some((4, 124)), true));
        assert!(!can_commit(target, Some((5, 123)), true));
        assert!(!can_commit(target, None, true));
        assert!(!can_commit(None, None, true));
        assert!(!can_commit(target, target, false));
    }

    #[test]
    fn a_second_chord_from_the_same_window_still_belongs_to_glass() {
        let mut gesture = Gesture::default();
        for _ in 0..2 {
            assert_eq!(
                gesture.tab(false, 42),
                Command::Begin {
                    reverse: false,
                    foreground: 42
                }
            );
            assert_eq!(gesture.tab(true, 42), Command::Step(true));
            assert_eq!(gesture.finish(false), Some(Command::Accept));
        }
    }

    #[test]
    fn an_idle_minimized_host_gets_one_bounded_opportunity_to_wake() {
        let health = Health {
            live: AtomicBool::new(true),
            deadline: AtomicU64::new(u64::MAX),
        };
        assert!(health.responsive(9000));
        assert!(health.responsive(10999));
        assert!(!health.responsive(11001));
        assert!(!health.responsive(12000));
    }

    #[test]
    fn unrelated_chords_and_synthetic_events_pass_through() {
        assert!(eligible(LLKHF_ALTDOWN, false, false));
        assert!(!eligible(LLKHF_ALTDOWN, true, false));
        assert!(!eligible(LLKHF_ALTDOWN, false, true));
        assert!(!eligible(LLKHF_ALTDOWN | LLKHF_INJECTED, false, false));
        assert!(!eligible(KBDLLHOOKSTRUCT_FLAGS(0), false, false));
    }

    #[test]
    fn reverse_steps_escape_and_rapid_reentry_have_one_terminal_action() {
        let mut held = Gesture::default();
        assert_eq!(held.finish(false), None);
        assert_eq!(
            held.tab(false, 7),
            Command::Begin {
                reverse: false,
                foreground: 7
            }
        );
        assert_eq!(held.tab(true, 8), Command::Step(true));
        assert_eq!(held.finish(true), Some(Command::Cancel));
        assert_eq!(held.finish(false), None);
        assert_eq!(
            held.tab(true, 8),
            Command::Begin {
                reverse: true,
                foreground: 8
            }
        );
        assert_eq!(held.finish(false), Some(Command::Accept));
        assert_eq!(held.finish(false), None);
    }
}
