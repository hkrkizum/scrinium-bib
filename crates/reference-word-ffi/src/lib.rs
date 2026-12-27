//! Optional, separately built Word COM add-in proof of concept.

#[cfg(any(windows, test))]
mod probe;

#[cfg(windows)]
#[allow(unsafe_code)]
mod abi;

#[cfg(any(windows, test))]
mod inspection;

/// Inspect an already running Word instance. No Office object leaves its STA.
/// The report is always partial and never authorizes an edit.
#[cfg(windows)]
pub fn inspect_running_word(show_name: bool) -> Result<String, InspectionError> {
    abi::inspect::read(show_name).map(|reading| reading.report())
}

/// No Word error text, document data or filesystem paths are logged.
#[cfg(any(windows, test))]
#[derive(Debug, PartialEq, Eq)]
pub enum InspectionError {
    /// The running object table has no available Word instance.
    WordUnavailable,
    /// The active application has no open editable document window.
    NoDocument,
    /// Office rejected a call. Do not retry in a loop.
    Busy,
    /// Active document or selection changed during the read.
    Changed,
    /// The Automation result had an unexpected type or range.
    InvalidValue,
    /// Another COM failure with the original HRESULT.
    Automation(i32),
}

#[cfg(any(test, windows))]
mod pipe_frame;

#[cfg(windows)]
pub use crate::abi::pipe::{Reply, exchange, receive};

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub mod registration;

#[cfg(any(windows, test))]
mod document;
#[cfg(any(windows, test))]
mod execute;
