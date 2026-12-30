//! Only the installed, signed package can request an update. No credentials or
//! user-supplied paths cross the PowerShell boundary.
use std::{
    fmt,
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    thread::{self, JoinHandle},
};
use windows::Win32::{
    System::{SystemInformation::GetTickCount64, Threading::CREATE_NO_WINDOW},
    UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Version([u16; 3]);

impl Version {
    pub fn parse(value: &str) -> Option<Self> {
        let mut fields = value.split('.');
        let mut version = [0; 3];
        for part in &mut version {
            let field = fields.next()?;
            if field.len() > 5
                || !field.bytes().all(|b| b.is_ascii_digit())
                || field.len() > 1 && field.starts_with('0')
            {
                return None;
            }
            *part = field.parse().ok()?;
        }
        fields.next().is_none().then_some(Self(version))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, build] = self.0;
        write!(f, "{major}.{minor}.{build}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Manage,
    Check,
    Stage,
    Review(Version),
    Apply { version: Version, idle: bool },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Ready,
    SetupOpened,
    SetupUnavailable,
    Pending(Request),
    Current,
    Available(Version),
    Staged(Version),
    ReviewRequired(Version),
    Applied(Version),
    Error(&'static str),
}

const FAILED: Status =
    Status::Error("Update stopped. Check the installed version or use Glass Setup.");

fn response(request: Request, success: bool, bytes: &[u8]) -> Status {
    if request == Request::Manage {
        return if success && bytes.trim_ascii_end() == b"GLASS MANAGE" {
            Status::SetupOpened
        } else {
            Status::SetupUnavailable
        };
    }
    if bytes.len() > 128 {
        return FAILED;
    }
    let Ok(line) = std::str::from_utf8(bytes) else {
        return FAILED;
    };
    let Some(message) = line.trim_end().strip_prefix("GLASS ") else {
        return FAILED;
    };
    if !success {
        return Status::Error(match message {
            "CLI" => "Private updates need the signed GitHub CLI in Program Files.",
            "ACCESS" => {
                "Check your connection and GitHub CLI access to the private Glass repository."
            }
            "VERIFY" => "Verification failed. Check the package and publisher before retrying.",
            "HELPER" => "Use Glass Setup to update with administrator window closing enabled.",
            "ATTACHED" => {
                "The updater could not run independently of Glass. Update with Glass Setup."
            }
            "RECOVERY" => {
                "Glass could not verify its backup. Open Glass Setup to review the update."
            }
            "CHANGED" => "The release changed. Check for updates again.",
            "BUSY" => "Activity resumed. Check again when ready.",
            _ => return FAILED,
        });
    }
    if message == "CURRENT" && matches!(request, Request::Check | Request::Stage) {
        return Status::Current;
    }
    let Some((code, version)) = message.split_once(' ') else {
        return FAILED;
    };
    let Some(next) = Version::parse(version) else {
        return FAILED;
    };
    if Version::parse(env!("CARGO_PKG_VERSION")).is_none_or(|installed| next <= installed) {
        return FAILED;
    }
    match (request, code) {
        (Request::Check, "AVAILABLE") => Status::Available(next),
        (Request::Stage, "STAGED") => Status::Staged(next),
        (Request::Stage, "REVIEW") => Status::ReviewRequired(next),
        (Request::Review(version), "OPENED") if next == version => Status::SetupOpened,
        (Request::Apply { version, .. }, "APPLIED") if next == version => Status::Applied(next),
        _ => FAILED,
    }
}

pub fn idle() -> bool {
    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: The structure is initialized with its size. Only the elapsed
    // time is used. Neither input contents nor the timestamp are retained.
    unsafe {
        GetLastInputInfo(&mut last).as_bool()
            && (300_000..=i32::MAX as u32)
                .contains(&(GetTickCount64() as u32).wrapping_sub(last.dwTime))
    }
}

fn run(request: Request) -> Option<Status> {
    if crate::packaged() != Some(true) || !crate::guardian::supervised_desktop() {
        return None;
    }
    let directory = crate::catalog::system_directory()?;
    use windows::Win32::{Foundation::NO_ERROR, Storage::Packaging::Appx::GetCurrentPackagePath};
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    // SAFETY: The length bounds the UTF-16 buffer, including the trailing NUL.
    let result =
        unsafe { GetCurrentPackagePath(&mut len, Some(windows::core::PWSTR(buffer.as_mut_ptr()))) };
    if result != NO_ERROR {
        return None;
    }
    let path = buffer.get(..len.checked_sub(1)? as usize)?;
    let root = std::path::PathBuf::from(String::from_utf16(path).ok()?);
    if std::env::current_exe().ok()? != root.join("glass.exe") {
        return None;
    }
    let mut cmd = Command::new(directory.join(r"WindowsPowerShell\v1.0\powershell.exe"));
    cmd.current_dir(directory)
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-File"])
        .arg(root.join(r"tools\Update-Glass.ps1"));
    match request {
        Request::Manage => {
            cmd.arg("-AppManage");
        }
        Request::Check => {
            cmd.arg("-AppCheck");
        }
        Request::Stage => {
            cmd.arg("-AppStage");
        }
        Request::Review(version) => {
            cmd.args(["-AppReview", "-ExpectedVersion"])
                .arg(version.to_string());
        }
        Request::Apply { version, idle } => {
            cmd.args(["-AppApply", "-ExpectedVersion"])
                .arg(version.to_string());
            if idle {
                cmd.arg("-WhenIdle");
            }
        }
    }
    let output = cmd.output().ok()?;
    Some(response(request, output.status.success(), &output.stdout))
}

#[derive(Default)]
pub struct Updates {
    job: Option<JoinHandle<Status>>,
    status: Status,
}

impl Updates {
    pub fn status(&self) -> Status {
        self.status
    }

    pub fn start(&mut self, request: Request) {
        if self.job.is_some() {
            return;
        }
        match request {
            Request::Apply { version, .. } if self.status != Status::Staged(version) => return,
            Request::Review(version) if self.status != Status::ReviewRequired(version) => return,
            _ => {}
        }
        let failed = if request == Request::Manage {
            Status::SetupUnavailable
        } else {
            FAILED
        };
        self.job = thread::Builder::new()
            .name("Glass update".into())
            .spawn(move || run(request).unwrap_or(failed))
            .ok();
        self.status = if self.job.is_some() {
            Status::Pending(request)
        } else {
            failed
        };
    }

    pub fn poll(&mut self) -> bool {
        let Some(job) = self.job.take_if(|j| j.is_finished()) else {
            return false;
        };
        self.status = job.join().unwrap_or(FAILED);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_messages_cannot_skip_staging_or_change_the_selected_release() {
        assert_eq!(
            response(Request::Manage, true, b"GLASS MANAGE\r\n"),
            Status::SetupOpened
        );
        for bytes in [b"GLASS CURRENT".as_slice(), b"GLASS RECOVERY", b""] {
            assert_eq!(
                response(Request::Manage, true, bytes),
                Status::SetupUnavailable
            );
        }
        assert_eq!(
            response(Request::Manage, false, b"GLASS MANAGE"),
            Status::SetupUnavailable
        );
        for (code, reason) in [("ATTACHED", "independently"), ("RECOVERY", "backup")] {
            assert!(matches!(
                response(Request::Stage, false, format!("GLASS {code}").as_bytes()),
                Status::Error(message) if message.contains(reason)
            ));
        }
        let next = Version([2, 1, 7]);
        let review = Request::Review(next);
        assert_eq!(
            response(Request::Stage, true, b"GLASS REVIEW 2.1.7"),
            Status::ReviewRequired(next)
        );
        assert_eq!(
            response(review, true, b"GLASS OPENED 2.1.7"),
            Status::SetupOpened
        );
        assert_eq!(response(review, true, b"GLASS OPENED 2.1.8"), FAILED);
        assert_eq!(response(review, true, b"GLASS APPLIED 2.1.7"), FAILED);
        assert_eq!(response(review, true, b"GLASS CURRENT"), FAILED);
        let apply = Request::Apply {
            version: next,
            idle: true,
        };
        assert_eq!(
            response(Request::Check, true, b"GLASS AVAILABLE 2.1.7\r\n"),
            Status::Available(next)
        );
        assert_eq!(
            response(Request::Stage, true, b"GLASS STAGED 2.1.7"),
            Status::Staged(next)
        );
        assert_eq!(
            response(apply, true, b"GLASS APPLIED 2.1.7"),
            Status::Applied(next)
        );
        assert_eq!(response(apply, true, b"GLASS APPLIED 2.1.8"), FAILED);
        assert_eq!(
            response(Request::Check, true, b"GLASS STAGED 2.1.7"),
            FAILED
        );
        assert_eq!(response(Request::Check, false, b"GLASS CURRENT"), FAILED);
        for suffix in [
            "0.0.0",
            "02.1.7",
            "2.1.7 -Force",
            "2.1.7\nGLASS CURRENT",
            "65536.0.0",
            "2.1.7.1",
        ] {
            assert_eq!(
                response(
                    Request::Stage,
                    true,
                    format!("GLASS STAGED {suffix}").as_bytes()
                ),
                FAILED
            );
        }
        let mut updates = Updates::default();
        updates.start(review);
        updates.start(apply);
        assert_eq!(updates.status(), Status::Ready);
        updates.status = Status::ReviewRequired(next);
        updates.start(apply);
        assert_eq!(updates.status(), Status::ReviewRequired(next));
    }
}
