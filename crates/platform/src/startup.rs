//! Windows owns this setting. Never mirror it into preferences or a Run key.
use std::time::{Duration, Instant};
use windows::{
    ApplicationModel::{StartupTask, StartupTaskState as State},
    Win32::{
        Foundation::WAIT_FAILED,
        System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize},
        UI::WindowsAndMessaging::{
            DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
            PeekMessageW, QS_ALLINPUT, WM_QUIT,
        },
    },
    core::{Result, h},
};
use windows_future::{AsyncStatus, IAsyncOperation};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Status {
    #[default]
    Portable,
    Pending,
    Off,
    On,
    DisabledByUser,
    Policy(bool),
    Unavailable,
}

impl From<State> for Status {
    fn from(state: State) -> Self {
        match state {
            State::Enabled => Self::On,
            State::Disabled => Self::Off,
            State::DisabledByUser => Self::DisabledByUser,
            State::DisabledByPolicy => Self::Policy(false),
            State::EnabledByPolicy => Self::Policy(true),
            _ => Self::Unavailable,
        }
    }
}

enum Request {
    Read(IAsyncOperation<StartupTask>),
    Enable(IAsyncOperation<State>),
}

impl Request {
    fn read() -> Result<Self> {
        StartupTask::GetAsync(h!("GlassDesktop")).map(Self::Read)
    }

    fn cancel(&self) {
        let _ = match self {
            Self::Read(op) => op.Cancel(),
            Self::Enable(op) => op.Cancel(),
        };
    }

    fn poll(&self, task: &mut Option<StartupTask>) -> Result<Option<Status>> {
        let status = match self {
            Self::Read(op) => op.Status()?,
            Self::Enable(op) => op.Status()?,
        };
        if status == AsyncStatus::Started {
            return Ok(None);
        }
        let state = match self {
            Self::Read(op) => {
                let loaded = op.GetResults()?;
                let state = loaded.State()?;
                *task = Some(loaded);
                state
            }
            Self::Enable(op) => op.GetResults()?,
        };
        Ok(Some(state.into()))
    }
}

#[derive(Default)]
pub struct Startup {
    task: Option<StartupTask>,
    request: Option<(Request, Instant)>,
    status: Status,
}

impl Startup {
    pub fn status(&self) -> Status {
        self.status
    }

    fn failed(&mut self, detail: i64) {
        self.request = None;
        self.task = None;
        self.status = Status::Unavailable;
        crate::diagnostics::failure("startup.task", detail);
    }

    fn begin(&mut self, request: Result<Request>) {
        match request {
            Ok(operation) => {
                self.status = Status::Pending;
                self.request = Some((operation, Instant::now()));
            }
            Err(error) => self.failed(error.code().0.into()),
        }
    }

    /// Called when opening Settings, never on the normal desktop timer.
    pub fn refresh(&mut self) {
        if self.request.is_none() && crate::packaged() == Some(true) {
            self.task = None;
            self.begin(Request::read());
        }
    }

    /// RequestEnableAsync must run on the UI thread after an explicit action.
    /// If Windows changed since drawing the switch, reflect it without reversing it.
    pub fn toggle(&mut self) {
        let Some(task) = &self.task else { return };
        if !matches!(self.status, Status::On | Status::Off) {
            return;
        }
        match task.State().map(Status::from) {
            Ok(state) if state != self.status => self.status = state,
            Ok(Status::Off) => self.begin(task.RequestEnableAsync().map(Request::Enable)),
            Ok(Status::On) => match task.Disable().and_then(|()| task.State()) {
                Ok(state) => self.status = state.into(),
                Err(error) => self.failed(error.code().0.into()),
            },
            Err(error) => self.failed(error.code().0.into()),
            _ => {}
        }
    }

    /// Finish consent without blocking the window pump or polling once settled.
    pub fn poll(&mut self) -> bool {
        let Some((request, started)) = &self.request else {
            return false;
        };
        if started.elapsed() >= Duration::from_secs(120) {
            request.cancel();
            self.failed(1460);
            return true;
        }
        match request.poll(&mut self.task) {
            Ok(None) => return false,
            Ok(Some(status)) => {
                self.request = None;
                self.status = status;
            }
            Err(error) => self.failed(error.code().0.into()),
        }
        true
    }
}

// Setup runs on its own STA without a desktop window. Keep one shared deadline
// across lookup and consent, including when the message queue never empties.
fn wait_for_setup(
    request: Request,
    task: &mut Option<StartupTask>,
    deadline: Instant,
) -> Option<Status> {
    let mut msg = MSG::default();
    while Instant::now() < deadline {
        match request.poll(task) {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {}
            Err(_) => break,
        }
        // SAFETY: Only pump this STA's messages. No handles are borrowed by the wait.
        unsafe {
            if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break;
                }
                DispatchMessageW(&msg);
            } else if MsgWaitForMultipleObjectsEx(None, 25, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
                == WAIT_FAILED
            {
                break;
            }
        }
    }
    request.cancel();
    None
}

fn confirm_setup(
    initial: Status,
    enable: bool,
    mut read: impl FnMut() -> Option<Status>,
    change: impl FnOnce() -> bool,
    deadline: Instant,
) -> bool {
    if Instant::now() >= deadline {
        return false;
    }
    let mut current = read();
    let eligible = if enable { Status::Off } else { Status::On };
    if initial == eligible && current == Some(eligible) {
        if Instant::now() >= deadline || !change() {
            return false;
        }
        // Neither API result alone confirms the effective Windows setting.
        current = read();
    }
    let effective = match current {
        Some(Status::On) => true,
        Some(Status::Off | Status::DisabledByUser) => false,
        Some(Status::Policy(on)) => on,
        _ => return false,
    };
    Instant::now() < deadline && effective == enable
}

fn setup_task(enable: bool, deadline: Instant) -> Option<bool> {
    let mut task = None;
    let initial = wait_for_setup(Request::read().ok()?, &mut task, deadline)?;
    let task = task?;
    Some(confirm_setup(
        initial,
        enable,
        || task.State().ok().map(Status::from),
        || {
            if !enable {
                return task.Disable().is_ok();
            }
            let Ok(op) = task.RequestEnableAsync() else {
                return false;
            };
            wait_for_setup(Request::Enable(op), &mut None, deadline).is_some()
        },
        deadline,
    ))
}

pub(crate) fn set_for_setup(enable: bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(12);
    // SAFETY: The non-elevated packaged entry point has not started the desktop.
    // Own one STA reference for this short-lived operation on its main thread.
    if unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.is_err() {
        return false;
    }
    let confirmed = setup_task(enable, deadline).unwrap_or(false);
    // SAFETY: All task and request objects have left scope on the same thread.
    unsafe { RoUninitialize() };
    confirmed
}

#[test]
fn setup_never_toggles_existing_or_protected_states_and_requires_confirmation() {
    let deadline = Instant::now() + Duration::from_secs(12);
    let refuse = || panic!("unexpected enable request");
    for (status, enabled) in [
        (Status::On, true),
        (Status::Policy(true), true),
        (Status::Policy(false), false),
        (Status::DisabledByUser, false),
        (Status::Unavailable, false),
    ] {
        assert_eq!(
            confirm_setup(status, true, || Some(status), refuse, deadline),
            enabled
        );
        assert_eq!(
            confirm_setup(Status::Off, true, || Some(status), refuse, deadline),
            enabled
        );
        assert!(!confirm_setup(
            status,
            true,
            || Some(Status::Off),
            refuse,
            deadline
        ));
    }
    assert!(!confirm_setup(Status::Off, true, || None, refuse, deadline));
    assert!(!confirm_setup(
        Status::Off,
        true,
        || Some(Status::Off),
        refuse,
        Instant::now()
    ));
    for (request_ok, result, expected) in [
        (true, Some(Status::On), true),
        (true, Some(Status::Off), false),
        (true, Some(Status::DisabledByUser), false),
        (true, None, false),
        (false, Some(Status::On), false),
    ] {
        let mut responses = [Some(Status::Off), result].into_iter();
        let confirmed = confirm_setup(
            Status::Off,
            true,
            || responses.next().unwrap(),
            || request_ok,
            deadline,
        );
        assert_eq!(confirmed, expected);
    }
}

#[test]
fn setup_disables_only_an_unchanged_enabled_task_and_verifies_the_result() {
    let deadline = Instant::now() + Duration::from_secs(12);
    let refuse = || panic!("unexpected disable request");
    for (status, off) in [
        (Status::Off, true),
        (Status::DisabledByUser, true),
        (Status::Policy(false), true),
        (Status::Policy(true), false),
        (Status::Unavailable, false),
    ] {
        assert_eq!(
            confirm_setup(status, false, || Some(status), refuse, deadline),
            off
        );
        assert_eq!(
            confirm_setup(Status::On, false, || Some(status), refuse, deadline),
            off
        );
        assert!(!confirm_setup(
            status,
            false,
            || Some(Status::On),
            refuse,
            deadline
        ));
    }
    for (changed, result, expected) in [
        (true, Some(Status::Off), true),
        (true, Some(Status::On), false),
        (true, None, false),
        (false, Some(Status::Off), false),
    ] {
        let mut responses = [Some(Status::On), result].into_iter();
        assert_eq!(
            confirm_setup(
                Status::On,
                false,
                || responses.next().unwrap(),
                || changed,
                deadline
            ),
            expected
        );
    }
}

#[test]
fn only_an_explicit_windows_state_permits_a_startup_change() {
    for (state, expected) in [
        (State::Disabled, Status::Off),
        (State::Enabled, Status::On),
        (State::DisabledByUser, Status::DisabledByUser),
        (State::EnabledByPolicy, Status::Policy(true)),
        (State::DisabledByPolicy, Status::Policy(false)),
        (State(999), Status::Unavailable),
    ] {
        assert_eq!(Status::from(state), expected);
    }
    let mut portable = Startup::default();
    portable.toggle();
    assert!(!portable.poll());
    assert_eq!(portable.status(), Status::Portable);
}
