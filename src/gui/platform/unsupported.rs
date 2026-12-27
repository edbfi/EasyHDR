use crate::{MainWindow, UwpPackageListItem};
use easyhdr::error::{EasyHdrError, Result, StringError};
use std::path::PathBuf;

pub struct TrayIcon;

impl TrayIcon {
    pub fn new(_window: &MainWindow) -> Result<Self> {
        Err(unsupported())
    }

    pub fn show_hdr_state(&self, _hdr_enabled: bool) {}
}

pub fn show_error(message: &str) {
    eprintln!("Error: {message}");
}

pub fn pick_executables() -> Vec<PathBuf> {
    Vec::new()
}

pub fn show_toast(_title: &str, _message: &str) {}

pub fn show_long_toast(_title: &str, _message: &str) -> bool {
    false
}

pub fn open_url(_url: &str) {}

pub fn installed_uwp_packages() -> Result<Vec<UwpPackageListItem>> {
    Err(unsupported())
}

fn unsupported() -> EasyHdrError {
    EasyHdrError::ConfigError(StringError::new("EasyHDR is a Windows-only application"))
}
