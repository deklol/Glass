//! Read-only observations for one physical GPU and the CPU package.

mod counters;
mod sensors;

use std::time::{Duration, Instant};
use windows::{
    Wdk::Graphics::Direct3D::{
        D3DKMT_ADAPTER_PERFDATA, D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID,
        D3DKMT_QUERYADAPTERINFO, D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid,
        D3DKMTQueryAdapterInfo, KMTQAITYPE_ADAPTERPERFDATA,
    },
    Win32::{
        Foundation::LUID,
        Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_REMOTE,
            DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND, IDXGIFactory1,
        },
    },
};

#[derive(Clone, Copy, Default, Debug)]
pub struct Reading {
    /// Local DXGI identity, used only to keep samples from different GPUs apart.
    pub adapter_id: Option<u64>,
    pub gpu_percent: Option<f32>,
    pub cpu_c: Option<f32>,
    pub gpu_c: Option<f32>,
    /// Adapter-wide dedicated usage and capacity in bytes.
    pub vram_used: Option<u64>,
    pub vram_total: Option<u64>,
}

#[derive(Default)]
pub struct Hardware {
    adapter: Option<Adapter>,
    retry: Option<Instant>,
    sensors: Option<sensors::Worker>,
}

impl Hardware {
    /// Construct, sample and drop on the observation worker. No polling while idle.
    pub fn sample(&mut self) -> Reading {
        if self.adapter.as_ref().is_some_and(|a| !a.current()) {
            self.adapter = None;
            self.retry = None;
        }
        if self.adapter.is_none() && self.retry.is_none_or(|t| t <= Instant::now()) {
            self.adapter = Adapter::discover();
            self.retry = Some(Instant::now() + Duration::from_secs(60));
        }
        let mut reading = Reading::default();
        let mut vendor = None;
        if let Some(gpu) = &mut self.adapter {
            reading.adapter_id =
                Some((u64::from(gpu.id.HighPart as u32) << 32) | u64::from(gpu.id.LowPart));
            reading.vram_total = gpu.capacity;
            reading.gpu_c = gpu.temperature();
            vendor = gpu.unique_vendor;
            if let Some(counters) = &mut gpu.counters {
                counters.sample(&mut reading);
            }
        }
        let sensors = self.sensors.get_or_insert_with(sensors::Worker::start);
        let (cpu, gpu) = sensors.sample(reading.adapter_id, vendor);
        reading.cpu_c = cpu;
        reading.gpu_c = reading.gpu_c.or(gpu);
        reading
    }
}

struct Adapter {
    factory: IDXGIFactory1,
    id: LUID,
    capacity: Option<u64>,
    unique_vendor: Option<u32>,
    counters: Option<counters::Counters>,
}

fn select(devices: &[DXGI_ADAPTER_DESC1]) -> Option<&DXGI_ADAPTER_DESC1> {
    let excluded = (DXGI_ADAPTER_FLAG_SOFTWARE.0 | DXGI_ADAPTER_FLAG_REMOTE.0) as u32;
    // Prefer the largest dedicated adapter. Keep DXGI display order on ties.
    devices
        .iter()
        .rev()
        .filter(|d| d.Flags & excluded == 0)
        .max_by_key(|d| d.DedicatedVideoMemory)
}

impl Adapter {
    fn discover() -> Option<Self> {
        // SAFETY: Only read descriptions. All DXGI objects stay on this worker.
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1().ok()? };
        let mut devices = Vec::new();
        for i in 0..=32 {
            // SAFETY: DXGI owns enumeration and fills a value without borrowed fields.
            let adapter = match unsafe { factory.EnumAdapters1(i) } {
                Ok(adapter) if i < 32 => adapter,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                _ => return None,
            };
            // SAFETY: The adapter reference is live for the call.
            devices.push(unsafe { adapter.GetDesc1().ok()? });
        }
        let gpu = select(&devices)?;
        let id = gpu.AdapterLuid;
        let unique = devices
            .iter()
            .filter(|d| d.VendorId == gpu.VendorId)
            .count()
            == 1;
        Some(Self {
            factory,
            id,
            capacity: (gpu.DedicatedVideoMemory > 0).then_some(gpu.DedicatedVideoMemory as u64),
            unique_vendor: unique.then_some(gpu.VendorId),
            counters: counters::Counters::open(id),
        })
    }

    fn current(&self) -> bool {
        // SAFETY: The factory stays alive throughout the adapter change check.
        unsafe { self.factory.IsCurrent().as_bool() }
    }

    fn temperature(&self) -> Option<f32> {
        let mut adapter = D3DKMT_OPENADAPTERFROMLUID {
            AdapterLuid: self.id,
            hAdapter: 0,
        };
        let mut data = D3DKMT_ADAPTER_PERFDATA::default();
        // SAFETY: GDI opens the selected adapter, writes one fixed-size value
        // for physical node zero and retains no pointers. Close even on failure.
        unsafe {
            if D3DKMTOpenAdapterFromLuid(&mut adapter).is_err() {
                return None;
            }
            let status = D3DKMTQueryAdapterInfo(&mut D3DKMT_QUERYADAPTERINFO {
                hAdapter: adapter.hAdapter,
                Type: KMTQAITYPE_ADAPTERPERFDATA,
                pPrivateDriverData: (&raw mut data).cast(),
                PrivateDriverDataSize: size_of_val(&data) as u32,
            });
            let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
                hAdapter: adapter.hAdapter,
            });
            if status.is_err() {
                return None;
            }
        }
        celsius(data.Temperature as f32 / 10.)
    }
}

fn celsius(value: f32) -> Option<f32> {
    (value > 0. && value <= 150.).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choose_hardware_and_preserve_display_order() {
        let gpu = |memory, flags, id| DXGI_ADAPTER_DESC1 {
            DedicatedVideoMemory: memory,
            Flags: flags,
            DeviceId: id,
            ..Default::default()
        };
        let mut devices = vec![
            gpu(32, DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32, 1),
            gpu(16, DXGI_ADAPTER_FLAG_REMOTE.0 as u32, 2),
        ];
        assert!(select(&devices).is_none());
        devices.extend([gpu(0, 0, 3), gpu(8, 0, 4), gpu(8, 0, 5)]);
        assert_eq!(select(&devices).map(|d| d.DeviceId), Some(4));
    }
}
