//! Applies application state to the window and the tray icon

use super::platform::{self, TrayIcon};
use super::{SharedController, app_list, icons, read_config, visibility};
use crate::MainWindow;
use easyhdr::controller::AppState;
use slint::{ComponentHandle, Weak};
use std::sync::mpsc;
use tracing::{debug, info, warn};

const NO_HDR_DISPLAYS: &str = "No HDR-capable displays detected. HDR toggling will not work until an HDR display is connected.";
const HDR_DISPLAYS_AVAILABLE: &str = "HDR displays detected! HDR toggling is now available.";

/// Move states from the controller's bounded channel to an unbounded one
///
/// The controller blocks on a full channel while its lock is held, and the GUI thread needs that
/// lock too. Draining the channel on a separate thread keeps the two from deadlocking.
pub(super) fn forward_states(states: mpsc::Receiver<AppState>) -> mpsc::Receiver<AppState> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for state in states {
            if sender.send(state).is_err() {
                break;
            }
        }
        info!("State synchronization thread stopped");
    });
    receiver
}

/// Work the GUI thread does on every timer tick
pub(super) struct UiPump {
    window: Weak<MainWindow>,
    controller: SharedController,
    tray_icon: TrayIcon,
    states: mpsc::Receiver<AppState>,
    was_visible: bool,
    was_minimized: bool,
    hdr_enabled: Option<bool>,
}

impl UiPump {
    pub(super) fn new(
        window: &MainWindow,
        controller: &SharedController,
        tray_icon: TrayIcon,
        states: mpsc::Receiver<AppState>,
    ) -> Self {
        Self {
            window: window.as_weak(),
            controller: controller.clone(),
            tray_icon,
            states,
            was_visible: true,
            was_minimized: false,
            hdr_enabled: None,
        }
    }

    pub(super) fn tick(&mut self) {
        let Some(window) = self.window.upgrade() else {
            warn!("Window no longer exists, skipping UI update");
            return;
        };
        self.track_visibility(&window);
        while let Ok(state) = self.states.try_recv() {
            self.apply_state(&window, &state);
        }
    }

    /// Detect showing and minimizing by polling, because Slint has no callback for either
    fn track_visibility(&mut self, window: &MainWindow) {
        let is_visible = window.window().is_visible();
        if is_visible && !self.was_visible {
            info!("Window shown, reloading icons");
            icons::reload(&self.controller);
            app_list::refresh(window, &self.controller);
        }
        self.was_visible = is_visible;

        let is_minimized = window.window().is_minimized();
        if is_minimized
            && !self.was_minimized
            && read_config(&self.controller, |c| {
                c.preferences.minimize_to_tray_on_minimize
            })
        {
            visibility::minimize_to_tray(window, &self.controller);
        }
        self.was_minimized = is_minimized;
    }

    fn apply_state(&mut self, window: &MainWindow, state: &AppState) {
        debug!("Applying state update: {state:?}");
        window.set_hdr_enabled(state.hdr_enabled);
        app_list::refresh(window, &self.controller);

        let previous = self.hdr_enabled.replace(state.hdr_enabled);
        if previous != Some(state.hdr_enabled) {
            self.tray_icon.show_hdr_state(state.hdr_enabled);
        }

        let show_changes = read_config(&self.controller, |c| c.preferences.show_tray_notifications);
        for message in notifications(previous, state, show_changes) {
            platform::show_toast("EasyHDR", message);
        }
    }
}

/// Messages to show for `state`, given the HDR state before it (`None` at startup)
///
/// Notices about HDR displays do not depend on an HDR change or on the user's preference.
fn notifications(
    previous: Option<bool>,
    state: &AppState,
    show_changes: bool,
) -> impl Iterator<Item = &'static str> {
    let hdr_changed = previous.is_some_and(|previous| previous != state.hdr_enabled);
    let change = if state.hdr_enabled {
        "HDR Enabled"
    } else {
        "HDR Disabled"
    };
    [
        (hdr_changed && show_changes).then_some(change),
        state.show_no_hdr_warning.then_some(NO_HDR_DISPLAYS),
        state
            .show_hdr_available_notification
            .then_some(HDR_DISPLAYS_AVAILABLE),
    ]
    .into_iter()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: [&str; 0] = [];

    fn state(hdr_enabled: bool) -> AppState {
        AppState {
            hdr_enabled,
            active_apps: Vec::new(),
            last_event: String::new(),
            show_hdr_available_notification: false,
            show_no_hdr_warning: false,
        }
    }

    fn messages(previous: Option<bool>, state: &AppState, show_changes: bool) -> Vec<&'static str> {
        notifications(previous, state, show_changes).collect()
    }

    #[test]
    fn hdr_changes_are_announced_if_the_user_wants_them() {
        assert_eq!(messages(Some(false), &state(true), true), ["HDR Enabled"]);
        assert_eq!(messages(Some(true), &state(false), true), ["HDR Disabled"]);
        assert_eq!(messages(Some(false), &state(true), false), NONE);
    }

    #[test]
    fn initial_and_unchanged_states_are_not_announced() {
        assert_eq!(messages(None, &state(true), true), NONE);
        assert_eq!(messages(Some(true), &state(true), true), NONE);
    }

    #[test]
    fn display_notices_need_neither_an_hdr_change_nor_the_preference() {
        let no_displays = AppState {
            show_no_hdr_warning: true,
            ..state(false)
        };
        let displays_available = AppState {
            show_hdr_available_notification: true,
            ..state(false)
        };
        for previous in [None, Some(false)] {
            assert_eq!(messages(previous, &no_displays, false), [NO_HDR_DISPLAYS]);
            assert_eq!(
                messages(previous, &displays_available, false),
                [HDR_DISPLAYS_AVAILABLE]
            );
        }
    }

    #[test]
    fn forwarding_never_blocks_the_sender() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let forwarded = forward_states(receiver);
        for _ in 0..10 {
            sender.send(state(true)).unwrap();
        }
        drop(sender);
        assert_eq!(forwarded.iter().count(), 10);
    }
}
