//! What the user has set up, and everything that has to follow when they change it.

use crate::config::{AppConfig, ConfigStore, MonitoredApp, UserPreferences, WindowState};
use crate::icons::{Icon, IconCacheError, IconStore, IconUsage};
use crate::monitor::WatchList;
use crate::update::{Memory, UpdateSettings};
use semver::Version;
use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use tracing::{info, warn};
use uuid::Uuid;

/// The monitored applications with their icons, and the settings
///
/// Has nothing to do with switching HDR, so using it never means waiting for a display. The
/// controller and the process monitor learn about changes through the watch list.
pub struct AppLibrary {
    /// Private, so that nobody changes the list of applications without watching them
    config: ConfigStore,
    /// Private, because the icons follow the list of applications
    icons: IconStore,
    watch_list: Arc<WatchList>,
}

impl AppLibrary {
    /// Create the library and watch the applications in it.
    pub fn new(config: ConfigStore, icons: IconStore, watch_list: Arc<WatchList>) -> Self {
        let library = Self {
            config,
            icons,
            watch_list,
        };
        library.watch_apps();
        library
    }

    /// Read the settings and the list of applications. `read` must not read or change them through
    /// the library again.
    pub fn read<T>(&self, read: impl FnOnce(&AppConfig) -> T) -> T {
        self.config.read(read)
    }

    /// Change the settings.
    ///
    /// This and all other changes fail if they cannot be saved. They apply all the same, until the
    /// process ends.
    pub fn update_preferences(&self, change: impl FnOnce(&mut UserPreferences)) -> io::Result<()> {
        self.config.update(|config| change(&mut config.preferences))
    }

    /// Change the settings without saving them, to take back a change that could not be saved.
    pub fn revert_preferences(&self, change: impl FnOnce(&mut UserPreferences)) {
        self.config
            .change_unsaved(|config| change(&mut config.preferences));
    }

    /// Remember where the window is.
    pub fn set_window_state(&self, state: WindowState) -> io::Result<()> {
        self.config.update(|config| config.window_state = state)
    }

    /// The icon of an application, if it is loaded
    pub fn icon(&self, id: Uuid) -> Option<Icon> {
        self.icons.get(id)
    }

    /// How much the loaded icons take
    pub fn icon_usage(&self) -> IconUsage {
        self.icons.usage()
    }

    /// Load the icons of all applications that are not loaded, see [`IconStore::load`].
    pub fn load_icons(&self) {
        self.icons.load(&self.apps());
    }

    /// Free the memory of all icons until [`Self::load_icons`].
    pub fn release_icons(&self) {
        self.icons.release();
    }

    /// Replace the icons on the disk without loading them, see [`IconStore::renew`].
    pub fn renew_icons(&self, store_icons: &HashMap<String, Icon>) -> Result<(), IconCacheError> {
        self.icons.renew(&self.apps(), store_icons)
    }

    /// Add an application and watch it. Without an `icon`, it gets the one of its executable.
    pub fn add_app(&self, app: MonitoredApp, icon: Option<Icon>) -> io::Result<()> {
        info!("Adding {app}");
        self.icons.add(&app, icon);
        self.change_apps(|apps| apps.push(app))
    }

    /// Remove an application together with its icon, and no longer watch it.
    pub fn remove_app(&self, id: Uuid) -> io::Result<()> {
        if let Some(app) = self.app(id) {
            info!("Removing {app}");
        }
        self.icons.remove(id);
        self.change_apps(|apps| apps.retain(|app| app.id() != id))
    }

    /// Start or stop watching an application without removing it.
    pub fn set_app_enabled(&self, id: Uuid, enabled: bool) -> io::Result<()> {
        self.change_apps(|apps| {
            if let Some(app) = apps.iter_mut().find(|app| app.id() == id) {
                info!("{} {app}", if enabled { "Enabling" } else { "Disabling" });
                app.set_enabled(enabled);
            }
        })
    }

    /// The application with this ID, if it is in the list
    pub fn app(&self, id: Uuid) -> Option<MonitoredApp> {
        self.config.read(|config| {
            let mut apps = config.monitored_apps.iter();
            apps.find(|app| app.id() == id).cloned()
        })
    }

    fn apps(&self) -> Vec<MonitoredApp> {
        self.read(|config| config.monitored_apps.clone())
    }

    fn change_apps(&self, change: impl FnOnce(&mut Vec<MonitoredApp>)) -> io::Result<()> {
        let saved = self
            .config
            .update(|config| change(&mut config.monitored_apps))
            .inspect_err(|e| warn!("Failed to save the configuration: {e}"));
        self.watch_apps();
        saved
    }

    fn watch_apps(&self) {
        self.config
            .read(|config| self.watch_list.set_apps(&config.monitored_apps));
    }
}

/// The file has a place for each part of the updater's memory, between the preferences. Versions
/// are strings there, which are empty if there is none.
impl UpdateSettings for AppLibrary {
    fn is_automatic(&self) -> bool {
        self.read(|config| config.preferences.automatic_updates)
    }

    fn memory(&self) -> Memory {
        self.read(|config| {
            let preferences = &config.preferences;
            Memory {
                last_check: preferences.last_update_check_time,
                latest_version: preferences.cached_latest_version.parse().ok(),
                no_check_before: preferences.no_update_check_before,
                broken_version: preferences.broken_update.parse().ok(),
            }
        })
    }

    fn remember(&self, memory: &Memory) -> io::Result<()> {
        let text = |version: &Option<Version>| version.as_ref().map_or_default(Version::to_string);
        self.update_preferences(|preferences| {
            preferences.last_update_check_time = memory.last_check;
            preferences.cached_latest_version = text(&memory.latest_version);
            preferences.no_update_check_before = memory.no_check_before;
            preferences.broken_update = text(&memory.broken_version);
        })
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::app_dirs::AppDirs;
    use crate::config::{ConfigFile, UwpApp, Win32App};
    use crate::monitor::{AppIdentifier, WatchedApps};
    use std::collections::HashSet;
    use std::sync::mpsc;
    use tempfile::TempDir;

    fn win32_app(process_name: &str) -> MonitoredApp {
        MonitoredApp::Win32(Win32App {
            id: Uuid::new_v4(),
            display_name: format!("Display name of {process_name}"),
            exe_path: format!("C:\\test\\{process_name}.exe").into(),
            process_name: process_name.to_string(),
            enabled: true,
        })
    }

    struct Fixture {
        library: AppLibrary,
        watch_list: Arc<WatchList>,
        changes: mpsc::Receiver<WatchedApps>,
        dirs: AppDirs,
        _dir: TempDir,
    }

    impl Fixture {
        fn new(monitored_apps: Vec<MonitoredApp>) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let dirs = AppDirs::at(dir.path().join("EasyHDR"));
            let config = AppConfig {
                monitored_apps,
                ..Default::default()
            };
            let (sender, changes) = mpsc::channel();
            let watch_list = Arc::new(WatchList::new(move |watched| {
                sender.send(watched).unwrap();
            }));
            let library = AppLibrary::new(
                ConfigStore::new(ConfigFile::new(dirs.config_file()), config),
                IconStore::new(dirs.icon_cache()),
                Arc::clone(&watch_list),
            );
            Self {
                library,
                watch_list,
                changes,
                dirs,
                _dir: dir,
            }
        }

        fn watched(&self) -> HashSet<AppIdentifier> {
            self.watch_list.current().identifiers.as_ref().clone()
        }

        fn saved(&self) -> AppConfig {
            ConfigFile::new(self.dirs.config_file()).load().unwrap()
        }
    }

    #[test]
    fn changes_reach_the_file_the_monitor_and_the_controller() {
        let win32 = |name: &str| AppIdentifier::Win32(name.to_string());
        let mut disabled = win32_app("app2");
        disabled.set_enabled(false);
        let test = Fixture::new(vec![win32_app("App1"), disabled]);
        assert_eq!(test.watched(), [win32("app1")].into());

        let app = MonitoredApp::Uwp(UwpApp::new("Photos", "Photos_123", "App"));
        let (id, uwp) = (app.id(), AppIdentifier::from(&app));
        test.library.add_app(app, None).unwrap();
        assert_eq!(test.watched(), [win32("app1"), uwp.clone()].into());

        for (enabled, watched) in [
            (false, HashSet::from([win32("app1")])),
            (true, [win32("app1"), uwp].into()),
        ] {
            test.library.set_app_enabled(id, enabled).unwrap();
            assert_eq!(test.watched(), watched);
            assert_eq!(test.saved().monitored_apps[2].is_enabled(), enabled);
        }

        test.library.remove_app(id).unwrap();
        assert_eq!(test.watched(), [win32("app1")].into());
        assert_eq!(test.saved().monitored_apps.len(), 2);

        let generations: Vec<_> = test
            .changes
            .try_iter()
            .map(|watched| watched.generation)
            .collect();
        assert_eq!(generations, [1, 2, 3, 4, 5]);
    }

    #[test]
    fn changes_apply_even_if_they_cannot_be_saved() {
        let app = win32_app("app");
        let id = app.id();
        let test = Fixture::new(vec![app]);
        // A file in the place of the directory
        std::fs::write(test.dirs.root(), "").unwrap();

        assert!(test.library.set_app_enabled(id, false).is_err());
        assert!(!test.library.app(id).unwrap().is_enabled());
        assert_eq!(test.watched(), HashSet::new());
    }

    #[test]
    fn the_memory_of_the_updater_lasts_and_leaves_the_preferences_alone() {
        let test = Fixture::new(vec![]);
        assert_eq!(test.library.memory(), Memory::default());
        let memory = Memory {
            last_check: 1,
            latest_version: Some(Version::new(2, 0, 1)),
            no_check_before: 3,
            broken_version: Some(Version::new(2, 0, 0)),
        };
        test.library.remember(&memory).unwrap();
        assert_eq!(test.library.memory(), memory);

        let expected = UserPreferences {
            last_update_check_time: 1,
            cached_latest_version: "2.0.1".to_string(),
            no_update_check_before: 3,
            broken_update: "2.0.0".to_string(),
            ..UserPreferences::default()
        };
        assert_eq!(test.saved().preferences, expected);
        test.library.remember(&Memory::default()).unwrap();
        assert_eq!(test.saved().preferences, UserPreferences::default());
    }

    /// An update whose record is lost leaves "unknown" behind.
    #[test]
    fn text_that_is_no_version_is_forgotten() {
        let test = Fixture::new(vec![]);
        let spoil = |preferences: &mut UserPreferences| {
            preferences.cached_latest_version = "unknown".to_string();
            preferences.broken_update = "unknown".to_string();
        };
        test.library.update_preferences(spoil).unwrap();

        let memory = test.library.memory();
        assert_eq!(memory, Memory::default());
        test.library.remember(&memory).unwrap();
        assert_eq!(test.saved().preferences, UserPreferences::default());
    }

    #[test]
    fn icons_come_and_go_with_their_app() {
        let test = Fixture::new(vec![]);
        let app = MonitoredApp::Uwp(UwpApp::new("Photos", "Photos_123", "App"));
        let id = app.id();
        let icon = Icon::from_rgba(&[7; Icon::BYTES]).unwrap();
        test.library.add_app(app, Some(icon.clone())).unwrap();
        assert_eq!(test.library.icon(id), Some(icon));

        test.library.remove_app(id).unwrap();
        assert_eq!(test.library.icon(id), None);
        let files = std::fs::read_dir(test.dirs.icon_cache()).unwrap();
        assert_eq!(files.count(), 0);
    }
}
