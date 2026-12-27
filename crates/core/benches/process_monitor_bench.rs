//! Benchmarks for complete scans of the running processes: listing them, comparing each one with
//! the watch list, and noticing changes.

#[cfg(windows)]
#[expect(clippy::unwrap_used)]
mod windows_benches {
    use criterion::{BenchmarkId, Criterion};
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
                    icon_data: None,
                })
            })
            .collect()
    }

    fn uwp_app() -> MonitoredApp {
        MonitoredApp::Uwp(UwpApp {
            id: Uuid::new_v4(),
            display_name: "Test".to_string(),
            package_family_name: "Test.App_8wekyb3d8bbwe".to_string(),
            app_id: "App".to_string(),
            enabled: true,
            icon_data: None,
        })
    }

    pub(super) fn bench_scan(c: &mut Criterion) {
        let mut group = c.benchmark_group("scan");
        let mut bench = |id: BenchmarkId, apps: &[MonitoredApp]| {
            let (tx, _rx) = mpsc::sync_channel(32);
            let mut monitor = ProcessMonitor::new(tx);
            monitor.watch_list().set_apps(apps);
            // Looks up all packages, if a UWP app is watched
            monitor.poll().unwrap();
            group.bench_function(id, |b| b.iter(|| monitor.poll().unwrap()));
        };

        for count in [1, 10, 50] {
            bench(BenchmarkId::new("win32_apps", count), &win32_apps(count));
        }
        bench(BenchmarkId::new("uwp_apps", 1), &[uwp_app()]);
        group.finish();
    }
}

#[cfg(windows)]
criterion::criterion_group!(benches, windows_benches::bench_scan);
#[cfg(windows)]
criterion::criterion_main!(benches);

#[cfg(not(windows))]
fn main() {}
