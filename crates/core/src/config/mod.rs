//! Application configuration: the data model, its file on disk and the one in use.

mod file;
mod models;
mod store;

pub use file::ConfigFile;
pub use models::{AppConfig, MonitoredApp, UserPreferences, UwpApp, Win32App, WindowState};
pub use store::ConfigStore;
