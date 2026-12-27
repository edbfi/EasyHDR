//! Workload for a heap profile of process monitoring and event handling
//!
//! ```cmd
//! cargo test --release --test dhat_profiling_test -- --exact --nocapture profile_production_allocation_patterns
//! ```
//!
//! Writes `dhat-heap.json`, to be viewed at <https://nnethercote.github.io/dh_view/dh_view.html>.
//! Expect allocations mainly for the names of the listed processes.

#![cfg(windows)]

use easyhdr::config::{AppConfig, MonitoredApp, UserPreferences, UwpApp, Win32App};
use easyhdr::controller::AppController;
use easyhdr::hdr::NullHdrControl;
use easyhdr::monitor::{HdrStateEvent, ProcessMonitor};
use parking_lot::Mutex;
use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use uuid::Uuid;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

/// Long enough for about 60 polls
const PROFILING_TIME: Duration = Duration::from_secs(30);

#[test]
fn profile_production_allocation_patterns() {
    let mut monitored_apps: Vec<_> = ["chrome", "firefox", "obs64", "code", "notepad"]
        .map(win32_app)
        .into();
    // Makes the monitor look up the package of every process
    monitored_apps.push(MonitoredApp::Uwp(UwpApp {
        id: Uuid::new_v4(),
        display_name: "Calculator".to_string(),
        package_family_name: "Microsoft.WindowsCalculator_8wekyb3d8bbwe".to_string(),
        app_id: "App".to_string(),
        enabled: true,
        icon_data: None,
    }));
    let config = AppConfig {
        monitored_apps,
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

    // Leave the allocations of the startup out of the profile
    let start = Instant::now();
    while polls.load(Ordering::Relaxed) < 3 {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the process monitor did not complete three polls"
        );
        thread::sleep(Duration::from_millis(100));
    }

    // Writes the profile when dropped
    let _profiler = dhat::Profiler::new_heap();
    println!("Profiling for {PROFILING_TIME:?}");
    thread::sleep(PROFILING_TIME);
    println!("Completed {} polls", polls.load(Ordering::Relaxed));
}

fn win32_app(process_name: &str) -> MonitoredApp {
    MonitoredApp::Win32(Win32App {
        id: Uuid::new_v4(),
        display_name: process_name.to_string(),
        exe_path: format!("C:\\Program Files\\{process_name}.exe").into(),
        process_name: process_name.to_string(),
        enabled: true,
        icon_data: None,
    })
}
