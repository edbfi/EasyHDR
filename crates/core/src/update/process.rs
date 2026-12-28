//! Starting the executable of another version, and ending it.

use std::io;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// The first argument after an update, followed by one of the two others. Every version has to
/// understand them, so they must not change.
pub(super) const AFTER_UPDATE: &str = "--after-update";
pub(super) const WITH_WINDOW: &str = "with-window";
pub(super) const HIDDEN: &str = "hidden";

/// How often to look at another process. Counted, because the clock goes on while the PC sleeps.
pub(super) const POLL_INTERVAL: Duration = Duration::from_millis(50);
/// The exit code of a program that Windows ends because the user signs out or shuts down
pub(super) const SIGNED_OUT: i32 = 0x4001_0004;

pub(super) fn command(exe: &Path) -> Command {
    let mut command = Command::new(exe);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

pub(super) fn end(process: &mut Child) -> io::Result<()> {
    process.kill()?;
    process.wait().map(|_| ())
}
