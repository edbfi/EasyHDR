//! Carries out the steps of an update, on a thread of its own.

use super::download::Downloader;
use super::error::UpdateError;
use super::installation::Installation;
use super::launch::Start;
use super::memory::UpdateSettings;
use super::messages::{Command, UpdateStatus};
use super::offer::Download;
use super::plan::{Due, Plan, Step};
use super::probe::probe;
use super::release::{Answer, Package, ReleaseFeed};
use super::schedule::Moment;
use semver::Version;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

/// Before the first attempt to continue an interrupted download
const RECONNECT_PAUSE: Duration = Duration::from_secs(2);
/// Often enough for a smooth display
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// Looks for new versions, downloads and installs them
///
/// The settings decide how much of that needs a click.
pub struct Updater {
    version: Version,
    plan: Plan,
    feed: ReleaseFeed,
    downloader: Downloader,
    installation: Installation,
    /// Finds out whether a new version starts on this PC
    probe: fn(&Path, &Version) -> Result<(), UpdateError>,
    /// Finds out whether any version could start now
    can_restart: Box<dyn Fn() -> bool + Send>,
    /// Receives every new status
    on_status: Box<dyn Fn(UpdateStatus) + Send>,
}

impl Updater {
    /// Create an updater that replaces the executable of `installation`, which is this `version`.
    ///
    /// It only installs an update without a click while `can_restart` says that the application
    /// could start. It passes every new status on to `on_status`, which must not wait for anything.
    pub fn new(
        version: Version,
        settings: Arc<dyn UpdateSettings>,
        feed: ReleaseFeed,
        installation: Installation,
        can_restart: impl Fn() -> bool + Send + 'static,
        on_status: impl Fn(UpdateStatus) + Send + 'static,
    ) -> Self {
        Self {
            plan: Plan::new(settings, Moment::now()),
            downloader: Downloader::new(version.clone(), RECONNECT_PAUSE),
            version,
            feed,
            installation,
            probe,
            can_restart: Box::new(can_restart),
            on_status: Box::new(on_status),
        }
    }

    /// Work in a background thread, until an update is installed or the application exits.
    pub fn spawn(mut self, start: Start, commands: mpsc::Receiver<Command>) -> JoinHandle<()> {
        thread::spawn(move || {
            let mut flow = self.settle_last_update(start, &commands);
            while flow.is_continue() {
                flow = self.handle_next(&commands);
            }
        })
    }

    /// Clean up after the last update, confirm it, or learn that it did not work.
    fn settle_last_update(
        &mut self,
        start: Start,
        commands: &mpsc::Receiver<Command>,
    ) -> ControlFlow<()> {
        match start {
            Start::Normal => {
                if let Err(e) = self.installation.clean_up() {
                    warn!("Failed to delete what an earlier update has left: {e}");
                }
            }
            Start::RolledBack { failed } => {
                self.plan.remember_broken(failed.parse().ok());
                self.installation.confirm();
                self.report(UpdateStatus::RolledBack { failed });
            }
            Start::Updated => return self.confirm_start(commands),
        }
        ControlFlow::Continue(())
    }

    /// Wait for a sign that this version works. The old version waits for it as well, so nothing
    /// else may come before it.
    fn confirm_start(&mut self, commands: &mpsc::Receiver<Command>) -> ControlFlow<()> {
        for command in commands {
            if let Command::SetQuiet(_) = command {
                self.handle(command)?;
                continue;
            }
            // A click in the window proves it as well
            info!("The update to version {} works", self.version);
            self.installation.confirm();
            self.report(UpdateStatus::Updated);
            return self.handle(command);
        }
        ControlFlow::Break(())
    }

    /// Sleep until the next command or until something is due, and handle it.
    fn handle_next(&mut self, commands: &mpsc::Receiver<Command>) -> ControlFlow<()> {
        let (at, due) = self.plan.next();
        match commands.recv_timeout(at.saturating_duration_since(Instant::now())) {
            Ok(command) => return self.handle(command),
            Err(RecvTimeoutError::Disconnected) => return ControlFlow::Break(()),
            Err(RecvTimeoutError::Timeout) => {}
        }
        match due {
            Due::Check => self.check(false),
            Due::Installation if (self.can_restart)() => {
                info!("Nobody is disturbed, installing the update");
                return self.install(Some(commands));
            }
            Due::Installation => {
                debug!("The application could not start now, installing the update later");
                self.plan.postpone_installation(Instant::now());
            }
        }
        ControlFlow::Continue(())
    }

    fn handle(&mut self, command: Command) -> ControlFlow<()> {
        match command {
            Command::Check => self.check(true),
            Command::Download => {
                let was_known = self.plan.has_offer();
                if !was_known {
                    self.check(true);
                }
                // The check does not download a broken version, although the user wants that
                if was_known || self.plan.is_offer_broken() {
                    let step = self.plan.download(Instant::now());
                    self.carry_out(step);
                }
            }
            Command::Install => return self.install(None),
            Command::SetQuiet(is_quiet) => self.plan.set_quiet(is_quiet, Instant::now()),
            Command::PreferencesChanged => {
                let step = self.plan.preferences_changed(Instant::now());
                self.carry_out(step);
            }
            // Only matters after an update
            Command::ConfirmStart => {}
        }
        ControlFlow::Continue(())
    }

    fn carry_out(&mut self, step: Option<Step>) {
        match step {
            Some(Step::Report(status)) => self.report(status),
            Some(Step::Download(version, package)) => {
                let result = self.fetch(&version, &package);
                let now = Instant::now();
                let status = self.plan.downloaded(version, package, result, now);
                self.report(status);
            }
            None => {}
        }
    }

    /// Look for a new version, and download it if that is wanted. Says nothing about a check that
    /// leads to nothing new, unless the user has asked for it.
    fn check(&mut self, by_user: bool) {
        if let Some(wait) = self.plan.wait_before_check(Moment::now()) {
            debug!("Not checking for updates, GitHub wants to be left alone for {wait:?}");
            if by_user {
                let error = UpdateError::RateLimited { wait };
                self.report(self.plan.answer_without_check(error));
            }
            return;
        }

        if by_user {
            self.report(UpdateStatus::Checking);
        }
        let Answer { release, wait } = self.feed.latest();
        let now = Moment::now();
        let latest = release.as_ref().ok().map(|release| &release.version);
        self.plan.checked(latest, wait, now);
        let step = match release {
            Ok(release) if release.version > self.version => {
                self.plan.consider(release, by_user, now.instant)
            }
            Ok(release) => {
                debug!("Version {} is the latest", release.version);
                self.installation.discard_downloads();
                self.plan.withdraw_offer(by_user, now.instant)
            }
            Err(error) => self.plan.check_failed(error, by_user, now.instant),
        };
        self.carry_out(step);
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

    /// Swap the executables. Nothing is left to do for the updater if that works.
    ///
    /// Without a click, `interruptions` has the commands that can stop it until the last moment.
    fn install(&mut self, interruptions: Option<&mpsc::Receiver<Command>>) -> ControlFlow<()> {
        let Some(download) = self.plan.ready().cloned() else {
            return ControlFlow::Continue(());
        };
        self.report(UpdateStatus::Installing {
            version: download.version.clone(),
        });
        if let Err(error) = self.examine(&download) {
            return self.give_up_installation(download, error);
        }

        if let Some(commands) = interruptions {
            // That took a moment, in which an app may have started or the user come back
            for command in commands.try_iter() {
                self.handle(command)?;
            }
            if self.plan.ready() != Some(&download) {
                // One of the commands was about the update, and has reported what came of it
                return ControlFlow::Continue(());
            }
            if !self.plan.may_install_itself(Instant::now()) {
                info!("Somebody would be disturbed now, installing the update later");
                self.report(UpdateStatus::Ready {
                    version: download.version,
                });
                return ControlFlow::Continue(());
            }
        }

        let (from, to) = (self.version.to_string(), download.version.to_string());
        if let Err(e) = self.installation.install(&download.path, &from, &to) {
            return self.give_up_installation(download, UpdateError::Replace(e));
        }
        self.report(UpdateStatus::Installed);
        ControlFlow::Break(())
    }

    /// The download may have been there for weeks, and has never been started.
    fn examine(&self, download: &Download) -> Result<(), UpdateError> {
        download.package.fingerprint.verify(&download.path)?;
        (self.probe)(&download.path, &download.version)
    }

    fn give_up_installation(&mut self, download: Download, error: UpdateError) -> ControlFlow<()> {
        let status = self
            .plan
            .installation_failed(download, error, Instant::now());
        self.report(status);
        ControlFlow::Continue(())
    }

    fn report(&self, status: UpdateStatus) {
        (self.on_status)(status);
    }
}

#[cfg(test)]
mod tests;
