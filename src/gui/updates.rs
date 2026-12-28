//! Shows how far an update is, and passes on what the user wants to do about it

use super::exit::Exit;
use super::notifications::{Notification, Subject};
use super::platform::Notifier;
use super::quiet::Quiet;
use super::{SharedLibrary, notice, platform, settings, with_window};
use crate::{MainWindow, UpdateState, Updates};
use easyhdr::update::{Command, UpdateError, UpdateStatus, UpdaterHandle};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;
use tracing::warn;

const RELEASES_URL: &str = "https://github.com/edbfi/EasyHDR/releases";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Create the channel for the statuses of the updater. The sending half also wakes up the event
/// loop, and never blocks.
pub(super) fn channel(
    window: &MainWindow,
) -> (
    impl Fn(UpdateStatus) + Send + 'static + use<>,
    mpsc::Receiver<UpdateStatus>,
) {
    let (sender, receiver) = mpsc::channel();
    let window = window.as_weak();
    let send = move |status| {
        if sender.send(status).is_err() {
            // The window is gone, and the process is about to end
            return;
        }
        let announced =
            window.upgrade_in_event_loop(|window| window.invoke_update_statuses_arrived());
        if let Err(e) = announced {
            // It is shown together with the next one
            warn!("Failed to announce the status of an update to the GUI: {e}");
        }
    };
    (send, receiver)
}

pub(super) fn connect(
    window: &MainWindow,
    library: &SharedLibrary,
    updater: &UpdaterHandle,
    exit: &Rc<Exit>,
    notifier: &Rc<Notifier>,
    quiet: &Rc<Quiet>,
    statuses: mpsc::Receiver<UpdateStatus>,
) {
    let shown = window.global::<Updates>();
    shown.set_version(VERSION.into());
    shown.set_build_id(env!("GIT_COMMIT_SHA").into());

    let tell = |command| {
        let updater = updater.clone();
        with_window(window, move |window| {
            settings::show_error(window, "");
            updater.send(command);
        })
    };
    shown.on_check(tell(Command::Check));
    shown.on_download(tell(Command::Download));
    let install = tell(Command::Install);
    shown.on_install(with_window(window, move |window| {
        // At once, because the updater may still be busy with a check
        window
            .global::<Updates>()
            .set_state(UpdateState::Installing);
        install();
    }));
    shown.on_open_download_page(with_window(window, |window| open(window, RELEASES_URL)));
    shown.on_open_release_notes(with_window(window, |window| {
        window.global::<Updates>().set_updated_to("".into());
        open(window, &format!("{RELEASES_URL}/tag/{VERSION}"));
    }));

    let view = UpdateView {
        library: library.clone(),
        exit: exit.clone(),
        notifier: notifier.clone(),
        quiet: quiet.clone(),
        announced: RefCell::default(),
    };
    window.on_update_statuses_arrived(with_window(window, move |window| {
        for status in statuses.try_iter() {
            view.show(window, status);
        }
    }));
}

fn open(window: &MainWindow, url: &str) {
    settings::show_error(window, "");
    if let Err(e) = platform::open_url(url) {
        warn!("Failed to open {url}: {e}");
        // Either of them is in front
        let problem = format!("{url} could not be opened: {}", e.reason());
        settings::show_error(window, &problem);
        notice::show_error(window, &problem);
        if !window.window().is_visible() {
            // After a click on a notification
            window.invoke_open();
        }
    }
}

struct UpdateView {
    library: SharedLibrary,
    exit: Rc<Exit>,
    notifier: Rc<Notifier>,
    quiet: Rc<Quiet>,
    /// The last notification, unless it may be repeated
    announced: RefCell<Option<Notification>>,
}

impl UpdateView {
    fn show(&self, window: &MainWindow, status: UpdateStatus) {
        let updates = window.global::<Updates>();
        // Only a check by the user shows that, and the window then has the answer
        let is_answer = updates.get_state() == UpdateState::Checking;
        let was_installing = updates.get_state() == UpdateState::Installing;
        let set = |state, version: &str| {
            if updates.get_latest_version() != version && state != UpdateState::Downloading {
                updates.set_percent(0);
            }
            if updates.get_state() != state || updates.get_latest_version() != version {
                // A click on it would do something else than it says
                self.notifier.take_back(Subject::Update);
                // An offer may stand again, but a problem that repeats is no news
                self.announced
                    .borrow_mut()
                    .take_if(|last| last.button.is_some());
            }
            updates.set_latest_version(version.into());
            updates.set_state(state);
        };

        let fail = |version: &str, error: &UpdateError| {
            updates.set_problem(describe(error, version).into());
            updates.set_needs_download_page(needs_download_page(error));
            set(UpdateState::Failed, version);
            if is_answer {
                return;
            }
            let is_hidden = !window.window().is_visible();
            match error {
                UpdateError::NotWritable(_) => {
                    self.announce(Notification::update_to_download_by_hand(version));
                }
                // Others are only about a download, which is tried again
                _ if is_hidden
                    && (was_installing || matches!(error, UpdateError::DoesNotStart(_))) =>
                {
                    self.announce(Notification::update_failed(describe(error, version)));
                }
                _ => {}
            }
        };

        // Whatever else comes after "installing" means that nothing was replaced
        if !matches!(
            status,
            UpdateStatus::Installing { .. } | UpdateStatus::Installed
        ) && self.exit.installation_ended()
        {
            return;
        }

        match status {
            UpdateStatus::Idle => set(UpdateState::Idle, ""),
            UpdateStatus::Checking => set(UpdateState::Checking, ""),
            UpdateStatus::UpToDate => set(UpdateState::UpToDate, ""),
            UpdateStatus::Announced { version } => {
                set(UpdateState::Announced, &version.to_string());
            }
            UpdateStatus::Available { version } => {
                let version = version.to_string();
                set(UpdateState::Available, &version);
                if !is_answer {
                    self.announce(Notification::update_available(&version));
                }
            }
            UpdateStatus::Downloading {
                version,
                received,
                total,
            } => {
                let progress = Progress::new(received, total);
                updates.set_percent(progress.percent);
                updates.set_received_mb(progress.received_mb);
                updates.set_total_mb(progress.total_mb);
                set(UpdateState::Downloading, &version.to_string());
            }
            UpdateStatus::Ready { version } => {
                let version = version.to_string();
                set(UpdateState::Ready, &version);
                if !window.window().is_visible() && !self.installs_itself(&version) {
                    self.announce(Notification::update_ready(&version));
                }
            }
            UpdateStatus::Installing { version } => {
                set(UpdateState::Installing, &version.to_string());
                // The window may have said so before the updater
                self.notifier.take_back(Subject::Update);
                self.exit.installation_began(window);
            }
            UpdateStatus::Installed => self.exit.installed(),
            UpdateStatus::Updated => {
                updates.set_updated_to(VERSION.into());
                if !window.window().is_visible() {
                    self.announce(Notification::updated(VERSION));
                }
            }
            UpdateStatus::CheckFailed { error } => fail("", &error),
            UpdateStatus::Failed { version, error } => fail(&version.to_string(), &error),
            UpdateStatus::RolledBack { failed } => {
                let error = UpdateError::DoesNotStart("the old version is back".to_string());
                fail(&failed, &error);
            }
        }
    }

    /// Whether a version that is ready needs no click, and no app has to be closed first
    fn installs_itself(&self, version: &str) -> bool {
        self.quiet.is_idle()
            && self.library.read(|config| {
                let preferences = &config.preferences;
                preferences.automatic_updates && preferences.broken_update != version
            })
    }

    /// Unless it was the last one already, or the user does not want any
    fn announce(&self, notification: Notification) {
        let is_wanted = self
            .library
            .read(|config| config.preferences.show_update_notifications);
        if is_wanted && self.announced.borrow().as_ref() != Some(&notification) {
            self.notifier.show(&notification);
            self.announced.replace(Some(notification));
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Progress {
    percent: i32,
    received_mb: i32,
    total_mb: i32,
}

impl Progress {
    fn new(received: u64, total: u64) -> Self {
        let int = |number: u64| i32::try_from(number).unwrap_or(i32::MAX);
        let mb = |bytes: u64| int((bytes + 500_000) / 1_000_000);
        Self {
            // Rounded down, so that 100 % means that nothing is missing
            percent: int(received.saturating_mul(100) / total.max(1)).min(100),
            received_mb: mb(received),
            total_mb: mb(total),
        }
    }
}

/// What went wrong, in words for the user. `version` is empty if the check for updates failed.
fn describe(error: &UpdateError, version: &str) -> String {
    match error {
        UpdateError::Connection(_) if version.is_empty() => {
            "GitHub could not be reached. Is this PC online?".to_string()
        }
        UpdateError::Connection(_) => "The download stopped. Is this PC online?".to_string(),
        UpdateError::RateLimited { wait } => format!(
            "GitHub takes no more requests from here for now. Try again in {}.",
            in_words(*wait)
        ),
        UpdateError::Response(_) => {
            "GitHub gave an unexpected answer. Try again later.".to_string()
        }
        UpdateError::Corrupt(_) => "The download was damaged, so it was not installed.".to_string(),
        UpdateError::NotWritable(_) => format!(
            "EasyHDR cannot write to its folder. Download version {version} yourself, or move \
             EasyHDR to another folder."
        ),
        UpdateError::Storage(e) => format!("The download could not be saved: {e}"),
        UpdateError::DoesNotStart(_) => format!(
            "Version {version} does not start on this PC. You still have version {VERSION}."
        ),
        UpdateError::Replace(e) => format!("The program could not be replaced: {e}"),
    }
}

/// Whether trying again would fail for the same reason
fn needs_download_page(error: &UpdateError) -> bool {
    matches!(error, UpdateError::NotWritable(_) | UpdateError::Replace(_))
}

fn in_words(wait: Duration) -> String {
    match wait.as_secs().div_ceil(60) {
        0 | 1 => "a minute".to_string(),
        minutes @ 2..=90 => format!("{minutes} minutes"),
        minutes => format!("{} hours", minutes.div_ceil(60)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_only_complete_at_the_end() {
        let progress = |received, total| Progress::new(received, total);
        assert_eq!(progress(0, 26_002_944).percent, 0);
        assert_eq!(progress(26_002_943, 26_002_944).percent, 99);
        assert_eq!(
            progress(26_002_944, 26_002_944),
            Progress {
                percent: 100,
                received_mb: 26,
                total_mb: 26
            }
        );
        assert_eq!(progress(0, 0).percent, 0);
    }

    #[test]
    fn waiting_times_are_rounded_up() {
        for (seconds, words) in [
            (1, "a minute"),
            (61, "2 minutes"),
            (3600, "60 minutes"),
            (6000, "2 hours"),
        ] {
            assert_eq!(in_words(Duration::from_secs(seconds)), words);
        }
    }
}
