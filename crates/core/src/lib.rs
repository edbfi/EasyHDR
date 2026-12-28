//! `EasyHDR` - Automatic HDR management for Windows
//!
//! Automatically toggles HDR on Windows displays when configured applications start/stop.
//!
//! The monitors report what happens, through the channel for [`controller::AppEvent`]s, and one
//! thread reacts:
//!
//! - [`monitor::ProcessMonitor`] reports watched applications that start and stop.
//! - [`monitor::HdrStateMonitor`] reports changes of the displays.
//! - [`controller::AppController`] handles all events in order. Nothing else switches HDR, so
//!   nothing has to be locked while the displays take their time. Only exiting waits for them.
//!
//! The GUI works with the [`library::AppLibrary`]: the applications, their icons and the settings.
//! It tells both the monitor and the controller which applications to watch.

pub mod app_dirs;
mod atomic_file;
pub mod autostart;
pub mod config;
pub mod controller;
pub mod error;
mod failure_log;
pub mod hdr;
pub mod icons;
pub mod library;
pub mod logging;
pub mod memory;
pub mod monitor;
pub mod program;
pub mod single_instance;
pub mod update;

#[cfg(windows)]
pub mod uwp;

pub use error::{EasyHdrError, Result};
