mod accessibility;
pub mod alerts;
pub mod catalog;
pub mod clipboard;
mod close_protocol;
pub mod codex;
mod composition;
pub mod diagnostics;
pub mod discord;
mod drawing;
pub mod files;
pub mod gaming;
pub mod gmail;
pub mod guardian;
pub mod hardware;
pub mod pill_feed;
pub mod player;
pub mod public_web;
mod service_web;
pub mod session;
pub mod sharex;
pub mod sources;
pub mod spotify;
pub mod startup;
mod text;
pub use text::text_width;
mod thumbnails;
pub mod updates;
pub mod wallpaper;
mod window;

use std::{mem::size_of, process::ExitCode};
pub use window::{Display, GlowSource, Host, Monitor, Overlay, SetupPage};
use windows::UI::ViewManagement::{UIColorType, UISettings};

use windows::{
    Win32::{
        System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW},
    },
    core::{HSTRING, w},
};

fn light_theme() -> bool {
    UISettings::new()
        .and_then(|s| s.GetColorValue(UIColorType::Background))
        .is_ok_and(|color| u16::from(color.R) + u16::from(color.G) + u16::from(color.B) > 382)
}

/// Total and available physical memory in bytes. No process enumeration.
pub fn physical_memory() -> Option<(u64, u64)> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: The buffer is correctly sized and remains writable for this call.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some((status.ullTotalPhys, status.ullAvailPhys))
}

fn glass_family(name: &[u16]) -> bool {
    const PREFIX: &str = "Glass.Desktop_";
    name.len() == PREFIX.len() + 13
        && name[..PREFIX.len()]
            .iter()
            .copied()
            .eq(PREFIX.encode_utf16())
        && name[PREFIX.len()..]
            .iter()
            .all(|&ch| u8::try_from(ch).is_ok_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

#[test]
fn desktop_launch_requires_the_glass_package_family() {
    let matches = |name: &str| glass_family(&name.encode_utf16().collect::<Vec<_>>());
    assert!(matches("Glass.Desktop_0123456789abc"));
    assert!(!matches("Other.Desktop_0123456789abc"));
    assert!(!matches("Glass.Desktop_Test_0123456789abc"));
    assert!(!matches("Glass.Desktop_"));
}

pub fn packaged() -> Option<bool> {
    package_family().map(|family| family.is_some())
}

fn package_family() -> Option<Option<String>> {
    use windows::Win32::{
        Foundation::{APPMODEL_ERROR_NO_PACKAGE, NO_ERROR},
        Storage::Packaging::Appx::GetCurrentPackageFamilyName,
    };
    let mut family = [0u16; 128];
    let mut len = family.len() as u32;
    let name = windows::core::PWSTR(family.as_mut_ptr());
    // SAFETY: Windows writes at most len UTF-16 units, including the terminator.
    match unsafe { GetCurrentPackageFamilyName(&mut len, Some(name)) } {
        APPMODEL_ERROR_NO_PACKAGE => Some(None),
        NO_ERROR if glass_family(family.get(..len.checked_sub(1)? as usize)?) => {
            Some(Some(String::from_utf16(&family[..len as usize - 1]).ok()?))
        }
        _ => None,
    }
}

/// Do not silently fall back to a different settings store on identity errors.
pub fn settings_folder() -> Option<std::path::PathBuf> {
    use windows::Storage::ApplicationData;
    if let Some(path) = diagnostics::settings_folder() {
        return Some(path);
    }
    let folder = match packaged()? {
        false => std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Glass"),
        true => {
            let path = ApplicationData::Current()
                .ok()?
                .LocalFolder()
                .ok()?
                .Path()
                .ok()?;
            std::path::PathBuf::from(path.to_os_string())
        }
    };
    folder.is_absolute().then_some(folder)
}

pub fn preview<A: Host>(app: impl FnOnce() -> A) -> ExitCode {
    match package_family() {
        Some(Some(family)) => {
            diagnostics::production(&family);
            return guardian::packaged(app).unwrap_or_else(|error| {
                diagnostics::failure("desktop.failure", error.raw_os_error().unwrap_or(-1).into());
                ExitCode::FAILURE
            });
        }
        Some(None) => {}
        None => return ExitCode::FAILURE,
    }
    let trial = match diagnostics::Trial::start(std::env::args_os().skip(1)) {
        Ok(trial) => trial,
        Err(_) => return ExitCode::from(2),
    };
    if let Some(trial) = trial {
        let result = window::run(app);
        return trial
            .finish(result.err().map(|e| e.code().0))
            .unwrap_or(ExitCode::from(2));
    }
    match window::run(app) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let message = HSTRING::from(format!("Glass encountered an error.\n{error}"));
            // SAFETY: Both strings remain live until the modal dialog returns.
            unsafe { MessageBoxW(None, &message, w!("Glass"), MB_ICONERROR) };
            ExitCode::FAILURE
        }
    }
}
