#![forbid(unsafe_code)]
#![windows_subsystem = "windows"]

mod bar;
mod desktop;
mod drag;
mod extensions;
mod gaming;
mod hardware;
mod input;
mod insights;
mod panels;
mod plugins;
pub mod settings;
pub mod widgets;

fn main() -> std::process::ExitCode {
    glass_platform::preview(desktop::Desktop::new)
}

// Recreating the Windows compositor after dispatcher teardown can crash a
// later fixture in the same test process. Give each render its own lifetime.
#[cfg(test)]
fn run_fixture_in_child(name: &str) -> bool {
    const CHILD: &str = "GLASS_RENDER_FIXTURE_CHILD";
    if std::env::var(CHILD).as_deref() == Ok(name) {
        return false;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", name, "--test-threads=1"])
        .env(CHILD, name)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("test result: ok. 1 passed;"),
        "{name} exited with {}\n{stdout}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    true
}
