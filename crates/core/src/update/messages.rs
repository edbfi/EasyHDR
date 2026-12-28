//! What the updater can be told, and what it has to say.

use super::error::UpdateError;
use semver::Version;
use std::sync::mpsc;
use tracing::debug;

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
    /// This version is back, because the newer one did not start
    RolledBack {
        /// The newer version, as the record of the update calls it
        failed: String,
    },
    /// Looking for a new version did not work
    CheckFailed {
        /// What went wrong
        error: UpdateError,
    },
    /// Downloading or installing the newer version did not work
    Failed {
        /// The newer version
        version: Version,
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
