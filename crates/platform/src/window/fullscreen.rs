//! Non-exclusive full screen for our one window. Never alter Explorer or monitor settings.
use windows::{
    Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*},
    core::{Error, Result},
};

#[derive(Default)]
pub(super) struct Mode(Option<(WINDOWPLACEMENT, WINDOW_STYLE)>);

fn frame(style: WINDOW_STYLE) -> WINDOW_STYLE {
    (style & !(WS_OVERLAPPEDWINDOW | WS_MAXIMIZE | WS_MINIMIZE)) | WS_POPUP
}

fn change_style(hwnd: HWND, style: WINDOW_STYLE) -> Result<()> {
    // SAFETY: The pump calls this only for its own window. Both of its valid
    // styles are nonzero, so a zero previous style always indicates failure.
    if unsafe { SetWindowLongPtrW(hwnd, GWL_STYLE, style.0 as isize) } == 0 {
        return Err(Error::from_thread());
    }
    Ok(())
}

const FLAGS: SET_WINDOW_POS_FLAGS = SET_WINDOW_POS_FLAGS(
    SWP_FRAMECHANGED.0 | SWP_NOZORDER.0 | SWP_NOOWNERZORDER.0 | SWP_NOACTIVATE.0,
);

fn fit(hwnd: HWND) -> Result<()> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mut current = RECT::default();
    // SAFETY: All outputs are stack values and the window stays on its owning thread.
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info).ok()?;
        let r = info.rcMonitor;
        GetWindowRect(hwnd, &mut current)?;
        if current != r || IsZoomed(hwnd).as_bool() {
            SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                FLAGS,
            )?;
        }
        GetClientRect(hwnd, &mut current)?;
        if current.right != r.right - r.left || current.bottom != r.bottom - r.top {
            return Err(E_FAIL.into());
        }
    }
    Ok(())
}

impl Mode {
    pub(super) fn sync(&mut self, hwnd: HWND, requested: bool, resize: bool) -> Result<bool> {
        if self.0.is_some() == requested && !(resize && requested) {
            return Ok(true);
        }
        // SAFETY: The pump owns hwnd, and placement is copied in full before
        // making any change. A failed entry uses the same restoration as exit.
        unsafe {
            if !IsWindow(Some(hwnd)).as_bool() || IsIconic(hwnd).as_bool() {
                return Ok(true);
            }
            if self.0.is_none() {
                let mut placement = WINDOWPLACEMENT {
                    length: size_of::<WINDOWPLACEMENT>() as u32,
                    ..Default::default()
                };
                if GetWindowPlacement(hwnd, &mut placement).is_err() {
                    return Ok(false);
                }
                let style = WINDOW_STYLE(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32);
                if style.0 == 0 {
                    return Ok(false);
                }
                self.0 = Some((placement, style));
                if IsZoomed(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                if change_style(hwnd, frame(style)).is_ok() && fit(hwnd).is_ok() {
                    return Ok(true);
                }
            } else if requested && fit(hwnd).is_ok() {
                return Ok(true);
            }
            if let Some((placement, style)) = self.0.take() {
                change_style(hwnd, style & !WS_MAXIMIZE)?;
                SetWindowPlacement(hwnd, &placement)?;
                SetWindowPos(hwnd, None, 0, 0, 0, 0, FLAGS | SWP_NOMOVE | SWP_NOSIZE)?;
            }
        }
        Ok(!requested)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fullscreen_removes_frame_and_zoom_without_losing_visibility() {
        let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_MAXIMIZE | WS_CLIPCHILDREN;
        assert_eq!(frame(style), WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN);
    }
}
