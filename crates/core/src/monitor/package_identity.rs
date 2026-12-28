//! Tells which package a process belongs to.

use crate::error::{EasyHdrError, Result};

/// Package family name of a process, or `None` if it has no package identity.
///
/// Fails for protected processes and for processes that have exited. That says nothing about the
/// package.
#[cfg(windows)]
#[expect(unsafe_code, reason = "Windows FFI for the package of a process")]
pub fn package_family_name(pid: u32) -> Result<Option<String>> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows::Win32::Foundation::{APPMODEL_ERROR_NO_PACKAGE, HANDLE};
    use windows::Win32::Storage::Packaging::Appx::{
        GetPackageFamilyName, PACKAGE_FAMILY_NAME_MAX_LENGTH,
    };
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows::core::PWSTR;

    // SAFETY: `OpenProcess` takes no pointers. If it succeeds, the handle is valid, and nothing else
    // owns it.
    let process = unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
            .map(|process| OwnedHandle::from_raw_handle(process.0))
    }?;

    // One more for the null terminator
    let mut name = [0; PACKAGE_FAMILY_NAME_MAX_LENGTH as usize + 1];
    let mut length = PACKAGE_FAMILY_NAME_MAX_LENGTH + 1;
    // SAFETY: the handle is open, and `name` has room for `length` units.
    let result = unsafe {
        GetPackageFamilyName(
            HANDLE(process.as_raw_handle()),
            &raw mut length,
            Some(PWSTR(name.as_mut_ptr())),
        )
    };
    if result == APPMODEL_ERROR_NO_PACKAGE {
        return Ok(None);
    }
    let failed = |e| EasyHdrError::UwpDetection(e);
    result.ok().map_err(|e| failed(e.into()))?;

    let name = name.split(|&unit| unit == 0).next().unwrap_or_default();
    let name = String::from_utf16(name).map_err(|e| failed(e.into()))?;
    Ok(Some(name))
}

/// Only Windows has packages.
#[cfg(not(windows))]
pub fn package_family_name(_pid: u32) -> Result<Option<String>> {
    Err(EasyHdrError::UwpDetection(
        "Packages only exist on Windows".into(),
    ))
}

#[cfg(all(test, windows))]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_process_without_a_package_is_not_an_error() {
        assert_eq!(package_family_name(std::process::id()).unwrap(), None);
        // The idle process cannot be opened
        assert!(package_family_name(0).is_err());
    }
}
