//! Explicit program menu actions. Neither route accepts a path or command from the UI.
use super::{APPS, Entry, Identity, Program, checked, supported_binary};
use crate::sources::Window;
use std::{mem::size_of, path::PathBuf, thread};
use windows::{
    Win32::{
        Foundation::{E_ACCESSDENIED, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND},
        System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize},
        UI::{
            Shell::{
                SEE_MASK_FLAG_NO_UI, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
                ShellExecuteExW,
            },
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{HRESULT, HSTRING, PCWSTR, w},
};

type Outcome = Result<(), &'static str>;
const UNAVAILABLE: &str = "This program has changed or is no longer available.";
const FAILED: &str = "Glass could not start the program action.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramAction {
    RunAsAdministrator,
    Properties,
}

#[derive(Clone, Copy, Debug)]
pub enum ProgramTarget<'a> {
    Catalog(usize),
    Window(&'a Window),
}

impl ProgramTarget<'_> {
    /// Used while drawing the menu. All file and owner checks run on demand.
    pub fn is_program(self) -> bool {
        match self {
            Self::Catalog(index) => catalog_program(index, |_| ()).is_some(),
            Self::Window(window) => window.desktop_program,
        }
    }
}

fn catalog_program<T>(index: usize, read: impl FnOnce(&Program) -> T) -> Option<T> {
    let apps = APPS.get()?.try_read().ok()?;
    Some(read(apps.get(index)?.program()?))
}

// A running icon may be grouped with a pin by name. Do not offer an
// administrator launch of a different executable under that pin's identity.
fn matches_pin(apps: &[Entry], label: &str, image: &Identity) -> bool {
    apps.iter()
        .filter(|entry| entry.name.eq_ignore_ascii_case(label))
        .all(|entry| entry.program().is_some_and(|p| p.identity == *image))
}

enum Selection {
    Catalog(Program),
    Window(Window),
}

impl Selection {
    fn execute(self, action: ProgramAction) -> Outcome {
        // Keep the checked file open until the shell has accepted the verb.
        let (path, _file) = match self {
            Self::Catalog(program) => {
                let file = program.verified_file().ok_or(UNAVAILABLE)?;
                (program.path, file)
            }
            Self::Window(window) => {
                let path = PathBuf::from(window.program_path().ok_or(UNAVAILABLE)?);
                let (file, identity) = checked(&path).ok_or(UNAVAILABLE)?;
                if action == ProgramAction::RunAsAdministrator
                    && let Some(apps) = APPS.get()
                    && !matches_pin(
                        &apps.read().map_err(|_| UNAVAILABLE)?[..],
                        &window.app,
                        &identity,
                    )
                {
                    return Err(
                        "This window differs from the pinned program. Use Start to choose the app.",
                    );
                }
                if !window.still_current() {
                    return Err(UNAVAILABLE);
                }
                (path, file)
            }
        };
        let folder = HSTRING::from(path.parent().ok_or(UNAVAILABLE)?.as_os_str());
        let file = HSTRING::from(path.as_os_str());
        if !supported_binary(&file) {
            return Err(UNAVAILABLE);
        }
        let mut info = action.info(&file, &folder);
        // SAFETY: Both strings and the writable structure live through this synchronous
        // shell request. No parameters, custom handlers or process handles are supplied.
        unsafe { ShellExecuteExW(&mut info) }.map_err(|error| action.failure(error.code()))
    }
}

impl ProgramAction {
    fn info(self, file: &HSTRING, folder: &HSTRING) -> SHELLEXECUTEINFOW {
        let (verb, flags) = match self {
            Self::RunAsAdministrator => (w!("runas"), 0),
            Self::Properties => (w!("properties"), SEE_MASK_INVOKEIDLIST),
        };
        SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            // This one-shot STA has no message pump. Glass reports errors, while
            // Windows continues to own UAC consent and all security prompts.
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | flags,
            lpVerb: verb,
            lpFile: PCWSTR(file.as_ptr()),
            lpDirectory: PCWSTR(folder.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        }
    }

    fn failure(self, code: HRESULT) -> &'static str {
        if code == ERROR_CANCELLED.to_hresult() {
            "Program action cancelled."
        } else if code == E_ACCESSDENIED {
            "Windows denied access to this program."
        } else if code == ERROR_FILE_NOT_FOUND.to_hresult()
            || code == ERROR_PATH_NOT_FOUND.to_hresult()
        {
            UNAVAILABLE
        } else {
            match self {
                Self::RunAsAdministrator => "Windows could not run this program as administrator.",
                Self::Properties => "Windows could not open this program’s properties.",
            }
        }
    }
}

#[derive(Default)]
pub struct ProgramRequests(Option<thread::JoinHandle<Outcome>>);

impl ProgramRequests {
    pub fn pending(&self) -> bool {
        self.0.is_some()
    }

    pub fn poll(&mut self) -> Option<Outcome> {
        let finished = self.0.take_if(|task| task.is_finished())?;
        Some(finished.join().unwrap_or(Err(FAILED)))
    }

    pub fn request(&mut self, target: ProgramTarget<'_>, action: ProgramAction) -> Outcome {
        if self.pending() {
            return Err("Finish the current program action first.");
        }
        let selection = match target {
            ProgramTarget::Catalog(index) => {
                Selection::Catalog(catalog_program(index, Program::clone).ok_or(UNAVAILABLE)?)
            }
            ProgramTarget::Window(window) if window.desktop_program => {
                Selection::Window(window.clone())
            }
            ProgramTarget::Window(_) => return Err(UNAVAILABLE),
        };
        let task = thread::Builder::new()
            .name("Glass program action".into())
            .spawn(move || {
                // SAFETY: This fresh thread owns and balances one STA.
                unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.map_err(|_| FAILED)?;
                let result = selection.execute(action);
                // SAFETY: The shell request finished on this thread.
                unsafe { RoUninitialize() };
                result
            })
            .map_err(|_| FAILED)?;
        self.0 = Some(task);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_collision_cannot_elevate_a_different_file_under_the_same_pin() {
        use super::super::tests::entry;
        let apps = [entry("Browser", 1)];
        let image = entry("Browser", 2).program().unwrap().identity.clone();
        assert!(!matches_pin(&apps, "browser", &image));
        assert!(matches_pin(&apps, "Unpinned", &image));
        assert!(matches_pin(
            &apps,
            "Browser",
            &apps[0].program().unwrap().identity
        ));
    }

    #[test]
    fn program_verbs_use_the_exact_file_and_never_inherit_arguments() {
        let folder = HSTRING::from(r"C:\Programs & Tools");
        let file = HSTRING::from(r"C:\Programs & Tools\Player.exe");
        for (action, verb, flags) in [
            (ProgramAction::RunAsAdministrator, "runas", 0),
            (
                ProgramAction::Properties,
                "properties",
                SEE_MASK_INVOKEIDLIST,
            ),
        ] {
            let info = action.info(&file, &folder);
            // SAFETY: Both verb values are static, NUL-terminated wide literals.
            assert_eq!(unsafe { info.lpVerb.to_string() }.unwrap(), verb);
            assert_eq!(info.lpFile.0, file.as_ptr());
            assert_eq!(info.lpDirectory.0, folder.as_ptr());
            assert!(info.lpParameters.is_null());
            assert_eq!(info.fMask, SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | flags);
        }
    }

    #[test]
    fn unavailable_targets_cannot_start_a_worker_even_with_an_executable_label() {
        let mut requests = ProgramRequests::default();
        let mut window = Window::fixture();
        window.desktop_program = false;
        window.app = r"C:\Example.exe".into();
        for target in [
            ProgramTarget::Catalog(usize::MAX),
            ProgramTarget::Window(&window),
        ] {
            assert!(!target.is_program());
            assert_eq!(
                requests.request(target, ProgramAction::RunAsAdministrator),
                Err(UNAVAILABLE)
            );
            assert!(!requests.pending());
            assert_eq!(requests.poll(), None);
        }
    }

    #[test]
    fn cancellation_is_distinct_from_access_denial_and_removed_programs() {
        let action = ProgramAction::RunAsAdministrator;
        assert_eq!(
            action.failure(ERROR_CANCELLED.to_hresult()),
            "Program action cancelled."
        );
        assert_eq!(
            action.failure(E_ACCESSDENIED),
            "Windows denied access to this program."
        );
        assert_eq!(
            action.failure(ERROR_FILE_NOT_FOUND.to_hresult()),
            UNAVAILABLE
        );
    }
}
