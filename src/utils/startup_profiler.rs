//! Time from launch to window, to watch the target of 200 ms.

use parking_lot::Mutex;
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

const LIMIT_MS: f64 = 200.0;

/// Startup phase identifiers
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupPhase {
    /// Application entry point
    AppStart,
    /// Logging system initialization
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
    /// GUI window display
    GuiDisplay,
    /// Application fully initialized
    AppReady,
}

impl StartupPhase {
    /// Human-readable name
    pub fn name(self) -> &'static str {
        match self {
            Self::AppStart => "Application Start",
            Self::LoggingInit => "Logging Initialization",
            Self::VersionDetection => "Version Detection",
            Self::ConfigLoad => "Configuration Load",
            Self::HdrControllerInit => "HDR Controller Init",
            Self::HdrMonitorInit => "HDR State Monitor Init",
            Self::ProcessMonitorInit => "Process Monitor Init",
            Self::AppControllerInit => "App Controller Init",
            Self::GuiControllerInit => "GUI Controller Init",
            Self::GuiDisplay => "GUI Display",
            Self::AppReady => "Application Ready",
        }
    }
}

/// How long a startup phase took
#[derive(Debug, Clone)]
pub struct PhaseTimings {
    /// The startup phase
    pub phase: StartupPhase,
    /// Time since the previous phase ended
    pub duration: Duration,
}

/// Records how long each startup phase takes
pub struct StartupProfiler {
    app_start: Instant,
    progress: Mutex<Progress>,
}

struct Progress {
    last_phase_end: Instant,
    timings: Vec<PhaseTimings>,
}

impl StartupProfiler {
    /// Create a profiler and start its clock.
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            app_start: now,
            progress: Mutex::new(Progress {
                last_phase_end: now,
                timings: Vec::new(),
            }),
        }
    }

    /// Record the end of a phase, which began when the previous one ended.
    pub fn record_phase(&self, phase: StartupPhase) {
        let mut progress = self.progress.lock();
        let now = Instant::now();
        let duration = now.duration_since(progress.last_phase_end);
        progress.last_phase_end = now;
        progress.timings.push(PhaseTimings { phase, duration });
        debug!("Startup phase {} took {duration:.2?}", phase.name());
    }

    /// Time since the profiler was created, in milliseconds
    pub fn total_startup_ms(&self) -> f64 {
        milliseconds(self.app_start.elapsed())
    }

    /// All recorded phases, in order
    pub fn get_timings(&self) -> Vec<PhaseTimings> {
        self.progress.lock().timings.clone()
    }

    /// Log the time of each phase, with a warning if startup took longer than the target.
    pub fn log_summary(&self) {
        let total_ms = self.total_startup_ms();
        info!("Startup took {total_ms:.2} ms");
        for PhaseTimings { phase, duration } in self.get_timings() {
            let phase_ms = milliseconds(duration);
            let percentage = phase_ms / total_ms * 100.0;
            info!("  {}: {phase_ms:.2} ms ({percentage:.1}%)", phase.name());
        }
        if total_ms >= LIMIT_MS {
            warn!("Startup exceeded the target of {LIMIT_MS} ms");
        }
    }
}

impl Default for StartupProfiler {
    fn default() -> Self {
        Self::new()
    }
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

static PROFILER: LazyLock<StartupProfiler> = LazyLock::new(StartupProfiler::new);

/// The profiler of this process, whose clock starts with the first call
pub fn get_profiler() -> &'static StartupProfiler {
    &PROFILER
}
