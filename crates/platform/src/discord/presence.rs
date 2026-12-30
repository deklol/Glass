//! Only the signed desktop client's own account button exposes local availability.
use windows::{
    Win32::System::Variant::VARIANT,
    Win32::UI::Accessibility::{
        TreeScope_Descendants, UIA_AutomationIdPropertyId, UIA_ButtonControlTypeId,
        UIA_ControlTypePropertyId, UIA_TextControlTypeId,
    },
    core::w,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Presence {
    Online,
    Away,
    Busy,
    Invisible,
    Offline,
}

impl Presence {
    pub fn label(self) -> &'static str {
        match self {
            Self::Online => "Online",
            Self::Away => "Away",
            Self::Busy => "Busy",
            Self::Invisible => "Invisible",
            Self::Offline => "Offline",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "online" => Some(Self::Online),
            "idle" | "away" => Some(Self::Away),
            "do not disturb" | "busy" => Some(Self::Busy),
            "invisible" => Some(Self::Invisible),
            "offline" => Some(Self::Offline),
            _ => None,
        }
    }
}

pub(super) fn read(pid: u32) -> Option<Presence> {
    let hwnd = crate::guardian::unique_window(w!("Zed::Window"), pid)?;
    crate::accessibility::client::with_client(350, |ui| {
        // SAFETY: The IPC server PID was verified at connect. Only inspect the
        // account button, and ignore unfamiliar layouts rather than guessing
        // from a username, custom status, or other text on the page.
        unsafe {
            let root = ui.ElementFromHandle(hwnd)?;
            if root.CurrentProcessId()? as u32 != pid {
                return Ok(None);
            }
            let id = ui.CreatePropertyCondition(
                UIA_AutomationIdPropertyId,
                &VARIANT::from("user-panel-account"),
            )?;
            let account = root.FindFirst(TreeScope_Descendants, &id)?;
            if account.CurrentProcessId()? as u32 != pid
                || account.CurrentControlType()? != UIA_ButtonControlTypeId
            {
                return Ok(None);
            }
            let text = ui.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_TextControlTypeId.0),
            )?;
            let fields = account.FindAll(TreeScope_Descendants, &text)?;
            if fields.Length()? != 4 {
                return Ok(None);
            }
            let status = fields.GetElement(2)?;
            if status.CurrentProcessId()? as u32 != pid {
                return Ok(None);
            }
            Ok(Presence::parse(&status.CurrentName()?.to_string()))
        }
    })
    .ok()
    .flatten()
}

#[test]
#[ignore = "read-only check of the Discord account control, with explicit local permission"]
fn read_authorised_account_control() {
    let pid = std::env::var("GLASS_TEST_DISCORD_PID")
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        read(pid).is_some(),
        "No recognised status on the account control"
    );
}

#[test]
fn only_explicit_availability_labels_are_accepted() {
    for (text, label) in [
        ("Online", "Online"),
        ("Idle", "Away"),
        ("Do Not Disturb", "Busy"),
        ("Invisible", "Invisible"),
        ("Offline", "Offline"),
    ] {
        assert_eq!(Presence::parse(text).unwrap().label(), label);
    }
    for text in [
        "",
        "Currently online",
        "Connected",
        "Online#1234",
        "Playing a game",
    ] {
        assert_eq!(Presence::parse(text), None);
    }
}
