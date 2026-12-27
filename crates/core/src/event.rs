//! What the application controller waits for.

use crate::monitor::{HdrStateEvent, ProcessEvent, WatchedApps};
use std::sync::mpsc;

/// Something that the application controller reacts to
///
/// All of it goes through one channel, so that the controller can sleep until something happens,
/// and handles everything in the order in which it happened. The channel is unbounded: whoever
/// sends an event, such as the GUI, must not have to wait while the controller switches HDR.
#[derive(Debug, Clone)]
pub enum AppEvent {
    /// Other applications are watched from now on. Sent by the watch list itself, before the
    /// process monitor can report anything that is based on it.
    WatchListChanged(WatchedApps),
    /// A monitored application started or stopped
    Process {
        /// What happened
        event: ProcessEvent,
        /// Generation of the watch list that the monitor used
        generation: u64,
    },
    /// The displays changed
    HdrState(HdrStateEvent),
    /// The process is about to end
    Exiting {
        /// Answered when nothing is left to do
        done: mpsc::Sender<()>,
    },
}
