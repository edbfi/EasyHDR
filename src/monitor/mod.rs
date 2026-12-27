//! Background monitoring of running applications and of the HDR state of the displays.

mod app_tracker;
pub mod hdr_state_monitor;
#[cfg_attr(not(windows), path = "process_list_unsupported.rs")]
mod process_list;
pub mod process_monitor;
#[doc(hidden)] // Public for the fuzz target
pub mod process_records;
pub mod watch_list;

pub use hdr_state_monitor::{HdrStateEvent, HdrStateMonitor};
pub use process_monitor::{ProcessEvent, ProcessMonitor};
pub use watch_list::{AppIdentifier, WatchList, WatchedApps};

/// What the application controller waits for
///
/// All of it goes through one channel, so that the controller can sleep until something happens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppEvent {
    /// A monitored application started or stopped
    Process {
        /// What happened
        event: ProcessEvent,
        /// Generation of the watch list that the monitor used
        generation: u64,
    },
    /// The displays changed
    HdrState(HdrStateEvent),
    /// The controller itself scheduled a switch, on another thread than the one that waits
    SwitchScheduled,
}
