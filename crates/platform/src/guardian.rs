//! Packaged launches and portable trials share a desktop supervisor.
//! Only the supervisor hides taskbars. It outlives a failed UI process.
pub mod tray;
pub(crate) mod work_area;
use std::{
    env,
    ffi::OsString,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::PathBuf,
    process::{Child, Command, ExitCode},
    sync::OnceLock,
    thread::sleep,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{
            ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WAIT_FAILED, WAIT_TIMEOUT,
            WPARAM,
        },
        Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow},
        System::Threading::{
            CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, OpenProcess,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, SetEvent,
            WaitForMultipleObjects, WaitForSingleObject,
        },
        UI::{
            Input::KeyboardAndMouse::{
                MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
                VK_R,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

const PRIMARY: PCWSTR = w!("Shell_TrayWnd");
const SECONDARY: PCWSTR = w!("Shell_SecondaryTrayWnd");
const GLASS: PCWSTR = w!("Glass.Preview");
const STEP: Duration = Duration::from_millis(100);
// A failed save or dispatcher teardown after an explicit quit is an error,
// but must never launch another desktop over the user's restored taskbar.
const QUIT_FAILED: u8 = 70;

// The packaged supervisor owns Ctrl+Alt+Shift+R. The UI's existing G chord
// can still request an ordinary exit, but this one survives a frozen UI.
struct Emergency;

impl Emergency {
    const ID: i32 = 0x4752;

    fn register() -> io::Result<Self> {
        // SAFETY: Register only on this supervisor thread, without a target HWND.
        unsafe {
            RegisterHotKey(
                None,
                Self::ID,
                MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
                u32::from(VK_R.0),
            )?;
        }
        Ok(Self)
    }

    fn requested(&self) -> bool {
        let mut msg = MSG::default();
        // SAFETY: Only this supervisor pumps its own thread hotkey. Also
        // honour WM_QUIT, which Windows delivers regardless of the filter.
        unsafe {
            PeekMessageW(&mut msg, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE).as_bool()
                && (msg.message == WM_QUIT || msg.wParam.0 == Self::ID as usize)
        }
    }
}

impl Drop for Emergency {
    fn drop(&mut self) {
        // SAFETY: Only constructed after registration on this thread.
        if let Err(error) = unsafe { UnregisterHotKey(None, Self::ID) } {
            crate::diagnostics::failure("guardian.shortcut_release", i64::from(error.code().0));
        }
    }
}

#[derive(Clone, Copy)]
struct Window {
    hwnd: HWND,
    pid: u32,
    class: PCWSTR,
}

fn owner(hwnd: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: Read-only desktop query. Windows fills a local process ID.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid
}

fn windows(class: PCWSTR, pid: u32) -> Vec<Window> {
    let mut result = Vec::new();
    let mut after = None;
    let mut seen = std::collections::HashSet::new();
    loop {
        // SAFETY: Static, terminated class strings. Borrow top-level handles only.
        let Ok(hwnd) = (unsafe { FindWindowExW(None, after, class, None) }) else {
            break;
        };
        // A z-order change can revisit an HWND mid-enumeration. Do not impose
        // an arbitrary limit on legitimate display or widget window counts.
        if !seen.insert(hwnd.0 as isize) {
            break;
        }
        if pid != 0 && owner(hwnd) == pid {
            result.push(Window { hwnd, pid, class });
        }
        after = Some(hwnd);
    }
    result
}

pub(crate) fn unique_window(class: PCWSTR, pid: u32) -> Option<HWND> {
    match windows(class, pid).as_slice() {
        [window] if window.current() => Some(window.hwnd),
        _ => None,
    }
}

fn taskbars() -> Vec<Window> {
    // SAFETY: The shell desktop HWND is borrowed. Ignore any unrelated lookalikes.
    let shell = owner(unsafe { GetShellWindow() });
    let mut bars = windows(PRIMARY, shell);
    if bars.len() != 1 {
        return Vec::new();
    }
    bars.extend(windows(SECONDARY, shell));
    bars
}

impl Window {
    fn current(self) -> bool {
        let mut actual = [0u16; 64];
        // SAFETY: Class is a static string and the result is bounded by the buffer.
        unsafe {
            let n = GetClassNameW(self.hwnd, &mut actual);
            n > 0 && actual[..n as usize] == *self.class.as_wide() && owner(self.hwnd) == self.pid
        }
    }

    fn visible(self) -> bool {
        // SAFETY: Borrowed HWND, no retained pointers.
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }

    fn display(self) -> isize {
        // SAFETY: MonitorFromWindow borrows the HWND. Null means no coverage.
        unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONULL).0 as isize }
    }

    fn ready(self) -> bool {
        // SAFETY: Read-only queries for the child UI, never the shell.
        unsafe {
            self.current()
                && self.visible()
                && GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0
                && !IsHungAppWindow(self.hwnd).as_bool()
        }
    }

    fn set_visible(self, visible: bool) {
        if self.current() && self.visible() != visible {
            // SAFETY: Rechecked Explorer taskbar. Change only visibility,
            // preserving placement, activation and the original z-order.
            unsafe {
                let change = if visible {
                    SWP_SHOWWINDOW
                } else {
                    SWP_HIDEWINDOW
                };
                if let Err(error) = SetWindowPos(
                    self.hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    change
                        | SWP_NOMOVE
                        | SWP_NOSIZE
                        | SWP_NOACTIVATE
                        | SWP_NOZORDER
                        | SWP_NOOWNERZORDER,
                ) {
                    eprintln!("Visibility request failed: {:?}", error.code());
                    if visible {
                        let _ = ShowWindowAsync(self.hwnd, SW_SHOWNOACTIVATE);
                    }
                }
            }
        }
    }
}

// Report the first missing surface without recording process names or window titles.
fn coverage(bars: &[Window], overlays: &[Window]) -> Result<(), &'static str> {
    if bars.is_empty() {
        return Err("guardian.no_taskbar");
    }
    for bar in bars {
        if !bar.current() {
            return Err("guardian.taskbar_replaced");
        }
        let display = bar.display();
        if display == 0 {
            return Err("guardian.no_monitor");
        }
        let mut matching = overlays
            .iter()
            .filter(|o| o.display() == display)
            .peekable();
        if matching.peek().is_none() {
            return Err("guardian.no_overlay");
        }
        if !matching.any(|o| o.ready()) {
            return Err("guardian.overlay_unready");
        }
    }
    Ok(())
}

fn restore(bars: &[Window]) -> bool {
    for _ in 0..20 {
        if bars.iter().all(|b| !b.current() || b.visible()) {
            return true;
        }
        for bar in bars {
            bar.set_visible(true);
        }
        sleep(STEP);
    }
    bars.iter().all(|b| !b.current() || b.visible())
}

struct Hidden(Vec<Window>, work_area::Reservations);

impl Hidden {
    fn release(&mut self) -> io::Result<()> {
        let areas_restored = self.1.restore();
        if !restore(&self.0) {
            crate::diagnostics::failure("guardian.restore", self.0.len() as i64);
            return Err(io::Error::other("Taskbar restoration failed"));
        }
        self.0.clear();
        if !areas_restored {
            return Err(io::Error::other("Work area restoration failed"));
        }
        Ok(())
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        if !self.1.restore() {
            crate::diagnostics::failure("guardian.work_area_restore", 1);
        }
        if !self.0.is_empty() && !restore(&self.0) {
            crate::diagnostics::failure("guardian.restore_retry", self.0.len() as i64);
            eprintln!("Taskbar restoration was not confirmed.");
        }
    }
}

fn close_glass(pid: u32) {
    for window in windows(GLASS, pid) {
        if window.current() {
            // SAFETY: Both requests are asynchronous and address only the
            // verified child. Never block on or forcibly terminate a stuck UI.
            unsafe {
                let _ = ShowWindowAsync(window.hwnd, SW_HIDE);
                if let Err(error) = PostMessageW(Some(window.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))
                {
                    crate::diagnostics::failure("guardian.close", i64::from(error.code().0));
                }
            }
        }
    }
}

enum End {
    Restored,
    Emergency,
}

const STARTUP_LIMIT: Duration = Duration::from_secs(20);
const REATTACH: Duration = Duration::from_secs(2);
const WAKE_LIMIT: Duration = Duration::from_secs(120);

#[derive(Debug, PartialEq, Eq)]
enum Recovery {
    Wait,
    Refresh,
    Expired,
}

// One fixed budget per interruption, reset only by a successful handoff.
// Explorer must already be visible when entering this state.
struct CoverageWait {
    since: Instant,
    refreshed: bool,
}

impl CoverageWait {
    fn new(since: Instant) -> Self {
        Self {
            since,
            refreshed: false,
        }
    }

    fn poll(&mut self, now: Instant, limit: Duration) -> Recovery {
        let elapsed = now.saturating_duration_since(self.since);
        if elapsed >= limit {
            Recovery::Expired
        } else if limit == WAKE_LIMIT && elapsed >= REATTACH && !self.refreshed {
            self.refreshed = true;
            Recovery::Refresh
        } else {
            Recovery::Wait
        }
    }
}

fn post_display_event(overlays: &[Window], message: u32) {
    // All surfaces share one UI thread. The message carries no pointers and
    // only requests the same monitor enumeration as a Windows display change.
    if let Some(window) = overlays.iter().find(|window| window.current()) {
        // SAFETY: Revalidated child HWND. Never block on a stalled dispatcher.
        let posted = unsafe { PostMessageW(Some(window.hwnd), message, WPARAM(0), LPARAM(0)) };
        if let Err(error) = posted {
            crate::diagnostics::failure("guardian.refresh_failed", i64::from(error.code().0));
        }
    }
}

// A pulse conveys no geometry or commands. The supervisor still validates
// the child windows and reads their current requests on every wake.
fn layout_event(pid: u32) -> HSTRING {
    HSTRING::from(format!(r"Local\Glass.Layout.{pid}"))
}

fn layout_wake(pid: u32) -> Option<OwnedHandle> {
    // SAFETY: Auto-reset, non-inheritable, owned for this supervision loop.
    unsafe {
        let event = CreateEventW(None, false, false, &layout_event(pid)).ok()?;
        let existing = GetLastError() == ERROR_ALREADY_EXISTS;
        let owned = OwnedHandle::from_raw_handle(event.0);
        (!existing).then_some(owned)
    }
}

pub(crate) fn signal_layout() {
    // SAFETY: Open only our session's wake event, with no wait or read access.
    // The regular health check still catches a missed pulse at startup.
    unsafe {
        if let Ok(handle) = OpenEventW(EVENT_MODIFY_STATE, false, &layout_event(std::process::id()))
        {
            let event = OwnedHandle::from_raw_handle(handle.0);
            if let Err(e) = SetEvent(HANDLE(event.as_raw_handle())) {
                crate::diagnostics::failure("guardian.layout_signal", i64::from(e.code().0));
            }
        }
    }
}

fn supervise(
    child: &mut Child,
    mut bars: Vec<Window>,
    emergency: Option<&Emergency>,
) -> io::Result<End> {
    let _dpi = work_area::MonitorDpi::enter();
    let wake = layout_wake(child.id());
    if wake.is_none() {
        crate::diagnostics::failure("guardian.layout_wake_unavailable", 1);
    }
    let handles = [
        HANDLE(child.as_raw_handle()),
        wake.as_ref()
            .map(|h| HANDLE(h.as_raw_handle()))
            .unwrap_or_default(),
    ];
    let waits = &handles[..1 + usize::from(wake.is_some())];
    let mut hidden = Hidden(Vec::new(), Default::default());
    let started = Instant::now();
    let mut overlays = Vec::new();
    let mut attempts = 0;
    let mut next_check = started;
    let mut waiting = Some(CoverageWait::new(started));
    let mut handed_off = false;
    while child.try_wait()?.is_none() {
        if emergency.is_some_and(Emergency::requested) {
            hidden.release()?;
            return Ok(End::Emergency);
        }
        // Secondary taskbars can appear later during sign-in. Never adopt a
        // hidden bar or one on a display the child cannot cover.
        if Instant::now() >= next_check {
            for bar in taskbars() {
                if bar.visible() && !bars.iter().any(|b| b.hwnd == bar.hwnd) {
                    bars.push(bar);
                }
            }
            next_check = Instant::now() + Duration::from_secs(2);
        }
        if coverage(&bars, &overlays).is_err() {
            overlays = windows(GLASS, child.id());
            if let Err(reason) = coverage(&bars, &overlays) {
                if !hidden.0.is_empty() {
                    // A display change can replace both sets of HWNDs. Restore
                    // the old handoff before inspecting the replacement bars.
                    hidden.release()?;
                }
                attempts = 0;
                let limit = if !handed_off {
                    STARTUP_LIMIT
                } else if emergency.is_some() {
                    WAKE_LIMIT
                } else {
                    REATTACH
                };
                let now = Instant::now();
                let wait = waiting.get_or_insert_with(|| CoverageWait::new(now));
                match wait.poll(now, limit) {
                    Recovery::Expired => {
                        crate::diagnostics::failure(reason, limit.as_secs() as i64);
                        return Err(io::Error::other("Glass could not cover every taskbar"));
                    }
                    Recovery::Refresh => {
                        post_display_event(&overlays, crate::window::REFRESH_DISPLAYS)
                    }
                    Recovery::Wait => {}
                }
                sleep(if wait.refreshed { STEP } else { READINESS });
                bars = taskbars();
                continue;
            }
        }
        if hidden.0.len() < bars.len() {
            if !bars[hidden.0.len()..].iter().all(|b| b.visible()) {
                crate::diagnostics::failure("guardian.visibility_changed", bars.len() as i64);
                return Err(io::Error::other("Original taskbar visibility changed"));
            }
            hidden.0.clone_from(&bars);
        }
        // Explorer can re-show a taskbar during the initial foreground change.
        // Require a stable handoff and never fight an ongoing refusal.
        if hidden.0.iter().any(|b| b.visible()) {
            if attempts >= 6 {
                crate::diagnostics::failure("guardian.hide_refused", attempts);
                return Err(io::Error::other("Windows refused the visibility change"));
            }
            for bar in &hidden.0 {
                bar.set_visible(false);
            }
            attempts += 1;
            sleep(STEP);
        } else {
            hidden.1.sync(&overlays, &hidden.0);
            handed_off = true;
            waiting = None;
            attempts = 0;
            // SAFETY: Child and wake outlive the wait. The timeout remains
            // the fallback health check, independent of UI activity.
            let status = unsafe {
                if emergency.is_some() {
                    MsgWaitForMultipleObjectsEx(Some(waits), 300, QS_HOTKEY, MWMO_INPUTAVAILABLE)
                } else {
                    WaitForMultipleObjects(waits, false, 300)
                }
            };
            if status == WAIT_FAILED {
                return Err(io::Error::last_os_error());
            }
        }
    }
    hidden.release()?;
    handoff_result(handed_off)
}

fn handoff_result(confirmed: bool) -> io::Result<End> {
    confirmed
        .then_some(End::Restored)
        .ok_or_else(|| io::Error::other("Glass exited before handoff"))
}

pub fn trial_main() -> io::Result<ExitCode> {
    let bars = taskbars();
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--status" {
        println!(
            "Explorer taskbars: {}, visible: {}",
            bars.len(),
            bars.iter().filter(|b| b.visible()).count()
        );
        for b in bars {
            println!("display {} visible {}", b.display(), b.visible());
        }
        return Ok(ExitCode::SUCCESS);
    }
    if args.len() == 1 && args[0] == "--restore" {
        return Ok(if !bars.is_empty() && restore(&bars) {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        });
    }
    let [dir, pins] = args.as_slice() else {
        return Err(io::Error::other("Expected trial directory and pin layout"));
    };
    let dir = PathBuf::from(dir);
    let pins = PathBuf::from(pins);
    if bars.is_empty()
        || !bars.iter().all(|b| b.visible() && b.current())
        || !dir.is_absolute()
        || !pins.is_absolute()
        || dir.exists()
    {
        return Err(io::Error::other("Unsafe starting state"));
    }
    let exe = env::current_exe()?;
    let root = exe
        .parent()
        .and_then(|p| p.parent())
        .ok_or_else(|| io::Error::other("Unknown build location"))?;
    let mut command = Command::new(root.join("glass.exe"));
    command
        .current_dir(root)
        .arg("--trial")
        .arg(dir)
        .arg("--desktop")
        .arg("--alt-tab")
        .arg("--pins")
        .arg(pins);
    launch(command, bars, None)
}

fn launch(
    mut command: Command,
    bars: Vec<Window>,
    emergency: Option<&Emergency>,
) -> io::Result<ExitCode> {
    let code = run_session(
        &mut command,
        bars,
        |child, bars| supervise(child, bars, emergency),
        || {
            let emergency = emergency?;
            let bars = taskbars();
            // SAFETY: Read-only check. Never relaunch during sign-out or shutdown.
            let closing = unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0;
            (!closing
                && !bars.is_empty()
                && bars
                    .iter()
                    .all(|bar| bar.current() && bar.visible() && bar.display() != 0)
                && !emergency.requested())
            .then_some(bars)
        },
    )?;
    Ok(ExitCode::from(u8::try_from(code).unwrap_or(1)))
}

// Reuse the original executable and arguments. A second failure always
// returns to Windows. Refused startup, restoration failure and hangs never retry.
fn run_session(
    command: &mut Command,
    bars: Vec<Window>,
    mut watch: impl FnMut(&mut Child, Vec<Window>) -> io::Result<End>,
    retry_bars: impl FnOnce() -> Option<Vec<Window>>,
) -> io::Result<i32> {
    let mut run = |bars| {
        let mut child = command.spawn()?;
        let outcome = watch(&mut child, bars);
        if !matches!(outcome, Ok(End::Restored)) && child.try_wait()?.is_none() {
            close_glass(child.id());
            // Explorer has already been restored. Leave the supervisor alive
            // briefly so an orderly close does not look like a lost parent.
            // SAFETY: The process handle remains owned by this child.
            match unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), 2000) } {
                WAIT_FAILED => return Err(io::Error::last_os_error()),
                WAIT_TIMEOUT => crate::diagnostics::failure("guardian.close_timeout", 2000),
                _ => {}
            }
        }
        if matches!(outcome?, End::Emergency) {
            return Ok(0);
        }
        let code = child.wait()?.code().unwrap_or(1);
        if code != 0 {
            crate::diagnostics::failure("guardian.child_exit", i64::from(code));
        }
        Ok::<_, io::Error>(code)
    };
    let code = run(bars)?;
    if code != 0
        && code != i32::from(QUIT_FAILED)
        && let Some(restored) = retry_bars()
    {
        return run(restored);
    }
    Ok(code)
}

const READINESS: Duration = Duration::from_millis(32);
static PARENT: OnceLock<OwnedHandle> = OnceLock::new();

pub fn supervised_desktop() -> bool {
    crate::diagnostics::desktop_trial() || PARENT.get().is_some()
}

pub fn installed_desktop() -> bool {
    PARENT.get().is_some() && crate::PORTABLE_DATA.get().is_none()
}

pub(crate) fn parent_handle() -> Option<HANDLE> {
    PARENT.get().map(|parent| HANDLE(parent.as_raw_handle()))
}

pub(crate) fn lost_parent() -> bool {
    // SAFETY: The retained process handle cannot be recycled during this wait.
    parent_handle().is_some_and(|parent| unsafe { WaitForSingleObject(parent, 0) != WAIT_TIMEOUT })
}

fn watch_parent(pid: u32) -> io::Result<()> {
    let exe = env::current_exe()?;
    // SAFETY: Read-only, non-inheritable process handle. Immediately transfer
    // ownership so all errors close the handle.
    let parent = unsafe {
        let raw = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )?;
        OwnedHandle::from_raw_handle(raw.0)
    };
    let path = crate::sources::process_image(HANDLE(parent.as_raw_handle()));
    if path.as_deref().map(std::path::Path::new) != Some(exe.as_path()) {
        return Err(io::Error::other("Unexpected desktop supervisor"));
    }
    PARENT
        .set(parent)
        .map_err(|_| io::Error::other("Already supervised"))?;
    Ok(())
}

fn single_instance(name: &HSTRING) -> io::Result<Option<OwnedHandle>> {
    // SAFETY: Keep the session-local mutex alive through taskbar restoration.
    // Its existence serializes launches. No ownership or blocking wait is needed.
    unsafe {
        let handle = CreateMutexW(None, false, name)?;
        let duplicate = GetLastError() == ERROR_ALREADY_EXISTS;
        let handle = OwnedHandle::from_raw_handle(handle.0);
        Ok((!duplicate).then_some(handle))
    }
}

fn sign_in(installed: bool) -> io::Result<ExitCode> {
    let Some(_single) = single_instance(&HSTRING::from("Local\\Glass.Desktop.Supervisor"))? else {
        if !installed {
            return Err(io::Error::other("Exit the running copy of Glass first."));
        }
        return Ok(ExitCode::SUCCESS);
    };
    let started = Instant::now();
    let bars = loop {
        let bars = taskbars();
        if !bars.is_empty() && bars.iter().all(|b| b.visible() && b.current()) {
            break bars;
        }
        if started.elapsed() >= Duration::from_secs(30) {
            return Err(io::Error::other("Explorer taskbar unavailable"));
        }
        sleep(READINESS);
    };
    let emergency = Emergency::register().inspect_err(|_| {
        crate::diagnostics::failure("guardian.shortcut_denied", i64::from(VK_R.0));
    })?;
    let mut command = Command::new(env::current_exe()?);
    command
        .arg("--supervised")
        .arg(std::process::id().to_string());
    launch(command, bars, Some(&emergency))
}

fn supervisor_id(args: &[OsString]) -> io::Result<Option<u32>> {
    match args {
        [] => Ok(None),
        [flag, pid] if flag == "--supervised" => pid
            .to_str()
            .and_then(|s| s.parse().ok())
            .filter(|&id| id != 0 && id != std::process::id())
            .map(Some)
            .ok_or_else(|| io::Error::other("Invalid supervisor ID")),
        _ => Err(io::Error::other("Unexpected packaged arguments")),
    }
}

const SETUP_SIGN_IN: &str = "--setup-sign-in";
const SETUP_DISABLE_SIGN_IN: &str = "--setup-disable-sign-in";

// Both session-local reply events must exist before touching the startup task.
// Setup owns their lifetime. The token correlates this operation with its waiter.
fn setup_reply<T>(
    args: &[OsString],
    mut open: impl FnMut(&str) -> Option<T>,
    change: impl FnOnce(bool) -> bool,
) -> Option<(T, bool)> {
    let [flag, token] = args else { return None };
    let (enable, outcome) = match flag.to_str()? {
        SETUP_SIGN_IN => (true, "Enabled"),
        SETUP_DISABLE_SIGN_IN => (false, "Disabled"),
        _ => return None,
    };
    let token = token.to_str()?;
    if token.len() != 32
        || !token
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    let confirmed = open(&format!(r"Local\Glass.SignIn.{token}.{outcome}"))?;
    let unavailable = open(&format!(r"Local\Glass.SignIn.{token}.Unavailable"))?;
    Some(if change(enable) {
        (confirmed, true)
    } else {
        (unavailable, false)
    })
}

fn setup_sign_in(args: &[OsString]) -> ExitCode {
    let open = |name: &str| {
        let name = HSTRING::from(name);
        // SAFETY: Borrow the terminated name for one non-inheritable open.
        // Immediately adopt the event handle, including on partial handoff.
        unsafe {
            let handle = OpenEventW(EVENT_MODIFY_STATE, false, &name).ok()?;
            Some(OwnedHandle::from_raw_handle(handle.0))
        }
    };
    let Some((reply, confirmed)) = setup_reply(args, open, crate::startup::set_for_setup) else {
        return ExitCode::FAILURE;
    };
    // SAFETY: The locally owned event stays open through the signal.
    let sent = unsafe { SetEvent(HANDLE(reply.as_raw_handle())) }.is_ok();
    if sent && confirmed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

pub(crate) fn desktop<A: crate::Host>(
    app: impl FnOnce() -> A,
    installed: bool,
) -> io::Result<ExitCode> {
    // Only the separate one-window helper may run elevated. Refuse before
    // starting the launcher, processing settings or hiding Explorer.
    // SAFETY: This pseudo-handle is always valid and must not be closed.
    let process = unsafe { windows::Win32::System::Threading::GetCurrentProcess() };
    if crate::sources::is_elevated(process) != Some(false) {
        return Err(io::Error::other("Glass requires a normal user token"));
    }
    let args: Vec<_> = env::args_os().skip(1).collect();
    if installed
        && matches!(
            args.first().and_then(|flag| flag.to_str()),
            Some(SETUP_SIGN_IN | SETUP_DISABLE_SIGN_IN)
        )
    {
        return Ok(setup_sign_in(&args));
    }
    let parent = supervisor_id(&args)?;
    if !installed {
        crate::init_portable()?;
    }
    let Some(pid) = parent else {
        return sign_in(installed);
    };
    watch_parent(pid)?;
    let result = crate::window::run(app);
    if lost_parent() {
        crate::diagnostics::failure("guardian.parent_lost", i64::from(pid));
        // The parent normally handles this. Recover even on an early UI error.
        if !restore(&taskbars()) {
            return Err(io::Error::other("Taskbar restoration failed"));
        }
    }
    if let Err(error) = &result
        && crate::window::requested_exit()
    {
        crate::diagnostics::failure("guardian.quit_failed", i64::from(error.code().0));
        return Ok(ExitCode::from(QUIT_FAILED));
    }
    result?;
    Ok(ExitCode::SUCCESS)
}

#[test]
fn setup_sign_in_requires_exact_arguments_and_both_reply_events() {
    let token = "0123456789abcdef0123456789abcdef";
    let args = [OsString::from(SETUP_SIGN_IN), token.into()];
    let refuse = |_| panic!("invalid handoff requested a startup change");
    for bad in [
        vec![SETUP_SIGN_IN.into()],
        vec![SETUP_SIGN_IN.into(), token.to_uppercase().into()],
        vec![SETUP_SIGN_IN.into(), token[..31].into()],
        vec![SETUP_SIGN_IN.into(), format!("{token}0").into()],
        vec![SETUP_SIGN_IN.into(), token.replace('f', "g").into()],
        vec![SETUP_SIGN_IN.into(), token.into(), "extra".into()],
        vec![SETUP_DISABLE_SIGN_IN.into(), token.into(), "extra".into()],
        vec!["--supervised".into(), token.into()],
    ] {
        assert!(setup_reply::<()>(&bad, |_| panic!("unexpected event open"), refuse).is_none());
    }
    for missing in ["Enabled", "Unavailable"] {
        assert!(
            setup_reply(
                &args,
                |name| (!name.ends_with(missing)).then_some(()),
                refuse
            )
            .is_none()
        );
    }
    for (on, suffix) in [(true, "Enabled"), (false, "Unavailable")] {
        let mut opened = Vec::new();
        let reply = setup_reply(
            &args,
            |name| {
                opened.push(name.to_owned());
                Some(name.to_owned())
            },
            |enable| {
                assert!(enable);
                on
            },
        );
        assert_eq!(opened.len(), 2);
        assert_eq!(
            reply,
            Some((format!(r"Local\Glass.SignIn.{token}.{suffix}"), on))
        );
    }
    let args = [OsString::from(SETUP_DISABLE_SIGN_IN), token.into()];
    for missing in ["Disabled", "Unavailable"] {
        assert!(
            setup_reply(
                &args,
                |name| (!name.ends_with(missing)).then_some(()),
                refuse
            )
            .is_none()
        );
    }
    for (confirmed, suffix) in [(true, "Disabled"), (false, "Unavailable")] {
        let reply = setup_reply(
            &args,
            |name| Some(name.to_owned()),
            |enable| {
                assert!(!enable);
                confirmed
            },
        );
        assert_eq!(
            reply,
            Some((format!(r"Local\Glass.SignIn.{token}.{suffix}"), confirmed))
        );
    }
}

#[test]
fn duplicate_start_is_ignored_until_the_supervisor_exits() {
    let name = HSTRING::from(format!("Local\\Glass.Test.{}", std::process::id()));
    let start = || single_instance(&name).unwrap();
    let first = start().unwrap();
    assert!(start().is_none());
    drop(first);
    assert!(start().is_some());
}

#[test]
fn packaged_launch_rejects_trial_flags_and_invalid_parents() {
    assert_eq!(supervisor_id(&[]).unwrap(), None);
    let parse = |id: &str| supervisor_id(&["--supervised".into(), id.into()]);
    assert_eq!(parse("321").unwrap(), Some(321));
    for bad in ["0", "bad", "4294967296", &std::process::id().to_string()] {
        assert!(parse(bad).is_err());
    }
    assert!(supervisor_id(&["--trial".into(), "dir".into()]).is_err());
    assert!(supervisor_id(&["--supervised".into()]).is_err());
}

#[cfg(test)]
mod recovery_tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read},
        process::Stdio,
    };

    #[test]
    fn layout_signal_wakes_immediately_and_coalesces() {
        use windows::Win32::Foundation::WAIT_OBJECT_0;
        let event = layout_wake(std::process::id()).unwrap();
        let handle = HANDLE(event.as_raw_handle());
        signal_layout();
        signal_layout();
        // SAFETY: The event belongs to this test process. Both probes are non-blocking.
        unsafe {
            assert_eq!(WaitForSingleObject(handle, 0), WAIT_OBJECT_0);
            assert_eq!(WaitForSingleObject(handle, 0), WAIT_TIMEOUT);
        }
    }

    #[test]
    fn a_hotplug_retry_is_short_and_cannot_extend_its_own_deadline() {
        let now = Instant::now();
        for limit in [STARTUP_LIMIT, REATTACH] {
            let mut wait = CoverageWait::new(now);
            assert_eq!(wait.poll(now, limit), Recovery::Wait);
            assert_eq!(
                wait.poll(now + limit - Duration::from_millis(1), limit),
                Recovery::Wait
            );
            assert_eq!(wait.poll(now + limit, limit), Recovery::Expired);
        }
        assert_eq!(coverage(&[], &[]), Err("guardian.no_taskbar"));
    }

    #[test]
    fn installed_desktop_survives_slow_wake_and_requests_one_refresh() {
        let now = Instant::now();
        let mut wait = CoverageWait::new(now);
        assert_eq!(wait.poll(now, WAKE_LIMIT), Recovery::Wait);
        assert_eq!(
            wait.poll(now + Duration::from_secs(2), WAKE_LIMIT),
            Recovery::Refresh
        );
        assert_eq!(
            wait.poll(now + Duration::from_secs(93), WAKE_LIMIT),
            Recovery::Wait
        );
        assert_eq!(
            wait.poll(now + Duration::from_secs(120), WAKE_LIMIT),
            Recovery::Expired
        );
    }

    // Only this test is ever started as a child. An inherited pipe models
    // normal exit by EOF and prevents an orphan if the test runner stops.
    #[test]
    fn disposable_ui() {
        if let Ok(mode) = env::var("GLASS_DISPOSABLE_CHILD") {
            println!("ready");
            let _ = io::stdin().read(&mut [0]);
            if mode == "failed-quit" {
                std::process::exit(i32::from(QUIT_FAILED));
            }
        }
    }

    fn child_command() -> Command {
        let mut command = Command::new(env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "guardian::recovery_tests::disposable_ui",
                "--nocapture",
            ])
            .env("GLASS_DISPOSABLE_CHILD", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        command
    }

    fn stop(child: &mut Child, crash: bool) {
        let mut messages = BufReader::new(child.stdout.take().unwrap()).lines();
        assert!(messages.any(|line| line.unwrap().ends_with("ready")));
        if crash {
            child.kill().unwrap();
        }
        assert_eq!(child.wait().unwrap().success(), !crash);
    }

    #[test]
    fn forced_child_failure_restarts_once_only_after_restoration() {
        for failures in 0..=2 {
            let mut runs = 0;
            let restored = std::cell::Cell::new(false);
            let result = run_session(
                &mut child_command(),
                vec![],
                |child, _| {
                    if runs > 0 {
                        assert!(restored.get());
                    }
                    runs += 1;
                    stop(child, runs <= failures);
                    restored.set(true);
                    handoff_result(true)
                },
                || {
                    assert!(restored.get());
                    Some(vec![])
                },
            )
            .unwrap();
            assert_eq!(runs, if failures == 0 { 1 } else { 2 });
            assert_eq!(result == 0, failures < 2);
        }
    }

    #[test]
    fn failed_save_after_quit_reports_failure_without_retry() {
        let code = run_session(
            child_command().env("GLASS_DISPOSABLE_CHILD", "failed-quit"),
            vec![],
            |child, _| {
                child.wait()?;
                handoff_result(true)
            },
            || panic!("explicit quit must not relaunch"),
        )
        .unwrap();
        assert_eq!(code, i32::from(QUIT_FAILED));
    }

    #[test]
    fn emergency_failed_handoff_and_unsafe_desktop_never_restart() {
        for outcome in [
            Ok(End::Emergency),
            handoff_result(false),
            handoff_result(true),
        ] {
            let refused = outcome.is_err();
            let emergency = matches!(outcome, Ok(End::Emergency));
            let mut once = Some(outcome);
            let result = run_session(
                &mut child_command(),
                vec![],
                |child, _| {
                    stop(child, true);
                    once.take().unwrap()
                },
                || {
                    assert!(!refused && !emergency);
                    None
                },
            );
            assert_eq!(result.is_err(), refused);
            assert_eq!(matches!(result, Ok(0)), emergency);
        }
    }
}
