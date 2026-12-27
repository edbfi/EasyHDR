//! Slint-based user interface and system tray integration
//!
//! Each submodule owns one part of the window and registers its own callbacks;
//! [`GuiController`] wires them together and runs the event loop.

mod app_list;
mod gui_controller;
mod icons;
mod platform;
mod settings;
mod state_sync;
#[cfg(windows)]
mod tray;
mod updates;
mod uwp_picker;
mod visibility;
mod window_state;

pub use gui_controller::GuiController;

use crate::MainWindow;
use easyhdr::config::AppConfig;
use easyhdr::controller::AppController;
use parking_lot::Mutex;
use slint::ComponentHandle;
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
