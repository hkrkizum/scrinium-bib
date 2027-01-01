//! Local composition of the application ports. No UI or event loop is required.
//! Clients that provide their own adapters can depend on reference-services alone.
pub mod config;
pub mod contracts;
pub mod i18n;
pub mod policy;
pub mod services;

#[cfg(test)]
#[path = "../../../tests/fixtures/interruption.rs"]
mod interruption;
