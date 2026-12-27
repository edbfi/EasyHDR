//! Memory usage of the process and its icons, to watch the target of 50 MB.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use tracing::{info, warn};

const LIMIT_MB: f64 = 50.0;

/// Memory statistics for the application
#[derive(Debug, Clone, Default)]
pub struct MemoryStats {
    /// Memory used by the process, in bytes (0 on platforms other than Windows)
    pub total_memory: usize,
    /// Memory used by loaded icons, in bytes
    pub icon_cache_memory: usize,
    /// Number of loaded icons
    pub cached_icon_count: usize,
}

impl MemoryStats {
    /// Memory used by the process, in megabytes
    pub fn total_mb(&self) -> f64 {
        megabytes(self.total_memory)
    }

    /// Memory used by loaded icons, in megabytes
    pub fn icon_cache_mb(&self) -> f64 {
        megabytes(self.icon_cache_memory)
    }

    /// Whether the process stays below 50 MB
    pub fn is_within_limits(&self) -> bool {
        self.total_mb() < LIMIT_MB
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "exact values aren't needed for display"
)]
fn megabytes(bytes: usize) -> f64 {
    bytes as f64 / 1024.0 / 1024.0
}

/// Counts the icons in memory
#[derive(Debug, Default)]
pub struct MemoryProfiler {
    icon_bytes: AtomicUsize,
    icon_count: AtomicUsize,
}

impl MemoryProfiler {
    /// Create a profiler that has not seen any icon.
    pub const fn new() -> Self {
        Self {
            icon_bytes: AtomicUsize::new(0),
            icon_count: AtomicUsize::new(0),
        }
    }

    /// Record that an icon of this many bytes was loaded.
    pub fn record_icon_cached(&self, icon_size: usize) {
        self.icon_bytes.fetch_add(icon_size, Relaxed);
        self.icon_count.fetch_add(1, Relaxed);
    }

    /// Record that an icon of this many bytes was released.
    ///
    /// Stops at zero, because apps can be created with an icon that was never recorded.
    pub fn record_icon_removed(&self, icon_size: usize) {
        self.icon_bytes
            .update(Relaxed, Relaxed, |bytes| bytes.saturating_sub(icon_size));
        self.icon_count
            .update(Relaxed, Relaxed, |count| count.saturating_sub(1));
    }

    /// Current memory statistics
    pub fn get_stats(&self) -> MemoryStats {
        MemoryStats {
            total_memory: process_memory(),
            icon_cache_memory: self.icon_bytes.load(Relaxed),
            cached_icon_count: self.icon_count.load(Relaxed),
        }
    }

    /// Log current memory statistics, with a warning above the target.
    pub fn log_stats(&self) {
        let stats = self.get_stats();
        info!(
            "Memory usage: {:.2} MB total, {:.2} MB for {} icons",
            stats.total_mb(),
            stats.icon_cache_mb(),
            stats.cached_icon_count
        );
        if !stats.is_within_limits() {
            warn!("Memory usage exceeds the target of {LIMIT_MB} MB");
        }
    }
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

static PROFILER: MemoryProfiler = MemoryProfiler::new();

/// The profiler of this process
pub fn get_profiler() -> &'static MemoryProfiler {
    &PROFILER
}
