//! The virtual loopback interface is activated on the audio worker's MTA.
//! It has no mix format. Request shared PCM and let WASAPI convert the tree.
use super::{BUFFER_40_MS, FLAGS, Format, GlowSource};
use std::{
    mem::ManuallyDrop,
    sync::mpsc::{SyncSender, sync_channel},
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{E_FAIL, HANDLE, WAIT_TIMEOUT},
        Media::Audio::{
            AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
            AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
            AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
            ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
            IActivateAudioInterfaceCompletionHandler,
            IActivateAudioInterfaceCompletionHandler_Impl, IAudioClient,
            PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
            PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVE_FORMAT_PCM, WAVEFORMATEX,
        },
        System::{
            Com::{
                BLOB,
                StructuredStorage::{
                    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
                },
            },
            Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
                WaitForSingleObject,
            },
            Variant::VT_BLOB,
        },
    },
    core::{ComObject, Interface, Owned, Ref, Result, implement},
};

const STEREO: WAVEFORMATEX = WAVEFORMATEX {
    wFormatTag: WAVE_FORMAT_PCM as u16,
    nChannels: 2,
    nSamplesPerSec: 44_100,
    nAvgBytesPerSec: 44_100 * 4,
    nBlockAlign: 4,
    wBitsPerSample: 16,
    cbSize: 0,
};

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Completion {
    done: SyncSender<()>,
    // PROPVARIANT::drop would call PropVariantClear on the borrowed blob.
    // The box alone owns the bytes until COM releases its last reference.
    input: ManuallyDrop<PROPVARIANT>,
    _params: Box<AUDIOCLIENT_ACTIVATION_PARAMS>,
}

impl Completion {
    fn new(pid: u32, exclude: bool, done: SyncSender<()>) -> Self {
        let params = Box::new(AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: pid,
                    ProcessLoopbackMode: if exclude {
                        PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE
                    } else {
                        PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE
                    },
                },
            },
        });
        let blob = BLOB {
            cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
            // BLOB lacks a const field. ActivateAudioInterfaceAsync takes input only.
            pBlobData: std::ptr::from_ref(&*params).cast_mut().cast(),
        };
        let input = ManuallyDrop::new(PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_BLOB,
                    Anonymous: PROPVARIANT_0_0_0 { blob },
                    ..Default::default()
                }),
            },
        });
        Self {
            done,
            input,
            _params: params,
        }
    }
}

impl IActivateAudioInterfaceCompletionHandler_Impl for Completion_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        // There is no cancellation method on the WASAPI operation. A timed
        // out worker drops its receiver. A late notification is harmless.
        let _ = self.done.try_send(());
        Ok(())
    }
}

pub(super) fn running(process: &Owned<HANDLE>) -> bool {
    // SAFETY: Borrow a live SYNCHRONIZE handle for a zero-time exit check.
    unsafe { WaitForSingleObject(**process, 0) == WAIT_TIMEOUT }
}

pub(super) fn open(target: GlowSource) -> Option<(IAudioClient, Format, Owned<HANDLE>)> {
    let (pid, exclude) = match target {
        GlowSource::Process(pid) => (pid, false),
        GlowSource::ExceptDiscord(pid) => (pid, true),
        GlowSource::Meter | GlowSource::Unresolved => return None,
    };
    if pid == 0 {
        return None;
    }
    // SAFETY: Non-inheritable read-only handle. Keep it until stream teardown.
    let process = unsafe {
        Owned::new(
            OpenProcess(
                PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            )
            .ok()?,
        )
    };
    let image = super::super::image(*process)?;
    if !running(&process) || super::super::discord_executable(&image)? != exclude {
        return None;
    }
    let (send, receive) = sync_channel(1);
    let callback = ComObject::new(Completion::new(pid, exclude, send));
    let handler = callback.to_interface::<IActivateAudioInterfaceCompletionHandler>();
    // SAFETY: COM retains the agile callback and its input until completion.
    // The device path and IID are fixed. No worker stack address escapes.
    let operation = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*callback.input),
            &handler,
        )
        .ok()?
    };
    receive.recv_timeout(Duration::from_secs(2)).ok()?;
    let mut status = E_FAIL;
    let mut object = None;
    // SAFETY: Completion signalled. Retrieve the result on the same MTA,
    // check both HRESULTs, then pass a complete fixed-size PCM format.
    unsafe {
        operation.GetActivateResult(&mut status, &mut object).ok()?;
        if status.is_err() {
            return None;
        }
        let client = object?.cast::<IAudioClient>().ok()?;
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                FLAGS | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                BUFFER_40_MS,
                0,
                &STEREO,
                None,
            )
            .ok()?;
        running(&process).then_some((client, Format::parse(STEREO, None)?, process))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::audio::loopback::Loopback;

    #[test]
    fn process_activation_is_tree_only_and_late_completion_does_not_block() {
        let (send, receive) = sync_channel(1);
        let callback = ComObject::new(Completion::new(37, false, send));
        // SAFETY: Completion constructs this read-only VT_BLOB with the
        // process-loopback variant. Its storage is owned by callback.
        unsafe {
            let variant = &*callback.input.Anonymous.Anonymous;
            assert_eq!(variant.vt, VT_BLOB);
            let blob = variant.Anonymous.blob;
            assert_eq!(
                blob.cbSize as usize,
                size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>()
            );
            let data = &*blob.pBlobData.cast::<AUDIOCLIENT_ACTIVATION_PARAMS>();
            assert_eq!(
                data.ActivationType,
                AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK
            );
            let tree = data.Anonymous.ProcessLoopbackParams;
            assert_eq!(tree.TargetProcessId, 37);
            assert_eq!(
                tree.ProcessLoopbackMode,
                PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE
            );
        }
        let handler = callback.to_interface::<IActivateAudioInterfaceCompletionHandler>();
        drop(callback);
        drop(receive);
        // SAFETY: This synthetic callback only signals the channel. It never
        // reads the null operation argument or invokes a Windows audio API.
        unsafe { handler.ActivateCompleted(None).unwrap() };
        assert!(open(GlowSource::Process(0)).is_none());
        assert!(open(GlowSource::ExceptDiscord(0)).is_none());
        assert!(open(GlowSource::Meter).is_none());
        let (send, _) = sync_channel(1);
        let excluded = Completion::new(37, true, send);
        // SAFETY: Inspect only the initialized process-loopback field.
        let params = unsafe { excluded._params.Anonymous.ProcessLoopbackParams };
        assert_eq!(params.TargetProcessId, 37);
        assert_eq!(
            params.ProcessLoopbackMode,
            PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE
        );
    }

    #[test]
    #[ignore = "Windows 11 process loopback, run alone against this silent test binary only"]
    fn trial_process_loopback_only_the_silent_test_process() -> Result<()> {
        use windows::Win32::System::{
            Threading::CreateEventW,
            WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        };
        // SAFETY: The borrowed auto-reset event outlives the stream. The
        // isolated test thread owns the MTA. No packet is ever requested.
        let opened = unsafe {
            let event = Owned::new(CreateEventW(None, false, false, None)?);
            RoInitialize(RO_INIT_MULTITHREADED)?;
            let opened = Loopback::open(*event, GlowSource::Process(std::process::id()))
                .is_some_and(|stream| {
                    stream.current()
                        && stream.format.rate == 44_100
                        && stream.format.channels == 2
                        && stream.format.bytes == 2
                        && !stream.format.float
                });
            RoUninitialize();
            opened
        };
        assert!(opened, "Windows refused synthetic process loopback");
        Ok(())
    }
}
