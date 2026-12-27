//! Application icons: conversion for Slint, memory use while hidden, and reloading

use super::{
    SharedController, app_list, platform, read_config, settings, update_config, with_window,
};
use crate::{IconReload, MainWindow, Preferences};
use easyhdr::config::{ConfigManager, MonitoredApp};
use easyhdr::error::Result;
use easyhdr::utils::{IconCache, extract_icon_from_exe, memory_profiler};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, Weak};
use std::collections::HashMap;
use std::path::Path;
use std::thread;
use tracing::{info, warn};

const ICON_SIZE: u32 = 32;
const ICON_BYTES: usize = (ICON_SIZE * ICON_SIZE * 4) as usize;

pub(super) fn connect(window: &MainWindow, controller: &SharedController) {
    let controller = controller.clone();
    window
        .global::<Preferences>()
        .on_reload_icons(with_window(window, move |window| {
            read_again(window, &controller);
        }));
}

/// Convert 32x32 RGBA icon data, giving an empty image if there is none or its size is wrong
pub(super) fn to_image(rgba: Option<&[u8]>, app_name: &str) -> Image {
    match rgba {
        Some(rgba) if rgba.len() == ICON_BYTES => Image::from_rgba8(
            SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba, ICON_SIZE, ICON_SIZE),
        ),
        Some(rgba) => {
            warn!(
                "Icon data for {app_name} has unexpected size: {} bytes (expected {ICON_BYTES})",
                rgba.len()
            );
            Image::default()
        }
        None => Image::default(),
    }
}

/// The inverse of [`to_image`]
pub(super) fn to_rgba(image: &Image) -> Option<Vec<u8>> {
    let rgba = image.to_rgba8()?.as_bytes().to_vec();
    (rgba.len() == ICON_BYTES).then_some(rgba)
}

/// Write the icon of `app` to the disk cache, the only place to restore icons of Store apps from
pub(super) fn save(app: &MonitoredApp) {
    let Some(icon) = app.icon_data() else { return };
    let saved = IconCache::new(IconCache::default_cache_dir())
        .and_then(|cache| cache.save_icon(*app.id(), icon));
    if let Err(e) = saved {
        warn!("Icon of {app} stays in memory only: {e}");
    }
}

/// Free the icons while the window is hidden
pub(super) fn release(controller: &SharedController) {
    update_config(controller, |config| {
        for app in &mut config.monitored_apps {
            app.release_icon();
        }
    });
    info!("Released application icons");
    memory_profiler::get_profiler().log_stats();
}

/// Load the icons freed by [`release`]
pub(super) fn reload(controller: &SharedController) {
    update_config(controller, |config| {
        // Icons of Store apps can only come from the disk cache
        ConfigManager::restore_icons_from_cache(config);
        for app in &mut config.monitored_apps {
            app.ensure_icon_loaded();
        }
    });
    info!("Reloaded application icons");
    memory_profiler::get_profiler().log_stats();
}

/// Replace the saved icons with new ones from the applications, in the background
fn read_again(window: &MainWindow, controller: &SharedController) {
    settings::show_error(window, "");
    window
        .global::<Preferences>()
        .set_icon_reload(IconReload::Running);

    let apps = read_config(controller, |config| config.monitored_apps.clone());
    let cache_dir = IconCache::default_cache_dir();
    let window = window.as_weak();
    let controller = controller.clone();
    thread::spawn(move || {
        let result = replace_saved(&apps, &cache_dir);
        show_when_read(&window, controller, result);
    });
}

fn show_when_read(window: &Weak<MainWindow>, controller: SharedController, result: Result<()>) {
    // `Weak::upgrade` returns `None` off the GUI thread
    let shown = window.upgrade_in_event_loop(move |window| {
        show_read(&window, &controller, result);
    });
    if let Err(e) = shown {
        warn!("Failed to show the reloaded icons: {e}");
    }
}

fn show_read(window: &MainWindow, controller: &SharedController, result: Result<()>) {
    // Even after a failure, some icons may be new. With the window hidden in the meantime, the
    // icons are loaded once it returns.
    if window.window().is_visible() {
        release(controller);
        reload(controller);
        app_list::refresh_icons(window, controller);
    }
    let state = match result {
        Ok(()) => IconReload::Done,
        Err(e) => {
            warn!("Failed to reload icons: {e}");
            IconReload::Failed
        }
    };
    window.global::<Preferences>().set_icon_reload(state);
}

/// Icons that cannot be read stay as they are, and so do those of apps added in the meantime.
fn replace_saved(apps: &[MonitoredApp], cache_dir: &Path) -> Result<()> {
    let cache = IconCache::new(cache_dir)?;
    // Enumerating takes hundreds of milliseconds, so only do it if needed
    let has_store_apps = apps.iter().any(|app| matches!(app, MonitoredApp::Uwp(_)));
    let store_apps = if has_store_apps {
        platform::installed_store_apps()
    } else {
        Ok(Vec::new())
    };
    let (store_apps, result) = match store_apps {
        Ok(apps) => (apps, Ok(())),
        // The icons of the other apps can still be replaced
        Err(e) => (Vec::new(), Err(e)),
    };
    let mut store_icons: HashMap<_, _> = store_apps
        .into_iter()
        .filter_map(|app| Some((app.package_family_name, app.icon?)))
        .collect();

    let mut replaced = 0;
    for app in apps {
        let icon = match app {
            // Its drive may be unplugged
            MonitoredApp::Win32(app) if !app.exe_path.exists() => None,
            MonitoredApp::Win32(app) => extract_icon_from_exe(&app.exe_path),
            MonitoredApp::Uwp(app) => store_icons.remove(&app.package_family_name),
        };
        if let Some(icon) = icon {
            cache.save_icon(*app.id(), &icon)?;
            replaced += 1;
        }
    }
    info!("Reloaded {replaced} of {} icons", apps.len());
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::test_support::{TestApp, store_app_with_icon};

    #[test]
    fn only_icons_of_the_expected_size_are_shown() {
        let icon = to_image(Some(&[255; ICON_BYTES]), "app");
        assert_eq!((icon.size().width, icon.size().height), (32, 32));
        assert_eq!(to_rgba(&icon), Some(vec![255; ICON_BYTES]));

        assert_eq!(to_image(Some(&[255; 16]), "app"), Image::default());
        assert_eq!(to_image(None, "app"), Image::default());
        assert_eq!(to_rgba(&Image::default()), None);
    }

    #[test]
    fn reloading_replaces_the_saved_icons() {
        let app = store_app_with_icon("Photos", 1);
        platform::install_store_apps(vec![("Photos", Some(vec![2; ICON_BYTES]))]);
        let test = TestApp::new(vec![app.clone()]);
        test.window.show().unwrap();
        save(&app);

        show_read(
            &test.window,
            &test.controller,
            replace_saved(&[app], &IconCache::default_cache_dir()),
        );

        let preferences = test.window.global::<Preferences>();
        assert_eq!(preferences.get_icon_reload(), IconReload::Done);
        let icon = read_config(&test.controller, |config| {
            config.monitored_apps[0].icon_data().map(<[u8]>::to_vec)
        });
        assert_eq!(icon, Some(vec![2; ICON_BYTES]));
    }
}
