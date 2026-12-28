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
    pub mod win32_app;
    pub mod workload;
}

use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;
use support::win32_app::win32_app;
use support::workload;

/// Long enough to collect sufficient samples
const PROFILING_TIME: Duration = Duration::from_secs(30);

#[test]
fn profile_process_monitoring_hot_paths() {
    let polls = workload::watch(&["chrome", "firefox", "obs64", "code", "notepad"].map(win32_app));

    println!("Profiling for {PROFILING_TIME:?}");
    thread::sleep(PROFILING_TIME);

    let polls = polls.load(Ordering::Relaxed);
    assert!(polls > 0, "the process monitor did not complete a poll");
    println!("Completed {polls} polls");
}
