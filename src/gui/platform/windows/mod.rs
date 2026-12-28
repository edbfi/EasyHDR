//! The parts of Windows that the GUI uses

mod app_identity;
mod native_window;
mod toast;
mod tray;

pub use native_window::{bring_to_front, style_title_bar};
pub use toast::Notifier;
pub use tray::TrayIcon;

use super::InstalledStoreApp;
use easyhdr::autostart;
use easyhdr::uwp::{self, UwpPackageInfo};
use std::io;
use std::path::PathBuf;
use tracing::{debug, warn};

/// Let the user choose executables, returning none if they cancel
pub fn pick_executables() -> Vec<PathBuf> {
    rfd::FileDialog::new()
        .add_filter("Programs", &["exe"])
        .set_title("Add program")
        .pick_files()
        .unwrap_or_default()
}

/// Open `url` in the default browser
pub fn open_url(url: &str) -> io::Result<()> {
    open::that(url)
}

/// Store apps of the current user. Reading their icons takes a while.
pub fn installed_store_apps() -> anyhow::Result<Vec<InstalledStoreApp>> {
    Ok(uwp::enumerate_packages()?
        .into_iter()
        .map(store_app)
        .collect())
}

fn store_app(package: UwpPackageInfo) -> InstalledStoreApp {
    InstalledStoreApp {
        icon: package.load_logo(),
        package_family_name: package.package_family_name,
        app_id: package.app_id,
        display_name: package.display_name,
        publisher: package.publisher_display_name,
    }
}

/// Start `EasyHDR` with Windows, or no longer
pub fn set_auto_start(enabled: bool) -> io::Result<()> {
    if enabled {
        autostart::enable()
    } else {
        autostart::disable()
    }
}

/// Let Windows give the RAM of the application to others until it is used again. Frees nothing.
pub fn trim_working_set() {
    match win32::trim_working_set() {
        Ok(()) => debug!("Trimmed the working set"),
        Err(e) => debug!("Failed to trim the working set: {e}"),
    }
}

/// Let `main` go on
pub fn quit_event_loop() {
    if let Err(e) = slint::quit_event_loop() {
        warn!("Failed to end the event loop: {e}");
    }
}

/// End the process
pub fn exit() {
    std::process::exit(0);
}
