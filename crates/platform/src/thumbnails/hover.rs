//! Keep the desktop hover video above the card's composition visual. The
//! owned popup has no bitmap, activation or input and lives for one hover.
use super::{Flow, Surface};
use crate::diagnostics::record;
use glass_ui::view::Rect;
use windows::{
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::ClientToScreen,
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

pub(crate) fn enabled(host: HWND, flow: Flow) -> bool {
    if !matches!(flow.surface, Surface::Tip(_)) || flow.tilt.is_some() {
        return false;
    }
    // SAFETY: Only read the existing Glass host's window style.
    let style = unsafe { GetWindowLongW(host, GWL_EXSTYLE) } as u32;
    desktop(style)
}

fn desktop(style: u32) -> bool {
    let bar = (WS_EX_TOOLWINDOW | WS_EX_TOPMOST).0;
    style & bar == bar
}

pub(crate) struct Plane {
    host: HWND,
    hwnd: HWND,
    frame: Option<RECT>,
}

impl Plane {
    pub(crate) fn new(host: HWND) -> Option<Box<Self>> {
        // SAFETY: The standard static class without SS_NOTIFY passes hit tests
        // to the underlying card on the same thread. The HWND is owned by
        // Glass, initially hidden, and has no background redirection surface.
        let result = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOREDIRECTIONBITMAP,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                Some(host),
                None,
                None,
                None,
            )
        };
        match result {
            Ok(hwnd) => Some(Box::new(Self {
                host,
                hwnd,
                frame: None,
            })),
            Err(err) => {
                record("thumbnail.plane_error", err.code().0.into());
                None
            }
        }
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub(super) fn place(&mut self, bounds: Rect, scale: f32, destination: RECT) -> Option<RECT> {
        self.position(bounds, scale, false)
            .then(|| local(pixels(bounds, scale), destination))
    }

    pub(crate) fn position(&mut self, bounds: Rect, scale: f32, above: bool) -> bool {
        // The popup stays still through the entrance. Only DWM's destination
        // rectangle scales and fades. Keep coordinates relative to its owner.
        let frame = pixels(bounds, scale);
        if self.frame != Some(frame) {
            let mut point = POINT {
                x: frame.left,
                y: frame.top,
            };
            // SAFETY: This STA owns both windows. Keep their Z order and focus.
            unsafe {
                if !ClientToScreen(self.host, &mut point).as_bool() {
                    record("thumbnail.position_error", 0);
                    return false;
                }
                if let Err(err) = SetWindowPos(
                    self.hwnd,
                    if above { Some(HWND_TOP) } else { None },
                    point.x,
                    point.y,
                    frame.right - frame.left,
                    frame.bottom - frame.top,
                    SWP_NOACTIVATE
                        | SWP_NOOWNERZORDER
                        | SWP_SHOWWINDOW
                        | if above {
                            SET_WINDOW_POS_FLAGS(0)
                        } else {
                            SWP_NOZORDER
                        },
                ) {
                    record("thumbnail.position_error", err.code().0.into());
                    return false;
                }
            }
            self.frame = Some(frame);
        }
        true
    }
}

impl Drop for Plane {
    fn drop(&mut self) {
        // SAFETY: The owner releases its DWM registration before this field.
        // The creating STA drops every preview before its host is destroyed.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

fn pixels(r: Rect, scale: f32) -> RECT {
    RECT {
        left: (r.x * scale).floor() as i32,
        top: (r.y * scale).floor() as i32,
        right: ((r.x + r.width) * scale).ceil() as i32,
        bottom: ((r.y + r.height) * scale).ceil() as i32,
    }
}

fn local(frame: RECT, dest: RECT) -> RECT {
    RECT {
        left: dest.left - frame.left,
        top: dest.top - frame.top,
        right: dest.right - frame.left,
        bottom: dest.bottom - frame.top,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_topmost_tool_windows_use_an_owned_hover_plane() {
        assert!(desktop(
            (WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP).0
        ));
        assert!(!desktop((WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).0));
        assert!(!desktop(WS_EX_NOREDIRECTIONBITMAP.0));
    }

    #[test]
    fn letterboxing_and_fractional_dpi_survive_translation() {
        let frame = pixels(Rect::new(80.5, 101., 244., 137.25), 1.25);
        assert_eq!(
            (frame.left, frame.top, frame.right, frame.bottom),
            (100, 126, 406, 298)
        );
        let video = local(
            frame,
            RECT {
                left: 115,
                top: 128,
                right: 390,
                bottom: 296,
            },
        );
        assert_eq!(
            (video.left, video.top, video.right, video.bottom),
            (15, 2, 290, 170)
        );
    }
}
