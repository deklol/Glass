//! All geometry is in the bar's unscaled coordinates, including the hit targets.
use super::{clock, memory, network_rate, status_date};
use crate::desktop::Desktop;
use crate::settings::Settings;
use glass_platform::{
    sources::{Battery, Connection, LocalTime},
    text_width,
};
use glass_ui::style::mix;
use glass_ui::view::{Rect, View};

#[derive(Default)]
pub(super) struct Status {
    battery: Option<Battery>,
    date: [String; 2],
    time: String,
    date_width: f32,
    time_width: f32,
    compact_layout: bool,
    wireless: bool,
    inset: f32,
}

impl Status {
    const BATTERY: f32 = 58.;
    const BELL: f32 = 24.;
    const HIDDEN: f32 = 24.;
    const DATE_SIZE: f32 = 11.5;
    const QUICK: f32 = 9. + 14. + 8. + 15. + 9.;

    const COMPACT_FONT: f32 = 14.7;

    pub(super) fn new(
        t: &LocalTime,
        time_format: &str,
        date_format: &str,
        inset: f32,
        compact_layout: bool,
    ) -> Self {
        // Measure fixed samples, so changing digits or rolling over at midnight
        // doesn't move the clock or the other pills.
        let sample = match time_format {
            "24 h" => "00:00",
            "24 h seconds" => "00:00:00",
            "12 h seconds" => "00:00:00 AM",
            _ => "00:00 AM",
        };
        let date_width = |text| text_width(text, Self::DATE_SIZE, false).ceil() + 2.;
        Self {
            date_width: match date_format {
                "Hidden" => 0.,
                "Short" => date_width("Wed 00 May"),
                "DD/MM/YYYY" | "MM/DD/YYYY" => date_width("00/00/0000"),
                "YYYY-MM-DD" => date_width("0000-00-00"),
                _ => date_width("Wednesday 22nd").max(date_width("September 0000")),
            },
            time_width: if compact_layout {
                text_width(sample, Self::COMPACT_FONT, true).ceil().max(48.)
            } else {
                text_width(sample, 13., true).ceil()
            },
            compact_layout,
            battery: None,
            wireless: false,
            date: status_date(t, date_format),
            time: clock(t, time_format),
            inset: if compact_layout {
                inset.max(13.)
            } else {
                inset
            },
        }
    }

    pub(super) fn with_devices(mut self, connection: Connection, battery: Option<Battery>) -> Self {
        self.wireless = matches!(connection, Connection::Wifi(_));
        self.battery = battery;
        self
    }

    fn date_space(&self) -> f32 {
        if self.date_width > 0. {
            self.date_width + 8.
        } else {
            0.
        }
    }

    pub(super) fn width(&self, compact: bool) -> f32 {
        let mut width = 2. * self.inset + self.time_width + Self::BELL;
        if !compact {
            width += self.date_space();
            if self.battery.is_some() {
                width += Self::BATTERY;
            }
        }
        if self.compact_layout {
            width += if self.wireless { 46. } else { 20. };
        } else if !compact {
            width += Self::HIDDEN + Self::QUICK;
        }
        width.round()
    }

    fn draw_clock(&self, v: &mut View, area: Rect, compact: bool, font: f32) {
        let date_space = if compact { 0. } else { self.date_space() };
        if date_space > 0. {
            let line = (area.height * 0.5).min(15.);
            let y = if self.date[1].is_empty() {
                (area.height - line) * 0.5
            } else {
                area.height * 0.5 - line
            };
            let first = area.at(0., y, self.date_width, line);
            v.center(first, &self.date[0], Self::DATE_SIZE, v.ink, false);
            if !self.date[1].is_empty() {
                v.center(
                    first.at(0., line, self.date_width, line),
                    &self.date[1],
                    Self::DATE_SIZE,
                    v.dim,
                    false,
                );
            }
        }
        v.center(
            area.at(date_space, 0., self.time_width, area.height),
            &self.time,
            font,
            v.ink,
            true,
        );
    }

    pub(super) fn draw(&self, d: &Desktop, v: &mut View, r: Rect) {
        let compact = r.width < self.width(false) - 0.5;
        let mut r = r;
        if let Some(battery) = self.battery.filter(|_| !compact) {
            r.width -= Self::BATTERY;
            draw_battery(
                v,
                r.at(
                    r.width - (self.inset - 5.).max(0.),
                    0.,
                    Self::BATTERY,
                    r.height,
                ),
                battery,
            );
        }
        if self.compact_layout {
            let offset = if self.wireless { 26. } else { 0. };
            let quick = r.at(16., 0., self.inset + 4. + offset, r.height);
            let speaker = r.at(self.inset - 4. + offset, 0., 24., r.height);
            if self.wireless {
                draw_connection(v, quick.at(1., 0., 15., r.height), d.stats.connection);
            }
            let volume = d.devices.volume().or_else(|| d.media.system_volume());
            v.icon(speaker, crate::panels::mixer::speaker(volume), 16., v.ink);
            v.hit(quick, "quick");
            notification_bell(
                d,
                v,
                r.at(
                    quick.width + 16.,
                    r.height * 0.09,
                    Self::BELL,
                    r.height * 0.82,
                ),
            );
            let x = speaker.x - r.x + 27. + Self::BELL;
            self.draw_clock(
                v,
                r.at(x, 0., r.width - x, r.height),
                compact,
                Self::COMPACT_FONT,
            );
            let tray = r.at(0., 0., 16., r.height);
            if v.over(r) || d.panel == "overflow" {
                v.icon(tray, '\u{e70e}', 9., v.ink);
            }
            v.hit(tray, "hiddenIcons");
            return;
        }
        let button = |x, width| r.at(x, r.height * 0.09, width, r.height * 0.82);
        let edge = self.inset.min(9.);
        let outer = self.inset - edge;
        let bell_x = if compact {
            outer
        } else {
            self.inset + Self::HIDDEN + Self::QUICK - 9.
        };
        let start = bell_x + Self::BELL;
        let home = button(start, r.width - start - outer);
        status_hover(v, home, "home");
        if compact {
            notification_bell(d, v, button(bell_x, Self::BELL));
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
        let quick = button(outer + Self::HIDDEN, bell_x - outer - Self::HIDDEN);
        status_hover(v, quick, "quick");
        let volume = d.devices.volume().or_else(|| d.media.system_volume());
        draw_connection(v, quick.at(edge, 0., 14., quick.height), d.stats.connection);
        v.icon(
            quick.at(edge + 22., 0., 15., quick.height),
            crate::panels::mixer::speaker(volume),
            15.,
            v.ink,
        );
        v.hit(quick, "quick");
        notification_bell(d, v, button(bell_x, Self::BELL));
        self.draw_clock(v, home.at(9., 0., home.width - 9., home.height), false, 13.);
    }
}

pub(super) fn notification_bell(d: &Desktop, v: &mut View, area: Rect) {
    status_hover(v, area, "notificationCentre");
    v.icon(area, '\u{ea8f}', 15., v.ink);
    if d.badges.notifications.is_some_and(|count| count > 0) {
        let dot = area.at(area.width * 0.5 + 1., area.height * 0.5 - 10., 8., 8.);
        v.rect(
            dot,
            4.,
            if v.light_surface() {
                0xffffff
            } else {
                0x211f24
            },
            1.,
        );
        v.rect(dot.at(1., 1., 6., 6.), 3., 0xf23847, 1.);
    }
    v.hit(area, "notificationCentre");
}

pub(super) fn visible_battery(d: &Desktop) -> Option<Battery> {
    d.stats.battery.filter(|b| match d.cfg.text("battery") {
        "Always" => true,
        "20% or less" => b.percent <= 20,
        _ => false,
    })
}

pub(super) fn draw_battery(v: &mut View, r: Rect, battery: Battery) {
    let ink = if battery.charging {
        mix(v.ink, 0x42D887, 0.72)
    } else if battery.percent <= 10 {
        mix(v.ink, 0xff5353, 0.8)
    } else if battery.saver || battery.percent <= 20 {
        mix(v.ink, 0xf7a339, 0.75)
    } else {
        v.ink
    };
    let label = format!("{}%", battery.percent);
    let icon = if r.width >= 52. { 20. } else { 0. };
    if icon > 0. {
        // Both Fluent MobBattery families contain eleven consecutive glyphs.
        let first = if battery.charging { 0xEBAB } else { 0xEBA0 };
        let point = first + u32::from(battery.percent / 10);
        if let Some(glyph) = char::from_u32(point) {
            v.icon(r.at(0., 0., icon, r.height), glyph, 15., ink);
        }
    }
    v.center(
        r.at(icon, 0., r.width - icon, r.height),
        &label,
        11.5,
        ink,
        true,
    );
    v.button_hit(r, "system:power", 6.);
    if v.collect_access {
        let state = if battery.charging {
            "Charging"
        } else if battery.saver {
            "Battery saver"
        } else {
            "Battery"
        };
        v.labels.insert(
            "system:power".into(),
            format!("{state} {label} · Power settings"),
        );
    }
}

pub(super) fn draw_connection(v: &mut View, area: Rect, connection: Connection) {
    // The Fluent dot and arcs share a baseline. Keep the empty arcs faintly
    // visible so a weak signal still reads as Wi-Fi at taskbar size.
    const WIFI: char = '\u{E701}';
    let glyph = match connection {
        Connection::Unavailable => '\u{E774}',
        Connection::Wired => '\u{E7F4}',
        Connection::Wifi(Some(4 | 5)) => WIFI,
        Connection::Wifi(bars) => {
            v.icon(area, WIFI, 14., mix(v.base, v.ink, 0.35));
            match bars {
                Some(1) => '\u{E872}',
                Some(2) => '\u{E873}',
                Some(3) => '\u{E874}',
                _ => return,
            }
        }
    };
    v.icon(area, glyph, 14., v.ink);
}

#[test]
fn wireless_status_keeps_empty_arcs_dim_and_never_invents_strength() {
    use glass_ui::view::Paint;
    let icons = |connection| {
        let mut view = View::new(32., 32., (-1., -1.), true);
        let area = Rect::new(0., 0., 14., 32.);
        view.layer("bar:status", area);
        draw_connection(&mut view, area, connection);
        view.layers[0]
            .items
            .iter()
            .filter_map(|item| match &item.paint {
                Paint::Text { value, rgb, .. } if *rgb == view.ink => value.chars().next(),
                _ => None,
            })
            .collect::<String>()
    };
    assert_eq!(icons(Connection::Unavailable), "\u{E774}");
    assert_eq!(icons(Connection::Wired), "\u{E7F4}");
    assert_eq!(icons(Connection::Wifi(None)), "");
    let levels = [
        "", "\u{E872}", "\u{E873}", "\u{E874}", "\u{E701}", "\u{E701}",
    ];
    for (bars, expected) in levels.into_iter().enumerate() {
        assert_eq!(icons(Connection::Wifi(Some(bars as u8))), expected);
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
                let bits = d.cfg.text("networkUnit") == "Bits/s";
                let rates = d.stats.network.map_or_else(
                    || ["—".into(), "—".into()],
                    |(down, up)| [network_rate(down, bits), network_rate(up, bits)],
                );
                let widths =
                    [text_width(if bits { "99.9 Mbps" } else { "99 KB/s" }, 12., false); 2];
                Self::Network { rates, widths }
            }
            _ => unreachable!(),
        }
    }

    fn condensed_width(&self, numbers: bool, inset: f32) -> f32 {
        let (width, symbol) = match self {
            Self::Ring { first, .. } => (*first, 24.),
            Self::Cpu { value, .. } => (*value, 22.),
            Self::Network { widths, .. } => (widths[0].max(widths[1]) + 10., 16.),
        };
        (width + if numbers { 0. } else { symbol } + 2. * inset).round()
    }

    fn draw_condensed(&self, v: &mut View, r: Rect, numbers: bool) {
        let (text, glyph, width) = match self {
            Self::Ring {
                primary,
                glyph,
                first,
                ..
            } => (primary, *glyph, *first),
            Self::Cpu { text, value } => (text, '\u{eea1}', *value),
            Self::Network { rates, widths } => {
                let h = 15_f32.min(r.height * 0.5);
                let x = if numbers { 0. } else { 16. };
                let width = r.width.min(widths[0].max(widths[1]) + 10. + x);
                let left = (r.width - width) * 0.5;
                for (i, (text, glyph)) in rates.iter().zip(['\u{e74b}', '\u{e74a}']).enumerate() {
                    let row = r.at(left, r.height * 0.5 + (i as f32 - 1.) * h, width, h);
                    if !numbers {
                        v.icon(row.at(2., 0., 12., h), glyph, 11., v.accent_text());
                    }
                    let w = (row.width - x).max(1.);
                    let size =
                        11. * ((w - 2.).max(1.) / text_width(text, 11., false).max(1.)).min(1.);
                    v.center(
                        row.at(x, 0., w, h),
                        text,
                        size,
                        if i == 0 { v.ink } else { v.dim },
                        false,
                    );
                }
                return;
            }
        };
        let symbol = if numbers { 0. } else { 20. };
        let width = (width + 2.).min((r.width - symbol).max(1.));
        let x = (r.width - width - symbol) * 0.5;
        if !numbers {
            v.icon(r.at(x, 0., 15., r.height), glyph, 14., v.accent_text());
        }
        let size = 13. * ((width - 2.).max(1.) / text_width(text, 13., true).max(1.)).min(1.);
        v.center(
            r.at(x + symbol, 0., width, r.height),
            text,
            size,
            v.ink,
            true,
        );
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
        let detail = d.cfg.text(Settings::meter_detail_key(name));
        if detail == "Full" && d.cfg.text("theme") == "Drive" && matches!(name, "cpu" | "memory") {
            return 76.;
        }
        let reading = self.slot(name).insert(Reading::measure(d, name));
        if d.cfg.enabled("uniform") {
            d.cfg.number("units") as f32
        } else if detail != "Full" {
            reading.condensed_width(detail == "Numbers", inset)
        } else if d.cfg.compact_layout() && name == "cpu" {
            80. + 2. * inset
        } else {
            reading.width(inset)
        }
    }

    pub(super) fn draw(&mut self, d: &Desktop, v: &mut View, r: Rect, name: &str) {
        let detail = d.cfg.text(Settings::meter_detail_key(name));
        if detail != "Full" {
            self.slot(name)
                .take()
                .unwrap_or_else(|| Reading::measure(d, name))
                .draw_condensed(v, r, detail == "Numbers");
            return;
        }
        if d.cfg.text("theme") == "Drive" && matches!(name, "cpu" | "memory") {
            let (label, value) = if name == "cpu" {
                ("CPU", d.stats.cpu.map(|p| p / 100.))
            } else {
                (
                    "RAM",
                    memory::display(d.stats.memory).fraction.map(|p| p as f32),
                )
            };
            let size = r.height.min(r.width) * 0.85;
            let face = r.at((r.width - size) * 0.5, (r.height - size) * 0.5, size, size);
            let center = face.at(0., 0., size, size);
            v.ring(center, value.unwrap_or(0.), ' ');
            v.center(
                face.at(0., size * 0.27, size, size * 0.2),
                label,
                size * 0.15,
                v.dim,
                true,
            );
            v.center(
                face.at(0., size * 0.47, size, size * 0.28),
                value.map_or("—".into(), |p| format!("{:.0}%", p * 100.)),
                size * 0.23,
                v.ink,
                true,
            );
            return;
        }
        // DirectWrite remeasures at the scaled font size. Allow one DIP on
        // either side for rounding without moving the text or its neighbours.
        let label = |x, w| r.at(x - 1., 0., w + 2., r.height);
        let side = super::themes::on_side(&d.cfg, name);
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
                ..
            } if side => {
                v.ring(r.at(22., 6., 20., 20.), fraction, glyph);
                v.center(r.at(3., 26., 58., 15.), primary, 11., v.ink, true);
                v.center(r.at(3., 41., 58., 15.), secondary, 10., v.dim, false);
            }
            Reading::Cpu { text, .. } if side => {
                v.center(r.at(0., 5., 64., 15.), "CPU", 10., v.dim, false);
                v.center(r.at(0., 20., 64., 17.), text, 12., v.ink, true);
                v.graph(r.at(12., 39., 40., 15.), &d.history[0]);
            }
            Reading::Network { rates, .. } if side => {
                for (text, (glyph, y)) in
                    rates.into_iter().zip([('\u{e74b}', 4.), ('\u{e74a}', 35.)])
                {
                    v.icon(r.at(0., y, 64., 14.), glyph, 12., v.accent_text());
                    v.center(r.at(0., y + 14., 64., 15.), text, 10., v.ink, false);
                }
            }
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
    #[ignore = "offscreen notification bells with synthetic counts"]
    fn render_notification_bells() {
        if crate::run_fixture_in_child("bar::metrics::tests::render_notification_bells") {
            return;
        }
        use glass_ui::view::{Application, Paint};
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        let mut items = Vec::new();
        for (i, (theme, count)) in [
            ("Dark", Some(21)),
            ("Light", Some(1)),
            ("Afterglow", Some(0)),
            ("Metro", None),
        ]
        .into_iter()
        .enumerate()
        {
            d.cfg.set_text("theme", theme);
            d.badges.notifications = count;
            let mut v = View::new(1920., 1080., (-1., -1.), false);
            d.draw(&mut v);
            v.hits.clear();
            v.layer("bells", Rect::new(0., 0., 340., 224.));
            let time = LocalTime {
                year: 2026,
                month: 12,
                day: 30,
                hour: 8,
                minute: 7,
                second: 0,
            };
            let status = Status::new(&time, "12 h", "Full", 13., d.cfg.compact_layout());
            let bounds = Rect::new(8., 6. + i as f32 * 56., status.width(false), 44.);
            crate::bar::themes::material(&mut v, bounds, theme, 22., 1., 0.);
            status.draw(&d, &mut v, bounds);
            let button = |key: &str| v.hits.iter().find(|h| h.action == key).unwrap().rect;
            let volume = button("quick");
            let bell = button("notificationCentre");
            assert_eq!(volume.x + volume.width, bell.x);
            assert!(bell.x + bell.width < bounds.x + bounds.width);
            let layer = v.layers.pop().unwrap();
            assert_eq!(
                layer
                    .items
                    .iter()
                    .any(|item| matches!(item.paint, Paint::Fill(_, 0xf23847, _))),
                count.is_some_and(|n| n > 0)
            );
            items.extend(layer.items);
        }
        let pixels = glass_platform::render_fixture(&items, 340, 224).unwrap();
        assert_eq!(pixels.len(), 340 * 224 * 4);
        if let Some(path) = std::env::var_os("GLASS_THEME_FIXTURES") {
            std::fs::write(
                std::path::Path::new(&path).join("notification-bells.bgra"),
                pixels,
            )
            .unwrap();
        }
    }

    #[test]
    fn compact_status_keeps_bell_clock_and_both_paddings() {
        let status = Status {
            date_width: 37.,
            time_width: 56.,
            inset: 13.,
            ..Status::default()
        };
        assert_eq!(status.width(true), 82. + Status::BELL);
        assert_eq!(status.width(false), 206. + Status::BELL);
        let wider = Status {
            inset: 20.,
            ..status
        };
        assert_eq!(wider.width(true), 96. + Status::BELL);
        assert_eq!(wider.width(false), 220. + Status::BELL);
    }

    #[test]
    fn date_lines_fit_and_width_stays_stable_across_midnight() {
        let mut time = LocalTime {
            year: 2027,
            month: 9,
            day: 22,
            ..LocalTime::default()
        };
        let status = Status::new(&time, "12 h", "Full", 20., false);
        assert_eq!(status.date, ["Wednesday 22nd", "September 2027"]);
        for label in &status.date {
            assert!(text_width(label, Status::DATE_SIZE, false) < status.date_width);
        }
        time.day += 1;
        assert_eq!(
            status.width(false),
            Status::new(&time, "12 h", "Full", 20., false).width(false)
        );
    }

    #[test]
    fn date_options_keep_the_time_stable_and_collapse_on_narrow_bars() {
        let morning = LocalTime {
            year: 2026,
            month: 1,
            day: 1,
            hour: 1,
            minute: 2,
            second: 3,
        };
        let evening = LocalTime {
            year: 2027,
            month: 9,
            day: 22,
            hour: 23,
            minute: 59,
            second: 59,
        };
        for afterglow in [false, true] {
            let status = |t, date| Status::new(t, "12 h seconds", date, 13., afterglow);
            let hidden = status(&morning, "Hidden");
            assert_eq!(hidden.date_space(), 0.);
            assert_eq!(
                hidden.width(false) - hidden.time_width,
                Status::BELL + if afterglow { 46. } else { 105. }
            );
            for date in ["Full", "Short", "DD/MM/YYYY", "MM/DD/YYYY", "YYYY-MM-DD"] {
                let early = status(&morning, date);
                let late = status(&evening, date);
                assert_eq!(early.width(false), late.width(false));
                assert_eq!(late.width(true), hidden.width(true));
                assert_eq!(
                    late.width(false) - hidden.width(false),
                    late.date_width + 8.
                );
                for label in &late.date {
                    assert!(text_width(label, Status::DATE_SIZE, false) <= late.date_width);
                }
            }
        }
    }

    #[test]
    fn date_rows_are_centred_and_hidden_dates_leave_no_gap() {
        let time = LocalTime {
            year: 2026,
            month: 12,
            day: 9,
            ..Default::default()
        };
        for (date, compact, rows) in [
            ("Full", false, 2),
            ("Short", false, 1),
            ("Hidden", false, 0),
            ("Full", true, 0),
        ] {
            let status = Status::new(&time, "24 h", date, 13., false);
            let mut view = View::new(320., 42., (-1., -1.), false);
            let area = Rect::new(0., 0., 320., 42.);
            view.layer("clock", area);
            status.draw_clock(&mut view, area, compact, 13.);
            let items = &view.layers[0].items;
            assert_eq!(items.len(), rows + 1);
            let clock = items[rows].rect;
            if rows == 0 {
                assert_eq!(clock.x, 0.);
            } else {
                let last = items[rows - 1].rect;
                assert_eq!(items[0].rect.y + last.y + last.height, area.height);
                assert_eq!(clock.x, last.x + last.width + 8.);
            }
        }
    }

    #[test]
    fn compact_wifi_width_tracks_adapter_and_stays_stable_across_signal_changes() {
        let status = |connection| {
            Status::new(&LocalTime::default(), "24 h", "Hidden", 13., true)
                .with_devices(connection, None)
                .width(false)
        };
        let base = status(Connection::Wired);
        for level in [None, Some(0), Some(2), Some(5)] {
            assert_eq!(status(Connection::Wifi(level)), base + 26.);
        }
    }

    #[test]
    fn compact_clock_reserves_room_for_the_selected_format() {
        let time = LocalTime {
            hour: 23,
            minute: 58,
            second: 4,
            ..LocalTime::default()
        };
        for (format, expected) in [
            ("24 h", "23:58"),
            ("12 h", "11:58 PM"),
            ("24 h seconds", "23:58:04"),
            ("12 h seconds", "11:58:04 PM"),
        ] {
            let status = Status::new(&time, format, "Hidden", 13., true);
            assert_eq!(status.time, expected);
            let width = status.width(false);
            assert_eq!(width, status.width(true));
            assert!(width >= 46. + text_width(expected, Status::COMPACT_FONT, true));
            assert_eq!(
                width,
                Status::new(&LocalTime::default(), format, "Hidden", 13., true).width(false)
            );
        }
    }

    #[test]
    #[ignore = "offscreen status layout with synthetic battery readings"]
    fn trial_battery_preserves_clock_width_and_never_overlaps_other_buttons() {
        let mut d = Desktop::new();
        d.cfg = crate::settings::Settings::default();
        for compact in [false, true] {
            let status = |battery| {
                Status::new(&LocalTime::default(), "24 h", "Full", 13., compact)
                    .with_devices(Connection::Wifi(Some(3)), battery)
            };
            let base = status(None);
            for percent in [0, 9, 20, 21, 99, 100] {
                d.stats.battery = Some(Battery {
                    percent,
                    charging: percent == 100,
                    saver: percent < 20,
                });
                d.cfg.set_text("battery", "20% or less");
                assert_eq!(visible_battery(&d).is_some(), percent <= 20);
                d.cfg.set_text("battery", "Always");
                let with = status(visible_battery(&d));
                assert_eq!(with.width(true), base.width(true));
                assert_eq!(with.width(false), base.width(false) + Status::BATTERY);
                let r = Rect::new(0., 0., with.width(false), 44.);
                let mut view = View::new(r.width, r.height, (-1., -1.), true);
                view.layer("bar:status", r);
                with.draw(&d, &mut view, r);
                let button = view
                    .hits
                    .iter()
                    .find(|h| h.action == "system:power")
                    .unwrap()
                    .rect;
                assert!(button.x + button.width <= r.width);
                assert!(
                    view.hits
                        .iter()
                        .filter(|h| h.action != "system:power")
                        .all(|h| h.rect.x + h.rect.width <= button.x)
                );
                d.cfg.set_text("battery", "Hidden");
                assert!(visible_battery(&d).is_none());
            }
        }
    }

    #[test]
    #[ignore = "offscreen status layout using local Windows services"]
    fn trial_pointer_status_separates_hidden_icons_quick_settings_and_clock() {
        let desktop = Desktop::new();
        for (width, height) in [(1920., 1080.), (2560., 1440.)] {
            for scale in [0.84, 1., 1.25] {
                let status = Status::new(&desktop.time, "24 h", "Full", 20., false);
                let mut view = View::new(width, height, (-1., -1.), true);
                let bounds = Rect::new(0., 0., status.width(false) * scale, 44. * scale);
                view.layer("bar:status", bounds);
                view.hit(bounds, "clockHome");
                view.page(bounds, scale, |v, r| status.draw(&desktop, v, r));
                let hits = &view.hits;
                assert_eq!(hits.len(), 4);
                assert_eq!(hits[3].action, "notificationCentre");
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
                assert!((quick.x + quick.width - hits[3].rect.x).abs() < 0.01);
                assert!((hidden.x + hidden.width - quick.x).abs() < 0.01);
                assert!(hidden.x >= bounds.x && quick.x + quick.width < bounds.width);
            }
        }
    }

    #[test]
    #[ignore = "offscreen condensed meters with synthetic readings and Windows text metrics"]
    fn trial_condensed_meter_labels_fit_side_and_horizontal_bars() {
        use glass_ui::view::Paint;
        let mut d = Desktop::new();
        d.cfg = Settings::default();
        d.stats.network = Some((123_456_789, 1_234_567));
        d.stats.disk = Some((512 << 30, 1024 << 30));
        d.stats.cpu = Some(100.);
        d.stats.memory = Some((32 << 30, 12 << 30));
        for detail in ["Numbers", "Compact"] {
            for unit in ["Bits/s", "Bytes/s"] {
                d.cfg.set_text("networkUnit", unit);
                for id in ["cpu", "memory", "disk", "network"] {
                    d.cfg.set_text(Settings::meter_detail_key(id), detail);
                    let mut meters = Meters::default();
                    let full = meters.width(&d, id, 20.);
                    for width in [64., full] {
                        let bounds = Rect::new(0., 0., width, 44.);
                        let mut v = View::new(width, 44., (-1., -1.), false);
                        v.layer(id, bounds);
                        meters.draw(&d, &mut v, bounds, id);
                        let mut labels = 0;
                        for item in &v.layers[0].items {
                            if let Paint::Text {
                                value,
                                size,
                                bold,
                                icon: false,
                                ..
                            } = &item.paint
                            {
                                labels += 1;
                                assert!(
                                    text_width(value, *size, *bold) <= item.rect.width,
                                    "{id} {value} {detail} {width}"
                                );
                                assert!(
                                    item.rect.x >= 0.
                                        && item.rect.x + item.rect.width <= width + 0.01
                                );
                            }
                        }
                        assert_eq!(labels, if id == "network" { 2 } else { 1 });
                    }
                }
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
        assert_eq!(cpu.condensed_width(true, 8.), 36.);
        assert_eq!(cpu.condensed_width(false, 8.), 58.);
        assert_eq!(disk.condensed_width(false, 8.), 77.);
        assert_eq!(network(45., 46.).condensed_width(false, 8.), 88.);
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
