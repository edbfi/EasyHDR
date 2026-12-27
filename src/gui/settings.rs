//! Settings dialog

use super::{SharedController, platform, read_config};
use crate::MainWindow;
use easyhdr::config::{ConfigManager, UserPreferences};
use easyhdr::error::Result;
use easyhdr::utils::AutoStartManager;
use tracing::{info, warn};

/// Fill the dialog with the saved preferences
pub(super) fn show(window: &MainWindow, controller: &SharedController) {
    let prefs = read_config(controller, |config| config.preferences.clone());
    window.set_settings_auto_start(prefs.auto_start);
    window.set_settings_monitoring_interval_ms(
        i32::try_from(prefs.monitoring_interval_ms).unwrap_or(i32::MAX),
    );
    window.set_settings_show_tray_notifications(prefs.show_tray_notifications);
    window.set_settings_show_update_notifications(prefs.show_update_notifications);
    window.set_settings_auto_open_release_page(prefs.auto_open_release_page);
    window.set_settings_minimize_to_tray_on_minimize(prefs.minimize_to_tray_on_minimize);
    window.set_settings_minimize_to_tray_on_close(prefs.minimize_to_tray_on_close);
    window.set_settings_start_minimized_to_tray(prefs.start_minimized_to_tray);
}

pub(super) fn connect(window: &MainWindow, controller: &SharedController) {
    let controller = controller.clone();
    window.on_save_settings(
        move |auto_start,
              monitoring_interval_ms,
              show_tray_notifications,
              show_update_notifications,
              auto_open_release_page,
              minimize_to_tray_on_minimize,
              minimize_to_tray_on_close,
              start_minimized_to_tray| {
            // Edits the preferences in place, because they also hold the update check metadata
            let saved = save(&controller, |prefs| {
                prefs.auto_start = auto_start;
                prefs.monitoring_interval_ms =
                    u64::try_from(monitoring_interval_ms).unwrap_or_default();
                prefs.show_tray_notifications = show_tray_notifications;
                prefs.show_update_notifications = show_update_notifications;
                prefs.auto_open_release_page = auto_open_release_page;
                prefs.minimize_to_tray_on_minimize = minimize_to_tray_on_minimize;
                prefs.minimize_to_tray_on_close = minimize_to_tray_on_close;
                prefs.start_minimized_to_tray = start_minimized_to_tray;
            });
            match saved {
                Ok(()) => apply_auto_start(auto_start),
                Err(e) => platform::report_error(&e),
            }
        },
    );
}

/// Change the preferences, which stay in effect until exit even if writing them to disk fails
fn save(controller: &SharedController, edit: impl FnOnce(&mut UserPreferences)) -> Result<()> {
    let controller = controller.lock();
    edit(&mut controller.config.write().preferences);
    controller.apply_monitoring_interval();

    let config = controller.config.read();
    info!("Saving settings: {:?}", config.preferences);
    ConfigManager::save(&config)
}

fn apply_auto_start(enabled: bool) {
    let (action, result) = if enabled {
        ("enable", AutoStartManager::enable())
    } else {
        ("disable", AutoStartManager::disable())
    };
    if let Err(e) = result {
        warn!("Failed to {action} auto-start: {e}");
        platform::show_error(&format!(
            "Settings saved, but failed to {action} auto-start:\n\n{e}"
        ));
    }
}
