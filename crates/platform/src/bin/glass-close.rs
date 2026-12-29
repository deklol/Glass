//! A signed on-demand close adapter. Only setup can change the permission.
#![windows_subsystem = "windows"]

#[path = "../close_protocol.rs"]
mod close_protocol;
#[path = "glass-close/registration.rs"]
mod registration;

use close_protocol::{self as protocol, FAILED, QUEUED, Request, STALE, Target};
use std::{
    env,
    fs::File,
    io::Write,
    os::windows::io::FromRawHandle,
    path::{Path, PathBuf},
    process::ExitCode,
    ptr,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{
            FILETIME, GENERIC_READ, GENERIC_WRITE, HANDLE, HWND, LPARAM, LUID, WAIT_TIMEOUT, WPARAM,
        },
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        Security::{
            GetLengthSid, GetTokenInformation, IsValidSid, SECURITY_MAX_SID_SIZE, TOKEN_ELEVATION,
            TOKEN_QUERY, TOKEN_STATISTICS, TOKEN_USER, TokenElevation, TokenSessionId,
            TokenStatistics, TokenUser,
        },
        Storage::{
            FileSystem::{
                CreateFileW, FILE_SHARE_MODE, OPEN_EXISTING, SECURITY_ANONYMOUS,
                SECURITY_SQOS_PRESENT,
            },
            Packaging::Appx::{
                GetPackageFullName, GetPackagePathByFullName, GetStagedPackageOrigin,
                PackageOrigin, PackageOrigin_DeveloperSigned, PackageOrigin_LineOfBusiness,
                PackageOrigin_Store,
            },
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED,
                COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
                CoUninitialize,
            },
            Pipes::{
                GetNamedPipeServerProcessId, PIPE_NOWAIT, PIPE_READMODE_MESSAGE,
                SetNamedPipeHandleState,
            },
            Threading::{
                GetCurrentProcess, GetProcessIdOfThread, GetProcessTimes, IsProcessCritical,
                OpenProcess, OpenProcessToken, OpenThread, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
                THREAD_QUERY_LIMITED_INFORMATION, THREAD_SYNCHRONIZE, WaitForSingleObject,
            },
        },
        UI::{
            Input::KeyboardAndMouse::IsWindowEnabled,
            Shell::{
                FOLDERID_ProgramFiles, IVirtualDesktopManager, KF_FLAG_DONT_VERIFY,
                SHGetKnownFolderPath, VirtualDesktopManager,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, HSTRING, Owned, PWSTR},
};

#[derive(PartialEq)]
struct Login {
    user: Vec<u8>,
    logon: LUID,
    session: u32,
}

fn elevated_login(process: HANDLE) -> Option<Login> {
    #[repr(C)]
    struct User(TOKEN_USER, [u8; SECURITY_MAX_SID_SIZE as usize]);
    let mut user = User(TOKEN_USER::default(), [0; SECURITY_MAX_SID_SIZE as usize]);
    let mut stats = TOKEN_STATISTICS::default();
    let mut elevation = TOKEN_ELEVATION::default();
    let mut session = 0u32;
    let mut token = HANDLE::default();
    // SAFETY: Each query writes its matching structure to aligned local storage.
    // The SID points into User and is copied before that storage goes away.
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let token = Owned::new(token);
        macro_rules! read {
            ($kind:ident, $value:ident) => {
                GetTokenInformation(
                    *token,
                    $kind,
                    Some((&raw mut $value).cast()),
                    size_of_val(&$value) as u32,
                    &mut 0,
                )
                .ok()?
            };
        }
        read!(TokenElevation, elevation);
        read!(TokenSessionId, session);
        if elevation.TokenIsElevated == 0 || session == 0 {
            return None;
        }
        read!(TokenStatistics, stats);
        read!(TokenUser, user);
        let sid = user.0.User.Sid;
        if sid.is_invalid() || !IsValidSid(sid).as_bool() {
            return None;
        }
        Some(Login {
            user: std::slice::from_raw_parts(sid.0.cast::<u8>(), GetLengthSid(sid) as usize)
                .to_vec(),
            logon: stats.AuthenticationId,
            session,
        })
    }
}

#[derive(PartialEq)]
struct Window {
    target: Target,
    image: String,
    title: String,
}

fn display_text(units: &[u16]) -> Option<String> {
    let text = String::from_utf16(units).ok()?;
    if text.trim().is_empty() || text.chars().any(|c| {
        c.is_control() || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    }) {
        return None;
    }
    Some(text)
}

fn inspect(
    hwnd: HWND,
    process: HANDLE,
    thread: HANDLE,
    login: &Login,
    desktop: &IVirtualDesktopManager,
) -> Option<Window> {
    let mut pid = 0;
    let mut shell = 0;
    let mut critical = BOOL::default();
    let mut cloaked = 0u32;
    let [mut created, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    let mut image = [0u16; 512];
    let mut length = image.len() as u32;
    let mut title = [0u16; 1025];
    // SAFETY: Borrowed handles stay owned through the request. Windows writes
    // only to these local buffers. Recheck ownership after COM can pump messages.
    unsafe {
        if !desktop
            .IsWindowOnCurrentVirtualDesktop(hwnd)
            .ok()?
            .as_bool()
            || GetSystemMetrics(SM_SHUTTINGDOWN) != 0
            || GetWindowThreadProcessId(GetShellWindow(), Some(&mut shell)) == 0
            || GetAncestor(hwnd, GA_ROOT) != hwnd
            || hwnd == GetDesktopWindow()
            || !IsWindowVisible(hwnd).as_bool()
            || !IsWindowEnabled(hwnd).as_bool()
            || GetWindow(hwnd, GW_OWNER).is_ok()
            || GetWindowLongW(hwnd, GWL_STYLE) as u32 & (WS_CHILD.0 | WS_SYSMENU.0) != WS_SYSMENU.0
            || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0)
                != 0
        {
            return None;
        }
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            ptr::from_mut(&mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
        .ok()?;
        IsProcessCritical(process, &mut critical).ok()?;
        if cloaked != 0 || critical.as_bool() || elevated_login(process)? != *login {
            return None;
        }
        GetProcessTimes(process, &mut created, &mut exit, &mut kernel, &mut user).ok()?;
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(image.as_mut_ptr()),
            &mut length,
        )
        .ok()?;
        let image = display_text(image.get(..length as usize)?)?;
        let path = Path::new(&image);
        if !path.is_absolute()
            || !path.extension()?.eq_ignore_ascii_case("exe")
            || ["explorer", "glass", "glass-close"].iter().any(|s| {
                path.file_stem()
                    .is_some_and(|stem| stem.eq_ignore_ascii_case(s))
            })
        {
            return None;
        }
        let count = GetWindowTextW(hwnd, &mut title) as usize;
        if count >= title.len() - 1 {
            return None;
        }
        let title = display_text(&title[..count])?;
        let tid = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == shell
            || GetProcessIdOfThread(thread) != pid
            || WaitForSingleObject(thread, 0) != WAIT_TIMEOUT
            || WaitForSingleObject(process, 0) != WAIT_TIMEOUT
        {
            return None;
        }
        Some(Window {
            target: Target {
                handle: hwnd.0 as usize,
                pid,
                tid,
                created: u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime),
            },
            image,
            title,
        })
    }
}

// Registration and dispatch are only valid from an actual signed MSIX under
// the protected WindowsApps directory. Never accept a caller-supplied path.
fn installed_directory() -> Option<PathBuf> {
    let image = env::current_exe().ok()?;
    let dir = image.parent()?;
    let full = dir.file_name()?.to_str()?;
    if !full.starts_with(concat!(
        "Glass.Desktop_",
        env!("CARGO_PKG_VERSION"),
        ".0_x64__"
    )) || image.file_name()? != "glass-close.exe"
    {
        return None;
    }
    let name = HSTRING::from(full);
    let mut origin = PackageOrigin::default();
    let mut path = [0u16; 512];
    let mut len = path.len() as u32;
    // SAFETY: Query the current user's registered package. Copy the system
    // folder path before freeing the allocation from the shell.
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DONT_VERIFY, None).ok()?;
        let root = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast()));
        if dir.parent()? != PathBuf::from(root.ok()?).join("WindowsApps")
            || GetPackagePathByFullName(&name, &mut len, Some(PWSTR(path.as_mut_ptr()))).is_err()
            || GetStagedPackageOrigin(&name, &mut origin).is_err()
        {
            return None;
        }
    }
    let registered = String::from_utf16(path.get(..len.checked_sub(1)? as usize)?).ok()?;
    if dir != Path::new(&registered)
        || ![
            PackageOrigin_Store,
            PackageOrigin_LineOfBusiness,
            PackageOrigin_DeveloperSigned,
        ]
        .contains(&origin)
        || [dir, &image, &dir.join("glass.exe")]
            .into_iter()
            .any(|part| {
                use std::os::windows::fs::MetadataExt;
                part.symlink_metadata()
                    .map_or(true, |m| m.file_attributes() & 0x400 != 0)
            })
    {
        return None;
    }
    Some(dir.to_path_buf())
}

fn same_package(ui: HANDLE, dir: &Path) -> Option<()> {
    let mut name = [0u16; 256];
    let mut len = name.len() as u32;
    // SAFETY: Pinned UI process and a writable counted UTF-16 buffer.
    unsafe { GetPackageFullName(ui, &mut len, Some(PWSTR(name.as_mut_ptr()))) }
        .ok()
        .ok()?;
    let actual = String::from_utf16(name.get(..len.checked_sub(1)? as usize)?).ok()?;
    (actual == dir.file_name()?.to_str()?).then_some(())
}

fn serve(dir: &Path, login: &Login) -> Option<u8> {
    let name = protocol::pipe_name()?;
    let mode = PIPE_READMODE_MESSAGE | PIPE_NOWAIT;
    let mut pid = 0;
    // SAFETY: Never expose this token to a pipe server. Anonymous SQOS is set
    // before opening the endpoint. Verify the exact server process before I/O.
    let (mut pipe, peer) = unsafe {
        let raw = CreateFileW(
            &name,
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_MODE(0),
            None,
            OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
            None,
        )
        .ok()?;
        let pipe = File::from_raw_handle(raw.0);
        GetNamedPipeServerProcessId(raw, &mut pid).ok()?;
        let peer = protocol::peer(pid, &dir.join("glass.exe"), false)?;
        same_package(*peer, dir)?;
        SetNamedPipeHandleState(raw, Some(&mode), None, None).ok()?;
        (pipe, peer)
    };
    let end = Instant::now() + Duration::from_millis(u64::from(protocol::LIFETIME_MS));
    let Request(target, gesture) =
        Request::try_from(protocol::receive::<32>(&mut pipe, end)?).ok()?;
    let live = || {
        protocol::fresh(gesture)
            // SAFETY: The signed sibling's handle remains pinned for the transaction.
            && unsafe { WaitForSingleObject(*peer, 0) } == WAIT_TIMEOUT
    };
    let status = if live() {
        close(target, login, live).unwrap_or(STALE)
    } else {
        STALE
    };
    pipe.write_all(&[status]).ok()?;
    Some(status)
}

fn request(
    target: Target,
    mut read: impl FnMut() -> Option<Window>,
    live: impl FnOnce() -> bool,
    post: impl FnOnce() -> bool,
) -> u8 {
    let Some(before) = read().filter(|w| w.target == target) else {
        return STALE;
    };
    if read().as_ref() != Some(&before) || !live() {
        return STALE;
    }
    if post() { QUEUED } else { FAILED }
}

fn close(target: Target, login: &Login, live: impl FnOnce() -> bool) -> Option<u8> {
    let hwnd = HWND(target.handle as *mut _);
    // SAFETY: Open query/synchronisation handles only. Keep them and the
    // current apartment's desktop manager alive until the single post returns.
    unsafe {
        let process = Owned::new(
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                target.pid,
            )
            .ok()?,
        );
        let thread = Owned::new(
            OpenThread(
                THREAD_QUERY_LIMITED_INFORMATION | THREAD_SYNCHRONIZE,
                false,
                target.tid,
            )
            .ok()?,
        );
        let desktop = CoCreateInstance(
            &VirtualDesktopManager,
            None,
            CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER,
        )
        .ok()?;
        Some(request(
            target,
            || inspect(hwnd, *process, *thread, login, &desktop),
            live,
            || PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok(),
        ))
    }
}

fn dispatch() -> Option<u8> {
    // SAFETY: Current process pseudo-handle is borrowed only.
    let login = elevated_login(unsafe { GetCurrentProcess() })?;
    let dir = installed_directory()?;
    let args: Vec<_> = env::args_os().skip(1).take(3).collect();
    match args.as_slice() {
        [] => serve(&dir, &login),
        [action, sid] if action == "--enable" || action == "--disable" => {
            registration::configure(action == "--enable", sid.to_str()?).then_some(QUEUED)
        }
        _ => None,
    }
}

fn main() -> ExitCode {
    // SAFETY: Balance the successful STA initialization after all interfaces drop.
    unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_err() {
            return ExitCode::FAILURE;
        }
        let code = dispatch().unwrap_or(FAILED);
        CoUninitialize();
        ExitCode::from(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: Target = Target {
        handle: 432,
        pid: 813,
        tid: 915,
        created: 6474,
    };

    fn window() -> Window {
        Window {
            target: TARGET,
            image: "App.exe".into(),
            title: "Document".into(),
        }
    }

    #[test]
    fn unsafe_window_metadata_cannot_qualify() {
        for unsafe_name in [" ", "title\nOK", "x\u{202e}txt.exe", "truncated\0"] {
            assert!(display_text(&unsafe_name.encode_utf16().collect::<Vec<_>>()).is_none());
        }
    }

    #[test]
    fn mismatched_or_changed_target_never_posts() {
        for change in 0..6 {
            let mut next = window();
            match change {
                0 => next.target.handle += 1,
                1 => next.target.pid += 1,
                2 => next.target.tid += 1,
                3 => next.target.created += 1,
                4 => next.image.push('x'),
                _ => next.title.push('x'),
            }
            let mut reads = [window(), next].into_iter();
            assert_eq!(
                request(TARGET, || reads.next(), || true, || panic!()),
                STALE
            );
        }
        assert_eq!(
            request(
                Target { pid: 1, ..TARGET },
                || Some(window()),
                || panic!(),
                || panic!()
            ),
            STALE
        );
    }

    #[test]
    fn expired_or_disconnected_request_cannot_trigger_a_post() {
        assert_eq!(
            request(TARGET, || Some(window()), || false, || panic!()),
            STALE
        );
        for (sent, result) in [(true, QUEUED), (false, FAILED)] {
            let mut posts = 0;
            let mut reads = 0;
            assert_eq!(
                request(
                    TARGET,
                    || {
                        reads += 1;
                        Some(window())
                    },
                    || true,
                    || {
                        posts += 1;
                        sent
                    }
                ),
                result
            );
            assert_eq!((reads, posts), (2, 1));
        }
    }
}
