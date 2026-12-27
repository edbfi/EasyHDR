//! Workload for a CPU flamegraph of process monitoring and event handling
//!
//! ```cmd
//! cargo flamegraph --profile profiling --test cpu_profiling_test --output cpu-flamegraph.svg -- --exact --nocapture profile_process_monitoring_hot_paths
//! ```
//!
//! Expect most of the time in listing the processes: `CreateToolhelp32Snapshot`,
//! `Process32FirstW` and `Process32NextW`.

#![cfg(windows)]

use easyhdr::config::{AppConfig, MonitoredApp, UserPreferences, Win32App};
use easyhdr::controller::AppController;
use easyhdr::hdr::NullHdrControl;
use easyhdr::monitor::{HdrStateEvent, ProcessMonitor};
use parking_lot::Mutex;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;
use uuid::Uuid;

/// Long enough to collect sufficient samples
const PROFILING_TIME: Duration = Duration::from_secs(30);

#[test]
fn profile_process_monitoring_hot_paths() {
    let config = AppConfig {
        monitored_apps: ["chrome", "firefox", "obs64", "code", "notepad"]
            .map(monitored_app)
            .into(),
        preferences: UserPreferences {
            // The shortest supported interval
            monitoring_interval_ms: 500,
            ..Default::default()
        },
        ..Default::default()
    };

    let (process_tx, process_rx) = mpsc::sync_channel(32);
    let (_hdr_state_tx, hdr_state_rx) = mpsc::sync_channel::<HdrStateEvent>(32);
    let (state_tx, state_rx) = mpsc::sync_channel(32);
    let monitor = ProcessMonitor::new(Duration::from_millis(500), process_tx);
    let polls = monitor.poll_cycle_count();
    // Must not switch the displays of the machine that is being profiled
    let controller = AppController::new(
        config,
        state_tx,
        monitor.watch_state(),
        Box::new(NullHdrControl::default()),
    );

    AppController::spawn_event_loop(Arc::new(Mutex::new(controller)), process_rx, hdr_state_rx);
    monitor.start();
    thread::spawn(move || state_rx.iter().for_each(drop));

    println!("Profiling for {PROFILING_TIME:?}");
    thread::sleep(PROFILING_TIME);

    let polls = polls.load(std::sync::atomic::Ordering::Relaxed);
    assert!(polls > 0, "the process monitor did not complete a poll");
    println!("Completed {polls} polls");
}

fn monitored_app(process_name: &str) -> MonitoredApp {
    MonitoredApp::Win32(Win32App {
        id: Uuid::new_v4(),
        display_name: process_name.to_string(),
        exe_path: format!("C:\\Program Files\\{process_name}.exe").into(),
        process_name: process_name.to_string(),
        enabled: true,
        icon_data: None,
    })
}
