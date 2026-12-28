//! Where the application keeps its files.

use std::path::{Path, PathBuf};

/// The directory of the application, and what is in it
///
/// Passed to everything that reads or writes files, so that tests can use a directory of their own.
#[derive(Debug, Clone)]
pub struct AppDirs {
    root: PathBuf,
}

impl AppDirs {
    /// The directory of the current user, `%APPDATA%\EasyHDR`
    pub fn of_user() -> Self {
        let app_data = std::env::var_os("APPDATA").map_or_else(|| ".".into(), PathBuf::from);
        Self::at(app_data.join("EasyHDR"))
    }

    /// Use another directory. It does not have to exist yet.
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The directory itself, which has the log files
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The configuration file
    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.json")
    }

    /// The directory of the images in notifications
    pub fn notification_images(&self) -> PathBuf {
        self.root.join("notifications")
    }

    /// The directory of the icon cache
    pub fn icon_cache(&self) -> PathBuf {
        self.root.join("icon_cache")
    }
}
