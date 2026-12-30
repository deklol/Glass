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
#[cfg(feature = "offscreen-fixtures")]
pub use drawing::render_fixture;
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

// Set once by the standalone desktop entry point in both supervisor and child.
// Never use the working directory, a shared preview profile, or MSIX LocalState.
static PORTABLE_DATA: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

fn portable_data(exe: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    use std::io::{Error, ErrorKind};

    let root = exe
        .parent()
        .ok_or_else(|| Error::other("Missing application folder"))?;
    files::local_directory(root).map_err(Error::other)?;
    let data = root.join("Data");
    match std::fs::create_dir(&data) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err),
    }
    files::local_directory(&data).map_err(Error::other)?;
    Ok(data)
}

fn init_portable() -> std::io::Result<()> {
    let data = portable_data(&std::env::current_exe()?)?;
    PORTABLE_DATA
        .set(data.clone())
        .map_err(|_| std::io::Error::other("Already started"))?;
    diagnostics::local_errors(data);
    Ok(())
}

#[test]
fn portable_data_stays_next_to_the_executable_and_rejects_a_file() {
    let root = std::env::temp_dir().join(format!("glass-portable-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let exe = root.join("Glass-Portable.exe");
    let data = root.join("Data");
    std::fs::write(&data, "existing").unwrap();
    assert!(portable_data(&exe).is_err());
    assert_eq!(std::fs::read_to_string(&data).unwrap(), "existing");
    std::fs::remove_file(&data).unwrap();
    assert_eq!(portable_data(&exe).unwrap(), data);
    assert_eq!(portable_data(&exe).unwrap(), data);
    std::fs::remove_dir(data).unwrap();
    std::fs::remove_dir(root).unwrap();
}

/// Do not silently fall back to a different settings store on identity errors.
pub fn settings_folder() -> Option<std::path::PathBuf> {
    use windows::Storage::ApplicationData;
    if let Some(folder) = PORTABLE_DATA.get() {
        return Some(folder.clone());
    }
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
            return guardian::desktop(app, true).unwrap_or_else(|error| {
                diagnostics::failure("desktop.failure", error.raw_os_error().unwrap_or(-1).into());
                ExitCode::FAILURE
            });
        }
        Some(None) if cfg!(feature = "portable") => {
            return guardian::desktop(app, false).unwrap_or_else(|error| {
                diagnostics::failure("portable.failure", error.raw_os_error().unwrap_or(-1).into());
                if std::env::args_os().len() > 1 { return ExitCode::FAILURE; }
                let message = HSTRING::from(format!(
                    "Glass Portable could not start.\n{error}\n\nExtract it to a writable local folder and run as a normal user."
                ));
                // SAFETY: Both strings remain live until the modal dialog returns.
                unsafe { MessageBoxW(None, &message, w!("Glass Portable"), MB_ICONERROR) };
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
