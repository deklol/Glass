//! OLE hover only. No file names, storage media, or data objects leave DragEnter.
//! Callbacks can run inside Windows message dispatch, so only the pump calls Glass.
use super::diagnostics;
use std::{cell::Cell, rc::Rc};
use windows::{
    Win32::{
        Foundation::{E_POINTER, HWND, LPARAM, POINT, POINTL, S_OK, WPARAM},
        System::{
            Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL},
            Ole::{
                CF_HDROP, DROPEFFECT, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl,
                OleInitialize, OleUninitialize, RegisterDragDrop, RevokeDragDrop,
            },
            SystemServices::{MK_LBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS},
        },
        UI::WindowsAndMessaging::{PostMessageW, WM_NULL},
    },
    core::{Ref, Result, implement},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Hover {
    pub window: HWND,
    pub point: POINT,
    serial: u64,
}

impl Hover {
    pub fn continues(self, previous: Self) -> bool {
        self.serial == previous.serial
    }
}

// Shared only by the overlay STA. Serial numbers also invalidate an outer
// DragEnter if QueryGetData pumps messages and the source leaves or changes.
#[derive(Default)]
struct Signal {
    serial: Cell<u64>,
    hover: Cell<Option<Hover>>,
    posted: Cell<bool>,
    closed: Cell<bool>,
}

impl Signal {
    fn publish(&self, next: Option<Hover>) {
        let previous = self.hover.replace(next);
        if previous == next || self.posted.get() {
            return;
        }
        if let Some(target) = next.or(previous) {
            // SAFETY: Wake our own pump with no payload. Receiving a message
            // can never initiate a drag. A full queue is already awake.
            self.posted.set(unsafe {
                PostMessageW(Some(target.window), WM_NULL, WPARAM(0), LPARAM(0)).is_ok()
            });
        }
    }

    fn reset(&self) -> u64 {
        let serial = self.serial.get().wrapping_add(1);
        self.serial.set(serial);
        self.publish(None);
        serial
    }
}

#[implement(IDropTarget, Agile = false)]
struct Target {
    window: HWND,
    signal: Rc<Signal>,
    serial: Cell<u64>,
}

impl Target {
    fn enter(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, offers_files: impl FnOnce() -> bool) {
        let serial = self.signal.reset();
        self.serial.set(serial);
        if !self.signal.closed.get()
            && dragging(keys)
            && offers_files()
            && self.serial.get() == serial
        {
            self.update(keys, pt);
        }
    }

    fn end(&self) {
        if self.serial.get() == self.signal.serial.get() {
            self.signal.reset();
        }
    }

    fn update(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL) {
        let serial = self.serial.get();
        if !self.signal.closed.get() && serial == self.signal.serial.get() {
            if dragging(keys) {
                self.signal.publish(Some(Hover {
                    window: self.window,
                    point: POINT { x: pt.x, y: pt.y },
                    serial,
                }));
            } else {
                self.end();
            }
        }
    }
}

fn dragging(keys: MODIFIERKEYS_FLAGS) -> bool {
    (keys & (MK_LBUTTON | MK_RBUTTON)).0 != 0
}

fn files() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}

// SAFETY: The caller must pass the writable output slot from an OLE callback.
unsafe fn decline(effect: *mut DROPEFFECT) -> Result<()> {
    // SAFETY: OLE supplies one writable DROPEFFECT. Never report a move or copy.
    *unsafe { effect.as_mut() }.ok_or(E_POINTER)? = DROPEFFECT_NONE;
    Ok(())
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        // SAFETY: This is the output pointer from OLE.
        unsafe { decline(effect) }.inspect_err(|_| self.end())?;
        self.enter(keys, pt, || {
            data.as_ref().is_some_and(|data| {
                // SAFETY: Only query the borrowed source's advertised format. No
                // GetData, retained source, paths, or inspection of file contents.
                unsafe { data.QueryGetData(&files()) == S_OK }
            })
        });
        Ok(())
    }

    fn DragOver(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        // SAFETY: This is the output pointer from OLE.
        unsafe { decline(effect) }.inspect_err(|_| self.end())?;
        if self.signal.hover.get().is_some() {
            self.update(keys, pt);
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.end();
        Ok(())
    }

    fn Drop(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.end();
        // SAFETY: The source retains its data. Only the OLE output is written.
        unsafe { decline(effect) }
    }
}

pub(super) struct Session {
    windows: Vec<HWND>,
    signal: Rc<Signal>,
}

impl Session {
    pub fn register(windows: impl Iterator<Item = HWND>) -> Result<Self> {
        // SAFETY: The pump is on the window-owning STA. Drop runs on the same
        // thread before Surface destroys any HWND, also after partial failure.
        unsafe { OleInitialize(None)? };
        let mut session = Self {
            windows: Vec::new(),
            signal: Rc::default(),
        };
        for window in windows {
            let target: IDropTarget = Target {
                window,
                signal: Rc::clone(&session.signal),
                serial: Cell::new(0),
            }
            .into();
            // SAFETY: OLE holds a COM reference until RevokeDragDrop. We never
            // revoke another owner's registration if this call fails.
            unsafe { RegisterDragDrop(window, &target)? };
            session.windows.push(window);
        }
        Ok(session)
    }

    pub fn cancel(&self) {
        self.signal.reset();
    }

    pub fn current(&self) -> Option<Hover> {
        self.signal.posted.set(false);
        self.signal.hover.get()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.signal.closed.set(true);
        self.signal.hover.set(None);
        // SAFETY: All handles were registered here on the current STA.
        unsafe {
            for &window in &self.windows {
                if let Err(error) = RevokeDragDrop(window) {
                    diagnostics::failure("file_drag.revoke", i64::from(error.code().0));
                }
            }
            OleUninitialize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Ole::DROPEFFECT_MOVE;

    fn target(signal: &Rc<Signal>) -> Target {
        Target {
            window: HWND::default(),
            signal: signal.clone(),
            serial: Cell::new(0),
        }
    }

    #[test]
    fn files_only_and_no_move_or_copy_on_drop() {
        let format = files();
        assert_eq!(format.cfFormat, CF_HDROP.0);
        assert_eq!(format.tymed, TYMED_HGLOBAL.0 as u32);
        assert_eq!(format.dwAspect, DVASPECT_CONTENT.0);
        assert_eq!(format.lindex, -1);
        assert!(format.ptd.is_null());
        let mut effect = DROPEFFECT_MOVE;
        // SAFETY: Test supplies its own writable slot and checks the null guard.
        unsafe {
            decline(&mut effect).unwrap();
            assert_eq!(effect, DROPEFFECT_NONE);
            assert!(decline(std::ptr::null_mut()).is_err());
        }
    }

    #[test]
    fn cancel_reentry_and_surface_handover_do_not_rearm_old_drags() {
        let signal = Rc::new(Signal {
            posted: Cell::new(true),
            ..Default::default()
        });
        let first = target(&signal);
        let second = target(&signal);
        let pt = POINTL { x: -1450, y: 1200 };
        first.enter(MODIFIERKEYS_FLAGS(0), &pt, || panic!());
        first.enter(MK_LBUTTON, &pt, || false);
        assert!(signal.hover.get().is_none());
        first.enter(MK_LBUTTON, &pt, || {
            first.end();
            true
        });
        assert!(signal.hover.get().is_none());
        first.enter(MK_LBUTTON, &pt, || true);
        let old = signal.hover.get().unwrap();
        assert_eq!(old.point.x, pt.x);
        first.enter(MK_LBUTTON, &pt, || {
            second.enter(MK_RBUTTON, &pt, || true);
            true
        });
        first.end();
        first.update(MK_LBUTTON, &POINTL::default());
        let active = signal.hover.get().unwrap();
        assert!(!active.continues(old));
        assert_eq!(active.point, old.point);
        second.update(MODIFIERKEYS_FLAGS(0), &pt);
        second.update(MK_LBUTTON, &pt);
        assert!(signal.hover.get().is_none());
        signal.closed.set(true);
        first.enter(MK_LBUTTON, &pt, || panic!());
    }
}
