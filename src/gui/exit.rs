//! Every way the application ends: because the user wants that, or to start a new version
//!
//! Exiting in the middle of an update is safe. The question before it only saves the user from
//! doing so by accident. Windows does not wait for it when it shuts down.

use super::platform;
use super::quiet::Quiet;
use super::visibility::Visibility;
use crate::{ExitQuestion, MainWindow, UpdateState, Updates};
use slint::{ComponentHandle, Timer, Weak};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
use tracing::info;

/// Installing is usually over by then, and not worth opening a hidden window for
const PATIENCE: Duration = Duration::from_secs(1);

/// Why the event loop has ended
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// The application exits
    Exit,
    /// A new version is to take over
    Restart {
        /// Whether the window was open
        shows_window: bool,
    },
}

/// How far the application is on its way to the end
#[derive(Clone, Copy)]
enum Stage {
    /// Nobody wants it to end
    Running,
    /// The user has to say whether to interrupt an update
    Asking {
        /// Whether the window was only opened for the question
        was_hidden: bool,
    },
    /// The process ends as soon as the update is installed
    Finishing,
    /// The event loop ends for a new version
    Restarting { shows_window: bool },
}

pub(super) struct Exit {
    window: Weak<MainWindow>,
    visibility: Rc<Visibility>,
    quiet: Rc<Quiet>,
    /// Everything that has to happen before the process ends
    settle: Box<dyn Fn()>,
    stage: Cell<Stage>,
}

impl Exit {
    pub(super) fn connect(
        window: &MainWindow,
        visibility: &Rc<Visibility>,
        quiet: &Rc<Quiet>,
        settle: impl Fn() + 'static,
    ) -> Rc<Self> {
        let exit = Rc::new(Self {
            window: window.as_weak(),
            visibility: visibility.clone(),
            quiet: quiet.clone(),
            settle: Box::new(settle),
            stage: Cell::new(Stage::Running),
        });

        let this = exit.clone();
        window.on_exit(move || this.request());
        let question = window.global::<ExitQuestion>();
        let this = exit.clone();
        question.on_stay(move || this.stay());
        let this = exit.clone();
        question.on_leave(move || this.end());
        let this = exit.clone();
        question.on_closed(move || {
            if let Stage::Asking { .. } = this.stage.get() {
                this.stage.set(Stage::Running);
            }
        });
        exit
    }

    /// The user wants to exit.
    fn request(self: &Rc<Self>) {
        let Some(window) = self.window.upgrade() else {
            return self.end();
        };
        match self.stage.get() {
            Stage::Running => {}
            // Clicked "Exit" in the tray, without having seen the question
            Stage::Asking { .. } => return self.visibility.open(),
            // The window may have been hidden since it said so
            Stage::Finishing => return self.show_question(&window),
            Stage::Restarting { .. } => return,
        }
        // An installation that nobody has asked for does not begin any more
        self.quiet.forbid();
        let is_visible = window.window().is_visible();
        match window.global::<Updates>().get_state() {
            UpdateState::Downloading => {
                info!("Asking before the download is interrupted");
                self.stage.set(Stage::Asking {
                    was_hidden: !is_visible,
                });
                self.show_question(&window);
            }
            UpdateState::Installing => {
                info!("Exiting as soon as the update is installed");
                self.stage.set(Stage::Finishing);
                if is_visible {
                    self.show_question(&window);
                } else {
                    let this = Rc::downgrade(self);
                    Timer::single_shot(PATIENCE, move || {
                        if let Some(this) = this.upgrade()
                            && let Some(window) = this.window.upgrade()
                        {
                            this.show_question(&window);
                        }
                    });
                }
            }
            _ => self.end(),
        }
    }

    /// Open the window with the dialog that asks, or that says why exiting takes a moment.
    fn show_question(&self, window: &MainWindow) {
        self.visibility.open();
        window.invoke_ask_before_exit();
    }

    fn stay(&self) {
        info!("The user stays");
        if let Stage::Asking { was_hidden } = self.stage.get()
            && let Some(window) = self.window.upgrade()
        {
            window.invoke_close_exit_question();
            if was_hidden {
                self.visibility.hide(&window);
            }
        }
    }

    /// The executable is about to be replaced. If the question is open by accident of timing, it
    /// now says that this ends with an exit.
    pub(super) fn installation_began(&self) {
        if let Stage::Asking { .. } = self.stage.get() {
            self.stage.set(Stage::Finishing);
        }
    }

    /// The executable was not replaced after all.
    ///
    /// Returns whether the process ends, because the user has only waited for that.
    pub(super) fn installation_ended(&self) -> bool {
        self.end_if_finishing()
    }

    /// The executable is replaced. Leave the event loop, so that the new version can take over,
    /// unless the user wants to exit.
    pub(super) fn installed(&self) {
        if self.end_if_finishing() {
            return;
        }

        let shows_window = self
            .window
            .upgrade()
            .is_some_and(|window| window.window().is_visible());
        info!("Restarting with the new version");
        self.stage.set(Stage::Restarting { shows_window });
        platform::quit_event_loop();
    }

    /// Why the event loop has ended
    pub(super) fn ending(&self) -> Ending {
        match self.stage.get() {
            Stage::Restarting { shows_window } => Ending::Restart { shows_window },
            _ => Ending::Exit,
        }
    }

    /// End the process if the user has only waited for the installation, and return whether that is
    /// so.
    fn end_if_finishing(&self) -> bool {
        let is_finishing = matches!(self.stage.get(), Stage::Finishing);
        if is_finishing {
            self.end();
        }
        is_finishing
    }

    /// End the process
    ///
    /// The monitor threads loop forever without a shutdown signal, so quitting the event loop
    /// would not end the process promptly. All other changes are saved as they happen.
    fn end(&self) {
        info!("Exiting");
        self.settle();
        platform::exit();
    }

    pub(super) fn settle(&self) {
        (self.settle)();
    }
}

#[cfg(test)]
mod tests;
