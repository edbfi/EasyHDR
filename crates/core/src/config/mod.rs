//! Application configuration: the data model, its file on disk and the icons of its apps.

mod icons;
pub mod manager;
pub mod models;

pub use manager::ConfigManager;
pub use models::{AppConfig, MonitoredApp, UserPreferences, UwpApp, Win32App, WindowState};
