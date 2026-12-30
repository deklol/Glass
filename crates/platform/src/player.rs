//! Explicit player actions. Never forward clipboard text to the shell.
use crate::spotify::valid_playlist_id;
use windows::{
    Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    core::{HSTRING, PCWSTR, w},
};

pub fn open_playlist(id: &str) -> bool {
    if !valid_playlist_id(id) {
        return false;
    }
    let target = HSTRING::from(format!("spotify:playlist:{id}"));
    launch(&target)
}

fn launch(target: &HSTRING) -> bool {
    // SAFETY: The caller constructs a checked Spotify playlist URI without
    // command arguments, clipboard strings or caller-supplied verbs.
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
