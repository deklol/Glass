//! All geometry is in the bar's unscaled coordinates, including the hit targets.
use super::{clock, memory, rate, status_date};
use crate::desktop::Desktop;
use glass_platform::{sources::LocalTime, text_width};
use glass_ui::view::{Rect, View};

#[derive(Default)]
pub(super) struct Status {
    date: [String; 2],
    time: String,
    date_width: f32,
    time_width: f32,
    compact_layout: bool,
    inset: f32,
}

impl Status {
    const HIDDEN: f32 = 24.;
    const DATE_SIZE: f32 = 11.5;
    const QUICK: f32 = 9. + 14. + 8. + 15. + 9.;

    const COMPACT_FONT: f32 = 14.7;

    pub(super) fn new(t: &LocalTime, format: &str, inset: f32, compact_layout: bool) -> Self {
        let time = clock(t, format);
        let sample = if format == "24 h" {
            "00:00"
        } else {
            "00:00 AM"
        };
        if compact_layout {
            return Self {
                time,
                time_width: text_width(sample, Self::COMPACT_FONT, true).ceil().max(48.),
                compact_layout,
                inset: inset.max(13.),
                ..Self::default()
            };
        }
        Self {
            // Reserve both lines once by format so the clock stays put at midnight.
            date_width: text_width("Wednesday 22nd", Self::DATE_SIZE, false)
                .max(text_width("September 0000", Self::DATE_SIZE, false))
                .ceil()
                + 2.,
            time_width: text_width(sample, 13., true),
            compact_layout,
            date: status_date(t),
            time,
            inset,
        }
    }

    pub(super) fn width(&self, compact: bool) -> f32 {
        if self.compact_layout {
            return self.time_width + 20. + 2. * self.inset;
        }
        let extra = if compact {
            0.
        } else {
            Self::HIDDEN + Self::QUICK + self.date_width + 8.
        };
        (2. * self.inset + self.time_width + extra).round()
    }

    pub(super) fn draw(&self, d: &Desktop, v: &mut View, r: Rect) {
        if self.compact_layout {
            let speaker = r.at(self.inset - 4., 0., 24., r.height);
            let muted = d
                .devices
                .volume()
                .or_else(|| d.media.system_volume())
                .is_some_and(|volume| volume.muted);
            let time = r.at(speaker.x - r.x + 27., 0., self.time_width, r.height);
            v.icon(
                speaker,
                if muted { '\u{e74f}' } else { '\u{e767}' },
                16.,
                v.ink,
            );
            v.hit(speaker, "quick");
            v.center(time, &self.time, Self::COMPACT_FONT, v.ink, true);
            let tray = r.at(0., 0., 16., r.height);
            if v.over(r) || d.panel == "overflow" {
                v.icon(tray, '\u{e70e}', 9., v.ink);
            }
            v.hit(tray, "hiddenIcons");
            return;
        }
        let compact = r.width < self.width(false) - 0.5;
        let button = |x, width| r.at(x, r.height * 0.09, width, r.height * 0.82);
        let edge = self.inset.min(9.);
        let outer = self.inset - edge;
        let start = if compact {
            outer
        } else {
            self.inset + Self::HIDDEN + Self::QUICK - 9.
        };
        let home = button(start, r.width - start - outer);
        status_hover(v, home, "home");
        if compact {
            v.center(home, &self.time, 13., v.ink, true);
            return;
        }
        let hidden = button(outer, Self::HIDDEN);
        status_hover(v, hidden, "hiddenIcons");
        v.icon(
            hidden.at((hidden.width - 12.) * 0.5, 0., 12., hidden.height),
            '\u{E70E}',
            12.,
            v.ink,
        );
        v.hit(hidden, "hiddenIcons");
        let quick = button(outer + Self::HIDDEN, start - outer - Self::HIDDEN);
        status_hover(v, quick, "quick");
        let volume = d.devices.volume().or_else(|| d.media.system_volume());
        v.icon(
            quick.at(edge, 0., 14., quick.height),
            if d.stats.network.is_some() {
                '\u{E7F4}'
            } else {
                '\u{E774}'
            },
            14.,
            v.ink,
        );
        v.icon(
            quick.at(edge + 22., 0., 15., quick.height),
            if volume.is_some_and(|vol| vol.muted) {
                '\u{E74F}'
            } else {
                '\u{E767}'
            },
            15.,
            v.ink,
        );
        v.hit(quick, "quick");
        let x = 9.;
        let line = (r.height * 0.5).min(15.);
        let center = home.height * 0.5;
        for (text, y, color) in [
            (&self.date[0], center - line, v.ink),
            (&self.date[1], center, v.dim),
        ] {
            v.center(
                home.at(x, y, self.date_width, line),
                text,
                Self::DATE_SIZE,
                color,
                false,
            );
        }
        v.center(
            home.at(x + self.date_width + 8., 0., self.time_width, home.height),
            &self.time,
            13.,
            v.ink,
            true,
        );
    }
}

fn status_hover(v: &mut View, area: Rect, key: &str) {
    let t = v.fade(key, v.over(area));
    let faint = if v.light_surface() {
        4. / 15.
    } else {
        13. / 255.
    };
    v.rect(area, 10., 0xffffff, t * faint);
}

// Reserve numeric fields by format. Live digits only change the painted text.
#[derive(Default)]
pub(super) struct Meters {
    memory: Option<Reading>,
    disk: Option<Reading>,
    cpu: Option<Reading>,
    network: Option<Reading>,
}

enum Reading {
    Ring {
        glyph: char,
        fraction: f32,
        primary: String,
        secondary: String,
        first: f32,
        second: f32,
    },
    Cpu {
        text: String,
        value: f32,
    },
    Network {
        rates: [String; 2],
        widths: [f32; 2],
    },
}

// DirectWrite uses tabular digits. Add space for large devices based on
// installed capacity, never the changing amount used or free.
fn capacity_width(bytes: u64, sample: &str, size: f32, bold: bool) -> f32 {
    let digits = bytes.div_ceil(1 << 30).max(1).ilog10() + 1;
    let reserved = sample.bytes().take_while(u8::is_ascii_digit).count() as u32;
    text_width(sample, size, bold)
        + digits.saturating_sub(reserved) as f32 * text_width("0", size, bold)
}

impl Reading {
    fn measure(d: &Desktop, name: &str) -> Self {
        match name {
            "memory" | "disk" => {
                let (glyph, fraction, primary, secondary) = if name == "memory" {
                    let m = memory::display(d.stats.memory);
                    (
                        m.icon,
                        m.fraction.unwrap_or_default() as f32,
                        m.percent(),
                        m.summary,
                    )
                } else if let Some((free, total)) = d
                    .stats
                    .disk
                    .filter(|&(free, total)| total > 0 && free <= total)
                {
                    let ratio = 1. - free as f32 / total as f32;
                    if d.cfg.text("disk") == "Used" {
                        (
                            '\u{EDA2}',
                            ratio,
                            format!("{:.0}%", ratio * 100.),
                            "used".into(),
                        )
                    } else {
                        (
                            '\u{EDA2}',
                            ratio,
                            format!("{:.0} GB", free as f64 / 1073741824.),
                            "free".into(),
                        )
                    }
                } else {
                    ('\u{EDA2}', 0., "—".into(), String::new())
                };
                let (first, second) = if name == "memory" {
                    let total = d.stats.memory.map_or(0, |(total, _)| total);
                    (
                        text_width("100%", 13., true),
                        capacity_width(total, "00.0 GB", 12., false),
                    )
                } else if d.cfg.text("disk") == "Used" {
                    (
                        text_width("100%", 13., true),
                        text_width("used", 12., false),
                    )
                } else {
                    let total = d.stats.disk.map_or(0, |(_, total)| total);
                    (
                        capacity_width(total, "000 GB", 13., true),
                        text_width("free", 12., false),
                    )
                };
                Self::Ring {
                    glyph,
                    fraction,
                    primary,
                    secondary,
                    first,
                    second,
                }
            }
            "cpu" => {
                let text = d
                    .stats
                    .cpu
                    .map_or_else(|| "—".into(), |p| format!("{p:.0}%"));
                let value = text_width("100%", 13., true);
                Self::Cpu { text, value }
            }
            "network" => {
                let rates = d.stats.network.map_or_else(
                    || ["—".into(), "—".into()],
                    |(down, up)| [rate(down), rate(up)],
                );
                let widths = [text_width("99 KB/s", 12., false); 2];
                Self::Network { rates, widths }
            }
            _ => unreachable!(),
        }
    }

    fn width(&self, inset: f32) -> f32 {
        let content = match self {
            Self::Ring { first, second, .. } => {
                31. + first + if *second > 0. { 7. + second } else { 0. }
            }
            Self::Cpu { value, .. } => 29. + value + 52.,
            Self::Network {
                widths: [down, up], ..
            } => 2. * 16. + 7. + down + up,
        };
        (content + 2. * inset).round()
    }
}

impl Meters {
    fn slot(&mut self, name: &str) -> &mut Option<Reading> {
        match name {
            "memory" => &mut self.memory,
            "disk" => &mut self.disk,
            "cpu" => &mut self.cpu,
            "network" => &mut self.network,
            _ => unreachable!(),
        }
    }

    pub(super) fn width(&mut self, d: &Desktop, name: &str, inset: f32) -> f32 {
        let reading = self.slot(name).insert(Reading::measure(d, name));
        if d.cfg.enabled("uniform") {
            d.cfg.number("units") as f32
        } else if d.cfg.compact_layout() && name == "cpu" {
            80. + 2. * inset
        } else {
            reading.width(inset)
        }
    }

    pub(super) fn draw(&mut self, d: &Desktop, v: &mut View, r: Rect, name: &str) {
        // DirectWrite remeasures at the scaled font size. Allow one DIP on
        // either side for rounding without moving the text or its neighbours.
        let label = |x, w| r.at(x - 1., 0., w + 2., r.height);
        match self
            .slot(name)
            .take()
            .unwrap_or_else(|| Reading::measure(d, name))
        {
            Reading::Ring {
                glyph,
                fraction,
                primary,
                secondary,
                first,
                second,
            } => {
                let second = second.min((r.width - 38. - first).max(0.));
                let x = (r.width - 31. - first - if second > 0. { 7. + second } else { 0. }) / 2.;
                let accent = v.accent;
                if name == "disk" && fraction > 0.9 {
                    v.accent = 0xff7475;
                }
                v.ring(r.at(x, (r.height - 24.) / 2., 24., 24.), fraction, glyph);
                v.accent = accent;
                v.center(label(x + 31., first), primary, 13., v.ink, true);
                v.center(label(x + 38. + first, second), secondary, 12., v.dim, false);
            }

            Reading::Cpu { text, value } => {
                let inner = r.width - 2. * d.cfg.number("padding") as f32;
                let width = (inner - 29. - value).clamp(0., 52.);
                let x = (r.width - 29. - value - width) * 0.5;
                if d.cfg.afterglow() {
                    let chip = r.at(x, (r.height - 15.) / 2., 15., 15.);
                    v.outline(chip, 3., v.accent, 1., 1.5);
                    v.outline(chip.inset(5.), 0.5, v.accent, 1., 1.4);
                    for p in [4., 10.] {
                        for (a, b) in [(-2., 0.), (15., 17.)] {
                            v.line(
                                chip.x + p,
                                chip.y + a,
                                chip.x + p,
                                chip.y + b,
                                1.5,
                                v.accent,
                            );
                            v.line(
                                chip.x + a,
                                chip.y + p,
                                chip.x + b,
                                chip.y + p,
                                1.5,
                                v.accent,
                            );
                        }
                    }
                } else {
                    v.icon(r.at(x, 0., 15., r.height), '\u{EEA1}', 15., v.ink);
                }
                v.center(label(x + 22., value), text, 13., v.ink, true);
                v.graph(
                    r.at(x + 29. + value, (r.height - 18.) * 0.5, width, 18.),
                    &d.history[0],
                );
            }

            Reading::Network {
                rates,
                widths: [down, up],
            } => {
                // Longer rates can use spare inset inside the existing pill.
                let measured = rates.each_ref().map(|s| text_width(s, 12., false));
                let down = down.max(measured[0]);
                let up = up.max(measured[1]);
                let available = (r.width - 2. * 16. - 7.).max(0.);
                let first = down.min((available - up).max(available * 0.5));
                let second = up.min(available - first);
                let mut x = (available - first - second) / 2.;
                for ((glyph, width), (text, advance)) in [('\u{E74B}', first), ('\u{E74A}', second)]
                    .into_iter()
                    .zip(rates.into_iter().zip(measured))
                {
                    v.icon(r.at(x, 0., 13., r.height), glyph, 13., v.accent_text());
                    let size = (12. * width / advance.max(1.)).clamp(10., 12.);
                    v.center(label(x + 16., width), text, size, v.ink, false);
                    x += 16. + width + 7.;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_status_keeps_clock_and_both_paddings_only() {
        let status = Status {
            date_width: 37.,
            time_width: 56.,
            inset: 13.,
            ..Status::default()
        };
        assert_eq!(status.width(true), 82.);
        assert_eq!(status.width(false), 206.);
        let wider = Status {
            inset: 20.,
            ..status
        };
        assert_eq!(wider.width(true), 96.);
        assert_eq!(wider.width(false), 220.);
    }

    #[test]
    fn date_lines_fit_and_width_stays_stable_across_midnight() {
        let mut time = LocalTime {
            year: 2027,
            month: 9,
            day: 22,
            ..LocalTime::default()
        };
        let status = Status::new(&time, "12 h", 20., false);
        assert_eq!(status.date, ["Wednesday 22nd", "September 2027"]);
        for label in &status.date {
            assert!(text_width(label, Status::DATE_SIZE, false) < status.date_width);
        }
        time.day += 1;
        assert_eq!(
            status.width(false),
            Status::new(&time, "12 h", 20., false).width(false)
        );
    }

    #[test]
    fn compact_clock_reserves_room_for_the_selected_format() {
        let time = LocalTime {
            hour: 23,
            minute: 58,
            ..LocalTime::default()
        };
        for (format, expected) in [("24 h", "23:58"), ("12 h", "11:58 PM")] {
            let status = Status::new(&time, format, 13., true);
            assert_eq!(status.time, expected);
            let width = status.width(false);
            assert_eq!(width, status.width(true));
            assert!(width >= 46. + text_width(expected, Status::COMPACT_FONT, true));
            assert_eq!(
                width,
                Status::new(&LocalTime::default(), format, 13., true).width(false)
            );
        }
    }

    #[test]
    #[ignore = "offscreen status layout using local Windows services"]
    fn trial_pointer_status_separates_hidden_icons_quick_settings_and_clock() {
        let desktop = Desktop::new();
        for (width, height) in [(1920., 1080.), (2560., 1440.)] {
            for scale in [0.84, 1., 1.25] {
                let status = Status::new(&desktop.time, "24 h", 20., false);
                let mut view = View::new(width, height, (-1., -1.), true);
                let bounds = Rect::new(0., 0., status.width(false) * scale, 44. * scale);
                view.layer("bar:status", bounds);
                view.hit(bounds, "clockHome");
                view.page(bounds, scale, |v, r| status.draw(&desktop, v, r));
                let hits = &view.hits;
                assert_eq!(hits.len(), 3);
                assert_eq!(hits[1].action, "hiddenIcons");
                assert_eq!(hits[2].action, "quick");
                let hidden = hits[1].rect;
                let glyph = view.layers.last().unwrap().items.iter()
                    .find(|item| matches!(&item.paint, glass_ui::view::Paint::Text { value, center: true, icon: true, .. } if value == "\u{E70E}"))
                    .expect("hidden icons arrow").rect;
                assert!(
                    (glyph.x + glyph.width * 0.5 - (hidden.x + hidden.width * 0.5)).abs() < 0.01
                );
                assert!(
                    (glyph.y + glyph.height * 0.5 - (hidden.y + hidden.height * 0.5)).abs() < 0.01
                );
                let quick = hits[2].rect;
                assert!((hidden.x + hidden.width - quick.x).abs() < 0.01);
                assert!(hidden.x >= bounds.x && quick.x + quick.width < bounds.width);
            }
        }
    }

    #[test]
    fn automatic_meter_widths_fit_content_with_the_same_inset() {
        let network = |down, up| Reading::Network {
            rates: Default::default(),
            widths: [down, up],
        };
        let disk = Reading::Ring {
            glyph: ' ',
            fraction: 0.,
            primary: String::new(),
            secondary: String::new(),
            first: 37.,
            second: 21.,
        };
        let cpu = Reading::Cpu {
            text: String::new(),
            value: 20.,
        };
        for (reading, content) in [
            (network(32., 32.), 103.),
            (network(57., 40.), 136.),
            (disk, 96.),
            (cpu, 101.),
        ] {
            for inset in [2., 20., 32.] {
                assert_eq!(reading.width(inset), content + 2. * inset);
            }
        }
    }
}
