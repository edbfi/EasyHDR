//! Everything the GUI needs from the operating system
//!
//! The application only runs on Windows; other platforms get stubs so that it can be type-checked
//! there. Tests get a platform that only records what it is asked to do.

#[cfg(windows)]
#[cfg_attr(test, expect(dead_code, reason = "tests use the fake platform"))]
mod app_identity;
#[cfg(windows)]
#[cfg_attr(test, expect(dead_code, reason = "tests use the fake platform"))]
mod native_window;
#[cfg(windows)]
#[cfg_attr(test, expect(dead_code, reason = "tests use the fake platform"))]
mod toast;
#[cfg(windows)]
#[cfg_attr(test, expect(dead_code, reason = "tests use the fake platform"))]
mod tray;
#[cfg(windows)]
#[cfg_attr(test, expect(dead_code, reason = "tests use the fake platform"))]
mod windows;

#[cfg(not(windows))]
#[cfg_attr(test, expect(dead_code, reason = "tests use the fake platform"))]
mod unsupported;

cfg_select! {
    test => {
        mod fake;
        pub use fake::*;
    }
    windows => {
        pub use native_window::{bring_to_front, style_title_bar};
        pub use toast::Notifier;
        pub use tray::TrayIcon;
        pub use windows::*;
    }
    _ => {
        pub use unsupported::*;
    }
}

use easyhdr::icons::Icon;

/// Store app found on this computer, in a form that can move between threads
pub struct InstalledStoreApp {
    pub package_family_name: String,
    pub app_id: String,
    pub display_name: String,
    pub publisher: String,
    pub icon: Option<Icon>,
}
