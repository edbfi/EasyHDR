//! Apps, displays and what the rest of the application reports

use easyhdr::app_dirs::AppDirs;
use easyhdr::config::{AppConfig, ConfigFile, ConfigStore, MonitoredApp, UwpApp, Win32App};
use easyhdr::controller::AppState;
use easyhdr::hdr::{DisplayId, DisplayState};
use easyhdr::icons::{Icon, IconStore};
use easyhdr::library::AppLibrary;
use easyhdr::monitor::WatchList;
use easyhdr::update::{UpdateError, UpdateStatus};
use semver::Version;
use std::collections::HashSet;
use std::sync::Arc;
use tempfile::TempDir;
use uuid::Uuid;

/// Enabled program without an icon
pub fn program(name: &str) -> MonitoredApp {
    MonitoredApp::Win32(Win32App {
        id: Uuid::new_v4(),
        display_name: name.to_string(),
        exe_path: format!("{name}.exe").into(),
        process_name: name.to_lowercase(),
        enabled: true,
    })
}

pub fn store_app(name: &str) -> MonitoredApp {
    MonitoredApp::Uwp(UwpApp::new(name, format!("{name}_123"), "App"))
}

/// Icon with the same value everywhere
pub fn icon(value: u8) -> Icon {
    Icon::from_rgba(&[value; Icon::BYTES]).unwrap()
}

/// Library with its files in `dir`. Nothing watches the applications.
pub fn library(dir: &TempDir, monitored_apps: Vec<MonitoredApp>) -> AppLibrary {
    let dirs = dirs_in(dir);
    let config = AppConfig {
        monitored_apps,
        ..AppConfig::default()
    };
    AppLibrary::new(
        ConfigStore::new(ConfigFile::new(dirs.config_file()), config),
        IconStore::new(dirs.icon_cache()),
        Arc::new(WatchList::new(drop)),
    )
}

pub(super) fn dirs_in(dir: &TempDir) -> AppDirs {
    AppDirs::at(dir.path().join("EasyHDR"))
}

/// Display of unknown size. `hdr_on` is `None` for one without HDR.
pub fn display(name: &str, hdr_on: Option<bool>) -> DisplayState {
    DisplayState {
        id: DisplayId::default(),
        name: name.to_string(),
        resolution: None,
        supports_hdr: hdr_on.is_some(),
        hdr_on: Some(hdr_on == Some(true)),
    }
}

/// State while no app runs, with an HDR display and another one
pub fn state(hdr_enabled: bool) -> AppState {
    AppState {
        hdr_enabled,
        hdr_available: true,
        displays: vec![
            display("OLED 34", Some(hdr_enabled)),
            display("Office 24", None),
        ],
        active_apps: HashSet::new(),
    }
}

pub fn version() -> Version {
    Version::new(9, 8, 7)
}

pub fn downloading(percent: u64) -> UpdateStatus {
    UpdateStatus::Downloading {
        version: version(),
        received: percent * 260_000,
        total: 26_000_000,
    }
}

pub fn ready() -> UpdateStatus {
    UpdateStatus::Ready { version: version() }
}

pub fn installing() -> UpdateStatus {
    UpdateStatus::Installing { version: version() }
}

pub fn failed(error: UpdateError) -> UpdateStatus {
    UpdateStatus::Failed {
        version: version(),
        error,
    }
}

pub fn offline() -> UpdateError {
    UpdateError::Connection("offline".into())
}
