//! One event-driven render stream for all visible bars. The scalar mailbox
//! never holds samples or queues old beats behind a busy UI.
use super::loopback::{FRESH_MS, Loopback};
use crate::{GlowSource, diagnostics};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{
        SystemInformation::GetTickCount,
        Threading::{CreateEventW, SetEvent, WaitForMultipleObjects},
        WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    },
};

struct Signals {
    stop: OwnedHandle,
    pulse: Mailbox,
}

fn ticks() -> u32 {
    // SAFETY: Read the wrapping system clock. No caller-owned memory.
    unsafe { GetTickCount() }
}

// The event is only a wakeup. Its MSG.time can predate the latest beat.
// The entire sample is one atomic value, with no other data to publish.
#[derive(Default)]
struct Mailbox(AtomicU64);

impl Mailbox {
    fn post(&self, strength: f32, now: u32, last_wake: &mut u32, wake: impl FnOnce() -> bool) {
        if !strength.is_finite() || strength <= 0. {
            return;
        }
        let pulse = u64::from(now) << 32 | u64::from(strength.to_bits());
        let pending = self.0.swap(pulse, Ordering::Relaxed) != 0;
        // A nested Windows message loop can swallow a posted thread message.
        // Bound coalescing by the last wake, not the continuously updated beat.
        if pending && now.wrapping_sub(*last_wake) < FRESH_MS {
            return;
        }
        if wake() {
            *last_wake = now;
        } else {
            // Only this worker publishes. Let the next beat retry immediately.
            self.0.store(0, Ordering::Relaxed);
        }
    }

    fn take(&self, clock: impl FnOnce() -> u32) -> Option<f32> {
        let pulse = self.0.swap(0, Ordering::Relaxed);
        // Read the clock after taking the sample to avoid racing a newer stamp.
        let at = (pulse >> 32) as u32;
        (pulse != 0 && clock().wrapping_sub(at) < FRESH_MS).then(|| f32::from_bits(pulse as u32))
    }
}

fn event() -> Option<OwnedHandle> {
    // SAFETY: One unnamed auto-reset event. Transfer sole ownership on success.
    unsafe {
        let handle = CreateEventW(None, false, false, None).ok()?;
        Some(OwnedHandle::from_raw_handle(handle.0))
    }
}

pub(crate) struct PulseStream {
    shared: Arc<Signals>,
    thread: JoinHandle<()>,
}

impl PulseStream {
    pub(crate) fn start(
        process: GlowSource,
        wake: impl Fn() -> bool + Send + 'static,
    ) -> Option<Self> {
        let shared = Arc::new(Signals {
            stop: event()?,
            pulse: Mailbox::default(),
        });
        let signals = shared.clone();
        let thread = thread::Builder::new()
            .name("Glass audio glow".into())
            .spawn(move || {
                // SAFETY: This worker owns the apartment. All stream interfaces
                // are dropped inside listen before balancing initialization.
                if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
                    listen(&signals, process, wake);
                    // SAFETY: Balance this thread's successful initialization.
                    unsafe { RoUninitialize() };
                }
            })
            .ok()?;
        Some(Self { shared, thread })
    }

    pub(crate) fn finished(&self) -> bool {
        self.thread.is_finished()
    }

    pub(crate) fn take(&self) -> Option<f32> {
        self.shared.pulse.take(ticks)
    }
}

impl Drop for PulseStream {
    fn drop(&mut self) {
        // SAFETY: The worker holds its own Arc until after the wait returns.
        // Never wait for an audio driver on the UI thread.
        unsafe {
            let _ = SetEvent(HANDLE(self.shared.stop.as_raw_handle()));
        }
    }
}

fn listen(signals: &Signals, process: GlowSource, wake: impl Fn() -> bool) {
    let Some(ready) = event() else { return };
    let handles = [
        HANDLE(signals.stop.as_raw_handle()),
        HANDLE(ready.as_raw_handle()),
    ];
    let Some(mut stream) = Loopback::open(handles[1], process) else {
        return;
    };
    diagnostics::record("glow.connected", 1);
    let mut check = Instant::now();
    let mut last_wake = 0;
    loop {
        // SAFETY: Both events stay alive until after the stream is released.
        let status = unsafe { WaitForMultipleObjects(&handles, false, 2000) };
        if status == WAIT_OBJECT_0 {
            break;
        }
        if status.0 == WAIT_OBJECT_0.0 + 1 {
            let received = ticks();
            match stream.drain() {
                Ok(Some((strength, age))) => {
                    signals
                        .pulse
                        .post(strength, received.wrapping_sub(age), &mut last_wake, &wake);
                }
                Ok(None) => {}
                Err(_) => break,
            }
        } else if status != WAIT_TIMEOUT {
            break;
        }
        if check.elapsed() >= Duration::from_secs(2) {
            if !stream.current() {
                break;
            }
            check = Instant::now();
        }
    }
    diagnostics::record("glow.disconnected", 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_wakeup_delivers_the_latest_sample_once() {
        let mailbox = Mailbox::default();
        let mut wake = 0;
        mailbox.post(0.9, 10, &mut wake, || true);
        mailbox.post(0.4, 95, &mut wake, || panic!("wake already pending"));
        assert_eq!(mailbox.take(|| 120), Some(0.4));
        assert_eq!(mailbox.take(|| 121), None);
        mailbox.post(0.5, 122, &mut wake, || true);
        assert_eq!(mailbox.take(|| 222), None);
    }

    #[test]
    fn swallowed_or_failed_wakeup_never_blocks_the_stream() {
        let mailbox = Mailbox::default();
        let mut wake = 0;
        mailbox.post(0.2, 1, &mut wake, || false);
        mailbox.post(0.7, 2, &mut wake, || true);
        assert_eq!(wake, 2);
        mailbox.post(0.3, 90, &mut wake, || panic!("wake already pending"));
        mailbox.post(0.8, 104, &mut wake, || false);
        assert_eq!(mailbox.take(|| 104), None);
        mailbox.post(0.6, 105, &mut wake, || true);
        assert_eq!(wake, 105);
        assert_eq!(mailbox.take(|| 106), Some(0.6));
    }

    #[test]
    fn invalid_samples_do_not_replace_a_valid_hit_across_tick_wrap() {
        let mailbox = Mailbox::default();
        let mut wake = 0;
        mailbox.post(0.5, u32::MAX - 24, &mut wake, || true);
        for value in [0., -1., f32::NAN, f32::INFINITY] {
            mailbox.post(value, 1, &mut wake, || panic!("invalid sample"));
        }
        assert_eq!(mailbox.take(|| 32), Some(0.5));
    }
}
