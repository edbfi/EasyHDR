//! Tests that the process monitor detects a real UWP app, the Windows Calculator
//!
//! They start and stop applications on the desktop, so run them one at a time:
//!
//! ```cmd
//! cargo test --test uwp_process_detection_tests -- --test-threads=1
//! ```

#![cfg(windows)]

mod support {
    pub mod win32_app;
}

use easyhdr::config::{MonitoredApp, UwpApp};
use easyhdr::monitor::{AppIdentifier, ProcessEvent, ProcessMonitor, ProcessReport, WatchList};
use std::process::Command;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use support::win32_app::win32_app;
use uuid::Uuid;

const CALCULATOR: &str = "Microsoft.WindowsCalculator_8wekyb3d8bbwe";
const TIMEOUT: Duration = Duration::from_secs(10);

fn calculator() -> AppIdentifier {
    AppIdentifier::Uwp(CALCULATOR.to_string())
}

fn calculator_app(enabled: bool) -> MonitoredApp {
    MonitoredApp::Uwp(UwpApp {
        id: Uuid::new_v4(),
        display_name: "Calculator".to_string(),
        package_family_name: CALCULATOR.to_string(),
        app_id: "App".to_string(),
        enabled,
    })
}

fn start_monitor(apps: &[MonitoredApp]) -> mpsc::Receiver<ProcessReport> {
    let watch_list = Arc::new(WatchList::new(drop));
    watch_list.set_apps(apps);
    let (sender, reports) = mpsc::channel();
    let on_report = move |report| {
        // The test may be over
        let _ = sender.send(report);
    };
    ProcessMonitor::new(watch_list, on_report).start();
    reports
}

fn wait_for(reports: &mpsc::Receiver<ProcessReport>, expected: &ProcessEvent) -> bool {
    let deadline = Instant::now() + TIMEOUT;
    while let Ok(report) = reports.recv_timeout(deadline.saturating_duration_since(Instant::now()))
    {
        if report.event == *expected {
            return true;
        }
    }
    false
}

fn launch_calculator() {
    Command::new("powershell")
        .args(["-Command", "Start-Process 'calculator:'"])
        .status()
        .expect("PowerShell can be started");
}

#[test]
fn test_uwp_app_detection_calculator_started() {
    let reports = start_monitor(&[calculator_app(true)]);
    launch_calculator();
    assert!(wait_for(&reports, &ProcessEvent::Started(calculator())));
}

#[test]
#[ignore = "Closes every open Calculator"]
fn test_uwp_app_detection_calculator_stopped() {
    let reports = start_monitor(&[calculator_app(true)]);
    launch_calculator();
    assert!(wait_for(&reports, &ProcessEvent::Started(calculator())));

    Command::new("taskkill")
        .args(["/F", "/IM", "CalculatorApp.exe"])
        .status()
        .expect("taskkill can be started");
    assert!(wait_for(&reports, &ProcessEvent::Stopped(calculator())));
}

#[test]
fn test_mixed_win32_and_uwp_detection() {
    let reports = start_monitor(&[win32_app("notepad"), calculator_app(true)]);
    launch_calculator();
    assert!(wait_for(&reports, &ProcessEvent::Started(calculator())));

    let reports = start_monitor(&[win32_app("notepad"), calculator_app(true)]);
    let mut notepad = Command::new("notepad.exe")
        .spawn()
        .expect("Notepad can be started");
    let detected = wait_for(
        &reports,
        &ProcessEvent::Started(AppIdentifier::Win32("notepad".to_string())),
    );
    let _ = notepad.kill();
    let _ = notepad.wait();
    assert!(detected);
}

#[test]
fn test_disabled_uwp_app_not_monitored() {
    let reports = start_monitor(&[calculator_app(false)]);
    launch_calculator();
    std::thread::sleep(Duration::from_secs(3));
    let reported = reports.try_recv();
    assert!(reported.is_err(), "unexpected report: {reported:?}");
}
