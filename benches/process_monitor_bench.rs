//! Benchmarks for the watch list, which every poll of the process monitor consults.
//!
//! Polling itself needs the real process list: see `tests/cpu_usage_test.rs` and the profiling
//! workflow.

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use easyhdr::config::{MonitoredApp, Win32App};
use easyhdr::monitor::{AppIdentifier, WatchState};
use std::hint::black_box;
use uuid::Uuid;

fn monitored_apps(count: usize) -> Vec<MonitoredApp> {
    (0..count)
        .map(|i| {
            MonitoredApp::Win32(Win32App {
                id: Uuid::new_v4(),
                display_name: format!("App {i}"),
                exe_path: format!("C:\\Program Files\\App {i}\\App{i}.exe").into(),
                process_name: format!("App{i}"),
                enabled: true,
                icon_data: None,
            })
        })
        .collect()
}

fn bench_watch_list(c: &mut Criterion) {
    let mut group = c.benchmark_group("watch_list");
    // Roughly what runs on a desktop system
    let processes: Vec<_> = (0..250)
        .map(|i| AppIdentifier::Win32(format!("process{i}")))
        .collect();

    for count in [1, 10, 50] {
        let apps = monitored_apps(count);
        group.bench_with_input(BenchmarkId::new("replace", count), &apps, |b, apps| {
            let mut state = WatchState::default();
            b.iter(|| state.set_apps(black_box(apps)));
        });

        let mut state = WatchState::default();
        state.set_apps(&apps);
        group.bench_with_input(BenchmarkId::new("look_up", count), &state, |b, state| {
            b.iter(|| {
                processes
                    .iter()
                    .filter(|process| state.identifiers.contains(black_box(process)))
                    .count()
            });
        });
    }
    group.finish();
}

criterion_group!(benches, bench_watch_list);
criterion_main!(benches);
