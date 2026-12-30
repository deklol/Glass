//! Widget fields and direct touch or horizontal wheel input. The host owns
//! text selection, clipboard access, pointer capture and gesture thresholds.
use super::{Date, Effect, Kind, Layout, Panel, Rect, View, Widgets};

pub(super) fn control_label(action: &str) -> Option<&'static str> {
    Some(match action {
        "wd:choose" => "Add an app",
        "wd:today" => "Show today",
        "wd:news:older" => "Older result",
        "wd:news:newer" => "Newer result",
        "wd:news:prices" => "Crypto prices",
        "wd:news:results" => "Football results",
        "wd:news:sources" => "Manage sources",
        "wd:news:refresh" => "Refresh public feeds",
        "wd:news:cancel" => "Cancel refresh",
        "wd:settings:paper" => "News settings",
        _ => return None,
    })
}

impl Widgets {
    pub fn draw_tip(&self, view: &mut View, hovered: &str, elapsed_ms: u128) {
        if elapsed_ms < 550 || self.active() || view.pressed.is_some() || self.moving_pin.is_some()
        {
            return;
        }
        let (x, y) = view.cursor;
        let Some(kind) = self.at(x, y, view.width, view.height) else {
            return;
        };
        let Some(anchor) = view
            .hits
            .iter()
            .rev()
            .find(|h| h.action == hovered && h.rect.contains(x, y))
            .map(|h| h.rect)
        else {
            return;
        };
        let text = match hovered {
            _ if let Some(label) = control_label(hovered) => label.into(),
            _ if let Some(day) = hovered.strip_prefix("wd:date:").and_then(Date::parse) => {
                self.day_label(day)
            }
            _ if let Some(day) = hovered.strip_prefix("wd:month:").and_then(Date::parse) => {
                format!("Show {} {}", day.month_name(), day.year)
            }
            _ if hovered.starts_with("wd:events:") => "Edit events in Home".into(),
            _ if let Some(name) = hovered.strip_prefix("dockMissing:") => {
                super::dock::missing_label(name)
            }
            _ if kind == "quick"
                && (hovered.starts_with("activate:") || hovered.starts_with("launch:")) =>
            {
                let Some(pin) = self.dock_label(x, view.width, view.height) else {
                    return;
                };
                pin.to_owned()
            }
            _ => return,
        };
        let max_width = (view.width * 0.94).clamp(24., 450.);
        let width = (text.chars().count() as f32 * 7.5 + 26.).min(max_width);
        let lines = glass_ui::view::wrap(&text, width - 20., 12.5);
        let height = lines.len().min(3) as f32 * 17. + 18.;
        let left =
            (anchor.x + (anchor.width - width) * 0.5).clamp(6., (view.width - width - 6.).max(6.));
        let mut top = anchor.y - height - 12.;
        if top < 8. {
            top = anchor.y + anchor.height + 9.;
        }
        let r = Rect::new(
            left,
            top.min((view.height - height - 6.).max(6.)),
            width,
            height,
        );
        view.layer("widget:tip", super::expand(r, 20.));
        if view.motion {
            view.effect(Effect::Popup {
                quick: true,
                pivot: 0.5,
            });
        }
        view.glass(r, 14., 0.92, 0.52);
        for (i, line) in lines.into_iter().take(3).enumerate() {
            view.center(
                r.at(10., 9. + i as f32 * 17., width - 20., 17.),
                line,
                12.5,
                view.ink,
                false,
            );
        }
    }

    pub fn active_field(&self) -> Option<&'static str> {
        if !self.typing() || self.loading_source() {
            return None;
        }
        Some(match self.panel {
            Panel::Source(_) if self.editing_feed_url() => "wd:news:address",
            Panel::Source(_) => "wd:news:label",
            _ => "wd:input",
        })
    }

    pub fn field_text(&self, action: &str) -> Option<&str> {
        match (self.active_field()?, action) {
            ("wd:input", "wd:input") => Some(&self.input),
            ("wd:news:label" | "wd:news:address", "wd:news:address") => Some(self.feed_url()),
            ("wd:news:label" | "wd:news:address", "wd:news:label") => Some(&self.input),
            _ => None,
        }
    }

    pub(super) fn field_limit(&self) -> usize {
        match self.panel {
            Panel::Header => 42,
            Panel::Colour(..) => 7,
            Panel::Source(_) => 25,
            _ => 140,
        }
    }

    pub fn replace_field(&mut self, action: &str, value: &str) -> bool {
        if self.field_text(action).is_none() || value.contains(char::is_control) {
            return false;
        }
        let address = action == "wd:news:address";
        let limit = if address { 2048 } else { self.field_limit() };
        if value.chars().count() > limit {
            return false;
        }
        if address {
            self.set_feed_url(value);
        } else {
            self.input.clear();
            self.input.push_str(value);
            if self.panel == Panel::Choose {
                self.panel_scroll = 0;
                self.first_choice = None;
            }
        }
        true
    }

    /// Page the active overlay, or the scroll surface containing keyboard focus.
    pub fn page(&mut self, down: bool, focus: Option<Rect>, width: f32, height: f32) -> bool {
        let direction = if down { 1 } else { -1 };
        if self.panel != Panel::Closed {
            self.panel_scroll = self
                .panel_scroll
                .saturating_add_signed(direction * self.page_rows as isize);
            return true;
        }
        if self.edit
            && let Some((toolbar, limit)) = self.toolbar_view
            && limit > 0.
        {
            let step = direction as f32 * (toolbar.width - 120.).max(60.);
            self.toolbar_scroll = (self.toolbar_scroll + step).clamp(0., limit);
            return true;
        }
        let delta = -(direction as f32);
        if let Some(r) = focus {
            let (x, y) = (r.x + r.width * 0.5, r.y + r.height * 0.5);
            if self.at(x, y, width, height).is_some() {
                self.scroll(delta, x, y, width, height);
                return true;
            }
        }
        if !self.narrow(width) {
            return false;
        }
        self.scroll(
            delta * (height - 120.).max(55.) / 55.,
            -1.,
            -1.,
            width,
            height,
        );
        true
    }

    /// Positive native horizontal wheel deltas move towards the right edge.
    pub fn wheel_horizontal(
        &mut self,
        delta: f32,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> bool {
        if !delta.is_finite() || delta == 0. || self.panel != Panel::Closed {
            return false;
        }
        if self.edit {
            if let Some((toolbar, limit)) = self.toolbar_view
                && toolbar.contains(x, y)
            {
                self.toolbar_scroll = (self.toolbar_scroll + delta * 85.).clamp(0., limit);
                return true;
            }
            return false;
        }
        match self.at(x, y, width, height) {
            Some("quick") => {
                let layout = Layout::new(self, width, height, self.stack_scroll);
                self.scroll_dock(layout.bounds[Kind::Quick as usize], delta)
            }
            Some("paper") => self.news.horizontal(-delta, x, y),
            _ => false,
        }
    }

    pub fn pan(&mut self, dx: f32, dy: f32, x: f32, y: f32, width: f32, height: f32) -> bool {
        if !dx.is_finite() || !dy.is_finite() {
            return false;
        }
        if self.edit {
            return dx.abs() > dy.abs() && self.wheel_horizontal(-dx / 85., x, y, width, height);
        }
        let hit = self.at(x, y, width, height);
        if dx.abs() > dy.abs() {
            if hit == Some("quick") {
                let layout = Layout::new(self, width, height, self.stack_scroll);
                return self.pan_dock(layout.bounds[Kind::Quick as usize], dx);
            }
            return hit == Some("paper") && self.news.horizontal(dx / 66., x, y);
        }
        let agenda = hit == Some("calendar")
            && self
                .agenda_view
                .is_some_and(|(r, limit)| limit > 0 && r.contains(x, y));
        if self.panel != Panel::Closed || agenda {
            self.pan_remainder.1 -= dy;
            let step = (self.pan_remainder.1 / 36.).trunc() as isize;
            if step == 0 {
                return false;
            }
            self.pan_remainder.1 -= step as f32 * 36.;
            if self.panel != Panel::Closed {
                self.panel_scroll = self.panel_scroll.saturating_add_signed(step);
                return true;
            }
            if self.scroll_agenda(step, x, y) {
                return true;
            }
        }
        if hit == Some("paper") && self.news.pan(-dy, x, y) {
            return true;
        }
        if !self.narrow(width) {
            return false;
        }
        let limit = Layout::new(self, width, height, self.stack_scroll).scroll_limit;
        let before = self.stack_scroll;
        self.stack_scroll = (before - dy).clamp(0., limit);
        before != self.stack_scroll
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_a_widget_field_preserves_focus_and_rejects_invalid_input() {
        let mut w = Widgets::default();
        w.command("wd:news:source:4");
        assert_eq!(w.active_field(), Some("wd:news:address"));
        assert!(w.replace_field("wd:news:address", "https://example.org/rss"));
        assert!(!w.replace_field("wd:news:address", "two\nlines"));
        w.command("wd:news:label");
        assert!(w.replace_field("wd:news:label", "Evening"));
        assert!(!w.replace_field("wd:news:label", &"x".repeat(26)));
        assert_eq!(w.field_text("wd:news:label"), Some("Evening"));
        assert_eq!(
            w.field_text("wd:news:address"),
            Some("https://example.org/rss")
        );
        assert!(!w.news_busy());
        w.command("wd:close");
        assert!(w.field_text("wd:news:label").is_none());
        assert!(!w.replace_field("wd:news:address", "stale"));
    }

    #[test]
    fn calendar_tip_waits_for_dwell_and_stays_hidden_while_editing() {
        let mut w = Widgets::default();
        let r = Layout::new(&w, 1920., 1080., 0.).bounds[Kind::Calendar as usize];
        let mut v = View::new(1920., 1080., (r.x + 10., r.y + 10.), true);
        let action = "wd:date:2026-12-25";
        v.layer("calendar", r);
        v.hit(r, action);
        w.draw_tip(&mut v, action, 549);
        assert_eq!(v.layers.len(), 1);
        w.draw_tip(&mut v, action, 550);
        assert_eq!(v.layers.last().unwrap().key, "widget:tip");
        w.command("wd:edit");
        w.draw_tip(&mut v, action, 600);
        assert_eq!(v.layers.len(), 2);
    }

    #[test]
    fn page_keys_cover_a_clipped_panel_without_moving_the_desktop() {
        let mut w = Widgets::default();
        w.command("wd:settings:clock");
        let mut v = View::new(420., 370., (-1., -1.), false);
        let settings = super::super::Settings::default();
        w.draw_panel(&mut v, &settings, &[]);
        assert!(!v.hits.iter().any(|h| h.action == "wd:option:custom"));
        for _ in 0..20 {
            assert!(w.page(true, None, 420., 370.));
            v.reset(420., 370., (-1., -1.), false);
            w.draw_panel(&mut v, &settings, &[]);
        }
        assert!(v.hits.iter().any(|h| h.action == "wd:option:custom"));
        assert_eq!(w.stack_scroll, 0.);
        let end = w.panel_scroll;
        assert!(w.page(false, None, 420., 370.));
        assert!(w.panel_scroll < end);
    }

    #[test]
    fn narrow_edit_toolbar_can_reveal_the_first_restore_button_by_touch() {
        let mut w = Widgets::default();
        for id in ["clock", "calendar", "quick", "paper"] {
            w.command(&format!("wd:remove:{id}"));
        }
        let mut view = View::new(360., 640., (-1., -1.), false);
        w.edit_toolbar(&mut view);
        assert!(w.toolbar_scroll > 0.);
        assert!(!w.pan(0., 38., 200., 32., 360., 640.));
        assert!(!w.pan(500., 0., 200., 90., 360., 640.));
        assert!(w.pan(500., 0., 200., 32., 360., 640.));
        assert_eq!(w.toolbar_scroll, 0.);
        view.reset(360., 640., (-1., -1.), false);
        w.edit_toolbar(&mut view);
        assert!(view.hits.iter().any(|hit| hit.action == "wd:restore:clock"));
    }

    #[test]
    fn narrow_stack_tracks_finger_motion_and_horizontal_wheel_scrolls_only_the_dock() {
        let mut w = Widgets::default();
        w.prefs.dock.pins = (0..20).map(|n| format!("App {n}")).collect();
        assert!(w.wheel_horizontal(1., 180., 100., 390., 700.));
        assert_eq!(w.dock_scroll, 1);
        assert_eq!(w.stack_scroll, 0.);
        assert!(w.pan(0., -31., 180., 100., 390., 700.));
        assert_eq!(w.stack_scroll, 31.);
        assert!(!w.pan(0., -40., 135., 125., 1920., 1080.));
    }
}
