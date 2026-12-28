//! Single instance enforcement through a named mutex.

use thiserror::Error;

/// Why this instance must not start
#[derive(Debug, Error)]
pub enum SingleInstanceError {
    /// Only one instance may control HDR
    #[error("Another instance of EasyHDR is already running")]
    AlreadyRunning,

    /// Windows does not tell whether there is another one
    #[cfg(windows)]
    #[error(transparent)]
    Windows(#[from] windows::core::Error),
}

/// Keeps other instances from starting until it is dropped
#[must_use = "other instances can start as soon as the guard is dropped"]
pub struct SingleInstanceGuard {
    #[cfg(windows)]
    _mutex: windows::core::Owned<windows::Win32::Foundation::HANDLE>,
}

impl SingleInstanceGuard {
    /// Create the guard, or fail if another instance is running.
    #[cfg(windows)]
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
    #[cfg(windows)]
    pub fn join() -> Result<Self, SingleInstanceError> {
        Self::open().map(|(guard, _)| guard)
    }

    /// Create the guard, and tell whether it is the only one.
    #[cfg(windows)]
    #[expect(unsafe_code, reason = "Windows FFI for mutex creation")]
    fn open() -> Result<(Self, bool), SingleInstanceError> {
        use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, WIN32_ERROR};
        use windows::Win32::System::Threading::CreateMutexW;
        use windows::core::{Owned, w};

        // SAFETY: the name is null-terminated, and nothing else closes the new handle.
        let mutex = unsafe {
            CreateMutexW(None, true, w!("Global\\EasyHDR_SingleInstance_Mutex"))
                .map(|mutex| Owned::new(mutex))
        }
        .map_err(|e| {
            // The mutex belongs to an administrator or another user
            if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
                SingleInstanceError::AlreadyRunning
            } else {
                e.into()
            }
        })?;
        // For an existing mutex, `CreateMutexW` succeeds and sets this error.
        let is_first = WIN32_ERROR::from_thread() != ERROR_ALREADY_EXISTS;
        Ok((Self { _mutex: mutex }, is_first))
    }

    /// Always succeeds: only Windows runs the app.
    #[cfg(not(windows))]
    pub fn new() -> Result<Self, SingleInstanceError> {
        Ok(Self {})
    }

    /// Always succeeds: only Windows runs the app.
    #[cfg(not(windows))]
    pub fn join() -> Result<Self, SingleInstanceError> {
        Ok(Self {})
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
