//! Session-local choices for comparing the HTML preview. No device writes.
use super::{Desktop, Rect, View, Volume, scroll_area};
use crate::desktop::samples::details;

const OPTIONS: [(&str, &str, [&str; 3]); 4] = [
    ("WiFi", "Wi-Fi", ["Home", "Guest", "Studio"]),
    (
        "Bluetooth",
        "Bluetooth",
        ["Headphones", "Mouse", "Keyboard"],
    ),
    (
        "Sound",
        "Output device",
        ["Speakers", "Headphones", "Display audio"],
    ),
    (
        "Power",
        "Power mode",
        ["Best power efficiency", "Balanced", "Best performance"],
    ),
];

// These IDs never share a namespace with the executable catalogue.
pub(super) const EXAMPLES: [&str; 10] = [
    "chat", "nvidia", "security", "player", "steam", "battle", "generic", "terminal", "whatsapp",
    "firefox",
];

pub(crate) struct Devices {
    pub preview: bool,
    pub air: bool,
    radios: [bool; 2],
    choices: [Option<usize>; 4],
    volume: Volume,
    pins: Vec<usize>,
    artwork: [Option<usize>; EXAMPLES.len()],
}

impl Default for Devices {
    fn default() -> Self {
        Self {
            preview: false,
            air: false,
            radios: [true, true],
            choices: [Some(0), None, Some(0), Some(1)],
            volume: Volume {
                percent: 48,
                muted: false,
            },
            pins: Vec::new(),
            artwork: [None; EXAMPLES.len()],
        }
    }
}

impl Devices {
    pub(crate) fn volume(&self) -> Option<Volume> {
        self.preview.then_some(Volume {
            percent: if self.volume.muted {
                0
            } else {
                self.volume.percent
            },
            muted: self.volume.muted,
        })
    }

    pub(crate) fn set_volume(&mut self, level: u8) {
        if self.preview && level <= 100 {
            self.volume.muted = level == 0;
            if level != 0 {
                self.volume.percent = level;
            }
        }
    }

    pub(crate) fn tray_count(&self) -> usize {
        if self.preview { self.pins.len() } else { 0 }
    }

    pub(crate) fn tray_entry(&self, index: usize) -> Option<(&'static str, bool)> {
        let name = details(EXAMPLES.get(index)?).0;
        self.preview.then(|| (name, self.pins.contains(&index)))
    }

    /// Cache artwork indices only. These never become command targets.
    pub(crate) fn set_icon_catalog(&mut self, names: &crate::desktop::AppNames) {
        self.artwork = EXAMPLES.map(|id| names.unique(details(id).0));
    }

    pub(super) fn icon(&self, v: &mut View, r: Rect, index: usize, size: f32) {
        let (name, _, glyph, color) = details(EXAMPLES[index]);
        if let Some(i) = self.artwork[index] {
            v.app_icon(
                r.at((r.width - size) * 0.5, (r.height - size) * 0.5, size, size),
                -(i as isize) - 1,
                name,
            );
        } else {
            v.icon(r, glyph, size, color);
        }
    }

    pub(super) fn tray_command(&self, arg: &str) -> Option<(&'static str, bool)> {
        let (op, value) = arg.split_once(':')?;
        if !self.preview || !matches!(op, "open" | "close") {
            return None;
        }
        Some((*EXAMPLES.get(value.parse::<usize>().ok()?)?, op == "open"))
    }

    pub(crate) fn draw_side_tray(&self, v: &mut View, r: Rect) {
        let top = (r.height - self.tray_count() as f32 * 30.) * 0.5;
        for (i, &id) in self.pins.iter().take(self.tray_count()).enumerate() {
            tray_icon(
                self,
                v,
                r.at(0., top + 30. * i as f32, r.width, 30.),
                id,
                19.,
            );
        }
    }

    pub(crate) fn draw_tray(&self, v: &mut View, r: Rect, scale: f32) {
        let start = (r.width - self.tray_count() as f32 * 30. * scale) * 0.5;
        for (i, &id) in self.pins.iter().take(self.tray_count()).enumerate() {
            let slot = r.at(start + 30. * i as f32 * scale, 0., 30. * scale, r.height);
            tray_icon(self, v, slot, id, 19. * scale);
        }
    }

    pub(crate) fn command(&mut self, arg: &str) {
        match arg {
            "preview" => self.preview = true,
            "windows" => self.preview = false,
            _ if !self.preview => {}
            "mute" => self.volume.muted ^= true,
            "air" => {
                self.air = !self.air;
                self.radios.fill(!self.air);
            }
            "wifi" => self.radios[0] ^= true,
            "bt" => self.radios[1] ^= true,
            _ => {
                let Some((page, value)) = arg.split_once(':') else {
                    return;
                };
                if page == "pin" {
                    let Some(index) = value.parse::<usize>().ok().filter(|&i| i < EXAMPLES.len())
                    else {
                        return;
                    };
                    if let Some(at) = self.pins.iter().position(|&i| i == index) {
                        self.pins.remove(at);
                    } else {
                        self.pins.push(index);
                    }
                    return;
                }
                let Some(i) = OPTIONS.iter().position(|entry| entry.0 == page) else {
                    return;
                };
                let Some(choice) = OPTIONS[i].2.iter().position(|s| *s == value) else {
                    return;
                };
                self.choices[i] = Some(choice);
                if let Some(on) = self.radios.get_mut(i) {
                    *on = true;
                }
            }
        }
    }

    pub(super) fn tile(
        &self,
        index: usize,
    ) -> (&'static str, &'static str, Option<&'static str>, bool) {
        let hint = self.choices[index].map_or("On", |i| OPTIONS[index].2[i]);
        let on = self.radios.get(index).copied().unwrap_or(false);
        let hint = if index < 2 && !on { "Off" } else { hint };
        match index {
            0 => (hint, "quick:WiFi", Some("device:wifi"), on),
            1 => (hint, "quick:Bluetooth", Some("device:bt"), on),
            2 => (
                if self.volume.muted { "Muted" } else { hint },
                "quick:Sound",
                None,
                false,
            ),
            _ => (hint, "quick:Power", None, false),
        }
    }
}

pub(super) fn tray_icon(devices: &Devices, v: &mut View, rect: Rect, index: usize, size: f32) {
    let action = format!("demoTray:{index}");
    let face = v.button_face(rect, &action, false);
    devices.icon(v, face, index, size);
    if v.collect_access {
        let name = details(EXAMPLES[index]).0;
        v.labels
            .insert(action.clone(), format!("{name} preview menu"));
    }
    v.button_hit(rect, action, 10.);
}

pub(super) fn device_page(d: &mut Desktop, v: &mut View, viewport: Rect) {
    let Some(i) = OPTIONS
        .iter()
        .position(|o| d.panel.strip_prefix("quick:") == Some(o.0))
    else {
        return;
    };
    let (id, title, options) = OPTIONS[i];
    let area = scroll_area(d, v, viewport, 314.);
    let w = area.width;
    v.tool(area.at(0., 0., 32., 32.), '\u{e72b}', "quick");
    v.text(area.at(44., 0., w - 44., 32.), title, 19., v.ink, true);
    v.text(
        area.at(4., 41., w - 8., 22.),
        "Example devices · Preview only",
        13.,
        v.dim,
        false,
    );
    let (_, _, toggle, on) = d.devices.tile(i);
    if let Some(cmd) = toggle {
        let r = area.at(0., 74., w, 38.);
        v.text(r.at(8., 0., w - 70., r.height), title, 14., v.ink, false);
        v.toggle(r.at(w - 48., 8., 40., 22.), cmd, on, true);
        v.button_hit(r, cmd, 10.);
        if v.collect_access {
            v.labels.insert(cmd.into(), title.into());
            v.checked.insert(cmd.into(), on);
        }
    }
    let top = if toggle.is_some() { 121. } else { 74. };
    for (n, label) in options.into_iter().enumerate() {
        let r = area.at(0., top + n as f32 * 47., w, 41.);
        let selected = d.devices.choices[i] == Some(n);
        let cmd = format!("device:{id}:{label}");
        let face = v.button_face(r, &cmd, false);
        v.text(
            face.at(12., 0., w - 55., face.height),
            label,
            14.,
            v.ink,
            selected,
        );
        if selected {
            v.icon(
                face.at(w - 38., 0., 30., face.height),
                '\u{e73e}',
                15.,
                v.accent_text(),
            );
        }
        if v.collect_access {
            v.labels.insert(cmd.clone(), label.into());
            v.checked.insert(cmd.clone(), selected);
        }
        v.button_hit(r, cmd, 10.);
    }
    if id == "Sound" {
        v.button(
            area.at(0., 230., w, 38.),
            "Volume mixer · Examples",
            "quick:Mixer",
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_volume_restores_the_last_level_and_stays_out_of_windows() {
        let mut devices = Devices::default();
        devices.set_volume(90);
        assert!(devices.volume().is_none());
        devices.command("preview");
        assert_eq!(devices.volume().unwrap().percent, 48);
        devices.set_volume(33);
        devices.set_volume(0);
        assert_eq!(
            devices.volume(),
            Some(Volume {
                percent: 0,
                muted: true
            })
        );
        assert_eq!(devices.tile(2).0, "Muted");
        devices.command("mute");
        assert_eq!(
            devices.volume(),
            Some(Volume {
                percent: 33,
                muted: false
            })
        );
        devices.command("mute");
        devices.set_volume(77);
        devices.set_volume(101);
        assert_eq!(
            devices.volume(),
            Some(Volume {
                percent: 77,
                muted: false
            })
        );
        devices.command("windows");
        assert!(devices.volume().is_none());
    }

    #[test]
    fn tray_pins_and_preview_actions_keep_session_only_ids() {
        use crate::desktop::samples::Samples;
        let mut d = Devices::default();
        let mut samples = Samples::default();
        d.set_icon_catalog(&vec!["Spotify".into(), "Firefox".into(), "firefox".into()].into());
        assert_eq!(d.artwork[3], Some(0));
        assert_eq!(d.artwork[9], None);
        assert!(d.tray_command("open:3").is_none());
        d.command("pin:3");
        d.command("preview");
        assert_eq!(d.tray_count(), 0);
        d.command("pin:9");
        d.command("pin:3");
        d.command("pin:10");
        assert_eq!(d.tray_count(), 2);
        assert_eq!(d.tray_entry(3), Some(("Spotify", true)));
        assert!(d.tray_command("open:10").is_none());
        for op in ["open:3", "open:3", "close:9"] {
            let (id, open) = d.tray_command(op).unwrap();
            samples.tray(id, open);
        }
        assert_eq!(samples.active(), Some("player"));
        assert_eq!(samples.count(), 1);
        let mut v = View::new(420., 300., (-1., -1.), false);
        d.draw_tray(&mut v, Rect::new(0., 0., 76., 44.), 1.);
        assert_eq!(v.hits[0].action, "demoTray:9");
        assert_eq!(v.hits[1].action, "demoTray:3");
        samples.draw(&mut v, &crate::settings::Settings::default());
        assert!(v.hits.iter().any(|h| h.action == "sample:close:player"));
        assert!(!v.hits.iter().any(|h| h.action.starts_with("launch:")));
        let (id, open) = d.tray_command("close:3").unwrap();
        samples.tray(id, open);
        d.command("pin:9");
        assert!(samples.is_empty());
        assert_eq!(d.tray_count(), 1);
        d.command("windows");
        assert!(d.tray_entry(3).is_none());
        assert_eq!(d.tray_count(), 0);
    }

    #[test]
    fn all_tray_examples_open_and_close_without_live_targets() {
        use crate::desktop::samples::Samples;
        let mut d = Devices::default();
        let mut samples = Samples::default();
        d.command("preview");
        for (i, id) in EXAMPLES.into_iter().enumerate() {
            assert_eq!(d.tray_command(&format!("open:{i}")), Some((id, true)));
            samples.tray(id, true);
            assert_eq!(samples.active(), Some(id));
        }
        assert_eq!(samples.count(), 10);
        let mut view = View::new(1280., 780., (-1., -1.), true);
        samples.draw(&mut view, &crate::settings::Settings::default());
        assert!(
            view.hits
                .iter()
                .all(|hit| hit.action.starts_with("sample:"))
        );
        for id in EXAMPLES {
            samples.tray(id, false);
        }
        assert!(samples.is_empty());
    }

    #[test]
    fn samples_are_inert_outside_preview_and_radios_restore_together() {
        let mut d = Devices::default();
        d.command("air");
        assert!(!d.air);
        d.command("preview");
        d.command("air");
        assert_eq!(d.radios, [false, false]);
        d.command("WiFi:Guest");
        assert_eq!(d.radios, [true, false]);
        d.command("air");
        assert_eq!(d.radios, [true, true]);
        assert_eq!(d.tile(0).0, "Guest");
        d.command("bt");
        d.command("Bluetooth:Keyboard");
        assert_eq!(d.tile(1).0, "Keyboard");
        d.command("Power:Best performance");
        d.command("Sound:Display audio");
        d.command("Sound:invalid");
        assert_eq!(d.tile(3).0, "Best performance");
        assert_eq!(d.tile(2).0, "Display audio");
    }
}
