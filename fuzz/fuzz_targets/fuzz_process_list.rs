#![no_main]

use easyhdr::monitor::process_records::{Layout, parse};
use libfuzzer_sys::fuzz_target;

/// Not zero, so that a null pointer is outside of the buffer
const BASE: usize = 0x1000;

// Parsing may fail, but must not panic or run forever.
fuzz_target!(|buffer: &[u8]| {
    for layout in [Layout::BASIC, Layout::FULL] {
        for process in parse(buffer, BASE, layout).unwrap_or_default() {
            let _ = process.name.stem().matches("game");
        }
    }
});
