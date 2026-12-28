//! Time from launch to window, to watch the target of 200 ms.

use std::time::{Duration, Instant};
use tracing::{debug, info};

const TARGET: Duration = Duration::from_millis(200);

/// Startup phase identifiers
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupPhase {
    /// Single instance check and logging system initialization
    LoggingInit,
    /// Windows version detection
    VersionDetection,
    /// Configuration loading
    ConfigLoad,
    /// HDR controller initialization
    HdrControllerInit,
    /// HDR state monitor creation
    HdrMonitorInit,
    /// Process monitor creation
    ProcessMonitorInit,
    /// Application controller creation
    AppControllerInit,
    /// GUI controller creation
    GuiControllerInit,
    /// Application fully initialized
    AppReady,
}

impl StartupPhase {
    /// Human-readable name
    pub fn name(self) -> &'static str {
        match self {
            Self::LoggingInit => "Logging Initialization",
            Self::VersionDetection => "Version Detection",
            Self::ConfigLoad => "Configuration Load",
            Self::HdrControllerInit => "HDR Controller Init",
            Self::HdrMonitorInit => "HDR State Monitor Init",
            Self::ProcessMonitorInit => "Process Monitor Init",
            Self::AppControllerInit => "App Controller Init",
            Self::GuiControllerInit => "GUI Controller Init",
            Self::AppReady => "Application Ready",
        }
    }
}

/// Measures how long startup and each of its phases take
pub struct StartupProfiler {
    app_start: Instant,
    last_phase_end: Instant,
}

impl StartupProfiler {
    /// Create a profiler whose clock starts now.
    pub fn start() -> Self {
        let now = Instant::now();
        Self {
            app_start: now,
            last_phase_end: now,
        }
    }

    /// Log the time of a phase, which began when the previous one ended.
    pub fn record_phase(&mut self, phase: StartupPhase) {
        let now = Instant::now();
        let duration = now.duration_since(self.last_phase_end);
        self.last_phase_end = now;
        debug!("Startup phase {} took {duration:.2?}", phase.name());
    }

    /// Log the time since the start.
    pub fn log_total(&self) {
        let total = self.app_start.elapsed();
        info!("Startup took {total:.0?}, the target is {TARGET:?}");
    }
}
