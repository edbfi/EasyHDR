//! Measures the CPU usage of the process monitor. The goal is less than 1%.
//!
//! The measurement covers the whole process, so run this test alone.

#![cfg(windows)]

mod support {
    pub mod win32_app;
}

use easyhdr::monitor::{ProcessMonitor, WatchList};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};
use support::win32_app::win32_app;
use windows::System::Diagnostics::ProcessDiagnosticInfo;

/// Above the goal, to leave room for measurement variance and other load on the machine
const MAX_CPU_PERCENT: f64 = 2.0;

const DURATION: Duration = Duration::from_secs(10);

#[test]
fn test_process_monitor_cpu_usage() {
    let watch_list = Arc::new(WatchList::new(drop));
    // Nothing is scanned without an app to watch
    watch_list.set_apps(&[win32_app("not_running")]);
    let monitor = ProcessMonitor::new(watch_list, drop);
    let polls = monitor.poll_cycle_count();

    let cpu_start = process_cpu_time().expect("a process can query its own times");
    let wall_start = Instant::now();
    monitor.start();
    thread::sleep(DURATION);
    let cpu_end = process_cpu_time().expect("a process can query its own times");
    let cpu_time = cpu_end.saturating_sub(cpu_start);
    let cpu_percent = 100.0 * cpu_time.as_secs_f64() / wall_start.elapsed().as_secs_f64();
    let polls = polls.load(Ordering::Relaxed);

    println!("{polls} polls in {DURATION:?} use {cpu_percent:.2}% CPU");
    // Every 250 ms at the slowest; half of that is enough on a busy machine
    assert!(polls >= 20, "only {polls} polls in {DURATION:?}");
    assert!(
        cpu_percent < MAX_CPU_PERCENT,
        "{polls} polls in {DURATION:?} use {cpu_percent:.2}% CPU"
    );
}

/// User and kernel time used by this process so far.
fn process_cpu_time() -> windows::core::Result<Duration> {
    let report = ProcessDiagnosticInfo::GetForCurrentProcess()?
        .CpuUsage()?
        .GetReport()?;
    let [kernel, user] = [report.KernelTime()?, report.UserTime()?]
        .map(|time| Duration::try_from(time).expect("a process does not run for a negative time"));
    Ok(kernel + user)
}
