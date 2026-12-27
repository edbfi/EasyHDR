//! Time from launch to window, to watch the target of 200 ms.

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
pub struct PhaseTiming {
    /// The startup phase
    pub phase: StartupPhase,
    /// Time since the previous phase ended
    pub duration: Duration,
}

/// Records how long each startup phase takes
pub struct StartupProfiler {
    app_start: Instant,
    last_phase_end: Instant,
    timings: Vec<PhaseTiming>,
}

impl StartupProfiler {
    /// Create a profiler whose clock starts now.
    pub fn start() -> Self {
        let now = Instant::now();
        Self {
            app_start: now,
            last_phase_end: now,
            timings: Vec::new(),
        }
    }

    /// Record the end of a phase, which began when the previous one ended.
    pub fn record_phase(&mut self, phase: StartupPhase) {
        let now = Instant::now();
        let duration = now.duration_since(self.last_phase_end);
        self.last_phase_end = now;
        self.timings.push(PhaseTiming { phase, duration });
        debug!("Startup phase {} took {duration:.2?}", phase.name());
    }

    /// All recorded phases, in order
    pub fn timings(&self) -> &[PhaseTiming] {
        &self.timings
    }

    /// Log the time of each phase, with a warning if startup took longer than the target.
    pub fn log_summary(&self) {
        let total_ms = milliseconds(self.app_start.elapsed());
        info!("Startup took {total_ms:.2} ms");
        for PhaseTiming { phase, duration } in &self.timings {
            let phase_ms = milliseconds(*duration);
            let percentage = phase_ms / total_ms * 100.0;
            info!("  {}: {phase_ms:.2} ms ({percentage:.1}%)", phase.name());
        }
        if total_ms >= LIMIT_MS {
            warn!("Startup exceeded the target of {LIMIT_MS} ms");
        }
    }
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases_last_from_the_end_of_the_previous_one() {
        let mut profiler = StartupProfiler::start();
        let phases = [
            (StartupPhase::AppStart, Duration::from_millis(10)),
            (StartupPhase::LoggingInit, Duration::from_millis(30)),
            (StartupPhase::ConfigLoad, Duration::ZERO),
        ];
        for (phase, duration) in phases {
            std::thread::sleep(duration);
            profiler.record_phase(phase);
        }

        assert_eq!(profiler.timings().len(), phases.len());
        for (timing, (phase, duration)) in profiler.timings().iter().zip(phases) {
            assert_eq!(timing.phase, phase);
            assert!(timing.duration >= duration);
        }
        let recorded: Duration = profiler.timings().iter().map(|t| t.duration).sum();
        assert!(profiler.app_start.elapsed() >= recorded);
    }
}
