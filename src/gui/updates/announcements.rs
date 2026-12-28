//! Which notifications an update is worth

use super::VERSION;
use super::content::{describe, does_not_start};
use crate::UpdateState;
use crate::gui::SharedLibrary;
use crate::gui::notifications::{Notification, Subject};
use crate::gui::platform::Notifier;
use easyhdr::update::{UpdateError, UpdateStatus};
use std::cell::RefCell;
use std::rc::Rc;

/// What the user knows without a notification
#[derive(Clone, Copy)]
pub(super) struct Circumstances {
    /// What the window showed before the status
    pub before: UpdateState,
    pub window_is_hidden: bool,
    /// Whether an update that is ready needs no click, and no app has to be closed first
    pub installs_itself: bool,
}

/// What to announce about `status`, if the user wants notifications at all
pub(super) fn due(status: &UpdateStatus, circumstances: Circumstances) -> Option<Notification> {
    let Circumstances {
        before,
        window_is_hidden,
        installs_itself,
    } = circumstances;
    match status {
        // Only a check by the user shows that, and the window then has the answer
        UpdateStatus::Available { .. }
        | UpdateStatus::Failed { .. }
        | UpdateStatus::RolledBack { .. }
            if before == UpdateState::Checking =>
        {
            None
        }
        UpdateStatus::Available { version } => {
            Some(Notification::update_available(&version.to_string()))
        }
        UpdateStatus::Ready { version } if window_is_hidden && !installs_itself => {
            Some(Notification::update_ready(&version.to_string()))
        }
        UpdateStatus::Updated if window_is_hidden => Some(Notification::updated(VERSION)),
        UpdateStatus::Failed {
            version,
            error: UpdateError::NotWritable(_),
        } => Some(Notification::update_to_download_by_hand(
            &version.to_string(),
        )),
        // Others are only about a download, which is tried again
        UpdateStatus::Failed { version, error }
            if window_is_hidden
                && (before == UpdateState::Installing
                    || matches!(error, UpdateError::DoesNotStart(_))) =>
        {
            let problem = describe(error, &version.to_string());
            Some(Notification::update_failed(problem))
        }
        UpdateStatus::RolledBack { failed } if window_is_hidden => {
            Some(Notification::update_failed(does_not_start(failed)))
        }
        _ => None,
    }
}

/// Announces everything once
pub(super) struct Announcer {
    library: SharedLibrary,
    notifier: Rc<Notifier>,
    /// The last notification, unless it may be repeated
    last: RefCell<Option<Notification>>,
}

impl Announcer {
    pub(super) fn new(library: &SharedLibrary, notifier: &Rc<Notifier>) -> Self {
        Self {
            library: library.clone(),
            notifier: notifier.clone(),
            last: RefCell::default(),
        }
    }

    /// Unless it was the last one already, or the user does not want any
    pub(super) fn announce(&self, notification: Notification) {
        let is_wanted = self
            .library
            .read(|config| config.preferences.show_update_notifications);
        if is_wanted && self.last.borrow().as_ref() != Some(&notification) {
            self.notifier.show(&notification);
            self.last.replace(Some(notification));
        }
    }

    /// The update is at another step, where a click would do something else than the notification
    /// says.
    pub(super) fn withdraw(&self) {
        self.notifier.take_back(Subject::Update);
        // An offer may stand again, but a problem that repeats is no news
        self.last.borrow_mut().take_if(|last| last.button.is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use semver::Version;
    use std::io;

    #[test]
    fn only_what_the_user_has_to_do_by_hand_is_announced_next_to_the_window() {
        let title = |error, window_is_hidden| {
            let status = UpdateStatus::Failed {
                version: Version::new(9, 8, 7),
                error,
            };
            let circumstances = Circumstances {
                before: UpdateState::Installing,
                window_is_hidden,
                installs_itself: false,
            };
            due(&status, circumstances).map(|notification| notification.title)
        };
        let not_writable = || UpdateError::NotWritable(io::ErrorKind::PermissionDenied.into());
        let corrupt = || UpdateError::Corrupt(String::new());

        assert_eq!(title(not_writable(), false), Some("Update available"));
        assert_eq!(title(not_writable(), true), Some("Update available"));
        assert_eq!(title(corrupt(), false), None);
        assert_eq!(title(corrupt(), true), Some("Update failed"));
    }
}
