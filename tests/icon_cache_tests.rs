#![expect(clippy::unwrap_used)]
//! Integration tests for icons that persist across restarts.

use easyhdr::config::{AppConfig, MonitoredApp, UwpApp, Win32App};
use easyhdr::error::{EasyHdrError, IconCacheError};
use easyhdr::utils::IconCache;
use rayon::prelude::*;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tempfile::TempDir;
use uuid::Uuid;

/// Icon with a pattern that differs for each seed
fn icon(seed: u8) -> Vec<u8> {
    (0..=u8::MAX)
        .cycle()
        .take(4096)
        .map(|i| i.wrapping_mul(seed).wrapping_add(seed))
        .collect()
}

fn test_cache() -> (TempDir, IconCache) {
    let dir = TempDir::new().unwrap();
    let cache = IconCache::new(dir.path().join("icon_cache")).unwrap();
    (dir, cache)
}

/// Create an executable that was last changed a minute ago.
fn old_exe(dir: &Path) -> PathBuf {
    let path = dir.join("app.exe");
    let minute_ago = SystemTime::now() - Duration::from_secs(60);
    File::create(&path)
        .unwrap()
        .set_modified(minute_ago)
        .unwrap();
    path
}

/// Change the executable after its icon was cached.
fn update_exe(path: &Path) {
    let in_a_minute = SystemTime::now() + Duration::from_secs(60);
    File::create(path)
        .unwrap()
        .set_modified(in_a_minute)
        .unwrap();
}

#[test]
fn icons_persist_across_restarts() {
    let (dir, cache) = test_cache();
    let exe_path = old_exe(dir.path());
    let config = AppConfig {
        monitored_apps: vec![
            MonitoredApp::Win32(Win32App {
                id: Uuid::new_v4(),
                display_name: "Win32 App".to_string(),
                exe_path: exe_path.clone(),
                process_name: "app".to_string(),
                enabled: true,
                icon_data: Some(icon(1)),
            }),
            MonitoredApp::Uwp(UwpApp {
                id: Uuid::new_v4(),
                display_name: "UWP App".to_string(),
                package_family_name: "Microsoft.WindowsCalculator_8wekyb3d8bbwe".to_string(),
                app_id: "App".to_string(),
                enabled: true,
                icon_data: Some(icon(2)),
            }),
        ],
        ..Default::default()
    };
    for app in &config.monitored_apps {
        cache
            .save_icon(*app.id(), app.icon_data().unwrap())
            .unwrap();
    }

    let json = serde_json::to_string_pretty(&config).unwrap();
    let restarted: AppConfig = serde_json::from_str(&json).unwrap();
    let restarted_cache = IconCache::new(dir.path().join("icon_cache")).unwrap();
    let sources = [Some(exe_path.as_path()), None];
    for ((before, after), source) in config
        .monitored_apps
        .iter()
        .zip(&restarted.monitored_apps)
        .zip(sources)
    {
        assert_eq!(after.icon_data(), None, "the config file has no icons");
        let restored = restarted_cache.load_icon(*after.id(), source).unwrap();
        assert_eq!(restored.as_deref(), before.icon_data());
    }
}

#[test]
fn updated_executables_need_a_new_icon() {
    let (dir, cache) = test_cache();
    let exe_path = old_exe(dir.path());
    let (win32_id, uwp_id) = (Uuid::new_v4(), Uuid::new_v4());
    cache.save_icon(win32_id, &icon(1)).unwrap();
    cache.save_icon(uwp_id, &icon(2)).unwrap();
    let load_win32 = || cache.load_icon(win32_id, Some(&exe_path)).unwrap();
    assert_eq!(load_win32(), Some(icon(1)));

    update_exe(&exe_path);
    assert_eq!(load_win32(), None);
    // UWP icons have no executable to compare with
    assert_eq!(cache.load_icon(uwp_id, None).unwrap(), Some(icon(2)));

    old_exe(dir.path());
    cache.save_icon(win32_id, &icon(3)).unwrap();
    assert_eq!(load_win32(), Some(icon(3)));
}

#[test]
fn many_icons_load_in_parallel() {
    let (_dir, cache) = test_cache();
    let icons: Vec<_> = (0..50).map(|seed| (Uuid::new_v4(), icon(seed))).collect();
    icons
        .par_iter()
        .for_each(|(id, icon)| cache.save_icon(*id, icon).unwrap());
    icons.par_iter().for_each(|(id, icon)| {
        assert_eq!(cache.load_icon(*id, None).unwrap().as_ref(), Some(icon));
    });
}

#[test]
fn removing_an_app_only_removes_its_own_icon() {
    let (_dir, cache) = test_cache();
    let (removed, kept) = (Uuid::new_v4(), Uuid::new_v4());
    cache.save_icon(removed, &icon(1)).unwrap();
    cache.save_icon(kept, &icon(2)).unwrap();

    cache.remove_icon(removed).unwrap();
    assert_eq!(cache.load_icon(removed, None).unwrap(), None);
    assert_eq!(cache.load_icon(kept, None).unwrap(), Some(icon(2)));
}

#[test]
fn corrupt_icons_can_be_replaced() {
    let (dir, cache) = test_cache();
    let id = Uuid::new_v4();
    let path = dir.path().join("icon_cache").join(format!("{id}.png"));
    fs::write(path, "not a PNG").unwrap();
    assert!(matches!(
        cache.load_icon(id, None),
        Err(EasyHdrError::IconCache(IconCacheError::PngDecodingError { app_id, .. })) if app_id == id
    ));

    cache.save_icon(id, &icon(1)).unwrap();
    assert_eq!(cache.load_icon(id, None).unwrap(), Some(icon(1)));
}
