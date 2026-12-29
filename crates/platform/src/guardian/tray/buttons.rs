//! Read Explorer's overflow without opening it. Only owned values leave the MTA.
use super::{BRIDGE, Window, taskbars, windows};
use std::{
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::E_FAIL,
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            Ole::{
                SafeArrayDestroy, SafeArrayGetDim, SafeArrayGetElement, SafeArrayGetElemsize,
                SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayGetVartype,
            },
            Variant::{VARIANT, VT_I4},
        },
        UI::{
            Accessibility::{
                CUIAutomation8, IUIAutomation2, IUIAutomationElement, IUIAutomationElement3,
                IUIAutomationElementArray, IUIAutomationInvokePattern, TreeScope_Descendants,
                UIA_AutomationIdPropertyId, UIA_ButtonControlTypeId, UIA_ClassNamePropertyId,
                UIA_ControlTypePropertyId, UIA_InvokePatternId, UIA_IsEnabledPropertyId,
                UIA_NamePropertyId, UIA_ProcessIdPropertyId,
            },
            WindowsAndMessaging::{FindWindowExW, IsChild},
        },
    },
    core::{Interface, PCWSTR, Result as WinResult, w},
};

const UNAVAILABLE: &str = "Could not read notification icons. Open Windows tray to see them.";
const ACTION_FAILED: &str = "Could not open that notification icon. Try Open Windows tray.";
const MENU_FAILED: &str = "Could not show that icon’s menu. Try Open Windows tray.";
const CLASS: &str = "SystemTray.NormalButton";
const AUTOMATION_ID: &str = "NotifyItemIcon";

#[derive(Clone, PartialEq, Eq)]
struct Identity {
    pid: u32,
    popup: isize,
    bridge: isize,
    runtime: Vec<i32>,
}

pub struct TrayButton {
    pub name: String,
    pub image: Option<Arc<[u8]>>,
    id: Identity,
}

struct Action {
    id: Identity,
    name: String,
    context: bool,
}

type Reply = Result<Option<Vec<TrayButton>>, &'static str>;

struct Worker {
    job: JoinHandle<Reply>,
    action: bool,
    wants_list: bool,
}

#[derive(Default)]
pub struct TrayButtons {
    items: Vec<TrayButton>,
    worker: Option<Worker>,
}

impl TrayButtons {
    #[cfg(feature = "offscreen-fixtures")]
    pub fn fixture() -> Self {
        let items = (1..=12)
            .map(|i| TrayButton {
                name: format!("Icon {i}"),
                image: None,
                id: Identity {
                    pid: 0,
                    popup: 0,
                    bridge: 0,
                    runtime: vec![i],
                },
            })
            .collect();
        Self {
            items,
            worker: None,
        }
    }

    pub fn items(&self) -> &[TrayButton] {
        &self.items
    }

    pub fn pending(&self) -> bool {
        self.worker.is_some()
    }

    pub fn refresh(&mut self) -> bool {
        if let Some(worker) = &mut self.worker {
            worker.wants_list = true;
            return true;
        }
        self.start(None)
    }

    pub fn invoke(&mut self, index: usize, context: bool) -> bool {
        let Some(button) = self.items.get(index) else {
            return false;
        };
        !self.pending()
            && self.start(Some(Action {
                id: button.id.clone(),
                name: button.name.clone(),
                context,
            }))
    }

    fn start(&mut self, request: Option<Action>) -> bool {
        let action = request.is_some();
        self.worker = thread::Builder::new()
            .name("Glass notification icons".into())
            .spawn(move || run(request.as_ref()))
            .ok()
            .map(|job| Worker {
                job,
                action,
                wants_list: !action,
            });
        self.pending()
    }

    pub fn clear(&mut self) {
        self.items.clear();
        if let Some(worker) = &mut self.worker {
            worker.wants_list = false;
        }
    }

    pub fn poll(&mut self) -> Option<Result<(), &'static str>> {
        let worker = self.worker.take_if(|w| w.job.is_finished())?;
        let reply = worker.job.join().unwrap_or(Err(UNAVAILABLE));
        if worker.action {
            // A reopen during an invocation requests one fresh list after it.
            if worker.wants_list && !self.refresh() {
                return Some(Err(UNAVAILABLE));
            }
        } else {
            if !worker.wants_list {
                return None;
            }
            self.items.clear();
        }
        Some(reply.map(|items| {
            if let Some(items) = items {
                self.items = items;
            }
        }))
    }
}

fn run(action: Option<&Action>) -> Reply {
    let error = match action {
        Some(a) if a.context => MENU_FAILED,
        Some(_) => ACTION_FAILED,
        None => UNAVAILABLE,
    };
    // SAFETY: This dedicated worker owns its MTA. visit drops every UIA
    // reference before uninitialization, including on provider errors.
    let mut result = unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return Err(error);
        }
        let result = visit(action);
        CoUninitialize();
        result.map_err(|_| error)?
    };
    if let Some(items) = &mut result {
        super::artwork::assign(items);
    }
    Ok(result)
}

fn runtime_id(element: &IUIAutomationElement) -> WinResult<Vec<i32>> {
    // SAFETY: UIA transfers a SAFEARRAY to this thread. Bound the rank, type
    // and count before copying into i32 slots, then free it on every path.
    unsafe {
        let array = element.GetRuntimeId()?;
        if array.is_null() {
            return Err(E_FAIL.into());
        }
        let copied = (|| -> WinResult<_> {
            if SafeArrayGetDim(array) != 1
                || SafeArrayGetElemsize(array) != size_of::<i32>() as u32
                || SafeArrayGetVartype(array)? != VT_I4
            {
                return Err(E_FAIL.into());
            }
            let first = SafeArrayGetLBound(array, 1)?;
            let last = SafeArrayGetUBound(array, 1)?;
            if !(0..32).contains(&(i64::from(last) - i64::from(first))) {
                return Err(E_FAIL.into());
            }
            (first..=last)
                .map(|index| {
                    let mut value = 0i32;
                    SafeArrayGetElement(array, &index, (&raw mut value).cast())?;
                    Ok(value)
                })
                .collect()
        })();
        SafeArrayDestroy(array)?;
        copied
    }
}

struct Candidate {
    item: TrayButton,
    enabled: bool,
}

// Retain the provider's order, including disabled entries, until resolution.
// A duplicate runtime ID makes even the enabled entry ambiguous.
fn append_unique(items: &mut Vec<Candidate>, item: TrayButton, enabled: bool) -> WinResult<()> {
    if items
        .iter()
        .any(|other| other.item.id.runtime == item.id.runtime)
    {
        return Err(E_FAIL.into());
    }
    items.push(Candidate { item, enabled });
    Ok(())
}

fn read_buttons(
    ui: &IUIAutomation2,
    popup: Window,
    bridge: Window,
    until: Instant,
) -> WinResult<(IUIAutomationElementArray, Vec<Candidate>)> {
    // SAFETY: Both handles were validated by visit. Cache the properties
    // together to avoid four cross-process round trips per notification.
    unsafe {
        let root = ui.ElementFromHandle(bridge.hwnd)?;
        if root.CurrentProcessId()? as u32 != bridge.pid {
            return Err(E_FAIL.into());
        }
        let id =
            ui.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(AUTOMATION_ID))?;
        let class = ui.CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from(CLASS))?;
        let cache = ui.CreateCacheRequest()?;
        for property in [
            UIA_ProcessIdPropertyId,
            UIA_ControlTypePropertyId,
            UIA_IsEnabledPropertyId,
            UIA_NamePropertyId,
        ] {
            cache.AddProperty(property)?;
        }
        let matches = root.FindAllBuildCache(
            TreeScope_Descendants,
            &ui.CreateAndCondition(&id, &class)?,
            &cache,
        )?;
        let count = matches.Length()?;
        if !(0..=256).contains(&count) {
            return Err(E_FAIL.into());
        }
        let mut items = Vec::with_capacity(count as usize);

        for index in 0..count {
            let button = matches.GetElement(index)?;
            if Instant::now() >= until
                || button.CachedProcessId()? as u32 != bridge.pid
                || button.CachedControlType()? != UIA_ButtonControlTypeId
            {
                return Err(E_FAIL.into());
            }
            let name = button.CachedName()?;
            if name.len() > 2048 {
                return Err(E_FAIL.into());
            }
            let item = TrayButton {
                name: name.to_string(),
                image: None,
                id: Identity {
                    pid: bridge.pid,
                    popup: popup.hwnd.0 as isize,
                    bridge: bridge.hwnd.0 as isize,
                    runtime: runtime_id(&button)?,
                },
            };
            append_unique(&mut items, item, button.CachedIsEnabled()?.as_bool())?;
        }

        Ok((matches, items))
    }
}

fn visit(action: Option<&Action>) -> WinResult<Option<Vec<TrayButton>>> {
    let Some(&bar) = taskbars().first() else {
        return Err(E_FAIL.into());
    };
    let popups = windows(w!("TopLevelWindowForOverflowXamlIsland"), bar.pid);
    let &[popup] = popups.as_slice() else {
        return Err(E_FAIL.into());
    };
    let until = Instant::now() + Duration::from_secs(3);
    // SAFETY: Borrow only Explorer's own overflow and child HWND. All COM
    // references are confined to this MTA and drop before returning.
    unsafe {
        let bridge = Window {
            hwnd: FindWindowExW(Some(popup.hwnd), None, BRIDGE, PCWSTR::null())?,
            pid: bar.pid,
            class: BRIDGE,
        };
        let current = || {
            bar.current()
                && popup.current()
                && bridge.current()
                && IsChild(popup.hwnd, bridge.hwnd).as_bool()
                && Instant::now() < until
        };
        if !current() {
            return Err(E_FAIL.into());
        }
        let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        ui.SetConnectionTimeout(1000)?;
        ui.SetTransactionTimeout(1000)?;
        let (matches, items) = read_buttons(&ui, popup, bridge, until)?;
        if !current() {
            return Err(E_FAIL.into());
        }
        let Some(action) = action else {
            let enabled = items
                .into_iter()
                .filter_map(|entry| entry.enabled.then_some(entry.item));
            return Ok(Some(enabled.collect()));
        };
        let Some(index) = items
            .iter()
            .position(|entry| entry.enabled && action.matches(&entry.item))
        else {
            return Err(E_FAIL.into());
        };
        let button = matches.GetElement(index as i32)?;
        if button.CurrentControlType()? != UIA_ButtonControlTypeId
            || button.CurrentClassName()? != CLASS
            || button.CurrentAutomationId()? != AUTOMATION_ID
            || button.CurrentProcessId()? as u32 != bar.pid
            || !button.CurrentIsEnabled()?.as_bool()
            || button.CurrentName()? != action.name.as_str()
            || runtime_id(&button)? != action.id.runtime
            || !current()
        {
            return Err(E_FAIL.into());
        }
        if action.context {
            button.cast::<IUIAutomationElement3>()?.ShowContextMenu()?;
        } else {
            button
                .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?
                .Invoke()?;
        }
        Ok(None)
    }
}

impl Action {
    fn matches(&self, item: &TrayButton) -> bool {
        self.id == item.id && self.name == item.name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button() -> TrayButton {
        TrayButton {
            name: "Example".to_owned(),
            image: None,
            id: Identity {
                pid: 1,
                popup: 2,
                bridge: 3,
                runtime: vec![4, 5, 6, 7],
            },
        }
    }

    #[test]
    fn stale_identity_and_reused_names_are_rejected() {
        let mut item = button();
        let action = Action {
            id: item.id.clone(),
            name: item.name.clone(),
            context: false,
        };
        assert!(action.matches(&item));
        item.id.runtime[3] += 1;
        assert!(!action.matches(&item));
        item = button();
        item.id.pid += 1;
        assert!(!action.matches(&item));
        item = button();
        item.id.bridge += 1;
        assert!(!action.matches(&item));
        item = button();
        item.name.push('2');
        assert!(!action.matches(&item));
    }

    #[test]
    fn disabled_duplicate_is_ambiguous_but_identical_names_are_valid() {
        let mut items = Vec::new();
        append_unique(&mut items, button(), false).unwrap();
        let mut same_id = button();
        same_id.name.push('2');
        assert!(append_unique(&mut items, same_id, true).is_err());
        let mut same_name = button();
        same_name.id.runtime[0] += 1;
        append_unique(&mut items, same_name, true).unwrap();
        assert_eq!(items.len(), 2);
    }

    fn pending(action: bool, result: Reply) -> TrayButtons {
        TrayButtons {
            items: vec![button()],
            worker: Some(Worker {
                job: thread::spawn(move || result),
                action,
                wants_list: !action,
            }),
        }
    }

    fn finish(tray: &mut TrayButtons) -> Option<Result<(), &'static str>> {
        let until = Instant::now() + Duration::from_secs(8);
        while tray.pending() {
            assert!(Instant::now() < until);
            if let Some(result) = tray.poll() {
                return Some(result);
            }
            thread::sleep(Duration::from_millis(2));
        }
        None
    }

    #[test]
    fn dismissal_blocks_stale_reads_but_preserves_action_results() {
        let mut tray = pending(false, Ok(Some(vec![button()])));
        assert!(!tray.invoke(0, false));
        tray.clear();
        assert_eq!(finish(&mut tray), None);
        assert!(tray.items().is_empty());
        assert!(!tray.invoke(0, true));

        let mut tray = pending(true, Err(MENU_FAILED));
        tray.clear();
        assert_eq!(finish(&mut tray), Some(Err(MENU_FAILED)));
        assert!(tray.items().is_empty());
    }

    #[test]
    fn empty_and_failed_refreshes_remove_old_buttons() {
        let mut tray = pending(false, Ok(Some(Vec::new())));
        assert_eq!(finish(&mut tray), Some(Ok(())));
        assert!(tray.items().is_empty());
        let mut tray = pending(false, Err(UNAVAILABLE));
        assert_eq!(finish(&mut tray), Some(Err(UNAVAILABLE)));
        assert!(tray.items().is_empty());
    }

    #[test]
    #[ignore = "Read the signed-in user's Explorer notification icons without invoking them"]
    fn trial_real_notification_buttons() {
        let mut tray = TrayButtons::default();
        assert!(tray.refresh());
        assert_eq!(finish(&mut tray), Some(Ok(())));
        let items = tray.items();
        let with_artwork = items.iter().filter(|item| item.image.is_some()).count();
        println!("{} buttons, {with_artwork} with artwork", items.len());
    }
}
