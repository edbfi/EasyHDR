//! Integration tests for the interaction of the monitors and the application controller

mod support {
    pub mod imaginary_display;
}

use easyhdr::{
    config::{MonitoredApp, Win32App},
    controller::{AppController, ControllerHandle},
    monitor::ProcessMonitor,
};
use std::sync::mpsc;
use std::time::Duration;
use support::imaginary_display::ImaginaryDisplay;
use uuid::Uuid;

/// The test process itself plays the monitored application. No real display is switched.
#[test]
#[cfg_attr(not(windows), ignore = "Processes can only be listed on Windows")]
fn running_app_switches_hdr_on() {
    let exe_path = std::env::current_exe().expect("the path of the test is known");
    let process_name = exe_path.file_stem().expect("the test has a name");
    let app = MonitoredApp::Win32(Win32App {
        id: Uuid::new_v4(),
        display_name: "This test".to_string(),
        process_name: process_name.to_string_lossy().into_owned(),
        exe_path: exe_path.clone(),
        enabled: true,
    });

    let (event_sender, events) = mpsc::channel();
    let (state_sender, states) = mpsc::channel();
    let monitor = ProcessMonitor::new(event_sender.clone());
    let watch_list = monitor.watch_list();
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
    ControllerHandle::new(event_sender).finish();
    assert!(!next_state().hdr_enabled);
}
