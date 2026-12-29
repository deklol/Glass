//! User-requested ShareX history. No ShareX command, URL, upload or path execution.
use crate::{catalog, files};
use std::{
    ffi::{CStr, CString, c_char, c_void},
    fs::File,
    io::Read,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    ptr,
};
use windows::{
    Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
            FILE_SHARE_WRITE, GetFileInformationByHandle,
        },
        System::{
            Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
            LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        },
        UI::Shell::{FOLDERID_Documents, FOLDERID_Profile},
    },
    core::{Owned, s, w},
};

const CONFIG: &str = "ShareX screenshot folder is unavailable.";
const HISTORY: &str = "ShareX history is busy or unavailable. Try again.";
const LIMIT: usize = 24;

#[derive(Clone, Debug)]
pub struct Capture {
    pub path: PathBuf,
    pub label: String,
    pub id: i64,
    pub video: bool,
    identity: Identity,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Identity {
    volume: u32,
    index: u64,
    modified: u64,
    length: u64,
}

fn checked(root: &Path, path: &Path) -> Option<(File, Identity)> {
    if !path.starts_with(root) {
        return None;
    }
    // The common validator rejects parent traversal, devices, links, cloud
    // placeholders and network drives before opening any candidate.
    let (file, length) = files::open_local_file(path).ok()?;
    let mut data = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: The open file owns the handle. Windows fills a local buffer.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut data) }.ok()?;
    if data.nNumberOfLinks != 1 {
        return None;
    }
    let identity = Identity {
        volume: data.dwVolumeSerialNumber,
        index: u64::from(data.nFileIndexHigh) << 32 | u64::from(data.nFileIndexLow),
        modified: u64::from(data.ftLastWriteTime.dwHighDateTime) << 32
            | u64::from(data.ftLastWriteTime.dwLowDateTime),
        length,
    };
    Some((file, identity))
}

impl Capture {
    /// Keep the same file open against replacement until the clipboard owns the selection.
    pub fn copy(&self) -> Result<(), String> {
        let (_, root) = folders()?;
        let (_file, _) = checked(&root, &self.path)
            .filter(|(_, id)| *id == self.identity)
            .ok_or("Capture changed or disappeared. Refresh ShareX history.")?;
        crate::clipboard::copy_file(&self.path)
    }
}

fn folders() -> Result<(PathBuf, PathBuf), String> {
    // SAFETY: This worker balances successful initialisation on the same thread.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
        .ok()
        .map_err(|_| CONFIG)?;
    let documents = catalog::known_folder(&FOLDERID_Documents);
    let profile = catalog::known_folder(&FOLDERID_Profile);
    // SAFETY: All shell allocations are released by known_folder.
    unsafe { CoUninitialize() };
    let folder = documents.ok_or(CONFIG)?.join("ShareX");
    let (file, length) =
        files::open_local_file(&folder.join("ApplicationConfig.json")).map_err(|_| CONFIG)?;
    if length > 2 * 1024 * 1024 {
        return Err(CONFIG.into());
    }
    let mut bytes = Vec::with_capacity(length as usize);
    file.take(length)
        .read_to_end(&mut bytes)
        .map_err(|_| CONFIG)?;
    let config: serde_json::Value =
        serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
            .map_err(|_| CONFIG)?;
    let root = match config["UseCustomScreenshotsPath"].as_bool() {
        Some(true) => {
            let path = Path::new(config["CustomScreenshotsPath"].as_str().ok_or(CONFIG)?);
            match path.strip_prefix("%USERPROFILE%") {
                Ok(relative) => profile.ok_or(CONFIG)?.join(relative),
                Err(_) => path.to_owned(),
            }
        }
        Some(false) => folder.join("Screenshots"),
        None => return Err(CONFIG.into()),
    };
    if root.file_name().is_none() {
        return Err(CONFIG.into());
    }
    files::local_directory(&root).map_err(|_| CONFIG)?;
    Ok((folder, root))
}

// Bind the SDK's winsqlite3.h ABI on demand. Keep the module loaded only
// through the read. The supervisor and users who never open history pay nothing.
type Db = *mut c_void;
type Open = unsafe extern "system" fn(*const c_char, *mut Db, i32, *const c_char) -> i32;
type Close = unsafe extern "system" fn(Db) -> i32;
type Row = unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_char, *mut *mut c_char) -> i32;
type Exec = unsafe extern "system" fn(Db, *const c_char, Row, *mut c_void, *mut *mut c_char) -> i32;
type Rows = Vec<(i64, PathBuf)>;

unsafe extern "system" fn collect(
    context: *mut c_void,
    count: i32,
    fields: *mut *mut c_char,
    _: *mut *mut c_char,
) -> i32 {
    if count != 2 {
        return 1;
    }
    // SAFETY: sqlite3_exec lends two nullable strings for this callback and
    // returns our exclusive Rows pointer unchanged. Copy before returning.
    unsafe {
        let id = *fields;
        let path = *fields.add(1);
        if !id.is_null()
            && !path.is_null()
            && let Ok(id) = CStr::from_ptr(id)
                .to_str()
                .unwrap_or_default()
                .parse::<i64>()
            && id > 0
            && let Ok(path) = CStr::from_ptr(path).to_str()
        {
            (*context.cast::<Rows>()).push((id, PathBuf::from(path)));
        }
    }
    0
}

fn history(path: &Path) -> Option<Rows> {
    files::check_path(path, true).ok()?;
    // ShareX keeps a writer open. Pin the main file against deletion, use
    // SQLite's normal read locks and reject WAL to prevent creating -shm.
    let mut file = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .ok()?;
    let mut header = [0; 20];
    file.read_exact(&mut header).ok()?;
    if !header.starts_with(b"SQLite format 3\0") || header[18..] != [1, 1] {
        return None;
    }
    let source = CString::new(path.to_str()?).ok()?;
    let mut result = Rows::new();
    let mut db = ptr::null_mut();
    const READ_ONLY: i32 = 0x0000_0001;
    const PRIVATE_CACHE: i32 = 0x0004_0000;
    const NO_FOLLOW: i32 = 0x0100_0000;
    let query = c"PRAGMA temp_store=MEMORY; PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;
        SELECT Id, FilePath FROM main.History
        WHERE Type IN ('Image','File','Video') AND typeof(FilePath)='text'
        AND length(FilePath) BETWEEN 1 AND 4096 AND instr(FilePath,char(0))=0
        ORDER BY rowid DESC LIMIT 192";
    // SAFETY: Load only the Windows system DLL. Each typed export matches
    // winsqlite3.h. All pointers remain live through the synchronous query.
    // Close even a partially opened connection before releasing the library.
    unsafe {
        let dll = Owned::new(
            LoadLibraryExW(w!("winsqlite3.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?,
        );
        let open: Open = std::mem::transmute(GetProcAddress(*dll, s!("sqlite3_open_v2"))?);
        let exec: Exec = std::mem::transmute(GetProcAddress(*dll, s!("sqlite3_exec"))?);
        let close: Close = std::mem::transmute(GetProcAddress(*dll, s!("sqlite3_close"))?);
        let status = open(
            source.as_ptr(),
            &mut db,
            READ_ONLY | PRIVATE_CACHE | NO_FOLLOW,
            ptr::null(),
        );
        if db.is_null() {
            return None;
        }
        let ok = status == 0
            && exec(
                db,
                query.as_ptr(),
                collect,
                (&raw mut result).cast(),
                ptr::null_mut(),
            ) == 0;
        (close(db) == 0 && ok).then_some(result)
    }
}

fn captures(root: &Path, rows: Rows) -> Vec<Capture> {
    let mut found = Vec::new();
    for (id, path) in rows {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(extension) = path.extension().and_then(|x| x.to_str()) else {
            continue;
        };
        let video = match extension.to_ascii_lowercase().as_str() {
            "png" | "jpeg" | "jpg" | "gif" | "webp" | "bmp" | "avif" | "tif" | "tiff" => false,
            "mp4" | "webm" | "mkv" | "mov" | "avi" | "m4v" => true,
            _ => continue,
        };
        let Some((_, identity)) = checked(root, &path) else {
            continue;
        };
        if found
            .iter()
            .any(|entry: &Capture| entry.identity == identity)
        {
            continue;
        }
        found.push(Capture {
            label: name.to_owned(),
            path,
            id,
            video,
            identity,
        });
        if found.len() == LIMIT {
            break;
        }
    }
    found
}

/// Run on demand on a worker. No open database handles survive this call.
pub fn recent() -> Result<Vec<Capture>, String> {
    let (folder, root) = folders()?;
    let rows = history(&folder.join("History.db")).ok_or(HISTORY)?;
    Ok(captures(&root, rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn filters_deduplicates_bounds_and_detects_changes() {
        let root = std::env::temp_dir().join(format!("glass-sharex-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let mut rows = vec![
            (99, root.join("missing.png")),
            (98, root.join("note.txt")),
            (97, root.join("../away.png")),
            (96, root.with_file_name("other.gif")),
            (95, root.join("0.MP4")),
        ];
        fs::write(root.join("note.txt"), b"invalid").unwrap();
        for i in 0..26 {
            let path = root.join(if i == 0 {
                "0.MP4".into()
            } else {
                format!("{i}.jpg")
            });
            fs::write(&path, b"test").unwrap();
            rows.push((70 - i, path));
        }
        let entries = captures(&root, rows.clone());
        assert_eq!(entries.len(), LIMIT);
        assert_eq!(entries[0].id, 95);
        assert!(entries[0].video);
        assert_eq!(entries[1].label, "1.jpg");
        assert!(!entries[1].video);
        fs::write(&entries[0].path, b"changed").unwrap();
        assert_ne!(
            checked(&root, &entries[0].path).unwrap().1,
            entries[0].identity
        );
        for (_, path) in rows.into_iter().skip(5) {
            fs::remove_file(path).unwrap();
        }
        fs::remove_file(root.join("note.txt")).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    #[ignore = "requires local ShareX installation and read permission"]
    fn local_history_counts_only() {
        let captures = recent().unwrap();
        assert!(captures.len() <= LIMIT);
        let videos = captures.iter().filter(|c| c.video).count();
        println!(
            "Recent captures {} including {videos} videos",
            captures.len()
        );
    }
}
