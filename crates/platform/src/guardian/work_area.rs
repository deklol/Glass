//! Session-only reservations. Only the supervisor changes a monitor's work
//! area. The UI retains a recovery copy on its own HWND if the supervisor dies.
use super::Window;
use glass_ui::view::WorkArea;
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, RECT, WPARAM},
        Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO},
        UI::{HiDpi::*, WindowsAndMessaging::*},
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

fn set(mut target: RECT) -> bool {
    // SAFETY: Synchronous input from a local RECT. No profile write. Notify
    // asynchronously without pointers so a hung app cannot stall recovery.
    unsafe {
        if let Err(e) = SystemParametersInfoW(
            SPI_SETWORKAREA,
            0,
            Some((&raw mut target).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        ) {
            crate::diagnostics::failure("guardian.work_area", i64::from(e.code().0));
            return false;
        }
        if let Err(e) = SendNotifyMessageW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(SPI_SETWORKAREA.0 as usize),
            LPARAM(0),
        ) {
            crate::diagnostics::failure("guardian.work_area_notify", i64::from(e.code().0));
        }
    }
    true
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
        set(original.rect(m.rcMonitor));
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
    active: bool,
}

impl Saved {
    fn owns(&self, m: &MONITORINFO) -> bool {
        self.monitor == m.rcMonitor && self.applied == m.rcWork
    }

    fn restore(&self) -> bool {
        !info(self.id).is_some_and(|m| self.owns(&m)) || set(self.original)
    }
}

#[derive(Default)]
pub(super) struct Reservations(Vec<Saved>);

impl Reservations {
    pub(super) fn restore(&mut self) -> bool {
        self.0.retain(|s| !s.restore());
        self.0.is_empty()
    }

    pub(super) fn sync(&mut self, overlays: &[Window], bars: &[Window]) {
        for entry in &mut self.0 {
            entry.active = false;
        }
        for &window in overlays {
            if !window.ready() {
                continue;
            }
            let Some(request) = read(window.hwnd, REQUEST) else {
                continue;
            };
            let id = window.display();
            let Some(m) = info(id) else { continue };
            let mut existing = self.0.iter_mut().find(|s| s.id == id && s.owns(&m));
            let original = existing.as_ref().map_or(m.rcWork, |s| s.original);
            let tray = bars.iter().find(|b| b.display() == id).and_then(|b| {
                let mut r = RECT::default();
                // SAFETY: The hidden tray is only queried for its bounds.
                unsafe { GetWindowRect(b.hwnd, &mut r) }.ok().map(|_| r)
            });
            let Some(target) = plan(m.rcMonitor, original, tray, request) else {
                continue;
            };
            if target == original {
                continue;
            }
            if let Some(s) = existing.as_mut()
                && s.applied == target
            {
                s.active = true;
                continue;
            }
            if !write(
                window.hwnd,
                ORIGINAL,
                Insets::between(m.rcMonitor, original),
            ) || !write(window.hwnd, APPLIED, Insets::between(m.rcMonitor, target))
                || !set(target)
            {
                continue;
            }
            let saved = Saved {
                id,
                monitor: m.rcMonitor,
                original,
                applied: target,
                active: true,
            };
            if let Some(s) = existing {
                *s = saved;
            } else {
                self.0.push(saved);
            }
        }
        self.0.retain(|s| s.active || !s.restore());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
                active: true,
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
