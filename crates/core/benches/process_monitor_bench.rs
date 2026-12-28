//! Benchmarks for complete scans of the running processes: listing them, comparing each one with
//! the watch list, and noticing changes.

#[cfg(windows)]
#[path = "../tests/support/win32_app.rs"]
mod win32_app;

#[cfg(windows)]
#[expect(clippy::unwrap_used)]
mod windows_benches {
    use super::win32_app::win32_app;
    use criterion::{BatchSize, BenchmarkId, Criterion};
    use easyhdr::config::{MonitoredApp, UwpApp};
    use easyhdr::monitor::{ProcessMonitor, WatchList};
    use std::sync::Arc;

    fn monitor(apps: &[MonitoredApp]) -> ProcessMonitor {
        let watch_list = Arc::new(WatchList::new(drop));
        watch_list.set_apps(apps);
        ProcessMonitor::new(watch_list, drop)
    }

    fn uwp_app() -> MonitoredApp {
        MonitoredApp::Uwp(UwpApp::new("Test", "Test.App_8wekyb3d8bbwe", "App"))
    }

    pub(super) fn bench_scan(c: &mut Criterion) {
        let mut group = c.benchmark_group("scan");
        let mut bench = |id: BenchmarkId, apps: &[MonitoredApp]| {
            let mut monitor = monitor(apps);
            // Looks up all packages, if a UWP app is watched
            monitor.poll().unwrap();
            group.bench_function(id, |b| b.iter(|| monitor.poll().unwrap()));
        };

        for count in [1, 10, 50] {
            let apps: Vec<_> = (0..count).map(|i| win32_app(&format!("App{i}"))).collect();
            bench(BenchmarkId::new("win32_apps", count), &apps);
        }
        bench(BenchmarkId::new("uwp_apps", 1), &[uwp_app()]);

        // Only the first scan looks up the package of every process
        group.bench_function("first_with_uwp_apps", |b| {
            b.iter_batched_ref(
                || monitor(&[uwp_app()]),
                |monitor| monitor.poll().unwrap(),
                BatchSize::SmallInput,
            );
        });
        group.finish();
    }
}

#[cfg(windows)]
criterion::criterion_group!(benches, windows_benches::bench_scan);
#[cfg(windows)]
criterion::criterion_main!(benches);

#[cfg(not(windows))]
fn main() {}
