//! Goes through the steps of an update, on a thread of its own.

use super::download::Downloader;
use super::error::UpdateError;
use super::installation::Installation;
use super::relaunch::{self, Start};
use super::release::{Answer, Package, Release, ReleaseFeed};
use super::schedule::{self, Schedule};
use crate::config::UserPreferences;
use crate::hdr::HdrController;
use crate::library::AppLibrary;
use semver::Version;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tracing::{debug, error, info, warn};

/// How long nothing may have been disturbed before an update installs itself. An app may be about
/// to start again, or the user about to open the window again.
const QUIET_PERIOD: Duration = Duration::from_secs(30);
/// How often to try to confirm a new version, for as long as the old one waits
const CONFIRM_ATTEMPTS: u32 = 40;
/// Before the first attempt to continue an interrupted download
const RECONNECT_PAUSE: Duration = Duration::from_secs(2);
/// Often enough for a smooth display
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// What the updater can be told to do
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Look for a new version now, and answer in any case
    Check,
    /// Download the version that was found, or look for one if there is none
    Download,
    /// Install the version that was downloaded
    Install,
    /// Whether an installation would disturb nobody now
    SetQuiet(bool),
    /// The user may want updates to install themselves now, or no longer
    PreferencesChanged,
    /// This version has started and works
    ConfirmStart,
}

/// What the user can be told about updates
#[derive(Debug)]
pub enum UpdateStatus {
    /// The version that was found has been withdrawn
    Idle,
    /// Looking for a new version, because the user wants to know
    Checking,
    /// There is no newer version
    UpToDate,
    /// There is a newer version, but its executable is not there yet
    Announced {
        /// The newer version
        version: Version,
    },
    /// There is a newer version, which the user can download
    Available {
        /// The newer version
        version: Version,
    },
    /// The newer version is on its way
    Downloading {
        /// The newer version
        version: Version,
        /// Number of bytes that are there
        received: u64,
        /// Number of bytes of the complete download
        total: u64,
    },
    /// The newer version only has to be installed
    Ready {
        /// The newer version
        version: Version,
    },
    /// The executable is being replaced
    Installing {
        /// The newer version
        version: Version,
    },
    /// The newer version is in place. The process has to end, see [`super::hand_over`].
    Installed,
    /// This is the first start after an update
    Updated,
    /// That did not work
    Failed {
        /// The newer version, unless looking for one is what failed
        version: Option<String>,
        /// What went wrong
        error: UpdateError,
    },
}

/// Tells the updater what to do, from any thread
#[derive(Debug, Clone)]
pub struct UpdaterHandle {
    commands: mpsc::Sender<Command>,
}

impl UpdaterHandle {
    /// Create a handle for the updater that receives from the channel of `commands`.
    pub fn new(commands: mpsc::Sender<Command>) -> Self {
        Self { commands }
    }

    /// Never waits for the updater, which can be busy for a while.
    pub fn send(&self, command: Command) {
        if self.commands.send(command).is_err() {
            debug!("The updater has finished, ignoring {command:?}");
        }
    }
}

/// An executable that only has to be installed
#[derive(Clone, PartialEq, Eq)]
struct Download {
    version: Version,
    package: Package,
    path: PathBuf,
}

/// Looks for new versions, downloads and installs them
///
/// The settings decide how much of that needs a click.
pub struct Updater {
    version: Version,
    library: Arc<AppLibrary>,
    feed: ReleaseFeed,
    downloader: Downloader,
    installation: Installation,
    /// Finds out whether a new version starts on this PC
    probe: fn(&Path, &Version) -> Result<(), UpdateError>,
    /// Finds out whether any version could start now. Windows hides the displays from a session that
    /// is not in front, for example after the user has switched to another one.
    can_restart: fn() -> bool,
    /// Receives every new status
    on_status: Box<dyn Fn(UpdateStatus) + Send>,
    schedule: Schedule,
    next_check: Instant,
    /// The newer version
    found: Option<Release>,
    found_at: Instant,
    /// Its executable, once that is downloaded
    ready: Option<Download>,
    /// Set if the server of the downloads wants to be left alone
    no_download_before: Option<Instant>,
    quiet_since: Option<Instant>,
    /// What an update has to do with this start, until that is dealt with
    start: Start,
}

impl Updater {
    /// Create an updater that replaces the executable of `installation`. It passes every new status
    /// on to `on_status`, which must not wait for anything.
    pub fn new(
        version: Version,
        library: Arc<AppLibrary>,
        feed: ReleaseFeed,
        installation: Installation,
        start: Start,
        on_status: impl Fn(UpdateStatus) + Send + 'static,
    ) -> Self {
        let last_check = library.read(|config| config.preferences.last_update_check_time);
        let first_check = Schedule::after_startup(last_check, schedule::timestamp());
        Self {
            downloader: Downloader::new(version.clone(), RECONNECT_PAUSE),
            version,
            library,
            feed,
            installation,
            probe: relaunch::probe,
            can_restart: || HdrController::new().is_ok(),
            on_status: Box::new(on_status),
            schedule: Schedule::default(),
            next_check: Instant::now() + first_check,
            found: None,
            found_at: Instant::now(),
            ready: None,
            no_download_before: None,
            quiet_since: None,
            start,
        }
    }

    /// Work in a background thread, until an update is installed or the application exits.
    pub fn spawn(mut self, commands: mpsc::Receiver<Command>) -> JoinHandle<()> {
        thread::spawn(move || {
            self.settle_last_update();
            while self.handle_next(&commands).is_continue() {}
        })
    }

    /// Sleep until the next command or until something is due, and handle it.
    fn handle_next(&mut self, commands: &mpsc::Receiver<Command>) -> ControlFlow<()> {
        if self.start == Start::Updated {
            // The old version waits to hear that this one works, so nothing may keep it waiting
            return match commands.recv() {
                Ok(command) => self.handle(command),
                Err(_) => ControlFlow::Break(()),
            };
        }
        let install_at = self.install_at();
        let due = install_at.map_or(self.next_check, |at| at.min(self.next_check));
        match commands.recv_timeout(due.saturating_duration_since(Instant::now())) {
            Ok(command) => self.handle(command),
            Err(RecvTimeoutError::Timeout) if install_at == Some(due) => {
                if !(self.can_restart)() {
                    debug!("The displays cannot be read now, installing the update later");
                    self.quiet_since = Some(Instant::now());
                    return ControlFlow::Continue(());
                }
                info!("Nobody is disturbed, installing the update");
                self.install(Some(commands))
            }
            Err(RecvTimeoutError::Timeout) => {
                self.check(false);
                ControlFlow::Continue(())
            }
            Err(RecvTimeoutError::Disconnected) => ControlFlow::Break(()),
        }
    }

    fn handle(&mut self, command: Command) -> ControlFlow<()> {
        if !matches!(command, Command::SetQuiet(_)) {
            // A click in the window proves it as well
            self.confirm_start();
        }
        match command {
            Command::Download if self.found.is_some() => self.download(),
            Command::Check => self.check(true),
            Command::Download => {
                self.check(true);
                // Not downloaded by the check, although the user wants that
                let is_broken = |found: &Release| self.is_broken(&found.version);
                if self.found.as_ref().is_some_and(is_broken) {
                    self.download();
                }
            }
            Command::Install => return self.install(None),
            Command::SetQuiet(false) => self.quiet_since = None,
            Command::SetQuiet(true) => {
                self.quiet_since.get_or_insert_with(Instant::now);
            }
            Command::PreferencesChanged => {
                if self.ready.is_none()
                    && self
                        .found
                        .as_ref()
                        .is_some_and(|found| self.is_automatic(found))
                {
                    self.download();
                }
            }
            Command::ConfirmStart => {}
        }
        ControlFlow::Continue(())
    }

    /// Clean up, or learn that the last update did not work.
    fn settle_last_update(&mut self) {
        match &self.start {
            Start::Normal => {
                if let Err(e) = self.installation.clean_up() {
                    warn!("Failed to delete what an earlier update has left: {e}");
                }
            }
            Start::RolledBack { failed } => {
                let version = failed.clone();
                self.remember_broken(&version);
                self.finish_update();
                self.report(UpdateStatus::Failed {
                    version: Some(version),
                    error: UpdateError::DoesNotStart("the old version is back".to_string()),
                });
            }
            Start::Updated | Start::GivenUp => {}
        }
    }

    fn confirm_start(&mut self) {
        if self.start == Start::Updated {
            info!("The update to version {} works", self.version);
            self.finish_update();
            self.report(UpdateStatus::Updated);
        }
    }

    fn finish_update(&mut self) {
        // The old version waits for this
        for attempt in 1..=CONFIRM_ATTEMPTS {
            match self.installation.finish() {
                Ok(()) => break,
                Err(e) if attempt == CONFIRM_ATTEMPTS => {
                    error!("Failed to confirm the update: {e}");
                }
                Err(e) => warn!("Failed to confirm the update, trying again: {e}"),
            }
        }
        self.start = Start::Normal;
    }

    /// Look for a new version, and download it if that is wanted. Says nothing about a check that
    /// leads to nothing new, unless the user has asked for it.
    fn check(&mut self, by_user: bool) {
        if let Some(wait) = self.requested_wait() {
            debug!("Not checking for updates, GitHub wants to be left alone for {wait:?}");
            self.next_check = self.next_check.max(Instant::now() + wait);
            if by_user {
                self.report_failed_check(UpdateError::RateLimited { wait });
            }
            return;
        }

        if by_user {
            self.report(UpdateStatus::Checking);
        }
        let Answer { release, wait } = self.feed.latest();
        self.remember_check(release.as_ref().ok(), wait);
        match release {
            Ok(release) if release.version > self.version => self.consider(release, by_user),
            Ok(release) => {
                debug!("Version {} is the latest", release.version);
                self.schedule.forget_failures();
                self.next_check = Instant::now() + Schedule::usual();
                self.ready = None;
                self.installation.discard_downloads();
                if by_user {
                    self.report(UpdateStatus::UpToDate);
                } else if self.found.is_some() {
                    self.report(UpdateStatus::Idle);
                }
                self.found = None;
            }
            Err(error) => {
                warn!("Update check failed: {error}");
                self.next_check = Instant::now() + self.pause_after(&error);
                if by_user {
                    self.report_failed_check(error);
                }
            }
        }
    }

    /// Decide what to do with a newer version.
    fn consider(&mut self, release: Release, by_user: bool) {
        let version = release.version.clone();
        let is_news = self.found.as_ref() != Some(&release);
        let is_shown = self.found.is_some();
        if is_news {
            info!("Version {version} is available");
            self.ready = None;
            self.found_at = Instant::now();
            self.schedule.forget_failures();
        }
        let has_package = release.package.is_some();
        let is_automatic = self.is_automatic(&release);
        self.found = Some(release);
        self.next_check = Instant::now()
            + if has_package {
                Schedule::usual()
            } else {
                Schedule::until_package(self.found_at.elapsed())
            };

        if self.ready.is_some() {
            if by_user {
                self.report(UpdateStatus::Ready { version });
            }
        } else if is_automatic {
            self.download();
        } else if by_user || (is_news && (is_shown || !self.is_broken(&version))) {
            self.report(if has_package {
                UpdateStatus::Available { version }
            } else {
                info!("Its executable is not there yet");
                UpdateStatus::Announced { version }
            });
        }
    }

    /// Whether a version can be downloaded and installed without a click
    fn is_automatic(&self, release: &Release) -> bool {
        release.package.is_some()
            && !self.is_broken(&release.version)
            && self
                .library
                .read(|config| config.preferences.automatic_updates)
    }

    /// Whether it is known that a version does not start on this PC
    fn is_broken(&self, version: &Version) -> bool {
        self.library
            .read(|config| config.preferences.broken_update == version.to_string())
    }

    fn download(&mut self) {
        let Some(Release { version, package }) = self.found.clone() else {
            return;
        };
        let Some(package) = package else {
            self.report(UpdateStatus::Announced { version });
            return;
        };
        let wait = self
            .no_download_before
            .and_then(|end| end.checked_duration_since(Instant::now()));
        if let Some(wait) = wait {
            self.next_check = self.next_check.max(Instant::now() + wait);
            self.report_failure(&version, UpdateError::RateLimited { wait });
            return;
        }
        match self.fetch(&version, &package) {
            Ok(path) => {
                info!("Version {version} is ready");
                self.ready = Some(Download {
                    version: version.clone(),
                    package,
                    path,
                });
                self.next_check = Instant::now() + Schedule::usual();
                self.report(UpdateStatus::Ready { version });
            }
            Err(error) => {
                warn!("Failed to download version {version}: {error}");
                self.next_check = Instant::now() + self.pause_after(&error);
                if let UpdateError::RateLimited { wait } = error {
                    self.no_download_before = Some(Instant::now() + wait);
                }
                self.report_failure(&version, error);
            }
        }
    }

    fn fetch(&self, version: &Version, package: &Package) -> Result<PathBuf, UpdateError> {
        let path = self
            .installation
            .prepare_download(&package.fingerprint.sha256)
            .map_err(UpdateError::storage)?;
        let total = package.fingerprint.size;
        let mut last_report: Option<Instant> = None;
        self.downloader.download(package, &path, &mut |received| {
            let is_due = last_report.is_none_or(|last| last.elapsed() >= PROGRESS_INTERVAL);
            if is_due || received == total {
                last_report = Some(Instant::now());
                self.report(UpdateStatus::Downloading {
                    version: version.clone(),
                    received,
                    total,
                });
            }
        })?;
        Ok(path)
    }

    /// When the update installs itself, if nothing gets in between
    fn install_at(&self) -> Option<Instant> {
        self.ready.as_ref()?;
        let is_wanted = self
            .found
            .as_ref()
            .is_some_and(|found| self.is_automatic(found));
        is_wanted.then_some(self.quiet_since? + QUIET_PERIOD)
    }

    /// Swap the executables. Nothing is left to do for the updater if that works.
    ///
    /// Without a click, `interruptions` has the commands that can stop it until the last moment.
    fn install(&mut self, interruptions: Option<&mpsc::Receiver<Command>>) -> ControlFlow<()> {
        let Some(download) = self.ready.clone() else {
            return ControlFlow::Continue(());
        };
        let version = &download.version;
        self.report(UpdateStatus::Installing {
            version: version.clone(),
        });
        if let Err(error) = self.examine(&download) {
            self.give_up_installation(version, error);
            return ControlFlow::Continue(());
        }

        if let Some(commands) = interruptions {
            // That took a moment, in which an app may have started or the user come back
            for command in commands.try_iter() {
                self.handle(command)?;
            }
            if self.ready.as_ref() != Some(&download) {
                // One of the commands was about the update, and has reported what came of it
                return ControlFlow::Continue(());
            }
            if self.install_at().is_none_or(|at| at > Instant::now()) {
                info!("Somebody would be disturbed now, installing the update later");
                self.report(UpdateStatus::Ready {
                    version: version.clone(),
                });
                return ControlFlow::Continue(());
            }
        }

        let (from, to) = (self.version.to_string(), version.to_string());
        if let Err(e) = self.installation.install(&download.path, &from, &to) {
            self.give_up_installation(version, UpdateError::Replace(e));
            return ControlFlow::Continue(());
        }
        self.report(UpdateStatus::Installed);
        ControlFlow::Break(())
    }

    /// The download may have been there for weeks, and has never been started.
    fn examine(&self, download: &Download) -> Result<(), UpdateError> {
        download.package.fingerprint.verify(&download.path)?;
        (self.probe)(&download.path, &download.version)
    }

    fn give_up_installation(&mut self, version: &Version, error: UpdateError) {
        error!("Failed to install version {version}: {error}");
        self.ready = None;
        if matches!(error, UpdateError::DoesNotStart(_)) {
            self.remember_broken(&version.to_string());
        }
        self.next_check = Instant::now() + self.pause_after(&error);
        self.report_failure(version, error);
    }

    fn pause_after(&mut self, error: &UpdateError) -> Duration {
        let pause = self.schedule.after_failure();
        match error {
            UpdateError::RateLimited { wait } => pause.max(*wait),
            _ => pause,
        }
    }

    /// How long GitHub still wants to be left alone, also if it said so in an earlier session
    fn requested_wait(&self) -> Option<Duration> {
        const DAY: u64 = 24 * 60 * 60;
        let until = self
            .library
            .read(|config| config.preferences.no_update_check_before);
        let wait = until.checked_sub(schedule::timestamp())?;
        // No wait is that long, so the clock was wrong
        (1..=DAY)
            .contains(&wait)
            .then_some(Duration::from_secs(wait))
    }

    /// Remember a check across restarts, whether it worked or not.
    fn remember_check(&self, release: Option<&Release>, wait: Option<Duration>) {
        self.remember(|preferences| {
            let now = schedule::timestamp();
            preferences.last_update_check_time = now;
            preferences.no_update_check_before = wait.map_or(0, |wait| now + wait.as_secs());
            if let Some(release) = release {
                preferences.cached_latest_version = release.version.to_string();
            }
        });
    }

    fn remember_broken(&self, version: &str) {
        self.remember(|preferences| preferences.broken_update = version.to_string());
    }

    fn remember(&self, change: impl FnOnce(&mut UserPreferences)) {
        if let Err(e) = self.library.update_preferences(change) {
            warn!("Failed to save what is known about updates: {e}");
        }
    }

    /// The answer to a check by the user that did not work. What was found before still counts.
    fn report_failed_check(&self, error: UpdateError) {
        if let Some(Release {
            version,
            package: Some(_),
        }) = self.found.clone()
        {
            return self.report(if self.ready.is_some() {
                UpdateStatus::Ready { version }
            } else {
                UpdateStatus::Available { version }
            });
        }
        self.report(UpdateStatus::Failed {
            version: None,
            error,
        });
    }

    fn report_failure(&self, version: &Version, error: UpdateError) {
        self.report(UpdateStatus::Failed {
            version: Some(version.to_string()),
            error,
        });
    }

    fn report(&self, status: UpdateStatus) {
        (self.on_status)(status);
    }
}

#[cfg(test)]
mod tests;
