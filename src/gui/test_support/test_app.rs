//! The complete window on a testing backend, with the tests in the place of the controller

use super::{dirs_in, library, state};
use crate::gui::inbox::Sinks;
use crate::gui::{GuiController, SharedLibrary, platform, store_app_picker};
use crate::{Apps, Display, HdrStatus, MainWindow, Notice};
use easyhdr::app_dirs::AppDirs;
use easyhdr::config::{AppConfig, ConfigFile, MonitoredApp, UserPreferences};
use easyhdr::controller::{AppState, ControllerHandle};
use easyhdr::icons::{Icon, IconCache, IconStore};
use easyhdr::update::{Command, UpdateStatus, UpdaterHandle};
use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementRoot};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, Global, LogicalPosition, LogicalSize, Model, SharedString};
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::Duration;
use tempfile::{TempDir, tempdir};

pub const SECOND: Duration = Duration::from_secs(1);
/// The tabs of the settings
pub const TABS: [&str; 3] = ["General", "Notifications", "Updates"];

const INTERACTIVE: [AccessibleRole; 6] = [
    AccessibleRole::Button,
    AccessibleRole::Checkbox,
    AccessibleRole::Slider,
    AccessibleRole::Switch,
    AccessibleRole::Tab,
    AccessibleRole::TextInput,
];

pub fn elapse(duration: Duration) {
    i_slint_backend_testing::mock_elapsed_time(duration);
}

fn init_backend() {
    thread_local! {
        static INITIALIZED: Cell<bool> = const { Cell::new(false) };
    }
    if !INITIALIZED.replace(true) {
        i_slint_backend_testing::init_no_event_loop();
    }
}

pub struct TestApp {
    pub window: MainWindow,
    pub library: SharedLibrary,
    pub sinks: Sinks,
    commands: mpsc::Receiver<Command>,
    dir: TempDir,
}

impl TestApp {
    pub fn new(apps: Vec<MonitoredApp>) -> Self {
        init_backend();
        Self::on_current_backend(apps)
    }

    pub fn on_current_backend(apps: Vec<MonitoredApp>) -> Self {
        let dir = tempdir().unwrap();
        let library = Arc::new(library(&dir, apps));
        // There is no controller that the window would have to wait for when it exits
        let controller = ControllerHandle::new(mpsc::channel().0);

        let (command_sender, commands) = mpsc::channel();
        let (gui, sinks) = GuiController::new(
            library.clone(),
            controller,
            UpdaterHandle::new(command_sender),
            &dirs_in(&dir),
        )
        .unwrap();
        gui.visibility.show().unwrap();

        let mut test = Self {
            window: gui.window,
            library,
            sinks,
            commands,
            dir,
        };
        test.resize(660.0, 660.0);
        test.receive(state(false));
        test
    }

    pub fn global<'a, T: Global<'a, MainWindow>>(&'a self) -> T {
        self.window.global::<T>()
    }

    /// An existing file that can be added as a program
    pub fn executable(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, "").unwrap();
        path
    }

    /// Make every attempt to save the configuration fail
    pub fn block_saving(&self) {
        let dirs = self.dirs();
        if dirs.root().exists() {
            std::fs::remove_dir_all(dirs.root()).unwrap();
        }
        std::fs::write(dirs.root(), "").unwrap();
    }

    /// The configuration as it is on the disk
    pub fn saved_config(&self) -> AppConfig {
        ConfigFile::new(self.dirs().config_file()).load().unwrap()
    }

    /// Load an icon for an application that has none
    pub fn give_icon(&self, app: &MonitoredApp, icon: &Icon) {
        let cache = IconCache::new(self.dirs().icon_cache());
        cache.save_icon(app.id(), icon).unwrap();
        self.library.load_icons();
    }

    /// The icon of an application as it is on the disk
    pub fn saved_icon(&self, app: &MonitoredApp) -> Option<Icon> {
        let icons = IconStore::new(self.dirs().icon_cache());
        icons.load(std::slice::from_ref(app));
        icons.get(app.id())
    }

    fn dirs(&self) -> AppDirs {
        dirs_in(&self.dir)
    }

    pub fn resize(&self, width: f32, height: f32) {
        self.window
            .window()
            .set_size(LogicalSize::new(width, height));
        elapse(Duration::from_millis(1));
    }

    pub fn receive(&mut self, state: AppState) {
        (self.sinks.state)(state);
        self.settle();
    }

    /// Do what the updater does when it has something to say
    pub fn update(&mut self, status: UpdateStatus) {
        (self.sinks.update_status)(status);
        self.settle();
    }

    /// What the updater was told since the last time, except whether it is quiet
    pub fn commands(&self) -> Vec<Command> {
        self.commands
            .try_iter()
            .filter(|command| !matches!(command, Command::SetQuiet(_)))
            .collect()
    }

    /// Let everything happen that follows from the last action
    pub fn settle(&mut self) {
        elapse(Duration::from_millis(1));
        // Without an event loop, nothing else announces the reports
        self.window.invoke_reports_arrived();
        elapse(Duration::from_millis(1));
    }

    /// Everything the user can operate, in dialogs too
    pub fn controls(&self) -> Vec<ElementHandle> {
        self.elements(|element| {
            element
                .accessible_role()
                .is_some_and(|role| INTERACTIVE.contains(&role))
        })
    }

    fn elements(&self, matches: impl Fn(&ElementHandle) -> bool + 'static) -> Vec<ElementHandle> {
        self.window
            .root_element()
            .query_descendants()
            .match_predicate(matches)
            .find_all()
    }

    pub fn find(&self, label: &str) -> Option<ElementHandle> {
        self.controls()
            .into_iter()
            .find(|control| control.accessible_label().is_some_and(|l| l == label))
    }

    pub fn control(&self, label: &str) -> ElementHandle {
        self.find(label).unwrap_or_else(|| {
            let labels: Vec<_> = self
                .controls()
                .iter()
                .filter_map(ElementHandle::accessible_label)
                .collect();
            panic!("no control {label:?} among {labels:?}")
        })
    }

    pub fn is_enabled(&self, label: &str) -> bool {
        self.control(label).accessible_enabled() == Some(true)
    }

    pub fn is_selected(&self, label: &str) -> bool {
        self.control(label).accessible_item_selected() == Some(true)
    }

    pub fn is_checked(&self, label: &str) -> bool {
        self.control(label).accessible_checked() == Some(true)
    }

    /// Whether `text` is somewhere in the window
    pub fn shows(&self, text: &str) -> bool {
        let text = text.to_string();
        !self
            .elements(move |element| element.accessible_label().is_some_and(|l| l == text))
            .is_empty()
    }

    pub fn click(&mut self, label: &str) {
        self.control(label)
            .mock_single_click(PointerEventButton::Left);
        self.settle();
    }

    /// Click `(x, y)` logical pixels away from the center of a control
    pub fn click_beside(&mut self, label: &str, x: f32, y: f32) {
        let control = self.control(label);
        let (origin, size) = (control.absolute_position(), control.size());
        let position = LogicalPosition::new(
            origin.x + size.width / 2.0 + x,
            origin.y + size.height / 2.0 + y,
        );
        let button = PointerEventButton::Left;
        let window = self.window.window();
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        elapse(Duration::from_millis(50));
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
        self.settle();
    }

    pub fn press(&mut self, key: Key) {
        self.press_keys(&[key.into()]);
    }

    /// Press keys together
    pub fn press_keys(&mut self, keys: &[SharedString]) {
        let window = self.window.window();
        for text in keys.iter().cloned() {
            window.dispatch_event(WindowEvent::KeyPressed { text });
        }
        for text in keys.iter().rev().cloned() {
            window.dispatch_event(WindowEvent::KeyReleased { text });
        }
        self.settle();
    }

    pub fn type_text(&mut self, text: &str) {
        for character in text.chars() {
            self.press_keys(&[character.into()]);
        }
    }
}

pub fn listed(test: &TestApp) -> Vec<String> {
    let list = test.global::<Apps>().get_list();
    list.iter().map(|app| app.display_name.into()).collect()
}

pub fn displays(test: &TestApp) -> Vec<Display> {
    test.global::<HdrStatus>().get_displays().iter().collect()
}

pub fn notice(test: &TestApp) -> String {
    test.global::<Notice>().get_text().into()
}

/// Open the picker, with the search for apps finished
pub fn open_picker(test: &mut TestApp) {
    test.click("Add Store app");
    store_app_picker::show_found(
        &test.window,
        &test.library,
        platform::installed_store_apps(),
    );
    test.settle();
}

pub fn prefer(test: &TestApp, change: impl FnOnce(&mut UserPreferences)) {
    test.library.update_preferences(change).unwrap();
}

/// Let closing the window keep the app in the tray, and close it
pub fn hide(test: &mut TestApp) {
    prefer(test, |preferences| {
        preferences.minimize_to_tray_on_close = true;
    });
    close(test);
    assert!(!is_open(test));
}

pub fn close(test: &mut TestApp) {
    let window = test.window.clone_strong();
    window.window().dispatch_event(WindowEvent::CloseRequested);
    test.settle();
}

pub fn exit_from_tray(test: &mut TestApp) {
    test.window.invoke_exit();
    test.settle();
}

pub fn is_open(test: &TestApp) -> bool {
    test.window.window().is_visible()
}
