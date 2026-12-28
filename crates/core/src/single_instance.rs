//! Single instance enforcement through a named mutex.

use thiserror::Error;
use win32::{ERROR_ACCESS_DENIED, NamedMutex};

/// Why this instance must not start
#[derive(Debug, Error)]
pub enum SingleInstanceError {
    /// Only one instance may control HDR
    #[error("Another instance of EasyHDR is already running")]
    AlreadyRunning,

    /// Windows does not tell whether there is another one
    #[error(transparent)]
    Windows(#[from] win32::Error),
}

/// Keeps other instances from starting until it is dropped
#[must_use = "other instances can start as soon as the guard is dropped"]
pub struct SingleInstanceGuard {
    _mutex: NamedMutex,
}

impl SingleInstanceGuard {
    /// Create the guard, or fail if another instance is running.
    pub fn new() -> Result<Self, SingleInstanceError> {
        let (guard, is_first) = Self::open()?;
        if is_first {
            Ok(guard)
        } else {
            Err(SingleInstanceError::AlreadyRunning)
        }
    }

    /// Take over from the instance that started this one, and that is about to end. Until both of
    /// them are gone, no other instance can start.
    pub fn join() -> Result<Self, SingleInstanceError> {
        Self::open().map(|(guard, _)| guard)
    }

    /// Create the guard, and tell whether it is the only one.
    fn open() -> Result<(Self, bool), SingleInstanceError> {
        let (mutex, is_first) = NamedMutex::create("Global\\EasyHDR_SingleInstance_Mutex")
            .map_err(|e| {
                // The mutex belongs to an administrator or another user
                if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
                    SingleInstanceError::AlreadyRunning
                } else {
                    e.into()
                }
            })?;
        Ok((Self { _mutex: mutex }, is_first))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::{SingleInstanceError, SingleInstanceGuard};
    use std::assert_matches;

    #[test]
    fn only_one_guard_exists_at_a_time() {
        let first = SingleInstanceGuard::new();
        assert!(first.is_ok(), "{:?}", first.err());
        assert_matches!(
            SingleInstanceGuard::new().err(),
            Some(SingleInstanceError::AlreadyRunning)
        );

        // An updated version keeps others away as well, before and after the old one ends
        let joined = SingleInstanceGuard::join();
        assert!(joined.is_ok(), "{:?}", joined.err());
        drop(first);
        assert!(SingleInstanceGuard::new().is_err());

        drop(joined);
        assert!(SingleInstanceGuard::new().is_ok());
    }
}
