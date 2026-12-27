//! Optional, separately built Word COM add-in proof of concept.

#[cfg(any(windows, test))]
mod probe;

#[cfg(windows)]
#[allow(unsafe_code)]
mod abi;
