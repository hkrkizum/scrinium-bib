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
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--candle-worker")
    {
        return services::candle_worker();
    }
    ui::run();
}
