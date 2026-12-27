//! Tests of the startup profiler with simulated phases, not of the application's startup.

use easyhdr::utils::startup_profiler::{StartupPhase, StartupProfiler};
use std::time::Duration;

#[test]
fn phases_last_from_the_end_of_the_previous_one() {
    let profiler = StartupProfiler::new();
    let phases = [
        (StartupPhase::AppStart, Duration::from_millis(10)),
        (StartupPhase::LoggingInit, Duration::from_millis(30)),
        (StartupPhase::ConfigLoad, Duration::ZERO),
    ];
    for (phase, duration) in phases {
        std::thread::sleep(duration);
        profiler.record_phase(phase);
    }

    let timings = profiler.get_timings();
    assert_eq!(timings.len(), phases.len());
    for (timing, (phase, duration)) in timings.iter().zip(phases) {
        assert_eq!(timing.phase, phase);
        assert!(timing.duration >= duration);
    }
    let recorded: Duration = timings.iter().map(|timing| timing.duration).sum();
    assert!(profiler.total_startup_ms() >= recorded.as_secs_f64() * 1000.0);
}

#[test]
fn summary_works_with_and_without_phases() {
    let profiler = StartupProfiler::new();
    profiler.log_summary();
    profiler.record_phase(StartupPhase::AppStart);
    profiler.log_summary();
}
