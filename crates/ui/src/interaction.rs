use crate::motion::LIFT;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn contains(self, x: f32, y: f32) -> bool {
        (self.x..self.x + self.width).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub pill: Rect,
    pub panel: Rect,
}

impl Layout {
    pub fn centered(width: f32, height: f32) -> Self {
        let pill = Rect {
            x: (width - 139.) / 2.,
            y: height - 52.,
            width: 139.,
            height: 44.,
        };
        let panel = Rect {
            x: ((width - 370.) / 2.).round(),
            y: pill.y - 14. - 254.,
            width: 370.,
            height: 254.,
        };
        Self { pill, panel }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Interaction {
    pub hovered: bool,
    pub pressed: bool,
    pub open: bool,
    pub keyboard: bool,
    press_origin: (f32, f32),
}

impl Interaction {
    pub fn hit(&self, layout: &Layout, x: f32, y: f32, motion: bool) -> bool {
        let pill = layout.pill;
        let radius = pill.height.min(pill.width) / 2.;
        let local_x = x - pill.x;
        let dx = local_x - local_x.clamp(radius, pill.width - radius);
        let inside = |y: f32| {
            let dy = y - pill.y - radius;
            pill.contains(x, y) && dx * dx + dy * dy <= radius * radius
        };
        // Retain the resting target when the pill lifts away from the pointer.
        inside(y) || (motion && self.hovered && inside(y - LIFT))
    }

    pub fn press(&mut self, over_pill: bool, over_panel: bool, x: f32, y: f32) {
        self.keyboard = false;
        self.hovered = over_pill;
        self.pressed = over_pill;
        if over_pill {
            self.press_origin = (x, y);
        }
        if !over_pill && !over_panel {
            self.open = false;
        }
    }

    pub fn move_to(&mut self, over_pill: bool, x: f32, y: f32) {
        self.hovered = over_pill;
        let (start_x, start_y) = self.press_origin;
        if self.pressed && (x - start_x).hypot(y - start_y) >= 9. {
            self.cancel_press();
        }
    }

    pub fn cancel_press(&mut self) {
        self.pressed = false;
        self.press_origin = (0., 0.);
    }

    pub fn release(&mut self, over_pill: bool) {
        self.hovered = over_pill;
        if self.pressed && over_pill {
            self.open = !self.open;
        }
        self.cancel_press();
    }

    pub fn sample_interval(self) -> u32 {
        if self.open { 1000 } else { 2000 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_size_and_floating_gap() {
        let layout = Layout::centered(464., 360.);
        assert_eq!(layout.pill.y - layout.panel.y - layout.panel.height, 14.);
        assert_eq!(layout.pill.y + layout.pill.height, 352.);
        assert!(layout.pill.contains(232., 320.));
        assert!(!layout.pill.contains(232., 352.));
    }

    #[test]
    fn rounded_hit_area_follows_lift_without_losing_the_lower_edge() {
        let layout = Layout::centered(464., 360.);
        let mut state = Interaction::default();
        assert!(!state.hit(&layout, 163., 309., true));
        assert!(state.hit(&layout, 163., 330., true));
        assert!(!state.hit(&layout, 232., 306., true));
        state.move_to(true, 232., 330.);
        assert!(state.hit(&layout, 232., 306., true));
        assert!(!state.hit(&layout, 232., 306., false));
        assert!(state.hit(&layout, 232., 351., true));
        assert!(!state.hit(&layout, 232., 352., true));
    }

    #[test]
    fn release_outside_or_lost_capture_cancels_click() {
        let mut state = Interaction::default();
        state.press(true, false, 232., 330.);
        state.release(false);
        assert!(!state.open);
        state.press(true, false, 232., 330.);
        state.cancel_press();
        assert!(!state.pressed);
        state.release(true);
        assert!(!state.open);
    }

    #[test]
    fn drag_cancels_click_even_after_returning_to_the_origin() {
        let mut state = Interaction::default();
        for (dx, dy) in [(9., 0.), (7., 7.)] {
            state.press(true, false, 232., 330.);
            state.move_to(true, 232. + dx, 330. + dy);
            state.move_to(true, 232., 330.);
            state.release(true);
            assert!(!state.open);
        }
        state.press(true, false, 232., 330.);
        state.move_to(true, 240., 330.);
        state.release(true);
        assert!(state.open);
    }

    #[test]
    fn clicking_inside_detail_preserves_it_and_outside_dismisses_it() {
        let mut state = Interaction::default();
        state.press(true, false, 232., 330.);
        state.release(true);
        assert!(state.open);
        state.press(false, true, 232., 120.);
        assert_eq!(state.sample_interval(), 1000);
        state.press(false, false, 5., 5.);
        assert!(!state.open);
        assert_eq!(state.sample_interval(), 2000);
    }
}
