//! Benchmarks for reading the HDR state of the real displays. They only read, never switch.
//!
//! Without displays, as on platforms other than Windows, there is little to measure.

use criterion::{Criterion, criterion_group, criterion_main};
use easyhdr::hdr::HdrController;
use std::hint::black_box;

fn bench_hdr_controller(c: &mut Criterion) {
    c.bench_function("hdr_controller_new", |b| b.iter(HdrController::new));

    if let Ok(controller) = HdrController::new()
        && let Some(display) = controller.displays().first()
    {
        c.bench_function("hdr_is_enabled_check", |b| {
            b.iter(|| controller.is_hdr_enabled(black_box(display.id)));
        });
    }
}

criterion_group!(benches, bench_hdr_controller);
criterion_main!(benches);
