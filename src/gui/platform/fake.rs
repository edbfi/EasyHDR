//! Records what the GUI asks for, separately for each test because every test has its own thread

use super::InstalledStoreApp;
use crate::MainWindow;
use crate::gui::notifications::{Notification, Subject};
use anyhow::Context;
use easyhdr::icons::Icon;
use slint::{Color, PlatformError};
use std::cell::RefCell;
use std::io;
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
    notifications: Vec<Notification>,
    /// Those that can still be clicked
    standing: Vec<Subject>,
    has_cleared_notifications: bool,
    opened_urls: Vec<String>,
    tray_status: String,
    title_bar: Option<Color>,
    exited: bool,
    has_quit_event_loop: bool,
    working_set_trims: u32,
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

pub fn notifications() -> Vec<Notification> {
    with(|fake| fake.notifications.clone())
}

pub fn standing_notifications() -> Vec<Subject> {
    with(|fake| fake.standing.clone())
}

pub fn has_cleared_notifications() -> bool {
    with(|fake| fake.has_cleared_notifications)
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

/// How often the working set was trimmed
pub fn working_set_trims() -> u32 {
    with(|fake| fake.working_set_trims)
}

pub struct TrayIcon;

impl TrayIcon {
    #[expect(
        clippy::unnecessary_wraps,
        reason = "creating a real tray icon can fail"
    )]
    pub fn new(_window: &MainWindow) -> Result<Self, PlatformError> {
        Ok(Self)
    }

    #[expect(clippy::unused_self, reason = "same signature as the real tray icon")]
    pub fn show_status(&self, _hdr_enabled: bool, status: &str) {
        with(|fake| fake.tray_status = status.to_string());
    }
}

pub struct Notifier;

impl Notifier {
    pub fn new(_window: &MainWindow, _directory: PathBuf) -> Self {
        Self
    }

    #[expect(clippy::unused_self, reason = "same signature as the real notifier")]
    pub fn show(&self, notification: &Notification) {
        with(|fake| {
            fake.notifications.push(notification.clone());
            fake.standing.retain(|&other| other != notification.subject);
            fake.standing.push(notification.subject);
        });
    }

    #[expect(clippy::unused_self, reason = "same signature as the real notifier")]
    pub fn take_back(&self, subject: Subject) {
        with(|fake| fake.standing.retain(|&other| other != subject));
    }

    #[expect(clippy::unused_self, reason = "same signature as the real notifier")]
    pub fn clear(&self) {
        with(|fake| fake.has_cleared_notifications = true);
    }
}

pub fn pick_executables() -> Vec<PathBuf> {
    with(|fake| std::mem::take(&mut fake.executables))
}

#[expect(clippy::unnecessary_wraps, reason = "opening a page can fail")]
pub fn open_url(url: &str) -> io::Result<()> {
    with(|fake| fake.opened_urls.push(url.to_string()));
    Ok(())
}

pub fn installed_store_apps() -> anyhow::Result<Vec<InstalledStoreApp>> {
    let apps = with(|fake| fake.store_apps.clone()).context("Access is denied")?;
    let store_app = |(name, icon): FakeStoreApp| InstalledStoreApp {
        package_family_name: format!("{name}_123"),
        app_id: "App".to_string(),
        display_name: name.to_string(),
        publisher: format!("{name} Studio"),
        icon,
    };
    Ok(apps.into_iter().map(store_app).collect())
}

pub fn set_auto_start(enabled: bool) -> io::Result<()> {
    if let Some(error) = with(|fake| fake.auto_start_error) {
        return Err(io::Error::other(error));
    }
    with(|fake| fake.auto_start = Some(enabled));
    Ok(())
}

pub fn trim_working_set() {
    with(|fake| fake.working_set_trims += 1);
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
