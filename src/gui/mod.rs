//! Slint-based user interface and system tray integration
//!
//! Each submodule owns one part of the window and registers its own callbacks;
//! [`GuiController`] wires them together and runs the event loop.

mod app_list;
mod displays;
mod gui_controller;
mod icons;
mod notice;
mod platform;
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

pub use gui_controller::GuiController;

use crate::MainWindow;
use easyhdr::config::AppConfig;
use easyhdr::controller::AppController;
use easyhdr::error::EasyHdrError;
use parking_lot::Mutex;
use slint::ComponentHandle;
use std::error::Error;
use std::sync::Arc;

type SharedController = Arc<Mutex<AppController>>;

/// Read from the config, holding the controller lock only while `read` runs
fn read_config<T>(controller: &SharedController, read: impl FnOnce(&AppConfig) -> T) -> T {
    let controller = controller.lock();
    let config = controller.config.read();
    read(&config)
}

/// Change the config, holding the controller lock only while `update` runs
fn update_config<T>(controller: &SharedController, update: impl FnOnce(&mut AppConfig) -> T) -> T {
    let controller = controller.lock();
    let mut config = controller.config.write();
    update(&mut config)
}

/// What went wrong, without the technical category that `error` starts with
fn reason(error: &EasyHdrError) -> String {
    error
        .source()
        .map_or_else(|| error.to_string(), ToString::to_string)
}

/// What to tell the user about a change that applies, but that is not on the disk
fn not_saved(error: &EasyHdrError) -> String {
    format!(
        "The change could not be saved, and is lost when EasyHDR exits: {}",
        reason(error)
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
