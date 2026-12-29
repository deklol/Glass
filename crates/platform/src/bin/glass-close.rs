//! Single-use, explicitly confirmed close request. No state or private IPC.
#![windows_subsystem = "windows"]

use std::{env, ffi::OsStr, path::Path, process::ExitCode, ptr, str::FromStr};
use windows::{
    Win32::{
        Foundation::{FILETIME, HANDLE, HWND, LPARAM, LUID, WAIT_TIMEOUT, WPARAM},
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        Security::{
            GetLengthSid, GetTokenInformation, IsValidSid, SECURITY_MAX_SID_SIZE, TOKEN_ELEVATION,
            TOKEN_QUERY, TOKEN_STATISTICS, TOKEN_USER, TokenElevation, TokenSessionId,
            TokenStatistics, TokenUser,
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED,
                COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx, CoUninitialize,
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
            Shell::{IVirtualDesktopManager, VirtualDesktopManager},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, HSTRING, Owned, PWSTR, w},
};

const QUEUED: u8 = 0;
const FAILED: u8 = 1;
const CANCELLED: u8 = 2;
const STALE: u8 = 3;

#[derive(Clone, Copy, PartialEq)]
struct Target {
    handle: usize,
    pid: u32,
    tid: u32,
    created: u64,
}

fn decimal<T: FromStr>(arg: &OsStr) -> Option<T> {
    let text = arg.to_str()?;
    if text.starts_with('0') || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn parse(args: &[std::ffi::OsString]) -> Option<Target> {
    let [handle, pid, tid, created] = args else {
        return None;
    };
    let target = Target {
        handle: decimal(handle)?,
        pid: decimal(pid)?,
        tid: decimal(tid)?,
        created: decimal(created)?,
    };
    // No broadcast, pseudo-window, kernel or self targets.
    (target.handle > 1
        && target.handle <= isize::MAX as usize
        && target.handle as u32 != 0xffff
        && target.pid > 4
        && target.pid != std::process::id())
    .then_some(target)
}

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
    let mut title = [0u16; 258];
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

fn confirm(window: &Window) -> Option<bool> {
    let message = HSTRING::from(format!(
        "Ask this administrator window to close?\n\nWindow: {}\nProgram: {}\nProcess ID: {}\n\nThe app may ask you to save your work.",
        window.title, window.image, window.target.pid
    ));
    // SAFETY: Fixed dialog title and buttons. The bounded window strings
    // remain live until the user dismisses the modal dialog. Cancel is default.
    match unsafe {
        MessageBoxW(
            None,
            &message,
            w!("Glass — Confirm window close"),
            MB_OKCANCEL | MB_DEFBUTTON2 | MB_ICONWARNING | MB_SETFOREGROUND,
        )
    } {
        IDOK => Some(true),
        IDCANCEL => Some(false),
        _ => None,
    }
}

fn request(
    target: Target,
    mut read: impl FnMut() -> Option<Window>,
    ask: impl FnOnce(&Window) -> Option<bool>,
    post: impl FnOnce() -> bool,
) -> u8 {
    let Some(before) = read().filter(|w| w.target == target) else {
        return STALE;
    };
    match ask(&before) {
        None => FAILED,
        Some(false) => CANCELLED,
        Some(true) if read().as_ref() != Some(&before) => STALE,
        Some(true) if post() => QUEUED,
        Some(true) => FAILED,
    }
}

fn close(target: Target, login: &Login) -> Option<u8> {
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
            confirm,
            || PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok(),
        ))
    }
}

fn main() -> ExitCode {
    let Some(target) = parse(&env::args_os().skip(1).collect::<Vec<_>>()) else {
        return ExitCode::FAILURE;
    };
    // SAFETY: The current process pseudo-handle is borrowed. Balance a successful
    // STA initialisation on this same thread after the manager has been released.
    unsafe {
        let Some(login) = elevated_login(GetCurrentProcess()) else {
            return ExitCode::FAILURE;
        };
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_err() {
            return ExitCode::FAILURE;
        }
        let code = close(target, &login).unwrap_or(STALE);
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
    fn arguments_are_exact_and_dialog_text_cannot_inject_lines() {
        let valid = ["432", "4294967294", "915", "6474"].map(Into::into);
        assert!(parse(&valid).is_some());
        assert!(parse(&valid[1..]).is_none());
        for invalid in [
            "0",
            "1",
            "65535",
            "-1",
            "+34",
            "3;4",
            "0x20",
            "12 ",
            "18446744073709551616",
        ] {
            let mut args = valid.clone();
            args[0] = invalid.into();
            assert!(parse(&args).is_none());
        }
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
                request(TARGET, || reads.next(), |_| Some(true), || panic!()),
                STALE
            );
        }
        assert_eq!(
            request(
                Target { pid: 1, ..TARGET },
                || Some(window()),
                |_| panic!(),
                || panic!()
            ),
            STALE
        );
    }

    #[test]
    fn cancel_and_failures_never_fall_through_to_a_second_post() {
        for (answer, expected) in [(Some(false), CANCELLED), (None, FAILED)] {
            assert_eq!(
                request(TARGET, || Some(window()), |_| answer, || panic!()),
                expected
            );
        }
        for (sent, expected) in [(true, QUEUED), (false, FAILED)] {
            let mut reads = 0;
            let mut posts = 0;
            assert_eq!(
                request(
                    TARGET,
                    || {
                        reads += 1;
                        Some(window())
                    },
                    |_| Some(true),
                    || {
                        posts += 1;
                        sent
                    }
                ),
                expected
            );
            assert_eq!((reads, posts), (2, 1));
        }
    }
}
