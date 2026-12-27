#![expect(clippy::unwrap_used)]
//! Benchmarks for configuration serialization and deserialization

use criterion::{Criterion, criterion_group, criterion_main};
use easyhdr::config::{AppConfig, MonitoredApp, Win32App};
use std::hint::black_box;
use std::path::PathBuf;
use uuid::Uuid;

fn large_config() -> AppConfig {
    let app = |i| {
        MonitoredApp::Win32(Win32App {
            id: Uuid::new_v4(),
            display_name: format!("Test Application {i}"),
            exe_path: PathBuf::from(format!("C:\\Games\\Game{i}\\game.exe")),
            process_name: format!("game{i}"),
            enabled: i % 2 == 0,
            icon_data: None,
        })
    };
    AppConfig {
        monitored_apps: (0..100).map(app).collect(),
        ..Default::default()
    }
}

fn bench_config(c: &mut Criterion) {
    let config = large_config();
    let json = serde_json::to_string(&config).unwrap();

    c.bench_function("config_serialize", |b| {
        b.iter(|| serde_json::to_string(black_box(&config)).unwrap());
    });
    c.bench_function("config_deserialize", |b| {
        b.iter(|| serde_json::from_str::<AppConfig>(black_box(&json)).unwrap());
    });
    c.bench_function("config_round_trip", |b| {
        b.iter(|| {
            let json = serde_json::to_string(black_box(&config)).unwrap();
            serde_json::from_str::<AppConfig>(&json).unwrap()
        });
    });
}

criterion_group!(benches, bench_config);
criterion_main!(benches);
