//! The complete window on a testing backend, with the tests in the place of the controller

use super::platform::{Notifier, TrayIcon};
use super::quiet::Quiet;
use super::visibility::Visibility;
use super::window_state::Geometry;
use super::{SharedLibrary, gui_controller, state_sync, updates};
use crate::MainWindow;
use easyhdr::app_dirs::AppDirs;
use easyhdr::config::{AppConfig, ConfigFile, ConfigStore, MonitoredApp, UwpApp, Win32App};
use easyhdr::controller::{AppState, ControllerHandle};
use easyhdr::hdr::{DisplayId, DisplayState};
use easyhdr::icons::{Icon, IconStore};
use easyhdr::library::AppLibrary;
use easyhdr::monitor::WatchList;
use easyhdr::update::{Command, UpdateStatus, UpdaterHandle};
use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementRoot};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, Global, LogicalPosition, LogicalSize, SharedString};
use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::Duration;
use tempfile::{TempDir, tempdir};
use uuid::Uuid;

const INTERACTIVE: [AccessibleRole; 6] = [
    AccessibleRole::Button,
    AccessibleRole::Checkbox,
    AccessibleRole::Slider,
    AccessibleRole::Switch,
    AccessibleRole::Tab,
    AccessibleRole::TextInput,
];

/// Enabled program without an icon
pub fn program(name: &str) -> MonitoredApp {
    MonitoredApp::Win32(Win32App {
        id: Uuid::new_v4(),
        display_name: name.to_string(),
        exe_path: format!("{name}.exe").into(),
        process_name: name.to_lowercase(),
        enabled: true,
    })
}

pub fn store_app(name: &str) -> MonitoredApp {
    MonitoredApp::Uwp(UwpApp::new(name, format!("{name}_123"), "App"))
}

/// Icon with the same value everywhere
pub fn icon(value: u8) -> Icon {
    Icon::from_rgba(&[value; Icon::BYTES]).unwrap()
}

/// Library with its files in `dir`. Nothing watches the applications.
pub fn library(dir: &TempDir, monitored_apps: Vec<MonitoredApp>) -> AppLibrary {
    let dirs = AppDirs::at(dir.path().join("EasyHDR"));
    let config = AppConfig {
        monitored_apps,
        ..AppConfig::default()
    };
    AppLibrary::new(
        ConfigStore::new(ConfigFile::new(dirs.config_file()), config),
        IconStore::new(dirs.icon_cache()),
        Arc::new(WatchList::new(mpsc::channel().0)),
    )
}

/// Display of unknown size. `hdr_on` is `None` for one without HDR.
pub fn display(name: &str, hdr_on: Option<bool>) -> DisplayState {
    DisplayState {
        id: DisplayId::default(),
        name: name.to_string(),
        resolution: None,
        supports_hdr: hdr_on.is_some(),
        hdr_on: Some(hdr_on == Some(true)),
    }
}

/// State while no app runs, with an HDR display and another one
pub fn state(hdr_enabled: bool) -> AppState {
    AppState {
        hdr_enabled,
        hdr_available: true,
        displays: vec![
            display("OLED 34", Some(hdr_enabled)),
            display("Office 24", None),
        ],
        active_apps: HashSet::new(),
        show_hdr_available_notification: false,
        show_no_hdr_warning: false,
    }
}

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
    visibility: Rc<Visibility>,
    states: mpsc::Sender<AppState>,
    statuses: mpsc::Sender<UpdateStatus>,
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

        let window = MainWindow::new().unwrap();
        let geometry = Geometry::restore(&window, &library);
        let (command_sender, commands) = mpsc::channel();
        let updater = UpdaterHandle::new(command_sender);
        let quiet = Rc::new(Quiet::new(updater.clone()));
        let notifier = Rc::new(Notifier::new(&window, dir.path().into()));
        let (visibility, exit) = gui_controller::connect(
            &window, &library, controller, &updater, &geometry, &quiet, &notifier,
        );
        let tray_icon = TrayIcon::new(&window).unwrap();
        let (states, state_receiver) = mpsc::channel();
        state_sync::connect(
            &window,
            &library,
            tray_icon,
            &notifier,
            &quiet,
            state_receiver,
        );
        let (statuses, status_receiver) = mpsc::channel();
        updates::connect(
            &window,
            &library,
            &updater,
            &exit,
            &notifier,
            &quiet,
            status_receiver,
        );

        let mut test = Self {
            window,
            library,
            visibility,
            states,
            statuses,
            commands,
            dir,
        };
        test.visibility.show().unwrap();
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

    /// The icon of an application as it is on the disk
    pub fn saved_icon(&self, app: &MonitoredApp) -> Option<Icon> {
        let icons = IconStore::new(self.dirs().icon_cache());
        icons.load(std::slice::from_ref(app));
        icons.get(app.id())
    }

    fn dirs(&self) -> AppDirs {
        AppDirs::at(self.dir.path().join("EasyHDR"))
    }

    pub fn resize(&self, width: f32, height: f32) {
        self.window
            .window()
            .set_size(LogicalSize::new(width, height));
        elapse(Duration::from_millis(1));
    }

    pub fn receive(&mut self, state: AppState) {
        self.states.send(state).unwrap();
        self.settle();
    }

    /// Do what the updater does when it has something to say
    pub fn update(&mut self, status: UpdateStatus) {
        self.statuses.send(status).unwrap();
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
        // Without an event loop, nothing else announces the states
        self.window.invoke_states_arrived();
        self.window.invoke_update_statuses_arrived();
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
