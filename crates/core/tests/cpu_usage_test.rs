//! Measures the CPU usage of the process monitor. The goal is less than 1%.
//!
//! The measurement covers the whole process, so run this test alone.

#![cfg(windows)]

use easyhdr::config::{MonitoredApp, Win32App};
use easyhdr::monitor::ProcessMonitor;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use uuid::Uuid;
use windows::System::Diagnostics::ProcessDiagnosticInfo;

/// Above the goal, to leave room for measurement variance and other load on the machine
const MAX_CPU_PERCENT: f64 = 2.0;

const DURATION: Duration = Duration::from_secs(10);

#[test]
fn test_process_monitor_cpu_usage() {
    let (tx, _rx) = mpsc::channel();
    let monitor = ProcessMonitor::new(tx);
    // Nothing is scanned without an app to watch
    monitor
        .watch_list()
        .set_apps(&[MonitoredApp::Win32(Win32App {
            id: Uuid::new_v4(),
            display_name: "Not running".to_string(),
            exe_path: "C:\\test\\not_running.exe".into(),
            process_name: "not_running".to_string(),
            enabled: true,
        })]);
    let polls = monitor.poll_cycle_count();

    let cpu_start = process_cpu_time().expect("a process can query its own times");
    let wall_start = Instant::now();
    monitor.start();
    thread::sleep(DURATION);
    let cpu_end = process_cpu_time().expect("a process can query its own times");
    let cpu_time = cpu_end.saturating_sub(cpu_start);
    let cpu_percent = 100.0 * cpu_time.as_secs_f64() / wall_start.elapsed().as_secs_f64();
    let polls = polls.load(std::sync::atomic::Ordering::Relaxed);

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
