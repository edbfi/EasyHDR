//! Tests of the memory profiler, and of the icons it counts.

use easyhdr::config::{MonitoredApp, UwpApp, Win32App};
use easyhdr::utils::memory_profiler::{MemoryProfiler, MemoryStats};
use std::path::PathBuf;
use uuid::Uuid;

#[test]
fn profiler_counts_loaded_icons() {
    let profiler = MemoryProfiler::new();
    profiler.record_icon_cached(4096);
    profiler.record_icon_cached(8192);
    profiler.record_icon_removed(4096);

    let stats = profiler.get_stats();
    assert_eq!(
        (stats.icon_cache_memory, stats.cached_icon_count),
        (8192, 1)
    );
}

/// The counters used to wrap to 16 exabytes.
#[test]
fn profiler_stops_at_zero() {
    let profiler = MemoryProfiler::new();
    profiler.record_icon_removed(4096);
    let stats = profiler.get_stats();
    assert_eq!((stats.icon_cache_memory, stats.cached_icon_count), (0, 0));
}

#[test]
fn stats_compare_the_process_with_the_target() {
    let stats = |megabytes: usize| MemoryStats {
        total_memory: megabytes * 1024 * 1024,
        icon_cache_memory: 5 * 1024 * 1024,
        cached_icon_count: 100,
    };
    assert_eq!(stats(40).total_mb(), 40.0);
    assert_eq!(stats(40).icon_cache_mb(), 5.0);
    assert!(stats(40).is_within_limits());
    assert!(!stats(50).is_within_limits());
}

#[cfg(windows)]
#[test]
fn stats_include_the_memory_of_the_process() {
    assert!(MemoryProfiler::new().get_stats().total_mb() > 0.0);
}

#[test]
fn apps_of_both_kinds_release_their_icon() {
    let icon_data = Some(vec![0; 4096]);
    let win32 = MonitoredApp::Win32(Win32App {
        id: Uuid::new_v4(),
        display_name: "Test App".to_string(),
        exe_path: PathBuf::from("C:\\test.exe"),
        process_name: "test".to_string(),
        enabled: true,
        icon_data: icon_data.clone(),
    });
    let uwp = MonitoredApp::Uwp(UwpApp {
        id: Uuid::new_v4(),
        display_name: "Test UWP App".to_string(),
        package_family_name: "Microsoft.WindowsCalculator_8wekyb3d8bbwe".to_string(),
        app_id: "App".to_string(),
        enabled: true,
        icon_data,
    });

    for mut app in [win32, uwp] {
        assert_eq!(app.icon_data().map(<[u8]>::len), Some(4096));
        app.release_icon();
        assert_eq!(app.icon_data(), None);
    }
}
