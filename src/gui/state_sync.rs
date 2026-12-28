//! Applies application state to the window and the tray icon

use super::notifications::Notification;
use super::platform::{Notifier, TrayIcon};
use super::quiet::Quiet;
use super::{SharedLibrary, app_list, displays, status};
use crate::MainWindow;
use easyhdr::config::{MonitoredApp, UserPreferences};
use easyhdr::controller::AppState;
use std::cell::RefCell;
use std::rc::Rc;
use tracing::debug;

/// Shows states, and announces what changes with them
pub(super) struct StateSync {
    library: SharedLibrary,
    tray_icon: TrayIcon,
    notifier: Rc<Notifier>,
    quiet: Rc<Quiet>,
    /// The state that was applied last
    previous: RefCell<Option<AppState>>,
}

impl StateSync {
    pub(super) fn new(
        library: &SharedLibrary,
        tray_icon: TrayIcon,
        notifier: &Rc<Notifier>,
        quiet: &Rc<Quiet>,
    ) -> Self {
        Self {
            library: library.clone(),
            tray_icon,
            notifier: notifier.clone(),
            quiet: quiet.clone(),
            previous: RefCell::default(),
        }
    }

    pub(super) fn apply(&self, window: &MainWindow, state: AppState) {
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
        displays::show(window, &state, &status);
        app_list::show_state(window, &self.library, &state);

        let notifications = notifications(
            self.previous.borrow().as_ref(),
            &state,
            &status.apps,
            wanted,
        );
        self.previous.replace(Some(state));
        // Last, because Windows can take a moment
        for notification in notifications {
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

/// What to announce about `state`, given the one before it (`None` at startup)
fn notifications(
    previous: Option<&AppState>,
    state: &AppState,
    apps: &str,
    wanted: Wanted,
) -> impl Iterator<Item = Notification> + use<> {
    let hdr_changed = previous.is_some_and(|previous| previous.hdr_enabled != state.hdr_enabled);
    let starts_without_display = previous.is_none() && !state.hdr_available;
    let display_connected =
        state.hdr_available && previous.is_some_and(|previous| !previous.hdr_available);
    [
        (hdr_changed && wanted.hdr_changes).then(|| Notification::hdr(state.hdr_enabled, apps)),
        (starts_without_display && wanted.notices).then(Notification::no_hdr_display),
        (display_connected && wanted.notices).then(Notification::hdr_display_connected),
    ]
    .into_iter()
    .flatten()
}

#[cfg(test)]
mod tests;
