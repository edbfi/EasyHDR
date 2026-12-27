//! The icons that are in use, together with their copies on disk.

use super::{Icon, IconCache, executable};
use crate::config::MonitoredApp;
use crate::error::Result;
use parking_lot::Mutex;
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::PathBuf;
use tracing::{debug, info, warn};
use uuid::Uuid;

/// Icons by the ID of their application
///
/// Icons are only needed while the window is visible, so they can be released and loaded again.
#[derive(Debug)]
pub struct IconStore {
    cache: IconCache,
    loaded: Mutex<HashMap<Uuid, Icon>>,
}

/// How much the loaded icons take
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconUsage {
    /// Number of icons
    pub count: usize,
    /// Size of their pixels
    pub bytes: usize,
}

impl IconStore {
    /// Create a store without loaded icons, which caches them in a directory.
    pub fn new(cache_directory: impl Into<PathBuf>) -> Self {
        Self {
            cache: IconCache::new(cache_directory),
            loaded: Mutex::default(),
        }
    }

    /// The icon of an application, if it is loaded
    pub fn get(&self, id: Uuid) -> Option<Icon> {
        self.loaded.lock().get(&id).cloned()
    }

    /// How much the loaded icons take
    pub fn usage(&self) -> IconUsage {
        let count = self.loaded.lock().len();
        IconUsage {
            count,
            bytes: count * Icon::BYTES,
        }
    }

    /// Keep the icon of a new application, or read it from its executable if there is none yet.
    pub fn add(&self, app: &MonitoredApp, icon: Option<Icon>) {
        if let Some(icon) = icon {
            self.keep(app.id(), icon);
        } else {
            self.extract(app);
        }
    }

    /// Forget the icon of an application.
    pub fn remove(&self, id: Uuid) {
        self.loaded.lock().remove(&id);
        if let Err(e) = self.cache.remove_icon(id) {
            warn!("Failed to remove the cached icon of app {id}: {e}");
        }
    }

    /// Free the memory of all icons.
    pub fn release(&self) {
        *self.loaded.lock() = HashMap::new();
    }

    /// Load the icons that are not loaded, from the disk if possible and else from the
    /// executables.
    ///
    /// The icons of Store apps are only on the disk. See [`Self::load_from_packages`].
    pub fn load(&self, apps: &[MonitoredApp]) {
        let missing = self.missing(apps);
        let restored: Vec<_> = missing
            .par_iter()
            .filter_map(|app| Some((app.id(), self.load_cached(app)?)))
            .collect();
        debug!("Restored {} icons from the disk cache", restored.len());
        self.loaded.lock().extend(restored);

        for app in self.missing(apps) {
            self.extract(app);
        }
    }

    /// Ask Windows for the icons of Store apps that are still missing.
    ///
    /// Takes hundreds of milliseconds, unless there are none.
    #[cfg(windows)]
    pub fn load_from_packages(&self, apps: &[MonitoredApp]) {
        let missing: Vec<_> = self
            .missing(apps)
            .into_iter()
            .filter_map(|app| match app {
                MonitoredApp::Uwp(app) => Some(app),
                MonitoredApp::Win32(_) => None,
            })
            .collect();
        if missing.is_empty() {
            return;
        }
        let packages = crate::uwp::enumerate_packages().unwrap_or_else(|e| {
            warn!("The icons of Store apps are missing: {e}");
            Vec::new()
        });
        for app in missing {
            let logo = packages
                .iter()
                .find(|package| package.package_family_name == app.package_family_name)
                .and_then(|package| package.logo_stream.as_ref());
            if let Some(logo) = logo {
                self.keep(app.id, crate::uwp::load_logo(logo));
            } else {
                debug!("No icon found for {}", app.display_name);
            }
        }
    }

    /// Replace the icons on the disk by new ones from the applications, without loading them.
    ///
    /// `store_icons` has those of Store apps, by package family name. Icons that cannot be read
    /// stay as they are.
    pub fn renew(&self, apps: &[MonitoredApp], store_icons: &HashMap<String, Icon>) -> Result<()> {
        let mut renewed = 0;
        for app in apps {
            let icon = match app {
                MonitoredApp::Win32(app) => executable::extract_icon(&app.exe_path),
                MonitoredApp::Uwp(app) => store_icons.get(&app.package_family_name).cloned(),
            };
            if let Some(icon) = icon {
                self.cache.save_icon(app.id(), &icon)?;
                renewed += 1;
            }
        }
        info!("Reloaded {renewed} of {} icons", apps.len());
        Ok(())
    }

    fn missing<'a>(&self, apps: &'a [MonitoredApp]) -> Vec<&'a MonitoredApp> {
        let loaded = self.loaded.lock();
        apps.iter()
            .filter(|app| !loaded.contains_key(&app.id()))
            .collect()
    }

    fn load_cached(&self, app: &MonitoredApp) -> Option<Icon> {
        // Packages have no executable to compare the age of the cached icon with
        let source = match app {
            MonitoredApp::Win32(app) => Some(app.exe_path.as_path()),
            MonitoredApp::Uwp(_) => None,
        };
        self.cache.load_icon(app.id(), source).unwrap_or_else(|e| {
            warn!("Failed to load the cached icon of {app}: {e}");
            None
        })
    }

    /// Read the icon of an application from its executable, if it has one.
    fn extract(&self, app: &MonitoredApp) {
        let MonitoredApp::Win32(app) = app else {
            return;
        };
        if let Some(icon) = executable::extract_icon(&app.exe_path) {
            self.keep(app.id, icon);
        } else {
            // Not on the disk, because the executable may be there again the next time
            self.loaded.lock().insert(app.id, Icon::placeholder());
        }
    }

    /// Keep an icon in memory and on the disk.
    fn keep(&self, id: Uuid, icon: Icon) {
        if let Err(e) = self.cache.save_icon(id, &icon) {
            warn!("Icon of app {id} stays in memory only: {e}");
        }
        self.loaded.lock().insert(id, icon);
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::config::{UwpApp, Win32App};
    use std::path::Path;

    fn icon(value: u8) -> Icon {
        Icon::from_rgba(&[value; Icon::BYTES]).unwrap()
    }

    fn store_app(name: &str) -> MonitoredApp {
        MonitoredApp::Uwp(UwpApp::new(name, format!("{name}_123"), "App"))
    }

    /// A program whose executable is out of reach
    fn unplugged(dir: &Path) -> MonitoredApp {
        MonitoredApp::Win32(Win32App {
            id: Uuid::new_v4(),
            display_name: "Unplugged".to_string(),
            exe_path: dir.join("missing.exe"),
            process_name: "missing".to_string(),
            enabled: true,
        })
    }

    /// Saved, it would seem newer than the executable, and stay for good.
    #[test]
    fn the_placeholder_is_not_saved() {
        let dir = tempfile::tempdir().unwrap();
        let store = IconStore::new(dir.path());
        let app = unplugged(dir.path());
        store.load(std::slice::from_ref(&app));

        assert_eq!(store.get(app.id()), Some(Icon::placeholder()));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn released_icons_are_loaded_from_the_disk() {
        let dir = tempfile::tempdir().unwrap();
        let store = IconStore::new(dir.path());
        let apps = [store_app("Photos"), store_app("Halo")];
        store.add(&apps[0], Some(icon(7)));
        store.add(&apps[1], None);
        let one = IconUsage {
            count: 1,
            bytes: 4096,
        };
        assert_eq!(store.usage(), one);

        store.release();
        assert_eq!(store.get(apps[0].id()), None);
        assert_eq!(store.usage(), IconUsage { count: 0, bytes: 0 });

        store.load(&apps);
        assert_eq!(store.get(apps[0].id()), Some(icon(7)));
        assert_eq!(store.get(apps[1].id()), None);
        // Another session
        let store = IconStore::new(dir.path());
        store.load(&apps);
        assert_eq!(store.usage(), one);
    }

    #[test]
    fn renewed_icons_replace_those_on_the_disk() {
        let dir = tempfile::tempdir().unwrap();
        let store = IconStore::new(dir.path());
        let apps = [
            store_app("Photos"),
            store_app("Halo"),
            unplugged(dir.path()),
        ];
        for app in &apps {
            store.add(app, Some(icon(1)));
        }

        let store_icons = HashMap::from([("Photos_123".to_string(), icon(2))]);
        store.renew(&apps, &store_icons).unwrap();
        store.release();
        store.load(&apps);
        let icons = apps.each_ref().map(|app| store.get(app.id()));
        assert_eq!(icons, [Some(icon(2)), Some(icon(1)), Some(icon(1))]);
    }
}
