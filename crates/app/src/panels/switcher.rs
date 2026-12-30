use crate::{desktop::Desktop, settings::Settings};
use glass_platform::sources::{Track, Window, is_spotify};
use glass_ui::view::{Backdrop, Effect, IconSource, Rect, SwitchGrid, View};
use std::cell::RefCell;

pub(crate) const ASPECT: f32 = 1.76;
const HEADER: f32 = 32. + 12.;
const PADDING: f32 = 18.;
const INSET: f32 = 5.;
const GUTTER: f32 = 8.;

fn tile_gap(screen: f32) -> f32 {
    if screen <= 680. { 4. } else { 8. }
}

#[derive(Default)]
struct Matches {
    query: String,
    display: Option<isize>,
    indices: Vec<usize>,
}

// Host::switch_target can be called after an edit but before a draw. It only
// borrows Desktop, so populate the same index lazily for every consumer.
#[derive(Default)]
pub(crate) struct Filter(RefCell<Matches>);

fn matches_query(app: &str, title: &str, query: &str, text: &mut String) -> bool {
    if query.is_empty() {
        return true;
    }
    text.clear();
    text.push_str(app);
    text.push(' ');
    text.push_str(title);
    if text.is_ascii() {
        text.make_ascii_lowercase();
        text.contains(query)
    } else {
        text.to_lowercase().contains(query)
    }
}

fn indices(d: &Desktop) -> impl ExactSizeIterator<Item = usize> + '_ {
    let cache = &d.switch_filter.0;
    let display = d
        .display
        .filter(|_| d.cfg.enabled("switchHere"))
        .map(|m| m.id);
    let matches = if d.query.is_empty() && display.is_none() {
        None
    } else {
        if cache.borrow().query != d.query || cache.borrow().display != display {
            let query = d.query.to_lowercase();
            let mut text = String::new();
            let mut result = cache.borrow_mut();
            result.query.clone_from(&d.query);
            result.display = display;
            result.indices.clear();
            result
                .indices
                .extend(d.windows.iter().enumerate().filter_map(|(i, w)| {
                    (display.is_none_or(|id| w.display == Some(id))
                        && matches_query(&w.app, &w.title, &query, &mut text))
                    .then_some(i)
                }));
        }
        Some(cache.borrow())
    };
    let len = matches
        .as_ref()
        .map_or(d.windows.len(), |m| m.indices.len());
    (0..len).map(move |i| matches.as_ref().map_or(i, |m| m.indices[i]))
}

pub fn filtered(d: &Desktop) -> impl ExactSizeIterator<Item = &Window> {
    indices(d).map(|index| &d.windows[index])
}

pub fn count(d: &Desktop) -> usize {
    indices(d).len()
}

pub(crate) fn replace_windows(d: &mut Desktop, windows: Vec<Window>) {
    let selected = d.selected;
    let previous_index = indices(d).nth(selected);
    let previous = std::mem::replace(&mut d.windows, windows);
    d.switch_filter = Filter::default();
    // A title may change without changing the target. A reused HWND may not.
    d.selected = previous_index
        .and_then(|i| filtered(d).position(|other| previous[i].same_target(other)))
        .unwrap_or_else(|| selected.min(count(d).saturating_sub(1)));
    if selected != d.selected {
        d.scroll = scroll_to_selected(d);
    }
}

pub fn columns(width: f32, count: usize) -> usize {
    count.clamp(1, if width < 610. { 2 } else { 3 })
}

struct Grid {
    columns: usize,
    gap: f32,
    width: f32,
    height: f32,
    content: f32,
}

impl Grid {
    fn new(screen: f32, panel: f32, count: usize) -> Self {
        let columns = columns(screen, count);
        let gap = tile_gap(screen);
        let available = panel - 2. * (PADDING + INSET) - GUTTER;
        let width = ((available - gap * (columns - 1) as f32) / columns as f32).max(1.);
        let height = 49. + (width - 16.).max(0.) / ASPECT;
        let rows = count.div_ceil(columns);
        let content = 2. * INSET
            + if rows == 0 {
                78.
            } else {
                rows as f32 * (height + gap) - gap
            };
        Self {
            columns,
            gap,
            width,
            height,
            content,
        }
    }

    fn tile(&self, area: Rect, index: usize, scroll: f32) -> Rect {
        area.at(
            INSET + (index % self.columns) as f32 * (self.width + self.gap),
            INSET + (index / self.columns) as f32 * (self.height + self.gap) - scroll,
            self.width,
            self.height,
        )
    }

    fn selection_grid(
        &self,
        view: &View,
        area: Rect,
        scroll: f32,
        count: usize,
        selected: usize,
    ) -> Option<SwitchGrid> {
        if !view.motion || view.calm || count == 0 || self.width <= 50. || self.height <= 50. {
            return None;
        }
        let panel = view.layers.last()?.bounds;
        let clip = Rect::new(area.x - panel.x, area.y - panel.y, area.width, area.height);
        Some(SwitchGrid {
            first: self.tile(clip, 0, scroll),
            clip,
            gap: self.gap,
            columns: self.columns,
            count,
            selected,
        })
    }

    fn reveal(&self, index: usize, viewport: f32, scroll: f32) -> f32 {
        let top = INSET + (index / self.columns) as f32 * (self.height + self.gap);
        let min = top + self.height - viewport;
        scroll
            .clamp(min.min(top), top)
            .clamp(0., (self.content - viewport).max(0.))
    }
}

fn nominal_width(count: usize) -> f32 {
    (count as f32 * 320. + 28.).clamp(360., 1020.)
}

pub fn size(d: &Desktop, screen: f32) -> (f32, f32) {
    let count = count(d);
    let nominal = nominal_width(count);
    let grid = Grid::new(screen, super::page_width(d, nominal), count);
    (nominal, (grid.content + HEADER + 2. * PADDING).ceil())
}

pub fn scroll_to_selected(d: &Desktop) -> f32 {
    let count = count(d);
    let nominal = nominal_width(count);
    // Reverse entry runs before placement, when panel_bounds can describe another panel.
    // Match the frame's rounding before View::page unprojects the dimensions.
    let zoom = super::page_zoom(d, nominal);
    let logical = |length: f32| (length * zoom).ceil() * zoom.recip();
    let width = logical(super::page_width(d, nominal));
    let viewport = logical(super::page_height(d, nominal, 90.)) - HEADER - 2. * PADDING;
    Grid::new(d.size.0, width, count).reveal(
        d.selected.min(count.saturating_sub(1)),
        viewport.max(1.),
        d.scroll,
    )
}

fn switch_tint(cfg: &Settings) -> f32 {
    let opacity = cfg.opacity("switch") as f32 / 100.;
    if cfg.text("background") == "Solid" {
        opacity
    } else {
        opacity * (cfg.number("switchTint") as f32 / 100.)
    }
}

// Keep contrast local to the text strips rather than dimming every window.
fn label_opacity(tint: f32) -> f32 {
    if tint >= 0.68 {
        0.
    } else {
        (0.68 - tint) / (1. - tint)
    }
}

pub(super) fn surface(
    v: &mut View,
    r: Rect,
    effect: Effect,
    overlay: bool,
    cfg: &Settings,
    shadow: f32,
) {
    v.hits.clear();
    v.clip(None);
    let desktop = Rect::new(0., 0., v.width, v.height);
    // A full-screen dimmer belongs to the preview. On the desktop the window
    // region would cut it down to a dark strip around each glass surface.
    if !overlay {
        v.layer("shade", desktop);
        v.effect(Effect::Shade);
        v.rect(desktop, 0., 0x06070a, 0.38);
    }
    v.hit(desktop, "close");
    v.layer("panel:switch", r);
    v.effect(effect);
    v.glass(r, 24., switch_tint(cfg), shadow);
    // Generic glass ties blur to opacity. Here even a completely clear tint
    // can carry frost, while the global 0% override removes both effects.
    let factor = cfg.number("switchBlur") as f32 / 100.;
    if let Some(layer) = v.layers.last_mut() {
        layer.backdrop = v
            .blur
            .filter(|&blur| {
                blur > 0.
                    && factor > 0.
                    && cfg.opacity("switch") > 0
                    && cfg.text("background") != "Solid"
            })
            .map(|blur| Backdrop {
                bounds: Rect::new(0., 0., r.width, r.height),
                radius: layer.radius,
                deviation: blur * factor,
                saturation: 1. + 0.42 * factor,
            });
    }
}

fn thumbnail(v: &mut View, window: &Window, icon: IconSource, r: Rect, clip: Rect) {
    // Paint a labelled fallback beneath the live surface. Carry the viewport
    // separately so DWM can crop a scrolling tile without rescaling the video.
    let side = (r.height - 24.).clamp(16., 36.);
    let top = ((r.height - side - 22.) / 2.).max(0.);
    v.app_icon(
        r.at((r.width - side) / 2., top, side, side),
        icon,
        &window.app,
    );
    v.center(
        r.at(6., top + side + 2., r.width - 12., 20.),
        &window.title,
        12.,
        v.dim,
        false,
    );
    let visible = r.intersection(clip);
    if visible.width > 0. && visible.height > 0. {
        v.previews.push(glass_ui::view::Preview {
            window: window.id,
            owner: window.preview_identity(),
            bounds: r,
            clip,
        });
    }
}

fn selection(v: &mut View, tile: Rect, clip: Rect, id: isize) {
    v.layer("switch:selection", tile);
    v.effect(Effect::Selection);
    if let Some(layer) = v.layers.last_mut() {
        layer.revision = id as u64;
    }
    v.clip(Some(clip));
    v.outline(tile.inset(1.), 13., v.liquid_outline(), 1., 2.);
    v.clip(None);
}

fn draw_tile(
    v: &mut View,
    d: &Desktop,
    window: &Window,
    index: usize,
    tile: Rect,
    area: Rect,
    label: f32,
) -> Rect {
    let chosen = index == d.selected;
    let icon = d.apps.window_icon(window);
    let id = window.id;
    let key = format!("tile:{id}");
    let hover = v.fade(&key, v.over(tile.intersection(area)));
    let r = v.ease_press(tile, &key, 0.97);
    v.rect(r, 16., v.ink, hover * 0.065);
    if chosen && (!v.motion || v.calm) {
        v.outline(r.inset(1.), 13., v.liquid_outline(), 1., 2.);
    }
    v.button_hit(tile, format!("activate:{id}"), 14.);

    let gap = tile_gap(v.width);
    v.rect(r.at(5., 4., r.width - 10., 32.), 11., v.base, label);
    let close = r.at(r.width - 40., 4., 32., 32.);
    let title_x = 31. + gap;
    let mut end = close.x - r.x - gap;
    if gap > 4. {
        v.center(
            r.at(end - 24., 4., 24., 32.),
            (index + 1).to_string(),
            12.,
            if chosen { v.accent_text() } else { v.dim },
            chosen,
        );
        end -= 24. + gap;
    }
    v.app_icon(r.at(11., 10., 20., 20.), icon, &window.app);
    v.text(
        r.at(title_x, 4., end - title_x, 32.),
        &window.title,
        13.,
        if chosen { v.ink } else { v.dim },
        chosen,
    );
    v.tool(close, '\u{E711}', format!("closeApp:{id}"));
    let preview = r.at(8., 41., r.width - 16., r.height - 49.);
    let card = if v.light_surface() { 0.46 } else { 0.065 };
    v.rect(preview, 11., 0xffffff, card);
    thumbnail(v, window, icon, preview, area);
    r
}

pub fn draw(d: &mut Desktop, v: &mut View, r: Rect) {
    let count = count(d);
    let grid = Grid::new(d.size.0, r.width, count);
    let body = r.inset(PADDING);
    let area = body.at(0., HEADER, body.width, body.height - HEADER);
    d.selected = d.selected.min(count.saturating_sub(1));
    d.max_scroll = (grid.content - area.height).max(0.);
    d.scroll = d.scroll.clamp(0., d.max_scroll);
    v.switch_grid = grid.selection_grid(v, area, d.scroll, count, d.selected);

    let label = label_opacity(switch_tint(&d.cfg));
    v.rect(body.at(0., -2., body.width, 36.), 12., v.base, label);
    v.icon(body.at(6., 0., 14., 32.), '\u{E721}', 14., v.ink);
    let field = body.at(32., 0., body.width - 172., 32.);
    v.hit(field, "query");
    v.entry_text("query", field, &d.query, "Type to filter windows", 15.);
    v.text(
        body.at(body.width - 126., 0., 76., 32.),
        if d.cfg.enabled("altKey") {
            "Alt + Tab"
        } else {
            "Enter"
        },
        12.,
        v.dim,
        false,
    );
    v.tool(body.at(body.width - 38., 0., 32., 32.), '\u{E711}', "close");
    if count == 0 {
        let width = area.width.min(174.);
        v.rect(
            area.at(
                (area.width - width) / 2.,
                area.height / 2. - 16.,
                width,
                32.,
            ),
            11.,
            v.base,
            label,
        );
        v.center(area, "No matching windows", 13., v.dim, false);
        return;
    }

    v.clip(Some(area));
    let mut selected = None;
    for (index, window) in filtered(d).enumerate() {
        let tile = grid.tile(area, index, d.scroll);
        if tile.y >= area.y + area.height {
            break;
        }
        if tile.y + tile.height <= area.y {
            continue;
        }
        let r = draw_tile(v, d, window, index, tile, area, label);
        if index == d.selected {
            selected = Some((r, window.id));
        }
    }
    if d.max_scroll > 0. {
        let height = area.height * area.height / grid.content;
        v.rect(
            area.at(
                area.width - 5.,
                (area.height - height) * d.scroll / d.max_scroll,
                4.,
                height,
            ),
            2.,
            v.ink,
            0.16,
        );
    }
    v.clip(None);
    if v.motion
        && !v.calm
        && v.switch_grid.is_none()
        && let Some((tile, id)) = selected
    {
        selection(v, tile, area, id);
    }
}

pub(crate) fn tip_bounds(
    screen: f32,
    anchor: Rect,
    title: &str,
    preview: bool,
    transport: bool,
) -> Rect {
    let width = if preview {
        264.
    } else {
        (title.chars().count() as f32 * 7. + 26.).min(450.)
    };
    let width = width.min(screen * 0.94);
    let height = if preview {
        51. + (width - 20.) / ASPECT + if transport { 38. } else { 0. }
    } else {
        35.
    };
    place_tip(screen, anchor, width, height)
}

fn place_tip(screen: f32, anchor: Rect, width: f32, height: f32) -> Rect {
    let x = (anchor.x + (anchor.width - width) / 2.).clamp(6., (screen - width - 6.).max(6.));
    let above = anchor.y - height - 12.;
    let y = if above < 8. {
        anchor.y + anchor.height + 9.
    } else {
        above
    };
    Rect::new(x, y, width, height)
}

struct PreviewStrip {
    bounds: Rect,
    page: usize,
    pages: usize,
    capacity: usize,
    width: f32,
}

impl PreviewStrip {
    fn new(screen: f32, anchor: Rect, count: usize, page: usize, music: bool) -> Self {
        // Keep one row, bounding the number of live DWM surfaces on ultrawide displays.
        let available = screen * 0.94;
        let limit = ((available / 176.) as usize).clamp(1, 10);
        let nav = if count > limit { 64. } else { 0. };
        let capacity = (((available - nav) / 176.) as usize)
            .clamp(1, limit)
            .min(count);
        let pages = count.div_ceil(capacity);
        let width = ((available - nav) / capacity as f32).min(264.);
        let height = 51. + (width - 20.) / ASPECT + if music { 38. } else { 0. };
        let bounds = place_tip(screen, anchor, width * capacity as f32 + nav, height);
        Self {
            bounds,
            page: page.min(pages - 1),
            pages,
            capacity,
            width,
        }
    }

    fn card(&self, index: usize) -> Rect {
        let inset = if self.pages > 1 { 32. } else { 0. };
        self.bounds.at(
            inset + index as f32 * self.width,
            0.,
            self.width,
            self.bounds.height,
        )
    }

    fn navigation(&self, v: &mut View) {
        if self.pages == 1 {
            return;
        }
        let r = self.bounds;
        for (x, glyph, direction, page, label) in [
            (
                0.,
                '\u{E76B}',
                "Previous",
                (self.page + self.pages - 1) % self.pages,
                "Previous windows",
            ),
            (
                r.width - 32.,
                '\u{E76C}',
                "Next",
                (self.page + 1) % self.pages,
                "Next windows",
            ),
        ] {
            let cmd = format!("tip{direction}:{page}");
            if v.collect_access {
                v.labels.insert(cmd.clone(), label.into());
            }
            v.tool(r.at(x, (r.height - 32.) / 2., 32., 32.), glyph, cmd);
        }
    }
}

pub(crate) fn preview_card(preview: Rect, strip: Rect) -> Rect {
    Rect::new(preview.x - 10., strip.y, preview.width + 20., strip.height)
}

fn draw_preview(v: &mut View, d: &Desktop, window: &Window, card: Rect, strip: Rect) {
    let id = window.id;
    let icon = d.apps.window_icon(window);
    v.app_icon(card.at(10., 13.5, 17., 17.), icon, &window.app);
    v.text(
        card.at(35., 6., card.width - 85., 32.),
        &window.title,
        13.,
        v.ink,
        true,
    );
    v.tool(
        card.at(card.width - 42., 6., 32., 32.),
        '\u{E711}',
        format!("closeApp:{id}"),
    );
    let image = card.at(10., 41., card.width - 20., (card.width - 20.) / ASPECT);
    v.rect(image, 8., v.base, 0.9);
    thumbnail(v, window, icon, image, strip);
    v.hit(image, format!("preview:{id}"));
}

fn transport(v: &mut View, d: &Desktop, r: Rect, track: &Track) {
    super::player::transport_row(
        v,
        r.at((r.width - 112.) / 2., r.height - 42., 32., 32.),
        40.,
        track,
        d.home.seek_preview,
        d.cfg.enabled("mediaProgress"),
    );
}

fn permits_transport(window: &Window, source: &str, local: bool) -> bool {
    !local && window.icon_name().is_some_and(is_spotify) && is_spotify(source)
}

pub fn tooltip(d: &Desktop, v: &mut View) {
    let Some(id) = d.tooltip else { return };
    let dragging = d.pressed.as_ref().is_some_and(|press| press.dragged);
    let mut dragged = None;
    if dragging {
        let Some(drag) = d.pressed.as_ref().and_then(|p| p.drag.as_ref()) else {
            return;
        };
        match &drag.source {
            crate::drag::Source::Preview(target) => dragged = Some((*target, drag.origin)),
            crate::drag::Source::SamplePreview(name)
                if crate::desktop::samples::hop_id(name) == Some(id) => {}
            _ => return,
        }
    }
    let prior_hits = v.hits.len();
    if d.samples.tooltip(v, id, &d.cfg) {
        if dragging {
            v.hits.truncate(prior_hits);
        }
        return;
    }
    let action = if id == 0 {
        "start".into()
    } else if id < 0 {
        format!("launch:{}", id.unsigned_abs() - 1)
    } else {
        format!("activate:{id}")
    };
    let Some(anchor) = v
        .hits
        .iter()
        .rev()
        .find(|h| {
            h.action == action
                && d.panel_rect("apps")
                    .is_some_and(|r| r.contains(h.rect.x + 1., h.rect.y + 1.))
        })
        .map(|h| h.rect)
    else {
        return;
    };
    let rail = d
        .panel_rect("apps")
        .filter(|_| crate::bar::themes::vertical(&d.cfg));
    let available = rail.map_or(v.width, |r| {
        (v.width - r.width - r.x.min(v.width - r.x - r.width) - 18.).max(90.)
    });
    let position = |popup| {
        rail.map_or(popup, |r| {
            crate::bar::themes::beside(
                (v.width, v.height),
                r,
                anchor.y + anchor.height * 0.5,
                popup,
            )
        })
    };
    let Some(window) = d.windows.iter().find(|w| w.id == id) else {
        if !d.cfg.enabled("labels") {
            return;
        }
        let title = if id == 0 {
            "Start"
        } else if id < 0
            && let Some(name) = d.apps.get(id.unsigned_abs() - 1)
        {
            name
        } else {
            return;
        };
        let r = position(tip_bounds(available, anchor, title, false, false));
        tip_background(d, v, id, r, 14.);
        v.center(r.inset(2.), title, 12.5, v.ink, false);
        return;
    };
    let track = d
        .track
        .as_ref()
        .filter(|t| permits_transport(window, &t.source, d.local.active()));
    if let Some((target, card)) = dragged {
        if let Some(source) = d.windows.iter().find(|w| w.id == target) {
            tip_background(d, v, target, card, 18.);
            draw_preview(v, d, source, card, card);
            if let Some(track) = track {
                transport(v, d, card, track);
            }
        }
        v.hits.truncate(prior_hits);
        return;
    }

    let group = crate::bar::preview_group(d, &d.windows, window);
    let mut strip = PreviewStrip::new(
        available,
        anchor,
        group.clone().count().max(1),
        d.tip_page,
        track.is_some(),
    );
    strip.bounds = position(strip.bounds);
    let mut cards = group.skip(strip.page * strip.capacity).take(strip.capacity);
    // A live-only pin can point at one off-display window with no local group.
    let first = cards.next().unwrap_or(window);
    let r = strip.bounds;
    tip_background(d, v, first.id, r, 18.);
    v.preview_motion(r, anchor);
    v.hit(r, "inside");
    for (index, target) in std::iter::once(first).chain(cards).enumerate() {
        let card = strip.card(index);
        draw_preview(v, d, target, card, r);
        v.preview_focus(card);
    }
    strip.navigation(v);
    if let Some(track) = track {
        transport(v, d, r, track);
    }
}

fn tip_background(d: &Desktop, v: &mut View, key: isize, r: Rect, radius: f32) {
    v.layer(format!("tip:{key}"), r);
    v.effect(Effect::Popup {
        quick: false,
        pivot: 0.5,
    });
    let opacity =
        (d.cfg.number("tint") as f32 / 100.).max(if v.light_surface() { 0.76 } else { 0.77 });
    v.glass(r, radius, opacity, d.shadow());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_transport_requires_spotify_identity_on_both_sides() {
        let mut caption = Window::caption_fixture("Spotify");
        assert!(!permits_transport(&caption, "Spotify", false));
        caption.title = "Song".into();
        assert!(!permits_transport(&caption, "Spotify", false));
        let mut window = Window::fixture();
        window.app = "Spotify".into();
        window.title = "Track".into();
        assert!(permits_transport(&window, "Spotify.exe", false));
        assert!(!permits_transport(&window, "Spotify", true));
        assert!(!permits_transport(&window, "Firefox.exe", false));
        window.app = "Firefox".into();
        assert!(!permits_transport(&window, "Spotify", false));
    }

    #[test]
    fn calculator_previews_share_artwork_and_keep_each_real_window_target() {
        use glass_ui::view::Paint;
        let mut d = Desktop::new();
        d.apps = vec!["Calculator".to_owned()].into();
        let area = Rect::new(0., 0., 600., 220.);
        for switcher in [true, false] {
            let mut v = View::new(600., 220., (-1., -1.), false);
            v.layer("cards", area);
            for index in 0..2 {
                let mut window = Window::fixture();
                window.id = 71 + index as isize;
                window.app = "Calculator".into();
                window.title = format!("Calculator {index}");
                let tile = area.at(index as f32 * 300., 0., 290., 220.);
                if switcher {
                    draw_tile(&mut v, &d, &window, index, tile, area, 1.);
                } else {
                    draw_preview(&mut v, &d, &window, tile, area);
                }
                assert_eq!(v.previews[index].window, window.id);
                for command in ["closeApp", if switcher { "activate" } else { "preview" }] {
                    let action = format!("{command}:{}", window.id);
                    assert!(v.hits.iter().any(|h| h.action == action));
                }
            }
            let icons = v
                .layers
                .iter()
                .flat_map(|l| &l.items)
                .filter_map(|item| match &item.paint {
                    Paint::AppIcon(id, ..) => Some(*id),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(
                icons,
                [71, 71, 72, 72].map(|id| IconSource::for_window(-1, id))
            );
        }
    }

    #[test]
    fn desktop_switcher_samples_the_theme_without_a_masked_dimmer() {
        use glass_ui::view::Paint;
        let mut cfg = Settings::default();
        cfg.set_number("tint", 42);
        let r = Rect::new(180., 100., 650., 380.);
        let popup = Effect::Popup {
            quick: true,
            pivot: 0.5,
        };
        for base in [0x161619, 0xf9f8f5] {
            let mut v = View::new(1024., 768., (-1., -1.), true);
            v.base = base;
            v.blur = Some(31.);
            surface(&mut v, r, popup, true, &cfg, 0.65);
            assert_eq!(v.layers.len(), 1);
            let layer = &v.layers[0];
            assert_eq!(layer.key, "panel:switch");
            assert!(
                matches!(layer.items[0].paint, Paint::Fill(24., rgb, opacity)
                if rgb == base && (opacity - 0.231).abs() < 0.001)
            );
            assert!((layer.backdrop.unwrap().deviation - 9.92).abs() < 0.001);
            assert_eq!(v.blur, Some(31.));
            assert_eq!(v.hits[0].action, "close");
        }
        cfg.toggle("unifiedOpacity");
        cfg.set_number("sharedOpacity", 0);
        let mut v = View::new(1024., 768., (-1., -1.), false);
        surface(&mut v, r, popup, true, &cfg, 0.65);
        assert!(v.layers[0].items.is_empty());
        assert!(v.layers[0].backdrop.is_none());
        assert_eq!(v.layers[0].shadow, 0.);
        cfg.toggle("unifiedOpacity");
        cfg.set_text("background", "Solid");
        v.reset(1024., 768., (-1., -1.), false);
        surface(&mut v, r, popup, false, &cfg, 0.65);
        assert!(matches!(v.layers[0].effect, Effect::Shade));
        assert!(v.layers[1].backdrop.is_none());
        assert!(matches!(v.layers[1].items[0].paint, Paint::Fill(_, _, 1.)));
    }

    #[test]
    fn switcher_blur_and_tint_are_independent_and_only_labels_need_extra_contrast() {
        let mut cfg = Settings::default();
        let r = Rect::new(20., 10., 540., 320.);
        let popup = Effect::Popup {
            quick: true,
            pivot: 0.5,
        };
        let mut v = View::new(800., 600., (-1., -1.), false);
        for (blur, tint) in [(32, 55), (100, 0), (0, 100), (0, 0)] {
            cfg.set_number("switchBlur", blur);
            cfg.set_number("switchTint", tint);
            v.reset(800., 600., (-1., -1.), false);
            v.blur = Some(28.);
            surface(&mut v, r, popup, true, &cfg, 0.65);
            let layer = &v.layers[0];
            assert_eq!(layer.items.is_empty(), tint == 0);
            let deviation = layer.backdrop.map_or(0., |area| area.deviation);
            assert!((deviation - 28. * blur as f32 / 100.).abs() < 0.001);
            let opacity = switch_tint(&cfg);
            assert!((opacity - 0.58 * tint as f32 / 100.).abs() < 0.001);
            assert!((opacity + (1. - opacity) * label_opacity(opacity) - 0.68).abs() < 0.001);
        }
        assert_eq!(label_opacity(1.), 0.);
    }

    #[test]
    fn filter_spans_the_application_name_and_title() {
        let mut text = String::new();
        assert!(matches_query("App", "New Tab", "app new", &mut text));
        assert!(matches_query("App", "New Tab", "tab", &mut text));
        assert!(!matches_query("App", "New Tab", "other", &mut text));
        assert!(matches_query("Player", "Épisode", "épisode", &mut text));
        assert!(!matches_query("App", "Tab", "épisode", &mut text));
    }

    #[test]
    fn filtering_before_draw_keeps_navigation_grid_and_preview_targets_together() {
        use glass_platform::Host;
        use glass_ui::view::{Event, Key};

        let mut d = Desktop::new();
        d.size = (1200., 800.);
        d.windows = ["Other", "Épisode 1", "Épisode 2"]
            .into_iter()
            .enumerate()
            .map(|(i, title)| {
                let mut w = Window::fixture();
                w.id = (i + 1) as isize;
                w.title = title.into();
                w
            })
            .collect();
        d.open("switch");
        d.selected = 0;
        d.query = "PLAYER É".into();
        assert_eq!(d.switch_target().unwrap().id, 2);
        let (width, height) = size(&d, d.size.0);
        assert_eq!(width, nominal_width(2));
        d.input(Event::Key(Key::Right, false, false));
        assert_eq!(d.switch_target().unwrap().id, 3);
        for motion in [true, false] {
            let mut v = View::new(1200., 800., (-1., -1.), motion);
            let area = Rect::new(0., 0., width, height);
            v.layer("panel:switch", area);
            draw(&mut d, &mut v, area);
            assert_eq!(v.switch_grid.is_some(), motion);
            if let Some(grid) = v.switch_grid {
                assert_eq!((grid.count, grid.selected), (2, 1));
            }
            assert_eq!(v.previews.len(), 2);
            assert_eq!(v.previews[1].window, 3);
            assert_eq!(v.previews[1].owner, d.windows[2].preview_identity());
            assert!(v.hits.iter().any(|h| h.action == "activate:3"));
        }
        let mut next = d.windows.clone();
        next.swap(0, 2);
        next[0].title = "Épisode 3".into();
        replace_windows(&mut d, next);
        assert_eq!(d.selected, 0);
        assert_eq!(d.switch_target().unwrap().id, 3);
        d.query = " Épisode 1".into();
        assert_eq!(d.switch_target().unwrap().id, 2);
        d.query = "  Épisode 1".into();
        assert!(d.switch_target().is_none());
        d.query.clear();
        assert_eq!(count(&d), 3);
        d.open("");
        assert!(d.switch_filter.0.borrow().indices.is_empty());
    }

    #[test]
    fn switcher_rechecks_changed_titles_and_releases_missing_targets() {
        use glass_platform::Host;

        let mut d = Desktop::new();
        d.windows = vec![Window::fixture()];
        d.open("switch");
        d.query = "track".into();
        assert!(d.switch_target().is_some());
        let mut next = Window::fixture();
        next.title = "Different".into();
        replace_windows(&mut d, vec![next]);
        assert!(d.switch_target().is_none());
        replace_windows(&mut d, vec![Window::fixture()]);
        let current = filtered(&d);
        assert_eq!(count(&d), 1);
        assert_eq!(current.len(), 1);
        drop(current);
        replace_windows(&mut d, Vec::new());
        assert!(d.switch_target().is_none());
    }

    #[test]
    fn count_sets_width_and_narrow_layout_uses_two_columns() {
        assert_eq!(nominal_width(0), 360.);
        assert_eq!(nominal_width(1), 360.);
        assert_eq!(nominal_width(2), 668.);
        assert_eq!(nominal_width(4), 1020.);
        assert_eq!(columns(609., 6), 2);
        assert_eq!(columns(610., 6), 3);
        assert_eq!(columns(1920., 1), 1);
    }

    #[test]
    fn reverse_entry_and_wrap_reveal_the_whole_tile_at_each_breakpoint() {
        for screen in [390., 610., 1920.] {
            let grid = Grid::new(screen, nominal_width(22).min(screen - 16.), 22);
            let area = Rect::new(18., 62., screen - 36., 350.);
            let mut scroll = 0.;
            for index in [21, 0, 4, 17, 16] {
                scroll = grid.reveal(index, area.height, scroll);
                let tile = grid.tile(area, index, scroll);
                assert!(tile.y >= area.y - 0.001);
                assert!(tile.y + tile.height <= area.y + area.height + 0.001);
                assert_eq!(grid.reveal(index, area.height, scroll), scroll);
            }
        }
    }

    #[test]
    fn selection_grid_matches_scrolled_tiles_and_keeps_the_keyboard_target() {
        for (screen, width, columns, gap) in [(600., 520., 2, 4.), (1920., 980., 3, 8.)] {
            let mut v = View::new(screen, 900., (-1., -1.), true);
            let panel = Rect::new(40., 90., width, 480.);
            let area = panel.at(18., 62., width - 36., 400.);
            v.layer("panel:switch", panel);
            let grid = Grid::new(screen, width, 11);
            let scroll = grid.reveal(10, area.height, 0.);
            let selected = grid.selection_grid(&v, area, scroll, 11, 10).unwrap();
            assert_eq!(selected.columns, columns);
            assert_eq!(selected.gap, gap);
            assert_eq!((selected.count, selected.selected), (11, 10));
            assert_eq!(selected.clip, Rect::new(18., 62., width - 36., 400.));
            assert!(selected.first.y + selected.first.height < selected.clip.y);
            for index in 0..selected.count {
                let tile = grid.tile(area, index, scroll);
                let x = selected.first.x + (index % columns) as f32 * (selected.first.width + gap);
                let y = selected.first.y + (index / columns) as f32 * (selected.first.height + gap);
                assert!((x + panel.x - tile.x).abs() < 0.001);
                assert!((y + panel.y - tile.y).abs() < 0.001);
                assert_eq!(
                    (selected.first.width, selected.first.height),
                    (tile.width, tile.height)
                );
            }
        }
    }

    #[test]
    fn selection_grid_defers_to_accessible_or_narrow_fallbacks() {
        let mut v = View::new(800., 600., (0., 0.), true);
        let frame = Rect::new(20., 50., 760., 500.);
        v.layer("panel:switch", frame);
        let grid = Grid::new(v.width, frame.width, 4);
        assert!(grid.selection_grid(&v, frame, 0., 0, 0).is_none());
        let narrow = Grid::new(v.width, 180., 3);
        assert!(narrow.selection_grid(&v, frame, 0., 3, 0).is_none());
        v.calm = true;
        assert!(grid.selection_grid(&v, frame, 0., 4, 0).is_none());
        v.calm = false;
        v.motion = false;
        assert!(grid.selection_grid(&v, frame, 0., 4, 0).is_none());
    }

    #[test]
    fn travelling_selection_uses_one_clipped_noninteractive_layer() {
        let mut v = View::new(800., 600., (0., 0.), true);
        let area = Rect::new(20., 84., 760., 480.);
        v.hit(area, "inside");
        selection(&mut v, Rect::new(80., 50., 200., 152.), area, 7);
        assert_eq!(v.hits.len(), 1);
        assert_eq!(v.hits[0].action, "inside");
        let layer = &v.layers[0];
        assert_eq!(layer.key, "switch:selection");
        assert_eq!(layer.revision, 7);
        assert!(layer.effect == Effect::Selection);
        assert_eq!(layer.items.len(), 1);
        assert_eq!(layer.items[0].clip.unwrap().y, 34.);
        assert!(matches!(
            layer.items[0].paint,
            glass_ui::view::Paint::Outline(_, _, _, 2.)
        ));
    }

    #[test]
    fn preview_strip_pages_stay_on_screen_and_drag_one_card() {
        for width in [390., 1366., 1920., 2560., 5120.] {
            let anchor = Rect::new(width - 55., 860., 42., 44.);
            let strip = PreviewStrip::new(width, anchor, 31, usize::MAX, true);
            assert_eq!(strip.page + 1, strip.pages);
            assert_eq!(strip.pages, 31_usize.div_ceil(strip.capacity));
            assert!(strip.capacity <= 10 && strip.width >= 150.);
            assert!(strip.bounds.x >= 6. && strip.bounds.x + strip.bounds.width <= width - 5.);
            let card = strip.card(strip.capacity - 1);
            let preview = card.at(10., 41., card.width - 20., (card.width - 20.) / ASPECT);
            let drag = preview_card(preview, strip.bounds);
            assert!((drag.x - card.x).abs() < 0.01 && (drag.width - card.width).abs() < 0.01);
            assert!(card.x + card.width <= strip.bounds.x + strip.bounds.width - 31.);
        }
    }

    #[test]
    fn tip_flips_and_clamps_to_the_desktop() {
        let top = tip_bounds(390., Rect::new(0., 8., 42., 44.), "Player", true, true);
        assert_eq!(top.width, 264.);
        assert_eq!(top.x, 6.);
        assert_eq!(top.y, 61.);
        let bottom = tip_bounds(390., Rect::new(345., 460., 42., 44.), "Player", true, false);
        assert_eq!(bottom.x + bottom.width, 384.);
        assert!((bottom.y + bottom.height - 448.).abs() < 0.001);
        assert!((top.height - bottom.height - 38.).abs() < 0.001);
    }
}
