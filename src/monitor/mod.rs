//! Background monitoring of running applications and of the HDR state of the displays.

pub mod hdr_state_monitor;
#[cfg_attr(not(windows), path = "process_list_unsupported.rs")]
mod process_list;
pub mod process_monitor;
pub mod watch_state;

pub use hdr_state_monitor::{HdrStateEvent, HdrStateMonitor};
pub use process_monitor::{ProcessEvent, ProcessMonitor};
pub use watch_state::{AppIdentifier, WatchState};
