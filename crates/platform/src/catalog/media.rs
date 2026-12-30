//! Media sessions publish an application identity, not necessarily a Start
//! shortcut name. Resolve artwork only. This never grants control of an app.
use super::{APPS, Entry, LIMIT, Target, shell_icon, shell_name};
use crate::sources::{firefox_key, is_spotify, known_browser};
use std::{cell::RefCell, sync::RwLock};
use windows::{
    Win32::UI::Shell::{
        IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
    },
    core::HSTRING,
};

type SystemIcon = (isize, i32);

struct Registered {
    id: Box<str>,
    icon: Option<SystemIcon>,
    firefox: bool,
}

static ACTIVE: RwLock<Option<Registered>> = RwLock::new(None);

#[derive(Default)]
struct Lookup {
    source: String,
    size: usize,
    index: Option<usize>,
}

impl Lookup {
    fn resolve(&mut self, entries: &[Entry], source: &str) -> Option<usize> {
        // The catalogue only appends after discovery. Cache misses too.
        if self.source != source || self.size != entries.len() {
            self.index = installed(entries, source);
            self.source.clear();
            self.source.push_str(source);
            self.size = entries.len();
        }
        self.index
    }
}

thread_local! {
    static LOOKUP: RefCell<Lookup> = RefCell::default();
}

fn catalogued(source: &str) -> Option<usize> {
    let entries = APPS.get()?.try_read().ok()?;
    LOOKUP.with_borrow_mut(|cache| cache.resolve(&entries, source))
}

fn executable(source: &str) -> &str {
    if is_spotify(source) {
        "Spotify.exe"
    } else if source.eq_ignore_ascii_case("VideoLAN.VLC") {
        "vlc.exe"
    } else if source.eq_ignore_ascii_case("com.squirrel.Discord.Discord") {
        "Discord.exe"
    } else {
        known_browser(source).unwrap_or(source)
    }
}

fn without_exe(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("exe") => stem,
        _ => name,
    }
}

/// Display and custom artwork only. Never substitute this label for a media
/// session ID, audio target, launcher key or process image.
pub fn display_name(source: &str) -> Option<&str> {
    let file = source.rsplit(['/', '\\']).next()?.trim();
    if file.is_empty() || file.chars().any(|c| {
        c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }) {
        return None;
    }
    if let Some(key) = firefox_key(file) {
        // A hex ID alone says nothing about which app is playing.
        return ACTIVE
            .try_read()
            .ok()?
            .as_ref()
            .filter(|item| item.firefox && item.id.as_ref() == key)
            .map(|_| "Firefox");
    }
    let stem = without_exe(executable(file));
    let name = match stem {
        "firefox" => "Firefox",
        "chrome" => "Chrome",
        "msedge" => "Microsoft Edge",
        "brave" => "Brave",
        "opera" => "Opera",
        "vivaldi" => "Vivaldi",
        s if s.eq_ignore_ascii_case("vlc") => "VLC",
        s if s.eq_ignore_ascii_case("discord") => "Discord",
        s => s,
    };
    (!name.is_empty()).then_some(name)
}

pub(super) fn installed(entries: &[Entry], source: &str) -> Option<usize> {
    if source.contains([':', '/', '\\']) {
        // Compare only against existing catalogue paths. Never dereference
        // a URI, UNC path or arbitrary executable supplied by a player.
        return entries.iter().position(|entry| {
            entry
                .program()
                .is_some_and(|file| file.path.as_os_str().eq_ignore_ascii_case(source))
        });
    }
    let name = without_exe(executable(source));
    let mut program = None;
    let mut label = None;
    for (index, entry) in entries.iter().enumerate() {
        match &entry.target {
            Target::Package(id, _) if id.eq_ignore_ascii_case(source) => return Some(index),
            Target::Program(file) => {
                if file
                    .path
                    .file_stem()
                    .is_some_and(|stem| stem.eq_ignore_ascii_case(name))
                {
                    program.get_or_insert(index);
                }
            }
            Target::Computer => continue,
            Target::Package(..) => {}
        }
        if entry.name.eq_ignore_ascii_case(name) {
            label.get_or_insert(index);
        }
    }
    program.or(label)
}

fn app_id(source: &str) -> Option<&str> {
    let id = firefox_key(source).unwrap_or(source);
    (!id.is_empty()
        && id.len() <= 128
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && !id.contains("..")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-!".contains(&b)))
    .then_some(id)
}

fn registered(id: &str) -> Option<(Option<SystemIcon>, bool)> {
    // The volume-only fallback reports Discord's process name. Its installer
    // registers a Squirrel AppID and its argument-bearing shortcut is ineligible
    // for the launcher.
    let id = if id.eq_ignore_ascii_case("Discord") {
        "com.squirrel.Discord.Discord"
    } else {
        id
    };
    let key = HSTRING::from(format!(r"shell:AppsFolder\{id}"));
    // SAFETY: Only a single validated AppsFolder component reaches the Shell.
    // Borrow the item on this media worker and retain no COM object or PIDL.
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(&key, None).ok()? };
    let exact = shell_name(&item, SIGDN_PARENTRELATIVEPARSING)
        .is_some_and(|name| name.eq_ignore_ascii_case(id));
    // Unpackaged Firefox may return its shortcut path instead of the opaque
    // ID. Require the same AppsFolder display name as the audio resolver.
    let firefox = firefox_key(id).is_some()
        && matches!(
            shell_name(&item, SIGDN_NORMALDISPLAY).as_deref(),
            Some("Firefox" | "Mozilla Firefox")
        );
    (exact || firefox).then(|| (shell_icon(&item, None), firefox))
}

/// Called on the existing media apartment. No shell discovery while drawing.
pub(crate) fn prepare_media_icon(source: Option<&str>) {
    let id = source
        .and_then(app_id)
        .filter(|source| catalogued(source).is_none());
    if ACTIVE
        .try_read()
        .is_ok_and(|active| active.as_ref().map(|item| item.id.as_ref()) == id)
    {
        return;
    }
    let value = id.map(|id| {
        let (icon, firefox) = registered(id).unwrap_or_default();
        Registered {
            id: id.into(),
            icon,
            firefox,
        }
    });
    if let Ok(mut active) = ACTIVE.write() {
        *active = value;
    }
}

// System image-list entries occupy a disjoint range beyond launchable indices.
// Using the image index in the cache key prevents stale art when players switch.
fn system_index(icon: SystemIcon) -> usize {
    LIMIT + icon.1 as usize
}

pub(super) fn registered_icon(index: usize) -> Option<SystemIcon> {
    let icon = ACTIVE.try_read().ok()?.as_ref()?.icon?;
    (system_index(icon) == index).then_some(icon)
}

/// Display-only key for View::app_icon. Never interpret the source as a
/// path to open or a window title. Unknown players use the caller's fallback.
pub fn resolve_media_icon(source: &str) -> Option<isize> {
    if source.is_empty() || source.len() > 1024 {
        return None;
    }
    let index = catalogued(source).or_else(|| {
        let id = app_id(source)?;
        let active = ACTIVE.try_read().ok()?;
        let item = active.as_ref().filter(|entry| entry.id.as_ref() == id)?;
        Some(system_index(item.icon?))
    })?;
    Some(-1 - index as isize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_names_are_consistent_without_treating_unknown_ids_as_firefox() {
        for source in [
            "Firefox",
            "FIREFOX.ExE",
            "Mozilla.Firefox",
            "Mozilla.Firefox_n80bbvh6b1yt2!App",
            r"C:\Apps\firefox.exe",
        ] {
            assert_eq!(display_name(source), Some("Firefox"));
        }
        assert_eq!(display_name("VideoLAN.VLC"), Some("VLC"));
        assert_eq!(
            display_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"),
            Some("Spotify")
        );
        assert_eq!(display_name("Other.Tool.ExE"), Some("Other.Tool"));
        assert_eq!(display_name("0123456789abcdef"), None);
        assert_eq!(display_name("misleading\u{202e}exe.exe"), None);
    }

    #[test]
    fn only_one_registered_component_can_reach_the_shell() {
        for source in [
            "",
            r"\\host\share",
            "shell:AppsFolder",
            "C:/App.exe",
            "a..b",
            "..",
            "abc;test",
            "A\n",
        ] {
            assert!(app_id(source).is_none());
        }
        let private = "0123456789abcdef;PrivateBrowsingAUMID";
        assert_eq!(app_id(private), Some("0123456789abcdef"));
        assert_eq!(
            app_id("Publisher.App_family!Player"),
            Some("Publisher.App_family!Player")
        );
        assert!(app_id(&"A".repeat(129)).is_none());
    }

    #[test]
    fn changing_player_or_app_list_invalidates_cached_misses() {
        let mut cache = Lookup::default();
        let mut entries = Vec::new();
        assert_eq!(cache.resolve(&entries, "Glass"), None);
        entries.push(Entry {
            name: "Glass".into(),
            target: Target::Package("Glass.Desktop_local!Glass".into(), None),
            icon: Some((1, 0)),
        });
        assert_eq!(cache.resolve(&entries, "Glass"), Some(0));
        assert_eq!(cache.resolve(&entries, "Discord"), None);
        assert_eq!(cache.resolve(&entries, "Glass"), Some(0));
        assert!(system_index((1, 0)) >= LIMIT);
        assert_ne!(system_index((1, 2)), system_index((1, 3)));
    }
}
