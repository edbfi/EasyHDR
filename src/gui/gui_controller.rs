//! Creates the main window and runs its event loop

use super::platform::TrayIcon;
use super::visibility::Visibility;
use super::window_state::Geometry;
use super::{
    SharedController, app_list, icons, notice, read_config, settings, state_sync, store_app_picker,
    updates,
};
use crate::MainWindow;
use easyhdr::controller::AppState;
use easyhdr::error::{EasyHdrError, Result};
use slint::PlatformError;
use std::rc::Rc;
use std::sync::mpsc;
use tracing::{error, info};

/// Bridge between the Slint window, the tray icon and the application controller
pub struct GuiController {
    /// Everything else only holds weak references to the window
    _window: MainWindow,
    controller: SharedController,
    visibility: Rc<Visibility>,
    geometry: Geometry,
}

impl GuiController {
    /// Create the main window and the tray icon, without showing the window yet
    pub fn new(
        controller: SharedController,
        state_receiver: mpsc::Receiver<AppState>,
    ) -> Result<Self> {
        let window = MainWindow::new().map_err(platform_error)?;

        let geometry = Geometry::restore(&window, &controller);
        let visibility = connect(&window, &controller, &geometry);

        let tray_icon = TrayIcon::new(&window)?;
        let states = state_sync::announce(&window, state_receiver);
        state_sync::connect(&window, &controller, tray_icon, states);
        updates::check_after_startup(&window, &controller);

        info!("GUI controller created");
        Ok(Self {
            _window: window,
            controller,
            visibility,
            geometry,
        })
    }

    /// Run the event loop until the application quits
    pub fn run(self) -> Result<()> {
        if read_config(&self.controller, |c| c.preferences.start_minimized_to_tray) {
            info!("Starting minimized to tray");
        } else {
            self.visibility
                .show()
                .inspect_err(|e| error!("Failed to show main window: {e}"))
                .map_err(platform_error)?;
        }

        // Unlike `run()`, this keeps going while the window is hidden in the tray
        slint::run_event_loop_until_quit()
            .inspect_err(|e| error!("Failed to run GUI event loop: {e}"))
            .map_err(platform_error)?;

        // `Visibility` does this too when the user exits; this covers every other way out of the loop
        self.geometry.save(&self.controller);
        self.controller.lock().finish();
        Ok(())
    }
}

/// Handle everything the user can do in the window
pub(super) fn connect(
    window: &MainWindow,
    controller: &SharedController,
    geometry: &Geometry,
) -> Rc<Visibility> {
    app_list::connect(window, controller);
    notice::connect(window);
    store_app_picker::connect(window, controller);
    settings::connect(window, controller);
    updates::connect(window, controller);
    icons::connect(window, controller);
    Visibility::connect(window, controller, geometry)
}

fn platform_error(error: PlatformError) -> EasyHdrError {
    EasyHdrError::ConfigError(Box::new(error))
}
