//! Desktop composition root. The model is an independently buildable library.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod config;
mod contracts;
mod i18n;
mod policy;
mod services;
mod ui;
mod widgets;

fn main() {
    match std::env::args_os()
        .nth(1)
        .as_deref()
        .and_then(std::ffi::OsStr::to_str)
    {
        Some("--candle-worker") => services::native_worker("candle"),
        Some("--rten-worker") => services::native_worker("rten"),
        _ => ui::run(),
    }
}
