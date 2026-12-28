//! Keeping the working set small while nobody sees the window

use super::platform;
use crate::MainWindow;
use slint::{ComponentHandle, Timer, TimerMode};
use std::time::Duration;

/// Long enough for everything that happens at startup, and for a user who wants the window back at
/// once
const DELAY: Duration = Duration::from_secs(5);

/// Waits until the window has been out of sight for a while
///
/// Little of what the window needed is used in the background, and only that comes back.
#[derive(Default)]
pub(super) struct IdleMemory {
    timer: Timer,
}

impl IdleMemory {
    pub(super) fn window_disappeared(&self, window: &MainWindow) {
        let window = window.as_weak();
        self.timer.start(TimerMode::SingleShot, DELAY, move || {
            // `Visibility` may not have looked since the window came back
            if window.upgrade().is_some_and(|window| !is_in_sight(&window)) {
                platform::trim_working_set();
            }
        });
    }

    pub(super) fn window_appeared(&self) {
        self.timer.stop();
    }
}

fn is_in_sight(window: &MainWindow) -> bool {
    window.window().is_visible() && !window.window().is_minimized()
}
