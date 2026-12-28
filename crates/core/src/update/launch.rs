//! How this process was started, and what is left to be done about the last update.

use super::handover::start_old_version;
use super::installation::{Installation, patiently};
use super::process::{AFTER_UPDATE, WITH_WINDOW};
use super::record::Record;
use semver::Version;
use std::env;
use std::ffi::OsString;
use tracing::{error, info, warn};

/// How often a new version may fail to start before it is given up. One failure can also be a PC
/// that was switched off.
const MAX_STARTS: u32 = 2;

/// How this process was started
#[derive(Debug)]
pub struct Launch {
    installation: Installation,
    /// By the process of another version, which is still running
    is_handed_over: bool,
    shows_window: Option<bool>,
}

/// What an update has to do with this start
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// Nothing
    Normal,
    /// This version is new, and has to be confirmed once it runs
    Updated,
    /// This version is back, because the newer one did not start
    RolledBack {
        /// The newer version, as the record calls it
        failed: String,
    },
}

impl Launch {
    /// Look at the arguments of this process.
    pub fn of_this_process(installation: Installation) -> Self {
        Self::new(installation, env::args_os().skip(1))
    }

    fn new(installation: Installation, arguments: impl Iterator<Item = OsString>) -> Self {
        let mut arguments = arguments;
        // Without a record, somebody else has used the argument
        let is_handed_over = arguments.next().is_some_and(|first| first == AFTER_UPDATE)
            && !matches!(installation.record().read(), Ok(None));
        let shows_window = arguments
            .next()
            .filter(|_| is_handed_over)
            .map(|window| window == WITH_WINDOW);
        Self {
            installation,
            is_handed_over,
            shows_window,
        }
    }

    /// The executable of this process
    pub fn installation(&self) -> &Installation {
        &self.installation
    }

    /// Whether another version has started this process and keeps other instances away
    pub fn is_handed_over(&self) -> bool {
        self.is_handed_over
    }

    /// Whether the window was visible before an update. `None` leaves it to the settings.
    pub fn shows_window(&self) -> Option<bool> {
        self.shows_window
    }

    /// Continue the update that the record tells about, if there is one. To be called once no other
    /// instance can interfere.
    ///
    /// `None` means that this version has failed too often, so the old one was started in its place.
    /// The process has to end.
    pub fn begin(&self, version: &Version) -> Option<Start> {
        let record = self.installation.record();
        let found = match patiently(|| record.read()) {
            Ok(Some(found)) => found,
            Ok(None) => return Some(Start::Normal),
            Err(e) => {
                // This may be a new version, so the old one is kept until this one runs
                warn!("Failed to read the record of an update: {e}");
                return self.begin_new_version(Record::lost(&version.to_string()));
            }
        };

        let version = version.to_string();
        if found.to == version {
            return self.begin_new_version(found);
        }
        if found.rolled_back {
            warn!(
                "Version {} did not start, version {version} is back",
                found.to
            );
            return Some(Start::RolledBack { failed: found.to });
        }
        info!("The update to version {} did not take place", found.to);
        if let Err(e) = self.installation.finish() {
            warn!("Failed to clean up after an update: {e}");
        }
        Some(Start::Normal)
    }

    fn begin_new_version(&self, record: Record) -> Option<Start> {
        if record.rolled_back || record.starts >= MAX_STARTS {
            error!(
                "Version {} did not start properly before, giving up",
                record.to
            );
            if start_old_version(&self.installation, record, self.shows_window) {
                return None;
            }
            // All that is left is to try once more
            return Some(Start::Updated);
        }

        info!("Started after the update from version {}", record.from);
        let counted = Record {
            starts: record.starts + 1,
            ..record
        };
        if let Err(e) = self.installation.record().write(&counted) {
            warn!("Failed to count this start: {e}");
        }
        Some(Start::Updated)
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::super::process::HIDDEN;
    use super::super::test_swap::{NEW, OLD, Swap};
    use super::*;
    use std::fs;

    fn launched(test: &Swap, arguments: &[&str]) -> Launch {
        let arguments = arguments.iter().map(OsString::from);
        Launch::new(test.installation.clone(), arguments)
    }

    fn begin(test: &Swap, version: &Version) -> Option<Start> {
        launched(test, &[]).begin(version)
    }

    #[test]
    fn the_argument_only_counts_during_an_update() {
        let test = Swap::new();
        let launch = launched(&test, &[]);
        assert!(!launch.is_handed_over());
        assert_eq!(launch.shows_window(), None);
        for (window, shown) in [(WITH_WINDOW, true), (HIDDEN, false)] {
            let launch = launched(&test, &[AFTER_UPDATE, window]);
            assert!(launch.is_handed_over());
            assert_eq!(launch.shows_window(), Some(shown));
        }
        assert_eq!(launched(&test, &[AFTER_UPDATE]).shows_window(), None);

        test.installation.record().delete().unwrap();
        let launch = launched(&test, &[AFTER_UPDATE, HIDDEN]);
        assert!(!launch.is_handed_over());
        assert_eq!(launch.shows_window(), None);
    }

    /// The files of these tests are no programs, so the old version cannot be started in the end.
    #[test]
    fn a_version_that_keeps_failing_is_given_up() {
        let test = Swap::new();
        for starts in 1..=MAX_STARTS {
            assert_eq!(begin(&test, &NEW), Some(Start::Updated));
            assert_eq!(test.record().unwrap().starts, starts);
        }
        assert_eq!(begin(&test, &NEW), Some(Start::Updated));
        assert_eq!(test.installed(), "old");
        assert!(test.record().unwrap().rolled_back);
    }

    #[test]
    fn the_old_version_learns_that_it_is_back() {
        let test = Swap::new();
        test.installation.roll_back(test.record().unwrap()).unwrap();
        let failed = NEW.to_string();
        // Until it has taken note
        for _ in 0..2 {
            assert_eq!(
                begin(&test, &OLD),
                Some(Start::RolledBack {
                    failed: failed.clone()
                })
            );
        }
        test.installation.finish().unwrap();
        assert_eq!(begin(&test, &OLD), Some(Start::Normal));
    }

    #[test]
    fn a_swap_that_did_not_take_place_is_forgotten() {
        // Interrupted before the swap, or replaced by the user since then
        for version in [OLD, Version::new(3, 0, 0)] {
            let test = Swap::new();
            assert_eq!(begin(&test, &version), Some(Start::Normal));
            assert_eq!(test.record(), None);
        }
    }

    /// Whatever has happened to it, the old version may still be needed.
    #[test]
    fn a_broken_record_does_not_stop_the_way_back() {
        let test = Swap::new();
        let dir = test.dir.path().join("easyhdr.exe.update");
        fs::write(dir.join("update.json"), "{").unwrap();
        assert!(launched(&test, &[AFTER_UPDATE, HIDDEN]).is_handed_over());
        for _ in 0..MAX_STARTS {
            assert_eq!(begin(&test, &NEW), Some(Start::Updated));
            assert!(dir.join("old.exe").exists());
        }
        begin(&test, &NEW);
        assert_eq!(test.installed(), "old");
        let failed = NEW.to_string();
        assert_eq!(begin(&test, &OLD), Some(Start::RolledBack { failed }));
    }
}
