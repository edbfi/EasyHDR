//! What can go wrong with an update.

use crate::error::BoxError;
use std::io;
use std::time::Duration;
use thiserror::Error;

/// Why there is no update, or not yet
#[derive(Debug, Error)]
pub enum UpdateError {
    /// GitHub cannot be reached, or the connection was lost
    #[error("no connection to GitHub: {0}")]
    Connection(#[source] BoxError),

    /// GitHub does not want any more requests for a while
    #[error("GitHub allows the next request in {wait:?}")]
    RateLimited {
        /// How long to leave it alone
        wait: Duration,
    },

    /// GitHub answered, but not with what was asked for
    #[error("unexpected answer from GitHub: {0}")]
    Response(#[source] BoxError),

    /// The download is not the file that GitHub describes
    #[error("the download does not match the release: {0}")]
    Corrupt(String),

    /// The folder of the executable is read-only for this user
    #[error("the folder of the executable cannot be written to: {0}")]
    NotWritable(#[source] io::Error),

    /// The download cannot be stored
    #[error("the download cannot be stored: {0}")]
    Storage(#[source] io::Error),

    /// The new version does not run on this PC. The old one is in its place.
    #[error("the new version does not start: {0}")]
    DoesNotStart(String),

    /// The executables cannot be swapped. The old one is in its place.
    #[error("the executable cannot be replaced: {0}")]
    Replace(#[source] io::Error),
}

impl UpdateError {
    /// Tell a folder without write access from other problems with files.
    pub(super) fn storage(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                Self::NotWritable(error)
            }
            _ => Self::Storage(error),
        }
    }
}
