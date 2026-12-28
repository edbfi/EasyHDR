//! Every way the application ends: because the user wants that, or to start a new version
//!
//! Exiting in the middle of an update is safe. The question before it only saves the user from
//! doing so by accident. Windows does not wait for it when it shuts down.

use super::SharedLibrary;
use super::platform::{self, Notifier};
use super::quiet::Quiet;
use super::visibility::Visibility;
use super::window_state::Geometry;
use crate::{ExitQuestion, MainWindow, UpdateState, Updates};
use easyhdr::controller::ControllerHandle;
use slint::{ComponentHandle, Timer, Weak};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
use tracing::info;

/// Installing is usually over by then, and not worth opening a hidden window for
const PATIENCE: Duration = Duration::from_secs(1);

pub(super) struct Exit {
    window: Weak<MainWindow>,
    library: SharedLibrary,
    controller: ControllerHandle,
    geometry: Geometry,
    visibility: Rc<Visibility>,
    quiet: Rc<Quiet>,
    notifier: Rc<Notifier>,
    /// Whether the window was only opened for the question
    was_hidden: Cell<bool>,
    /// Whether the process ends as soon as the update is installed
    is_pending: Cell<bool>,
    /// Set if the event loop ends for a new version, to whether the window was open
    restart: Cell<Option<bool>>,
}

impl Exit {
    pub(super) fn connect(
        window: &MainWindow,
        library: &SharedLibrary,
        controller: ControllerHandle,
        geometry: &Geometry,
        visibility: &Rc<Visibility>,
        quiet: &Rc<Quiet>,
        notifier: &Rc<Notifier>,
    ) -> Rc<Self> {
        let exit = Rc::new(Self {
            window: window.as_weak(),
            library: library.clone(),
            controller,
            geometry: geometry.clone(),
            visibility: visibility.clone(),
            quiet: quiet.clone(),
            notifier: notifier.clone(),
            was_hidden: Cell::new(false),
            is_pending: Cell::new(false),
            restart: Cell::new(None),
        });

        let this = exit.clone();
        window.on_exit(move || this.request());
        let question = window.global::<ExitQuestion>();
        let this = exit.clone();
        question.on_stay(move || this.stay());
        let this = exit.clone();
        question.on_leave(move || this.end());
        exit
    }

    /// The user wants to exit.
    fn request(self: &Rc<Self>) {
        let Some(window) = self.window.upgrade() else {
            return self.end();
        };
        if window.global::<ExitQuestion>().get_is_open() {
            // Clicked "Exit" in the tray, without having seen the question
            self.visibility.open();
            return;
        }
        if self.is_pending.get() {
            // The window may have been hidden since it said so
            self.ask(&window);
            return;
        }
        // An installation that nobody has asked for does not begin any more
        self.quiet.forbid();
        match window.global::<Updates>().get_state() {
            UpdateState::Downloading => {
                info!("Asking before the download is interrupted");
                self.ask(&window);
            }
            UpdateState::Installing => {
                info!("Exiting as soon as the update is installed");
                self.is_pending.set(true);
                if window.window().is_visible() {
                    self.ask(&window);
                } else {
                    let this = Rc::downgrade(self);
                    Timer::single_shot(PATIENCE, move || {
                        if let Some(this) = this.upgrade()
                            && this.is_pending.get()
                            && let Some(window) = this.window.upgrade()
                        {
                            this.ask(&window);
                        }
                    });
                }
            }
            _ => self.end(),
        }
    }

    fn ask(&self, window: &MainWindow) {
        self.was_hidden.set(!window.window().is_visible());
        self.visibility.open();
        window.invoke_ask_before_exit();
    }

    fn stay(&self) {
        info!("The user stays");
        if let Some(window) = self.window.upgrade() {
            window.invoke_close_exit_question();
            if self.was_hidden.take() {
                self.visibility.hide(&window);
            }
        }
    }

    /// The executable was not replaced after all.
    ///
    /// Returns whether the process ends, because the user has only waited for that.
    pub(super) fn installation_ended(&self) -> bool {
        let is_pending = self.is_pending.take();
        if is_pending {
            self.end();
        }
        is_pending
    }

    /// The executable is about to be replaced. If the question is open by accident of timing, it
    /// now says that this ends with an exit.
    pub(super) fn installation_began(&self, window: &MainWindow) {
        if window.global::<ExitQuestion>().get_is_open() {
            self.is_pending.set(true);
        }
    }

    /// The executable is replaced. Leave the event loop, so that the new version can take over,
    /// unless the user wants to exit.
    pub(super) fn installed(&self) {
        if self.is_pending.get() {
            return self.end();
        }

        let shows_window = self
            .window
            .upgrade()
            .is_some_and(|window| window.window().is_visible());
        info!("Restarting with the new version");
        self.restart.set(Some(shows_window));
        platform::quit_event_loop();
    }

    /// Whether to start the new version, and then whether to show its window
    pub(super) fn wants_restart(&self) -> Option<bool> {
        self.restart.get()
    }

    /// Save the window position, finish switching HDR off and end the process
    ///
    /// The monitor threads loop forever without a shutdown signal, so quitting the event loop
    /// would not end the process promptly. All other changes are saved as they happen.
    fn end(&self) {
        info!("Exiting");
        self.settle();
        platform::exit();
    }

    /// Everything that has to happen before the process ends
    pub(super) fn settle(&self) {
        self.geometry.save(&self.library);
        self.controller.finish();
        // Last, because nothing important may wait for it
        self.notifier.clear();
    }
}
