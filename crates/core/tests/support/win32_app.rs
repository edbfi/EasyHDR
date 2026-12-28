use easyhdr::config::{MonitoredApp, Win32App};
use uuid::Uuid;

/// An enabled entry for the processes with this name. The path does not matter for them.
pub fn win32_app(process_name: &str) -> MonitoredApp {
    MonitoredApp::Win32(Win32App {
        id: Uuid::new_v4(),
        display_name: process_name.to_string(),
        exe_path: format!("C:\\Program Files\\{process_name}.exe").into(),
        process_name: process_name.to_string(),
        enabled: true,
    })
}
