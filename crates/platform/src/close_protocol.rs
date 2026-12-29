//! One local exchange for a recent user action. No user-supplied paths, verbs or commands.
#[path = "close_protocol/task.rs"]
pub(crate) mod task;

use std::{
    fs::File,
    io::Read,
    os::windows::io::AsRawHandle,
    path::Path,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HANDLE, HLOCAL, LocalFree, WAIT_TIMEOUT},
        Security::{
            Authorization::ConvertSidToStringSidW, GetTokenInformation, SECURITY_MAX_SID_SIZE,
            TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenUser,
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Pipes::PeekNamedPipe,
            RemoteDesktop::ProcessIdToSessionId,
            SystemInformation::GetTickCount,
            TaskScheduler::{ITaskFolder, ITaskService, TaskScheduler},
            Threading::{
                GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
                WaitForSingleObject,
            },
            Variant::VARIANT,
        },
    },
    core::{BSTR, HSTRING, Owned, PWSTR},
};

pub(crate) const QUEUED: u8 = 0;
pub(crate) const FAILED: u8 = 1;
pub(crate) const STALE: u8 = 3;
pub(crate) const LIFETIME_MS: u32 = 5000;

pub(crate) fn fresh(gesture: u32) -> bool {
    // SAFETY: The uptime clock shares the time base and wrapping of MSG.time.
    unsafe { GetTickCount() }.wrapping_sub(gesture) <= LIFETIME_MS
}

pub(crate) fn task_name(sid: &str) -> String {
    format!("Glass.Close.{sid}")
}

pub(crate) fn tasks() -> windows::core::Result<ITaskFolder> {
    // SAFETY: Called with COM initialized. All connection parameters are empty
    // to use the local scheduler and the current authenticated Windows user.
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let empty = VARIANT::default();
        service.Connect(&empty, &empty, &empty, &empty)?;
        service.GetFolder(&BSTR::from("\\"))
    }
}

pub(crate) fn session(pid: u32) -> Option<u32> {
    let mut id = 0;
    // SAFETY: The output is a writable DWORD.
    unsafe { ProcessIdToSessionId(pid, &mut id) }.ok()?;
    (id != 0).then_some(id)
}

pub(crate) fn pipe_name() -> Option<HSTRING> {
    let id = session(std::process::id())?;
    Some(HSTRING::from(format!(
        r"\\.\pipe\Glass.Desktop.Close.v1.{id}"
    )))
}

fn identity(process: HANDLE) -> Option<(String, bool)> {
    #[repr(C)]
    struct User(TOKEN_USER, [u8; SECURITY_MAX_SID_SIZE as usize]);
    let mut user = User(TOKEN_USER::default(), [0; SECURITY_MAX_SID_SIZE as usize]);
    let mut elevation = TOKEN_ELEVATION::default();
    let mut token = HANDLE::default();
    let mut sid = PWSTR::null();
    // SAFETY: The aligned token buffer owns the SID until conversion, and
    // ConvertSidToStringSidW supplies a terminated LocalAlloc string.
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let token = Owned::new(token);
        GetTokenInformation(
            *token,
            TokenUser,
            Some((&raw mut user).cast()),
            size_of::<User>() as u32,
            &mut 0,
        )
        .ok()?;
        GetTokenInformation(
            *token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut 0,
        )
        .ok()?;
        ConvertSidToStringSidW(user.0.User.Sid, &mut sid).ok()?;
        let value = sid.to_string();
        let _ = LocalFree(Some(HLOCAL(sid.0.cast())));
        Some((value.ok()?, elevation.TokenIsElevated != 0))
    }
}

pub(crate) fn current_sid() -> Option<String> {
    // SAFETY: The process pseudo-handle is borrowed, never closed.
    identity(unsafe { GetCurrentProcess() }).map(|(sid, _)| sid)
}

/// Both processes pin and verify their peer before exchanging any data.
pub(crate) fn peer(pid: u32, image: &Path, elevated: bool) -> Option<Owned<HANDLE>> {
    if pid <= 4 || pid == std::process::id() {
        return None;
    }
    let mut path = [0u16; 512];
    let mut len = path.len() as u32;
    // SAFETY: Query-only noninheritable handle. The bounded output is used
    // only after Windows has reported a successful query and live process.
    unsafe {
        let handle = Owned::new(
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )
            .ok()?,
        );
        if session(pid)? != session(std::process::id())?
            || identity(*handle)? != (current_sid()?, elevated)
        {
            return None;
        }
        QueryFullProcessImageNameW(
            *handle,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        )
        .ok()?;
        let actual = String::from_utf16(path.get(..len as usize)?).ok()?;
        (Path::new(&actual) == image && WaitForSingleObject(*handle, 0) == WAIT_TIMEOUT)
            .then_some(handle)
    }
}

/// The pipe is in nonblocking message mode. Only an exact-length frame is valid.
pub(crate) fn receive<const N: usize>(pipe: &mut File, end: Instant) -> Option<[u8; N]> {
    while Instant::now() < end {
        let mut size = 0;
        // SAFETY: The caller is the only reader. With no output buffer the
        // remaining byte count is the entire first message. An empty
        // nonblocking read can otherwise look like an immediate EOF.
        unsafe {
            PeekNamedPipe(
                HANDLE(pipe.as_raw_handle()),
                None,
                0,
                None,
                None,
                Some(&mut size),
            )
            .ok()?;
        }
        if size != 0 {
            let mut frame = [0u8; N];
            return (size as usize == N && pipe.read(&mut frame).ok()? == N).then_some(frame);
        }
        thread::sleep(Duration::from_millis(5));
    }
    None
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Target {
    pub handle: usize,
    pub pid: u32,
    pub tid: u32,
    pub created: u64,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Request(pub Target, pub u32);

// A fixed wire layout with no borrowed pointers or compiler padding.
impl From<Request> for [u8; 32] {
    fn from(Request(target, time): Request) -> Self {
        let mut frame = [0; 32];
        frame[..4].copy_from_slice(b"GC01");
        frame[4..8].copy_from_slice(&time.to_le_bytes());
        frame[8..16].copy_from_slice(&(target.handle as u64).to_le_bytes());
        frame[16..20].copy_from_slice(&target.pid.to_le_bytes());
        frame[20..24].copy_from_slice(&target.tid.to_le_bytes());
        frame[24..].copy_from_slice(&target.created.to_le_bytes());
        frame
    }
}

impl TryFrom<[u8; 32]> for Request {
    type Error = ();

    fn try_from(frame: [u8; 32]) -> Result<Self, ()> {
        if &frame[..4] != b"GC01" {
            return Err(());
        }
        let time = u32::from_le_bytes(frame[4..8].try_into().unwrap());
        let target = Target {
            handle: usize::try_from(u64::from_le_bytes(frame[8..16].try_into().unwrap()))
                .map_err(|_| ())?,
            pid: u32::from_le_bytes(frame[16..20].try_into().unwrap()),
            tid: u32::from_le_bytes(frame[20..24].try_into().unwrap()),
            created: u64::from_le_bytes(frame[24..].try_into().unwrap()),
        };
        target.valid().then_some(Self(target, time)).ok_or(())
    }
}

impl Target {
    pub(crate) fn valid(self) -> bool {
        self.handle > 1
            && self.handle <= isize::MAX as usize
            && self.handle as u32 != 0xffff
            && self.pid > 4
            && self.pid != std::process::id()
            && self.tid != 0
            && self.created != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_target_ids_and_delayed_requests_fail_closed() {
        let target = Target {
            handle: 333,
            pid: std::process::id() + 1,
            tid: 77,
            created: 4,
        };
        assert!(target.valid());
        let mut frame: [u8; 32] = Request(target, 151).into();
        assert_eq!(Request::try_from(frame), Ok(Request(target, 151)));
        frame[0] = 0;
        assert!(Request::try_from(frame).is_err());
        assert!(Request::try_from([0; 32]).is_err());
        for handle in [0, 1, 0xffff, usize::MAX] {
            assert!(!Target { handle, ..target }.valid());
        }
        assert!(!Target { tid: 0, ..target }.valid());
        assert!(
            !Target {
                created: 0,
                ..target
            }
            .valid()
        );
        assert!(
            !Target {
                pid: std::process::id(),
                ..target
            }
            .valid()
        );
        // SAFETY: GetTickCount does not access any external process.
        let now = unsafe { GetTickCount() };
        assert!(fresh(now));
        assert!(!fresh(now.wrapping_sub(LIFETIME_MS + 1)));
    }
}
