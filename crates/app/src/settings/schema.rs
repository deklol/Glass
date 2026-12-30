//! Sidebar order, control labels and defaults from the approved preview.
use super::{Kind, Row, Settings};
use Control::*;

pub const PAGES: [&str; 16] = [
    "General",
    "Appearance",
    "Backgrounds",
    "Bar",
    "Pills",
    "Home panel",
    "Start and search",
    "Notifications",
    "Shortcuts",
    "Codex",
    "Plugins",
    "Accounts",
    "Weather",
    "Privacy",
    "Displays",
    "About",
];

pub(crate) const ISLANDS: [(&str, &str); 17] = [
    ("memory", "Memory"),
    ("cpu", "Processor"),
    ("disk", "Disks"),
    ("network", "Network"),
    ("apps", "App launcher"),
    ("pill", "Now Playing and alerts"),
    ("status", "Clock and status"),
    ("tray", "Tray icons"),
    ("ai", "AI limits"),
    ("github", "GitHub"),
    ("screen", "Screen time"),
    ("wallpaper", "Preview wallpaper"),
    ("weather", "Weather"),
    ("hardware", "Hardware monitor"),
    ("chatgpt", "ChatGPT"),
    ("discord", "Discord"),
    ("gmail", "Gmail"),
];
pub(crate) const WIDGETS: [(&str, &str, i32); 4] = [
    ("clock", "Time and date", 62),
    ("calendar", "Calendar", 66),
    ("quick", "Quick access", 58),
    ("paper", "News", 76),
];
pub const WALLPAPERS: &[&str] = &["Ronda", "Dawn", "Glow", "Bloom"];
pub(super) const PILL_DISPLAYS: &[&str] = &["All", "Primary", "Secondary", "None"];
pub(super) const EDGES: &[&str] = &["Top", "Bottom", "Left", "Right"];
pub(super) const MENU_EDGES: &[&str] = &["Top", "Bottom"];
pub(super) const HIDE_MODES: &[&str] = &["Never", "When in the way", "Always"];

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
    Directory,
}

type Field = (&'static str, &'static str, Control);
const TASKBAR_CLOCK: &[Field] = &[
    (
        "battery",
        "Battery percentage",
        Choice(&["Hidden", "Always", "20% or less"], 0),
    ),
    (
        "clockClick",
        "Click the clock to open",
        Choice(&["Home", "Calendar", "Quick settings"], 0),
    ),
    (
        "taskbarDate",
        "Taskbar date format",
        Choice(
            &[
                "Full",
                "Short",
                "DD/MM/YYYY",
                "MM/DD/YYYY",
                "YYYY-MM-DD",
                "Hidden",
            ],
            0,
        ),
    ),
    (
        "taskbarTime",
        "Taskbar time format",
        Choice(
            &[
                "Follow general",
                "12 h",
                "24 h",
                "12 h seconds",
                "24 h seconds",
            ],
            0,
        ),
    ),
];

const NOW_PLAYING: &[Field] = &[
    (
        "mediaImage",
        "Now Playing image",
        Choice(&["Automatic", "App icon", "Artwork"], 0),
    ),
    (
        "mediaProgress",
        "Playback progress on play button",
        Toggle(true),
    ),
    (
        "mediaLine",
        "Thin progress line in Now Playing",
        Toggle(false),
    ),
    ("spotify", "Playback buttons in Now Playing", Toggle(true)),
    ("", "Audio glow", Heading),
    ("glowColor", "Audio glow colour", Text("")),
    (
        "mediaPulse",
        "Light up Now Playing and Discord",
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
    (
        "settings:Appearance",
        "Glow and highlight colours",
        Action("Appearance"),
    ),
    (
        "settings:Home panel",
        "Player, playlists and audio files",
        Action("Home panel"),
    ),
    (
        "settings:Notifications",
        "Alerts in this pill",
        Action("Notifications"),
    ),
    (
        "settings:Accounts",
        "Spotify connection",
        Action("Accounts"),
    ),
];
const FORMS: [&[Field]; PAGES.len()] = [
    &[
        ("", "Basics", Heading),
        (
            "settings:Accounts",
            "Accounts and permissions",
            Action("Set up"),
        ),
        ("name", "Display name in Start and greetings", Text("")),
        (
            "quick:Edit",
            "Quick settings shortcuts",
            Action("Customise"),
        ),
        ("scale", "Taskbar and menu size", Range(75, 130, 100)),
        ("clock", "Clock", Choice(&["12 h", "24 h"], 0)),
        ("monday", "Week starts on Monday", Toggle(true)),
        ("game", "Gaming mode", Toggle(false)),
        ("gaming", "Hidden during games", Action("Choose modules")),
        ("hardware", "Hardware monitor", Action("Open")),
        ("", "Preview", Heading),
        ("showTools", "Preview controls", Toggle(true)),
        ("game", "Fullscreen layout", Action("Preview")),
        (
            "suspend",
            "Hide Glass and pause local audio",
            Action("Pause preview"),
        ),
        ("", "Layout", Heading),
        (
            "exportLayout",
            "Save a personal layout",
            Action("Export to folder"),
        ),
        (
            "importLayout",
            "Review a saved layout",
            Action("Import layout"),
        ),
        ("reset", "Restore default layout", Action("Reset layout")),
    ],
    &[
        ("", "Theme and colours", Heading),
        (
            "settings:Backgrounds",
            "Pill and widget opacity",
            Action("Backgrounds"),
        ),
        ("theme", "Theme", Choice(super::themes::NAMES, 0)),
        (
            "settings:Bar",
            "Bar position and visibility",
            Action("Open Bar"),
        ),
        (
            "themeMode",
            "Colour mode",
            Choice(&["System", "Light", "Dark"], 0),
        ),
        ("afterglowLayout", "Compact Afterglow layout", Toggle(true)),
        (
            "palette",
            "Colour palette",
            Choice(super::colours::PALETTES, 0),
        ),
        (
            "",
            "Your custom colours stay in place when you switch palettes. Reset a colour with its arrow or restore all palette colours below.",
            Note,
        ),
        (
            "clearColours",
            "Restore palette colours",
            Action("Reset colours"),
        ),
        ("", "Surfaces", Heading),
        ("surfaceColor", "Glass colour", Text("")),
        ("textColor", "Text colour", Text("")),
        (
            "background",
            "Background",
            Choice(&["Live", "Wallpaper", "Solid"], 0),
        ),
        ("tint", "Glass opacity", Range(20, 95, 58)),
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
        ("accent", "Custom accent", Text("#f4b489")),
        ("", "Effect colours", Heading),
        ("underlightColor", "Light under hovered pills", Text("")),
        ("glowColor", "Now Playing audio glow", Text("")),
        ("liquidColor", "Thumbnail and Alt+Tab highlight", Text("")),
        ("indicatorColor", "Active app indicator", Text("")),
        (
            "",
            "Select a colour square or enter #RRGGBB. Glass adjusts text contrast for readability.",
            Note,
        ),
        ("", "Motion", Heading),
        ("switchBlur", "Alt + Tab blur intensity", Range(0, 100, 32)),
        ("switchTint", "Alt + Tab tint strength", Range(0, 100, 55)),
        ("style", "Animation style", Choice(&["Springy", "Calm"], 0)),
        (
            "speed",
            "Animation speed",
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
        ("reveal", "Taskbar entrance", Action("Replay")),
        ("wallpaper", "Wallpaper", Choice(WALLPAPERS, 0)),
        ("customWall", "Wallpaper", Action("Browse…")),
    ],
    &[
        ("", "Background opacity", Heading),
        (
            "unifiedOpacity",
            "Override all pill and widget backgrounds",
            Toggle(false),
        ),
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
        ("position", "Screen edge", Choice(EDGES, 1)),
        ("menuEdge", "Menu bar edge", Choice(MENU_EDGES, 0)),
        (
            "align",
            "Alignment",
            Choice(&["Left", "Centre", "Right"], 1),
        ),
        ("hide", "Hide the taskbar", Choice(HIDE_MODES, 0)),
        (
            "settings:Pills",
            "Pill visibility and displays",
            Action("Choose pills"),
        ),
        ("preset:equal", "Style presets", Action("Equal heights")),
        ("preset:original", "Style presets", Action("Original")),
        (
            "lockLayout",
            "Lock pill and app positions against dragging",
            Toggle(false),
        ),
        (
            "startIcon",
            "Start icon",
            Choice(crate::bar::start_icon::NAMES, 0),
        ),
        (
            "pickStartPicture",
            "Use a picture for Start",
            Action("Choose picture"),
        ),
        (
            "clearStartPicture",
            "Restore the theme's Start icon",
            Action("Remove picture"),
        ),
        ("floating", "Open pill panels separately", Toggle(true)),
        (
            "reserve",
            "Centre pills in the Windows taskbar space",
            Toggle(true),
        ),
        ("", "Taskbar glass", Heading),
        (
            "stripEnabled",
            "Frost the area behind the bar",
            Toggle(true),
        ),
        ("stripBlur", "Taskbar blur intensity", Range(0, 100, 48)),
        (
            "stripWhen",
            "Frost the reserved strip",
            Choice(&["When maximised", "Always"], 0),
        ),
        ("stripTint", "Taskbar tint strength", Range(0, 100, 24)),
        (
            "stripColor",
            "Taskbar tint colour (#RRGGBB)",
            Text("#1c2029"),
        ),
        ("", "Pill sizes", Heading),
        ("equal", "Equal heights", Toggle(true)),
        ("size", "Pill height", Range(32, 72, 44)),
        ("pillHeight", "Now Playing height", Range(32, 86, 46)),
        ("pillWidth", "Now Playing width", Range(0, 460, 0)),
        ("padding", "Horizontal padding", Range(2, 32, 20)),
        ("spacing", "Space between pills", Range(0, 34, 8)),
        ("edge", "Distance from edge", Range(0, 54, 8)),
        ("radius", "Corner radius", Range(0, 38, 24)),
        ("uniform", "Equal meter widths", Toggle(false)),
        ("units", "Width of each meter", Range(132, 232, 154)),
        ("", "Apps", Heading),
        ("iconSize", "App icon size", Range(16, 44, 26)),
        ("slot", "Icon spacing", Range(26, 72, 42)),
        ("mono", "Monochrome app icons until hovered", Toggle(false)),
        (
            "fileHover",
            "Bring windows forward while dragging files over apps",
            Toggle(true),
        ),
        (
            "appBadges",
            "Show Windows badges and progress on app icons",
            Toggle(true),
        ),
        (
            "separateWindows",
            "Show each window as a separate app icon",
            Toggle(false),
        ),
        (
            "appMarker",
            "Running app indicator",
            Choice(&["Theme", "Dots", "Lines", "Hidden"], 0),
        ),
        (
            "previewMode",
            "Window previews on hover",
            Choice(&["All", "Multiple windows", "Off"], 0),
        ),
        ("previewDelay", "Preview delay (ms)", Range(0, 900, 450)),
        (
            "groupClick",
            "Click apps with several windows",
            Choice(&["Activate", "Show previews", "Cycle windows"], 0),
        ),
        (
            "wheelWindows",
            "Scroll over an app to cycle its windows",
            Toggle(false),
        ),
        ("magnify", "Magnify icons", Toggle(true)),
        ("zoom", "Magnification", Range(105, 170, 140)),
        (
            "labels",
            "Show names for Start and inactive apps",
            Toggle(true),
        ),
        ("middle", "Middle-click to close a window", Toggle(false)),
        ("quick:Tray", "Tray icons", Action("Choose")),
        ("restoreApps", "Hidden apps", Action("Show all")),
        ("", "Monitors", Heading),
        ("settings:Displays", "Displays", Action("Open")),
        ("both", "Show the bar on every display", Toggle(true)),
        (
            "role",
            "Preview",
            Choice(&["First screen", "Second screen"], 0),
        ),
        (
            "screenMode",
            "Windows shown on each bar",
            Choice(&["All", "All on main", "Only its own"], 0),
        ),
    ],
    &[
        ("", "Custom pills", Heading),
        ("importPill", "Pill template", Action("Import pill")),
        ("copyPill", "Pill template", Action("Copy template")),
        (
            "",
            "Save the template as a .json file, edit it and import it here. Importing the same name updates that pill. Up to eight custom pills.",
            Note,
        ),
        ("", "On the taskbar", Directory),
        ("", "Pill layout", Heading),
        (
            "settings:Bar",
            "Height, spacing and corners",
            Action("Open Bar"),
        ),
        (
            "settings:Backgrounds",
            "All background opacities",
            Action("Backgrounds"),
        ),
    ],
    &[
        ("", "Shown in Home", Heading),
        ("media", "Show media in Home and Now Playing", Toggle(true)),
        ("timer", "Show focus timer", Toggle(true)),
        (
            "resumeTimer",
            "Resume countdown after restarting Glass",
            Toggle(false),
        ),
        ("focus", "Default focus time", Range(1, 120, 25)),
        ("stash", "Stash", Toggle(true)),
        ("tasks", "To-do", Toggle(true)),
        ("notifications", "Notifications", Toggle(true)),
        ("calendar", "Calendar", Toggle(true)),
        ("", "Playback", Heading),
        (
            "configurePill:pill",
            "Now Playing audio glow",
            Action("Customise"),
        ),
        ("player", "Player and playlists", Action("Open")),
        ("loadAudio", "Local audio", Action("Choose file")),
        ("home", "Open Home", Action("Open")),
    ],
    &[
        ("", "Search", Heading),
        (
            "startSize",
            "Start menu size",
            Choice(&["Compact", "Standard", "Large"], 1),
        ),
        (
            "startPlace",
            "Open Start at",
            Choice(&["Launcher", "Start button", "Screen centre"], 0),
        ),
        ("startView", "All apps layout", Choice(&["Grid", "List"], 0)),
        (
            "startCards",
            "Show Start cards in standard and large menus",
            Toggle(true),
        ),
        ("showPinned", "Pinned apps", Toggle(true)),
        ("files", "Search files", Toggle(true)),
        ("recent", "Recent apps", Toggle(true)),
        ("allApps", "All apps", Toggle(true)),
        ("start", "Start menu", Action("Open Start")),
        ("clearRecent", "Recent apps in Glass", Action("Clear")),
    ],
    &[
        ("", "Now Playing alerts", Heading),
        ("inPill", "Show alerts in Now Playing", Toggle(true)),
        ("seconds", "Show alerts for", Range(2, 15, 5)),
        ("notification", "Notification", Action("Test")),
        ("sampleShot", "Screenshot animation", Action("Preview")),
        ("", "Windows alerts · This session", Heading),
        ("alertsOn", "App names only", Action("Allow")),
        ("alertsOff", "Stop and clear Windows alerts", Action("Stop")),
    ],
    &[
        ("", "While Glass is running", Heading),
        ("altKey", "Use Glass for Alt + Tab", Toggle(true)),
        (
            "switchHere",
            "Only show windows on this display in Alt + Tab",
            Toggle(false),
        ),
        (
            "switchAtBar",
            "Open Alt + Tab beside the taskbar",
            Toggle(false),
        ),
        ("", "While Glass has focus", Heading),
        ("startKey", "Open Start and search", Toggle(true)),
        ("quickKey", "Quick settings", Toggle(true)),
        ("clipsKey", "Open Stash", Toggle(true)),
        ("", "Close · Esc", Heading),
        ("", "Preview controls · F1", Heading),
        (
            "",
            "Release Alt to switch. Shift reverses direction and Esc cancels. Disable Alt + Tab here or exit Glass to use the Windows switcher. Ctrl + Alt + Shift + G leaves desktop mode.",
            Note,
        ),
    ],
    &[
        ("", "Connect Codex", Heading),
        ("settings:Plugins", "Plugins", Action("Open")),
        (
            "",
            "1. Turn on Codex under Plugins. Sign in to the Codex desktop app and keep it running. Install the official Codex CLI for local usage and thread details.",
            Note,
        ),
        (
            "",
            "2. Under Pills, enable ChatGPT for sessions and AI limits for usage. Choose where to show each. Glass uses your local session.",
            Note,
        ),
        ("settings:Pills", "Pills", Action("Open")),
        ("", "Optional live activity", Heading),
        ("accounts:codex", "Codex setup guide", Action("Open guide")),
        ("codexBridge", "Show live Codex hook status", Toggle(true)),
        (
            "",
            "3. For Thinking and completion events, install the separate Glass helper using the Codex guide. Review its three hooks with /hooks in Codex. This switch only controls the receiver.",
            Note,
        ),
        (
            "codexRefresh",
            "Check for thread changes",
            Choice(&["On open", "2 min", "5 min", "15 min"], 0),
        ),
        (
            "",
            "Check recent Codex threads, previews, usage and resets. Select a thread to show its title. Live status loads titles when Codex starts. Choose displays under Pills.",
            Note,
        ),
        ("", "Codex usage", Heading),
        ("aiNumber", "Usage percentage", Choice(&["Left", "Used"], 0)),
        ("aiDetail", "Usage display", Choice(&["Rings", "Text"], 0)),
        ("widget:ai", "Usage limits", Action("View")),
        (
            "",
            "Shows the two usage windows reported locally by Codex. Unavailable values stay blank.",
            Note,
        ),
    ],
    &[
        ("", "Built-in plugins", Heading),
        (
            "",
            "Turning a plugin off stops its work. Saved connections and display choices stay on this PC.",
            Note,
        ),
        ("settings:Accounts", "Accounts", Action("Open")),
        ("settings:Pills", "Pills", Action("Open")),
    ],
    &[
        ("settings:Plugins", "Plugins", Action("Open")),
        ("manualClients", "Manual app setup", Toggle(false)),
        ("", "Discord", Heading),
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
            "Connect to browse playlists. Allow playback status & controls in Now Playing to browse the current playlist and change playback on Spotify Premium. Disconnect clears the saved sign-in.",
            Note,
        ),
        ("", "Gmail", Heading),
        ("accounts:gmail", "Step-by-step guide", Action("Open guide")),
        ("gmail:console", "Google Cloud clients", Action("Open")),
        ("gmailApp", "Desktop app client ID", Text("")),
        ("gmailAlerts", "New email alerts", Toggle(false)),
        (
            "",
            "Count only uses label access, which also permits edits. Alerts use metadata access, which allows headers. Glass checks IDs, labels and counts without reading headers or changing mail.",
            Note,
        ),
        ("gmail:connect", "Gmail", Action("Connect")),
        ("gmail:disconnect", "Gmail on this PC", Action("Disconnect")),
        ("", "GitHub", Heading),
        ("githubUser", "GitHub username", Text("")),
        ("widget:github", "Public activity", Action("Open")),
        (
            "",
            "Only public activity is shown. Refresh sends the username to GitHub. No sign-in is needed.",
            Note,
        ),
    ],
    &[
        ("", "Forecast location", Heading),
        ("themeCity", "Town or city", Text("")),
        ("temp", "Temperature", Choice(&["°C", "°F"], 0)),
        ("widget:weather", "Local weather", Action("Open")),
        (
            "",
            "Refresh sends your town to Open-Meteo. Weather by Open-Meteo, locations by GeoNames. Free service for non-commercial use.",
            Note,
        ),
    ],
    &[
        ("", "Clipboard and captures", Heading),
        (
            "history",
            "Clipboard history · ShareX and Windows",
            Action("Open"),
        ),
        ("clearClips", "Clear Stash items", Action("Clear")),
        ("clearWindows", "Preview windows", Action("Close all")),
        (
            "storage",
            "Settings and lists · Local settings file",
            Heading,
        ),
        (
            "",
            "Meters, the clock and timers use this PC. Local audio, custom wallpaper and Stash stay in this session. Windows alerts need a packaged build and your permission.",
            Note,
        ),
        ("", "Online services", Heading),
        (
            "",
            "Refreshing news and markets contacts the selected providers. A relay receives the feed address. Glass can cache up to 8 MB of public news pictures.",
            Note,
        ),
        (
            "",
            "Manage Discord, Spotify, Gmail and public GitHub activity in Accounts. Choose your forecast location in Weather.",
            Note,
        ),
        ("settings:Accounts", "Accounts", Action("Open")),
        ("settings:Weather", "Weather", Action("Open")),
    ],
    &[
        ("", "Connected displays", Heading),
        (
            "",
            "Glass uses one bar for each extended display. A monitor keeps its own choices when you disconnect it.",
            Note,
        ),
    ],
    &[
        ("", "Glass", Heading),
        ("author:github", "Created by deklol", Action("GitHub")),
        ("author:website", "Website", Action("dek.cx")),
        ("author:twitter", "Twitter / X", Action("@digitalm1nd")),
        (
            "",
            "Thanks to fursonek for inspiring the idea and parts of the interface.",
            Note,
        ),
        ("", "Updates", Heading),
        (
            "updatePolicy",
            "Automatic updates",
            Choice(&["Manual", "Notify", "Download", "Install when idle"], 1),
        ),
        ("updateAlerts", "Show update notifications", Toggle(true)),
        (
            "checkUpdate",
            "Check for a new release",
            Action("Check now"),
        ),
        ("openReleases", "GitHub releases", Action("View updates")),
        (
            "",
            "Notify checks daily. Manual checks only when asked. Download waits for you to restart Glass. Install when idle can restart it after five minutes without input. Private updates require GitHub CLI sign-in.",
            Note,
        ),
        ("", "Help and exit", Heading),
        ("guide", "Controls and shortcuts", Action("Open guide")),
        (
            "suspend",
            "Pause the windowed preview",
            Action("Pause preview"),
        ),
        ("quit", "Exit Glass", Action("Quit")),
        (
            "",
            "Glass is independently written in Rust. It runs alongside Windows Explorer. News and Spotify features can use the internet when you choose them.",
            Note,
        ),
    ],
];

fn fields() -> impl Iterator<Item = &'static Field> {
    FORMS
        .iter()
        .flat_map(|page| page.iter())
        .chain(NOW_PLAYING)
        .chain(TASKBAR_CLOCK)
}

pub(super) fn control(key: &str) -> Option<Control> {
    // Sort references once. Stable sorting preserves the first form's default
    // when multiple pages expose the same value.
    static INDEX: std::sync::LazyLock<Box<[&Field]>> = std::sync::LazyLock::new(|| {
        let mut fields: Vec<_> = fields().collect();
        fields.sort_by_key(|field| field.0);
        fields.dedup_by_key(|field| field.0);
        fields.into_boxed_slice()
    });
    if let Some(plugin) = crate::plugins::find(key) {
        return Some(Toggle(plugin.default_on));
    }
    if let Some(id) = key.strip_prefix("display.") {
        return super::island(id).then_some(Choice(PILL_DISPLAYS, 0));
    }
    match key {
        "disk" => Some(Choice(&["Free space", "Used"], 0)),
        "networkUnit" => Some(Choice(NETWORK_UNITS, 0)),
        "memoryDetail" | "cpuDetail" | "diskDetail" | "networkDetail" => {
            Some(Choice(METER_DETAILS, 0))
        }
        "discordLink" | "spotifyLink" | "gmailLink" => Some(Toggle(false)),
        "playerVolume" => Some(Range(0, 100, 76)),
        "codes" | "updates" => Some(Toggle(false)),
        _ => INDEX
            .binary_search_by(|field| field.0.cmp(key))
            .ok()
            .map(|i| INDEX[i].2),
    }
}

pub(super) const NETWORK_UNITS: &[&str] = &["Bytes/s", "Bits/s"];
pub(super) const METER_DETAILS: &[&str] = &["Full", "Compact", "Numbers"];

#[test]
fn indexed_defaults_match_the_first_declared_field() {
    for &(key, ..) in fields() {
        let original = fields().find(|f| f.0 == key).map(|f| f.2);
        assert_eq!(control(key), original, "{key}");
    }
    assert_eq!(control("unknown.setting"), None);
}

impl Row {
    pub fn button(&self) -> &'static str {
        match self.key.as_str() {
            "settings:Codex" => return "Open",
            "accountBack" => return "Back",
            "accountDone" => return "Done",
            "discord:cancel" | "gmail:cancel" | "accounts:cancel" => return "Cancel",
            key if key.starts_with("setupAccount:") => return "Set up",
            key if key.starts_with("manageAccount:") => return "Manage",
            "accounts:library" if self.label == "Spotify library" => return "Playlists",
            "system:startup" => return "Open Windows",
            "stageUpdate" => return "Download",
            "applyUpdate" => return "Restart Glass",
            "reviewUpdate" => return "Open Setup",
            key if key.starts_with("configurePill:") => return "Customise",
            key if key.starts_with("removePill:") => return "Remove",
            key if key.starts_with("pairFeed:") => return "Pair and copy path",
            key if key.starts_with("copyFeed:") => return "Copy path",
            key if key.starts_with("unpairFeed:") => return "Unpair",
            key if key.starts_with("editDisplay:") => return "Customise",
            key if key.starts_with("resetDisplay:") => return "Reset",
            "allPills" => return "Back",
            key if key.starts_with("settings:") && key[9..] == self.label => return "Open",
            "uninstall" => return "Review",
            "manageSetup" => return "Open setup",
            "cancelRemoval" => return "Cancel",
            "cancelLayout" => return "Cancel",
            "applyLayout" => return "Apply layout",
            "confirmRemoval" => return "Exit and open",
            "exitForSetup" => return "Exit Glass",
            _ => {}
        }
        fields()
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
        let mut rows = self.form_rows(fields, has_tray);
        if PAGES[page] == "Displays" {
            self.display_directory(&mut rows);
        }
        if PAGES[page] == "Plugins" {
            for plugin in crate::plugins::ALL {
                for (key, label, kind) in [
                    (plugin.key, plugin.name, Kind::Toggle),
                    ("", plugin.description, Kind::Note),
                ] {
                    rows.push(Row {
                        key: key.into(),
                        label: label.into(),
                        kind,
                        unavailable: None,
                    });
                }
                if let Some((key, label)) = plugin.settings_link {
                    rows.push(Row {
                        key: key.into(),
                        label: label.into(),
                        kind: Kind::Action,
                        unavailable: None,
                    });
                }
            }
        }
        rows
    }

    pub(super) fn media_rows(&self) -> Vec<Row> {
        self.form_rows(NOW_PLAYING, false)
    }

    pub(super) fn taskbar_clock_rows(&self) -> Vec<Row> {
        self.form_rows(TASKBAR_CLOCK, false)
    }

    fn form_rows(&self, fields: &[Field], has_tray: bool) -> Vec<Row> {
        let mut rows = Vec::with_capacity(fields.len());
        for &(key, mut label, field) in fields {
            match key {
                "manualClients"
                    if !super::PUBLIC_CLIENTS
                        .iter()
                        .any(|(key, _)| super::published_client(key).is_some()) =>
                {
                    continue;
                }
                "discordApp" | "spotifyApp" | "gmailApp" if self.default_client(key).is_some() => {
                    continue;
                }
                "gmail:console" if self.default_client("gmailApp").is_some() => continue,
                "accounts:library" if self.enabled("spotifyLink") => label = "Spotify library",
                "accounts:disconnect"
                    if !self.enabled("spotifyLink") && self.text("spotifyApp").is_empty() =>
                {
                    continue;
                }
                "gmail:disconnect"
                    if !self.enabled("gmailLink")
                        && !self.enabled(crate::plugins::GMAIL.key)
                        && self.text("gmailApp").is_empty() =>
                {
                    continue;
                }
                "discord:unlink" if !self.enabled("discordLink") => continue,
                "discord:connect" if self.enabled("discordLink") => continue,
                "gmail:connect" if self.enabled("gmailLink") => continue,
                "mediaPulseStrength" | "mediaBands" if !self.enabled("mediaPulse") => continue,
                "themeMode" if !matches!(self.text("theme"), "Frosted" | "Metro") => continue,
                "position" if crate::bar::themes::split(self.text("theme")) => {
                    label = "Launcher edge"
                }
                "hide" if crate::bar::themes::split(self.text("theme")) => {
                    label = "Hide the launcher"
                }
                "menuEdge" if !self.can_place_menu(None) => continue,
                "afterglowLayout" if !self.afterglow() => continue,
                "seconds" if !self.enabled("inPill") => continue,
                "mediaFollowPlayer"
                    if !self.enabled("mediaPulse") || !self.enabled("mediaBands") =>
                {
                    continue;
                }
                "scrollSpeed" if !self.enabled("scrollTitle") => continue,
                "clearStartPicture" if self.extra("startPicture").is_none() => continue,
                "sharedOpacity" if !self.enabled("unifiedOpacity") => continue,
                "reserve" if self.text("hide") != "Never" => continue,
                "size" if crate::bar::themes::vertical(self) => label = "Sidebar size",
                "size" if !self.enabled("equal") => label = "Bar height",
                "pillHeight"
                    if self.enabled("equal") || crate::bar::themes::split(self.text("theme")) =>
                {
                    continue;
                }
                "pillHeight" if crate::bar::themes::vertical(self) => {
                    label = "Now Playing thickness"
                }
                "pillWidth" if crate::bar::themes::on_side(self, "pill") => {
                    label = "Now Playing length"
                }
                "units" if !self.enabled("uniform") => continue,
                "zoom" if !self.enabled("magnify") => continue,
                "previewDelay" if self.text("previewMode") == "Off" => continue,
                "groupClick" | "wheelWindows" if self.enabled("separateWindows") => continue,
                "stripWhen" if !self.enabled("stripEnabled") => continue,
                "startView" if !self.enabled("allApps") => continue,
                "restoreApps" if !self.has_items("hidden") => continue,
                "role" | "screenMode" if !self.multiple_bars() => continue,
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
                    "widget:ai" if !self.enabled(crate::plugins::CODEX.key) => {
                        Some("Enable Codex in Plugins first")
                    }
                    "gmailAlerts" if self.enabled("gmailLink") => {
                        Some("Disconnect Gmail before changing alerts")
                    }
                    "gmail:connect" if !self.enabled(crate::plugins::GMAIL.key) => {
                        Some("Enable Gmail in Plugins first")
                    }
                    "accounts:library" if !self.enabled(crate::plugins::SPOTIFY.key) => {
                        Some("Enable Spotify in Plugins first")
                    }
                    "discord:connect" if !self.enabled(crate::plugins::DISCORD.key) => {
                        Some("Enable Discord in Plugins first")
                    }
                    "discord:connect"
                        if self.enabled("island:discord") && !self.pill_active("discord") =>
                    {
                        Some("Choose a display for Discord under Pills first")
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
                Directory => self.pill_directory(&mut rows, has_tray),
                Pills => {
                    for id in self.visible_order(has_tray) {
                        if let Some(title) = self.pill_name(id) {
                            opacity(id, title);
                        }
                    }
                }
                Widgets => {
                    for (id, title, _) in WIDGETS {
                        opacity(id, title);
                    }
                }
                _ => {}
            }
        }
        rows
    }
}
