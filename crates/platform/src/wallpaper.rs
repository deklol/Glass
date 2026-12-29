//! Read a user-selected preset for the preview. No desktop settings are written.

use crate::files;
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, sync::Arc};
use windows::Win32::{
    System::SystemInformation::GetWindowsDirectoryW,
    UI::WindowsAndMessaging::{
        SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    },
};

pub fn load(name: &str) -> Result<Arc<[u8]>, String> {
    let path = match name {
        "Ronda" => current()?,
        "Dawn" => stock(r"ThemeC\img28.jpg")?,
        "Glow" => stock(r"ThemeA\img21.jpg")?,
        "Bloom" => stock(r"Windows\img19.jpg")?,
        _ => return Err("Unknown wallpaper preset.".into()),
    };
    let bytes = files::picture(&path)?;
    files::readable_picture(&bytes)
        .then_some(bytes)
        .ok_or_else(|| "Windows could not decode the wallpaper within the image limits.".into())
}

fn stock(relative: &'static str) -> Result<PathBuf, String> {
    let mut root = [0u16; 260];
    // SAFETY: The slice bounds the write. Reject failure and truncation
    // before using the returned length, which excludes the terminator.
    let length = unsafe { GetWindowsDirectoryW(Some(&mut root)) } as usize;
    if length == 0 || length >= root.len() {
        return Err("Windows wallpaper folder unavailable.".into());
    }
    Ok(PathBuf::from(OsString::from_wide(&root[..length]))
        .join(r"Web\Wallpaper")
        .join(relative))
}

fn current() -> Result<PathBuf, String> {
    let mut path = vec![0u16; 32_768];
    // SAFETY: The read-only query writes at most the supplied number of
    // UTF-16 units. No pointer is retained after the call.
    unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            path.len() as u32,
            Some(path.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .map_err(|_| "Windows could not report the current wallpaper.")?;
    let end = path
        .iter()
        .position(|&c| c == 0)
        .ok_or("Wallpaper path too long.")?;
    let file = PathBuf::from(OsString::from_wide(&path[..end]));
    if !file.extension().is_some_and(|ext| {
        ["jpg", "jpeg", "png"]
            .iter()
            .any(|kind| ext.eq_ignore_ascii_case(kind))
    }) {
        return Err("The current wallpaper is not an available JPEG or PNG file.".into());
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_paths_and_unknown_labels_before_accessing_windows() {
        for name in [
            "",
            "Custom",
            r"..\img19.jpg",
            r"C:\picture.png",
            "Bloom.jpg",
        ] {
            assert!(load(name).is_err());
        }
    }
}
