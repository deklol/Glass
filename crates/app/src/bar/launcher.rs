//! Taskbar launcher. Calculate layout once per strip, keep icon transforms in the compositor.
use super::{Desktop, Effect, Rect, Scope, View, launcher_inset, start_icon};
use crate::settings::Settings;
use glass_ui::view::{LauncherLayout, LauncherLens};

struct Strip {
    layout: LauncherLayout,
    slot: f32,
    gap: f32,
    inset: f32,
    divider: f32,
}

impl Strip {
    fn new(cfg: &Settings, count: usize) -> Self {
        let pad = cfg.number("padding") as f32;
        let theme = cfg.text("theme");
        let layout = LauncherLayout::new(cfg.text("position"), theme == "Mac");
        let inset = match theme {
            "Mac" => (pad * 0.7).max(6.),
            "Linux" => (pad * 0.5).max(5.),
            "Drive" => pad,
            _ => launcher_inset(cfg),
        };
        let gap = if matches!(theme, "Mac" | "Linux") {
            cfg.number("spacing") as f32 * 0.5
        } else {
            0.
        };
        Self {
            layout,
            inset,
            gap,
            slot: cfg.number("slot").max(cfg.number("iconSize") + 5) as f32,
            divider: if theme == "Mac" && count > 0 { 10. } else { 0. },
        }
    }

    fn capacity(&self, extent: f32) -> usize {
        let slots =
            (extent - self.inset * 2. - self.divider * 2. + self.gap) / (self.slot + self.gap);
        ((slots + 0.01).floor() as usize).saturating_sub(1)
    }

    fn fit(&mut self, extent: f32, apps: usize) -> usize {
        let slots = self.capacity(extent);
        if apps != 0 && slots == 0 {
            // Keep Start and one scrollable application even on short rails.
            self.divider = 0.;
            self.gap = 0.;
            self.slot = self.slot.min(extent * 0.5);
            self.inset = (extent * 0.5 - self.slot).max(0.);
            1
        } else {
            slots
        }
    }
}

// Measure along the strip, then inward from the screen-facing side. The icon,
// separator, hover face and activity marker share the same coordinate system.
fn place(
    layout: LauncherLayout,
    r: Rect,
    offset: f32,
    inset: f32,
    length: f32,
    thickness: f32,
) -> Rect {
    match layout {
        LauncherLayout::Left => r.at(inset, offset, thickness, length),
        LauncherLayout::Right => r.at(r.width - inset - thickness, offset, thickness, length),
        LauncherLayout::Top | LauncherLayout::TopDock => r.at(offset, inset, length, thickness),
        LauncherLayout::Row | LauncherLayout::Dock => {
            r.at(offset, r.height - inset - thickness, length, thickness)
        }
    }
}

fn search_width(cfg: &Settings) -> f32 {
    if cfg.text("theme") == "Frosted" && !super::themes::vertical(cfg) {
        (cfg.number("size") as f32 * 2.8).clamp(134., 208.)
    } else {
        0.
    }
}

pub(super) fn length(cfg: &Settings, count: usize) -> f32 {
    let strip = Strip::new(cfg, count);
    search_width(cfg)
        + strip.slot
        + count as f32 * (strip.slot + strip.gap)
        + 2. * (strip.inset + strip.divider)
}

#[derive(Clone, Copy)]
enum Tile<'a> {
    Start,
    Sample(&'a str, &'a str, char, u32, bool),
    App(isize, &'a str),
}

pub(super) fn launcher(
    d: &Desktop,
    v: &mut View,
    r: Rect,
    scale: f32,
    apps: &[(isize, &str)],
    sample_count: usize,
) -> usize {
    let cfg = &d.cfg;
    let total = apps.len() + sample_count;
    let mut strip = Strip::new(cfg, total);
    let layout = strip.layout;
    let vertical = layout.vertical();
    let extent = strip.layout.axis(r.width, r.height);
    let across = if vertical { r.width } else { r.height };
    let available = extent / scale - 2. * strip.inset;
    let min_slot = (cfg.number("iconSize") + 5) as f32;
    let room = available - min_slot * (total.min(3) + 1) as f32;
    let search = if room >= 100. && search_width(cfg) > 0. {
        (available - strip.slot * (total + 1) as f32).clamp(100., search_width(cfg))
    } else {
        0.
    };
    if matches!(cfg.text("theme"), "Frosted" | "Metro") && !vertical {
        strip.slot = ((available - search) / (total + 1) as f32).clamp(min_slot, strip.slot);
    }
    let count = strip.fit(extent / scale - search, total);
    let size = cfg.number("iconSize") as f32 * scale;
    let theme = cfg.text("theme");
    let mono = cfg.enabled("mono");
    let indicators = cfg.enabled("appBadges");
    let slot = strip.slot * scale;
    let gap = strip.gap * scale;
    let lens = cfg
        .enabled("magnify")
        .then(|| LauncherLens::for_layout(v, r, scale, cfg.number("zoom"), strip.layout))
        .flatten();
    v.launcher_lenses[LauncherLens::BAR] = lens;
    let first_layer = v.layers.len();
    let skip = d.app_scroll.min(total.saturating_sub(count));
    let overflow = !vertical && v.width < 540. && skip + count < total;
    let start_last = theme == "Linux" && total <= count;
    let split = if strip.divider > 0. {
        apps.iter()
            .position(|(_, name)| !d.pins.bar.iter().any(|pin| pin.eq_ignore_ascii_case(name)))
            .map(|i| i + sample_count)
            .filter(|&i| i > skip && i < skip + count)
    } else {
        None
    };
    let divider = strip.divider * scale;
    let mut next = strip.inset * scale + if split.is_none() { divider * 0.5 } else { 0. };
    if search > 0. {
        let h = across * 0.62;
        let field = r.at(next + slot, (across - h) * 0.5, (search - 7.) * scale, h);
        let glow = v.fade("dockSearch", v.over(field));
        v.rect(
            field,
            h * 0.5,
            0xffffff,
            if v.light_surface() { 0.55 } else { 0.11 } + 0.11 * glow,
        );
        v.outline(field.inset(0.5), h * 0.5, 0xffffff, 0.35, 1.);
        v.icon(
            field.at(9. * scale, 0., 24. * scale, h),
            '\u{e721}',
            15. * scale,
            v.dim,
        );
        v.text(
            field.at(38. * scale, 0., field.width - 45. * scale, h),
            if search > 145. {
                "Search apps and files"
            } else {
                "Search"
            },
            13. * scale,
            v.dim,
            false,
        );
        v.button_hit(field, "dockSearch", h * 0.5);
    }
    if divider > 0. {
        let x = next + slot + (divider + gap) * 0.5;
        let mut separate = |x| {
            v.rect(
                place(layout, r, x, across * 0.18, scale, across * 0.64),
                0.,
                v.ink,
                0.26,
            )
        };
        separate(x);
        if let Some(i) = split {
            separate(x + (i - skip) as f32 * (slot + gap) + divider);
        }
    }
    if start_last && total > 0 {
        let y = extent - next - slot - gap * 0.5;
        v.rect(
            place(layout, r, y, across * 0.18, scale, across * 0.64),
            0.,
            v.ink,
            0.24,
        );
    }
    let examples = d
        .samples
        .icons()
        .map(|(id, name, glyph, color, active)| Tile::Sample(id, name, glyph, color, active));
    let items = examples.chain(apps.iter().map(|&(id, name)| Tile::App(id, name)));
    let items = items.skip(skip).take(count + usize::from(overflow));
    let first = (!start_last).then_some(Tile::Start);
    for (i, tile) in first
        .into_iter()
        .chain(items)
        .chain(start_last.then_some(Tile::Start))
        .enumerate()
    {
        let start = matches!(tile, Tile::Start);
        if start_last && start {
            next = extent - strip.inset * scale - slot;
        } else if i == 1 || i > 1 && split == Some(skip + i - 1) {
            next += divider;
        }
        let hit = place(layout, r, next, 0., slot, across);
        next += slot + gap + if start { search * scale } else { 0. };
        let hovered = v.over(hit) && !v.suppress_lens;
        // Start has its own open/press transform. Use the strip's effective
        // magnification and keep its hover travel smaller than a launching app.
        let zoom = if start && hovered {
            lens.map_or(1., |lens| 1. + (lens.peak - 1.) * 0.4)
        } else {
            1.
        };
        let window = match tile {
            Tile::App(id, _) if id > 0 => d.windows.iter().find(|w| w.id == id),
            _ => None,
        };
        let (key, action, marker) = match tile {
            Tile::Start => ("0".to_owned(), "start".to_owned(), None),
            Tile::Sample(id, name, _, _, active) => {
                let action = format!("sample:toggle:{id}");
                if v.collect_access {
                    v.labels.insert(action.clone(), format!("{name} preview"));
                }
                (format!("example-{id}"), action, Some(active))
            }
            Tile::App(id, name) if id < 0 => {
                let action = format!("launch:{}", -id - 1);
                if v.collect_access {
                    v.labels.insert(action.clone(), format!("Open {name}"));
                }
                (id.to_string(), action, None)
            }
            Tile::App(id, _) => {
                let active = window
                    .filter(|w| Scope::for_bar(cfg, d.display).includes(w.secondary, w.display))
                    .map(|w| w.foreground);
                (id.to_string(), format!("activate:{id}"), active)
            }
        };
        let edge = (if start { size * 0.85 } else { size })
            .min((across - 6. * scale).max(1.))
            .min((slot - 5. * scale).max(1.));
        let offset = if theme == "Mac" { 1.5 * scale } else { 0. };
        let icon = place(
            layout,
            hit,
            (slot - edge) * 0.5,
            (across - edge) * 0.5 + offset,
            edge,
            edge,
        );
        draw_marker(v, hit, &key, (cfg, layout), marker, hovered, scale);
        let surface = if indicators && window.is_some() {
            indicator_surface(icon, hit, scale)
        } else {
            icon
        };
        v.layer(format!("launcher:{key}"), surface);
        v.effect(Effect::Launcher {
            button_height: across,
            hop: d
                .hop
                .filter(|(target, _, _)| match tile {
                    Tile::App(id, _) => *target == id,
                    Tile::Sample(id, ..) => crate::desktop::samples::hop_id(id) == Some(*target),
                    Tile::Start => false,
                })
                .map(|(_, seq, kind)| (seq, kind))
                .or_else(|| match tile {
                    Tile::App(id, _) if d.newly_opened(id) => {
                        Some((0, glass_ui::motion::Hop::Opened))
                    }
                    _ => None,
                }),
            open: start && d.panel == "start",
            zoom,
            pressed: v.pressed == Some(hit),
        });
        if mono && !hovered {
            v.layers.last_mut().unwrap().monochrome = true;
        }
        if let Tile::Sample(id, _, glyph, color, _) = tile {
            v.icon(icon, glyph, size * 0.84, color);
            if let Some(layer) = v
                .layers
                .iter_mut()
                .find(|l| l.key.strip_prefix("sample:") == Some(id))
            {
                layer.effect = Effect::SampleWindow {
                    from: (icon.x, icon.y),
                };
            }
        } else if let Tile::App(id, name) = tile {
            let image = window.map_or_else(|| id.into(), |w| d.apps.window_icon(w));
            v.app_icon(icon, image, name);
            if indicators && let Some(status) = window.and_then(|w| d.badges.get(w)) {
                draw_status(v, icon, surface, scale, status);
            }
        } else {
            start_icon::selected(v, icon, cfg);
        }
        v.hit(hit.intersection(r), action);
    }
    if overflow {
        let end = r.x + r.width;
        for layer in &mut v.layers[first_layer..] {
            layer.fade_right = Some((end - 20. * scale, end));
        }
    }
    skip
}

// Keep the texture centred on the icon and stable as counts change. The hit
// target limits overhang on compact strips and on vertical bars.
fn indicator_surface(icon: Rect, hit: Rect, scale: f32) -> Rect {
    let margin = 7. * scale;
    let dx = margin.min((hit.width - icon.width) * 0.5);
    let dy = margin.min((hit.height - icon.height) * 0.5);
    icon.at(-dx, -dy, icon.width + 2. * dx, icon.height + 2. * dy)
}

fn draw_status(
    v: &mut View,
    icon: Rect,
    surface: Rect,
    scale: f32,
    status: &glass_platform::guardian::tray::TaskButtonStatus,
) {
    if let Some(value) = status.progress {
        let rail = icon.at(0., icon.height - 3. * scale, icon.width, 3. * scale);
        v.rect(rail.inset(-scale), 2.5 * scale, v.base, 0.96);
        v.rect(rail, 1.5 * scale, v.ink, 0.24);
        if value > 0 {
            v.rect(
                rail.at(
                    0.,
                    0.,
                    (rail.width * (f32::from(value) / 100.)).max(scale),
                    rail.height,
                ),
                1.5 * scale,
                v.accent_text(),
                1.,
            );
        }
    }
    if let Some(count) = status.badge.filter(|n| *n > 0) {
        let label = if count > 99 {
            "99+".into()
        } else {
            count.to_string()
        };
        let face = surface.inset(scale);
        let height = (icon.height * 0.54)
            .clamp(11. * scale, 16. * scale)
            .min(face.height);
        let width = (height * (0.58 + 0.44 * label.len() as f32)).min(face.width);
        let badge = face.at(face.width - width, 0., width, height);
        let font = (height * 0.69).min(width / (0.7 * label.len() as f32));
        v.rect(badge.inset(-scale), height / 2. + scale, v.base, 1.);
        v.rect(badge, height / 2., 0xd92138, 1.);
        v.badge_text(badge, label, font, 0xffffff);
    }
}

fn draw_marker(
    v: &mut View,
    hit: Rect,
    key: &str,
    (cfg, layout): (&Settings, LauncherLayout),
    marker: Option<bool>,
    hover: bool,
    scale: f32,
) {
    let theme = cfg.text("theme");
    let active = marker == Some(true);
    let on = active || hover;
    let w = layout.axis(hit.width, hit.height);
    let h = layout.axis(hit.height, hit.width);
    let accent = v.effects.indicator.unwrap_or_else(|| v.accent_text());
    let highlight = match theme {
        "Linux" if on => Some((3., h / scale - 9., 12.)),
        "Clean" if hover => Some((0., h / scale * 0.84, 12.)),
        "Modern" if on => Some((0., h / scale * 0.82, 9.)),
        "Metro" if on => Some((6., (h / scale - 14.).min(w / scale - 6.), 10.)),
        "Drive" if hover => Some((0., w / scale, w / scale * 0.5)),
        _ => None,
    };
    if let Some((inset, height, radius)) = highlight {
        let area = place(
            layout,
            hit,
            inset * scale * 0.5,
            (h - height * scale) * 0.5,
            w - inset * scale,
            height * scale,
        );
        v.layer(format!("marker:highlight:{key}"), area);
        let (color, opacity) = if theme == "Metro" {
            (
                if active { v.accent } else { 0xffffff },
                if active { 0.28 } else { 0.16 },
            )
        } else if active && theme == "Linux" {
            (v.accent, 0.2)
        } else {
            (v.ink, 0.1)
        };
        v.rect(area, radius * scale, color, opacity);
    }
    if marker.is_none() {
        return;
    }
    let (width, height, bottom, color) = match theme {
        "Linux" => (if active { 19. } else { 4. }, 4., 2., accent),
        "Mac" => (4., 4., 4., if on { accent } else { v.ink }),
        "Minimalist" => (
            if hover { 16. } else { 2. },
            2.,
            3.,
            v.effects.indicator.unwrap_or(v.ink),
        ),
        "Clean" => (5., 5., 5., v.effects.indicator.unwrap_or(v.accent)),
        "Modern" => (
            if on { 18. } else { 7. },
            3.,
            5.,
            if on { accent } else { v.dim },
        ),
        "Drive" => (12., 2., 6., accent),
        "Metro" => (
            if on { 18. } else { 6. },
            3.,
            5.,
            if on { accent } else { v.dim },
        ),
        _ => (
            if active && theme == "Afterglow" {
                20.
            } else if active {
                15.
            } else {
                4.
            },
            3.,
            3.,
            if active { accent } else { v.dim },
        ),
    };
    let (width, height) = match cfg.text("appMarker") {
        "Hidden" => return,
        "Lines" => (if active { 19. } else { 11. }, 3.),
        "Dots" => (4., 4.),
        _ => (width, height),
    };
    let (width, height) = (width * scale, height * scale);
    let rect = place(
        layout,
        hit,
        (w - width) * 0.5,
        bottom * scale,
        width,
        height,
    );
    v.layer(format!("marker:{key}"), rect);
    v.rect(
        rect,
        width.min(height) * 0.5,
        color,
        if theme == "Mac" && !on { 0.82 } else { 1. },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_overlaps_the_upper_right_corner_in_red() {
        use glass_platform::guardian::tray::TaskButtonStatus;
        use glass_ui::view::Paint;
        let mut v = View::new(128., 128., (-1., -1.), false);
        let icon = Rect::new(8., 8., 26., 26.);
        let hit = Rect::new(0., 0., 42., 42.);
        v.layer("launcher:test", hit);
        v.effects.indicator = Some(0x00ff00);
        let status = TaskButtonStatus {
            window_id: 1,
            identity: 1,
            badge: Some(4),
            progress: None,
        };
        draw_status(&mut v, icon, indicator_surface(icon, hit, 1.), 1., &status);
        let items = &v.layers[0].items;
        let face = &items[1];
        assert!(face.rect.y < icon.y && face.rect.y + face.rect.height > icon.y);
        assert!(
            face.rect.x < icon.x + icon.width
                && face.rect.x + face.rect.width > icon.x + icon.width
        );
        assert!(matches!(face.paint, Paint::Fill(_, 0xd92138, _)));
        assert!(
            matches!(&items[2].paint, Paint::BadgeText { rgb: 0xffffff, value, .. } if value=="4")
        );
        assert!(v.hits.is_empty());
    }

    #[test]
    #[ignore = "offscreen DirectWrite rasterization of taskbar counts"]
    fn notification_digits_are_visually_centred() {
        use glass_platform::guardian::tray::TaskButtonStatus;
        let counts = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 40, 99, 100];
        let width = 64 * counts.len();
        let mut v = View::new(width as f32, 48., (-1., -1.), false);
        v.layer("badges", Rect::new(0., 0., width as f32, 48.));
        for (i, count) in counts.into_iter().enumerate() {
            let icon = Rect::new(i as f32 * 64., 0., 56., 56.);
            let status = TaskButtonStatus {
                window_id: 1,
                identity: 1,
                badge: Some(count),
                progress: None,
            };
            draw_status(&mut v, icon, icon, 2., &status);
        }
        let items = &v.layers[0].items;
        let pixels = glass_platform::render_fixture(items, width as u32, 48).unwrap();
        for (i, count) in counts.into_iter().enumerate() {
            let badge = items[3 * i + 1].rect;
            let (mut left, mut top, mut right, mut bottom) = (width, 48, 0, 0);
            for y in 0..48 {
                for x in i * 64..(i + 1) * 64 {
                    // Green channel distinguishes white glyphs from the red face.
                    if pixels[(y * width + x) * 4 + 1] > 140 {
                        left = left.min(x);
                        top = top.min(y);
                        right = right.max(x + 1);
                        bottom = bottom.max(y + 1);
                    }
                }
            }
            assert!(right > left && bottom > top);
            let dx = (left + right) as f32 * 0.5 - (badge.x + badge.width * 0.5);
            let dy = (top + bottom) as f32 * 0.5 - (badge.y + badge.height * 0.5);
            assert!(
                dx.abs() <= 1. && dy.abs() <= 1.,
                "count {count} offset {dx}, {dy}"
            );
        }
    }

    #[test]
    fn badges_fit_the_actual_launcher_texture() {
        use glass_platform::guardian::tray::TaskButtonStatus;
        use glass_ui::view::Paint;
        for (count, label) in [(4, "4"), (12, "12"), (123, "99+")] {
            for size in [16., 26., 44.] {
                for scale in [0.8, 1., 1.5] {
                    let mut v = View::new(128., 128., (-1., -1.), false);
                    let icon = Rect::new(12., 12., size * scale, size * scale);
                    let hit = icon.inset(-2.5 * scale);
                    let surface = indicator_surface(icon, hit, scale);
                    v.layer("launcher:test", surface);
                    let status = TaskButtonStatus {
                        window_id: 1,
                        identity: 1,
                        badge: Some(count),
                        progress: None,
                    };
                    draw_status(&mut v, icon, surface, scale, &status);
                    let items = &v.layers[0].items;
                    assert!(
                        matches!(&items.last().unwrap().paint, Paint::BadgeText { value, .. } if value == label)
                    );
                    for item in items {
                        let r = item.rect;
                        assert!(
                            r.x >= -0.001
                                && r.y >= -0.001
                                && r.x + r.width <= surface.width + 0.001
                                && r.y + r.height <= surface.height + 0.001,
                            "{r:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn app_indicators_scale_with_the_icon_without_taking_input() {
        use glass_platform::guardian::tray::TaskButtonStatus;
        use glass_ui::view::Paint;
        for size in [16., 26., 44.] {
            for scale in [0.8, 1., 1.5] {
                let mut v = View::new(128., 128., (-1., -1.), false);
                v.layer("launcher:test", Rect::new(0., 0., 128., 128.));
                let icon = Rect::new(12., 12., size * scale, size * scale);
                let mut status = TaskButtonStatus {
                    window_id: 1,
                    identity: 1,
                    badge: None,
                    progress: None,
                };
                draw_status(&mut v, icon, icon, scale, &status);
                assert!(v.layers[0].items.is_empty());
                status.badge = Some(102);
                status.progress = Some(25);
                draw_status(&mut v, icon, icon, scale, &status);
                let items = &v.layers[0].items;
                assert!(v.hits.is_empty());
                assert_eq!(items[2].rect.width, icon.width * 0.25);
                assert!(
                    matches!(&items.last().unwrap().paint,Paint::BadgeText{value,..} if value == "99+")
                );
                for item in items {
                    let r = item.rect;
                    let slot = icon.inset(-3.01 * scale);
                    assert!(
                        slot.contains(r.x, r.y) && slot.contains(r.x + r.width, r.y + r.height)
                    );
                }
            }
        }
    }

    #[test]
    fn start_and_its_neighbour_share_the_effective_magnification_preference() {
        let mut d = Desktop::new();
        d.cfg.set_text("theme", "Dark");
        d.cfg.set_number("zoom", 140);
        let r = Rect::new(0., 0., 320., 48.);
        let strip = Strip::new(&d.cfg, 1);
        let cursor = (strip.inset + strip.slot * 0.5, 24.);
        for (magnify, motion) in [(false, true), (true, false), (true, true)] {
            if d.cfg.enabled("magnify") != magnify {
                d.cfg.toggle("magnify");
            }
            let mut v = View::new(320., 48., cursor, motion);
            launcher(&d, &mut v, r, 1., &[(-1, "Calculator")], 0);
            let active = magnify && motion;
            assert_eq!(v.launcher_lenses[LauncherLens::BAR].is_some(), active);
            let start = v.layers.iter().find(|l| l.key == "launcher:0").unwrap();
            let Effect::Launcher { zoom, .. } = start.effect else {
                panic!()
            };
            assert_eq!(zoom > 1., active);
        }
    }

    #[test]
    fn indicator_is_measured_inwards_from_the_selected_edge() {
        let hit = Rect::new(100., 200., 56., 56.);
        for (position, expected) in [
            ("Left", Rect::new(102., 220., 4., 16.)),
            ("Right", Rect::new(150., 220., 4., 16.)),
            ("Top", Rect::new(120., 202., 16., 4.)),
            ("Bottom", Rect::new(120., 250., 16., 4.)),
        ] {
            let layout = LauncherLayout::new(position, false);
            assert_eq!(place(layout, hit, 20., 2., 16., 4.), expected);
        }
    }

    #[test]
    fn short_strips_keep_one_application_reachable_beside_start() {
        let mut cfg = Settings::default();
        for theme in ["Mac", "Linux", "Drive", "Dark"] {
            cfg.set_text("theme", theme);
            let mut strip = Strip::new(&cfg, 20);
            assert_eq!(strip.fit(64., 20), 1);
            assert!(2. * (strip.slot + strip.inset + strip.divider) + strip.gap <= 64.);
        }
    }

    #[test]
    fn measured_slots_always_fit_the_requested_app_count() {
        let mut cfg = Settings::default();
        for theme in [
            "Linux",
            "Mac",
            "Drive",
            "Minimalist",
            "Clean",
            "Modern",
            "Dark",
            "Afterglow",
        ] {
            cfg.set_text("theme", theme);
            for count in [0, 1, 9, 35] {
                assert_eq!(
                    Strip::new(&cfg, count).capacity(length(&cfg, count)),
                    count,
                    "{theme}"
                );
            }
        }
    }
}
