//! Single instance enforcement through a named mutex.

use crate::error::Result;

/// Keeps other instances from starting until it is dropped
#[must_use = "other instances can start as soon as the guard is dropped"]
pub struct SingleInstanceGuard {
    #[cfg(windows)]
    _mutex: windows::core::Owned<windows::Win32::Foundation::HANDLE>,
}

impl SingleInstanceGuard {
    /// Create the guard, or fail if another instance is running.
    #[cfg(windows)]
    #[expect(unsafe_code, reason = "Windows FFI for mutex creation")]
    pub fn new() -> Result<Self> {
        use crate::error::EasyHdrError;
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
                EasyHdrError::AlreadyRunning
            } else {
                e.into()
            }
        })?;
        // For an existing mutex, `CreateMutexW` succeeds and sets this error.
        if WIN32_ERROR::from_thread() == ERROR_ALREADY_EXISTS {
            return Err(EasyHdrError::AlreadyRunning);
        }
        Ok(Self { _mutex: mutex })
    }

    /// Always succeeds: only Windows runs the app.
    #[cfg(not(windows))]
    pub fn new() -> Result<Self> {
        Ok(Self {})
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::SingleInstanceGuard;
    use crate::error::EasyHdrError;
    use std::assert_matches;

    #[test]
    fn only_one_guard_exists_at_a_time() {
        let first = SingleInstanceGuard::new();
        assert!(first.is_ok(), "{:?}", first.err());
        assert_matches!(
            SingleInstanceGuard::new().err(),
            Some(EasyHdrError::AlreadyRunning)
        );

        drop(first);
        assert!(SingleInstanceGuard::new().is_ok());
    }
}
