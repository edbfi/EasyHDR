//! Version display and update checks

use super::{SharedController, platform, read_config, update_config};
use crate::MainWindow;
use easyhdr::config::ConfigManager;
use easyhdr::utils::{UpdateCheckResult, UpdateChecker};
use semver::Version;
use slint::{ComponentHandle, Weak};
use std::thread;
use std::time::Duration;
use tracing::{info, warn};

const MIN_CHECK_INTERVAL_SECS: u64 = 60;
/// Lets the window finish loading before the automatic check
const STARTUP_CHECK_DELAY: Duration = Duration::from_secs(2);

pub(super) fn show_version(window: &MainWindow) {
    window.set_app_version(env!("CARGO_PKG_VERSION").into());
    window.set_build_id(env!("GIT_COMMIT_SHA").into());
}

pub(super) fn connect(window: &MainWindow, controller: &SharedController) {
    let controller = controller.clone();
    let window_weak = window.as_weak();
    window.on_check_for_updates(move || check(&window_weak, &controller));
}

pub(super) fn check_after_startup(window: &MainWindow, controller: &SharedController) {
    let controller = controller.clone();
    let window = window.as_weak();
    thread::spawn(move || {
        thread::sleep(STARTUP_CHECK_DELAY);
        check(&window, &controller);
    });
}

/// Check for updates in the background, unless the last check was too recent
fn check(window: &Weak<MainWindow>, controller: &SharedController) {
    let version = Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo versions are semver");
    let checker = UpdateChecker::new("edbfi", "EasyHDR", version, MIN_CHECK_INTERVAL_SECS);

    if !checker.should_check(read_config(controller, |c| {
        c.preferences.last_update_check_time
    })) {
        info!("Update check rate limited");
        platform::show_toast(
            "Update Check",
            &format!(
                "Please wait at least {MIN_CHECK_INTERVAL_SECS} seconds between update checks"
            ),
        );
        return;
    }

    show_checking(window, true);
    let window = window.clone();
    let controller = controller.clone();
    thread::spawn(move || {
        let result = checker
            .check_for_updates()
            .inspect_err(|e| warn!("Update check failed: {e}"))
            .ok();
        record_check(&controller, result.as_ref());
        show_checking(&window, false);
        if let Some(result) = result {
            report(&controller, &result);
        }
    });
}

/// Set the indicator through the event loop: `Weak::upgrade` returns `None` off the GUI thread
fn show_checking(window: &Weak<MainWindow>, checking: bool) {
    if let Err(e) =
        window.upgrade_in_event_loop(move |window| window.set_checking_for_updates(checking))
    {
        warn!("Failed to update the update check indicator: {e}");
    }
}

/// Remember the check across restarts, failed or not, so that rate limiting works
fn record_check(controller: &SharedController, result: Option<&UpdateCheckResult>) {
    update_config(controller, |config| {
        config.preferences.last_update_check_time = UpdateChecker::current_timestamp();
        if let Some(result) = result {
            config.preferences.cached_latest_version = result.latest_version.to_string();
        }
        if let Err(e) = ConfigManager::save(config) {
            warn!("Failed to save update check metadata: {e}");
        }
    });
}

fn report(controller: &SharedController, result: &UpdateCheckResult) {
    let (show_notifications, open_release_page) = read_config(controller, |config| {
        (
            config.preferences.show_update_notifications,
            config.preferences.auto_open_release_page,
        )
    });
    if !show_notifications {
        info!("Update notification suppressed (user preference)");
        return;
    }
    if !result.update_available {
        platform::show_toast("Update Check", "You are running the latest version!");
        return;
    }

    let shown = platform::show_long_toast(
        "EasyHDR Update Available",
        &format!(
            "A new version is available!\n\nCurrent: {}\nLatest: {}\n\nClick to view releases",
            result.current_version, result.latest_version
        ),
    );
    if shown && open_release_page {
        // Give the user a moment to see the notification before the browser covers it
        thread::sleep(Duration::from_secs(1));
        platform::open_url(&result.releases_url);
    }
}
