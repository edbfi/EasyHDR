//! `EasyHDR` - Automatic HDR management for Windows
//!
//! Automatically toggles HDR on Windows displays when configured applications start/stop.
//! Uses multi-threaded event-driven architecture with process monitoring and HDR control.

pub mod config;
pub mod controller;
pub mod error;
pub mod hdr;
pub mod monitor;
pub mod utils;

#[cfg(windows)]
pub mod uwp;

#[cfg(test)]
pub(crate) mod test_utils;

pub use error::{EasyHdrError, Result};
