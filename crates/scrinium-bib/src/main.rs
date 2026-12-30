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
    ui::run();
}
