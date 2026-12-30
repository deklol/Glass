//! The pump owns the HWND and the application. UIA may call providers on
//! other threads, so only immutable frames and a bounded request queue cross
//! that boundary. WM_NULL is a wake-up, never a command or pointer.
pub(crate) mod client;
mod provider;
mod tree;

use glass_ui::view::{AccessAction, Application, Event, Role, View};
use std::{
    cell::RefCell,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use tree::{Frame, Key, State, unavailable};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::ClientToScreen,
        System::Variant::VARIANT,
        UI::{
            Accessibility::*,
            Input::KeyboardAndMouse::GetFocus,
            WindowsAndMessaging::{PostMessageW, WM_NULL},
        },
    },
    core::{ComObject, Result, implement},
};

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot
)]
struct Root {
    handle: isize,
    active: AtomicBool,
    refresh: AtomicBool,
    state: Mutex<State>,
}

impl Root {
    fn hwnd(&self) -> HWND {
        HWND(self.handle as *mut _)
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>> {
        let state = self.state.lock().map_err(|_| unavailable())?;
        if state.closed {
            Err(unavailable())
        } else {
            Ok(state)
        }
    }

    fn frame(&self) -> Result<Arc<Frame>> {
        Ok(self.lock()?.frame.clone())
    }

    fn wake(&self) -> Result<()> {
        // SAFETY: This asynchronous no-payload post transfers no data. Only the
        // window procedure's owner can dispatch a request from our private queue.
        unsafe { PostMessageW(Some(self.hwnd()), WM_NULL, WPARAM(0), LPARAM(0)) }
    }

    fn enqueue(&self, key: Key, action: AccessAction) -> Result<()> {
        let mut state = self.lock()?;
        state.enqueue(key, action, Instant::now())?;
        if let Err(error) = self.wake() {
            state.undo_enqueue();
            return Err(error);
        }
        Ok(())
    }
}

// Each display owns a distinct fragment root. End the TLS borrow before
// calling UIA, which can re-enter the window procedure.
thread_local! {
    static HOSTS: RefCell<Vec<ComObject<Root>>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn owns(hwnd: HWND) -> bool {
    HOSTS.with_borrow(|hosts| hosts.iter().any(|root| root.hwnd() == hwnd))
}

pub(crate) struct Bridge {
    root: ComObject<Root>,
}

impl Bridge {
    pub(crate) fn new(hwnd: HWND) -> Self {
        let root = ComObject::new(Root {
            handle: hwnd.0 as isize,
            active: AtomicBool::new(false),
            refresh: AtomicBool::new(false),
            state: Mutex::default(),
        });
        HOSTS.with_borrow_mut(|hosts| hosts.push(root.clone()));
        Self { root }
    }

    pub(crate) fn active(&self) -> bool {
        self.root.active.load(Ordering::Acquire)
    }

    pub(crate) fn pending_action(&self) -> bool {
        self.active() && self.root.lock().is_ok_and(|state| state.pending())
    }

    pub(crate) fn refresh_requested(&self) -> bool {
        self.root.refresh.load(Ordering::Acquire)
    }

    pub(crate) fn hide(&self) {
        self.root.refresh.store(false, Ordering::Release);
        if self.active()
            && let Ok(mut state) = self.root.lock()
        {
            state.clear();
        }
    }

    pub(crate) fn poll(&self, app: &mut impl Application) -> bool {
        if !self.active() {
            return false;
        }
        let dirty = self.root.refresh.swap(false, Ordering::AcqRel);
        // Process one action per frame so a preceding action can invalidate
        // later ones, even if the pump consumed every wake-up in one pass.
        let request = {
            let Ok(mut state) = self.root.lock() else {
                return false;
            };
            let next = state.take(Instant::now());
            if state.pending() {
                let _ = self.root.wake();
            }
            next
        };
        if let Some((hit, action)) = request
            && app.hits().contains(&hit)
        {
            if matches!(action, AccessAction::SetText(_))
                // SAFETY: Query only the calling thread's current keyboard focus.
                && unsafe { GetFocus() } != self.root.hwnd()
            {
                return dirty;
            }
            return app.event(Event::Access(hit, action)) || dirty;
        }
        dirty
    }

    pub(crate) fn publish(&self, view: &View, scale: f32) {
        if !self.active() || !view.collect_access {
            return;
        }
        // Companion surfaces can publish before they are selected for input.
        // A completed accessibility pass also consumes that initial request.
        self.root.refresh.store(false, Ordering::Release);
        let mut origin = POINT::default();
        let hwnd = self.root.hwnd();
        // SAFETY: Publication runs on the owning thread with a live window.
        // The mutable point is only borrowed during this call.
        let (valid, focused) = unsafe {
            (
                ClientToScreen(hwnd, &mut origin).as_bool(),
                GetFocus() == hwnd,
            )
        };
        if !valid || !scale.is_finite() || scale <= 0. {
            self.hide();
            return;
        }
        let frame = Frame::capture(view, (origin.x, origin.y), scale, focused);
        let (previous, current) = {
            let Ok(mut state) = self.root.lock() else {
                return;
            };
            (state.install(frame), state.frame.clone())
        };
        notify(&self.root, &previous, &current);
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        // WM_DESTROY may already have disconnected this root. The OS can
        // reuse the numerical HWND for a later display before this drop.
        if self.root.lock().is_ok() {
            close(self.root.hwnd());
        }
    }
}

pub(crate) fn get_object(hwnd: HWND, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    if l.0 as i32 != UiaRootObjectId {
        return None;
    }
    let root = HOSTS.with_borrow(|hosts| hosts.iter().find(|root| root.hwnd() == hwnd).cloned())?;
    if !root.active.swap(true, Ordering::AcqRel) {
        root.refresh.store(true, Ordering::Release);
        let _ = root.wake();
    }
    let provider = root.to_interface::<IRawElementProviderSimple>();
    // SAFETY: We forward the original WM_GETOBJECT arguments and keep the
    // provider referenced for the entire call.
    Some(unsafe { UiaReturnRawElementProvider(hwnd, w, l, &provider) })
}

pub(crate) fn close(hwnd: HWND) {
    let host = HOSTS.with_borrow_mut(|hosts| {
        let index = hosts.iter().position(|root| root.hwnd() == hwnd)?;
        Some(hosts.swap_remove(index))
    });
    let Some(root) = host else {
        return;
    };
    {
        let mut state = root.state.lock().unwrap_or_else(|e| e.into_inner());
        state.closed = true;
        state.clear();
    }
    if root.active.swap(false, Ordering::AcqRel) {
        let provider = root.to_interface::<IRawElementProviderSimple>();
        // SAFETY: WM_DESTROY or the pump guard is detaching this HWND. Clear
        // its UIA association and disconnect just this provider, outside locks.
        unsafe {
            let _ = UiaReturnRawElementProvider(
                hwnd,
                WPARAM(0),
                LPARAM(0),
                None::<&IRawElementProviderSimple>,
            );
            let _ = UiaDisconnectProvider(&provider);
        }
    }
}

fn notify(root: &ComObject<Root>, old: &Frame, new: &Frame) {
    // SAFETY: This query has no arguments and does not retain app state.
    if !unsafe { UiaClientsAreListening() }.as_bool() {
        return;
    }
    let parent = root.to_interface::<IRawElementProviderSimple>();
    if old
        .nodes
        .iter()
        .map(|n| n.key)
        .ne(new.nodes.iter().map(|n| n.key))
    {
        // SAFETY: ChildrenInvalidated takes no runtime ID. The provider is
        // held locally. All notifications here run after releasing the mutex.
        unsafe {
            let _ = UiaRaiseStructureChangedEvent(
                &parent,
                StructureChangeType_ChildrenInvalidated,
                std::ptr::null_mut(),
                0,
            );
        }
    }
    if new.focused && (!old.focused || new.focus() != old.focus()) {
        let target = new
            .focus()
            .map(|key| provider::simple(root, key))
            .unwrap_or(parent);
        // SAFETY: The target COM reference lives through the call.
        unsafe {
            let _ = UiaRaiseAutomationEvent(&target, UIA_AutomationFocusChangedEventId);
        }
    }
    let mut remaining = 16;
    for node in &new.nodes {
        let now = &node.control;
        let prior = old
            .nodes
            .get(node.key.slot)
            .filter(|old| old.key == node.key)
            .map(|n| &n.control);
        if now.role == Role::Status
            && prior.is_none_or(|last| now.name != last.name || now.value != last.value)
        {
            let target = provider::simple(root, node.key);
            // SAFETY: The target COM reference lives through the call.
            unsafe {
                let _ = UiaRaiseAutomationEvent(&target, UIA_LiveRegionChangedEventId);
            }
        } else if let Some(last) = prior {
            let change = match (last.checked, now.checked, last.range, now.range) {
                (Some(a), Some(b), _, _) if a != b && node.selectable() => (
                    UIA_SelectionItemIsSelectedPropertyId,
                    VARIANT::from(a),
                    VARIANT::from(b),
                ),
                (Some(a), Some(b), _, _) if a != b => (
                    UIA_ToggleToggleStatePropertyId,
                    VARIANT::from(i32::from(a)),
                    VARIANT::from(i32::from(b)),
                ),
                (_, _, Some(a), Some(b)) if a.3 != b.3 => (
                    UIA_RangeValueValuePropertyId,
                    VARIANT::from(a.3),
                    VARIANT::from(b.3),
                ),
                _ if last.disabled != now.disabled => (
                    UIA_IsEnabledPropertyId,
                    VARIANT::from(!last.disabled),
                    VARIANT::from(!now.disabled),
                ),
                _ if last.value != now.value => (
                    UIA_ValueValuePropertyId,
                    VARIANT::from(last.value.as_deref().unwrap_or_default()),
                    VARIANT::from(now.value.as_deref().unwrap_or_default()),
                ),
                _ => continue,
            };
            let target = provider::simple(root, node.key);
            // SAFETY: The target and both local variants span the call.
            unsafe {
                let _ =
                    UiaRaiseAutomationPropertyChangedEvent(&target, change.0, &change.1, &change.2);
            }
        } else {
            continue;
        }
        remaining -= 1;
        if remaining == 0 {
            break;
        }
    }
}

#[test]
fn disconnecting_one_display_cannot_close_another_or_its_replacement() {
    // Inactive roots do not post to, inspect or call functions on these handles.
    let first = HWND(std::ptr::without_provenance_mut(1));
    let second = HWND(std::ptr::without_provenance_mut(2));
    let a = Bridge::new(first);
    let b = Bridge::new(second);
    assert!(owns(first) && owns(second) && !owns(HWND::default()));
    close(first);
    assert!(!owns(first) && owns(second));
    assert!(a.root.lock().is_err());
    assert!(b.root.lock().is_ok());
    let replacement = Bridge::new(first);
    drop(a);
    assert!(owns(first));
    assert!(replacement.root.lock().is_ok());
    drop(replacement);
    assert!(b.root.lock().is_ok());
    drop(b);
    assert!(HOSTS.with_borrow(Vec::is_empty));
}
