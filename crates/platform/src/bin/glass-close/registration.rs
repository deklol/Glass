//! Setup only. Register the verified installed image, with no triggers or
//! caller-controlled arguments. Ordinary Glass can read and run the task.
use crate::close_protocol::{
    current_sid,
    task::{LIMIT, SOURCE, matches_install},
    task_name, tasks,
};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, VARIANT_FALSE, VARIANT_TRUE},
        System::{TaskScheduler::*, Variant::VARIANT},
    },
    core::BSTR,
};

fn definition(sid: &str, image: &str) -> Option<String> {
    // Both values were independently checked against the calling token and
    // protected package. Reject service identities and all XML/expansion syntax.
    if !(sid.starts_with("S-1-5-21-") || sid.starts_with("S-1-12-1-"))
        || !sid[2..].bytes().all(|b| b.is_ascii_digit() || b == b'-')
        || !std::path::Path::new(image).is_absolute()
        || !image.ends_with(r"\glass-close.exe")
        || image.contains(['&', '<', '>', '"', '%', '$'])
        || image.chars().any(char::is_control)
    {
        return None;
    }
    Some(format!(
        r#"<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Source>{SOURCE}</Source>
    <Description>Handle one Glass close request for an administrator window in this user's session.</Description>
  </RegistrationInfo>
  <Principals><Principal id="GlassUser">
    <UserId>{sid}</UserId>
    <LogonType>InteractiveToken</LogonType>
    <RunLevel>HighestAvailable</RunLevel>
  </Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <ExecutionTimeLimit>{LIMIT}</ExecutionTimeLimit>
  </Settings>
  <Actions Context="GlassUser"><Exec><Command>{image}</Command></Exec></Actions>
</Task>"#
    ))
}

fn descriptor(sid: &str) -> String {
    // The filtered user must never own the task or have WRITE_DAC.
    format!("O:BAG:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FRFX;;;{sid})")
}

pub(super) fn configure(enable: bool, sid: &str) -> bool {
    if current_sid().as_deref() != Some(sid) {
        return false;
    }
    let Some(image) = std::env::current_exe()
        .ok()
        .and_then(|p| p.into_os_string().into_string().ok())
    else {
        return false;
    };
    let Some(xml) = definition(sid, &image) else {
        return false;
    };
    let Ok(root) = tasks() else { return false };
    let name = BSTR::from(task_name(sid));
    // SAFETY: COM is initialized by the verified setup entry point. The
    // scheduler copies these inputs synchronously. Create-only prevents
    // substituting an existing task between checking and registration.
    unsafe {
        let ready = |task: &IRegisteredTask| {
            task.Enabled().is_ok_and(|value| value == VARIANT_TRUE)
                && matches_install(task, sid, &image).unwrap_or(false)
        };
        match root.GetTask(&name) {
            Ok(existing) => {
                if !matches_install(&existing, sid, &image).unwrap_or(false) {
                    return false;
                }
                // A disabled task still belongs to Glass and must remain removable.
                if !enable {
                    return root.DeleteTask(&name, 0).is_ok();
                }
                return match existing.Enabled() {
                    Ok(VARIANT_TRUE) => true,
                    Ok(VARIANT_FALSE) => {
                        existing.SetEnabled(VARIANT_TRUE).is_ok()
                            && root.GetTask(&name).is_ok_and(|task| ready(&task))
                    }
                    _ => false,
                };
            }
            Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => {}
            Err(_) => return false,
        }
        if !enable {
            return true;
        }
        let flags =
            TASK_CREATE.0 | TASK_DONT_ADD_PRINCIPAL_ACE.0 | TASK_IGNORE_REGISTRATION_TRIGGERS.0;
        let Ok(task) = root.RegisterTask(
            &name,
            &BSTR::from(xml),
            flags,
            &VARIANT::from(sid),
            &VARIANT::default(),
            TASK_LOGON_INTERACTIVE_TOKEN,
            &VARIANT::from(descriptor(sid).as_str()),
        ) else {
            return false;
        };
        if ready(&task) {
            return true;
        }
        // Fail closed if Windows did not preserve the requested restrictions.
        let _ = root.DeleteTask(&name, 0);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::close_protocol::task::protected;

    const USER: &str = "S-1-5-21-10-20-30-1001";
    const IMAGE: &str = r"C:\Program Files\WindowsApps\Glass.Desktop_Test\glass-close.exe";

    #[test]
    fn fixed_visible_action_never_expands_caller_input() {
        let xml = definition(USER, IMAGE).unwrap();
        assert!(xml.contains("<Hidden>false</Hidden>"));
        assert!(xml.contains("<Enabled>true</Enabled>"));
        assert!(xml.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(xml.contains(&format!("<Command>{IMAGE}</Command>")));
        assert_eq!(xml.matches("<Exec>").count(), 1);
        for tag in ["<Arguments", "<Triggers", "<RestartOnFailure", "<Password"] {
            assert!(!xml.contains(tag));
        }
        for sid in ["S-1-5-18", "S-1-5-19", "S-1-5-32-544", "S-1-5-21-1;;;WD)"] {
            assert!(definition(sid, IMAGE).is_none());
        }
        for path in [
            r"C:\other.exe",
            r"..\glass-close.exe",
            r"C:\%TEMP%\glass-close.exe",
            r"C:\<Exec>\glass-close.exe",
        ] {
            assert!(definition(USER, path).is_none());
        }
    }

    #[test]
    fn only_the_filtered_user_has_read_and_execute_but_no_write_access() {
        let acl = descriptor(USER).replace("G:BA", "");
        assert!(protected(&acl, USER));
        assert!(protected(&acl.replace("FRFX", "0x1200a9"), USER));
        assert!(!protected(&acl.replace("FRFX", "FA"), USER));
        assert!(!protected(&acl.replace("O:BA", &format!("O:{USER}")), USER));
        assert!(!protected(&acl.replace("D:P", "D:"), USER));
        assert!(!protected(&acl.replace(USER, "WD"), USER));
        assert!(!protected(&format!("{acl}(A;;FA;;;WD)"), USER));
    }
}
