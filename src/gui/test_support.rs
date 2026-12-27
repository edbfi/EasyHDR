//! The complete window on a testing backend, with a real controller that has no displays

#[path = "../../crates/core/src/test_utils.rs"]
mod test_utils;

use super::platform::TrayIcon;
use super::visibility::Visibility;
use super::window_state::Geometry;
use super::{SharedController, gui_controller, state_sync};
use crate::MainWindow;
use easyhdr::config::{AppConfig, ConfigManager, MonitoredApp, UwpApp, Win32App};
use easyhdr::controller::{AppController, AppState};
use easyhdr::hdr::{DisplayState, NullHdrControl};
use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementRoot};
use parking_lot::Mutex;
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, Global, LogicalPosition, LogicalSize, SharedString};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::Duration;
use tempfile::TempDir;
use test_utils::{AppdataGuard, create_test_dir};
use uuid::Uuid;

const INTERACTIVE: [AccessibleRole; 5] = [
    AccessibleRole::Button,
    AccessibleRole::Checkbox,
    AccessibleRole::Slider,
    AccessibleRole::Switch,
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
        icon_data: None,
    })
}

pub fn store_app(name: &str) -> MonitoredApp {
    MonitoredApp::Uwp(UwpApp {
        id: Uuid::new_v4(),
        display_name: name.to_string(),
        package_family_name: format!("{name}_123"),
        app_id: "App".to_string(),
        enabled: true,
        icon_data: None,
    })
}

pub fn store_app_with_icon(name: &str, value: u8) -> MonitoredApp {
    let mut app = store_app(name);
    if let MonitoredApp::Uwp(app) = &mut app {
        app.icon_data = Some(icon(value));
    }
    app
}

/// 32x32 RGBA, with the same value everywhere
pub fn icon(value: u8) -> Vec<u8> {
    vec![value; 32 * 32 * 4]
}

/// Display of unknown size. `hdr_on` is `None` for one without HDR.
pub fn display(name: &str, hdr_on: Option<bool>) -> DisplayState {
    DisplayState {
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
        active_apps: Vec::new(),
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
    pub controller: SharedController,
    visibility: Rc<Visibility>,
    states: mpsc::SyncSender<AppState>,
    _appdata: AppdataGuard,
    dir: TempDir,
}

impl TestApp {
    pub fn new(apps: Vec<MonitoredApp>) -> Self {
        init_backend();
        Self::on_current_backend(apps)
    }

    pub fn on_current_backend(apps: Vec<MonitoredApp>) -> Self {
        let dir = create_test_dir();
        let appdata = AppdataGuard::new(&dir);

        let config = AppConfig {
            monitored_apps: apps,
            ..AppConfig::default()
        };
        let (states, state_receiver) = mpsc::sync_channel(32);
        let controller = Arc::new(Mutex::new(AppController::new(
            config,
            states.clone(),
            // Without an event loop, nothing has to wake it up
            mpsc::sync_channel(1).0,
            Arc::default(),
            Box::new(NullHdrControl::default()),
        )));

        let window = MainWindow::new().unwrap();
        let geometry = Geometry::restore(&window, &controller);
        let visibility = gui_controller::connect(&window, &controller, &geometry);
        let tray_icon = TrayIcon::new(&window).unwrap();
        state_sync::connect(&window, &controller, tray_icon, state_receiver);

        let mut test = Self {
            window,
            controller,
            visibility,
            states,
            _appdata: appdata,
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
        let directory = self.dir.path().join("EasyHDR");
        if directory.exists() {
            std::fs::remove_dir_all(&directory).unwrap();
        }
        std::fs::write(directory, "").unwrap();
    }

    /// The configuration as it is on the disk
    #[expect(
        clippy::unused_self,
        reason = "`APPDATA` only points to it while this exists"
    )]
    pub fn saved_config(&self) -> AppConfig {
        ConfigManager::load().unwrap()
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

    /// Let everything happen that follows from the last action
    pub fn settle(&mut self) {
        elapse(Duration::from_millis(1));
        // Without an event loop, nothing else announces the states
        self.window.invoke_states_arrived();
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

    /// Turn the mouse wheel in the middle of the window
    pub fn scroll_down(&mut self) {
        let window = self.window.window();
        let size = window.size().to_logical(window.scale_factor());
        window.dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(size.width / 2.0, size.height / 2.0),
            delta_x: 0.0,
            delta_y: -1000.0,
        });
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
