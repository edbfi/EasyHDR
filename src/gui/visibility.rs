//! Hiding the window in the tray and closing it

use super::{SharedController, icons, read_config, window_state};
use crate::MainWindow;
use slint::{CloseRequestResponse, ComponentHandle};
use tracing::{info, warn};

pub(super) fn connect(window: &MainWindow, controller: &SharedController) {
    let controller = controller.clone();
    let window_weak = window.as_weak();
    window.window().on_close_requested(move || {
        let window = window_weak.upgrade();
        if read_config(&controller, |c| c.preferences.minimize_to_tray_on_close) {
            if let Some(window) = window {
                minimize_to_tray(&window, &controller);
            }
            return CloseRequestResponse::KeepWindowShown;
        }

        if let Some(window) = window {
            window_state::save(&window, &controller);
        }
        // The monitor threads loop forever without a shutdown signal, so quitting the event loop
        // would not end the process promptly. The config is saved at this point.
        info!("Window closed, exiting");
        std::process::exit(0);
    });
}

/// Hide the window and free its icons, while monitoring continues in the background
pub(super) fn minimize_to_tray(window: &MainWindow, controller: &SharedController) {
    info!("Minimizing window to tray");
    if let Err(e) = window.hide() {
        warn!("Failed to hide window: {e}");
    }
    icons::release(controller);
}
