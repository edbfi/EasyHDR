//! Creates the main window and runs its event loop

use super::platform::TrayIcon;
use super::state_sync::{UiPump, forward_states};
use super::{
    SharedController, app_list, icons, read_config, settings, updates, uwp_picker, visibility,
    window_state,
};
use crate::MainWindow;
use easyhdr::controller::AppState;
use easyhdr::error::{EasyHdrError, Result};
use slint::{ComponentHandle, PlatformError, Timer, TimerMode};
use std::sync::mpsc;
use std::time::Duration;
use tracing::{error, info};

const UI_PUMP_INTERVAL: Duration = Duration::from_millis(50);

/// Bridge between the Slint window, the tray icon and the application controller
pub struct GuiController {
    window: MainWindow,
    controller: SharedController,
    state_receiver: mpsc::Receiver<AppState>,
    tray_icon: TrayIcon,
}

impl GuiController {
    /// Create the main window and the tray icon, without showing the window yet
    pub fn new(
        controller: SharedController,
        state_receiver: mpsc::Receiver<AppState>,
    ) -> Result<Self> {
        let window = MainWindow::new().map_err(platform_error)?;

        window_state::restore(&window, &controller);
        settings::show(&window, &controller);
        icons::show_cache_stats(&window);
        updates::show_version(&window);

        app_list::connect(&window, &controller);
        uwp_picker::connect(&window, &controller);
        settings::connect(&window, &controller);
        updates::connect(&window, &controller);
        icons::connect(&window);
        visibility::connect(&window, &controller);

        let tray_icon = TrayIcon::new(&window)?;
        updates::check_after_startup(&window, &controller);

        info!("GUI controller created");
        Ok(Self {
            window,
            controller,
            state_receiver,
            tray_icon,
        })
    }

    /// Run the event loop until the application quits
    pub fn run(self) -> Result<()> {
        let states = forward_states(self.state_receiver);
        let mut pump = UiPump::new(&self.window, &self.controller, self.tray_icon, states);
        let pump_timer = Timer::default();
        pump_timer.start(TimerMode::Repeated, UI_PUMP_INTERVAL, move || pump.tick());

        if read_config(&self.controller, |c| c.preferences.start_minimized_to_tray) {
            info!("Starting minimized to tray");
        } else {
            self.window
                .show()
                .inspect_err(|e| error!("Failed to show main window: {e}"))
                .map_err(platform_error)?;
        }

        // Unlike `run()`, this keeps going while the window is hidden in the tray
        slint::run_event_loop_until_quit()
            .inspect_err(|e| error!("Failed to run GUI event loop: {e}"))
            .map_err(platform_error)?;

        // Closing the window saves its state too; this covers every other way out of the loop
        window_state::save(&self.window, &self.controller);
        Ok(())
    }
}

fn platform_error(error: PlatformError) -> EasyHdrError {
    EasyHdrError::ConfigError(Box::new(error))
}
