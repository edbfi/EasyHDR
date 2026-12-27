//! Creates the main window and runs its event loop

use super::platform::TrayIcon;
use super::visibility::Visibility;
use super::window_state::Geometry;
use super::{
    SharedLibrary, app_list, icons, notice, settings, state_sync, store_app_picker, updates,
};
use crate::MainWindow;
use easyhdr::controller::{AppState, ControllerHandle};
use easyhdr::error::{EasyHdrError, Result};
use slint::PlatformError;
use std::rc::Rc;
use tracing::{error, info};

/// The Slint window and the tray icon, connected to the rest of the application
pub struct GuiController {
    /// Everything else only holds weak references to the window
    _window: MainWindow,
    library: SharedLibrary,
    controller: ControllerHandle,
    visibility: Rc<Visibility>,
    geometry: Geometry,
}

impl GuiController {
    /// Create the main window and the tray icon, without showing the window yet
    ///
    /// Also returns what to pass every new state to, from any thread.
    pub fn new(
        library: SharedLibrary,
        controller: ControllerHandle,
    ) -> Result<(Self, impl Fn(AppState) + Send + 'static)> {
        let window = MainWindow::new().map_err(platform_error)?;

        let geometry = Geometry::restore(&window, &library);
        let visibility = connect(&window, &library, controller.clone(), &geometry);

        let tray_icon = TrayIcon::new(&window)?;
        let (send_state, states) = state_sync::channel(&window);
        state_sync::connect(&window, &library, tray_icon, states);
        updates::check_after_startup(&window, &library);

        info!("GUI controller created");
        let gui = Self {
            _window: window,
            library,
            controller,
            visibility,
            geometry,
        };
        Ok((gui, send_state))
    }

    /// Run the event loop until the application quits
    pub fn run(self) -> Result<()> {
        let starts_hidden = self
            .library
            .config
            .read(|config| config.preferences.start_minimized_to_tray);
        if starts_hidden {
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
        self.geometry.save(&self.library);
        self.controller.finish();
        Ok(())
    }
}

/// Handle everything the user can do in the window
pub(super) fn connect(
    window: &MainWindow,
    library: &SharedLibrary,
    controller: ControllerHandle,
    geometry: &Geometry,
) -> Rc<Visibility> {
    app_list::connect(window, library);
    notice::connect(window);
    store_app_picker::connect(window, library);
    settings::connect(window, library);
    updates::connect(window, library);
    icons::connect(window, library);
    Visibility::connect(window, library, controller, geometry)
}

fn platform_error(error: PlatformError) -> EasyHdrError {
    EasyHdrError::ConfigError(Box::new(error))
}
