//! Only a verified WM_CLOSE refusal can reach the packaged, single-use helper.
use super::{Owner, Window, queue_close};
use std::{
    env,
    fs::File,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError, sync_channel},
    thread,
};
use windows::{
    ApplicationModel::{Package, PackageSignatureKind},
    Win32::{
        Foundation::{
            ERROR_CANCELLED, FILETIME, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
        },
        Security::{
            GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation, WinTrust::*,
        },
        System::{
            Threading::{
                GetCurrentProcess, GetExitCodeProcess, GetProcessTimes, INFINITE,
                IsProcessCritical, OpenProcess, OpenProcessToken,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
            },
            WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize},
        },
        UI::{
            Shell::{
                SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
                ShellExecuteExW,
            },
            WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL, WM_CLOSE},
        },
    },
    core::{BOOL, HRESULT, HSTRING, Owned, PCWSTR, w},
};

const UNAVAILABLE: &str =
    "Windows denied access. Administrator close is unavailable for this window.";
const UNTRUSTED: &str = "Glass could not verify the installed close helper.";
const CANCELLED: &str = "Administrator close cancelled.";
const FAILED: &str = "Administrator close failed. Check the app directly.";
const STALE: &str = "Window changed or is no longer available for administrator close.";

#[derive(Default)]
pub struct CloseRequests(Option<Receiver<&'static str>>);

impl CloseRequests {
    pub fn pending(&self) -> bool {
        self.0.is_some()
    }

    pub fn poll(&mut self) -> Option<&'static str> {
        let message = match self.0.as_ref()?.try_recv() {
            Ok(message) => message,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => FAILED,
        };
        self.0 = None;
        Some(message)
    }

    pub fn request(&mut self, window: &Window) -> Result<(), String> {
        if self.pending() {
            return Err("Finish the current administrator close first.".into());
        }
        // Hold the process across verification, the ordinary post and any consent
        // dialogs. A failed pin must never prevent a normal close.
        let process = pin(window.owner.process);
        queue_close(
            window.checked_target(),
            |hwnd| {
                // SAFETY: Only the verified top-level window receives a parameterless close.
                unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }
            },
            || {
                if !eligible(window.id, window.owner, crate::packaged()) {
                    return Err(UNAVAILABLE.into());
                }
                let process = process.ok_or(UNAVAILABLE)?;
                let window = window.clone();
                let (send, receive) = sync_channel(1);
                thread::Builder::new()
                    .name("Glass close request".into())
                    .spawn(move || {
                        let result = request_admin(&window, HANDLE(process.as_raw_handle()));
                        let _ = send.send(result);
                    })
                    .map_err(|_| FAILED)?;
                self.0 = Some(receive);
                Ok(())
            },
        )
    }
}

fn eligible(id: isize, owner: Owner, packaged: Option<bool>) -> bool {
    packaged == Some(true)
        && id > 1
        && id as u32 != 0xffff
        && owner.process > 4
        && owner.process != std::process::id()
        && owner.thread != 0
}

fn pin(pid: u32) -> Option<OwnedHandle> {
    // SAFETY: Transfer the unique, non-inheritable query handle to the worker.
    unsafe {
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
        .ok()?;
        Some(OwnedHandle::from_raw_handle(handle.0))
    }
}

pub(crate) fn is_elevated(process: HANDLE) -> Option<bool> {
    let mut token = HANDLE::default();
    let mut elevation = TOKEN_ELEVATION::default();
    let mut length = 0;
    // SAFETY: The caller owns the process. Own and close the returned token,
    // and accept only the requested fixed-size token information.
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let token = Owned::new(token);
        GetTokenInformation(
            *token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        )
        .ok()?;
    }
    (length as usize == size_of::<TOKEN_ELEVATION>()).then_some(elevation.TokenIsElevated != 0)
}

fn creation_time(process: HANDLE) -> Option<u64> {
    let mut critical = BOOL::default();
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: Both handles are live for the queries. Every output is independent.
    unsafe {
        IsProcessCritical(process, &mut critical).ok()?;
        if critical.as_bool() || is_elevated(GetCurrentProcess())? || !is_elevated(process)? {
            return None;
        }
        GetProcessTimes(process, &mut start, &mut end, &mut kernel, &mut user).ok()?;
    }
    let created = (u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime);
    (created != 0).then_some(created)
}

fn helper_path(root: &Path, executable: &Path) -> Option<PathBuf> {
    crate::files::drive(root)?;
    (root
        .parent()?
        .file_name()?
        .eq_ignore_ascii_case("WindowsApps")
        && executable.parent()? == root
        && executable.file_name()?.eq_ignore_ascii_case("glass.exe"))
    .then(|| root.join("glass-close.exe"))
}

fn trusted_helper(path: &HSTRING, file: &File) -> bool {
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path.as_ptr()),
        hFile: HANDLE(file.as_raw_handle()),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut policy = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: No UI or state requested. The file, path and structures outlive verification.
    unsafe { WinVerifyTrust(HWND::default(), &mut policy, (&raw mut data).cast()) == 0 }
}

fn request_admin(window: &Window, process: HANDLE) -> &'static str {
    let Some(created) = creation_time(process) else {
        return UNAVAILABLE;
    };
    // SAFETY: Fresh worker owns this apartment. Release all COM objects before
    // balancing the successful initialization and waiting for the helper.
    if unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.is_err() {
        return FAILED;
    }
    let result = launch(window, process, created);
    // SAFETY: The worker initialized this apartment exactly once above.
    unsafe { RoUninitialize() };
    let child = match result {
        Ok(child) => child,
        Err(message) => return message,
    };
    let mut code = 0;
    // SAFETY: Only this worker waits on the owned helper handle. Do not retry
    // a request while the user may still be reading the confirmation.
    unsafe {
        if WaitForSingleObject(*child, INFINITE) != WAIT_OBJECT_0
            || GetExitCodeProcess(*child, &mut code).is_err()
        {
            return FAILED;
        }
    }
    outcome(code)
}

fn launch(window: &Window, process: HANDLE, created: u64) -> Result<Owned<HANDLE>, &'static str> {
    let package = Package::Current().map_err(|_| UNTRUSTED)?;
    if package.SignatureKind().map_err(|_| UNTRUSTED)? == PackageSignatureKind::None {
        return Err(UNTRUSTED);
    }
    let directory = package.InstalledPath().map_err(|_| UNTRUSTED)?;
    let root = PathBuf::from(directory.to_os_string());
    let path = helper_path(&root, &env::current_exe().map_err(|_| UNTRUSTED)?).ok_or(UNTRUSTED)?;
    // Reject redirects and deny writes or deletion through the ShellExecute call.
    let (file, _) = crate::files::open_local_file(&path).map_err(|_| UNTRUSTED)?;
    let path = HSTRING::from(path.as_os_str());
    if !trusted_helper(&path, &file) {
        return Err(UNTRUSTED);
    }
    let args = HSTRING::from(format!(
        "{} {} {} {}",
        window.id as usize, window.owner.process, window.owner.thread, created
    ));
    let mut request = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(path.as_ptr()),
        lpDirectory: PCWSTR(directory.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: The worker pins the target and all call inputs. Request only the
    // verified executable with four decimal identifiers, never shell commands.
    unsafe {
        if window.validated().is_none() || WaitForSingleObject(process, 0) != WAIT_TIMEOUT {
            return Err(STALE);
        }
        if let Err(error) = ShellExecuteExW(&mut request) {
            if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
                return Err(CANCELLED);
            }
            crate::diagnostics::failure("close.launch", i64::from(error.code().0));
            return Err(FAILED);
        }
        if request.hProcess.is_invalid() {
            return Err(FAILED);
        }
        Ok(Owned::new(request.hProcess))
    }
}

fn outcome(code: u32) -> &'static str {
    match code {
        0 => "Close request queued. The app may ask you to save.",
        2 => CANCELLED,
        3 => STALE,
        _ => FAILED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Read-only check of a locally signed Glass binary and optional elevated test owner"]
    fn trial_offline_trust_and_target_preflight() {
        let path = PathBuf::from(env::var_os("GLASS_VERIFICATION_FILE").unwrap());
        let (file, _) = crate::files::open_local_file(&path).unwrap();
        assert!(trusted_helper(&HSTRING::from(path.as_os_str()), &file));
        if let Ok(pid) = env::var("GLASS_VERIFICATION_PID") {
            let process = pin(pid.parse().unwrap()).unwrap();
            assert!(creation_time(HANDLE(process.as_raw_handle())).is_some());
        }
    }

    #[test]
    fn invalid_and_unpackaged_targets_cannot_start_the_helper() {
        let owner = Owner {
            process: std::process::id() + 6,
            thread: 7,
        };
        assert!(eligible(12, owner, Some(true)));
        for id in [0, 1, -1, 0xffff] {
            assert!(!eligible(id, owner, Some(true)));
        }
        for process in [0, 4, std::process::id()] {
            assert!(!eligible(12, Owner { process, ..owner }, Some(true)));
        }
        assert!(!eligible(12, Owner { thread: 0, ..owner }, Some(true)));
        assert!(!eligible(12, owner, Some(false)));
        assert!(!eligible(12, owner, None));
    }

    #[test]
    fn helper_is_fixed_beside_the_packaged_desktop() {
        let root = Path::new(r"C:\Program Files\WindowsApps\Glass.Desktop_Test");
        assert_eq!(
            helper_path(root, &root.join("glass.exe")),
            Some(root.join("glass-close.exe"))
        );
        assert!(helper_path(root, &root.join("other.exe")).is_none());
        assert!(helper_path(root, Path::new(r"C:\Temp\glass.exe")).is_none());
        let temp = Path::new(r"C:\Temp");
        assert!(helper_path(temp, &temp.join("glass.exe")).is_none());
    }

    #[test]
    fn consume_one_result_and_allow_another_request_even_after_failure() {
        for (code, text) in [
            (0, "queued"),
            (1, FAILED),
            (2, CANCELLED),
            (3, STALE),
            (7, FAILED),
        ] {
            let (sender, receiver) = sync_channel(1);
            let mut requests = CloseRequests(Some(receiver));
            assert!(requests.poll().is_none() && requests.pending());
            sender.send(outcome(code)).unwrap();
            assert!(requests.poll().unwrap().contains(text));
            assert!(!requests.pending() && requests.poll().is_none());
        }
    }
}
