#[cfg(any(windows, target_os = "linux"))]
mod activity;
#[cfg(any(windows, target_os = "linux"))]
mod palette;
#[cfg(any(windows, target_os = "linux"))]
mod browser;
#[cfg(any(windows, target_os = "linux"))]
mod references;
#[cfg(any(windows, target_os = "linux"))]
mod diff;
#[cfg(any(windows, target_os = "linux"))]
mod conflicts;
#[cfg(any(windows, target_os = "linux"))]
#[cfg_attr(not(windows), allow(dead_code))]
mod controls;
#[cfg(any(windows, target_os = "linux"))]
mod context;
#[cfg(any(windows, target_os = "linux"))]
mod commands;
#[cfg(windows)]
mod desktop;
#[cfg(any(windows, target_os = "linux"))]
mod working_files;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(windows)]
#[path = "windows/native.rs"]
mod platform;

#[cfg(any(windows, target_os = "linux"))]
pub use platform::run;

#[cfg(not(any(windows, target_os = "linux")))]
pub fn run() {
    eprintln!("repoman supports Windows and Linux desktops.");
}
