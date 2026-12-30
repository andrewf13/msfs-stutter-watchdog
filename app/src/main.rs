//! Stutter Watchdog: a tray app. The window is only a view of what `engine` finds, and it's thrown
//! away when closed, so nothing but a small background program runs while you fly.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod engine;
#[cfg(windows)]
mod meter;
#[cfg(windows)]
mod processes;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod simlink;
#[cfg(windows)]
mod win;

fn main() {
    #[cfg(windows)]
    app::run();
    #[cfg(not(windows))]
    eprintln!("Stutter Watchdog only runs on Windows.");
}
