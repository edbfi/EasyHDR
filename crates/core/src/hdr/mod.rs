//! HDR control for Windows displays, based on the Windows Display Configuration API.

pub mod control;
pub mod controller;
mod display;
#[cfg_attr(not(windows), path = "display_config_unsupported.rs")]
mod display_config;
#[cfg(test)]
pub(crate) mod fake;
mod status;
pub mod version;

#[doc(hidden)]
pub use control::NullHdrControl;
pub use control::{HdrActivity, HdrControl};
pub use controller::{DisplayId, DisplayTarget, HdrController};
pub use display::{DisplayState, Resolution};
pub use version::WindowsVersion;
