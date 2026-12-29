//! Mixer rows expose opaque handles, never native endpoint, process or session IDs.

use super::{Change, Session, Volume, endpoint, image, sessions};
use std::{collections::BTreeMap, path::Path};
use windows::{
    Win32::{
        Foundation::{FILETIME, HANDLE, HWND, LPARAM, WAIT_TIMEOUT},
        Media::Audio::ISimpleAudioVolume,
        System::{
            SystemInformation::GetWindowsDirectoryW,
            Threading::{
                GetProcessTimes, IsProcessCritical, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
            },
        },
        UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId},
    },
    core::{BOOL, Interface, Owned},
};

#[derive(Clone, Debug)]
pub struct MixerRow {
    pub id: u64,
    pub name: String,
    pub icon: Option<isize>,
    pub can_close: bool,
    pub volume: Volume,
}

#[derive(Default)]
pub(in crate::sources) struct Mixer {
    device: String,
    targets: BTreeMap<String, Target>,
    serial: u64,
}

struct Target {
    id: u64,
    pid: u32,
    started: u64,
}

struct Channel {
    instance: String,
    pid: u32,
    started: u64,
    name: String,
    icon: Option<isize>,
    can_close: bool,
    volume: Volume,
    // Pin the PID through the shared icon lookup. Never retain this handle in Target.
    _icon_owner: Option<Owned<HANDLE>>,
}

fn started(process: HANDLE) -> Option<u64> {
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: The process is borrowed for one query. All four outputs are distinct.
    unsafe { GetProcessTimes(process, &mut start, &mut end, &mut kernel, &mut user) }.ok()?;
    Some((u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime))
}

fn label(path: &str) -> Option<String> {
    let name = Path::new(path).file_stem()?.to_str()?.trim();
    if name.is_empty() || name.chars().any(|c| {
        c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }) {
        return None;
    }
    let mut chars = name.chars();
    Some(chars.next()?.to_uppercase().chain(chars).take(48).collect())
}

struct WindowIcons {
    by_pid: BTreeMap<u32, Option<isize>>,
    remaining: usize,
}

impl WindowIcons {
    fn visit(&mut self, pid: u32, icon: isize, eligible: impl FnOnce() -> bool) -> bool {
        if let Some(slot) = self.by_pid.get_mut(&pid)
            && slot.is_none()
            && eligible()
        {
            *slot = Some(icon);
            self.remaining -= 1;
        }
        self.remaining != 0
    }
}

// Resolve only missing artwork, once per refresh. Handles never enter the control map.
fn fill_icons(channels: &mut [Channel], enumerate: impl FnOnce(&mut WindowIcons)) {
    let by_pid: BTreeMap<_, _> = channels
        .iter()
        .filter(|channel| channel.icon.is_none())
        .map(|channel| (channel.pid, None))
        .collect();
    if by_pid.is_empty() {
        return;
    }
    let mut icons = WindowIcons {
        remaining: by_pid.len(),
        by_pid,
    };
    enumerate(&mut icons);
    for channel in channels.iter_mut().filter(|channel| channel.icon.is_none()) {
        channel.icon = icons.by_pid[&channel.pid];
    }
}

fn enumerate_icons(icons: &mut WindowIcons) {
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        let mut owner = 0;
        // SAFETY: EnumWindows borrows the caller's map exclusively and synchronously.
        let icons = unsafe { &mut *(data.0 as *mut WindowIcons) };
        // SAFETY: Borrow this enumerated window. The PID output lives through the call.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) };
        BOOL::from(icons.visit(owner, hwnd.0 as isize, || {
            crate::sources::window_owner(hwnd).is_some()
        }))
    }
    // SAFETY: The map outlives this call. Return FALSE once all requested PIDs are found.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(std::ptr::from_mut(icons) as isize)) };
}

fn app_path(pid: u32, path: &str, windows: &str) -> bool {
    let file = Path::new(path);
    pid > 4
        && pid != std::process::id()
        && file.is_absolute()
        && !windows.is_empty()
        && !path
            .get(..windows.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(windows))
        && file
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        && file.file_stem().is_some_and(|stem| {
            !["glass", "glass-desktop", "explorer"]
                .iter()
                .any(|name| stem.eq_ignore_ascii_case(name))
        })
}

fn eligible(pid: u32, process: HANDLE, path: &str) -> bool {
    let mut dir = [0; 260];
    let mut critical = BOOL::default();
    // SAFETY: Output buffers are local. Missing identity or protection information fails closed.
    unsafe {
        let len = GetWindowsDirectoryW(Some(&mut dir)) as usize;
        len < dir.len()
            && app_path(pid, path, &String::from_utf16_lossy(&dir[..len]))
            && IsProcessCritical(process, &mut critical).is_ok()
            && !critical.as_bool()
    }
}

fn inspect(session: Session) -> Option<Channel> {
    let process = session.process()?;
    let path = image(*process)?;
    let icon = crate::catalog::program_icon(&path);
    Some(Channel {
        instance: session.instance()?,
        pid: session.pid,
        started: started(*process)?,
        name: label(&path)?,
        icon,
        can_close: eligible(session.pid, *process, &path),
        volume: Volume::read(&session.control.cast().ok()?)?,
        _icon_owner: icon.is_none().then_some(process),
    })
}

impl Mixer {
    pub fn clear(&mut self) {
        self.device.clear();
        self.targets.clear();
        // The serial survives closure so even delayed requests cannot alias new rows.
    }

    pub fn rows(&mut self) -> Option<Vec<MixerRow>> {
        let rows = endpoint().and_then(|(id, device)| {
            let mut channels: Vec<_> = sessions(&device)?.flatten().filter_map(inspect).collect();
            fill_icons(&mut channels, enumerate_icons);
            self.refresh(id, channels)
        });
        if rows.is_none() {
            self.clear();
        }
        rows
    }

    fn refresh(
        &mut self,
        device: String,
        channels: impl IntoIterator<Item = Channel>,
    ) -> Option<Vec<MixerRow>> {
        let mut old = std::mem::take(&mut self.targets);
        if device != self.device {
            old.clear();
        }
        let mut targets = BTreeMap::new();
        let mut rows = Vec::new();
        for Channel {
            instance,
            pid,
            started,
            name,
            icon,
            can_close,
            volume,
            ..
        } in channels
        {
            let id = match old.remove(&instance) {
                Some(target) if (target.pid, target.started) == (pid, started) => target.id,
                _ => {
                    self.serial = self.serial.checked_add(1)?;
                    self.serial
                }
            };
            if targets
                .insert(instance, Target { id, pid, started })
                .is_some()
            {
                return None;
            }
            rows.push(MixerRow {
                id,
                name,
                icon,
                can_close,
                volume,
            });
        }
        self.device = device;
        self.targets = targets;
        rows.sort_by_cached_key(|row| (row.name.to_ascii_lowercase(), row.id));
        for group in rows.chunk_by_mut(|a, b| a.name.eq_ignore_ascii_case(&b.name)) {
            if group.len() > 1 {
                for (i, row) in group.iter_mut().enumerate() {
                    // Keep the distinguishing number visible even when clipped.
                    row.name = format!("{} · {}", i + 1, row.name);
                }
            }
        }
        Some(rows)
    }

    fn resolve(&self, id: u64) -> Option<ISimpleAudioVolume> {
        let (instance, target) = self.targets.iter().find(|(_, t)| t.id == id)?;
        let (device_id, device) = endpoint()?;
        if device_id != self.device {
            return None;
        }
        let mut found = None;
        for session in sessions(&device)?.flatten() {
            if session.pid != target.pid || session.instance()? != *instance {
                continue;
            }
            if found.is_some() || started(*session.process()?)? != target.started {
                return None;
            }
            found = Some(session.control.cast().ok()?);
        }
        // The default may have switched during enumeration.
        found.filter(|_| endpoint().is_some_and(|(current, _)| current == self.device))
    }

    pub fn change(&self, id: u64, change: Change) -> bool {
        self.resolve(id)
            .is_some_and(|control| change.apply(&control))
    }

    pub fn force_close(&self, id: u64, current: impl Fn() -> bool) -> bool {
        let Some(target) = self.targets.values().find(|t| t.id == id) else {
            return false;
        };
        if !current() || self.resolve(id).is_none() {
            return false;
        }
        let rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE;
        // SAFETY: Recheck the creation time and policy on the very handle used for the
        // confirmed action. Never terminate a process tree or reopen by executable name.
        unsafe {
            let Ok(handle) = OpenProcess(rights, false, target.pid) else {
                return false;
            };
            let process = Owned::new(handle);
            started(*process) == Some(target.started)
                && image(*process).is_some_and(|path| eligible(target.pid, *process, &path))
                && WaitForSingleObject(*process, 0) == WAIT_TIMEOUT
                && current()
                && TerminateProcess(*process, 1).is_ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(instance: &str, started: u64) -> Channel {
        Channel {
            instance: instance.into(),
            pid: 9,
            started,
            name: "music".into(),
            icon: None,
            _icon_owner: None,
            can_close: false,
            volume: Volume {
                percent: 50,
                muted: false,
            },
        }
    }

    #[test]
    fn missing_artwork_shares_a_single_pass_and_the_first_eligible_window() {
        let mut channels = [
            channel("one", 1),
            channel("two", 1),
            channel("other", 2),
            channel("installed", 1),
        ];
        channels[2].pid = 42;
        channels[3].icon = Some(-7);
        fill_icons(&mut channels, |icons| {
            assert_eq!(icons.remaining, 2);
            assert!(icons.visit(11, 71, || panic!("unrequested process")));
            assert!(icons.visit(9, 72, || false));
            assert!(icons.visit(9, 73, || true));
            assert!(icons.visit(9, 74, || panic!("already found")));
            assert!(!icons.visit(42, 75, || true));
        });
        assert_eq!(channels[0].icon, Some(73));
        assert_eq!(channels[1].icon, Some(73));
        assert_eq!(channels[2].icon, Some(75));
        assert_eq!(channels[3].icon, Some(-7));
        fill_icons(&mut channels, |_| panic!("all icons available"));
        channels[0].icon = None;
        fill_icons(&mut channels, |_| {});
        assert_eq!(channels[0].icon, None);
    }

    #[test]
    fn same_name_sessions_keep_their_own_ids_across_reordering() {
        let mut mixer = Mixer::default();
        let rows = mixer
            .refresh("a".into(), [channel("one", 1), channel("two", 1)])
            .unwrap();
        assert_ne!(rows[0].name, rows[1].name);
        assert_ne!(rows[0].id, rows[1].id);
        let id = mixer.targets["one"].id;
        mixer
            .refresh("a".into(), [channel("two", 1), channel("one", 1)])
            .unwrap();
        assert_eq!(mixer.targets["one"].id, id);
        assert!(
            mixer
                .refresh("a".into(), [channel("one", 1), channel("one", 1)])
                .is_none()
        );
        assert!(mixer.targets.is_empty());
    }

    #[test]
    fn endpoints_process_restarts_and_reopening_invalidate_old_handles() {
        let mut mixer = Mixer::default();
        let mut show = |device: &str, time| {
            mixer
                .refresh(device.into(), [channel("one", time)])
                .unwrap()[0]
                .id
        };
        let original = show("a", 1);
        let restarted = show("a", 2);
        let moved = show("b", 2);
        assert!(original < restarted && restarted < moved);
        mixer.clear();
        assert!(mixer.targets.is_empty());
        let reopened = mixer.refresh("b".into(), [channel("one", 2)]).unwrap();
        assert!(reopened[0].id > moved);
        assert!(mixer.refresh("b".into(), []).unwrap().is_empty());
        let returned = mixer.refresh("b".into(), [channel("one", 2)]).unwrap();
        assert!(returned[0].id > reopened[0].id);
    }

    #[test]
    fn label_omits_the_path_and_refuses_text_direction_overrides() {
        assert_eq!(label(r"C:\Music\firefox.exe").as_deref(), Some("Firefox"));
        assert_eq!(label("iTunes.exe").as_deref(), Some("ITunes"));
        assert_eq!(label("music\u{202e}exe.exe"), None);
    }

    #[test]
    fn force_close_excludes_windows_glass_and_stale_sessions() {
        let allowed = |path| app_path(900, path, r"C:\Windows");
        assert!(!allowed(r"C:\WINDOWS\System32\service.exe"));
        assert!(!allowed(r"G:\Trial\Glass-Desktop.exe"));
        assert!(!allowed(r"C:\Apps\explorer.exe"));
        assert!(allowed(r"C:\Apps\firefox.exe"));
        let mut mixer = Mixer::default();
        let id = mixer.refresh("a".into(), [channel("session", 1)]).unwrap()[0].id;
        assert!(!mixer.force_close(id, || false));
        mixer.clear();
        assert!(!mixer.force_close(id, || true));
    }

    #[test]
    #[ignore = "Read-only check of the active Windows audio endpoint"]
    fn trial_audio_rows() {
        use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
        // SAFETY: Paired on this test thread. No session controls escape rows().
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.unwrap();
        std::thread::spawn(|| crate::catalog::discover(&serde_json::Value::Null))
            .join()
            .unwrap();
        let mut mixer = Mixer::default();
        let rows = mixer.rows().unwrap();
        // SAFETY: Balance the successful initialization on this test thread.
        unsafe { RoUninitialize() };
        for row in rows {
            println!(
                "{} icon={} close={}",
                row.name,
                row.icon.is_some(),
                row.can_close
            );
            assert!(!row.name.starts_with(char::is_lowercase));
        }
    }
}
