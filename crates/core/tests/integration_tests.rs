//! Integration tests for the interaction of the monitors and the application controller

mod support {
    pub mod imaginary_display;
    pub mod win32_app;
}

use easyhdr::controller::{AppController, ControllerHandle};
use easyhdr::monitor::{ProcessMonitor, WatchList};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use support::imaginary_display::ImaginaryDisplay;
use support::win32_app::win32_app;

/// The test process itself plays the monitored application. No real display is switched.
#[test]
#[cfg_attr(not(windows), ignore = "Processes can only be listed on Windows")]
fn running_app_switches_hdr_on() {
    let exe_path = std::env::current_exe().expect("the path of the test is known");
    let process_name = exe_path.file_stem().expect("the test has a name");
    let app = win32_app(&process_name.to_string_lossy());

    let (event_sender, events) = mpsc::channel();
    let (state_sender, states) = mpsc::channel();
    let controller = ControllerHandle::new(event_sender);
    let watch_list = Arc::new(WatchList::new(controller.reporter()));
    let monitor = ProcessMonitor::new(Arc::clone(&watch_list), controller.reporter());
    AppController::new(Box::new(ImaginaryDisplay::default()), move |state| {
        // The test ends before the controller does
        let _ = state_sender.send(state);
    })
    .spawn(events);
    monitor.start();
    let next_state = || {
        states
            .recv_timeout(Duration::from_secs(10))
            .expect("the controller sends a state")
    };

    watch_list.set_apps(std::slice::from_ref(&app));
    let state = next_state();
    assert!(!state.hdr_enabled && !state.is_running(&app));
    let state = next_state();
    assert!(state.hdr_enabled && state.is_running(&app));

    // Switches HDR off at once, so nothing is left to do at the end
    watch_list.set_apps(&[]);
    assert!(!next_state().is_running(&app));
    controller.finish();
    assert!(!next_state().hdr_enabled);
}
