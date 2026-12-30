//! On-demand only. The panel owns its snapshot and the worker's only receiver.
use crate::settings::Settings;
use glass_platform::{
    clipboard::{self, ColourFormat, Entry},
    sharex::{self, Capture},
};
use glass_ui::view::{Rect, View, wrap};
use std::{
    sync::mpsc::{Receiver, TryRecvError, sync_channel},
    thread,
};

const HIDDEN: &str = "hiddenCaptures";
const HEIGHT: f32 = 56.;

enum Item {
    File(Capture),
    Windows(Entry),
}

enum Reply {
    Loaded(Vec<Item>),
    Copied,
    Deleted(usize),
    Cleared,
}

#[derive(Eq, PartialEq)]
enum Review {
    Colour(usize, String),
    Delete(usize),
    Clear(u32),
}

#[derive(Default)]
pub(crate) struct History {
    windows: bool,
    items: Vec<Item>,
    hidden: Vec<i64>,
    confirm: Option<Review>,
    notice: String,
    pending: Option<Receiver<Result<Reply, String>>>,
}

impl History {
    pub fn open(cfg: &Settings) -> Self {
        let mut history = Self::default();
        if let Some(ids) = cfg.extra(HIDDEN).and_then(|v| v.as_array()) {
            history
                .hidden
                .extend(ids.iter().filter_map(|id| id.as_i64()));
        }
        history.load(false);
        history
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn cancel(&mut self) -> bool {
        self.confirm.take().is_some()
    }

    fn run(&mut self, work: impl FnOnce() -> Result<Reply, String> + Send + 'static) {
        self.notice.clear();
        let (sender, receiver) = sync_channel(1);
        match thread::Builder::new()
            .name("Glass clipboard".into())
            .spawn(move || {
                let _ = sender.send(work());
            }) {
            Ok(_) => self.pending = Some(receiver),
            Err(_) => self.notice = "Couldn't start the clipboard worker.".into(),
        }
    }

    fn load(&mut self, windows: bool) {
        self.windows = windows;
        self.items = Vec::new();
        self.run(move || {
            let items = if windows {
                clipboard::history()?
                    .into_iter()
                    .map(Item::Windows)
                    .collect()
            } else {
                sharex::recent()?.into_iter().map(Item::File).collect()
            };
            Ok(Reply::Loaded(items))
        });
    }

    pub fn poll(&mut self) -> bool {
        let Some(receiver) = &self.pending else {
            return false;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                Err("Clipboard worker closed. Refresh to retry.".into())
            }
        };
        self.pending = None;
        match result {
            Ok(Reply::Loaded(mut items)) => {
                items.retain(
                    |row| !matches!(row, Item::File(file) if self.hidden.contains(&file.id)),
                );
                self.items = items;
            }
            Ok(Reply::Copied) => self.notice = "Copied to the clipboard.".into(),
            Ok(Reply::Cleared) => {
                self.notice = "Current clipboard cleared. History is unchanged.".into()
            }
            Ok(Reply::Deleted(index)) => {
                self.items.remove(index);
                self.notice = "Removed from Windows clipboard history.".into();
            }
            Err(message) => self.notice = message,
        }
        true
    }

    // Only Hide and Show hidden change Glass settings. Never pass a path,
    // clipboard ID or text preview through a command string.
    pub fn command(&mut self, action: &str, cfg: &mut Settings, scroll: &mut f32) -> bool {
        if self.busy() {
            return false;
        }
        let review = self.confirm.take();
        if action == "clear" && self.windows {
            let sequence = clipboard::sequence();
            if sequence != 0 {
                self.confirm = Some(Review::Clear(sequence));
            } else {
                self.notice = "Cannot verify the current clipboard.".into();
            }
            return false;
        }
        if action == "confirmClear"
            && self.windows
            && let Some(Review::Clear(sequence)) = review
        {
            self.run(move || clipboard::clear_current(sequence).map(|()| Reply::Cleared));
            return false;
        }
        if matches!(action, "windows" | "sharex" | "refresh" | "restore") {
            let restore = action == "restore" && !self.windows;
            if restore {
                self.hidden.clear();
                cfg.set_extra(HIDDEN, serde_json::json!([]));
            }
            *scroll = 0.;
            self.load(match action {
                "windows" => true,
                "sharex" => false,
                _ => self.windows,
            });
            return restore;
        }
        let Some((verb, i)) = action.split_once(':') else {
            return false;
        };
        let Ok(index) = i.parse::<usize>() else {
            return false;
        };
        match (verb, self.items.get(index)) {
            ("copy", Some(Item::File(file))) => {
                let file = file.clone();
                self.run(move || file.copy().map(|()| Reply::Copied));
            }
            ("copy", Some(Item::Windows(entry))) => {
                let id = entry.id.clone();
                self.run(move || clipboard::select(&id).map(|()| Reply::Copied));
            }
            ("colour", Some(Item::Windows(entry))) if self.windows && entry.has_text => {
                self.confirm = Some(Review::Colour(index, entry.id.clone()));
            }
            ("rgb" | "hsl", Some(Item::Windows(entry))) if self.windows && entry.has_text => {
                if let Some(Review::Colour(selected, id)) = review
                    && selected == index
                    && id == entry.id
                {
                    let format = if verb == "rgb" {
                        ColourFormat::Rgb
                    } else {
                        ColourFormat::Hsl
                    };
                    let sequence = clipboard::sequence();
                    self.run(move || {
                        clipboard::copy_colour(&id, format, sequence).map(|()| Reply::Copied)
                    });
                } else {
                    self.notice = "Choose the colour again.".into();
                }
            }
            ("hide", Some(Item::File(file))) => {
                self.hidden.insert(0, file.id);
                self.hidden.truncate(256);
                cfg.set_extra(HIDDEN, serde_json::json!(&self.hidden));
                self.items.remove(index);
                self.notice = "Hidden here. The original remains in ShareX.".into();
                return true;
            }
            ("review", Some(Item::Windows(_))) => self.confirm = Some(Review::Delete(index)),
            ("delete", Some(Item::Windows(entry))) if review == Some(Review::Delete(index)) => {
                let id = entry.id.clone();
                self.run(move || clipboard::remove(&id).map(|()| Reply::Deleted(index)));
            }
            _ => {}
        }
        false
    }

    pub fn draw(&self, v: &mut View, r: Rect, scroll: f32) -> f32 {
        let body = r.inset(18.);
        let w = body.width;
        v.text(
            body.at(0., 0., w - 78., 34.),
            "Clipboard history",
            18.,
            v.ink,
            true,
        );
        if !self.busy() {
            v.tool(
                body.at(w - 70., 0., 32., 32.),
                '\u{E72C}',
                "history:refresh",
            );
            if v.collect_access {
                v.labels
                    .insert("history:refresh".into(), "Refresh history".into());
            }
        }
        v.tool(body.at(w - 32., 0., 32., 32.), '\u{E711}', "close");
        let restore = !self.windows && !self.hidden.is_empty();
        let width = (w - if restore || self.windows { 120. } else { 4. }) / 2.;
        for (n, (name, action)) in [("ShareX", "history:sharex"), ("Windows", "history:windows")]
            .into_iter()
            .enumerate()
        {
            let rect = body.at(n as f32 * (width + 4.), 43., width, 34.);
            let selected = self.windows == (n == 1);
            if self.busy() {
                v.center(rect, name, 13., v.dim, selected)
            } else {
                v.button(rect, name, action, selected);
                if v.collect_access {
                    v.checked.insert(action.into(), selected);
                }
            }
        }
        if restore && !self.busy() {
            v.button(
                body.at(w - 112., 43., 112., 34.),
                "Show hidden",
                "history:restore",
                false,
            );
        } else if self.windows && !self.busy() {
            v.button(
                body.at(w - 112., 43., 112., 34.),
                "Clear current",
                "history:clear",
                false,
            );
        }
        let clearing = matches!(self.confirm, Some(Review::Clear(_)));
        let note = if self.busy() {
            "Working…"
        } else if clearing {
            "Clear the current clipboard? Past Windows history items will remain."
        } else if matches!(self.confirm, Some(Review::Colour(..))) {
            "Copy #RGB or #RRGGBB as a CSS colour. Only this item is read."
        } else if self.confirm.is_some() {
            "Permanently delete this item from Windows clipboard history?"
        } else if !self.notice.is_empty() {
            &self.notice
        } else if self.windows {
            "Windows clipboard history · Refresh to see new copies."
        } else {
            "Recent images and videos · Hide leaves originals in ShareX."
        };
        let mut y = 84.;
        for line in wrap(note, w, 12.) {
            v.text(body.at(0., y, w, 18.), line, 12., v.dim, false);
            y += 18.;
        }
        if clearing {
            v.button(
                body.at(0., y + 4., 84., 32.),
                "Cancel",
                "history:cancel",
                false,
            );
            v.button(
                body.at(90., y + 4., 112., 32.),
                "Clear now",
                "history:confirmClear",
                false,
            );
            y += 40.;
        }
        y += 8.;
        let area = body.at(0., y, w, (body.height - y).max(1.));
        if self.items.is_empty() && !self.busy() && self.notice.is_empty() {
            v.center(
                area,
                if self.windows {
                    "No clipboard items"
                } else {
                    "No visible captures"
                },
                14.,
                v.dim,
                false,
            );
        }
        let stacked = self.windows && w < 450.;
        let height = if stacked { 86. } else { HEIGHT };
        let limit = (self.items.len() as f32 * height - area.height).max(0.);
        let offset = scroll.clamp(0., limit);
        let outer = v.current_clip();
        v.clip(Some(area));
        for (i, item) in self
            .items
            .iter()
            .enumerate()
            .skip((offset / height) as usize)
        {
            let top = i as f32 * height - offset;
            if top >= area.height {
                break;
            }
            let row = area.at(0., top, w - 8., height - 5.);
            v.rect(row, 13., v.ink, 0.055);
            let (icon, label) = match item {
                Item::File(file) => (
                    if file.video { '\u{e714}' } else { '\u{eb9f}' },
                    &file.label,
                ),
                Item::Windows(entry) => ('\u{e77f}', &entry.label),
            };
            let actions: &[(&str, &str)] = if self.confirm == Some(Review::Delete(i)) {
                &[("Delete", "delete"), ("Cancel", "cancel")]
            } else if matches!(&self.confirm, Some(Review::Colour(index, _)) if *index == i) {
                &[
                    ("Copy RGB", "rgb"),
                    ("Copy HSL", "hsl"),
                    ("Cancel", "cancel"),
                ]
            } else if matches!(item, Item::Windows(entry) if entry.has_text) {
                &[
                    ("Copy", "copy"),
                    ("Colour…", "colour"),
                    ("Delete", "review"),
                ]
            } else if self.windows {
                &[("Copy", "copy"), ("Delete", "review")]
            } else {
                &[("Copy file", "copy"), ("Hide", "hide")]
            };
            let count = actions.len() as f32;
            let step = ((row.width - 12.) / count).min(80.);
            let start = row.width - 6. - step * count;
            let label_width = if stacked { row.width } else { start };
            let label_height = if stacked { 39. } else { row.height };
            v.icon(row.at(10., 0., 24., label_height), icon, 16., v.dim);
            v.text(
                row.at(41., 0., (label_width - 48.).max(1.), label_height),
                label,
                13.,
                v.ink,
                true,
            );
            if self.busy() {
                continue;
            }
            for (n, &(label, verb)) in actions.iter().enumerate() {
                let cmd = format!("history:{verb}:{i}");
                v.button(
                    row.at(start + step * n as f32, row.height - 42., step - 4., 32.),
                    label,
                    &cmd,
                    false,
                );
                if v.collect_access {
                    v.labels.insert(cmd, format!("{label} · Item {}", i + 1));
                }
            }
        }
        if limit > 0. {
            let h = (area.height * area.height / (area.height + limit)).max(12.);
            v.rect(
                area.at(w - 4., (area.height - h) * offset / limit, 3., h),
                1.5,
                v.dim,
                0.42,
            );
        }
        v.clip(outer);
        limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(history: &History) -> Vec<String> {
        let r = Rect::new(0., 0., 480., 500.);
        let mut view = View::new(r.width, r.height, (-1., -1.), false);
        view.layer("panel:history", r);
        view.collect_access = true;
        history.draw(&mut view, r, 0.);
        view.hits.into_iter().map(|h| h.action).collect()
    }

    #[test]
    fn history_disabled_still_offers_separate_current_clipboard_review() {
        let mut h = History {
            windows: true,
            notice: "History disabled".into(),
            ..Default::default()
        };
        let actions = render(&h);
        assert!(actions.iter().any(|a| a == "history:clear"));
        assert!(!actions.iter().any(|a| a == "history:confirmClear"));
        h.confirm = Some(Review::Clear(22));
        assert!(render(&h).iter().any(|a| a == "history:confirmClear"));
        assert!(h.cancel());
        assert!(!h.busy());
    }

    #[test]
    fn only_the_selected_history_item_offers_confirmation() {
        let mut h = History {
            windows: true,
            items: (0..2)
                .map(|i| {
                    Item::Windows(Entry {
                        id: format!("private-{i}"),
                        label: "Text".into(),
                        has_text: true,
                    })
                })
                .collect(),
            ..Default::default()
        };
        let mut cfg = Settings::default();
        let mut scroll = 0.;
        assert!(!h.command("review:1", &mut cfg, &mut scroll));
        let actions = render(&h);
        assert!(actions.iter().any(|a| a == "history:delete:1"));
        assert!(
            !actions
                .iter()
                .any(|a| a == "history:delete:0" || a.contains("private"))
        );
        assert!(h.cancel());
        assert!(!h.busy());
        assert!(cfg.extra(HIDDEN).is_none());
        assert_eq!(h.items.len(), 2);
    }

    #[test]
    fn colour_options_stay_on_the_chosen_text_item_and_reject_replaced_rows() {
        let mut h = History {
            windows: true,
            items: vec![
                Item::Windows(Entry {
                    id: "private-a".into(),
                    label: "Text".into(),
                    has_text: true,
                }),
                Item::Windows(Entry {
                    id: "private-b".into(),
                    label: "Image".into(),
                    has_text: false,
                }),
            ],
            ..Default::default()
        };
        let mut cfg = Settings::default();
        let mut scroll = 0.;
        let actions = render(&h);
        assert!(actions.iter().any(|a| a == "history:colour:0"));
        assert!(
            !actions
                .iter()
                .any(|a| a == "history:colour:1" || a.starts_with("history:rgb:"))
        );
        assert!(!h.command("colour:0", &mut cfg, &mut scroll));
        assert!(!h.busy());
        for width in [320., 528.] {
            let r = Rect::new(0., 0., width, 500.);
            let mut view = View::new(r.width, r.height, (-1., -1.), false);
            view.layer("panel:history", r);
            view.collect_access = true;
            h.draw(&mut view, r, 0.);
            let mut end = 0.;
            for action in ["history:rgb:0", "history:hsl:0", "history:cancel:0"] {
                let rect = view
                    .hits
                    .iter()
                    .find(|hit| hit.action == action)
                    .unwrap()
                    .rect;
                assert!(rect.x >= end && rect.width >= 68.);
                end = rect.x + rect.width;
                assert!(end <= width - 18.);
            }
            assert!(
                !view
                    .labels
                    .iter()
                    .any(|(id, text)| id.contains("private") || text.contains("private"))
            );
        }
        assert!(!h.command("cancel:0", &mut cfg, &mut scroll));
        assert!(h.confirm.is_none());
        assert!(!h.command("colour:0", &mut cfg, &mut scroll));
        let Item::Windows(entry) = &mut h.items[0] else {
            unreachable!()
        };
        entry.id = "replacement".into();
        assert!(!h.command("rgb:0", &mut cfg, &mut scroll));
        assert!(!h.busy() && h.confirm.is_none());
        assert_eq!(h.notice, "Choose the colour again.");
        assert!(cfg.extra(HIDDEN).is_none());
    }

    #[test]
    fn dropped_panel_disconnects_worker_and_abandoned_worker_is_recoverable() {
        let (tx, rx) = sync_channel(1);
        let h = History {
            pending: Some(rx),
            ..Default::default()
        };
        drop(h);
        assert!(tx.send(Ok(Reply::Loaded(vec![]))).is_err());
        let (tx, rx) = sync_channel(1);
        let mut h = History {
            pending: Some(rx),
            ..Default::default()
        };
        drop(tx);
        assert!(h.poll());
        assert!(!h.busy() && !h.notice.is_empty());
        assert!(!h.poll());
    }
}
