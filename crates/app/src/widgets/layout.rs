use super::{Kind, Rect, Widgets, paper::Sheet};
use serde::{Deserialize, Serialize};

// The host converts both input and painting to the same logical coordinates.
pub(super) const EDGE: f32 = 8.;
const GRID: f32 = 16.;
const STACK_WIDTH: f32 = 960.;

pub(super) fn snap(value: f32) -> f32 {
    EDGE + ((value - EDGE) / GRID).round() * GRID
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) struct Placement {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    #[serde(default)]
    detached: bool,
}

impl Placement {
    pub fn capture(rect: Rect, width: f32, height: f32, detached: bool) -> Self {
        Self {
            x: rect.x / width,
            y: rect.y / height,
            width: rect.width,
            height: rect.height,
            detached,
        }
    }

    fn restore(self, width: f32, height: f32) -> Rect {
        Rect::new(self.x * width, self.y * height, self.width, self.height)
    }
}

impl Widgets {
    /// Drawing, hit testing and drag origins share the same bar reservation.
    pub(crate) fn set_viewport(&mut self, usable: Rect) {
        self.viewport = (usable.width > 0. && usable.height > 0.).then_some(usable);
    }

    pub(crate) fn needs_viewport(&self, width: f32, height: f32) -> bool {
        self.viewport.is_none() || self.viewport_size != (width, height)
    }

    pub(super) fn narrow(&self, width: f32) -> bool {
        self.viewport.map_or(width, |r| r.width.min(width)) <= STACK_WIDTH
    }

    pub(super) fn stacked(&self, kind: Kind, width: f32) -> bool {
        self.narrow(width) && !self.prefs.item(kind).placement.is_some_and(|p| p.detached)
    }

    pub(super) fn draw_order(&self, width: f32) -> [Kind; 4] {
        let mut order = Kind::ALL;
        if self.grabbed.is_some() || self.narrow(width) {
            order.sort_by_key(|&kind| (self.grabbed == Some(kind), !self.stacked(kind, width)));
        }
        order
    }
}

pub(super) fn constrain(kind: Kind, mut r: Rect, area: Rect) -> Rect {
    let (min_w, min_h) = match kind {
        Kind::Clock => (200., 90.),
        Kind::Calendar => (240., 200.),
        Kind::Quick => (165., 46.),
        Kind::Paper => (300., 250.),
    };
    r.width = r.width.clamp(min_w, (area.width - 18.).max(min_w));
    r.height = r.height.clamp(min_h, (area.height - 44.).max(min_h));
    r.x = r.x.clamp(
        area.x + EDGE,
        area.x + (area.width - r.width - EDGE).max(EDGE),
    );
    r.y = r.y.clamp(
        area.y + EDGE,
        area.y + (area.height - r.height - EDGE).max(EDGE),
    );
    r
}

pub(super) struct Layout {
    pub bounds: [Rect; 4],
    pub scroll_limit: f32,
    pub sheet: Sheet,
    pub paper_cap: f32,
}

impl Layout {
    pub fn new(widgets: &Widgets, width: f32, height: f32, scroll: f32) -> Self {
        let prefs = &widgets.prefs;
        let screen = Rect::new(0., 0., width, height);
        let area = widgets.viewport.unwrap_or(screen);
        // Preserve the desktop margins wherever they already clear the bar.
        let right = area.x + area.width - EDGE;
        let bottom = area.y + area.height - EDGE;
        let side = (width * 0.045).clamp(20., 110.);
        let start = side.max(area.x + EDGE);
        let top = (height * 0.082).clamp(64., 154.).max(area.y + EDGE);
        let left = (width * 0.247).clamp(302., 388.);
        let clock = (height * 0.185).clamp(118., 188.);
        let news = (width * 0.396).clamp(450., 630.);
        let paper_x = (width - side).min(right) - news;
        let quick_x = ((width - 420.) * 0.5).min(paper_x - 438.);
        let quick_y = (height - 170.).min(bottom - 76.);
        let available = if quick_x < start + left + 14. {
            quick_y - top - clock - 35.
        } else {
            height - clock - 198.
        };
        let mut bounds = [
            Rect::new(start, top, left, clock),
            Rect::new(start, top + clock + 16., left, available.clamp(198., 368.)),
            Rect::new(quick_x.max(12.), quick_y, 420., 76.),
            Rect::new(
                paper_x,
                top,
                news,
                (height - top - 90.).clamp(380., 820.).min(bottom - top),
            ),
        ];
        for kind in Kind::ALL {
            let r = &mut bounds[kind as usize];
            // Saved placements and free dragging use full display coordinates.
            *r = match prefs.item(kind).placement {
                Some(saved) => constrain(kind, saved.restore(width, height), screen),
                None => constrain(kind, *r, area),
            };
        }
        let mut scroll_limit = 0.;
        if widgets.narrow(width) {
            let mut y = (area.y + EDGE).max(74.);
            for kind in [Kind::Quick, Kind::Clock, Kind::Calendar, Kind::Paper] {
                if !prefs.item(kind).visible() || !widgets.stacked(kind, width) {
                    continue;
                }
                let r = &mut bounds[kind as usize];
                r.width = r.width.min(((area.width - 24.) * 0.96).max(1.));
                r.x = area.x + (area.width - r.width) * 0.5;
                r.y = y;
                if kind == Kind::Paper && prefs.paper.placement.is_none() {
                    r.height = (height * 0.82).clamp(410., 700.);
                }
                y += r.height + 17.;
            }
            scroll_limit = (y - 17. - (height - 100.).min(bottom)).max(0.);
        }
        let paper = &mut bounds[Kind::Paper as usize];
        let paper_cap = paper.height;
        let sheet = widgets.sheet(*paper);
        if prefs.paper.visible() {
            paper.height = sheet.height;
            if widgets.stacked(Kind::Paper, width) {
                scroll_limit = (scroll_limit - (paper_cap - paper.height)).max(0.);
            } else if let Some(saved) = prefs.paper.placement {
                paper.y = (saved.y * height).clamp(EDGE, (height - paper.height - EDGE).max(EDGE));
            }
        }
        if widgets.narrow(width) {
            for kind in Kind::ALL {
                if widgets.stacked(kind, width) {
                    bounds[kind as usize].y -= scroll.clamp(0., scroll_limit);
                }
            }
        }
        Self {
            bounds,
            scroll_limit,
            sheet,
            paper_cap,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_reserves_space_for_bar_and_neighbours() {
        let prefs = Widgets::default();
        let layout = Layout::new(&prefs, 1920., 1080., 0.);
        let [clock, calendar, quick, news] = layout.bounds;
        assert_eq!((clock.width, clock.height), (388., 188.));
        assert_eq!(calendar.y, clock.y + clock.height + 16.);
        assert_eq!(quick.y, 910.);
        assert!(quick.x + quick.width + 18. <= news.x);
        assert_eq!(layout.paper_cap, 820.);
        assert!(news.height < layout.paper_cap);
    }

    #[test]
    fn portrait_linux_bar_and_other_edges_clear_default_widgets_and_hit_regions() {
        let mut w = Widgets::default();
        for (width, height, area) in [
            (1080., 1920., Rect::new(58., 34., 1022., 1886.)),
            (1080., 1920., Rect::new(0., 34., 1022., 1886.)),
            (1920., 1080., Rect::new(0., 105., 1920., 975.)),
            (1920., 1080., Rect::new(0., 0., 1920., 965.)),
        ] {
            w.set_viewport(area);
            let layout = Layout::new(&w, width, height, 0.);
            let safe = area.inset(EDGE);
            for kind in Kind::ALL {
                let r = layout.bounds[kind as usize];
                assert!(r.x >= safe.x && r.y >= safe.y, "{kind:?}");
                assert!(r.x + r.width <= safe.x + safe.width, "{kind:?}");
                assert!(r.y + r.height <= safe.y + safe.height, "{kind:?}");
                assert_eq!(w.at(r.x + 1., r.y + 1., width, height), Some(kind.id()));
            }
            let [clock, calendar, quick, paper] = layout.bounds;
            assert_eq!(clock.x, calendar.x);
            assert!(quick.x + quick.width + 18. <= paper.x);
        }
    }

    #[test]
    fn saved_free_positions_ignore_bar_changes_until_arranged() {
        let mut w = Widgets::default();
        let free = Rect::new(24., 72., 302., 160.);
        w.prefs.clock.placement = Some(Placement::capture(free, 1024., 1024., false));
        w.set_viewport(Rect::new(58., 0., 966., 1024.));
        assert_eq!(Layout::new(&w, 1024., 1024., 0.).bounds[0], free);
        w.command("wd:arrange");
        assert_eq!(Layout::new(&w, 1024., 1024., 0.).bounds[0].x, 58. + EDGE);
    }

    #[test]
    fn sidebar_reduced_width_uses_the_same_stack_for_scroll_and_drag() {
        let mut w = Widgets::default();
        w.set_viewport(Rect::new(80., 88., 944., 544.));
        let layout = |w: &Widgets| Layout::new(w, 1024., 740., w.stack_scroll);
        let quick = Kind::Quick as usize;
        let first = layout(&w).bounds[quick];
        assert_eq!(first.y, 88. + EDGE);
        assert_eq!(first.x + first.width / 2., 80. + 944. / 2.);
        w.scroll(-100., -1., -1., 1024., 740.);
        let paper = layout(&w).bounds[Kind::Paper as usize];
        assert!((paper.y + paper.height - (632. - EDGE)).abs() < 0.01);
        w.scroll(100., -1., -1., 1024., 740.);
        w.command("wd:edit");
        w.drag("wd:move:quick", -40., 24., 1024., 740.);
        let moved = layout(&w).bounds[quick];
        assert_eq!(moved.x, first.x - 40.);
        assert!((moved.y - first.y - 24.).abs() < 0.01);
    }

    #[test]
    fn snapping_uses_raw_motion_and_resize_keeps_the_opposite_corner_fixed() {
        let mut w = Widgets::default();
        let bounds = |w: &Widgets| Layout::new(w, 2048., 1024., 0.).bounds[Kind::Clock as usize];
        let original = Rect::new(40., 56., 320., 128.);
        w.prefs.clock.placement = Some(Placement::capture(original, 2048., 1024., false));
        w.command("wd:edit");
        let move_by = |w: &mut Widgets, n| w.drag("wd:move:clock", n, n, 2048., 1024.);
        move_by(&mut w, 3.5);
        assert_eq!((bounds(&w).x, bounds(&w).y), (43.5, 59.5));
        w.command("wd:release");
        w.command("wd:snap");
        assert_eq!(bounds(&w).x, 43.5);
        for _ in 0..3 {
            move_by(&mut w, 2.);
        }
        assert_eq!((bounds(&w).x, bounds(&w).y), (56., 72.));
        move_by(&mut w, -1000.);
        assert_eq!((bounds(&w).x, bounds(&w).y), (EDGE, EDGE));
        move_by(&mut w, 1000.);
        assert_eq!((bounds(&w).x, bounds(&w).y), (56., 72.));
        w.command("wd:release");
        w.drag("wd:resize:clock", 10., 12., 2048., 1024.);
        assert_eq!(bounds(&w), Rect::new(56., 72., 336., 144.));
        w.drag("wd:resize:clock", 6000., 6000., 2048., 1024.);
        let r = bounds(&w);
        assert_eq!((r.x, r.y), (56., 72.));
        assert_eq!(
            (r.x + r.width, r.y + r.height),
            (2048. - EDGE, 1024. - EDGE)
        );
    }

    #[test]
    fn narrow_drag_detaches_one_widget_and_arrange_restores_the_stack() {
        let mut w = Widgets::default();
        let layout = |w: &Widgets, scroll| Layout::new(w, 768., 640., scroll);
        let quick = Kind::Quick as usize;
        let clock = Kind::Clock as usize;
        let original = layout(&w, 0.).bounds[quick];
        w.command("wd:edit");
        w.drag("wd:move:quick", -71., 43., 768., 640.);
        w.command("wd:release");
        let first = layout(&w, 0.);
        let moved = first.bounds[quick];
        assert!((moved.x - (original.x - 71.)).abs() < 0.01);
        assert!((moved.y - (original.y + 43.)).abs() < 0.01);
        assert_eq!(w.at(200., 120., 768., 640.), Some("quick"));
        let scrolled = layout(&w, 55.);
        assert!(scrolled.bounds[clock].y < first.bounds[clock].y);
        assert_eq!(scrolled.bounds[quick], moved);
        w.command("wd:arrange");
        assert_eq!(layout(&w, 0.).bounds[quick], original);
    }

    #[test]
    fn narrow_stack_scrolls_back_to_the_article_footer() {
        let prefs = Widgets::default();
        let layout = Layout::new(&prefs, 390., 844., 0.);
        assert_eq!(layout.bounds[Kind::Quick as usize].y, 74.);
        let bottom = Layout::new(&prefs, 390., 844., layout.scroll_limit);
        let news = bottom.bounds[Kind::Paper as usize];
        assert!((news.y + news.height - 744.).abs() < 0.01);
    }
}
