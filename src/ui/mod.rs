#[cfg(any(windows, target_os = "linux"))]
mod palette;
#[cfg(any(windows, target_os = "linux"))]
mod browser;
#[cfg(any(windows, target_os = "linux"))]
mod diff;
#[cfg(windows)]
mod conflicts;
#[cfg(windows)]
mod controls;
#[cfg(windows)]
mod desktop;
#[cfg(any(windows, target_os = "linux"))]
mod working_files;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows/native.rs"]
mod platform;

#[cfg(any(windows, target_os = "linux"))]
pub use platform::run;

#[cfg(not(any(windows, target_os = "linux")))]
pub fn run() {
    eprintln!("RepoMan supports Windows and Linux desktops.");
}
