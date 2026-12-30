//! Drag identities come from the original press, never from a neighbour
//! sliding underneath it. The overlay has no clickable targets of its own.
use crate::desktop::{
    Desktop,
    samples::{Samples, hop_id},
};
use glass_ui::motion::BarEdge;
use glass_ui::view::{Effect, Hit, Rect, View};

pub enum Source {
    StartPin(usize),
    Group(String),
    Launcher(isize),
    Sample(&'static str),
    SamplePreview(&'static str),
    Quick,
    Preview(isize),
}

pub struct Drag {
    pub source: Source,
    pub(crate) origin: Rect,
    tilt: f32,
}

fn launcher_id(command: &str) -> Option<isize> {
    if let Some(index) = command.strip_prefix("launch:") {
        let index = index.parse::<usize>().ok()?;
        return isize::try_from(index).ok()?.checked_add(1)?.checked_neg();
    }
    command.strip_prefix("activate:")?.parse().ok()
}

fn destination(
    source: usize,
    pointer: (f32, f32),
    edge: BarEdge,
    siblings: impl Iterator<Item = (usize, Rect)>,
) -> usize {
    let cursor = edge.axes(pointer.0, pointer.1).0;
    let mut last = None;
    for (index, rect) in siblings.filter(|(idx, _)| *idx != source) {
        let before = index - usize::from(index > source);
        if cursor
            < edge
                .axes(rect.x + rect.width * 0.5, rect.y + rect.height * 0.5)
                .0
        {
            return before;
        }
        last = Some(before + 1);
    }
    last.unwrap_or(source)
}

fn reorder_sample(
    samples: &mut Samples,
    hits: &[Hit],
    bar: Rect,
    id: &str,
    pointer: (f32, f32),
    edge: BarEdge,
) {
    let Some((from, _)) = samples.icon_slot(id) else {
        return;
    };
    let siblings = hits.iter().filter_map(|hit| {
        let name = hit.action.strip_prefix("sample:toggle:")?;
        let r = hit.rect;
        if !bar.contains(r.x + r.width * 0.5, r.y + r.height * 0.5) {
            return None;
        }
        Some((samples.icon_slot(name)?.0, r))
    });
    let to = destination(from, pointer, edge, siblings);
    samples.reorder_icon(from, to);
}

impl Drag {
    pub fn begin(d: &Desktop, hit: &Hit, x: f32, y: f32) -> Option<Self> {
        if d.panel == "start"
            && d.menu.is_none()
            && d.start_page.root()
            && let Some(slot) = hit.action.strip_prefix("startPin:")
        {
            return Some(Self {
                source: Source::StartPin(slot.parse().ok()?),
                origin: hit.rect,
                tilt: 0.,
            });
        }
        if !d.panel.is_empty() || d.menu.is_some() || d.widgets.active() || d.game {
            return None;
        }
        let command = hit.action.as_str();
        let (source, origin) = if let Some(window) = command.strip_prefix("preview:") {
            let card = crate::panels::switcher::preview_card(hit.rect, d.tip_bounds?);
            (Source::Preview(window.parse().ok()?), card)
        } else if let Some(name) = command.strip_prefix("sample:show:") {
            let (_, id) = d.samples.icon_slot(name)?;
            let tip = d
                .tip_bounds
                .filter(|r| r.contains(x, y) && d.tooltip == hop_id(id))?;
            (Source::SamplePreview(id), tip)
        } else if matches!(
            command,
            "prev"
                | "play"
                | "next"
                | "speaker"
                | "playerMute"
                | "volumeInside"
                | "playerVolume"
                | "home:pause"
                | "inside"
        ) || command.starts_with("closeApp:")
            || d.tip_bounds.is_some_and(|r| r.contains(x, y))
        {
            return None;
        } else if let Some((id, bounds)) = d.bar.iter().find(|(_, r)| r.contains(x, y)) {
            if d.cfg.enabled("lockLayout") {
                return None;
            }
            if id == "apps"
                && let Some(name) = command.strip_prefix("sample:toggle:")
            {
                let (_, sample) = d.samples.icon_slot(name)?;
                (Source::Sample(sample), hit.rect)
            } else if id == "apps"
                && let Some(item) = launcher_id(command)
            {
                (Source::Launcher(item), hit.rect)
            } else if id == "menubar"
                || id == "apps" && crate::bar::themes::split(d.cfg.display_theme(d.display))
            {
                return None;
            } else {
                (Source::Group(id.clone()), *bounds)
            }
        } else if d.widgets.at(x, y, d.size.0, d.size.1) == Some("quick")
            && (launcher_id(command).is_some() || command.starts_with("dockMissing:"))
        {
            (Source::Quick, hit.rect)
        } else {
            return None;
        };
        Some(Self {
            source,
            origin,
            tilt: 0.,
        })
    }

    pub fn threshold(&self) -> f32 {
        match self.source {
            Source::StartPin(_) | Source::Group(_) => 9.,
            Source::Launcher(_) | Source::Sample(_) => 5.,
            Source::Preview(_) | Source::SamplePreview(_) => 14.,
            Source::Quick => 6.,
        }
    }

    pub fn follow(&mut self, d: &mut Desktop, hit: &Hit, pointer: (f32, f32), movement: f32) {
        let edge = BarEdge::new(d.cfg.display_position(d.display));
        if !matches!(self.source, Source::Preview(_) | Source::SamplePreview(_)) {
            d.tooltip = None;
        }
        match &self.source {
            Source::StartPin(_) => {}
            Source::Preview(_) | Source::SamplePreview(_) => {
                self.tilt = (movement * 0.4).clamp(-10., 10.)
            }
            Source::Sample(id) => {
                if let Some(bar) = d.panel_rect("apps") {
                    reorder_sample(&mut d.samples, &d.actions, bar, id, pointer, edge);
                }
            }
            Source::Group(id) => {
                if d.tray_count() > 0 {
                    d.cfg.include_tray();
                }
                let order = d.cfg.order();
                let index = |id: &str| order.iter().position(|name| name == id);
                let Some(from) = index(id) else { return };
                let split = crate::bar::themes::split(d.cfg.display_theme(d.display));
                let siblings = d
                    .bar
                    .iter()
                    .filter(|(id, _)| !split || id != "apps")
                    .filter_map(|(id, rect)| Some((index(id)?, *rect)));
                // The top menu is laid out from right to left. Its detached
                // launcher is never a reorder destination for a menu item.
                let to = if split {
                    destination(from, pointer, BarEdge::Top, siblings.rev())
                } else {
                    destination(from, pointer, edge, siblings)
                };
                if from != to {
                    d.cfg.move_island(id, to);
                    d.changed = true;
                }
            }
            Source::Launcher(_) => {
                let Some(from) = d.pinned_slot(&hit.action) else {
                    return;
                };
                let Some(bar) = d.panel_rect("apps") else {
                    return;
                };
                let siblings = d.actions.iter().filter_map(|other| {
                    let r = other.rect;
                    if !bar.contains(r.x + r.width * 0.5, r.y + r.height * 0.5) {
                        return None;
                    }
                    Some((d.pinned_slot(&other.action)?, r))
                });
                let to = destination(from, pointer, edge, siblings).min(d.pins.bar.len() - 1);
                if from != to {
                    let name = d.pins.bar.remove(from);
                    d.pins.bar.insert(to, name);
                    d.changed = true;
                }
            }
            Source::Quick => {
                d.widgets.reorder_pin(
                    self.origin.x + self.origin.width * 0.5,
                    pointer.0,
                    d.size.0,
                    d.size.1,
                );
                d.changed = true;
            }
        }
    }

    pub fn key(&self, d: &Desktop) -> Option<String> {
        Some(match &self.source {
            Source::StartPin(_) => return None,
            Source::Group(id) => format!("bar:{id}"),
            Source::Launcher(id) => format!("launcher:{id}"),
            Source::Sample(id) => format!("launcher:example-{id}"),
            Source::SamplePreview(id) => format!("tip:{}", hop_id(id)?),
            Source::Preview(id) => format!("tip:{id}"),
            Source::Quick => format!("dock:{}", d.widgets.dragged_pin_name()?),
        })
    }
}

pub fn decorate(d: &mut Desktop, view: &mut View) {
    if let Some(key) = d.dropped.take()
        && let Some(layer) = view.layers.iter_mut().find(|l| l.key == key)
    {
        layer.drop_id = 1;
    }
    let Some(press) = d.pressed.as_ref().filter(|press| press.dragged) else {
        return;
    };
    let Some(drag) = press.drag.as_ref() else {
        return;
    };
    if let Source::StartPin(slot) = drag.source {
        crate::panels::start::folders::ghost(d, view, slot, press.last);
        return;
    }
    let Some(key) = drag.key(d) else { return };
    let Some(index) = view.layers.iter().position(|l| l.key == key) else {
        return;
    };
    let bounds = view.layers[index].bounds;
    let dx = press.last.0 - press.start.0 + drag.origin.x - bounds.x
        + (drag.origin.width - bounds.width) * 0.5;
    let dy = press.last.1 - press.start.1 + drag.origin.y - bounds.y
        + (drag.origin.height - bounds.height) * 0.5;
    let group = view.layers[index].wave.map(|wave| wave.centre);
    if let Source::Preview(id) = drag.source
        && let Some(tile) = view.previews.iter_mut().find(|p| p.window == id)
    {
        // Transfer the existing DWM image to the ghost. A stale or denied
        // source leaves the card's own label and icon visible.
        tile.bounds.x += dx;
        tile.bounds.y += dy;
        tile.clip = Rect::new(0., 0., view.width, view.height);
    }
    // Markers are painted immediately behind their launcher. Include only
    // its own marker, never an adjacent icon or another island.
    let first = index
        .checked_sub(1)
        .filter(|&i| {
            key.strip_prefix("launcher:")
                .is_some_and(|id| view.layers[i].key.strip_prefix("marker:") == Some(id))
        })
        .unwrap_or(index);
    for i in first..view.layers.len() {
        let layer = &mut view.layers[i];
        if i > index
            && (!matches!(drag.source, Source::Group(_))
                || group.is_none()
                || layer.wave.map(|wave| wave.centre) != group)
        {
            break;
        }
        let mut ghost = layer.clone();
        layer.dimmed = true;
        ghost.key.insert_str(0, "drag:");
        ghost.bounds.x += dx;
        ghost.bounds.y += dy;
        ghost.wave = None;
        ghost.fade_right = None;
        if matches!(drag.source, Source::Quick) {
            // The viewport clips the source at the dock edge, never the ghost.
            for item in &mut ghost.items {
                item.clip = None;
            }
        }
        ghost.effect = Effect::Ghost { tilt: drag.tilt };
        view.layers.push(ghost);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locking_the_bar_blocks_reordering_without_locking_window_previews() {
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        let rect = Rect::new(10., 20., 98., 44.);
        d.bar = vec![("apps".into(), rect)];
        let mut hit = Hit {
            rect,
            action: "launch:0".into(),
        };
        assert!(Drag::begin(&d, &hit, 12., 30.).is_some());
        d.cfg.toggle("lockLayout");
        assert!(Drag::begin(&d, &hit, 12., 30.).is_none());
        hit.action = "start".into();
        assert!(Drag::begin(&d, &hit, 12., 30.).is_none());
        hit.action = "preview:42".into();
        d.tip_bounds = Some(rect);
        assert!(Drag::begin(&d, &hit, 12., 30.).is_some());
    }

    #[test]
    fn reorder_uses_sibling_centres_and_ignores_the_source() {
        let slots = || (0..4).map(|index| (index, Rect::new(index as f32 * 50., 0., 40., 40.)));
        for edge in [BarEdge::Bottom, BarEdge::Top, BarEdge::Left, BarEdge::Right] {
            let to = |source, point| {
                let items = slots().map(|(index, r)| {
                    let (x, y) = edge.axes(r.x, r.y);
                    (index, Rect::new(x, y, r.width, r.height))
                });
                destination(source, edge.axes(point, 300.), edge, items)
            };
            assert_eq!(to(0, 69.), 0);
            assert_eq!(to(0, 70.), 1);
            assert_eq!(to(2, 19.), 0);
            assert_eq!(to(3, 70.), 2);
            assert_eq!(to(1, 1000.), 3);
            assert_eq!(destination(4, (1000., 300.), edge, std::iter::empty()), 4);
        }
    }

    #[test]
    fn preview_drags_use_independent_thresholds_and_only_example_siblings() {
        let bar = Rect::new(0., 0., 360., 44.);
        let drag = |source| Drag {
            source,
            origin: bar,
            tilt: 0.,
        };
        assert_eq!(drag(Source::Sample("firefox")).threshold(), 5.);
        assert_eq!(drag(Source::SamplePreview("firefox")).threshold(), 14.);
        let mut samples = Samples::default();
        samples.command("open");
        let hit = |x, action: &str| Hit {
            rect: Rect::new(x, 0., 40., 44.),
            action: action.into(),
        };
        let hits = [
            hit(0., "start"),
            hit(40., "sample:toggle:firefox"),
            hit(80., "sample:toggle:files"),
            hit(120., "activate:100"),
            hit(160., "launch:2"),
            hit(200., "sample:show:player"),
            hit(500., "sample:toggle:terminal"),
        ];
        reorder_sample(
            &mut samples,
            &hits,
            bar,
            "firefox",
            (99., 20.),
            BarEdge::Bottom,
        );
        assert_eq!(samples.icon_slot("firefox"), Some((0, "firefox")));
        reorder_sample(
            &mut samples,
            &hits,
            bar,
            "firefox",
            (100., 20.),
            BarEdge::Bottom,
        );
        assert_eq!(samples.icon_slot("firefox"), Some((1, "firefox")));
        reorder_sample(
            &mut samples,
            &hits,
            bar,
            "firefox",
            (600., 20.),
            BarEdge::Bottom,
        );
        assert_eq!(samples.icon_slot("firefox"), Some((1, "firefox")));
        assert_eq!(samples.active(), Some("firefox"));
    }

    #[test]
    fn only_launcher_commands_produce_a_drag_identity() {
        assert_eq!(launcher_id("launch:0"), Some(-1));
        assert_eq!(launcher_id("activate:311"), Some(311));
        for action in [
            "playerVolume",
            "play",
            "launch:-1",
            "preview:311",
            "sample:toggle:firefox",
            "sample:show:player",
            "speaker",
            "start",
        ] {
            assert_eq!(launcher_id(action), None);
        }
    }
}
