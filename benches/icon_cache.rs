#![expect(clippy::unwrap_used)]
//! Benchmarks for the icon cache
//!
//! Targets for loading in parallel, as at startup: 50 ms for 10 apps, 150 ms for 50 and 250 ms
//! for 100.

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use easyhdr::utils::IconCache;
use rayon::prelude::*;
use std::hint::black_box;
use tempfile::TempDir;
use uuid::Uuid;

const APP_COUNTS: [u8; 3] = [10, 50, 100];

/// Icon with a gradient, because a single color would compress unrealistically well
fn icon(offset: u8) -> Vec<u8> {
    (0..=u8::MAX)
        .cycle()
        .take(4096)
        .map(|i| i.wrapping_add(offset))
        .collect()
}

/// The directory exists until the `TempDir` is dropped.
fn populated_cache(icon_count: u8) -> (TempDir, IconCache, Vec<Uuid>) {
    let dir = TempDir::new().unwrap();
    let cache = IconCache::new(dir.path()).unwrap();
    let app_ids = (0..icon_count)
        .map(|i| {
            let app_id = Uuid::new_v4();
            cache.save_icon(app_id, &icon(i.wrapping_mul(7))).unwrap();
            app_id
        })
        .collect();
    (dir, cache, app_ids)
}

fn bench_load(c: &mut Criterion) {
    let mut group = c.benchmark_group("icon_cache_parallel_load");
    for count in APP_COUNTS {
        let (_dir, cache, app_ids) = populated_cache(count);
        group.bench_function(BenchmarkId::new("parallel_load", count), |b| {
            b.iter(|| -> Vec<_> {
                let ids = black_box(&app_ids).par_iter();
                ids.map(|id| cache.load_icon(*id, None).unwrap()).collect()
            });
        });
    }
    group.finish();

    // The baseline that loading in parallel has to beat
    let mut group = c.benchmark_group("icon_cache_sequential_load");
    for count in APP_COUNTS {
        let (_dir, cache, app_ids) = populated_cache(count);
        group.bench_function(BenchmarkId::new("sequential_load", count), |b| {
            b.iter(|| -> Vec<_> {
                let ids = black_box(&app_ids).iter();
                ids.map(|id| cache.load_icon(*id, None).unwrap()).collect()
            });
        });
    }
    group.finish();

    let (_dir, cache, app_ids) = populated_cache(1);
    c.bench_function("icon_cache_single_load", |b| {
        b.iter(|| cache.load_icon(black_box(app_ids[0]), None).unwrap());
    });
}

fn bench_save(c: &mut Criterion) {
    let (_dir, cache, _) = populated_cache(0);
    let icon = icon(7);
    c.bench_function("icon_cache_save", |b| {
        b.iter(|| cache.save_icon(Uuid::new_v4(), black_box(&icon)).unwrap());
    });
}

fn bench_stats(c: &mut Criterion) {
    let mut group = c.benchmark_group("icon_cache_stats");
    for count in APP_COUNTS {
        let (_dir, cache, _) = populated_cache(count);
        group.bench_function(BenchmarkId::new("get_stats", count), |b| {
            b.iter(|| cache.get_cache_stats().unwrap());
        });
    }
    group.finish();
}

criterion_group!(benches, bench_load, bench_save, bench_stats);
criterion_main!(benches);
