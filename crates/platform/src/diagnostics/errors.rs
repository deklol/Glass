//! No background sampler or open files. Only faults touch the log directory.
use super::crash;
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    panic,
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
        GetFileInformationByHandle,
    },
};

const LIMIT: u64 = 1024 * 1024;
const HEADER: &[u8] = b"Glass error log v1\n";
static LOCAL: OnceLock<PathBuf> = OnceLock::new();

pub(crate) fn production(family: &str) {
    // The supervisor has no WinRT apartment. Use the validated package family
    // for both processes, even if the UI failed before WinRT initialisation.
    if let Some(base) = std::env::var_os("LOCALAPPDATA") {
        install(
            PathBuf::from(base)
                .join("Packages")
                .join(family)
                .join("LocalState"),
        );
    }
}

pub(crate) fn install(folder: PathBuf) {
    if LOCAL.set(folder).is_err() {
        return;
    }
    let claimed = AtomicBool::new(false);
    panic::set_hook(Box::new(move |info| {
        if !claimed.swap(true, Ordering::Relaxed) {
            let mut stack = Vec::new();
            let _ = crash::write_panic(&mut stack, info, crash::module());
            report("rust.panic", 0, &stack);
        }
    }));
}

/// Pass a static identifier and a numeric result only. Trials use their journal.
pub fn failure(event: &'static str, code: i64) {
    if LOCAL.get().is_some() {
        report(event, code, &[]);
    } else {
        super::record(event, code);
    }
}

fn report(event: &str, code: i64, stack: &[u8]) {
    let Some(root) = LOCAL.get() else { return };
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut record = format!(
        "{seconds} UTC-unix glass={} pid={} {event} {code}\n",
        env!("CARGO_PKG_VERSION"),
        std::process::id()
    )
    .into_bytes();
    record.extend_from_slice(stack);
    // Lost diagnostics must never prevent taskbar recovery or cause a second panic.
    let _ = append(root, &record);
}

fn append(root: &Path, record: &[u8]) -> io::Result<()> {
    if record.len() as u64 + HEADER.len() as u64 > LIMIT {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if !root.try_exists()? {
        let parent = root.parent().ok_or(io::ErrorKind::InvalidInput)?;
        crate::files::local_directory(parent).map_err(io::Error::other)?;
        fs::create_dir(root)?;
    }
    crate::files::local_directory(root).map_err(io::Error::other)?;
    let folder = root.join("Errors");
    if !folder.try_exists()? {
        fs::create_dir(&folder)?;
    }
    crate::files::local_directory(&folder).map_err(io::Error::other)?;
    let files = [0, 1, 2].map(|n| folder.join(format!("error-{n}.log")));
    let mut newest = (UNIX_EPOCH, 0);
    for (index, path) in files.iter().enumerate() {
        if path.try_exists()? {
            newest = newest.max((fs::symlink_metadata(path)?.modified()?, index));
        }
    }
    for offset in 0..=1 {
        let path = &files[(newest.1 + offset) % files.len()];
        let mut file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: The exclusive handle stays open until the write finishes.
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }?;
        if info.nNumberOfLinks != 1 || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let size = file.metadata()?.len();
        if size > 0 {
            let mut header = [0; HEADER.len()];
            file.read_exact(&mut header)?;
            if header != HEADER || size > LIMIT {
                return Err(io::ErrorKind::InvalidData.into());
            }
            if offset == 0 && size + record.len() as u64 > LIMIT {
                continue;
            }
        }
        if offset != 0 || size == 0 {
            file.rewind()?;
            file.set_len(0)?;
            file.write_all(HEADER)?;
        } else {
            file.seek(SeekFrom::End(0))?;
        }
        file.write_all(record)?;
        return file.sync_data();
    }
    Err(io::ErrorKind::StorageFull.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_only_on_failure_and_omits_panic_text() {
        const KEY: &str = "GLASS_TEST_ERRORS_DIR";
        if let Some(path) = std::env::var_os(KEY) {
            let root = PathBuf::from(path);
            install(root.clone());
            super::super::record("normal.event", 1);
            assert!(!root.join("Errors").exists());
            failure("test.failed", -42);
            let _ = panic::catch_unwind(|| panic!("private test payload"));
            return;
        }
        let root = std::env::temp_dir().join(format!("glass-errors-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "diagnostics::errors::tests::writes_only_on_failure_and_omits_panic_text",
            ])
            .env(KEY, &root)
            .output()
            .unwrap();
        assert!(output.status.success());
        let log = fs::read_to_string(root.join("Errors/error-0.log")).unwrap();
        assert!(log.contains("test.failed -42") && log.contains("rust.panic"));
        assert!(!log.contains("private test payload") && !log.contains("normal.event"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rotates_three_bounded_files_and_refuses_aliases() {
        let root = std::env::temp_dir().join(format!("glass-rotation-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let folder = root.join("Errors");
        let first = folder.join("error-0.log");
        for i in 0..4 {
            append(&root, &vec![i; LIMIT as usize - HEADER.len()]).unwrap();
        }
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
        assert_eq!(fs::read(&first).unwrap().last(), Some(&3));
        let alias = root.join("private");
        fs::hard_link(&first, &alias).unwrap();
        assert!(append(&root, b"denied").is_err());
        assert_eq!(fs::metadata(alias).unwrap().len(), LIMIT);
        fs::remove_dir_all(root).unwrap();
    }
}
