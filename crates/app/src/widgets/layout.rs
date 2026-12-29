use super::{Kind, Rect, Widgets, paper::Sheet};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) struct Placement {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl Placement {
    pub fn capture(rect: Rect, width: f32, height: f32) -> Self {
        Self {
            x: rect.x / width,
            y: rect.y / height,
            width: rect.width,
            height: rect.height,
        }
    }

    fn restore(self, width: f32, height: f32) -> Rect {
        Rect::new(self.x * width, self.y * height, self.width, self.height)
    }
}

pub(super) fn constrain(kind: Kind, mut r: Rect, width: f32, height: f32) -> Rect {
    let (min_w, min_h) = match kind {
        Kind::Clock => (200., 90.),
        Kind::Calendar => (240., 200.),
        Kind::Quick => (165., 46.),
        Kind::Paper => (300., 250.),
    };
    r.width = r.width.clamp(min_w, (width - 18.).max(min_w));
    r.height = r.height.clamp(min_h, (height - 44.).max(min_h));
    r.x = r.x.clamp(8., (width - r.width - 8.).max(8.));
    r.y = r.y.clamp(8., (height - r.height - 8.).max(8.));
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
        let side = (width * 0.045).clamp(20., 110.);
        let top = (height * 0.082).clamp(64., 154.);
        let left = (width * 0.247).clamp(302., 388.);
        let clock = (height * 0.185).clamp(118., 188.);
        let news = (width * 0.396).clamp(450., 630.);
        let paper_x = width - side - news;
        let quick_x = ((width - 420.) * 0.5).min(paper_x - 438.);
        let quick_y = height - 170.;
        let available = if quick_x < side + left + 14. {
            quick_y - top - clock - 35.
        } else {
            height - clock - 198.
        };
        let mut bounds = [
            Rect::new(side, top, left, clock),
            Rect::new(side, top + clock + 16., left, available.clamp(198., 368.)),
            Rect::new(quick_x.max(12.), quick_y, 420., 76.),
            Rect::new(paper_x, top, news, (height - top - 90.).clamp(380., 820.)),
        ];
        for kind in Kind::ALL {
            let r = &mut bounds[kind as usize];
            if let Some(saved) = prefs.item(kind).placement {
                *r = saved.restore(width, height);
            }
            *r = constrain(kind, *r, width, height);
        }
        let mut scroll_limit = 0.;
        if width <= 960. {
            let mut y = 74.;
            for kind in [Kind::Quick, Kind::Clock, Kind::Calendar, Kind::Paper] {
                if !prefs.item(kind).visible() {
                    continue;
                }
                let r = &mut bounds[kind as usize];
                r.width = r.width.min(((width - 24.) * 0.96).max(1.));
                r.x = (width - r.width) * 0.5;
                r.y = y;
                if kind == Kind::Paper && prefs.paper.placement.is_none() {
                    r.height = (height * 0.82).clamp(410., 700.);
                }
                y += r.height + 17.;
            }
            scroll_limit = (y + 83. - height).max(0.);
        }
        let paper = &mut bounds[Kind::Paper as usize];
        let paper_cap = paper.height;
        let sheet = widgets.sheet(*paper);
        if prefs.paper.visible() {
            paper.height = sheet.height;
            if width > 960.
                && let Some(saved) = prefs.paper.placement
            {
                paper.y = (saved.y * height).clamp(8., (height - paper.height - 8.).max(8.));
            }
            scroll_limit = (scroll_limit - (paper_cap - paper.height)).max(0.);
        }
        if width <= 960. {
            for r in &mut bounds {
                r.y -= scroll.clamp(0., scroll_limit);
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
    fn narrow_stack_scrolls_back_to_the_article_footer() {
        let prefs = Widgets::default();
        let layout = Layout::new(&prefs, 390., 844., 0.);
        assert_eq!(layout.bounds[Kind::Quick as usize].y, 74.);
        let bottom = Layout::new(&prefs, 390., 844., layout.scroll_limit);
        let news = bottom.bounds[Kind::Paper as usize];
        assert!((news.y + news.height - 744.).abs() < 0.01);
    }
}
