//! Independent black-box tests. GUI runs require an explicit command.
pub mod documents;
pub mod driver;
pub mod environment;
pub mod fixtures;
pub mod pages;
pub mod parity;
#[cfg(target_os = "linux")]
pub mod perf;
pub mod runner;
pub mod scenarios;
