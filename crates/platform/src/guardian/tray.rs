//! Explorer's notification area and read-only task button indicators.
mod artwork;
mod buttons;
mod entrance;
mod status;
use super::{Window, owner, taskbars, windows};
pub use buttons::{TrayButton, TrayButtons};
pub use status::{TaskButtonStatus, task_button_statuses};
use std::{
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            Variant::VARIANT,
        },
        UI::{
            Accessibility::{
                CUIAutomation8, IUIAutomation2, IUIAutomationInvokePattern, TreeScope_Descendants,
                UIA_AutomationIdPropertyId, UIA_ButtonControlTypeId, UIA_ClassNamePropertyId,
                UIA_InvokePatternId, UIA_NamePropertyId,
            },
            HiDpi::GetDpiForWindow,
            WindowsAndMessaging::{
                FindWindowExW, GetWindowRect, IsChild, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
                SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
            },
        },
    },
    core::{PCWSTR, Result, w},
};

const BRIDGE: PCWSTR = w!("Windows.UI.Composition.DesktopWindowContentBridge");
const UNAVAILABLE: &str = "Windows' Show Hidden Icons button is unavailable.";
const FAILED: &str = "Windows did not open the hidden icons flyout.";

const MISPLACED: &str = "Windows opened the hidden icons but could not position them by the arrow.";
/// Physical screen pixels. The arrow starts the entrance while the outer
/// edge of its pill determines where the interactive popup comes to rest.
#[derive(Clone, Copy)]
pub struct Anchor {
    pub center: (i32, i32),
    pub edge_y: i32,
    pub top: bool,
}

#[derive(Default)]
pub struct HiddenIcons {
    worker: Option<JoinHandle<Option<&'static str>>>,
    motion: entrance::Motion,
}

impl Drop for HiddenIcons {
    fn drop(&mut self) {
        if self.motion.cancel()
            && let Some(worker) = self.worker.take()
        {
            // The popup is staged. Let the worker return it before normal exit.
            // Never join a thread still waiting for the UI Automation provider.
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

impl HiddenIcons {
    pub fn open(&mut self, anchor: Option<Anchor>, speed: Option<f32>) -> bool {
        if !self.pending() {
            let motion = self.motion.clone();
            self.worker = thread::Builder::new()
                .name("Glass hidden icons".into())
                .spawn(move || open_flyout(anchor, speed, &motion))
                .ok();
        }
        self.pending()
    }

    pub fn pending(&self) -> bool {
        self.worker.is_some()
    }

    pub fn poll(&mut self) -> Option<&'static str> {
        self.worker
            .take_if(|worker| worker.is_finished())?
            .join()
            .unwrap_or(Some(FAILED))
    }
}

fn visible(pid: u32) -> Option<Window> {
    [
        w!("TopLevelWindowForOverflowXamlIsland"),
        w!("NotifyIconOverflowWindow"),
    ]
    .into_iter()
    .find_map(|class| {
        windows(class, pid)
            .into_iter()
            .find(|w| w.current() && w.visible())
    })
}

fn monitor((x, y): (i32, i32)) -> Option<RECT> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: Use physical desktop coordinates on Glass's per-monitor-aware worker.
    unsafe {
        let display = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(display, &mut info)
            .as_bool()
            .then_some(info.rcMonitor)
    }
}

fn target(anchor: Anchor, screen: RECT, popup: RECT, dpi: u32) -> (i32, i32) {
    let gap = ((dpi + 6) / 12) as i32; // Eight DIPs at the popup's current scale.
    let width = popup.right - popup.left;
    let height = popup.bottom - popup.top;
    let left = anchor.center.0 - width / 2;
    let above = if anchor.top {
        anchor.edge_y + gap
    } else {
        anchor.edge_y - gap - height
    };
    (
        left.clamp(screen.left, (screen.right - width).max(screen.left)),
        above.clamp(screen.top, (screen.bottom - height).max(screen.top)),
    )
}

fn placement(popup: Window, anchor: Anchor, screen: RECT) -> Option<((i32, i32), (i32, i32))> {
    let mut bounds = RECT::default();
    // SAFETY: Borrow the verified popup, rereading dimensions and DPI because
    // Explorer can resize it when it arrives on the other display.
    let dpi = unsafe {
        GetWindowRect(popup.hwnd, &mut bounds).ok()?;
        GetDpiForWindow(popup.hwnd)
    };
    (dpi > 0 && bounds.right > bounds.left && bounds.bottom > bounds.top).then(|| {
        (
            (bounds.left, bounds.top),
            target(anchor, screen, bounds, dpi),
        )
    })
}

fn move_popup(popup: Window, (x, y): (i32, i32)) -> bool {
    if !popup.current() || !popup.visible() {
        return false;
    }
    // SAFETY: Rechecked class, PID and visibility. Translation only, preserving
    // size, activation, owner and stacking order on Explorer's event queue.
    unsafe {
        SetWindowPos(
            popup.hwnd,
            None,
            x,
            y,
            0,
            0,
            SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOZORDER | SWP_NOSIZE,
        )
        .is_ok()
    }
}

fn position(
    bar: Window,
    popup: Window,
    anchor: Anchor,
    speed: Option<f32>,
    motion: &entrance::Motion,
) -> Option<&'static str> {
    let Some(screen) = monitor(anchor.center) else {
        return Some(MISPLACED);
    };
    if let Some(speed) = speed.filter(|s| s.is_finite() && *s > 0.) {
        motion.play(bar, popup, anchor, screen, speed);
    }
    // Explorer may reapply its own placement while the flyout animates. Only
    // watch the exact HWND opened by this click, never a later replacement.
    let until = Instant::now() + Duration::from_millis(320);
    let mut aligned = false;
    while !motion.cancelled() && Instant::now() < until {
        if !bar.current() || !popup.current() || !popup.visible() {
            return None;
        }
        if let Some((actual, desired)) = placement(popup, anchor, screen) {
            aligned = actual == desired;
            if !aligned && !move_popup(popup, desired) {
                return Some(MISPLACED);
            }
        }
        thread::sleep(Duration::from_millis(16));
    }
    (!aligned).then_some(MISPLACED)
}

fn open_flyout(
    anchor: Option<Anchor>,
    speed: Option<f32>,
    motion: &entrance::Motion,
) -> Option<&'static str> {
    let Some(&bar) = taskbars().first() else {
        return Some(UNAVAILABLE);
    };
    // Never move or toggle a popup that was already open.
    if visible(bar.pid).is_some() {
        return None;
    }
    // SAFETY: Dedicated worker, no UI handles created on this thread. All
    // automation objects are dropped in invoke before balancing the MTA.
    let invoked = unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return Some(UNAVAILABLE);
        }
        let result = invoke(bar);
        CoUninitialize();
        result
    };
    if !matches!(invoked, Ok(true)) {
        return Some(UNAVAILABLE);
    }
    let deadline = Instant::now() + Duration::from_millis(800);
    while bar.current() && Instant::now() < deadline {
        if let Some(popup) = visible(bar.pid) {
            return anchor.and_then(|a| position(bar, popup, a, speed, motion));
        }
        thread::sleep(Duration::from_millis(8));
    }
    Some(FAILED)
}

fn invoke(bar: Window) -> Result<bool> {
    // SAFETY: Borrow only the verified Explorer child window. All UIA
    // references stay on the worker. Recheck ownership before invocation.
    unsafe {
        let bridge = FindWindowExW(Some(bar.hwnd), None, BRIDGE, PCWSTR::null())?;
        if !bar.current() || owner(bridge) != bar.pid {
            return Ok(false);
        }
        let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        ui.SetConnectionTimeout(1000)?;
        ui.SetTransactionTimeout(1000)?;
        let root = ui.ElementFromHandle(bridge)?;
        let id = ui.CreatePropertyCondition(
            UIA_AutomationIdPropertyId,
            &VARIANT::from("SystemTrayIcon"),
        )?;
        let class = ui.CreatePropertyCondition(
            UIA_ClassNamePropertyId,
            &VARIANT::from("SystemTray.NormalButton"),
        )?;
        let name =
            ui.CreatePropertyCondition(UIA_NamePropertyId, &VARIANT::from("Show Hidden Icons"))?;
        let condition = ui.CreateAndCondition(&ui.CreateAndCondition(&id, &class)?, &name)?;
        let matches = root.FindAll(TreeScope_Descendants, &condition)?;
        if matches.Length()? != 1 {
            return Ok(false);
        }
        let button = matches.GetElement(0)?;
        let pattern: IUIAutomationInvokePattern =
            button.GetCurrentPatternAs(UIA_InvokePatternId)?;
        if button.CurrentControlType()? != UIA_ButtonControlTypeId
            || !button.CurrentIsEnabled()?.as_bool()
            || button.CurrentProcessId()? as u32 != bar.pid
            || !bar.current()
            || !IsChild(bar.hwnd, bridge).as_bool()
            || owner(bridge) != bar.pid
        {
            return Ok(false);
        }
        pattern.Invoke()?;
        Ok(true)
    }
}

#[test]
fn flyout_tracks_arrow_and_clamps_to_each_physical_display() {
    let main = RECT {
        left: 0,
        top: 0,
        right: 2560,
        bottom: 1440,
    };
    let left = RECT {
        left: -1920,
        top: -120,
        right: 0,
        bottom: 960,
    };
    let popup = RECT {
        left: 1800,
        top: 400,
        right: 2040,
        bottom: 560,
    };
    let arrow = |x, edge_y, top| Anchor {
        center: (x, if top { edge_y - 21 } else { edge_y + 21 }),
        edge_y,
        top,
    };
    assert_eq!(
        target(arrow(1920, 1380, false), main, popup, 96),
        (1800, 1212)
    );
    assert_eq!(target(arrow(2550, 50, true), main, popup, 144), (2320, 62));
    assert_eq!(
        target(arrow(-1140, -72, true), left, popup, 120),
        (-1260, -62)
    );
    assert_eq!(
        target(arrow(-1915, 905, false), left, popup, 96),
        (-1920, 737)
    );
    assert_eq!(target(arrow(-12, 955, true), left, popup, 96), (-240, 800));
    assert_eq!(target(arrow(20, 120, false), main, popup, 96), (0, 0));
}

#[test]
#[ignore = "Opens Explorer's actual Show Hidden Icons flyout on the current desktop"]
fn trial_hidden_icons() {
    let bar = taskbars()[0];
    assert!(
        visible(bar.pid).is_none(),
        "Close the existing flyout before this test"
    );
    let screen = monitor((0, 0)).unwrap();
    let anchor = Anchor {
        center: (
            screen.left + (screen.right - screen.left) * 3 / 4,
            screen.bottom - 36,
        ),
        edge_y: screen.bottom - 58,
        top: false,
    };
    let mut icons = HiddenIcons::default();
    assert!(icons.open(Some(anchor), Some(1.)));
    let deadline = Instant::now() + Duration::from_secs(8);
    while icons.pending() {
        assert!(Instant::now() < deadline, "Explorer did not respond");
        assert_eq!(icons.poll(), None);
        thread::sleep(Duration::from_millis(15));
    }
    assert!(
        icons
            .motion
            .presented
            .load(std::sync::atomic::Ordering::Relaxed)
            > 1,
        "Live DWM entrance did not present multiple frames"
    );
    let popup = visible(bar.pid).expect("Explorer flyout");
    let (actual, desired) = placement(popup, anchor, screen).unwrap();
    assert_eq!(actual, desired);
}
