//! One-way text snapshots. Only an explicit pairing may create a directory.
use crate::{files, service_web::vault};
use serde::Deserialize;
use std::{
    ffi::OsString,
    fmt,
    fs::{self, File},
    io::{ErrorKind, Read},
    os::windows::{ffi::OsStringExt, io::AsRawHandle},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{Duration, SystemTime},
};
use windows::Win32::{
    Foundation::{HANDLE, RPC_E_CHANGED_MODE},
    Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom},
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_NAME_NORMALIZED, GetFileInformationByHandle,
        GetFinalPathNameByHandleW,
    },
    System::WinRT::{RO_INIT_MULTITHREADED, RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize},
};

const LIMIT: usize = 1024;
const LIFETIME: Duration = Duration::from_secs(60);
const UNAVAILABLE: &str = "Glass could not access the local pill data folder.";

/// Identifies a pairing across restarts. A key is neither a path nor a credential.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Key(u128);

impl Key {
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() != 32 || !text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return None;
        }
        u128::from_str_radix(text, 16).ok().map(Self)
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:032x}", self.0)
    }
}

pub fn new_id() -> Result<Key, String> {
    let mut bytes = [0; 16];
    // SAFETY: Windows fills this fixed-size writable buffer synchronously.
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .map_err(|_| "Windows could not create a pairing ID.")?;
    Ok(Key(u128::from_be_bytes(bytes)))
}

// Cache only the installed package's immutable location, never its readings.
fn cache() -> Option<&'static Path> {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    if let Some(root) = ROOT.get() {
        return Some(root);
    }
    let family = crate::package_family()??;
    // SAFETY: Pairing runs on the UI's STA and reading may start on a fresh worker.
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED).or_else(|e| {
            if e.code() == RPC_E_CHANGED_MODE {
                RoInitialize(RO_INIT_SINGLETHREADED)
            } else {
                Err(e)
            }
        })
    }
    .ok()?;
    let folder = vault::installed_cache(&family);
    // SAFETY: All WinRT objects are gone. Balance this thread's successful init.
    unsafe { RoUninitialize() };
    let folder = folder?;
    Some(ROOT.get_or_init(|| folder))
}

fn path(root: &Path, key: Key) -> PathBuf {
    root.join("GlassPills").join(format!("{key}.json"))
}

/// Called only from Pair or Copy path. Neither templates nor helpers select the root.
pub fn location(key: Key) -> Result<PathBuf, String> {
    let root = cache().ok_or("Local pill data requires an installed copy of Glass.")?;
    files::local_directory(root).map_err(|_| UNAVAILABLE)?;
    let target = path(root, key);
    let folder = target.parent().ok_or(UNAVAILABLE)?;
    if let Err(e) = fs::create_dir(folder)
        && e.kind() != ErrorKind::AlreadyExists
    {
        return Err(UNAVAILABLE.into());
    }
    files::local_directory(folder).map_err(|_| UNAVAILABLE)?;
    match fs::symlink_metadata(&target) {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Ok(_) if checked(&target).is_some() => {}
        _ => return Err("The paired file is busy or unsafe. Try again or pair a new file.".into()),
    }
    Ok(target)
}

fn checked(path: &Path) -> Option<(File, u64)> {
    let (file, size) = files::open_local_file(path).ok()?;
    let handle = HANDLE(file.as_raw_handle());
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let mut name = [0; 1024];
    // SAFETY: The same open handle stays alive through validation and reading.
    // Both calls fill local output buffers synchronously.
    let len = unsafe {
        GetFileInformationByHandle(handle, &mut info).ok()?;
        GetFinalPathNameByHandleW(handle, &mut name, FILE_NAME_NORMALIZED)
    };
    // Also reject hard links and a parent directory redirected during open.
    (info.nNumberOfLinks == 1 && matches_location(path, name.get(..len as usize)?))
        .then_some((file, size))
}

fn matches_location(path: &Path, resolved: &[u16]) -> bool {
    OsString::from_wide(resolved)
        .as_encoded_bytes()
        .strip_prefix(br"\\?\")
        .is_some_and(|name| name.eq_ignore_ascii_case(path.as_os_str().as_encoded_bytes()))
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub value: String,
    #[serde(default)]
    pub detail: String,
}

/// Shared by static templates and external values, matching the Windows text limit.
pub fn valid_label(value: &str, limit: usize) -> bool {
    !value.trim().is_empty()
        && value.encode_utf16().count() <= limit
        && !value.chars().any(|c| {
            c.is_control() || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
}

fn decode(bytes: &[u8]) -> Option<Snapshot> {
    // Serde structs would also accept positional arrays. Require named fields.
    if bytes.len() > LIMIT || bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
        return None;
    }
    let data: Snapshot = serde_json::from_slice(bytes).ok()?;
    (valid_label(&data.value, 48) && (data.detail.is_empty() || valid_label(&data.detail, 48)))
        .then_some(data)
}

fn fresh(modified: SystemTime, now: SystemTime) -> bool {
    now.duration_since(modified).is_ok_and(|age| age < LIFETIME)
}

/// Observer thread only. No enumeration, helper calls, subscriptions or writes.
pub fn read(key: Key) -> Option<Snapshot> {
    let (mut file, size) = checked(&path(cache()?, key))?;
    let mut buffer = [0; LIMIT];
    let bytes = buffer.get_mut(..usize::try_from(size).ok()?)?;
    if !fresh(file.metadata().ok()?.modified().ok()?, SystemTime::now()) {
        return None;
    }
    file.read_exact(bytes).ok()?;
    drop(file);
    decode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_ids_are_canonical_and_cannot_supply_paths() {
        let id = "0123456789abcdef0123456789abcdef";
        let key = Key::parse(id).unwrap();
        assert_eq!(key.to_string(), id);
        assert_eq!(
            path(Path::new(r"C:\LocalCache"), key),
            Path::new(r"C:\LocalCache\GlassPills\0123456789abcdef0123456789abcdef.json")
        );
        for bad in [
            "",
            &id[1..],
            &id.to_uppercase(),
            &format!("+{}", &id[1..]),
            &format!(r"..\{}", &id[3..]),
        ] {
            assert!(Key::parse(bad).is_none());
        }
    }

    #[test]
    fn final_handle_must_match_the_paired_file() {
        let target = Path::new(r"C:\LocalCache\GlassPills\file.json");
        let matches =
            |name: &str| matches_location(target, &name.encode_utf16().collect::<Vec<_>>());
        assert!(matches(r"\\?\c:\LocalCache\GlassPills\file.json"));
        assert!(!matches(r"\\?\C:\LocalCache\Other\file.json"));
        assert!(!matches(r"\\?\UNC\host\share\GlassPills\file.json"));
        assert!(!matches(""));
    }

    #[test]
    fn snapshots_accept_only_two_bounded_literal_fields() {
        let data = decode(br#" {"value":"{cpu}","detail":"0"} "#).unwrap();
        assert_eq!(data.value, "{cpu}");
        assert_eq!(data.detail, "0");
        assert!(decode(br#"{"value":"Ready"}"#).unwrap().detail.is_empty());
        for bad in [
            r#"{}"#,
            r#"["true","ok"]"#,
            r#"{"value":1}"#,
            r#"{"value":" "}"#,
            r#"{"value":"ok","detail":null}"#,
            r#"{"value":"ok","value":"again"}"#,
            r#"{"value":"ok","open":"start"}"#,
            r#"{"value":"ok","path":"any"}"#,
            r#"{"value":"ok","detail":"\u202e"}"#,
            r#"{"value":"one\ntwo"}"#,
            r#"{"value":"ok"}{}"#,
        ] {
            assert!(decode(bad.as_bytes()).is_none(), "{bad}");
        }
        assert!(valid_label(&"🎯".repeat(24), 48));
        assert!(!valid_label(&"🎯".repeat(25), 48));
        let mut full = br#"{"value":"ok"}"#.to_vec();
        full.resize(LIMIT, b' ');
        assert!(decode(&full).is_some());
        full.push(b' ');
        assert!(decode(&full).is_none());
    }

    #[test]
    fn snapshots_expire_and_future_timestamps_are_never_fresh() {
        let time = SystemTime::UNIX_EPOCH;
        assert!(fresh(time, time + Duration::from_secs(59)));
        assert!(!fresh(time, time + LIFETIME));
        assert!(!fresh(time + Duration::from_secs(1), time));
    }
}
