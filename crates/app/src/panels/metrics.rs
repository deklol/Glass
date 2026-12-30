//! Meter details share the bar's observations. Drawing never samples a device
//! or opens an image file.
use super::walls;
use crate::{bar, desktop::Desktop};
use glass_ui::view::{Rect, View};

const TOP: f32 = 66.;
const FOOT: f32 = 18.;
const PADDING: f32 = 14.;
const DRIVE_ROW: f32 = 48.;

fn id(d: &Desktop) -> &str {
    d.panel.strip_prefix("widget:").unwrap_or(&d.panel)
}

fn title(id: &str) -> &'static str {
    match id {
        "memory" => "Memory",
        "cpu" => "Processor",
        "network" => "Network",
        "disk" => "Disks",
        "screen" => "Screen time",
        "weather" => "Weather",
        "wallpaper" => "Preview wallpaper",
        "ai" => "AI limits",
        "github" => "GitHub",
        _ => "Status",
    }
}

fn sampled(id: &str) -> bool {
    matches!(id, "memory" | "cpu" | "disk" | "network")
}

fn content_height(id: &str, drives: usize, width: f32) -> f32 {
    match id {
        "memory" => 64.,
        "cpu" => 160.,
        "network" => 194.,
        "disk" => DRIVE_ROW * drives.max(1) as f32,
        "wallpaper" => walls::height(width - 36. - 2. * PADDING),
        "ai" => 148.,
        "github" => 170. + (width - 36. - 2. * PADDING + 3.) * 7. / 18.,
        _ => 72.,
    }
}

fn body_height(d: &Desktop, id: &str, width: f32) -> f32 {
    if id == "weather" {
        d.insights.weather_height(width - 36. - 2. * PADDING)
    } else {
        content_height(id, d.stats.drives.len(), width)
    }
}

pub(super) fn size(d: &Desktop) -> (f32, f32) {
    let id = id(d);
    let width = if id == "weather" { 408. } else { 370. };
    let body = body_height(d, id, super::page_width(d, width));
    let stamp = if sampled(id) { 34. } else { 0. };
    (width, TOP + PADDING * 2. + body + stamp + FOOT)
}

pub(super) fn draw(d: &mut Desktop, v: &mut View, r: Rect) {
    d.max_scroll = (size(d).1 - r.height).max(0.);
    d.scroll = d.scroll.clamp(0., d.max_scroll);
    let id = id(d);
    let body = r.at(18., -d.scroll, r.width - 36., r.height);
    let settings = match id {
        "ai" => "settings:Codex".to_owned(),
        "github" => "settings:Accounts".to_owned(),
        "weather" => "settings:Weather".to_owned(),
        _ => format!("configurePill:{id}"),
    };
    let outer = v.current_clip();
    v.clip(Some(outer.map_or(r, |clip| clip.intersection(r))));
    let controls = if sampled(id) {
        super::task_manager_button(v, body.at(body.width - 70., 19., 32., 32.));
        82.
    } else {
        44.
    };
    v.text(
        body.at(0., 16., body.width - controls, 38.),
        title(id),
        19.,
        v.ink,
        true,
    );
    v.tool(
        body.at(body.width - 32., 19., 32., 32.),
        '\u{e713}',
        settings,
    );
    let height = body_height(d, id, r.width);
    let card = body.at(0., TOP, body.width, height + PADDING * 2.);
    v.rect(card, 15., v.ink, 0.055);
    let mut area = card.inset(PADDING);
    // Preserve the reference graph widths inside a 370 px meter sheet.
    let graph_width = match id {
        "cpu" => 320.,
        "network" => 318.,
        _ => area.width,
    };
    area.width = graph_width.min((card.width - 8.).max(1.));
    area.x = card.x + (card.width - area.width) * 0.5;
    let w = area.width;
    let available = match id {
        "memory" => {
            let meter = bar::memory::display(d.stats.memory);
            let circle = area.at(0., 0., 64., 64.);
            if let Some(fraction) = meter.fraction {
                v.ring(circle, fraction as f32, meter.icon);
            } else {
                v.icon(circle, meter.icon, 25., v.dim);
            }
            v.text(
                area.at(80., 0., w - 80., 36.),
                meter.percent(),
                26.,
                v.ink,
                true,
            );
            v.text(
                area.at(80., 36., w - 80., 26.),
                meter.detail,
                14.,
                v.dim,
                false,
            );
            meter.fraction.is_some()
        }
        "cpu" => {
            let cpu = d.stats.cpu.filter(|n| (0.0..=100.0).contains(n));
            let usage = cpu.map_or_else(|| "—".into(), |n| format!("{n:.0}%"));
            v.text(area.at(0., 0., w - 110., 35.), usage, 26., v.ink, true);
            v.button(
                area.at(w - 105., 1., 105., 33.),
                "Hardware",
                "hardware",
                false,
            );
            let name = d
                .stats
                .cpu_name
                .as_deref()
                .filter(|name| !name.trim().is_empty());
            v.text(
                area.at(0., 37., w, 26.),
                name.unwrap_or("Processor name unavailable"),
                13.,
                v.dim,
                false,
            );
            history(v, area.at(0., 73., w, 84.), &d.history[0], cpu.is_some());
            cpu.is_some()
        }
        "network" => {
            for (i, (direction, arrow)) in [("Download", '\u{e74b}'), ("Upload", '\u{e74a}')]
                .into_iter()
                .enumerate()
            {
                let y = i as f32 * 100.;
                let rate = d.stats.network.map(|(down, up)| {
                    bar::network_rate(
                        if i == 0 { down } else { up },
                        d.cfg.text("networkUnit") == "Bits/s",
                    )
                });
                v.icon(area.at(0., y, 18., 24.), arrow, 14., v.accent_text());
                let label = format!("{direction} · {}", rate.as_deref().unwrap_or("—"));
                v.text(area.at(24., y, w - 24., 24.), label, 14., v.ink, true);
                history(
                    v,
                    area.at(0., y + 30., w, 60.),
                    &d.history[i + 1],
                    rate.is_some(),
                );
            }
            d.stats.network.is_some()
        }
        "disk" => {
            let mut available = false;
            if d.stats.drives.is_empty() {
                available = drive(v, area, "Windows", d.stats.disk);
            } else {
                for (i, volume) in d.stats.drives.iter().enumerate() {
                    let row = area.at(0., i as f32 * DRIVE_ROW, w, DRIVE_ROW);
                    if row.y + DRIVE_ROW < r.y || row.y > r.y + r.height {
                        available |= volume.space.and_then(occupied).is_some();
                        continue;
                    }
                    let label = format!("{}:\\", volume.letter);
                    available |= drive(v, row, &label, volume.space);
                    if volume.system {
                        v.icon(row.at(74., 0., 20., DRIVE_ROW), '\u{e782}', 12., v.dim);
                    }
                }
            }
            available
        }
        "screen" => {
            let seconds = d.startup.elapsed().as_secs();
            v.text(
                area.at(0., 0., w, 37.),
                format!("{}:{:02}", seconds / 60, seconds % 60),
                26.,
                v.ink,
                true,
            );
            v.text(
                area.at(0., 40., w, 26.),
                "Time in this Glass session",
                14.,
                v.dim,
                false,
            );
            false
        }
        "wallpaper" => {
            walls::Pictures::new(d).draw(v, area, walls::Target::Meter);
            false
        }
        _ => {
            crate::insights::details(d, v, area, id);
            false
        }
    };
    if sampled(id) {
        let stamp = if id == "disk" && available {
            "Latest drive snapshot".into()
        } else {
            reading_status(available, d.sampled_at.map(|when| when.elapsed().as_secs()))
        };
        v.text(
            body.at(0., TOP + card.height + 6., body.width, 27.),
            stamp,
            12.,
            v.dim,
            false,
        );
    }
    v.clip(outer);
}

fn reading_status(available: bool, age: Option<u64>) -> String {
    match (available, age) {
        (false, _) => "Reading unavailable".into(),
        (true, None) => "Sample time unavailable".into(),
        (true, Some(0..=3)) => "Live · This PC".into(),
        (true, Some(age)) => format!("Last sample {age} seconds ago"),
    }
}

fn history(v: &mut View, r: Rect, values: &[f32], ready: bool) {
    if !ready || values.iter().any(|n| !n.is_finite() || *n < 0.) {
        v.center(r, "History unavailable", 13., v.dim, false);
    } else if values.len() < 2 {
        v.center(r, "Collecting history…", 13., v.dim, false);
    } else {
        v.graph(r, values);
    }
}

fn occupied((free, total): (u64, u64)) -> Option<(f32, bool)> {
    (total > 0 && free <= total).then(|| {
        let used = (total - free) as f64 / total as f64;
        (used as f32, u128::from(free) * 10 < u128::from(total))
    })
}

fn drive(v: &mut View, row: Rect, label: &str, space: Option<(u64, u64)>) -> bool {
    const GB: f64 = (1u64 << 30) as f64;
    let ring = row.at(0., 6., 36., 36.);
    let width = if label == "Windows" { 66. } else { 54. };
    v.text(row.at(44., 0., width, row.height), label, 13., v.ink, true);
    let text = row.at(46. + width, 0., row.width - width - 46., row.height);
    let Some(((free, total), (used, low))) = space.zip(space.and_then(occupied)) else {
        v.icon(ring, '\u{eda2}', 15., v.dim);
        v.text(text, "Unavailable", 13., v.dim, false);
        return false;
    };
    let accent = v.accent;
    if low {
        v.accent = 0xff7972;
    }
    v.ring(ring, used, '\u{eda2}');
    v.accent = accent;
    let value = format!(
        "{:.1} GB free of {:.1} GB",
        free as f64 / GB,
        total as f64 / GB
    );
    v.text(text, value, 12.5, v.dim, false);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::view::Paint;

    #[test]
    fn wallpaper_grid_fits_the_meter_card_at_each_width() {
        assert_eq!(content_height("wallpaper", 0, 320.), 193.);
        assert_eq!(content_height("wallpaper", 0, 384.), 220.);
    }

    #[test]
    fn drive_values_and_warning_boundary_are_exact() {
        assert_eq!(occupied((0, 0)), None);
        assert_eq!(occupied((101, 100)), None);
        assert_eq!(occupied((0, 100)), Some((1., true)));
        assert_eq!(occupied((10, 100)), Some((0.9, false)));
        assert_eq!(occupied((u64::MAX, u64::MAX)), Some((0., false)));
    }

    #[test]
    fn missing_and_stale_readings_never_present_as_live() {
        assert_eq!(reading_status(false, Some(1)), "Reading unavailable");
        assert_eq!(reading_status(true, Some(13)), "Last sample 13 seconds ago");
        let mut v = View::new(350., 250., (0., 0.), false);
        let chart = Rect::new(0., 0., 320., 84.);
        history(&mut v, chart, &[], true);
        history(&mut v, chart, &[0., 1.], false);
        history(&mut v, chart, &[0., f32::NAN], true);
        history(&mut v, chart, &[0., 1.], true);
        assert_eq!(
            v.layers[0]
                .items
                .iter()
                .filter(|d| matches!(d.paint, Paint::Graph(..)))
                .count(),
            1
        );
    }
}
