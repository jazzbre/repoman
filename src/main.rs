#![cfg_attr(windows, windows_subsystem = "windows")]

mod settings;
mod ssh_host;
#[cfg(target_os = "linux")]
mod linux_ssh;
#[cfg(windows)]
mod ssh;
#[cfg(target_os = "macos")]
use ui::ssh;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod ui;
mod vcs;

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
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

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn main() {
    eprintln!("repoman supports Windows, macOS and Linux desktops.");
}
