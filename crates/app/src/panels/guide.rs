//! Shortcuts and actions for the desktop and the separate windowed trial.
use crate::{desktop::Desktop, settings::Settings};
use glass_ui::view::{Rect, View, wrap};

const ACTIONS: &[(&str, char, &str)] = &[
    ("desktop", '\u{e7f4}', "Toggle desktop overlay"),
    ("start", '\u{e8a9}', "Start and search"),
    ("switch", '\u{e7c4}', "Switch windows"),
    ("home", '\u{e80f}', "Home panel"),
    ("quick", '\u{e767}', "Quick settings"),
    ("accounts:spotify", '\u{e8d6}', "Spotify setup guide"),
    ("accounts:discord", '\u{e720}', "Discord setup guide"),
    ("accounts:gmail", '\u{e715}', "Gmail setup guide"),
    ("accounts:codex", '\u{e756}', "Codex setup guide"),
    ("clips", '\u{e77f}', "Stash"),
    ("settings:Bar", '\u{e713}', "Customise the bar"),
    ("settings:Pills", '\u{e8a9}', "Customise pills"),
    ("system:snip", '\u{e91b}', "Take a screenshot"),
    ("reveal", '\u{e72c}', "Replay the edge reveal"),
    ("history", '\u{e77f}', "Clipboard and ShareX"),
    ("wd:edit", '\u{e70f}', "Edit desktop widgets"),
    ("suspend", '\u{e769}', "Pause preview"),
];

const INTRO: &str = "Hold a widget for half a second. Drag it to move it, pull the bottom-right corner to resize it or use − to remove it. Right-click to customise. Use + on the dock to add an app.";
const NOTES: &[&str] = &[
    "Use the pencil in Quick Settings to swap shortcuts. In Home, the timer icon switches to a stopwatch. In Start, type timer 1h 30 or timer 45m.",
    "Save or review a layout under Settings → General. The file carries your look and shortcuts. Connections, pins and personal files stay on this PC.",
    "Drag Start to move the launcher. Drag pinned apps or meters to reorder them. Hover over a running app for a preview. Drag its thumbnail to move the actual window.",
    "In Settings, open Pills to choose displays, change a pill’s tint and opacity or import a custom pill. Backgrounds lets you override opacity for all pills and widgets. Appearance has palettes and effect colours.",
    "The meters use readings from this PC. The installed Start menu asks for confirmation before sending a power request to Windows. Save your work first.",
    "Use Settings → Plugins to turn services on or off. Enable Gmail there, then open Accounts to connect. Choose App icon or Artwork and playback progress in Pills → Now Playing.",
    "Connect Spotify or Discord in Settings → Accounts. In Now Playing, choose Spotify and select a playlist to find songs. Enable playback requires Premium. Hover over the speaker for volume. Choose local audio in Settings → Home panel.",
    "News accepts local files and public feeds. Loading or refreshing a web source contacts its provider. The relay shares the address and metadata visits article pages only when you opt in. Stash stays in memory. Paste requires a keypress.",
    "Enter your town under Weather and your GitHub username under Accounts. Refresh either panel to fetch updates. Codex usage comes from this PC when available. Windows alerts require installed Glass and permission for this session. Only app names appear.",
    "Open Settings → About to check, download or schedule trusted updates. Private builds use GitHub CLI. Install when idle can restart Glass after five minutes without input. Use Glass Setup to update if you enabled administrator window closing.",
    "Hold Alt and tap Tab to switch windows. Shift reverses, Esc cancels and releasing Alt selects. Turn off Alt + Tab in Shortcuts or exit Glass to return it to Windows. Ctrl + Alt + Shift + G leaves desktop mode.",
];

fn hint(action: &str, cfg: &Settings) -> &'static str {
    let (key, shortcut) = match action {
        "start" => ("startKey", "Ctrl + /"),
        "switch" => ("altKey", "Alt + Tab"),
        "quick" => ("quickKey", "Ctrl + ."),
        "clips" => ("clipsKey", "Ctrl + Shift + Y"),
        "home" if cfg.text("clockClick") == "Home" => return "Click the clock",
        "home" => return "Open Home",
        "settings:Bar" => return "Settings → Bar",
        "settings:Pills" => return "Settings → Pills",
        _ => return "",
    };
    if cfg.enabled(key) {
        shortcut
    } else {
        "Shortcut off"
    }
}

fn option(v: &mut View, row: Rect, action: &str, glyph: char, label: &str, hint: &str) {
    let face = v.button_face(row, action, false);
    let icon = face.at(11., (face.height - 16.) * 0.5, 16., 16.);
    if action == "start" {
        v.windows_mark(icon);
    } else if action == "accounts:gmail" {
        super::gmail::logo(v, face.at(8., (face.height - 22.) * 0.5, 22., 22.), 3.);
    } else {
        v.icon(icon, glyph, 16., v.accent_text());
    }
    let narrow = row.height > 38.;
    let note = if hint.is_empty() || narrow { 0. } else { 144. };
    let (top, height) = if narrow { (3., 23.) } else { (0., face.height) };
    v.text(
        face.at(38., top, face.width - note - 46., height),
        label,
        13.,
        v.ink,
        false,
    );
    if !hint.is_empty() {
        let bounds = if narrow {
            face.at(38., 24., face.width - 46., 20.)
        } else {
            face.at(face.width - note, 0., note - 6., face.height)
        };
        v.text(bounds, hint, 12., v.dim, false);
    }
    v.button_hit(row, action, 10.);
}

pub(super) fn draw(d: &mut Desktop, v: &mut View, r: Rect) {
    if let Some(guide) = &d.account_guide {
        d.max_scroll = guide.draw(d, v, r);
        d.scroll = d.scroll.clamp(0., d.max_scroll);
        return;
    }
    d.max_scroll = guide(
        v,
        r,
        &d.cfg,
        &mut d.scroll,
        glass_platform::guardian::supervised_desktop(),
    );
}

fn guide(v: &mut View, r: Rect, cfg: &Settings, scroll: &mut f32, desktop: bool) -> f32 {
    let actions = ACTIONS
        .iter()
        .filter(|(cmd, _, _)| !desktop || !matches!(*cmd, "desktop" | "suspend" | "reveal"));
    let width = (r.width - 40.).max(1.);
    let prose = |text: &str| wrap(text, (width - 16.).max(1.), 13.);
    let intro = prose(INTRO);
    let notes: Vec<_> = NOTES.iter().map(|text| prose(text)).collect();
    let row_height = |action: &str| {
        if width < 340. && !hint(action, cfg).is_empty() {
            48.
        } else {
            38.
        }
    };
    let paragraph_height = |lines: usize| lines as f32 * 20. + 10.;
    let content = 66.
        + paragraph_height(intro.len())
        + actions
            .clone()
            .map(|(cmd, _, _)| row_height(cmd))
            .sum::<f32>()
        + 10.
        + notes
            .iter()
            .map(|lines| paragraph_height(lines.len()))
            .sum::<f32>()
        + 12.;
    let limit = (content - r.height).max(0.);
    *scroll = (*scroll).clamp(0., limit);
    let outer = v.current_clip();
    v.clip(Some(outer.map_or(r, |clip| r.intersection(clip))));
    let page = r.at(18., -*scroll, width, content);
    v.text(
        page.at(0., 15., width - 40., 40.),
        "Glass",
        19.,
        v.ink,
        true,
    );
    v.tool(page.at(width - 32., 19., 32., 32.), '\u{e711}', "close");
    let paragraph = |v: &mut View, y: &mut f32, lines: Vec<String>| {
        for line in lines {
            let row = page.at(8., *y, width - 16., 20.);
            if row.intersection(r).height > 0. {
                v.text(row, line, 13., v.dim, false);
            }
            *y += 20.;
        }
        *y += 10.;
    };
    let mut y = 66.;
    paragraph(v, &mut y, intro);
    for &(action, glyph, label) in actions {
        let row = page.at(0., y, width, row_height(action));
        if row.intersection(r).height > 0. {
            option(v, row, action, glyph, label, hint(action, cfg));
        }
        y += row.height;
    }
    y += 10.;
    for lines in notes {
        paragraph(v, &mut y, lines);
    }
    if limit > 0. {
        let rail = (r.height - 42.).max(0.);
        let thumb = (rail * r.height / content).max(24.).min(rail);
        v.rect(
            r.at(
                r.width - 9.,
                21. + *scroll / limit * (rail - thumb),
                3.,
                thumb,
            ),
            1.5,
            v.dim,
            0.45,
        );
    }
    v.clip(outer);
    limit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_shortcuts_leave_the_matching_action_available() {
        let mut settings = Settings::default();
        assert_eq!(hint("switch", &settings), "Alt + Tab");
        settings.toggle("altKey");
        assert_eq!(hint("switch", &settings), "Shortcut off");
        let panel = Rect::new(0., 0., 544., 468.);
        let mut v = View::new(panel.width, panel.height, (0., 0.), false);
        v.layer("guide", panel);
        let mut scroll = 0.;
        guide(&mut v, panel, &settings, &mut scroll, false);
        assert!(v.hits.iter().any(|hit| hit.action == "switch"));
    }

    #[test]
    fn every_action_can_be_reached_on_a_short_viewport() {
        let settings = Settings::default();
        let panel = Rect::new(10., 10., 320., 200.);
        let mut v = View::new(340., 220., (0., 0.), false);
        v.layer("guide", panel);
        let mut scroll = 0.;
        loop {
            let limit = guide(&mut v, panel, &settings, &mut scroll, false);
            if scroll >= limit {
                break;
            }
            scroll += 100.;
        }
        for &(cmd, _, _) in ACTIONS {
            assert!(v.hits.iter().any(|hit| hit.action == cmd));
        }
        assert!(
            v.hits
                .iter()
                .all(|h| h.rect.y >= panel.y && h.rect.y + h.rect.height <= panel.y + panel.height)
        );
        assert!(v.current_clip().is_none());
    }

    #[test]
    fn installed_guide_keeps_account_help_and_omits_trial_controls() {
        let panel = Rect::new(0., 0., 544., 1400.);
        let mut v = View::new(panel.width, panel.height, (0., 0.), false);
        v.layer("guide", panel);
        guide(&mut v, panel, &Settings::default(), &mut 0., true);
        let shows = |action| v.hits.iter().any(|hit| hit.action == action);
        assert!(shows("accounts:spotify") && shows("accounts:discord") && shows("accounts:gmail"));
        assert!(shows("accounts:codex"));
        assert!(shows("settings:Pills") && shows("settings:Bar"));
        assert!(!shows("desktop") && !shows("suspend") && !shows("reveal"));
    }
}
