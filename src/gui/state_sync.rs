//! Applies application state to the window and the tray icon

use super::platform::{self, TrayIcon};
use super::quiet::Quiet;
use super::{SharedLibrary, app_list, displays, status, with_window};
use crate::MainWindow;
use easyhdr::config::MonitoredApp;
use easyhdr::controller::AppState;
use slint::ComponentHandle;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc;
use tracing::{debug, warn};

const NO_HDR_DISPLAY: &str =
    "No HDR display connected. EasyHDR starts working as soon as you connect one.";
const HDR_DISPLAY_CONNECTED: &str = "HDR display connected. EasyHDR can switch HDR now.";

/// Create the channel for states. The sending half also wakes up the event loop, so that it can
/// sleep in between. It never blocks.
pub(super) fn channel(
    window: &MainWindow,
) -> (
    impl Fn(AppState) + Send + 'static + use<>,
    mpsc::Receiver<AppState>,
) {
    let (sender, receiver) = mpsc::channel();
    let window = window.as_weak();
    let send = move |state| {
        if sender.send(state).is_err() {
            // The window is gone, and the process is about to end
            return;
        }
        // `Weak::upgrade` returns `None` off the GUI thread
        if let Err(e) = window.upgrade_in_event_loop(|window| window.invoke_states_arrived()) {
            // The state is applied together with the next one
            warn!("Failed to announce a state update to the GUI: {e}");
        }
    };
    (send, receiver)
}

/// Apply the states in the window whenever its `states-arrived` callback is called
pub(super) fn connect(
    window: &MainWindow,
    library: &SharedLibrary,
    tray_icon: TrayIcon,
    quiet: &Rc<Quiet>,
    states: mpsc::Receiver<AppState>,
) {
    let sync = StateSync {
        library: library.clone(),
        tray_icon,
        quiet: quiet.clone(),
        hdr_enabled: Cell::new(None),
    };
    window.on_states_arrived(with_window(window, move |window| {
        for state in states.try_iter() {
            sync.apply(window, &state);
        }
    }));
}

/// What the GUI thread needs to apply a state
struct StateSync {
    library: SharedLibrary,
    tray_icon: TrayIcon,
    quiet: Rc<Quiet>,
    hdr_enabled: Cell<Option<bool>>,
}

impl StateSync {
    fn apply(&self, window: &MainWindow, state: &AppState) {
        debug!("Showing the new state");
        let (status, show_changes) = self.library.read(|config| {
            let running: Vec<_> = config
                .monitored_apps
                .iter()
                .filter(|app| state.is_running(app))
                .map(MonitoredApp::display_name)
                .collect();
            let status = status::describe(
                state.hdr_enabled,
                state.hdr_available,
                &running,
                &config.monitored_apps,
            );
            (status, config.preferences.show_tray_notifications)
        });

        let previous = self.hdr_enabled.replace(Some(state.hdr_enabled));
        for message in notifications(previous, state, &status.headline, show_changes) {
            platform::show_toast("EasyHDR", message);
        }

        self.quiet.set_idle(state.active_apps.is_empty());
        self.tray_icon
            .show_status(state.hdr_enabled, &status.headline);
        displays::show(window, state, &status);
        app_list::show_state(window, &self.library, state);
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
}
