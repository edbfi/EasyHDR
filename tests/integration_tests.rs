//! Integration tests for the interaction of the monitors and the application controller

use easyhdr::{
    config::{AppConfig, MonitoredApp, Win32App},
    controller::AppController,
    hdr::NullHdrControl,
    monitor::ProcessMonitor,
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
    let id = Uuid::new_v4();
    let config = AppConfig {
        monitored_apps: vec![MonitoredApp::Win32(Win32App {
            id,
            display_name: "This test".to_string(),
            process_name: process_name.to_string_lossy().into_owned(),
            exe_path: exe_path.clone(),
            enabled: true,
            icon_data: None,
        })],
        ..Default::default()
    };

    let (event_tx, event_rx) = mpsc::sync_channel(32);
    let (state_tx, state_rx) = mpsc::sync_channel(32);
    let monitor = ProcessMonitor::new(event_tx.clone());
    let controller = AppController::new(
        config,
        state_tx,
        event_tx,
        monitor.watch_list(),
        Box::new(NullHdrControl::default()),
    );
    AppController::spawn_event_loop(Arc::new(Mutex::new(controller)), event_rx);
    monitor.start();

    let state = state_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("the running app is reported");
    assert!(state.hdr_enabled);
    assert_eq!(state.active_apps, [id]);
}
