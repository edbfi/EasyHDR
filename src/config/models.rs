//! Configuration data models, as stored in `config.json`.

use crate::config::icons;
use crate::error::{EasyHdrError, Result};
use crate::utils::extract_display_name_from_exe;
use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};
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
    /// 32x32 RGBA icon (not persisted to config file)
    #[serde(skip)]
    pub icon_data: Option<Vec<u8>>,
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
    /// 32x32 RGBA icon (not persisted to config file)
    #[serde(skip)]
    pub icon_data: Option<Vec<u8>>,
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
            Self::Win32(app) => write!(f, "Win32: {} ({})", app.display_name, app.process_name),
            Self::Uwp(app) => write!(f, "UWP: {} ({})", app.display_name, app.package_family_name),
        }
    }
}

impl Win32App {
    /// Create an enabled entry for an executable, named after its version information.
    pub fn from_exe_path(exe_path: impl Into<PathBuf>) -> Result<Self> {
        let exe_path = exe_path.into();
        let config_error = |problem: &str| {
            EasyHdrError::ConfigError(format!("{problem}: {}", exe_path.display()).into())
        };

        if !exe_path.exists() {
            return Err(config_error("Executable path does not exist"));
        }
        if !exe_path.is_file() {
            return Err(config_error("Path is not a file"));
        }
        let process_name = exe_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or_else(|| config_error("Failed to extract filename from path"))?
            .to_lowercase();

        let id = Uuid::new_v4();
        Ok(Self {
            id,
            display_name: extract_display_name_from_exe(&exe_path),
            process_name,
            enabled: true,
            icon_data: icons::for_new_exe(id, &exe_path),
            exe_path,
        })
    }
}

impl UwpApp {
    /// Create an enabled entry for a package, with the icon at `logo_path` if there is one.
    pub fn from_package_info(
        display_name: String,
        package_family_name: String,
        app_id: String,
        logo_path: Option<&Path>,
    ) -> Self {
        let id = Uuid::new_v4();
        Self {
            id,
            display_name,
            package_family_name,
            app_id,
            enabled: true,
            icon_data: logo_path.and_then(|path| icons::for_new_package(id, path)),
        }
    }
}

impl MonitoredApp {
    /// Unique ID of this entry
    pub fn id(&self) -> &Uuid {
        match self {
            Self::Win32(app) => &app.id,
            Self::Uwp(app) => &app.id,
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
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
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
) -> std::result::Result<Vec<MonitoredApp>, D::Error> {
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
    /// Whether to show tray notifications on HDR changes
    pub show_tray_notifications: bool,
    /// Whether to show notifications when application updates are available
    pub show_update_notifications: bool,
    /// Whether to automatically open the GitHub release page when updates are detected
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
    use crate::test_utils::{AppdataGuard, create_test_dir};
    use proptest::prelude::*;

    /// A file as version 0.1.15 writes it. It must keep loading, and saving it must not change it.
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
    "cached_latest_version": "1.2.3"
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
        let mut config: AppConfig = serde_json::from_str(CONFIG_FILE).unwrap();
        assert_eq!(config.monitored_apps.len(), 2);
        let MonitoredApp::Win32(app) = &mut config.monitored_apps[0] else {
            panic!("the first app is a Win32 app");
        };
        app.icon_data = Some(vec![1]);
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
            assert!(matches!(app, MonitoredApp::Win32(app) if app.process_name == "a"));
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
        let json = r#"{"monitored_apps":[],"preferences":{"auto_start":false,"monitoring_interval_ms":1000,"show_tray_notifications":true,"show_update_notifications":true,"auto_open_release_page":false,"minimize_to_tray_on_minimize":true,"minimize_to_tray_on_close":false,"start_minimized_to_tray":false,"last_update_check_time":0,"cached_latest_version":""},"window_state":{"x":100,"y":100,"width":660,"height":660}}"#;
        assert_eq!(serde_json::to_string(&AppConfig::default()).unwrap(), json);
    }

    #[test]
    fn from_exe_path_rejects_missing_files_and_directories() {
        let missing = Win32App::from_exe_path("C:\\NonExistent\\app.exe").unwrap_err();
        assert!(missing.to_string().contains("does not exist"));

        let dir = create_test_dir();
        let directory = Win32App::from_exe_path(dir.path()).unwrap_err();
        assert!(directory.to_string().contains("not a file"));
    }

    #[test]
    fn from_exe_path_names_the_process_after_the_file() {
        let dir = create_test_dir();
        let _guard = AppdataGuard::new(&dir);
        let exe_path = dir.path().join("My Game.EXE");
        std::fs::write(&exe_path, "").unwrap();

        let app = Win32App::from_exe_path(&exe_path).unwrap();
        assert_eq!(app.process_name, "my game");
        assert_eq!(app.display_name, "My Game");
        assert_eq!(app.exe_path, exe_path);
        assert!(app.enabled);
        assert_ne!(app.id, Win32App::from_exe_path(&exe_path).unwrap().id);
    }

    #[test]
    fn from_package_info_loads_the_logo_on_windows() {
        let dir = create_test_dir();
        let _guard = AppdataGuard::new(&dir);
        let app = |logo_path| {
            UwpApp::from_package_info(
                "Calculator".to_string(),
                "Microsoft.WindowsCalculator_8wekyb3d8bbwe".to_string(),
                "App".to_string(),
                logo_path,
            )
        };

        assert!(app(None).enabled);
        assert_eq!(app(None).icon_data, None);
        // A missing logo becomes the placeholder
        let icon = app(Some(Path::new("/nonexistent/icon.png"))).icon_data;
        assert_eq!(icon.map(|icon| icon.len()), cfg!(windows).then_some(4096));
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
                    icon_data: None,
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
                    icon_data: None,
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
