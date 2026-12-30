use crate::{
    composition::{Renderer, Scene},
    diagnostics,
};
mod alt_tab;
mod coverage;
mod file_drag;
mod fullscreen;
mod monitors;
mod overlay;
mod playback;
mod surface;
use glass_ui::view::{Application, Cursor, Event, Key, View, target};
pub use monitors::Monitor;
use overlay::ReturnShortcut;
pub use overlay::{Display, GlowSource, Host, Overlay};
use std::{
    cell::Cell,
    mem::{size_of, size_of_val},
    time::{Duration, Instant},
};
use surface::Surface;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Dwm::*,
            Dxgi::{DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET},
            Gdi::ScreenToClient,
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            SystemInformation::GetTickCount,
            Threading::{
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, SetWaitableTimer,
                TIMER_ALL_ACCESS,
            },
            WinRT::*,
        },
        UI::{
            Controls::{MARGINS, WM_MOUSELEAVE},
            HiDpi::*,
            Input::{
                GetCurrentInputMessageSource, IMDT_KEYBOARD, IMDT_MOUSE, IMDT_TOUCH, IMDT_TOUCHPAD,
                IMO_HARDWARE, INPUT_MESSAGE_DEVICE_TYPE, INPUT_MESSAGE_SOURCE, KeyboardAndMouse::*,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{Error, HRESULT, Owned, Result, w},
};

// Synchronous notifications may arrive inside a nested Windows menu or
// move loop. A wakeup can be consumed there, so keep our dirty flags separately.
thread_local! { static PENDING: Cell<u16> = const { Cell::new(0) }; }
thread_local! { static PRIOR_WINDOW: Cell<Option<isize>> = const { Cell::new(None) }; }
thread_local! { static INPUT_OWNER: Cell<Option<HWND>> = const { Cell::new(None) }; }
thread_local! { static EXIT_REQUESTED: Cell<bool> = const { Cell::new(false) }; }
thread_local! { static CLOSE_GESTURE: Cell<Option<u32>> = const { Cell::new(None) }; }
thread_local! { static SETUP_REQUEST: Cell<Option<SetupRequest>> = const { Cell::new(None) }; }

/// Installer navigation only. Approval and account details stay in Glass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetupPage {
    Accounts,
    Spotify,
    Discord,
    Gmail,
    SkipWelcome,
}

impl SetupPage {
    fn decode(w: WPARAM, l: LPARAM) -> Option<Self> {
        match (w.0, l.0) {
            (1, 0) => Some(Self::Accounts),
            (2, 0) => Some(Self::Spotify),
            (3, 0) => Some(Self::Discord),
            (4, 0) => Some(Self::Gmail),
            (5, 0) => Some(Self::SkipWelcome),
            _ => None,
        }
    }
}

// Setup retries the same integer request for up to 1.5 seconds. The window
// procedure cannot borrow the host during a synchronous SendMessage callback.
// Keep one short-lived request on the UI thread and acknowledge it once.
#[derive(Clone, Copy)]
struct SetupRequest {
    target: HWND,
    page: SetupPage,
    started: Instant,
    routed: Option<bool>,
}

impl SetupRequest {
    fn current(self, now: Instant) -> bool {
        now.duration_since(self.started) < Duration::from_millis(1500)
    }
}

fn request_setup(
    target: HWND,
    page: SetupPage,
    now: Instant,
    wake: impl FnOnce() -> bool,
) -> LRESULT {
    if let Some(request) = SETUP_REQUEST.get().filter(|request| request.current(now)) {
        if request.target == target && request.page == page {
            if let Some(routed) = request.routed {
                SETUP_REQUEST.set(None);
                return LRESULT(isize::from(routed));
            }
            return LRESULT(2);
        }
        if request.routed.is_none() {
            return LRESULT(0);
        }
    }
    if !wake() {
        return LRESULT(0);
    }
    SETUP_REQUEST.set(Some(SetupRequest {
        target,
        page,
        started: now,
        routed: None,
    }));
    PENDING.set(PENDING.get() | SETUP);
    LRESULT(2)
}

/// One use, on the input thread and only while processing the triggering event.
pub(crate) fn take_close_gesture() -> Option<u32> {
    let time = CLOSE_GESTURE.take()?;
    // SAFETY: MSG.time and GetTickCount share the wrapping millisecond clock.
    fresh(time, unsafe { GetTickCount() }).then_some(time)
}

fn fresh(time: u32, now: u32) -> bool {
    now.wrapping_sub(time) <= 250
}

fn with_close_gesture<T>(time: Option<u32>, dispatch: impl FnOnce() -> T) -> T {
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            CLOSE_GESTURE.set(None);
        }
    }
    let _clear = Clear;
    CLOSE_GESTURE.set(time);
    dispatch()
}

#[derive(Default)]
struct CloseInput {
    press: Option<(HWND, u32, isize, u32, INPUT_MESSAGE_DEVICE_TYPE)>,
}

impl CloseInput {
    // Bit 29 distinguishes Alt from system keys sent without keyboard focus.
    fn alt_delete(msg: &MSG) -> bool {
        msg.message == WM_SYSKEYDOWN
            && msg.wParam.0 == usize::from(VK_DELETE.0)
            && msg.lParam.0 & (1 << 29) != 0
    }

    // Capture immediately after GetMessageW, before invoking user32 functions
    // which may dispatch nested messages and change the current source.
    fn source(msg: &MSG) -> Option<INPUT_MESSAGE_SOURCE> {
        if !matches!(
            msg.message,
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_KEYDOWN
        ) && !Self::alt_delete(msg)
        {
            return None;
        }
        let mut source = INPUT_MESSAGE_SOURCE::default();
        // SAFETY: The current thread owns the retrieved message and output.
        if unsafe { GetCurrentInputMessageSource(&mut source) }.is_err() {
            source = INPUT_MESSAGE_SOURCE::default();
        }
        Some(source)
    }

    // Windows also classifies privileged UIAccess input as IMO_HARDWARE.
    // This filters input provenance, it does not authenticate the target.
    fn observe(
        &mut self,
        msg: &MSG,
        source: INPUT_MESSAGE_SOURCE,
        active: bool,
        now: u32,
        action: impl FnOnce() -> Option<isize>,
    ) -> Option<u32> {
        let press = self.press.take();
        if !active || source.originId != IMO_HARDWARE || !fresh(msg.time, now) {
            return None;
        }
        if msg.message == WM_KEYDOWN || Self::alt_delete(msg) {
            // Exactly one press, previous state and transition bits both clear.
            let key = VIRTUAL_KEY(u16::try_from(msg.wParam.0).ok()?);
            return (source.deviceType == IMDT_KEYBOARD
                && msg.lParam.0 & 0xc000_ffff == 1
                && (matches!(key, VK_DELETE | VK_RETURN | VK_SPACE)
                    || key == VK_W && action().is_some()))
            .then_some(msg.time);
        }
        match source.deviceType {
            IMDT_MOUSE | IMDT_TOUCHPAD => {}
            IMDT_TOUCH if matches!(msg.message, WM_LBUTTONDOWN | WM_LBUTTONUP) => {}
            _ => return None,
        }
        let id = action()?;
        match msg.message {
            WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
                let up = if msg.message == WM_LBUTTONDOWN {
                    WM_LBUTTONUP
                } else {
                    WM_MBUTTONUP
                };
                self.press = Some((msg.hwnd, up, id, msg.time, source.deviceType));
                None
            }
            WM_LBUTTONUP | WM_MBUTTONUP => {
                let (owner, up, expected, down, device) = press?;
                (msg.hwnd == owner
                    && msg.message == up
                    && source.deviceType == device
                    && id == expected
                    && msg.time.wrapping_sub(down) <= 1000)
                    .then_some(msg.time)
            }
            _ => None,
        }
    }
}

pub(crate) fn requested_exit() -> bool {
    EXIT_REQUESTED.get()
}
const RESIZE: u16 = 1;
const CANCEL: u16 = 2;
const CAPTURE_LOST: u16 = 4;
const SETTINGS: u16 = 8;
const BLUR: u16 = 16;
const ACCESS_LAYOUT: u16 = 32;
const TOPOLOGY: u16 = 64;
const SETUP: u16 = 128;
const WORK_INSETS: u16 = 256;

const SAMPLE: usize = 1;
const RETIRE: usize = 2;
const AUDIO_PULSE: u32 = WM_APP + 18;
pub(crate) const VOICE_CHANGE: u32 = WM_APP + 19;
const OPEN_SETUP: u32 = WM_APP + 20;
pub(crate) const ALERT_CHANGE: u32 = WM_APP + 21;
pub(crate) const REFRESH_DISPLAYS: u32 = WM_APP + 22;
pub(crate) const WORK_AREA_CHANGED: u32 = WM_APP + 23;
const CLASS: windows::core::PCWSTR = w!("Glass.Preview");

pub fn run<A: Host>(app: impl FnOnce() -> A) -> Result<()> {
    EXIT_REQUESTED.set(false);
    // SAFETY: The preview owns this process and its only UI thread. No windows
    // exist yet. A successful apartment initialisation is balanced below.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        RoInitialize(RO_INIT_SINGLETHREADED)?;
    }
    // Start discovery workers only after the process DPI policy is established.
    let result = preview(app());
    // SAFETY: The dispatch queue and composition objects have left scope.
    unsafe { RoUninitialize() };
    result
}

fn preview(mut app: impl Host) -> Result<()> {
    with_dispatcher(move || {
        let outcome = with_window(&mut app);
        // A failed final preference write or dispatcher shutdown must not
        // bring the desktop back after the user chose to leave.
        EXIT_REQUESTED.set(outcome.is_ok());
        let save = app
            .finish()
            .map_err(|e| Error::new(E_FAIL, format!("Could not finish saving preferences. {e}")));
        diagnostics::record("settings.finish", i64::from(save.is_ok()));
        if let Err(err) = &save {
            diagnostics::failure("settings.write", i64::from(err.code().0));
        }
        outcome.and(save)
    })
}

pub(crate) fn with_dispatcher(run: impl FnOnce() -> Result<()>) -> Result<()> {
    // SAFETY: The queue belongs to this STA and outlives the window and scene.
    let queue = unsafe {
        CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        })?
    };
    diagnostics::record("dispatcher.ready", 1);
    let outcome = run();
    let shutdown = queue.ShutdownQueueAsync()?;
    pump_dispatcher(&shutdown)?;
    outcome.inspect(|_| diagnostics::record("shutdown.complete", 1))
}

pub(crate) fn pump_dispatcher(request: &windows_future::IAsyncAction) -> Result<()> {
    let start = Instant::now();
    // SAFETY: The owning STA must pump the queue until the operation completes.
    // A bounded wait covers completion with no further window messages.
    unsafe {
        let mut msg = MSG::default();
        while request.Status()?.0 == 0 {
            if start.elapsed() > Duration::from_secs(5) {
                return Err(HRESULT::from_win32(ERROR_TIMEOUT.0).into());
            }
            if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message != WM_QUIT {
                    DispatchMessageW(&msg);
                }
            } else if MsgWaitForMultipleObjectsEx(None, 25, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
                == WAIT_FAILED
            {
                return Err(Error::from_thread());
            }
        }
    }
    request.GetResults()
}

enum Route {
    Quit,
    Rebuild,
}

fn with_window(app: &mut impl Host) -> Result<()> {
    // SAFETY: Register once on the STA. The class callback and name are static.
    unsafe {
        let class = WNDCLASSW {
            hInstance: GetModuleHandleW(None)?.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpfnWndProc: Some(window_message),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(Error::from_thread());
        }
    }
    #[cfg(feature = "measure-offscreen")]
    if diagnostics::desktop_trial() && diagnostics::trial_alt_tab() == Some(false) {
        return surface::measure(app);
    }
    let mut placement = None;
    loop {
        PENDING.set(0);
        SETUP_REQUEST.set(None);
        PRIOR_WINDOW.set(None);
        INPUT_OWNER.set(None);
        let mode = app.overlay();
        if crate::guardian::supervised_desktop() && mode.is_none() {
            return Ok(());
        }
        match session(app, mode, &mut placement) {
            Ok(Route::Quit) => return Ok(()),
            Ok(Route::Rebuild) => diagnostics::record("host.rebuild", 0),
            Err(err) if mode.is_some() => {
                diagnostics::failure("overlay.error", i64::from(err.code().0));
                if crate::guardian::supervised_desktop() {
                    return Err(err);
                }
                app.windowed(&format!(
                    "Desktop mode stopped ({}) · Window restored",
                    err.code()
                ));
            }
            Err(err) => return Err(err),
        }
        app.event(Event::Cancel);
    }
}

fn session(
    app: &mut impl Host,
    mode: Option<Overlay>,
    placement: &mut Option<WINDOWPLACEMENT>,
) -> Result<Route> {
    let mut windows = Vec::new();
    let renderer = Renderer::new()?;
    let keys = if let Some(mode) = mode {
        let Ok(keys) = ReturnShortcut::new() else {
            diagnostics::failure("return.denied", 0);
            if crate::guardian::supervised_desktop() {
                return Err(E_FAIL.into());
            }
            app.windowed(
                "Desktop mode requires an available Ctrl + Alt + Shift + G return shortcut.",
            );
            return Ok(Route::Rebuild);
        };
        let (screens, monitors) =
            monitors::enumerate(mode.all || crate::guardian::supervised_desktop())?;
        app.set_monitors(monitors);
        for screen in screens {
            windows.push(Surface::new(Some(screen), &renderer)?);
        }
        Some(keys)
    } else {
        if let Ok((_, monitors)) = monitors::enumerate(false) {
            app.set_monitors(monitors);
        }
        windows.push(Surface::new(None, &renderer)?);
        None
    };
    drop(renderer);
    diagnostics::record(
        if mode.is_some() {
            "host.overlay"
        } else {
            "host.windowed"
        },
        windows.len() as i64,
    );
    let mut active = windows.remove(0);
    app.bind_display(active.display());
    app.reset_backdrop();
    if mode.is_none() {
        // SAFETY: This is our newly created ordinary window. Desktop windows are
        // only revealed after the first frame and a successful region update.
        unsafe {
            if let Some(saved) = placement.take() {
                SetWindowPlacement(active.hwnd(), &saved)?;
            } else {
                // Measure the full available bar width in a trial without
                // covering Explorer's taskbar or entering desktop mode.
                let show = if diagnostics::trial_alt_tab().is_some() {
                    SW_SHOWMAXIMIZED
                } else {
                    SW_SHOWNORMAL
                };
                let _ = ShowWindow(active.hwnd(), show);
            }
        }
    } else if windows.iter().chain([&active]).any(|s| !s.backdrop) {
        app.event(Event::BackdropUnavailable);
    }
    let outcome = pump(&mut active, &mut windows, app, mode, keys);
    if mode.is_some() {
        app.event(Event::FileDrag(None));
    }
    if app.switching() {
        app.finish_switch(None);
    }
    let route = outcome?;
    if matches!(route, Route::Rebuild) && mode.is_none() {
        let mut saved = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        // SAFETY: The pump restores any borderless frame before this snapshot.
        unsafe { GetWindowPlacement(active.hwnd(), &mut saved)? };
        *placement = Some(saved);
    }
    Ok(route)
}

fn backdrop(hwnd: HWND) {
    let dark = 1_i32;
    let acrylic = DWMSBT_TRANSIENTWINDOW;
    let frame = MARGINS {
        cxLeftWidth: -1,
        ..Default::default()
    };
    // SAFETY: These attributes apply only to our window. The provided values
    // have DWM's required types and sizes. Effects are optional on older builds.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of_val(&dark) as u32,
        );
        if DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&raw const acrylic).cast(),
            size_of_val(&acrylic) as u32,
        )
        .is_ok()
        {
            let _ = DwmExtendFrameIntoClientArea(hwnd, &frame);
        }
    }
}

unsafe extern "system" fn window_message(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    // SAFETY: WM_DPICHANGED supplies a RECT for this callback only. Other
    // notifications carry no addresses beyond the callback.
    unsafe {
        let flag = match message {
            OPEN_SETUP => {
                let Some(page) = SetupPage::decode(w, l) else {
                    return LRESULT(0);
                };
                // The widget plane shares the class but must never gain focus.
                if !crate::guardian::installed_desktop()
                    || !IsWindowVisible(hwnd).as_bool()
                    || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0 != 0
                {
                    return LRESULT(0);
                }
                return request_setup(hwnd, page, Instant::now(), || {
                    PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)).is_ok()
                });
            }
            WM_MOUSEACTIVATE => {
                // The widget plane shares the bar's input loop but must never
                // rise above application windows when a widget is clicked.
                if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0 != 0 {
                    return LRESULT(MA_NOACTIVATE as isize);
                }
                if INPUT_OWNER.get().is_some_and(|owner| owner != hwnd) {
                    return LRESULT(MA_NOACTIVATEANDEAT as isize);
                }
                if (l.0 as u32 >> 16) == WM_LBUTTONDOWN && playback::under_pointer(hwnd) {
                    // Deliver the original click without ever taking foreground.
                    PRIOR_WINDOW.set(None);
                    return LRESULT(MA_NOACTIVATE as isize);
                }
                // Windows grants this preview focus before delivering the
                // button press. Capture the previous target for this click only.
                PRIOR_WINDOW.set(
                    ((l.0 as u32 >> 16) == WM_LBUTTONDOWN)
                        .then(|| GetForegroundWindow().0 as isize),
                );
                return DefWindowProcW(hwnd, message, w, l);
            }
            WM_GETOBJECT => {
                if let Some(result) = crate::accessibility::get_object(hwnd, w, l) {
                    return result;
                }
                return DefWindowProcW(hwnd, message, w, l);
            }
            WM_CLOSE => {
                PostQuitMessage(0);
                return LRESULT(0);
            }
            WM_DESTROY => {
                playback::forget(hwnd);
                crate::accessibility::close(hwnd);
                return LRESULT(0);
            }
            WM_DPICHANGED => {
                if GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_POPUP.0 != 0 {
                    PENDING.set(PENDING.get() | TOPOLOGY | RESIZE | CANCEL);
                    let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                    return LRESULT(0);
                }
                let rect = &*(l.0 as *const RECT);
                if SetWindowPos(
                    hwnd,
                    None,
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
                .is_err()
                {
                    PostQuitMessage(1);
                }
                RESIZE
            }
            WM_GETMINMAXINFO => {
                if GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_POPUP.0 != 0 {
                    return DefWindowProcW(hwnd, message, w, l);
                }
                // Windows supplies a writable MINMAXINFO for this message.
                let limits = &mut *(l.0 as *mut MINMAXINFO);
                let dpi = GetDpiForWindow(hwnd).max(96) as i32;
                limits.ptMinTrackSize = POINT {
                    x: 390 * dpi / 96,
                    y: 520 * dpi / 96,
                };
                return LRESULT(0);
            }
            WM_SIZE => RESIZE,
            // Never dispatch a release against a layout from a different DPI
            // or screen arrangement than the original pointer press.
            WM_DISPLAYCHANGE | REFRESH_DISPLAYS => RESIZE | TOPOLOGY | CANCEL,
            WM_DEVICECHANGE if w.0 == DBT_DEVNODES_CHANGED as usize => TOPOLOGY,
            WM_MOVE | WM_SETFOCUS => ACCESS_LAYOUT,
            // Only the work rectangles changed. Keep input capture and the theme.
            WORK_AREA_CHANGED => WORK_INSETS,
            WM_SETTINGCHANGE
                if w.0 == SPI_SETWORKAREA.0 as usize && crate::guardian::supervised_desktop() =>
            {
                WORK_INSETS
            }
            WM_SETTINGCHANGE => SETTINGS | TOPOLOGY,
            WM_THEMECHANGED | WM_SYSCOLORCHANGE => SETTINGS,
            WM_KILLFOCUS if crate::accessibility::owns(HWND(w.0 as *mut _)) => ACCESS_LAYOUT,
            WM_KILLFOCUS => CANCEL | BLUR,
            WM_CANCELMODE => CANCEL,
            WM_CAPTURECHANGED => CAPTURE_LOST,
            _ => return DefWindowProcW(hwnd, message, w, l),
        };
        let old = PENDING.get();
        PENDING.set(old | flag);
        if old == 0 && PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)).is_err() {
            PostQuitMessage(1);
        }
        DefWindowProcW(hwnd, message, w, l)
    }
}

fn animations_enabled() -> bool {
    let mut enabled = 0_i32;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL. Default to reduced motion on failure.
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && enabled != 0
    }
}

fn geometry(hwnd: HWND) -> Result<(f32, f32, f32)> {
    let mut rect = RECT::default();
    // SAFETY: The window remains on the calling thread throughout both queries.
    unsafe {
        GetClientRect(hwnd, &mut rect)?;
        let scale = GetDpiForWindow(hwnd) as f32 / 96.;
        if scale == 0. {
            return Err(Error::from_thread());
        }
        Ok((rect.right as f32 / scale, rect.bottom as f32 / scale, scale))
    }
}

fn key(code: u16) -> Key {
    match VIRTUAL_KEY(code) {
        VK_ESCAPE => Key::Escape,
        VK_TAB => Key::Tab,
        VK_RETURN => Key::Enter,
        VK_BACK => Key::Backspace,
        VK_DELETE => Key::Delete,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_SPACE => Key::Space,
        _ => Key::Other(code),
    }
}

fn switcher_system_key(k: Key, gesture: Option<u32>) -> bool {
    match k {
        Key::Delete => gesture.is_some(),
        Key::Left
        | Key::Right
        | Key::Up
        | Key::Down
        | Key::Enter
        | Key::Escape
        | Key::Other(49..=57) => true,
        _ => false,
    }
}

fn refresh_period() -> Duration {
    let mut timing = DWM_TIMING_INFO {
        cbSize: size_of::<DWM_TIMING_INFO>() as u32,
        ..Default::default()
    };
    // SAFETY: DWM requires a null HWND for desktop timing on Windows 11.
    let rate = if unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut timing) }.is_ok()
        && timing.rateRefresh.uiDenominator != 0
        && timing.rateRefresh.uiNumerator != 0
    {
        timing.rateRefresh.uiNumerator as f64 / timing.rateRefresh.uiDenominator as f64
    } else {
        120.
    };
    Duration::from_secs_f64(1. / rate.clamp(24., 540.))
}

// Composition handles independent visual animations. Only active transitions
// within a painted surface need another layout. Wake earlier on any input.
fn wait_for_frame(timer: Option<&Owned<HANDLE>>, remaining: Duration) -> Result<bool> {
    if remaining.is_zero() {
        return Ok(true);
    }
    let due = -((remaining.as_nanos() / 100).max(1) as i64);
    // SAFETY: The optional timer is owned by this thread. A one-shot relative
    // deadline keeps no periodic wakeups after the last animated frame.
    unsafe {
        let armed = timer.filter(|t| SetWaitableTimer(***t, &due, 0, None, None, false).is_ok());
        let handle = armed.map(|t| **t);
        let timeout = remaining.as_millis() as u32 + 1;
        let status = MsgWaitForMultipleObjectsEx(
            Some(handle.as_slice()),
            timeout,
            QS_ALLINPUT,
            MWMO_INPUTAVAILABLE,
        );
        if status == WAIT_FAILED {
            return Err(Error::from_thread());
        }
        Ok(status == WAIT_TIMEOUT || handle.is_some() && status == WAIT_OBJECT_0)
    }
}

fn select_surface(
    active: &mut Surface,
    peer: &mut Surface,
    app: &mut impl Host,
    motion: bool,
    light: bool,
) {
    app.event(Event::Cancel);
    app.blur();
    active
        .thumbnails
        .update(active.hwnd(), active.dimensions.2, &[], None);
    std::mem::swap(active, peer);
    app.bind_display(active.display());
    // Rebuild the selected display's hit list before the first click is routed.
    active.layout(app, (-1., -1.), motion, light, true);
}

fn pointer_window() -> Option<(HWND, POINT)> {
    let mut point = POINT::default();
    // SAFETY: Windows writes one screen point. The returned HWND is borrowed
    // for comparison only. Never send a message to the window under the mouse.
    unsafe {
        GetCursorPos(&mut point).ok()?;
        Some((WindowFromPoint(point), point))
    }
}

fn hover_update(current: (f32, f32), local: Option<(POINT, f32)>) -> Option<(f32, f32)> {
    let next = local.map_or((-1., -1.), |(p, scale)| {
        (p.x as f32 / scale, p.y as f32 / scale)
    });
    (current != next).then_some(next)
}

/// Reconnect a dropped source promptly, but back off on repeated failed opens.
#[derive(Default)]
struct AudioRetry {
    next: Option<Instant>,
    delay: Duration,
}

impl AudioRetry {
    fn ready(&mut self, now: Instant) -> bool {
        if self.next.is_some_and(|deadline| now < deadline) {
            return false;
        }
        self.delay = (self.delay * 2).clamp(Duration::from_millis(150), Duration::from_secs(5));
        self.next = Some(now + self.delay);
        true
    }
}

#[test]
fn audio_retry_recovers_promptly_and_limits_repeated_failed_opens() {
    let mut retry = AudioRetry::default();
    let mut now = Instant::now();
    for ms in [150, 300, 600, 1200, 2400, 4800, 5000, 5000] {
        assert!(retry.ready(now));
        now += Duration::from_millis(ms);
        assert!(!retry.ready(now - Duration::from_millis(1)));
    }
    retry = AudioRetry::default();
    assert!(retry.ready(now - Duration::from_secs(1)));
}

fn pump(
    active: &mut Surface,
    peers: &mut [Surface],
    app: &mut impl Host,
    mode: Option<Overlay>,
    keys: Option<ReturnShortcut>,
) -> Result<Route> {
    let timer_window = active.hwnd();
    // Only register the bar HWNDs. The ordinary preview and the separate
    // desktop widget planes must not intercept OLE drags.
    let drag = mode.and_then(|_| {
        let handles = peers.iter().chain([&*active]).map(Surface::hwnd);
        file_drag::Session::register(handles)
            .inspect_err(|error| {
                diagnostics::failure("file_drag.register", i64::from(error.code().0));
                app.warn("File drag hover unavailable. Other taskbar controls still work.");
            })
            .ok()
    });
    let mut previous_drag: Option<file_drag::Hover> = None;
    let coverage = crate::guardian::supervised_desktop().then(coverage::subscribe);
    let mut bands: Option<crate::sources::PulseStream> = None;
    let mut source = GlowSource::Meter;
    let mut retry_audio = AudioRetry::default();
    let mut motion = animations_enabled();
    let mut system_light = crate::light_theme();
    let mut timer = 0;
    let mut cursor = (-1., -1.);
    let mut tracking_leave = None;
    let mut touch: Option<(f32, f32)> = None;
    let mut panning = false;
    let mut close_input = CloseInput::default();
    let mut selecting = false;
    let mut place_caret = None;
    let mut dirty = true;
    let mut update_peers = true;
    let mut alt_tab = alt_tab::Shortcut::default();
    let mut held: Option<alt_tab::Held> = None;
    let mut fullscreen = fullscreen::Mode::default();
    let mut hidden = false;
    let mut surrogate = None;
    let mut period = refresh_period();
    let mut frame = Instant::now();
    let mut recovering = false;
    let mut first_frame = true;
    // SAFETY: This unnamed, non-inheritable timer is closed by its owner. A
    // normal message timeout remains available when precise timing is denied.
    let clock = unsafe {
        CreateWaitableTimerExW(
            None,
            None,
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS.0,
        )
        .ok()
        .map(|handle| Owned::new(handle))
    };
    // SAFETY: This loop uses the current thread's window. The window procedure
    // passes no pointers into application code and cannot borrow this state.
    unsafe {
        while !app.quit() {
            if let Some(drag) = &drag {
                if PENDING.get() & (CANCEL | CAPTURE_LOST | TOPOLOGY | RESIZE) != 0
                    || app.switching()
                {
                    drag.cancel();
                }
                let next = drag.current();
                if previous_drag != next {
                    if let Some(old) = previous_drag
                        && !next.is_some_and(|new| new.continues(old))
                    {
                        dirty |= app.event(Event::FileDrag(None));
                    }
                    previous_drag = next;
                    if let Some(mut hover) = next {
                        if hover.window != active.hwnd()
                            && app.can_follow_pointer()
                            && GetCapture().is_invalid()
                            && let Some(peer) = peers.iter_mut().find(|p| p.hwnd() == hover.window)
                        {
                            select_surface(active, peer, app, motion, system_light);
                            tracking_leave = None;
                            place_caret = None;
                            dirty = true;
                            update_peers = true;
                        }
                        if active.hwnd() != hover.window
                            || !ScreenToClient(hover.window, &mut hover.point).as_bool()
                        {
                            drag.cancel();
                            continue;
                        }
                        let scale = active.dimensions.2;
                        cursor = (hover.point.x as f32 / scale, hover.point.y as f32 / scale);
                        dirty |= app.event(Event::FileDrag(Some(cursor)));
                        if !dirty {
                            dirty = active.launcher_pointer(cursor);
                        }
                    }
                }
            }
            // A widget editor opened from the second bar belongs with its
            // widgets. Never move the desktop layout to the pointer's display.
            if app.editing_widgets()
                && active.display().is_some_and(|d| !d.primary)
                && GetCapture().is_invalid()
                && let Some(primary) = peers
                    .iter_mut()
                    .find(|p| p.display().is_some_and(|d| d.primary))
            {
                select_surface(active, primary, app, motion, system_light);
                cursor = (-1., -1.);
                tracking_leave = None;
                dirty = true;
                update_peers = true;
            }
            let hwnd = active.hwnd();
            let pinned = !peers.is_empty() && !app.can_follow_pointer();
            if INPUT_OWNER.replace(pinned.then_some(hwnd)).is_some() != pinned {
                update_peers = true;
            }
            if !fullscreen.sync(hwnd, app.fullscreen(), PENDING.get() & RESIZE != 0)? {
                dirty |= app.event(Event::FullscreenUnavailable);
            }
            let request = app.overlay();
            if request.map(|m| m.all) != mode.map(|m| m.all) {
                return Ok(Route::Rebuild);
            }
            let enabled = app.alt_tab_enabled();
            if !alt_tab.sync(timer_window, enabled) {
                diagnostics::failure("shortcut.denied", 0);
                app.warn("Alt + Tab unavailable. Windows keeps the shortcut.");
                dirty = true;
            }
            let pending = PENDING.take();
            if (!enabled || !app.switching() || pending & (CANCEL | BLUR) != 0)
                && let Some(session) = held.take()
            {
                session.finish(hwnd, app, None);
                dirty = true;
            }
            if pending != 0 {
                if !IsWindow(Some(hwnd)).as_bool() {
                    return Ok(Route::Quit);
                }
                // A reserved strip can change without a monitor, DPI or device
                // change. Reuse the existing surfaces and display identities.
                if pending & TOPOLOGY != 0
                    || (pending & WORK_INSETS != 0
                        && peers.iter_mut().chain([&mut *active]).any(|surface| {
                            surface
                                .screen
                                .as_mut()
                                .is_some_and(|screen| !screen.refresh_insets())
                        }))
                {
                    if let Some(mode) = mode {
                        let (current, monitors) =
                            monitors::enumerate(mode.all || crate::guardian::supervised_desktop())?;
                        if current.len() != peers.len() + 1 {
                            return Ok(Route::Rebuild);
                        }
                        for surface in peers.iter_mut().chain([&mut *active]) {
                            let Some(screen) = current
                                .iter()
                                .find(|s| Some(s.display) == surface.display())
                            else {
                                return Ok(Route::Rebuild);
                            };
                            surface.reposition(*screen)?;
                        }
                        app.set_monitors(monitors);
                    } else if let Ok((_, monitors)) = monitors::enumerate(false) {
                        app.set_monitors(monitors);
                    }
                }
                if pending & (CANCEL | CAPTURE_LOST) != 0 {
                    close_input.press = None;
                    if GetCapture() == hwnd {
                        ReleaseCapture()?
                    }
                    app.event(Event::Cancel);
                    touch = None;
                    selecting = false;
                    place_caret = None;
                    panning = false;
                    surrogate = None;
                }
                if pending & BLUR != 0 {
                    app.blur();
                    PRIOR_WINDOW.set(None);
                    tracking_leave = None;
                    cursor = (-1., -1.);
                    app.event(Event::Move(cursor.0, cursor.1));
                }
                if pending & SETTINGS != 0 {
                    motion = animations_enabled();
                    system_light = crate::light_theme();
                }
                if pending & RESIZE != 0 {
                    hidden = mode.is_none() && IsIconic(hwnd).as_bool();
                    if hidden {
                        active.bridge.hide();
                        active
                            .thumbnails
                            .update(hwnd, active.dimensions.2, &[], None);
                    }
                    if !hidden {
                        if mode.is_none() || pending & TOPOLOGY == 0 {
                            active.resize()?;
                            for peer in peers.iter_mut() {
                                peer.resize()?;
                            }
                        }
                        period = refresh_period();
                    }
                }
                update_peers |=
                    pending & (RESIZE | SETTINGS | TOPOLOGY | WORK_INSETS | ACCESS_LAYOUT) != 0;
                dirty |= pending != ACCESS_LAYOUT || active.bridge.active() || !peers.is_empty();
                if pending & SETUP != 0
                    && let Some(mut request) = SETUP_REQUEST.get()
                    && request.routed.is_none()
                    && request.current(Instant::now())
                {
                    let skip = request.page == SetupPage::SkipWelcome;
                    let target = request.target;
                    let peer = peers.iter_mut().find(|p| p.hwnd() == target);
                    let ready = (target == hwnd || peer.is_some())
                        && held.is_none()
                        && GetCapture().is_invalid()
                        && app.can_open_setup();
                    if ready {
                        if !skip && let Some(peer) = peer {
                            select_surface(active, peer, app, motion, system_light);
                            cursor = (-1., -1.);
                            tracking_leave = None;
                            place_caret = None;
                        }
                        app.open_setup(request.page);
                        // Focus is best effort. Never activate a bar for Skip.
                        if !skip && GetForegroundWindow() != target {
                            let _ = SetForegroundWindow(target);
                        }
                        update_peers = true;
                    }
                    request.routed = Some(ready || skip);
                    SETUP_REQUEST.set(Some(request));
                    continue;
                }
            }
            // A fast tap may have finished before the first layout. Process
            // ordered edges before painting to avoid flashing the panel.
            use alt_tab::Command;
            match alt_tab.poll(hidden) {
                Ok(None) => {}
                Err(()) => {
                    diagnostics::record("shortcut.paused", 0);
                    if let Some(session) = held.take() {
                        session.finish(hwnd, app, None);
                    }
                    app.warn("Alt + Tab paused. Toggle it in Shortcuts to retry.");
                    dirty = true;
                }
                Ok(Some((at, command))) => {
                    match command {
                        Command::Begin {
                            reverse,
                            foreground,
                        } => {
                            if !GetCapture().is_invalid()
                                || GetForegroundWindow().0 as isize != foreground
                            {
                                diagnostics::record("switch.interrupted", 0);
                                continue;
                            }
                            let previous = overlay::Previous::capture();
                            if let Some(screen) = previous.as_ref().map(overlay::Previous::screen)
                                && let Some(peer) = peers
                                    .iter_mut()
                                    .find(|p| p.display().is_some_and(|d| d.id == screen))
                            {
                                select_surface(active, peer, app, motion, system_light);
                                cursor = (-1., -1.);
                                tracking_leave = None;
                                update_peers = true;
                            }
                            let opened = alt_tab::Held::begin(
                                active.hwnd(),
                                app,
                                previous,
                                foreground,
                                reverse,
                            );
                            diagnostics::record("switch.open", i64::from(opened.is_ok()));
                            match opened {
                                Ok(session) => held = Some(session),
                                Err(reason) => reason.report(&mut alt_tab, app),
                            }
                        }
                        Command::Step(reverse) => {
                            if let Some(session) = &mut held
                                && session.focused(hwnd)
                            {
                                app.switch(reverse, 0);
                                session.arm(app);
                            }
                        }
                        Command::Cancel | Command::Accept => {
                            if let Some(session) = held.take() {
                                session.finish(
                                    hwnd,
                                    app,
                                    (command == Command::Accept).then_some(at),
                                );
                            }
                        }
                    }
                    dirty = true;
                    continue;
                }
            }
            let (width, height, _) = active.dimensions;
            if !hidden {
                update_peers |= peers.iter().any(|p| p.bridge.refresh_requested());
                dirty |= update_peers;
                if !pinned
                    && !active.bridge.pending_action()
                    && let Some(peer) = peers.iter_mut().find(|p| p.bridge.pending_action())
                    && GetCapture().is_invalid()
                {
                    select_surface(active, peer, app, motion, system_light);
                    cursor = (-1., -1.);
                    tracking_leave = None;
                    dirty = true;
                    update_peers = true;
                    continue;
                }
                if active.bridge.poll(app) {
                    dirty = true;
                    update_peers = true;
                }
            }
            if dirty && !hidden && width > 0. && height > 0. {
                frame = Instant::now();
                active.layout(app, cursor, motion, system_light, true);
                diagnostics::layout(&active.view);
                // Keyboard, accessibility and pointer choices share this paint.
                update_peers |= active.view.theme_changed;
                let edge = app.reveal_edge(active.display());
                let result = active.render(edge).and_then(|mut unavailable| {
                    for peer in peers.iter_mut() {
                        if update_peers || peer.view.animating() {
                            peer.layout(app, (-1., -1.), motion, system_light, false);
                            unavailable |= peer.render(app.reveal_edge(peer.display()))?;
                        }
                    }
                    // Publish the complete frame together. Wake once, only when
                    // an inset changed, after every display has finished layout.
                    if crate::guardian::supervised_desktop() && !app.editing_widgets() {
                        let mut changed = active.publish_work_area();
                        for peer in peers.iter_mut() {
                            changed |= peer.publish_work_area();
                        }
                        if changed {
                            crate::guardian::signal_layout();
                        }
                    }
                    active.sync_titles(peers)?;
                    Ok(unavailable)
                });
                match result {
                    Err(err)
                        if !recovering
                            && matches!(
                                err.code(),
                                D2DERR_RECREATE_TARGET
                                    | DXGI_ERROR_DEVICE_REMOVED
                                    | DXGI_ERROR_DEVICE_RESET
                                    | DXGI_ERROR_DEVICE_HUNG
                            ) =>
                    {
                        diagnostics::record("graphics.recover", i64::from(err.code().0));
                        let renderer = Renderer::new()?;
                        for surface in peers.iter_mut().chain([&mut *active]) {
                            surface.reset_device(&renderer)?;
                        }
                        if active.backdrop && peers.iter().all(|p| p.backdrop) {
                            app.reset_backdrop();
                        }
                        update_peers = true;
                        recovering = true;
                        continue;
                    }
                    Err(err) => {
                        diagnostics::failure("graphics.failed", i64::from(err.code().0));
                        return Err(err);
                    }
                    Ok(unavailable) => {
                        diagnostics::frame(
                            frame,
                            active.screen.and_then(|s| s.period).unwrap_or(period),
                            || {
                                let (w, h, scale) = active.dimensions;
                                (
                                    active.hardware(),
                                    (w * scale).round() as u32,
                                    (h * scale).round() as u32,
                                    (96. * scale).round() as u32,
                                )
                            },
                        );
                        if first_frame || recovering {
                            diagnostics::record(
                                if first_frame {
                                    "graphics.ready"
                                } else {
                                    "graphics.restored"
                                },
                                i64::from(active.hardware()),
                            );
                            first_frame = false;
                        }
                        recovering = false;
                        dirty = unavailable && app.event(Event::BackdropUnavailable);
                        if dirty {
                            diagnostics::record("graphics.backdrop_unavailable", 1);
                        }
                        update_peers = dirty;
                    }
                }
                if let Some((x, y, extend)) = place_caret.take()
                    && let Some(position) = active.text_position(x, y)
                {
                    dirty |= app.event(Event::Caret(position, extend));
                }
                if dirty {
                    continue;
                }
            }
            let media_visible = !hidden
                && (active.view.media_glow.is_some()
                    || peers.iter().any(|p| p.view.media_glow.is_some()));
            let discord_visible = !hidden
                && (active.view.discord_glow.is_some()
                    || peers.iter().any(|p| p.view.discord_glow.is_some()));
            let glow_visible = media_visible || discord_visible;
            let requested = if media_visible {
                app.glow_source()
            } else {
                GlowSource::Meter
            };
            if requested != source {
                bands = None;
                source = requested;
                retry_audio = AudioRetry::default();
            }
            if bands.as_ref().is_some_and(|s| s.finished()) {
                bands = None;
                diagnostics::record("glow.disconnected_worker", 1);
            }
            if matches!(
                source,
                GlowSource::ExceptDiscord(_) | GlowSource::Process(_)
            ) && bands.is_none()
                && retry_audio.ready(Instant::now())
            {
                let ui = windows::Win32::System::Threading::GetCurrentThreadId();
                bands = crate::sources::PulseStream::start(source, move || {
                    // Wake only the Glass message pump. No audio data in messages.
                    PostThreadMessageW(ui, AUDIO_PULSE, WPARAM(0), LPARAM(0)).is_ok()
                });
            }
            let interval = if hidden {
                0
            } else if previous_drag.is_some() {
                app.interval_ms().clamp(16, 32)
            } else {
                app.interval_ms()
                    .clamp(16, if glow_visible { 150 } else { 60000 })
            };
            if interval != timer {
                if interval == 0 {
                    KillTimer(Some(timer_window), SAMPLE)?;
                } else if SetTimer(Some(timer_window), SAMPLE, interval, None) == 0 {
                    return Err(Error::from_thread());
                }
                timer = interval;
            }
            if PENDING.get() != 0 {
                continue;
            }
            let mut msg = MSG::default();
            if !hidden
                && width > 0.
                && height > 0.
                && let Some(cadence) = peers
                    .iter()
                    .chain([&*active])
                    .filter(|p| {
                        p.view.animating() || p.thumbnails.animating() || p.selection_moving()
                    })
                    .map(|p| p.screen.and_then(|s| s.period).unwrap_or(period))
                    .min()
            {
                if wait_for_frame(clock.as_ref(), cadence.saturating_sub(frame.elapsed()))? {
                    if active.view.animating() || peers.iter().any(|p| p.view.animating()) {
                        dirty = true;
                    } else {
                        frame = Instant::now();
                        for surface in peers.iter_mut().chain([&mut *active]) {
                            surface.tick_selection()?;
                            if surface.thumbnails.animating() {
                                surface.thumbnails.tick();
                            }
                        }
                    }
                }
                // Process a pending click even if the frame itself ran late.
                if !PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE).as_bool() {
                    continue;
                }
            }
            // The normal sample timer stops when hidden. Wait on the supervisor
            // as well as input so its exit still wakes a completely idle UI.
            if hidden && let Some(parent) = crate::guardian::parent_handle() {
                match MsgWaitForMultipleObjectsEx(
                    Some(&[parent]),
                    u32::MAX,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                ) {
                    WAIT_OBJECT_0 => return Ok(Route::Quit),
                    WAIT_FAILED => return Err(Error::from_thread()),
                    _ if !PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE).as_bool() => continue,
                    _ => {}
                }
            }
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => return Err(Error::from_thread()),
                0 if msg.wParam.0 == 0 => return Ok(Route::Quit),
                0 => return Err(E_FAIL.into()),
                _ => {}
            }
            let input_source = CloseInput::source(&msg);
            if matches!(msg.message, VOICE_CHANGE | ALERT_CHANGE) && msg.hwnd.is_invalid() {
                if !hidden
                    && match msg.message {
                        VOICE_CHANGE => app.voice_changed(),
                        _ => app.alert_changed(),
                    }
                {
                    dirty = true;
                    update_peers = true;
                }
                continue;
            }
            if msg.message == AUDIO_PULSE && msg.hwnd.is_invalid() {
                if let Some(level) = bands.as_ref().and_then(|s| s.take()) {
                    retry_audio = AudioRetry::default();
                    let levels = crate::sources::GlowLevels {
                        media: Some(level),
                        discord: None,
                    };
                    for surface in peers.iter_mut().chain([&mut *active]) {
                        surface.update_glow(levels)?;
                    }
                }
                continue;
            }
            if coverage.is_some() && msg.message == coverage::CHANGED && msg.hwnd.is_invalid() {
                if coverage::refresh(app, &msg) {
                    dirty = true;
                    update_peers = true;
                }
                continue;
            }
            if msg.message == WM_TIMER
                && msg.wParam.0 == RETIRE
                && (active.owns(msg.hwnd) || peers.iter().any(|p| p.owns(msg.hwnd)))
            {
                dirty = true;
                update_peers = true;
                continue;
            }
            if msg.message == WM_TIMER && msg.hwnd == timer_window && msg.wParam.0 == SAMPLE {
                if crate::guardian::lost_parent() {
                    return Ok(Route::Quit);
                }
                if !hidden {
                    // GetMessage can dispatch OLE callbacks before returning a
                    // timer. Never service a dwell against the previous point.
                    if let Some(drag) = &drag {
                        if previous_drag != drag.current() {
                            continue;
                        }
                        if let Some(hover) = previous_drag
                            && (hover.window != active.hwnd()
                                || (GetAsyncKeyState(i32::from(VK_LBUTTON.0)) >= 0
                                    && GetAsyncKeyState(i32::from(VK_RBUTTON.0)) >= 0)
                                || pointer_window().is_none_or(|(under, _)| under != hover.window))
                        {
                            drag.cancel();
                            continue;
                        }
                    }
                    // A blur clears hover even if the pointer stays over a bar.
                    // Reconcile lost movement on the existing tick, without
                    // activating Glass or treating screen geometry as ownership.
                    if mode.is_some()
                        && previous_drag.is_none()
                        && app.can_follow_pointer()
                        && GetCapture().is_invalid()
                        && let Some((under, mut point)) = pointer_window()
                    {
                        if !active.owns(under)
                            && let Some(peer) = peers.iter_mut().find(|p| p.owns(under))
                        {
                            select_surface(active, peer, app, motion, system_light);
                            cursor = (-1., -1.);
                            tracking_leave = None;
                            place_caret = None;
                            dirty = true;
                            update_peers = true;
                        }
                        let local = (active.owns(under)
                            && ScreenToClient(active.hwnd(), &mut point).as_bool())
                        .then_some((point, active.dimensions.2));
                        if let Some(next) = hover_update(cursor, local) {
                            cursor = next;
                            dirty |= app.event(Event::Move(next.0, next.1));
                            if !dirty {
                                dirty = active.launcher_pointer(cursor);
                            }
                        }
                    }
                    crate::catalog::discard_unused();
                    let refresh = app.event(Event::Tick);
                    // Tick may have paused playback or entered a call. Check the
                    // new route before applying even one cached meter reading.
                    let meter = media_visible
                        && bands.is_none()
                        && matches!(
                            app.glow_source(),
                            GlowSource::Meter | GlowSource::ExceptDiscord(_)
                        );
                    let levels = app.sample_glow(meter, discord_visible);
                    if levels.media.is_some() || levels.discord.is_some() {
                        for surface in peers.iter_mut().chain([&mut *active]) {
                            surface.update_glow(levels)?;
                        }
                    }
                    dirty |= refresh;
                    update_peers |= refresh;
                }
                continue;
            }
            if msg.message == WM_HOTKEY && msg.hwnd.is_invalid() {
                if keys.as_ref().is_some_and(|key| key.matches(msg.wParam.0)) {
                    if crate::guardian::supervised_desktop() {
                        return Ok(Route::Quit);
                    }
                    app.windowed("Returned to the Glass window");
                    return Ok(Route::Rebuild);
                }
                continue;
            }
            let mut translate = true;
            if !active.owns(msg.hwnd)
                && GetCapture().is_invalid()
                && app.can_follow_pointer()
                && matches!(
                    msg.message,
                    WM_LBUTTONDOWN
                        | WM_RBUTTONDOWN
                        | WM_MBUTTONDOWN
                        | WM_KEYDOWN
                        | WM_MOUSEMOVE
                        | WM_MOUSEWHEEL
                        | WM_MOUSEHWHEEL
                )
                && let Some(peer) = peers.iter_mut().find(|p| p.owns(msg.hwnd))
            {
                select_surface(active, peer, app, motion, system_light);
                tracking_leave = None;
                place_caret = None;
                cursor = (-1., -1.);
                dirty = true;
                update_peers = true;
            }
            let hwnd = active.hwnd();
            let (width, height, scale) = active.dimensions;
            if input_source.is_some() && (hidden || msg.hwnd != hwnd) {
                close_input.press = None;
            }
            if active.owns(msg.hwnd) && !hidden {
                if msg.hwnd != hwnd && matches!(msg.message, WM_LBUTTONDOWN | WM_RBUTTONDOWN) {
                    PRIOR_WINDOW.set(Some(GetForegroundWindow().0 as isize));
                    // Only the matching interface can own capture and keyboard
                    // focus for this click. Never activate the widget window.
                    if GetForegroundWindow() != hwnd {
                        let _ = SetForegroundWindow(hwnd);
                    }
                }
                let param = msg.wParam.0;
                let x = msg.lParam.0 as i16 as f32 / scale;
                let y = (msg.lParam.0 >> 16) as i16 as f32 / scale;
                let hit = || target(app.hits(), x, y).cloned();
                let gesture = input_source.and_then(|source| {
                    let focused = msg.hwnd == hwnd
                        && GetForegroundWindow() == hwnd
                        && (!matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN)
                            || GetFocus() == hwnd)
                        && (msg.message != WM_SYSKEYDOWN
                            || (held.is_some()
                                && app.switch_target().is_some()
                                && [VK_CONTROL, VK_SHIFT, VK_LWIN, VK_RWIN]
                                    .into_iter()
                                    .all(|key| GetKeyState(i32::from(key.0)) >= 0)))
                        && (msg.message != WM_LBUTTONUP || GetCapture() == hwnd)
                        && !panning
                        && PENDING.get() & (CANCEL | CAPTURE_LOST | BLUR) == 0;
                    close_input.observe(&msg, source, focused, GetTickCount(), || {
                        if msg.message == WM_KEYDOWN {
                            // W only qualifies for the focused switcher's Ctrl+W command.
                            return (GetKeyState(i32::from(VK_CONTROL.0)) < 0
                                && [VK_SHIFT, VK_LWIN, VK_RWIN]
                                    .into_iter()
                                    .all(|key| GetKeyState(i32::from(key.0)) >= 0))
                            .then(|| app.switch_target().map(|w| w.id))
                            .flatten();
                        }
                        let prefix = if matches!(msg.message, WM_LBUTTONDOWN | WM_LBUTTONUP) {
                            "closeApp:"
                        } else {
                            "activate:"
                        };
                        target(app.hits(), x, y)?
                            .action
                            .strip_prefix(prefix)?
                            .parse()
                            .ok()
                    })
                });
                let event = match msg.message {
                    WM_MOUSEMOVE => {
                        if tracking_leave != Some(msg.hwnd)
                            && x >= 0.
                            && x < width
                            && y >= 0.
                            && y < height
                        {
                            TrackMouseEvent(&mut TRACKMOUSEEVENT {
                                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: msg.hwnd,
                                ..Default::default()
                            })?;
                            tracking_leave = Some(msg.hwnd);
                        }
                        let previous = cursor;
                        cursor = (x, y);
                        let action = target(app.hits(), x, y).map_or("", |h| h.action.as_str());
                        let shape = match app.cursor(action) {
                            Cursor::Arrow => IDC_ARROW,
                            Cursor::Resize => IDC_SIZENWSE,
                            Cursor::Move => IDC_SIZEALL,
                            Cursor::Hand => IDC_HAND,
                            Cursor::Text => IDC_IBEAM,
                        };
                        if let Ok(icon) = LoadCursorW(None, shape) {
                            SetCursor(Some(icon));
                        }
                        if selecting {
                            active.text_position(x, y).map(|i| Event::Caret(i, true))
                        } else if let Some((sx, sy)) = touch
                            && (panning || (x - sx).hypot(y - sy) > 7.)
                        {
                            let (px, py) = if panning { previous } else { (sx, sy) };
                            panning |= app.event(Event::Pan(x - px, y - py, sx, sy));
                            dirty |= panning;
                            (!panning).then_some(Event::Move(x, y))
                        } else {
                            Some(Event::Move(x, y))
                        }
                    }
                    WM_MOUSELEAVE => {
                        if tracking_leave != Some(msg.hwnd) {
                            continue;
                        }
                        tracking_leave = None;
                        if GetCapture() == hwnd
                            || mode.is_some()
                                && pointer_window().is_some_and(|(under, _)| under == msg.hwnd)
                        {
                            None
                        } else {
                            cursor = (-1., -1.);
                            Some(Event::Move(-1., -1.))
                        }
                    }
                    WM_LBUTTONDOWN => {
                        let _ = SetCapture(hwnd);
                        touch = input_source
                            .is_some_and(|input| input.deviceType == IMDT_TOUCH)
                            .then_some((x, y));
                        cursor = (x, y);
                        selecting = hit().is_some_and(|h| app.cursor(&h.action) == Cursor::Text);
                        Some(Event::Down(hit(), x, y, PRIOR_WINDOW.take()))
                    }
                    WM_LBUTTONUP => {
                        if GetCapture() == hwnd {
                            ReleaseCapture()?;
                        }
                        touch = None;
                        selecting = false;
                        if std::mem::take(&mut panning) {
                            Some(Event::Cancel)
                        } else {
                            Some(Event::Up(hit(), x, y))
                        }
                    }
                    WM_RBUTTONUP => Some(Event::Context(hit(), x, y)),
                    WM_MBUTTONUP => Some(Event::Middle(hit())),
                    WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                        let mut point = POINT {
                            x: msg.lParam.0 as i16 as i32,
                            y: (msg.lParam.0 >> 16) as i16 as i32,
                        };
                        let wheel = if msg.message == WM_MOUSEWHEEL {
                            Event::Wheel
                        } else {
                            Event::Horizontal
                        };
                        ScreenToClient(hwnd, &mut point).as_bool().then_some(wheel(
                            (param >> 16) as i16 as f32 / 120.,
                            point.x as f32 / scale,
                            point.y as f32 / scale,
                        ))
                    }
                    WM_SYSKEYDOWN
                        if held.is_some() && switcher_system_key(key(param as u16), gesture) =>
                    {
                        if msg.lParam.0 & (1 << 30) == 0
                            || matches!(
                                key(param as u16),
                                Key::Left | Key::Right | Key::Up | Key::Down
                            )
                        {
                            with_close_gesture(gesture, || {
                                app.event(Event::Key(key(param as u16), false, false))
                            });
                            if let Some(session) = &mut held {
                                session.arm(app);
                            }
                            dirty = true;
                        }
                        continue;
                    }
                    WM_KEYDOWN
                        if msg.lParam.0 & (1 << 30) != 0
                            && matches!(
                                key(param as u16),
                                Key::Delete | Key::Enter | Key::Other(122)
                            ) =>
                    {
                        None
                    }
                    WM_KEYDOWN => {
                        // A focused button can open a text editor. Translating its
                        // activation key would type a space into that new field.
                        translate = param != usize::from(VK_SPACE.0) || !app.space_is_command();
                        let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                        let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
                        if ctrl
                            && param == usize::from(VK_W.0)
                            && app.switching()
                            && gesture.is_none()
                        {
                            continue;
                        }
                        Some(Event::Key(key(param as u16), ctrl, shift))
                    }
                    WM_CHAR
                        if GetKeyState(VK_CONTROL.0 as i32) < 0
                            && GetKeyState(VK_MENU.0 as i32) >= 0 =>
                    {
                        None
                    }
                    WM_CHAR => {
                        let code = param as u16;
                        if (0xd800..=0xdbff).contains(&code) {
                            surrogate = Some(code);
                            None
                        } else {
                            let value = match surrogate.take() {
                                Some(hi) if (0xdc00..=0xdfff).contains(&code) => {
                                    0x10000 + ((hi as u32 - 0xd800) << 10) + (code as u32 - 0xdc00)
                                }
                                _ => code as u32,
                            };
                            char::from_u32(value)
                                .filter(|c| !c.is_control())
                                .map(Event::Text)
                        }
                    }
                    _ => None,
                };
                if let Some(event) = event {
                    let shared =
                        !peers.is_empty() && !matches!(event, Event::Move(..) | Event::Text(_));
                    let navigation = matches!(
                        event,
                        Event::Key(Key::Tab | Key::Up | Key::Down | Key::Left | Key::Right, ..)
                    );
                    let pointer_move = matches!(event, Event::Move(..));
                    let changed = with_close_gesture(gesture, || app.event(event));
                    update_peers |= shared && changed;
                    dirty |= changed;
                    if !dirty && pointer_move {
                        dirty = active.launcher_pointer(cursor);
                    }
                    if navigation && let Some(session) = &mut held {
                        session.arm(app);
                    }
                    if selecting && msg.message == WM_LBUTTONDOWN && dirty {
                        place_caret = Some((x, y, GetKeyState(VK_SHIFT.0 as i32) < 0));
                    }
                }
            }
            if translate {
                let _ = TranslateMessage(&msg);
            }
            DispatchMessageW(&msg);
        }
    }
    Ok(Route::Quit)
}

#[test]
fn setup_accepts_only_the_five_integer_navigation_messages() {
    use SetupPage::*;

    assert_eq!(OPEN_SETUP, 0x8014);
    for (index, page) in [Accounts, Spotify, Discord, Gmail, SkipWelcome]
        .into_iter()
        .enumerate()
    {
        let value = WPARAM(index + 1);
        assert_eq!(SetupPage::decode(value, LPARAM(0)), Some(page));
        assert_eq!(SetupPage::decode(value, LPARAM(1)), None);
        assert_eq!(SetupPage::decode(value, LPARAM(-1)), None);
    }
    for value in [0, 6, 257, usize::MAX] {
        assert_eq!(SetupPage::decode(WPARAM(value), LPARAM(0)), None);
    }
}

#[test]
fn setup_retries_acknowledge_only_the_matching_routed_page_once() {
    use SetupPage::*;

    let now = Instant::now();
    let send = |target, page| request_setup(target, page, now, || true).0;
    let complete = |success| {
        let mut request = SETUP_REQUEST.get().unwrap();
        request.routed = Some(success);
        SETUP_REQUEST.set(Some(request));
        assert_eq!(PENDING.take(), SETUP);
    };
    assert_eq!(request_setup(HWND_TOP, Spotify, now, || false).0, 0);
    assert!(SETUP_REQUEST.get().is_none());
    assert_eq!(send(HWND_TOP, Spotify), 2);
    assert_eq!(send(HWND_TOP, Spotify), 2);
    assert_eq!(send(HWND_TOP, Discord), 0);
    complete(true);
    assert_eq!(send(HWND_BOTTOM, Spotify), 2);
    complete(true);
    assert_eq!(send(HWND_BOTTOM, Discord), 2);
    complete(false);
    assert_eq!(send(HWND_BOTTOM, Discord), 0);
    assert_eq!(send(HWND_TOP, Accounts), 2);
    complete(true);
    assert_eq!(send(HWND_TOP, Accounts), 1);
    assert_eq!(send(HWND_TOP, Accounts), 2);
    complete(true);
    let later = now + Duration::from_secs(2);
    assert_eq!(request_setup(HWND_TOP, Accounts, later, || true).0, 2);
    complete(true);
    assert_eq!(request_setup(HWND_TOP, Accounts, later, || false).0, 1);
    assert!(SETUP_REQUEST.get().is_none());
}

#[test]
fn desktop_hover_recovers_after_blur_without_clicks_or_repeated_motion() {
    let outside = (-1., -1.);
    let over = Some((POINT { x: 750, y: 1200 }, 1.5));
    let restored = hover_update(outside, over).unwrap();
    assert_eq!(restored, (500., 800.));
    assert_eq!(hover_update(restored, over), None);
    assert_eq!(hover_update(restored, None), Some(outside));
    assert_eq!(hover_update(outside, None), None);
}

#[cfg(test)]
mod close_tests {
    use super::*;
    use windows::Win32::UI::Input::{IMO_INJECTED, IMO_SYSTEM};

    const MOUSE: INPUT_MESSAGE_SOURCE = INPUT_MESSAGE_SOURCE {
        originId: IMO_HARDWARE,
        deviceType: IMDT_MOUSE,
    };

    #[test]
    fn only_a_matching_press_can_close_once() {
        let mut input = CloseInput::default();
        let mut click = |message, time, source, id, hwnd| {
            let msg = MSG {
                message,
                time,
                hwnd,
                ..Default::default()
            };
            input.observe(&msg, source, true, time, || Some(id))
        };
        let owner = HWND(std::ptr::dangling_mut());
        let touch = INPUT_MESSAGE_SOURCE {
            deviceType: IMDT_TOUCH,
            ..MOUSE
        };
        assert_eq!(click(WM_LBUTTONDOWN, 100, touch, 2, owner), None);
        assert_eq!(click(WM_LBUTTONUP, 140, touch, 2, owner), Some(140));
        assert_eq!(click(WM_LBUTTONDOWN, 100, touch, 2, owner), None);
        assert_eq!(click(WM_LBUTTONUP, 140, MOUSE, 2, owner), None);
        assert_eq!(click(WM_MBUTTONDOWN, 100, touch, 2, owner), None);
        assert_eq!(click(WM_MBUTTONUP, 140, touch, 2, owner), None);
        for (button, up) in [
            (WM_LBUTTONDOWN, WM_LBUTTONUP),
            (WM_MBUTTONDOWN, WM_MBUTTONUP),
        ] {
            assert_eq!(click(button, 100, MOUSE, 2, owner), None);
            assert_eq!(click(up, 140, MOUSE, 2, owner), Some(140));
            assert_eq!(click(up, 140, MOUSE, 2, owner), None);
            let other = if up == WM_LBUTTONUP {
                WM_MBUTTONUP
            } else {
                WM_LBUTTONUP
            };
            for (release, time, id, window) in [
                (up, 140, 3, owner),
                (up, 140, 2, HWND::default()),
                (other, 140, 2, owner),
                (up, 1101, 2, owner),
            ] {
                assert_eq!(click(button, 100, MOUSE, 2, owner), None);
                assert_eq!(click(release, time, MOUSE, id, window), None);
            }
            for origin in [IMO_INJECTED, IMO_SYSTEM] {
                let fake = INPUT_MESSAGE_SOURCE {
                    originId: origin,
                    ..MOUSE
                };
                assert_eq!(click(button, 100, fake, 2, owner), None);
                assert_eq!(click(up, 140, MOUSE, 2, owner), None);
                assert_eq!(click(button, 100, MOUSE, 2, owner), None);
                assert_eq!(click(up, 140, fake, 2, owner), None);
                assert_eq!(click(up, 140, MOUSE, 2, owner), None);
            }
        }
    }

    #[test]
    fn only_first_focused_key_press_is_eligible() {
        let keyboard = INPUT_MESSAGE_SOURCE {
            deviceType: IMDT_KEYBOARD,
            ..MOUSE
        };
        let keydown = |vk: VIRTUAL_KEY, flags, source, active, now| {
            let msg = MSG {
                message: WM_KEYDOWN,
                time: 100,
                wParam: WPARAM(usize::from(vk.0)),
                lParam: LPARAM(flags),
                ..Default::default()
            };
            CloseInput::default().observe(&msg, source, active, now, || None)
        };
        for key in [VK_DELETE, VK_RETURN, VK_SPACE] {
            assert_eq!(keydown(key, 1, keyboard, true, 101), Some(100));
            for flags in [0, 2, 1 | (1 << 30), 1 | (1 << 31)] {
                assert_eq!(keydown(key, flags, keyboard, true, 101), None);
            }
            assert_eq!(keydown(key, 1, keyboard, false, 101), None);
            assert_eq!(keydown(key, 1, keyboard, true, 351), None);
            assert_eq!(keydown(key, 1, MOUSE, true, 101), None);
            assert_eq!(
                keydown(key, 1, INPUT_MESSAGE_SOURCE::default(), true, 101),
                None
            );
        }
        assert_eq!(keydown(VK_ESCAPE, 1, keyboard, true, 101), None);
        assert_eq!(keydown(VK_W, 1, keyboard, true, 101), None);
        let close_selected = |flags, active, source| {
            let msg = MSG {
                message: WM_KEYDOWN,
                time: 100,
                wParam: WPARAM(usize::from(VK_W.0)),
                lParam: LPARAM(flags),
                ..Default::default()
            };
            CloseInput::default().observe(&msg, source, active, 101, || Some(1))
        };
        assert_eq!(close_selected(1, true, keyboard), Some(100));
        assert_eq!(close_selected(1 | (1 << 30), true, keyboard), None);
        assert_eq!(close_selected(1, false, keyboard), None);
        assert_eq!(
            close_selected(
                1,
                true,
                INPUT_MESSAGE_SOURCE {
                    originId: IMO_INJECTED,
                    ..keyboard
                }
            ),
            None
        );
        assert!(fresh(u32::MAX - 4, 5));
        assert!(!fresh(101, 100));
    }

    #[test]
    fn switcher_delete_requires_a_focused_first_alt_press() {
        let alt = 1 | (1 << 29);
        let route = |vk: VIRTUAL_KEY, flags, origin, focused| {
            let msg = MSG {
                message: WM_SYSKEYDOWN,
                time: 100,
                wParam: WPARAM(usize::from(vk.0)),
                lParam: LPARAM(flags),
                ..Default::default()
            };
            let source = INPUT_MESSAGE_SOURCE {
                deviceType: IMDT_KEYBOARD,
                originId: origin,
            };
            let gesture = CloseInput::default().observe(&msg, source, focused, 101, || None);
            (switcher_system_key(key(vk.0), gesture), gesture)
        };
        assert_eq!(route(VK_DELETE, alt, IMO_HARDWARE, true), (true, Some(100)));
        for flags in [1, alt | (1 << 30), alt + 1] {
            assert_eq!(route(VK_DELETE, flags, IMO_HARDWARE, true), (false, None));
        }
        assert_eq!(route(VK_DELETE, alt, IMO_HARDWARE, false), (false, None));
        assert_eq!(route(VK_DELETE, alt, IMO_INJECTED, true), (false, None));
        assert_eq!(route(VK_SPACE, alt, IMO_HARDWARE, true), (false, None));
        assert_eq!(route(VK_RETURN, alt, IMO_HARDWARE, true), (true, None));
    }

    #[test]
    fn permission_is_consumed_once_and_cleared_after_dispatch() {
        with_close_gesture(Some(7), || {
            assert_eq!(CLOSE_GESTURE.take(), Some(7));
            assert_eq!(take_close_gesture(), None);
        });
        with_close_gesture(Some(10), || assert_eq!(CLOSE_GESTURE.get(), Some(10)));
        assert_eq!(CLOSE_GESTURE.get(), None);
        with_close_gesture(None, || assert_eq!(take_close_gesture(), None));
    }
}
