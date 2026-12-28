//! Creates the main window and runs its event loop

use super::exit::Exit;
use super::platform::{Notifier, TrayIcon};
use super::quiet::Quiet;
use super::visibility::Visibility;
use super::window_state::Geometry;
use super::{
    SharedLibrary, app_list, icons, notice, settings, state_sync, store_app_picker, updates,
};
use crate::MainWindow;
use easyhdr::app_dirs::AppDirs;
use easyhdr::controller::{AppState, ControllerHandle};
use easyhdr::error::{EasyHdrError, Result};
use easyhdr::update::{Command, UpdateStatus, UpdaterHandle};
use slint::{PlatformError, Timer};
use std::rc::Rc;
use std::time::Duration;
use tracing::debug;

/// How long a new version has to run until it is clear that it works
const PROBATION: Duration = Duration::from_secs(3);

/// Why the event loop has ended
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// The application exits
    Exit,
    /// A new version is to take over
    Restart {
        /// Whether the window was open
        shows_window: bool,
    },
}

/// Where to report everything that the window shows, from any thread
pub struct Sinks {
    /// Receives every new state of the controller
    pub state: Box<dyn Fn(AppState) + Send>,
    /// Receives every new status of the updater
    pub update_status: Box<dyn Fn(UpdateStatus) + Send>,
}

/// The Slint window and the tray icon, connected to the rest of the application
pub struct GuiController {
    /// Everything else only holds weak references to the window
    _window: MainWindow,
    library: SharedLibrary,
    updater: UpdaterHandle,
    visibility: Rc<Visibility>,
    exit: Rc<Exit>,
}

impl GuiController {
    /// Create the main window and the tray icon, without showing the window yet
    ///
    /// Also returns where the rest of the application reports to.
    pub fn new(
        library: SharedLibrary,
        controller: ControllerHandle,
        updater: UpdaterHandle,
        dirs: &AppDirs,
    ) -> Result<(Self, Sinks)> {
        let window = MainWindow::new().map_err(platform_error)?;

        let geometry = Geometry::restore(&window, &library);
        let quiet = Rc::new(Quiet::new(updater.clone()));
        let notifier = Rc::new(Notifier::new(&window, dirs.notification_images()));
        let (visibility, exit) = connect(
            &window, &library, controller, &updater, &geometry, &quiet, &notifier,
        );

        let tray_icon = TrayIcon::new(&window)?;
        let (send_state, states) = state_sync::channel(&window);
        state_sync::connect(&window, &library, tray_icon, &notifier, &quiet, states);
        let (send_status, statuses) = updates::channel(&window);
        updates::connect(
            &window, &library, &updater, &exit, &notifier, &quiet, statuses,
        );

        debug!("GUI controller created");
        let gui = Self {
            _window: window,
            library,
            updater,
            visibility,
            exit,
        };
        let sinks = Sinks {
            state: Box::new(send_state),
            update_status: Box::new(send_status),
        };
        Ok((gui, sinks))
    }

    /// Run the event loop until the application quits. The settings decide whether the window is
    /// shown at first, unless `shows_window` does.
    pub fn run(self, shows_window: Option<bool>) -> Result<Ending> {
        let shows_window = shows_window.unwrap_or_else(|| {
            self.library
                .read(|config| !config.preferences.start_minimized_to_tray)
        });
        if shows_window {
            self.visibility.show().map_err(platform_error)?;
        } else {
            debug!("Starting minimized to tray");
        }

        let updater = self.updater.clone();
        Timer::single_shot(PROBATION, move || updater.send(Command::ConfirmStart));

        // Unlike `run()`, this keeps going while the window is hidden in the tray
        slint::run_event_loop_until_quit().map_err(platform_error)?;

        // Not reached when the user exits, which ends the process
        self.exit.settle();
        Ok(match self.exit.wants_restart() {
            Some(shows_window) => Ending::Restart { shows_window },
            None => Ending::Exit,
        })
    }
}

/// Handle everything the user can do in the window
pub(super) fn connect(
    window: &MainWindow,
    library: &SharedLibrary,
    controller: ControllerHandle,
    updater: &UpdaterHandle,
    geometry: &Geometry,
    quiet: &Rc<Quiet>,
    notifier: &Rc<Notifier>,
) -> (Rc<Visibility>, Rc<Exit>) {
    app_list::connect(window, library);
    notice::connect(window);
    store_app_picker::connect(window, library);
    settings::connect(window, library, updater.clone());
    icons::connect(window, library);
    let visibility = Visibility::connect(window, library, geometry, quiet);
    let exit = Exit::connect(
        window,
        library,
        controller,
        geometry,
        &visibility,
        quiet,
        notifier,
    );
    (visibility, exit)
}

fn platform_error(error: PlatformError) -> EasyHdrError {
    EasyHdrError::Gui(Box::new(error))
}
