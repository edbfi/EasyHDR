//! What the application controller waits for, and how the rest of the application reaches it.

use crate::monitor::{HdrStateEvent, ProcessReport, WatchedApps};
use std::fmt;
use std::sync::mpsc::{self, RecvTimeoutError, SendError};
use std::time::Duration;
use tracing::{debug, warn};

/// How long to wait for the controller before the process ends. Far more than it needs, unless a
/// driver hangs.
const EXIT_TIMEOUT: Duration = Duration::from_secs(10);

/// Something that the application controller reacts to
///
/// All of it goes through one channel, so that the controller can sleep until something happens,
/// and handles everything in the order in which it happened. The channel is unbounded: whoever
/// sends an event, such as the GUI, must not have to wait while the controller switches HDR.
#[derive(Debug, Clone)]
pub enum AppEvent {
    /// Other applications are watched from now on
    WatchListChanged(WatchedApps),
    /// A monitored application started or stopped
    Process(ProcessReport),
    /// The displays changed
    HdrState(HdrStateEvent),
    /// The process is about to end
    Exiting {
        /// Answered when nothing is left to do
        done: mpsc::Sender<()>,
    },
}

impl From<WatchedApps> for AppEvent {
    fn from(watched: WatchedApps) -> Self {
        Self::WatchListChanged(watched)
    }
}

impl From<ProcessReport> for AppEvent {
    fn from(report: ProcessReport) -> Self {
        Self::Process(report)
    }
}

impl From<HdrStateEvent> for AppEvent {
    fn from(event: HdrStateEvent) -> Self {
        Self::HdrState(event)
    }
}

/// Lets the rest of the application report to the controller, and wait for it before the process
/// ends
#[derive(Debug, Clone)]
pub struct ControllerHandle {
    event_sender: mpsc::Sender<AppEvent>,
}

impl ControllerHandle {
    /// Create a handle for the controller that receives from the channel of `event_sender`.
    pub fn new(event_sender: mpsc::Sender<AppEvent>) -> Self {
        Self { event_sender }
    }

    /// Where something that knows nothing about the controller can report one kind of event.
    /// Never blocks.
    pub fn reporter<E>(&self) -> impl Fn(E) + Send + Sync + 'static + use<E>
    where
        E: Into<AppEvent> + fmt::Debug,
    {
        let event_sender = self.event_sender.clone();
        move |event| {
            debug!("Reporting {event:?}");
            if let Err(SendError(event)) = event_sender.send(event.into()) {
                debug!("Nothing reacts to {event:?}, because the controller is gone");
            }
        }
    }

    /// Let the controller handle what has happened up to now, and switch HDR off if that is still
    /// to come. To be called before the process ends.
    pub fn finish(&self) {
        let (done, finished) = mpsc::channel();
        if self.event_sender.send(AppEvent::Exiting { done }).is_ok() {
            // If the controller is gone, there is nothing to wait for
            if finished.recv_timeout(EXIT_TIMEOUT) == Err(RecvTimeoutError::Timeout) {
                warn!("Exiting although the controller is still busy");
            }
        }
    }
}
