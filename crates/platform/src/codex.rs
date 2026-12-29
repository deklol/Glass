//! One read-only Codex app-server session per explicit refresh. Only the
//! installed CLI handles its account. No log, transcript or token files.
pub mod bridge;

mod desktop;
use crate::files::{FileKind, open_file};
pub use desktop::DesktopProcess;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, SyncSender, sync_channel},
    thread,
    time::Duration,
};
use windows::{
    ApplicationModel::AppInfo,
    Foundation::Uri,
    System::{Launcher, LauncherOptions},
    Win32::{
        Foundation::{HANDLE, WAIT_OBJECT_0},
        System::Threading::{CREATE_NO_WINDOW, WaitForSingleObject},
    },
    core::{HSTRING, h},
};

const MISSING: &str = "The local Codex CLI is unavailable.";
const FAILED: &str = "Codex could not read activity. Check your sign-in and retry.";
const COUNT: usize = 8;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    Activity,
    Limits,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub threads: Vec<Thread>,
    pub primary: Option<Limit>,
    pub secondary: Option<Limit>,
    pub banked_resets: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Thread {
    pub id: String,
    pub name: String,
    pub project: String,
    pub preview: Option<String>,
    pub active: bool,
    pub activity_known: bool,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Limit {
    pub used_percent: u8,
    pub window_minutes: Option<i64>,
    pub resets_at: Option<i64>,
}

fn valid_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, ch)| match i {
            8 | 13 | 18 | 23 => ch == b'-',
            _ => ch.is_ascii_hexdigit(),
        })
}

fn label(text: &str, max: usize) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| {
        text.chars()
            .take(max)
            .map(|ch| if ch.is_control() { ' ' } else { ch })
            .collect()
    })
}

fn recent(row: &Value) -> Option<Thread> {
    let id = row["id"].as_str().filter(|id| valid_id(id))?;
    let status = row["status"]["type"].as_str();
    let project = row["cwd"]
        .as_str()
        .and_then(|s| Path::new(s).file_name()?.to_str())
        .and_then(|s| label(s, 64))
        .unwrap_or_default();
    Some(Thread {
        id: id.into(),
        name: row["name"]
            .as_str()
            .and_then(|s| label(s, 100))
            .unwrap_or_else(|| "Untitled thread".into()),
        project,
        preview: row["preview"].as_str().and_then(|s| label(s, 320)),
        active: status == Some("active"),
        activity_known: matches!(status, Some("active" | "idle")),
        updated_at: row["updatedAt"].as_i64()?.max(0),
    })
}

fn limit(value: &Value) -> Option<Limit> {
    let used = value["usedPercent"].as_f64()?;
    (0.0..=100.0).contains(&used).then(|| Limit {
        used_percent: used.round() as u8,
        window_minutes: value["windowDurationMins"].as_i64().filter(|n| *n > 0),
        resets_at: value["resetsAt"].as_i64().filter(|t| *t > 0),
    })
}

fn usage(data: &mut Snapshot, reply: &Value) {
    let bucket = reply["rateLimitsByLimitId"]
        .get("codex")
        .filter(|v| v.is_object())
        .unwrap_or(&reply["rateLimits"]);
    data.primary = limit(&bucket["primary"]);
    data.secondary = limit(&bucket["secondary"]);
    data.banked_resets = reply["rateLimitResetCredits"]["availableCount"]
        .as_u64()
        .and_then(|n| n.try_into().ok());
}

fn query(mut input: impl Write, output: impl Read, scope: Scope) -> Option<Snapshot> {
    let hello = json!({"id":1,"method":"initialize","params":{
        "clientInfo":{"name":"glass","title":"Glass","version":env!("CARGO_PKG_VERSION")},
        "capabilities":null
    }});
    writeln!(input, "{hello}").ok()?;
    let mut ready = false;
    let mut listed = false;
    let mut limits = false;
    let mut data = Snapshot::default();
    // Limit total bytes as well as notifications. Never handle server requests.
    let reader = BufReader::new(output.take(1024 * 1024));
    for line in reader.split(b'\n').take(32) {
        let reply: Value = serde_json::from_slice(&line.ok()?).ok()?;
        if reply.get("method").is_some() {
            continue;
        }
        match reply["id"].as_u64() {
            Some(1) if !ready && reply["result"].is_object() => {
                writeln!(input, "{{\"method\":\"initialized\"}}").ok()?;
                if scope == Scope::Activity {
                    let list = json!({"id":2,"method":"thread/list","params":{
                        "limit":COUNT,"currentAccountOnly":true,"sortKey":"updated_at",
                        "useStateDbOnly":true
                    }});
                    writeln!(input, "{list}").ok()?;
                }
                let read = json!({"id":3,"method":"account/rateLimits/read",
                    "params":{"excludeResetCreditDetails":true}});
                writeln!(input, "{read}").ok()?;
                ready = true;
            }
            Some(2) if ready && !listed && scope == Scope::Activity => {
                let rows = reply["result"]["data"].as_array()?;
                data.threads = rows.iter().take(COUNT).filter_map(recent).collect();
                listed = true;
            }
            Some(3) if ready && !limits => {
                usage(&mut data, &reply["result"]);
                if scope == Scope::Limits {
                    return reply["result"].is_object().then_some(data);
                }
                limits = true;
            }
            _ => return None,
        }
        if listed && limits {
            break;
        }
    }
    listed.then_some(data)
}

struct Session(Child);

impl Drop for Session {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        // SAFETY: Only this freshly spawned process is owned. EOF normally
        // ends stdio. Bound the grace period after early failure or timeout.
        if unsafe { WaitForSingleObject(HANDLE(self.0.as_raw_handle()), 300) } != WAIT_OBJECT_0 {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

fn installed_cli() -> Option<PathBuf> {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    let bin = local.join(r"Programs\OpenAI\Codex\bin");
    // The standalone installer links bin to current\bin, and current to
    // a versioned release. Resolve only these links inside its package tree.
    let Some(alias) = link(&bin) else {
        return Some(bin.join("codex.exe"));
    };
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".codex")))?;
    let root = home.join(r"packages\standalone");
    crate::files::local_directory(&root).ok()?;
    if alias != root.join(r"current\bin") {
        return None;
    }
    let release = link(&root.join("current"))?;
    (release.parent()? == root.join("releases")).then(|| release.join(r"bin\codex.exe"))
}

fn link(path: &Path) -> Option<PathBuf> {
    let target = std::fs::read_link(path).ok()?;
    let path = target.to_str()?;
    Some(PathBuf::from(path.strip_prefix(r"\\?\").unwrap_or(path)))
}

/// Dropping the UI request wakes only its own worker. It never waits on a
/// child or needs a timer on the UI thread.
pub struct SnapshotRequest(SyncSender<Option<Snapshot>>);

impl Drop for SnapshotRequest {
    fn drop(&mut self) {
        let _ = self.0.try_send(None);
    }
}

pub fn snapshot_request(
    scope: Scope,
) -> (
    SnapshotRequest,
    impl FnOnce() -> Result<Snapshot, &'static str>,
) {
    let (send, receive) = sync_channel(1);
    (SnapshotRequest(send.clone()), move || {
        snapshot(send, receive, scope)
    })
}

/// Worker only. A separate stdio server cannot infer another client's active
/// turn. Preserve "notLoaded" as unknown, never infer activity from timestamps.
fn snapshot(
    send: SyncSender<Option<Snapshot>>,
    receive: Receiver<Option<Snapshot>>,
    scope: Scope,
) -> Result<Snapshot, &'static str> {
    if receive.try_recv().is_ok() {
        return Err(FAILED);
    }
    let exe = installed_cli().ok_or(MISSING)?;
    let (_file, _) = open_file(&exe, FileKind::App).map_err(|_| MISSING)?;
    if receive.try_recv().is_ok() {
        return Err(FAILED);
    }
    let mut session = Session(
        Command::new(&exe)
            .args(["app-server", "--stdio"])
            .current_dir(exe.parent().ok_or(MISSING)?)
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| MISSING)?,
    );
    let input = session.0.stdin.take().ok_or(FAILED)?;
    let output = session.0.stdout.take().ok_or(FAILED)?;
    if receive.try_recv().is_ok() {
        return Err(FAILED);
    }
    let reader = thread::Builder::new()
        .name("Glass Codex protocol".into())
        .spawn(move || {
            let _ = send.try_send(query(input, output, scope));
        })
        .map_err(|_| FAILED)?;
    let reply = receive.recv_timeout(Duration::from_secs(7));
    drop(session);
    if reader.is_finished() {
        let _ = reader.join();
    }
    reply
        .map_err(|_| "Codex did not respond in time.")?
        .ok_or(FAILED)
}

/// Explicit click on the foreground UI thread. Success means Windows accepted
/// an asynchronous request, not that the destination finished opening.
pub fn open_thread(id: &str) -> bool {
    if !valid_id(id) {
        return false;
    }
    let request = || -> windows::core::Result<_> {
        let app = AppInfo::GetFromAppUserModelId(h!("OpenAI.Codex_2p2nqsd0c76g0!App"))?;
        let options = LauncherOptions::new()?;
        options.SetTargetApplicationPackageFamilyName(&app.PackageFamilyName()?)?;
        let uri = Uri::CreateUri(&HSTRING::from(format!("codex://threads/{id}")))?;
        Launcher::LaunchUriWithOptionsAsync(&uri, &options)
    };
    request().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "01910000-0000-7000-8000-000000000001";

    fn methods(requests: &[u8]) -> Vec<Value> {
        requests
            .split(|&byte| byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(|line| serde_json::from_slice::<Value>(line).unwrap()["method"].clone())
            .collect()
    }

    #[test]
    fn strict_thread_ids_only() {
        assert!(valid_id(ID));
        for id in [
            "../",
            "codex://threads/x",
            "01910000-0000-7000-8000-00000000000?",
        ] {
            assert!(!valid_id(id));
        }
    }

    #[test]
    fn reads_only_thread_metadata_and_limits_even_if_replies_are_reordered() {
        let stream = [
            json!({"id":1,"result":{}}),
            json!({"method":"unrelated","id":2}),
            json!({"id":3,"result":{"rateLimitResetCredits":{"availableCount":3},
                "rateLimitsByLimitId":{"codex":{"primary":{"usedPercent":15,"windowDurationMins":300,"resetsAt":50}}}}}),
            json!({"id":2,"result":{"data":[
                {"id":ID,"name":"Title","updatedAt":42,"cwd":"C:\\Projects\\Example","status":{"type":"notLoaded"},"preview":"Hello\nworld"},
                {"id":"invalid","updatedAt":42}
            ]}}),
        ].map(|reply| reply.to_string()).join("\n");
        let mut requests = Vec::new();
        let data = query(&mut requests, stream.as_bytes(), Scope::Activity).unwrap();
        assert_eq!(
            methods(&requests),
            [
                "initialize",
                "initialized",
                "thread/list",
                "account/rateLimits/read"
            ]
        );
        assert_eq!(data.threads.len(), 1);
        let t = &data.threads[0];
        assert_eq!(t.project, "Example");
        assert!(!t.active && !t.activity_known);
        assert_eq!(t.preview.as_deref(), Some("Hello world"));
        assert_eq!(data.banked_resets, Some(3));
        assert_eq!(data.primary.unwrap().used_percent, 15);
        assert!(data.secondary.is_none());
    }

    #[test]
    fn limits_read_does_not_request_or_wait_for_threads() {
        let hello = "{\"id\":1,\"result\":{}}\n";
        let reply = json!({"id":3,"result":{"rateLimits":{"primary":{"usedPercent":27}}}});
        let stream = format!("{hello}{reply}\n");
        let mut requests = Vec::new();
        let data = query(&mut requests, stream.as_bytes(), Scope::Limits).unwrap();
        assert_eq!(data.primary.unwrap().used_percent, 27);
        assert!(data.threads.is_empty());
        assert_eq!(
            methods(&requests),
            ["initialize", "initialized", "account/rateLimits/read"]
        );
        for line in [
            "",
            r#"{"id":3,"error":{}}"#,
            r#"{"id":2,"result":{"data":[]}}"#,
        ] {
            let bad = format!("{hello}{line}\n");
            assert!(query(Vec::new(), bad.as_bytes(), Scope::Limits).is_none());
        }
    }

    #[test]
    fn rejects_missing_handshake_and_preserves_unknown_quotas() {
        assert!(query(Vec::new(), b"{}\n".as_slice(), Scope::Activity).is_none());
        assert!(limit(&json!({"usedPercent":-1})).is_none());
        let mut data = Snapshot::default();
        usage(&mut data, &Value::Null);
        assert_eq!(data, Snapshot::default());
    }

    #[test]
    fn cancelling_one_read_wakes_only_its_worker_without_waiting_for_space() {
        let (first, first_reply) = sync_channel(1);
        let (second, second_reply) = sync_channel(1);
        drop(SnapshotRequest(first));
        assert_eq!(first_reply.try_recv(), Ok(None));
        assert!(second_reply.try_recv().is_err());
        second.try_send(Some(Snapshot::default())).unwrap();
        drop(SnapshotRequest(second));
        assert_eq!(second_reply.try_recv(), Ok(Some(Snapshot::default())));
    }

    #[test]
    #[ignore = "reads signed-in Codex metadata via an on-demand local CLI"]
    fn installed_codex_snapshot() {
        let (_request, read) = snapshot_request(Scope::Activity);
        let data = read().expect("local protocol snapshot");
        assert!(data.threads.len() <= COUNT);
        assert!(data.threads.iter().all(|t| valid_id(&t.id)));
        println!(
            "threads={} primary={} secondary={} resets={}",
            data.threads.len(),
            data.primary.is_some(),
            data.secondary.is_some(),
            data.banked_resets.is_some()
        );
    }
}
