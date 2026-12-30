//! The refresh token belongs only to this installed package and Windows user.
//! Keep it out of LocalState, settings exports and deployment snapshots.
use super::Outcome;
use std::{
    fmt::Write as _,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    ptr,
};
use windows::{
    ApplicationModel::{Package, PackageSignatureKind},
    Storage::ApplicationData,
    Win32::{
        Foundation::{GENERIC_READ, HANDLE, HLOCAL, LocalFree, RPC_E_CHANGED_MODE},
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY,
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_SHARE_DELETE, FileDispositionInfo, GetFileInformationByHandle,
            SetFileInformationByHandle,
        },
        System::WinRT::{
            RO_INIT_MULTITHREADED, RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize,
        },
    },
    core::PCWSTR,
};

pub(crate) struct Vault {
    file: &'static str,
    valid_client: fn(&str) -> bool,
}

pub(crate) const SPOTIFY: Vault = Vault {
    file: "Glass.Spotify.v1",
    valid_client: crate::spotify::valid_client_id,
};
pub(crate) const GMAIL: Vault = Vault {
    file: "Glass.Gmail.v1",
    valid_client: crate::gmail::valid_client_id,
};
pub(crate) const GMAIL_ALERTS: Vault = Vault {
    file: "Glass.Gmail.Alerts.v1",
    valid_client: crate::gmail::valid_client_id,
};
static STORAGE: Mutex<()> = Mutex::new(());

// Serialize vault changes with cancellation. A late response cannot undo Disconnect.
pub(crate) fn commit(cancel: &AtomicBool, change: impl FnOnce() -> Outcome<()>) -> Outcome<()> {
    let _lock = STORAGE.lock().unwrap_or_else(|err| err.into_inner());
    if cancel.load(Ordering::Acquire) {
        return Err("Request cancelled.");
    }
    change()
}

pub(crate) fn valid_refresh_token(token: &str) -> bool {
    (1..=8192).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_graphic())
}

const LIMIT: usize = 16 * 1024;
pub(crate) const UNAVAILABLE: &str = "Windows could not open the saved sign-in.";
const SESSION_ONLY: &str = "Connected for this session only.";
const INVALID: &str = "Saved sign-in is unavailable. Connect again.";

/// Requires a WinRT apartment and the expected Glass package family.
pub(crate) fn installed_cache(family: &str) -> Option<PathBuf> {
    let package = Package::Current().ok()?;
    if package.IsDevelopmentMode().ok()?
        || package.SignatureKind().ok()? == PackageSignatureKind::None
        || package.Id().ok()?.FamilyName().ok()? != family
    {
        return None;
    }
    let path = ApplicationData::Current()
        .ok()?
        .LocalCacheFolder()
        .ok()?
        .Path()
        .ok()?;
    let folder = PathBuf::from(path.to_os_string());
    if !folder.ends_with(Path::new(family).join("LocalCache")) {
        return None;
    }
    crate::files::local_directory(&folder).ok()?;
    Some(folder)
}

impl Vault {
    pub(crate) fn refresh_form(&self, client: &str, token: &str) -> Outcome<String> {
        if !(self.valid_client)(client) || !valid_refresh_token(token) {
            return Err(INVALID);
        }
        let mut form = format!("grant_type=refresh_token&client_id={client}&refresh_token=");
        for byte in token.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                form.push(char::from(byte));
            } else {
                write!(&mut form, "%{byte:02X}").expect("writing to String");
            }
        }
        Ok(form)
    }

    fn location(&self) -> Outcome<Option<(PathBuf, String)>> {
        let Some(family) = crate::package_family().ok_or(UNAVAILABLE)? else {
            return Ok(None);
        };
        // SAFETY: The worker may be fresh or already running in the UI's STA.
        // Balance only a successful initialization, after dropping all WinRT objects.
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED).or_else(|e| {
                if e.code() == RPC_E_CHANGED_MODE {
                    RoInitialize(RO_INIT_SINGLETHREADED)
                } else {
                    Err(e)
                }
            })
        }
        .map_err(|_| UNAVAILABLE)?;
        let path = installed_cache(&family).map(|folder| folder.join(self.file));
        // SAFETY: Matching successful RoInitialize above on the same thread.
        unsafe { RoUninitialize() };
        Ok(Some((path.ok_or(UNAVAILABLE)?, family)))
    }

    fn binding(&self, family: &str, client: &str) -> Outcome<String> {
        if !(self.valid_client)(client) {
            return Err(INVALID);
        }
        Ok(format!("{}\0{family}\0{client}", self.file))
    }
}

// DPAPI returns a LocalAlloc buffer. Wipe even a malformed plaintext on error.
struct Buffer(CRYPT_INTEGER_BLOB);

impl Drop for Buffer {
    fn drop(&mut self) {
        if !self.0.pbData.is_null() {
            // SAFETY: This owns the successful output and its reported byte count.
            unsafe {
                for i in 0..self.0.cbData as usize {
                    self.0.pbData.add(i).write_volatile(0);
                }
                let _ = LocalFree(Some(HLOCAL(self.0.pbData.cast())));
            }
        }
    }
}

impl Buffer {
    fn bytes(&self) -> Outcome<&[u8]> {
        let len = self.0.cbData as usize;
        if self.0.pbData.is_null() || !(1..=LIMIT).contains(&len) {
            return Err(INVALID);
        }
        // SAFETY: This borrow cannot outlive the owned DPAPI result.
        Ok(unsafe { std::slice::from_raw_parts(self.0.pbData, len) })
    }
}

enum Operation {
    Seal,
    Open,
}

fn transform(op: Operation, data: &[u8], context: &str) -> Outcome<Buffer> {
    let blob = |bytes: &[u8]| CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let source = blob(data);
    let extra = blob(context.as_bytes());
    let mut result = CRYPT_INTEGER_BLOB::default();
    // SAFETY: Both bounded byte slices remain readable for this synchronous
    // call. DPAPI writes only the result. No machine-wide key or UI is used.
    unsafe {
        match op {
            Operation::Seal => CryptProtectData(
                &source,
                PCWSTR::null(),
                Some(&extra),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut result,
            ),
            Operation::Open => CryptUnprotectData(
                &source,
                None,
                Some(&extra),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut result,
            ),
        }
    }
    .map_err(|_| INVALID)?;
    Ok(Buffer(result))
}

fn check(info: &BY_HANDLE_FILE_INFORMATION) -> Outcome<usize> {
    if info.nNumberOfLinks != 1
        || info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT.0 | FILE_ATTRIBUTE_DIRECTORY.0)
            != 0
        || info.nFileSizeHigh != 0
        || info.nFileSizeLow as usize > LIMIT
    {
        return Err(UNAVAILABLE);
    }
    Ok(info.nFileSizeLow as usize)
}

fn existing(path: &Path, access: u32) -> Outcome<Option<(File, usize)>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Ok(_) => crate::files::check_path(path, true).map_err(|_| UNAVAILABLE)?,
        Err(_) => return Err(UNAVAILABLE),
    }
    let file = File::options()
        .access_mode(access)
        .share_mode(FILE_SHARE_DELETE.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .map_err(|_| UNAVAILABLE)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: Validate the exact file handle retained through the operation.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
        .map_err(|_| UNAVAILABLE)?;
    Ok(Some((file, check(&info)?)))
}

impl Vault {
    pub(crate) fn load(&self, client_id: &str) -> Outcome<Option<String>> {
        let Some((path, family)) = self.location()? else {
            return Ok(None);
        };
        let Some((mut file, len)) = existing(&path, GENERIC_READ.0)? else {
            return Ok(None);
        };
        if len == 0 {
            return Err(INVALID);
        }
        let mut ciphertext = vec![0; len];
        file.read_exact(&mut ciphertext).map_err(|_| UNAVAILABLE)?;
        let secret = transform(
            Operation::Open,
            &ciphertext,
            &self.binding(&family, client_id)?,
        )?;
        let token = std::str::from_utf8(secret.bytes()?).map_err(|_| INVALID)?;
        if !valid_refresh_token(token) {
            return Err(INVALID);
        }
        Ok(Some(token.to_owned()))
    }

    pub(crate) fn save(&self, client_id: &str, refresh_token: &str) -> Outcome<()> {
        if !valid_refresh_token(refresh_token) {
            return Err(INVALID);
        }
        let (path, family) = self
            .location()
            .map_err(|_| SESSION_ONLY)?
            .ok_or(SESSION_ONLY)?;
        let context = self.binding(&family, client_id)?;
        let sealed = transform(Operation::Seal, refresh_token.as_bytes(), &context)
            .map_err(|_| SESSION_ONLY)?;
        let bytes = sealed.bytes().map_err(|_| SESSION_ONLY)?;
        let _original = existing(&path, GENERIC_READ.0).map_err(|_| SESSION_ONLY)?;
        let nonce = crate::service_web::random_token().map_err(|_| SESSION_ONLY)?;
        let pending = path.with_file_name(format!("{}.{nonce}.tmp", self.file));
        let mut file = File::options()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(&pending)
            .map_err(|_| SESSION_ONLY)?;
        let write = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        if write.and_then(|()| fs::rename(&pending, &path)).is_err() {
            let _ = fs::remove_file(&pending);
            return Err(SESSION_ONLY);
        }
        Ok(())
    }

    pub(crate) fn clear(&self) -> Outcome<()> {
        let Some((path, _)) = self.location()? else {
            return Ok(());
        };
        let Some((file, _)) = existing(&path, GENERIC_READ.0 | DELETE.0)? else {
            return Ok(());
        };
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: Delete on close through the checked single-link handle. Never
        // resolve a second file by name after validation.
        unsafe {
            SetFileInformationByHandle(
                HANDLE(file.as_raw_handle()),
                FileDispositionInfo,
                ptr::from_ref(&disposition).cast(),
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        }
        .map_err(|_| "Could not forget the saved sign-in. Try again.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "uses Windows user protection in memory with synthetic input only"]
    fn synthetic_spotify_grant_round_trips_in_memory() {
        let data = b"synthetic-grant";
        let context = SPOTIFY
            .binding("Glass.Desktop_test", &"a".repeat(32))
            .unwrap();
        let sealed = transform(Operation::Seal, data, &context).unwrap();
        let stored = sealed.bytes().unwrap();
        assert_ne!(stored, data);
        let restored = transform(Operation::Open, stored, &context).unwrap();
        assert_eq!(restored.bytes().unwrap(), data);
        let other = SPOTIFY
            .binding("Glass.Desktop_test", &"b".repeat(32))
            .unwrap();
        assert!(transform(Operation::Open, stored, &other).is_err());
    }

    #[test]
    fn a_different_app_or_publisher_gets_a_different_context() {
        let client = "a".repeat(32);
        let context = SPOTIFY.binding("Glass.Desktop_test", &client).unwrap();
        assert_ne!(
            context,
            SPOTIFY.binding("Glass.Desktop_other", &client).unwrap()
        );
        assert_ne!(
            context,
            SPOTIFY
                .binding("Glass.Desktop_test", &"b".repeat(32))
                .unwrap()
        );
        assert!(SPOTIFY.binding("Glass.Desktop_test", "invalid").is_err());
        let google = "123456789012-abcd.apps.googleusercontent.com";
        assert_eq!(
            context,
            format!("Glass.Spotify.v1\0Glass.Desktop_test\0{client}")
        );
        assert!(SPOTIFY.binding("Glass.Desktop_test", google).is_err());
        assert!(GMAIL.binding("Glass.Desktop_test", &client).is_err());
        let gmail = GMAIL.binding("Glass.Desktop_test", google).unwrap();
        assert_ne!(context, gmail);
        assert_ne!(
            gmail,
            GMAIL_ALERTS.binding("Glass.Desktop_test", google).unwrap()
        );
        assert!(gmail.starts_with("Glass.Gmail.v1\0"));
    }

    #[test]
    fn only_single_link_bounded_regular_files_are_accepted() {
        let mut info = BY_HANDLE_FILE_INFORMATION {
            nNumberOfLinks: 1,
            nFileSizeLow: LIMIT as u32,
            ..Default::default()
        };
        assert_eq!(check(&info), Ok(LIMIT));
        info.nFileSizeLow += 1;
        assert!(check(&info).is_err());
        info.nFileSizeLow = 12;
        info.nFileSizeHigh = 1;
        assert!(check(&info).is_err());
        info.nFileSizeHigh = 0;
        info.nNumberOfLinks = 2;
        assert!(check(&info).is_err());
        info.nNumberOfLinks = 1;
        for flag in [FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT] {
            info.dwFileAttributes = flag.0;
            assert!(check(&info).is_err());
        }
    }
}
