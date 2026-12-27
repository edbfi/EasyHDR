//! Integration tests for the interaction of the monitors and the application controller

use easyhdr::{
    config::{AppConfig, MonitoredApp, Win32App},
    controller::AppController,
    hdr::NullHdrControl,
    monitor::{HdrStateEvent, ProcessMonitor},
};
use parking_lot::Mutex;
use std::sync::{Arc, mpsc};
use std::time::Duration;
use uuid::Uuid;

/// The test process itself plays the monitored application. No real display is switched.
#[test]
#[cfg_attr(not(windows), ignore = "Processes can only be listed on Windows")]
fn running_app_switches_hdr_on() {
    let exe_path = std::env::current_exe().expect("the path of the test is known");
    let process_name = exe_path.file_stem().expect("the test has a name");
    let config = AppConfig {
        monitored_apps: vec![MonitoredApp::Win32(Win32App {
            id: Uuid::new_v4(),
            display_name: "This test".to_string(),
            process_name: process_name.to_string_lossy().into_owned(),
            exe_path: exe_path.clone(),
            enabled: true,
            icon_data: None,
        })],
        ..Default::default()
    };

    let (process_tx, process_rx) = mpsc::sync_channel(32);
    let (_hdr_state_tx, hdr_state_rx) = mpsc::sync_channel::<HdrStateEvent>(32);
    let (state_tx, state_rx) = mpsc::sync_channel(32);
    let monitor = ProcessMonitor::new(Duration::from_millis(100), process_tx);
    let controller = AppController::new(
        config,
        state_tx,
        monitor.watch_state(),
        Box::new(NullHdrControl::default()),
    );
    AppController::spawn_event_loop(Arc::new(Mutex::new(controller)), process_rx, hdr_state_rx);
    monitor.start();

    let state = state_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("the running app is reported");
    assert!(state.hdr_enabled);
    assert_eq!(state.active_apps, ["This test"]);
}
