//! Mutexes that other processes can find by their name.

use crate::Result;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, HANDLE, WIN32_ERROR};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::{HSTRING, Owned};

/// Keeps a named mutex in existence until it is dropped
pub struct NamedMutex {
    _handle: Owned<HANDLE>,
}

impl NamedMutex {
    /// Create the mutex, owned by this thread, or open the existing one. Also tells whether it is
    /// new.
    pub fn create(name: &str) -> Result<(Self, bool)> {
        let name = HSTRING::from(name);
        // SAFETY: the name is null-terminated and outlives the call.
        let handle = unsafe { CreateMutexW(None, true, &name) };
        // For an existing mutex, `CreateMutexW` succeeds and sets this error. Read before anything
        // else can replace it.
        let is_new = WIN32_ERROR::from_thread() != ERROR_ALREADY_EXISTS;
        // SAFETY: the handle is valid, and nothing else closes it.
        let handle = unsafe { Owned::new(handle?) };
        Ok((Self { _handle: handle }, is_new))
    }
}
