#![no_main]

use easyhdr::config::models::process_name;
use libfuzzer_sys::fuzz_target;
use std::path::Path;

// A path may have no name, but must not panic.
fuzz_target!(|path: &str| {
    let _ = process_name(Path::new(path));
});
