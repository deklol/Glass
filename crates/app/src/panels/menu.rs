//! Context menus follow the pointer, outside the zoomed panel coordinate space.
use crate::desktop::{Desktop, Pins};
use glass_platform::{
    catalog::ProgramTarget,
    session::{self, Action},
    sources,
};
use glass_ui::view::{Effect, IconSource, Rect, View};

enum Row<'a> {
    App(&'a str, IconSource),
    Action(&'a str, char, String),
    Divider,
    Note(&'static str),
}

impl Row<'_> {
    fn height(&self) -> f32 {
        match self {
            Self::App(..) => 39.,
            Self::Action(..) => 34.,
            Self::Divider => 11.,
            Self::Note(..) => 26.,
        }
    }
}

fn action(label: &'static str, glyph: char, command: impl Into<String>) -> Row<'static> {
    Row::Action(label, glyph, command.into())
}

fn pin(start: bool, pinned: bool, command: String) -> Row<'static> {
    let label = match (start, pinned) {
        (true, true) => "Unpin from Start",
        (true, false) => "Pin to Start",
        (false, true) => "Unpin from the bar",
        (false, false) => "Pin to the bar",
    };
    action(label, if pinned { '\u{E77A}' } else { '\u{E718}' }, command)
}

fn bar() -> Vec<Row<'static>> {
    vec![
        action("Settings", '\u{E713}', "settings:General"),
        action("Customise pills", '\u{E8A9}', "settings:Pills"),
        action("Appearance", '\u{E790}', "settings:Appearance"),
        Row::Divider,
        action("Switch windows", '\u{E7C4}', "switch"),
        action("Stash", '\u{E77F}', "clips"),
        action("Clipboard history", '\u{E8C8}', "history"),
        action("Task Manager", '\u{EEA1}', "taskManager"),
        Row::Divider,
        action("Replay entrance", '\u{E72C}', "reveal"),
    ]
}

fn bar_options(rows: &mut Vec<Row<'_>>, key: &str, group: bool, supervised_desktop: bool) {
    let bar_menu = key == "bar" || key.starts_with("group:");
    if key == "group:status" {
        rows.insert(
            0,
            action("Date and time format", '\u{E823}', "configurePill:status"),
        );
    }
    if bar_menu && !supervised_desktop {
        rows.push(action("Pause preview", '\u{E769}', "suspend"));
    }
    if group {
        rows.push(Row::Divider);
        rows.push(action(
            "Pill backgrounds",
            '\u{ECA5}',
            "settings:Backgrounds",
        ));
    }
    // Empty launcher padding shares Start's power menu. Keep Exit Glass
    // separate from the Windows actions and below all bar settings.
    if supervised_desktop && (bar_menu || matches!(key, "power" | "startTools") && group) {
        rows.push(Row::Divider);
        rows.push(action("Exit Glass", '\u{E711}', "quit"));
    }
}

pub(super) const START_TOOLS: &[(&str, char, &str)] = &[
    ("Task Manager", '\u{eea1}', "taskManager"),
    ("Installed apps", '\u{e71d}', "system:installed"),
    ("Startup apps", '\u{e7e8}', "system:startup"),
    ("Display settings", '\u{e7f4}', "system:display"),
    ("Sound settings", '\u{e767}', "system:sound"),
    ("File Explorer", '\u{e8b7}', "explorer"),
];

fn power(installed: bool) -> Vec<Row<'static>> {
    if !installed {
        return vec![action("Power settings", '\u{E945}', "system:power")];
    }
    let review =
        |op: Action, glyph| action(op.label(), glyph, format!("reviewPower:{}", op.label()));
    vec![
        review(Action::Lock, '\u{E72E}'),
        review(Action::Sleep, '\u{E708}'),
        review(Action::SignOut, '\u{F3B1}'),
        Row::Divider,
        review(Action::Restart, '\u{E72C}'),
        review(Action::ShutDown, '\u{E7E8}'),
    ]
}

fn power_review(op: Action) -> Vec<Row<'static>> {
    let question = match op {
        Action::Lock => "Lock this PC?",
        Action::Sleep => "Put this PC to sleep?",
        Action::SignOut => "Sign out of Windows?",
        Action::Restart => "Restart this PC?",
        Action::ShutDown => "Shut down this PC?",
    };
    let mut rows = vec![Row::Note(question)];
    if op.ends_session() {
        rows.push(Row::Note("Save your work first."));
    }
    rows.extend([
        action("Cancel", '\u{E711}', "cancelPower"),
        action(
            op.label(),
            '\u{E73E}',
            format!("confirmPower:{}", op.label()),
        ),
    ]);
    rows
}

fn tray(index: usize, window: Option<isize>, pinned: bool) -> Vec<Row<'static>> {
    let open = window.map_or_else(|| format!("launch:{index}"), |id| format!("activate:{id}"));
    vec![
        pin(false, pinned, format!("tray:{index}")),
        action("Open", '\u{E8A7}', open),
        action("Dismiss menu", '\u{E711}', "dismissTray"),
    ]
}

fn unavailable<'a>() -> Vec<Row<'a>> {
    vec![
        Row::Note("App no longer available"),
        action("Dismiss", '\u{E711}', "inside"),
    ]
}

fn app<'a>(
    name: &'a str,
    index: Option<usize>,
    window: Option<(isize, IconSource)>,
    pins: &Pins,
    custom: bool,
    other_screen: bool,
    program: Option<&str>,
) -> Vec<Row<'a>> {
    let (icon, open) = match (window, index) {
        (Some((id, icon)), _) => (icon, format!("activate:{id}")),
        (_, Some(index)) => ((-(index as isize) - 1).into(), format!("launch:{index}")),
        _ => return unavailable(),
    };
    let command =
        |verb: &str| index.map_or_else(|| format!("{verb}Name:{name}"), |i| format!("{verb}:{i}"));
    let mut rows = vec![Row::App(name, icon), action("Open", '\u{E8A7}', open)];
    if name.eq_ignore_ascii_case("Firefox")
        && let Some(i) = index
    {
        rows.push(action("New window", '\u{E78B}', format!("newWindow:{i}")));
    }
    if let Some(target) = program {
        rows.extend([
            action(
                "Run as administrator",
                '\u{EA18}',
                format!("runAdmin:{target}"),
            ),
            action("Properties", '\u{E946}', format!("properties:{target}")),
            Row::Divider,
        ]);
    }
    rows.extend([
        pin(
            true,
            pins.start.iter().any(|n| n.eq_ignore_ascii_case(name)),
            command("pinStart"),
        ),
        pin(
            false,
            pins.bar.iter().any(|n| n.eq_ignore_ascii_case(name)),
            command("pin"),
        ),
        Row::Divider,
        action("Change icon…", '\u{E91B}', format!("icon:{name}")),
    ]);
    if custom {
        rows.push(action(
            "Original icon",
            '\u{E777}',
            format!("original:{name}"),
        ));
    }
    if let Some((id, _)) = window {
        window_actions(&mut rows, id, other_screen);
    }
    rows.push(action(
        "Hide from the bar",
        '\u{E7B3}',
        format!("hideApp:{name}"),
    ));
    rows
}

fn window_actions(rows: &mut Vec<Row<'_>>, id: isize, other_screen: bool) {
    if other_screen {
        rows.push(action(
            "Move to other screen",
            '\u{E7F4}',
            format!("moveScreen:{id}"),
        ));
    }
    rows.push(action("Close window", '\u{E711}', format!("closeApp:{id}")));
}

// A catalog name alone cannot distinguish two open windows. Only expose
// a destructive window action when it has one unambiguous target.
fn unique_window(mut matches: impl Iterator<Item = isize>) -> Option<isize> {
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

pub(crate) fn window_key(command: &str, windows: &[sources::Window]) -> Option<String> {
    let id = command.strip_prefix("activate:")?.parse::<isize>().ok()?;
    let window = windows.iter().find(|w| w.id == id)?;
    Some(format!("{command}:{}", window.preview_identity()))
}

// Recheck the owner on each redraw and dispatch. A reused HWND or a program
// with the same display name must never inherit the original menu's actions.
pub(crate) fn program_target<'a>(
    key: &str,
    windows: &'a [sources::Window],
    app_count: usize,
) -> Option<ProgramTarget<'a>> {
    if let Some(arg) = key.strip_prefix("launch:") {
        let index = arg.parse::<usize>().ok()?;
        return (index < app_count).then_some(ProgramTarget::Catalog(index));
    }
    let (id, owner) = key.strip_prefix("activate:")?.split_once(':')?;
    let id = id.parse::<isize>().ok()?;
    let owner = owner.parse::<u64>().ok()?;
    windows
        .iter()
        .find(|w| w.id == id && w.preview_identity() == owner)
        .map(ProgramTarget::Window)
}

fn application<'a>(d: &'a Desktop, key: &str) -> Option<Vec<Row<'a>>> {
    let tray_entry = key.strip_prefix("trayApp:");
    let target = match tray_entry {
        Some(index) => ProgramTarget::Catalog(index.parse().ok()?),
        None => program_target(key, &d.windows, d.apps.len())?,
    };
    let (name, index, window) = match target {
        ProgramTarget::Window(target) => {
            if target.icon_name().is_none() {
                // The caption can label this window but cannot identify an app to pin.
                let mut rows = vec![
                    Row::App(&target.title, target.id.into()),
                    action("Open", '\u{E8A7}', format!("activate:{}", target.id)),
                ];
                window_actions(&mut rows, target.id, sources::has_other_screen());
                return Some(rows);
            }
            let index = d.apps.position(&target.app);
            let name = index.map_or(&target.app, |i| &d.apps[i]);
            (name, index, Some((target.id, d.apps.window_icon(target))))
        }
        ProgramTarget::Catalog(i) => {
            let name = d.apps.get(i)?;
            let window = unique_window(
                d.windows
                    .iter()
                    .filter(|w| w.matches_app(name))
                    .map(|w| w.id),
            );
            if tray_entry.is_some() {
                return Some(tray(i, window, d.pins.tray.contains(name)));
            }
            let live = window.map(|id| (id, IconSource::for_window(-(i as isize) - 1, id)));
            (name, Some(i), live)
        }
    };
    let mut rows = app(
        name,
        index,
        window,
        &d.pins,
        d.custom_icons
            .keys()
            .any(|key| key.eq_ignore_ascii_case(name)),
        window.is_some() && sources::has_other_screen(),
        target.is_program().then_some(key),
    );
    if d.panel == "start"
        && d.cfg.enabled("showPinned")
        && let Some(i) = index
        && d.apps.unique(name) == Some(i)
    {
        rows.push(Row::Divider);
        rows.push(action(
            "New Start folder…",
            '\u{e8f4}',
            format!("startFolder:new:{i}"),
        ));
        let current = d.pins.group_of(name);
        if d.pins.folders.len() > usize::from(current.is_some()) {
            rows.push(Row::Note("Move to folder"));
        }
        for (group, folder) in d.pins.folders.iter().enumerate() {
            if current != Some(group) {
                rows.push(Row::Action(
                    &folder.name,
                    '\u{e8b7}',
                    format!("startFolder:move:{group}:{i}"),
                ));
            }
        }
    }
    Some(rows)
}

const MENU_WIDTH: f32 = 224.;

fn place(width: f32, height: f32, x: f32, y: f32, top: bool, content: f32, zoom: f32) -> Rect {
    let w = (MENU_WIDTH * zoom).min((width - 12.).max(1.));
    let h = ((content + 12.) * zoom)
        .min(height * 0.9)
        .min((height - 12.).max(1.));
    let y = if top { y + 4. } else { y - h - 4. };
    Rect::new(
        (x - 20. * zoom).clamp(6., (width - w - 6.).max(6.)),
        y.clamp(6., (height - h - 6.).max(6.)),
        w,
        h,
    )
}

fn option(v: &mut View, r: Rect, label: &str, glyph: char, cmd: String) {
    if v.collect_access {
        v.labels.insert(cmd.clone(), label.into());
    }
    let face = v.button_face(r, &cmd, false);
    let size = if matches!(glyph, '\u{E718}' | '\u{E77A}') {
        14.
    } else {
        15.
    };
    v.icon(face.at(11., 0., size, face.height), glyph, size, v.ink);
    let start = 22. + size;
    v.text(
        face.at(start, 0., face.width - start - 11., face.height),
        label,
        13.,
        v.ink,
        false,
    );
    v.button_hit(r, cmd, 10.);
}

pub(super) fn draw(d: &mut Desktop, v: &mut View) {
    let Some((key, x, y)) = &d.menu else { return };
    let mut rows = match key.as_str() {
        key if key.starts_with("folderMenu:") && d.panel == "start" => {
            let index = &key["folderMenu:".len()..];
            vec![
                action(
                    "Open folder",
                    '\u{e8b7}',
                    format!("startFolder:open:{index}"),
                ),
                action(
                    "Add an app…",
                    '\u{e710}',
                    format!("startFolder:add:{index}"),
                ),
                action(
                    "Rename folder…",
                    '\u{e70f}',
                    format!("startFolder:rename:{index}"),
                ),
                action(
                    "Ungroup apps",
                    '\u{e8c1}',
                    format!("startFolder:dissolve:{index}"),
                ),
            ]
        }
        "power" => power(session::available()),
        "startTools" => START_TOOLS
            .iter()
            .map(|&(name, glyph, cmd)| action(name, glyph, cmd))
            .chain([Row::Divider])
            .chain(power(session::available()))
            .collect(),
        key if key.starts_with("reviewPower:") => key
            .strip_prefix("reviewPower:")
            .and_then(Action::parse)
            .map(power_review)
            .unwrap_or_else(unavailable),
        key if key.starts_with("demoTray:") => key
            .strip_prefix("demoTray:")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(|i| {
                d.devices.tray_entry(i).map(|(name, pinned)| {
                    vec![
                        pin(false, pinned, format!("device:pin:{i}")),
                        action("Open", '\u{E8A7}', format!("device:open:{i}")),
                        action("Close preview", '\u{E711}', format!("device:close:{i}")),
                        Row::Note(name),
                    ]
                })
            })
            .unwrap_or_else(unavailable),
        "text" => vec![
            action("Cut", '\u{E8C6}', "text:cut"),
            action("Copy", '\u{E8C8}', "text:copy"),
            action("Paste", '\u{E77F}', "text:paste"),
            action("Delete", '\u{E74D}', "text:delete"),
            Row::Divider,
            action("Select all", '\u{E8B3}', "text:all"),
        ],
        key if key == "bar" || key.starts_with("group:") => bar(),
        _ => application(d, key).unwrap_or_else(unavailable),
    };
    let group = key.starts_with("group:")
        || (!key.starts_with("reviewPower:")
            && key != "bar"
            && key != "text"
            && d.panel.is_empty()
            && d.bar.iter().any(|(_, r)| r.contains(*x, *y)));
    bar_options(
        &mut rows,
        key,
        group,
        glass_platform::guardian::supervised_desktop(),
    );

    let content: f32 = rows.iter().map(Row::height).sum();
    let owner = d.bar.iter().find(|(_, r)| r.contains(*x, *y));
    let above = if owner.is_some_and(|(id, _)| id == "apps") {
        d.cfg.text("position") == "Top"
    } else {
        d.top()
    };
    let zoom = super::page_zoom(d, MENU_WIDTH);
    let mut r = place(v.width, v.height, *x, *y, above, content, zoom);
    if let Some((id, rail)) = owner
        && crate::bar::themes::on_side(&d.cfg, id)
    {
        r = crate::bar::themes::beside((v.width, v.height), *rail, *y, r);
    }
    v.layer("menu", r);
    v.effect(Effect::Popup {
        quick: false,
        pivot: 0.5,
    });
    let opacity =
        (d.cfg.number("tint") as f32 / 100.).max(if v.light_surface() { 0.76 } else { 0.77 });
    v.glass(r, 17. * zoom, opacity, d.shadow());
    v.hit(r, "inside");
    let limit = (content + 12. - r.height / zoom).max(0.);
    let scroll = d.menu_scroll.clamp(0., limit);
    v.page(r, zoom, |v, r| {
        let body = r.inset(6.);
        v.clip(Some(body));
        let mut y = -scroll;
        let width = body.width - if limit > 0. { 8. } else { 0. };
        for row in rows {
            let rect = body.at(0., y, width, row.height());
            y += rect.height;
            if y <= 0. || rect.y >= body.y + body.height {
                continue;
            }
            match row {
                Row::Action(label, glyph, cmd) => option(v, rect, label, glyph, cmd),
                Row::App(name, id) => {
                    v.app_icon(rect.at(10., 9.5, 20., 20.), id, name);
                    v.text(
                        rect.at(38., 0., width - 48., rect.height),
                        name,
                        13.,
                        v.ink,
                        true,
                    );
                }
                Row::Divider => v.rect(rect.at(6., 5., width - 12., 1.), 0., v.ink, 0.15),
                Row::Note(text) => v.center(rect, text, 12., v.dim, false),
            }
        }
        if limit > 0. {
            let height = body.height * body.height / content;
            let y = (body.height - height) * scroll / limit;
            v.rect(body.at(body.width - 5., y, 4., height), 2., v.ink, 0.16);
        }
        v.clip(None);
    });
    d.menu_limit = limit;
    d.menu_scroll = scroll;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commands<'a>(rows: &'a [Row<'_>]) -> Vec<&'a str> {
        rows.iter()
            .filter_map(|row| match row {
                Row::Action(_, _, cmd) => Some(cmd.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn only_the_supervised_desktop_menu_exits_the_process() {
        for (key, group) in [
            ("bar", false),
            ("group:status", true),
            ("group:pill", true),
            ("power", true),
        ] {
            let mut rows = if key == "power" { power(true) } else { bar() };
            bar_options(&mut rows, key, group, true);
            assert_eq!(
                commands(&rows).contains(&"configurePill:status"),
                key == "group:status"
            );
            assert!(
                matches!(rows.last(), Some(Row::Action("Exit Glass", _, cmd)) if cmd == "quit")
            );
            assert!(!commands(&rows).contains(&"suspend"));
        }
        let mut preview = bar();
        assert!(commands(&preview).contains(&"history"));
        bar_options(&mut preview, "bar", false, false);
        assert_eq!(commands(&preview).last(), Some(&"suspend"));
        for (key, group, trial) in [
            ("power", true, false),
            ("power", false, true),
            ("activate:41", true, true),
            ("group:status", true, false),
        ] {
            let mut rows = Vec::new();
            bar_options(&mut rows, key, group, trial);
            assert!(!commands(&rows).contains(&"quit"));
        }
    }

    #[test]
    fn every_installed_power_action_requires_review_and_defaults_to_cancel() {
        assert_eq!(commands(&power(false)), ["system:power"]);
        assert_eq!(
            commands(&power(true)),
            [
                "reviewPower:Lock",
                "reviewPower:Sleep",
                "reviewPower:Sign out",
                "reviewPower:Restart",
                "reviewPower:Shut down",
            ]
        );
        for item in commands(&power(true)) {
            let op = Action::parse(item.strip_prefix("reviewPower:").unwrap()).unwrap();
            let confirm = format!("confirmPower:{}", op.label());
            assert_eq!(
                commands(&power_review(op)),
                ["cancelPower", confirm.as_str()]
            );
        }
    }

    #[test]
    fn demonstration_tray_cannot_request_real_window_actions() {
        assert_eq!(
            commands(&tray(2, Some(31), false)),
            ["tray:2", "activate:31", "dismissTray"]
        );
        assert_eq!(
            commands(&tray(2, None, true)),
            ["tray:2", "launch:2", "dismissTray"]
        );
    }

    #[test]
    fn program_actions_keep_the_launcher_even_if_a_window_is_already_open() {
        let pins = Pins::default();
        let icon = IconSource::for_window(-9, 41);
        let rows = app(
            "Firefox",
            Some(8),
            Some((41, icon)),
            &pins,
            false,
            false,
            Some("launch:8"),
        );
        assert!(matches!(rows[0], Row::App(_, art) if art == icon));
        assert_eq!(
            &commands(&rows)[..4],
            &[
                "activate:41",
                "newWindow:8",
                "runAdmin:launch:8",
                "properties:launch:8"
            ]
        );
        assert!(matches!(
            program_target("launch:8", &[], 9),
            Some(ProgramTarget::Catalog(8))
        ));
        for key in [
            "launch:9",
            "launch:8:0",
            "trayApp:8",
            "demoTray:8",
            "Firefox",
        ] {
            assert!(program_target(key, &[], 9).is_none());
        }
    }

    #[test]
    fn caption_only_target_has_window_actions_and_cannot_take_over_a_pin() {
        let mut desktop = Desktop::new();
        desktop.apps = vec!["Firefox".to_owned()].into();
        desktop
            .windows
            .push(sources::Window::caption_fixture("Firefox"));
        let pin = application(&desktop, "launch:0").unwrap();
        assert_eq!(commands(&pin)[0], "launch:0");
        assert!(!commands(&pin).iter().any(|s| s.starts_with("closeApp:")));
        let key = window_key("activate:7", &desktop.windows).unwrap();
        let menu = application(&desktop, &key).unwrap();
        let actions = commands(&menu);
        assert!(actions.contains(&"activate:7") && actions.contains(&"closeApp:7"));
        assert!(
            actions
                .iter()
                .all(|s| matches!(*s, "activate:7" | "closeApp:7" | "moveScreen:7"))
        );
    }

    #[test]
    fn window_menu_expires_on_close_or_owner_change() {
        let windows = [sources::Window::fixture()];
        let command = format!("activate:{}", windows[0].id);
        let key = window_key(&command, &windows).unwrap();
        assert!(matches!(
            program_target(&key, &windows, 0),
            Some(ProgramTarget::Window(window)) if window == &windows[0]
        ));
        assert!(program_target(&key, &[], 0).is_none());
        assert!(program_target(&command, &windows, 0).is_none());
        let stale = format!("{command}:{}", windows[0].preview_identity() ^ 1);
        assert!(program_target(&stale, &windows, 0).is_none());
    }

    #[test]
    fn firefox_offers_new_window_beside_open_without_changing_its_target() {
        let pins = Pins::default();
        for (window, open) in [(Some((41, 41.into())), "activate:41"), (None, "launch:8")] {
            let rows = app("Firefox", Some(8), window, &pins, false, false, None);
            assert_eq!(&commands(&rows)[..2], &[open, "newWindow:8"]);
            assert!(matches!(rows[2], Row::Action("New window", ..)));
        }
        for (name, index) in [
            ("Firefox", None),
            ("Firefox Private Browsing", Some(3)),
            ("Other", Some(8)),
        ] {
            let rows = app(
                name,
                index,
                Some((41, 41.into())),
                &pins,
                false,
                false,
                None,
            );
            assert!(
                !commands(&rows)
                    .iter()
                    .any(|cmd| cmd.starts_with("newWindow:"))
            );
        }
    }

    #[test]
    fn running_app_keeps_the_exact_window_and_independent_pin_states() {
        let pins = Pins {
            start: vec!["App".into()],
            ..Default::default()
        };
        let rows = app(
            "App",
            Some(8),
            Some((41, 41.into())),
            &pins,
            true,
            true,
            None,
        );
        assert!(matches!(rows[2], Row::Action("Unpin from Start", ..)));
        assert!(matches!(rows[3], Row::Action("Pin to the bar", ..)));
        assert_eq!(
            commands(&rows),
            [
                "activate:41",
                "pinStart:8",
                "pin:8",
                "icon:App",
                "original:App",
                "moveScreen:41",
                "closeApp:41",
                "hideApp:App",
            ]
        );
        let rows = app("App", None, Some((3, 3.into())), &pins, false, false, None);
        assert_eq!(
            commands(&rows),
            [
                "activate:3",
                "pinStartName:App",
                "pinName:App",
                "icon:App",
                "closeApp:3",
                "hideApp:App",
            ]
        );
    }

    #[test]
    fn ambiguous_or_missing_window_never_supplies_a_close_target() {
        assert_eq!(unique_window([12].into_iter()), Some(12));
        assert_eq!(unique_window([12, 24].into_iter()), None);
        assert_eq!(unique_window(std::iter::empty()), None);
        let rows = app("App", Some(0), None, &Pins::default(), false, true, None);
        assert_eq!(
            commands(&rows),
            ["launch:0", "pinStart:0", "pin:0", "icon:App", "hideApp:App"]
        );
        assert_eq!(
            commands(&app("App", None, None, &Pins::default(), false, true, None)),
            ["inside"]
        );
    }

    #[test]
    fn menu_faces_inward_and_clamps_to_a_six_pixel_margin() {
        let top = place(390., 520., 2., 8., true, 170., 1.);
        assert_eq!(top, Rect::new(6., 12., 224., 182.));
        let bottom = place(390., 520., 388., 500., false, 170., 1.);
        assert_eq!(bottom, Rect::new(160., 314., 224., 182.));
        let tall = place(390., 260., 40., 20., true, 520., 1.);
        assert_eq!(tall.height, 234.);
        assert_eq!(tall.y, 20.);
    }

    #[test]
    fn menu_size_and_clamping_use_the_selected_display_zoom() {
        for scale in [75, 100, 130] {
            let zoom = super::super::PageSize::fit((960., 540.), scale, MENU_WIDTH, 0.).zoom;
            let menu = place(960., 540., 949., 539., false, 126., zoom);
            assert!((menu.width - 224. * zoom).abs() < 0.001);
            assert!((menu.height - 138. * zoom).abs() < 0.001);
            assert!((menu.x + menu.width - 954.).abs() < 0.001);
        }
    }

    #[test]
    fn scrolled_option_hits_are_limited_to_the_visible_menu_body() {
        let mut v = View::new(390., 520., (0., 0.), false);
        let body = Rect::new(20., 20., 212., 120.);
        v.layer("menu", body.inset(-6.));
        v.clip(Some(body));
        option(
            &mut v,
            body.at(0., -24., 204., 34.),
            "Open",
            '\u{E8A7}',
            "launch:1".into(),
        );
        assert_eq!(v.hits[0].rect, Rect::new(20., 20., 204., 10.));
        assert_eq!(v.hits[0].action, "launch:1");
    }
}
