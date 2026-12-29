//! First Rust panic only. Native termination is observed by the trial runner.
use std::{
    fs::File,
    io::{self, Write},
    panic::{self, PanicHookInfo},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use windows::Win32::System::{
    Diagnostics::Debug::RtlCaptureStackBackTrace,
    LibraryLoader::GetModuleHandleW,
    ProcessStatus::{K32GetModuleInformation, MODULEINFO},
    Threading::GetCurrentProcess,
};

type Hook = Box<dyn Fn(&PanicHookInfo<'_>) + Sync + Send>;

pub(super) struct Monitor {
    seen: Arc<AtomicBool>,
    previous: Option<Hook>,
}

pub(super) fn module() -> Option<(usize, usize)> {
    let mut info = MODULEINFO::default();
    // SAFETY: The pseudo-handle and current executable are borrowed only for
    // this call. K32 writes to a fully sized module information structure.
    unsafe {
        let image = GetModuleHandleW(None).ok()?;
        K32GetModuleInformation(
            GetCurrentProcess(),
            image,
            &mut info,
            size_of::<MODULEINFO>() as u32,
        )
        .as_bool()
        .then_some((info.lpBaseOfDll as usize, info.SizeOfImage as usize))
    }
}

fn relative(image: (usize, usize), pc: usize) -> Option<usize> {
    pc.checked_sub(image.0).filter(|&offset| offset < image.1)
}

pub(super) fn write_panic(
    mut file: impl Write,
    info: &PanicHookInfo<'_>,
    image: Option<(usize, usize)>,
) -> io::Result<()> {
    writeln!(file, "Glass Rust panic")?;
    if let Some(location) = info.location() {
        let name = location
            .file()
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("unknown");
        writeln!(file, "{}:{}:{}", name, location.line(), location.column())?;
    }
    if let Some(image) = image {
        let mut frames = [std::ptr::null_mut(); 48];
        // SAFETY: The binding bounds the current-thread stack walk to the local
        // array. Only relative addresses inside this executable leave the hook.
        let count = unsafe { RtlCaptureStackBackTrace(1, &mut frames, None) };
        for &pc in frames.iter().take(usize::from(count)) {
            if let Some(offset) = relative(image, pc as usize) {
                writeln!(file, "glass+{offset:#x}")?;
            }
        }
    }
    Ok(())
}

impl Monitor {
    pub fn start(dir: &Path) -> io::Result<Self> {
        let image = module();
        let file = File::create_new(dir.join("panic.log"))?;
        let seen = Arc::new(AtomicBool::new(false));
        let claimed = seen.clone();
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if !claimed.swap(true, Ordering::AcqRel) {
                // No panic payload, window names, source paths or memory dump.
                let _ = write_panic(&file, info, image).and_then(|_| file.sync_all());
            }
        }));
        Ok(Self {
            seen,
            previous: Some(previous),
        })
    }

    pub fn occurred(&self) -> bool {
        self.seen.load(Ordering::Acquire)
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        if !std::thread::panicking()
            && let Some(previous) = self.previous.take()
        {
            panic::set_hook(previous);
        }
    }
}

#[test]
fn stack_report_excludes_addresses_outside_glass() {
    let image = (4096, 1024);
    assert_eq!(relative(image, 4095), None);
    assert_eq!(relative(image, 4352), Some(256));
    assert_eq!(relative(image, 5120), None);
}
