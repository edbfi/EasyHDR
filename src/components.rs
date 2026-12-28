//! Creates the parts of the application and connects them.

use crate::gui::GuiController;
use crate::startup_profiler::StartupProfiler;
use anyhow::{Context, Result};
use easyhdr::{
    app_dirs::AppDirs,
    config::ConfigStore,
    controller::{AppController, ControllerHandle},
    hdr::{DisplayState, Displays, HdrController},
    icons::IconStore,
    library::AppLibrary,
    monitor::{HdrStateMonitor, ProcessMonitor, WatchList},
    update::{Installation, ReleaseFeed, Start, Updater, UpdaterHandle},
};
use semver::Version;
use std::sync::{Arc, mpsc};
use tracing::{debug, info, warn};

/// What the updater needs to know about this start
pub struct PendingUpdates {
    pub version: Version,
    pub feed: ReleaseFeed,
    pub installation: Installation,
    pub start: Start,
}

/// Creates and connects all components, and starts the background threads other than the process
/// monitor.
pub fn initialize_components(
    dirs: &AppDirs,
    config: ConfigStore,
    icons: IconStore,
    updates: PendingUpdates,
    profiler: &mut StartupProfiler,
) -> Result<(ProcessMonitor, Arc<AppLibrary>, GuiController)> {
    let hdr = HdrController::new().context("Failed to create HDR controller")?;
    profiler.record_phase("HDR Controller Init");
    log_displays(&hdr.states());

    // Everything that the controller reacts to
    let (event_sender, events) = mpsc::channel();
    let controller = ControllerHandle::new(event_sender);

    let watch_list = Arc::new(WatchList::new(controller.reporter()));
    let process_monitor = ProcessMonitor::new(Arc::clone(&watch_list), controller.reporter());
    profiler.record_phase("Process Monitor Init");

    let hdr_state_monitor = HdrStateMonitor::new(Box::new(hdr.clone()), controller.reporter());
    profiler.record_phase("HDR State Monitor Init");

    let library = Arc::new(AppLibrary::new(config, icons, watch_list));
    let (command_sender, commands) = mpsc::channel();
    let (gui_controller, sinks) = GuiController::new(
        Arc::clone(&library),
        controller,
        UpdaterHandle::new(command_sender),
        dirs,
    )
    .context("Failed to create GUI controller")?;
    profiler.record_phase("GUI Controller Init");

    AppController::new(Box::new(hdr), sinks.state).spawn(events);
    profiler.record_phase("App Controller Init");
    hdr_state_monitor.start();
    Updater::new(
        updates.version,
        Arc::<AppLibrary>::clone(&library),
        updates.feed,
        updates.installation,
        // Windows hides the displays from a session that is not in front, for example after the
        // user has switched to another one
        || HdrController::new().is_ok(),
        sinks.update_status,
    )
    .spawn(updates.start, commands);

    Ok((process_monitor, library, gui_controller))
}

/// Logs the displays and their HDR state, for diagnosing problems from a log file.
fn log_displays(displays: &[DisplayState]) {
    for state in displays {
        if state.supports_hdr && state.hdr_on.is_none() {
            warn!("Failed to read the HDR state of {}", state.name);
        }
        info!("{state}");
        debug!("{} is {}", state.name, state.id);
    }
    if !displays.iter().any(|display| display.supports_hdr) {
        warn!("HDR cannot be switched until a display that supports it is connected");
    }
}
