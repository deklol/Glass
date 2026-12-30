//! Discord desktop IPC. Only the worker owns this connection and its pending read.
use serde_json::Value;
use std::{
    cell::UnsafeCell,
    os::windows::io::AsRawHandle,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, HANDLE, HWND, WAIT_TIMEOUT},
        Security::{
            Cryptography::{CERT_NAME_ATTR_TYPE, CertGetNameStringW, szOID_ORGANIZATION_NAME},
            WinTrust::*,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, ReadFile, SECURITY_IDENTIFICATION,
            SECURITY_SQOS_PRESENT, WriteFile,
        },
        System::{
            IO::{CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED},
            Pipes::{GetNamedPipeServerProcessId, GetNamedPipeServerSessionId},
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                CreateEventW, GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
    },
    core::{HRESULT, HSTRING, Owned, PCWSTR, PWSTR},
};

type Result<T> = std::result::Result<T, &'static str>;
pub(super) const ABSENT: &str = "Open Discord desktop to connect.";
pub(super) const CLOSED: &str = "Discord disconnected.";
const CANCELLED: &str = "Discord connection cancelled.";
const INVALID: &str = "Invalid Discord reply.";
pub(super) const UNTRUSTED: &str = "Could not verify the Discord desktop client.";
const MAX_BODY: usize = 2 * 1024 * 1024;
const CHUNK: usize = 4096;

fn signed_by_discord(state: HANDLE) -> bool {
    // SAFETY: Called only for the successful WinVerifyTrust state while still open.
    // Read the leaf of the verified signer chain, never an unrelated embedded certificate.
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        if provider.is_null() {
            return false;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0);
        if signer.is_null() {
            return false;
        }
        let Some(leaf) = WTHelperGetProvCertFromChain(signer, 0).as_ref() else {
            return false;
        };
        if leaf.pCert.is_null() || leaf.dwError != 0 || leaf.fSelfSigned.as_bool() {
            return false;
        }
        let mut org = [0u16; 64];
        let len = CertGetNameStringW(
            leaf.pCert,
            CERT_NAME_ATTR_TYPE,
            0,
            Some(szOID_ORGANIZATION_NAME.as_ptr().cast()),
            Some(&mut org),
        );
        len > 1
            && org[..len as usize - 1]
                .iter()
                .copied()
                .eq("Discord Inc.".encode_utf16())
    }
}

fn trusted_server(pipe: HANDLE) -> Option<u32> {
    let (mut session, mut server_session, mut pid) = (0, 0, 0);
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    // SAFETY: Query the kernel for the connected server, using only a non-inheritable
    // process query handle and independent bounded outputs.
    let _process = unsafe {
        ProcessIdToSessionId(GetCurrentProcessId(), &mut session).ok()?;
        GetNamedPipeServerSessionId(pipe, &mut server_session).ok()?;
        (session == server_session).then_some(())?;
        GetNamedPipeServerProcessId(pipe, &mut pid).ok()?;
        let process = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        QueryFullProcessImageNameW(
            *process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        )
        .ok()?;
        process
    };
    let image = String::from_utf16(&path[..len as usize]).ok()?;
    let image = Path::new(&image);
    image
        .file_name()?
        .eq_ignore_ascii_case("Discord.exe")
        .then_some(())?;
    let (file, _) = crate::files::open_local_file(image).ok()?;
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path.as_ptr()),
        hFile: HANDLE(file.as_raw_handle()),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut policy = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: The locked file, terminated path and provider structures stay live
    // through verification, signer inspection and the mandatory state close.
    unsafe {
        let valid = WinVerifyTrust(HWND::default(), &mut policy, (&raw mut data).cast()) == 0
            && !data.hWVTStateData.is_invalid()
            && signed_by_discord(data.hWVTStateData);
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        let _ = WinVerifyTrust(HWND::default(), &mut policy, (&raw mut data).cast());
        valid.then_some(pid)
    }
}

fn event() -> Result<Owned<HANDLE>> {
    // SAFETY: A fresh manual-reset event is returned with sole ownership.
    unsafe {
        CreateEventW(None, true, false, None)
            .map(|h| Owned::new(h))
            .map_err(|_| CLOSED)
    }
}

fn started(status: windows::core::Result<()>) -> Result<()> {
    match status {
        Ok(()) => Ok(()),
        Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => Ok(()),
        _ => Err(CLOSED),
    }
}

// Windows can still be using both pointers after CancelIoEx returns.
fn cancel_and_wait(file: HANDLE, op: *const OVERLAPPED) {
    let mut count = 0;
    // SAFETY: Each caller keeps the submitted buffer, event and operation alive
    // until GetOverlappedResult has synchronously drained the cancellation race.
    unsafe {
        let _ = CancelIoEx(file, Some(op));
        let _ = GetOverlappedResult(file, op, &mut count, true);
    }
}

fn wait(
    file: HANDLE,
    op: *const OVERLAPPED,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<Option<usize>> {
    let mut count = 0;
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(CANCELLED);
        }
        let ms = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .clamp(1, 150);
        // SAFETY: The caller keeps this one submitted operation and manual event
        // at a fixed address. A timeout leaves the request outstanding.
        match unsafe { GetOverlappedResultEx(file, op, &mut count, ms as u32, false) } {
            Ok(()) if count > 0 => return Ok(Some(count as usize)),
            Err(e) if e.code() == HRESULT::from_win32(WAIT_TIMEOUT.0) => {
                if Instant::now() >= deadline {
                    return Ok(None);
                }
            }
            _ => return Err(CLOSED),
        }
    }
}

struct Read {
    op: OVERLAPPED,
    bytes: [u8; CHUNK],
}

pub(super) struct Pipe {
    pub(super) server_pid: u32,
    file: Owned<HANDLE>,
    ready: Owned<HANDLE>,
    read: Box<UnsafeCell<Read>>,
    pending: bool,
    input: Vec<u8>,
}

impl Drop for Pipe {
    fn drop(&mut self) {
        if self.pending {
            // SAFETY: No reference to an in-flight read is formed.
            let op = unsafe { &raw const (*self.read.get()).op };
            cancel_and_wait(*self.file, op);
        }
    }
}

impl Pipe {
    fn open(path: &HSTRING) -> windows::core::Result<Owned<HANDLE>> {
        // SAFETY: The caller supplies a local pipe name. SQOS limits the server
        // to identification, even before its process has been verified.
        unsafe {
            CreateFileW(
                path,
                (GENERIC_READ | GENERIC_WRITE).0,
                Default::default(),
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                None,
            )
            .map(|h| Owned::new(h))
        }
    }

    fn new(file: Owned<HANDLE>, server_pid: u32) -> Result<Self> {
        Ok(Self {
            server_pid,
            file,
            ready: event()?,
            read: Box::new(UnsafeCell::new(Read {
                op: OVERLAPPED::default(),
                bytes: [0; CHUNK],
            })),
            pending: false,
            input: Vec::new(),
        })
    }

    pub(super) fn connect(cancel: &AtomicBool) -> Result<Self> {
        let mut failure = ABSENT;
        for i in 0..10 {
            if cancel.load(Ordering::Acquire) {
                return Err(CANCELLED);
            }
            let path = HSTRING::from(format!(r"\\.\pipe\discord-ipc-{i}"));
            let Ok(file) = Self::open(&path) else {
                continue;
            };
            let Some(pid) = trusted_server(*file) else {
                failure = UNTRUSTED;
                continue;
            };
            return Self::new(file, pid);
        }
        Err(failure)
    }

    pub(super) fn send(&mut self, op: u32, data: &Value, cancel: &AtomicBool) -> Result<()> {
        let mut packet = vec![0; 8];
        serde_json::to_writer(&mut packet, data).map_err(|_| INVALID)?;
        let len = packet.len() - 8;
        if len > MAX_BODY {
            return Err(INVALID);
        }
        packet[..4].copy_from_slice(&op.to_le_bytes());
        packet[4..8].copy_from_slice(&(len as u32).to_le_bytes());
        self.write(&packet, cancel)
    }

    fn write(&self, packet: &[u8], cancel: &AtomicBool) -> Result<()> {
        if cancel.load(Ordering::Acquire) {
            return Err(CANCELLED);
        }
        let ready = event()?;
        let mut op = OVERLAPPED {
            hEvent: *ready,
            ..Default::default()
        };
        let deadline = Instant::now() + Duration::from_secs(3);
        // SAFETY: This write uses a separate, stable stack operation. The packet
        // remains live until completion or synchronous cancellation below.
        started(unsafe { WriteFile(*self.file, Some(packet), None, Some(&raw mut op)) })?;
        let outcome = wait(*self.file, &raw const op, deadline, cancel);
        if !matches!(outcome, Ok(Some(_))) {
            cancel_and_wait(*self.file, &raw const op);
        }
        match outcome? {
            Some(n) if n == packet.len() => Ok(()),
            _ => Err(CLOSED),
        }
    }

    fn read_more(&mut self, deadline: Instant, cancel: &AtomicBool) -> Result<bool> {
        let read = self.read.get();
        // SAFETY: The allocation never moves. Only access the transfer buffer
        // before submission or after completion. Drop drains any pending read.
        unsafe {
            let op = &raw mut (*read).op;
            if !self.pending {
                *op = OVERLAPPED {
                    hEvent: *self.ready,
                    ..Default::default()
                };
                started(ReadFile(
                    *self.file,
                    Some(&mut (*read).bytes),
                    None,
                    Some(op),
                ))?;
                self.pending = true;
            }
            let Some(size) = wait(*self.file, op, deadline, cancel)? else {
                return Ok(false);
            };
            self.pending = false;
            let chunk = &(*read).bytes;
            self.input.extend_from_slice(&chunk[..size]);
        }
        Ok(true)
    }

    pub(super) fn receive(
        &mut self,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<Option<Value>> {
        let deadline = Instant::now() + timeout;
        loop {
            if cancel.load(Ordering::Acquire) {
                return Err(CANCELLED);
            }
            if let Some((opcode, end)) = frame(&self.input)? {
                match opcode {
                    1 => {
                        let value =
                            serde_json::from_slice(&self.input[8..end]).map_err(|_| INVALID)?;
                        self.input.drain(..end);
                        if self.input.capacity() > 64 * 1024 {
                            self.input.shrink_to(CHUNK);
                        }
                        return Ok(Some(value));
                    }
                    2 => return Err(close_reason(&self.input[8..end])),
                    3 => {
                        self.input[..4].copy_from_slice(&4u32.to_le_bytes());
                        self.write(&self.input[..end], cancel)?;
                    }
                    4 => {}
                    _ => return Err(INVALID),
                }
                self.input.drain(..end);
            } else if Instant::now() >= deadline || !self.read_more(deadline, cancel)? {
                return Ok(None);
            }
        }
    }
}

// Discord uses a different code table for IPC close frames and RPC error replies.
// Do not expose arbitrary server messages or treat a revoked token as a restart.
fn close_reason(body: &[u8]) -> &'static str {
    let code = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| v["code"].as_u64());
    match code {
        Some(4000 | 4001) => "Check the Discord application ID and redirect settings.",
        Some(4002) => crate::service_web::DISCORD_LIMIT,
        Some(4003) => "Discord access was revoked. Connect again to authorize.",
        Some(4004 | 4005) => INVALID,
        _ => CLOSED,
    }
}

fn frame(bytes: &[u8]) -> Result<Option<(u32, usize)>> {
    let Some((opcode, rest)) = bytes.split_first_chunk::<4>() else {
        return Ok(None);
    };
    let Some(length) = rest.first_chunk::<4>() else {
        return Ok(None);
    };
    let opcode = u32::from_le_bytes(*opcode);
    let len = u32::from_le_bytes(*length) as usize;
    if len > MAX_BODY {
        return Err(INVALID);
    }
    Ok((bytes.len() >= 8 + len).then_some((opcode, 8 + len)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_frames_distinguish_a_restart_from_rejection_and_throttling() {
        assert_eq!(close_reason(b""), CLOSED);
        assert_eq!(
            close_reason(br#"{"code":4002}"#),
            crate::service_web::DISCORD_LIMIT
        );
        for code in [4000, 4001, 4003, 4004, 4005] {
            let reason =
                close_reason(format!(r#"{{"code":{code},"message":"private"}}"#).as_bytes());
            assert_ne!(reason, CLOSED);
            assert!(!reason.contains("private"));
        }
    }

    #[test]
    fn pipe_read_survives_timeout_ping_and_cancellation() {
        use std::{
            fs::File,
            io::{Read as _, Write},
            os::windows::io::FromRawHandle,
        };
        use windows::{
            Win32::{
                Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
                System::Pipes::{CreateNamedPipeW, PIPE_NOWAIT, PIPE_REJECT_REMOTE_CLIENTS},
            },
            core::GUID,
        };
        let name = HSTRING::from(format!(r"\\.\pipe\glass-test-{:?}", GUID::new().unwrap()));
        // SAFETY: Only the unique, nonblocking fixture pipe is opened. Transfer
        // the server handle to File and release both ends at the end of the test.
        let mut server = unsafe {
            let h = CreateNamedPipeW(
                &name,
                FILE_FLAG_FIRST_PIPE_INSTANCE | PIPE_ACCESS_DUPLEX,
                PIPE_REJECT_REMOTE_CLIENTS | PIPE_NOWAIT,
                1,
                4096,
                4096,
                0,
                None,
            );
            assert!(!h.is_invalid());
            File::from_raw_handle(h.0)
        };
        let file = Pipe::open(&name).unwrap();
        assert!(trusted_server(*file).is_none());
        let mut pipe = Pipe::new(file, 0).unwrap();
        let cancel = AtomicBool::new(false);
        let short = Duration::from_millis(12);
        server.write_all(b"\x03\0\0\0\x01").unwrap();
        assert_eq!(pipe.receive(short, &cancel), Ok(None));
        server.write_all(b"\0\0\0X\x01\0\0\0\x02\0\0\0{}").unwrap();
        assert_eq!(
            pipe.receive(Duration::from_secs(1), &cancel),
            Ok(Some(serde_json::json!({})))
        );
        let mut pong = [0; 9];
        server.read_exact(&mut pong).unwrap();
        assert_eq!(&pong, b"\x04\0\0\0\x01\0\0\0X");
        assert_eq!(pipe.receive(short, &cancel), Ok(None));
        assert!(pipe.pending);
        cancel.store(true, Ordering::Release);
        assert_eq!(pipe.receive(short, &cancel), Err(CANCELLED));
    }

    #[test]
    fn fragmented_and_coalesced_frames_keep_their_boundaries() {
        let bytes = b"\x01\0\0\0\x02\0\0\0{}\x03\0\0\0\x01\0\0\0\x30";
        for split in 0..10 {
            assert_eq!(frame(&bytes[..split]), Ok(None));
        }
        assert_eq!(frame(bytes), Ok(Some((1, 10))));
        assert_eq!(frame(&bytes[10..]), Ok(Some((3, 9))));
    }

    #[test]
    fn oversized_header_fails_before_body_allocation() {
        let mut bytes = [0u8; 8];
        bytes[4..].copy_from_slice(&(MAX_BODY as u32).to_le_bytes());
        assert_eq!(frame(&bytes), Ok(None));
        bytes[4..].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(frame(&bytes), Err(INVALID));
    }
}
