//! Trial-only sampling. Windows counters and their scratch space stay on the worker.
use std::{
    io,
    sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::FILETIME,
        System::{
            Performance::{
                PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_W,
                PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW,
                PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
            },
            ProcessStatus::{
                K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2,
            },
            Threading::{
                ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetCurrentProcess,
                GetCurrentProcessId, GetProcessHandleCount, GetProcessTimes,
            },
        },
    },
    core::{HSTRING, Owned, PCWSTR},
};

const SECOND: Duration = Duration::from_secs(1);
pub(super) const LIMIT: usize = 3600;

#[derive(Default)]
pub(super) struct Sample {
    pub cpu_core_pct: Option<f64>,
    pub handles: Option<f64>,
    pub private_mib: Option<f64>,
    pub working_mib: Option<f64>,
    pub private_working_mib: Option<f64>,
    #[cfg(test)]
    peak_working_mib: Option<f64>,
    pub gpu_busy_pct: Option<f64>,
    pub dedicated_mib: Option<f64>,
    pub shared_mib: Option<f64>,
}

pub(super) struct Sampler {
    stop: SyncSender<()>,
    result: Receiver<Vec<Sample>>,
}

impl Sampler {
    pub fn start() -> io::Result<Self> {
        let (stop, signal) = mpsc::sync_channel(0);
        let (send, result) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("Glass trial sampler".into())
            .spawn(move || {
                let _ = send.send(collect(signal));
            })?;
        Ok(Self { stop, result })
    }

    pub fn finish(self) -> Option<Vec<Sample>> {
        // Dropping the owner also wakes the worker on failed startup. Never let
        // a stuck Windows counter provider hold up exit indefinitely.
        drop(self.stop);
        self.result.recv_timeout(2 * SECOND).ok()
    }
}

fn collect(stop: Receiver<()>) -> Vec<Sample> {
    let mut gpu = Gpu::open();
    let mut previous = process_time();
    let mut last = Instant::now();
    let mut samples = Vec::with_capacity(180);
    while samples.len() < LIMIT
        && matches!(
            stop.recv_timeout(SECOND.saturating_sub(last.elapsed())),
            Err(RecvTimeoutError::Timeout)
        )
    {
        let now = Instant::now();
        let elapsed = now.duration_since(last);
        last = now;
        let current = process_time();
        let mut sample = Sample::default();
        if let (Some(before), Some(after)) = (previous, current) {
            sample.cpu_core_pct = cpu_rate(before, after, elapsed);
        }
        previous = current;
        memory_and_handles(&mut sample);
        if let Some(gpu) = &mut gpu {
            gpu.observe(&mut sample, elapsed);
        }
        samples.push(sample);
    }
    samples
}

pub(super) fn processors() -> u32 {
    // SAFETY: Read-only topology query. Zero indicates failure.
    unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }
}

fn process_time() -> Option<u64> {
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: The pseudo-handle stays local and the four outputs are distinct.
    unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut start,
            &mut end,
            &mut kernel,
            &mut user,
        )
    }
    .ok()?;
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    ticks(kernel).checked_add(ticks(user))
}

fn cpu_rate(before: u64, after: u64, elapsed: Duration) -> Option<f64> {
    // Process times count 100 ns across all threads. One fully occupied core is 100%.
    let ticks = after.checked_sub(before)?;
    (SECOND / 2..=2 * SECOND)
        .contains(&elapsed)
        .then(|| ticks as f64 / 100_000. / elapsed.as_secs_f64())
}

fn mib(bytes: f64) -> f64 {
    bytes / 1_048_576.
}

fn memory_and_handles(sample: &mut Sample) {
    let mut memory = PROCESS_MEMORY_COUNTERS_EX2 {
        // Older systems may fill only the EX prefix.
        PrivateWorkingSetSize: usize::MAX,
        ..Default::default()
    };
    let mut count = 0;
    // SAFETY: Both sizes describe documented prefixes of EX2. The writable
    // allocation outlives both possible calls. GetCurrentProcess is borrowed.
    unsafe {
        let process = GetCurrentProcess();
        sample.handles = GetProcessHandleCount(process, &mut count)
            .ok()
            .map(|()| f64::from(count));
        for size in [
            size_of::<PROCESS_MEMORY_COUNTERS_EX2>(),
            size_of::<PROCESS_MEMORY_COUNTERS_EX>(),
        ] {
            memory.cb = size as u32;
            if K32GetProcessMemoryInfo(process, (&raw mut memory).cast(), size as u32).as_bool() {
                sample.private_mib = Some(mib(memory.PrivateUsage as f64));
                sample.working_mib = Some(mib(memory.WorkingSetSize as f64));
                #[cfg(test)]
                {
                    sample.peak_working_mib = Some(mib(memory.PeakWorkingSetSize as f64));
                }
                if size == size_of::<PROCESS_MEMORY_COUNTERS_EX2>()
                    && memory.PrivateWorkingSetSize <= memory.WorkingSetSize
                {
                    sample.private_working_mib = Some(mib(memory.PrivateWorkingSetSize as f64));
                }
                break;
            }
        }
    }
}

// One isolated test process, no trial session, output files or background worker.
#[cfg(test)]
pub(crate) struct RenderProbe {
    started: Instant,
    cpu: u64,
    last_poll: Instant,
    gpu: Option<Gpu>,
    timings: super::Timings,
    samples: Vec<Sample>,
}

#[cfg(test)]
impl RenderProbe {
    pub(crate) fn new(frames: usize) -> Self {
        let gpu = Gpu::open();
        let started = Instant::now();
        Self {
            started,
            cpu: process_time().expect("test process CPU clock"),
            last_poll: started,
            gpu,
            timings: super::Timings {
                frames: Vec::with_capacity(frames),
                ..Default::default()
            },
            samples: Vec::with_capacity(frames),
        }
    }

    pub(crate) fn frame(&mut self, work: Duration) {
        assert!(super::record(
            &mut self.timings.frames,
            super::FRAME_LIMIT,
            work
        ));
        let mut sample = Sample::default();
        memory_and_handles(&mut sample);
        let elapsed = self.last_poll.elapsed();
        if elapsed >= SECOND
            && let Some(gpu) = &mut self.gpu
        {
            self.last_poll = Instant::now();
            gpu.observe(&mut sample, elapsed);
        }
        self.samples.push(sample);
    }

    pub(crate) fn finish(self, hardware: bool) -> serde_json::Value {
        let elapsed = self.started.elapsed();
        let cpu_ms = (process_time().expect("test process CPU clock") - self.cpu) as f64 / 10_000.;
        let (report, _) = super::report::build(
            "synthetic",
            elapsed,
            &self.timings,
            Some(&self.samples),
            None,
        );
        // Only reuse the distributions. This short test cannot grade a desktop trial.
        let m = &report["metrics"];
        serde_json::json!({
            "scope": "test process only, synthetic media pill",
            "hardware": hardware,
            "elapsed_ms": elapsed.as_millis(),
            "cpu_ms": cpu_ms,
            "peak_total_working_mib": self.samples.last().and_then(|s| s.peak_working_mib),
            "sampled_private_working_mib": m["private_working_mib"],
            "sampled_private_commit_mib": m["private_mib"],
            "test_process_gpu_engine_pct": m["gpu_busy_pct"],
            "sampled_gpu_dedicated_mib": m["dedicated_mib"],
            "sampled_gpu_shared_mib": m["shared_mib"],
            "frame_work_us": m["frame_work_us"]
        })
    }
}

struct Gpu {
    query: Owned<PDH_HQUERY>,
    busy: Option<PDH_HCOUNTER>,
    dedicated: Option<PDH_HCOUNTER>,
    shared: Option<PDH_HCOUNTER>,
    prefix: Vec<u16>,
    rows: Vec<PDH_FMT_COUNTERVALUE_ITEM_W>,
    primed: bool,
}

impl Gpu {
    fn open() -> Option<Self> {
        // Isolate the cost of the Windows performance counter provider in
        // hidden comparisons. Absent GPU metrics keep the verdict inconclusive.
        #[cfg(feature = "measure-offscreen")]
        if std::env::var_os("GLASS_PROFILE_NO_GPU_COUNTERS").is_some() {
            return None;
        }
        let mut handle = PDH_HQUERY::default();
        // SAFETY: A null data source selects local counters. The owned query
        // closes all its attached counters on failure or worker exit.
        let query = unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut handle) != 0 {
                return None;
            }
            Owned::new(handle)
        };
        // Restrict the provider's result set before it allocates rows. Keep the
        // instance prefix check below for providers that expand wildcards.
        // SAFETY: This reads only the current process identifier.
        let pid = unsafe { GetCurrentProcessId() };
        let prefix = format!("pid_{pid}_luid_");
        let add = |object: &str, metric: &str| {
            let path = HSTRING::from(format!(r"\{object}({prefix}*)\{metric}"));
            let mut counter = PDH_HCOUNTER::default();
            // SAFETY: The terminated path stays live until PDH copies it.
            (unsafe { PdhAddEnglishCounterW(*query, &path, 0, &mut counter) } == 0)
                .then_some(counter)
        };
        let busy = add("GPU Engine", "Utilization Percentage");
        let dedicated = add("GPU Process Memory", "Dedicated Usage");
        let shared = add("GPU Process Memory", "Shared Usage");
        if busy.is_none() && dedicated.is_none() && shared.is_none() {
            return None;
        }
        // SAFETY: Prime the rate counter on the owner thread.
        let primed = unsafe { PdhCollectQueryData(*query) == 0 };
        Some(Self {
            query,
            busy,
            dedicated,
            shared,
            primed,
            prefix: prefix.encode_utf16().collect(),
            rows: Vec::new(),
        })
    }

    fn observe(&mut self, sample: &mut Sample, elapsed: Duration) {
        // SAFETY: The query is live and private to this worker.
        if unsafe { PdhCollectQueryData(*self.query) } != 0 {
            self.primed = false;
            return;
        }
        if self.primed && (SECOND / 2..=2 * SECOND).contains(&elapsed) {
            sample.gpu_busy_pct = self.read(self.busy, true);
        }
        self.primed = true;
        sample.dedicated_mib = self.read(self.dedicated, false).map(mib);
        sample.shared_mib = self.read(self.shared, false).map(mib);
    }

    fn read(&mut self, counter: Option<PDH_HCOUNTER>, activity: bool) -> Option<f64> {
        let counter = counter?;
        let (mut bytes, mut count) = (0, 0);
        // SAFETY: Query the byte size including inline names. The aligned storage
        // stays live for both the counter rows and strings. Retry churn next tick.
        unsafe {
            if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None)
                != PDH_MORE_DATA
                || !(1..=4_194_304).contains(&bytes)
            {
                return None;
            }
            let len = (bytes as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>());
            if self.rows.len() < len {
                self.rows.try_reserve_exact(len - self.rows.len()).ok()?;
                self.rows
                    .resize(len, PDH_FMT_COUNTERVALUE_ITEM_W::default());
            }
            if PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                Some(self.rows.as_mut_ptr()),
            ) != 0
            {
                return None;
            }
        }
        let rows = self.rows.get(..count as usize)?;
        aggregate(
            &self.prefix,
            activity,
            rows.iter().filter_map(|row| {
                if row.szName.is_null() {
                    return None;
                }
                // SAFETY: PDH supplies a terminated string within the buffer and
                // the requested double field only for successfully formatted data.
                let name = unsafe { row.szName.as_wide() };
                let value = matches!(
                    row.FmtValue.CStatus,
                    PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA
                )
                // SAFETY: A valid row was requested with PDH_FMT_DOUBLE.
                .then(|| unsafe { row.FmtValue.Anonymous.doubleValue });
                Some((name, value))
            }),
        )
    }
}

fn aggregate<'a>(
    prefix: &[u16],
    activity: bool,
    rows: impl Iterator<Item = (&'a [u16], Option<f64>)>,
) -> Option<f64> {
    let mut result = None;
    for (name, value) in rows.filter(|(name, _)| name.starts_with(prefix)) {
        if name.len() == prefix.len() {
            return None;
        }
        let value = value.filter(|v| v.is_finite() && *v >= 0. && (!activity || *v <= 100.))?;
        let previous = result.unwrap_or(0.);
        result = Some(if activity {
            value.max(previous)
        } else {
            value + previous
        });
    }
    result.filter(|v| v.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "standalone process measurement with the current Windows app catalogue"]
    fn catalogue_memory() {
        let report = |stage| {
            let mut sample = Sample::default();
            memory_and_handles(&mut sample);
            println!(
                "{stage}: private WS {:?}, committed {:?}, handles {:?}",
                sample.private_working_mib, sample.private_mib, sample.handles
            );
        };
        report("initial");
        let (names, _) = std::thread::spawn(|| crate::catalog::discover(&serde_json::Value::Null))
            .join()
            .unwrap();
        assert!(!names.is_empty());
        println!("entries {}", names.len());
        report("catalogue");
        // SAFETY: This isolated test owns its apartment and destroys each
        // icon copy immediately without creating or activating any window.
        unsafe {
            use windows::Win32::{
                System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize},
                UI::WindowsAndMessaging::DestroyIcon,
            };
            RoInitialize(RO_INIT_SINGLETHREADED).unwrap();
            for index in 0..names.len() {
                let icon = crate::catalog::large_icon(index).expect("missing icon");
                DestroyIcon(icon).unwrap();
                if index == 15 {
                    report("16 icons");
                }
            }
            report("all icons");
            RoUninitialize();
        }
    }

    #[test]
    fn process_rate_accounts_for_multiple_cores_and_lost_samples() {
        assert_eq!(cpu_rate(2, 15_000_002, SECOND), Some(150.));
        assert_eq!(cpu_rate(2, 1, SECOND), None);
        assert_eq!(cpu_rate(2, 3, 10 * SECOND), None);
    }

    #[test]
    fn adapter_memory_sums_and_engines_peak_for_this_pid_only() {
        let wide = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        let prefix = wide("pid_12_luid_");
        let a = wide("pid_12_luid_a");
        let b = wide("pid_12_luid_b");
        let other = wide("pid_123_luid_a");
        let read = |activity, value| {
            aggregate(
                &prefix,
                activity,
                [(&*a, Some(20.)), (&*b, value), (&*other, Some(99.))].into_iter(),
            )
        };
        assert_eq!(read(true, Some(50.)), Some(50.));
        assert_eq!(read(false, Some(50.)), Some(70.));
        assert_eq!(read(true, Some(200.)), None);
        assert_eq!(read(false, None), None);
        assert_eq!(read(false, Some(f64::NAN)), None);
        assert_eq!(
            aggregate(&prefix, true, [(&*other, Some(0.))].into_iter()),
            None
        );
    }
}
