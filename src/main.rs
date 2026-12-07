#![cfg_attr(windows, windows_subsystem = "windows")]

mod settings;
mod ui;
mod vcs;

fn main() {
    ui::run();
}
