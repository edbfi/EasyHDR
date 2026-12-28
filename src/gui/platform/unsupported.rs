use super::InstalledStoreApp;
use crate::MainWindow;
use crate::gui::notifications::{Notification, Subject};
use easyhdr::error::{EasyHdrError, Result};
use slint::Color;
use std::path::PathBuf;

pub struct TrayIcon;

impl TrayIcon {
    pub fn new(_window: &MainWindow) -> Result<Self> {
        Err(unsupported())
    }

    pub fn show_status(&self, _hdr_enabled: bool, _status: &str) {}
}

pub struct Notifier;

impl Notifier {
    pub fn new(_window: &MainWindow, _directory: PathBuf) -> Self {
        Self
    }

    pub fn show(&self, _notification: &Notification) {}

    pub fn take_back(&self, _subject: Subject) {}

    pub fn clear(&self) {}
}

pub fn pick_executables() -> Vec<PathBuf> {
    Vec::new()
}

pub fn open_url(_url: &str) -> Result<()> {
    Err(unsupported())
}

pub fn installed_store_apps() -> Result<Vec<InstalledStoreApp>> {
    Err(unsupported())
}

pub fn set_auto_start(_enabled: bool) -> Result<()> {
    Err(unsupported())
}

pub fn quit_event_loop() {
    // Only fails if there is none
    let _ = slint::quit_event_loop();
}

pub fn style_title_bar(_window: &MainWindow, _color: Color) -> bool {
    true
}

pub fn bring_to_front(_window: &MainWindow) {}

pub fn exit() {
    std::process::exit(0);
}

fn unsupported() -> EasyHdrError {
    EasyHdrError::Gui("EasyHDR is a Windows-only application".into())
}
