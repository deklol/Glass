//! Media sessions publish an application identity, not necessarily a Start
//! shortcut name. Resolve artwork only. This never grants control of an app.
use super::{APPS, Entry, LIMIT, Target, shell_icon, shell_name};
use crate::sources::{firefox_key, is_spotify, known_browser};
use std::{cell::RefCell, path::Path, sync::RwLock};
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
    let executable = if is_spotify(source) {
        "Spotify.exe"
    } else if source.eq_ignore_ascii_case("VideoLAN.VLC") {
        "vlc.exe"
    } else if source.eq_ignore_ascii_case("com.squirrel.Discord.Discord") {
        "Discord.exe"
    } else {
        known_browser(source).unwrap_or(source)
    };
    let path = Path::new(executable);
    let name = if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        path.file_stem()?.to_str()?
    } else {
        executable
    };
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

fn registered(id: &str) -> Option<SystemIcon> {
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
    if !exact {
        firefox_key(id)?;
        if !matches!(
            shell_name(&item, SIGDN_NORMALDISPLAY).as_deref(),
            Some("Firefox" | "Mozilla Firefox")
        ) {
            return None;
        }
    }
    shell_icon(&item, None)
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
    let value = id.map(|id| Registered {
        id: id.into(),
        icon: registered(id),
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
