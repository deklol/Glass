//! Immutable frame data is the only bridge between a UIA query and the app.
//! A fragment identifies a specific control, never just its list position.
use glass_ui::view::{AccessAction, Accessible, Hit, Role, View};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};
use windows::{
    Win32::{Foundation::E_INVALIDARG, UI::Accessibility::*},
    core::{Error, HRESULT, Result},
};

const MAX_CONTROLS: usize = 512;
const MAX_PENDING: usize = 32;
const MAX_AGE: Duration = Duration::from_secs(2);

pub(super) fn unavailable() -> Error {
    HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32).into()
}

pub(super) fn unsupported() -> Error {
    HRESULT(UIA_E_INVALIDOPERATION as i32).into()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Key {
    pub slot: usize,
    pub serial: u64,
}

pub(super) struct Node {
    pub key: Key,
    pub control: Accessible,
    pub bounds: UiaRect,
    pub parent: Option<usize>,
}

impl Node {
    pub fn actionable(&self) -> bool {
        !self.control.hit.action.is_empty()
    }

    pub fn editable(&self) -> bool {
        self.control.role == Role::Edit
            && self.actionable()
            && !self.control.disabled
            && self.control.focused
            && self.control.value.is_some()
    }

    fn container(&self) -> bool {
        matches!(self.control.role, Role::Menu | Role::Dialog | Role::Toolbar)
    }

    fn contains(&self, x: f64, y: f64) -> bool {
        let r = self.bounds;
        x >= r.left && x < r.left + r.width && y >= r.top && y < r.top + r.height
    }

    pub fn selectable(&self) -> bool {
        self.control.checked.is_some() && matches!(self.control.role, Role::Tab | Role::ListItem)
    }

    pub fn toggles(&self) -> bool {
        self.control.checked.is_some() && !self.selectable()
    }

    pub fn invokes(&self) -> bool {
        self.actionable()
            && matches!(
                self.control.role,
                Role::Button | Role::MenuItem | Role::ListItem | Role::Tab | Role::Edit
            )
    }

    fn validate(&self, action: AccessAction) -> Result<AccessAction> {
        if self.control.disabled {
            return Err(HRESULT(UIA_E_ELEMENTNOTENABLED as i32).into());
        }
        if !self.actionable() {
            return Err(unsupported());
        }
        match action {
            AccessAction::Focus => Ok(action),
            AccessAction::SetText(ref value) if self.editable() => {
                if value.len() > 4096 || value.chars().any(char::is_control) {
                    return Err(E_INVALIDARG.into());
                }
                Ok(action)
            }
            AccessAction::Invoke if self.invokes() || self.toggles() => Ok(action),
            AccessAction::SetValue(value) => {
                let (min, max, step, _) = self.control.range.ok_or_else(unsupported)?;
                if !value.is_finite() || !(min..=max).contains(&value) {
                    return Err(E_INVALIDARG.into());
                }
                let snapped = min + ((value - min) / step).round() * step;
                if !snapped.is_finite() {
                    return Err(E_INVALIDARG.into());
                }
                Ok(AccessAction::SetValue(snapped.clamp(min, max)))
            }
            _ => Err(unsupported()),
        }
    }
}

#[derive(Default)]
pub(super) struct Frame {
    pub bounds: UiaRect,
    pub nodes: Vec<Node>,
    pub focused: bool,
}

fn bounded(text: &str) -> String {
    text.chars().filter(|&c| c != '\0').take(512).collect()
}

impl Frame {
    pub fn capture(view: &View, origin: (i32, i32), scale: f32, focused: bool) -> Self {
        let scale = f64::from(scale);
        let bounds = UiaRect {
            left: f64::from(origin.0),
            top: f64::from(origin.1),
            width: f64::from(view.width) * scale,
            height: f64::from(view.height) * scale,
        };
        let mut nodes = Vec::with_capacity(view.accessible.len().min(MAX_CONTROLS));
        let overflow_focus = view
            .accessible
            .iter()
            .skip(MAX_CONTROLS)
            .find(|item| item.focused);
        let keep = MAX_CONTROLS - usize::from(overflow_focus.is_some());
        for item in view.accessible.iter().take(keep).chain(overflow_focus) {
            let r = item.hit.rect;
            if item.hit.action.len() > 1024
                || ![r.x, r.y, r.width, r.height]
                    .into_iter()
                    .all(f32::is_finite)
                || r.width <= 0.
                || r.height <= 0.
            {
                continue;
            }
            let rect = UiaRect {
                left: bounds.left + f64::from(r.x) * scale,
                top: bounds.top + f64::from(r.y) * scale,
                width: f64::from(r.width) * scale,
                height: f64::from(r.height) * scale,
            };
            let range = item.range.filter(|&(min, max, step, value)| {
                [min, max, step, value].into_iter().all(f64::is_finite)
                    && min < max
                    && step > 0.
                    && (min..=max).contains(&value)
            });
            nodes.push(Node {
                key: Key {
                    slot: nodes.len(),
                    serial: 0,
                },
                bounds: rect,
                parent: None,
                control: Accessible {
                    name: bounded(&item.name),
                    value: item
                        .value
                        .as_ref()
                        .filter(|s| s.len() <= 4096 && !s.contains('\0'))
                        .cloned(),
                    hit: item.hit.clone(),
                    role: item.role,
                    focused: focused && item.focused,
                    disabled: item.disabled,
                    checked: item.checked,
                    range,
                },
            });
        }
        // Disabled controls are described before the frame's layers. Resolve
        // their parent after capture, using the same visible geometry as UIA.
        let groups: Vec<_> = nodes
            .iter()
            .filter(|n| n.container())
            .map(|n| n.key.slot)
            .collect();
        for i in 0..nodes.len() {
            let item = &nodes[i];
            if item.container() || item.control.role == Role::Status {
                continue;
            }
            let r = item.bounds;
            nodes[i].parent = groups.iter().copied().rev().find(|&group| {
                nodes[group].contains(r.left + r.width * 0.5, r.top + r.height * 0.5)
            });
        }
        Self {
            bounds,
            nodes,
            focused,
        }
    }

    pub fn get(&self, key: Key) -> Result<&Node> {
        self.nodes
            .get(key.slot)
            .filter(|n| n.key == key)
            .ok_or_else(unavailable)
    }

    pub fn focus(&self) -> Option<Key> {
        self.nodes.iter().find(|n| n.control.focused).map(|n| n.key)
    }

    pub fn at(&self, x: f64, y: f64) -> Option<Key> {
        let mut hits = self.nodes.iter().rev().filter(|n| n.contains(x, y));
        hits.clone()
            .find(|n| !n.container())
            .or_else(|| hits.next())
            .map(|n| n.key)
    }

    pub fn children(&self, parent: Option<usize>) -> impl DoubleEndedIterator<Item = &Node> {
        self.nodes
            .iter()
            .filter(move |child| child.parent == parent)
    }
}

struct Request {
    key: Key,
    hit: Hit,
    checked: Option<bool>,
    action: AccessAction,
    previous_text: Option<String>,
    at: Instant,
}

#[derive(Default)]
pub(super) struct State {
    pub frame: Arc<Frame>,
    pub closed: bool,
    serial: u64,
    pending: VecDeque<Request>,
}

impl State {
    pub fn install(&mut self, mut next: Frame) -> Arc<Frame> {
        for slot in 0..next.nodes.len() {
            let node = &next.nodes[slot];
            let control = &node.control;
            let previous = self.frame.nodes.get(node.key.slot).filter(|old| {
                let last = &old.control;
                control.role == last.role
                    && node.parent == old.parent
                    && node.parent.is_none_or(|i| {
                        let a = &self.frame.nodes[i].control;
                        let b = &next.nodes[i].control;
                        a.role == b.role && a.name == b.name
                    })
                    && control.hit.action == last.hit.action
                    && (control.name == last.name || control.role == Role::Status)
            });
            if let Some(old) = previous {
                next.nodes[slot].key = old.key;
            } else {
                self.serial = self.serial.wrapping_add(1);
                next.nodes[slot].key.serial = self.serial;
            }
        }
        std::mem::replace(&mut self.frame, Arc::new(next))
    }

    pub fn clear(&mut self) {
        self.frame = Arc::default();
        self.pending.clear();
    }

    pub fn enqueue(&mut self, key: Key, action: AccessAction, now: Instant) -> Result<()> {
        let node = self.frame.get(key)?;
        let action = node.validate(action)?;
        if self.pending.len() >= MAX_PENDING {
            return Err(HRESULT(UIA_E_TIMEOUT as i32).into());
        }
        self.pending.push_back(Request {
            key,
            previous_text: if matches!(action, AccessAction::SetText(_)) {
                node.control.value.clone()
            } else {
                None
            },
            action,
            at: now,
            hit: node.control.hit.clone(),
            checked: node.control.checked,
        });
        Ok(())
    }

    pub fn pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn undo_enqueue(&mut self) {
        self.pending.pop_back();
    }

    pub fn take(&mut self, now: Instant) -> Option<(Hit, AccessAction)> {
        while let Some(request) = self.pending.pop_front() {
            if now.saturating_duration_since(request.at) > MAX_AGE {
                continue;
            }
            if let Ok(node) = self.frame.get(request.key)
                && node.control.hit == request.hit
                && node.control.checked == request.checked
                && (request.previous_text.is_none() || request.previous_text == node.control.value)
                && let Ok(action) = node.validate(request.action)
            {
                return Some((request.hit, action));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::view::Rect;

    fn frame(action: &str) -> Frame {
        let mut view = View::new(400., 200., (-1., -1.), false);
        view.accessible.push(Accessible {
            hit: Hit {
                rect: Rect::new(10., 20., 30., 40.),
                action: action.into(),
            },
            name: "Volume".into(),
            role: Role::Slider,
            focused: true,
            disabled: false,
            checked: None,
            value: None,
            range: Some((0., 100., 5., 20.)),
        });
        Frame::capture(&view, (-100, 10), 1.5, true)
    }

    #[test]
    fn container_changes_and_text_edits_invalidate_old_requests() {
        let editor = |panel: &str, value: &str, focused: bool| {
            let mut child = frame("query").nodes.remove(0).control;
            child.value = Some(value.into());
            child.role = Role::Edit;
            child.range = None;
            child.name = "Search".into();
            let mut parent = child.clone();
            parent.hit.action.clear();
            parent.hit.rect = Rect::new(0., 0., 200., 100.);
            parent.focused = false;
            parent.role = Role::Dialog;
            parent.name = panel.into();
            let mut view = View::new(400., 200., (-1., -1.), false);
            view.accessible = vec![parent, child];
            Frame::capture(&view, (0, 0), 1., focused)
        };
        let mut state = State::default();
        state.install(editor("Start", "first", true));
        let now = Instant::now();
        let key = state.frame.focus().unwrap();
        assert_eq!(state.frame.children(None).count(), 1);
        assert_eq!(state.frame.children(Some(0)).next().unwrap().key, key);
        assert_eq!(state.frame.at(25., 30.), Some(key));
        let set = |s: &str| AccessAction::SetText(s.into());
        for input in ["one\ntwo", "\t", "a\0b", &"a".repeat(4097)] {
            assert!(state.enqueue(key, set(input), now).is_err());
        }
        state.enqueue(key, set("Hello 🌏"), now).unwrap();
        assert_eq!(state.take(now).unwrap().1, set("Hello 🌏"));
        state.enqueue(key, set("after"), now).unwrap();
        state.install(editor("Start", "changed", true));
        assert!(state.take(now).is_none());
        state.install(editor("Start", "changed", false));
        assert!(state.enqueue(key, set("after"), now).is_err());
        state.install(editor("Start", "changed", true));
        state.enqueue(key, set("after"), now).unwrap();
        state.install(editor("Other", "changed", true));
        assert!(state.take(now).is_none());
        assert_ne!(state.frame.focus(), Some(key));
    }

    #[test]
    fn the_focused_item_survives_the_control_budget() {
        let mut item = frame("slider").nodes.remove(0).control;
        item.focused = false;
        let mut view = View::new(400., 200., (-1., -1.), false);
        view.accessible = vec![item.clone(); MAX_CONTROLS + 2];
        item.focused = true;
        item.name = "Last row".to_owned();
        view.accessible.push(item);
        let frame = Frame::capture(&view, (0, 0), 1., true);
        assert_eq!(frame.nodes.len(), MAX_CONTROLS);
        assert_eq!(
            frame.get(frame.focus().unwrap()).unwrap().control.name,
            "Last row"
        );
    }

    #[test]
    fn physical_coordinates_and_identity_survive_movement_but_not_replacement() {
        let mut state = State::default();
        state.install(frame("speaker"));
        let key = state.frame.focus().unwrap();
        assert_eq!(state.frame.at(-85., 40.), Some(key));
        assert_eq!(state.frame.at(-40., 40.), None);
        let mut moved = frame("speaker");
        moved.nodes[0].bounds.left += 12.;
        state.install(moved);
        assert!(state.frame.get(key).is_ok());
        state.install(frame("different"));
        assert!(state.frame.get(key).is_err());
        state.install(frame("speaker"));
        assert_ne!(state.frame.focus(), Some(key));
    }

    #[test]
    fn delayed_edits_reject_changed_disabled_minimized_and_expired_targets() {
        let mut state = State::default();
        let now = Instant::now();
        state.install(frame("speaker"));
        let key = state.frame.focus().unwrap();
        state
            .enqueue(key, AccessAction::SetValue(71.), now)
            .unwrap();
        let mut moved = frame("speaker");
        moved.nodes[0].control.hit.rect.x += 1.;
        state.install(moved);
        assert!(state.take(now).is_none());
        state.enqueue(key, AccessAction::Focus, now).unwrap();
        let mut disabled = frame("speaker");
        disabled.nodes[0].control.disabled = true;
        state.install(disabled);
        assert!(state.take(now).is_none());
        assert!(state.enqueue(key, AccessAction::Focus, now).is_err());
        state.install(frame("speaker"));
        state.enqueue(key, AccessAction::Focus, now).unwrap();
        assert!(
            state
                .take(now + MAX_AGE + Duration::from_millis(1))
                .is_none()
        );
        state.enqueue(key, AccessAction::Focus, now).unwrap();
        state.clear();
        state.install(frame("speaker"));
        assert!(!state.pending());
        assert!(state.frame.get(key).is_err());
    }

    #[test]
    fn range_validation_and_backpressure_apply_before_dispatch() {
        let mut state = State::default();
        state.install(frame("speaker"));
        let key = state.frame.focus().unwrap();
        let now = Instant::now();
        for value in [-1., 101., f64::NAN, f64::INFINITY] {
            assert!(
                state
                    .enqueue(key, AccessAction::SetValue(value), now)
                    .is_err()
            );
        }
        for _ in 0..MAX_PENDING {
            state
                .enqueue(key, AccessAction::SetValue(53.), now)
                .unwrap();
        }
        assert!(state.enqueue(key, AccessAction::Focus, now).is_err());
        assert_eq!(state.take(now).unwrap().1, AccessAction::SetValue(55.));
    }
}
