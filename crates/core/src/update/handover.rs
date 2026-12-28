//! Handing over from the process of one version to that of another.
//!
//! The old process keeps the single-instance mutex until the new one runs, so there is no moment
//! in which a third one could get in between. The new process knows from its arguments and the
//! record that it may join.
//!
//! Only one process can use the log at a time, so a process that waits for another one is silent.

use super::installation::{Installation, patiently};
use super::process::{AFTER_UPDATE, HIDDEN, POLL_INTERVAL, SIGNED_OUT, WITH_WINDOW, command, end};
use super::record::Record;
use crate::utils::logging;
use std::io;
use std::process::Child;
use std::thread;
use tracing::{error, info, warn};

/// A minute, until the window or the tray icon has been there for a few seconds
const START_POLLS: u32 = 1200;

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

/// Put the old version back, and wait until it runs. Returns whether it was started.
pub(super) fn start_old_version(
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

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::super::test_swap::Swap;
    use super::*;
    use std::fs;
    use std::process::Command;

    fn process(success: bool) -> Child {
        let code = if success { "exit 0" } else { "exit 3" };
        cfg_select! {
            windows => { Command::new("cmd").args(["/c", code]).spawn().unwrap() }
            _ => { Command::new("sh").args(["-c", code]).spawn().unwrap() }
        }
    }

    #[test]
    fn the_new_version_has_to_confirm_the_update() {
        let supervise = |test: &Swap, mut process, polls| {
            super::supervise(&mut process, &test.installation, polls)
        };
        let long = 400;

        let test = Swap::new();
        assert!(supervise(&test, process(false), long).is_err());
        assert!(supervise(&test, process(false), 0).is_err());
        assert!(test.record().is_some());

        // Closed by the user
        supervise(&test, process(true), long).unwrap();
        assert_eq!(test.record(), None);

        let test = Swap::new();
        test.installation.finish().unwrap();
        supervise(&test, process(false), long).unwrap();
        // Also in the last moment
        supervise(&test, process(false), 0).unwrap();
    }

    #[test]
    fn a_version_that_was_confirmed_and_ended_is_started_once_more() {
        for works_then in [true, false] {
            let test = Swap::new();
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
}
