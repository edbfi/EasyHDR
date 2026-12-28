//! What can go wrong with the displays.

use thiserror::Error;

/// Why HDR cannot be read or switched
#[derive(Debug, Error)]
pub enum HdrError {
    /// There is no display to switch, until one that supports HDR is connected
    #[error("HDR not supported on this display")]
    NotSupported,

    /// Windows or a driver refused, and may not do so the next time
    #[error("{0}")]
    Refused(String),
}
