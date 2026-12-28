//! Records what the GUI asks for, separately for each test because every test has its own thread

use super::InstalledStoreApp;
use crate::MainWindow;
use easyhdr::error::{EasyHdrError, Result};
use easyhdr::icons::Icon;
use slint::Color;
use std::cell::RefCell;
use std::path::PathBuf;

/// Name and icon
type FakeStoreApp = (&'static str, Option<Icon>);

#[derive(Default)]
struct Fake {
    executables: Vec<PathBuf>,
    /// `None` makes the search for apps fail
    store_apps: Option<Vec<FakeStoreApp>>,
    auto_start_error: Option<&'static str>,
    auto_start: Option<bool>,
    toasts: Vec<String>,
    opened_urls: Vec<String>,
    tray_status: String,
    title_bar: Option<Color>,
    exited: bool,
    has_quit_event_loop: bool,
}

thread_local! {
    static FAKE: RefCell<Fake> = RefCell::default();
}

fn with<T>(access: impl FnOnce(&mut Fake) -> T) -> T {
    FAKE.with_borrow_mut(access)
}

/// Forget everything
pub fn reset() {
    with(|fake| *fake = Fake::default());
}

/// Let the user choose `paths` in the file dialog
pub fn choose_executables(paths: Vec<PathBuf>) {
    with(|fake| fake.executables = paths);
}

pub fn install_store_apps(apps: Vec<FakeStoreApp>) {
    with(|fake| fake.store_apps = Some(apps));
}

pub fn refuse_auto_start(error: Option<&'static str>) {
    with(|fake| fake.auto_start_error = error);
}

/// The last auto-start change that worked
pub fn auto_start() -> Option<bool> {
    with(|fake| fake.auto_start)
}

/// Titles of the toasts, or their text if the title is only the name of the app
pub fn toasts() -> Vec<String> {
    with(|fake| fake.toasts.clone())
}

pub fn opened_urls() -> Vec<String> {
    with(|fake| fake.opened_urls.clone())
}

pub fn tray_status() -> String {
    with(|fake| fake.tray_status.clone())
}

pub fn title_bar() -> Option<Color> {
    with(|fake| fake.title_bar)
}

pub fn has_exited() -> bool {
    with(|fake| fake.exited)
}

pub fn has_quit_event_loop() -> bool {
    with(|fake| fake.has_quit_event_loop)
}

pub struct TrayIcon;

impl TrayIcon {
    #[expect(
        clippy::unnecessary_wraps,
        reason = "creating a real tray icon can fail"
    )]
    pub fn new(_window: &MainWindow) -> Result<Self> {
        Ok(Self)
    }

    #[expect(clippy::unused_self, reason = "same signature as the real tray icon")]
    pub fn show_status(&self, _hdr_enabled: bool, status: &str) {
        with(|fake| fake.tray_status = status.to_string());
    }
}

pub fn pick_executables() -> Vec<PathBuf> {
    with(|fake| std::mem::take(&mut fake.executables))
}

pub fn show_toast(_title: &str, message: &str) {
    with(|fake| fake.toasts.push(message.to_string()));
}

pub fn show_long_toast(title: &str, _message: &str) {
    with(|fake| fake.toasts.push(title.to_string()));
}

#[expect(clippy::unnecessary_wraps, reason = "opening a page can fail")]
pub fn open_url(url: &str) -> Result<()> {
    with(|fake| fake.opened_urls.push(url.to_string()));
    Ok(())
}

pub fn installed_store_apps() -> Result<Vec<InstalledStoreApp>> {
    let apps = with(|fake| fake.store_apps.clone())
        .ok_or_else(|| EasyHdrError::UwpEnumeration("Access is denied".into()))?;
    let store_app = |(name, icon): FakeStoreApp| InstalledStoreApp {
        package_family_name: format!("{name}_123"),
        app_id: "App".to_string(),
        display_name: name.to_string(),
        publisher: format!("{name} Studio"),
        icon,
    };
    Ok(apps.into_iter().map(store_app).collect())
}

pub fn set_auto_start(enabled: bool) -> Result<()> {
    if let Some(error) = with(|fake| fake.auto_start_error) {
        return Err(EasyHdrError::AutoStart(error.into()));
    }
    with(|fake| fake.auto_start = Some(enabled));
    Ok(())
}

pub fn quit_event_loop() {
    with(|fake| fake.has_quit_event_loop = true);
}

/// Like a window that exists from the start
pub fn style_title_bar(_window: &MainWindow, color: Color) -> bool {
    with(|fake| fake.title_bar = Some(color));
    true
}

pub fn bring_to_front(_window: &MainWindow) {}

pub fn exit() {
    with(|fake| fake.exited = true);
}
