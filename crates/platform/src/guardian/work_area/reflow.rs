//! Reflow only a maximised window that ignored the work-area notification.
use crate::sources::{enumerate_handles, visible_frame, window_owner};
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow},
    UI::WindowsAndMessaging::*,
};

#[derive(Clone, Copy, PartialEq)]
struct Frame {
    owner: u64,
    display: isize,
    outer: RECT,
    visible: RECT,
}

impl Frame {
    fn matches(self, before: Self, fullscreen: bool) -> bool {
        !fullscreen && self == before
    }

    fn read(hwnd: HWND) -> Option<Self> {
        let mut outer = RECT::default();
        // SAFETY: Read-only checks on a borrowed top-level HWND. window_owner
        // rejects hidden, cloaked, owned tool windows and our own process.
        unsafe {
            if !IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return None;
            }
            let owner = window_owner(hwnd)?.identity();
            let display = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
            if display.is_invalid() {
                return None;
            }
            GetWindowRect(hwnd, &mut outer).ok()?;
            Some(Self {
                owner,
                display: display.0 as isize,
                outer,
                visible: visible_frame(hwnd)?,
            })
        }
    }
}

pub(super) struct Candidate {
    hwnd: HWND,
    before: Frame,
    monitor: RECT,
    target: Option<RECT>,
}

pub(super) fn capture(displays: impl Iterator<Item = isize> + Clone) -> Vec<Candidate> {
    let mut handles = Vec::new();
    if displays.clone().next().is_none() {
        return Vec::new();
    }
    if let Err(e) = enumerate_handles(&mut handles) {
        crate::diagnostics::failure("guardian.reflow_enumerate", i64::from(e.code().0));
        return Vec::new();
    }
    handles
        .into_iter()
        .filter_map(|hwnd| {
            let before = Frame::read(hwnd)?;
            if !displays.clone().any(|id| id == before.display) {
                return None;
            }
            let screen = super::info(before.display)?;
            if before.visible != screen.rcWork
                || crate::gaming::covers_monitor(hwnd, &screen, false)
            {
                return None;
            }
            Some(Candidate {
                hwnd,
                before,
                monitor: screen.rcMonitor,
                target: None,
            })
        })
        .collect()
}

impl Candidate {
    pub(super) fn target(&mut self, display: isize, work: Option<RECT>) {
        if display == self.before.display {
            self.target = work.filter(|area| *area != self.before.visible);
        }
    }

    fn pending(&self, work: RECT) -> bool {
        let Some(screen) = super::info(self.before.display) else {
            return false;
        };
        screen.rcMonitor == self.monitor
            && screen.rcWork == work
            && Frame::read(self.hwnd).is_some_and(|now| {
                now.matches(
                    self.before,
                    crate::gaming::covers_monitor(self.hwnd, &screen, false),
                )
            })
    }

    pub(super) fn finish(&self) {
        let Some(work) = self.target else { return };
        if !self.pending(work) {
            return;
        }
        // Only the eligible maximised client gets the notification. Its handler
        // may move, restore or destroy the window, or change monitor geometry.
        if let Err(code) = super::notify_work_area(self.hwnd) {
            crate::diagnostics::failure("guardian.work_area_notify", i64::from(code));
        }
        if !self.pending(work) {
            return;
        }
        let Some(r) = resize_target(self.before.outer, self.before.visible, work) else {
            return;
        };
        // SAFETY: Only a geometry request to the rechecked HWND. No show-state,
        // activation, stacking or saved normal-placement changes are requested.
        if let Err(e) = unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
            )
        } {
            crate::diagnostics::failure("guardian.reflow_window", i64::from(e.code().0));
        }
    }
}

fn resize_target(outer: RECT, old: RECT, work: RECT) -> Option<RECT> {
    if old == work || work.left >= work.right || work.top >= work.bottom {
        return None;
    }
    let edge = |to: i32, raw: i32, visible: i32| to.checked_add(raw.checked_sub(visible)?);
    let target = RECT {
        left: edge(work.left, outer.left, old.left)?,
        top: edge(work.top, outer.top, old.top)?,
        right: edge(work.right, outer.right, old.right)?,
        bottom: edge(work.bottom, outer.bottom, old.bottom)?,
    };
    (target.right.checked_sub(target.left)? > 0 && target.bottom.checked_sub(target.top)? > 0)
        .then_some(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_confirmed_final_target_on_the_same_monitor_survives() {
        let old = RECT {
            left: 0,
            top: 32,
            right: 2560,
            bottom: 1392,
        };
        let full = RECT {
            bottom: 1440,
            ..old
        };
        let mut window = Candidate {
            hwnd: HWND::default(),
            before: Frame {
                owner: 9,
                display: 1,
                outer: old,
                visible: old,
            },
            monitor: RECT { top: 0, ..full },
            target: None,
        };
        window.target(2, Some(full));
        assert!(window.target.is_none());
        window.target(1, Some(full));
        window.target(2, None);
        assert_eq!(window.target, Some(full));
        window.target(1, None);
        assert!(window.target.is_none());
        window.target(1, Some(old));
        assert!(window.target.is_none());
    }

    #[test]
    fn changed_or_fullscreen_windows_are_left_alone() {
        let r = RECT {
            left: 0,
            top: 36,
            right: 2560,
            bottom: 1440,
        };
        let old = Frame {
            owner: 1,
            display: 2,
            outer: r,
            visible: r,
        };
        assert!(old.matches(old, false));
        assert!(!old.matches(old, true));
        for now in [
            Frame { owner: 3, ..old },
            Frame { display: 4, ..old },
            Frame {
                outer: RECT { left: -1, ..r },
                ..old
            },
            Frame {
                visible: RECT { bottom: 1392, ..r },
                ..old
            },
        ] {
            assert!(!now.matches(old, false));
        }
    }

    #[test]
    fn matching_frames_keep_their_borders_in_both_directions() {
        for (x, w, h) in [(0, 2560, 1440), (2560, 1920, 1080), (-1920, 1920, 1080)] {
            for border in [0, 8, 12] {
                let dark = RECT {
                    left: x,
                    top: 0,
                    right: x + w,
                    bottom: h - 48,
                };
                let linux = RECT {
                    top: 36,
                    bottom: h,
                    ..dark
                };
                let outer = |r: RECT| RECT {
                    left: r.left - border,
                    top: r.top - border,
                    right: r.right + border,
                    bottom: r.bottom + border,
                };
                assert_eq!(resize_target(outer(dark), dark, linux), Some(outer(linux)));
                assert_eq!(resize_target(outer(linux), linux, dark), Some(outer(dark)));
                assert_eq!(resize_target(outer(linux), linux, linux), None);
                assert_eq!(resize_target(outer(linux), linux, RECT::default()), None);
            }
        }
    }
}
