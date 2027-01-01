//! Independent black-box tests. GUI runs require an explicit command.
pub mod distribution;
pub mod documents;
pub mod driver;
pub mod environment;
pub mod fixtures;
pub mod pages;
pub mod parity;
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub mod perf;
pub mod runner;
pub mod scenarios;
