//! Everything the GUI needs from the operating system
//!
//! The application only runs on Windows; other platforms get stubs so that it can be type-checked
//! there.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(not(windows))]
mod unsupported;
#[cfg(not(windows))]
pub use unsupported::*;

use easyhdr::error::{EasyHdrError, get_user_friendly_error};

/// Log `error` and explain it to the user in a modal dialog
pub fn report_error(error: &EasyHdrError) {
    tracing::error!("{error}");
    show_error(&get_user_friendly_error(error));
}
