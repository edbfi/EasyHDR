use super::InstalledStoreApp;
use easyhdr::error::{EasyHdrError, Result};
use easyhdr::utils::{AutoStartManager, UpdateCheckResult, UpdateChecker};
use easyhdr::uwp::{self, UwpPackageInfo};
use std::path::PathBuf;
use tauri_winrt_notification::{Duration, Toast};
use tracing::{info, warn};

/// Let the user choose executables, returning none if they cancel
///
/// Never call this with the controller lock held: monitoring would stop until the user responds.
pub fn pick_executables() -> Vec<PathBuf> {
    rfd::FileDialog::new()
        .add_filter("Programs", &["exe"])
        .set_title("Add program")
        .pick_files()
        .unwrap_or_default()
}

/// Show a notification
pub fn show_toast(title: &str, message: &str) {
    toast(title, message, Duration::Short);
}

/// Show a notification that stays longer
pub fn show_long_toast(title: &str, message: &str) {
    toast(title, message, Duration::Long);
}

fn toast(title: &str, message: &str, duration: Duration) {
    info!("Showing notification: {message}");
    let shown = Toast::new(Toast::POWERSHELL_APP_ID)
        .title(title)
        .text1(message)
        .duration(duration)
        .show();
    if let Err(e) = shown {
        warn!("Failed to show notification: {e}");
    }
}

/// Open `url` in the default browser
pub fn open_url(url: &str) -> Result<()> {
    open::that(url).map_err(|e| EasyHdrError::ConfigError(Box::new(e)))
}

/// Store apps of the current user. Reading their icons takes a while.
pub fn installed_store_apps() -> Result<Vec<InstalledStoreApp>> {
    Ok(uwp::enumerate_packages()?
        .into_iter()
        .map(store_app)
        .collect())
}

fn store_app(package: UwpPackageInfo) -> InstalledStoreApp {
    InstalledStoreApp {
        icon: package
            .logo_stream
            .as_ref()
            .and_then(|logo| uwp::extract_icon_from_stream(logo).ok()),
        package_family_name: package.package_family_name,
        app_id: package.app_id,
        display_name: package.display_name,
        publisher: package.publisher_display_name,
    }
}

/// Start `EasyHDR` with Windows, or no longer
pub fn set_auto_start(enabled: bool) -> Result<()> {
    if enabled {
        AutoStartManager::enable()
    } else {
        AutoStartManager::disable()
    }
}

/// Ask GitHub for the latest release
pub fn check_for_updates(checker: &UpdateChecker) -> Result<UpdateCheckResult> {
    checker.check_for_updates()
}

/// End the process
pub fn exit() {
    std::process::exit(0);
}
