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
        System::Variant::VARIANT,
        UI::{
            Accessibility::{
                IUIAutomationInvokePattern, TreeScope_Descendants, UIA_AutomationIdPropertyId,
                UIA_ButtonControlTypeId, UIA_ClassNamePropertyId, UIA_InvokePatternId,
                UIA_NamePropertyId,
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

    pub fn open_notifications(&mut self) -> bool {
        if self.pending() {
            return false;
        }
        self.worker = thread::Builder::new()
            .name("Glass notification centre".into())
            .spawn(|| {
                tray_button(Button::Notifications, true)
                    .is_none()
                    .then_some("Windows couldn’t open Notification Centre. Press Win+N.")
            })
            .ok();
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
    if tray_button_on(bar, Button::Overflow, true)
        .ok()
        .flatten()
        .is_none()
    {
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

#[derive(Clone, Copy)]
enum Button {
    Overflow,
    Notifications,
}

impl Button {
    fn accepts(self, label: &str) -> bool {
        match self {
            Self::Overflow => label.eq_ignore_ascii_case("Show Hidden Icons"),
            // The clock shares both the class and automation ID with the bell.
            Self::Notifications => label.split_ascii_whitespace().next().is_some_and(|word| {
                word.trim_end_matches(':')
                    .eq_ignore_ascii_case("Notifications")
            }),
        }
    }
}

fn unread(label: &str) -> Option<u32> {
    let mut words = label.split_ascii_whitespace().skip(1);
    let count = words.next()?;
    if !words.next()?.eq_ignore_ascii_case("new")
        || !matches!(
            words
                .next()?
                .to_ascii_lowercase()
                .trim_end_matches([',', '.']),
            "notification" | "notifications"
        )
    {
        return None;
    }
    if count.eq_ignore_ascii_case("no") {
        Some(0)
    } else {
        count.trim_end_matches('+').parse().ok()
    }
}

/// Reads the shell's aggregate label only. This never opens the centre or reads alerts.
pub fn notification_count() -> Option<u32> {
    unread(&tray_button(Button::Notifications, false)?)
}

fn tray_button(kind: Button, invoke: bool) -> Option<String> {
    tray_button_on(*taskbars().first()?, kind, invoke)
        .ok()
        .flatten()
}

fn tray_button_on(bar: Window, kind: Button, invoke: bool) -> Result<Option<String>> {
    let (class, timeout) = match kind {
        Button::Overflow => ("SystemTray.NormalButton", 1000),
        Button::Notifications => ("SystemTray.OmniButtonRight", 350),
    };
    crate::accessibility::client::with_client(timeout, |ui| {
        // SAFETY: Restrict the lookup to Explorer's bridge and recheck the
        // owner before invoking a single, unambiguous button on the worker.
        unsafe {
            let bridge = FindWindowExW(Some(bar.hwnd), None, BRIDGE, PCWSTR::null())?;
            if !bar.current() || owner(bridge) != bar.pid {
                return Ok(None);
            }
            let root = ui.ElementFromHandle(bridge)?;
            let id = ui.CreatePropertyCondition(
                UIA_AutomationIdPropertyId,
                &VARIANT::from("SystemTrayIcon"),
            )?;
            let class =
                ui.CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from(class))?;
            let mut filter = ui.CreateAndCondition(&id, &class)?;
            if matches!(kind, Button::Overflow) {
                let name = ui.CreatePropertyCondition(
                    UIA_NamePropertyId,
                    &VARIANT::from("Show Hidden Icons"),
                )?;
                filter = ui.CreateAndCondition(&filter, &name)?;
            }
            let matches = root.FindAll(TreeScope_Descendants, &filter)?;
            let mut found = None;
            for i in 0..matches.Length()? {
                let button = matches.GetElement(i)?;
                if button.CurrentControlType()? != UIA_ButtonControlTypeId
                    || button.CurrentProcessId()? as u32 != bar.pid
                {
                    continue;
                }
                let label = button.CurrentName()?.to_string();
                if kind.accepts(&label) && found.replace((button, label)).is_some() {
                    return Ok(None);
                }
            }
            let Some((button, label)) = found else {
                return Ok(None);
            };
            if !bar.current() || !IsChild(bar.hwnd, bridge).as_bool() || owner(bridge) != bar.pid {
                return Ok(None);
            }
            if invoke {
                let pattern: IUIAutomationInvokePattern =
                    button.GetCurrentPatternAs(UIA_InvokePatternId)?;
                if !button.CurrentIsEnabled()?.as_bool()
                    || !kind.accepts(&button.CurrentName()?.to_string())
                {
                    return Ok(None);
                }
                pattern.Invoke()?;
            }
            Ok(Some(label))
        }
    })
}

#[test]
#[ignore = "read-only check of Explorer's notification button, with explicit local permission"]
fn read_authorised_notification_control() {
    let label = tray_button(Button::Notifications, false).expect("No verified notification button");
    assert!(unread(&label).is_some(), "No aggregate count on the button");
}

#[test]
fn bell_excludes_the_clock_and_only_reports_explicit_counts() {
    for label in [
        "8:07 AM Wednesday 30 December 2026",
        "Show Hidden Icons",
        "NotificationSettings",
    ] {
        assert!(!Button::Notifications.accepts(label));
    }
    for (label, count) in [
        (
            "Notifications 21 new notifications (Do not disturb on)",
            Some(21),
        ),
        ("Notifications 1 new notification", Some(1)),
        ("Notifications No new notifications", Some(0)),
        ("Notifications (Do not disturb on)", None),
        ("Notifications 12 December 2026", None),
    ] {
        assert!(Button::Notifications.accepts(label));
        assert_eq!(unread(label), count);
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
