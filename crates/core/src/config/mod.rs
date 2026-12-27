//! Application configuration: the data model, its file on disk and the one in use.

pub mod file;
pub mod models;
pub mod store;

pub use file::ConfigFile;
pub use models::{AppConfig, MonitoredApp, UserPreferences, UwpApp, Win32App, WindowState};
pub use store::ConfigStore;
