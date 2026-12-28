//! Whether an update could install itself now without disturbing anybody

use easyhdr::update::{Command, UpdaterHandle};
use std::cell::Cell;

/// Tells the updater when the window is hidden and no app needs HDR
pub(super) struct Quiet {
    updater: UpdaterHandle,
    is_hidden: Cell<bool>,
    /// Unknown until the first state arrives
    is_idle: Cell<bool>,
    last_told: Cell<bool>,
}

impl Quiet {
    /// The window is hidden at first.
    pub(super) fn new(updater: UpdaterHandle) -> Self {
        Self {
            updater,
            is_hidden: Cell::new(true),
            is_idle: Cell::new(false),
            last_told: Cell::new(false),
        }
    }

    pub(super) fn set_window_hidden(&self, is_hidden: bool) {
        self.is_hidden.set(is_hidden);
        self.tell();
    }

    /// Whether no app needs HDR
    pub(super) fn is_idle(&self) -> bool {
        self.is_idle.get()
    }

    pub(super) fn set_idle(&self, is_idle: bool) {
        self.is_idle.set(is_idle);
        self.tell();
    }

    /// Not quiet until the window is hidden the next time
    pub(super) fn forbid(&self) {
        self.set_window_hidden(false);
    }

    fn tell(&self) {
        let is_quiet = self.is_hidden.get() && self.is_idle.get();
        if self.last_told.replace(is_quiet) != is_quiet {
            self.updater.send(Command::SetQuiet(is_quiet));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn only_a_hidden_window_without_running_apps_is_quiet() {
        let (sender, commands) = mpsc::channel();
        let quiet = Quiet::new(UpdaterHandle::new(sender));
        let sent = || commands.try_iter().collect::<Vec<_>>();

        quiet.set_window_hidden(true);
        assert_eq!(sent(), []);
        quiet.set_idle(true);
        quiet.set_idle(true);
        assert_eq!(sent(), [Command::SetQuiet(true)]);
        quiet.set_window_hidden(false);
        quiet.set_idle(false);
        quiet.set_window_hidden(true);
        assert_eq!(sent(), [Command::SetQuiet(false)]);
        quiet.set_idle(true);
        assert_eq!(sent(), [Command::SetQuiet(true)]);
    }
}
