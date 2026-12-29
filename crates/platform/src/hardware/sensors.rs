//! Optional temperature providers. All WMI interfaces live on one private MTA.

use super::celsius;
use std::{
    sync::mpsc::{Receiver, SyncSender, sync_channel},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{S_FALSE, S_OK},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoSetProxyBlanket, CoUninitialize, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
            },
            Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE},
            Variant::{VARIANT, VT_BSTR, VT_R4, VT_R8},
            Wmi::{
                IWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_CONNECT_USE_MAX_WAIT,
                WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WbemLocator,
            },
        },
    },
    core::{BSTR, PCWSTR, w},
};

#[derive(Clone, Copy)]
struct Request {
    at: Instant,
    adapter_id: Option<u64>,
}

pub(super) struct Worker {
    ask: SyncSender<Request>,
    ready: Receiver<(Request, Sensors)>,
}

impl Worker {
    pub fn start() -> Self {
        let (ask, requests) = sync_channel(1);
        let (send, ready) = sync_channel(1);
        // A failed spawn disconnects both queues and leaves readings unavailable.
        let _ = thread::Builder::new()
            .name("Glass temperature".into())
            .spawn(move || {
                // SAFETY: Dedicated worker. All WMI objects are dropped by
                // observe before the matching uninitialisation on this thread.
                if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok() {
                    observe(requests, send);
                    // SAFETY: Balanced with the successful initialisation above.
                    unsafe { CoUninitialize() };
                }
            });
        Self { ask, ready }
    }

    pub fn sample(
        &self,
        adapter_id: Option<u64>,
        vendor: Option<u32>,
    ) -> (Option<f32>, Option<f32>) {
        let response = self.ready.try_recv();
        let _ = self.ask.try_send(Request {
            at: Instant::now(),
            adapter_id,
        });
        if let Ok((request, sensors)) = response
            && request.at.elapsed() < Duration::from_secs(5)
        {
            return sensors.values(vendor.filter(|_| request.adapter_id == adapter_id));
        }
        (None, None)
    }
}

fn observe(requests: Receiver<Request>, send: SyncSender<(Request, Sensors)>) {
    let mut service = None;
    let mut retry = None;
    for request in requests {
        let at = request.at;
        if retry.is_some_and(|due| at < due) || at.elapsed() > Duration::from_secs(1) {
            continue;
        }
        let readings = service.as_ref().and_then(query).or_else(|| {
            service = None;
            for namespace in [r"ROOT\LibreHardwareMonitor", r"ROOT\OpenHardwareMonitor"] {
                if let Some(provider) = connect(namespace)
                    && let Some(data) = query(&provider)
                {
                    service = Some(provider);
                    return Some(data);
                }
            }
            None
        });
        if let Some(data) = readings {
            let _ = send.try_send((request, data));
        } else {
            retry = Some(Instant::now() + Duration::from_secs(60));
        }
    }
}

fn connect(namespace: &str) -> Option<IWbemServices> {
    let empty = BSTR::new();
    // SAFETY: Only fixed local namespaces using the caller's existing identity.
    // Set authentication on this proxy without changing process-wide security.
    unsafe {
        let locator: IWbemLocator =
            CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
        let service = locator
            .ConnectServer(
                &BSTR::from(namespace),
                &empty,
                &empty,
                &empty,
                WBEM_FLAG_CONNECT_USE_MAX_WAIT.0,
                &empty,
                None,
            )
            .ok()?;
        CoSetProxyBlanket(
            &service,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
        .ok()?;
        Some(service)
    }
}

fn query(service: &IWbemServices) -> Option<Sensors> {
    let mut sensors = Sensors::default();
    let deadline = Instant::now() + Duration::from_millis(400);
    // SAFETY: Fixed, read-only WQL. Each forward-only call fills one owned COM
    // reference. Discard partial enumerations on timeout or provider failure.
    unsafe {
        let rows = service
            .ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from(
                    "SELECT Parent, Name, Value FROM Sensor WHERE SensorType='Temperature'",
                ),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
            .ok()?;
        for _ in 0..256 {
            let wait = deadline
                .checked_duration_since(Instant::now())?
                .as_millis()
                .min(100);
            let mut row = [None];
            let mut count = 0;
            match rows.Next(wait as i32, &mut row, &mut count) {
                S_FALSE if count == 0 => return (!sensors.empty()).then_some(sensors),
                S_OK if count == 1 => sensors.read(row[0].as_ref()?),
                _ => return None,
            }
        }
    }
    None
}

#[derive(Default)]
struct Sensors {
    cpu: Option<(bool, u32)>,
    multiple_cpus: bool,
    package: Option<f32>,
    core: Option<f32>,
    // NVIDIA, AMD, Intel. The DXGI adapter must be unique for its vendor.
    gpu: [Option<f32>; 3],
    ambiguous_gpu: [bool; 3],
}

impl Sensors {
    fn empty(&self) -> bool {
        self.package.is_none() && self.core.is_none() && self.gpu == [None; 3]
    }

    fn values(&self, vendor: Option<u32>) -> (Option<f32>, Option<f32>) {
        let cpu = if self.multiple_cpus {
            None
        } else {
            self.package.or(self.core)
        };
        let index = match vendor {
            Some(0x10de) => 0,
            Some(0x1002) => 1,
            Some(0x8086) => 2,
            _ => return (cpu, None),
        };
        (cpu, self.gpu[index].filter(|_| !self.ambiguous_gpu[index]))
    }

    fn read(&mut self, row: &IWbemClassObject) {
        let property = |key: PCWSTR| {
            let mut value = VARIANT::default();
            // SAFETY: Each key is a static wide literal. The owning VARIANT
            // releases the returned value on this thread, including on errors.
            unsafe { row.Get(key, 0, &mut value, None, None) }.ok()?;
            Some(value)
        };
        let text = |key| {
            let value = property(key)?;
            if value.vt() != VT_BSTR {
                return None;
            }
            Some(BSTR::try_from(&value).ok()?.to_string())
        };
        if let Some(value) = property(w!("Value"))
            && matches!(value.vt(), VT_R4 | VT_R8)
            && let Ok(value) = f64::try_from(&value)
            && let (Some(parent), Some(name)) = (text(w!("Parent")), text(w!("Name")))
        {
            self.record(&parent, &name, value as f32);
        }
    }

    fn record(&mut self, parent: &str, name: &str, value: f32) {
        let Some(value) = celsius(value) else {
            return;
        };
        let Some((kind, index)) = parent.strip_prefix('/').and_then(|s| s.split_once('/')) else {
            return;
        };
        let Ok(index) = index.parse::<u32>() else {
            return;
        };
        if name == "GPU Core" {
            let vendor = match kind {
                "gpu-nvidia" | "nvidiagpu" => 0,
                "gpu-amd" | "atigpu" => 1,
                "gpu-intel" => 2,
                _ => return,
            };
            self.ambiguous_gpu[vendor] |= self.gpu[vendor].replace(value).is_some();
            return;
        }
        let target = match (kind, name) {
            ("intelcpu" | "amdcpu", "CPU Package" | "Core (Tctl/Tdie)" | "CPU (Tctl/Tdie)") => {
                &mut self.package
            }
            ("intelcpu" | "amdcpu", name)
                if name
                    .strip_prefix("CPU Core #")
                    .is_some_and(|n| n.parse::<u32>().is_ok()) =>
            {
                &mut self.core
            }
            _ => return,
        };
        let cpu = (kind == "intelcpu", index);
        self.multiple_cpus |= self.cpu.replace(cpu).is_some_and(|first| first != cpu);
        *target = Some(target.unwrap_or(value).max(value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_unrelated_and_unavailable_temperatures() {
        let mut sensors = Sensors::default();
        sensors.record("/mainboard/0", "CPU Package", 74.);
        sensors.record("/intelcpu/0", "CPU Package", f32::NAN);
        sensors.record("/intelcpu/0", "CPU Core #1 Distance to TjMax", 32.);
        sensors.record("/gpu-nvidia/0", "GPU Core", 0.);
        sensors.record("/gpu-nvidia/0", "GPU Memory", 50.);
        assert!(sensors.empty());
    }

    #[test]
    fn multiple_package_or_gpu_sources_cannot_masquerade_as_one_sensor() {
        let mut sensors = Sensors::default();
        sensors.record("/intelcpu/0", "CPU Package", 49.);
        sensors.record("/gpu-nvidia/0", "GPU Core", 50.);
        sensors.record("/gpu-nvidia/1", "GPU Core", 75.);
        assert_eq!(sensors.values(Some(0x10de)), (Some(49.), None));
        sensors.record("/intelcpu/1", "CPU Package", 66.);
        sensors.record("/gpu-amd/0", "GPU Core", 39.);
        assert_eq!(sensors.values(Some(0x1002)), (None, Some(39.)));
    }

    #[test]
    fn prefer_package_over_hottest_core_and_require_matching_gpu() {
        let mut sensors = Sensors::default();
        sensors.record("/intelcpu/0", "CPU Core #1", 71.);
        sensors.record("/intelcpu/0", "CPU Core #2", 62.);
        sensors.record("/gpu-nvidia/0", "GPU Core", 53.);
        assert_eq!(sensors.values(None), (Some(71.), None));
        sensors.record("/intelcpu/0", "CPU Package", 66.);
        assert_eq!(sensors.values(Some(0x1002)), (Some(66.), None));
        assert_eq!(sensors.values(Some(0x10de)), (Some(66.), Some(53.)));
    }
}
