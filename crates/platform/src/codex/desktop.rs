//! Observe the packaged Codex app in this logon session, including tray mode.
//! A CLI metadata check must never make the app appear to be running.
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows::{
    Win32::{
        Foundation::{HANDLE, NO_ERROR, WAIT_TIMEOUT},
        Storage::Packaging::Appx::GetPackageFamilyName,
        System::{
            RemoteDesktop::{ProcessIdToSessionId, WTSEnumerateProcessesW, WTSFreeMemory},
            Threading::{
                GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_SYNCHRONIZE, WaitForSingleObject,
            },
        },
    },
    core::{PWSTR, w},
};

#[derive(Default)]
pub struct DesktopProcess(Option<OwnedHandle>);

impl DesktopProcess {
    pub fn running(&mut self) -> bool {
        // SAFETY: A zero-time wait only observes our own process handle.
        if self.0.as_ref().is_some_and(|handle| unsafe {
            WaitForSingleObject(HANDLE(handle.as_raw_handle()), 0) == WAIT_TIMEOUT
        }) {
            return true;
        }
        self.0 = find_app();
        self.0.is_some()
    }
}

fn find_app() -> Option<OwnedHandle> {
    let (mut session, mut count, mut entries) = (0, 0, std::ptr::null_mut());
    // SAFETY: WTS owns the array and UTF-16 names until WTSFreeMemory. No
    // pointers escape the search. No process memory or command line is read.
    unsafe {
        ProcessIdToSessionId(GetCurrentProcessId(), &mut session).ok()?;
        WTSEnumerateProcessesW(None, 0, 1, &mut entries, &mut count).ok()?;
        if entries.is_null() {
            return None;
        }
        let found = std::slice::from_raw_parts(entries, count as usize)
            .iter()
            .filter(|p| {
                p.SessionId == session
                    && !p.pProcessName.is_null()
                    && p.pProcessName.as_wide() == w!("ChatGPT.exe").as_wide()
            })
            .find_map(|p| packaged_app(p.ProcessId));
        WTSFreeMemory(entries.cast());
        found
    }
}

fn packaged_app(pid: u32) -> Option<OwnedHandle> {
    let mut family = [0; 128];
    let mut len = family.len() as u32;
    // SAFETY: Windows writes at most len UTF-16 units. Transfer the successful
    // non-inheritable handle immediately, including on a package mismatch.
    unsafe {
        let raw = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
        .ok()?;
        let handle = OwnedHandle::from_raw_handle(raw.0);
        let status = GetPackageFamilyName(raw, &mut len, Some(PWSTR(family.as_mut_ptr())));
        (status == NO_ERROR
            && family.get(..len.saturating_sub(1) as usize)
                == Some(w!("OpenAI.Codex_2p2nqsd0c76g0").as_wide()))
        .then_some(handle)
    }
}

#[test]
#[ignore = "requires the packaged desktop app running in this logon session"]
fn trial_codex_running_ignores_standalone_cli_processes() {
    let mut app = DesktopProcess::default();
    assert!(app.running());
    assert!(app.running());
    assert!(packaged_app(std::process::id()).is_none());
}
