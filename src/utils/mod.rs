//! Auto-start, icons, logging, profiling, single instance enforcement and update checks.

pub mod autostart;
pub mod icon_cache;
pub mod icon_extractor;
pub mod logging;
pub mod memory_profiler;
pub(crate) mod rgba_icon;
pub mod single_instance;
pub mod startup_profiler;
pub mod update_checker;
mod version_info;

pub use autostart::AutoStartManager;
pub use icon_cache::{CacheStats, IconCache};
pub use icon_extractor::extract_icon_from_exe;
pub use logging::init_logging;
pub use single_instance::SingleInstanceGuard;
pub use update_checker::{UpdateCheckResult, UpdateChecker};
pub use version_info::extract_display_name_from_exe;

use std::path::PathBuf;

/// `%APPDATA%\EasyHDR`, where the configuration, logs and icon cache are
pub(crate) fn app_data_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
        .join("EasyHDR")
}
