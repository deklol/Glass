//! One bounded UI Automation snapshot. Only numeric indicators and window keys
//! leave the observation worker. Explorer may expose neither on a hidden bar.
use super::{BRIDGE, Window, taskbars};
use crate::sources::Window as AppWindow;
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            Variant::VARIANT,
        },
        UI::{
            Accessibility::{
                AutomationElementMode_None, CUIAutomation8, IUIAutomation2, IUIAutomationElement,
                IUIAutomationRangeValuePattern, TreeScope_Descendants, TreeScope_Subtree,
                UIA_AutomationIdPropertyId, UIA_ButtonControlTypeId, UIA_ClassNamePropertyId,
                UIA_ControlTypePropertyId, UIA_HelpTextPropertyId, UIA_ItemStatusPropertyId,
                UIA_NamePropertyId, UIA_ProcessIdPropertyId, UIA_ProgressBarControlTypeId,
                UIA_RangeValueMaximumPropertyId, UIA_RangeValueMinimumPropertyId,
                UIA_RangeValuePatternId, UIA_RangeValueValuePropertyId,
            },
            WindowsAndMessaging::{FindWindowExW, IsChild},
        },
    },
    core::{BSTR, PCWSTR, Result},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskButtonStatus {
    pub window_id: isize,
    pub identity: u64,
    pub badge: Option<u32>,
    pub progress: Option<u8>,
}

/// Blocking, for an observation worker only. Replace the previous snapshot
/// even on an empty result. Check both the HWND and preview identity on use.
pub fn task_button_statuses(windows: &[AppWindow]) -> Vec<TaskButtonStatus> {
    if !windows.iter().any(|w| w.icon_name().is_some()) {
        return Vec::new();
    }
    // SAFETY: The worker balances each successful MTA initialization here.
    // All references returned by UIA are dropped inside snapshot, including on error.
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return Vec::new();
        }
        let result = snapshot(windows);
        CoUninitialize();
        result.unwrap_or_default()
    }
}

fn snapshot(windows: &[AppWindow]) -> Result<Vec<TaskButtonStatus>> {
    let deadline = Instant::now() + Duration::from_secs(1);
    let bars = taskbars();
    let mut results = Vec::new();
    // SAFETY: MTA-local cache with no live element references. Only task-list
    // buttons and their accessibility subtrees are requested, never the desktop.
    unsafe {
        let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        ui.SetConnectionTimeout(350)?;
        ui.SetTransactionTimeout(350)?;
        let class = ui.CreatePropertyCondition(
            UIA_ClassNamePropertyId,
            &VARIANT::from("Taskbar.TaskListButton"),
        )?;
        let peer = ui.CreatePropertyCondition(
            UIA_ClassNamePropertyId,
            &VARIANT::from("Taskbar.TaskListButtonAutomationPeer"),
        )?;
        let classes = ui.CreateOrCondition(&class, &peer)?;
        let button = ui.CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &VARIANT::from(UIA_ButtonControlTypeId.0),
        )?;
        let selector = ui.CreateAndCondition(&classes, &button)?;
        let cache = ui.CreateCacheRequest()?;
        cache.SetAutomationElementMode(AutomationElementMode_None)?;
        cache.SetTreeScope(TreeScope_Subtree)?;
        cache.SetTreeFilter(&ui.RawViewCondition()?)?;
        cache.AddPattern(UIA_RangeValuePatternId)?;
        for key in [
            UIA_ProcessIdPropertyId,
            UIA_NamePropertyId,
            UIA_ClassNamePropertyId,
            UIA_AutomationIdPropertyId,
            UIA_ControlTypePropertyId,
            UIA_ItemStatusPropertyId,
            UIA_HelpTextPropertyId,
            UIA_RangeValueValuePropertyId,
            UIA_RangeValueMinimumPropertyId,
            UIA_RangeValueMaximumPropertyId,
        ] {
            cache.AddProperty(key)?;
        }
        for bar in &bars {
            if Instant::now() >= deadline || !bar.current() {
                break;
            }
            let Ok(hwnd) = FindWindowExW(Some(bar.hwnd), None, BRIDGE, PCWSTR::null()) else {
                continue;
            };
            let bridge = Window {
                hwnd,
                pid: bar.pid,
                class: BRIDGE,
            };
            let current = || bridge.current() && bar.current() && IsChild(bar.hwnd, hwnd).as_bool();
            if !current() {
                continue;
            }
            let root = ui.ElementFromHandle(hwnd)?;
            if root.CurrentProcessId()? as u32 != bar.pid {
                continue;
            }
            let buttons = root.FindAllBuildCache(TreeScope_Descendants, &selector, &cache)?;
            let count = buttons.Length()?;
            if !current() || !(0..=256).contains(&count) {
                continue;
            }
            for i in 0..count {
                let item = buttons.GetElement(i)?;
                if item.CachedProcessId()? as u32 != bar.pid {
                    continue;
                }
                let Some(status) = read_button(&item, bar.pid, windows) else {
                    continue;
                };
                results.push(status);
            }
        }
    }
    if Instant::now() >= deadline || !bars.iter().all(|bar| bar.current()) {
        return Ok(Vec::new());
    }
    filter_snapshot(&mut results, windows, AppWindow::still_current);
    Ok(results)
}

fn filter_snapshot(
    results: &mut Vec<TaskButtonStatus>,
    windows: &[AppWindow],
    current: impl Fn(&AppWindow) -> bool,
) {
    // Mirrors on different displays can repeat a button. Never sum them or
    // pick a winner if the values changed while reading the second monitor.
    results.sort_unstable_by_key(|s| (s.window_id, s.identity));
    results.dedup_by(|item, previous| {
        if (item.window_id, item.identity) != (previous.window_id, previous.identity) {
            return false;
        }
        if item != previous {
            previous.badge = None;
            previous.progress = None;
        }
        true
    });
    results.retain(|s| {
        (s.badge.is_some() || s.progress.is_some())
            && windows
                .iter()
                .any(|w| w.id == s.window_id && w.preview_identity() == s.identity && current(w))
    });
}

fn text(value: Result<BSTR>) -> Option<String> {
    let value = value.ok()?;
    (value.len() <= 1024).then(|| value.to_string())
}

fn read_button(
    button: &IUIAutomationElement,
    pid: u32,
    windows: &[AppWindow],
) -> Option<TaskButtonStatus> {
    // SAFETY: Only properties requested in the local UIA snapshot are accessed.
    unsafe {
        let mut signals = Indicators::default();
        if let Some(status) = text(button.CachedItemStatus()) {
            signals.read(&status);
        }
        // Some Explorer versions put the badge only in the button's help text.
        // Accept a whole notification phrase, never a numeric tooltip or title.
        if let Some(help) = text(button.CachedHelpText())
            && let Some(n) = notification_count(&help)
        {
            signals.badge.add(n);
        }
        let mut remaining = 48;
        signals.children(button, pid, 0, &mut remaining);
        let (badge, progress) = (signals.badge.value(), signals.progress.value());
        if badge.is_none() && progress.is_none() {
            return None;
        }
        let name = text(button.CachedName())?;
        let id = text(button.CachedAutomationId()).unwrap_or_default();
        let app = id
            .strip_prefix("Appid: ")
            .and_then(|id| crate::catalog::window_app("", Some(id)));
        let window = match_window(windows, &name, app.as_ref().map(|(_, icon)| *icon))?;
        Some(TaskButtonStatus {
            window_id: window.id,
            identity: window.preview_identity(),
            badge,
            progress,
        })
    }
}

/// A taskbar name is a selector, never a source of numbers. A document caption
/// alone must not route a badge to the wrong app, even when it looks unique.
fn match_window<'a>(
    windows: &'a [AppWindow],
    name: &str,
    installed: Option<isize>,
) -> Option<&'a AppWindow> {
    let mut matches = windows.iter().filter(|window| {
        let Some(label) = window.icon_name().filter(|s| !s.is_empty()) else {
            return false;
        };
        if let Some(icon) = installed {
            return window.icon_id() == icon;
        }
        name.get(..label.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(label))
            && matches!(
                &name[label.len()..],
                "" | ", 1 running window"
                    | ", 1 window"
                    | " - 1 running window"
                    | " - 1 window"
                    | " - 1 running window pinned"
            )
    });
    let first = matches.next()?;
    if matches.next().is_none() {
        return Some(first);
    }
    let mut exact = windows.iter().filter(|w| {
        w.matches_app(&first.app)
            && w.title == name
            && installed.is_some_and(|icon| w.icon_id() == icon)
    });
    let one = exact.next()?;
    exact.next().is_none().then_some(one)
}

// Conflicting indicators (including overlapping native controls) are discarded.
#[derive(Default)]
struct Reading<T> {
    observed: Option<T>,
    conflict: bool,
}

impl<T: Copy + Eq> Reading<T> {
    fn add(&mut self, next: T) {
        self.conflict |= self.observed.is_some_and(|old| old != next);
        self.observed = Some(next);
    }
    fn value(&self) -> Option<T> {
        self.observed.filter(|_| !self.conflict)
    }
}

#[derive(Default)]
struct Indicators {
    badge: Reading<u32>,
    progress: Reading<u8>,
}

fn count(input: &str) -> Option<u32> {
    if !input.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    input.parse().ok().filter(|&n| n > 0)
}

fn percent(min: f64, max: f64, value: f64) -> Option<u8> {
    let span = max - min;
    if !span.is_finite() || span <= 0. || !(min..=max).contains(&value) {
        return None;
    }
    Some(((value - min) / span * 100.).round() as u8)
}

fn notification_count(field: &str) -> Option<u32> {
    let (number, description) = field.trim().split_once(' ')?;
    let n = count(number)?;
    matches!(
        description.to_ascii_lowercase().as_str(),
        "notification"
            | "notifications"
            | "new notification"
            | "new notifications"
            | "unread"
            | "unread message"
            | "unread messages"
            | "unread notification"
            | "unread notifications"
            | "new message"
            | "new messages"
    )
    .then_some(n)
}

impl Indicators {
    fn read(&mut self, status: &str) {
        // Splitting on every comma would turn “1,024” into a badge of 24.
        for field in status.split([';', '\n']).flat_map(|s| s.split(", ")) {
            let field = field.trim().to_ascii_lowercase();
            let value = field
                .strip_prefix("progress: ")
                .or_else(|| field.strip_prefix("progress "))
                .unwrap_or(&field);
            if let Some(raw) = value
                .strip_suffix('%')
                .or_else(|| value.strip_suffix("% complete"))
                && raw.trim().bytes().all(|b| b.is_ascii_digit())
                && let Ok(n) = raw.trim().parse::<u8>()
                && n <= 100
            {
                self.progress.add(n);
            } else if let Some(n) = notification_count(&field) {
                self.badge.add(n);
            }
        }
    }

    fn children(
        &mut self,
        element: &IUIAutomationElement,
        pid: u32,
        depth: usize,
        remaining: &mut usize,
    ) {
        if depth >= 6 || *remaining == 0 {
            return;
        }
        // SAFETY: Descendants and range values come exclusively from the same
        // detached, read-only cache. Validate Explorer's PID before reading data.
        unsafe {
            let Ok(children) = element.GetCachedChildren() else {
                return;
            };
            let Ok(len) = children.Length() else { return };
            for index in 0..len {
                if *remaining == 0 {
                    return;
                }
                *remaining -= 1;
                let Ok(child) = children.GetElement(index) else {
                    continue;
                };
                if child.CachedProcessId().ok().map(|p| p as u32) != Some(pid) {
                    continue;
                }
                if child.CachedControlType().ok() == Some(UIA_ProgressBarControlTypeId) {
                    if let Ok(range) = child.GetCachedPatternAs::<IUIAutomationRangeValuePattern>(
                        UIA_RangeValuePatternId,
                    ) && let (Ok(min), Ok(max), Ok(value)) = (
                        range.CachedMinimum(),
                        range.CachedMaximum(),
                        range.CachedValue(),
                    ) && let Some(p) = percent(min, max, value)
                    {
                        self.progress.add(p);
                    }
                } else if [
                    text(child.CachedAutomationId()),
                    text(child.CachedClassName()),
                ]
                .into_iter()
                .flatten()
                .any(|key| {
                    matches!(
                        key.rsplit('.').next(),
                        Some("Badge" | "BadgeText" | "InfoBadge" | "BadgeControl")
                    )
                }) && let Some(name) = text(child.CachedName())
                {
                    self.badge_name(&name);
                }
                self.children(&child, pid, depth + 1, remaining);
            }
        }
    }

    fn badge_name(&mut self, name: &str) {
        if let Some(n) = count(name.trim()) {
            self.badge.add(n);
        } else {
            let mut parsed = Self::default();
            parsed.read(name);
            if let Some(n) = parsed.badge.value() {
                self.badge.add(n);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads the current Windows taskbar, requires a known app and count"]
    fn live_taskbar_badge() {
        let label = std::env::var("GLASS_TEST_BADGE_APP").unwrap();
        let expected: u32 = std::env::var("GLASS_TEST_BADGE_COUNT")
            .unwrap()
            .parse()
            .unwrap();
        let mut tasks = crate::sources::TaskList::default();
        let windows = tasks.windows();
        let matching: Vec<_> = windows.iter().filter(|w| w.matches_app(&label)).collect();
        assert_eq!(
            matching.len(),
            1,
            "expected a single running test app window"
        );
        let rows = task_button_statuses(&windows);
        let row = rows.iter().find(|s| s.window_id == matching[0].id);
        assert_eq!(row.and_then(|s| s.badge), Some(expected));
    }

    #[test]
    fn pinned_button_routes_to_its_unique_application() {
        let one = AppWindow::fixture();
        let name = "Player - 1 running window pinned";
        let app = std::slice::from_ref(&one);
        assert_eq!(match_window(app, name, None), Some(&one));
        assert_eq!(match_window(app, "Player pinned", None), None);
        assert_eq!(
            match_window(app, "Player - 2 running windows pinned", None),
            None
        );
        assert_eq!(match_window(app, name, Some(9999)), None);
        assert_eq!(match_window(&[one.clone(), one], name, None), None);
    }

    #[test]
    fn taskbar_help_requires_an_explicit_notification_count() {
        assert_eq!(notification_count("4 notifications"), Some(4));
        assert_eq!(notification_count(" 1 Notification "), Some(1));
        assert_eq!(notification_count("123 unread messages"), Some(123));
        for help in [
            "",
            "4",
            "4%",
            "4 running windows",
            "0 notifications",
            "1,024 notifications",
            "Book, 4 notifications",
            "4 notifications.txt",
        ] {
            assert_eq!(notification_count(help), None);
        }
    }

    #[test]
    fn only_explicit_status_or_semantic_badges_supply_counts() {
        let mut signals = Indicators::default();
        for field in [
            "3 running windows",
            "New mail",
            "6",
            "12 tabs",
            "Version 8",
            "1,024 notifications",
            "99+",
            "0 unread",
            "1,2%",
            "101%",
            "+62%",
            "21% off",
            "4294967296 unread messages",
        ] {
            signals.read(field);
        }
        assert_eq!(signals.badge.value(), None);
        assert_eq!(signals.progress.value(), None);
        signals.read("Running, 12 unread messages; Progress: 38% complete");
        signals.badge_name("12");
        assert_eq!(signals.badge.value(), Some(12));
        assert_eq!(signals.progress.value(), Some(38));
        signals.badge_name("32%");
        assert_eq!(signals.progress.value(), Some(38));
        signals.badge_name("11");
        signals.badge_name("12");
        assert_eq!(signals.badge.value(), None);
    }

    #[test]
    fn normalize_real_ranges_without_guessing_indeterminate_progress() {
        assert_eq!(percent(100., 500., 200.), Some(25));
        assert_eq!(percent(100., 500., 100.), Some(0));
        assert_eq!(percent(100., 500., 500.), Some(100));
        for (min, max, value) in [
            (0., 0., 0.),
            (1., 0., 1.),
            (0., 1., 2.),
            (0., 1., f64::NAN),
            (0., f64::INFINITY, 1.),
        ] {
            assert_eq!(percent(min, max, value), None);
        }
    }

    #[test]
    fn captions_prefixes_and_ambiguous_app_groups_do_not_redirect_indicators() {
        let one = AppWindow::fixture();
        let mut two = one.clone();
        two.id += 1;
        two.title = "Track 2".into();
        let app = std::slice::from_ref(&one);
        assert_eq!(
            match_window(app, "Player - 1 running window", None),
            Some(&one)
        );
        for name in [
            "Track 1",
            "Player Pro",
            "Player, 3 running windows",
            "Player1 window",
            "Pl😀yer",
        ] {
            assert_eq!(match_window(app, name, None), None);
        }
        assert_eq!(
            match_window(&[AppWindow::caption_fixture("Player")], "Player", None),
            None
        );
        assert_eq!(match_window(&[one, two], "Player", None), None);
    }

    #[test]
    fn mirrored_buttons_are_unique_and_stale_windows_expire() {
        let app = [AppWindow::fixture()];
        let status = TaskButtonStatus {
            window_id: app[0].id,
            identity: app[0].preview_identity(),
            badge: Some(4),
            progress: None,
        };
        let mut rows = vec![
            status,
            status,
            TaskButtonStatus {
                identity: 42,
                ..status
            },
        ];
        filter_snapshot(&mut rows, &app, |_| true);
        assert_eq!(rows, [status]);
        rows.push(TaskButtonStatus {
            badge: Some(5),
            ..status
        });
        filter_snapshot(&mut rows, &app, |_| true);
        assert!(rows.is_empty());
        rows.push(status);
        filter_snapshot(&mut rows, &app, |_| false);
        assert!(rows.is_empty());
    }
}
