//! One selection model for the active field. Each panel still validates and owns its data.
use super::{Desktop, Key, text_target};
use glass_platform::clipboard;
use glass_ui::view::View;

impl Desktop {
    fn query_visible(&self) -> bool {
        !self.review_removal && matches!(self.panel.as_str(), "start" | "switch" | "settings")
            || self.panel == "player" && self.player.accepts_text()
    }

    pub(super) fn field_value(&self, action: &str) -> Option<&str> {
        match action {
            "query" if self.query_visible() => Some(&self.query),
            _ if action.starts_with("home:") => self.home.field_text(action),
            _ if action.starts_with("wd:") => self.widgets.field_text(action),
            _ => None,
        }
    }

    pub(super) fn focus_field(&mut self, action: &str) {
        if !text_target(action) {
            return;
        }
        self.review_removal = false;
        if self.field != action {
            self.save_field();
            if let Some(key) = action.strip_prefix("edit:") {
                self.edit = key.into();
                let value = if crate::settings::colour_field(key) {
                    self.cfg.colour_override(key).unwrap_or_default()
                } else {
                    self.cfg.text(key)
                };
                self.draft.begin(value);
            } else {
                if action.starts_with("home:") {
                    self.home.command(action);
                } else if action.starts_with("wd:news:") {
                    self.widgets.command(action);
                }
                let Some(value) = self.field_value(action).map(str::to_owned) else {
                    return;
                };
                self.draft.begin(&value);
            }
            action.clone_into(&mut self.field);
        }
        self.pending_focus = Some(action.to_owned());
    }

    pub(crate) fn prepare_field(&mut self, v: &mut View) {
        if self.menu.is_some() {
            return;
        }
        if !self.edit.is_empty() {
            return;
        }
        let action = if let Some(widget) = self.widgets.active_field() {
            widget.to_owned()
        } else if let Some(home) = self.home.active_field() {
            home
        } else if self.query_visible() {
            "query".into()
        } else {
            self.field.clear();
            return;
        };
        let new = action != self.field;
        if let Some(text) = self.field_value(&action)
            && (new || self.draft.value != text)
        {
            let value = text.to_owned();
            self.draft.begin(&value);
        }
        if new && self.focus.is_none() && self.pending_focus.is_none() {
            self.pending_focus = Some(action.clone());
        }
        let editing = self
            .pending_focus
            .as_deref()
            .map_or_else(|| !self.command_focused(), |key| key == action);
        if editing {
            v.editor = Some((action.clone(), self.draft.utf16_offsets()));
        }
        self.field = action;
    }

    pub(super) fn text_menu(&mut self, action: &str, x: f32, y: f32) {
        self.focus_field(action);
        if self.field != action {
            return;
        }
        self.focus = None;
        self.pending_focus = None;
        self.menu_scroll = 0.;
        self.menu = Some(("text".into(), x, y));
    }

    pub(super) fn change_text(&mut self, input: &str) {
        if !self.edit.is_empty() {
            let limit = crate::settings::text_limit(&self.edit);
            if !self.draft.replace_bounded(input, limit) {
                self.banner(format!(
                    "This field allows one line up to {limit} characters"
                ));
            }
            return;
        }
        if self.field_value(&self.field) != Some(&self.draft.value) {
            return;
        }
        let mut next = self.draft.clone();
        if !next.replace_bounded(input, 4096) {
            self.banner("Enter a shorter single line");
            return;
        }
        let accepted = match self.field.as_str() {
            "query" if next.value.len() <= 256 => {
                self.query.clone_from(&next.value);
                self.selected = 0;
                self.scroll = 0.;
                if self.panel == "player"
                    && let Err(reason) = self.player.search_more(&self.query)
                {
                    self.banner(reason);
                }
                true
            }
            key if key.starts_with("home:") => self.home.replace_field(key, &next.value),
            key if key.starts_with("wd:") => self.widgets.replace_field(key, &next.value),
            _ => false,
        };
        if accepted {
            self.draft = next;
        } else {
            self.banner("Check the length and format of this field");
        }
    }

    pub(super) fn text_command(&mut self, op: &str) {
        if self.field.is_empty() {
            return;
        }
        if self.edit.is_empty() && self.field_value(&self.field) != Some(&self.draft.value) {
            return;
        }
        match op {
            "all" => {
                self.draft.key(Key::Other(65), true, false);
            }
            "paste"
                if self.field == "query"
                    && self.panel == "player"
                    && self.player.submit() == Some("connect") =>
            {
                self.command("music:paste");
            }
            "paste" => match clipboard::paste_text() {
                Some(value)
                    if self.field == "wd:news:address" && self.draft.selected().is_empty() =>
                {
                    self.widgets.paste_feed(&value);
                }
                Some(value) => self.change_text(&value),
                None => self.banner("No short text available to paste"),
            },
            "copy" | "cut" if !self.draft.selected().is_empty() => {
                if !clipboard::copy_selection(self.draft.selected()) {
                    self.banner("Could not copy the selection");
                } else if op == "cut" {
                    self.change_text("");
                }
            }
            "delete" if !self.draft.selected().is_empty() => self.change_text(""),
            _ => {}
        }
        self.pending_focus = Some(self.field.clone());
    }

    pub(super) fn field_key(&mut self, k: Key, ctrl: bool, shift: bool) -> bool {
        if self.menu.is_some() || self.field.is_empty() || self.command_focused() {
            return false;
        }
        match k {
            Key::Other(67) if ctrl => self.text_command("copy"),
            Key::Other(88) if ctrl => self.text_command("cut"),
            Key::Other(86) if ctrl => self.text_command("paste"),
            Key::Space if !ctrl => (),
            Key::Delete | Key::Left | Key::Right
                if switch_key(&self.panel, k, shift, !self.draft.selected().is_empty()) =>
            {
                return false;
            }
            Key::Delete | Key::Backspace => {
                if self.draft.selected().is_empty() {
                    self.draft.key(
                        if k == Key::Delete {
                            Key::Right
                        } else {
                            Key::Left
                        },
                        false,
                        true,
                    );
                }
                if !self.draft.selected().is_empty() {
                    self.change_text("");
                }
            }
            _ => return self.draft.key(k, ctrl, shift),
        }
        true
    }

    pub(super) fn insert_char(&mut self, ch: char) {
        if !self.field.is_empty() && !self.command_focused() {
            self.change_text(ch.encode_utf8(&mut [0; 4]));
        }
    }
}

fn switch_key(panel: &str, key: Key, shift: bool, selected: bool) -> bool {
    panel == "switch"
        && match key {
            Key::Delete => !selected,
            Key::Left | Key::Right => !shift && !selected,
            _ => false,
        }
}

#[test]
fn selecting_query_text_takes_priority_over_closing_a_window() {
    assert!(!switch_key("switch", Key::Delete, false, true));
    assert!(switch_key("switch", Key::Delete, false, false));
    assert!(!switch_key("switch", Key::Right, true, false));
    assert!(switch_key("switch", Key::Right, false, false));
    assert!(!switch_key("start", Key::Delete, false, false));
}
