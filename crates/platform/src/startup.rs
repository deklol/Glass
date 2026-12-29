//! Windows owns this setting. Never mirror it into preferences or a Run key.
use std::time::{Duration, Instant};
use windows::{
    ApplicationModel::{StartupTask, StartupTaskState as State},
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
            self.begin(StartupTask::GetAsync(h!("GlassDesktop")).map(Request::Read));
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
            let _ = match request {
                Request::Read(op) => op.Cancel(),
                Request::Enable(op) => op.Cancel(),
            };
            self.failed(1460);
            return true;
        }
        let ready = match request {
            Request::Read(op) => op.Status(),
            Request::Enable(op) => op.Status(),
        };
        let result = match ready {
            Ok(AsyncStatus::Started) => return false,
            Ok(_) => match request {
                Request::Read(op) => op.GetResults().and_then(|task| {
                    let state = task.State()?;
                    self.task = Some(task);
                    Ok(state)
                }),
                Request::Enable(op) => op.GetResults(),
            },
            Err(error) => Err(error),
        };
        self.request = None;
        match result {
            Ok(state) => self.status = state.into(),
            Err(error) => self.failed(error.code().0.into()),
        }
        true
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
