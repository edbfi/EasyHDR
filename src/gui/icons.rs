//! Application icons: conversion for Slint, memory use while hidden, and the disk cache settings

use super::{SharedController, platform, update_config, with_window};
use crate::MainWindow;
use easyhdr::config::ConfigManager;
use easyhdr::error::Result;
use easyhdr::utils::{CacheStats, IconCache, memory_profiler};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use tracing::{info, warn};

const ICON_SIZE: u32 = 32;
const ICON_BYTES: usize = (ICON_SIZE * ICON_SIZE * 4) as usize;

pub(super) fn connect(window: &MainWindow) {
    window.on_clear_icon_cache(with_window(window, clear_cache));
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
        // UWP icons can only come from the disk cache
        ConfigManager::restore_icons_from_cache(config);
        for app in &mut config.monitored_apps {
            app.ensure_icon_loaded();
        }
    });
    info!("Reloaded application icons");
    memory_profiler::get_profiler().log_stats();
}

/// Show the size of the disk cache on the settings page
pub(super) fn show_cache_stats(window: &MainWindow) {
    let (count, size) = match cache_stats() {
        Ok(stats) => (stats.count, stats.size_human_readable()),
        Err(e) => {
            warn!("Failed to get icon cache statistics: {e}");
            (0, "0 KB".to_string())
        }
    };
    window.set_cache_icon_count(i32::try_from(count).unwrap_or(i32::MAX));
    window.set_cache_size_text(size.into());
}

fn cache_stats() -> Result<CacheStats> {
    IconCache::new(IconCache::default_cache_dir())?.get_cache_stats()
}

fn clear_cache(window: &MainWindow) {
    let cleared =
        IconCache::new(IconCache::default_cache_dir()).and_then(|cache| cache.clear_cache());
    match cleared {
        Ok(()) => {
            info!("Icon cache cleared");
            show_cache_stats(window);
            platform::show_toast("Cache Cleared", "Icon cache has been cleared successfully");
        }
        Err(e) => {
            warn!("Failed to clear icon cache: {e}");
            platform::show_error(&format!("Failed to clear icon cache:\n\n{e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_icons_of_the_expected_size_are_shown() {
        let icon = to_image(Some(&[255; ICON_BYTES]), "app");
        assert_eq!((icon.size().width, icon.size().height), (32, 32));

        assert_eq!(to_image(Some(&[255; 16]), "app"), Image::default());
        assert_eq!(to_image(None, "app"), Image::default());
    }
}
