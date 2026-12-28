//! HDR control for Windows displays, based on the Windows Display Configuration API.

mod control;
mod controller;
mod display;
mod display_config;
mod error;
#[cfg(test)]
pub(crate) mod fake;
mod status;
pub mod version;

pub use control::{Displays, HdrControl};
pub use controller::HdrController;
pub use display::{DisplayId, DisplayState, Resolution};
pub(crate) use display::{HdrActivity, on_or_off};
pub use error::HdrError;
pub use version::WindowsVersion;
