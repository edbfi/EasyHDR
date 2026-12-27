//! Everything the GUI needs from the operating system
//!
//! The application only runs on Windows; other platforms get stubs so that it can be type-checked
//! there. Tests get a platform that only records what it is asked to do.

#[cfg(windows)]
#[cfg_attr(test, expect(dead_code, reason = "tests use the fake platform"))]
mod native_window;
#[cfg(windows)]
#[cfg_attr(test, expect(dead_code, reason = "tests use the fake platform"))]
mod tray;
#[cfg(windows)]
#[cfg_attr(test, expect(dead_code, reason = "tests use the fake platform"))]
mod windows;
#[cfg(all(windows, not(test)))]
pub use {
    native_window::{bring_to_front, style_title_bar},
    tray::TrayIcon,
    windows::*,
};

#[cfg(not(windows))]
#[cfg_attr(test, expect(dead_code, reason = "tests use the fake platform"))]
mod unsupported;
#[cfg(not(any(windows, test)))]
pub use unsupported::*;

#[cfg(test)]
mod fake;
#[cfg(test)]
pub use fake::*;

use easyhdr::icons::Icon;

/// Store app found on this computer, in a form that can move between threads
pub struct InstalledStoreApp {
    pub package_family_name: String,
    pub app_id: String,
    pub display_name: String,
    pub publisher: String,
    pub icon: Option<Icon>,
}
