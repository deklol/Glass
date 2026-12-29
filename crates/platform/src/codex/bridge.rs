//! A transient FIFO in a Windows private namespace restricted to this logon.
//! Only Glass creates it. Hooks open it briefly and never start a receiver.
use super::valid_id;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows::{
    Win32::{
        Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_ABANDONED, WAIT_OBJECT_0},
        Security::{
            GetTokenInformation, SECURITY_MAX_SID_SIZE, TOKEN_GROUPS, TOKEN_QUERY, TokenLogonSid,
        },
        System::{
            Memory::{
                CreateFileMappingW, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
                OpenFileMappingW, PAGE_READWRITE, UnmapViewOfFile,
            },
            Threading::{
                AddSIDToBoundaryDescriptor, ClosePrivateNamespace, CreateBoundaryDescriptorW,
                CreateMutexW, CreatePrivateNamespaceW, DeleteBoundaryDescriptor, GetCurrentProcess,
                MUTEX_MODIFY_STATE, OpenMutexW, OpenPrivateNamespaceW, OpenProcessToken,
                PRIVATE_NAMESPACE_FLAG_DESTROY, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE,
                WaitForSingleObject,
            },
        },
    },
    core::HSTRING,
};

const NAME: &str = "Glass.Codex.Activity.v1";
const CAPACITY: usize = 32;
type Packet = [u8; 73];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Start = 1,
    Stop,
    Interrupt,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub session_id: String,
    pub turn_id: String,
    pub kind: Kind,
}

impl Event {
    fn encode(&self) -> Option<Packet> {
        if !valid_id(&self.session_id) || !valid_id(&self.turn_id) {
            return None;
        }
        let mut bytes = [0; 73];
        bytes[0] = self.kind as u8;
        bytes[1..37].copy_from_slice(self.session_id.as_bytes());
        bytes[37..].copy_from_slice(self.turn_id.as_bytes());
        Some(bytes)
    }

    fn decode(bytes: Packet) -> Option<Self> {
        let id = |s: &[u8]| {
            let text = str::from_utf8(s).ok()?;
            valid_id(text).then(|| text.to_ascii_lowercase())
        };
        Some(Self {
            kind: match bytes[0] {
                1 => Kind::Start,
                2 => Kind::Stop,
                3 => Kind::Interrupt,
                _ => return None,
            },
            session_id: id(&bytes[1..37])?,
            turn_id: id(&bytes[37..])?,
        })
    }
}

pub struct Inbox(Option<Channel>);

impl Default for Inbox {
    fn default() -> Self {
        Self(Channel::connect(NAME, true))
    }
}

impl Inbox {
    /// Never wait on a sender. Try again on the next UI tick if busy.
    pub fn poll(&mut self) -> Option<Event> {
        let bytes = self.0.as_mut()?.with_queue(0, |queue| {
            if queue.len == 0 {
                return None;
            }
            let head = queue.head as usize;
            let packet = std::mem::replace(&mut queue.slots[head], [0; 73]);
            queue.len -= 1;
            queue.head = ((head + 1) % CAPACITY) as u8;
            Some(packet)
        })??;
        Event::decode(bytes)
    }
}

pub fn send(event: &Event) -> bool {
    send_to(NAME, event).is_some()
}

fn send_to(name: &str, event: &Event) -> Option<()> {
    let bytes = event.encode()?;
    Channel::connect(name, false)?.with_queue(50, |queue| {
        if queue.len as usize == CAPACITY {
            return None;
        }
        let tail = (queue.head as usize + queue.len as usize) % CAPACITY;
        queue.slots[tail] = bytes;
        queue.len += 1;
        Some(())
    })?
}

// Only bytes cross the process boundary. All bit patterns are valid, including
// the zero-initialised page Windows supplies for a new mapping.
#[repr(C)]
struct Queue {
    head: u8,
    len: u8,
    slots: [Packet; CAPACITY],
}

struct Channel {
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    lock: OwnedHandle,
    _mapping: OwnedHandle,
    _namespace: Namespace,
}

impl Channel {
    fn connect(name: &str, create: bool) -> Option<Self> {
        let namespace = Namespace::open(&HSTRING::from(name), create)?;
        let mutex = HSTRING::from(format!(r"{name}\lock"));
        let memory = HSTRING::from(format!(r"{name}\events"));
        let size = size_of::<Queue>();
        // SAFETY: Non-inheritable handles have one owner. The view keeps the
        // pages alive, but the mapping handle retains the name for senders.
        unsafe {
            let lock = if create {
                CreateMutexW(None, false, &mutex)
            } else {
                OpenMutexW(
                    MUTEX_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE,
                    false,
                    &mutex,
                )
            }
            .ok()?;
            let lock = OwnedHandle::from_raw_handle(lock.0);
            let mapping = if create {
                CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    None,
                    PAGE_READWRITE,
                    0,
                    size as u32,
                    &memory,
                )
            } else {
                OpenFileMappingW(FILE_MAP_WRITE.0, false, &memory)
            }
            .ok()?;
            let _mapping = OwnedHandle::from_raw_handle(mapping.0);
            let view = MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, size);
            if view.Value.is_null() {
                return None;
            }
            Some(Self {
                view,
                lock,
                _mapping,
                _namespace: namespace,
            })
        }
    }

    fn with_queue<R>(&mut self, timeout: u32, edit: impl FnOnce(&mut Queue) -> R) -> Option<R> {
        struct Guard(HANDLE);
        impl Drop for Guard {
            fn drop(&mut self) {
                // SAFETY: This thread acquired the mutex for this scope.
                let _ = unsafe { ReleaseMutex(self.0) };
            }
        }
        let lock = HANDLE(self.lock.as_raw_handle());
        // SAFETY: The mapping spans one Queue. All access is protected by the
        // same mutex, whose handle and view outlive this borrow and guard.
        unsafe {
            let status = WaitForSingleObject(lock, timeout);
            if !matches!(status, WAIT_OBJECT_0 | WAIT_ABANDONED) {
                return None;
            }
            let _guard = Guard(lock);
            let queue = &mut *self.view.Value.cast::<Queue>();
            if status == WAIT_ABANDONED
                || queue.head as usize >= CAPACITY
                || queue.len as usize > CAPACITY
            {
                queue.head = 0;
                queue.len = 0;
            }
            Some(edit(queue))
        }
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        // SAFETY: This channel owns the view and no borrow survives drop.
        let _ = unsafe { UnmapViewOfFile(self.view) };
    }
}

struct Namespace {
    handle: HANDLE,
    owner: bool,
}

impl Namespace {
    fn open(name: &HSTRING, owner: bool) -> Option<Self> {
        // TOKEN_GROUPS with storage for exactly one logon SID.
        #[repr(C)]
        struct Logon(TOKEN_GROUPS, [u8; SECURITY_MAX_SID_SIZE as usize]);
        let mut logon = Logon(TOKEN_GROUPS::default(), [0; SECURITY_MAX_SID_SIZE as usize]);
        let mut token = HANDLE::default();
        let mut size = 0;
        // SAFETY: Query only the calling process's Windows logon SID. Storage
        // is aligned and lives until Windows has copied it into the boundary.
        unsafe {
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
            let _token = OwnedHandle::from_raw_handle(token.0);
            GetTokenInformation(
                token,
                TokenLogonSid,
                Some((&raw mut logon).cast()),
                size_of::<Logon>() as u32,
                &mut size,
            )
            .ok()?;
            if logon.0.GroupCount != 1 {
                return None;
            }
            let mut boundary = CreateBoundaryDescriptorW(name, 0);
            if boundary.is_invalid() {
                return None;
            }
            let result = AddSIDToBoundaryDescriptor(&mut boundary, logon.0.Groups[0].Sid)
                .ok()
                .and_then(|()| {
                    let handle = if owner {
                        CreatePrivateNamespaceW(None, boundary.0, name)
                    } else {
                        OpenPrivateNamespaceW(boundary.0, name)
                    };
                    if handle.is_invalid() {
                        None
                    } else {
                        Some(Self { handle, owner })
                    }
                });
            DeleteBoundaryDescriptor(boundary);
            result
        }
    }
}

impl Drop for Namespace {
    fn drop(&mut self) {
        let flags = if self.owner {
            PRIVATE_NAMESPACE_FLAG_DESTROY
        } else {
            0
        };
        // SAFETY: Owned namespace handle. Only the inbox retires the name.
        unsafe { ClosePrivateNamespace(self.handle, flags) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: Kind) -> Event {
        Event {
            session_id: "01910000-0000-7000-8000-000000000001".into(),
            turn_id: "01910000-0000-7000-8000-000000000002".into(),
            kind,
        }
    }

    #[test]
    fn rejects_bad_ids_and_packets() {
        let mut e = event(Kind::Interrupt);
        assert_eq!(Event::decode(e.encode().unwrap()), Some(e.clone()));
        e.turn_id.clear();
        assert!(e.encode().is_none());
        e.turn_id = event(Kind::Start).turn_id;
        e.session_id = "invalid".into();
        assert!(e.encode().is_none());
        let mut bytes = event(Kind::Stop).encode().unwrap();
        bytes[0] = 255;
        assert!(Event::decode(bytes).is_none());
        bytes[0] = 1;
        bytes[2] = 255;
        assert!(Event::decode(bytes).is_none());
    }

    #[test]
    fn local_queue_delivers_across_processes_and_expires() {
        const CHILD: &str = "GLASS_TEST_BRIDGE_PARENT";
        let name = |pid| format!("Glass.Test.Codex.{pid}");
        let batch = [Kind::Start, Kind::Stop, Kind::Interrupt]
            .into_iter()
            .cycle()
            .take(CAPACITY);
        if let Ok(pid) = std::env::var(CHILD) {
            let channel = name(pid.parse::<u32>().unwrap());
            for kind in batch {
                assert!(send_to(&channel, &event(kind)).is_some());
            }
            assert!(send_to(&channel, &event(Kind::Start)).is_none());
            return;
        }
        let pid = std::process::id();
        let channel = name(pid);
        assert!(send_to(&channel, &event(Kind::Start)).is_none());
        let mut inbox = Inbox(Some(Channel::connect(&channel, true).expect("create")));
        assert!(inbox.poll().is_none());
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("codex::bridge::tests::local_queue_delivers_across_processes_and_expires")
            .env(CHILD, pid.to_string())
            .status()
            .unwrap();
        assert!(child.success());
        for kind in batch {
            assert_eq!(inbox.poll(), Some(event(kind)));
        }
        assert!(inbox.poll().is_none());
        drop(inbox);
        assert!(send_to(&channel, &event(Kind::Start)).is_none());
    }
}
