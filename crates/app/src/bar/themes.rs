//! Shared shelf and split menu/dock layouts from the approved Glass previews.
use super::{Desktop, Rect, View, start_icon};
use crate::settings::Settings;

pub(crate) fn vertical(cfg: &Settings) -> bool {
    matches!(cfg.text("position"), "Left" | "Right")
}

pub(crate) fn on_side(cfg: &Settings, id: &str) -> bool {
    vertical(cfg) && (id == "apps" || !split(cfg.text("theme")))
}

/// Keep flyouts on the desktop side of the rail and aligned to the actual control.
pub(crate) fn beside(screen: (f32, f32), rail: Rect, center_y: f32, mut popup: Rect) -> Rect {
    let x = if rail.x + rail.width * 0.5 < screen.0 * 0.5 {
        rail.x + rail.width + 10.
    } else {
        rail.x - popup.width - 10.
    };
    popup.x = x.clamp(6., (screen.0 - popup.width - 6.).max(6.)).round();
    popup.y = (center_y - popup.height * 0.5)
        .clamp(6., (screen.1 - popup.height - 6.).max(6.))
        .round();
    popup
}

// Upright labels use a 64-unit column at the default 44-unit row height.
pub(super) const SIDE_WIDTH: f32 = 64.;
const SIDE_INSET: f32 = SIDE_WIDTH - 44.;

pub(super) fn side_layout(
    mut parts: Vec<(String, f32, f32)>,
    cfg: &Settings,
    v: &View,
    display: Option<glass_platform::Display>,
) -> Vec<(String, Rect)> {
    let gap = cfg.number("spacing") as f32;
    let edge = cfg.number("edge") as f32;
    let mut scale = cfg.display_scale(display) as f32 / 100.;
    let mut need = 0.;
    let mut widest = 0_f32;
    for (id, length, across) in &mut parts {
        let height = *across;
        *across += SIDE_INSET;
        widest = widest.max(*across);
        let units = match id.as_str() {
            "apps" => *length * SIDE_WIDTH / height,
            "status" => match cfg.text("taskbarDate") {
                "Full" => 112.,
                "Hidden" => 78.,
                _ => 94.,
            },
            "pill" => *length,
            "network" => 72.,
            "tray" => (*length - 2. * cfg.number("padding") as f32 + 26.).max(48.),
            _ => crate::plugins::pill(id).map_or(SIDE_WIDTH, |plugin| plugin.side_length),
        };
        *length = *across / SIDE_WIDTH * units;
        need += *length + gap;
    }
    need = (need - gap).max(0.);
    let height = (v.height - 16.).max(1.);
    if let Some((_, length, thickness)) = parts.iter_mut().find(|(id, ..)| id == "apps") {
        let excess = (need - height / scale)
            .max(0.)
            .min((*length - 2. * *thickness).max(0.));
        *length -= excess;
        need -= excess;
    }
    scale = scale.min(height / need.max(1.));
    let center = (edge + widest * 0.5) * scale;
    let center = if cfg.text("position") == "Left" {
        center
    } else {
        v.width - center
    };
    let mut y = match cfg.display_align(display) {
        "Left" => 8.,
        "Right" => v.height - 8. - need * scale,
        _ => (v.height - need * scale) * 0.5,
    };
    parts
        .into_iter()
        .map(|(id, length, thickness)| {
            let width = thickness * scale;
            let x = center - width * 0.5;
            let r = Rect::new(
                x,
                y.round(),
                width,
                (y + length * scale).round() - y.round(),
            );
            y += (length + gap) * scale;
            (id, r)
        })
        .collect()
}

#[test]
fn sidebars_keep_individual_sizes_centred_on_either_edge() {
    let v = View::new(1200., 1500., (-1., -1.), false);
    let mut cfg = Settings::default();
    for edge in ["Left", "Right"] {
        cfg.set_text("position", edge);
        for size in [32., 44., 60., 72.] {
            let measured = vec![("cpu".into(), 124., size), ("pill".into(), 150., 76.)];
            let row = side_layout(measured, &cfg, &v, None);
            let (a, b) = (row[0].1, row[1].1);
            assert_eq!(a.width, size + SIDE_INSET);
            assert_eq!(b.width, 76. + SIDE_INSET);
            assert_eq!(a.x + a.width / 2., b.x + b.width / 2.);
            assert!(a.y + a.height <= b.y && b.x >= 0. && b.x + b.width <= v.width);
        }
    }
}

// Keep text upright, use the existing commands and stay within the side rail.
pub(super) fn side_module(
    d: &Desktop,
    v: &mut View,
    rect: Rect,
    id: &str,
    meters: &mut super::metrics::Meters,
) {
    v.page(rect, rect.width / SIDE_WIDTH, |v, r| {
        let slot = |y, h| r.at(0., y, SIDE_WIDTH, h);
        match id {
            "status" => {
                let mut tray = slot(0., 28.);
                if let Some(battery) = super::metrics::visible_battery(d) {
                    tray.width = 24.;
                    super::metrics::draw_battery(
                        v,
                        r.at(tray.width, 0., SIDE_WIDTH - tray.width, 28.),
                        battery,
                    );
                }
                v.icon(tray, '\u{e70e}', 12., v.ink);
                v.button_hit(tray, "hiddenIcons", 6.);
                super::metrics::draw_connection(v, r.at(3., 28., 15., 22.), d.stats.connection);
                let volume = d.devices.volume().or_else(|| d.media.system_volume());
                v.icon(
                    r.at(23., 28., 15., 22.),
                    crate::panels::mixer::speaker(volume),
                    15.,
                    v.ink,
                );
                v.button_hit(r.at(0., 28., 41., 25.), "quick", 6.);
                super::metrics::notification_bell(d, v, r.at(41., 28., SIDE_WIDTH - 41., 25.));
                let time = super::clock(&d.time, d.cfg.taskbar_time());
                let date = super::status_date(&d.time, d.cfg.text("taskbarDate"));
                for (text, y, font) in [
                    (&time, 52., 13.),
                    (&date[0], 72., 10.),
                    (&date[1], 87., 10.),
                ] {
                    if text.is_empty() {
                        continue;
                    }
                    let size =
                        font * (58. / glass_platform::text_width(text, font, true).max(1.)).min(1.);
                    v.center(slot(y, 17.), text, size, v.ink, y == 52.);
                }
            }
            "pill" => super::player::side(d, v, r),
            "tray" => {
                if d.devices.preview {
                    d.devices.draw_side_tray(v, r);
                } else {
                    for (i, app) in d.pins.tray.iter().enumerate() {
                        if let Some(index) = d.apps.exact(app) {
                            let item = slot(4. + 32. * i as f32, 32.);
                            v.app_icon(item.at(22., 6., 20., 20.), -(index as isize) - 1, app);
                            v.hit(item, format!("trayApp:{index}"));
                        }
                    }
                }
            }
            "memory" | "disk" | "cpu" | "network" => meters.draw(d, v, r, id),
            "hardware" => d.monitor.pill(v, r, 4.),
            "github" | "weather" => crate::insights::pill(d, v, r, id, 1.),
            "wallpaper" => {
                if let Some(image) = &d.wallpaper {
                    v.photo(r.inset(13.), image.clone(), 10., 1., 0.5);
                } else {
                    v.icon(r, '\u{eb9f}', 21., v.ink);
                }
            }
            _ if let Some(custom) = d.cfg.custom_pill(id) => {
                custom.draw(d, v, r, d.pill_snapshot(id))
            }
            "screen" => {
                v.center(slot(11., 18.), "Screen", 11., v.dim, false);
                v.center(slot(29., 20.), super::screen_time(d), 12., v.ink, true);
            }
            _ => v.center(r, d.cfg.pill_name(id).unwrap_or(id), 11., v.ink, true),
        }
    });
}

pub(crate) fn split(theme: &str) -> bool {
    matches!(theme, "Linux" | "Mac")
}

pub(crate) fn frosted_header(d: &Desktop) -> bool {
    d.light_mode
        && d.cfg.display_theme(d.display) == "Frosted"
        && d.cfg.display_position(d.display) == "Bottom"
}

pub(crate) fn upper(frosted: bool, name: &str) -> bool {
    if frosted {
        matches!(name, "menubar" | "status")
    } else {
        name != "apps"
    }
}

pub(super) fn band(cfg: &Settings, display: Option<glass_platform::Display>) -> f32 {
    let height = if cfg.text("theme") == "Mac" { 32. } else { 36. };
    (height * cfg.display_scale(display) as f32 / 100.).round()
}

pub(super) fn menu_bounds(rects: &[(String, Rect)], row: f32, v: &View, bottom: bool) -> Rect {
    // Use row centres so fractional heights cannot add a phantom row.
    let depth = rects
        .iter()
        .filter(|(id, _)| id != "apps")
        .map(|(_, r)| {
            let center = r.y + r.height * 0.5;
            if bottom { v.height - center } else { center }
        })
        .fold(0., f32::max);
    let height = (depth / row).ceil() * row;
    Rect::new(
        0.,
        if bottom { v.height - height } else { 0. },
        v.width,
        height,
    )
}

pub(super) fn split_layout(
    parts: &mut Vec<(String, f32, f32)>,
    cfg: &Settings,
    v: &View,
    display: Option<glass_platform::Display>,
) -> Vec<(String, Rect)> {
    let linux = cfg.text("theme") == "Linux";
    let scale = cfg.display_scale(display) as f32 / 100.;
    if parts.is_empty() {
        return Vec::new();
    }
    let apps = parts
        .iter()
        .position(|(id, ..)| id == "apps")
        .map(|index| parts.remove(index));
    let mut result = Vec::with_capacity(parts.len() + 2);
    // Lay out from the outside edge in, keeping each plugin intact when wrapping.
    let band_height = band(cfg, display).max(1.);
    let menu_width = ((if linux { 146. } else { 98. }) * scale).min(v.width * 0.45);
    let gap = cfg.number("spacing") as f32 * 0.5 + 4.;
    let mut right = v.width - 8.;
    let mut row = 0;
    let mut menu_end = right;
    let mut occupied = false;
    for (name, length, _) in parts.drain(..).rev() {
        let margin = if row == 0 { menu_width } else { 8. };
        let fit = (band_height / 38.).min(scale);
        if occupied && right - length * fit < margin {
            row += 1;
            right = v.width - 8.;
        }
        let available = (right - if row == 0 { menu_width } else { 8. }).max(1.);
        let factor = fit.min(available / length.max(1.));
        // Preserve the measured DIP width. Rounding down can select the compact
        // clock and discard both tray targets at fractional scales.
        let width = (factor * length).ceil().max(1.);
        let h = 38. * factor;
        right -= width;
        let y = row as f32 * band_height + (band_height - h) * 0.5;
        result.push((name, Rect::new(right, y, width, h)));
        right -= gap * factor;
        if row == 0 {
            menu_end = right;
        }
        occupied = true;
    }
    result.push((
        "menubar".into(),
        Rect::new(0., 0., menu_end.max(1.), band_height),
    ));
    let depth = (row + 1) as f32 * band_height;
    let bottom = cfg.menu_bottom(display);
    if bottom {
        for (_, r) in &mut result {
            r.y = v.height - r.y - r.height;
        }
    }
    let top = if bottom { 0. } else { depth };
    let end = if bottom { v.height - depth } else { v.height };
    if let Some((apps, length, _)) = apps {
        let thickness = cfg.number("size") as f32 * scale;
        let edge = (cfg.number("edge") as f32 * scale).min(v.width.min(v.height) / 6.);
        let r = if vertical(cfg) {
            // Centre on the physical monitor, preserving equal end clearances
            // even when the menu wraps or the launcher needs scrolling.
            let edge = if linux { edge.max(8. * scale) } else { edge };
            let clearance = if linux {
                depth + edge
            } else {
                depth * 0.5 + edge
            };
            let length = (length * scale).min((v.height - 2. * clearance).max(1.));
            let x = if cfg.text("position") == "Left" {
                edge
            } else {
                v.width - edge - thickness
            };
            let y = match cfg.display_align(display) {
                "Left" => top + edge,
                "Right" => end - length - edge,
                _ if linux => (v.height - length) * 0.5,
                _ => top + (end - top - length) * 0.5,
            };
            Rect::new(x, y, thickness, length)
        } else {
            let length = (length * scale).min((v.width - 16.).max(1.));
            let x = match cfg.display_align(display) {
                "Left" => 8.,
                "Right" => v.width - 8. - length,
                _ => ((v.width - length) * 0.5).round(),
            };
            let y = if cfg.text("position") == "Top" {
                top + edge
            } else {
                v.height - edge - thickness
            };
            Rect::new(x, y, length, thickness)
        };
        result.insert(0, (apps, r));
    }
    result
}

pub(super) fn menu(d: &Desktop, v: &mut View, bounds: Rect) {
    if frosted_header(d) {
        let space = d.panel_rect("status").map_or(bounds.width, |s| s.x);
        let app = d.windows.iter().find(|w| {
            w.foreground
                && d.display
                    .is_none_or(|s| w.display.is_none_or(|id| s.id == id))
        });
        let scale = bounds.height / 46.;
        let button = bounds.at(
            12. * scale,
            0.,
            (space - 20. * scale).clamp(1., 280. * scale),
            bounds.height,
        );
        let icon = button.at(3. * scale, 8. * scale, 30. * scale, 30. * scale);
        v.rect(icon, 15. * scale, v.accent, 0.21);
        if let Some(window) = app {
            v.app_icon(
                icon.inset(4. * scale),
                d.apps.window_icon(window),
                &window.app,
            );
        } else {
            v.glass_mark(icon.inset(5. * scale));
        }
        v.text(
            button.at(43. * scale, 0., button.width - 44. * scale, button.height),
            app.map_or("Glass", |w| w.app.as_str()),
            15. * scale,
            v.ink,
            true,
        );
        v.button_hit(button, "menuStart", 12.);
        return;
    }
    let mac = d.cfg.text("theme") == "Mac";
    let scale = bounds.height / if mac { 32. } else { 36. };
    v.page(bounds, scale, |v, r| {
        let mut x = 8.;
        let mut button = |v: &mut View, label: &str, key: &str, mark: Option<&str>, bold: bool| {
            let icon = if mark.is_some() { 22. } else { 0. };
            let width = (glass_platform::text_width(label, 13., bold).ceil() + icon + 18.).max(30.);
            if x + width > r.width {
                return;
            }
            let area = r.at(x, 0., width, r.height);
            if v.over(area) {
                v.rect(area.inset(2.), 6., v.ink, 0.13);
            }
            if let Some(mark) = mark {
                let rect = area.at(8., (r.height - 18.) * 0.5, 18., 18.);
                if key == "menuStart" {
                    start_icon::selected(v, rect, &d.cfg);
                } else {
                    start_icon::draw(v, rect, mark);
                }
            }
            if !label.is_empty() {
                v.center(
                    area.at(icon, 0., width - icon, r.height),
                    label,
                    13.,
                    v.ink,
                    bold,
                );
            }
            v.button_hit(area, key, 6.);
            x += width;
        };
        if mac {
            button(v, "", "menuStart", Some(d.cfg.text("startIcon")), true);
            if let Some(window) = d.windows.iter().find(|w| w.foreground) {
                button(
                    v,
                    &window.app,
                    &format!("activate:{}", window.id),
                    None,
                    true,
                );
            }
            button(v, "Files", "explorer", None, false);
            button(v, "Clipboard", "menuClips", None, false);
            button(v, "Window", "switch", None, false);
        } else {
            button(v, "Activities", "switch", Some("Linux"), true);
            button(
                v,
                "Applications",
                "menuStart",
                Some(d.cfg.text("startIcon")),
                false,
            );
        }
        button(v, "Settings", "settings:Appearance", None, false);
        button(v, "", "menuSearch", Some("Search"), false);
    });
}

fn joined(theme: &str, name: &str) -> bool {
    matches!(
        theme,
        "Modern" | "Drive" | "Minimalist" | "Metro" | "Frosted"
    ) || (split(theme) && name != "apps")
}

// Return whether the individual pills share one glass surface. Preserve manual
// transparency by switching to individual backing when any member differs.
pub(super) fn shelf(d: &Desktop, v: &mut View) -> bool {
    let cfg = &d.cfg;
    let theme = cfg.text("theme");
    let Some((_, first)) = d.bar.first() else {
        return false;
    };
    if frosted_header(d)
        || !matches!(
            theme,
            "Modern" | "Drive" | "Minimalist" | "Mac" | "Linux" | "Metro" | "Frosted"
        )
    {
        return false;
    }
    let left = first.x;
    let end = d.bar.last().map_or(left, |(_, r)| r.x + r.width);
    let side = vertical(cfg) && !split(theme);
    let shelf = if split(theme) {
        let row = band(cfg, d.display).max(1.);
        menu_bounds(&d.bar, row, v, cfg.menu_bottom(d.display))
    } else if side {
        let end = d.bar.last().map_or(first.y, |(_, r)| r.y + r.height);
        let (x, right) = d.bar.iter().fold((v.width, 0_f32), |(x, end), (_, r)| {
            (x.min(r.x), end.max(r.x + r.width))
        });
        if theme == "Modern" {
            Rect::new(x, 0., right - x, v.height)
        } else {
            Rect::new(x, first.y, right - x, end - first.y)
        }
    } else {
        let (y, bottom) = d.bar.iter().fold((v.height, 0f32), |(y, b), (_, r)| {
            (y.min(r.y), b.max(r.y + r.height))
        });
        if theme == "Modern" {
            Rect::new(0., y, v.width, bottom - y)
        } else {
            Rect::new(left, y, end - left, bottom - y)
        }
    };
    let opacity = cfg.opacity("bar");

    let same = d.bar.iter().all(|(name, _)| {
        !joined(theme, name) || (cfg.opacity(name) == opacity && cfg.pill_colour(name).is_none())
    });
    if !same || opacity == 0 {
        return false;
    }
    let drive = theme == "Drive";
    let radius = if drive || matches!(theme, "Minimalist" | "Frosted" | "Metro") {
        cfg.number("radius") as f32 * shelf.width.min(shelf.height) / cfg.number("size") as f32
    } else {
        0.
    };
    v.layer("theme-shelf", shelf);
    let blur = v.blur;
    if cfg.text("background") == "Wallpaper" {
        v.blur = None;
    }
    material(v, shelf, theme, radius, opacity as f32 / 100., d.shadow());
    v.blur = blur;
    if theme == "Minimalist" {
        v.outline(shelf.inset(0.5), radius, v.ink, 0.14, 1.);
    }
    if drive && side {
        v.rect(
            shelf.at(
                if left < v.width * 0.5 {
                    shelf.width - 2.
                } else {
                    0.
                },
                shelf.height * 0.03,
                2.,
                shelf.height * 0.94,
            ),
            1.,
            v.accent,
            0.9,
        );
    } else if drive {
        let width = shelf.width * 0.94;
        let strip = shelf.at(shelf.width * 0.03, 0., width, 2.);
        v.gradient(strip.at(0., 0., width * 0.25, 2.), 0., v.accent, 0., 1.);
        v.rect(
            strip.at(width * 0.25, 0., width * 0.5, 2.),
            0.,
            v.accent,
            1.,
        );
        v.gradient(
            strip.at(width * 0.75, 0., width * 0.25, 2.),
            0.,
            v.accent,
            1.,
            0.,
        );
    }
    true
}

pub(crate) fn material(v: &mut View, r: Rect, theme: &str, radius: f32, opacity: f32, shadow: f32) {
    let (tone, strength) = match theme {
        "Frosted" => (
            if v.light_surface() {
                0xffffff
            } else {
                0xb7c8ef
            },
            0.11,
        ),
        "Metro" => (v.accent, 0.19),
        _ => return v.glass(r, radius, opacity, shadow),
    };
    v.seamless_glass(r, radius, opacity, shadow);
    v.gradient(r, radius, tone, strength * opacity, 0.);
}

pub(super) fn surface(d: &Desktop, v: &mut View, name: &str, r: Rect, radius: f32, shared: bool) {
    let cfg = &d.cfg;
    let opacity = cfg.opacity(name) as f32 / 100.;
    let theme = cfg.text("theme");
    if opacity == 0. {
        return;
    }
    if frosted_header(d)
        && name == "status"
        && cfg.pill_colour(name).is_none()
        && cfg.opacity(name) == cfg.opacity("bar")
    {
        if v.over(r) {
            v.rect(r.inset(2.), 10., v.ink, 0.08);
        }
        return;
    }
    if shared && joined(theme, name) {
        if theme == "Minimalist" && d.bar.first().is_some_and(|(first, _)| first != name) {
            let rule = if vertical(cfg) {
                r.at(r.width * 0.25, 0., r.width * 0.5, 1.)
            } else {
                r.at(0., r.height * 0.25, 1., r.height * 0.5)
            };
            v.rect(rule, 0., v.ink, 0.15);
        }
        if theme == "Drive" && !matches!(name, "memory" | "cpu") {
            let rule = if vertical(cfg) {
                r.at(r.width * 0.22, 0., r.width * 0.56, 1.)
            } else {
                r.at(0., r.height * 0.22, 1., r.height * 0.56)
            };
            v.rect(rule, 0., v.ink, 0.23);
        }
        if theme == "Metro" && name == "apps" {
            let inset = r.inset(5.);
            v.rect(inset, (radius - 4.).max(2.), v.accent, 0.12 * opacity);
        }
        if name != "apps" && v.over(r) {
            v.rect(r.inset(2.), radius.min(9.), v.ink, 0.09);
        }
    } else {
        material(v, r, theme, radius, opacity, d.shadow());
        if theme == "Clean" {
            v.outline(r.inset(0.5), radius, 0xffffff, 0.65, 1.);
        }
    }
}
