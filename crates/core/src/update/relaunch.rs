//! Handing over from the process of one version to that of another.
//!
//! The old process keeps the single-instance mutex until the new one runs, so there is no moment
//! in which a third one could get in between. The new process knows from its arguments and the
//! record that it may join.
//!
//! Only one process can use the log at a time, so a process that waits for another one is silent.

use super::error::UpdateError;
use super::installation::{Installation, patiently};
use super::record::Record;
use crate::utils::logging;
use semver::Version;
use std::env;
use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;
use tracing::{error, info, warn};

/// The first argument if an executable is only to show that it can start, followed by the version
/// that it should be. Every
/// version that can be updated to has to understand it, so it must not change. The same goes for
/// the exit code.
const PROBE: &str = "--answer-update-probe";
const PROBE_ANSWER: i32 = 57;
/// The first argument after an update, followed by one of the two others. Must not change either.
const AFTER_UPDATE: &str = "--after-update";
const WITH_WINDOW: &str = "with-window";
const HIDDEN: &str = "hidden";

/// How often to look at another process. Counted, because the clock goes on while the PC sleeps.
const POLL_INTERVAL: Duration = Duration::from_millis(50);
/// Half a minute, because a virus scanner may check the whole file first
const PROBE_POLLS: u32 = 600;
/// A minute, until the window or the tray icon has been there for a few seconds
const START_POLLS: u32 = 1200;
/// The exit code of a program that Windows ends because the user signs out or shuts down
const SIGNED_OUT: i32 = 0x4001_0004;
/// How often a new version may fail to start before it is given up. One failure can also be a PC
/// that was switched off.
const MAX_STARTS: u32 = 2;

/// End the process with the right answer if this is only a probe. To be called before anything
/// else.
pub fn answer_probe(version: &str) {
    let mut arguments = env::args_os().skip(1);
    if arguments.next().is_some_and(|first| first == PROBE) {
        // With another version than announced, it would be found and installed again and again
        let is_expected = arguments.next().is_some_and(|expected| expected == version);
        std::process::exit(if is_expected { PROBE_ANSWER } else { 1 });
    }
}

/// Find out whether an executable starts on this PC, is the right version, and knows how to be
/// handed over to.
pub(super) fn probe(exe: &Path, version: &Version) -> Result<(), UpdateError> {
    let failed = |e: io::Error| UpdateError::DoesNotStart(e.to_string());
    let mut child = patiently(|| {
        without_error_dialogs(|| command(exe).arg(PROBE).arg(version.to_string()).spawn())
    })
    .map_err(failed)?;
    for _ in 0..PROBE_POLLS {
        if let Some(status) = child.try_wait().map_err(failed)? {
            return match status.code() {
                Some(PROBE_ANSWER) => Ok(()),
                // That says nothing about the version
                Some(SIGNED_OUT) => {
                    let ending = io::Error::other("Windows is ending the session");
                    Err(UpdateError::Replace(ending))
                }
                _ => Err(UpdateError::DoesNotStart(format!("it ended with {status}"))),
            };
        }
        thread::sleep(POLL_INTERVAL);
    }
    if let Err(e) = end(&mut child) {
        warn!("Failed to end the new version: {e}");
    }
    Err(UpdateError::DoesNotStart("it does not answer".to_string()))
}

/// Windows tells the user about a program that cannot start, and waits for an answer. A new process
/// inherits whether that is wanted.
#[cfg(windows)]
#[expect(unsafe_code, reason = "Windows FFI for the error mode")]
fn without_error_dialogs<T>(start: impl FnOnce() -> T) -> T {
    use windows::Win32::System::Diagnostics::Debug::{
        SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
    };

    // SAFETY: the call takes no pointers and has no preconditions.
    let previous = unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
    let result = start();
    // SAFETY: as above.
    unsafe { SetErrorMode(previous) };
    result
}

#[cfg(not(windows))]
fn without_error_dialogs<T>(start: impl FnOnce() -> T) -> T {
    start()
}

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
        /// The newer version
        failed: String,
    },
    /// This version has failed too often, so the old one was started in its place. The process has
    /// to end.
    GivenUp,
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
    pub fn begin(&self, version: &Version) -> Start {
        let record = self.installation.record();
        let found = match patiently(|| record.read()) {
            Ok(Some(found)) => found,
            Ok(None) => return Start::Normal,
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
            return Start::RolledBack { failed: found.to };
        }
        info!("The update to version {} did not take place", found.to);
        if let Err(e) = self.installation.finish() {
            warn!("Failed to clean up after an update: {e}");
        }
        Start::Normal
    }

    fn begin_new_version(&self, record: Record) -> Start {
        if record.rolled_back || record.starts >= MAX_STARTS {
            error!(
                "Version {} did not start properly before, giving up",
                record.to
            );
            if start_old_version(&self.installation, record, self.shows_window) {
                return Start::GivenUp;
            }
            // All that is left is to try once more
            return Start::Updated;
        }

        info!("Started after the update from version {}", record.from);
        let counted = Record {
            starts: record.starts + 1,
            ..record
        };
        if let Err(e) = self.installation.record().write(&counted) {
            warn!("Failed to count this start: {e}");
        }
        Start::Updated
    }
}

/// Start the version that was installed, and wait until it runs. If it does not, put this version
/// back and start it again. The process has to end afterwards.
pub fn hand_over(installation: &Installation, shows_window: bool) {
    let failed = try_new_version(installation, || run_new_version(installation, shows_window));
    if let Some(record) = failed {
        start_old_version(installation, record, Some(shows_window));
    }
}

/// Returns the record of the update if the new version does not run.
fn try_new_version(
    installation: &Installation,
    mut run: impl FnMut() -> Result<(), String>,
) -> Option<Record> {
    let written = patiently(|| installation.record().read()).ok().flatten();
    let mut problem = run().err()?;
    let mut found = patiently(|| installation.record().read());
    if let (Ok(None), Some(record)) = (&found, &written) {
        // It was confirmed just before it was ended. It works, so it gets another chance, for which
        // it needs the record again.
        warn!("Starting the new version once more: {problem}");
        patiently(|| installation.record().write(record))
            .inspect_err(|e| error!("Failed to prepare that: {e}"))
            .ok()?;
        problem = run().err()?;
        found = patiently(|| installation.record().read());
    }

    error!("The new version does not run: {problem}");
    found.unwrap_or_else(|e| {
        warn!("Failed to read the record of the update: {e}");
        Some(written.unwrap_or_else(|| Record::lost("unknown")))
    })
}

fn run_new_version(installation: &Installation, shows_window: bool) -> Result<(), String> {
    let result = start(installation, Some(shows_window))
        .map_err(|e| e.to_string())
        .and_then(|mut new| {
            supervise(&mut new, installation, START_POLLS).or_else(|problem| {
                // Two versions at a time would be worse. The next start sorts it out.
                end(&mut new).map_or(Ok(()), |()| Err(problem))
            })
        });
    if result.is_err() {
        logging::resume();
    }
    result
}

/// Wait until the other version has deleted the record, which means that it runs and keeps other
/// instances away itself.
fn supervise(other: &mut Child, installation: &Installation, polls: u32) -> Result<(), String> {
    let is_confirmed = || matches!(installation.record().read(), Ok(None));
    for _ in 0..polls {
        if is_confirmed() {
            return Ok(());
        }
        if let Ok(Some(status)) = other.try_wait() {
            if status.code() == Some(SIGNED_OUT) {
                // That says nothing about the version. The next start continues with the record.
                return Ok(());
            }
            if !status.success() {
                return Err(format!("it ended with {status}"));
            }
            // The user has closed it already
            return installation.finish().map_err(|e| e.to_string());
        }
        thread::sleep(POLL_INTERVAL);
    }
    if is_confirmed() {
        return Ok(());
    }
    Err("it did not finish starting".to_string())
}

/// Returns whether the old version was started.
fn start_old_version(
    installation: &Installation,
    record: Record,
    shows_window: Option<bool>,
) -> bool {
    let started = installation
        .roll_back(record)
        .and_then(|()| start(installation, shows_window));
    match started {
        Ok(mut old) => {
            if let Err(problem) = supervise(&mut old, installation, START_POLLS)
                // Otherwise it may still use the log
                && matches!(old.try_wait(), Ok(Some(_)))
            {
                logging::resume();
                error!("The old version does not run either: {problem}");
            }
            true
        }
        Err(e) => {
            logging::resume();
            error!("Failed to return to the old version: {e}");
            false
        }
    }
}

/// Start the version that is installed, and leave the log to it.
fn start(installation: &Installation, shows_window: Option<bool>) -> io::Result<Child> {
    let window = shows_window.map(|shown| if shown { WITH_WINDOW } else { HIDDEN });
    info!("Starting {}", installation.exe().display());
    logging::pause();
    patiently(|| {
        command(installation.exe())
            .arg(AFTER_UPDATE)
            .args(window)
            .spawn()
    })
}

fn command(exe: &Path) -> Command {
    let mut command = Command::new(exe);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

fn end(process: &mut Child) -> io::Result<()> {
    process.kill()?;
    process.wait().map(|_| ())
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::assert_matches;
    use std::fs;
    use tempfile::TempDir;

    const OLD: Version = Version::new(1, 0, 0);
    const NEW: Version = Version::new(2, 0, 0);

    struct Fixture {
        installation: Installation,
        dir: TempDir,
    }

    impl Fixture {
        /// After the swap, before the new version was started
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let exe = dir.path().join("easyhdr.exe");
            let package = dir.path().join("package.exe");
            fs::write(&exe, "old").unwrap();
            fs::write(&package, "new").unwrap();
            let installation = Installation::at(exe);
            fs::create_dir(dir.path().join("easyhdr.exe.update")).unwrap();
            installation
                .install(&package, &OLD.to_string(), &NEW.to_string())
                .unwrap();
            Self { installation, dir }
        }

        fn launch(&self, arguments: &[&str]) -> Launch {
            let arguments = arguments.iter().map(OsString::from);
            Launch::new(self.installation.clone(), arguments)
        }

        fn begin(&self, version: &Version) -> Start {
            self.launch(&[]).begin(version)
        }

        fn record(&self) -> Option<Record> {
            self.installation.record().read().unwrap()
        }

        fn installed(&self) -> String {
            fs::read_to_string(self.installation.exe()).unwrap()
        }
    }

    fn process(success: bool) -> Child {
        let code = if success { "exit 0" } else { "exit 3" };
        cfg_select! {
            windows => { Command::new("cmd").args(["/c", code]).spawn().unwrap() }
            _ => { Command::new("sh").args(["-c", code]).spawn().unwrap() }
        }
    }

    #[test]
    fn the_argument_only_counts_during_an_update() {
        let test = Fixture::new();
        let launch = test.launch(&[]);
        assert!(!launch.is_handed_over());
        assert_eq!(launch.shows_window(), None);
        for (window, shown) in [(WITH_WINDOW, true), (HIDDEN, false)] {
            let launch = test.launch(&[AFTER_UPDATE, window]);
            assert!(launch.is_handed_over());
            assert_eq!(launch.shows_window(), Some(shown));
        }
        assert_eq!(test.launch(&[AFTER_UPDATE]).shows_window(), None);

        test.installation.record().delete().unwrap();
        let launch = test.launch(&[AFTER_UPDATE, HIDDEN]);
        assert!(!launch.is_handed_over());
        assert_eq!(launch.shows_window(), None);
    }

    /// The files of these tests are no programs, so the old version cannot be started in the end.
    #[test]
    fn a_version_that_keeps_failing_is_given_up() {
        let test = Fixture::new();
        for starts in 1..=MAX_STARTS {
            assert_eq!(test.begin(&NEW), Start::Updated);
            assert_eq!(test.record().unwrap().starts, starts);
        }
        assert_eq!(test.begin(&NEW), Start::Updated);
        assert_eq!(test.installed(), "old");
        assert!(test.record().unwrap().rolled_back);
    }

    #[test]
    fn the_old_version_learns_that_it_is_back() {
        let test = Fixture::new();
        test.installation.roll_back(test.record().unwrap()).unwrap();
        let failed = NEW.to_string();
        // Until it has taken note
        for _ in 0..2 {
            assert_eq!(
                test.begin(&OLD),
                Start::RolledBack {
                    failed: failed.clone()
                }
            );
        }
        test.installation.finish().unwrap();
        assert_eq!(test.begin(&OLD), Start::Normal);
    }

    #[test]
    fn a_swap_that_did_not_take_place_is_forgotten() {
        // Interrupted before the swap, or replaced by the user since then
        for version in [OLD, Version::new(3, 0, 0)] {
            let test = Fixture::new();
            assert_eq!(test.begin(&version), Start::Normal);
            assert_eq!(test.record(), None);
        }
    }

    /// Whatever has happened to it, the old version may still be needed.
    #[test]
    fn a_broken_record_does_not_stop_the_way_back() {
        let test = Fixture::new();
        let dir = test.dir.path().join("easyhdr.exe.update");
        fs::write(dir.join("update.json"), "{").unwrap();
        assert!(test.launch(&[AFTER_UPDATE, HIDDEN]).is_handed_over());
        for _ in 0..MAX_STARTS {
            assert_eq!(test.begin(&NEW), Start::Updated);
            assert!(dir.join("old.exe").exists());
        }
        test.begin(&NEW);
        assert_eq!(test.installed(), "old");
        let failed = NEW.to_string();
        assert_eq!(test.begin(&OLD), Start::RolledBack { failed });
    }

    #[test]
    fn the_new_version_has_to_confirm_the_update() {
        let supervise = |test: &Fixture, mut process, polls| {
            super::supervise(&mut process, &test.installation, polls)
        };
        let long = 400;

        let test = Fixture::new();
        assert!(supervise(&test, process(false), long).is_err());
        assert!(supervise(&test, process(false), 0).is_err());
        assert!(test.record().is_some());

        // Closed by the user
        supervise(&test, process(true), long).unwrap();
        assert_eq!(test.record(), None);

        let test = Fixture::new();
        test.installation.finish().unwrap();
        supervise(&test, process(false), long).unwrap();
        // Also in the last moment
        supervise(&test, process(false), 0).unwrap();
    }

    #[test]
    fn a_version_that_was_confirmed_and_ended_is_started_once_more() {
        for works_then in [true, false] {
            let test = Fixture::new();
            let mut runs = 0;
            let failed = try_new_version(&test.installation, || {
                runs += 1;
                // It could not join without the record
                assert!(test.record().is_some());
                // The version deletes everything that the update has left behind
                fs::remove_dir_all(test.dir.path().join("easyhdr.exe.update")).unwrap();
                if runs == 2 && works_then {
                    Ok(())
                } else {
                    Err("ended too early".to_string())
                }
            });
            assert_eq!((runs, failed), (2, None));
            assert_eq!(test.installed(), "new");
        }
    }

    #[test]
    fn a_file_that_is_no_program_does_not_pass_the_probe() {
        let test = Fixture::new();
        assert_matches!(
            probe(test.installation.exe(), &NEW),
            Err(UpdateError::DoesNotStart(_))
        );
    }
}
