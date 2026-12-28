//! Decides what is to be done about newer versions, and when.
//!
//! It is told what has happened and what time it is, and leaves the network and the executables to
//! the updater. So the state and the rules can be read, and tested, without either.

use super::error::UpdateError;
use super::memory::{Memory, UpdateSettings};
use super::messages::UpdateStatus;
use super::offer::{Download, Offer};
use super::release::{Package, Release};
use super::schedule::{Moment, Schedule};
use semver::Version;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::{error, info, warn};

/// How long nothing may have been disturbed before an update installs itself. An app may be about
/// to start again, or the user about to open the window again.
const QUIET_PERIOD: Duration = Duration::from_secs(30);

/// What follows from a decision
#[derive(Debug)]
pub(super) enum Step {
    /// Tell the user
    Report(UpdateStatus),
    /// Fetch the executable of a version, and pass on the result to [`Plan::downloaded`]
    Download(Version, Package),
}

/// What happens at some time if there is no command until then
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Due {
    Check,
    Installation,
}

pub(super) struct Plan {
    settings: Arc<dyn UpdateSettings>,
    /// A copy of what is in the settings, because nobody else changes it there
    memory: Memory,
    schedule: Schedule,
    /// The newer version, if there is one
    offer: Option<Offer>,
    /// Since when an installation would disturb nobody
    quiet_since: Option<Instant>,
}

impl Plan {
    pub fn new(settings: Arc<dyn UpdateSettings>, now: Moment) -> Self {
        let memory = settings.memory();
        Self {
            schedule: Schedule::after_startup(memory.last_check, now),
            settings,
            memory,
            offer: None,
            quiet_since: None,
        }
    }

    pub fn next(&self) -> (Instant, Due) {
        let check_at = self.schedule.next_check();
        match self.install_at() {
            Some(install_at) if install_at <= check_at => (install_at, Due::Installation),
            _ => (check_at, Due::Check),
        }
    }

    /// When the update installs itself, if nothing gets in between
    fn install_at(&self) -> Option<Instant> {
        self.ready()?;
        self.is_offer_automatic()
            .then_some(self.quiet_since? + QUIET_PERIOD)
    }

    pub fn may_install_itself(&self, now: Instant) -> bool {
        self.install_at().is_some_and(|at| at <= now)
    }

    pub fn set_quiet(&mut self, is_quiet: bool, now: Instant) {
        if is_quiet {
            self.quiet_since.get_or_insert(now);
        } else {
            self.quiet_since = None;
        }
    }

    /// Let the update wait for another quiet period.
    pub fn postpone_installation(&mut self, now: Instant) {
        self.quiet_since = Some(now);
    }

    pub fn has_offer(&self) -> bool {
        self.offer.is_some()
    }

    /// Whether the newer version is known not to start on this PC
    pub fn is_offer_broken(&self) -> bool {
        self.offer
            .as_ref()
            .is_some_and(|offer| self.memory.is_broken(offer.version()))
    }

    /// The update that only has to be installed
    pub fn ready(&self) -> Option<&Download> {
        match &self.offer {
            Some(Offer::Ready(download)) => Some(download),
            _ => None,
        }
    }

    /// Whether the newer version can be downloaded and installed without a click
    fn is_offer_automatic(&self) -> bool {
        self.offer
            .as_ref()
            .is_some_and(|offer| offer.package().is_some())
            && !self.is_offer_broken()
            && self.settings.is_automatic()
    }

    /// How long GitHub still wants to be left alone, also if it said so in an earlier session. The
    /// next check waits for that, too.
    pub fn wait_before_check(&mut self, now: Moment) -> Option<Duration> {
        let wait = self.memory.requested_wait(now.timestamp)?;
        self.schedule.postpone_check(wait, now.instant);
        Some(wait)
    }

    /// Remember a check, whether it worked or not, and how long GitHub wants to be left alone now.
    pub fn checked(&mut self, latest: Option<&Version>, wait: Option<Duration>, now: Moment) {
        self.remember(|memory| {
            memory.last_check = now.timestamp;
            memory.no_check_before = wait.map_or(0, |wait| now.timestamp + wait.as_secs());
            if let Some(version) = latest {
                memory.latest_version = Some(version.clone());
            }
        });
    }

    /// Decide what to do with a newer version. Says nothing if there is nothing new, unless the user
    /// has asked for it.
    pub fn consider(&mut self, release: Release, by_user: bool, now: Instant) -> Option<Step> {
        let was_shown = self.has_offer();
        self.offer.take_if(|known| !known.is_of(&release));
        let is_news = self.offer.is_none();
        if is_news {
            info!("Version {} is available", release.version);
            self.schedule.forget_failures();
        }
        let offer = self.offer.get_or_insert_with(|| Offer::new(release, now));
        let status = offer.status();
        match offer {
            Offer::Announced { since, .. } => {
                if is_news || by_user {
                    info!("Its executable is not there yet");
                }
                self.schedule.check_for_package(*since, now);
            }
            _ => self.schedule.check_as_usual(now),
        }

        if self.ready().is_none() {
            if self.is_offer_automatic() {
                return self.download(now);
            }
            if is_news && (was_shown || !self.is_offer_broken()) {
                return Some(Step::Report(status));
            }
        }
        by_user.then_some(Step::Report(status))
    }

    /// There is no newer version, or not any more.
    pub fn withdraw_offer(&mut self, by_user: bool, now: Instant) -> Option<Step> {
        self.schedule.forget_failures();
        self.schedule.check_as_usual(now);
        let was_shown = self.offer.take().is_some();
        if by_user {
            Some(Step::Report(UpdateStatus::UpToDate))
        } else {
            was_shown.then_some(Step::Report(UpdateStatus::Idle))
        }
    }

    pub fn check_failed(
        &mut self,
        error: UpdateError,
        by_user: bool,
        now: Instant,
    ) -> Option<Step> {
        warn!("Update check failed: {error}");
        self.schedule.check_after_failure(&error, now);
        by_user.then(|| Step::Report(self.answer_without_check(error)))
    }

    /// The answer to a user whose check did not work. What was found before still counts.
    pub fn answer_without_check(&self, error: UpdateError) -> UpdateStatus {
        match &self.offer {
            Some(offer) if offer.package().is_some() => offer.status(),
            _ => UpdateStatus::CheckFailed { error },
        }
    }

    /// Download the newer version if that takes no click any more.
    pub fn preferences_changed(&mut self, now: Instant) -> Option<Step> {
        if self.ready().is_none() && self.is_offer_automatic() {
            self.download(now)
        } else {
            None
        }
    }

    /// Download the newer version, or say why that is not possible.
    pub fn download(&mut self, now: Instant) -> Option<Step> {
        let offer = self.offer.as_ref()?;
        let Some(package) = offer.package() else {
            return Some(Step::Report(offer.status()));
        };
        let version = offer.version().clone();
        if let Some(wait) = self.schedule.wait_for_downloads(now) {
            self.schedule.postpone_check(wait, now);
            let error = UpdateError::RateLimited { wait };
            return Some(Step::Report(UpdateStatus::Failed { version, error }));
        }
        Some(Step::Download(version, package.clone()))
    }

    /// Go on after a [`Step::Download`], which has left the executable at a path.
    pub fn downloaded(
        &mut self,
        version: Version,
        package: Package,
        result: Result<PathBuf, UpdateError>,
        now: Instant,
    ) -> UpdateStatus {
        match result {
            Ok(path) => {
                info!("Version {version} is ready");
                self.schedule.check_as_usual(now);
                let download = Download {
                    version,
                    package,
                    path,
                };
                self.offer.insert(Offer::Ready(download)).status()
            }
            Err(error) => {
                warn!("Failed to download version {version}: {error}");
                self.schedule.check_after_failure(&error, now);
                if let UpdateError::RateLimited { wait } = error {
                    self.schedule.forbid_downloads(wait, now);
                }
                UpdateStatus::Failed { version, error }
            }
        }
    }

    /// The download is of no use. The next one may be.
    pub fn installation_failed(
        &mut self,
        Download {
            version, package, ..
        }: Download,
        error: UpdateError,
        now: Instant,
    ) -> UpdateStatus {
        error!("Failed to install version {version}: {error}");
        if matches!(error, UpdateError::DoesNotStart(_)) {
            self.remember_broken(Some(version.clone()));
        }
        self.schedule.check_after_failure(&error, now);
        self.offer = Some(Offer::Available {
            version: version.clone(),
            package,
        });
        UpdateStatus::Failed { version, error }
    }

    /// Never install this version again without a click.
    pub fn remember_broken(&mut self, version: Option<Version>) {
        self.remember(|memory| memory.broken_version = version);
    }

    fn remember(&mut self, change: impl FnOnce(&mut Memory)) {
        change(&mut self.memory);
        if let Err(e) = self.settings.remember(&self.memory) {
            warn!("Failed to save what is known about updates: {e}");
        }
    }
}

#[cfg(test)]
mod tests;
