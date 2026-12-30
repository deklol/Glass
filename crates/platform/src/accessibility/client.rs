//! Bounded, worker-only reads of accessibility controls owned by other apps.
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UI::Accessibility::{CUIAutomation8, IUIAutomation2},
    },
    core::Result,
};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: Constructed only after successful initialization on this worker.
        unsafe { CoUninitialize() }
    }
}

pub(crate) fn with_client<T: Send>(
    timeout_ms: u32,
    action: impl FnOnce(&IUIAutomation2) -> Result<T>,
) -> Result<T> {
    // SAFETY: The caller runs on a background worker. Release the client
    // and all borrowed automation elements before balancing COM.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _guard = Apartment;
        let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        ui.SetConnectionTimeout(timeout_ms)?;
        ui.SetTransactionTimeout(timeout_ms)?;
        action(&ui)
    }
}
