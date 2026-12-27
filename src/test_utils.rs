//! Shared helpers for unit tests.

use std::ffi::OsString;
use std::sync::{Mutex, MutexGuard, PoisonError};
use tempfile::TempDir;

static APPDATA_LOCK: Mutex<()> = Mutex::new(());

/// Create a temporary directory that is removed when dropped.
pub fn create_test_dir() -> TempDir {
    tempfile::tempdir().expect("Failed to create temp directory")
}

/// Points `APPDATA` to a directory, and restores it when dropped
///
/// Tests that use it wait for each other, so they can run in parallel with all others.
pub struct AppdataGuard {
    original: Option<OsString>,
    _lock: MutexGuard<'static, ()>,
}

impl AppdataGuard {
    /// Set `APPDATA` to the given directory.
    pub fn new(temp_dir: &TempDir) -> Self {
        // The guard restores the variable even if a test panics, so a poisoned lock is fine
        let lock = APPDATA_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let original = std::env::var_os("APPDATA");
        set_appdata(Some(temp_dir.path().as_os_str().to_owned()));
        Self {
            original,
            _lock: lock,
        }
    }
}

impl Drop for AppdataGuard {
    fn drop(&mut self) {
        set_appdata(self.original.take());
    }
}

#[expect(
    unsafe_code,
    reason = "tests have no other way to redirect the app's files"
)]
fn set_appdata(value: Option<OsString>) {
    // SAFETY: on Windows, changing the environment is always safe. Elsewhere, no other thread may
    // access it outside of `std::env`, which has its own lock. `APPDATA_LOCK` is held, and nothing
    // in these tests calls C code that reads the environment.
    unsafe {
        match value {
            Some(value) => std::env::set_var("APPDATA", value),
            None => std::env::remove_var("APPDATA"),
        }
    }
}
