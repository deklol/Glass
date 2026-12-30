//! Explicit clipboard commands. Never subscribe to clipboard changes or persist data.
mod history;
pub use history::{ColourFormat, Entry, copy_colour, history, remove, select};

use std::{os::windows::ffi::OsStrExt, path::Path};
use windows::{
    Win32::{
        Foundation::{HANDLE, HGLOBAL, HWND},
        System::{DataExchange::*, Memory::*, Ole::CF_HDROP},
        UI::{
            Input::KeyboardAndMouse::GetActiveWindow,
            Shell::DROPFILES,
            WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE},
        },
    },
    core::{Owned, w},
};
const UNICODE_TEXT: u32 = 13;

pub fn paste_text() -> Option<String> {
    // SAFETY: Read at most 2048 UTF-16 units and a terminator from a locked text allocation.
    // Copy before unlocking, and leave ownership with the clipboard.
    unsafe {
        OpenClipboard(None).ok()?;
        let read = || {
            let memory = HGLOBAL(GetClipboardData(UNICODE_TEXT).ok()?.0);
            let units = (GlobalSize(memory) / 2).min(2049);
            let ptr = std::ptr::NonNull::new(GlobalLock(memory).cast::<u16>())?;
            let data = std::slice::from_raw_parts(ptr.as_ptr(), units);
            let result = data
                .iter()
                .position(|&x| x == 0)
                .and_then(|n| String::from_utf16(&data[..n]).ok());
            let _ = GlobalUnlock(memory);
            result
        };
        let text = read();
        CloseClipboard().ok()?;
        text
    }
}

fn encode(text: &str) -> Option<Vec<u16>> {
    if text.is_empty() || text.contains('\0') || text.len() > 8192 {
        return None;
    }
    let data: Vec<_> = text.encode_utf16().take(2049).chain([0]).collect();
    (data.len() <= 2049).then_some(data)
}

fn allocation(data: &[u16]) -> Option<Owned<HGLOBAL>> {
    // SAFETY: The movable allocation is exactly the slice size and remains
    // exclusively ours through the copy and unlock.
    unsafe {
        let memory = Owned::new(GlobalAlloc(GMEM_MOVEABLE, size_of_val(data)).ok()?);
        let ptr = std::ptr::NonNull::new(GlobalLock(*memory).cast::<u16>())?;
        ptr.as_ptr()
            .copy_from_nonoverlapping(data.as_ptr(), data.len());
        let _ = GlobalUnlock(*memory);
        Some(memory)
    }
}

/// Opaque change token only. Zero means access could not be confirmed.
pub fn sequence() -> u32 {
    // SAFETY: Read-only system metadata, without opening the clipboard.
    unsafe { GetClipboardSequenceNumber() }
}

fn check_sequence(expected: u32, current: u32) -> Result<(), String> {
    if expected == 0 || current != expected {
        return Err("Clipboard changed or unavailable. Try again.".into());
    }
    Ok(())
}

fn publish<const N: usize>(
    owner: HWND,
    expected: u32,
    formats: [(u32, Owned<HGLOBAL>); N],
) -> Result<(), String> {
    // SAFETY: Caller keeps the owner alive. All buffers are prepared before
    // OpenClipboard. Windows takes each allocation only on successful transfer.
    unsafe {
        OpenClipboard(Some(owner)).map_err(|_| "Clipboard busy. Try again.")?;
        let result = (|| {
            check_sequence(expected, sequence())?;
            EmptyClipboard().map_err(|_| "Windows refused clipboard access.")?;
            for (format, memory) in formats {
                SetClipboardData(format, Some(HANDLE(memory.0)))
                    .map_err(|_| "Could not publish all clipboard formats.")?;
                std::mem::forget(memory);
            }
            Ok(())
        })();
        CloseClipboard().map_err(|_| "Could not close the clipboard.")?;
        result
    }
}

pub fn copy_selection(text: &str) -> bool {
    let Some(memory) = encode(text).and_then(|data| allocation(&data)) else {
        return false;
    };
    // SAFETY: Query this UI thread's active window without changing focus.
    let owner = unsafe { GetActiveWindow() };
    !owner.is_invalid() && publish(owner, sequence(), [(UNICODE_TEXT, memory)]).is_ok()
}

fn file_drop(path: &Path) -> Vec<u16> {
    // DROPFILES followed by one double-NUL-terminated UTF-16 file list.
    let mut data = vec![0; size_of::<DROPFILES>() / 2];
    data[0] = size_of::<DROPFILES>() as u16;
    data[std::mem::offset_of!(DROPFILES, fWide) / 2] = 1;
    data.extend(path.as_os_str().encode_wide().chain([0, 0]));
    data
}

/// Call on the capture worker. File drops are immediately rendered and
/// deliberately omit text, URLs and delayed rendering callbacks.
pub fn copy_file(path: &Path) -> Result<(), String> {
    let expected = sequence();
    let _file = crate::files::open_local_file(path)?;
    publish_private(expected, u32::from(CF_HDROP.0), &file_drop(path))
}

// ShareX file copies and converted colours are intended for one explicit paste.
// Prepare both privacy flags before publishing any content.
fn publish_private(expected: u32, format: u32, data: &[u16]) -> Result<(), String> {
    // SAFETY: Both system format names are static, NUL-terminated strings.
    let (history, cloud) = unsafe {
        (
            RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")),
            RegisterClipboardFormatW(w!("CanUploadToCloudClipboard")),
        )
    };
    if history == 0 || cloud == 0 {
        return Err("Clipboard privacy formats are unavailable.".into());
    }
    let allocate = |data: &[u16]| allocation(data).ok_or("Could not prepare the clipboard.");
    let formats = [
        (history, allocate(&[0, 0])?),
        (cloud, allocate(&[0, 0])?),
        (format, allocate(data)?),
    ];
    publish_from_worker(expected, formats)
}

/// Clear only the item confirmed by the user. Never clear history.
pub fn clear_current(expected: u32) -> Result<(), String> {
    publish_from_worker(expected, [])
}

fn publish_from_worker<const N: usize>(
    expected: u32,
    formats: [(u32, Owned<HGLOBAL>); N],
) -> Result<(), String> {
    // SAFETY: The worker owns this message-only system window until the
    // clipboard closes. It cannot appear on the desktop or take focus.
    unsafe {
        let owner = CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            None,
            Default::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
        .map_err(|_| "Could not create the clipboard owner.")?;
        let copied = publish(owner, expected, formats);
        let _ = DestroyWindow(owner);
        copied
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_requires_a_known_unchanged_sequence() {
        assert!(check_sequence(17, 17).is_ok());
        for (expected, current) in [(0, 0), (0, 1), (1, 0), (1, 2), (u32::MAX, 1)] {
            assert!(check_sequence(expected, current).is_err());
        }
    }

    #[test]
    fn shell_drop_contains_a_single_unicode_path_and_no_text_format() {
        for path in [r"C:\Captures\party 🥳.png", r"D:\Case A\录屏.mp4"] {
            let encoded = file_drop(Path::new(path));
            assert_eq!(&encoded[..10], &[20, 0, 0, 0, 0, 0, 0, 0, 1, 0]);
            assert_eq!(
                encoded[10..],
                path.encode_utf16().chain([0, 0]).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn unicode_clipboard_data_has_exactly_one_terminator() {
        assert_eq!(encode("A🌙"), Some(vec![65, 0xd83c, 0xdf19, 0]));
        assert_eq!(encode("a\0b"), None);
        assert_eq!(encode(""), None);
        assert!(encode(&"🌙".repeat(1024)).is_some());
        assert!(encode(&"🌙".repeat(1025)).is_none());
    }
}
