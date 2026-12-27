//! Auto-start, logging, profiling, single instance enforcement and update checks.

pub mod autostart;
pub mod logging;
pub mod memory_profiler;
pub mod single_instance;
pub mod startup_profiler;
pub mod update_checker;
mod version_info;

pub use autostart::AutoStartManager;
pub use logging::init_logging;
pub use single_instance::SingleInstanceGuard;
pub use update_checker::{UpdateCheckResult, UpdateChecker};
pub use version_info::extract_display_name_from_exe;
