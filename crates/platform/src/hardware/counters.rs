//! Windows GPU Engine is per process. GPU Adapter Memory is already device-wide.

use super::Reading;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::LUID,
        System::Performance::{
            PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE,
            PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_FMT_LARGE, PDH_HCOUNTER, PDH_HQUERY,
            PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCollectQueryData,
            PdhGetFormattedCounterArrayW, PdhGetFormattedCounterValue, PdhOpenQueryW,
        },
    },
    core::{HSTRING, Owned, PCWSTR, w},
};

pub(super) struct Counters {
    query: Owned<PDH_HQUERY>,
    engines: Option<PDH_HCOUNTER>,
    memory: Option<PDH_HCOUNTER>,
    instance: String,
    rows: Vec<PDH_FMT_COUNTERVALUE_ITEM_W>,
    previous: Option<Instant>,
}

impl Counters {
    pub fn open(id: LUID) -> Option<Self> {
        let instance = format!("luid_0x{:08x}_0x{:08x}_phys_0", id.HighPart, id.LowPart);
        let path = HSTRING::from(format!(r"\GPU Adapter Memory({instance})\Dedicated Usage"));
        let mut handle = PDH_HQUERY::default();
        // SAFETY: Null source selects the local machine. The owned query closes
        // both counters on every exit, including partial registration.
        let query = unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut handle) != 0 {
                return None;
            }
            Owned::new(handle)
        };
        let add = |path: PCWSTR| {
            let mut counter = PDH_HCOUNTER::default();
            // SAFETY: Both counter paths are live NUL-terminated strings copied by PDH.
            let status = unsafe { PdhAddEnglishCounterW(*query, path, 0, &mut counter) };
            (status == 0).then_some(counter)
        };
        let engines = add(w!(r"\GPU Engine(*)\Utilization Percentage"));
        let memory = add(PCWSTR(path.as_ptr()));
        (engines.is_some() || memory.is_some()).then_some(Self {
            query,
            engines,
            memory,
            instance,
            rows: Vec::new(),
            previous: None,
        })
    }

    pub fn sample(&mut self, reading: &mut Reading) {
        // SAFETY: The query and both attached counters belong to this worker.
        if unsafe { PdhCollectQueryData(*self.query) } != 0 {
            self.previous = None;
            return;
        }
        if let (Some(counter), Some(total)) = (self.memory, reading.vram_total) {
            let mut value = PDH_FMT_COUNTERVALUE::default();
            // SAFETY: PDH_FMT_LARGE selects the signed 64-bit union field.
            unsafe {
                if PdhGetFormattedCounterValue(counter, PDH_FMT_LARGE, None, &mut value) == 0
                    && valid(value.CStatus)
                {
                    reading.vram_used = u64::try_from(value.Anonymous.largeValue)
                        .ok()
                        .filter(|n| *n <= total);
                }
            }
        }
        // Rate counters need two recent samples. Skip the interval spanning a pause.
        if let Some(last) = self.previous.replace(Instant::now())
            && last.elapsed() < Duration::from_secs(5)
            && let Some(engine) = self.engines
        {
            reading.gpu_percent = self.usage(engine);
        }
    }

    fn usage(&mut self, counter: PDH_HCOUNTER) -> Option<f32> {
        let (mut bytes, mut count) = (0, 0);
        // SAFETY: Ask for storage first, including inline instance strings. The
        // typed allocation ensures alignment. Ignore a changed size until next poll.
        unsafe {
            if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None)
                != PDH_MORE_DATA
                || !(1..=4_194_304).contains(&bytes)
            {
                return None;
            }
            let len = (bytes as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>());
            self.rows
                .try_reserve_exact(len.saturating_sub(self.rows.len()))
                .ok()?;
            self.rows
                .resize(len, PDH_FMT_COUNTERVALUE_ITEM_W::default());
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
        let mut loads = Loads::default();
        let mut name = String::with_capacity(96);
        for row in self.rows.get(..count as usize)? {
            if row.szName.is_null() || !valid(row.FmtValue.CStatus) {
                continue;
            }
            // SAFETY: A successful PDH_FMT_DOUBLE query returns a double
            // and an inline NUL-terminated name valid while rows is borrowed.
            let (label, usage) =
                unsafe { (row.szName.as_wide(), row.FmtValue.Anonymous.doubleValue) };
            name.clear();
            name.extend(
                char::decode_utf16(label.iter().copied())
                    .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)),
            );
            loads.record(&self.instance, &name, usage);
        }
        loads.busiest
    }
}

fn valid(status: u32) -> bool {
    matches!(status, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA)
}

#[derive(Default)]
struct Loads {
    engines: HashMap<u32, f64>,
    busiest: Option<f32>,
}

impl Loads {
    fn record(&mut self, instance: &str, name: &str, value: f64) {
        let Some((_, suffix)) = name.strip_prefix("pid_").and_then(|s| s.split_once('_')) else {
            return;
        };
        let Some((device, engine)) = suffix.split_once("_eng_") else {
            return;
        };
        if !device.eq_ignore_ascii_case(instance) || !(0.0..=100.0).contains(&value) {
            return;
        }
        let Ok(id) = engine.split('_').next().unwrap_or_default().parse::<u32>() else {
            return;
        };
        // Sum processes sharing one engine, then take the busiest engine.
        let sum = self.engines.entry(id).or_default();
        *sum += value;
        self.busiest = Some(self.busiest.unwrap_or_default().max(sum.min(100.) as f32));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregate_only_matching_processes_and_distinct_engines() {
        let gpu = "luid_0x00000000_0x0000abcd_phys_0";
        let mut loads = Loads::default();
        loads.record(gpu, "pid_6_luid_0x00000000_0x0000abcd_phys_1_eng_0", 90.);
        loads.record(
            gpu,
            "pid_6_luid_0x00000000_0x0000abcd_phys_0_eng_0",
            f64::NAN,
        );
        assert_eq!(loads.busiest, None);
        loads.record(gpu, &format!("pid_1_{gpu}_eng_0_engtype_3D"), 0.);
        assert_eq!(loads.busiest, Some(0.));
        loads.record(gpu, &format!("pid_1_{gpu}_eng_0_engtype_3D"), 40.);
        loads.record(gpu, &format!("pid_2_{gpu}_eng_0_engtype_3D"), 25.);
        loads.record(gpu, &format!("pid_1_{gpu}_eng_1_engtype_Copy"), 55.);
        assert_eq!(loads.busiest, Some(65.));
    }
}
