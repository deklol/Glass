//! Processor identity and fixed-volume snapshots for the sampling worker.

use std::{
    path::Path,
    sync::Arc,
    thread::{Builder, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives},
        System::{SystemInformation::GetSystemWindowsDirectoryW, WindowsProgramming::DRIVE_FIXED},
    },
    core::PCWSTR,
};

#[cfg(target_arch = "x86_64")]
pub(super) fn processor() -> Option<Arc<str>> {
    use std::arch::x86_64::__cpuid;

    if __cpuid(0x8000_0000).eax < 0x8000_0004 {
        return None;
    }
    let brand = [0x8000_0002, 0x8000_0003, 0x8000_0004].map(|leaf| {
        let id = __cpuid(leaf);
        [id.eax, id.ebx, id.ecx, id.edx].map(u32::to_le_bytes)
    });
    processor_name(brand.as_flattened().as_flattened())
}

#[cfg(not(target_arch = "x86_64"))]
pub(super) fn processor() -> Option<Arc<str>> {
    None
}

#[cfg(any(test, target_arch = "x86_64"))]
fn processor_name(bytes: &[u8]) -> Option<Arc<str>> {
    let name = std::str::from_utf8(bytes)
        .ok()?
        .trim_end_matches('\0')
        .trim_matches(' ');
    if name.is_empty() || !name.bytes().all(|byte| (b' '..=b'~').contains(&byte)) {
        return None;
    }
    Some(
        name.split_ascii_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .into(),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drive {
    pub letter: char,
    pub system: bool,
    /// Bytes available to this user and total bytes. None if the volume could not be read.
    pub space: Option<(u64, u64)>,
}

const REFRESH: Duration = Duration::from_secs(30);

struct Snapshot {
    at: Instant,
    drives: Arc<[Drive]>,
}

#[derive(Default)]
pub(super) struct Drives {
    next: Option<Instant>,
    pending: Option<JoinHandle<Snapshot>>,
    snapshot: Option<Snapshot>,
}

impl Drives {
    pub(super) fn sample(&mut self, now: Instant) -> Arc<[Drive]> {
        if let Some(job) = self.pending.take_if(|job| job.is_finished())
            && let Ok(snapshot) = job.join()
        {
            self.accept(snapshot);
        }
        if self.next.is_none_or(|due| now >= due) {
            self.next = Some(now + REFRESH);
            let primary = windows_drive().and_then(|letter| fixed_drive(letter, true));
            // A sleeping secondary disk must not delay window or rate observations.
            // Keep at most one scan in flight, even if a driver never returns.
            let stalled = self.pending.is_some();
            if !stalled {
                self.pending = Builder::new()
                    .name("Glass drives".into())
                    .spawn(move || Snapshot {
                        at: now,
                        drives: fixed_drives(primary),
                    })
                    .ok();
            }
            if stalled || self.pending.is_none() || self.fresh(now).is_none() {
                self.snapshot = Some(Snapshot {
                    at: now,
                    drives: primary.as_slice().into(),
                });
            }
        }
        self.fresh(now).cloned().unwrap_or_default()
    }

    fn accept(&mut self, snapshot: Snapshot) {
        // Allow a scan to complete the primary-only reading from the same tick.
        if self
            .snapshot
            .as_ref()
            .is_none_or(|old| old.at <= snapshot.at)
        {
            self.snapshot = Some(snapshot);
        }
    }

    fn fresh(&self, now: Instant) -> Option<&Arc<[Drive]>> {
        self.snapshot
            .as_ref()
            .filter(|data| now.saturating_duration_since(data.at) < REFRESH * 2)
            .map(|data| &data.drives)
    }
}

fn windows_drive() -> Option<u8> {
    let mut path = [0u16; 260];
    // SAFETY: Windows writes to the supplied buffer only for this call.
    let length = unsafe { GetSystemWindowsDirectoryW(Some(&mut path)) } as usize;
    if length == 0 || length >= path.len() {
        return None;
    }
    let directory = String::from_utf16(&path[..length]).ok()?;
    crate::files::drive(Path::new(&directory))
}

fn letters(mask: u32) -> impl Iterator<Item = u8> {
    (b'A'..=b'Z').filter(move |&letter| mask & (1 << (letter - b'A')) != 0)
}

fn fixed_drives(primary: Option<Drive>) -> Arc<[Drive]> {
    // SAFETY: Returns a bit mask and retains no caller state.
    let mask = unsafe { GetLogicalDrives() };
    primary
        .into_iter()
        .chain(
            letters(mask)
                .filter(|&letter| primary.is_none_or(|drive| drive.letter != char::from(letter)))
                .filter_map(|letter| fixed_drive(letter, false)),
        )
        .collect()
}

fn fixed_drive(letter: u8, system: bool) -> Option<Drive> {
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    let path = PCWSTR(root.as_ptr());
    // SAFETY: Both calls borrow the same NUL-terminated root. Only inspect
    // capacity for fixed drives, with distinct live buffers for both outputs.
    let space = unsafe {
        if GetDriveTypeW(path) != DRIVE_FIXED {
            return None;
        }
        let (mut free, mut total) = (0, 0);
        GetDiskFreeSpaceExW(path, Some(&mut free), Some(&mut total), None)
            .ok()
            .and_then(|()| valid_space(free, total))
    };
    Some(Drive {
        letter: char::from(letter),
        system,
        space,
    })
}

fn valid_space(free: u64, total: u64) -> Option<(u64, u64)> {
    (total > 0 && free <= total).then_some((free, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processor_ignores_padding_and_rejects_invalid_text() {
        assert_eq!(
            processor_name(b"   CPU   Model  \0\0").as_deref(),
            Some("CPU Model")
        );
        for bytes in [b"  \0".as_slice(), b"\xff", b"CPU\nName", b"A\0B"] {
            assert_eq!(processor_name(bytes), None);
        }
    }

    #[test]
    fn only_drive_letter_bits_count_and_zero_free_is_valid() {
        assert_eq!(letters(0).next(), None);
        assert_eq!(
            letters(1 | (1 << 25) | (1 << 31)).collect::<Vec<_>>(),
            b"AZ"
        );
        assert_eq!(valid_space(0, 10), Some((0, 10)));
        assert_eq!(valid_space(0, 0), None);
        assert_eq!(valid_space(11, 10), None);
    }

    #[test]
    fn late_scans_expire_even_when_the_worker_stalls() {
        let now = Instant::now();
        let mut state = Drives::default();
        assert!(state.fresh(now).is_none());
        state.snapshot = Some(Snapshot {
            at: now,
            drives: Arc::default(),
        });
        assert!(state.fresh(now + REFRESH).is_some());
        assert!(state.fresh(now + REFRESH * 2).is_none());
    }

    #[test]
    fn slow_results_never_replace_a_newer_system_reading() {
        let at = Instant::now();
        let latest = at + REFRESH;
        let system = Drive {
            letter: 'D',
            system: true,
            space: Some((2, 10)),
        };
        let mut state = Drives::default();
        state.accept(Snapshot {
            at: latest,
            drives: Arc::from([system]),
        });
        state.accept(Snapshot {
            at,
            drives: Arc::default(),
        });
        assert_eq!(state.fresh(latest).unwrap().as_ref(), &[system]);
        state.accept(Snapshot {
            at: latest,
            drives: Arc::default(),
        });
        assert!(state.fresh(latest).unwrap().is_empty());
    }
}
