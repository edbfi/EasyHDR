use super::imaginary_display::ImaginaryDisplay;
use easyhdr::config::MonitoredApp;
use easyhdr::controller::{AppController, ControllerHandle};
use easyhdr::monitor::{ProcessMonitor, WatchList};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, mpsc};

/// Let the process monitor and the controller work in the background, as they do in the
/// application, and return the number of completed polls.
pub fn watch(apps: &[MonitoredApp]) -> Arc<AtomicU64> {
    let (event_sender, events) = mpsc::channel();
    let controller = ControllerHandle::new(event_sender);
    let watch_list = Arc::new(WatchList::new(controller.reporter()));
    let monitor = ProcessMonitor::new(Arc::clone(&watch_list), controller.reporter());
    let polls = monitor.poll_cycle_count();

    // Must not switch the displays of the machine that is being profiled
    AppController::new(Box::new(ImaginaryDisplay::default()), drop).spawn(events);
    watch_list.set_apps(apps);
    monitor.start();
    polls
}
