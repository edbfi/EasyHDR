//! Loading, caching and releasing the icons of monitored applications.
//!
//! Icons are optional everywhere: failures are logged, never returned.

use crate::config::models::{AppConfig, MonitoredApp};
use crate::utils::memory_profiler::get_profiler;
use crate::utils::{IconCache, extract_icon_from_exe};
use rayon::prelude::*;
use std::path::Path;
use tracing::{debug, warn};
use uuid::Uuid;

impl MonitoredApp {
    /// 32x32 RGBA icon, if it is loaded
    pub fn icon_data(&self) -> Option<&[u8]> {
        match self {
            Self::Win32(app) => app.icon_data.as_deref(),
            Self::Uwp(app) => app.icon_data.as_deref(),
        }
    }

    /// Load the icon from the executable unless it is already loaded.
    ///
    /// UWP icons can only be restored from the disk cache.
    pub fn ensure_icon_loaded(&mut self) -> Option<&[u8]> {
        if self.icon_data().is_none()
            && let Self::Win32(app) = &*self
            && let Some(icon) = extract_icon_from_exe(&app.exe_path)
        {
            self.store_icon(icon);
        }
        self.icon_data()
    }

    /// Free the memory of the icon.
    pub fn release_icon(&mut self) {
        if let Some(icon) = self.icon_slot().take() {
            get_profiler().record_icon_removed(icon.len());
        }
    }

    fn store_icon(&mut self, icon: Vec<u8>) {
        get_profiler().record_icon_cached(icon.len());
        *self.icon_slot() = Some(icon);
    }

    fn icon_slot(&mut self) -> &mut Option<Vec<u8>> {
        match self {
            Self::Win32(app) => &mut app.icon_data,
            Self::Uwp(app) => &mut app.icon_data,
        }
    }
}

/// Icon for a newly added executable, also written to the disk cache.
pub(super) fn for_new_exe(id: Uuid, exe_path: &Path) -> Option<Vec<u8>> {
    extract_icon_from_exe(exe_path).inspect(|icon| remember_new(id, icon))
}

/// Icon for a newly added package, also written to the disk cache.
#[cfg(windows)]
pub(super) fn for_new_package(id: Uuid, logo_path: &Path) -> Option<Vec<u8>> {
    let icon = crate::uwp::extract_icon(logo_path).ok();
    icon.inspect(|icon| remember_new(id, icon))
}

#[cfg(not(windows))]
pub(super) fn for_new_package(_id: Uuid, _logo_path: &Path) -> Option<Vec<u8>> {
    None
}

fn remember_new(id: Uuid, icon: &[u8]) {
    get_profiler().record_icon_cached(icon.len());
    if let Some(cache) = open_cache() {
        save(&cache, id, icon);
    }
}

/// Restore the icons that are not loaded from the disk cache, in parallel.
pub(super) fn restore_from_cache(config: &mut AppConfig) {
    if config.monitored_apps.is_empty() {
        return;
    }
    let Some(cache) = open_cache() else { return };

    let restored = config
        .monitored_apps
        .par_iter_mut()
        .filter(|app| app.icon_data().is_none())
        .filter_map(|app| {
            let icon = load(&cache, app)?;
            app.store_icon(icon);
            Some(())
        })
        .count();
    debug!("Restored {restored} icons from the disk cache");
}

/// Extract the icons that the disk cache does not have.
#[cfg(windows)]
pub(super) fn regenerate_missing(config: &mut AppConfig) {
    use crate::uwp;
    use std::cell::LazyCell;

    // Enumerating takes hundreds of milliseconds, so only do it if needed
    let packages = LazyCell::new(|| {
        uwp::enumerate_packages().unwrap_or_else(|e| {
            warn!("UWP icons will not be regenerated: {e}");
            Vec::new()
        })
    });
    let package_icon = |family_name: &str| {
        let package = packages
            .iter()
            .find(|package| package.package_family_name == family_name)?;
        uwp::extract_icon_from_stream(package.logo_stream.as_ref()?).ok()
    };

    let mut missing: Vec<_> = config
        .monitored_apps
        .iter_mut()
        .filter(|app| app.icon_data().is_none())
        .collect();
    if missing.is_empty() {
        return;
    }

    let cache = open_cache();
    let mut regenerated = 0;
    for app in &mut missing {
        let icon = match &**app {
            MonitoredApp::Win32(app) => extract_icon_from_exe(&app.exe_path),
            MonitoredApp::Uwp(app) => package_icon(&app.package_family_name),
        };
        let Some(icon) = icon else {
            debug!("No icon found for {app}");
            continue;
        };
        if let Some(cache) = &cache {
            save(cache, *app.id(), &icon);
        }
        app.store_icon(icon);
        regenerated += 1;
    }
    tracing::info!(
        "Regenerated {regenerated} of {} missing icons",
        missing.len()
    );
}

fn open_cache() -> Option<IconCache> {
    IconCache::new(IconCache::default_cache_dir())
        .inspect_err(|e| warn!("Icons will not be cached: {e}"))
        .ok()
}

fn load(cache: &IconCache, app: &MonitoredApp) -> Option<Vec<u8>> {
    // Packages have no executable to compare the age of the cached icon with
    let source = match app {
        MonitoredApp::Win32(app) => Some(app.exe_path.as_path()),
        MonitoredApp::Uwp(_) => None,
    };
    cache.load_icon(*app.id(), source).unwrap_or_else(|e| {
        warn!("Failed to load the cached icon of {app}: {e}");
        None
    })
}

fn save(cache: &IconCache, id: Uuid, icon: &[u8]) {
    if let Err(e) = cache.save_icon(id, icon) {
        warn!("Icon of app {id} stays in memory only: {e}");
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::config::models::UwpApp;
    use crate::test_utils::{AppdataGuard, create_test_dir};

    #[test]
    fn released_icons_are_restored_from_the_disk_cache() {
        let dir = create_test_dir();
        let _guard = AppdataGuard::new(&dir);
        let icon = vec![7; 4096];
        let app = |icon_data| {
            MonitoredApp::Uwp(UwpApp {
                id: Uuid::new_v4(),
                display_name: "Calculator".to_string(),
                package_family_name: "Microsoft.WindowsCalculator_8wekyb3d8bbwe".to_string(),
                app_id: "App".to_string(),
                enabled: true,
                icon_data,
            })
        };
        let mut config = AppConfig {
            monitored_apps: vec![app(Some(icon.clone())), app(None)],
            ..Default::default()
        };
        save(
            &open_cache().unwrap(),
            *config.monitored_apps[0].id(),
            &icon,
        );

        config.monitored_apps[0].release_icon();
        assert_eq!(config.monitored_apps[0].icon_data(), None);

        restore_from_cache(&mut config);
        assert_eq!(config.monitored_apps[0].icon_data(), Some(&icon[..]));
        assert_eq!(config.monitored_apps[1].ensure_icon_loaded(), None);
    }
}
