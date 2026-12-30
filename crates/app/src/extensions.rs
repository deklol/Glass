//! Declarative pills and optional native panels. External data is always literal.
use crate::{bar, desktop::Desktop};
use glass_platform::{
    pill_feed::{Snapshot, valid_label},
    sources::{LocalTime, MeterDemand, Stats},
};
use glass_ui::{
    style::{parse_hex, readable},
    view::{Rect, View},
};
use serde::{Deserialize, Serialize, Serializer};
use std::{fmt::Write, ops::Range};

pub(crate) const SLOTS: [&str; 8] = [
    "custom1", "custom2", "custom3", "custom4", "custom5", "custom6", "custom7", "custom8",
];
pub(crate) const MAX_BYTES: usize = 4096;
pub(crate) const TEMPLATE: &str = include_str!("../../../examples/pill.json");

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pill {
    version: u8,
    name: String,
    text: Line,
    detail: Option<Line>,
    width: Option<u16>,
    icon: Option<Icon>,
    colour: Option<String>,
    open: Option<Panel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rows: Vec<Reading>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reading {
    label: String,
    value: Line,
    open: Option<Panel>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Icon {
    Network,
    Clock,
    Calendar,
    Cpu,
    Memory,
    Disk,
    Star,
    Apps,
    Settings,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Panel {
    Home,
    Quick,
    Start,
    Pills,
    Hardware,
    Cpu,
    Memory,
    Disk,
    Network,
    Player,
    Mixer,
}

impl Panel {
    fn action(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Start => "start",
            Self::Quick => "quick",
            Self::Pills => "settings:Pills",
            Self::Hardware => "hardware",
            Self::Cpu => "widget:cpu",
            Self::Memory => "widget:memory",
            Self::Disk => "widget:disk",
            Self::Network => "widget:network",
            Self::Player => "player",
            Self::Mixer => "quick:Mixer",
        }
    }
}

impl Pill {
    pub fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() > MAX_BYTES {
            return Err("Choose a pill file no larger than 4 KB.");
        }
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        if bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
            return Err("Choose a UTF-8 JSON object made from the pill template.");
        }
        let pill: Self = serde_json::from_slice(bytes).map_err(
            |_| "Check the JSON fields, icons and placeholders against the pill template.",
        )?;
        pill.check()?;
        Ok(pill)
    }

    fn check(&self) -> Result<(), &'static str> {
        if self.version != 1 {
            return Err("This version of Glass supports version 1 pills.");
        }
        if !valid_label(&self.name, 24) || self.name.trim() != self.name {
            return Err("Give the pill a short name up to 24 characters with no outer spaces.");
        }
        if self.width.is_some_and(|w| !(64..=280).contains(&w)) {
            return Err("Set the content width between 64 and 280.");
        }
        if self.rows.len() > 8 || (!self.rows.is_empty() && self.open.is_some()) {
            return Err("Use up to eight panel rows or one destination.");
        }
        if self
            .rows
            .iter()
            .any(|row| !valid_label(&row.label, 32) || row.label.trim() != row.label)
        {
            return Err("Use short row labels up to 32 characters.");
        }
        if let Some(colour) = &self.colour
            && (self.icon.is_none() || parse_hex(colour).is_none())
        {
            return Err("Set an icon and use #RRGGBB for its colour.");
        }
        Ok(())
    }

    pub fn valid(&self) -> bool {
        self.check().is_ok()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn action(&self) -> &'static str {
        self.open.unwrap_or(Panel::Home).action()
    }

    pub fn has_panel(&self) -> bool {
        !self.rows.is_empty()
    }

    pub fn destination(&self, index: usize) -> Option<&'static str> {
        Some(self.rows.get(index)?.open?.action())
    }

    fn fields(&self, expanded: bool) -> impl Iterator<Item = Field> {
        std::iter::once(&self.text)
            .chain(&self.detail)
            .chain(self.rows.iter().filter(move |_| expanded).map(|r| &r.value))
            .flat_map(|line| line.fields.iter().map(|(_, field)| *field))
    }

    pub fn uses_feed(&self) -> bool {
        self.needs_feed(true)
    }

    pub fn needs_feed(&self, expanded: bool) -> bool {
        self.fields(expanded)
            .any(|field| matches!(field, Field::Value | Field::Detail))
    }

    pub fn add_demand(&self, demand: &mut MeterDemand, expanded: bool) {
        for field in self.fields(expanded) {
            match field {
                Field::Cpu => demand.cpu = true,
                Field::Memory => demand.memory = true,
                Field::DiskFree => demand.disk = true,
                Field::Down | Field::Up => demand.network = true,
                Field::Time | Field::Date | Field::Windows | Field::Value | Field::Detail => {}
            }
        }
    }

    pub fn width(&self, padding: f32) -> f32 {
        f32::from(self.width.unwrap_or(116)) + 2. * padding
    }

    pub fn height(&self) -> f32 {
        68. + 54. * self.rows.len() as f32
    }

    pub fn panel(&self, d: &Desktop, v: &mut View, r: Rect) -> f32 {
        let w = r.width - 32.;
        let max = (self.height() - r.height).max(0.);
        let header = r.at(16., 10., w, 32.);
        v.text(
            header.at(0., 0., w - 76., 32.),
            &self.name,
            16.,
            v.ink,
            true,
        );
        v.tool(
            header.at(w - 68., 0., 32., 32.),
            '\u{e713}',
            format!("configurePill:{}", d.panel),
        );
        v.tool(header.at(w - 32., 0., 32., 32.), '\u{e711}', "close");
        let outer = v.current_clip();
        let body = r.at(16., 52., w, (r.height - 64.).max(0.));
        v.clip(Some(outer.map_or(body, |clip| clip.intersection(body))));
        let feed = d.pill_snapshot(&d.panel);
        for (i, item) in self.rows.iter().enumerate() {
            let row = body.at(0., 54. * i as f32 - d.scroll.clamp(0., max), w, 50.);
            if row.y + row.height <= body.y || row.y >= body.y + body.height {
                continue;
            }
            let text = item.value.show(d, feed);
            let mut width = w - 24.;
            v.rect(row, 12., v.ink, 0.055);
            let face = if item.open.is_some() {
                let action = format!("pillRow:{}:{i}", d.panel);
                let face = v.button_face(row, &action, false);
                v.icon(face.at(w - 32., 0., 20., 50.), '\u{e76c}', 12., v.dim);
                if v.collect_access {
                    v.labels
                        .insert(action.clone(), format!("{} · {text}", item.label));
                }
                v.button_hit(row, action, 12.);
                width -= 24.;
                face
            } else {
                row
            };
            v.text(face.at(12., 4., width, 18.), &item.label, 12., v.dim, false);
            v.scrolling_text(face.at(12., 22., width, 22.), &text, 14., v.ink, true);
        }
        v.clip(outer);
        max
    }

    pub fn draw(&self, d: &Desktop, v: &mut View, r: Rect, feed: Option<&Snapshot>) {
        let stacked = crate::bar::themes::on_side(&d.cfg, "custom");
        let pad = d.cfg.number("padding") as f32;
        let mut x = pad;
        if let Some(icon) = self.icon {
            let glyph = match icon {
                Icon::Network => '\u{e7f4}',
                Icon::Clock => '\u{e823}',
                Icon::Calendar => '\u{e787}',
                Icon::Cpu => '\u{eea1}',
                Icon::Memory => '\u{eea0}',
                Icon::Disk => '\u{eda2}',
                Icon::Star => '\u{e735}',
                Icon::Apps => '\u{e8a9}',
                Icon::Settings => '\u{e713}',
            };
            let tint = self
                .colour
                .as_deref()
                .and_then(parse_hex)
                .unwrap_or(v.accent);
            v.icon(
                if stacked {
                    r.at(0., 7., r.width, 18.)
                } else {
                    r.at(x, 0., 16., r.height)
                },
                glyph,
                16.,
                readable(tint, v.base),
            );
            x += 23.;
        }
        let width = (r.width - x - pad).max(0.);
        let render = |line: &Line| line.show(d, feed);
        if stacked {
            let top = if self.icon.is_some() {
                26.
            } else {
                (r.height - 30.) * 0.5
            };
            let area = r.at(5., top, r.width - 10., 15.);
            v.scrolling_text(area, &render(&self.text), 11., v.ink, true);
            if let Some(detail) = &self.detail {
                v.scrolling_text(
                    area.at(0., 15., area.width, 15.),
                    &render(detail),
                    10.,
                    v.dim,
                    false,
                );
            }
        } else if let Some(detail) = &self.detail {
            let mid = r.height * 0.5;
            let h = mid.min(16.);
            v.scrolling_text(
                r.at(x, mid - h, width, h),
                &render(&self.text),
                12.5,
                v.ink,
                true,
            );
            v.scrolling_text(r.at(x, mid, width, h), &render(detail), 12., v.dim, false);
        } else {
            let area = r.at(x, 0., width, r.height);
            let text = render(&self.text);
            if v.title_speed.is_some() && glass_platform::text_width(&text, 13., true) > width {
                v.scrolling_text(area, &text, 13., v.ink, true);
            } else {
                v.center(area, text, 13., v.ink, true);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Field {
    Cpu,
    Memory,
    DiskFree,
    Down,
    Up,
    Time,
    Date,
    Windows,
    Value,
    Detail,
}

/// Compile the two short lines once on import or settings load. Only the
/// original text is stored on disk, so saved offsets can never be supplied.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(try_from = "String")]
struct Line {
    source: String,
    fields: Vec<(Range<usize>, Field)>,
}

impl Serialize for Line {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.source)
    }
}

impl TryFrom<String> for Line {
    type Error = &'static str;

    fn try_from(source: String) -> Result<Self, Self::Error> {
        use serde::de::value::{Error, StrDeserializer};
        if !valid_label(&source, 48) {
            return Err("Use 1 to 48 characters per line.");
        }
        let mut fields = Vec::new();
        let mut braces = source.match_indices(['{', '}']);
        while let Some((start, open)) = braces.next() {
            let Some((end, "}")) = braces.next() else {
                return Err("Unmatched placeholder.");
            };
            if open != "{" || fields.len() >= 4 {
                return Err("Use up to four placeholders per line.");
            }
            let key = StrDeserializer::<Error>::new(&source[start + 1..end]);
            let field = Field::deserialize(key).map_err(|_| "Unknown placeholder.")?;
            fields.push((start..end + 1, field));
        }
        Ok(Self { source, fields })
    }
}

impl Line {
    fn show(&self, d: &Desktop, feed: Option<&Snapshot>) -> String {
        self.render(
            &d.stats,
            d.time,
            d.cfg.taskbar_time(),
            d.cfg.text("taskbarDate"),
            d.windows.len(),
            feed,
        )
    }

    fn render(
        &self,
        stats: &Stats,
        time: LocalTime,
        clock: &str,
        date: &str,
        windows: usize,
        feed: Option<&Snapshot>,
    ) -> String {
        let mut text = String::with_capacity(self.source.len() + self.fields.len() * 8);
        let mut last = 0;
        for (range, field) in &self.fields {
            text.push_str(&self.source[last..range.start]);
            last = range.end;
            match field {
                Field::Cpu if let Some(cpu) = stats.cpu.filter(|n| (0.0..=100.).contains(n)) => {
                    write!(text, "{cpu:.0}%").unwrap();
                }
                Field::Memory
                    if let Some((total, free)) = stats.memory
                        && total > 0
                        && free <= total =>
                {
                    let percent = ((total - free) as f64 / total as f64 * 100.).round() as u32;
                    write!(text, "{percent}%").unwrap();
                }
                Field::DiskFree
                    if let Some((free, total)) = stats.disk
                        && total > 0
                        && free <= total =>
                {
                    write!(text, "{:.0} GB", free as f64 / 1_073_741_824.).unwrap();
                }
                Field::Down | Field::Up if let Some((down, up)) = stats.network => {
                    text.push_str(&bar::rate(if *field == Field::Down { down } else { up }));
                }
                Field::Time => text.push_str(&bar::clock(&time, clock)),
                Field::Date => {
                    let [first, second] = bar::status_date(&time, date);
                    text.push_str(&first);
                    if !second.is_empty() {
                        text.push(' ');
                        text.push_str(&second);
                    }
                }
                Field::Windows => write!(text, "{windows}").unwrap(),
                Field::Value if let Some(data) = feed => text.push_str(&data.value),
                Field::Detail
                    if let Some(data) = feed
                        && !data.detail.is_empty() =>
                {
                    text.push_str(&data.detail);
                }
                _ => text.push('—'),
            }
        }
        text.push_str(&self.source[last..]);
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn template_survives_import_and_settings_reload_with_live_values() {
        let pill = Pill::parse(TEMPLATE.as_bytes()).unwrap();
        assert!(pill.valid());
        assert_eq!(pill.name(), "Network speeds");
        assert_eq!(pill.action(), "widget:network");
        assert_eq!(pill.width(20.), 166.);
        let bytes = serde_json::to_vec(&pill).unwrap();
        assert_eq!(serde_json::from_slice::<Pill>(&bytes).unwrap(), pill);
        let stats = Stats {
            network: Some((1 << 20, 4 << 10)),
            ..Stats::default()
        };
        let show =
            |line: &Line| line.render(&stats, LocalTime::default(), "24 h", "DD/MM/YYYY", 0, None);
        assert_eq!(show(&pill.text), "Down 1.0 MB/s");
        assert_eq!(show(pill.detail.as_ref().unwrap()), "Up 4 KB/s");
        let mut demand = MeterDemand {
            memory: true,
            ..MeterDemand::default()
        };
        pill.add_demand(&mut demand, false);
        assert_eq!(
            demand,
            MeterDemand {
                memory: true,
                network: true,
                ..MeterDemand::default()
            }
        );
    }

    #[test]
    fn documented_examples_are_importable() {
        let mut examples = include_str!("../../../docs/pills.md")
            .split("```json")
            .skip(1)
            .map(|block| Pill::parse(block.split_once("```").unwrap().0.as_bytes()).unwrap());
        assert_eq!(
            examples.next().unwrap(),
            Pill::parse(TEMPLATE.as_bytes()).unwrap()
        );
        let system = examples.next().unwrap();
        assert_eq!(system.action(), "hardware");
        assert_eq!(system.colour.as_deref(), Some("#80DBCA"));
        assert_eq!(examples.count(), 0);
    }

    #[test]
    fn external_fields_are_display_only_and_never_reparsed() {
        let example = include_str!("../../../docs/plugin-feed.md")
            .split_once("```json")
            .unwrap()
            .1
            .split_once("```")
            .unwrap()
            .0;
        let pill = Pill::parse(example.as_bytes()).unwrap();
        assert!(pill.uses_feed());
        assert!(!Pill::parse(TEMPLATE.as_bytes()).unwrap().uses_feed());
        let mut demand = MeterDemand::default();
        pill.add_demand(&mut demand, false);
        assert_eq!(demand, MeterDemand::default());
        let snapshot = Snapshot {
            value: "{cpu}".into(),
            detail: "Café ☕".into(),
        };
        let show = |line: &Line, feed: Option<&Snapshot>| {
            line.render(
                &Stats::default(),
                LocalTime::default(),
                "24 h",
                "DD/MM/YYYY",
                0,
                feed,
            )
        };
        assert_eq!(show(&pill.text, None), "—");
        assert_eq!(show(&pill.text, Some(&snapshot)), "{cpu}");
        assert_eq!(
            show(pill.detail.as_ref().unwrap(), Some(&snapshot)),
            "Café ☕"
        );
        let secondary = Pill::parse(
            br#"{"version":1,"name":"Jobs","text":"{windows}","detail":"Queue {detail}"}"#,
        )
        .unwrap();
        assert!(secondary.uses_feed());
        let empty = Snapshot {
            detail: String::new(),
            ..snapshot
        };
        assert_eq!(
            show(secondary.detail.as_ref().unwrap(), Some(&empty)),
            "Queue —"
        );
    }

    #[test]
    fn multiple_readings_use_existing_samples_and_distinguish_zero_from_missing() {
        let pill = Pill::parse(
            br#"{"version":1,"name":"System","text":"{cpu} {memory} {diskFree}","detail":"{date} {time} ({windows})"}"#
        ).unwrap();
        let mut demand = MeterDemand::default();
        pill.add_demand(&mut demand, false);
        assert!(demand.cpu && demand.memory && demand.disk && !demand.network);
        let time = LocalTime {
            year: 2028,
            month: 2,
            day: 29,
            hour: 13,
            minute: 4,
            second: 0,
        };
        let mut stats = Stats {
            memory: Some((0, 0)),
            disk: Some((3, 1)),
            ..Stats::default()
        };
        assert_eq!(
            pill.text
                .render(&stats, time, "24 h", "DD/MM/YYYY", 0, None),
            "— — —"
        );
        stats.cpu = Some(0.);
        stats.memory = Some((8, 7));
        stats.disk = Some((1 << 30, 2 << 30));
        assert_eq!(
            pill.text
                .render(&stats, time, "24 h", "DD/MM/YYYY", 0, None),
            "0% 13% 1 GB"
        );
        let detail = pill.detail.unwrap();
        assert_eq!(
            detail.render(&stats, time, "24 h seconds", "YYYY-MM-DD", 8, None),
            "2028-02-29 13:04:00 (8)"
        );
        assert_eq!(
            detail.render(&stats, time, "24 h", "Full", 8, None),
            "Tuesday 29th February 2028 13:04 (8)"
        );
        assert_eq!(
            detail.render(&stats, time, "12 h", "DD/MM/YYYY", 8, None),
            "29/02/2028 1:04 PM (8)"
        );
    }

    #[test]
    fn labels_are_literal_and_cannot_subscribe_to_background_work() {
        let pill = Pill::parse(
            "\u{FEFF}{\"version\":1,\"name\":\"Note\",\"text\":\"Café ☕\"}".as_bytes(),
        )
        .unwrap();
        let mut demand = MeterDemand::default();
        pill.add_demand(&mut demand, false);
        assert_eq!(demand, MeterDemand::default());
        assert_eq!(pill.action(), "home");
        let line = Line::try_from("Café ☕ {windows}件".to_owned()).unwrap();
        assert_eq!(
            line.render(
                &Stats::default(),
                LocalTime::default(),
                "24 h",
                "DD/MM/YYYY",
                3,
                None
            ),
            "Café ☕ 3件"
        );
    }

    #[test]
    fn panel_rows_only_subscribe_while_open_and_never_accept_arbitrary_commands() {
        let sample = include_bytes!("../../../examples/dashboard.json");
        let pill = Pill::parse(sample).unwrap();
        assert!(pill.has_panel());
        let mut demand = MeterDemand::default();
        pill.add_demand(&mut demand, false);
        assert!(!demand.network && !demand.cpu);
        assert!(pill.uses_feed() && !pill.needs_feed(false));
        pill.add_demand(&mut demand, true);
        assert!(demand.network && demand.cpu && pill.needs_feed(true));
        assert_eq!(pill.destination(0), Some("hardware"));
        assert_eq!(pill.destination(3), None);
        assert_eq!(pill.destination(usize::MAX), None);
        assert_eq!(
            serde_json::from_slice::<Pill>(&serde_json::to_vec(&pill).unwrap()).unwrap(),
            pill
        );
        let mut invalid = serde_json::from_slice::<serde_json::Value>(sample).unwrap();
        invalid["rows"][0]["open"] = json!("launch:0");
        assert!(Pill::parse(&serde_json::to_vec(&invalid).unwrap()).is_err());
        invalid["rows"] = json!(vec![json!({"label":"row","value":"{cpu}"}); 9]);
        assert!(Pill::parse(&serde_json::to_vec(&invalid).unwrap()).is_err());
    }

    #[test]
    fn invalid_imports_and_unsupported_actions_are_rejected() {
        let mut file = vec![b' '; MAX_BYTES + 1];
        file[..TEMPLATE.len()].copy_from_slice(TEMPLATE.as_bytes());
        assert!(Pill::parse(&file).is_err());
        assert!(
            Pill::parse(br#"{"version":1,"name":"X","text":"ok","open":"cpu","open":"disk"}"#)
                .is_err()
        );
        let template = serde_json::from_str::<serde_json::Value>(TEMPLATE).unwrap();
        for (key, value) in [
            ("version", json!(2)),
            ("name", json!("👋".repeat(13))),
            ("name", json!("  ")),
            ("text", json!("a\nb")),
            ("text", json!("π{time")),
            ("text", json!("{cpu}}")),
            ("text", json!("{time}{time}{time}{time}{time}")),
            ("text", json!("a".repeat(49))),
            ("detail", json!("{clipboard}")),
            ("path", json!("external.json")),
            ("pairing", json!("fedcba9876543210fedcba9876543210")),
            ("detail", json!("label\u{202e}")),
            ("width", json!(63)),
            ("width", json!(281)),
            ("colour", json!("#abc")),
            ("icon", json!("file:///example")),
            ("open", json!("power:shutdown")),
            ("command", json!("external")),
        ] {
            let mut data = template.clone();
            data[key] = value;
            assert!(
                Pill::parse(&serde_json::to_vec(&data).unwrap()).is_err(),
                "{data}"
            );
        }
    }
}
