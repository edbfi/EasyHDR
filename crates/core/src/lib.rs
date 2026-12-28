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
//!
//! Every part has an error of its own, unless the one of the standard library or of Windows says it
//! all, or nobody tells the causes apart, which makes it a [`BoxError`]. A message includes its cause,
//! so that it can be shown and logged as it is. In return, the cause is not the `source` as well, or
//! `anyhow` would print it twice.

#![forbid(unsafe_code)]

pub mod app_dirs;
mod atomic_file;
pub mod autostart;
pub mod config;
pub mod controller;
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

/// Any cause of an error, for where nobody tells them apart. Made from a message with `.into()`.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;
