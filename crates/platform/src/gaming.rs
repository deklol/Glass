//! Observe foreground coverage on the sampler. A window only starts tracking.
//! Afterwards its process handle is authoritative, including across Alt+Tab.
use std::{
    collections::{BTreeMap, btree_map::Entry},
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr,
};
use windows::Win32::{
    Foundation::{HANDLE, HWND, POINT, RECT, WAIT_TIMEOUT},
    Graphics::{
        Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        Gdi::{
            ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow,
        },
    },
    System::Threading::{
        GetCurrentProcessId, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    },
    UI::WindowsAndMessaging::{
        GA_ROOT, GetAncestor, GetClassNameW, GetClientRect, GetDesktopWindow, GetForegroundWindow,
        GetShellWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed,
    },
};

#[derive(Default)]
pub struct Detector {
    processes: BTreeMap<u32, OwnedHandle>,
}

impl Detector {
    /// Called on the observation worker. Disabling releases every watch immediately.
    pub fn sample(&mut self, enabled: bool) -> bool {
        refresh(&mut self.processes, enabled, foreground, running, watch)
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    window: HWND,
    process: u32,
    thread: u32,
}

// Retire old handles before testing membership so a recycled PID must qualify
// independently. Dropping a watch never changes the observed process.
fn refresh<T>(
    processes: &mut BTreeMap<u32, T>,
    enabled: bool,
    detect: impl FnOnce() -> Option<Candidate>,
    running: impl Fn(&T) -> bool,
    watch: impl FnOnce(Candidate) -> Option<T>,
) -> bool {
    if !enabled {
        processes.clear();
        return false;
    }
    processes.retain(|_, handle| running(handle));
    if let Some(candidate) = detect()
        && let Entry::Vacant(slot) = processes.entry(candidate.process)
        && let Some(handle) = watch(candidate)
    {
        slot.insert(handle);
    }
    !processes.is_empty()
}

fn running(handle: &OwnedHandle) -> bool {
    // SAFETY: The borrowed process handle has SYNCHRONIZE access and stays open
    // for the zero-time wait. Failure cannot leave the desktop hidden indefinitely.
    unsafe { WaitForSingleObject(HANDLE(handle.as_raw_handle()), 0) == WAIT_TIMEOUT }
}

fn owner(window: HWND) -> Option<(u32, u32)> {
    if window.is_invalid() {
        return None;
    }
    let mut process = 0;
    // SAFETY: Windows validates this borrowed window. The PID output lives for the call.
    let thread = unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    (thread != 0 && process != 0).then_some((process, thread))
}

fn watch(candidate: Candidate) -> Option<OwnedHandle> {
    // SAFETY: Ask only to observe termination. OpenProcess transfers its successful
    // non-inheritable handle to one OwnedHandle, including on subsequent failure.
    let handle = unsafe {
        let raw = OpenProcess(PROCESS_SYNCHRONIZE, false, candidate.process).ok()?;
        OwnedHandle::from_raw_handle(raw.0)
    };
    // SAFETY: Borrow the current foreground window for an identity check only.
    let current = unsafe { GetForegroundWindow() };
    (current == candidate.window
        && owner(current) == Some((candidate.process, candidate.thread))
        && running(&handle))
    .then_some(handle)
}

fn shell_surface(class: &str) -> bool {
    matches!(
        class,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "MultitaskingViewFrame"
            | "TaskSwitcherWnd"
    )
}

fn full_screen(client: RECT, monitor: &MONITORINFO, maximized: bool) -> bool {
    client.left < client.right
        && client.top < client.bottom
        && client == monitor.rcMonitor
        && !(maximized && client == monitor.rcWork)
}

pub(crate) fn covers_monitor(window: HWND, monitor: &MONITORINFO, maximized: bool) -> bool {
    let mut client = RECT::default();
    let mut origin = POINT::default();
    // SAFETY: Both calls validate the borrowed HWND and write stack buffers.
    unsafe {
        if GetClientRect(window, &mut client).is_err()
            || !ClientToScreen(window, &mut origin).as_bool()
        {
            return false;
        }
    }
    let (Some(right), Some(bottom)) = (
        origin.x.checked_add(client.right),
        origin.y.checked_add(client.bottom),
    ) else {
        return false;
    };
    full_screen(
        RECT {
            left: origin.x,
            top: origin.y,
            right,
            bottom,
        },
        monitor,
        maximized,
    )
}

fn foreground() -> Option<Candidate> {
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mut class = [0u16; 256];
    let mut cloaked = 0u32;
    // SAFETY: These calls inspect borrowed, system-validated windows and monitors.
    // Every output points to a live, appropriately sized buffer. The preview sets
    // per-monitor DPI awareness before starting this worker.
    unsafe {
        let window = GetForegroundWindow();
        let (process, thread) = owner(window)?;
        if process == GetCurrentProcessId()
            || window == GetDesktopWindow()
            || owner(GetShellWindow()).is_some_and(|(shell, _)| shell == process)
            || GetAncestor(window, GA_ROOT) != window
            || !IsWindowVisible(window).as_bool()
            || IsIconic(window).as_bool()
        {
            return None;
        }
        let count = GetClassNameW(window, &mut class) as usize;
        if count == 0 || shell_surface(&String::from_utf16_lossy(class.get(..count)?)) {
            return None;
        }
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            ptr::from_mut(&mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
        .ok()?;
        if cloaked != 0 {
            return None;
        }
        let display = MonitorFromWindow(window, MONITOR_DEFAULTTONULL);
        if display.is_invalid() || !GetMonitorInfoW(display, &mut monitor).as_bool() {
            return None;
        }
        covers_monitor(window, &monitor, IsZoomed(window).as_bool()).then_some(Candidate {
            window,
            process,
            thread,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_coordinates_exclude_work_area_and_partial_coverage() {
        let screen = RECT {
            left: -1920,
            top: 80,
            right: 0,
            bottom: 1160,
        };
        let work = RECT {
            bottom: 1120,
            ..screen
        };
        let mut monitor = MONITORINFO {
            rcMonitor: screen,
            rcWork: work,
            ..Default::default()
        };
        assert!(full_screen(screen, &monitor, false));
        assert!(!full_screen(work, &monitor, true));
        assert!(!full_screen(RECT { top: 81, ..screen }, &monitor, false));
        monitor.rcWork = screen;
        assert!(!full_screen(screen, &monitor, true));
        assert!(full_screen(screen, &monitor, false));
        assert!(shell_surface("WorkerW"));
        assert!(!shell_surface("VideoWindow"));
    }

    #[test]
    fn process_watches_cover_focus_loss_overlap_exit_and_pid_reuse() {
        let mut processes = BTreeMap::new();
        let mut step = |enabled, visible: Option<(u32, u32)>, alive: &[u32]| {
            refresh(
                &mut processes,
                enabled,
                || {
                    visible.map(|(process, thread)| Candidate {
                        window: HWND::default(),
                        process,
                        thread,
                    })
                },
                |identity| alive.contains(identity),
                |candidate| Some(candidate.thread),
            )
        };
        assert!(step(true, Some((7, 100)), &[]));
        assert!(step(true, None, &[100]));
        assert!(step(true, Some((8, 200)), &[100]));
        assert!(step(true, None, &[200]));
        assert!(!step(true, None, &[]));
        assert!(step(true, Some((7, 300)), &[]));
        assert!(step(true, Some((7, 400)), &[]));
        assert!(step(true, None, &[400]));
        assert!(!step(false, Some((7, 400)), &[400]));
        assert!(!step(true, None, &[400]));
    }

    #[test]
    fn unavailable_process_does_not_create_a_sticky_session() {
        let mut processes = BTreeMap::<u32, ()>::new();
        let candidate = Candidate {
            window: HWND::default(),
            process: 7,
            thread: 10,
        };
        assert!(!refresh(
            &mut processes,
            true,
            || Some(candidate),
            |_| true,
            |_| None
        ));
    }
}
