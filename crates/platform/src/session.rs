//! Current Windows identity and locally confirmed requests. Power operations
//! never force applications to close, elevate Glass or change account rights.
use std::sync::OnceLock;
use windows::{
    Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_NOT_ALL_ASSIGNED, ERROR_PRIVILEGE_NOT_HELD, GetLastError,
            HANDLE,
        },
        Security::{
            AdjustTokenPrivileges, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME,
            TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
        },
        System::{
            Power::SetSuspendState,
            Shutdown::{
                EWX_LOGOFF, EWX_POWEROFF, EWX_REBOOT, ExitWindowsEx, LockWorkStation,
                SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OPERATINGSYSTEM,
            },
            Threading::{GetCurrentProcess, OpenProcessToken},
            WindowsProgramming::GetUserNameW,
        },
    },
    core::{Error, Owned, PWSTR, Result},
};

/// Cache only the local logon name, never a domain, email lookup or account token.
pub fn user_name() -> Option<&'static str> {
    static USER: OnceLock<Option<String>> = OnceLock::new();
    USER.get_or_init(|| {
        let mut name = [0u16; 257]; // UNLEN and the terminator.
        let mut len = name.len() as u32;
        // SAFETY: len counts writable UTF-16 units, including the trailing NUL.
        unsafe { GetUserNameW(Some(PWSTR(name.as_mut_ptr())), &mut len) }.ok()?;
        let text = String::from_utf16(name.get(..len.checked_sub(1)? as usize)?).ok()?;
        (!text.trim().is_empty()).then_some(text)
    })
    .as_deref()
}

/// Only the installed desktop process has a verified package supervisor.
pub fn available() -> bool {
    crate::guardian::parent_handle().is_some()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Lock,
    Sleep,
    SignOut,
    Restart,
    ShutDown,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Lock => "Lock",
            Self::Sleep => "Sleep",
            Self::SignOut => "Sign out",
            Self::Restart => "Restart",
            Self::ShutDown => "Shut down",
        }
    }

    pub fn parse(label: &str) -> Option<Self> {
        [
            Self::Lock,
            Self::Sleep,
            Self::SignOut,
            Self::Restart,
            Self::ShutDown,
        ]
        .into_iter()
        .find(|action| action.label() == label)
    }

    pub fn ends_session(self) -> bool {
        matches!(self, Self::SignOut | Self::Restart | Self::ShutDown)
    }

    pub fn request(self) -> std::result::Result<(), String> {
        if !available() || crate::guardian::lost_parent() {
            return Err("Open the installed Glass desktop to use power controls.".into());
        }
        let reason = SHTDN_REASON_FLAG_PLANNED | SHTDN_REASON_MAJOR_OPERATINGSYSTEM;
        // SAFETY: Only fixed operations on the user's local session. No force flags.
        let request = unsafe {
            match self {
                Self::Lock => LockWorkStation(),
                Self::SignOut => ExitWindowsEx(EWX_LOGOFF, reason),
                Self::Sleep | Self::Restart | Self::ShutDown => {
                    let access = ShutdownAccess::enable().map_err(|e| self.failure(e))?;
                    let result = match self {
                        Self::Restart => ExitWindowsEx(EWX_REBOOT, reason),
                        Self::ShutDown => ExitWindowsEx(EWX_POWEROFF, reason),
                        _ if SetSuspendState(false, false, false) => Ok(()),
                        _ => Err(Error::from_thread()),
                    };
                    if access.restore().is_err() {
                        return Err(
                            "Windows could not restore the prior power permission. Restart Glass."
                                .into(),
                        );
                    }
                    result
                }
            }
        };
        request.map_err(|e| self.failure(e))
    }

    fn failure(self, error: Error) -> String {
        let code = error.code();
        let help = if [
            ERROR_NOT_ALL_ASSIGNED,
            ERROR_PRIVILEGE_NOT_HELD,
            ERROR_ACCESS_DENIED,
        ]
        .iter()
        .any(|e| e.to_hresult() == code)
        {
            "Windows denied this account. Check local policy."
        } else if self == Self::Sleep {
            "Check sleep support in Windows Power settings."
        } else {
            "Try the Windows security screen (Ctrl+Alt+Delete)."
        };
        format!("{} failed. {help} ({:#010X})", self.label(), code.0)
    }
}

struct ShutdownAccess {
    token: Owned<HANDLE>,
    previous: TOKEN_PRIVILEGES,
}

impl ShutdownAccess {
    fn enable() -> Result<Self> {
        let mut token = HANDLE::default();
        let mut requested = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            ..Default::default()
        };
        let mut previous = TOKEN_PRIVILEGES::default();
        let mut len = 0;
        // SAFETY: The handle belongs to this process. Both buffers hold exactly
        // one privilege. AdjustTokenPrivileges cannot grant missing rights.
        unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_ADJUST_PRIVILEGES,
                &mut token,
            )?;
            let token = Owned::new(token);
            let privilege = &mut requested.Privileges[0];
            LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut privilege.Luid)?;
            privilege.Attributes = SE_PRIVILEGE_ENABLED;
            AdjustTokenPrivileges(
                *token,
                false,
                Some(&requested),
                size_of::<TOKEN_PRIVILEGES>() as u32,
                Some(&mut previous),
                Some(&mut len),
            )?;
            // A nonzero return can still mean ERROR_NOT_ALL_ASSIGNED.
            GetLastError().ok()?;
            Ok(Self { token, previous })
        }
    }

    fn restore(self) -> Result<()> {
        if self.previous.PrivilegeCount == 0 {
            return Ok(());
        }
        // SAFETY: Restore the exact state captured from this still-owned token.
        unsafe {
            AdjustTokenPrivileges(*self.token, false, Some(&self.previous), 0, None, None)?;
            GetLastError().ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_local_operations_can_be_reviewed() {
        for action in [
            Action::Lock,
            Action::Sleep,
            Action::SignOut,
            Action::Restart,
            Action::ShutDown,
        ] {
            assert_eq!(Action::parse(action.label()), Some(action));
            assert_eq!(
                action.ends_session(),
                !matches!(action, Action::Lock | Action::Sleep)
            );
        }
        for label in ["", "Shut down ", "sleep", "Restart /f", "Sign out:now"] {
            assert_eq!(Action::parse(label), None);
        }
    }

    #[test]
    fn denied_or_unsupported_actions_report_a_remedy() {
        let denied = Action::Restart.failure(ERROR_NOT_ALL_ASSIGNED.to_hresult().into());
        assert!(denied.contains("policy") && denied.contains("Restart"));
        let unsupported = windows::Win32::Foundation::ERROR_NOT_SUPPORTED.to_hresult();
        assert!(
            Action::Sleep
                .failure(unsupported.into())
                .contains("Power settings")
        );
    }
}
