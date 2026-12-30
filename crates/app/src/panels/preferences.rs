mod accounts;
use super::walls;
use crate::{
    bar::start_icon::draw as mark,
    desktop::Desktop,
    settings::{Draft, Kind, PAGES, Row, Settings, colour_field, colours},
};
pub(crate) use accounts::{Account, AccountGuide};
use glass_platform::updates::{Request, Status as Update};
use glass_platform::{alerts::Status, startup::Status as Startup};
use glass_ui::{
    style::mix,
    view::{Rect, View, wrap},
};
use std::sync::{Arc, LazyLock};

const ICONS: [char; PAGES.len()] = [
    '\u{E713}', '\u{E790}', '\u{ECA5}', '\u{E8A9}', '\u{E8A5}', '\u{E80F}', '\u{E721}', '\u{EA8F}',
    '\u{E765}', '\u{E945}', '\u{E74C}', '\u{E779}', '\u{E753}', '\u{EA18}', '\u{E7F4}', '\u{E946}',
];
const BRAND: f32 = 48.;
const TAB: f32 = 34.;

#[derive(Default)]
pub(crate) struct Search {
    query: String,
    session: Option<Session>,
    pub(crate) rows: Vec<Row>,
}

#[derive(Copy, Clone, PartialEq, Eq)]
struct Session {
    desktop: bool,
    writable: bool,
    reduced_motion: bool,
    tray: bool,
    samples: bool,
    alerts: Status,
    startup: Startup,
    update: Update,
    pending: accounts::Pending,
}

impl Session {
    fn rows(self, cfg: &Settings, page: usize) -> Vec<Row> {
        let mut rows = cfg.rows_with_tray(page, self.tray);
        let installed = self.desktop && self.startup != Startup::Portable;
        let uninstall = || action_row("uninstall", "Uninstall Glass");
        if let Some(index) = rows.iter().position(|row| row.key == "checkUpdate") {
            if installed {
                update_rows(&mut rows, index, self.update);
                if let Some(releases) = rows.iter().position(|row| row.key == "openReleases") {
                    rows.insert(releases + 1, uninstall());
                }
            } else {
                rows.retain(|row| {
                    !matches!(
                        row.key.as_str(),
                        "checkUpdate" | "updatePolicy" | "updateAlerts"
                    )
                });
            }
        }
        if self.desktop {
            desktop_rows(&mut rows);
            if page == 0 && installed {
                let index = rows
                    .iter()
                    .position(|r| r.key == "quit")
                    .unwrap_or(rows.len());
                rows.splice(index..index, [startup_row(self.startup), uninstall()]);
            }
        }
        session_status(&mut rows, self.writable, self.reduced_motion);
        if PAGES.get(page) == Some(&"Accounts") {
            accounts::check_requests(cfg, self, &mut rows);
        }
        for row in &mut rows {
            match row.key.as_str() {
                "clearWindows" if self.samples => row.unavailable = None,
                "alertsOn" if self.alerts != Status::Off => {
                    row.unavailable = Some(if self.alerts == Status::Pending {
                        "Waiting for Windows permission"
                    } else {
                        "Listening for this session"
                    });
                }
                "alertsOn" if self.startup == Startup::Portable => {
                    row.unavailable = Some("Windows alerts require installed Glass")
                }
                "alertsOff" if self.alerts == Status::Off => {
                    row.unavailable = Some("Listening is off")
                }
                _ => {}
            }
        }
        rows
    }
}

fn action_row(key: &str, label: &str) -> Row {
    Row {
        key: key.into(),
        label: label.into(),
        kind: Kind::Action,
        unavailable: None,
    }
}

fn update_rows(rows: &mut Vec<Row>, index: usize, status: Update) {
    let mut message = Row {
        label: String::new(),
        key: String::new(),
        kind: Kind::Note,
        unavailable: None,
    };
    match status {
        Update::Ready | Update::SetupOpened | Update::SetupUnavailable => return,
        Update::Pending(request) => {
            rows[index].unavailable = Some(match request {
                Request::Manage => "Verifying Glass Setup…",
                Request::Review(_) => "Verifying the update before opening Glass Setup…",
                Request::Check => "Checking GitHub…",
                Request::Stage => "Downloading and verifying the signed kit…",
                Request::Apply { .. } => "Verifying recovery and preparing to restart Glass…",
            });
            return;
        }
        Update::Available(version) => {
            message = action_row("stageUpdate", &format!("Glass {version} available"));
        }
        Update::Staged(version) => {
            message = action_row("applyUpdate", &format!("Install Glass {version}"));
        }
        Update::ReviewRequired(version) => {
            message = action_row("reviewUpdate", &format!("Review Glass {version}"));
        }
        Update::Current => message.label = "No newer stable release found.".into(),
        Update::Applied(version) => message.label = format!("Glass {version} installed."),
        Update::Error(reason) => message.label = reason.into(),
    }
    rows.insert(index + 1, message);
}

fn startup_row(status: Startup) -> Row {
    let mut row = action_row("system:startup", "Startup · Open Glass at sign-in");
    match status {
        Startup::On | Startup::Off => {
            row.kind = Kind::Startup(status == Startup::On);
            row.key = "changeStartup".into();
        }
        Startup::Pending => row.unavailable = Some("Waiting for Windows…"),
        Startup::DisabledByUser => row.label.push_str(" · Disabled in Windows"),
        Startup::Policy(on) => {
            row.unavailable = Some(if on {
                "Enabled by policy"
            } else {
                "Disabled by policy"
            });
            row.kind = Kind::Startup(on);
        }
        Startup::Unavailable => row.label.push_str(" · State unavailable"),
        Startup::Portable => row.unavailable = Some("Requires an installed package"),
    }
    row
}

// The confirmation is deliberately absent from the searchable settings list.
fn removal_rows(via_setup: bool) -> [Row; 5] {
    let (note, exit) = if via_setup {
        (
            "Disconnect accounts first to clear local access. Setup checks administrator close permission, saves a backup and can remove the Glass helper for Codex. Glass stays open until you confirm uninstall. If Setup is unavailable, open the matching GlassSetup.exe. Certificate trust and provider permissions remain.",
            action_row("exitForSetup", "Exit without uninstalling"),
        )
    } else {
        (
            "Disconnect accounts first to clear local access. Exit restores the Windows taskbar. Setup keeps a private backup. Installed apps may erase notes and settings without a backup. Existing backups, separate Codex hooks, certificate trust and provider grants remain.",
            action_row("confirmRemoval", "Open Installed apps"),
        )
    };
    [
        Row {
            kind: Kind::Heading,
            ..action_row("", "Uninstall Glass?")
        },
        Row {
            kind: Kind::Note,
            ..action_row("", note)
        },
        action_row("cancelRemoval", "Keep Glass running"),
        action_row("manageSetup", "Review uninstall with a backup"),
        exit,
    ]
}

impl Search {
    // Settings commands invalidate the cache. Live values still come from
    // Settings at paint time, including while dragging a slider.
    fn update(&mut self, cfg: &Settings, query: &str, session: Session) {
        if self.query == query && self.session == Some(session) {
            return;
        }
        query.clone_into(&mut self.query);
        self.session = Some(session);
        self.rows.clear();
        let query = query.to_lowercase().replace("colour", "color");
        let mut terms: Vec<_> = query
            .split(|c: char| c.is_whitespace() || matches!(c, '+' | '-'))
            .filter(|piece| !piece.is_empty())
            .collect();
        if terms.is_empty() {
            terms.push(&query);
        }
        let mut actions = std::collections::HashSet::new();
        for (i, page) in PAGES.iter().enumerate() {
            let mut group = page.to_string();
            let mut shown = false;
            let mut rows = session.rows(cfg, i);
            if *page == "Accounts" {
                rows.splice(0..0, accounts::search_rows());
            }
            if *page == "Displays" {
                cfg.append_display_search(&mut rows, session.tray);
            }
            if *page == "Pills" {
                for id in crate::settings::ISLANDS
                    .into_iter()
                    .map(|p| p.0)
                    .chain(cfg.custom_pills().map(|p| p.0))
                {
                    if id == "tray" && !session.tray {
                        continue;
                    }
                    rows.extend(cfg.pill_rows(id).into_iter().filter(|row| {
                        row.key != "allPills"
                            && !row.key.starts_with("removePill:")
                            && !row.key.contains("Feed:")
                    }));
                }
            }
            for mut row in rows {
                if row.kind == Kind::Heading {
                    group = format!("{page} · {}", row.label);
                    shown = false;
                }
                let mut text = format!("{group} {} {}", row.label, hint(&row).unwrap_or(""));
                match row.kind {
                    Kind::Choice(options) => {
                        for option in options {
                            text.push(' ');
                            text.push_str(choice_label(cfg, &row.key, option));
                        }
                    }
                    Kind::Action => {
                        text.push(' ');
                        text.push_str(row.button());
                    }
                    _ if row.key.starts_with("opacity:") => text.push_str(" opacity reset"),
                    _ => {}
                }
                let text = text.to_lowercase().replace("colour", "color");
                if !terms.iter().all(|term| text.contains(term)) {
                    continue;
                }
                if wallpaper(&row) {
                    row.label = format!("{page} · Wallpaper");
                    self.rows.push(row);
                    continue;
                }
                if (row.kind == Kind::Action || row.key.starts_with("opacity:"))
                    && !actions.insert(row.key.clone())
                {
                    continue;
                }
                if !shown {
                    self.rows.push(Row {
                        kind: Kind::Heading,
                        key: String::new(),
                        label: group.clone(),
                        unavailable: None,
                    });
                    shown = true;
                }
                if row.kind != Kind::Heading {
                    self.rows.push(row);
                }
            }
        }
    }
}

pub(crate) fn sidebar(width: f32) -> f32 {
    if width <= 680. { 124. } else { 216. }
}

pub(crate) fn nav_limit(height: f32) -> f32 {
    (BRAND + TAB * PAGES.len() as f32 - (height - 28.)).max(0.)
}

pub(crate) fn reveal_page(page: usize, height: f32, scroll: f32) -> f32 {
    if page == 0 {
        return 0.;
    }
    let top = BRAND + page.min(PAGES.len() - 1) as f32 * TAB;
    let bottom = top + TAB - (height - 28.);
    scroll
        .clamp(bottom.min(top), top)
        .clamp(0., nav_limit(height))
}

fn reveal_control(rect: Rect, height: f32, scroll: f32, limit: f32) -> f32 {
    let top = rect.y - 62.;
    let bottom = top + rect.height - (height - 78.);
    scroll.clamp(bottom.min(top), top).clamp(0., limit)
}

/// Only Tab needs the complete traversal order. Measure the same form at its
/// current width, including clipped actions, without retaining a second tree.
pub(crate) fn tab_target(d: &mut Desktop, reverse: bool) -> Option<String> {
    let frame = d.panel_bounds?;
    let (width, height) = (frame.width / d.panel_zoom, frame.height / d.panel_zoom);
    let mut measure = View::new(d.size.0, d.size.1, (-1., -1.), false);
    let full = Rect::new(0., 0., width, height + d.max_scroll + nav_limit(height));
    let (nav, scroll, limit) = (d.nav_scroll, d.scroll, d.max_scroll);
    d.nav_scroll = 0.;
    d.scroll = 0.;
    draw(d, &mut measure, full);
    (d.nav_scroll, d.scroll, d.max_scroll) = (nav, scroll, limit);
    let focused = d
        .focus
        .and_then(|i| d.actions.get(i))
        .map_or(d.field.as_str(), |old| old.action.as_str());
    let current = measure.hits.iter().position(|h| h.action == focused);
    let i = crate::input::next_focus(&measure.hits, current, reverse)?;
    let hit = &measure.hits[i];
    if let Some(page) = hit
        .action
        .strip_prefix("page:")
        .and_then(|s| s.parse().ok())
    {
        d.nav_scroll = reveal_page(page, height, nav);
    } else if !matches!(hit.action.as_str(), "close" | "clear" | "query") {
        d.scroll = reveal_control(hit.rect, height, scroll, limit);
    }
    Some(hit.action.clone())
}

fn scrollbar(v: &mut View, viewport: Rect, scroll: f32, limit: f32) {
    if limit <= 0. {
        return;
    }
    let h = (viewport.height.powi(2) / (viewport.height + limit)).max(20.);
    let y = (viewport.height - h) * scroll / limit;
    v.rect(viewport.at(viewport.width - 4., y, 3., h), 1.5, v.dim, 0.52);
}

fn navigation(v: &mut View, r: Rect, page: usize, scroll: f32, icon: &str) {
    let narrow = v.width <= 680.;
    let width = sidebar(v.width);
    let pad = if narrow { 4. } else { 12. };
    let side = r.at(0., 14., width - 1., r.height - 28.);
    let limit = nav_limit(r.height);
    let inner = side.width - 2. * pad - if limit > 0. { 4. } else { 0. };
    v.rect(side.at(side.width, 0., 1., side.height), 0., v.ink, 0.15);
    let outer = v.current_clip();
    v.clip(Some(outer.map_or(side, |clip| side.intersection(clip))));
    let brand = side.at(pad + 9., -scroll, inner - 9., BRAND);
    mark(v, brand.at(0., 15.5, 19., 19.), icon);
    v.text(
        brand.at(27., 0., brand.width - 27., BRAND),
        "Glass",
        if narrow { 13. } else { 15. },
        v.ink,
        true,
    );
    for (i, (&name, glyph)) in PAGES.iter().zip(ICONS).enumerate() {
        let tab = side.at(pad, BRAND + i as f32 * TAB + 1. - scroll, inner, TAB - 2.);
        if tab.y + tab.height <= side.y || tab.y >= side.y + side.height {
            continue;
        }
        let key = format!("page:{i}");
        let chosen = page == i;
        let t = v.fade(&key, chosen);
        let face = v.button_face(tab, &key, chosen);
        let left = if narrow { 6. } else { 11. };
        let start = left + 15. + if narrow { 5. } else { 11. };
        v.icon(
            face.at(left, 0., 15., face.height),
            glyph,
            15.,
            mix(v.ink, v.accent_text(), t),
        );
        let label = face.at(start, 0., face.width - start - 3., face.height);
        if narrow
            && let Some((first, last)) = name.rsplit_once(' ')
            && name.len() > 13
        {
            v.text(label.at(0., 3., label.width, 16.), first, 12., v.ink, false);
            v.text(label.at(0., 17., label.width, 16.), last, 12., v.ink, false);
        } else {
            v.text(label, name, if narrow { 12. } else { 13. }, v.ink, false);
        }
        v.button_hit(tab, key, 11.);
    }
    scrollbar(v, side, scroll, limit);
    v.clip(outer);
}

fn header(v: &mut View, head: Rect, title: &str, query: &str) {
    let room = head.width - 44.;
    let title_width = text_width(title, 19.) + 14.;
    let width = if room >= title_width + 170. {
        v.text(head.at(0., 0., title_width, 40.), title, 19., v.ink, true);
        (room - title_width).min(280.)
    } else {
        room
    };
    let field = head.at(room - width, 3., width, 34.);
    v.tool(head.at(head.width - 37., 4., 32., 32.), '\u{E711}', "close");
    v.rect(field, 12., v.ink, 0.06);
    v.outline(field.inset(0.5), 11.5, v.ink, 0.15, 1.);
    v.icon(
        field.at(10., 0., 15., 34.),
        '\u{E721}',
        14.,
        v.accent_text(),
    );
    let clear = if query.is_empty() {
        0.
    } else {
        v.tool(field.at(width - 31., 3., 28., 28.), '\u{E711}', "clear");
        32.
    };
    v.hit(field.at(0., 0., width - clear, 34.), "query");
    v.entry_text(
        "query",
        field.at(32., 0., width - clear - 38., 34.),
        query,
        "Search settings",
        13.,
    );
    if v.collect_access {
        v.labels.insert("close".into(), "Close settings".into());
        v.labels
            .insert("clear".into(), "Clear settings search".into());
    }
}

pub fn draw(d: &mut Desktop, v: &mut View, r: Rect) {
    let session = Session {
        desktop: glass_platform::guardian::supervised_desktop(),
        writable: d.writable,
        reduced_motion: d.reduced_motion,
        tray: d.tray_count() > 0,
        samples: !d.samples.is_empty(),
        alerts: d.alerts.status(),
        startup: d.sign_in.status(),
        update: d.updates.status(),
        pending: accounts::pending(d),
    };
    // Shared controls always edit and display the global defaults. Per-monitor
    // choices are edited separately on Displays, even on an overridden bar.
    d.cfg.paint_display(None);
    draw_session(d, v, r, session);
    d.cfg.paint_display(d.display);
}

#[cfg(test)]
pub(crate) fn draw_installed_settings(d: &mut Desktop, v: &mut View, r: Rect) {
    draw_session(d, v, r, tests::SESSION);
}

fn draw_session(d: &mut Desktop, v: &mut View, r: Rect, session: Session) {
    d.nav_scroll = d.nav_scroll.clamp(0., nav_limit(r.height));
    let query = d.query.trim();
    let browsing = query.is_empty();
    navigation(
        v,
        r,
        if browsing { d.page } else { PAGES.len() },
        d.nav_scroll,
        d.cfg.text("startIcon"),
    );
    let (left, right) = if v.width <= 680. {
        (6., 6.)
    } else {
        (24., 18.)
    };
    let start = sidebar(v.width) + left;
    let head = r.at(start, 14., r.width - start - right, 40.);
    header(
        v,
        head,
        if browsing { PAGES[d.page] } else { "Results" },
        &d.query,
    );
    let viewport = head.at(0., 48., head.width - 10., r.height - 78.);
    let page;
    let review;
    let rows: &[Row] = if d.review_removal {
        review = removal_rows(d.remove_via_setup);
        &review
    } else if let Some(layout) = &d.layout_review {
        page = vec![
            Row {
                kind: Kind::Heading,
                ..action_row("", &format!("Apply the {} layout?", layout.theme()))
            },
            Row {
                kind: Kind::Note,
                ..action_row(
                    "",
                    "Replaces this theme’s colours, sizing and pill opacity, plus global Start, clock, motion and shortcut preferences. Your accounts, permissions, apps, screen overrides, custom images and widget data stay on this PC.",
                )
            },
            action_row("cancelLayout", "Keep current settings"),
            action_row("applyLayout", "Use the imported settings"),
        ];
        &page
    } else if browsing {
        page = if PAGES[d.page] == "Accounts" {
            accounts::rows(d, session)
        } else if let Some(id) = d.selected_pill {
            d.cfg.pill_rows(id)
        } else if let Some(key) = d.selected_display.as_deref() {
            d.cfg.display_rows(key, session.tray)
        } else {
            session.rows(&d.cfg, d.page)
        };
        &page
    } else {
        d.settings_search.update(&d.cfg, query, session);
        &d.settings_search.rows
    };
    if rows.is_empty() {
        v.center(
            viewport.at(0., 0., viewport.width, 56.),
            "No matching settings",
            14.,
            v.dim,
            false,
        );
    }
    let pictures = if rows.iter().any(wallpaper) {
        walls::Pictures::new(d)
    } else {
        walls::Pictures::default()
    };
    d.max_scroll = draw_rows(
        v,
        viewport,
        &d.cfg,
        rows,
        d.scroll,
        (&d.edit, &d.draft),
        &pictures,
    );
    d.scroll = d.scroll.clamp(0., d.max_scroll);
}

fn desktop_rows(rows: &mut Vec<Row>) {
    let has_exit = rows.iter().any(|row| row.key == "quit");
    rows.retain_mut(|row| match row.key.as_str() {
        "suspend" if has_exit => false,
        "suspend" => {
            row.key = "quit".into();
            row.label = "Exit Glass".into();
            true
        }
        "showTools" | "clearWindows" | "sampleShot" | "role" | "both" | "wallpaper"
        | "customWall" => false,
        "" if row.label == "Preview controls · F1" => false,
        "game" if row.kind == Kind::Action => false,
        "" if row.label == "Preview" => {
            row.label = "Desktop".into();
            true
        }
        _ => true,
    });
}

fn session_status(rows: &mut Vec<Row>, writable: bool, reduced_motion: bool) {
    rows.retain_mut(|row| match row.key.as_str() {
        "reducedMotion" => reduced_motion,
        "storage" if !writable => {
            row.label = "Settings and lists · This session".into();
            true
        }
        _ => true,
    });
}

fn hint(row: &Row) -> Option<&'static str> {
    if let Some(reason) = row.unavailable {
        return Some(reason);
    }
    Some(match row.key.as_str() {
        "scale" => "Applies to the bar and menus",
        "manualClients" => {
            "Show public app ID fields for custom connections. Saved connections keep their existing IDs."
        }
        "discordApp" => "Public numeric ID only. Press Enter to save.",
        "spotifyApp" | "gmailApp" => "Public ID only. Never paste a secret. Press Enter to save.",
        "gmailAlerts" => {
            "Check for new inbox messages every 30 seconds while active. Disconnect first to change this, then sign in again."
        }
        "changeStartup" => "Start automatically when you sign in to Windows.",
        "system:startup" => "Manage startup in Windows Settings, then reopen Glass settings.",
        "uninstall" => "Review how to restore Windows and remove Glass.",
        "showTools" => "F1 brings them back",
        "game" if row.kind == Kind::Toggle => {
            "Hide selected items until the full-screen app exits."
        }
        "suspend" => "Reopen Glass from the top right.",
        "quit" if glass_platform::guardian::supervised_desktop() => {
            "Restore the Windows taskbar and Alt + Tab."
        }
        "quit" => "Your Windows taskbar stays unchanged.",
        "reset" => "Restores bar layout and colours. Keeps notes, pins and imported pills.",
        "exportLayout" => {
            "Save this theme, clock, motion and quick shortcuts. No accounts, images or personal files."
        }
        "importLayout" => "Choose a local .glasslayout file. Review it here before applying.",
        "quick:Edit" => "Choose eight shortcuts. Select one already in use to swap positions.",
        "startPlace" => "Anchor to the Start icon, its launcher or the centre of the screen.",
        "resumeTimer" => {
            "Running timers count time away. Paused timers stay paused. The stopwatch stays in this session."
        }
        "battery" => "Shown when Windows reports a battery level and the clock has room.",
        "previewMode" => {
            "Controls hover previews. You can still show a group by clicking its icon."
        }
        "switchHere" => "With no eligible windows on this screen, Windows handles Alt + Tab.",
        "unifiedOpacity" => "Turn off to restore individual settings.",
        "floating" => "Keep neighbouring pills still when a panel opens.",
        "position" => {
            "Saved for this theme. A top or bottom launcher puts the Mac or Linux menu on the opposite edge."
        }
        "hide" => {
            "Move the pointer to the edge to reveal the bar. The Mac and Linux menus stay visible."
        }
        "equal" => "Keep every group at the same height",
        "pillWidth" => "Zero fits the screen and keeps controls still between songs",
        "mediaPulse" => {
            "Now Playing follows media. Discord voice lights its own pill green. Both need motion and a visible background."
        }
        "mediaPulseStrength" => "Adjust both audio glows. Zero turns them off.",
        "mediaBands" => {
            "Analyse playback locally while visible. Off uses separate app levels. No microphone or saved audio."
        }
        "mediaFollowPlayer" => {
            "Follow the playing app, including its tabs. In a Discord call, Now Playing stays dark while paused or idle."
        }
        "stripEnabled" => {
            "Frost the space behind a horizontal bar. Full-screen video hides the bar."
        }
        "switchBlur" | "switchTint" => "Relative to the theme on the live window switcher.",
        "slot" => "Distance from the centre of one app icon to the next.",
        "reserve" => {
            "Centre the bar in the available Windows strip. Turn off for manual edge spacing."
        }
        "both" => "Sets the default for extra displays. Override individual screens in Displays.",
        "pickStartPicture" => {
            "A square PNG, JPEG or WebP up to 48 KiB. Glass saves a local copy for all themes. Choosing a built-in icon removes the copy."
        }
        "role" => "Windowed simulation only. Desktop bars use the actual screen.",

        "loadAudio" => "Choose local tracks for this session.",
        "start" => "Right-click an app to pin it or remove it from Start.",
        "inPill" => {
            "Glass uses banners when this is off or Now Playing is hidden. Windows notifications stay unchanged."
        }
        "screenMode" => {
            "Show all windows, show all on the primary display, or show each display’s own windows."
        }
        "afterglowLayout" => {
            "Start with CPU, apps, media, voice and time. Use Pills to add more. Hover the clock for tray access and the media image for volume."
        }
        "mediaImage" => {
            "Automatic favours album artwork for Spotify and shows the source app for other players. Compact Afterglow favours artwork for all players."
        }
        "mediaProgress" => {
            "Fill the play button as the song or video advances. Live streams with no duration stay plain."
        }
        "mediaLine" => {
            "Show progress even when playback buttons are hidden. Live streams stay plain."
        }
        "fileHover" => {
            "Hold a file over an app, then over a preview to choose a window. Drop inside the app itself."
        }
        "appBadges" => {
            "Use counts and progress exposed by Windows. Apps without a Windows indicator stay plain."
        }
        "separateWindows" => {
            "Each icon opens and previews one window. Pinned apps keep their place."
        }
        "spotify" => "Show playback controls for Spotify, browsers and other media players.",
        "openReleases" => "Opens the private Glass repository in your browser.",
        "applyUpdate" => {
            "Backs up settings and restarts Glass. Enable countdown resume in Home panel to keep a timer."
        }
        "reviewUpdate" => "Review the update in Setup. Windows may ask about the close helper.",
        "stageUpdate" => "Verifies the package and publisher before offering installation.",
        "checkUpdate" => "Checks stable releases in the private Glass repository.",
        "palette" => "Each palette has light and dark colours.",
        "importPill" => "Import a local JSON file or copy the starter text to your clipboard.",
        _ if row.key.starts_with("display.") => {
            "None hides this pill and stops work used only by it."
        }
        _ if row.key.starts_with("pillColor.") => {
            "Overrides this pill’s background. Reset to use the theme."
        }
        "sampleShot" => "Uses the preview wallpaper without taking a screen capture.",
        "alertsOn" => {
            "Requires a packaged build and Windows permission. No message bodies are shown or saved."
        }
        "alertsOff" => "Removes alerts from Glass only.",
        "history" => {
            "Read local captures and clipboard items on demand. Only hidden ShareX IDs are saved."
        }
        "startKey" => "Ctrl + /",
        "altKey" => "Hold Alt and tap Tab. Release Alt to select.",
        "quickKey" => "Ctrl + .",
        "clipsKey" => "Ctrl + Shift + Y",
        _ => return None,
    })
}

// The native label painter is single line. Reserve extra room for wide glyphs
// before fitting a control or wrapping it below its label.
fn text_width(text: &str, size: f32) -> f32 {
    text.chars()
        .map(|c| match c {
            'i' | 'l' | 'I' | ' ' | '.' | ',' | 't' | 'r' => 0.38,
            'm' | 'M' | 'W' | 'w' | '…' => 0.96,
            c if c.is_ascii_uppercase() => 0.74,
            _ => 0.59,
        })
        .sum::<f32>()
        * size
}

fn theme_picker(key: &str) -> bool {
    key == "theme" || key.starts_with("screen.") && key.ends_with(".theme")
}

fn theme_grid(items: &[&str], room: f32, options: &mut Vec<Rect>) -> (f32, f32) {
    const GAP: f32 = 6.;
    const HEIGHT: f32 = 34.;
    let longest = items.iter().map(|s| text_width(s, 12.5)).fold(0., f32::max);
    let columns = (((room + GAP) / (longest.ceil() + 60. + GAP)) as usize).clamp(1, 4);
    let step = (room + GAP) / columns as f32;
    // The inherited choice belongs above the same twelve swatches on every display.
    let inherited = usize::from(items.first() == Some(&"Default"));
    if inherited != 0 {
        options.push(Rect::new(0., 0., room, HEIGHT));
    }
    for i in 0..items.len() - inherited {
        let col = (i % columns) as f32;
        let x = (col * step).round();
        let right = ((col + 1.) * step).round() - GAP;
        let y = (inherited + i / columns) as f32 * (HEIGHT + GAP);
        options.push(Rect::new(x, y, right.min(room) - x, HEIGHT));
    }
    (room, options.last().map_or(0., |r| r.y + r.height))
}

fn theme_button(v: &mut View, cfg: &Settings, face: Rect, item: &str, ink: u32, t: f32) {
    let name = if item == "Default" {
        cfg.display_theme(None)
    } else {
        item
    };
    let (surface, accent) = colours::theme_sample(name, v.system_light);
    let selected = v.accent_text();
    v.rect(face, 9., ink, 0.046);
    if t > 0. {
        v.rect(face, 9., selected, 0.1 * t);
        v.outline(face.inset(0.5), 8.5, selected, 0.72 * t, 1.);
        v.icon(
            face.at(face.width - 21., 0., 16., face.height),
            '\u{e73e}',
            11.,
            selected,
        );
    }
    let sample = face.at(8., (face.height - 18.) * 0.5, 24., 18.);
    v.rect(sample, 4., surface, 1.);
    v.outline(sample.inset(0.5), 3.5, ink, 0.18, 1.);
    let bar = match cfg.theme_position(name) {
        "Left" => sample.at(3., 4., 3., 10.),
        "Right" => sample.at(18., 4., 3., 10.),
        "Top" => sample.at(5., 3., 14., 3.),
        _ => sample.at(5., 12., 14., 3.),
    };
    v.rect(bar, 1.5, accent, 1.);
    let label = face.at(39., 0., (face.width - 60.).max(1.), face.height);
    if item == "Default" {
        v.text(label, format!("Default · {name}"), 12.5, ink, false);
    } else {
        v.text(label, item, 12.5, ink, false);
    }
}

fn segment_width(s: &str, compact: bool, swatch: bool) -> f32 {
    if swatch {
        25.
    } else {
        text_width(s, 12.5).ceil() + if compact { 14. } else { 24. }
    }
}

fn action_width(row: &Row) -> f32 {
    text_width(row.button(), 12.5).ceil() + 24.
}

struct Line<'a> {
    row: &'a Row,
    next: Option<&'a Row>,
    height: f32,
    controls: Rect,
    stacked: bool,
    pad: f32,
    options: Vec<Rect>,
    wrapped: Vec<String>,
    notes: Vec<String>,
}

impl<'a> Line<'a> {
    fn new(cfg: &Settings, row: &'a Row, next: Option<&'a Row>, width: f32, compact: bool) -> Self {
        let pad = if compact { 9. } else { 14. };
        let gap = if compact { 6. } else { 10. };
        let room = (width - 2. * pad).max(1.);
        let note = hint(row);
        let section = matches!(row.kind, Kind::Heading | Kind::Note);
        let label_width = if section { width - 4. } else { room };
        let wrapped = if text_width(&row.label, 13.5) > label_width {
            wrap(&row.label, label_width, 13.5)
        } else {
            Vec::new()
        };
        let extra = wrapped.len().saturating_sub(1) as f32 * 18.;
        let mut options = Vec::new();
        let (w, h) = match row.kind {
            Kind::Heading => {
                let height = if row.label == "Glass" {
                    111.
                } else {
                    42. + extra
                };
                (0., height)
            }
            Kind::Note => (0., 34. + extra),
            Kind::Toggle | Kind::Startup(_) => (39., 22.),
            Kind::Text => (
                (room * 0.43).max(if colour_field(&row.key) { 164. } else { 120. }),
                32.,
            ),
            Kind::Range(..) => (
                if compact {
                    room
                } else {
                    (room * 0.48).min(234.)
                },
                32.,
            ),
            Kind::Action => {
                let width = action_width(row) + next.map_or(0., |n| action_width(n) + gap);
                (width, 30.)
            }
            Kind::Choice(items) if theme_picker(&row.key) => theme_grid(items, room, &mut options),
            Kind::Choice(items) => {
                let swatches = row.key == "accent";
                let icons = row.key == "startIcon";
                let columns = if room >= 364. { 10 } else { 5 };
                let step = ((room - 4.) / columns as f32).floor().min(40.);
                let height = if icons { 34. } else { 27. };
                let between = if swatches { 8. } else { 2. };
                let mut x = 3.;
                let mut y = 3.;
                let mut widest = 0_f32;
                for (index, item) in items.iter().enumerate() {
                    let w = if icons {
                        if index < 5 && columns == 10 {
                            2. * step - 2.
                        } else {
                            step - 2.
                        }
                    } else {
                        (segment_width(choice_label(cfg, &row.key, item), compact, swatches)
                            + if row.key == "palette" { 17. } else { 0. })
                        .min(room - 6.)
                    };
                    let new_row = icons && index >= 5 && (index - 5).is_multiple_of(columns);
                    if x > 3. && (x + w + 3. > room || new_row) {
                        x = 3.;
                        y += height + 2.;
                    }
                    options.push(Rect::new(x, y, w, height));
                    widest = widest.max(x + w + 3.);
                    x += w + between;
                }
                (widest, y + height + 3.)
            }
        };
        let w = w.min(room);
        let label = text_width(&row.label, 13.).max(note.map_or(0., |s| text_width(s, 11.8)));
        let stacked = !section && (w + gap + label > room);
        let notes = note.map_or_else(Vec::new, |s| {
            let available = if stacked { room } else { room - w - gap };
            wrap(s, available, 11.8)
        });
        let caption = caption_height(extra, &notes);
        let (height, controls) = if section {
            (h, Rect::new(0., 0., 0., 0.))
        } else if stacked {
            let top = 9. + caption + 6.;
            (top + h + 9., Rect::new(pad, top, w, h))
        } else {
            let height = (h.max(caption) + 18.).max(52.);
            (height, Rect::new(width - pad - w, (height - h) / 2., w, h))
        };
        Self {
            row,
            next,
            height,
            controls,
            stacked,
            pad,
            options,
            wrapped,
            notes,
        }
    }

    fn labels(&self) -> &[String] {
        if self.wrapped.is_empty() {
            std::slice::from_ref(&self.row.label)
        } else {
            &self.wrapped
        }
    }

    fn section(&self) -> bool {
        matches!(self.row.kind, Kind::Heading | Kind::Note)
    }

    fn caption(&self, v: &mut View, rect: Rect) {
        let width = if self.stacked {
            rect.width - 2. * self.pad
        } else {
            self.controls.x - self.pad - 6.
        };
        let extra = (self.labels().len() - 1) as f32 * 18.;
        let mut y = if self.stacked {
            9.
        } else {
            (rect.height - caption_height(extra, &self.notes)) * 0.5
        };
        for text in self.labels() {
            v.text(rect.at(self.pad, y, width, 18.), text, 13., v.ink, false);
            y += 18.;
        }
        y += 3.;
        for text in &self.notes {
            v.text(rect.at(self.pad, y, width, 16.), text, 11.8, v.dim, false);
            y += 16.;
        }
    }
}

fn caption_height(extra: f32, notes: &[String]) -> f32 {
    18. + extra
        + if notes.is_empty() {
            0.
        } else {
            3. + 16. * notes.len() as f32
        }
}

fn heading(v: &mut View, r: Rect, cfg: &Settings, title: &str) {
    if title == "Glass" {
        static AVATAR: LazyLock<Arc<[u8]>> =
            LazyLock::new(|| Arc::from(&include_bytes!("../../assets/author.png")[..]));
        let portrait = r.at(r.width - 68., 12., 59., 87.);
        let text = r.at(67., 28., r.width - 141., 31.);
        mark(v, r.at(9., 33., 46., 46.), cfg.text("startIcon"));
        v.text(text, title, 26., v.ink, true);
        v.text(
            text.at(0., 33., text.width, 20.),
            concat!("v", env!("CARGO_PKG_VERSION")),
            13.,
            v.dim,
            false,
        );
        v.photo(portrait, Arc::clone(&AVATAR), 0., 1., 0.5);
    } else {
        v.text(
            r.at(2., r.height - 26., r.width - 4., 18.),
            title,
            13.5,
            v.ink,
            true,
        );
    }
}

fn range_label(key: &str, value: i32) -> String {
    if key == "pillWidth" && value == 0 {
        return "Auto".into();
    }
    let unit = match key {
        "scale" | "tint" | "shadow" | "zoom" | "sharedOpacity" | "stripBlur" | "stripTint"
        | "switchBlur" | "switchTint" | "mediaPulseStrength" => "%",
        "seconds" => " sec",
        "scrollSpeed" => " px/s",
        "focus" => " min",
        _ if key.starts_with("opacity:") || key.ends_with(".scale") => "%",
        _ => "px",
    };
    format!("{value}{unit}")
}

fn range(v: &mut View, r: Rect, cfg: &Settings, row: &Row, min: i32, max: i32) {
    let key = row.key.as_str();
    let value = cfg.number(key);
    let local = key.strip_prefix("opacity:");
    let enabled = row.unavailable.is_none() && (local.is_none() || !cfg.enabled("unifiedOpacity"));
    let amount = if enabled { 1. } else { 0.35 };
    let space = if local.is_some() { 102. } else { 62. };
    let track = r.at(0., 14., (r.width - space).max(5.), 4.);
    let fill = track.width * ((value - min) as f32 / (max - min) as f32).clamp(0., 1.);
    v.rect(track, 2., v.ink, 0.16);
    v.rect(
        Rect {
            width: fill,
            ..track
        },
        2.,
        v.accent,
        amount,
    );
    v.rect(track.at(fill - 7.5, -5.5, 15., 15.), 7.5, v.ink, amount);
    v.rect(track.at(fill - 4.5, -2.5, 9., 9.), 4.5, v.accent, amount);
    if enabled {
        v.hit(
            r.at(0., 0., track.width, 32.),
            format!("range:{min}:{max}:{key}"),
        );
    }
    v.center(
        r.at(track.width + 8., 0., 54., 32.),
        range_label(key, value),
        12.,
        v.dim,
        false,
    );
    if let Some(id) = local {
        let reset = r.at(r.width - 32., 0., 32., 32.);
        if enabled {
            let action = format!("resetOpacity:{id}");
            if v.collect_access {
                let verb = if crate::settings::WIDGETS.iter().any(|entry| entry.0 == id) {
                    "Restore default opacity"
                } else {
                    "Use theme opacity"
                };
                v.labels
                    .insert(action.clone(), format!("{verb} for {}", row.label));
            }
            v.tool(reset, '\u{E777}', action);
        } else {
            v.icon(reset, '\u{E777}', 13., mix(v.base, v.ink, 0.35));
        }
    }
}

pub(crate) fn choice_label<'a>(cfg: &Settings, key: &str, item: &'a str) -> &'a str {
    if (key == "align" || key.ends_with(".align")) && cfg.vertical_alignment(key) {
        match item {
            "Left" => "Top",
            "Right" => "Bottom",
            _ => item,
        }
    } else {
        item
    }
}

fn choice(v: &mut View, r: Rect, line: &Line<'_>, cfg: &Settings, items: &[&str], available: bool) {
    let key = line.row.key.as_str();
    let swatches = key == "accent";
    let themes = theme_picker(key);
    if !swatches && !themes {
        v.rect(r, 11., 0, 0.133);
    }
    let ink = if available { v.ink } else { v.dim };
    for (item, pos) in items.iter().zip(&line.options) {
        let button = r.at(pos.x, pos.y, pos.width, pos.height);
        let cmd = format!("set:{key}:{item}");
        let selected = if swatches {
            glass_ui::style::parse_hex(item) == Some(v.accent)
        } else {
            cfg.choice_selected(key, item)
        };
        let t = v.fade(&cmd, selected);
        let face = if available {
            let face = v.button_face(button, &cmd, false);
            v.button_hit(button, cmd, if swatches { 12.5 } else { 9. });
            face
        } else {
            button
        };
        if themes {
            theme_button(v, cfg, face, item, ink, t);
        } else if swatches {
            let color = u32::from_str_radix(item.trim_start_matches('#'), 16).unwrap_or(v.accent);
            let disk = face.at(
                (face.width - 20.) * 0.5,
                (face.height - 20.) * 0.5,
                20.,
                20.,
            );
            v.rect(disk, 10., color, 1.);
            if t > 0. {
                v.outline(disk.inset(-3.), 13., ink, t, 2.);
            }
        } else {
            segment_face(v, face, t, available);
            if key == "startIcon" {
                let size = (face.width - 4.).clamp(1., 19.);
                let x = ((face.width - size) * 0.5).floor();
                let y = ((face.height - size) * 0.5).floor();
                mark(v, face.at(x, y, size, size), item);
            } else if key == "palette" {
                let shade = colours::sample(cfg, item, v.system_light);
                v.rect(
                    face.at(7., (face.height - 10.) * 0.5, 10., 10.),
                    5.,
                    shade,
                    1.,
                );
                v.center(
                    face.at(17., 0., face.width - 17., face.height),
                    *item,
                    12.5,
                    ink,
                    false,
                );
            } else {
                v.center(face, choice_label(cfg, key, item), 12.5, ink, false);
            }
        }
    }
}

pub(super) fn segment_face(v: &mut View, face: Rect, t: f32, available: bool) {
    if t > 0. {
        let hi = if v.light_surface() { 0.56 } else { 0.11 };
        v.rect(face, 9., 0xffffff, t * hi);
        v.outline(face.inset(0.5), 8.5, v.ink, t * 0.15, 1.);
        v.rect(
            face.at((face.width - 18.) * 0.5, face.height - 2., 18., 2.),
            1.,
            if available { v.accent_text() } else { v.dim },
            t,
        );
    }
}

fn colour_name(key: &str) -> &'static str {
    match key {
        "accent" => "accent",
        "stripColor" => "taskbar tint",
        "surfaceColor" => "glass",
        "textColor" => "text",
        "underlightColor" => "underlight",
        "glowColor" => "audio glow",
        "liquidColor" => "thumbnail highlight",
        "indicatorColor" => "active app indicator",
        _ => "background",
    }
}

fn field(v: &mut View, r: Rect, cfg: &Settings, key: &str, edit: (&str, &Draft), available: bool) {
    let editing = available && edit.0 == key;
    let value = if editing {
        edit.1.value.as_str()
    } else {
        cfg.text(key)
    };
    let placeholder = value.is_empty() && key == "name";
    let mut display = None;
    v.rect(
        r,
        9.,
        0xffffff,
        if v.light_surface() { 0.267 } else { 0.051 },
    );
    v.outline(r.inset(0.5), 8.5, v.ink, 0.15, 1.);
    if editing {
        v.rect(
            r.at(6., r.height - 2., r.width - 12., 2.),
            1.,
            v.accent_text(),
            1.,
        );
    }
    let mut input = r;
    let mut label = r.at(13., 0., r.width - 26., r.height);
    if colour_field(key) {
        let action = match key {
            "accent" => "pickColor".to_owned(),
            "stripColor" => "pickStripColor".to_owned(),
            _ => format!("pickColor:{key}"),
        };
        let pick = r.at(2., 0., 32., 32.);
        let face = if available {
            let reset = format!("resetColour:{key}");
            if v.collect_access {
                let name = if let Some(id) = key.strip_prefix("pillColor.") {
                    cfg.pill_name(id).unwrap_or("pill")
                } else {
                    colour_name(key)
                };
                v.labels
                    .insert(action.clone(), format!("Pick {name} colour"));
                v.labels
                    .insert(reset.clone(), format!("Reset {name} colour"));
            }
            let face = v.button_face(pick, &action, false);
            v.button_hit(pick, action, 9.);
            v.tool(r.at(r.width - 32., 0., 32., 32.), '\u{e777}', reset);
            face
        } else {
            pick
        };
        let colour = colours::preview(cfg, key, colours::light(cfg, v.system_light));
        let rgb = if editing {
            glass_ui::style::parse_hex(value).unwrap_or(colour)
        } else {
            colour
        };
        let swatch = face.inset(6.);
        v.rect(swatch, 5., rgb, 1.);
        v.outline(swatch.inset(0.5), 4.5, v.ink, 0.28, 1.);
        input = r.at(34., 0., r.width - 66., r.height);
        label = input.inset(2.);
        if !editing && cfg.colour_override(key).is_none() {
            display = Some(format!("#{colour:06X}"));
        }
    }
    if !editing || placeholder {
        v.text(
            label,
            if placeholder {
                "Your name"
            } else {
                display.as_deref().unwrap_or(value)
            },
            13.,
            if available && !placeholder {
                v.ink
            } else {
                v.dim
            },
            false,
        );
    }
    if editing {
        v.field(label, value, edit.1.utf16_offsets());
    }
    if available {
        v.hit(input, format!("edit:{key}"));
    }
}

fn describe_static(v: &mut View, r: Rect, row: &Row) {
    use glass_ui::view::{Accessible, Hit, Role};
    let (name, role) = match (row.kind, row.unavailable) {
        (Kind::Heading | Kind::Note, _) => (row.label.clone(), Role::Text),
        (kind, Some(reason)) => {
            let role = match kind {
                Kind::Toggle | Kind::Startup(_) => Role::Toggle,
                Kind::Range(..) => Role::Slider,
                Kind::Text => Role::Edit,
                _ => Role::Button,
            };
            (format!("{} · {reason}", row.label), role)
        }
        _ => return,
    };
    let rect = v.current_clip().map_or(r, |clip| r.intersection(clip));
    if rect.width > 0. && rect.height > 0. {
        v.accessible.push(Accessible {
            hit: Hit {
                rect,
                action: String::new(),
            },
            name,
            role,
            focused: false,
            disabled: row.unavailable.is_some(),
            checked: None,
            value: None,
            range: None,
        });
    }
}

fn action(v: &mut View, r: Rect, row: &Row) {
    let available = row.unavailable.is_none();
    let face = if available {
        if v.collect_access {
            v.labels
                .insert(row.key.clone(), format!("{} · {}", row.label, row.button()));
        }
        let face = v.button_face(r, &row.key, false);
        v.button_hit(r, &row.key, 10.);
        face
    } else {
        r
    };
    let light = v.light_surface();
    v.rect(face, 10., 0xffffff, if light { 0.56 } else { 0.11 });
    v.center(
        face,
        row.button(),
        12.5,
        if available { v.ink } else { v.dim },
        false,
    );
}

fn draw_line(v: &mut View, line: &Line<'_>, r: Rect, cfg: &Settings, edit: (&str, &Draft)) {
    let row = line.row;
    let key = row.key.as_str();
    let available = row.unavailable.is_none();
    let pos = line.controls;
    let control = r.at(pos.x, pos.y, pos.width, pos.height);
    if !line.section() {
        line.caption(v, r);
    }
    if v.collect_access {
        if available
            && matches!(
                row.kind,
                Kind::Toggle | Kind::Range(..) | Kind::Choice(_) | Kind::Text
            )
        {
            v.labels.insert(key.to_owned(), row.label.clone());
        } else {
            describe_static(v, r, row);
        }
        if let Some(next) = line.next {
            describe_static(v, r, next);
        }
    }
    match row.kind {
        Kind::Heading if line.labels().len() == 1 => heading(v, r, cfg, &row.label),
        Kind::Heading | Kind::Note => {
            let bold = row.kind == Kind::Heading;
            let mut y = r.height - 8. - line.labels().len() as f32 * 18.;
            for label in line.labels() {
                let area = r.at(2., y, r.width - 4., 18.);
                v.text(
                    area,
                    label,
                    if bold { 13.5 } else { 12.5 },
                    if bold { v.ink } else { v.dim },
                    bold,
                );
                y += 18.;
            }
        }
        Kind::Toggle | Kind::Startup(_) => {
            let (cmd, checked) = if let Kind::Startup(on) = row.kind {
                if available && v.collect_access {
                    v.labels.insert(key.into(), row.label.clone());
                    v.checked.insert(key.into(), on);
                }
                (key.to_owned(), on)
            } else {
                (format!("toggle:{key}"), cfg.enabled(key))
            };
            let rail = if available {
                let rail = v.press_rect(control, &cmd, 0.968);
                v.button_hit(control, cmd, 11.);
                rail
            } else {
                control
            };
            v.toggle(rail, key, checked, available);
        }
        Kind::Range(min, max) => range(v, control, cfg, row, min, max),
        Kind::Choice(items) => choice(v, control, line, cfg, items, available),
        Kind::Text => field(v, control, cfg, key, edit, available),
        Kind::Action => {
            if let Some(next) = line.next {
                let right = action_width(next);
                let gap = if line.pad == 9. { 6. } else { 10. };
                let left = control.width - right - gap;
                action(v, control.at(0., 0., left, 30.), row);
                action(v, control.at(left + gap, 0., right, 30.), next);
            } else {
                action(v, control, row);
            }
        }
    }
}

fn wallpaper(row: &Row) -> bool {
    matches!(row.key.as_str(), "wallpaper" | "customWall")
}

fn draw_rows(
    v: &mut View,
    viewport: Rect,
    cfg: &Settings,
    rows: &[Row],
    scroll: f32,
    edit: (&str, &Draft),
    pictures: &walls::Pictures<'_>,
) -> f32 {
    let compact = v.width <= 680. || viewport.width < 460.;
    // These actions form a single grid below the Motion group.
    let gallery = rows.iter().find(|row| wallpaper(row));
    let mut lines = Vec::with_capacity(rows.len());
    let mut iter = rows.iter().filter(|r| !wallpaper(r)).peekable();
    while let Some(row) = iter.next() {
        let next = iter.next_if(|other| {
            row.kind == Kind::Action
                && other.kind == Kind::Action
                && (row.label == other.label
                    || row.key == "author:github" && other.key == "author:website")
        });
        let mut line = Line::new(cfg, row, next, viewport.width, compact);
        if lines.is_empty() && row.kind == Kind::Heading && row.label != "Glass" {
            line.height -= 13.;
        }
        lines.push(line);
    }
    let form_height = lines.iter().map(|line| line.height).sum::<f32>();
    let gallery_height = if gallery.is_some() {
        42. + walls::height(viewport.width)
    } else {
        0.
    };
    let total = form_height + gallery_height + 8.;
    let limit = (total - viewport.height).max(0.);
    let scroll = scroll.clamp(0., limit);
    let mut y = -scroll;
    let faint = if v.light_surface() { 0.267 } else { 0.051 };
    let outer = v.current_clip();
    v.clip(Some(
        outer.map_or(viewport, |clip| viewport.intersection(clip)),
    ));
    for (i, line) in lines.iter().enumerate() {
        if y >= viewport.height {
            break;
        }
        if !line.section() {
            if i == 0 || lines[i - 1].section() {
                let group_height = lines[i..]
                    .iter()
                    .take_while(|line| !line.section())
                    .map(|line| line.height)
                    .sum();
                v.rect(
                    viewport.at(0., y, viewport.width, group_height),
                    15.,
                    0xffffff,
                    faint,
                );
            } else {
                v.rect(viewport.at(0., y, viewport.width, 1.), 0., 0xffffff, faint);
            }
        }
        let rect = viewport.at(0., y, viewport.width, line.height);
        y += line.height;
        if y > 0. {
            draw_line(v, line, rect, cfg, edit);
        }
    }
    if let Some(gallery) = gallery
        && form_height - scroll < viewport.height
    {
        let title = viewport.at(0., form_height - scroll, viewport.width, 42.);
        heading(v, title, cfg, &gallery.label);
        pictures.draw(
            v,
            title.at(0., title.height, title.width, gallery_height - title.height),
            walls::Target::Appearance,
        );
    }
    v.clip(outer);
    scrollbar(
        v,
        Rect {
            width: viewport.width + 8.,
            ..viewport
        },
        scroll,
        limit,
    );
    limit
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::view::Paint;

    pub(super) const SESSION: Session = Session {
        desktop: true,
        writable: true,
        reduced_motion: false,
        tray: false,
        samples: false,
        alerts: Status::Off,
        startup: Startup::Portable,
        update: Update::Ready,
        pending: [None; crate::plugins::ALL.len()],
    };

    #[test]
    fn about_shows_the_bundled_avatar_and_separate_profile_actions() {
        let cfg = Settings::default();
        let about = PAGES.iter().position(|p| *p == "About").unwrap();
        let rows = SESSION.rows(&cfg, about);
        assert!(rows.iter().any(|row| row.label.contains("fursonek")));
        for width in [205., 542.] {
            let rect = Rect::new(0., 0., width, 1000.);
            let mut v = View::new(width, rect.height, (-1., -1.), false);
            v.layer("About", rect);
            draw_rows(
                &mut v,
                rect,
                &cfg,
                &rows,
                0.,
                ("", &Draft::default()),
                &walls::Pictures::default(),
            );
            let portrait = v.layers[0]
                .items
                .iter()
                .find(|item| matches!(&item.paint, Paint::Photo { .. }))
                .unwrap()
                .rect;
            assert_eq!((portrait.width, portrait.height), (59., 87.));
            let bounds = |key: &str| v.hits.iter().find(|h| h.action == key).unwrap().rect;
            let github = bounds("author:github");
            let website = bounds("author:website");
            let twitter = bounds("author:twitter");
            assert!(portrait.y + portrait.height <= github.y);
            assert!(github.x + github.width <= website.x);
            assert!(website.x + website.width <= width);
            assert!(website.y + website.height <= twitter.y);
            assert!(twitter.x + twitter.width <= width);
            assert!(bounds("openReleases").y > twitter.y);
        }
    }

    #[test]
    fn update_controls_follow_the_verified_release_and_hide_in_preview() {
        let mut cfg = Settings::default();
        let about = PAGES.iter().position(|p| *p == "About").unwrap();
        assert_eq!(cfg.text("updatePolicy"), "Notify");
        assert!(cfg.enabled("updateAlerts"));
        cfg.set_text("updatePolicy", "Manual");
        assert_eq!(cfg.text("updatePolicy"), "Manual");
        for session in [
            SESSION,
            Session {
                desktop: false,
                startup: Startup::On,
                ..SESSION
            },
        ] {
            assert!(!session.rows(&cfg, about).iter().any(|r| matches!(
                r.key.as_str(),
                "checkUpdate" | "updatePolicy" | "updateAlerts" | "uninstall"
            )));
            let mut search = Search::default();
            search.update(&cfg, "uninstall", session);
            assert!(!search.rows.iter().any(|r| r.key == "uninstall"));
        }
        let version = glass_platform::updates::Version::parse("2.1.7").unwrap();
        for (update, action) in [
            (Update::Ready, "checkUpdate"),
            (Update::Pending(Request::Check), ""),
            (Update::Available(version), "stageUpdate"),
            (Update::Staged(version), "applyUpdate"),
            (Update::ReviewRequired(version), "reviewUpdate"),
            (Update::Error("Unavailable"), "checkUpdate"),
        ] {
            let session = Session {
                startup: Startup::On,
                update,
                ..SESSION
            };
            let rows = session.rows(&cfg, about);
            let releases = rows.iter().position(|r| r.key == "openReleases").unwrap();
            let uninstall = &rows[releases + 1];
            assert_eq!(uninstall.key, "uninstall");
            assert_eq!(uninstall.label, "Uninstall Glass");
            assert_eq!(uninstall.button(), "Review");
            for width in [230., 542.] {
                let rect = Rect::new(0., 0., width, 1800.);
                let mut view = View::new(width, rect.height, (-1., -1.), false);
                view.layer("About", rect);
                draw_rows(
                    &mut view,
                    rect,
                    &cfg,
                    &rows,
                    0.,
                    ("", &Draft::default()),
                    &walls::Pictures::default(),
                );
                let present = |key: &str| view.hits.iter().any(|hit| hit.action == key);
                assert_eq!(present("applyUpdate"), action == "applyUpdate");
                assert_eq!(present("reviewUpdate"), action == "reviewUpdate");
                assert_eq!(present("stageUpdate"), action == "stageUpdate");
                assert_eq!(present("checkUpdate"), !action.is_empty());
                assert!(present("set:updatePolicy:Notify"));
                assert!(present("set:updatePolicy:Manual"));
                assert!(present("set:updatePolicy:Install when idle"));
                assert!(present("toggle:updateAlerts"));
                assert!(present("uninstall"));
                assert!(!present("manageSetup") && !present("confirmRemoval"));
            }
        }
    }

    #[test]
    fn guided_setup_only_offers_authorisation_after_explicit_configuration() {
        let mut d = Desktop::new();
        d.cfg.toggle("manualClients");
        d.open_accounts(None);
        let home = accounts::rows(&d, SESSION);
        assert!(home.iter().any(|r| r.key == "accountDone"));
        assert!(
            !home
                .iter()
                .any(|r| r.kind == Kind::Text && r.key != "githubUser")
        );
        for (name, id, key, connect, link, remove) in [
            (
                "spotify",
                "0123456789abcdef0123456789abcdef",
                "spotifyApp",
                "accounts:library",
                "spotifyLink",
                "accounts:disconnect",
            ),
            (
                "discord",
                "123456789012345678",
                "discordApp",
                "discord:connect",
                "discordLink",
                "discord:unlink",
            ),
            (
                "gmail",
                "123456789012-example.apps.googleusercontent.com",
                "gmailApp",
                "gmail:connect",
                "gmailLink",
                "gmail:disconnect",
            ),
        ] {
            let service = Account::parse(name).unwrap();
            assert!(
                home.iter()
                    .any(|r| r.key == format!("setupAccount:{name}") && r.button() == "Set up")
            );
            d.open_accounts(Some(service));
            if name == "gmail" {
                let disabled = accounts::rows(&d, SESSION);
                assert!(!disabled.iter().any(|r| r.key == connect));
                assert!(disabled.iter().any(|r| r.key == "accountDone"));
                d.cfg.toggle("plugin.gmail");
            }
            let before = accounts::rows(&d, SESSION);
            let connect_state = |cfg: &Settings, session| {
                let mut search = Search::default();
                search.update(cfg, name, session);
                search
                    .rows
                    .iter()
                    .find(|row| row.key == connect)
                    .unwrap()
                    .unavailable
            };
            assert_eq!(
                connect_state(&d.cfg, SESSION),
                Some("Save the public app ID first")
            );
            assert_eq!(before.first().unwrap().button(), "Back");
            assert_eq!(before.last().unwrap().button(), "Done");
            assert!(before.iter().any(|r| r.key == key));
            assert!(
                before
                    .iter()
                    .any(|r| r.key == connect && r.unavailable.is_some())
            );
            assert!(before.iter().any(|r| r.key == format!("accounts:{name}")));
            assert!(!d.cfg.enabled(link));
            d.cfg.set_text(key, id);
            let configured = accounts::rows(&d, SESSION);
            assert!(connect_state(&d.cfg, SESSION).is_none());
            let waiting = Session {
                pending: crate::plugins::ALL
                    .map(|plugin| plugin.account.filter(|id| *id == service)),
                ..SESSION
            };
            let mut search = Search::default();
            for session in [SESSION, waiting, SESSION] {
                search.update(&d.cfg, name, session);
                let is_waiting = session.pending.contains(&Some(service));
                let details = accounts::rows(&d, session);
                for rows in [&search.rows, &details] {
                    assert_eq!(rows.iter().any(|row| row.key == connect), !is_waiting);
                    assert_eq!(
                        rows.iter().any(|row| row.key.ends_with(":cancel")),
                        is_waiting
                    );
                }
            }
            assert!(
                configured
                    .iter()
                    .any(|r| r.label == "1. Check your public app ID")
            );
            assert!(
                configured
                    .iter()
                    .any(|r| r.key == connect && r.unavailable.is_none())
            );
            let read_only = Session {
                writable: false,
                ..SESSION
            };
            assert_eq!(
                connect_state(&d.cfg, read_only),
                Some("Use installed Glass with writable settings")
            );
            assert!(
                accounts::rows(&d, read_only)
                    .iter()
                    .any(|r| r.key == connect && r.unavailable.is_some())
            );
            d.cfg.toggle(link);
            d.cfg.toggle(&format!("plugin.{name}"));
            let paused = accounts::rows(&d, SESSION);
            assert!(
                paused
                    .iter()
                    .any(|r| r.key == remove && r.unavailable.is_none())
            );
            assert!(!paused.iter().any(|r| r.key == key));
            assert!(
                paused
                    .iter()
                    .all(|r| r.kind != Kind::Action || !r.button().is_empty())
            );
        }
        assert_eq!(Account::parse("other"), None);
        assert!(!d.discord.pending() && !d.player.spotify.busy() && !d.gmail.busy());
    }

    #[test]
    fn startup_uses_windows_state_and_remove_requires_separate_review() {
        let cfg = Settings::default();
        let mut search = Search::default();
        search.update(&cfg, "startup", SESSION);
        assert!(!search.rows.iter().any(|r| r.key == "changeStartup"));
        for status in [
            Startup::On,
            Startup::Off,
            Startup::DisabledByUser,
            Startup::Policy(false),
            Startup::Policy(true),
            Startup::Pending,
            Startup::Unavailable,
        ] {
            let session = Session {
                startup: status,
                ..SESSION
            };
            search.update(&cfg, "startup", session);
            let mut view = View::new(390., 520., (-1., -1.), false);
            let viewport = Rect::new(0., 0., 205., 480.);
            view.collect_access = true;
            view.layer("panel:settings", viewport);
            draw_rows(
                &mut view,
                viewport,
                &cfg,
                &search.rows,
                0.,
                ("", &Draft::default()),
                &walls::Pictures::default(),
            );
            let has = |key| view.hits.iter().any(|hit| hit.action == key);
            assert!(!has("toggle:changeStartup"));
            assert_eq!(
                has("changeStartup"),
                matches!(status, Startup::On | Startup::Off)
            );
            assert_eq!(
                has("system:startup"),
                matches!(status, Startup::DisabledByUser | Startup::Unavailable)
            );
            if has("changeStartup") {
                assert_eq!(view.checked["changeStartup"], status == Startup::On);
            }
            for query in ["uninstall", "About updates uninstall"] {
                search.update(&cfg, query, session);
                assert_eq!(
                    search.rows.iter().filter(|r| r.key == "uninstall").count(),
                    1
                );
                assert!(!search.rows.iter().any(|r| r.key == "confirmRemoval"));
            }
        }
        let rows = removal_rows(false);
        assert_eq!(rows[2].button(), "Cancel");
        assert_eq!(rows[3].button(), "Open setup");
        assert_eq!(rows[4].button(), "Exit and open");
        let managed = removal_rows(true);
        assert!(managed[1].label.contains("GlassSetup.exe"));
        assert!(
            managed[1]
                .label
                .contains("can remove the Glass helper for Codex")
        );
        assert!(managed[1].label.contains("stays open"));
        assert!(!managed[3].label.contains("Exit"));
        assert_eq!(managed[3].button(), "Open setup");
        assert_eq!(managed[4].button(), "Exit Glass");
    }

    #[test]
    fn settings_pages_own_their_controls_and_link_to_real_destinations() {
        let mut cfg = Settings::default();
        cfg.toggle("manualClients");
        let (custom, _) = cfg
            .import_pill(crate::extensions::TEMPLATE.as_bytes())
            .unwrap();
        let page = |name| PAGES.iter().position(|p| *p == name).unwrap();
        let accounts = page("Accounts");
        let weather = page("Weather");
        let pills = page("Pills");
        for desktop in [false, true] {
            let session = Session {
                desktop,
                tray: true,
                ..SESSION
            };
            let mut rows = Vec::new();
            for (i, &name) in PAGES.iter().enumerate() {
                assert_eq!(page(name), i);
                let group = session.rows(&cfg, i);
                for key in [
                    "discordApp",
                    "spotifyApp",
                    "githubUser",
                    "accounts:discord",
                    "accounts:spotify",
                ] {
                    assert_eq!(
                        group.iter().any(|r| r.key == key),
                        i == accounts,
                        "{name} {key}"
                    );
                }
                for key in ["themeCity", "temp", "widget:weather"] {
                    assert_eq!(
                        group.iter().any(|r| r.key == key),
                        i == weather,
                        "{name} {key}"
                    );
                }
                assert_eq!(group.iter().any(|r| r.key == "importPill"), i == pills);
                if i == pills {
                    for (id, _) in crate::settings::ISLANDS.into_iter().chain([(custom, "")]) {
                        assert!(
                            group.iter().any(|r| r.key == format!("configurePill:{id}")),
                            "{id}"
                        );
                        rows.extend(cfg.pill_rows(id));
                    }
                }
                rows.extend(group);
            }
            for row in rows.iter().filter(|r| r.kind == Kind::Action) {
                assert!(!row.button().is_empty(), "Missing button for {row:?}");
                if let Some(name) = row.key.strip_prefix("settings:") {
                    assert!(PAGES.contains(&name), "{name}");
                }
            }
        }
        let mut search = Search::default();
        for query in ["network speeds color", "network speeds colour"] {
            search.update(&cfg, query, SESSION);
            assert!(
                search
                    .rows
                    .iter()
                    .any(|r| r.key == format!("pillColor.{custom}"))
            );
        }
        search.update(&cfg, "network speeds", SESSION);
        assert!(
            search
                .rows
                .iter()
                .all(|r| !r.key.starts_with("removePill:"))
        );
    }

    #[test]
    fn display_settings_share_visible_names_with_search_and_accessibility() {
        use glass_platform::{Display, Monitor};
        let mut d = Desktop::new();
        d.cfg = Settings::default();
        d.cfg.set_text("position", "Left");
        d.cfg.set_monitors(
            (1..=2)
                .map(|id| Monitor {
                    display: Display {
                        id,
                        primary: id == 1,
                    },
                    name: format!("Panel {id}"),
                    key: format!("{id:032x}"),
                    width: 1920,
                    height: 1080,
                })
                .collect(),
        );
        let key = format!("{:032x}", 2);
        let mut search = Search::default();
        for (query, field) in [
            ("Panel 2 bar and menu size", format!("screen.{key}.scale")),
            (
                "Panel 2 taskbar on this display",
                format!("screen.{key}.bar"),
            ),
            ("Panel 2 display theme Mac", format!("screen.{key}.theme")),
            (
                "Panel 2 screen edge Right",
                format!("screen.{key}.position"),
            ),
            ("Panel 2 hide the taskbar", format!("screen.{key}.hide")),
            ("Panel 2 alignment top", format!("screen.{key}.align")),
            (
                "Panel 2 pills on this display",
                format!("displayPill.{key}.apps"),
            ),
        ] {
            search.update(&d.cfg, query, SESSION);
            assert!(search.rows.iter().any(|row| row.key == field), "{query}");
            assert!(
                !search
                    .rows
                    .iter()
                    .any(|row| row.key.starts_with("resetDisplay:"))
            );
        }
        d.open("settings");
        d.page = PAGES.iter().position(|page| *page == "Displays").unwrap();
        d.selected_display = Some(key.clone());
        let area = Rect::new(0., 0., 980., 980.);
        let mut view = View::new(area.width, area.height, (-1., -1.), false);
        view.collect_access = true;
        view.layer("settings", area);
        draw_session(&mut d, &mut view, area, SESSION);
        d.describe_controls(&mut view);
        for (action, name) in [
            (
                format!("range:75:130:screen.{key}.scale"),
                "Bar and menu size",
            ),
            (format!("set:screen.{key}.align:Left"), "Alignment · Top"),
            (
                format!("set:screen.{key}.align:Right"),
                "Alignment · Bottom",
            ),
        ] {
            let item = view
                .accessible
                .iter()
                .find(|item| item.hit.action == action)
                .unwrap();
            assert_eq!(item.name, name);
        }
        d.open_accounts(Some(Account::Gmail));
        let mut view = View::new(area.width, area.height, (-1., -1.), false);
        view.collect_access = true;
        view.layer("settings", area);
        draw_session(&mut d, &mut view, area, SESSION);
        d.describe_controls(&mut view);
        assert!(view.accessible.iter().any(|item| item.hit.action == "toggle:plugin.gmail" && item.name == "Enable Gmail"));
    }

    #[test]
    fn settings_search_matches_page_section_choice_action_hint_and_live_rows() {
        let cfg = Settings::default();
        let mut search = Search::default();
        for (query, key) in [
            ("Spotify setup", "setupAccount:spotify"),
            ("Gmail setup", "setupAccount:gmail"),
            ("Discord setup", "setupAccount:discord"),
            ("gEnErAl monday", "monday"),
            ("motion Snappy", "speed"),
            ("shortcuts Alt+Tab", "altKey"),
            ("zero fits", "pillWidth"),
            ("choose modules", "gaming"),
            ("desktop widgets calendar", "opacity:calendar"),
            ("ChatGPT", "island:chatgpt"),
            ("chatgpt secondary", "display.chatgpt"),
            ("About GitHub deklol", "author:github"),
            ("About dek.cx", "author:website"),
            ("About Twitter", "author:twitter"),
            ("listening is off", "alertsOff"),
        ] {
            search.update(&cfg, query, SESSION);
            assert!(search.rows.iter().any(|row| row.key == key), "{query}");
            assert_eq!(search.rows[0].kind, Kind::Heading);
        }
        search.update(
            &cfg,
            "listening is off",
            Session {
                alerts: Status::Listening,
                ..SESSION
            },
        );
        assert!(search.rows.is_empty());
        search.update(&cfg, "Exit Glass", SESSION);
        assert_eq!(
            search.rows.iter().filter(|row| row.key == "quit").count(),
            1
        );
        search.update(&cfg, "capture border", SESSION);
        assert!(search.rows.iter().any(|row| row.kind == Kind::Note));
    }

    #[test]
    fn search_keeps_real_actions_and_separate_clear_close_and_editor_targets() {
        let cfg = Settings::default();
        let mut search = Search::default();
        for (query, action) in [
            ("chatgpt", "toggle:island:chatgpt"),
            ("chatgpt", "set:display.chatgpt:Secondary"),
            ("opacity chatgpt", "range:0:100:opacity:chatgpt"),
            ("Browse", "customWall"),
            ("Bloom", "set:wallpaper:Bloom"),
            ("Town", "edit:themeCity"),
            ("Exit Glass", "quit"),
        ] {
            let preview = matches!(action, "customWall" | "set:wallpaper:Bloom");
            if preview {
                search.update(&cfg, query, SESSION);
                assert!(search.rows.iter().all(|row| !wallpaper(row)));
            }
            search.update(
                &cfg,
                query,
                Session {
                    desktop: !preview,
                    ..SESSION
                },
            );
            let mut v = View::new(390., 520., (-1., -1.), false);
            v.collect_access = true;
            let r = Rect::new(0., 0., 205., 5000.);
            v.layer("panel:settings", r);
            header(&mut v, r.at(0., 0., r.width, 40.), "Results", query);
            draw_rows(
                &mut v,
                r.at(0., 48., r.width, 4900.),
                &cfg,
                &search.rows,
                0.,
                ("", &Draft::default()),
                &walls::Pictures::default(),
            );
            let bounds = |key: &str| v.hits.iter().find(|h| h.action == key).unwrap().rect;
            assert!(bounds("query").x + bounds("query").width <= bounds("clear").x);
            assert!(bounds("clear").x + bounds("clear").width <= bounds("close").x);
            assert_eq!(v.labels["clear"], "Clear settings search");
            assert!(v.hits.iter().any(|h| h.action == action), "{action}");
        }
    }

    #[test]
    fn desktop_settings_offer_one_real_exit_instead_of_preview_actions() {
        let cfg = Settings::default();
        for page in [0, PAGES.len() - 1] {
            let mut rows = cfg.rows(page);
            desktop_rows(&mut rows);
            let mut exits = rows.iter().filter(|row| row.key == "quit");
            assert_eq!(exits.next().unwrap().button(), "Quit");
            assert!(exits.next().is_none());
            assert!(
                !rows
                    .iter()
                    .any(|row| matches!(row.key.as_str(), "suspend" | "showTools"))
            );
            if page == 0 {
                assert!(
                    rows.iter()
                        .any(|row| row.key == "game" && row.kind == Kind::Toggle)
                );
            }
        }
    }

    #[test]
    fn tab_reveals_clipped_settings_without_resetting_visible_rows() {
        let row = |y| Rect::new(150., y, 110., 32.);
        assert_eq!(reveal_control(row(260.), 250., 0., 400.), 58.);
        assert_eq!(reveal_control(row(260.), 250., 100., 400.), 100.);
        assert_eq!(reveal_control(row(70.), 250., 100., 400.), 8.);
        assert_eq!(reveal_control(row(900.), 250., 100., 400.), 400.);
    }

    #[test]
    fn storage_and_motion_notices_report_the_current_session() {
        let cfg = Settings::default();
        for writable in [true, false] {
            for reduced in [true, false] {
                let mut rows = cfg.rows(PAGES.iter().position(|page| *page == "Privacy").unwrap());
                session_status(&mut rows, writable, reduced);
                let storage = rows.iter().find(|row| row.key == "storage").unwrap();
                assert_eq!(storage.label.ends_with("This session"), !writable);
                assert_eq!(storage.label.ends_with("Local settings file"), writable);
                let mut rows = cfg.rows(1);
                session_status(&mut rows, writable, reduced);
                assert_eq!(rows.iter().any(|r| r.key == "reducedMotion"), reduced);
                assert!(cfg.enabled("animate"));
            }
        }
    }

    #[test]
    fn settings_expose_separate_colour_and_exit_actions_and_named_resets() {
        let cfg = Settings::default();
        let area = Rect::new(0., 0., 205., 5000.);
        let mut v = View::new(390., 520., (0., 0.), false);
        v.collect_access = true;
        for page in [1, 2, PAGES.len() - 1] {
            v.layer(PAGES[page], area);
            draw_rows(
                &mut v,
                area,
                &cfg,
                &cfg.rows(page),
                0.,
                ("", &Draft::default()),
                &walls::Pictures::default(),
            );
        }
        let bounds = |key: &str| v.hits.iter().find(|h| h.action == key).unwrap().rect;
        let pick = bounds("pickColor");
        assert!(pick.x + pick.width <= bounds("edit:accent").x);
        assert!(bounds("suspend").y < bounds("quit").y);
        assert_eq!(
            v.labels["resetOpacity:apps"],
            "Use theme opacity for App launcher"
        );
        assert_eq!(
            v.labels["resetOpacity:paper"],
            "Restore default opacity for News"
        );
        let mut rows = cfg.rows(PAGES.iter().position(|page| *page == "Privacy").unwrap());
        session_status(&mut rows, false, false);
        let disclosure = rows.iter().find(|row| row.kind == Kind::Note).unwrap();
        let line = Line::new(&cfg, disclosure, None, area.width, true);
        assert!(line.labels().len() > 1);
        assert_eq!(line.labels().join(" "), disclosure.label);
        assert!(line.height >= line.labels().len() as f32 * 18.);
    }

    #[test]
    fn unavailable_controls_keep_labels_but_register_no_input_targets() {
        let mut cfg = Settings::default();
        cfg.toggle("manualClients");
        for width in [205., 619.] {
            let viewport = Rect::new(0., 0., width, 5000.);
            let mut view = View::new(width, viewport.height, (-1., -1.), false);
            for (page, title) in PAGES.iter().enumerate() {
                view.layer(*title, viewport);
                draw_rows(
                    &mut view,
                    viewport,
                    &cfg,
                    &cfg.rows(page),
                    0.,
                    ("", &Draft::default()),
                    &walls::Pictures::default(),
                );
            }
            let visible = |label: &str| {
                view.layers
                    .iter()
                    .flat_map(|layer| &layer.items)
                    .any(|item| matches!(&item.paint, Paint::Text { value, .. } if value == label))
            };
            assert!(view.hits.iter().any(|hit| hit.action == "range:0:54:blur"));
            assert!(visible("Codex usage"));
            assert!(visible("Forecast location"));
            assert!(!visible("Example data only · Offline"));
            assert!(!visible("68% left"));
            {
                let key = "clearWindows";
                let row = (0..PAGES.len())
                    .flat_map(|i| cfg.rows(i))
                    .find(|r| r.key == key)
                    .unwrap();
                assert!(visible(&row.label), "{key}");
                assert!(visible(row.unavailable.unwrap()), "{key}");
                assert!(
                    !view
                        .hits
                        .iter()
                        .any(|hit| hit.action.split(':').any(|part| part == key)),
                    "{key}"
                );
            }
            for action in [
                "widget:ai",
                "widget:github",
                "widget:weather",
                "edit:githubUser",
                "edit:discordApp",
                "edit:spotifyApp",
                "accounts:discord",
                "accounts:spotify",
                "accounts:library",
                "toggle:floating",
                "toggle:reserve",
                "set:aiNumber:Used",
                "set:aiDetail:Text",
                "edit:themeCity",
                "set:temp:°F",
                "toggle:both",
                "set:role:Second screen",
                "set:screenMode:Only its own",
            ] {
                assert!(view.hits.iter().any(|hit| hit.action == action), "{action}");
            }
        }
    }

    #[test]
    fn sidebar_handles_compact_limits_and_links_to_the_last_page() {
        assert_eq!(sidebar(680.), 124.);
        assert_eq!(sidebar(681.), 216.);
        assert_eq!(nav_limit(620.), 0.);
        let height = 330.;
        let last = PAGES.len() - 1;
        let scroll = reveal_page(last, height, 0.);
        assert_eq!(scroll, nav_limit(height));
        assert_eq!(reveal_page(0, height, scroll), 0.);
        assert_eq!(reveal_page(last - 1, height, scroll), scroll);
        let mut v = View::new(390., 520., (0., 0.), false);
        let r = Rect::new(8., 10., 374., height);
        v.layer("panel:settings", r);
        navigation(&mut v, r, last, scroll, "Windows");
        assert!(v.hits.iter().any(|h| h.action == format!("page:{last}")));
        assert!(!v.hits.iter().any(|h| h.action == "page:0"));
        for h in &v.hits {
            assert!(h.rect.x + h.rect.width <= r.x + sidebar(v.width));
            assert!(h.rect.y >= r.y + 14.);
            assert!(h.rect.y + h.rect.height <= r.y + height - 14.);
        }
    }

    #[test]
    fn start_picker_keeps_every_mark_clickable_at_both_widths() {
        let cfg = Settings::default();
        let page = PAGES.iter().position(|name| *name == "Bar").unwrap();
        for width in [205., 320., 590.] {
            let r = Rect::new(0., 0., width, 5000.);
            let mut v = View::new(width, r.height, (0., 0.), false);
            v.layer("settings", r);
            draw_rows(
                &mut v,
                r,
                &cfg,
                &cfg.rows(page),
                0.,
                ("", &Draft::default()),
                &walls::Pictures::default(),
            );
            let marks: Vec<_> = v
                .hits
                .iter()
                .filter(|h| h.action.starts_with("set:startIcon:"))
                .collect();
            assert_eq!(marks.len(), 25);
            let columns = if width == 590. { 10 } else { 5 };
            assert!(marks[..5].iter().all(|hit| hit.rect.y == marks[0].rect.y));
            for row in marks[5..].chunks_exact(columns) {
                assert!(row.iter().all(|hit| hit.rect.y == row[0].rect.y));
                assert_eq!(row[0].rect.x, marks[0].rect.x);
            }
            for (i, hit) in marks.iter().enumerate() {
                let a = hit.rect;
                assert!(a.x >= 0. && a.x + a.width <= width && a.width >= 28.);
                for other in &marks[..i] {
                    let overlap = a.intersection(other.rect);
                    assert!(overlap.width <= 0. || overlap.height <= 0.);
                }
            }
        }
    }

    #[test]
    fn brand_uses_the_same_windows_or_four_dots_mark_as_start() {
        let mut v = View::new(1200., 880., (0., 0.), false);
        let r = Rect::new(0., 0., 880., 620.);
        v.layer("windows", r);
        navigation(&mut v, r, 0, 0., "Windows");
        let glyph = &v.layers[0].items[1];
        assert!(matches!(glyph.paint, Paint::WindowsMark));
        assert_eq!(glyph.rect.width, 19.);
        assert_eq!(v.hits.len(), PAGES.len());
        v.layer("dots", r);
        mark(&mut v, Rect::new(12., 15., 19., 19.), "Four dots");
        assert_eq!(v.layers[1].items.len(), 4);
    }

    #[test]
    fn compact_ranges_use_the_row_and_protect_the_units_and_reset_button() {
        let mut cfg = Settings::default();
        let viewport = Rect::new(12., 8., 205., 5000.);
        let mut v = View::new(390., 520., (0., 0.), false);
        v.layer("settings", viewport);
        draw_rows(
            &mut v,
            viewport,
            &cfg,
            &cfg.rows(2),
            0.,
            ("", &Draft::default()),
            &walls::Pictures::default(),
        );
        let range = v
            .hits
            .iter()
            .find(|h| h.action == "range:0:100:opacity:memory")
            .unwrap();
        let reset = v
            .hits
            .iter()
            .find(|h| h.action == "resetOpacity:memory")
            .unwrap();
        assert_eq!(range.rect.x, viewport.x + 9.);
        assert!(range.rect.width >= 80.);
        assert!(range.rect.x + range.rect.width + 54. < reset.rect.x);
        cfg.toggle("unifiedOpacity");
        v.hits.clear();
        draw_rows(
            &mut v,
            viewport,
            &cfg,
            &cfg.rows(2),
            0.,
            ("", &Draft::default()),
            &walls::Pictures::default(),
        );
        assert!(
            v.hits
                .iter()
                .any(|h| h.action == "range:0:100:sharedOpacity")
        );
        assert!(
            !v.hits
                .iter()
                .any(|h| h.action.contains("opacity:") || h.action.starts_with("resetOpacity:"))
        );
        assert_eq!(range_label("pillWidth", 0), "Auto");
        assert_eq!(range_label("seconds", 6), "6 sec");
        assert_eq!(range_label("scrollSpeed", 24), "24 px/s");
        assert_eq!(range_label("zoom", 130), "130%");
    }

    #[test]
    fn theme_picker_aligns_rows_at_form_breakpoints() {
        let cfg = Settings::default();
        let page = PAGES.iter().position(|p| *p == "Appearance").unwrap();
        let row = cfg
            .rows(page)
            .into_iter()
            .find(|r| r.key == "theme")
            .unwrap();
        for width in [205., 320., 459., 460., 542., 584., 612., 680., 681.] {
            let line = Line::new(&cfg, &row, None, width, width < 460.);
            assert!(line.stacked);
            assert_eq!(line.options.len(), 12);
            let columns = line.options.iter().take_while(|r| r.y == 0.).count();
            if width >= 584. {
                assert_eq!(columns, 4);
            }
            assert!(line.options.len().is_multiple_of(columns));
            for (index, r) in line.options.iter().enumerate() {
                assert_eq!(r.x, line.options[index % columns].x);
                assert!(
                    r.x + r.width <= line.controls.width && r.y + r.height <= line.controls.height
                );
                assert!((r.width - line.options[0].width).abs() <= 1.);
                for other in &line.options[..index] {
                    let overlap = r.intersection(*other);
                    assert!(overlap.width <= 0. || overlap.height <= 0.);
                }
            }
        }
    }

    #[test]
    #[ignore = "render native theme controls offscreen"]
    fn trial_theme_picker_in_light_and_dark() {
        let mut v = View::new(1200., 208., (-1., -1.), false);
        let panel = Rect::new(0., 0., v.width, v.height);
        v.layer("settings", panel);
        let page = PAGES.iter().position(|p| *p == "Appearance").unwrap();
        for (x, theme) in [(0., "Dark"), (600., "Light")] {
            let mut cfg = Settings::default();
            cfg.set_text("theme", theme);
            colours::apply(&cfg, &mut v);
            v.rect(panel.at(x, 0., 600., 208.), 0., v.base, 1.);
            let row = cfg
                .rows(page)
                .into_iter()
                .find(|r| r.key == "theme")
                .unwrap();
            let n = v.hits.len();
            let limit = draw_rows(
                &mut v,
                panel.at(x + 8., 10., 584., 190.),
                &cfg,
                &[row],
                0.,
                ("", &Draft::default()),
                &walls::Pictures::default(),
            );
            assert_eq!(limit, 0.);
            assert_eq!(v.hits.len() - n, 12);
        }
        let pixels = glass_platform::render_fixture(&v.layers[0].items, 1200, 208).unwrap();
        if let Some(path) = std::env::var_os("GLASS_THEME_FIXTURES") {
            std::fs::write(
                std::path::Path::new(&path).join("theme-picker.bgra"),
                pixels,
            )
            .unwrap();
        }
    }

    #[test]
    fn long_segment_labels_wrap_without_losing_targets_or_overlapping_neighbours() {
        let viewport = Rect::new(10., 12., 205., 5000.);
        let mut v = View::new(390., 520., (0., 0.), false);
        v.layer("settings", viewport);
        draw_rows(
            &mut v,
            viewport,
            &Settings::default(),
            &Settings::default().rows(3),
            0.,
            ("", &Draft::default()),
            &walls::Pictures::default(),
        );
        let choices = v
            .hits
            .iter()
            .filter(|h| h.action.starts_with("set:hide:"))
            .collect::<Vec<_>>();
        assert_eq!(choices.len(), 3);
        assert!(choices[0].rect.y < choices[2].rect.y);
        for h in &v.hits {
            assert!(h.rect.x >= viewport.x);
            assert!(h.rect.x + h.rect.width <= viewport.x + viewport.width);
        }
        let presets = v
            .hits
            .iter()
            .filter(|h| h.action.starts_with("preset:"))
            .collect::<Vec<_>>();
        assert_eq!(presets.len(), 2);
        assert_eq!(presets[0].rect.y, presets[1].rect.y);
        assert!(presets[0].rect.x + presets[0].rect.width < presets[1].rect.x);
    }

    #[test]
    fn appearance_shows_one_wallpaper_grid_after_the_motion_controls() {
        let cfg = Settings::default();
        let area = Rect::new(18., 40., 340., 5000.);
        let mut v = View::new(390., 520., (-1., -1.), false);
        v.layer("settings", area);
        draw_rows(
            &mut v,
            area,
            &cfg,
            &cfg.rows(1),
            0.,
            ("", &Draft::default()),
            &walls::Pictures::default(),
        );
        let replay = v.hits.iter().find(|h| h.action == "reveal").unwrap();
        let presets = v
            .hits
            .iter()
            .filter(|h| h.action.starts_with("set:wallpaper:"))
            .collect::<Vec<_>>();
        assert_eq!(presets.len(), crate::settings::WALLPAPERS.len());
        assert_eq!(
            v.hits.iter().filter(|h| h.action == "customWall").count(),
            1
        );
        assert!(presets[0].rect.y > replay.rect.y + replay.rect.height);
        assert_eq!(presets[0].rect.y, presets[2].rect.y);
        assert!(presets[3].rect.y > presets[0].rect.y);
    }

    #[test]
    fn content_clamps_stale_scroll_before_drawing_changed_rows() {
        let cfg = Settings::default();
        let area = Rect::new(16., 60., 340., 180.);
        let mut v = View::new(390., 520., (0., 0.), false);
        v.layer("settings", area);
        let limit = draw_rows(
            &mut v,
            area,
            &cfg,
            &cfg.rows(0),
            10000.,
            ("", &Draft::default()),
            &walls::Pictures::default(),
        );
        assert!(limit > 0.);
        assert!(v.hits.iter().any(|h| h.action == "reset"));
        assert!(!v.hits.iter().any(|h| h.action == "edit:name"));
        for h in &v.hits {
            assert!(h.rect.y >= area.y && h.rect.y + h.rect.height <= area.y + area.height);
        }
    }
}
