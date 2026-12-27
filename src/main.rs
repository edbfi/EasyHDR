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
    config::{AppConfig, ConfigManager},
    controller::AppController,
    error::{EasyHdrError, get_user_friendly_error},
    hdr::{HdrController, WindowsVersion, version},
    monitor::{HdrStateMonitor, ProcessMonitor},
    utils::{
        self, memory_profiler,
        startup_profiler::{self, StartupPhase},
    },
};
use gui::GuiController;
use parking_lot::Mutex;
use std::sync::{Arc, mpsc};
use std::time::Duration;
use tracing::{error, info, warn};

// Include Slint-generated code
slint::include_modules!();

/// Minimum supported Windows build number (Windows 10 21H2)
const MIN_WINDOWS_BUILD: u32 = 19044;

/// Events that may queue up between two threads before the sender has to wait
const CHANNEL_CAPACITY: usize = 32;

/// Initializes `EasyHDR` and runs the application event loop.
fn main() -> Result<()> {
    let profiler = startup_profiler::get_profiler();
    profiler.record_phase(StartupPhase::AppStart);

    utils::init_logging().context("Failed to initialize logging system")?;
    profiler.record_phase(StartupPhase::LoggingInit);
    info!("EasyHDR v{} starting...", env!("CARGO_PKG_VERSION"));

    // Before anything else that a second instance could interfere with
    let _single_instance_guard = utils::SingleInstanceGuard::new().unwrap_or_else(|e| {
        error!("Single instance check failed: {e}");
        show_error_and_exit(
            "Another instance of EasyHDR is already running.\n\n\
             Please close the existing instance before starting a new one.\n\n\
             Check the system tray for the EasyHDR icon.",
        )
    });

    if let Err(e) = verify_windows_version() {
        error!("Windows version check failed: {e:#}");
        show_error_and_exit(&format!(
            "EasyHDR requires Windows 10 21H2 (build {MIN_WINDOWS_BUILD}) or later.\n\n\
             Your Windows version is not supported.\n\n\
             Please update Windows to continue."
        ));
    }
    profiler.record_phase(StartupPhase::VersionDetection);

    let config = ConfigManager::load().context("Failed to load application configuration")?;
    profiler.record_phase(StartupPhase::ConfigLoad);
    info!(
        "Configuration loaded with {} monitored apps",
        config.monitored_apps.len()
    );

    let (process_monitor, gui_controller) = initialize_components(config).unwrap_or_else(|e| {
        error!("Failed to initialize components: {e:#}");
        let message = e
            .downcast_ref::<EasyHdrError>()
            .map_or_else(|| format!("{e:#}"), get_user_friendly_error);
        show_error_and_exit(&format!(
            "Failed to initialize EasyHDR:\n\n{message}\n\n\
             Please ensure your display drivers are up to date."
        ))
    });
    profiler.record_phase(StartupPhase::GuiDisplay);
    memory_profiler::get_profiler().log_stats();

    process_monitor.start();
    profiler.record_phase(StartupPhase::AppReady);
    profiler.log_summary();

    // scripts/smoke-windows.ps1 waits for this message
    info!("Starting GUI event loop");
    gui_controller
        .run()
        .context("GUI event loop terminated with error")?;

    memory_profiler::get_profiler().log_stats();
    info!("EasyHDR shutting down");
    Ok(())
}

/// Verifies that this is Windows 10 21H2 or later.
fn verify_windows_version() -> Result<()> {
    ensure!(cfg!(windows), "EasyHDR is a Windows-only application");

    let build = version::build_number().context("Failed to detect the Windows version")?;
    info!(
        "Detected {:?}, build {build}",
        WindowsVersion::from_build_number(build)
    );
    ensure!(
        build >= MIN_WINDOWS_BUILD,
        "Windows build {build} is too old. Minimum required: {MIN_WINDOWS_BUILD}"
    );
    Ok(())
}

/// Creates and connects all components, and starts the background threads other than the process
/// monitor.
fn initialize_components(config: AppConfig) -> Result<(ProcessMonitor, GuiController)> {
    let profiler = startup_profiler::get_profiler();

    let displays = HdrController::new().context("Failed to create HDR controller")?;
    profiler.record_phase(StartupPhase::HdrControllerInit);
    log_displays(&displays);

    let (process_event_tx, process_event_rx) = mpsc::sync_channel(CHANNEL_CAPACITY);
    let (hdr_state_tx, hdr_state_rx) = mpsc::sync_channel(CHANNEL_CAPACITY);
    let (app_state_tx, app_state_rx) = mpsc::sync_channel(CHANNEL_CAPACITY);

    let monitoring_interval = Duration::from_millis(config.preferences.monitoring_interval_ms);
    let process_monitor = ProcessMonitor::new(monitoring_interval, process_event_tx);
    profiler.record_phase(StartupPhase::ProcessMonitorInit);

    let hdr_state_monitor = HdrStateMonitor::new(Box::new(displays), hdr_state_tx);
    profiler.record_phase(StartupPhase::HdrMonitorInit);

    let hdr = HdrController::new().context("Failed to create HDR controller")?;
    let app_controller = Arc::new(Mutex::new(AppController::new(
        config,
        app_state_tx,
        process_monitor.watch_state(),
        Box::new(hdr),
    )));
    profiler.record_phase(StartupPhase::AppControllerInit);
    info!(
        "Checking for monitored applications every {:?}",
        process_monitor.poll_interval()
    );

    let gui_controller = GuiController::new(Arc::clone(&app_controller), app_state_rx)
        .context("Failed to create GUI controller")?;
    profiler.record_phase(StartupPhase::GuiControllerInit);

    AppController::spawn_event_loop(Arc::clone(&app_controller), process_event_rx, hdr_state_rx);
    app_controller.lock().send_initial_state();
    hdr_state_monitor.start();

    Ok((process_monitor, gui_controller))
}

/// Logs the displays and their HDR state, for diagnosing problems from a log file.
fn log_displays(controller: &HdrController) {
    for display in controller.displays() {
        let id = display.id;
        if !display.supports_hdr {
            info!("{id}: HDR not supported");
            continue;
        }
        match controller.is_hdr_enabled(id) {
            Ok(enabled) => info!("{id}: HDR supported, enabled={enabled}"),
            Err(e) => warn!("{id}: HDR supported, but its state cannot be read: {e}"),
        }
    }
    if !controller.displays().iter().any(|d| d.supports_hdr) {
        warn!("No HDR-capable displays detected, HDR cannot be switched until one is connected");
    }
}

/// Shows an error dialog and exits the application.
fn show_error_and_exit(message: &str) -> ! {
    #[cfg(windows)]
    rfd::MessageDialog::new()
        .set_title("EasyHDR - Error")
        .set_description(message)
        .set_buttons(rfd::MessageButtons::Ok)
        .set_level(rfd::MessageLevel::Error)
        .show();
    #[cfg(not(windows))]
    eprintln!("ERROR: {message}");

    std::process::exit(1)
}
