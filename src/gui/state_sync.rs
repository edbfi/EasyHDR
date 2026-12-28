//! Applies application state to the window and the tray icon

use super::notifications::Notification;
use super::platform::{Notifier, TrayIcon};
use super::quiet::Quiet;
use super::{SharedLibrary, app_list, displays, status, with_window};
use crate::MainWindow;
use easyhdr::config::{MonitoredApp, UserPreferences};
use easyhdr::controller::AppState;
use slint::ComponentHandle;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc;
use tracing::{debug, warn};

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
    notifier: &Rc<Notifier>,
    quiet: &Rc<Quiet>,
    states: mpsc::Receiver<AppState>,
) {
    let sync = StateSync {
        library: library.clone(),
        tray_icon,
        notifier: notifier.clone(),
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
    notifier: Rc<Notifier>,
    quiet: Rc<Quiet>,
    hdr_enabled: Cell<Option<bool>>,
}

impl StateSync {
    fn apply(&self, window: &MainWindow, state: &AppState) {
        debug!("Showing the new state");
        let (status, wanted) = self.library.read(|config| {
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
            (status, Wanted::by(&config.preferences))
        });

        self.quiet.set_idle(state.active_apps.is_empty());
        self.tray_icon
            .show_status(state.hdr_enabled, &status.headline);
        displays::show(window, state, &status);
        app_list::show_state(window, &self.library, state);

        // Last, because Windows can take a moment
        let previous = self.hdr_enabled.replace(Some(state.hdr_enabled));
        for notification in notifications(previous, state, &status.apps, wanted) {
            self.notifier.show(&notification);
        }
    }
}

/// Which notifications the user wants
#[derive(Clone, Copy)]
struct Wanted {
    hdr_changes: bool,
    /// About HDR displays. They have no setting of their own.
    notices: bool,
}

impl Wanted {
    fn by(preferences: &UserPreferences) -> Self {
        let hdr_changes = preferences.show_tray_notifications;
        Self {
            hdr_changes,
            notices: hdr_changes || preferences.show_update_notifications,
        }
    }
}

/// What to announce about `state`, given the HDR state before it (`None` at startup)
fn notifications(
    previous: Option<bool>,
    state: &AppState,
    apps: &str,
    wanted: Wanted,
) -> impl Iterator<Item = Notification> + use<> {
    let hdr_changed = previous.is_some_and(|previous| previous != state.hdr_enabled);
    [
        (hdr_changed && wanted.hdr_changes).then(|| Notification::hdr(state.hdr_enabled, apps)),
        (state.show_no_hdr_warning && wanted.notices).then(Notification::no_hdr_display),
        (state.show_hdr_available_notification && wanted.notices)
            .then(Notification::hdr_display_connected),
    ]
    .into_iter()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::test_support::state;

    const NONE: [&str; 0] = [];

    /// With notifications about updates
    fn titles(previous: Option<bool>, state: &AppState, hdr_changes: bool) -> Vec<&'static str> {
        let wanted = Wanted::by(&UserPreferences {
            show_tray_notifications: hdr_changes,
            ..UserPreferences::default()
        });
        notifications(previous, state, "mpv", wanted)
            .map(|notification| notification.title)
            .collect()
    }

    #[test]
    fn hdr_changes_are_announced_if_the_user_wants_them() {
        assert_eq!(titles(Some(false), &state(true), true), ["HDR on"]);
        assert_eq!(titles(Some(true), &state(false), true), ["HDR off"]);
        assert_eq!(titles(Some(false), &state(true), false), NONE);
    }

    #[test]
    fn initial_and_unchanged_states_are_not_announced() {
        assert_eq!(titles(None, &state(true), true), NONE);
        assert_eq!(titles(Some(true), &state(true), true), NONE);
    }

    #[test]
    fn display_notices_only_need_one_kind_of_notification_to_be_on() {
        let no_displays = AppState {
            show_no_hdr_warning: true,
            ..state(false)
        };
        let displays_available = AppState {
            show_hdr_available_notification: true,
            ..state(false)
        };
        for previous in [None, Some(false)] {
            assert_eq!(titles(previous, &no_displays, false), ["No HDR display"]);
            assert_eq!(
                titles(previous, &displays_available, false),
                ["HDR display connected"]
            );
        }

        let nothing = Wanted::by(&UserPreferences {
            show_tray_notifications: false,
            show_update_notifications: false,
            ..UserPreferences::default()
        });
        assert_eq!(notifications(None, &no_displays, "", nothing).count(), 0);
    }
}
