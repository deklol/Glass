//! WM_MOUSEACTIVATE runs before the queued click, outside the normal input
//! loop. Keep only the geometry needed to answer it on each desktop surface.
use glass_ui::view::{Hit, Rect};
use std::cell::RefCell;
use windows::Win32::{
    Foundation::{HWND, POINT},
    Graphics::Gdi::ScreenToClient,
    UI::WindowsAndMessaging::GetCursorPos,
};

thread_local! {
    static MAPS: RefCell<Vec<Controls>> = const { RefCell::new(Vec::new()) };
}

struct Controls {
    hwnd: HWND,
    scale: f32,
    regions: Vec<(Rect, bool)>,
}

impl Controls {
    fn update(&mut self, scale: f32, hits: &[Hit]) {
        self.scale = scale;
        self.regions.clear();
        for hit in hits {
            let media = matches!(
                hit.action.as_str(),
                "prev"
                    | "play"
                    | "next"
                    | "speaker"
                    | "playerMute"
                    | "playerVolume"
                    | "volumeInside"
                    | "appLevel"
                    | "seek"
            );
            // Later hits can cover a button, for example an open menu.
            if media || !self.regions.is_empty() {
                self.regions.push((hit.rect, media));
            }
        }
    }

    fn contains(&self, point: POINT) -> bool {
        let x = point.x as f32 / self.scale;
        let y = point.y as f32 / self.scale;
        self.regions
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(x, y))
            .is_some_and(|(_, media)| *media)
    }
}

pub(super) fn publish(hwnd: HWND, scale: f32, hits: &[Hit]) {
    MAPS.with_borrow_mut(|maps| {
        if let Some(map) = maps.iter_mut().find(|m| m.hwnd == hwnd) {
            map.update(scale, hits);
        } else {
            let mut map = Controls {
                hwnd,
                scale,
                regions: Vec::new(),
            };
            map.update(scale, hits);
            maps.push(map);
        }
    });
}

pub(super) fn forget(hwnd: HWND) {
    MAPS.with_borrow_mut(|maps| maps.retain(|map| map.hwnd != hwnd));
}

pub(super) fn under_pointer(hwnd: HWND) -> bool {
    let mut point = POINT::default();
    // SAFETY: Both synchronous calls write only to this stack point. The
    // callback's own window is alive. Hold no UI borrow across a Win32 call.
    unsafe {
        if GetCursorPos(&mut point).is_err() || !ScreenToClient(hwnd, &mut point).as_bool() {
            return false;
        }
    }
    MAPS.with_borrow(|maps| maps.iter().any(|m| m.hwnd == hwnd && m.contains(point)))
}

#[test]
fn transport_keeps_focus_only_on_the_topmost_control_at_display_scale() {
    let mut map = Controls {
        hwnd: HWND::default(),
        scale: 1.,
        regions: Vec::new(),
    };
    let hit = |action: &str| Hit {
        action: action.into(),
        rect: Rect::new(20., 20., 10., 10.),
    };
    let at = POINT { x: 36, y: 36 };
    for key in [
        "prev",
        "play",
        "next",
        "speaker",
        "playerMute",
        "playerVolume",
        "appLevel",
        "seek",
    ] {
        map.update(1.5, &[hit("player"), hit(key)]);
        assert!(map.contains(at));
        assert!(!map.contains(POINT { x: 24, y: 24 }));
        map.update(1.5, &[hit(key), hit("query")]);
        assert!(!map.contains(at));
    }
    map.update(1.5, &[hit("start")]);
    assert!(!map.contains(at));
}
