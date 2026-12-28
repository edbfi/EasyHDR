//! `EasyHDR` - Automatic HDR management for Windows
//!
//! This application automatically enables and disables HDR on Windows displays
//! based on configured applications. Requires Windows 10 21H2+ (build 19044+).

// Set Windows subsystem to hide console window
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![expect(
    missing_docs,
    reason = "Slint-generated code from include_modules! lacks doc comments"
)]
#![expect(
    clippy::unwrap_used,
    reason = "Slint-generated code from include_modules! uses .unwrap() extensively"
)]

// GUI module is only in the binary, not the library
mod gui;

use anyhow::{Context, Result, ensure};
use easyhdr::{
    app_dirs::AppDirs,
    config::{ConfigFile, ConfigStore},
    controller::{AppController, ControllerHandle},
    error::EasyHdrError,
    hdr::{HdrController, WindowsVersion, version},
    icons::IconStore,
    library::AppLibrary,
    monitor::{HdrStateMonitor, ProcessMonitor},
    update::{self, Installation, Launch, ReleaseFeed, Start, Updater, UpdaterHandle},
    utils::{
        self, autostart, memory_profiler,
        startup_profiler::{StartupPhase, StartupProfiler},
    },
};
use gui::{Ending, GuiController};
use semver::Version;
use std::sync::{Arc, mpsc};
use tracing::{debug, error, info, warn};

// Include Slint-generated code
slint::include_modules!();

/// Minimum supported Windows build number (Windows 10 21H2)
const MIN_WINDOWS_BUILD: u32 = 19044;

/// Initializes `EasyHDR` and runs the application event loop.
fn main() -> Result<()> {
    // Before anything that a running instance would notice, such as a new log file
    update::answer_probe(env!("CARGO_PKG_VERSION"));

    let mut profiler = StartupProfiler::start();

    let installation = Installation::of_this_process().unwrap_or_else(|e| {
        show_error_and_exit(&format!(
            "Failed to find the program file of EasyHDR:\n\n{e}"
        ))
    });
    let launch = Launch::of_this_process(installation);

    // Before anything else that a second instance could interfere with, such as the log
    let _single_instance_guard = if launch.is_handed_over() {
        utils::SingleInstanceGuard::join()
    } else {
        utils::SingleInstanceGuard::new()
    }
    .unwrap_or_else(|e| {
        show_error_and_exit(&match e {
            EasyHdrError::AlreadyRunning => format!(
                "{e}.\n\n\
                 Please close the existing instance before starting a new one.\n\n\
                 Check the system tray for the EasyHDR icon."
            ),
            _ => format!("Failed to start EasyHDR:\n\n{}", e.startup_advice()),
        })
    });

    let dirs = AppDirs::of_user();
    utils::init_logging(dirs.root());
    profiler.record_phase(StartupPhase::LoggingInit);
    info!(
        "EasyHDR v{} ({}) starting",
        env!("CARGO_PKG_VERSION"),
        env!("GIT_COMMIT_SHA")
    );

    // Without a console, nobody sees what `main` returns
    run(&dirs, &launch, profiler).inspect_err(|e| error!("EasyHDR ends because of an error: {e:#}"))
}

/// Runs the application until the user exits or another version takes over.
fn run(dirs: &AppDirs, launch: &Launch, mut profiler: StartupProfiler) -> Result<()> {
    let version = Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo versions are semver");
    let start = launch.begin(&version);
    if start == Start::GivenUp {
        return Ok(());
    }
    // The old version waits for this one, and comes back if it ends. A dialog would be in the way.
    let is_supervised = launch.is_handed_over() && start == Start::Updated;
    let show_error_and_exit = |message: &str| {
        if is_supervised {
            std::process::exit(1);
        }
        show_error_and_exit(message)
    };

    if let Err(e) = verify_windows_version() {
        error!("Windows version check failed: {e:#}");
        show_error_and_exit(&format!(
            "EasyHDR requires Windows 10 21H2 (build {MIN_WINDOWS_BUILD}) or later.\n\n\
             Your Windows version is not supported.\n\n\
             Please update Windows to continue."
        ));
    }
    profiler.record_phase(StartupPhase::VersionDetection);

    let config_file = dirs.config_file();
    let config = ConfigStore::open(ConfigFile::new(&config_file))
        .with_context(|| format!("Failed to read {}", config_file.display()))?;
    let icons = IconStore::new(dirs.icon_cache());
    config.read(|config| {
        let apps = &config.monitored_apps;
        icons.load(apps);
        #[cfg(windows)]
        icons.load_from_packages(apps);
    });
    profiler.record_phase(StartupPhase::ConfigLoad);

    // The executable may have moved since the entry was written
    if config.read(|config| config.preferences.auto_start)
        && let Err(e) = autostart::enable()
    {
        warn!("Failed to update the auto-start entry: {e}");
    }

    let updates = ReleaseFeed::of_easyhdr(&version)
        .inspect_err(|e| error!("EasyHDR cannot update itself: {e}"))
        .ok()
        .map(|feed| PendingUpdates {
            feed,
            installation: launch.installation().clone(),
            version,
            start,
        });
    let components = initialize_components(config, icons, updates, &mut profiler);
    let (process_monitor, library, gui_controller) = components.unwrap_or_else(|e| {
        error!("Failed to initialize components: {e:#}");
        let message = e
            .downcast_ref::<EasyHdrError>()
            .map_or_else(|| format!("{e:#}"), EasyHdrError::startup_advice);
        show_error_and_exit(&format!("Failed to initialize EasyHDR:\n\n{message}"))
    });
    memory_profiler::log_usage(library.icons.usage());

    process_monitor.start();
    profiler.record_phase(StartupPhase::AppReady);
    profiler.log_total();

    // scripts/smoke-windows.ps1 waits for this message
    info!("Starting GUI event loop");
    let ending = gui_controller
        .run(launch.shows_window())
        .context("GUI event loop terminated with error")?;

    memory_profiler::log_usage(library.icons.usage());
    info!("EasyHDR shutting down");
    if let Ending::Restart { shows_window } = ending {
        // Has to be the last thing, because the log and the settings belong to the new version now
        update::hand_over(launch.installation(), shows_window);
    }
    Ok(())
}

/// Verifies that this is Windows 10 21H2 or later.
fn verify_windows_version() -> Result<()> {
    ensure!(cfg!(windows), "EasyHDR is a Windows-only application");

    let build = version::build_number().context("Failed to detect the Windows version")?;
    info!(
        "Windows build {build}, treated as {:?}",
        WindowsVersion::from_build_number(build)
    );
    ensure!(
        build >= MIN_WINDOWS_BUILD,
        "Windows build {build} is too old. Minimum required: {MIN_WINDOWS_BUILD}"
    );
    Ok(())
}

/// What the updater needs to know about this start
struct PendingUpdates {
    version: Version,
    feed: ReleaseFeed,
    installation: Installation,
    start: Start,
}

/// Creates and connects all components, and starts the background threads other than the process
/// monitor.
fn initialize_components(
    config: ConfigStore,
    icons: IconStore,
    updates: Option<PendingUpdates>,
    profiler: &mut StartupProfiler,
) -> Result<(ProcessMonitor, Arc<AppLibrary>, GuiController)> {
    let displays = HdrController::new().context("Failed to create HDR controller")?;
    let hdr = HdrController::new().context("Failed to create HDR controller")?;
    profiler.record_phase(StartupPhase::HdrControllerInit);
    log_displays(&displays);

    // Everything that the controller reacts to
    let (event_sender, events) = mpsc::channel();

    let process_monitor = ProcessMonitor::new(event_sender.clone());
    profiler.record_phase(StartupPhase::ProcessMonitorInit);

    let hdr_state_monitor = HdrStateMonitor::new(Box::new(displays), event_sender.clone());
    profiler.record_phase(StartupPhase::HdrMonitorInit);

    let library = Arc::new(AppLibrary::new(config, icons, process_monitor.watch_list()));
    let controller = ControllerHandle::new(event_sender);
    let (command_sender, commands) = mpsc::channel();
    let (gui_controller, sinks) = GuiController::new(
        Arc::clone(&library),
        controller,
        UpdaterHandle::new(command_sender),
    )
    .context("Failed to create GUI controller")?;
    profiler.record_phase(StartupPhase::GuiControllerInit);

    AppController::new(Box::new(hdr), sinks.state).spawn(events);
    profiler.record_phase(StartupPhase::AppControllerInit);
    hdr_state_monitor.start();
    if let Some(updates) = updates {
        Updater::new(
            updates.version,
            Arc::clone(&library),
            updates.feed,
            updates.installation,
            updates.start,
            sinks.update_status,
        )
        .spawn(commands);
    }

    Ok((process_monitor, library, gui_controller))
}

/// Logs the displays and their HDR state, for diagnosing problems from a log file.
fn log_displays(controller: &HdrController) {
    for target in controller.displays() {
        let mode = if target.supports_hdr {
            match controller.is_hdr_enabled(target.id) {
                Ok(true) => "HDR is on".to_string(),
                Ok(false) => "HDR is off".to_string(),
                Err(e) => {
                    warn!("Failed to read the HDR state of {}: {e}", target.name);
                    "supports HDR".to_string()
                }
            }
        } else {
            "does not support HDR".to_string()
        };
        let resolution = target.resolution.map_or_else(
            || "unknown resolution".to_string(),
            |(width, height)| format!("{width}x{height}"),
        );
        info!("{} ({resolution}): {mode}", target.name);
        debug!("{} is {}", target.name, target.id);
    }
    if !controller.displays().iter().any(|d| d.supports_hdr) {
        warn!("HDR cannot be switched until a display that supports it is connected");
    }
}

/// Shows an error dialog and exits the application.
fn show_error_and_exit(message: &str) -> ! {
    cfg_select! {
        windows => {
            rfd::MessageDialog::new()
                .set_title("EasyHDR - Error")
                .set_description(message)
                .set_buttons(rfd::MessageButtons::Ok)
                .set_level(rfd::MessageLevel::Error)
                .show();
        }
        _ => { eprintln!("ERROR: {message}"); }
    }

    std::process::exit(1)
}
