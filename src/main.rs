#![cfg_attr(windows, windows_subsystem = "windows")]

mod settings;
#[cfg(target_os = "linux")]
mod linux_ssh;
#[cfg(windows)]
mod ssh;
mod ui;
mod vcs;

fn main() {
    #[cfg(target_os = "linux")]
    if let Some(success) = linux_ssh::askpass() {
        std::process::exit(i32::from(!success));
    }
    #[cfg(windows)]
    if let Some(result) = ssh::askpass_helper() {
        std::process::exit(i32::from(result.is_err()));
    }
    ui::run();
}
