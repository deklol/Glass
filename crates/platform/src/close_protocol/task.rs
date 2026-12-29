//! The installed helper and the unelevated caller apply the same policy.
use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree, VARIANT_FALSE, VARIANT_TRUE},
        Security::{
            Authorization::ConvertStringSidToSidW, DACL_SECURITY_INFORMATION, LookupAccountSidW,
            OWNER_SECURITY_INFORMATION, PSID, SID_NAME_USE, SidTypeUser,
        },
        System::TaskScheduler::*,
    },
    core::{BSTR, HSTRING, Interface, PCWSTR, PWSTR, Result},
};

pub(crate) const SOURCE: &str = "Glass.Desktop.Close.v1";
pub(crate) const LIMIT: &str = "PT10S";

pub(crate) fn protected(acl: &str, sid: &str) -> bool {
    // Windows can order the three explicit allow ACEs differently and
    // serialise combined FILE_GENERIC_READ | FILE_GENERIC_EXECUTE numerically.
    let Some((owner, entries)) = acl.split_once('(') else {
        return false;
    };
    if !matches!(owner, "O:BAD:P" | "O:SYD:P" | "O:BAD:PAI" | "O:SYD:PAI") {
        return false;
    }
    let mut seen = 0;
    for entry in entries.split('(') {
        let Some((mask, who)) = entry
            .strip_prefix("A;;")
            .and_then(|s| s.strip_suffix(')'))
            .and_then(|s| s.split_once(";;;"))
        else {
            return false;
        };
        let bit = match (mask, who) {
            ("FA", "SY") => 1,
            ("FA", "BA") => 2,
            ("FRFX" | "FXFR" | "0x1200a9", user) if user == sid => 4,
            _ => return false,
        };
        if seen & bit != 0 {
            return false;
        }
        seen |= bit;
    }
    seen == 7
}

// The scheduler can return the qualified account name for a SID. Resolve
// only the verified local token's SID, never a name read from another task.
fn principal_matches(principal: &BSTR, sid: &str) -> bool {
    if principal == sid {
        return true;
    }
    let mut user = PSID::default();
    let mut name = [0u16; 257];
    let mut domain = [0u16; 257];
    let mut kind = SID_NAME_USE::default();
    // SAFETY: Convert allocates a valid SID. Both output arrays have the
    // supplied sizes, and the SID is freed once on either lookup outcome.
    unsafe {
        if ConvertStringSidToSidW(&HSTRING::from(sid), &mut user).is_err() {
            return false;
        }
        let found = LookupAccountSidW(
            PCWSTR::null(),
            user,
            Some(PWSTR(name.as_mut_ptr())),
            &mut 257,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut 257,
            &mut kind,
        );
        let _ = LocalFree(Some(HLOCAL(user.0)));
        if found.is_err() || kind != SidTypeUser {
            return false;
        }
    }
    let text = |s: &[u16]| {
        String::from_utf16_lossy(&s[..s.iter().position(|v| *v == 0).unwrap_or(s.len())])
    };
    principal
        .to_string()
        .eq_ignore_ascii_case(&format!("{}\\{}", text(&domain), text(&name)))
}

pub(crate) fn matches_install(task: &IRegisteredTask, sid: &str, image: &str) -> Result<bool> {
    let (mut source, mut account, mut path, mut args, mut directory, mut limit) =
        Default::default();
    let (mut login, mut level, mut policy) = Default::default();
    let (mut hidden, mut demand) = (VARIANT_TRUE, VARIANT_FALSE);
    let (mut actions, mut triggers) = (0, 0);
    // SAFETY: The caller owns the COM apartment. These getters copy into distinct
    // live, correctly typed outputs. No action is invoked during inspection.
    unsafe {
        let acl = task.GetSecurityDescriptor(
            (OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION).0 as i32,
        )?;
        if !protected(&acl.to_string(), sid) {
            return Ok(false);
        }
        let def = task.Definition()?;
        def.RegistrationInfo()?.Source(&mut source)?;
        def.Triggers()?.Count(&mut triggers)?;
        let list = def.Actions()?;
        list.Count(&mut actions)?;
        if source != SOURCE || triggers != 0 || actions != 1 {
            return Ok(false);
        }
        let principal = def.Principal()?;
        principal.UserId(&mut account)?;
        principal.LogonType(&mut login)?;
        principal.RunLevel(&mut level)?;
        let exec: IExecAction = list.get_Item(1)?.cast()?;
        exec.Path(&mut path)?;
        exec.Arguments(&mut args)?;
        exec.WorkingDirectory(&mut directory)?;
        let settings = def.Settings()?;
        settings.MultipleInstances(&mut policy)?;
        settings.Hidden(&mut hidden)?;
        settings.AllowDemandStart(&mut demand)?;
        settings.ExecutionTimeLimit(&mut limit)?;
    }
    Ok(login == TASK_LOGON_INTERACTIVE_TOKEN
        && level == TASK_RUNLEVEL_HIGHEST
        && principal_matches(&account, sid)
        && path == image
        && args.is_empty()
        && directory.is_empty()
        && policy == TASK_INSTANCES_IGNORE_NEW
        && hidden == VARIANT_FALSE
        && demand == VARIANT_TRUE
        && limit == LIMIT)
}
