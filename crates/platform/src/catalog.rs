//! A pin is a catalogue key. Never interpret the displayed label as a path
//! or pass a shortcut, arbitrary arguments or external URLs to the launcher.
mod actions;
mod art;
mod media;
use crate::files::{self, FileKind};
pub use actions::{ProgramAction, ProgramRequests, ProgramTarget};
pub use art::Discovery;
pub(crate) use art::{discard_unused, package_image, take_prepared};
pub(crate) use media::prepare_media_icon;
pub use media::{display_name, resolve_media_icon};
use serde_json::{Value, json};
use std::{
    cmp::Ordering,
    ffi::OsStr,
    fs::{self, File},
    ops::Deref,
    os::windows::{fs::MetadataExt, io::AsRawHandle},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, RwLock},
};
use windows::{
    ApplicationModel::AppInfo,
    Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_OFFLINE,
            FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
            FILE_ATTRIBUTE_REPARSE_POINT, GetBinaryTypeW, GetDriveTypeW,
            GetFileInformationByHandle,
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, CoCreateInstance, CoTaskMemFree,
                IPersistFile, STGM_READ,
            },
            WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize},
            WindowsProgramming::{
                DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE, SCS_32BIT_BINARY,
                SCS_64BIT_BINARY,
            },
        },
        UI::{
            Controls::{HIMAGELIST, IImageList, ILD_TRANSPARENT, ImageList_GetIcon},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::{GUID, HSTRING, Interface, PCWSTR, w},
};

const LIMIT: usize = 2048;
const MAX_SAVED: usize = 128;
static APPS: OnceLock<RwLock<Catalog>> = OnceLock::new();

#[derive(Clone, PartialEq, Eq)]
struct Identity {
    volume: u32,
    index: u64,
    modified: u64,
    length: u64,
}

#[derive(Clone)]
struct Entry {
    name: String,
    target: Target,
    icon: Option<(isize, i32)>,
}

#[derive(Clone)]
enum Target {
    Program(Program),
    Package(String, Option<Arc<[u8]>>),
    Computer,
}

#[derive(Clone)]
struct Program {
    large_art: Option<bool>,
    path: PathBuf,
    identity: Identity,
    shortcut: Option<(PathBuf, Identity)>,
}

impl Program {
    fn verified_file(&self) -> Option<File> {
        if let Some((link, expected)) = &self.shortcut
            && checked(link).is_none_or(|(_, id)| &id != expected)
        {
            return None;
        }
        let (file, id) = checked(&self.path)?;
        (id == self.identity).then_some(file)
    }
}

impl Entry {
    fn lookup_key(&self) -> LookupKey<'_> {
        match &self.target {
            Target::Program(file) => LookupKey::Program(file.path.as_os_str()),
            Target::Package(id, _) => LookupKey::Package(id),
            Target::Computer => LookupKey::Computer,
        }
    }

    fn program(&self) -> Option<&Program> {
        match &self.target {
            Target::Program(program) => Some(program),
            Target::Package(..) | Target::Computer => None,
        }
    }
}

#[derive(Clone, Copy)]
enum LookupKey<'a> {
    Computer,
    Program(&'a OsStr),
    Package(&'a str),
}

impl LookupKey<'_> {
    fn compare(self, other: Self) -> Ordering {
        use LookupKey::*;
        match (self, other) {
            (Computer, Computer) => Ordering::Equal,
            (Program(a), Program(b)) => {
                // Match OsStr::eq_ignore_ascii_case without normalising separators,
                // folding Unicode or converting a non-UTF path lossily.
                let lower = u8::to_ascii_lowercase;
                a.as_encoded_bytes()
                    .iter()
                    .map(lower)
                    .cmp(b.as_encoded_bytes().iter().map(lower))
            }
            (Package(a), Package(b)) => a.cmp(b),
            (Computer, _) | (Program(_), Package(_)) => Ordering::Less,
            (_, Computer) | (Package(_), Program(_)) => Ordering::Greater,
        }
    }
}

// Launch indices stay in discovery order. The secondary index borrows no
// paths and stores only one slot number per entry, including ambiguous aliases.
struct Catalog {
    entries: Vec<Entry>,
    by_identity: Vec<usize>,
}

pub(crate) enum PackageId {
    App(String),
    Family(String),
}

impl Deref for Catalog {
    type Target = [Entry];

    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}

impl Catalog {
    fn new(entries: Vec<Entry>) -> Self {
        let mut by_identity: Vec<_> = (0..entries.len()).collect();
        by_identity.sort_by(|&a, &b| entries[a].lookup_key().compare(entries[b].lookup_key()));
        Self {
            entries,
            by_identity,
        }
    }

    fn matching(&self, key: LookupKey<'_>) -> &[usize] {
        let compare = |&i: &usize| self[i].lookup_key().compare(key);
        let start = self.by_identity.partition_point(|i| compare(i).is_lt());
        let tail = &self.by_identity[start..];
        &tail[..tail.partition_point(|i| compare(i).is_eq())]
    }

    fn installed_app(&self, path: &str, package: Option<&str>) -> Option<(&str, isize)> {
        let key = match package {
            Some(id) => LookupKey::Package(id),
            None => LookupKey::Program(OsStr::new(path)),
        };
        match self.matching(key) {
            [index] => Some((&self[*index].name, -1 - *index as isize)),
            _ => None,
        }
    }

    #[cfg(test)]
    fn installed_label(&self, path: &str, package: Option<&str>) -> Option<&str> {
        self.installed_app(path, package).map(|(label, _)| label)
    }

    fn program_icon(&self, path: &str) -> Option<isize> {
        let stem = Path::new(path).file_stem()?.to_str()?;
        // Artwork alone may fall back to a name or the first matching executable.
        let index = self
            .matching(LookupKey::Program(OsStr::new(path)))
            .first()
            .copied()
            .or_else(|| self.iter().position(|e| e.name.eq_ignore_ascii_case(stem)))?;
        Some(-1 - index as isize)
    }

    // A process may have package identity without an application ID. A
    // family identifies artwork only if it contains a single catalogue app.
    fn package_icon(&self, identity: &PackageId) -> Option<isize> {
        let mut matches = self.iter().enumerate().filter(|(_, entry)| {
            let Target::Package(id, _) = &entry.target else {
                return false;
            };
            match identity {
                PackageId::App(app) => id.eq_ignore_ascii_case(app),
                PackageId::Family(name) => id
                    .split_once('!')
                    .is_some_and(|(family, _)| family.eq_ignore_ascii_case(name)),
            }
        });
        let (index, _) = matches.next()?;
        matches.next().is_none().then_some(-1 - index as isize)
    }
}

fn checked(path: &Path) -> Option<(File, Identity)> {
    let (file, length) = files::open_file(path, FileKind::App).ok()?;
    let mut data = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: Borrow the open file without transferring ownership. The
    // metadata buffer remains writable until the call returns.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut data) }.ok()?;
    let identity = Identity {
        volume: data.dwVolumeSerialNumber,
        index: u64::from(data.nFileIndexHigh) << 32 | u64::from(data.nFileIndexLow),
        modified: u64::from(data.ftLastWriteTime.dwHighDateTime) << 32
            | u64::from(data.ftLastWriteTime.dwLowDateTime),
        length,
    };
    Some((file, identity))
}

fn local_drive(path: &Path) -> bool {
    let Some(letter) = files::drive(path) else {
        return false;
    };
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: The stack buffer contains exactly one terminated drive root.
    let drive = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
    matches!(
        drive,
        DRIVE_FIXED | DRIVE_REMOVABLE | DRIVE_CDROM | DRIVE_RAMDISK
    )
}

fn shortcut_target(path: &Path) -> Option<PathBuf> {
    let mut target = [0u16; 260];
    let mut args = [0u16; 2];
    // SAFETY: The caller initialised COM on this thread. The only file loaded
    // is the checked local shortcut. Ask for its stored path without Resolve,
    // search, environment expansion, file information or external icon lookup.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let persist: IPersistFile = link.cast().ok()?;
        persist
            .Load(&HSTRING::from(path.as_os_str()), STGM_READ)
            .ok()?;
        link.GetArguments(&mut args).ok()?;
        if args[0] != 0 {
            return None;
        }
        link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
            .ok()?;
    }
    let end = target.iter().position(|c| *c == 0)?;
    if end == 0 || end == target.len() - 1 {
        return None;
    }
    let stored = PathBuf::from(String::from_utf16(&target[..end]).ok()?);
    // Windows ships shortcuts such as Command Prompt with this token. Only
    // substitute the OS-known folder, never arbitrary environment variables.
    if let Some(root) = stored.iter().next()
        && (root.eq_ignore_ascii_case("%windir%") || root.eq_ignore_ascii_case("%SystemRoot%"))
    {
        return Some(known_folder(&FOLDERID_Windows)?.join(stored.strip_prefix(root).ok()?));
    }
    Some(stored)
}

fn extension(path: &Path, wanted: &str) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(wanted))
}

fn supported_binary(program: &HSTRING) -> bool {
    let mut kind = 0;
    // SAFETY: The caller keeps the verified executable open throughout the check.
    unsafe { GetBinaryTypeW(program, &mut kind) }.is_ok()
        && matches!(kind, SCS_32BIT_BINARY | SCS_64BIT_BINARY)
}

fn inspect(source: &Path) -> Option<Entry> {
    let name = source.file_stem()?.to_str()?.trim();
    if name.is_empty() || name.chars().count() > 128 || name.chars().any(char::is_control) {
        return None;
    }
    let (path, shortcut) = if extension(source, "lnk") {
        let (_file, identity) = checked(source)?;
        if identity.length > 1024 * 1024 {
            return None;
        }
        (
            shortcut_target(source)?,
            Some((source.to_owned(), identity)),
        )
    } else {
        (source.to_owned(), None)
    };
    if !extension(&path, "exe") {
        return None;
    }
    let (_file, identity) = checked(&path)?;
    let program = HSTRING::from(path.as_os_str());
    if !supported_binary(&program) {
        return None;
    }
    let mut info = SHFILEINFOW::default();
    // SAFETY: Keep the validated executable open read-only across both calls.
    // Only its own system icon index is requested. Never use a link's icon
    // location. The shared system image list remains owned by Windows.
    let list = unsafe {
        SHGetFileInfoW(
            &program,
            Default::default(),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | SHGFI_LARGEICON,
        )
    };
    let icon = (list != 0 && info.iIcon >= 0).then_some((list as isize, info.iIcon));
    Some(Entry {
        name: name.into(),
        target: Target::Program(Program {
            large_art: art::large_art(&program),
            path,
            identity,
            shortcut,
        }),
        icon,
    })
}

fn directory(path: &Path) -> bool {
    let skip = FILE_ATTRIBUTE_REPARSE_POINT.0
        | FILE_ATTRIBUTE_OFFLINE.0
        | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0;
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && m.file_attributes() & skip == 0)
}

fn collect(path: &Path, depth: u8, entries: &mut Vec<Entry>) {
    if depth == 0 || entries.len() >= LIMIT || !directory(path) {
        return;
    }
    let Ok(children) = fs::read_dir(path) else {
        return;
    };
    for child in children.flatten().take(4096) {
        if entries.len() >= LIMIT {
            break;
        }
        let path = child.path();
        if child.file_type().is_ok_and(|v| v.is_dir()) {
            collect(&path, depth - 1, entries);
        } else if extension(&path, "lnk")
            && let Some(entry) = inspect(&path)
        {
            entries.push(entry);
        }
    }
}

fn fingerprint(id: &Identity) -> Value {
    json!([id.volume, id.index, id.modified, id.length])
}

fn bookmark(entry: &Entry) -> Option<Value> {
    let entry = entry.program()?;
    let (source, link) = match &entry.shortcut {
        Some((path, id)) => (path, fingerprint(id)),
        None => (&entry.path, Value::Null),
    };
    let path = source.to_str().filter(|s| s.len() <= 1024)?;
    Some(json!({"source": path, "link":link, "target": fingerprint(&entry.identity)}))
}

/// A missing or replaced selection must not fall through to a different
/// Start-menu item with the same label. Browsing again authorizes a new file.
fn restore(
    entries: &mut Vec<Entry>,
    saved: &Value,
    inspect: impl Fn(&Path) -> Option<Entry>,
) -> usize {
    let Some(records) = saved.as_object() else {
        return 0;
    };
    let mut skipped = 0;
    for (name, record) in records.iter().take(MAX_SAVED) {
        let Some(path) = record["source"]
            .as_str()
            .filter(|s| s.len() <= 1024)
            .map(Path::new)
        else {
            skipped += 1;
            continue;
        };
        if path.file_stem().and_then(|s| s.to_str()).map(str::trim) != Some(name.as_str()) {
            skipped += 1;
            continue;
        }
        entries.retain(|app| !app.name.eq_ignore_ascii_case(name));
        if let Some(entry) = inspect(path)
            && bookmark(&entry).as_ref() == Some(record)
            && entries.len() < LIMIT
        {
            entries.push(entry);
        } else {
            skipped += 1;
        }
    }
    skipped
}

pub(crate) fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: The shell returns a task-allocated string. Release it even on invalid UTF-16.
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?;
        let name = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0.cast()));
        name.map(PathBuf::from)
    }
}

fn shell_name(item: &IShellItem, format: SIGDN) -> Option<String> {
    // SAFETY: The item belongs to the scanner's STA. Copy its task-allocated string.
    unsafe {
        let raw = item.GetDisplayName(format).ok()?;
        let value = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0.cast()));
        value
    }
}

fn registered_package(id: &str) -> bool {
    id.contains('!')
        && AppInfo::GetFromAppUserModelId(&HSTRING::from(id))
            .and_then(|info| info.AppUserModelId())
            .is_ok_and(|registered| registered == id)
}

fn activate_package(id: &str) -> bool {
    if !registered_package(id) {
        return false;
    }
    // SAFETY: A local registered application identity from AppsFolder, no URI,
    // arguments or user-supplied path. The UI owns its apartment.
    unsafe {
        CoCreateInstance::<_, IApplicationActivationManager>(
            &ApplicationActivationManager,
            None,
            CLSCTX_LOCAL_SERVER,
        )
        .and_then(|manager| {
            manager.ActivateApplication(&HSTRING::from(id), PCWSTR::null(), AO_NONE)
        })
        .is_ok()
    }
}

fn shell_icon(item: &IShellItem, identity: Option<&mut Option<Arc<[u8]>>>) -> Option<(isize, i32)> {
    let mut info = SHFILEINFOW::default();
    // SAFETY: The PIDL, not a path, identifies this registered application.
    // Free it after copying the shared image-list index on the discovery worker.
    unsafe {
        let pidl = SHGetIDListFromObject(item).ok()?;
        // Keep only the opaque, terminated identifier, never the COM object.
        if let Some(slot) = identity {
            let len = ILGetSize(Some(pidl)) as usize;
            if (2..=65536).contains(&len) {
                *slot = Some(Arc::from(std::slice::from_raw_parts(
                    pidl.cast::<u8>(),
                    len,
                )));
            }
        }
        let list = SHGetFileInfoW(
            PCWSTR(pidl.cast()),
            Default::default(),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_PIDL | SHGFI_SYSICONINDEX | SHGFI_LARGEICON,
        );
        CoTaskMemFree(Some(pidl.cast()));
        (list != 0 && info.iIcon >= 0).then_some((list as isize, info.iIcon))
    }
}

fn registered_app(item: &IShellItem) -> Option<Entry> {
    let id = shell_name(item, SIGDN_PARENTRELATIVEPARSING)?;
    let name = shell_name(item, SIGDN_NORMALDISPLAY)?;
    if name.trim().is_empty() || name.chars().count() > 128 || name.chars().any(char::is_control) {
        return None;
    }
    if id == "Microsoft.Windows.Explorer" {
        // The File Explorer shortcut points at a shell object rather than an EXE.
        let mut entry = inspect(&known_folder(&FOLDERID_Windows)?.join("explorer.exe"))?;
        entry.name = name;
        return Some(entry);
    }
    registered_package(&id).then(|| {
        let mut identity = None;
        let icon = shell_icon(item, Some(&mut identity));
        Entry {
            name,
            target: Target::Package(id, identity),
            icon,
        }
    })
}

fn collect_registered(entries: &mut Vec<Entry>) -> windows::core::Result<()> {
    // SAFETY: Each object is created, used and released in the scanner's apartment.
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        for _ in 0..4096 {
            let mut next = [None];
            items.Next(&mut next, None)?;
            let [Some(item)] = next else { break };
            if entries.len() >= LIMIT {
                break;
            }
            if let Some(entry) = registered_app(&item) {
                entries.push(entry);
            }
        }
    }
    Ok(())
}

fn scan(saved: &Value, skipped: &mut usize) -> Vec<Entry> {
    let mut entries = Vec::new();
    // This PC is a Windows shell folder and has no Start menu executable.
    // SAFETY: Resolve only the fixed known folder on this discovery STA.
    let computer: windows::core::Result<IShellItem> =
        unsafe { SHGetKnownFolderItem(&FOLDERID_ComputerFolder, KF_FLAG_DEFAULT, None) };
    if let Ok(item) = computer {
        entries.push(Entry {
            name: "This PC".into(),
            target: Target::Computer,
            icon: shell_icon(&item, None),
        });
    }
    if let Some(pinned) = known_folder(&FOLDERID_UserPinned) {
        let taskbar = pinned.join("TaskBar");
        if files::local_directory(&taskbar).is_ok() {
            collect(&taskbar, 1, &mut entries);
        }
    }
    for key in ["APPDATA", "ProgramData"] {
        if let Some(base) = std::env::var_os(key) {
            let root = PathBuf::from(base).join(r"Microsoft\Windows\Start Menu\Programs");
            if local_drive(&root)
                && root
                    .ancestors()
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .all(directory)
            {
                collect(&root, 6, &mut entries);
            }
        }
    }
    if let Err(error) = collect_registered(&mut entries) {
        crate::diagnostics::record("catalog.registered_unavailable", i64::from(error.code().0));
    }
    *skipped = restore(&mut entries, saved, inspect);
    // Keep existing pins and explicit selections ahead of desktop shortcuts
    // with the same label. Never recurse into desktop folders or cloud links.
    for folder in [FOLDERID_Desktop, FOLDERID_PublicDesktop] {
        if let Some(root) = known_folder(&folder)
            && files::local_directory(&root).is_ok()
        {
            collect(&root, 1, &mut entries);
        }
    }
    entries.sort_by_cached_key(|entry| entry.name.to_lowercase());
    entries.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
    entries
}

/// Discover once on the worker. User additions only append to the index.
pub fn discover(saved: &Value) -> (Vec<String>, usize) {
    discover_with(saved, |_| {})
}

/// Search only validated catalogue entries. The query never becomes a path
/// or process argument. Acquire one read guard per query, never one per row.
pub fn executable_matches(query: &str, names: &[String]) -> Vec<usize> {
    if query.is_empty() || query.contains(['/', '\\', ':']) {
        return Vec::new();
    }
    let Some(apps) = APPS.get().and_then(|apps| apps.try_read().ok()) else {
        return Vec::new();
    };
    match_programs(&apps, names, query)
}

fn match_programs(entries: &[Entry], names: &[String], query: &str) -> Vec<usize> {
    entries
        .iter()
        .zip(names)
        .enumerate()
        .filter_map(|(index, (entry, name))| {
            let path = &entry.program()?.path;
            let matches = |value: Option<&OsStr>| {
                value
                    .and_then(OsStr::to_str)
                    .is_some_and(|s| s.eq_ignore_ascii_case(query))
            };
            (entry.name == *name && (matches(path.file_stem()) || matches(path.file_name())))
                .then_some(index)
        })
        .collect()
}

fn discover_with(saved: &Value, prepare: impl FnOnce(&[String])) -> (Vec<String>, usize) {
    let mut skipped = 0;
    // SAFETY: Keep the same worker apartment through shell discovery and
    // icon preparation. A cached list is readable even if COM is unavailable.
    let initialized = unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.is_ok();
    let apps = if initialized {
        APPS.get_or_init(|| RwLock::new(Catalog::new(scan(saved, &mut skipped))))
    } else if let Some(apps) = APPS.get() {
        apps
    } else {
        return (Vec::new(), 0);
    };
    let names = apps
        .read()
        .map(|all| all.iter().map(|e| e.name.clone()).collect::<Vec<_>>())
        .unwrap_or_default();
    if initialized {
        prepare(&names);
        // SAFETY: The scanner and scaler dropped all apartment objects.
        unsafe { RoUninitialize() };
    }
    (names, skipped)
}

// A window's executable stem can differ entirely from the launcher's display
// name. Use its installed package identity or full image path, never its title.
pub(crate) fn window_app(path: &str, package: Option<&str>) -> Option<(String, isize)> {
    let apps = APPS.get()?.try_read().ok()?;
    let (name, icon) = apps.installed_app(path, package)?;
    Some((name.to_owned(), icon))
}

pub(crate) fn program_icon(path: &str) -> Option<isize> {
    APPS.get()?.try_read().ok()?.program_icon(path)
}

pub(crate) fn package_icon(identity: &PackageId) -> Option<isize> {
    APPS.get()?.try_read().ok()?.package_icon(identity)
}

/// Called after an explicit selection on the picker STA. A conflicting label
/// must never redirect a pin from one target to another.
pub fn add(path: &Path, saved: &mut Value) -> Option<(usize, String)> {
    let apps = APPS.get()?;
    let entry = inspect(path)?;
    let record = bookmark(&entry)?;
    let records = saved.as_object_mut()?;
    if records.len() >= MAX_SAVED
        && !records
            .keys()
            .any(|key| key.eq_ignore_ascii_case(&entry.name))
    {
        return None;
    }
    let mut all = apps.write().ok()?;
    let (index, name) = register(&mut all, entry)?;
    // Keep the exact picker source, also when a shortcut already points at it.
    let source_name = path.file_stem()?.to_str()?.trim();
    records.retain(|key, _| !key.eq_ignore_ascii_case(source_name));
    records.insert(source_name.into(), record);
    Some((index, name))
}

fn register(all: &mut Catalog, mut entry: Entry) -> Option<(usize, String)> {
    let index = if let Some(i) = all
        .iter()
        .position(|e| e.name.eq_ignore_ascii_case(&entry.name))
    {
        if all[i].program()?.identity != entry.program()?.identity {
            return None;
        }
        entry.name.clone_from(&all[i].name);
        all.entries[i] = entry;
        all.by_identity.retain(|&other| other != i);
        i
    } else {
        if all.len() >= LIMIT {
            return None;
        }
        all.entries.push(entry);
        all.len() - 1
    };
    // Replacing a shortcut can change its path without changing file identity.
    // Equal keys stay ordered by slot so artwork always uses the first entry.
    let key = all[index].lookup_key();
    let position = all.by_identity.partition_point(|&other| {
        all[other]
            .lookup_key()
            .compare(key)
            .then(other.cmp(&index))
            .is_lt()
    });
    all.by_identity.insert(position, index);
    Some((index, all[index].name.clone()))
}

#[derive(Clone, Copy)]
pub enum Launch {
    Default,
    FirefoxWindow,
}

impl Launch {
    fn parameters(self, entry: &Entry) -> Option<PCWSTR> {
        match self {
            Self::Default => Some(PCWSTR::null()),
            Self::FirefoxWindow => {
                let file = entry.program()?.path.file_name()?;
                (entry.name.eq_ignore_ascii_case("Firefox")
                    && file.eq_ignore_ascii_case("firefox.exe"))
                .then_some(w!("--new-window about:newtab"))
            }
        }
    }
}

/// Only called for an explicit launch. Revalidate source and target, then
/// hold the executable against writes and replacement for this operation.
pub fn launch(index: usize, mode: Launch) -> bool {
    let Some(entry) = APPS
        .get()
        .and_then(|apps| apps.read().ok()?.get(index).cloned())
    else {
        return false;
    };
    let Some(parameters) = mode.parameters(&entry) else {
        return false;
    };
    let entry = match entry.target {
        Target::Program(file) => file,
        Target::Package(id, _) => return activate_package(&id),
        Target::Computer => return system_page("explorer"),
    };
    let Some(_file) = entry.verified_file() else {
        return false;
    };
    let path = HSTRING::from(entry.path.as_os_str());
    let Some(parent) = entry.path.parent() else {
        return false;
    };
    let folder = HSTRING::from(parent.as_os_str());
    // SAFETY: The executable is checked, parameters are null or a static
    // literal, and both path strings remain live until return.
    unsafe {
        ShellExecuteW(None, w!("open"), &path, parameters, &folder, SW_SHOWNORMAL).0 as isize > 32
    }
}

pub(crate) fn large_icon(index: usize) -> Option<HICON> {
    if index >= LIMIT {
        return jumbo_icon(index);
    }
    // Never hold the catalogue lock across disk access or a shell callback.
    let target = APPS.get()?.try_read().ok()?.get(index)?.target.clone();
    if matches!(&target, Target::Program(program) if program.large_art == Some(false)) {
        return icon(index);
    }
    art::extract(target).or_else(|| jumbo_icon(index))
}

fn image_list_key(index: usize) -> Option<(isize, i32)> {
    if index >= LIMIT {
        return media::registered_icon(index);
    }
    APPS.get()?.try_read().ok()?.get(index)?.icon
}

pub(crate) fn jumbo_icon(index: usize) -> Option<HICON> {
    let (_, icon) = image_list_key(index)?;
    // SAFETY: Use only the discovered system image index. WIC copies the
    // returned icon, which belongs to the caller even for a padded image.
    unsafe {
        SHGetImageList::<IImageList>(SHIL_JUMBO as i32)
            .and_then(|images| images.GetIcon(icon, ILD_TRANSPARENT.0))
            .ok()
            .filter(|icon| !icon.is_invalid())
    }
}

pub(crate) fn icon(index: usize) -> Option<HICON> {
    let (list, icon) = image_list_key(index)?;
    // SAFETY: This is the system image list and index obtained during discovery.
    // The caller owns the returned copy. No shortcut resolution occurs in paint.
    let copy = unsafe {
        // Prefer the larger version of the same validated system icon. Never
        // resolve a shortcut or read an external icon path on the paint thread.
        SHGetImageList::<IImageList>(SHIL_EXTRALARGE as i32)
            .and_then(|images| images.GetIcon(icon, ILD_TRANSPARENT.0))
            .unwrap_or_else(|_| ImageList_GetIcon(HIMAGELIST(list), icon, ILD_TRANSPARENT))
    };
    (!copy.is_invalid()).then_some(copy)
}

fn file_search_uri(query: &str) -> Option<HSTRING> {
    let query = query.trim();
    if query.is_empty() || query.len() > 512 || query.chars().any(char::is_control) {
        return None;
    }
    // A single escaped query component cannot add a location or subquery.
    let escaped = windows::Foundation::Uri::EscapeComponent(&HSTRING::from(query)).ok()?;
    Some(HSTRING::from(format!("search-ms:query={escaped}")))
}

pub fn search_files(query: &str) -> bool {
    file_search_uri(query).is_some_and(|uri| open_control(&uri))
}

/// Only allow the named Windows destinations offered in the UI.
pub fn system_page(key: &str) -> bool {
    let task_manager;
    let target = match key {
        "system:snip" => return activate_package("Microsoft.ScreenSketch_8wekyb3d8bbwe!App"),
        "system:wifi" => w!("ms-settings:network-wifi"),
        "system:startup" => w!("ms-settings:startupapps"),
        "system:installed" => w!("ms-settings:appsfeatures"),
        "system:bluetooth" => w!("ms-settings:bluetooth"),
        "system:sound" => w!("ms-settings:sound"),
        "system:power" => w!("ms-settings:powersleep"),
        "system:account" => w!("ms-settings:yourinfo"),
        "system:display" => w!("ms-settings:display"),
        "system:night" => w!("ms-settings:nightlight"),
        "system:air" => w!("ms-settings:network-airplanemode"),
        "system:pictures" => w!("shell:My Pictures"),
        "explorer" => w!("shell:MyComputerFolder"),
        "taskManager" => {
            let Some(directory) = system_directory() else {
                return false;
            };
            task_manager = HSTRING::from(directory.join("Taskmgr.exe").as_os_str());
            PCWSTR(task_manager.as_ptr())
        }
        _ => return false,
    };
    open_control(target)
}

pub(crate) fn system_directory() -> Option<std::path::PathBuf> {
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut path = [0u16; 260];
    // SAFETY: Windows is given a bounded, writable UTF-16 buffer.
    let len = unsafe { GetSystemDirectoryW(Some(&mut path)) } as usize;
    (1..path.len()).contains(&len).then_some(())?;
    String::from_utf16(&path[..len]).ok().map(Into::into)
}

fn open_control(target: impl windows::core::Param<PCWSTR>) -> bool {
    // SAFETY: The caller supplies a live, NUL-terminated Windows destination
    // or a search URI with one escaped value. No arguments are supplied.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            target,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
        .0 as isize
            > 32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_search_accepts_only_one_query_component() {
        assert!(file_search_uri(" ").is_none());
        assert!(file_search_uri("test\0name").is_none());
        assert!(file_search_uri(&"a".repeat(513)).is_none());
        let uri = file_search_uri("my notes &crumb=foo#%")
            .unwrap()
            .to_string_lossy();
        assert!(uri.starts_with("search-ms:query=my%20notes%20"));
        assert!(!uri.contains(['&', '#', ' ']));
        assert!(uri.ends_with("%25"));
    }

    pub(super) fn entry(name: &str, index: u64) -> Entry {
        Entry {
            name: name.to_owned(),
            target: Target::Program(Program {
                large_art: None,
                path: PathBuf::from(format!(r"C:\Programs\{name}.exe")),
                identity: Identity {
                    volume: 1,
                    index,
                    modified: 123,
                    length: 4096,
                },
                shortcut: None,
            }),
            icon: None,
        }
    }

    #[test]
    fn executable_search_preserves_identity_and_never_parses_commands() {
        let mut program = entry("editor", 1);
        program.name = "Text Editor".into();
        let entries = [program];
        let names = ["Text Editor".to_owned()];
        for name in ["Editor", "EDITOR.EXE"] {
            assert_eq!(match_programs(&entries, &names, name), [0]);
        }
        for name in ["edit", "editor.exe /admin", r"C:\Programs\editor.exe"] {
            assert!(match_programs(&entries, &names, name).is_empty());
        }
        assert!(match_programs(&entries, &["Other".into()], "editor").is_empty());
    }

    #[test]
    fn media_sources_resolve_by_identity_before_friendly_name() {
        let spotify = "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify";
        let package = |name: &str, id: &str| Entry {
            name: name.into(),
            target: Target::Package(id.into(), None),
            icon: Some((1, 17)),
        };
        let mut vlc = entry("vlc", 3);
        vlc.name = "VLC media player".into();
        let apps = [
            entry("Spotify", 1),
            package("Spotify Music", spotify),
            vlc,
            entry("Firefox", 4),
            entry("Discord", 5),
            package("Glass", "Glass.Desktop_local!Glass"),
            package("Music", "Publisher.Player_family!Player"),
            entry("Other", 8),
        ];
        for (source, index) in [
            ("Spotify.exe", 0),
            (spotify, 1),
            ("VLC.EXE", 2),
            ("VideoLAN.VLC", 2),
            ("Mozilla.Firefox", 3),
            ("Firefox.exe", 3),
            ("Discord", 4),
            ("com.squirrel.Discord.Discord", 4),
            ("Glass", 5),
            ("Publisher.Player_family!Player", 6),
            (r"C:\Programs\Other.exe", 7),
            ("Other.exe", 7),
        ] {
            assert_eq!(media::installed(&apps, source), Some(index), "{source}");
        }
        for unknown in [
            "Other.exe.tmp",
            r"\\server\Other.exe",
            "https://example.invalid/Spotify.exe",
            r"C:\Other\Firefox.exe",
            "Firefox - tab title",
            "Different_family!Player",
            "0123456789abcdef",
            "app Spotify helper",
        ] {
            assert_eq!(media::installed(&apps, unknown), None);
        }
    }

    fn assert_firefox_new_tab(firefox: &Entry) {
        assert!(Launch::Default.parameters(firefox).unwrap().is_null());
        let args = Launch::FirefoxWindow.parameters(firefox).unwrap();
        // SAFETY: The launcher only returns a static, terminated string for Firefox.
        let argument = unsafe { args.to_string() }.unwrap();
        assert_eq!(argument, "--new-window about:newtab");
    }

    #[test]
    fn firefox_new_window_requests_new_tab_only_for_the_expected_app_and_program() {
        let mut firefox = entry("Firefox", 1);
        assert_firefox_new_tab(&firefox);
        firefox.name = "Other".into();
        assert!(Launch::FirefoxWindow.parameters(&firefox).is_none());
        let mut impostor = entry("Other", 2);
        impostor.name = "Firefox".into();
        assert!(Launch::FirefoxWindow.parameters(&impostor).is_none());
        impostor.target = Target::Computer;
        assert!(Launch::FirefoxWindow.parameters(&impostor).is_none());
    }

    #[test]
    #[ignore = "reads the local Windows catalogue without launching Firefox"]
    fn trial_installed_firefox_can_open_a_new_window() {
        let (names, _) = discover(&Value::Null);
        let index = names
            .iter()
            .position(|name| name.eq_ignore_ascii_case("Firefox"))
            .unwrap();
        let apps = APPS.get().unwrap().read().unwrap();
        let entry = &apps[index];
        assert_firefox_new_tab(entry);
        let program = entry.program().unwrap();
        assert!(checked(&program.path).is_some_and(|(_, id)| id == program.identity));
        if let Some((link, expected)) = &program.shortcut {
            assert!(checked(link).is_some_and(|(_, id)| &id == expected));
        }
    }

    #[test]
    #[ignore = "requires a local trial pin file, reads the Windows catalogue without launching apps"]
    fn trial_bar_and_start_resolve_to_installed_apps() {
        let path = PathBuf::from(std::env::var_os("GLASS_TEST_PINS").expect("Set GLASS_TEST_PINS"));
        let pins: Value = serde_json::from_reader(files::edition(&path).unwrap().0).unwrap();
        let names = pins["bar"].as_array().unwrap();
        assert!(!names.is_empty());
        let (catalog, _) = discover(&Value::Null);
        let missing: Vec<_> = names
            .iter()
            .chain(pins["start"].as_array().into_iter().flatten())
            .filter_map(|name| {
                let name = name.as_str().unwrap();
                let i = catalog
                    .iter()
                    .position(|label| label.eq_ignore_ascii_case(name));
                let Some(icon) = i.and_then(icon) else {
                    return Some(name);
                };
                // SAFETY: An icon copy belongs to this test.
                unsafe { DestroyIcon(icon) }.unwrap();
                None
            })
            .collect();
        assert!(missing.is_empty(), "missing app or icon: {missing:?}");
    }

    #[test]
    fn packaged_window_uses_the_start_icon_even_when_executable_names_differ() {
        let id = "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
        let calc = Entry {
            name: "Calculator".into(),
            target: Target::Package(id.into(), None),
            icon: None,
        };
        let apps = Catalog::new(vec![entry("CalculatorApp", 8), calc]);
        let image = r"C:\Programs\CalculatorApp.exe";
        assert_eq!(
            apps.installed_app(image, Some(id)),
            Some(("Calculator", -2))
        );
        assert_eq!(apps.installed_app(image, None), Some(("CalculatorApp", -1)));
        assert_eq!(apps.installed_app(image, Some("Other!App")), None);
        let family = PackageId::Family("Microsoft.WindowsCalculator_8wekyb3d8bbwe".into());
        assert_eq!(apps.package_icon(&family), Some(-2));
        let lower = id.to_ascii_lowercase();
        assert_eq!(apps.installed_app(image, Some(&lower)), None);
        assert_eq!(apps.package_icon(&PackageId::App(lower)), Some(-2));
        let other = Entry {
            name: "Converter".into(),
            target: Target::Package(id.replace("!App", "!Converter"), None),
            icon: None,
        };
        let multiple = Catalog::new(vec![apps[1].clone(), other]);
        assert_eq!(multiple.package_icon(&family), None);
        assert_eq!(multiple.package_icon(&PackageId::App(id.into())), Some(-1));
    }

    #[test]
    fn installed_labels_follow_full_image_or_package_without_guessing_aliases() {
        let mut tool = entry("Cmd", 12);
        tool.name = "Command Prompt".into();
        let packaged = Entry {
            name: "Music".into(),
            target: Target::Package("Music_example!Player".into(), None),
            icon: None,
        };
        let mut apps = Catalog::new(vec![tool.clone(), packaged]);
        let path = r"C:\Programs\cmd.exe";
        assert_eq!(apps.installed_label(path, None), Some("Command Prompt"));
        assert_eq!(apps.installed_label(r"C:\Other\cmd.exe", None), None);
        assert_eq!(
            apps.installed_label(path, Some("Music_example!Player")),
            Some("Music")
        );
        assert_eq!(apps.installed_label(path, Some("Other!Player")), None);
        assert_eq!(
            apps.installed_label(path, Some("music_example!Player")),
            None
        );
        assert_eq!(apps.installed_label(r"C:/Programs/cmd.exe", None), None);
        tool.name = "Alternate".into();
        assert_eq!(register(&mut apps, tool), Some((2, "Alternate".into())));
        assert_eq!(apps.installed_label(path, None), None);
        assert_eq!(apps.program_icon(path), Some(-1));
        assert_eq!(apps.program_icon(r"C:\Other\Music.exe"), Some(-2));
        assert!(register(&mut apps, entry("Music", 1)).is_none());
    }

    #[test]
    fn refreshed_path_reindexes_the_original_slot_and_restores_unique_labels() {
        let mut alias = entry("Reader", 4);
        alias.name = "Alias".into();
        let mut apps = Catalog::new(vec![entry("Reader", 4), alias]);
        let reader = r"C:\Programs\Reader.exe";
        assert_eq!(apps.installed_label(reader, None), None);
        let mut replacement = entry("Alternative", 4);
        replacement.name = "READER".into();
        assert_eq!(register(&mut apps, replacement), Some((0, "Reader".into())));
        assert_eq!(apps.installed_label(reader, None), Some("Alias"));
        assert_eq!(
            apps.installed_label(r"c:\programs\ALTERNATIVE.EXE", None),
            Some("Reader")
        );
        assert_eq!(apps.program_icon(reader), Some(-2));
        assert_eq!(
            register(&mut apps, entry("Reader", 4)),
            Some((0, "Reader".into()))
        );
        assert_eq!(apps.installed_label(reader, None), None);
        assert_eq!(apps.program_icon(reader), Some(-1));
    }

    #[test]
    fn duplicate_packages_and_non_utf_paths_never_match_by_lossy_conversion() {
        use std::{ffi::OsString, os::windows::ffi::OsStringExt};

        let mut invalid = entry("Broken", 8);
        let Target::Program(program) = &mut invalid.target else {
            unreachable!()
        };
        program.path = OsString::from_wide(&[0xd800]).into();
        let package = Entry {
            name: "Player".into(),
            target: Target::Package("App!Player".into(), None),
            icon: None,
        };
        let apps = Catalog::new(vec![invalid, package.clone(), package, entry("Ä", 9)]);
        assert_eq!(apps.installed_label("\u{fffd}", None), None);
        assert_eq!(apps.installed_label("", Some("App!Player")), None);
        assert_eq!(apps.installed_label(r"C:\Programs\ä.exe", None), None);
        assert_eq!(apps.installed_label(r"C:\PROGRAMS\Ä.EXE", None), Some("Ä"));
    }

    #[test]
    fn saved_pins_reject_replacement_and_same_label_fallback() {
        let selected = entry("Editor", 1);
        let saved = json!({"Editor":bookmark(&selected)});
        let mut all = vec![entry("EDITOR", 3)];
        assert_eq!(restore(&mut all, &saved, |_| Some(entry("Editor", 2))), 1);
        assert!(all.is_empty());
        assert_eq!(restore(&mut all, &saved, |_| None), 1);
        assert_eq!(restore(&mut all, &saved, |_| Some(selected.clone())), 0);
        assert_eq!(all[0].program().unwrap().identity.index, 1);
    }

    #[test]
    fn replacing_a_shortcut_invalidates_its_pin_even_if_target_matches() {
        let mut app = entry("Reader", 4);
        let Target::Program(program) = &mut app.target else {
            unreachable!()
        };
        program.shortcut = Some((
            PathBuf::from(r"C:\Links\Reader.lnk"),
            program.identity.clone(),
        ));
        let saved = json!({"Reader":bookmark(&app)});
        let Target::Program(program) = &mut app.target else {
            unreachable!()
        };
        program.shortcut.as_mut().unwrap().1.modified += 1;
        let mut all = Vec::new();
        assert_eq!(restore(&mut all, &saved, |_| Some(app.clone())), 1);
        assert!(all.is_empty());
    }

    #[test]
    fn browsing_a_new_link_to_the_same_target_refreshes_the_source() {
        let mut all = Catalog::new(vec![entry("Reader", 4)]);
        let mut selected = entry("READER", 4);
        let Target::Program(program) = &mut selected.target else {
            unreachable!()
        };
        program.shortcut = Some((
            PathBuf::from(r"C:\Pinned\READER.lnk"),
            entry("link", 54).program().unwrap().identity.clone(),
        ));
        let expected = bookmark(&selected);
        assert_eq!(register(&mut all, selected), Some((0, "Reader".into())));
        assert_eq!(bookmark(&all[0]), expected);
    }

    #[test]
    fn additions_preserve_existing_indexes_and_reject_rebinding() {
        let mut apps = Catalog::new(vec![entry("Reader", 7)]);
        assert_eq!(
            register(&mut apps, entry("Editor", 9)),
            Some((1, "Editor".into()))
        );
        assert_eq!(
            register(&mut apps, entry("READER", 7)),
            Some((0, "Reader".into()))
        );
        assert_eq!(register(&mut apps, entry("Reader", 10)), None);
        assert_eq!(apps.len(), 2);
    }

    #[test]
    fn full_catalogue_keeps_existing_pins() {
        let mut apps = Catalog::new(vec![entry("Reader", 7); LIMIT]);
        assert_eq!(register(&mut apps, entry("Editor", 9)), None);
        assert_eq!(
            register(&mut apps, entry("Reader", 7)),
            Some((0, "Reader".into()))
        );
    }
}
