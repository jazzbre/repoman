#![cfg_attr(windows, windows_subsystem = "windows")]

mod settings;
#[cfg(windows)]
mod ssh;
mod ui;
mod vcs;

fn main() {
    #[cfg(windows)]
    if let Some(result) = ssh::askpass_helper() {
        std::process::exit(i32::from(result.is_err()));
    }
    ui::run();
}
