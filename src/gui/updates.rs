//! Version display and update checks

use super::{
    SharedController, platform, read_config, reason, settings, update_config, with_window,
};
use crate::{MainWindow, UpdateState, Updates};
use easyhdr::config::ConfigManager;
use easyhdr::error::Result;
use easyhdr::utils::{UpdateCheckResult, UpdateChecker};
use semver::Version;
use slint::{ComponentHandle, Timer};
use std::thread;
use std::time::Duration;
use tracing::{info, warn};

const RELEASES_URL: &str = "https://github.com/edbfi/EasyHDR/releases";
/// Between automatic checks, for users who restart the app often
const MIN_CHECK_INTERVAL_SECS: u64 = 60;
/// Lets the window finish loading before the automatic check
const STARTUP_CHECK_DELAY: Duration = Duration::from_secs(2);
/// Gives the user a moment to see the notification before the browser covers it
const BROWSER_DELAY: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trigger {
    /// Says nothing unless there is an update
    Startup,
    Button,
}

pub(super) fn connect(window: &MainWindow, controller: &SharedController) {
    let updates = window.global::<Updates>();
    updates.set_version(env!("CARGO_PKG_VERSION").into());
    updates.set_build_id(env!("GIT_COMMIT_SHA").into());

    let controller = controller.clone();
    updates.on_check(with_window(window, move |window| {
        settings::show_error(window, "");
        window.global::<Updates>().set_state(UpdateState::Checking);
        check_in_background(window, &controller, Trigger::Button, Duration::ZERO);
    }));
    updates.on_open_download_page(with_window(window, |window| {
        settings::show_error(window, "");
        if let Err(e) = platform::open_url(RELEASES_URL) {
            warn!("Failed to open the download page: {e}");
            settings::show_error(
                window,
                &format!("{RELEASES_URL} could not be opened: {}", reason(&e)),
            );
        }
    }));
}

/// Check for updates soon, unless the last check was moments ago
pub(super) fn check_after_startup(window: &MainWindow, controller: &SharedController) {
    let last_check = read_config(controller, |c| c.preferences.last_update_check_time);
    if checker().should_check(last_check) {
        check_in_background(window, controller, Trigger::Startup, STARTUP_CHECK_DELAY);
    } else {
        info!("Skipping the automatic update check, the last one was moments ago");
    }
}

fn checker() -> UpdateChecker {
    let version = Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo versions are semver");
    UpdateChecker::new("edbfi", "EasyHDR", version, MIN_CHECK_INTERVAL_SECS)
}

fn check_in_background(
    window: &MainWindow,
    controller: &SharedController,
    trigger: Trigger,
    delay: Duration,
) {
    let window = window.as_weak();
    let controller = controller.clone();
    thread::spawn(move || {
        thread::sleep(delay);
        let result = platform::check_for_updates(&checker());
        // `Weak::upgrade` returns `None` off the GUI thread
        let reported = window
            .upgrade_in_event_loop(move |window| report(&window, &controller, trigger, result));
        if let Err(e) = reported {
            warn!("Failed to report the update check: {e}");
        }
    });
}

fn report(
    window: &MainWindow,
    controller: &SharedController,
    trigger: Trigger,
    result: Result<UpdateCheckResult>,
) {
    let result = result
        .inspect_err(|e| warn!("Update check failed: {e}"))
        .ok();
    record_check(controller, result.as_ref());

    let updates = window.global::<Updates>();
    let update = result.as_ref().filter(|result| result.update_available);
    if let Some(update) = update {
        updates.set_latest_version(update.latest_version.to_string().into());
        updates.set_state(UpdateState::Available);
        notify(controller, trigger, update);
    } else if trigger == Trigger::Button {
        updates.set_state(if result.is_some() {
            UpdateState::UpToDate
        } else {
            UpdateState::Failed
        });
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

fn notify(controller: &SharedController, trigger: Trigger, update: &UpdateCheckResult) {
    let (show_notifications, open_download_page) = read_config(controller, |config| {
        (
            config.preferences.show_update_notifications,
            config.preferences.auto_open_release_page,
        )
    });
    if !show_notifications {
        info!("Update notification suppressed (user preference)");
        return;
    }
    // After a click on the button, the window shows the update
    if trigger == Trigger::Startup {
        platform::show_long_toast(
            &format!("EasyHDR {} is available", update.latest_version),
            &format!(
                "You have version {}. The download page is linked in the EasyHDR settings.",
                update.current_version
            ),
        );
    }
    if open_download_page {
        Timer::single_shot(BROWSER_DELAY, || {
            if let Err(e) = platform::open_url(RELEASES_URL) {
                warn!("Failed to open the download page: {e}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::test_support::{TestApp, elapse};
    use easyhdr::error::EasyHdrError;

    fn found(latest: &str) -> UpdateCheckResult {
        let current_version = Version::new(0, 1, 0);
        let latest_version = Version::parse(latest).unwrap();
        UpdateCheckResult {
            update_available: latest_version > current_version,
            current_version,
            latest_version,
            releases_url: RELEASES_URL.to_string(),
        }
    }

    fn failed() -> Result<UpdateCheckResult> {
        Err(EasyHdrError::ConfigError("offline".into()))
    }

    #[test]
    fn the_automatic_check_is_silent_unless_there_is_an_update() {
        let test = TestApp::new(vec![]);
        for result in [Ok(found("0.1.0")), failed()] {
            report(&test.window, &test.controller, Trigger::Startup, result);
            assert_eq!(test.global::<Updates>().get_state(), UpdateState::Idle);
        }
        assert_eq!(platform::toasts(), [""; 0]);

        report(
            &test.window,
            &test.controller,
            Trigger::Startup,
            Ok(found("0.2.0")),
        );
        assert_eq!(test.global::<Updates>().get_state(), UpdateState::Available);
        assert_eq!(platform::toasts(), ["EasyHDR 0.2.0 is available"]);
    }

    #[test]
    fn a_check_by_button_answers_in_the_window() {
        let test = TestApp::new(vec![]);
        for (result, state) in [
            (Ok(found("0.1.0")), UpdateState::UpToDate),
            (failed(), UpdateState::Failed),
            (Ok(found("0.2.0")), UpdateState::Available),
        ] {
            report(&test.window, &test.controller, Trigger::Button, result);
            assert_eq!(test.global::<Updates>().get_state(), state);
        }
        assert_eq!(platform::toasts(), [""; 0]);
    }

    #[test]
    fn the_download_page_opens_by_itself_only_if_wanted() {
        let test = TestApp::new(vec![]);
        for (notifications, open_page, opened) in
            [(true, false, 0), (false, true, 0), (true, true, 1)]
        {
            update_config(&test.controller, |config| {
                config.preferences.show_update_notifications = notifications;
                config.preferences.auto_open_release_page = open_page;
            });
            report(
                &test.window,
                &test.controller,
                Trigger::Startup,
                Ok(found("0.2.0")),
            );
            elapse(BROWSER_DELAY);
            assert_eq!(platform::opened_urls().len(), opened);
        }
    }
}
