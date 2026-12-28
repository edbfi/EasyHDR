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

mod components;
mod error_dialog;
mod gui;
mod requirements;
mod startup_profiler;

use anyhow::{Context, Result};
use components::{PendingUpdates, initialize_components};
use easyhdr::{
    app_dirs::AppDirs,
    autostart,
    config::{ConfigFile, ConfigStore},
    error::EasyHdrError,
    icons::IconStore,
    logging, memory,
    single_instance::SingleInstanceGuard,
    update::{self, Installation, Launch, ReleaseFeed, Start},
};
use gui::Ending;
use requirements::{MIN_WINDOWS_BUILD, verify_windows_version};
use semver::Version;
use startup_profiler::StartupProfiler;
use tracing::{error, info, warn};

// Include Slint-generated code
slint::include_modules!();

/// Initializes `EasyHDR` and runs the application event loop.
///
/// The order matters: until this is the only instance, nothing may touch what a running one uses.
fn main() -> Result<()> {
    // Before anything that a running instance would notice, such as a new log file
    update::answer_probe(env!("CARGO_PKG_VERSION"));

    let mut profiler = StartupProfiler::start();
    let launch = find_launch();
    // Before anything else that a second instance could interfere with, such as the log
    let _single_instance_guard = keep_others_out(&launch);

    let dirs = AppDirs::of_user();
    logging::init(dirs.root());
    profiler.record_phase("Logging Initialization");
    info!(
        "EasyHDR v{} ({}) starting",
        env!("CARGO_PKG_VERSION"),
        env!("GIT_COMMIT_SHA")
    );

    // Without a console, nobody sees what `main` returns
    run(&dirs, &launch, profiler).inspect_err(|e| error!("EasyHDR ends because of an error: {e:#}"))
}

/// Finds out how this process was started.
fn find_launch() -> Launch {
    let installation = Installation::of_this_process().unwrap_or_else(|e| {
        error_dialog::show_and_exit(&format!(
            "Failed to find the program file of EasyHDR:\n\n{e}"
        ))
    });
    Launch::of_this_process(installation)
}

/// Makes sure that this is the only instance, other than the one that hands over to it.
fn keep_others_out(launch: &Launch) -> SingleInstanceGuard {
    let guard = if launch.is_handed_over() {
        SingleInstanceGuard::join()
    } else {
        SingleInstanceGuard::new()
    };
    guard.unwrap_or_else(|e| {
        error_dialog::show_and_exit(&match e {
            EasyHdrError::AlreadyRunning => format!(
                "{e}.\n\n\
                 Please close the existing instance before starting a new one.\n\n\
                 Check the system tray for the EasyHDR icon."
            ),
            _ => format!("Failed to start EasyHDR:\n\n{}", e.startup_advice()),
        })
    })
}

/// Runs the application until the user exits or another version takes over.
fn run(dirs: &AppDirs, launch: &Launch, mut profiler: StartupProfiler) -> Result<()> {
    let version = Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo versions are semver");
    let Some(start) = launch.begin(&version) else {
        return Ok(());
    };
    // The old version waits for this one, and comes back if it ends. A dialog would be in the way.
    let is_supervised = launch.is_handed_over() && start == Start::Updated;
    let show_error_and_exit = |message: &str| {
        if is_supervised {
            std::process::exit(1);
        }
        error_dialog::show_and_exit(message)
    };

    if let Err(e) = verify_windows_version() {
        error!("Windows version check failed: {e:#}");
        show_error_and_exit(&format!(
            "EasyHDR requires Windows 10 21H2 (build {MIN_WINDOWS_BUILD}) or later.\n\n\
             Your Windows version is not supported.\n\n\
             Please update Windows to continue."
        ));
    }
    profiler.record_phase("Version Detection");

    let (config, icons) = load_library(dirs)?;
    profiler.record_phase("Configuration Load");

    // The executable may have moved since the entry was written
    if config.read(|config| config.preferences.auto_start)
        && let Err(e) = autostart::enable()
    {
        warn!("Failed to update the auto-start entry: {e}");
    }

    let updates = PendingUpdates {
        feed: ReleaseFeed::of_easyhdr(&version),
        installation: launch.installation().clone(),
        version,
        start,
    };
    let components = initialize_components(dirs, config, icons, updates, &mut profiler);
    let (process_monitor, library, gui_controller) = components.unwrap_or_else(|e| {
        error!("Failed to initialize components: {e:#}");
        let message = e
            .downcast_ref::<EasyHdrError>()
            .map_or_else(|| format!("{e:#}"), EasyHdrError::startup_advice);
        show_error_and_exit(&format!("Failed to initialize EasyHDR:\n\n{message}"))
    });
    memory::log_usage(library.icon_usage());

    process_monitor.start();
    profiler.record_phase("Application Ready");
    profiler.log_total();

    // scripts/smoke-windows.ps1 waits for this message
    info!("Starting GUI event loop");
    let ending = gui_controller
        .run(launch.shows_window())
        .context("GUI event loop terminated with error")?;

    memory::log_usage(library.icon_usage());
    info!("EasyHDR shutting down");
    if let Ending::Restart { shows_window } = ending {
        // Has to be the last thing, because the log and the settings belong to the new version now
        update::hand_over(launch.installation(), shows_window);
    }
    Ok(())
}

/// Loads the configuration, and the icons of the applications in it.
fn load_library(dirs: &AppDirs) -> Result<(ConfigStore, IconStore)> {
    let config_file = dirs.config_file();
    let config = ConfigStore::open(ConfigFile::new(&config_file))
        .with_context(|| format!("Failed to read {}", config_file.display()))?;
    let icons = IconStore::new(dirs.icon_cache());
    config.read(|config| icons.load_all(&config.monitored_apps));
    Ok((config, icons))
}
