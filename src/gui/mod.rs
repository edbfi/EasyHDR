//! Slint-based user interface and system tray integration
//!
//! Each submodule owns one part of the window and registers its own callbacks;
//! [`GuiController`] wires them together and runs the event loop.

mod app_list;
mod displays;
mod exit;
mod gui_controller;
mod icons;
mod inbox;
mod notice;
mod notifications;
mod platform;
mod quiet;
mod settings;
mod state_sync;
mod status;
mod store_app_picker;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
mod updates;
mod visibility;
mod window_state;

pub use exit::Ending;
pub use gui_controller::GuiController;

use crate::MainWindow;
use easyhdr::error::EasyHdrError;
use easyhdr::library::AppLibrary;
use slint::ComponentHandle;
use std::sync::Arc;

type SharedLibrary = Arc<AppLibrary>;

/// What to tell the user about a change that applies, but that is not on the disk
fn not_saved(error: &EasyHdrError) -> String {
    format!(
        "The change could not be saved, and is lost when EasyHDR exits: {}",
        error.reason()
    )
}

/// Turn `action` into a window callback without the window keeping itself alive
fn with_window<F: Fn(&MainWindow) + 'static>(
    window: &MainWindow,
    action: F,
) -> impl Fn() + 'static + use<F> {
    let window = window.as_weak();
    move || {
        if let Some(window) = window.upgrade() {
            action(&window);
        }
    }
}
