//! Loading and saving the configuration file.

use crate::config::icons;
use crate::config::models::AppConfig;
use crate::error::Result;
use crate::utils::app_data_dir;
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use tracing::{error, info, warn};

/// Loads and saves `%APPDATA%\EasyHDR\config.json`
pub struct ConfigManager;

impl ConfigManager {
    /// Path of the configuration file
    pub fn config_path() -> PathBuf {
        app_data_dir().join("config.json")
    }

    /// Load the configuration and the icons of its apps.
    ///
    /// Returns the default configuration if the file doesn't exist or is corrupt.
    pub fn load() -> Result<AppConfig> {
        let path = Self::config_path();
        if !path.exists() {
            info!("No configuration at {path:?}, using defaults");
            return Ok(AppConfig::default());
        }

        // Logged here because the app exits on this error, before it has a window to show it in
        let json = fs::read_to_string(&path)
            .inspect_err(|e| error!("Failed to read the configuration {path:?}: {e}"))?;
        let mut config = parse(&json, &path);

        icons::restore_from_cache(&mut config);
        #[cfg(windows)]
        icons::regenerate_missing(&mut config);
        Ok(config)
    }

    /// Restore icons that are not loaded from the disk cache, in parallel.
    pub fn restore_icons_from_cache(config: &mut AppConfig) {
        icons::restore_from_cache(config);
    }

    /// Save the configuration with an atomic write.
    pub fn save(config: &AppConfig) -> Result<()> {
        let path = Self::config_path();
        let temp_path = path.with_extension("json.tmp");
        let json = serde_json::to_string_pretty(config)?;

        fs::create_dir_all(app_data_dir())?;
        fs::write(&temp_path, json)?;
        fs::rename(&temp_path, &path)?;
        info!("Configuration saved to {path:?}");
        Ok(())
    }
}

/// Read as much of the configuration as possible, and back up the file if that is not all of it.
fn parse(json: &str, path: &Path) -> AppConfig {
    match read(json) {
        Ok((config, is_complete)) => {
            if !is_complete {
                back_up(path);
            }
            config
        }
        Err(e) => {
            warn!("Failed to parse {path:?}, using defaults: {e}");
            back_up(path);
            AppConfig::default()
        }
    }
}

/// Read a configuration, and tell whether that includes all of its applications: entries that
/// cannot be read are skipped.
fn read(json: &str) -> serde_json::Result<(AppConfig, bool)> {
    // Only accepts an object: serde would also read the fields from an array
    let fields: Map<String, Value> = serde_json::from_str(json)?;
    let app_count = fields
        .get("monitored_apps")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let config: AppConfig = serde_json::from_str(json)?;
    let is_complete = config.monitored_apps.len() == app_count;
    Ok((config, is_complete))
}

/// Keep a copy of a configuration that could not be read completely, because the next save
/// overwrites it.
fn back_up(config_path: &Path) {
    let backup_path = config_path.with_extension("json.bak");
    match fs::copy(config_path, &backup_path) {
        Ok(_) => warn!("Kept the unreadable configuration as {backup_path:?}"),
        Err(e) => warn!("Failed to back up the configuration: {e}"),
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::config::models::{MonitoredApp, UwpApp, Win32App};
    use crate::test_utils::{AppdataGuard, create_test_dir};
    use uuid::Uuid;

    /// Load a config file with this content, from its own directory.
    fn load(json: &str) -> AppConfig {
        let dir = create_test_dir();
        let _guard = AppdataGuard::new(&dir);
        let path = ConfigManager::config_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, json).unwrap();
        ConfigManager::load().unwrap()
    }

    #[test]
    fn load_without_a_file_returns_defaults() {
        let dir = create_test_dir();
        let _guard = AppdataGuard::new(&dir);
        let config = ConfigManager::load().unwrap();
        assert_eq!(config.monitored_apps, []);
        assert_eq!(config.preferences, AppConfig::default().preferences);
    }

    #[test]
    fn load_malformed_json_returns_defaults() {
        for json in [
            "",
            "{",
            "null",
            "[]",
            "{ this is not valid json }",
            r#"{"monitored_apps": "not an array"}"#,
        ] {
            let config = load(json);
            assert_eq!(config.monitored_apps, [], "{json}");
            assert_eq!(
                config.preferences,
                AppConfig::default().preferences,
                "{json}"
            );
        }
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = create_test_dir();
        let _guard = AppdataGuard::new(&dir);
        let mut config = AppConfig {
            monitored_apps: vec![
                MonitoredApp::Win32(Win32App {
                    id: Uuid::new_v4(),
                    display_name: "Cyberpunk 2077".to_string(),
                    exe_path: PathBuf::from("C:\\Games\\Cyberpunk2077.exe"),
                    process_name: "cyberpunk2077".to_string(),
                    enabled: false,
                    icon_data: None,
                }),
                MonitoredApp::Uwp(UwpApp {
                    id: Uuid::new_v4(),
                    display_name: "Calculator".to_string(),
                    package_family_name: "Microsoft.WindowsCalculator_8wekyb3d8bbwe".to_string(),
                    app_id: "App".to_string(),
                    enabled: true,
                    icon_data: None,
                }),
            ],
            ..Default::default()
        };
        config.preferences.auto_start = true;
        config.preferences.last_update_check_time = 1_234_567_890;
        config.preferences.cached_latest_version = "1.2.3".to_string();
        config.window_state.x = -200;

        // The second save replaces an existing file
        ConfigManager::save(&AppConfig::default()).unwrap();
        ConfigManager::save(&config).unwrap();

        let mut loaded = ConfigManager::load().unwrap();
        // On Windows, the missing executable gets a placeholder icon
        for app in &mut loaded.monitored_apps {
            app.release_icon();
        }
        assert_eq!(loaded.monitored_apps, config.monitored_apps);
        assert_eq!(loaded.preferences, config.preferences);
        assert_eq!(loaded.window_state, config.window_state);
    }

    #[test]
    fn save_creates_the_directory_and_leaves_no_temp_file() {
        let dir = create_test_dir();
        let _guard = AppdataGuard::new(&dir);
        ConfigManager::save(&AppConfig::default()).unwrap();

        let files: Vec<_> = fs::read_dir(dir.path().join("EasyHDR"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(files, ["config.json"]);
    }

    /// Saving used to delete everything the app could not read.
    #[test]
    fn load_backs_up_a_config_it_cannot_read_completely() {
        let dir = create_test_dir();
        let _guard = AppdataGuard::new(&dir);
        let path = ConfigManager::config_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();

        for json in [
            "{ not json",
            "[]",
            r#"{"monitored_apps":[],"monitored_apps":[]}"#,
            r#"{"monitored_apps":[{"app_type":"future"}]}"#,
        ] {
            fs::write(&path, json).unwrap();
            assert_eq!(ConfigManager::load().unwrap().monitored_apps, []);
            let backup = fs::read_to_string(path.with_extension("json.bak")).unwrap();
            assert_eq!(backup, json);
        }
    }

    /// A field added or removed by another version used to discard the whole config.
    #[test]
    fn load_tolerates_missing_and_unknown_fields() {
        let config = load(
            r#"{"preferences":{"auto_start":true,"future":1},"window_state":{"x":5},"future":{}}"#,
        );
        assert!(config.preferences.auto_start);
        assert!(config.preferences.minimize_to_tray_on_minimize);
        assert_eq!((config.window_state.x, config.window_state.width), (5, 660));
    }
}
