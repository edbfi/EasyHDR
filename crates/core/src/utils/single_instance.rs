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
        use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
        use windows::Win32::System::Threading::CreateMutexW;
        use windows::core::{Owned, w};

        // SAFETY: the name is null-terminated, and nothing else closes the new handle.
        let mutex = unsafe {
            Owned::new(CreateMutexW(
                None,
                true,
                w!("Global\\EasyHDR_SingleInstance_Mutex"),
            )?)
        };
        // For an existing mutex, `CreateMutexW` succeeds and sets this error.
        // SAFETY: reading the last error has no preconditions.
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            return Err(EasyHdrError::ConfigError(
                "Another instance of EasyHDR is already running".into(),
            ));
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

    #[test]
    fn only_one_guard_exists_at_a_time() {
        let first = SingleInstanceGuard::new();
        assert!(first.is_ok());
        assert!(SingleInstanceGuard::new().is_err());

        drop(first);
        assert!(SingleInstanceGuard::new().is_ok());
    }
}
