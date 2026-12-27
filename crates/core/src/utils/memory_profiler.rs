//! Memory usage of the process and its icons, to watch the target of 50 MB.

use crate::icons::IconUsage;
use tracing::{info, warn};

const LIMIT_MB: f64 = 50.0;

/// Log the memory usage, with a warning above the target.
pub fn log_usage(icons: IconUsage) {
    let total = megabytes(process_memory());
    info!(
        "Memory usage: {total:.2} MB total, {:.2} MB for {} icons",
        megabytes(icons.bytes),
        icons.count
    );
    if total >= LIMIT_MB {
        warn!("Memory usage exceeds the target of {LIMIT_MB} MB");
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "exact values aren't needed for display"
)]
fn megabytes(bytes: usize) -> f64 {
    bytes as f64 / 1024.0 / 1024.0
}

/// Working set of this process in bytes
#[cfg(windows)]
#[expect(unsafe_code, reason = "Windows FFI for GetProcessMemoryInfo")]
fn process_memory() -> usize {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the structure is 72 bytes long"
    )]
    const SIZE: u32 = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;

    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    // SAFETY: `counters` is `SIZE` bytes long, and the handle of the own process is always valid.
    match unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &raw mut counters, SIZE) } {
        Ok(()) => counters.WorkingSetSize,
        Err(e) => {
            warn!("Failed to get process memory info: {e}");
            0
        }
    }
}

#[cfg(not(windows))]
fn process_memory() -> usize {
    0
}

#[cfg(all(test, windows))]
mod tests {
    use super::process_memory;

    #[test]
    fn the_process_uses_memory() {
        assert!(process_memory() > 0);
    }
}
