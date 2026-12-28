//! Finding out whether a new version starts, before anything is replaced.

use super::error::UpdateError;
use super::installation::patiently;
use super::process::{POLL_INTERVAL, SIGNED_OUT, command, end};
use semver::Version;
use std::env;
use std::io;
use std::path::Path;
use std::thread;
use tracing::warn;

/// The first argument if an executable is only to show that it can start, followed by the version
/// that it should be. Every version that can be updated to has to understand it, so it must not
/// change. The same goes for the exit code.
const PROBE: &str = "--answer-update-probe";
const PROBE_ANSWER: i32 = 57;
/// Half a minute, because a virus scanner may check the whole file first
const PROBE_POLLS: u32 = 600;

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

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::assert_matches;

    #[test]
    fn a_file_that_is_no_program_does_not_pass() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("easyhdr.exe");
        std::fs::write(&exe, "new").unwrap();
        assert_matches!(
            probe(&exe, &Version::new(2, 0, 0)),
            Err(UpdateError::DoesNotStart(_))
        );
    }
}
