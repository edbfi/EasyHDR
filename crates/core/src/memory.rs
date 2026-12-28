//! Memory usage of the process and its icons, to watch the target of 50 MB.

use crate::icons::IconUsage;
use tracing::{Level, debug, enabled};

const TARGET_MB: f64 = 50.0;

/// Log the memory usage next to the target.
pub fn log_usage(icons: IconUsage) {
    // Asking Windows takes a few milliseconds
    if !enabled!(Level::DEBUG) {
        return;
    }
    let total = megabytes(working_set());
    debug!(
        "Memory usage: {total:.2} MB total, {:.2} MB for {} icons, the target is {TARGET_MB} MB",
        megabytes(icons.bytes as u64),
        icons.count
    );
}

#[expect(
    clippy::cast_precision_loss,
    reason = "exact values aren't needed for display"
)]
fn megabytes(bytes: u64) -> f64 {
    bytes as f64 / 1024.0 / 1024.0
}

/// Working set of this process in bytes, or 0 if it is unknown
fn working_set() -> u64 {
    cfg_select! {
        windows => {
            use windows::System::Diagnostics::ProcessDiagnosticInfo;

            ProcessDiagnosticInfo::GetForCurrentProcess()
                .and_then(|process| process.MemoryUsage()?.GetReport()?.WorkingSetSizeInBytes())
                .inspect_err(|e| debug!("Failed to read the memory usage: {e}"))
                .unwrap_or_default()
        }
        _ => { 0 }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::working_set;

    #[test]
    fn the_process_uses_memory() {
        assert!(working_set() > 0);
    }
}
