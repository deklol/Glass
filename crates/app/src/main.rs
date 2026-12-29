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
