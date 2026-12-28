//! What the rest of the application reports to the window, from any thread

use super::with_window;
use crate::MainWindow;
use easyhdr::controller::AppState;
use easyhdr::update::UpdateStatus;
use slint::ComponentHandle;
use std::sync::mpsc;
use tracing::warn;

/// Where to report everything that the window shows, from any thread
pub struct Sinks {
    /// Receives every new state of the controller
    pub state: Box<dyn Fn(AppState) + Send>,
    /// Receives every new status of the updater
    pub update_status: Box<dyn Fn(UpdateStatus) + Send>,
}

pub(super) enum Report {
    State(AppState),
    UpdateStatus(UpdateStatus),
}

/// Pass everything that is reported to `show`, on the thread of the window
///
/// Reporting wakes up the event loop, so that it can sleep in between. It never blocks.
pub(super) fn connect(window: &MainWindow, show: impl Fn(&MainWindow, Report) + 'static) -> Sinks {
    let (sender, reports) = mpsc::channel();
    window.on_reports_arrived(with_window(window, move |window| {
        for report in reports.try_iter() {
            show(window, report);
        }
    }));

    let window = window.as_weak();
    let send_state = move |report| {
        if sender.send(report).is_err() {
            // The window is gone, and the process is about to end
            return;
        }
        // `Weak::upgrade` returns `None` off the GUI thread
        if let Err(e) = window.upgrade_in_event_loop(|window| window.invoke_reports_arrived()) {
            // It is shown together with the next one
            warn!("Failed to announce a report to the GUI: {e}");
        }
    };
    let send_status = send_state.clone();
    Sinks {
        state: Box::new(move |state| send_state(Report::State(state))),
        update_status: Box::new(move |status| send_status(Report::UpdateStatus(status))),
    }
}
