//! Workload for a heap profile of process monitoring and event handling
//!
//! ```cmd
//! cargo test --release --test dhat_profiling_test -- --exact --nocapture profile_production_allocation_patterns
//! ```
//!
//! Writes `crates/core/dhat-heap.json`, to be viewed at <https://nnethercote.github.io/dh_view/dh_view.html>.
//! Expect one allocation or a few per scan, but none per process.

#![cfg(windows)]

mod support {
    pub mod imaginary_display;
    pub mod win32_app;
    pub mod workload;
}

use easyhdr::config::{MonitoredApp, UwpApp};
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};
use support::win32_app::win32_app;
use support::workload;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

/// Long enough for at least 100 polls
const PROFILING_TIME: Duration = Duration::from_secs(30);

#[test]
fn profile_production_allocation_patterns() {
    let mut apps: Vec<_> = ["chrome", "firefox", "obs64", "code", "notepad"]
        .map(win32_app)
        .into();
    // Makes the monitor look up the package of every process
    apps.push(MonitoredApp::Uwp(UwpApp::new(
        "Calculator",
        "Microsoft.WindowsCalculator_8wekyb3d8bbwe",
        "App",
    )));

    let polls = workload::watch(&apps);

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
