//! Windows observations. Keep discovery and sampling on the application worker.

mod audio;
mod media;
mod meters;
mod tasks;

#[cfg(test)]
pub(crate) use audio::test_envelope;
pub use audio::{GlowLevels, MixerRow, Volume};
pub(crate) use audio::{PulseStream, firefox_key, image as process_image, known_browser};
pub(crate) use media::LocalCover;
pub use media::{Media, Track, Transport, is_spotify};
pub use meters::Drive;
pub use tasks::{
    CloseRequests, Coverage, TaskList, Window, activate, drop_at_pointer, has_other_screen,
    is_foreground, minimize, move_to_next_screen,
};
pub(crate) use tasks::{
    Owner as WindowOwner, activate_from, current_window_owner, enumerate_handles, is_elevated,
    on_current_desktop, owner as window_owner, screens, visible_frame,
};

use std::{cell::OnceCell, ptr, slice, sync::Arc, time::Instant};
use windows::Networking::Connectivity::NetworkInformation;
use windows::Win32::{
    Foundation::{FILETIME, NO_ERROR},
    NetworkManagement::{
        IpHelper::{
            FreeMibTable, GetIfTable2, IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211,
            IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, MIB_IF_ROW2, MIB_IF_TABLE2,
        },
        Ndis::{IfOperStatusUp, MediaConnectStateDisconnected},
    },
    System::{
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        SystemInformation::GetLocalTime,
        Threading::GetSystemTimes,
        WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    },
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

pub fn local_time() -> LocalTime {
    // SAFETY: The system returns a value without retaining caller state.
    clock(unsafe { GetLocalTime() })
}

fn file_time(seconds: u64) -> Option<windows::Win32::Foundation::FILETIME> {
    let ticks = seconds
        .checked_add(11_644_473_600)?
        .checked_mul(10_000_000)?;
    (ticks <= i64::MAX as u64).then_some(windows::Win32::Foundation::FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    })
}

/// Use the DST rules for the published instant, including historical changes.
pub fn at_local_time(seconds: u64) -> Option<LocalTime> {
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTimeEx};
    let timestamp = file_time(seconds)?;
    let mut utc = Default::default();
    let mut local = Default::default();
    // SAFETY: Both synchronous calls write only to their local output structures.
    // A null zone selects the current dynamic time zone.
    unsafe {
        FileTimeToSystemTime(&timestamp, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTimeEx(None, &utc, &mut local).ok()?;
    }
    Some(clock(local))
}

fn clock(now: windows::Win32::Foundation::SYSTEMTIME) -> LocalTime {
    LocalTime {
        year: now.wYear.into(),
        month: now.wMonth.into(),
        day: now.wDay.into(),
        hour: now.wHour.into(),
        minute: now.wMinute.into(),
        second: now.wSecond.into(),
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub cpu: Option<f32>,
    pub cpu_name: Option<Arc<str>>,
    /// Total and available physical bytes.
    pub memory: Option<(u64, u64)>,
    /// Available and total bytes on the Windows volume.
    pub disk: Option<(u64, u64)>,
    pub drives: Arc<[Drive]>,
    /// Received and sent bytes per second.
    pub network: Option<(u64, u64)>,
    pub connection: Connection,
    pub battery: Option<Battery>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub saver: bool,
}

impl Battery {
    fn decode(status: SYSTEM_POWER_STATUS) -> Option<Self> {
        // Windows uses 255 for unknown values and flag 128 for no battery.
        if status.BatteryFlag & 128 != 0 || status.BatteryLifePercent > 100 {
            return None;
        }
        Some(Self {
            percent: status.BatteryLifePercent,
            charging: status.BatteryFlag & 8 != 0,
            saver: status.SystemStatusFlag == 1,
        })
    }

    fn read() -> Option<Self> {
        let mut status = SYSTEM_POWER_STATUS::default();
        // SAFETY: Windows fills the stack value synchronously and retains no pointer.
        unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
        Self::decode(status)
    }
}

#[test]
fn battery_rejects_unknown_or_absent_hardware_and_keeps_empty_readings() {
    let read = |flag, percent| {
        Battery::decode(SYSTEM_POWER_STATUS {
            BatteryFlag: flag,
            BatteryLifePercent: percent,
            ..Default::default()
        })
    };
    for (flag, percent) in [(255, 100), (128, 0), (1, 255), (0, 101)] {
        assert_eq!(read(flag, percent), None);
    }
    assert!(read(8, 100).unwrap().charging);
    assert_eq!(read(4, 0).unwrap().percent, 0);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Connection {
    #[default]
    Unavailable,
    Wired,
    /// Windows signal bars (0..=5), or no strength reading for this adapter.
    Wifi(Option<u8>),
}

impl Connection {
    fn resolve(wired: bool, wifi: bool, profile: impl FnOnce() -> Option<Self>) -> Self {
        if !wifi {
            return if wired {
                Self::Wired
            } else {
                Self::Unavailable
            };
        }
        match profile() {
            Some(Self::Wifi(bars)) => Self::Wifi(bars.filter(|&n| n <= 5)),
            Some(Self::Wired) if wired => Self::Wired,
            _ if !wired => Self::Wifi(None),
            _ => Self::Unavailable,
        }
    }

    fn profile() -> Option<Self> {
        // SAFETY: This is the observation worker. Release all profile objects before
        // balancing our successful WinRT initialization on the same thread.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.ok()?;
        let connection = Self::active_adapter();
        // SAFETY: Matches the successful call above.
        unsafe { RoUninitialize() };
        connection
    }

    fn active_adapter() -> Option<Self> {
        let profile = NetworkInformation::GetInternetConnectionProfile().ok()?;
        if profile.IsWlanConnectionProfile().ok()? {
            // Only query aggregate strength. Never request network names or location.
            let bars = profile
                .GetSignalBars()
                .ok()
                .and_then(|bars| bars.Value().ok());
            return Some(Self::Wifi(bars));
        }
        let kind = profile.NetworkAdapter().ok()?.IanaInterfaceType().ok()?;
        (kind == IF_TYPE_ETHERNET_CSMACD).then_some(Self::Wired)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeterDemand {
    pub battery: bool,
    pub cpu: bool,
    pub memory: bool,
    pub disk: bool,
    pub network: bool,
}

#[derive(Default)]
pub struct Sources {
    battery: Option<(Instant, Option<Battery>)>,
    cpu: Option<Cpu>,
    cpu_name: OnceCell<Option<Arc<str>>>,
    drives: meters::Drives,
    network: Option<Network>,
}

impl Sources {
    /// A disabled counter loses its baseline so re-enabling never averages the hidden interval.
    pub fn sample(&mut self, demand: MeterDemand) -> Stats {
        let cpu = demand.cpu.then(Cpu::read).flatten();
        let (network, connection) = demand.network.then(Network::read).flatten().unzip();
        let mut stats = Stats {
            connection: connection.unwrap_or_default(),
            ..Stats::default()
        };
        if demand.battery {
            if self
                .battery
                .is_none_or(|(at, _)| at.elapsed().as_secs() >= 15)
            {
                self.battery = Some((Instant::now(), Battery::read()));
            }
            stats.battery = self.battery.and_then(|(_, value)| value);
        } else {
            self.battery = None;
        }
        if demand.cpu {
            stats.cpu = cpu.zip(self.cpu).and_then(|(new, old)| new.usage(old));
            stats.cpu_name = self.cpu_name.get_or_init(meters::processor).clone();
        }
        if demand.memory {
            stats.memory = crate::physical_memory();
        }
        if demand.disk {
            // Keep the drive worker so a pending scan cannot be duplicated on re-enable.
            stats.drives = self.drives.sample(Instant::now());
            stats.disk = stats
                .drives
                .iter()
                .find(|drive| drive.system)
                .and_then(|drive| drive.space);
        }
        stats.network = network
            .as_ref()
            .zip(self.network.as_ref())
            .and_then(|(new, old)| new.rate(old));
        self.cpu = cpu;
        self.network = network;
        stats
    }
}

#[derive(Clone, Copy)]
struct Cpu {
    idle: u64,
    kernel: u64,
    user: u64,
}

impl Cpu {
    fn read() -> Option<Self> {
        let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
        // SAFETY: All three distinct output buffers live for the whole call.
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        Some(Self {
            idle: ticks(idle),
            kernel: ticks(kernel),
            user: ticks(user),
        })
    }

    fn usage(self, old: Self) -> Option<f32> {
        // Windows includes idle ticks in kernel time.
        let kernel = self.kernel.checked_sub(old.kernel)?;
        let total = kernel.checked_add(self.user.checked_sub(old.user)?)?;
        let idle = self.idle.checked_sub(old.idle)?;
        (total > 0 && idle <= kernel).then(|| (100.0 * (total - idle) as f64 / total as f64) as f32)
    }
}

struct Network {
    at: Instant,
    // Keep distinct counters so a disconnect or reset cannot look like traffic.
    links: Vec<(u128, u64, u64)>,
}

impl Network {
    fn read() -> Option<(Self, Connection)> {
        let mut table: *mut MIB_IF_TABLE2 = ptr::null_mut();
        let (mut wired, mut wifi) = (false, false);
        // SAFETY: GetIfTable2 owns one variable-length allocation on success.
        // Copy only counters, then release it before returning any sample.
        let mut links: Vec<_> = unsafe {
            if GetIfTable2(&mut table) != NO_ERROR || table.is_null() {
                return None;
            }
            let first = ptr::addr_of!((*table).Table).cast();
            let rows = slice::from_raw_parts::<MIB_IF_ROW2>(first, (*table).NumEntries as usize);
            // Prefer hardware adapters over overlapping virtual interfaces.
            // The first two SDK bitfields are HardwareInterface and FilterInterface.
            let active = rows.iter().filter(|row| {
                row.OperStatus == IfOperStatusUp
                    && row.MediaConnectState != MediaConnectStateDisconnected
                    && row.InterfaceAndOperStatusFlags._bitfield & 2 == 0
                    && !matches!(row.Type, IF_TYPE_SOFTWARE_LOOPBACK | IF_TYPE_TUNNEL)
            });
            let hardware = |row: &MIB_IF_ROW2| row.InterfaceAndOperStatusFlags._bitfield & 1 != 0;
            let prefer_hardware = active.clone().any(hardware);
            let links = active
                .filter(|row| !prefer_hardware || hardware(row))
                .map(|row| {
                    wired |= row.Type == IF_TYPE_ETHERNET_CSMACD;
                    wifi |= row.Type == IF_TYPE_IEEE80211;
                    (row.InterfaceGuid.to_u128(), row.InOctets, row.OutOctets)
                })
                .collect();
            FreeMibTable(table.cast());
            links
        };
        links.sort_unstable_by_key(|link| link.0);
        if links.is_empty() {
            return None;
        }
        let sample = Self {
            at: Instant::now(),
            links,
        };
        Some((
            sample,
            Connection::resolve(wired, wifi, Connection::profile),
        ))
    }

    fn rate(&self, old: &Self) -> Option<(u64, u64)> {
        let elapsed = self.at.checked_duration_since(old.at)?.as_secs_f64();
        if elapsed == 0.0 || self.links.is_empty() || self.links.len() != old.links.len() {
            return None;
        }
        let (mut down, mut up) = (0u64, 0u64);
        for (&(id, rx, tx), &(previous, a, b)) in self.links.iter().zip(&old.links) {
            if id != previous {
                return None;
            }
            down = down.checked_add(rx.checked_sub(a)?)?;
            up = up.checked_add(tx.checked_sub(b)?)?;
        }
        let per_second = |bytes: u64| (bytes as f64 / elapsed).round() as u64;
        Some((per_second(down), per_second(up)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_active_wifi_needs_profile_data_and_unavailable_bars_are_not_full_strength() {
        use Connection::{Unavailable, Wifi, Wired};
        assert_eq!(
            Connection::resolve(false, false, || unreachable!()),
            Unavailable
        );
        assert_eq!(Connection::resolve(true, false, || unreachable!()), Wired);
        assert_eq!(Connection::resolve(true, true, || Some(Wired)), Wired);
        assert_eq!(Connection::resolve(true, true, || None), Unavailable);
        assert_eq!(Connection::resolve(false, true, || None), Wifi(None));
        for bars in 0..=5 {
            assert_eq!(
                Connection::resolve(true, true, || Some(Wifi(Some(bars)))),
                Wifi(Some(bars))
            );
        }
        assert_eq!(
            Connection::resolve(false, true, || Some(Wifi(Some(255)))),
            Wifi(None)
        );
    }

    #[test]
    fn disabled_meters_drop_rate_baselines_and_skip_processor_discovery() {
        let mut sources = Sources {
            cpu: Some(Cpu {
                idle: 1,
                kernel: 2,
                user: 3,
            }),
            network: Some(Network {
                at: Instant::now(),
                links: vec![(1, 2, 3)],
            }),
            ..Default::default()
        };
        assert_eq!(sources.sample(MeterDemand::default()), Stats::default());
        assert!(sources.cpu.is_none() && sources.network.is_none());
        assert!(sources.cpu_name.get().is_none());
    }

    #[test]
    fn publication_times_reject_overflow_before_conversion() {
        let zero = file_time(0).unwrap();
        assert_eq!(
            (u64::from(zero.dwHighDateTime) << 32) | u64::from(zero.dwLowDateTime),
            116_444_736_000_000_000
        );
        assert!(file_time(u64::MAX).is_none());
        assert!(file_time(i64::MAX as u64 / 10_000_000).is_none());
    }
    use std::time::Duration;

    #[test]
    fn kernel_includes_idle_and_bad_samples_do_not_invent_usage() {
        let start = Cpu {
            idle: 12,
            kernel: 20,
            user: 10,
        };
        let now = Cpu {
            idle: 42,
            kernel: 60,
            user: 30,
        };
        assert_eq!(now.usage(start), Some(50.0));
        assert_eq!(start.usage(start), None);
        assert_eq!(start.usage(now), None);
        assert_eq!(Cpu { idle: 53, ..now }.usage(start), None);
    }

    #[test]
    fn rates_follow_the_actual_interval_and_require_matching_adapters() {
        let at = Instant::now();
        let first = Network {
            at,
            links: vec![(1, 10, 5), (2, 30, 50)],
        };
        let mut next = Network {
            at: at + Duration::from_millis(500),
            links: vec![(1, 30, 11), (2, 35, 54)],
        };
        assert_eq!(next.rate(&first), Some((50, 20)));
        assert_eq!(first.rate(&first), None);
        next.links[0].1 = 0;
        assert_eq!(next.rate(&first), None);
        next.links[0] = (3, 30, 11);
        assert_eq!(next.rate(&first), None);
        next.links.pop();
        assert_eq!(next.rate(&first), None);
    }
}
