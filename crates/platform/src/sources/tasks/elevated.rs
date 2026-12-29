//! Normal windows receive WM_CLOSE directly. Only a genuine input event and an
//! access denial may request the installed, one-window, user-authorised action.
use super::{Owner, Window, queue_close};
use crate::close_protocol::{self as protocol, FAILED, QUEUED, STALE, Target};
use std::{
    env,
    fs::File,
    io::Write,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError, sync_channel},
    thread,
    time::{Duration, Instant},
};
use windows::{
    ApplicationModel::{Package, PackageSignatureKind},
    Win32::{
        Foundation::{
            ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING, FILETIME, HANDLE, HWND, LPARAM,
            WAIT_TIMEOUT, WPARAM,
        },
        Security::{
            GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation, WinTrust::*,
        },
        Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
        System::{
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_NOWAIT,
                PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE,
            },
            TaskScheduler::TASK_RUN_USE_SESSION_ID,
            Threading::{
                GetCurrentProcess, GetProcessTimes, IsProcessCritical, OpenProcess,
                OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
                WaitForSingleObject,
            },
            Variant::VARIANT,
            WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize},
        },
        UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE},
    },
    core::{BOOL, BSTR, HSTRING, Owned, PCWSTR},
};

const NOT_ENABLED: &str = "Enable administrator window closing in Glass Setup.";
const UNAVAILABLE: &str = "Windows protected this window. Close it from the app.";
const UNTRUSTED: &str = "Glass could not verify the installed close helper.";
const ERROR: &str = "Administrator close unavailable. Check the app directly.";
const CHANGED: &str = "Window changed or is no longer available.";
#[derive(Default)]
pub struct CloseRequests(Option<Receiver<&'static str>>);

impl CloseRequests {
    /// Read only when the user opens removal review on the packaged UI's STA.
    /// If inspection fails, let setup check before removing its signed helper.
    pub fn needs_setup_for_removal() -> bool {
        let (Some(sid), Ok(folder)) = (protocol::current_sid(), protocol::tasks()) else {
            return true;
        };
        let name = BSTR::from(protocol::task_name(&sid));
        // SAFETY: This only looks up the signed-in user's task by name.
        let result = unsafe { folder.GetTask(&name) };
        !matches!(result, Err(e) if e.code() == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult())
    }

    pub fn pending(&self) -> bool {
        self.0.is_some()
    }

    pub fn poll(&mut self) -> Option<&'static str> {
        let message = match self.0.as_ref()?.try_recv() {
            Ok(message) => message,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => ERROR,
        };
        self.0 = None;
        Some(message)
    }

    pub fn request(&mut self, window: &Window) -> Result<(), String> {
        // Hold the process across verification, the ordinary post and any retry. A failed pin must never prevent a normal close.
        let process = pin(window.owner.process);
        queue_close(
            window.checked_target(),
            |hwnd| {
                // SAFETY: Only the verified top-level window receives a parameterless close.
                unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }
            },
            || {
                if self.pending() {
                    return Err("Another administrator window is still closing.".into());
                }
                if !crate::session::available()
                    || crate::guardian::lost_parent()
                    || !eligible(window.id, window.owner, crate::packaged())
                {
                    return Err(UNAVAILABLE.into());
                }
                let gesture = crate::window::take_close_gesture().ok_or(UNAVAILABLE)?;
                let process = process.ok_or(UNAVAILABLE)?;
                let window = window.clone();
                let (send, receive) = sync_channel(1);
                thread::Builder::new()
                    .name("Glass close request".into())
                    .spawn(move || {
                        let result =
                            request_admin(&window, HANDLE(process.as_raw_handle()), gesture);
                        let _ = send.send(result);
                    })
                    .map_err(|_| ERROR)?;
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

fn request_admin(window: &Window, process: HANDLE, gesture: u32) -> &'static str {
    let Some(created) = creation_time(process) else {
        return UNAVAILABLE;
    };
    // SAFETY: This fresh worker owns and balances one STA. No UI thread waits.
    if unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.is_err() {
        return ERROR;
    }
    let result = exchange(window, process, created, gesture);
    // SAFETY: All COM objects have been dropped on this thread.
    unsafe { RoUninitialize() };
    match result {
        Ok(code) => outcome(code),
        Err(reason) => reason,
    }
}

fn start_task(path: &Path) -> Option<()> {
    let user = protocol::current_sid()?;
    let folder = protocol::tasks().ok()?;
    // SAFETY: The caller owns the STA. Only start an administrator-owned task
    // with a single verified sibling executable, no command line or parameters.
    unsafe {
        let task = folder
            .GetTask(&BSTR::from(protocol::task_name(&user)))
            .ok()?;
        let session = i32::try_from(protocol::session(std::process::id())?).ok()?;
        if !task.Enabled().ok()?.as_bool()
            || !protocol::task::matches_install(&task, &user, path.to_str()?).ok()?
        {
            return None;
        }
        task.RunEx(
            &VARIANT::default(),
            TASK_RUN_USE_SESSION_ID.0,
            session,
            &BSTR::new(),
        )
        .ok()?;
        Some(())
    }
}

fn open_server(name: &HSTRING) -> Result<File, &'static str> {
    // SAFETY: A single non-inheritable local pipe exists only for this click.
    // Refuse existing instances and remote clients. File owns the handle.
    let raw = unsafe {
        CreateNamedPipeW(
            name,
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS | PIPE_NOWAIT,
            1,
            128,
            128,
            0,
            None,
        )
    };
    if raw.is_invalid() {
        return Err(ERROR);
    }
    // SAFETY: Unique ownership of the newly created synchronous pipe.
    Ok(unsafe { File::from_raw_handle(raw.0) })
}

fn wait_for_client(pipe: &File, end: Instant, gesture: u32) -> Result<u32, &'static str> {
    let raw = HANDLE(pipe.as_raw_handle());
    let mut pid = 0;
    // SAFETY: Nonblocking connect on the owned server handle. A successful first
    // call can just put it in listening mode. Require the actual client's PID.
    unsafe {
        loop {
            if Instant::now() >= end || !protocol::fresh(gesture) {
                return Err(CHANGED);
            }
            match ConnectNamedPipe(raw, None) {
                Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => break,
                Err(e) if e.code() != ERROR_PIPE_LISTENING.to_hresult() => return Err(ERROR),
                _ => thread::sleep(Duration::from_millis(5)),
            }
        }
        GetNamedPipeClientProcessId(raw, &mut pid).map_err(|_| ERROR)?;
    }
    Ok(pid)
}

fn exchange(
    window: &Window,
    process: HANDLE,
    created: u64,
    gesture: u32,
) -> Result<u8, &'static str> {
    let package = Package::Current().map_err(|_| UNTRUSTED)?;
    if package.SignatureKind().map_err(|_| UNTRUSTED)? == PackageSignatureKind::None
        || package.IsDevelopmentMode().map_err(|_| UNTRUSTED)?
    {
        return Err(UNTRUSTED);
    }
    let directory = package.InstalledPath().map_err(|_| UNTRUSTED)?;
    let root = PathBuf::from(directory.to_os_string());
    let path = helper_path(&root, &env::current_exe().map_err(|_| UNTRUSTED)?).ok_or(UNTRUSTED)?;
    let (file, _) = crate::files::open_local_file(&path).map_err(|_| UNTRUSTED)?;
    if !trusted_helper(&HSTRING::from(path.as_os_str()), &file) {
        return Err(UNTRUSTED);
    }
    let target = Target {
        handle: window.id as usize,
        pid: window.owner.process,
        tid: window.owner.thread,
        created,
    };
    if !target.valid() || !protocol::fresh(gesture) || window.validated().is_none() {
        return Err(CHANGED);
    }
    let name = protocol::pipe_name().ok_or(ERROR)?;
    let mut pipe = open_server(&name)?;
    let end = Instant::now() + Duration::from_millis(u64::from(protocol::LIFETIME_MS));
    start_task(&path).ok_or(NOT_ENABLED)?;
    let pid = wait_for_client(&pipe, end, gesture)?;
    let _peer = protocol::peer(pid, &path, true).ok_or(UNTRUSTED)?;
    if crate::guardian::lost_parent() || window.validated().is_none()
        || !protocol::fresh(gesture)
        // SAFETY: The worker holds the original process handle until the reply.
        || unsafe { WaitForSingleObject(process, 0) } != WAIT_TIMEOUT
    {
        return Err(CHANGED);
    }
    let frame: [u8; 32] = protocol::Request(target, gesture).into();
    if pipe.write(&frame).ok() != Some(frame.len()) {
        return Err(ERROR);
    }
    let [code] = protocol::receive(&mut pipe, end).ok_or(ERROR)?;
    Ok(code)
}

fn outcome(code: u8) -> &'static str {
    match code {
        QUEUED => "",
        STALE => CHANGED,
        FAILED => ERROR,
        _ => UNTRUSTED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_shot_local_pipe_preserves_message_boundaries_and_reply() {
        use windows::Win32::{
            Foundation::{GENERIC_READ, GENERIC_WRITE},
            Storage::FileSystem::{
                CreateFileW, FILE_SHARE_MODE, OPEN_EXISTING, SECURITY_ANONYMOUS,
                SECURITY_SQOS_PRESENT,
            },
            System::{
                Pipes::{GetNamedPipeServerProcessId, SetNamedPipeHandleState},
                SystemInformation::GetTickCount,
            },
        };
        // No actual task, elevated process or desktop. The client opens and
        // closes asynchronously, just like the installed helper.
        let name = HSTRING::from(format!(r"\\.\pipe\Glass.Test.Close.{}", std::process::id()));
        let mut server = open_server(&name).unwrap();
        assert!(open_server(&name).is_err());
        let end = Instant::now() + Duration::from_secs(2);
        // SAFETY: The clock query doesn't access a window or user data.
        let gesture = unsafe { GetTickCount() };
        let client = thread::spawn(move || {
            let mut pid = 0;
            // SAFETY: Own the new handle. Restrict impersonation and use a
            // local, nonblocking message pipe with our test process only.
            let mut client = unsafe {
                let raw = CreateFileW(
                    &name,
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    FILE_SHARE_MODE(0),
                    None,
                    OPEN_EXISTING,
                    SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
                    None,
                )
                .unwrap();
                let client = File::from_raw_handle(raw.0);
                GetNamedPipeServerProcessId(raw, &mut pid).unwrap();
                SetNamedPipeHandleState(
                    raw,
                    Some(&(PIPE_READMODE_MESSAGE | PIPE_NOWAIT)),
                    None,
                    None,
                )
                .unwrap();
                client
            };
            assert_eq!(pid, std::process::id());
            assert_eq!(protocol::receive(&mut client, end), Some([9; 32]));
            client.write_all(&[STALE]).unwrap();
            client.write_all(&[QUEUED, QUEUED]).unwrap();
        });
        assert_eq!(
            wait_for_client(&server, end, gesture),
            Ok(std::process::id())
        );
        thread::sleep(Duration::from_millis(20));
        server.write_all(&[9; 32]).unwrap();
        assert_eq!(protocol::receive(&mut server, end), Some([STALE]));
        // Even a valid success byte cannot prefix an oversized reply.
        assert_eq!(protocol::receive::<1>(&mut server, end), None);
        client.join().unwrap();
    }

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
            (QUEUED, ""),
            (FAILED, ERROR),
            (2, UNTRUSTED),
            (STALE, CHANGED),
            (7, UNTRUSTED),
        ] {
            let (sender, receiver) = sync_channel(1);
            let mut requests = CloseRequests(Some(receiver));
            assert!(requests.poll().is_none() && requests.pending());
            sender.send(outcome(code)).unwrap();
            assert_eq!(requests.poll(), Some(text));
            assert!(!requests.pending() && requests.poll().is_none());
        }
    }
}
