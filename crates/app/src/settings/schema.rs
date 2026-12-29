//! Sidebar order, control labels and defaults from the approved preview.
use super::{Kind, Row, Settings};
use Control::*;

pub const PAGES: [&str; 12] = [
    "General",
    "Appearance",
    "Backgrounds",
    "Bar",
    "Home panel",
    "Start and search",
    "Notifications",
    "Shortcuts",
    "AI limits",
    "Weather and accounts",
    "Privacy",
    "About",
];

pub(crate) const ISLANDS: [(&str, &str); 16] = [
    ("memory", "Memory"),
    ("cpu", "Processor"),
    ("disk", "Disks"),
    ("network", "Network"),
    ("apps", "App launcher"),
    ("pill", "Media and alerts"),
    ("status", "Clock and status"),
    ("tray", "Tray icons"),
    ("ai", "AI limits"),
    ("github", "GitHub"),
    ("screen", "Screen time"),
    ("wallpaper", "Wallpaper"),
    ("weather", "Weather"),
    ("hardware", "Hardware monitor"),
    ("chatgpt", "ChatGPT"),
    ("discord", "Discord voice"),
];
pub(crate) const WIDGETS: [(&str, &str, i32); 4] = [
    ("clock", "Time and date", 62),
    ("calendar", "Calendar", 66),
    ("quick", "Quick access", 58),
    ("paper", "News", 76),
];
pub const WALLPAPERS: &[&str] = &["Ronda", "Dawn", "Glow", "Bloom"];
const PILL_DISPLAYS: &[&str] = &["All", "Primary", "Secondary", "None"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Control {
    Heading,
    Note,
    Toggle(bool),
    Range(i32, i32, i32),
    Choice(&'static [&'static str], usize),
    Text(&'static str),
    Action(&'static str),
    Pills,
    Widgets,
    Islands,
    Displays,
}

type Field = (&'static str, &'static str, Control);
const FORMS: [&[Field]; PAGES.len()] = [
    &[
        ("", "Basics", Heading),
        ("name", "What to call you", Text("")),
        ("scale", "Interface size", Range(75, 130, 100)),
        ("clock", "Clock", Choice(&["12 h", "24 h"], 0)),
        ("monday", "Week starts on Monday", Toggle(true)),
        ("game", "Gaming mode", Toggle(false)),
        ("gaming", "Hidden during games", Action("Choose modules")),
        ("hardware", "Hardware monitor", Action("Open")),
        ("", "Preview", Heading),
        ("showTools", "Preview controls", Toggle(true)),
        ("game", "Fullscreen layout", Action("Preview")),
        ("suspend", "Return to the desktop", Action("Quit preview")),
        ("", "Layout", Heading),
        ("reset", "Start over", Action("Reset layout")),
    ],
    &[
        ("", "Glass", Heading),
        (
            "settings:Backgrounds",
            "Pill and widget opacity",
            Action("Backgrounds"),
        ),
        ("theme", "Theme", Choice(&["Dark", "Light", "System"], 0)),
        (
            "background",
            "Background",
            Choice(&["Live", "Wallpaper", "Solid"], 0),
        ),
        ("tint", "Tint", Range(30, 95, 58)),
        ("blur", "Backdrop blur", Range(0, 54, 28)),
        ("shadow", "Drop shadow strength", Range(0, 140, 65)),
        (
            "accent",
            "Accent colour",
            Choice(
                &[
                    "#f4b489", "#ff8ca0", "#c0a6ff", "#87cbff", "#61dfc2", "#e4ce88",
                ],
                0,
            ),
        ),
        ("accent", "Custom colour", Text("#f4b489")),
        ("", "Motion", Heading),
        ("switchBlur", "Alt + Tab blur intensity", Range(0, 100, 32)),
        ("switchTint", "Alt + Tab tint strength", Range(0, 100, 55)),
        ("style", "Character", Choice(&["Springy", "Calm"], 0)),
        (
            "speed",
            "Speed",
            Choice(&["Relaxed", "Normal", "Snappy"], 1),
        ),
        ("animate", "Animations", Toggle(true)),
        ("rotateLive", "Rotate live window previews", Toggle(false)),
        (
            "",
            "While dragging, Windows can stream that window to the tilted card. No recording. Windows may show a capture border. Leave off for upright video.",
            Note,
        ),
        (
            "reducedMotion",
            "Reduced motion is enabled on this device",
            Note,
        ),
        ("scrollTitle", "Scroll long titles", Toggle(true)),
        ("scrollSpeed", "Title scroll speed", Range(10, 60, 24)),
        ("album", "Colour from the album cover", Toggle(true)),
        ("reveal", "Bar arrival", Action("Replay")),
        ("wallpaper", "Wallpaper", Choice(WALLPAPERS, 0)),
        ("customWall", "Wallpaper", Action("Browse…")),
    ],
    &[
        ("", "Background opacity", Heading),
        ("unifiedOpacity", "Use one opacity for all", Toggle(false)),
        ("sharedOpacity", "All pills and widgets", Range(0, 100, 58)),
        (
            "",
            "At 0% the glass, rim and shadow disappear. Controls stay visible and news text keeps its contrast backing.",
            Note,
        ),
        ("", "Taskbar pills", Pills),
        ("", "Desktop widgets", Widgets),
        (
            "",
            "The reset arrow restores the theme opacity for a pill or the original opacity for a widget.",
            Note,
        ),
    ],
    &[
        ("", "Layout", Heading),
        ("preset:equal", "Style presets", Action("Equal heights")),
        ("preset:original", "Style presets", Action("Original")),
        (
            "startIcon",
            "Start icon",
            Choice(crate::bar::start_icon::NAMES, 0),
        ),
        ("position", "Screen edge", Choice(&["Top", "Bottom"], 1)),
        (
            "align",
            "Alignment",
            Choice(&["Left", "Centre", "Right"], 1),
        ),
        ("floating", "Floating panels", Toggle(false)),
        (
            "hide",
            "Hide by itself",
            Choice(&["Never", "When in the way", "Always"], 0),
        ),
        ("reserve", "Keep space for the bar", Toggle(true)),
        ("", "Taskbar glass", Heading),
        ("stripEnabled", "Frost the wallpaper strip", Toggle(true)),
        ("stripBlur", "Taskbar blur intensity", Range(0, 100, 48)),
        ("stripTint", "Taskbar tint strength", Range(0, 100, 24)),
        (
            "stripColor",
            "Taskbar tint colour (#RRGGBB)",
            Text("#1c2029"),
        ),
        ("", "Pill sizes", Heading),
        ("equal", "Equal heights", Toggle(true)),
        ("size", "All heights", Range(32, 72, 44)),
        ("pillHeight", "Media pill height", Range(32, 86, 46)),
        ("pillWidth", "Media pill width", Range(0, 460, 0)),
        ("padding", "Horizontal padding", Range(2, 32, 20)),
        ("spacing", "Gap between pills", Range(0, 34, 8)),
        ("edge", "Distance from edge", Range(0, 54, 8)),
        ("radius", "Corner radius", Range(0, 38, 24)),
        ("uniform", "Equal meter widths", Toggle(false)),
        ("units", "Meter width", Range(132, 232, 154)),
        ("", "Apps", Heading),
        ("iconSize", "App icon size", Range(16, 44, 26)),
        ("slot", "Icon spacing", Range(26, 72, 42)),
        ("magnify", "Magnify icons", Toggle(true)),
        ("zoom", "Magnification", Range(105, 170, 140)),
        ("labels", "Show names while pointing", Toggle(true)),
        ("middle", "Middle-click to close an app", Toggle(false)),
        ("quick:Tray", "Tray icons", Action("Choose")),
        ("restoreApps", "Hidden apps", Action("Show all")),
        ("", "Monitors", Heading),
        ("both", "On every screen", Toggle(true)),
        (
            "role",
            "Preview",
            Choice(&["First screen", "Second screen"], 0),
        ),
        (
            "screenMode",
            "Open apps",
            Choice(&["All", "All on main", "Only its own"], 0),
        ),
        ("", "Show pills on", Displays),
        ("", "Islands", Islands),
        ("disk", "Disks", Choice(&["Free space", "Used"], 0)),
    ],
    &[
        ("", "Shown in Home", Heading),
        ("media", "Music", Toggle(true)),
        (
            "mediaPulse",
            "Light up Now Playing with audio",
            Toggle(true),
        ),
        (
            "mediaPulseStrength",
            "Audio glow intensity (%)",
            Range(0, 100, 80),
        ),
        ("mediaBands", "Analyse bass, mids and treble", Toggle(false)),
        (
            "mediaFollowPlayer",
            "Prefer Now Playing for audio glow",
            Toggle(true),
        ),
        ("timer", "Timer", Toggle(true)),
        ("focus", "Timer length", Range(1, 120, 25)),
        ("stash", "Stash", Toggle(true)),
        ("tasks", "To-do", Toggle(true)),
        ("notifications", "Notifications", Toggle(true)),
        ("calendar", "Calendar", Toggle(true)),
        ("", "Player", Heading),
        ("spotify", "Spotify controls", Toggle(true)),
        ("player", "Player and playlists", Action("Open")),
        ("loadAudio", "Local audio", Action("Choose file")),
        ("home", "Open Home", Action("Open")),
    ],
    &[
        ("", "Search", Heading),
        ("files", "Search files", Toggle(true)),
        ("recent", "Recent apps", Toggle(true)),
        ("allApps", "All apps", Toggle(true)),
        ("start", "Start menu", Action("Open Start")),
        ("clearRecent", "Recent app history", Action("Clear")),
    ],
    &[
        ("", "In the pill", Heading),
        ("quiet", "Do not disturb", Toggle(false)),
        ("inPill", "Show in the pill", Toggle(true)),
        ("seconds", "Shown for", Range(2, 15, 5)),
        ("notification", "Notification", Action("Test")),
        ("sampleShot", "Screenshot", Action("Test flight")),
        ("", "Windows alerts · This session", Heading),
        ("alertsOn", "App names only", Action("Allow")),
        ("alertsOff", "Stop and clear Windows alerts", Action("Stop")),
    ],
    &[
        ("", "While Glass is running", Heading),
        ("altKey", "Use Glass for Alt + Tab", Toggle(true)),
        ("", "While Glass has focus", Heading),
        ("startKey", "Start and search", Toggle(true)),
        ("quickKey", "Quick settings", Toggle(true)),
        ("clipsKey", "Preview stash", Toggle(true)),
        ("", "Close · Esc", Heading),
        ("", "Preview controls · F1", Heading),
        (
            "",
            "Release Alt to switch. Shift reverses direction and Esc cancels. Disable Alt + Tab here or exit Glass to use the Windows switcher. Ctrl + Alt + Shift + G leaves desktop mode.",
            Note,
        ),
    ],
    &[
        ("", "ChatGPT", Heading),
        ("codexBridge", "Show live Codex hook status", Toggle(true)),
        (
            "",
            "The pill appears while the Codex desktop app is running, including in the tray. Live status needs the Glass hooks reviewed in Codex. This switch controls the receiver only.",
            Note,
        ),
        (
            "codexRefresh",
            "Check for thread changes",
            Choice(&["On open", "2 min", "5 min", "15 min"], 0),
        ),
        (
            "",
            "Check recent Codex threads, previews, usage and resets. Select a thread to show its title. Live status loads titles when Codex starts. Choose screens under Bar.",
            Note,
        ),
        ("", "Codex usage", Heading),
        ("aiNumber", "Numbers", Choice(&["Left", "Used"], 0)),
        ("aiDetail", "On the bar", Choice(&["Rings", "Text"], 0)),
        ("widget:ai", "Usage limits", Action("View")),
        (
            "",
            "Shows the two usage windows reported locally by Codex. Unavailable values stay blank.",
            Note,
        ),
    ],
    &[
        ("", "Discord voice", Heading),
        (
            "accounts:discord",
            "Step-by-step guide",
            Action("Open guide"),
        ),
        ("discordApp", "Discord application ID", Text("")),
        ("discord:unlink", "Discord desktop", Action("Unlink")),
        ("discord:connect", "Discord desktop", Action("Connect")),
        (
            "",
            "Unlink stops voice updates and clears portraits without leaving your call. To revoke access, open Authorized Apps in Discord. The timer in the popout starts when Glass sees the call.",
            Note,
        ),
        ("", "Spotify", Heading),
        (
            "accounts:spotify",
            "Step-by-step guide",
            Action("Open guide"),
        ),
        ("spotifyApp", "Spotify client ID", Text("")),
        ("accounts:library", "Spotify playlists", Action("Connect")),
        (
            "accounts:disconnect",
            "Spotify on this PC",
            Action("Disconnect"),
        ),
        (
            "",
            "Enter public IDs only and press Enter. Installed Glass protects Spotify sign-in on this PC to reconnect after restart. Disconnect removes it. Playback controls work without playlist access.",
            Note,
        ),
        ("", "Weather", Heading),
        ("themeCity", "Town", Text("")),
        ("temp", "Temperature", Choice(&["°C", "°F"], 0)),
        ("widget:weather", "Local weather", Action("Open")),
        (
            "",
            "Refresh sends your town to Open-Meteo. Weather by Open-Meteo, locations by GeoNames. Free service for non-commercial use.",
            Note,
        ),
        ("", "GitHub", Heading),
        ("githubUser", "Public username", Text("")),
        ("widget:github", "Public activity", Action("Open")),
        (
            "",
            "Refresh sends this public username to GitHub and retrieves the latest page of public events.",
            Note,
        ),
        ("home", "Local calendar", Action("Open Home")),
    ],
    &[
        ("", "On this PC", Heading),
        ("", "News and market refresh · On request", Heading),
        ("", "Clipboard monitoring · Off", Heading),
        (
            "history",
            "Clipboard history · ShareX and Windows",
            Action("Open"),
        ),
        (
            "storage",
            "Settings and lists · Local settings file",
            Heading,
        ),
        ("clearClips", "Temporary stash", Action("Clear")),
        ("clearWindows", "Temporary windows", Action("Close all")),
        (
            "",
            "Meters, the clock and timers use this PC. Local audio, custom wallpaper and Stash stay in this session. Windows alerts need a packaged build and your permission.",
            Note,
        ),
        (
            "",
            "Loading a web feed contacts its provider. Using a relay shares the feed address. Spotify playlists require a separate sign-in.",
            Note,
        ),
    ],
    &[
        ("", "Glass", Heading),
        ("", "About this build", Heading),
        ("guide", "Controls and limits", Action("Open guide")),
        ("", "Interaction reference · Smooth 0.5.0", Heading),
        ("", "Runtime · Rust", Heading),
        ("", "Automatic updates · Off", Heading),
        ("suspend", "Exit this preview", Action("Quit preview")),
        ("quit", "Exit Glass", Action("Quit")),
        (
            "",
            "Glass is independently written in Rust. It runs alongside Windows Explorer. News and Spotify features can use the internet when you choose them.",
            Note,
        ),
    ],
];

pub(super) fn control(key: &str) -> Option<Control> {
    // Sort references once. Stable sorting preserves the first form's default
    // when multiple pages expose the same value.
    static INDEX: std::sync::LazyLock<Box<[&Field]>> = std::sync::LazyLock::new(|| {
        let mut fields: Vec<_> = FORMS.iter().flat_map(|page| page.iter()).collect();
        fields.sort_by_key(|field| field.0);
        fields.dedup_by_key(|field| field.0);
        fields.into_boxed_slice()
    });
    if let Some(id) = key.strip_prefix("display.") {
        return super::island(id).then_some(Choice(PILL_DISPLAYS, 0));
    }
    match key {
        "discordLink" | "spotifyLink" => Some(Toggle(false)),
        "playerVolume" => Some(Range(0, 100, 76)),
        "codes" | "updates" => Some(Toggle(false)),
        _ => INDEX
            .binary_search_by(|field| field.0.cmp(key))
            .ok()
            .map(|i| INDEX[i].2),
    }
}

#[test]
fn indexed_defaults_match_the_first_declared_field() {
    for &(key, ..) in FORMS.iter().flat_map(|page| page.iter()) {
        let original = FORMS
            .iter()
            .flat_map(|page| page.iter())
            .find(|f| f.0 == key)
            .map(|f| f.2);
        assert_eq!(control(key), original, "{key}");
    }
    assert_eq!(control("unknown.setting"), None);
}

impl Row {
    pub fn button(&self) -> &'static str {
        match self.key.as_str() {
            "accounts:library" if self.label == "Saved Spotify connection" => return "Playlists",
            "system:startup" => return "Open Windows",
            "uninstall" => return "Review",
            "cancelRemoval" => return "Cancel",
            "confirmRemoval" => return "Exit and open",
            "exitForSetup" => return "Exit Glass",
            _ => {}
        }
        FORMS
            .iter()
            .flat_map(|page| page.iter())
            .find_map(|&(key, label, field)| match field {
                Action(button) if self.key == key && self.label == label => Some(button),
                _ => None,
            })
            .unwrap_or("")
    }
}

impl Settings {
    #[cfg(test)]
    pub fn rows(&self, page: usize) -> Vec<Row> {
        self.rows_with_tray(page, self.has_items("tray"))
    }

    pub fn rows_with_tray(&self, page: usize, has_tray: bool) -> Vec<Row> {
        let Some(fields) = FORMS.get(page) else {
            return Vec::new();
        };
        let mut rows = Vec::with_capacity(fields.len());
        for &(key, mut label, field) in *fields {
            match key {
                "accounts:library" if self.enabled("spotifyLink") => {
                    label = "Saved Spotify connection"
                }
                "accounts:disconnect" if !self.enabled("spotifyLink") => continue,
                "discord:unlink" if !self.enabled("discordLink") => continue,
                "discord:connect" if self.enabled("discordLink") => continue,
                "scrollSpeed" if !self.enabled("scrollTitle") => continue,
                "sharedOpacity" if !self.enabled("unifiedOpacity") => continue,
                "reserve" if self.text("hide") != "Never" => continue,
                "size" if !self.enabled("equal") => label = "Bar height",
                "pillHeight" if self.enabled("equal") => continue,
                "units" if !self.enabled("uniform") => continue,
                "zoom" if !self.enabled("magnify") => continue,
                "restoreApps" if !self.has_items("hidden") => continue,
                "role" if !self.enabled("both") => continue,
                _ => {}
            }
            let kind = match field {
                Toggle(_) => Kind::Toggle,
                Range(min, max, _) => Kind::Range(min, max),
                Choice(items, _) => Kind::Choice(items),
                Text(_) => Kind::Text,
                Action(_) => Kind::Action,
                Note => Kind::Note,
                _ => Kind::Heading,
            };
            rows.push(Row {
                key: key.into(),
                label: label.into(),
                kind,
                unavailable: match key {
                    "discord:connect" if !self.shows_pill("discord", None) => {
                        Some("Choose a display for Discord voice in Bar first")
                    }
                    "clearWindows" => Some("No preview windows"),
                    "altKey" if glass_platform::diagnostics::trial_alt_tab() == Some(false) => {
                        Some("Start a trial with -AltTab to enable this shortcut")
                    }
                    _ => None,
                },
            });
            let mut opacity = |id: &str, title: &str| {
                rows.push(Row {
                    key: format!("opacity:{id}"),
                    unavailable: None,
                    label: title.into(),
                    kind: Kind::Range(0, 100),
                })
            };
            match field {
                Displays => {
                    let choices = if self.enabled("both") {
                        PILL_DISPLAYS
                    } else {
                        &["All", "None"]
                    };
                    for id in self.visible_order(has_tray) {
                        if let Some((_, title)) = ISLANDS.iter().find(|(k, _)| *k == id) {
                            rows.push(Row {
                                key: format!("display.{id}"),
                                label: (*title).into(),
                                kind: Kind::Choice(choices),
                                unavailable: None,
                            });
                        }
                    }
                }
                Pills => {
                    for id in self.visible_order(has_tray) {
                        if let Some((_, title)) = ISLANDS.iter().find(|(k, _)| *k == id) {
                            opacity(id, title);
                        }
                    }
                }
                Widgets => {
                    for (id, title, _) in WIDGETS {
                        opacity(id, title);
                    }
                }
                Islands => {
                    for (id, title) in ISLANDS {
                        if !matches!(id, "apps" | "pill" | "status" | "tray") {
                            rows.push(Row {
                                label: title.into(),
                                unavailable: None,
                                key: format!("island:{id}"),
                                kind: Kind::Toggle,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        rows
    }
}
