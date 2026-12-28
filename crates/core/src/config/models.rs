//! Configuration data models, as stored in `config.json`.

use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;
use std::path::PathBuf;
use tracing::warn;
use uuid::Uuid;

/// Win32 desktop application
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct Win32App {
    /// Unique identifier for this application entry
    pub id: Uuid,
    /// Display name shown in the UI
    pub display_name: String,
    /// Full path to the executable
    pub exe_path: PathBuf,
    /// Process name (extracted from exe filename, lowercase)
    pub process_name: String,
    /// Whether monitoring is enabled for this application
    pub enabled: bool,
}

/// UWP (Universal Windows Platform) application
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct UwpApp {
    /// Unique identifier for this application entry
    pub id: Uuid,
    /// Display name shown in the UI
    pub display_name: String,
    /// Package family name (stable identifier across updates)
    pub package_family_name: String,
    /// Application ID within the package
    pub app_id: String,
    /// Whether monitoring is enabled for this application
    pub enabled: bool,
}

/// A monitored application (Win32 or UWP)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(tag = "app_type", rename_all = "lowercase", from = "MonitoredAppEntry")]
pub enum MonitoredApp {
    /// Traditional Win32 desktop application
    Win32(Win32App),
    /// Universal Windows Platform application
    Uwp(UwpApp),
}

/// The entries a config file may contain
#[derive(Deserialize)]
#[serde(tag = "app_type", rename_all = "lowercase")]
enum MonitoredAppEntry {
    Win32(Win32App),
    Uwp(UwpApp),
    /// Written before UWP support, when entries had no `app_type`
    #[serde(untagged)]
    Legacy(Win32App),
}

impl From<MonitoredAppEntry> for MonitoredApp {
    fn from(entry: MonitoredAppEntry) -> Self {
        match entry {
            MonitoredAppEntry::Win32(app) | MonitoredAppEntry::Legacy(app) => Self::Win32(app),
            MonitoredAppEntry::Uwp(app) => Self::Uwp(app),
        }
    }
}

impl fmt::Display for MonitoredApp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Win32(app) => write!(f, "{} (Win32: {})", app.display_name, app.process_name),
            Self::Uwp(app) => write!(f, "{} (UWP: {})", app.display_name, app.package_family_name),
        }
    }
}

impl UwpApp {
    /// Create an enabled entry for an application in a package.
    pub fn new(
        display_name: impl Into<String>,
        package_family_name: impl Into<String>,
        app_id: impl Into<String>,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            display_name: display_name.into(),
            package_family_name: package_family_name.into(),
            app_id: app_id.into(),
            enabled: true,
        }
    }
}

impl MonitoredApp {
    /// Unique ID of this entry
    pub fn id(&self) -> Uuid {
        match self {
            Self::Win32(app) => app.id,
            Self::Uwp(app) => app.id,
        }
    }

    /// Display name shown in the UI
    pub fn display_name(&self) -> &str {
        match self {
            Self::Win32(app) => &app.display_name,
            Self::Uwp(app) => &app.display_name,
        }
    }

    /// Whether this application may switch HDR
    pub fn is_enabled(&self) -> bool {
        match self {
            Self::Win32(app) => app.enabled,
            Self::Uwp(app) => app.enabled,
        }
    }

    /// Set whether this application may switch HDR
    pub fn set_enabled(&mut self, enabled: bool) {
        match self {
            Self::Win32(app) => app.enabled = enabled,
            Self::Uwp(app) => app.enabled = enabled,
        }
    }
}

/// Top-level application configuration
///
/// Missing fields take their default, so that a config written by another version still loads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppConfig {
    /// List of monitored applications
    #[serde(deserialize_with = "readable_apps")]
    pub monitored_apps: Vec<MonitoredApp>,
    /// User preferences
    pub preferences: UserPreferences,
    /// Window state for persistence
    pub window_state: WindowState,
}

/// Skip the entries that cannot be read instead of rejecting the whole file.
fn readable_apps<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<MonitoredApp>, D::Error> {
    let entries = Vec::<serde_json::Value>::deserialize(deserializer)?;
    let apps = entries.iter().filter_map(|entry| {
        MonitoredApp::deserialize(entry)
            .inspect_err(|e| warn!("Skipping a monitored app that cannot be read: {e}. {entry}"))
            .ok()
    });
    Ok(apps.collect())
}

/// User preferences and settings
///
/// Missing fields take their default, so that a config written by another version still loads.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Boolean preferences map 1:1 to user-facing settings toggles"
)]
pub struct UserPreferences {
    /// Whether to auto-start on Windows login
    pub auto_start: bool,
    /// Has no effect any more: the process monitor chooses its interval itself.
    ///
    /// Still saved, so that older versions keep their setting when they read the file.
    pub monitoring_interval_ms: u64,
    /// Whether to show notifications on HDR changes. Those about HDR displays need this or
    /// [`Self::show_update_notifications`].
    pub show_tray_notifications: bool,
    /// Whether to show notifications when application updates are available
    pub show_update_notifications: bool,
    /// Has no effect any more: updates install themselves, or with a click in the window.
    ///
    /// Still saved, so that older versions keep their setting when they read the file.
    pub auto_open_release_page: bool,
    /// Whether to minimize to tray when minimize button is clicked (true) or minimize to taskbar (false)
    pub minimize_to_tray_on_minimize: bool,
    /// Whether to minimize to tray when close button is clicked (true) or close the application (false)
    pub minimize_to_tray_on_close: bool,
    /// Whether to start minimized to tray on application launch (true) or show main window (false)
    pub start_minimized_to_tray: bool,
    /// Timestamp of the last update check (Unix timestamp in seconds, 0 if never checked)
    pub last_update_check_time: u64,
    /// Cached latest version from the last update check (empty if never checked or failed)
    pub cached_latest_version: String,
    /// Whether updates are downloaded and installed without a click
    pub automatic_updates: bool,
    /// When GitHub allows the next update check (Unix timestamp in seconds, 0 for at any time)
    pub no_update_check_before: u64,
    /// The last version that did not start on this PC, which is not installed again without a click
    pub broken_update: String,
}

/// Window state for position and size persistence
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowState {
    /// X position
    pub x: i32,
    /// Y position
    pub y: i32,
    /// Window width
    pub width: u32,
    /// Window height
    pub height: u32,
}

impl Default for UserPreferences {
    fn default() -> Self {
        Self {
            auto_start: false,
            monitoring_interval_ms: 1000,
            show_tray_notifications: true,
            show_update_notifications: true,
            auto_open_release_page: false,
            minimize_to_tray_on_minimize: true,
            minimize_to_tray_on_close: false,
            start_minimized_to_tray: false,
            last_update_check_time: 0,
            cached_latest_version: String::new(),
            automatic_updates: true,
            no_update_check_before: 0,
            broken_update: String::new(),
        }
    }
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            x: 100,
            y: 100,
            width: 660,
            height: 660,
        }
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::assert_matches;

    /// A complete file. It must keep loading, and saving it must not change it.
    const CONFIG_FILE: &str = r#"{
  "monitored_apps": [
    {
      "app_type": "win32",
      "id": "550e8400-e29b-41d4-a716-446655440000",
      "display_name": "Cyberpunk 2077",
      "exe_path": "C:\\Games\\Cyberpunk 2077\\bin\\x64\\Cyberpunk2077.exe",
      "process_name": "cyberpunk2077",
      "enabled": true
    },
    {
      "app_type": "uwp",
      "id": "7c9e6679-7425-40de-944b-e07fc1f90ae7",
      "display_name": "Calculator",
      "package_family_name": "Microsoft.WindowsCalculator_8wekyb3d8bbwe",
      "app_id": "App",
      "enabled": false
    }
  ],
  "preferences": {
    "auto_start": true,
    "monitoring_interval_ms": 500,
    "show_tray_notifications": false,
    "show_update_notifications": true,
    "auto_open_release_page": true,
    "minimize_to_tray_on_minimize": false,
    "minimize_to_tray_on_close": true,
    "start_minimized_to_tray": true,
    "last_update_check_time": 1234567890,
    "cached_latest_version": "1.2.3",
    "automatic_updates": false,
    "no_update_check_before": 1234567899,
    "broken_update": "1.2.2"
  },
  "window_state": {
    "x": -200,
    "y": 150,
    "width": 800,
    "height": 600
  }
}"#;

    #[test]
    fn file_format_is_stable() {
        let config: AppConfig = serde_json::from_str(CONFIG_FILE).unwrap();
        assert_eq!(config.monitored_apps.len(), 2);
        assert_eq!(serde_json::to_string_pretty(&config).unwrap(), CONFIG_FILE);
    }

    /// Entries that no variant matches exactly fall back to the untagged format.
    #[test]
    fn untagged_and_unknown_tags_load_as_win32() {
        for tag in ["", r#""app_type":"future","#, r#""app_type":"uwp","#] {
            let json = format!(
                r#"{{{tag}"id":"550e8400-e29b-41d4-a716-446655440000","display_name":"A","exe_path":"C:\\a.exe","process_name":"a","enabled":true,"new":1}}"#
            );
            let app: MonitoredApp = serde_json::from_str(&json).unwrap();
            assert_matches!(app, MonitoredApp::Win32(app) if app.process_name == "a");
        }
    }

    #[test]
    fn unreadable_entries_are_skipped_one_by_one() {
        let json = r#"{"monitored_apps":[
            {"app_type":"win32","id":"not-a-uuid","display_name":"Bad ID","exe_path":"C:\\a.exe","process_name":"a","enabled":true},
            {"app_type":"uwp","id":"6ba7b810-9dad-11d1-80b4-00c04fd430c8","display_name":"Missing fields"},
            {"app_type":"future"},
            42,
            {"id":"550e8400-e29b-41d4-a716-446655440000","display_name":"Legacy","exe_path":"C:\\l.exe","process_name":"l","enabled":true},
            {"app_type":"uwp","id":"7c9e6679-7425-40de-944b-e07fc1f90ae7","display_name":"Calculator","package_family_name":"C_8wekyb3d8bbwe","app_id":"App","enabled":true}
        ],"window_state":{"width":800}}"#;
        let config: AppConfig = serde_json::from_str(json).unwrap();
        let names: Vec<_> = config
            .monitored_apps
            .iter()
            .map(MonitoredApp::display_name)
            .collect();
        assert_eq!(names, ["Legacy", "Calculator"]);
        assert_eq!(config.window_state.width, 800);
    }

    #[test]
    fn default_config() {
        let json = r#"{"monitored_apps":[],"preferences":{"auto_start":false,"monitoring_interval_ms":1000,"show_tray_notifications":true,"show_update_notifications":true,"auto_open_release_page":false,"minimize_to_tray_on_minimize":true,"minimize_to_tray_on_close":false,"start_minimized_to_tray":false,"last_update_check_time":0,"cached_latest_version":"","automatic_updates":true,"no_update_check_before":0,"broken_update":""},"window_state":{"x":100,"y":100,"width":660,"height":660}}"#;
        assert_eq!(serde_json::to_string(&AppConfig::default()).unwrap(), json);
    }

    fn monitored_app() -> impl Strategy<Value = MonitoredApp> {
        let win32 = (
            any::<[u8; 16]>(),
            any::<String>(),
            any::<String>(),
            any::<bool>(),
        )
            .prop_map(|(id, display_name, process_name, enabled)| {
                MonitoredApp::Win32(Win32App {
                    id: Uuid::from_bytes(id),
                    exe_path: PathBuf::from(format!("C:\\{display_name}\\{process_name}.exe")),
                    display_name,
                    process_name,
                    enabled,
                })
            });
        let uwp = (
            any::<[u8; 16]>(),
            any::<String>(),
            any::<String>(),
            any::<bool>(),
        )
            .prop_map(|(id, display_name, package_family_name, enabled)| {
                MonitoredApp::Uwp(UwpApp {
                    id: Uuid::from_bytes(id),
                    display_name,
                    package_family_name,
                    app_id: "App".to_string(),
                    enabled,
                })
            });
        prop_oneof![win32, uwp]
    }

    proptest! {
        #[test]
        fn monitored_apps_survive_a_round_trip(app in monitored_app()) {
            let json = serde_json::to_string(&app).unwrap();
            prop_assert_eq!(serde_json::from_str::<MonitoredApp>(&json).unwrap(), app);
        }
    }
}
