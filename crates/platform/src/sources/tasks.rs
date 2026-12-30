mod elevated;
use crate::catalog::PackageId;
pub use elevated::CloseRequests;
pub(crate) use elevated::is_elevated;
use std::{
    collections::HashMap,
    mem::size_of,
    path::{Component, Path, Prefix},
    ptr,
};
use windows::{
    Win32::{
        Foundation::{
            APPMODEL_ERROR_NO_APPLICATION, APPMODEL_ERROR_NO_PACKAGE, CloseHandle, E_ACCESSDENIED,
            ERROR_INVALID_WINDOW_HANDLE, ERROR_NOT_ENOUGH_QUOTA, HWND, LPARAM, NO_ERROR, POINT,
            RECT, WIN32_ERROR,
        },
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::{
                EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
                MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
            },
        },
        Storage::Packaging::Appx::{GetApplicationUserModelId, GetPackageFamilyName},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoCreateInstance,
                CoInitializeEx, CoUninitialize,
            },
            Threading::{
                GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
        UI::{
            Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_MOUSE, IsWindowEnabled, MOUSEEVENTF_MOVE, MOUSEINPUT,
                SendInput,
            },
            Shell::{IVirtualDesktopManager, VirtualDesktopManager},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, HRESULT, PWSTR, Result},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    pub id: isize,
    pub title: String,
    pub app: String,
    artwork: Artwork,
    pub(crate) desktop_program: bool,
    pub maximized: bool,
    coverage: Coverage,
    pub foreground: bool,
    /// None when only one display remains or Windows cannot classify it.
    pub secondary: Option<bool>,
    /// Borrowed display identity for the current topology only.
    pub display: Option<isize>,
    owner: Owner,
}

/// Only an exact catalogue match can supply a name for saved history.
/// A package alias can supply artwork without changing that identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Artwork {
    Caption,
    Process,
    Installed(isize),
    Alias(isize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    Clear,
    WorkArea,
    FullScreen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Owner {
    process: u32,
    thread: u32,
}

impl Owner {
    pub(crate) fn identity(self) -> u64 {
        (u64::from(self.process) << 32) | u64::from(self.thread)
    }

    fn confirmed(
        self,
        membership: Result<BOOL>,
        recheck: impl FnOnce() -> Option<Self>,
    ) -> Result<Option<Self>> {
        Ok((membership?.as_bool() && recheck() == Some(self)).then_some(self))
    }
}

fn manager() -> Result<IVirtualDesktopManager> {
    let local = CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER;
    // SAFETY: The observation worker and UI each initialise their own COM apartment.
    // This system interface never leaves the calling thread.
    unsafe { CoCreateInstance(&VirtualDesktopManager, None, local) }
}

pub(crate) fn on_current_desktop(hwnd: HWND) -> bool {
    manager().is_ok_and(|desktop| {
        // SAFETY: Read-only membership check on this thread's own Glass host.
        unsafe { desktop.IsWindowOnCurrentVirtualDesktop(hwnd) }
            .is_ok_and(|current| current.as_bool())
    })
}

fn checked_owner(hwnd: HWND, desktop: &IVirtualDesktopManager) -> Result<Option<Owner>> {
    let Some(candidate) = owner(hwnd) else {
        return Ok(None);
    };
    // SAFETY: Query only the borrowed top-level window. Recheck its eligibility
    // after COM returns in case it was hidden, destroyed or reassigned.
    let membership = unsafe { desktop.IsWindowOnCurrentVirtualDesktop(hwnd) };
    candidate.confirmed(membership, || owner(hwnd))
}

/// For explicit UI actions, including returning focus after a cancelled switch.
/// Animation ticks use only the cheap local owner and DWM cloak checks below.
pub(crate) fn current_window_owner(hwnd: HWND) -> Option<Owner> {
    checked_owner(hwnd, &manager().ok()?).ok()?
}

fn eligible_style(style: u32, owned: bool) -> bool {
    style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0
        && (!owned || style & WS_EX_APPWINDOW.0 != 0)
}

pub(crate) fn owner(hwnd: HWND) -> Option<Owner> {
    visible_owner(hwnd, false)
}

fn visible_owner(hwnd: HWND, modal: bool) -> Option<Owner> {
    let mut process = 0;
    let mut cloaked = 0u32;
    // SAFETY: HWND is borrowed. The system validates it on every call.
    // Both output pointers refer to writable stack values of the requested size.
    unsafe {
        let thread = GetWindowThreadProcessId(hwnd, Some(&mut process));
        if thread == 0
            || process == 0
            || process == GetCurrentProcessId()
            || hwnd == GetShellWindow()
            || GetAncestor(hwnd, GA_ROOT) != hwnd
            || !IsWindowVisible(hwnd).as_bool()
            || !eligible_style(
                GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
                !modal && GetWindow(hwnd, GW_OWNER).is_ok(),
            )
        {
            return None;
        }
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            ptr::from_mut(&mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
        .ok()?;
        (cloaked == 0).then_some(Owner { process, thread })
    }
}

fn caption(hwnd: HWND) -> Option<String> {
    let mut text = [0u16; 1024];
    // SAFETY: Only foreign top-level captions are queried. The slice bounds
    // the copy, and GetWindowTextW does not send WM_GETTEXT to a foreign app.
    let length = unsafe { GetWindowTextW(hwnd, &mut text) } as usize;
    let title = String::from_utf16_lossy(text.get(..length)?);
    (!title.trim().is_empty()).then_some(title)
}

fn desktop_program(path: &Path, status: WIN32_ERROR) -> bool {
    // The window scanner only checks syntax. The action worker performs full
    // local drive, directory, reparse point and file checks on selection.
    matches!(
        status,
        APPMODEL_ERROR_NO_APPLICATION | APPMODEL_ERROR_NO_PACKAGE
    ) && path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        && path.is_absolute()
        && matches!(path.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_)))
}

fn process_details(id: u32) -> Option<(String, Option<PackageId>, bool)> {
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    let mut model = [0u16; 256];
    let mut model_len = model.len() as u32;
    // SAFETY: Only query permission is requested. Close the non-inheritable
    // handle after the bounded copy, including on a query failure.
    let (status, family) = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        );
        let status =
            GetApplicationUserModelId(process, &mut model_len, Some(PWSTR(model.as_mut_ptr())));
        let family = status == APPMODEL_ERROR_NO_APPLICATION && {
            model_len = model.len() as u32;
            GetPackageFamilyName(process, &mut model_len, Some(PWSTR(model.as_mut_ptr())))
                == NO_ERROR
        };
        let _ = CloseHandle(process);
        result.ok()?;
        (status, family)
    };
    let package = (status == NO_ERROR || family).then(|| {
        let id = String::from_utf16_lossy(model.split(|&c| c == 0).next().unwrap_or_default());
        if family {
            PackageId::Family(id)
        } else {
            PackageId::App(id)
        }
    });
    let image = String::from_utf16(path.get(..len as usize)?).ok()?;
    let program = desktop_program(Path::new(&image), status);
    Some((image, package, program))
}

fn app_name(id: u32) -> Option<(String, bool, Artwork)> {
    let (image, package, program) = process_details(id)?;
    let installed = match &package {
        Some(PackageId::App(id)) => crate::catalog::window_app(&image, Some(id)),
        Some(PackageId::Family(_)) | None => crate::catalog::window_app(&image, None),
    };
    if let Some((label, icon)) = installed {
        return Some((label, program, Artwork::Installed(icon)));
    }
    let label = Path::new(&image).file_stem()?.to_str()?.to_owned();
    let artwork = package
        .as_ref()
        .and_then(crate::catalog::package_icon)
        .map_or(Artwork::Process, Artwork::Alias);
    Some((label, program, artwork))
}

// Legacy packaged windows share a frame host. Read identity from its direct
// CoreWindow child. All DWM, focus, close and ownership checks stay on the frame.
fn app_process(frame: HWND, owner: u32) -> u32 {
    let mut class = [0u16; 32];
    // SAFETY: These queries borrow both HWNDs. Only the process identifier
    // is used, for read-only application discovery on the observation worker.
    unsafe {
        let length = GetClassNameW(frame, &mut class) as usize;
        if class[..length]
            .iter()
            .copied()
            .eq("ApplicationFrameWindow".encode_utf16())
            && let Ok(child) = FindWindowExW(
                Some(frame),
                None,
                windows::core::w!("Windows.UI.Core.CoreWindow"),
                None,
            )
        {
            let mut pid = 0;
            if GetWindowThreadProcessId(child, Some(&mut pid)) != 0 && pid != 0 {
                return pid;
            }
        }
    }
    owner
}

/// Keep one apartment and manager on the observation worker. Membership itself
/// is always queried afresh. No workspace identifiers or other desktops are read.
#[derive(Default)]
pub struct TaskList {
    initialized: bool,
    desktop: Option<IVirtualDesktopManager>,
    handles: Vec<HWND>,
    labels: HashMap<u32, usize>,
}

impl TaskList {
    pub fn windows(&mut self) -> Vec<Window> {
        if !self.initialized {
            // SAFETY: The observation worker owns this MTA reference until drop.
            if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
                return Vec::new();
            }
            self.initialized = true;
        }
        let Some(desktop) = self.desktop.take().or_else(|| manager().ok()) else {
            return Vec::new();
        };
        let mut failed = false;
        let result = enumerate(&mut self.handles, &mut self.labels, |hwnd| {
            checked_owner(hwnd, &desktop)
                .inspect_err(|_| failed = true)
                .ok()?
        });
        // A shell restart can disconnect the manager. Skip unconfirmed windows
        // and reconnect at the next observation, never once per failed window.
        self.desktop = (!failed).then_some(desktop);
        result
    }
}

impl Drop for TaskList {
    fn drop(&mut self) {
        if self.initialized {
            self.desktop = None;
            // SAFETY: Balance only a successful CoInitializeEx on this same worker,
            // after releasing the apartment-bound manager.
            unsafe { CoUninitialize() };
        }
    }
}

fn fills_work_area(
    minimized: bool,
    maximized: bool,
    work: RECT,
    frame: impl FnOnce() -> Option<RECT>,
) -> bool {
    !minimized
        && (maximized
            || frame().is_some_and(|r| {
                r.left <= work.left
                    && r.top <= work.top
                    && r.right >= work.right
                    && r.bottom >= work.bottom
            }))
}

pub(crate) fn visible_frame(hwnd: HWND) -> Option<RECT> {
    let mut frame = RECT::default();
    // SAFETY: DWM validates the borrowed HWND and writes one physical-pixel RECT.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            ptr::from_mut(&mut frame).cast(),
            size_of::<RECT>() as u32,
        )
        .ok()?;
    }
    Some(frame)
}

// Only successful lookups can be shared. A title fallback belongs to its
// window and may differ between documents in the very same process.
fn process_label(
    labels: &mut HashMap<u32, usize>,
    windows: &[Window],
    pid: u32,
    resolve: impl FnOnce(u32) -> Option<(String, bool, Artwork)>,
) -> Option<(String, bool, Artwork)> {
    if let Some(&index) = labels.get(&pid) {
        let window = &windows[index];
        return Some((window.app.clone(), window.desktop_program, window.artwork));
    }
    let name = resolve(pid)?;
    labels.insert(pid, windows.len());
    Some(name)
}

pub(crate) fn enumerate_handles(handles: &mut Vec<HWND>) -> Result<()> {
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: EnumWindows calls this synchronously with the pointer passed
        // below. No reference to the vector survives this callback.
        unsafe { &mut *(data.0 as *mut Vec<HWND>) }.push(hwnd);
        BOOL(1)
    }

    // Keep only scratch capacity across snapshots. App registration can change
    // and Windows can reuse a PID after its owner exits.
    handles.clear();
    // SAFETY: The callback borrows this vector exclusively until enumeration returns.
    unsafe { EnumWindows(Some(collect), LPARAM(ptr::from_mut(handles) as isize)) }
}

fn enumerate(
    handles: &mut Vec<HWND>,
    labels: &mut HashMap<u32, usize>,
    mut eligible: impl FnMut(HWND) -> Option<Owner>,
) -> Vec<Window> {
    labels.clear();
    if enumerate_handles(handles).is_err() {
        return Vec::new();
    }
    // SAFETY: Snapshot identity only. Actions still revalidate the target.
    let foreground = unsafe { GetForegroundWindow() };
    let multiple = has_other_screen();
    let mut windows = Vec::new();
    for hwnd in handles.drain(..) {
        let Some(owner) = eligible(hwnd) else {
            continue;
        };
        let Some(title) = caption(hwnd) else { continue };
        let pid = app_process(hwnd, owner.process);
        let (app, desktop_program, artwork) = process_label(labels, &windows, pid, app_name)
            .unwrap_or_else(|| (title.clone(), false, Artwork::Caption));
        let mut window = Window {
            id: hwnd.0 as isize,
            title,
            maximized: false,
            coverage: Coverage::Clear,
            foreground: hwnd == foreground,
            secondary: None,
            display: None,
            app,
            artwork,
            desktop_program: desktop_program && pid == owner.process,
            owner,
        };
        window.read_placement(hwnd, multiple);
        windows.push(window);
    }
    labels.clear();
    windows
}

impl Window {
    /// Never put a title fallback into saved launch history. A verified app
    /// such as Calculator can legitimately have the same name and caption.
    pub fn has_app_name(&self) -> bool {
        matches!(self.artwork, Artwork::Installed(_))
            || self.icon_name().is_some() && self.app != self.title
    }

    /// Only an application or process label can be matched to another window
    /// or a catalogue entry. A document caption remains useful for display.
    pub fn icon_name(&self) -> Option<&str> {
        (self.artwork != Artwork::Caption).then_some(&self.app)
    }

    pub fn matches_app(&self, name: &str) -> bool {
        self.icon_name()
            .is_some_and(|app| app.eq_ignore_ascii_case(name))
    }

    /// Artwork only. Live thumbnails and actions must always use the actual HWND.
    pub fn icon_id(&self) -> isize {
        match self.artwork {
            Artwork::Installed(icon) | Artwork::Alias(icon) => icon,
            Artwork::Caption | Artwork::Process => self.id,
        }
    }

    #[cfg(any(test, feature = "offscreen-fixtures"))]
    pub fn caption_fixture(title: &str) -> Self {
        Self {
            artwork: Artwork::Caption,
            title: title.into(),
            app: title.into(),
            ..Self::fixture()
        }
    }

    #[cfg(any(test, feature = "offscreen-fixtures"))]
    pub fn fixture() -> Self {
        Self {
            id: 7,
            app: "Player".into(),
            artwork: Artwork::Process,
            desktop_program: true,
            title: "Track 1".into(),
            maximized: false,
            coverage: Coverage::Clear,
            foreground: false,
            secondary: None,
            display: None,
            owner: Owner {
                process: 1,
                thread: 2,
            },
        }
    }

    fn read_placement(&mut self, hwnd: HWND, multiple: bool) {
        // SAFETY: Read the physical monitor and show state of this borrowed HWND.
        let (id, minimized, maximized) = unsafe {
            (
                MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL),
                IsIconic(hwnd).as_bool(),
                IsZoomed(hwnd).as_bool(),
            )
        };
        let screen = monitor(id);
        self.display = screen.map(|_| id.0 as isize);
        self.secondary = screen
            .filter(|_| multiple)
            .map(|m| m.dwFlags & MONITORINFOF_PRIMARY == 0);
        self.maximized = maximized;
        self.coverage = screen.map_or(Coverage::Clear, |m| {
            if !fills_work_area(minimized, maximized, m.rcWork, || visible_frame(hwnd)) {
                Coverage::Clear
            } else if crate::gaming::covers_monitor(hwnd, &m, maximized) {
                Coverage::FullScreen
            } else {
                Coverage::WorkArea
            }
        });
    }

    /// Refresh just this window. A move within one display usually changes
    /// neither the launcher nor its backdrop, so no redraw is needed.
    pub fn refresh_placement(&mut self, hiding: bool) -> bool {
        let before = (self.display, self.coverage, self.maximized);
        if hiding || !self.still_current() {
            self.coverage = Coverage::Clear;
        } else {
            self.read_placement(HWND(self.id as *mut _), has_other_screen());
        }
        before != (self.display, self.coverage, self.maximized)
    }

    pub fn coverage(windows: &[Self], id: isize) -> Coverage {
        // Windows are enumerated in Z order. A maximised app in front of
        // a full-screen client gets the normal taskbar on this display.
        windows
            .iter()
            .find(|w| w.display == Some(id) && w.coverage != Coverage::Clear)
            .map_or(Coverage::Clear, |w| w.coverage)
    }

    /// Pair with the HWND, since one process thread can own many windows.
    pub fn preview_identity(&self) -> u64 {
        self.owner.identity()
    }

    pub fn still_current(&self) -> bool {
        owner(HWND(self.id as *mut _)) == Some(self.owner)
    }

    pub fn same_target(&self, other: &Self) -> bool {
        self.id == other.id && self.owner == other.owner
    }

    fn checked_target(&self) -> Result<Option<HWND>> {
        let hwnd = HWND(self.id as *mut _);
        let same = checked_owner(hwnd, &manager()?)? == Some(self.owner)
            && caption(hwnd).as_deref() == Some(self.title.as_str());
        Ok(same.then_some(hwnd))
    }

    fn validated(&self) -> Option<HWND> {
        self.checked_target().ok()?
    }

    /// Resolve the current owner on the action worker. A caption or a display
    /// name, even a unique match in the catalogue, cannot authorise a launch.
    pub(crate) fn program_path(&self) -> Option<String> {
        if current_window_owner(HWND(self.id as *mut _)) != Some(self.owner) {
            return None;
        }
        let (image, _, program) = process_details(self.owner.process)?;
        (program && self.still_current()).then_some(image)
    }
}

pub fn is_foreground(window: &Window) -> bool {
    // SAFETY: Borrow the current foreground handle. Do not infer focus from Z order.
    window
        .validated()
        .is_some_and(|hwnd| unsafe { GetForegroundWindow() == hwnd && !IsIconic(hwnd).as_bool() })
}

pub fn has_other_screen() -> bool {
    // SAFETY: This metric counts visible displays and needs no caller-owned storage.
    unsafe { GetSystemMetrics(SM_CMONITORS) > 1 }
}

fn monitor(handle: HMONITOR) -> Option<MONITORINFO> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: Windows validates the borrowed monitor and writes one sized structure.
    (!handle.is_invalid() && unsafe { GetMonitorInfoW(handle, &mut info) }.as_bool())
        .then_some(info)
}

pub(crate) fn screens() -> Option<Vec<(HMONITOR, MONITORINFO)>> {
    unsafe extern "system" fn collect(id: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        if let Some(info) = monitor(id) {
            // SAFETY: Enumeration is synchronous. The local list outlives every callback.
            unsafe { &mut *(data.0 as *mut Vec<(HMONITOR, MONITORINFO)>) }.push((id, info));
        }
        BOOL(1)
    }
    let mut screens = Vec::<(HMONITOR, MONITORINFO)>::new();
    let data = LPARAM(ptr::from_mut(&mut screens) as isize);
    // SAFETY: No callback retains the pointer after EnumDisplayMonitors returns.
    if !unsafe { EnumDisplayMonitors(None, None, Some(collect), data) }.as_bool() {
        return None;
    }
    Some(screens)
}

fn next_screen(current: RECT) -> Option<MONITORINFO> {
    successor(
        screens()?.into_iter().map(|(_, info)| info).collect(),
        current,
    )
}

fn successor(mut screens: Vec<MONITORINFO>, current: RECT) -> Option<MONITORINFO> {
    screens.sort_by_key(|m| (m.rcMonitor.left, m.rcMonitor.top));
    screens.dedup_by_key(|m| m.rcMonitor);
    let i = screens.iter().position(|m| m.rcMonitor == current)?;
    (screens.len() > 1).then(|| screens[(i + 1) % screens.len()])
}

fn dimensions(r: RECT) -> Option<(i32, i32)> {
    let w = r.right.checked_sub(r.left)?;
    let h = r.bottom.checked_sub(r.top)?;
    (w > 0 && h > 0).then_some((w, h))
}

/// Window placement uses workspace coordinates for ordinary top-level windows.
/// The cursor and monitor work areas are in screen coordinates. Account for
/// taskbars on the top and left without adding the offset on each move.
fn destination(
    normal: RECT,
    source: RECT,
    target: MONITORINFO,
    cursor: Option<POINT>,
    resizable: bool,
) -> Option<RECT> {
    let (width, height) = dimensions(normal)?;
    let (room_x, room_y) = dimensions(target.rcWork)?;
    if !resizable && (width > room_x || height > room_y) {
        return None;
    }
    let width = width.min(room_x);
    let height = height.min(room_y);
    let (x, y) = if let Some(point) = cursor {
        (
            point
                .x
                .checked_sub(target.rcWork.left)?
                .checked_sub(width / 2)?,
            point
                .y
                .checked_sub(target.rcWork.top)?
                .checked_sub(44.min(height / 2))?,
        )
    } else {
        (
            normal.left.checked_sub(source.left)?,
            normal.top.checked_sub(source.top)?,
        )
    };
    let left = target
        .rcMonitor
        .left
        .checked_add(x.clamp(0, room_x - width))?;
    let top = target
        .rcMonitor
        .top
        .checked_add(y.clamp(0, room_y - height))?;
    Some(RECT {
        left,
        top,
        right: left.checked_add(width)?,
        bottom: top.checked_add(height)?,
    })
}

fn place(window: &Window, cursor: Option<POINT>) -> Option<HWND> {
    let hwnd = window.validated()?;
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SAFETY: Borrowed handles, correctly sized placement buffer and no remote
    // pointers. Queue a single placement after rechecking the window's identity.
    unsafe {
        GetWindowPlacement(hwnd, &mut placement).ok()?;
        let source = monitor(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST))?;
        let target = match cursor {
            Some(point) => monitor(MonitorFromPoint(point, MONITOR_DEFAULTTONULL))?,
            None => next_screen(source.rcMonitor)?,
        };
        let resizable =
            WINDOW_STYLE(GetWindowLongW(hwnd, GWL_STYLE) as u32).contains(WS_THICKFRAME);
        placement.rcNormalPosition = destination(
            placement.rcNormalPosition,
            source.rcMonitor,
            target,
            cursor,
            resizable,
        )?;
        placement.flags &= WPF_RESTORETOMAXIMIZED;
        if cursor.is_some() || placement.showCmd == SW_SHOWNORMAL.0 as u32 {
            placement.flags = WINDOWPLACEMENT_FLAGS::default();
            placement.showCmd = SW_SHOWNOACTIVATE.0 as u32;
        }
        placement.flags |= WPF_ASYNCWINDOWPLACEMENT;
        if window.validated()? != hwnd {
            return None;
        }
        SetWindowPlacement(hwnd, &placement).ok()?;
    }
    Some(hwnd)
}

/// Preserve normal/minimised/maximised state. Success indicates a queued request.
pub fn move_to_next_screen(window: &Window) -> bool {
    place(window, None).is_some()
}

/// A deliberate thumbnail drop requests a normal window and foreground activation.
/// Windows can refuse activation even if the move was accepted.
pub fn drop_at_pointer(window: &Window) -> bool {
    let mut cursor = POINT::default();
    // SAFETY: Read the system cursor into one stack-allocated point.
    if unsafe { GetCursorPos(&mut cursor) }.is_err() {
        return false;
    }
    let Some(hwnd) = place(window, Some(cursor)) else {
        return false;
    };
    // SAFETY: Only the same eligible owner can receive the foreground request.
    window.validated() == Some(hwnd) && unsafe { SetForegroundWindow(hwnd) }.as_bool()
}

/// Windows may refuse foreground activation. Never attach another input queue.
pub fn activate(window: &Window) -> bool {
    activate_from(window, None)
}

pub(crate) fn activate_from(window: &Window, origin: Option<HWND>) -> bool {
    match request_focus(window, origin) {
        Ok(()) => true,
        Err(event) => {
            crate::diagnostics::record(event, 0);
            false
        }
    }
}

type FocusResult = std::result::Result<(), &'static str>;

fn stationary_move() -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: MOUSEEVENTF_MOVE,
                ..Default::default()
            },
        },
    }
}

fn retry_focus(origin: Option<HWND>, foreground: HWND, send: impl FnOnce() -> bool) -> bool {
    origin == Some(foreground) && !foreground.is_invalid() && send()
}

// Titles change during playback and browsing. Only activation uses this
// identity check. Close, minimize and movement still require the exact title.
fn verify_focus(
    window: &Window,
    read_owner: impl Fn() -> Option<Owner>,
    membership: impl FnOnce() -> Result<BOOL>,
) -> FocusResult {
    if read_owner() != Some(window.owner) {
        return Err("switch.target_changed");
    }
    if !membership()
        .map_err(|_| "switch.desktop_unknown")?
        .as_bool()
    {
        return Err("switch.off_desktop");
    }
    // The desktop manager can pump messages before it returns.
    if read_owner() != Some(window.owner) {
        return Err("switch.target_changed");
    }
    Ok(())
}

fn modal_owner(root: HWND, popup: HWND) -> Option<Owner> {
    // SAFETY: These are borrowed handles. Only an enabled, directly owned
    // dialog blocking its own selected window may receive the request.
    unsafe {
        if popup == root
            || popup.is_invalid()
            || IsWindowEnabled(root).as_bool()
            || !IsWindowEnabled(popup).as_bool()
            || IsIconic(popup).as_bool()
            || GetLastActivePopup(root) != popup
            || GetWindow(popup, GW_OWNER).ok() != Some(root)
        {
            return None;
        }
    }
    let parent = owner(root)?;
    visible_owner(popup, true).filter(|&dialog| dialog == parent)
}

fn request_focus(window: &Window, origin: Option<HWND>) -> FocusResult {
    let desktop = manager().map_err(|_| "switch.desktop_unknown")?;
    let root = HWND(window.id as *mut _);
    // SAFETY: Recheck each borrowed HWND across COM and asynchronous restore.
    // No thread attachment or changes to other desktops.
    unsafe {
        let check_root = || {
            verify_focus(
                window,
                || owner(root),
                || desktop.IsWindowOnCurrentVirtualDesktop(root),
            )
        };
        check_root()?;
        if IsIconic(root).as_bool() {
            if origin.is_some_and(|from| GetForegroundWindow() != from) {
                return Err("switch.origin_changed");
            }
            if !ShowWindowAsync(root, SW_RESTORE).as_bool() {
                return Err("switch.restore_denied");
            }
            check_root()?;
        }
        let target = if IsWindowEnabled(root).as_bool() {
            root
        } else {
            let popup = GetLastActivePopup(root);
            verify_focus(
                window,
                || modal_owner(root, popup),
                || desktop.IsWindowOnCurrentVirtualDesktop(popup),
            )?;
            crate::diagnostics::record("switch.modal", 1);
            popup
        };
        let foreground = GetForegroundWindow();
        if foreground == target && !IsIconic(target).as_bool() {
            return Ok(());
        }
        if origin.is_some_and(|from| foreground != from) {
            return Err("switch.origin_changed");
        }
        let activate = || SetForegroundWindow(target).as_bool() || GetForegroundWindow() == target;
        if activate() {
            return Ok(());
        }
        // Only a physical Alt+Tab release supplies an origin. On refusal, allow
        // one relative zero-motion event without buttons, wheel or keystrokes.
        // SendInput reads one stack value synchronously and respects Windows integrity levels.
        if !retry_focus(origin, GetForegroundWindow(), || {
            SendInput(&[stationary_move()], size_of::<INPUT>() as i32) == 1
        }) {
            return Err("switch.focus_denied");
        }
        crate::diagnostics::record("switch.retry", 1);
        check_root()?;
        if target != root && modal_owner(root, target) != Some(window.owner) {
            return Err("switch.target_changed");
        }
        if GetForegroundWindow() == target {
            return Ok(());
        }
        if Some(GetForegroundWindow()) != origin {
            return Err("switch.origin_changed");
        }
        activate().then_some(()).ok_or("switch.focus_denied")
    }
}

pub fn minimize(window: &Window) -> bool {
    let Some(hwnd) = window.validated() else {
        return false;
    };
    // SAFETY: This queues a normal window operation on the validated owner.
    unsafe { IsIconic(hwnd).as_bool() || ShowWindowAsync(hwnd, SW_MINIMIZE).as_bool() }
}

fn queue_close(
    target: Result<Option<HWND>>,
    post: impl FnOnce(HWND) -> Result<()>,
    denied: impl FnOnce() -> std::result::Result<(), String>,
) -> std::result::Result<(), String> {
    let hwnd = target
        .map_err(|error| {
            let code = error.code().0;
            crate::diagnostics::failure("close.verify", i64::from(code));
            format!("Windows could not verify the window's desktop (0x{code:08X}).")
        })?
        .ok_or("Window changed or left this desktop. Check the refreshed list.")?;
    let Err(error) = post(hwnd) else {
        return Ok(());
    };
    let code = error.code();
    if code == E_ACCESSDENIED {
        return denied();
    }
    crate::diagnostics::failure("close.post", i64::from(code.0));
    Err(match code {
        c if c == HRESULT::from_win32(ERROR_INVALID_WINDOW_HANDLE.0) => {
            "Window no longer available.".into()
        }
        c if c == HRESULT::from_win32(ERROR_NOT_ENOUGH_QUOTA.0) => {
            "The app's message queue is full. Try again shortly.".into()
        }
        _ => format!("Windows refused the close request (0x{:08X}).", code.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_desktop_images_are_program_menu_candidates() {
        let plain = APPMODEL_ERROR_NO_APPLICATION;
        let path = Path::new(r"C:\Program Files\Tool.EXE");
        assert!(desktop_program(path, plain));
        assert!(!desktop_program(path, NO_ERROR));
        assert!(!desktop_program(path, ERROR_INVALID_WINDOW_HANDLE));
        for image in [
            r"tool.exe",
            r"C:tool.exe",
            r"C:\tool.exe --option",
            r"C:\link.lnk",
            r"\\host\share\tool.exe",
            r"\\?\C:\tool.exe",
        ] {
            assert!(!desktop_program(Path::new(image), plain), "{image}");
        }
    }

    #[test]
    fn close_distinguishes_stale_denied_and_queued_without_touching_windows() {
        let stale = queue_close(Ok(None), |_| panic!(), || panic!()).unwrap_err();
        assert!(stale.contains("changed"));
        let verify =
            queue_close(Err(E_ACCESSDENIED.into()), |_| panic!(), || panic!()).unwrap_err();
        assert!(verify.contains("verify") && verify.contains("0x80070005"));
        let post = |code: HRESULT| {
            queue_close(Ok(Some(HWND_MESSAGE)), |_| Err(code.into()), || panic!()).unwrap_err()
        };
        let denied = queue_close(
            Ok(Some(HWND_MESSAGE)),
            |_| Err(E_ACCESSDENIED.into()),
            || Err("Windows denied access".into()),
        )
        .unwrap_err();
        assert!(denied.contains("denied access"));
        assert!(post(HRESULT::from_win32(ERROR_INVALID_WINDOW_HANDLE.0)).contains("no longer"));
        assert!(post(HRESULT::from_win32(ERROR_NOT_ENOUGH_QUOTA.0)).contains("queue is full"));
        assert!(post(windows::Win32::Foundation::E_FAIL).contains("0x80004005"));
        assert!(
            queue_close(
                Ok(Some(HWND_MESSAGE)),
                |hwnd| {
                    assert_eq!(hwnd, HWND_MESSAGE);
                    Ok(())
                },
                || panic!()
            )
            .is_ok()
        );
    }

    #[test]
    fn only_an_unchanged_shortcut_origin_can_retry_without_mouse_motion() {
        let origin = HWND_MESSAGE;
        let other = HWND_TOPMOST;
        assert!(!retry_focus(None, origin, || panic!()));
        assert!(!retry_focus(Some(origin), other, || panic!()));
        assert!(!retry_focus(Some(origin), origin, || false));
        assert!(retry_focus(Some(origin), origin, || true));
        let input = stationary_move();
        assert_eq!(input.r#type, INPUT_MOUSE);
        // SAFETY: stationary_move initializes exactly the mouse union field.
        let mouse = unsafe { input.Anonymous.mi };
        assert_eq!(mouse.dwFlags, MOUSEEVENTF_MOVE);
        assert_eq!((mouse.dx, mouse.dy, mouse.mouseData), (0, 0, 0));
    }

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn next_screen_wraps_and_declines_mirrors_or_disconnected_sources() {
        let screen = |r| MONITORINFO {
            rcMonitor: r,
            rcWork: r,
            ..Default::default()
        };
        let left = screen(rect(-1920, 0, 0, 1080));
        let right = screen(rect(0, 0, 2560, 1440));
        assert_eq!(successor(vec![right, left], right.rcMonitor), Some(left));
        assert!(successor(vec![left, left], left.rcMonitor).is_none());
        assert!(successor(vec![left, right], RECT::default()).is_none());
    }

    #[test]
    fn drop_accounts_for_negative_origins_and_top_and_left_taskbars() {
        let source = rect(0, 0, 2560, 1440);
        let target = MONITORINFO {
            rcMonitor: rect(-1920, -120, 0, 960),
            rcWork: rect(-1870, -80, 0, 960),
            ..Default::default()
        };
        let window = rect(100, 70, 900, 670);
        let drop = |x, y| destination(window, source, target, Some(POINT { x, y }), true);
        assert_eq!(drop(-1910, -100), Some(rect(-1920, -120, -1120, 480)));
        assert_eq!(drop(-1, 950), Some(rect(-850, 320, -50, 920)));
        assert_eq!(drop(-1000, 200), Some(rect(-1450, 116, -650, 716)));
        assert_eq!(
            destination(window, source, target, None, true),
            Some(rect(-1820, -50, -1020, 550))
        );
    }

    #[test]
    fn refuse_invalid_geometry_and_never_shrink_fixed_size_windows() {
        let source = rect(0, 0, 1920, 1080);
        let target = MONITORINFO {
            rcMonitor: rect(1920, 0, 3200, 720),
            rcWork: rect(1920, 0, 3200, 680),
            ..Default::default()
        };
        assert_eq!(
            destination(source, source, target, None, true),
            Some(target.rcWork)
        );
        assert!(destination(source, source, target, None, false).is_none());
        assert!(destination(RECT::default(), source, target, None, true).is_none());
        assert!(destination(source, source, MONITORINFO::default(), None, true).is_none());
        assert!(dimensions(rect(i32::MIN, 0, i32::MAX, 100)).is_none());
    }

    #[test]
    fn strip_tracks_minimise_restore_and_borderless_windows() {
        let work = rect(-1920, 0, 0, 1032);
        assert!(!fills_work_area(true, true, work, || unreachable!()));
        assert!(!fills_work_area(true, false, work, || unreachable!()));
        assert!(fills_work_area(false, true, work, || unreachable!()));
        for frame in [work, rect(-1920, 0, 0, 1080)] {
            assert!(fills_work_area(false, false, work, || Some(frame)));
        }
        for frame in [
            None,
            Some(rect(-960, 0, 0, 1032)),
            Some(rect(0, 0, 2560, 1440)),
        ] {
            assert!(!fills_work_area(false, false, work, || frame));
        }
    }

    #[test]
    fn title_only_fallback_is_excluded_from_history_until_identity_is_known() {
        assert!(Window::fixture().has_app_name());
        let mut window = Window::caption_fixture("Player");
        assert!(!window.has_app_name());
        assert_eq!(window.icon_name(), None);
        assert!(!window.matches_app("Player"));
        window.title = "Different document".into();
        assert!(!window.has_app_name() && !window.matches_app("Player"));
        window.title.clone_from(&window.app);
        window.artwork = Artwork::Process;
        assert_eq!(window.icon_name(), Some("Player"));
        assert!(window.matches_app("PLAYER"));
        window.artwork = Artwork::Alias(-2);
        assert_eq!(window.icon_id(), -2);
        assert!(!window.has_app_name());
        window.artwork = Artwork::Installed(-2);
        assert!(window.has_app_name());
    }

    #[test]
    fn process_labels_share_only_successful_results_in_one_snapshot() {
        let mut labels = HashMap::new();
        assert!(process_label(&mut labels, &[], 1, |_| None).is_none());
        let app = process_label(&mut labels, &[], 1, |_| {
            Some(("Player".into(), true, Artwork::Installed(-4)))
        });
        assert_eq!(app, Some(("Player".into(), true, Artwork::Installed(-4))));
        let mut window = Window::fixture();
        assert_eq!(window.icon_id(), window.id);
        window.artwork = Artwork::Installed(-4);
        assert_eq!(window.icon_id(), -4);
        assert_eq!(window.id, 7);
        let windows = [window];
        assert_eq!(
            process_label(&mut labels, &windows, 1, |_| unreachable!()),
            app
        );
        assert!(process_label(&mut labels, &windows, 2, |_| None).is_none());
        labels.clear();
        assert!(process_label(&mut labels, &[], 1, |_| None).is_none());
    }

    #[test]
    fn strip_follows_only_the_covered_monitor() {
        let mut w = Window::fixture();
        let coverage = |w: &Window, id| Window::coverage(std::slice::from_ref(w), id);
        w.coverage = Coverage::WorkArea;
        assert_eq!(coverage(&w, 1), Coverage::Clear);
        w.display = Some(1);
        assert_eq!(coverage(&w, 1), Coverage::WorkArea);
        assert_eq!(coverage(&w, 2), Coverage::Clear);
        w.display = Some(2);
        w.coverage = Coverage::FullScreen;
        assert_eq!(coverage(&w, 1), Coverage::Clear);
        assert_eq!(coverage(&w, 2), Coverage::FullScreen);
        let mut browser = w.clone();
        browser.coverage = Coverage::WorkArea;
        assert_eq!(
            Window::coverage(&[browser.clone(), w.clone()], 2),
            Coverage::WorkArea
        );
        assert_eq!(
            Window::coverage(&[w.clone(), browser], 2),
            Coverage::FullScreen
        );
        assert!(w.refresh_placement(true));
        assert!(!w.refresh_placement(true));
        assert_eq!(coverage(&w, 2), Coverage::Clear);
    }

    #[test]
    fn refreshed_title_keeps_selection_but_a_reused_handle_does_not() {
        let window = Window::fixture();
        let mut next = window.clone();
        next.title = "Track 2".into();
        assert!(window.same_target(&next));
        assert_eq!(window.preview_identity(), next.preview_identity());
        let present = || Ok(BOOL(1));
        assert_eq!(verify_focus(&window, || Some(next.owner), present), Ok(()));
        assert_eq!(
            verify_focus(&window, || Some(next.owner), || Ok(BOOL(0))),
            Err("switch.off_desktop")
        );
        assert_eq!(
            verify_focus(
                &window,
                || Some(next.owner),
                || Err(windows::Win32::Foundation::E_FAIL.into())
            ),
            Err("switch.desktop_unknown")
        );
        next.owner.process = 3;
        assert_eq!(
            verify_focus(&window, || Some(next.owner), present),
            Err("switch.target_changed")
        );
        assert!(!window.same_target(&next));
        assert_ne!(window.preview_identity(), next.preview_identity());
        next.owner = Owner {
            thread: 4,
            ..window.owner
        };
        assert_ne!(window.preview_identity(), next.preview_identity());
        let observed = std::cell::Cell::new(window.owner);
        assert_eq!(
            verify_focus(
                &window,
                || Some(observed.get()),
                || {
                    observed.set(next.owner);
                    present()
                }
            ),
            Err("switch.target_changed")
        );
    }

    #[test]
    fn no_popup_cannot_redirect_focus() {
        assert!(modal_owner(HWND_MESSAGE, HWND_MESSAGE).is_none());
        assert!(modal_owner(HWND_MESSAGE, HWND::default()).is_none());
    }

    #[test]
    fn membership_requires_confirmation_and_the_same_uncloaked_owner() {
        let candidate = Owner {
            process: 11,
            thread: 17,
        };
        let replaced = Owner {
            process: 17,
            thread: 11,
        };
        let visible = || Some(candidate);
        assert_eq!(
            candidate.confirmed(Ok(BOOL(1)), visible).unwrap(),
            visible()
        );
        assert_eq!(candidate.confirmed(Ok(BOOL(0)), visible).unwrap(), None);
        assert_eq!(candidate.confirmed(Ok(BOOL(1)), || None).unwrap(), None);
        assert_eq!(
            candidate.confirmed(Ok(BOOL(1)), || Some(replaced)).unwrap(),
            None
        );
        let unavailable = windows::Win32::Foundation::E_FAIL.into();
        assert!(candidate.confirmed(Err(unavailable), visible).is_err());
    }

    #[test]
    fn switcher_skips_tools_and_owned_popups_except_explicit_app_windows() {
        assert!(eligible_style(0, false));
        assert!(!eligible_style(0, true));
        assert!(eligible_style(WS_EX_APPWINDOW.0, true));
        assert!(!eligible_style(WS_EX_TOOLWINDOW.0, false));
        assert!(!eligible_style(
            WS_EX_NOACTIVATE.0 | WS_EX_APPWINDOW.0,
            false
        ));
    }
}
