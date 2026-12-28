mod activity;
mod palette;
mod browser;
mod references;
mod diff;
mod conflicts;
#[cfg_attr(not(windows), allow(dead_code))]
mod controls;
mod context;
mod commands;
#[cfg(any(windows, target_os = "macos"))]
mod desktop;
mod working_files;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(target_os = "macos")]
pub(crate) use macos::ssh;
#[cfg(windows)]
#[path = "windows/native.rs"]
mod platform;

pub use platform::run;
