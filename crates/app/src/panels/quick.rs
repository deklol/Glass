//! The default view controls Windows audio. Example devices keep their own
//! volume and tray pins. The mixer follows the selected mode.
use super::mixer;
mod devices;
use crate::desktop::Desktop;
pub(crate) use devices::Devices;
use glass_platform::sources::Volume;
use glass_ui::{
    style::mix,
    view::{Rect, View},
};

const TRAY_COLUMNS: usize = 8;
const PIN_HEIGHT: f32 = 38.;
const INSET: f32 = 18.;
const TILE: f32 = 62.;
const SHORTCUT: f32 = 66.;
const GAP: f32 = 8.;
const SECTION: f32 = 12.;
const VOLUME_TOP: f32 = 2. * TILE + GAP + SECTION;
const SHORTCUT_TOP: f32 = VOLUME_TOP + 48. + SECTION;
const DESKTOP_TRAY: f32 = SHORTCUT_TOP + 2. * SHORTCUT + GAP + SECTION + 53.;
const PREVIEW_TRAY: f32 = 407.;
const FOOTER: f32 = 36.;

impl Desktop {
    pub(crate) fn device_command(&mut self, arg: &str) {
        if self.overlay {
            return;
        }
        if let Some((id, open)) = self.devices.tray_command(arg) {
            if open {
                self.open("");
            }
            self.samples.tray(id, open);
        } else {
            self.devices.command(arg);
            if matches!(arg, "preview" | "windows") {
                self.open("quick");
            }
        }
    }
}

fn scroll_area(d: &mut Desktop, v: &mut View, viewport: Rect, content: f32) -> Rect {
    d.max_scroll = (content - viewport.height).max(0.);
    d.scroll = d.scroll.clamp(0., d.max_scroll);
    v.clip(Some(viewport));
    if d.max_scroll > 0. {
        let height = (viewport.height.powi(2) / content).max(12.);
        let y = (viewport.height - height) * d.scroll / d.max_scroll;
        v.rect(
            viewport.at(viewport.width - 4., y, 3., height),
            1.5,
            v.dim,
            0.52,
        );
    }
    let gutter = if !d.overlay || d.max_scroll > 0. {
        8.
    } else {
        0.
    };
    viewport.at(0., -d.scroll, viewport.width - gutter, viewport.height)
}

fn tile_fill(v: &mut View, r: Rect, radius: f32, key: &str, on: bool) -> u32 {
    let t = v.fade(key, on);
    let faint = if v.light_surface() { 0.267 } else { 0.051 };
    v.rect(r, radius, 0xffffff, faint);
    v.rect(r, radius, v.accent, t);
    mix(v.ink, 0x1d1e22, t)
}

fn primary(v: &mut View, area: Rect, volume: Option<Volume>, devices: &Devices, desktop: bool) {
    let sound = match volume {
        Some(level) if level.muted => "Muted".to_owned(),
        Some(level) => format!("{}%", level.percent),
        None => "Unavailable".to_owned(),
    };
    let speaker = if volume.is_some_and(|vol| vol.muted) {
        '\u{E74F}'
    } else {
        '\u{E767}'
    };
    let width = (area.width - GAP) * 0.5;
    let height = if desktop { TILE } else { 58. };
    let preview = !desktop && devices.preview;
    for (i, (label, hint, icon, settings)) in [
        ("Wi-Fi", "Windows", '\u{E701}', "system:wifi"),
        ("Bluetooth", "Windows", '\u{E702}', "system:bluetooth"),
        ("Sound", sound.as_str(), speaker, "system:sound"),
        ("Power", "Power settings", '\u{E945}', "system:power"),
    ]
    .into_iter()
    .enumerate()
    {
        let tile = area.at(
            (i % 2) as f32 * (width + GAP),
            (i / 2) as f32 * (height + GAP),
            width,
            height,
        );
        let audio = settings == "system:sound";
        let (hint, settings, toggle, selected) = if preview {
            devices.tile(i)
        } else {
            (hint, settings, None, false)
        };
        let split = toggle.is_some() || audio && volume.is_some();
        let on = selected || audio && volume.is_some_and(|vol| !vol.muted);
        let fg = tile_fill(v, tile, 15., settings, on);
        let mute = if preview { "device:mute" } else { "mute" };
        let action = toggle.unwrap_or(if split { mute } else { settings });
        if v.collect_access {
            v.labels
                .insert(action.to_owned(), format!("{label} · {hint}"));
            if split {
                v.checked.insert(action.to_owned(), on);
                v.labels
                    .insert(settings.to_owned(), format!("{label} options"));
            }
        }
        let body = tile.at(0., 0., width - if split { 30. } else { 0. }, height);
        let face = v.button_face(body, action, false);
        v.icon(face.at(12., 0., 19., face.height), icon, 19., fg);
        let text_width = face.width - if split { 46. } else { 76. };
        v.text(
            face.at(41., height / 2. - 18., text_width, 19.),
            label,
            13.,
            fg,
            true,
        );
        v.text(
            face.at(41., height / 2. + 2., text_width, 16.),
            hint,
            11.,
            if on { fg } else { v.dim },
            false,
        );
        v.button_hit(body, action, 14.);

        // Single-action Windows links have one stop including the chevron.
        let arrow = tile.at(width - 30., 0., 30., height);
        if split {
            v.rect(arrow.at(0., 0., 1., height), 0., 0x777777, 0.2);
            let face = v.button_face(arrow, settings, false);
            v.icon(face, '\u{E76C}', 12., fg);
            v.button_hit(arrow, settings, 10.);
        } else {
            v.icon(arrow, '\u{E76C}', 12., fg);
        }
    }
}

fn controls(v: &mut View, area: Rect, brightness: u8, volume: Option<Volume>, preview: bool) {
    let width = area.width;
    let display = area.at(0., 2., 32., 32.);
    if preview {
        v.icon(display, '\u{E706}', 17., v.ink);
    } else {
        v.tool(display, '\u{E706}', "system:display");
    }
    let brightness = brightness.clamp(10, 100);
    let rail = area.at(44., 16., width - 156., 4.);
    let fill = rail.width * f32::from(brightness - 10) / 90.;
    v.rect(rail, 2., v.ink, 0.16);
    v.rect(
        Rect {
            width: fill,
            ..rail
        },
        2.,
        v.accent,
        1.,
    );
    v.rect(rail.at(fill - 7.5, -5.5, 15., 15.), 7.5, v.ink, 1.);
    v.rect(rail.at(fill - 4.5, -2.5, 9., 9.), 4.5, v.accent, 1.);
    v.hit(rail.at(0., -14., rail.width, 32.), "brightness");
    v.center(
        area.at(width - 101., 0., 101., 36.),
        format!("Wallpaper {brightness}%"),
        12.,
        v.dim,
        false,
    );

    volume_row(v, area.at(0., 38., width, 32.), volume, preview);
}

fn volume_row(v: &mut View, area: Rect, volume: Option<Volume>, preview: bool) {
    let row = area.at(0., 0., area.width - 44., 32.);
    if let Some(level) = volume {
        let (mute, slider) = if preview {
            ("device:mute", "exampleLevel")
        } else {
            ("mute", "master")
        };
        mixer::slider(v, row, level, mute, slider);
        if preview && v.collect_access {
            v.labels.insert(slider.into(), "Example volume".into());
        }
    } else {
        v.icon(row.at(0., 0., 32., 32.), '\u{E74F}', 16., v.dim);
        v.text(
            row.at(44., 0., row.width - 44., 32.),
            "No output available",
            12.,
            v.dim,
            false,
        );
    }
    v.tool(
        area.at(area.width - 32., 0., 32., 32.),
        '\u{E70D}',
        "quick:Mixer",
    );
}

fn shortcuts(v: &mut View, area: Rect, night: bool, focus: bool, devices: &Devices, desktop: bool) {
    let (gap, height) = if desktop { (GAP, SHORTCUT) } else { (6., 58.) };
    let preview = !desktop && devices.preview;
    let width = (area.width - 3. * gap) / 4.;
    for (i, (label, glyph, cmd, selected)) in [
        (
            "Night light",
            '\u{E708}',
            if desktop { "system:night" } else { "night" },
            !desktop && night,
        ),
        ("Focus", '\u{E916}', "home:focus", focus),
        ("Pick colour", '\u{EF3C}', "pickColor", false),
        ("Mixer", '\u{E9E9}', "quick:Mixer", false),
        (
            "Airplane",
            '\u{E709}',
            if preview { "device:air" } else { "system:air" },
            preview && devices.air,
        ),
        (
            "Snip",
            '\u{E722}',
            if desktop { "system:snip" } else { "sampleShot" },
            false,
        ),
        ("Timer", '\u{E823}', "home", false),
        (
            "Power",
            '\u{E7E8}',
            if desktop { "system:power" } else { "power" },
            false,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let button = area.at(
            (i % 4) as f32 * (width + gap),
            (i / 4) as f32 * (height + gap),
            width,
            height,
        );
        let r = v.press_rect(button, cmd, 0.968);
        let color = tile_fill(v, r, 13., cmd, selected);
        let hover = v.fade(&format!("shortcut:{cmd}"), v.over(button));
        v.rect(r, 13., 0xffffff, if selected { 0. } else { hover * 0.06 });
        let hint = match cmd {
            "night" => Some("Preview"),
            "system:air" if !desktop => Some("Windows"),
            "device:air" => Some("Preview"),
            "quick:Mixer" if preview => Some("Preview"),
            _ => None,
        };
        let top = if hint.is_some() {
            4.
        } else {
            (height - 40.) / 2.
        };
        v.icon(r.at(0., top, r.width, 18.), glyph, 18., color);
        v.center(
            r.at(1., top + 22., r.width - 2., 16.),
            label,
            11.8,
            color,
            false,
        );
        if let Some(hint) = hint {
            v.center(
                r.at(1., top + 37., r.width - 2., 13.),
                hint,
                10.5,
                color,
                false,
            );
        }
        if v.collect_access {
            v.labels.insert(
                cmd.into(),
                hint.map_or_else(|| label.into(), |scope| format!("{label} · {scope}")),
            );
            if matches!(cmd, "home:focus" | "night" | "device:air") {
                v.checked.insert(cmd.into(), selected);
            }
        }
        v.button_hit(button, cmd, 13.);
    }
}

fn pins(
    v: &mut View,
    list: Rect,
    apps: &[String],
    pinned: &[String],
    devices: &Devices,
    scroll: f32,
) {
    let first = (scroll / PIN_HEIGHT) as usize;
    let count = if devices.preview {
        devices::EXAMPLES.len()
    } else {
        apps.len()
    };
    for index in first..count {
        let top = index as f32 * PIN_HEIGHT;
        if top >= scroll + list.height {
            break;
        }
        let row = list.at(0., top, list.width, PIN_HEIGHT);
        let (name, selected, action) = if let Some((name, pinned)) = devices.tray_entry(index) {
            (name, pinned, format!("device:pin:{index}"))
        } else if let Some(name) = apps.get(index) {
            (
                name.as_str(),
                pinned.contains(name),
                format!("tray:{index}"),
            )
        } else {
            continue;
        };
        let face = v.button_face(row, &action, selected);
        let icon = face.at(11., 8., 22., 22.);
        if devices.preview {
            devices.icon(v, icon, index, 22.);
        } else {
            v.app_icon(icon, -(index as isize) - 1, name);
        }
        v.text(
            face.at(44., 0., face.width - 80., face.height),
            name,
            13.,
            v.ink,
            false,
        );
        v.icon(
            face.at(face.width - 29., 0., 18., face.height),
            if selected { '\u{E73E}' } else { '\u{E718}' },
            14.,
            if selected { v.accent_text() } else { v.dim },
        );
        if v.collect_access {
            v.labels.insert(action.clone(), format!("Pin {name}"));
            v.checked.insert(action.clone(), selected);
        }
        v.button_hit(row, action, 10.);
    }
}

fn tray(d: &mut Desktop, v: &mut View, body: Rect) {
    v.tool(body.at(0., 0., 32., 32.), '\u{E72B}', "quick");
    v.text(
        body.at(40., 0., body.width - 40., 32.),
        if d.devices.preview {
            "Pin example icons"
        } else {
            "Pin icons"
        },
        19.,
        v.ink,
        true,
    );
    let viewport = body.at(0., 40., body.width, body.height - 40.);
    let count = if d.devices.preview {
        devices::EXAMPLES.len()
    } else {
        d.apps.len()
    };
    let content = count as f32 * PIN_HEIGHT;
    let list = scroll_area(d, v, viewport, content);
    if count == 0 {
        let text = if d.catalog_ready() {
            "No apps available to pin"
        } else {
            "Finding apps…"
        };
        v.center(viewport, text, 13., v.dim, false);
    } else {
        pins(v, list, &d.apps, &d.pins.tray, &d.devices, d.scroll);
    }
}

// The catalog deduplicates names before publishing stable indices. Multiple
// windows from one app share a single menu entry, never a row-number target.
fn open_apps<'a>(
    apps: &crate::desktop::AppNames,
    windows: impl Iterator<Item = &'a str>,
) -> Vec<usize> {
    let mut entries = Vec::new();
    for name in windows {
        if let Some(index) = apps.position(name)
            && !entries.contains(&index)
        {
            entries.push(index);
        }
    }
    entries
}

fn tray_height(count: usize) -> f32 {
    count.div_ceil(TRAY_COLUMNS).max(1) as f32 * 39. - 3.
}

fn desktop_height(count: usize) -> f32 {
    2. * INSET + DESKTOP_TRAY + tray_height(count) + SECTION + FOOTER
}

pub(super) fn height(d: &Desktop) -> f32 {
    if !d.overlay {
        return 468.;
    }
    match d.panel.as_str() {
        "quick:Tray" => 2. * INSET + 40. + PIN_HEIGHT * d.apps.len().clamp(1, 12) as f32,
        "quick:Mixer" => mixer::height(d.media.mixer_rows().as_deref()),
        _ => desktop_height(open_apps(&d.apps, d.windows.iter().map(|w| w.app.as_str())).len()),
    }
}

fn background(d: &Desktop, v: &mut View, area: Rect, entries: &[usize]) {
    let tray_top = if d.overlay {
        DESKTOP_TRAY
    } else {
        PREVIEW_TRAY
    };
    let head = area.at(0., tray_top - 53., area.width, 41.);
    v.rect(head.at(0., 0., head.width, 1.), 0., v.ink, 0.15);
    let pin = head.at(head.width - 98., 11., 96., 30.);
    v.rect(pin, 10., v.ink, 0.10);
    let face = v.button_face(pin, "quick:Tray", false);
    v.icon(face.at(9., 0., 14., face.height), '\u{E718}', 13., v.ink);
    v.text(
        face.at(30., 0., face.width - 33., face.height),
        "Pin icons",
        12.5,
        v.ink,
        false,
    );
    v.button_hit(pin, "quick:Tray", 10.);

    let mut caption = if d.overlay {
        "Open apps"
    } else {
        "In the background"
    };
    let focus = d.focus.and_then(|i| d.actions.get(i));
    let width = (area.width - 3. * (TRAY_COLUMNS - 1) as f32) / TRAY_COLUMNS as f32;
    for (position, &index) in entries.iter().enumerate() {
        let y = tray_top + (position / TRAY_COLUMNS) as f32 * 39.;
        if y >= d.scroll + area.height {
            break;
        }
        if y + 36. <= d.scroll {
            continue;
        }
        let r = area.at(
            (position % TRAY_COLUMNS) as f32 * (width + 3.),
            y,
            width,
            36.,
        );
        if let Some((name, _)) = d.devices.tray_entry(index) {
            devices::tray_icon(&d.devices, v, r, index, 22.);
            if v.over(r) || focus.is_some_and(|hit| hit.action == format!("demoTray:{index}")) {
                caption = name;
            }
        } else if let Some(name) = d.apps.get(index) {
            let action = format!("trayApp:{index}");
            let face = v.button_face(r, &action, false);
            let icon = face.at((face.width - 22.) / 2., (face.height - 22.) / 2., 22., 22.);
            v.app_icon(icon, -(index as isize) - 1, name);
            if v.over(r) || focus.is_some_and(|hit| hit.action == action) {
                caption = name;
            }
            v.button_hit(r, action, 10.);
        }
    }
    v.text(
        head.at(2., 11., head.width - 106., 30.),
        caption,
        13.,
        v.ink,
        true,
    );
    if entries.is_empty() {
        let text = if d.catalog_ready() {
            "No matching open apps"
        } else {
            "Finding apps…"
        };
        v.center(
            area.at(0., tray_top, area.width, 36.),
            text,
            12.,
            v.dim,
            false,
        );
    }
}

fn footer(v: &mut View, r: Rect, preview: bool) {
    v.rect(r.at(0., 0., r.width, 1.), 0., v.ink, 0.15);
    let guide = r.at(3., 6., 84., 32.);
    let face = v.button_face(guide, "guide", false);
    v.icon(face.at(3., 0., 14., face.height), '\u{E946}', 13., v.dim);
    v.text(
        face.at(24., 0., face.width - 24., face.height),
        "Guide",
        12.,
        v.dim,
        false,
    );
    v.button_hit(guide, "guide", 10.);
    if !preview {
        v.button(
            r.at(94., 6., r.width - 136., 32.),
            "Windows night light",
            "system:night",
            false,
        );
    }
    v.tool(
        r.at(r.width - 35., 6., 32., 32.),
        '\u{E713}',
        "settings:General",
    );
}

fn desktop_controls(
    v: &mut View,
    body: Rect,
    volume: Option<Volume>,
    focus: bool,
    devices: &Devices,
) {
    primary(v, body, volume, devices, true);
    volume_row(
        v,
        body.at(0., VOLUME_TOP + 8., body.width, 32.),
        volume,
        false,
    );
    shortcuts(
        v,
        body.at(0., SHORTCUT_TOP, body.width, 2. * SHORTCUT + GAP),
        false,
        focus,
        devices,
        true,
    );
}

fn desktop_footer(v: &mut View, r: Rect) {
    v.rect(r.at(0., 0., r.width, 1.), 0., v.ink, 0.15);
    let display = r.at(0., 4., 164., 32.);
    let face = v.button_face(display, "system:display", false);
    v.icon(face.at(4., 0., 24., 32.), '\u{E706}', 16., v.ink);
    v.text(
        face.at(36., 0., 124., 32.),
        "Display settings",
        13.,
        v.ink,
        false,
    );
    v.button_hit(display, "system:display", 10.);
    v.tool(
        r.at(r.width - 32., 4., 32., 32.),
        '\u{E713}',
        "settings:General",
    );
}

pub(super) fn draw(d: &mut Desktop, v: &mut View, r: Rect) {
    let viewport = r.inset(INSET);
    if d.panel == "quick:Tray" {
        tray(d, v, viewport);
    } else if d.overlay {
        let apps = open_apps(&d.apps, d.windows.iter().map(|w| w.app.as_str()));
        let height = desktop_height(apps.len()) - 2. * INSET;
        let body = scroll_area(d, v, viewport, height);
        desktop_controls(v, body, d.media.system_volume(), d.home.focus(), &d.devices);
        background(d, v, body, &apps);
        desktop_footer(v, body.at(0., height - FOOTER, body.width, FOOTER));
    } else if d.panel != "quick" {
        devices::device_page(d, v, viewport);
    } else {
        let preview = d.devices.preview;
        let examples: [usize; devices::EXAMPLES.len()] = std::array::from_fn(|i| i);
        let open;
        let apps: &[usize] = if preview {
            &examples
        } else {
            open = open_apps(&d.apps, d.windows.iter().map(|w| w.app.as_str()));
            &open
        };
        let foot = PREVIEW_TRAY + tray_height(apps.len()) + 12.;
        let extra = if preview { 44. } else { 0. };
        let page = scroll_area(d, v, viewport, foot + 82. + extra);
        let body = page.at(0., extra, page.width, page.height);
        if preview {
            v.text(
                page.at(0., 0., page.width - 79., 36.),
                "Examples · Separate mixer levels",
                12.,
                v.ink,
                true,
            );
            v.button(
                page.at(page.width - 76., 0., 76., 34.),
                "Exit",
                "device:windows",
                false,
            );
        }
        let volume = d.devices.volume().or_else(|| d.media.system_volume());
        primary(v, body, volume, &d.devices, false);
        controls(
            v,
            body.at(0., 136., body.width, 72.),
            d.brightness,
            volume,
            preview,
        );
        shortcuts(
            v,
            body.at(0., 220., body.width, 122.),
            d.night,
            d.home.focus(),
            &d.devices,
            false,
        );
        background(d, v, body, apps);
        footer(v, body.at(0., foot, body.width, 38.), preview);
        v.button(
            body.at(0., foot + 47., body.width, 32.),
            if preview {
                "Return to Windows devices"
            } else {
                "Example devices"
            },
            if preview {
                "device:windows"
            } else {
                "device:preview"
            },
            false,
        );
    }
    v.clip(Some(r));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(volume: Option<Volume>) -> View {
        let mut v = View::new(384., 468., (0., 0.), false);
        let area = Rect::new(18., 18., 340., 432.);
        v.layer("panel:quick", area);
        primary(&mut v, area, volume, &Devices::default(), false);
        controls(&mut v, area.at(0., 136., 340., 72.), 84, volume, false);
        shortcuts(
            &mut v,
            area.at(0., 220., 340., 122.),
            false,
            true,
            &Devices::default(),
            false,
        );
        v
    }

    #[test]
    fn desktop_controls_have_native_commands_and_fit_the_reserved_rows() {
        let mut devices = Devices::default();
        devices.command("preview");
        for volume in [
            None,
            Some(Volume {
                percent: 62,
                muted: false,
            }),
        ] {
            let h = desktop_height(9);
            let body = Rect::new(0., 0., 384., h).inset(INSET);
            let mut v = View::new(384., h, (-1., -1.), false);
            v.layer("panel:quick", body);
            desktop_controls(&mut v, body, volume, false, &devices);
            desktop_footer(
                &mut v,
                body.at(0., body.height - FOOTER, body.width, FOOTER),
            );
            let find = |key: &str| v.hits.iter().find(|h| h.action == key);
            for key in [
                "system:night",
                "system:display",
                "system:power",
                "system:snip",
                "system:air",
                "quick:Mixer",
                "settings:General",
            ] {
                assert!(find(key).is_some(), "{key}");
            }
            assert_eq!(find("master").is_some(), volume.is_some());
            assert_eq!(find("system:wifi").unwrap().rect.height, 62.);
            assert_eq!(find("system:night").unwrap().rect.height, 66.);
            assert_eq!(
                find("home").unwrap().rect.y + 66.,
                body.y + DESKTOP_TRAY - 53. - 12.
            );
            assert!(v.hits.iter().all(|h| !h.action.starts_with("device:")
                && !matches!(
                    h.action.as_str(),
                    "sampleShot" | "night" | "power" | "guide" | "exampleLevel" | "brightness"
                )
                && h.rect.x >= body.x
                && h.rect.y >= body.y
                && h.rect.x + h.rect.width <= body.x + body.width
                && h.rect.y + h.rect.height <= body.y + body.height));
        }
        assert_eq!(desktop_height(9) - desktop_height(8), 39.);
    }

    #[test]
    fn speaker_and_mixer_keep_both_entry_points_and_one_master_slider() {
        let v = page(Some(Volume {
            percent: 42,
            muted: true,
        }));
        let count = |key: &str| v.hits.iter().filter(|h| h.action == key).count();
        assert_eq!(count("mute"), 2);
        assert_eq!(count("quick:Mixer"), 2);
        assert_eq!(count("master"), 1);
        assert_eq!(count("brightness"), 1);
        assert_eq!(count("system:sound"), 1);
        let shortcuts = v
            .hits
            .iter()
            .filter(|h| h.rect.y >= 238.)
            .map(|h| h.action.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            shortcuts,
            [
                "night",
                "home:focus",
                "pickColor",
                "quick:Mixer",
                "system:air",
                "sampleShot",
                "home",
                "power",
            ]
        );
    }

    #[test]
    fn missing_audio_keeps_windows_routes_without_fabricating_an_endpoint() {
        let v = page(None);
        assert!(
            !v.hits
                .iter()
                .any(|h| matches!(h.action.as_str(), "master" | "mute"))
        );
        for key in [
            "system:wifi",
            "system:bluetooth",
            "system:sound",
            "system:power",
            "system:display",
            "system:air",
            "quick:Mixer",
        ] {
            assert!(v.hits.iter().any(|h| h.action == key));
        }
    }

    #[test]
    fn example_controls_cannot_send_master_or_endpoint_commands() {
        let mut devices = Devices::default();
        devices.command("preview");
        let mut v = View::new(384., 468., (-1., -1.), false);
        let r = Rect::new(18., 18., 340., 432.);
        v.layer("panel:quick", r);
        primary(&mut v, r, devices.volume(), &devices, false);
        controls(
            &mut v,
            r.at(0., 136., 340., 72.),
            84,
            devices.volume(),
            true,
        );
        shortcuts(
            &mut v,
            r.at(0., 220., 340., 122.),
            false,
            false,
            &devices,
            false,
        );
        let count = |key: &str| v.hits.iter().filter(|h| h.action == key).count();
        assert_eq!(count("device:mute"), 2);
        assert_eq!(count("exampleLevel"), 1);
        assert_eq!(count("quick:Mixer"), 2);
        assert_eq!(count("device:air"), 1);
        assert!(!v.hits.iter().any(|h| {
            matches!(h.action.as_str(), "master" | "mute") || h.action.starts_with("system:")
        }));
    }

    #[test]
    fn pin_list_is_independent_of_catalogue_matches() {
        let mut devices = Devices::default();
        devices.command("preview");
        devices.command("pin:3");
        let mut v = View::new(384., 468., (-1., -1.), false);
        let list = Rect::new(18., 58., 340., 392.);
        v.layer("panel:quick:Tray", list);
        v.collect_access = true;
        pins(
            &mut v,
            list,
            &["Spotify".into()],
            &["Discord".into()],
            &devices,
            0.,
        );
        assert_eq!(v.hits.len(), 10);
        assert!(v.hits.iter().all(|h| h.action.starts_with("device:pin:")));
        assert_eq!(v.labels["device:pin:0"], "Pin Discord");
        assert!(!v.checked["device:pin:0"]);
        assert!(v.checked["device:pin:3"]);
        assert_eq!(v.labels["device:pin:9"], "Pin Firefox");
    }

    #[test]
    fn open_apps_preserve_catalog_ids_across_window_reordering() {
        let apps = ["First", "Second", "Third"]
            .map(str::to_owned)
            .to_vec()
            .into();
        let windows = ["Third", "third", "First", "Unknown"];
        assert_eq!(open_apps(&apps, windows.into_iter()), [2, 0]);
        assert_eq!(open_apps(&apps, windows.into_iter().rev()), [0, 2]);
        assert_eq!(tray_height(8), 36.);
        assert_eq!(tray_height(9), 75.);
    }

    #[test]
    fn tray_rows_keep_catalog_indices_and_clip_partial_hits() {
        let mut v = View::new(384., 468., (0., 0.), false);
        let viewport = Rect::new(18., 58., 340., 54.);
        v.layer("panel:quick:Tray", viewport);
        v.clip(Some(viewport));
        let apps = ["One", "Two", "Three", "Four"].map(str::to_owned);
        let list = viewport.at(0., -52., viewport.width, viewport.height);
        pins(
            &mut v,
            list,
            &apps,
            &["Two".into()],
            &Devices::default(),
            52.,
        );
        assert_eq!(v.hits.len(), 2);
        assert_eq!(v.hits[0].action, "tray:1");
        assert_eq!(v.hits[0].rect.height, 24.);
        assert_eq!(v.hits[1].action, "tray:2");
        assert_eq!(v.hits[1].rect.height, 30.);
    }
}
