//! Auto-start, logging, profiling and single instance enforcement.

pub mod autostart;
pub mod logging;
pub mod memory_profiler;
pub mod single_instance;
pub mod startup_profiler;
mod version_info;

pub use logging::init_logging;
pub use single_instance::SingleInstanceGuard;
pub use version_info::extract_display_name_from_exe;
