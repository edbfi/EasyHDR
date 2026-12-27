//! Measures the CPU usage of the process monitor. The goal is less than 1%.
//!
//! The measurement covers the whole process, so run these tests with `--test-threads=1`.

#![cfg(windows)]

use easyhdr::monitor::ProcessMonitor;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

/// Above the goal, to leave room for measurement variance and other load on the machine
const MAX_CPU_PERCENT: f64 = 2.0;

#[test]
fn test_process_monitor_cpu_usage() {
    assert_low_cpu_usage(Duration::from_secs(1), Duration::from_secs(10));
}

#[test]
fn test_process_monitor_cpu_usage_different_intervals() {
    for interval_ms in [500, 1000, 2000] {
        assert_low_cpu_usage(Duration::from_millis(interval_ms), Duration::from_secs(5));
    }
}

/// Run a monitor polling at `interval` and check the CPU usage during `duration`.
fn assert_low_cpu_usage(interval: Duration, duration: Duration) {
    let (tx, _rx) = mpsc::sync_channel(32);
    let monitor = ProcessMonitor::new(interval, tx);
    let polls = monitor.poll_cycle_count();

    let cpu_start = process_cpu_time();
    let wall_start = Instant::now();
    monitor.start();
    thread::sleep(duration);
    let cpu_time = process_cpu_time().saturating_sub(cpu_start);
    let cpu_percent = 100.0 * cpu_time.as_secs_f64() / wall_start.elapsed().as_secs_f64();

    println!("Polling every {interval:?} uses {cpu_percent:.2}% CPU");
    assert!(
        polls.load(std::sync::atomic::Ordering::Relaxed) > 0,
        "the process monitor did not complete a poll"
    );
    assert!(
        cpu_percent < MAX_CPU_PERCENT,
        "polling every {interval:?} uses {cpu_percent:.2}% CPU"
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
