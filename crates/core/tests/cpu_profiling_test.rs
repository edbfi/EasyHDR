//! Workload for a CPU flamegraph of process monitoring and event handling
//!
//! ```cmd
//! cargo flamegraph --profile profiling --test cpu_profiling_test --output cpu-flamegraph.svg -- --exact --nocapture profile_process_monitoring_hot_paths
//! ```
//!
//! Expect most of the time in listing the processes with `NtQuerySystemInformation`.

#![cfg(windows)]

mod support {
    pub mod imaginary_display;
}

use easyhdr::config::{MonitoredApp, Win32App};
use easyhdr::controller::AppController;
use easyhdr::monitor::ProcessMonitor;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;
use support::imaginary_display::ImaginaryDisplay;
use uuid::Uuid;

/// Long enough to collect sufficient samples
const PROFILING_TIME: Duration = Duration::from_secs(30);

#[test]
fn profile_process_monitoring_hot_paths() {
    let apps = ["chrome", "firefox", "obs64", "code", "notepad"].map(monitored_app);

    let (event_tx, event_rx) = mpsc::channel();
    let monitor = ProcessMonitor::new(event_tx);
    let polls = monitor.poll_cycle_count();
    // Must not switch the displays of the machine that is being profiled
    let controller = AppController::new(Box::new(ImaginaryDisplay::default()), drop);

    controller.spawn(event_rx);
    monitor.watch_list().set_apps(&apps);
    monitor.start();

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
    })
}
