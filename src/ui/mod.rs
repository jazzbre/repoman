#[cfg(windows)]
mod browser;
#[cfg(windows)]
mod diff;
#[cfg(windows)]
mod conflicts;
#[cfg(windows)]
mod controls;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod working_files;
#[cfg(windows)]
#[path = "windows/native.rs"]
mod platform;

#[cfg(windows)]
pub use platform::run;

#[cfg(not(windows))]
pub fn run() {
    eprintln!("RepoMan currently has a Windows desktop interface.");
}
