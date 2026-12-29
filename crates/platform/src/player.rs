//! Explicit player actions. Never forward clipboard text to the shell.
use crate::spotify::valid_playlist_id;
use windows::{
    Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    core::{HSTRING, PCWSTR, w},
};

/// The installed guide is covered by the package signature and needs no web server.
pub fn open_guide(section: &str) -> bool {
    if !matches!(section, "spotify" | "discord" | "gmail" | "codex") {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let path = exe.with_file_name("accounts.html");
    let path = if path.is_file() {
        path
    } else if cfg!(debug_assertions) {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/accounts.html")
    } else {
        return false;
    };
    if !path.is_file() {
        return false;
    }
    let Ok(path) = std::fs::canonicalize(path) else {
        return false;
    };
    let Some(path) = path.to_str() else {
        return false;
    };
    let local = path.strip_prefix(r"\\?\").unwrap_or(path);
    if local.as_bytes().get(1) != Some(&b':') {
        return false;
    }
    let encoded = local
        .replace('\\', "/")
        .replace('%', "%25")
        .replace(' ', "%20")
        .replace('#', "%23");
    let url = HSTRING::from(format!("file:///{encoded}#{section}"));
    launch(&url) || launch(&HSTRING::from(local))
}

pub fn open_playlist(id: &str) -> bool {
    if !valid_playlist_id(id) {
        return false;
    }
    let target = HSTRING::from(format!("spotify:playlist:{id}"));
    launch(&target)
}

fn launch(target: &HSTRING) -> bool {
    // SAFETY: The callers construct a fixed local help path or a checked playlist
    // URI. No command arguments, clipboard strings or caller-supplied verbs.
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

pub use crate::clipboard::paste_text;
