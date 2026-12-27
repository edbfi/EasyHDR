//! Settings dialog, which applies every change at once

use super::{SharedController, not_saved, platform, read_config, reason, with_window};
use crate::{IconReload, MainWindow, PreferenceValues, Preferences, UpdateState, Updates};
use easyhdr::config::{ConfigManager, UserPreferences};
use easyhdr::error::Result;
use slint::ComponentHandle;
use tracing::{info, warn};

pub(super) fn connect(window: &MainWindow, controller: &SharedController) {
    let preferences = window.global::<Preferences>();

    let shared = controller.clone();
    preferences.on_opened(with_window(window, move |window| show(window, &shared)));

    let controller = controller.clone();
    preferences.on_apply(with_window(window, move |window| {
        apply(window, &controller);
    }));
}

/// Fill the dialog
fn show(window: &MainWindow, controller: &SharedController) {
    let preferences = window.global::<Preferences>();
    preferences.set_values(read_config(controller, |c| values(&c.preferences)));
    preferences.set_error("".into());
    if preferences.get_icon_reload() == IconReload::Done {
        preferences.set_icon_reload(IconReload::Idle);
    }
    // Neither is the answer to an earlier check worth repeating
    let updates = window.global::<Updates>();
    if matches!(
        updates.get_state(),
        UpdateState::UpToDate | UpdateState::Failed
    ) {
        updates.set_state(UpdateState::Idle);
    }
}

pub(super) fn show_error(window: &MainWindow, error: &str) {
    window.global::<Preferences>().set_error(error.into());
}

fn apply(window: &MainWindow, controller: &SharedController) {
    show_error(window, "");
    let preferences = window.global::<Preferences>();
    let mut values = preferences.get_values();

    let auto_start = read_config(controller, |config| config.preferences.auto_start);
    let changes_auto_start = values.auto_start != auto_start;
    if changes_auto_start && let Err(e) = platform::set_auto_start(values.auto_start) {
        warn!("Failed to change auto-start: {e}");
        show_error(window, &format!("Nothing was changed. {}", reason(&e)));
        values.auto_start = auto_start;
        preferences.set_values(values);
        return;
    }

    if let Err(e) = save(controller, &values) {
        warn!("Failed to save settings: {e}");
        // Windows would remember this one, unlike EasyHDR, so take it back
        if changes_auto_start && platform::set_auto_start(auto_start).is_ok() {
            values.auto_start = auto_start;
            store(&values, &mut controller.lock().config.write().preferences);
            preferences.set_values(values);
            show_error(window, &format!("Nothing was changed. {}", reason(&e)));
        } else {
            show_error(window, &not_saved(&e));
        }
    }
}

/// Change the preferences, which stay in effect until exit even if writing them to disk fails
fn save(controller: &SharedController, values: &PreferenceValues) -> Result<()> {
    let controller = controller.lock();
    store(values, &mut controller.config.write().preferences);

    let config = controller.config.read();
    info!("Saving settings: {:?}", config.preferences);
    ConfigManager::save(&config)
}

fn values(preferences: &UserPreferences) -> PreferenceValues {
    PreferenceValues {
        auto_start: preferences.auto_start,
        start_minimized_to_tray: preferences.start_minimized_to_tray,
        minimize_to_tray_on_minimize: preferences.minimize_to_tray_on_minimize,
        minimize_to_tray_on_close: preferences.minimize_to_tray_on_close,
        show_tray_notifications: preferences.show_tray_notifications,
        show_update_notifications: preferences.show_update_notifications,
        auto_open_release_page: preferences.auto_open_release_page,
    }
}

/// Edits the preferences in place, because they also hold what the dialog does not show
fn store(values: &PreferenceValues, preferences: &mut UserPreferences) {
    preferences.auto_start = values.auto_start;
    preferences.start_minimized_to_tray = values.start_minimized_to_tray;
    preferences.minimize_to_tray_on_minimize = values.minimize_to_tray_on_minimize;
    preferences.minimize_to_tray_on_close = values.minimize_to_tray_on_close;
    preferences.show_tray_notifications = values.show_tray_notifications;
    preferences.show_update_notifications = values.show_update_notifications;
    preferences.auto_open_release_page = values.auto_open_release_page;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storing_values_keeps_everything_that_the_dialog_does_not_show() {
        let mut preferences = UserPreferences {
            last_update_check_time: 42,
            cached_latest_version: "1.2.3".to_string(),
            monitoring_interval_ms: 700,
            ..UserPreferences::default()
        };
        let changed = PreferenceValues {
            auto_start: true,
            start_minimized_to_tray: true,
            minimize_to_tray_on_minimize: false,
            minimize_to_tray_on_close: true,
            show_tray_notifications: false,
            show_update_notifications: false,
            auto_open_release_page: true,
        };

        store(&changed, &mut preferences);

        assert_eq!(values(&preferences), changed);
        assert_eq!(preferences.last_update_check_time, 42);
        assert_eq!(preferences.cached_latest_version, "1.2.3");
        assert_eq!(preferences.monitoring_interval_ms, 700);
    }
}
