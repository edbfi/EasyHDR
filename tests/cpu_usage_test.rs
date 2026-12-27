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
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

/// Above the goal, to leave room for measurement variance and other load on the machine
const MAX_CPU_PERCENT: f64 = 2.0;

const DURATION: Duration = Duration::from_secs(10);

#[test]
fn test_process_monitor_cpu_usage() {
    let (tx, _rx) = mpsc::sync_channel(32);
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
            icon_data: None,
        })]);
    let polls = monitor.poll_cycle_count();

    let cpu_start = process_cpu_time();
    let wall_start = Instant::now();
    monitor.start();
    thread::sleep(DURATION);
    let cpu_time = process_cpu_time().saturating_sub(cpu_start);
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
#[expect(unsafe_code, reason = "Windows FFI for GetProcessTimes")]
fn process_cpu_time() -> Duration {
    let [mut creation, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the pseudo handle is always valid, and the pointers refer to live local variables.
    unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &raw mut creation,
            &raw mut exit,
            &raw mut kernel,
            &raw mut user,
        )
    }
    .expect("a process can query its own times");

    // In units of 100 ns
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}
