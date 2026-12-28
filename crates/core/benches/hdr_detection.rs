//! Benchmarks for reading the HDR state of the real displays. They only read, never switch.
//!
//! Without displays, as on platforms other than Windows, there is little to measure.

use criterion::{Criterion, criterion_group, criterion_main};
use easyhdr::hdr::{Displays, HdrController};

fn bench_hdr_controller(c: &mut Criterion) {
    c.bench_function("hdr_controller_new", |b| b.iter(HdrController::new));

    if let Ok(controller) = HdrController::new() {
        c.bench_function("hdr_display_states", |b| b.iter(|| controller.states()));
    }
}

criterion_group!(benches, bench_hdr_controller);
criterion_main!(benches);
