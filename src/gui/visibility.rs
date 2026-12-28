//! Showing the window and hiding it in the tray

use super::idle_memory::IdleMemory;
use super::quiet::Quiet;
use super::window_state::Geometry;
use super::{SharedLibrary, app_list, icons, platform};
use crate::MainWindow;
use slint::{CloseRequestResponse, ComponentHandle, PlatformError, Timer, TimerMode, Weak};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
use tracing::{debug, error, warn};

const WATCH_INTERVAL: Duration = Duration::from_millis(50);

/// The window as part of the desktop
///
/// Watches the window while it is visible, because Slint has no callback for moving and
/// minimizing. While it is hidden, there is nothing to watch, and the thread can sleep.
pub(super) struct Visibility {
    window: Weak<MainWindow>,
    library: SharedLibrary,
    geometry: Geometry,
    quiet: Rc<Quiet>,
    idle_memory: IdleMemory,
    watch: Timer,
    was_minimized: Cell<bool>,
    /// Whether the native window has the title bar of `EasyHDR`
    has_title_bar: Cell<bool>,
}

impl Visibility {
    pub(super) fn connect(
        window: &MainWindow,
        library: &SharedLibrary,
        quiet: &Rc<Quiet>,
    ) -> Rc<Self> {
        let visibility = Rc::new(Self {
            window: window.as_weak(),
            library: library.clone(),
            geometry: Geometry::restore(window, library),
            quiet: quiet.clone(),
            idle_memory: IdleMemory::default(),
            watch: Timer::default(),
            was_minimized: Cell::new(false),
            has_title_bar: Cell::new(false),
        });

        let this = visibility.clone();
        window.on_open(move || this.open());
        let this = visibility.clone();
        window.on_title_bar_color_changed(move || this.with_window(Self::style_title_bar));
        let this = visibility.clone();
        window.window().on_close_requested(move || {
            this.with_window(Self::close);
            CloseRequestResponse::KeepWindowShown
        });
        visibility
    }

    /// Leave the window in the tray at first
    pub(super) fn stay_hidden(&self) {
        debug!("Starting minimized to tray");
        self.with_window(|this, window| this.idle_memory.window_disappeared(window));
    }

    /// Show the window for the first time
    pub(super) fn show(self: &Rc<Self>) -> Result<(), PlatformError> {
        let Some(window) = self.window.upgrade() else {
            return Ok(());
        };
        window.show()?;
        self.idle_memory.window_appeared();
        self.quiet.set_window_hidden(false);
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
    pub(super) fn open(self: &Rc<Self>) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        debug!("Opening the window");
        // Before anything that takes time, so that no update gets in between
        self.quiet.set_window_hidden(false);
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

    /// Let the window open in the same place the next time
    pub(super) fn save_geometry(&self) {
        self.geometry.save(&self.library);
    }

    /// See whether the user moved or minimized the window
    fn look(&self, window: &MainWindow) {
        self.geometry.remember(window);
        if !self.has_title_bar.get() {
            self.style_title_bar(window);
        }

        let is_minimized = window.window().is_minimized();
        if self.was_minimized.replace(is_minimized) == is_minimized {
            return;
        }
        if !is_minimized {
            self.idle_memory.window_appeared();
        } else if self
            .library
            .read(|config| config.preferences.minimize_to_tray_on_minimize)
        {
            self.hide(window);
        } else {
            self.idle_memory.window_disappeared(window);
        }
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
            .read(|config| config.preferences.minimize_to_tray_on_close);
        if stays_in_tray {
            self.hide(window);
        } else {
            window.invoke_exit();
        }
    }

    /// Hide the window and free its icons, while monitoring continues in the background
    pub(super) fn hide(&self, window: &MainWindow) {
        debug!("Hiding the window in the tray");
        // Nobody would see it
        window.invoke_close_exit_question();
        if let Err(e) = window.hide() {
            warn!("Failed to hide window: {e}");
        }
        self.watch.stop();
        self.quiet.set_window_hidden(true);
        icons::release(&self.library);
        self.idle_memory.window_disappeared(window);
    }

    fn with_window(&self, action: impl FnOnce(&Self, &MainWindow)) {
        if let Some(window) = self.window.upgrade() {
            action(self, &window);
        }
    }
}

#[cfg(test)]
mod tests;
