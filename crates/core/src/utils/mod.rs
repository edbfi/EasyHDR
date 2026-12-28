//! Auto-start, logging, profiling and single instance enforcement.

pub mod autostart;
mod failure_log;
pub mod logging;
pub mod memory_profiler;
pub mod single_instance;
pub mod startup_profiler;
mod version_info;

pub(crate) use failure_log::FailureLog;
pub use logging::init_logging;
pub use single_instance::SingleInstanceGuard;
pub use version_info::extract_display_name_from_exe;
