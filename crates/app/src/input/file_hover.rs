//! A drag only brings an existing window forward. The destination application
//! remains the sole recipient of the eventual drop.
use super::{Desktop, Duration, Instant, target};
use glass_platform::sources::Window;

const DWELL: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, PartialEq, Eq)]
struct Target {
    id: isize,
    owner: u64,
    preview: bool,
}

#[derive(Default)]
pub(crate) struct FileHover {
    current: Option<Target>,
    deadline: Option<Instant>,
}

impl FileHover {
    fn point(&mut self, target: Option<Target>, now: Instant) {
        if target != self.current {
            self.current = target;
            self.deadline = target.map(|_| now + DWELL);
        }
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

impl Desktop {
    fn file_target(&self) -> Option<Target> {
        if !self.overlay
            || self.hidden
            || self.game
            || self.suspended
            || self.pressed.is_some()
            || !self.panel.is_empty()
            || self.menu.is_some()
            || self.widgets.active()
            || !self.cfg.enabled("fileHover")
        {
            return None;
        }
        let (x, y) = self.pointer;
        let action = &target(&self.actions, x, y)?.action;
        let (kind, arg) = action.split_once(':')?;
        let id = arg.parse().ok()?;
        let preview = match kind {
            "activate" if self.panel_rect("apps")?.contains(x, y) => false,
            "preview" if self.tooltip.is_some() && self.tip_bounds?.contains(x, y) => true,
            _ => return None,
        };
        let window = self.windows.iter().find(|w| w.id == id)?;
        Some(Target {
            id,
            owner: window.preview_identity(),
            preview,
        })
    }

    pub(super) fn file_drag(&mut self, point: Option<(f32, f32)>) -> bool {
        let Some((x, y)) = point else {
            self.file_hover.reset();
            return false;
        };
        if self.pressed.is_some() {
            self.file_hover.reset();
            return false;
        }
        let changed = self.move_pointer(x, y);
        self.file_hover.point(self.file_target(), Instant::now());
        changed
    }

    // Re-hit-test after layout, process or display changes. Never retarget a
    // stationary drag to a window which replaced the original one.
    pub(super) fn advance_file_hover(
        &mut self,
        now: Instant,
        activate: impl FnOnce(&Window) -> bool,
    ) -> bool {
        if self.file_hover.deadline.is_none_or(|due| now < due) {
            return false;
        }
        self.file_hover.deadline = None;
        let Some(hit) = self
            .file_hover
            .current
            .filter(|&t| self.file_target() == Some(t))
        else {
            return false;
        };
        let Some(window) = self.windows.iter().find(|w| w.id == hit.id) else {
            return false;
        };
        if !hit.preview
            && crate::bar::preview_group(self, &self.windows, window)
                .nth(1)
                .is_some()
        {
            if self.tooltip == Some(hit.id) {
                return false;
            }
            self.tooltip = Some(hit.id);
            self.tip_page = 0;
            return true;
        }
        if activate(window) {
            self.window_activated(hit.id);
            self.tooltip = None;
        } else {
            self.banner("Windows couldn’t bring that window forward");
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use glass_ui::view::{Application, Event, View};

    #[test]
    #[ignore = "synthetic file hover over an offscreen bar, no shell activation"]
    fn trial_file_hover_chooses_a_group_member_and_never_launches_or_closes() {
        for edge in ["Top", "Bottom", "Left", "Right"] {
            let mut d = Desktop::new();
            d.cfg = Settings::default();
            d.overlay = true;
            d.cfg.set_text("position", edge);
            d.cfg.set_text("previewMode", "Off");
            d.pins.bar.clear();
            d.windows = (1..=3)
                .map(|id| {
                    let mut w = Window::fixture();
                    w.id = id;
                    w.app = if id == 3 { "Editor" } else { "Player" }.into();
                    w
                })
                .collect();
            let draw = |d: &mut Desktop| {
                d.draw(&mut View::new(1920., 1080., d.pointer, true));
            };
            let center = |d: &Desktop, name: &str| {
                let r = d.actions.iter().find(|h| h.action == name).unwrap().rect;
                (r.x + r.width * 0.5, r.y + r.height * 0.5)
            };
            let later = || Instant::now() + DWELL;
            draw(&mut d);
            let editor = center(&d, "activate:3");
            d.input(Event::FileDrag(Some(editor)));
            assert!(!d.advance_file_hover(Instant::now(), |_| panic!()));
            d.input(Event::FileDrag(None));
            assert!(!d.advance_file_hover(later(), |_| panic!()));
            d.input(Event::FileDrag(Some(editor)));
            assert!(d.advance_file_hover(later(), |w| w.id == 3));
            d.input(Event::FileDrag(Some(editor)));
            assert!(!d.advance_file_hover(later(), |_| panic!()));
            d.input(Event::FileDrag(Some(center(&d, "activate:1"))));
            assert!(d.advance_file_hover(later(), |_| panic!()));
            draw(&mut d);
            let preview = center(&d, "preview:2");
            d.input(Event::FileDrag(Some(preview)));
            assert!(d.advance_file_hover(later(), |w| {
                assert_eq!(w.id, 2);
                true
            }));
            d.input(Event::FileDrag(Some(editor)));
            let removed = d.windows.pop().unwrap();
            assert!(!d.advance_file_hover(later(), |_| panic!()));
            d.windows.push(removed);
            assert!(d.file_target().is_some());
            d.cfg.toggle("fileHover");
            assert!(d.file_target().is_none());
        }
    }
}
