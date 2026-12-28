//! Benchmarks for complete scans of the running processes: listing them, comparing each one with
//! the watch list, and noticing changes.

#[cfg(windows)]
#[expect(clippy::unwrap_used)]
mod windows_benches {
    use criterion::{BatchSize, BenchmarkId, Criterion};
    use easyhdr::config::{MonitoredApp, UwpApp, Win32App};
    use easyhdr::monitor::ProcessMonitor;
    use std::sync::mpsc;
    use uuid::Uuid;

    fn win32_apps(count: usize) -> Vec<MonitoredApp> {
        (0..count)
            .map(|i| {
                MonitoredApp::Win32(Win32App {
                    id: Uuid::new_v4(),
                    display_name: format!("App {i}"),
                    exe_path: format!("C:\\Program Files\\App {i}\\App{i}.exe").into(),
                    process_name: format!("App{i}"),
                    enabled: true,
                })
            })
            .collect()
    }

    fn uwp_app() -> MonitoredApp {
        MonitoredApp::Uwp(UwpApp::new("Test", "Test.App_8wekyb3d8bbwe", "App"))
    }

    pub(super) fn bench_scan(c: &mut Criterion) {
        let mut group = c.benchmark_group("scan");
        let monitor = |apps: &[MonitoredApp]| {
            let (tx, _rx) = mpsc::channel();
            let monitor = ProcessMonitor::new(tx);
            monitor.watch_list().set_apps(apps);
            monitor
        };
        let mut bench = |id: BenchmarkId, apps: &[MonitoredApp]| {
            let mut monitor = monitor(apps);
            // Looks up all packages, if a UWP app is watched
            monitor.poll().unwrap();
            group.bench_function(id, |b| b.iter(|| monitor.poll().unwrap()));
        };

        for count in [1, 10, 50] {
            bench(BenchmarkId::new("win32_apps", count), &win32_apps(count));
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
