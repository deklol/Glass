//! Resolve each extended desktop once per topology change. Only the digest of
//! the device path crosses into preferences, never the path or the HMONITOR.
use super::{
    Display,
    overlay::{Screen, surface_bounds},
};
use std::time::Duration;
use windows::{
    Win32::{
        Devices::Display::*,
        Foundation::{E_FAIL, ERROR_INSUFFICIENT_BUFFER, RECT},
        Graphics::Gdi::{
            DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, HMONITOR,
            MONITORINFO, MONITORINFOEXW,
        },
        Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash},
        UI::WindowsAndMessaging::MONITORINFOF_PRIMARY,
    },
    core::{PCWSTR, Result},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Monitor {
    pub display: Display,
    pub key: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
}

struct Target {
    source: String,
    path: String,
    name: String,
}

fn text(value: &[u16]) -> String {
    let end = value.iter().position(|&c| c == 0).unwrap_or(value.len());
    String::from_utf16_lossy(&value[..end]).trim().to_owned()
}

fn target(path: &DISPLAYCONFIG_PATH_INFO) -> Option<Target> {
    let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
            adapterId: path.sourceInfo.adapterId,
            id: path.sourceInfo.id,
        },
        ..Default::default()
    };
    let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        },
        ..Default::default()
    };
    // SAFETY: Each header is the first field of the matching sized C structure.
    // The returned strings are copied out before either structure goes away.
    unsafe {
        if DisplayConfigGetDeviceInfo(&mut source.header) != 0
            || DisplayConfigGetDeviceInfo(&mut target.header) != 0
        {
            return None;
        }
    }
    let path = text(&target.monitorDevicePath);
    (!path.is_empty()).then(|| Target {
        source: text(&source.viewGdiDeviceName),
        path,
        name: text(&target.monitorFriendlyDeviceName),
    })
}

fn active_targets() -> Vec<Target> {
    // A cable can move between the size query and the snapshot. Retry only
    // that race. Remote sessions may have no physical display paths at all.
    for _ in 0..3 {
        let (mut paths, mut modes) = (0, 0);
        let flags = QDC_ONLY_ACTIVE_PATHS;
        // SAFETY: The counts are writable. Both arrays have the requested
        // capacity and outlive the synchronous call. No topology is requested.
        unsafe {
            if GetDisplayConfigBufferSizes(flags, &mut paths, &mut modes).is_err() {
                break;
            }
            let mut links = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
            let mut data = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
            let result = QueryDisplayConfig(
                flags,
                &mut paths,
                links.as_mut_ptr(),
                &mut modes,
                data.as_mut_ptr(),
                None,
            );
            if result == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            if result.is_ok() {
                return links
                    .iter()
                    .take(paths as usize)
                    .filter_map(target)
                    .collect();
            }
        }
        break;
    }
    Vec::new()
}

fn identity(source: &str, targets: &[Target]) -> Result<(String, String)> {
    // Cloned targets share one interactive desktop. Pick the same member
    // regardless of the order returned by the driver.
    let device = targets
        .iter()
        .filter(|t| t.source.eq_ignore_ascii_case(source))
        .min_by_key(|t| &t.path);
    let name = device
        .map(|t| &t.name)
        .filter(|name| !name.is_empty() && !name.contains(char::is_control))
        .cloned()
        .unwrap_or_else(|| match source.strip_prefix(r"\\.\DISPLAY") {
            Some(number) => format!("Display {number}"),
            None => "Display".into(),
        });
    // Some virtual drivers return the same path for separate desktops. Their
    // GDI source is specific to the output, though it can change on reconnect.
    let id = device
        .filter(|d| {
            !targets.iter().any(|t| {
                !t.source.eq_ignore_ascii_case(source) && t.path.eq_ignore_ascii_case(&d.path)
            })
        })
        .map_or(source, |t| &t.path)
        .to_ascii_lowercase();
    let mut digest = [0; 32];
    // SAFETY: SHA-256 uses a process-wide pseudo-handle and a 32-byte output.
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, id.as_bytes(), &mut digest) }.ok()?;
    let key = u128::from_be_bytes(digest[..16].try_into().unwrap());
    Ok((format!("{key:032x}"), name))
}

fn source_mode(id: HMONITOR) -> Result<(String, Option<Duration>)> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: The extended struct starts with MONITORINFO. Both sized buffers
    // stay live through the calls and the device name is terminated in bounds.
    unsafe {
        GetMonitorInfoW(id, &mut info.monitorInfo).ok()?;
        if info.szDevice[0] == 0 || !info.szDevice.contains(&0) {
            return Err(E_FAIL.into());
        }
        let _ = EnumDisplaySettingsW(
            PCWSTR(info.szDevice.as_ptr()),
            ENUM_CURRENT_SETTINGS,
            &mut mode,
        );
    }
    let hz = mode.dmDisplayFrequency;
    let period = (24..=1000)
        .contains(&hz)
        .then(|| Duration::from_secs_f64(1. / f64::from(hz)));
    Ok((text(&info.szDevice), period))
}

fn dimensions(area: RECT) -> Result<(u32, u32)> {
    let span = |start: i32, end: i32| {
        end.checked_sub(start)
            .filter(|&n| n > 0)
            .map(|n| n as u32)
            .ok_or(E_FAIL)
    };
    Ok((span(area.left, area.right)?, span(area.top, area.bottom)?))
}

fn insets(info: &MONITORINFO) -> (i32, i32) {
    (
        info.rcWork.top - info.rcMonitor.top,
        info.rcMonitor.bottom - info.rcWork.bottom,
    )
}

impl Screen {
    pub(super) fn refresh_insets(&mut self) -> bool {
        crate::guardian::work_area::info(self.display.id)
            .is_some_and(|info| self.update_insets(&info))
    }

    fn update_insets(&mut self, info: &MONITORINFO) -> bool {
        if self.work != info.rcMonitor
            || self.display.primary != (info.dwFlags & MONITORINFOF_PRIMARY != 0)
        {
            return false;
        }
        self.reserved = insets(info);
        true
    }
}

pub(super) fn enumerate(all: bool) -> Result<(Vec<Screen>, Vec<Monitor>)> {
    let displays = crate::sources::screens().ok_or(E_FAIL)?;
    let targets = active_targets();
    let mut entries = Vec::with_capacity(displays.len());
    for (id, info) in displays {
        let (source, period) = source_mode(id)?;
        let (key, name) = identity(&source, &targets)?;
        let (width, height) = dimensions(info.rcMonitor)?;
        let display = Display {
            id: id.0 as isize,
            primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
        };
        let screen = Screen {
            display,
            work: surface_bounds(&info),
            reserved: if crate::guardian::supervised_desktop() {
                insets(&info)
            } else {
                (0, 0)
            },
            period,
        };
        entries.push((
            screen,
            Monitor {
                display,
                key,
                name,
                width,
                height,
            },
        ));
    }
    layout(entries, all)
}

fn layout(mut entries: Vec<(Screen, Monitor)>, all: bool) -> Result<(Vec<Screen>, Vec<Monitor>)> {
    entries.sort_by_key(|(s, _)| (!s.display.primary, s.work.left, s.work.top));
    if !entries.first().is_some_and(|(s, _)| s.display.primary) {
        return Err(E_FAIL.into());
    }
    let mut screens = Vec::with_capacity(entries.len());
    let mut monitors = Vec::with_capacity(entries.len());
    for (screen, monitor) in entries {
        dimensions(screen.work)?;
        if screens.iter().any(|s: &Screen| s.work == screen.work) {
            continue;
        }
        if monitors.iter().any(|m: &Monitor| m.key == monitor.key) {
            return Err(E_FAIL.into());
        }
        screens.push(screen);
        monitors.push(monitor);
    }
    if !all {
        screens.truncate(1);
    }
    Ok((screens, monitors))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: isize, left: i32, top: i32) -> (Screen, Monitor) {
        let display = Display {
            id,
            primary: id == 1,
        };
        let work = RECT {
            left,
            top,
            right: left + 800,
            bottom: top + 600,
        };
        (
            Screen {
                display,
                work,
                reserved: (0, 0),
                period: None,
            },
            Monitor {
                display,
                key: format!("{id:032x}"),
                name: "Screen".into(),
                width: 800,
                height: 600,
            },
        )
    }

    #[test]
    fn changing_reserved_strips_preserves_the_surface_until_topology_changes() {
        let (mut screen, _) = entry(2, -1920, 30);
        let initial = screen;
        let mut info = MONITORINFO {
            rcMonitor: screen.work,
            rcWork: screen.work,
            dwFlags: if screen.display.primary {
                MONITORINFOF_PRIMARY
            } else {
                0
            },
            ..Default::default()
        };
        for (top, bottom) in [(0, 48), (32, 0), (36, 0), (0, 60)] {
            info.rcWork.top = screen.work.top + top;
            info.rcWork.bottom = screen.work.bottom - bottom;
            assert!(screen.update_insets(&info));
            assert_eq!(
                screen,
                Screen {
                    reserved: (top, bottom),
                    ..initial
                }
            );
        }
        info.dwFlags ^= MONITORINFOF_PRIMARY;
        assert!(!screen.update_insets(&info));
        info.dwFlags ^= MONITORINFOF_PRIMARY;
        info.rcMonitor.left += 1;
        assert!(!screen.update_insets(&info));
        assert_eq!(screen.reserved, (0, 60));
    }

    #[test]
    fn extended_desktops_are_spatial_and_preview_keeps_all_choices() {
        let entries = vec![
            entry(4, 800, -100),
            entry(2, -800, 0),
            entry(1, 0, 0),
            entry(3, -800, -600),
            entry(5, 0, 0),
        ];
        let (screens, monitors) = layout(entries.clone(), true).unwrap();
        assert_eq!(
            screens.iter().map(|s| s.display.id).collect::<Vec<_>>(),
            [1, 3, 2, 4]
        );
        let (primary, choices) = layout(entries, false).unwrap();
        assert_eq!(primary, screens[..1]);
        assert_eq!(choices, monitors);
        let many = (1..=80).map(|id| entry(id, id as i32 * 800, 0)).collect();
        assert_eq!(layout(many, true).unwrap().0.len(), 80);
    }

    #[test]
    fn unstable_snapshots_never_create_partial_or_invalid_surfaces() {
        assert!(layout(vec![], true).is_err());
        assert!(layout(vec![entry(2, -800, 0)], true).is_err());
        assert!(layout(vec![entry(1, 0, 0), entry(1, 800, 0)], true).is_err());
        assert!(
            dimensions(RECT {
                left: i32::MIN,
                right: i32::MAX,
                bottom: 1,
                top: 0
            })
            .is_err()
        );
    }

    #[test]
    fn keys_follow_the_device_across_source_renumbering_and_separate_identical_models() {
        let make = |n, path: &str| Target {
            source: format!(r"\\.\DISPLAY{n}"),
            path: path.into(),
            name: "Same model".into(),
        };
        let first = identity(r"\\.\DISPLAY1", &[make(1, "panel-a")]).unwrap();
        let targets = [make(1, "panel-b"), make(3, "PANEL-A")];
        assert_eq!(first, identity(r"\\.\DISPLAY3", &targets).unwrap());
        assert_ne!(first.0, identity(r"\\.\DISPLAY1", &targets).unwrap().0);
        assert_eq!(first.0.len(), 32);
        assert!(
            first
                .0
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
        let virtuals = [make(2, "shared"), make(3, "shared")];
        assert_ne!(
            identity(r"\\.\DISPLAY2", &virtuals).unwrap().0,
            identity(r"\\.\DISPLAY3", &virtuals).unwrap().0
        );
    }
}
