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

pub(super) fn side_layout(
    mut parts: Vec<(String, f32, f32)>,
    cfg: &Settings,
    v: &View,
    display: Option<glass_platform::Display>,
) -> Vec<(String, Rect)> {
    let gap = cfg.number("spacing") as f32;
    let edge = cfg.number("edge") as f32;
    let mut scale = cfg.display_scale(display) as f32 / 100.;
    let thickness = (cfg.number("size") as f32).max(64.);
    let mut need = 0.;
    for (id, length, _) in &mut parts {
        *length = thickness / 64.
            * match id.as_str() {
                "apps" => *length * 64. / cfg.number("size") as f32,
                "status" => 112.,
                "pill" => 108.,
                "network" => 72.,
                "tray" => (*length - 2. * cfg.number("padding") as f32 + 26.).max(48.),
                "discord" => 94.,
                "chatgpt" => 80.,
                _ => 64.,
            };
        need += *length + gap;
    }
    need = (need - gap).max(0.);
    let height = (v.height - 16.).max(1.);
    if let Some((_, length, _)) = parts.iter_mut().find(|(id, ..)| id == "apps") {
        let excess = (need - height / scale)
            .max(0.)
            .min((*length - 2. * thickness).max(0.));
        *length -= excess;
        need -= excess;
    }
    scale = scale.min(height / need.max(1.));
    let width = thickness * scale;
    let x = if cfg.text("position") == "Left" {
        edge * scale
    } else {
        v.width - edge * scale - width
    };
    let mut y = match cfg.display_align(display) {
        "Left" => 8.,
        "Right" => v.height - 8. - need * scale,
        _ => (v.height - need * scale) * 0.5,
    };
    parts
        .into_iter()
        .map(|(id, length, _)| {
            let r = Rect::new(x.round(), y.round(), width, (length * scale).round());
            y += (length + gap) * scale;
            (id, r)
        })
        .collect()
}

// Keep text upright, use the existing commands and stay within the side rail.
pub(super) fn side_module(
    d: &Desktop,
    v: &mut View,
    rect: Rect,
    id: &str,
    meters: &mut super::metrics::Meters,
) {
    v.page(rect, rect.width / 64., |v, r| {
        let slot = |y, h| r.at(0., y, 64., h);
        match id {
            "status" => {
                v.icon(slot(4., 24.), '\u{e70e}', 12., v.ink);
                v.button_hit(slot(0., 28.), "hiddenIcons", 6.);
                super::metrics::draw_connection(v, r.at(9., 28., 18., 22.), d.stats.connection);
                let muted = d
                    .devices
                    .volume()
                    .or_else(|| d.media.system_volume())
                    .is_some_and(|level| level.muted);
                v.icon(
                    r.at(36., 28., 18., 22.),
                    if muted { '\u{e74f}' } else { '\u{e767}' },
                    15.,
                    v.ink,
                );
                v.button_hit(slot(28., 25.), "quick", 6.);
                let time = super::clock(&d.time, d.cfg.taskbar_time());
                let date = super::status_date(&d.time, d.cfg.text("taskbarDate"));
                for (text, y, font) in [
                    (&time, 52., 13.),
                    (&date[0], 72., 10.),
                    (&date[1], 87., 10.),
                ] {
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
            "gmail" => crate::panels::gmail::pill(d, v, r, 2.),
            "discord" => crate::panels::discord::side_pill(d, v, r),
            "chatgpt" => d.chatgpt.pill(v, r, d.apps.position("ChatGPT"), 4.),
            "hardware" => d.monitor.pill(v, r, 4.),
            "ai" | "github" | "weather" => crate::insights::pill(d, v, r, id, 1.),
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

pub(super) fn band(cfg: &Settings, display: Option<glass_platform::Display>) -> f32 {
    let height = if cfg.text("theme") == "Mac" { 32. } else { 36. };
    (height * cfg.display_scale(display) as f32 / 100.).round()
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
    // A menu row stays at the top. When optional plugins would crowd the
    // launcher, wrap their groups intact instead of dropping enabled actions.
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
    let top = (row + 1) as f32 * band_height;
    if let Some((apps, length, _)) = apps {
        let thickness = cfg.number("size") as f32 * scale;
        let edge = (cfg.number("edge") as f32 * scale).min(v.width.min(v.height) / 6.);
        let r = if vertical(cfg) {
            let available = (v.height - top - 2. * edge).max(1.);
            let length = if linux {
                available
            } else {
                (length * scale).min(available)
            };
            let x = if cfg.text("position") == "Left" {
                edge
            } else {
                v.width - edge - thickness
            };
            let y = match cfg.display_align(display) {
                "Left" => top + edge,
                "Right" => v.height - length - edge,
                _ => top + (v.height - top - length) * 0.5,
            };
            Rect::new(x, y.round(), thickness, length)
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
                start_icon::draw(v, area.at(8., (r.height - 18.) * 0.5, 18., 18.), mark);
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
            button(v, "", "menuStart", Some("Glass"), true);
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
            button(v, "Applications", "menuStart", Some("Applications"), false);
        }
        button(v, "Settings", "settings:Appearance", None, false);
        button(v, "", "menuSearch", Some("Search"), false);
    });
}

fn joined(theme: &str, name: &str) -> bool {
    matches!(theme, "Modern" | "Drive") || (split(theme) && name != "apps")
}

// Return whether the individual pills share one glass surface. Preserve manual
// transparency by switching to individual backing when any member differs.
pub(super) fn shelf(d: &Desktop, v: &mut View) -> bool {
    let cfg = &d.cfg;
    let theme = cfg.text("theme");
    let Some((_, first)) = d.bar.first() else {
        return false;
    };
    if !matches!(theme, "Modern" | "Drive" | "Minimalist" | "Mac" | "Linux") {
        return false;
    }
    let left = first.x;
    let end = d.bar.last().map_or(left, |(_, r)| r.x + r.width);
    let side = vertical(cfg) && !split(theme);
    let shelf = if split(theme) {
        let row = band(cfg, d.display).max(1.);
        let bottom = d
            .bar
            .iter()
            .filter(|(id, _)| id != "apps")
            .map(|(_, r)| r.y + r.height)
            .fold(row, f32::max);
        Rect::new(0., 0., v.width, (bottom / row).ceil() * row)
    } else if side {
        let end = d.bar.last().map_or(first.y, |(_, r)| r.y + r.height);
        if theme == "Modern" {
            Rect::new(left, 0., first.width, v.height)
        } else {
            Rect::new(left, first.y, first.width, end - first.y)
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
    if theme == "Minimalist" {
        if opacity > 0 {
            let rule = if side {
                shelf.at(
                    if left < v.width * 0.5 {
                        shelf.width - 1.
                    } else {
                        0.
                    },
                    0.,
                    1.,
                    shelf.height,
                )
            } else {
                shelf.at(0., 0., shelf.width, 1.)
            };
            v.layer("theme-rule", rule);
            v.rect(rule, 0., v.ink, 0.28);
        }
        return false;
    }
    let same = d.bar.iter().all(|(name, _)| {
        !joined(theme, name) || (cfg.opacity(name) == opacity && cfg.pill_colour(name).is_none())
    });
    if !same || opacity == 0 {
        return false;
    }
    let drive = theme == "Drive";
    let radius = if drive {
        cfg.number("radius") as f32 * shelf.width.min(shelf.height) / cfg.number("size") as f32
    } else {
        0.
    };
    v.layer("theme-shelf", shelf);
    let blur = v.blur;
    if cfg.text("background") == "Wallpaper" {
        v.blur = None;
    }
    v.glass(shelf, radius, opacity as f32 / 100., d.shadow());
    v.blur = blur;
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

pub(super) fn surface(d: &Desktop, v: &mut View, name: &str, r: Rect, radius: f32, shared: bool) {
    let cfg = &d.cfg;
    let opacity = cfg.opacity(name) as f32 / 100.;
    let theme = cfg.text("theme");
    if opacity == 0. {
        return;
    }
    if shared && joined(theme, name) {
        if theme == "Drive" && !matches!(name, "memory" | "cpu") {
            let rule = if vertical(cfg) {
                r.at(r.width * 0.22, 0., r.width * 0.56, 1.)
            } else {
                r.at(0., r.height * 0.22, 1., r.height * 0.56)
            };
            v.rect(rule, 0., v.ink, 0.23);
        }
        if name != "apps" && v.over(r) {
            v.rect(r.inset(2.), radius.min(9.), v.ink, 0.09);
        }
    } else if theme == "Minimalist"
        && cfg.text("background") != "Solid"
        && !cfg.enabled("unifiedOpacity")
    {
        v.rect(r, radius, v.base, opacity * 0.6);
    } else {
        v.glass(r, radius, opacity, d.shadow());
        if theme == "Clean" {
            v.outline(r.inset(0.5), radius, 0xffffff, 0.65, 1.);
        }
    }
}
