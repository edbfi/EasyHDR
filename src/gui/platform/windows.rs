pub use crate::gui::tray::TrayIcon;

use crate::UwpPackageListItem;
use crate::gui::icons;
use easyhdr::error::Result;
use easyhdr::uwp::{self, UwpPackageInfo};
use std::path::PathBuf;
use tauri_winrt_notification::{Duration, Toast};
use tracing::{info, warn};

/// Show a modal error dialog
///
/// Never call this with the controller lock held: monitoring would stop until the user responds.
pub fn show_error(message: &str) {
    info!("Showing error dialog: {message}");
    rfd::MessageDialog::new()
        .set_title("EasyHDR - Error")
        .set_description(message)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

/// Let the user choose executables, returning none if they cancel
pub fn pick_executables() -> Vec<PathBuf> {
    rfd::FileDialog::new()
        .add_filter("Executable Files", &["exe"])
        .set_title("Select Application(s)")
        .pick_files()
        .unwrap_or_default()
}

/// Show a notification
pub fn show_toast(title: &str, message: &str) {
    toast(title, message, Duration::Short);
}

/// Show a notification that stays longer, and return whether that worked
pub fn show_long_toast(title: &str, message: &str) -> bool {
    toast(title, message, Duration::Long)
}

fn toast(title: &str, message: &str, duration: Duration) -> bool {
    info!("Showing notification: {message}");
    Toast::new(Toast::POWERSHELL_APP_ID)
        .title(title)
        .text1(message)
        .duration(duration)
        .show()
        .inspect_err(|e| warn!("Failed to show notification: {e}"))
        .is_ok()
}

/// Open `url` in the default browser
pub fn open_url(url: &str) {
    if let Err(e) = open::that(url) {
        warn!("Failed to open {url}: {e}");
    }
}

/// UWP packages of the current user, with their icons
pub fn installed_uwp_packages() -> Result<Vec<UwpPackageListItem>> {
    Ok(uwp::enumerate_packages()?
        .into_iter()
        .map(package_item)
        .collect())
}

fn package_item(package: UwpPackageInfo) -> UwpPackageListItem {
    let icon = package
        .logo_stream
        .as_ref()
        .and_then(|logo| uwp::extract_icon_from_stream(logo).ok());
    UwpPackageListItem {
        icon: icons::to_image(icon.as_deref(), &package.display_name),
        display_name: package.display_name.into(),
        publisher: package.publisher_display_name.into(),
        package_family_name: package.package_family_name.into(),
        app_id: package.app_id.into(),
        selected: false,
    }
}
