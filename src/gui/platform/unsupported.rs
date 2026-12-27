use super::InstalledStoreApp;
use crate::MainWindow;
use easyhdr::error::{EasyHdrError, Result, StringError};
use easyhdr::utils::{UpdateCheckResult, UpdateChecker};
use slint::Color;
use std::path::PathBuf;

pub struct TrayIcon;

impl TrayIcon {
    pub fn new(_window: &MainWindow) -> Result<Self> {
        Err(unsupported())
    }

    pub fn show_status(&self, _hdr_enabled: bool, _status: &str) {}
}

pub fn pick_executables() -> Vec<PathBuf> {
    Vec::new()
}

pub fn show_toast(_title: &str, _message: &str) {}

pub fn show_long_toast(_title: &str, _message: &str) {}

pub fn open_url(_url: &str) -> Result<()> {
    Err(unsupported())
}

pub fn installed_store_apps() -> Result<Vec<InstalledStoreApp>> {
    Err(unsupported())
}

pub fn set_auto_start(_enabled: bool) -> Result<()> {
    Err(unsupported())
}

pub fn check_for_updates(_checker: &UpdateChecker) -> Result<UpdateCheckResult> {
    Err(unsupported())
}

pub fn style_title_bar(_window: &MainWindow, _color: Color) -> bool {
    true
}

pub fn bring_to_front(_window: &MainWindow) {}

pub fn exit() {
    std::process::exit(0);
}

fn unsupported() -> EasyHdrError {
    EasyHdrError::ConfigError(StringError::new("EasyHDR is a Windows-only application"))
}
