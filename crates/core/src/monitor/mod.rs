//! Background monitoring of running applications and of the HDR state of the displays.

mod app_tracker;
pub mod hdr_state_monitor;
mod package_cache;
mod package_identity;
#[cfg_attr(not(windows), path = "process_list_unsupported.rs")]
mod process_list;
pub mod process_monitor;
#[doc(hidden)] // Public for the fuzz target
pub mod process_records;
pub mod watch_list;

pub use hdr_state_monitor::{HdrStateEvent, HdrStateMonitor};
pub use process_monitor::{ProcessEvent, ProcessMonitor};
pub use watch_list::{AppIdentifier, WatchList, WatchedApps};
