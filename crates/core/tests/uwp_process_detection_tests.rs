//! Tests that the process monitor detects a real UWP app, the Windows Calculator
//!
//! They start and stop applications on the desktop, so run them one at a time:
//!
//! ```cmd
//! cargo test --test uwp_process_detection_tests -- --test-threads=1
//! ```

#![cfg(windows)]

use easyhdr::{
    config::{MonitoredApp, UwpApp, Win32App},
    event::AppEvent,
    monitor::{AppIdentifier, ProcessEvent, ProcessMonitor},
};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};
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

fn notepad_app() -> MonitoredApp {
    MonitoredApp::Win32(Win32App {
        id: Uuid::new_v4(),
        display_name: "Notepad".to_string(),
        exe_path: "C:\\Windows\\notepad.exe".into(),
        process_name: "notepad".to_string(),
        enabled: true,
    })
}

fn start_monitor(apps: &[MonitoredApp]) -> mpsc::Receiver<AppEvent> {
    let (tx, rx) = mpsc::channel();
    let monitor = ProcessMonitor::new(tx);
    monitor.watch_list().set_apps(apps);
    monitor.start();
    rx
}

fn wait_for(events: &mpsc::Receiver<AppEvent>, expected: &ProcessEvent) -> bool {
    let deadline = Instant::now() + TIMEOUT;
    while let Ok(event) = events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        if matches!(event, AppEvent::Process { event, .. } if event == *expected) {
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
    let events = start_monitor(&[calculator_app(true)]);
    launch_calculator();
    assert!(wait_for(&events, &ProcessEvent::Started(calculator())));
}

#[test]
#[ignore = "Closes every open Calculator"]
fn test_uwp_app_detection_calculator_stopped() {
    let events = start_monitor(&[calculator_app(true)]);
    launch_calculator();
    assert!(wait_for(&events, &ProcessEvent::Started(calculator())));

    Command::new("taskkill")
        .args(["/F", "/IM", "CalculatorApp.exe"])
        .status()
        .expect("taskkill can be started");
    assert!(wait_for(&events, &ProcessEvent::Stopped(calculator())));
}

#[test]
fn test_mixed_win32_and_uwp_detection() {
    let events = start_monitor(&[notepad_app(), calculator_app(true)]);
    launch_calculator();
    assert!(wait_for(&events, &ProcessEvent::Started(calculator())));

    let events = start_monitor(&[notepad_app(), calculator_app(true)]);
    let mut notepad = Command::new("notepad.exe")
        .spawn()
        .expect("Notepad can be started");
    let detected = wait_for(
        &events,
        &ProcessEvent::Started(AppIdentifier::Win32("notepad".to_string())),
    );
    let _ = notepad.kill();
    let _ = notepad.wait();
    assert!(detected);
}

#[test]
fn test_disabled_uwp_app_not_monitored() {
    let events = start_monitor(&[calculator_app(false)]);
    launch_calculator();
    std::thread::sleep(Duration::from_secs(3));
    let reported = events
        .try_iter()
        .find(|event| matches!(event, AppEvent::Process { .. }));
    assert!(reported.is_none(), "unexpected event: {reported:?}");
}
