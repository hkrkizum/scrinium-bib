//! Desktop composition root. The model is an independently buildable library.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use reference_runtime::{config, contracts, i18n, policy, services};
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
        Some("--pdf-render-worker") => services::renderer::child_main(),
        Some(services::word_pages::FLAG) => {
            if services::word_pages::worker().is_err() {
                std::process::exit(2);
            }
        }
        _ => ui::run(),
    }
}
