//! Background monitoring of running applications and of the HDR state of the displays.
//!
//! The monitors and the watch list pass on what they notice to a function, and do not know who
//! reacts to it.

mod app_tracker;
mod hdr_state_monitor;
mod package_cache;
mod package_identity;
#[cfg_attr(not(windows), path = "process_list_unsupported.rs")]
mod process_list;
mod process_monitor;
#[doc(hidden)] // Public for the fuzz target
pub mod process_records;
mod watch_list;

pub use hdr_state_monitor::{HdrStateEvent, HdrStateMonitor};
pub use process_monitor::{ProcessEvent, ProcessMonitor, ProcessReport};
pub use watch_list::{AppIdentifier, WatchList, WatchedApps};
