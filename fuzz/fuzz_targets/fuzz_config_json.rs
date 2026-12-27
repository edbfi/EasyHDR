#![no_main]

use easyhdr::config::AppConfig;
use libfuzzer_sys::fuzz_target;

// Parsing may fail, but must not panic.
fuzz_target!(|json: &str| {
    let _ = serde_json::from_str::<AppConfig>(json);
});
