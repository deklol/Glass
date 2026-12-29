//! Windows delivers these notifications on the registering UI thread. Queue
//! identities only, so a reentrant callback never borrows the active view.
use super::*;
use windows::Win32::{
    System::Threading::GetCurrentThreadId,
    UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook},
};

pub(super) const CHANGED: u32 = WM_APP + 17;

pub(super) fn subscribe() -> [Owned<HWINEVENTHOOK>; 4] {
    let hooks = [
        (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
        (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
        (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
    ]
    .map(|(first, last)| {
        // SAFETY: No DLL or injection. The static callback runs out of context.
        // Owned unhooks on this same thread when the pump exits or rebuilds.
        unsafe {
            Owned::new(SetWinEventHook(
                first,
                last,
                None,
                Some(changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            ))
        }
    });
    let live = hooks.iter().filter(|h| !h.is_invalid()).count();
    diagnostics::record("strip.listeners", live as i64);
    hooks
}

unsafe extern "system" fn changed(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object != OBJID_WINDOW.0 || child != 0 || hwnd.is_invalid() {
        return;
    }
    // SAFETY: Only top-level window identity is posted, never a pointer to
    // callback storage. The periodic snapshot also covers missed events.
    unsafe {
        // A destroyed window can already have lost its root by delivery.
        let root = GetAncestor(hwnd, GA_ROOT);
        if root == hwnd || (root.is_invalid() && event == EVENT_OBJECT_DESTROY) {
            let _ = PostThreadMessageW(
                GetCurrentThreadId(),
                CHANGED,
                WPARAM(event as usize),
                LPARAM(hwnd.0 as isize),
            );
        }
    }
}

pub(super) fn refresh(app: &mut impl Host, msg: &MSG) -> bool {
    let id = msg.lParam.0;
    let event = msg.wParam.0 as u32;
    if let Some(window) = app.observed_windows().iter_mut().find(|w| w.id == id) {
        let hiding = matches!(event, EVENT_SYSTEM_MINIMIZESTART | EVENT_OBJECT_HIDE);
        // A recycled HWND may already refer to another instance. Revalidate
        // the owner and current state on destroy instead of hiding its successor.
        let changed = window.refresh_placement(hiding);
        if event == EVENT_SYSTEM_FOREGROUND && !window.foreground {
            app.request_windows();
        }
        if changed {
            diagnostics::record("strip.placement", i64::from(event));
        }
        return changed;
    }
    // Only the observation worker admits a new task after checking its desktop.
    if matches!(event, EVENT_OBJECT_SHOW | EVENT_SYSTEM_FOREGROUND)
        && crate::sources::window_owner(HWND(id as *mut _)).is_some()
    {
        app.request_windows();
    }
    false
}
