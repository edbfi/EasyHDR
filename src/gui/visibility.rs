//! Showing the window, hiding it in the tray and exiting

use super::window_state::Geometry;
use super::{SharedLibrary, app_list, icons, platform};
use crate::MainWindow;
use easyhdr::controller::ControllerHandle;
use slint::{CloseRequestResponse, ComponentHandle, PlatformError, Timer, TimerMode, Weak};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
use tracing::{error, info, warn};

const WATCH_INTERVAL: Duration = Duration::from_millis(50);

/// The window as part of the desktop
///
/// Watches the window while it is visible, because Slint has no callback for moving and
/// minimizing. While it is hidden, there is nothing to watch, and the thread can sleep.
pub(super) struct Visibility {
    window: Weak<MainWindow>,
    library: SharedLibrary,
    controller: ControllerHandle,
    geometry: Geometry,
    watch: Timer,
    was_minimized: Cell<bool>,
    /// Whether the native window has the title bar of `EasyHDR`
    has_title_bar: Cell<bool>,
}

impl Visibility {
    pub(super) fn connect(
        window: &MainWindow,
        library: &SharedLibrary,
        controller: ControllerHandle,
        geometry: &Geometry,
    ) -> Rc<Self> {
        let visibility = Rc::new(Self {
            window: window.as_weak(),
            library: library.clone(),
            controller,
            geometry: geometry.clone(),
            watch: Timer::default(),
            was_minimized: Cell::new(false),
            has_title_bar: Cell::new(false),
        });

        let this = visibility.clone();
        window.on_open(move || this.open());
        let this = visibility.clone();
        window.on_exit(move || this.exit());
        let this = visibility.clone();
        window.on_title_bar_color_changed(move || this.with_window(Self::style_title_bar));
        let this = visibility.clone();
        window.window().on_close_requested(move || {
            this.with_window(Self::close);
            CloseRequestResponse::KeepWindowShown
        });
        visibility
    }

    /// Show the window for the first time
    pub(super) fn show(self: &Rc<Self>) -> Result<(), PlatformError> {
        let Some(window) = self.window.upgrade() else {
            return Ok(());
        };
        window.show()?;
        self.style_title_bar(&window);

        let this = Rc::downgrade(self);
        self.watch
            .start(TimerMode::Repeated, WATCH_INTERVAL, move || {
                if let Some(this) = this.upgrade() {
                    this.with_window(Self::look);
                }
            });
        Ok(())
    }

    /// Bring the window back from the tray, or to the front
    fn open(self: &Rc<Self>) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        info!("Opening the window");
        if !window.window().is_visible() {
            icons::load(&self.library);
            app_list::refresh(&window, &self.library);
        }
        if let Err(e) = self.show() {
            error!("Failed to show the window: {e}");
        }
        // Hidden by its minimize button, it would come back minimized
        window.window().set_minimized(false);
        platform::bring_to_front(&window);
        window.window().request_redraw();
    }

    /// See whether the user moved or minimized the window
    fn look(&self, window: &MainWindow) {
        self.geometry.remember(window);
        if !self.has_title_bar.get() {
            self.style_title_bar(window);
        }

        let is_minimized = window.window().is_minimized();
        if is_minimized
            && !self.was_minimized.get()
            && self
                .library
                .config
                .read(|config| config.preferences.minimize_to_tray_on_minimize)
        {
            self.hide(window);
        }
        self.was_minimized.set(is_minimized);
    }

    /// The native window only exists once the event loop is running, so this may be too early
    fn style_title_bar(&self, window: &MainWindow) {
        let color = window.get_title_bar_color();
        self.has_title_bar
            .set(platform::style_title_bar(window, color));
    }

    fn close(&self, window: &MainWindow) {
        self.geometry.remember(window);
        let stays_in_tray = self
            .library
            .config
            .read(|config| config.preferences.minimize_to_tray_on_close);
        if stays_in_tray {
            self.hide(window);
        } else {
            self.exit();
        }
    }

    /// Hide the window and free its icons, while monitoring continues in the background
    fn hide(&self, window: &MainWindow) {
        info!("Hiding the window in the tray");
        if let Err(e) = window.hide() {
            warn!("Failed to hide window: {e}");
        }
        self.watch.stop();
        icons::release(&self.library);
    }

    /// Save the window position, finish switching HDR off and end the process
    ///
    /// The monitor threads loop forever without a shutdown signal, so quitting the event loop
    /// would not end the process promptly. All other changes are saved as they happen.
    fn exit(&self) {
        info!("Exiting");
        self.geometry.save(&self.library);
        self.controller.finish();
        platform::exit();
    }

    fn with_window(&self, action: impl FnOnce(&Self, &MainWindow)) {
        if let Some(window) = self.window.upgrade() {
            action(self, &window);
        }
    }
}
