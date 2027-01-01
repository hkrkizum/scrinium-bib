//! Offline embedding profiles, checked inference sessions and pinned E5 backends.
//! The host supplies the exchange transport. Loading a profile starts no process.
#![deny(missing_docs)]

mod candle;
mod error;
/// Validated model profiles and generation keys.
pub mod model;
/// Native worker entry points for the fixed RTen and Candle profiles.
pub mod native;
mod rten;
/// Transport contract and validation of replies from all supported backends.
pub mod session;

pub use self::error::NativeResult;
pub use self::model::Model;
pub use self::session::{Session, Transport};
