//! UTF-8 byte offsets are always scalar boundaries. DirectWrite uses UTF-16.
use glass_ui::view::Key;

#[derive(Clone, Default)]
pub(crate) struct Draft {
    pub value: String,
    anchor: usize,
    cursor: usize,
}

impl Draft {
    pub fn begin(&mut self, value: &str) {
        self.value.clear();
        self.value.push_str(value);
        self.collapse(value.len());
    }

    fn collapse(&mut self, index: usize) {
        self.cursor = index;
        self.anchor = index;
    }

    fn selection(&self) -> std::ops::Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    pub fn utf16_offsets(&self) -> (u32, u32) {
        let offset = |i| self.value[..i].encode_utf16().count() as u32;
        (offset(self.anchor), offset(self.cursor))
    }

    pub fn selected(&self) -> &str {
        &self.value[self.selection()]
    }

    pub fn at_end(&self) -> bool {
        self.anchor == self.cursor && self.cursor == self.value.len()
    }

    pub fn place(&mut self, position: u32, extend: bool) {
        let mut units = 0;
        self.cursor = self
            .value
            .char_indices()
            .find_map(|(i, c)| {
                units += c.len_utf16();
                (units > position as usize).then_some(i)
            })
            .unwrap_or(self.value.len());
        if !extend {
            self.anchor = self.cursor;
        }
    }

    pub fn replace_bounded(&mut self, input: &str, max: usize) -> bool {
        let range = self.selection();
        let units = |s: &str| s.encode_utf16().count();
        if input.contains(char::is_control)
            || units(&self.value) - units(&self.value[range.clone()]) + units(input) > max
        {
            return false;
        }
        let end = range.start + input.len();
        self.value.replace_range(range, input);
        self.collapse(end);
        true
    }

    pub fn key(&mut self, key: Key, ctrl: bool, shift: bool) -> bool {
        let range = self.selection();
        let prev = self.value[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i);
        let next = self.cursor
            + self.value[self.cursor..]
                .chars()
                .next()
                .map_or(0, char::len_utf8);
        match key {
            Key::Other(65) if ctrl => {
                self.anchor = 0;
                self.cursor = self.value.len();
            }
            Key::Delete | Key::Backspace => {
                if range.is_empty() {
                    self.anchor = if key == Key::Delete { next } else { prev };
                }
                self.replace_bounded("", usize::MAX);
            }
            Key::Left | Key::Right | Key::Other(35 | 36) => {
                self.cursor = match key {
                    Key::Other(36) => 0,
                    Key::Other(35) => self.value.len(),
                    Key::Left if !shift && !range.is_empty() => range.start,
                    Key::Right if !shift && !range.is_empty() => range.end,
                    Key::Left => prev,
                    _ => next,
                };
                if !shift {
                    self.anchor = self.cursor;
                }
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverse_selections_and_deletion_keep_unicode_boundaries() {
        let mut d = Draft::default();
        d.begin("A🌙Z");
        d.key(Key::Left, false, false);
        d.key(Key::Left, false, true);
        assert_eq!(d.utf16_offsets(), (3, 1));
        assert!(d.replace_bounded("é", 36));
        assert_eq!(d.value, "AéZ");
        d.key(Key::Delete, false, false);
        d.key(Key::Backspace, false, false);
        assert_eq!(d.value, "A");
    }

    #[test]
    fn pointer_offsets_snap_to_unicode_and_long_drafts_still_delete() {
        let mut d = Draft::default();
        d.begin(&format!("A🌙{}", "z".repeat(80)));
        d.place(2, false);
        d.place(3, true);
        assert_eq!(d.selected(), "🌙");
        d.key(Key::Delete, false, false);
        assert_eq!(d.utf16_offsets(), (1, 1));
        assert_eq!(d.value.len(), 81);
        assert!(d.replace_bounded("🌙", 83));
        d.place(u32::MAX, false);
        assert_eq!(d.utf16_offsets(), (83, 83));
    }

    #[test]
    fn invalid_paste_keeps_value_and_selection() {
        let mut d = Draft::default();
        d.begin("London");
        d.key(Key::Other(65), true, false);
        let limit = crate::settings::text_limit("themeCity");
        assert!(!d.replace_bounded(&"🌙".repeat(19), limit));
        assert!(!d.replace_bounded("two\nlines", limit));
        assert_eq!(d.value, "London");
        assert_eq!(d.utf16_offsets(), (0, 6));
        assert!(d.replace_bounded(&"🌙".repeat(18), limit));
        assert_eq!(d.utf16_offsets(), (36, 36));
    }
}
