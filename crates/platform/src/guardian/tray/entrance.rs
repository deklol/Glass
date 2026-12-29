//! Short-lived DWM mirror for the native notification overflow. The interactive
//! window stays owned by Explorer; Glass never reads or stores its pixels.
use super::{Anchor, Window, move_popup, target};
use crate::thumbnails::hover::Plane;
use glass_ui::motion::{PREVIEW_MS, preview_from_point, preview_shoulder};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT, SIZE},
    Graphics::Dwm::{
        DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE,
        DWM_TNP_VISIBLE, DwmIsCompositionEnabled, DwmQueryThumbnailSourceSize,
        DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
    },
    UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{
            GetCursorPos, GetSystemMetrics, GetWindowRect, HWND_TOPMOST, IsWindowVisible,
            SM_CYVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
            SWP_SHOWWINDOW, SetWindowPos,
        },
    },
};

const READY: u8 = 0;
const STAGED: u8 = 1;
const CANCELLED: u8 = 2;

#[derive(Clone, Default)]
pub(super) struct Motion {
    state: Arc<AtomicU8>,
    #[cfg(test)]
    pub(super) presented: Arc<AtomicU8>,
}

struct Handoff<'a> {
    popup: Window,
    destination: (i32, i32),
    state: &'a AtomicU8,
}

impl Drop for Handoff<'_> {
    fn drop(&mut self) {
        // Queue the return even if Explorer hasn't acknowledged the first
        // translation yet. Both requests use the same thread and window.
        move_popup(self.popup, self.destination);
        let _ = self
            .state
            .compare_exchange(STAGED, READY, Ordering::AcqRel, Ordering::Acquire);
    }
}

struct Thumbnail(isize);
impl Drop for Thumbnail {
    fn drop(&mut self) {
        // SAFETY: The worker owns this one registration, and the destination
        // plane is declared before it and therefore destroyed afterwards.
        let _ = unsafe { DwmUnregisterThumbnail(self.0) };
    }
}

struct Sheet {
    size: SIZE,
    source: SIZE,
    pivot: (i32, i32),
    top: bool,
    margin: i32,
}

impl Sheet {
    fn frame(&self, phase: f32) -> DWM_THUMBNAIL_PROPERTIES {
        let (sx, sy, opacity) = preview_from_point(phase);
        let crop = preview_shoulder(phase);
        let w = (self.size.cx as f32 * sx).round().max(1.) as i32;
        let h = (self.size.cy as f32 * sy * (1. - crop)).round().max(1.) as i32;
        let x = ((self.pivot.0 as f32 * (1. - sx)).round() as i32).min(self.size.cx - w);
        let end = self.margin + if self.top { 0 } else { self.size.cy - 1 };
        let edge = self.pivot.1 + ((end - self.pivot.1) as f32 * sy).round() as i32;
        let y = if self.top { edge } else { edge + 1 - h };
        let cut = (self.source.cy as f32 * crop).round() as i32;
        DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION
                | DWM_TNP_RECTSOURCE
                | DWM_TNP_OPACITY
                | DWM_TNP_VISIBLE,
            rcDestination: RECT {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            },
            rcSource: RECT {
                left: 0,
                top: if self.top { 0 } else { cut },
                right: self.source.cx,
                bottom: if self.top {
                    self.source.cy - cut
                } else {
                    self.source.cy
                },
            },
            opacity: (opacity * 255.).round() as u8,
            fVisible: true.into(),
            ..Default::default()
        }
    }
}

fn entering((x, y): (i32, i32), size: SIZE) -> bool {
    let mut pt = POINT::default();
    // SAFETY: Read the screen point into a local buffer. A failed query
    // hands off immediately rather than delaying interaction.
    unsafe { GetCursorPos(&mut pt) }.is_err()
        || ((x..x + size.cx).contains(&pt.x) && (y..y + size.cy).contains(&pt.y))
}

impl Motion {
    pub(super) fn cancel(&self) -> bool {
        self.state.swap(CANCELLED, Ordering::AcqRel) == STAGED
    }

    pub(super) fn cancelled(&self) -> bool {
        self.state.load(Ordering::Acquire) == CANCELLED
    }

    pub(super) fn play(
        &self,
        bar: Window,
        popup: Window,
        anchor: Anchor,
        screen: RECT,
        speed: f32,
    ) {
        if self.cancelled() || !bar.current() || !popup.current() || !popup.visible() {
            return;
        }
        let mut rect = RECT::default();
        // SAFETY: Read-only checks on this exact Explorer popup. Leave it
        // in place unless DWM can supply a usable, live thumbnail.
        let dpi = unsafe {
            if !DwmIsCompositionEnabled().is_ok_and(|v| v.as_bool())
                || GetWindowRect(popup.hwnd, &mut rect).is_err()
            {
                return;
            }
            GetDpiForWindow(popup.hwnd)
        };
        let size = SIZE {
            cx: rect.right - rect.left,
            cy: rect.bottom - rect.top,
        };
        if dpi == 0
            || size.cx < 8
            || size.cy < 8
            || size.cx > screen.right - screen.left
            || size.cy > screen.bottom - screen.top
        {
            return;
        }
        let destination = target(anchor, screen, rect, dpi);
        if entering(destination, size) {
            return;
        }
        let Some(plane) = Plane::new(HWND::default()) else {
            return;
        };
        // The live mirror must cover the whole trip from inside the bar
        // through the gap, including the small overshoot of the shared rise.
        let origin_y = anchor.center.1 - destination.1;
        let margin = (size.cy + 9) / 10 + (-origin_y).max(origin_y - size.cy + 1).max(0);
        // SAFETY: Absolute screen positioning applies only to Glass's owned,
        // nonactivating transparent plane, never to the Explorer taskbar.
        let (thumbnail, source, stage_y) = unsafe {
            if SetWindowPos(
                plane.hwnd(),
                Some(HWND_TOPMOST),
                destination.0,
                destination.1 - margin,
                size.cx,
                size.cy + 2 * margin,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
            )
            .is_err()
                || !IsWindowVisible(plane.hwnd()).as_bool()
            {
                return;
            }
            let Ok(handle) = DwmRegisterThumbnail(plane.hwnd(), popup.hwnd) else {
                return;
            };
            let thumbnail = Thumbnail(handle);
            let Ok(source) = DwmQueryThumbnailSourceSize(handle) else {
                return;
            };
            if source.cx < 8 || source.cy < 8 {
                return;
            }
            let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if height <= 0 {
                return;
            }
            let stage_y = if anchor.top {
                top - size.cy - 2
            } else {
                top + height + 2
            };
            (thumbnail, source, stage_y)
        };
        let sheet = Sheet {
            size,
            source,
            margin,
            top: anchor.top,
            pivot: (
                (anchor.center.0 - destination.0).clamp(0, size.cx - 1),
                margin + origin_y,
            ),
        };
        // SAFETY: The destination and thumbnail live through each synchronous
        // copy of the properties. Test the whole presentation path before moving.
        let present =
            |t| unsafe { DwmUpdateThumbnailProperties(thumbnail.0, &sheet.frame(t)) }.is_ok();
        if !present(0.)
            || entering(destination, size)
            || self
                .state
                .compare_exchange(READY, STAGED, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return;
        }
        let handoff = Handoff {
            popup,
            destination,
            state: &self.state,
        };
        if !move_popup(popup, (destination.0, stage_y)) {
            return;
        }
        let deadline = Instant::now() + Duration::from_millis(32);
        let duration = Duration::from_secs_f32(PREVIEW_MS / 1000. / speed.clamp(0.5, 3.));
        let mut started = None;
        while !self.cancelled()
            && bar.current()
            && popup.current()
            && popup.visible()
            && !entering(destination, size)
        {
            // SAFETY: The exact source's size and location are rechecked after
            // every compositor update. A new DPI or shell reposition ends staging.
            if unsafe { GetWindowRect(popup.hwnd, &mut rect) }.is_err() {
                break;
            }
            if rect.top == stage_y
                && rect.right - rect.left == size.cx
                && rect.bottom - rect.top == size.cy
            {
                let start = started.get_or_insert_with(Instant::now);
                let phase = (start.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.);
                if !present(phase) || phase == 1. {
                    break;
                }
                #[cfg(test)]
                self.presented.fetch_add(1, Ordering::Relaxed);
            } else if started.is_some() || Instant::now() > deadline {
                break;
            }
            thread::park_timeout(Duration::from_millis(4));
        }
        drop(handoff);
    }
}

#[test]
fn shared_preview_motion_opens_from_either_edge_and_finishes_full_size() {
    for top in [false, true] {
        let size = SIZE { cx: 240, cy: 160 };
        let sheet = Sheet {
            size,
            source: size,
            pivot: (202, if top { 16 } else { 175 }),
            top,
            margin: 16,
        };
        for i in 0..=100 {
            let t = i as f32 / 100.;
            let p = sheet.frame(t);
            let dst = p.rcDestination;
            let src = p.rcSource;
            assert!(dst.left >= 0 && dst.right <= size.cx && dst.left < dst.right);
            assert!(dst.top >= 0 && dst.bottom <= 192 && dst.top < dst.bottom);
            assert!(src.top >= 0 && src.bottom <= size.cy && src.top < src.bottom);
            assert_eq!(
                if top { dst.top } else { dst.bottom },
                if top { 16 } else { 176 }
            );
            if i == 100 {
                assert_eq!(
                    dst,
                    RECT {
                        left: 0,
                        top: 16,
                        right: 240,
                        bottom: 176
                    }
                );
                assert_eq!(
                    src,
                    RECT {
                        left: 0,
                        top: 0,
                        right: 240,
                        bottom: 160
                    }
                );
                assert_eq!(p.opacity, 255);
            }
        }
    }
}

#[test]
fn tray_starts_at_the_chevron_even_when_the_popup_is_clamped() {
    let size = SIZE { cx: 240, cy: 160 };
    let screen = RECT {
        left: -1920,
        top: -120,
        right: 0,
        bottom: 960,
    };
    let popup = RECT {
        left: 0,
        top: 0,
        right: size.cx,
        bottom: size.cy,
    };
    for (center, edge_y, top) in [
        ((-1914, 920), 898, false),
        ((-7, -92), -62, true),
        ((-600, 905), 870, false),
        ((-600, -90), -57, true),
    ] {
        let anchor = Anchor {
            center,
            edge_y,
            top,
        };
        let (x, y) = target(anchor, screen, popup, 144);
        let margin = 80;
        let sheet = Sheet {
            size,
            source: size,
            top,
            margin,
            pivot: (center.0 - x, center.1 - y + margin),
        };
        let first = sheet.frame(0.).rcDestination;
        assert_eq!((x + first.left, y - margin + first.top), center);
        assert_eq!((first.right - first.left, first.bottom - first.top), (1, 1));
        let opening = sheet.frame(0.06).rcDestination;
        assert!(opening.left <= first.left && first.left < opening.right);
        assert!(opening.right > opening.left + 1);
        assert!(if top {
            opening.bottom > first.bottom
        } else {
            opening.top < first.top
        });
        let terminal = sheet.frame(1.).rcDestination;
        let almost = sheet.frame(0.99).rcDestination;
        assert_eq!(almost, terminal);
        assert_eq!((terminal.left, terminal.top), (0, margin));
        assert_eq!(
            (terminal.right, terminal.bottom),
            (size.cx, margin + size.cy)
        );
    }
}
