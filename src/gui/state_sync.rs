//! Applies application state to the window and the tray icon

use super::platform::{self, TrayIcon};
use super::{SharedController, app_list, displays, read_config, status, with_window};
use crate::MainWindow;
use easyhdr::config::MonitoredApp;
use easyhdr::controller::AppState;
use slint::ComponentHandle;
use std::cell::Cell;
use std::fmt::Display;
use std::sync::mpsc;
use tracing::{debug, info, warn};

const NO_HDR_DISPLAY: &str =
    "No HDR display connected. EasyHDR starts working as soon as you connect one.";
const HDR_DISPLAY_CONNECTED: &str = "HDR display connected. EasyHDR can switch HDR now.";

/// Apply the states in the window whenever its `states-arrived` callback is called
pub(super) fn connect(
    window: &MainWindow,
    controller: &SharedController,
    tray_icon: TrayIcon,
    states: mpsc::Receiver<AppState>,
) {
    let sync = StateSync {
        controller: controller.clone(),
        tray_icon,
        hdr_enabled: Cell::new(None),
    };
    window.on_states_arrived(with_window(window, move |window| {
        for state in states.try_iter() {
            sync.apply(window, &state);
        }
    }));
}

/// Announce every state to the window as soon as the controller sends it
///
/// Wakes the event loop, so that it can sleep in between.
pub(super) fn announce(
    window: &MainWindow,
    states: mpsc::Receiver<AppState>,
) -> mpsc::Receiver<AppState> {
    let window = window.as_weak();
    forward_states(states, move || {
        // `Weak::upgrade` returns `None` off the GUI thread
        window.upgrade_in_event_loop(|window| window.invoke_states_arrived())
    })
}

/// Move states from the controller's bounded channel to an unbounded one, and call `wake` for each
///
/// The controller blocks on a full channel while its lock is held, and the GUI thread needs that
/// lock too. Draining the channel on a separate thread keeps the two from deadlocking.
fn forward_states<E: Display>(
    states: mpsc::Receiver<AppState>,
    wake: impl Fn() -> Result<(), E> + Send + 'static,
) -> mpsc::Receiver<AppState> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for state in states {
            if sender.send(state).is_err() {
                break;
            }
            if let Err(e) = wake() {
                // The state is applied together with the next one
                warn!("Failed to announce a state update to the GUI: {e}");
            }
        }
        info!("State synchronization thread stopped");
    });
    receiver
}

/// What the GUI thread needs to apply a state
struct StateSync {
    controller: SharedController,
    tray_icon: TrayIcon,
    hdr_enabled: Cell<Option<bool>>,
}

impl StateSync {
    fn apply(&self, window: &MainWindow, state: &AppState) {
        debug!("Applying state update: {state:?}");
        let status = read_config(&self.controller, |config| {
            let running: Vec<_> = config
                .monitored_apps
                .iter()
                .filter(|app| state.active_apps.contains(app.id()))
                .map(MonitoredApp::display_name)
                .collect();
            status::describe(
                state.hdr_enabled,
                state.hdr_available,
                &running,
                &config.monitored_apps,
            )
        });

        let previous = self.hdr_enabled.replace(Some(state.hdr_enabled));
        let show_changes = read_config(&self.controller, |c| c.preferences.show_tray_notifications);
        for message in notifications(previous, state, &status.headline, show_changes) {
            platform::show_toast("EasyHDR", message);
        }

        self.tray_icon
            .show_status(state.hdr_enabled, &status.headline);
        displays::show(window, state, &status);
        app_list::refresh(window, &self.controller, &state.active_apps);
    }
}

/// Messages to show for `state`, given the HDR state before it (`None` at startup)
///
/// Notices about HDR displays do not depend on an HDR change or on the user's preference.
fn notifications<'a>(
    previous: Option<bool>,
    state: &AppState,
    headline: &'a str,
    show_changes: bool,
) -> impl Iterator<Item = &'a str> + use<'a> {
    let hdr_changed = previous.is_some_and(|previous| previous != state.hdr_enabled);
    [
        (hdr_changed && show_changes).then_some(headline),
        state.show_no_hdr_warning.then_some(NO_HDR_DISPLAY),
        state
            .show_hdr_available_notification
            .then_some(HDR_DISPLAY_CONNECTED),
    ]
    .into_iter()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::test_support::state;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const NONE: [&str; 0] = [];

    fn messages(previous: Option<bool>, state: &AppState, show_changes: bool) -> Vec<&'static str> {
        notifications(previous, state, "HEADLINE", show_changes).collect()
    }

    #[test]
    fn hdr_changes_are_announced_if_the_user_wants_them() {
        assert_eq!(messages(Some(false), &state(true), true), ["HEADLINE"]);
        assert_eq!(messages(Some(true), &state(false), true), ["HEADLINE"]);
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
            assert_eq!(messages(previous, &no_displays, false), [NO_HDR_DISPLAY]);
            assert_eq!(
                messages(previous, &displays_available, false),
                [HDR_DISPLAY_CONNECTED]
            );
        }
    }

    #[test]
    fn forwarding_never_blocks_the_sender() {
        for wake in [Ok(()), Err("the event loop is gone")] {
            let (sender, receiver) = mpsc::sync_channel(1);
            let wakes = Arc::new(AtomicUsize::new(0));
            let counter = Arc::clone(&wakes);
            let forwarded = forward_states(receiver, move || {
                counter.fetch_add(1, Ordering::Relaxed);
                wake
            });
            for _ in 0..10 {
                sender.send(state(true)).unwrap();
            }
            drop(sender);
            assert_eq!(forwarded.iter().count(), 10);
            assert_eq!(wakes.load(Ordering::Relaxed), 10);
        }
    }
}
