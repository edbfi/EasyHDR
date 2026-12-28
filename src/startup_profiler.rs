//! Time from launch to window, to watch the target of 200 ms.

use std::time::{Duration, Instant};
use tracing::debug;

const TARGET: Duration = Duration::from_millis(200);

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
    pub fn record_phase(&mut self, name: &str) {
        let now = Instant::now();
        let duration = now.duration_since(self.last_phase_end);
        self.last_phase_end = now;
        debug!("Startup phase {name} took {duration:.2?}");
    }

    /// Log the time since the start.
    pub fn log_total(&self) {
        let total = self.app_start.elapsed();
        debug!("Startup took {total:.2?}, the target is {TARGET:?}");
    }
}
