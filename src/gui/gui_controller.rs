//! Creates the main window and runs its event loop

use super::exit::Exit;
use super::inbox::{self, Report, Sinks};
use super::platform::{Notifier, TrayIcon};
use super::quiet::Quiet;
use super::state_sync::StateSync;
use super::updates::{self, UpdateView};
use super::visibility::Visibility;
use super::{SharedLibrary, app_list, icons, notice, settings, store_app_picker};
use crate::MainWindow;
use easyhdr::app_dirs::AppDirs;
use easyhdr::controller::ControllerHandle;
use easyhdr::error::{EasyHdrError, Result};
use easyhdr::update::{Command, UpdaterHandle};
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

/// The Slint window and the tray icon, connected to the rest of the application
pub struct GuiController {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "everything else only holds weak references to it")
    )]
    pub(super) window: MainWindow,
    library: SharedLibrary,
    updater: UpdaterHandle,
    pub(super) visibility: Rc<Visibility>,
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

        app_list::connect(&window, &library);
        notice::connect(&window);
        store_app_picker::connect(&window, &library);
        settings::connect(&window, &library, updater.clone());
        icons::connect(&window, &library);
        updates::connect(&window, &updater);

        let quiet = Rc::new(Quiet::new(updater.clone()));
        let notifier = Rc::new(Notifier::new(&window, dirs.notification_images()));
        let visibility = Visibility::connect(&window, &library, &quiet);
        let exit = Exit::connect(&window, &visibility, &quiet, {
            let (visibility, notifier) = (visibility.clone(), notifier.clone());
            move || {
                visibility.save_geometry();
                controller.finish();
                // Last, because nothing important may wait for it
                notifier.clear();
            }
        });

        let state_sync = StateSync::new(&library, TrayIcon::new(&window)?, &notifier, &quiet);
        let update_view = UpdateView::new(&library, &exit, &notifier, &quiet);
        let sinks = inbox::connect(&window, move |window, report| match report {
            Report::State(state) => state_sync.apply(window, state),
            Report::UpdateStatus(status) => update_view.show(window, status),
        });

        debug!("GUI controller created");
        let gui = Self {
            window,
            library,
            updater,
            visibility,
            exit,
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

fn platform_error(error: PlatformError) -> EasyHdrError {
    EasyHdrError::Gui(Box::new(error))
}
