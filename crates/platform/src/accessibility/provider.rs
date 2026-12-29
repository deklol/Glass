//! Screen-space UI Automation fragments. The HWND owns a single root. Child
//! provider objects hold a key and the root, never a pointer to a live control.
#![allow(non_upper_case_globals)] // Match Windows SDK identifiers as patterns.

use super::{
    Root, Root_Impl,
    tree::{Key, Node, unsupported},
};
use glass_ui::view::{AccessAction, Role};
use std::ptr;
use windows::{
    Win32::{
        Foundation::{E_INVALIDARG, E_OUTOFMEMORY},
        System::{
            Com::SAFEARRAY,
            Ole::{SafeArrayCreateVector, SafeArrayDestroy, SafeArrayPutElement},
            Variant::{VARIANT, VT_I4},
        },
        UI::Accessibility::*,
    },
    core::{BOOL, BSTR, ComObject, Error, IUnknown, IUnknownImpl, PCWSTR, Result, implement},
};

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IInvokeProvider,
    IToggleProvider,
    IRangeValueProvider,
    IValueProvider,
    ISelectionItemProvider
)]
struct Control {
    root: ComObject<Root>,
    key: Key,
}

fn child(root: &ComObject<Root>, key: Key) -> ComObject<Control> {
    ComObject::new(Control {
        root: root.clone(),
        key,
    })
}

pub(super) fn simple(root: &ComObject<Root>, key: Key) -> IRawElementProviderSimple {
    child(root, key).to_interface()
}

// windows-core uses Error::empty (HRESULT 0) for an absent COM interface.
// Never construct a Rust interface from a null pointer.
fn absent<T>() -> Result<T> {
    Err(Error::empty())
}

impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        absent()
    }

    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let frame = self.frame()?;
        Ok(match id {
            UIA_NamePropertyId => "Glass".into(),
            UIA_ControlTypePropertyId => UIA_PaneControlTypeId.0.into(),
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => true.into(),
            UIA_HasKeyboardFocusPropertyId => (frame.focused && frame.focus().is_none()).into(),
            UIA_IsOffscreenPropertyId => (frame.bounds.width <= 0.).into(),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        self.frame()?;
        // SAFETY: The provider has a live HWND association. No lock spans
        // this call and UIA validates the handle when acquiring the host.
        unsafe { UiaHostProviderFromHwnd(self.hwnd()) }
    }
}

impl IRawElementProviderFragment_Impl for Root_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let frame = self.frame()?;
        let target = match direction {
            NavigateDirection_FirstChild => frame.children(None).next(),
            NavigateDirection_LastChild => frame.children(None).next_back(),
            _ => None,
        };
        let node = target.ok_or_else(Error::empty)?;
        Ok(child(&self.to_object(), node.key).to_interface())
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(ptr::null_mut())
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(self.frame()?.bounds)
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(ptr::null_mut())
    }
    fn SetFocus(&self) -> Result<()> {
        // The HWND host owns native focus.
        self.frame().map(|_| ())
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        self.frame()?;
        Ok(self.to_interface())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let frame = self.frame()?;
        let r = frame.bounds;
        if !(x >= r.left && x < r.left + r.width && y >= r.top && y < r.top + r.height) {
            return absent();
        }
        if let Some(key) = frame.at(x, y) {
            return Ok(child(&self.to_object(), key).to_interface());
        }
        Ok(self.to_interface())
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let frame = self.frame()?;
        if !frame.focused {
            return absent();
        }
        if let Some(key) = frame.focus() {
            return Ok(child(&self.to_object(), key).to_interface());
        }
        Ok(self.to_interface())
    }
}

fn control_type(role: Role) -> UIA_CONTROLTYPE_ID {
    match role {
        Role::Button => UIA_ButtonControlTypeId,
        Role::Toggle => UIA_CheckBoxControlTypeId,
        Role::Slider => UIA_SliderControlTypeId,
        Role::Edit => UIA_EditControlTypeId,
        Role::Menu => UIA_MenuControlTypeId,
        Role::MenuItem => UIA_MenuItemControlTypeId,
        Role::Toolbar => UIA_ToolBarControlTypeId,
        Role::Dialog => UIA_WindowControlTypeId,
        Role::Status => UIA_StatusBarControlTypeId,
        Role::Tab => UIA_TabItemControlTypeId,
        Role::ListItem => UIA_ListItemControlTypeId,
        Role::Text => UIA_TextControlTypeId,
    }
}

fn large_change((min, max, step, _): (f64, f64, f64, f64)) -> f64 {
    (step * 10.).min(max - min)
}

fn property(node: &Node, id: UIA_PROPERTY_ID) -> VARIANT {
    let c = &node.control;
    match id {
        UIA_ControlTypePropertyId => control_type(c.role).0.into(),
        UIA_NamePropertyId => c.name.as_str().into(),
        UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => true.into(),
        UIA_IsEnabledPropertyId => (!c.disabled).into(),
        UIA_IsKeyboardFocusablePropertyId => (node.actionable() && !c.disabled).into(),
        UIA_HasKeyboardFocusPropertyId => c.focused.into(),
        UIA_IsOffscreenPropertyId => false.into(),
        UIA_IsDialogPropertyId => (c.role == Role::Dialog).into(),
        UIA_LiveSettingPropertyId if c.role == Role::Status => Polite.0.into(),
        UIA_IsInvokePatternAvailablePropertyId => node.invokes().into(),
        UIA_IsTogglePatternAvailablePropertyId => node.toggles().into(),
        UIA_IsSelectionItemPatternAvailablePropertyId => node.selectable().into(),
        UIA_IsRangeValuePatternAvailablePropertyId => c.range.is_some().into(),
        UIA_IsValuePatternAvailablePropertyId => c.value.is_some().into(),
        UIA_ToggleToggleStatePropertyId if node.toggles() => {
            i32::from(c.checked == Some(true)).into()
        }
        UIA_SelectionItemIsSelectedPropertyId if node.selectable() => {
            (c.checked == Some(true)).into()
        }
        UIA_ValueValuePropertyId => c.value.as_deref().map(VARIANT::from).unwrap_or_default(),
        UIA_ValueIsReadOnlyPropertyId if c.value.is_some() => (!node.editable()).into(),
        _ => match (id, c.range) {
            (UIA_RangeValueIsReadOnlyPropertyId, Some(_)) => {
                (c.disabled || !node.actionable()).into()
            }
            (UIA_RangeValueMinimumPropertyId, Some(r)) => r.0.into(),
            (UIA_RangeValueMaximumPropertyId, Some(r)) => r.1.into(),
            (UIA_RangeValueSmallChangePropertyId, Some(r)) => r.2.into(),
            (UIA_RangeValueLargeChangePropertyId, Some(r)) => large_change(r).into(),
            (UIA_RangeValueValuePropertyId, Some(r)) => r.3.into(),
            _ => VARIANT::default(),
        },
    }
}

impl Control {
    fn read<T>(&self, f: impl FnOnce(&Node) -> T) -> Result<T> {
        let frame = self.root.frame()?;
        Ok(f(frame.get(self.key)?))
    }

    fn range(&self) -> Result<(f64, f64, f64, f64)> {
        self.read(|node| node.control.range)?
            .ok_or_else(unsupported)
    }
}

impl IRawElementProviderSimple_Impl for Control_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, id: UIA_PATTERN_ID) -> Result<IUnknown> {
        self.read(|node| match id {
            UIA_InvokePatternId if node.invokes() => {
                Ok(self.to_interface::<IInvokeProvider>().into())
            }
            UIA_TogglePatternId if node.toggles() => {
                Ok(self.to_interface::<IToggleProvider>().into())
            }
            UIA_SelectionItemPatternId if node.selectable() => {
                Ok(self.to_interface::<ISelectionItemProvider>().into())
            }
            UIA_RangeValuePatternId if node.control.range.is_some() => {
                Ok(self.to_interface::<IRangeValueProvider>().into())
            }
            UIA_ValuePatternId if node.control.value.is_some() => {
                Ok(self.to_interface::<IValueProvider>().into())
            }
            _ => absent(),
        })?
    }

    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        self.read(|node| property(node, id))
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        absent()
    }
}

impl IRawElementProviderFragment_Impl for Control_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let frame = self.root.frame()?;
        let current = frame.get(self.key)?;
        let slot = current.key.slot;
        let target = match direction {
            NavigateDirection_Parent => {
                let Some(parent) = current.parent else {
                    return Ok(self.root.to_interface());
                };
                frame.nodes.get(parent)
            }
            NavigateDirection_FirstChild => frame.children(Some(slot)).next(),
            NavigateDirection_LastChild => frame.children(Some(slot)).next_back(),
            NavigateDirection_NextSibling => {
                frame.children(current.parent).find(|n| n.key.slot > slot)
            }
            NavigateDirection_PreviousSibling => {
                frame.children(current.parent).rfind(|n| n.key.slot < slot)
            }
            _ => None,
        }
        .ok_or_else(Error::empty)?;
        Ok(child(&self.root, target.key).to_interface())
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let serial = self.read(|node| node.key.serial)?;
        let values = [
            UiaAppendRuntimeId as i32,
            serial as i32,
            (serial >> 32) as i32,
        ];
        // SAFETY: Create a rank-one three-element VT_I4 vector. Each write
        // borrows a valid index and i32. UIA owns it on successful return.
        unsafe {
            let array = SafeArrayCreateVector(VT_I4, 0, values.len() as u32);
            if array.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            for (i, value) in values.iter().enumerate() {
                if let Err(error) =
                    SafeArrayPutElement(array, &(i as i32), ptr::from_ref(value).cast())
                {
                    let _ = SafeArrayDestroy(array);
                    return Err(error);
                }
            }
            Ok(array)
        }
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        self.read(|node| node.bounds)
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(ptr::null_mut())
    }
    fn SetFocus(&self) -> Result<()> {
        self.root.enqueue(self.key, AccessAction::Focus)
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        self.read(|_| self.root.to_interface())
    }
}

impl IInvokeProvider_Impl for Control_Impl {
    fn Invoke(&self) -> Result<()> {
        if !self.read(Node::invokes)? {
            return Err(unsupported());
        }
        self.root.enqueue(self.key, AccessAction::Invoke)
    }
}

impl IToggleProvider_Impl for Control_Impl {
    fn Toggle(&self) -> Result<()> {
        if !self.read(Node::toggles)? {
            return Err(unsupported());
        }
        self.root.enqueue(self.key, AccessAction::Invoke)
    }

    fn ToggleState(&self) -> Result<ToggleState> {
        self.read(|node| {
            if !node.toggles() {
                return Err(unsupported());
            }
            Ok(if node.control.checked == Some(true) {
                ToggleState_On
            } else {
                ToggleState_Off
            })
        })?
    }
}

impl ISelectionItemProvider_Impl for Control_Impl {
    fn Select(&self) -> Result<()> {
        if self.IsSelected()?.as_bool() {
            return Ok(());
        }
        self.root.enqueue(self.key, AccessAction::Invoke)
    }

    fn AddToSelection(&self) -> Result<()> {
        self.Select()
    }
    fn RemoveFromSelection(&self) -> Result<()> {
        Err(unsupported())
    }

    fn IsSelected(&self) -> Result<BOOL> {
        self.read(|node| {
            if !node.selectable() {
                return Err(unsupported());
            }
            Ok((node.control.checked == Some(true)).into())
        })?
    }

    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        absent()
    }
}

impl IRangeValueProvider_Impl for Control_Impl {
    fn SetValue(&self, value: f64) -> Result<()> {
        self.root.enqueue(self.key, AccessAction::SetValue(value))
    }

    fn Value(&self) -> Result<f64> {
        Ok(self.range()?.3)
    }
    fn Minimum(&self) -> Result<f64> {
        Ok(self.range()?.0)
    }
    fn Maximum(&self) -> Result<f64> {
        Ok(self.range()?.1)
    }
    fn SmallChange(&self) -> Result<f64> {
        Ok(self.range()?.2)
    }
    fn LargeChange(&self) -> Result<f64> {
        Ok(large_change(self.range()?))
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        self.read(|node| {
            (node.control.disabled || !node.actionable() || node.control.range.is_none()).into()
        })
    }
}

impl IValueProvider_Impl for Control_Impl {
    fn SetValue(&self, value: &PCWSTR) -> Result<()> {
        if !self.read(Node::editable)? {
            return Err(unsupported());
        }
        if value.is_null() {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: UIA supplies a valid NUL-terminated UTF-16 string for this
        // call. Stop at the terminator or the single-line input bound.
        let text = unsafe {
            let units = (0..=4096)
                .find(|&i| *value.0.add(i) == 0)
                .ok_or(E_INVALIDARG)?;
            String::from_utf16(std::slice::from_raw_parts(value.0, units))
                .map_err(|_| E_INVALIDARG)?
        };
        self.root.enqueue(self.key, AccessAction::SetText(text))
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        self.read(|node| (!node.editable()).into())
    }
    fn Value(&self) -> Result<BSTR> {
        self.read(|node| {
            node.control
                .value
                .as_deref()
                .map(BSTR::from)
                .ok_or_else(unsupported)
        })?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accessibility::tree::Frame;
    use glass_ui::view::{Accessible, Hit, Rect, View};

    #[test]
    fn toolbar_navigation_stays_with_siblings_and_fields_require_focus() {
        let mut view = View::new(320., 180., (-1., -1.), false);
        let toolbar = Accessible {
            hit: Hit {
                action: String::new(),
                rect: Rect::new(0., 0., 300., 48.),
            },
            name: "Taskbar".into(),
            role: Role::Toolbar,
            focused: false,
            disabled: false,
            checked: None,
            value: None,
            range: None,
        };
        let mut edit = toolbar.clone();
        edit.hit = Hit {
            action: "query".into(),
            rect: Rect::new(8., 8., 80., 32.),
        };
        edit.role = Role::Edit;
        edit.name = "Search".into();
        edit.value = Some("Test".into());
        let mut other = edit.clone();
        other.hit.rect.x = 96.;
        other.hit.action = "go".into();
        other.role = Role::Button;
        other.value = None;
        view.accessible = vec![toolbar, edit, other];
        let root = ComObject::new(Root {
            handle: 0,
            active: Default::default(),
            refresh: Default::default(),
            state: Default::default(),
        });
        root.lock()
            .unwrap()
            .install(Frame::capture(&view, (0, 0), 1., true));
        let frame = root.frame().unwrap();
        let group = child(&root, frame.nodes[0].key);
        let field = child(&root, frame.nodes[1].key);
        let bounds = |node: IRawElementProviderFragment| {
            // SAFETY: Each fragment belongs to the in-memory root retained for this test.
            unsafe { node.BoundingRectangle().unwrap() }
        };
        assert!(group.Navigate(NavigateDirection_NextSibling).is_err());
        assert_eq!(
            bounds(group.Navigate(NavigateDirection_FirstChild).unwrap()).left,
            8.
        );
        assert_eq!(
            bounds(field.Navigate(NavigateDirection_Parent).unwrap()).width,
            300.
        );
        assert_eq!(
            bounds(field.Navigate(NavigateDirection_NextSibling).unwrap()).left,
            96.
        );
        assert!(field.Navigate(NavigateDirection_PreviousSibling).is_err());
        assert_eq!(
            field
                .GetPropertyValue(UIA_ValueIsReadOnlyPropertyId)
                .unwrap(),
            VARIANT::from(true)
        );
        view.accessible[1].focused = true;
        root.lock()
            .unwrap()
            .install(Frame::capture(&view, (0, 0), 1., true));
        assert_eq!(
            field
                .GetPropertyValue(UIA_ValueIsReadOnlyPropertyId)
                .unwrap(),
            VARIANT::from(false)
        );
    }

    #[test]
    fn fragment_exposes_only_its_available_patterns_and_rejects_stale_queries() {
        let mut view = View::new(240., 120., (-1., -1.), false);
        view.accessible.push(Accessible {
            hit: Hit {
                action: "toggle:clock".into(),
                rect: Rect::new(4., 8., 32., 20.),
            },
            name: "Clock".into(),
            role: Role::Toggle,
            focused: true,
            disabled: false,
            checked: Some(true),
            value: None,
            range: None,
        });
        let root = ComObject::new(Root {
            handle: 0,
            active: Default::default(),
            refresh: Default::default(),
            state: Default::default(),
        });
        root.lock()
            .unwrap()
            .install(Frame::capture(&view, (0, 0), 1., true));
        let item = child(&root, root.frame().unwrap().focus().unwrap());
        assert!(root.Navigate(NavigateDirection_FirstChild).is_ok());
        assert!(root.GetFocus().is_ok());
        assert_eq!(
            item.Navigate(NavigateDirection_Parent).unwrap(),
            root.to_interface::<IRawElementProviderFragment>()
        );
        assert!(item.Navigate(NavigateDirection_NextSibling).is_err());
        assert!(item.GetPatternProvider(UIA_TogglePatternId).is_ok());
        assert!(item.GetPatternProvider(UIA_RangeValuePatternId).is_err());
        assert_eq!(item.ToggleState().unwrap(), ToggleState_On);
        assert_eq!(
            item.GetPropertyValue(UIA_NamePropertyId).unwrap(),
            VARIANT::from("Clock")
        );
        assert_eq!(
            item.GetPropertyValue(UIA_IsEnabledPropertyId).unwrap(),
            VARIANT::from(true)
        );
        root.lock().unwrap().clear();
        assert_eq!(
            item.BoundingRectangle().unwrap_err().code().0 as u32,
            UIA_E_ELEMENTNOTAVAILABLE
        );
        assert!(item.Toggle().is_err());
    }
}
