//! Processes: this one, and what others are running.

use crate::{Listing, ProcessListKind, Result};
use std::mem::DropGuard;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows::Wdk::System::SystemInformation::{
    NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS, SystemProcessInformation,
};
use windows::Win32::Foundation::{APPMODEL_ERROR_NO_PACKAGE, HANDLE, STATUS_INFO_LENGTH_MISMATCH};
use windows::Win32::Storage::Packaging::Appx::{
    GetPackageFamilyName, PACKAGE_FAMILY_NAME_MAX_LENGTH,
};
use windows::Win32::System::Diagnostics::Debug::{
    SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessHandleCount, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    SetProcessWorkingSetSize,
};
use windows::core::PWSTR;

/// Not in the `windows` crate yet
#[expect(non_upper_case_globals, reason = "Named like the constants of Windows")]
const SystemBasicProcessInformation: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(252);

/// Write a list of all processes to `buffer`, which is made of `u64` because Windows wants it to be
/// aligned.
///
/// There is no function for other information classes: for some of them, Windows follows pointers
/// that it finds in the buffer.
pub fn list_processes(kind: ProcessListKind, buffer: &mut [u64]) -> Result<Listing> {
    let class = match kind {
        ProcessListKind::Basic => SystemBasicProcessInformation,
        ProcessListKind::Full => SystemProcessInformation,
    };
    let mut length = 0;
    // SAFETY: the buffer is writable for its size, any content is valid for it, and these classes
    // do not read it. `length` is a live local variable.
    let status = unsafe {
        NtQuerySystemInformation(
            class,
            buffer.as_mut_ptr().cast(),
            u32::try_from(size_of_val(buffer)).unwrap_or(u32::MAX),
            &raw mut length,
        )
    };
    let length = length as usize;
    if status == STATUS_INFO_LENGTH_MISMATCH {
        return Ok(Listing::DoesNotFit(length));
    }
    status.ok()?;
    Ok(Listing::Written(length))
}

/// Package family name of a process, or `None` if it has no package identity.
///
/// Fails for protected processes and for processes that have exited. That says nothing about the
/// package.
pub fn package_family_name(pid: u32) -> Result<Option<String>> {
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
    result.ok()?;

    let name = name.split(|&unit| unit == 0).next().unwrap_or_default();
    Ok(Some(String::from_utf16(name)?))
}

/// Take all memory of this process out of its working set. It comes back page by page when it is used
/// again, and until then, Windows can give it to other programs.
pub fn trim_working_set() -> Result<()> {
    // SAFETY: the pseudo handle is always valid. These two sizes ask for this, and change no limits.
    unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) }
}

/// Number of handles that this process has open. Only for tests that look for leaks.
pub fn own_handle_count() -> Result<u32> {
    let mut count = 0;
    // SAFETY: the pseudo handle is always valid, and `count` is a live local variable.
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &raw mut count) }?;
    Ok(count)
}

/// Call `start`, which starts a program. If that cannot run, Windows does not tell the user about it
/// and wait for an answer: a new process inherits whether that is wanted.
///
/// The setting belongs to the whole process, so calls at the same time get in each other's way: it
/// can end up as the other one had changed it.
pub fn without_error_dialogs<T>(start: impl FnOnce() -> T) -> T {
    // SAFETY: the call takes no pointers and has no preconditions.
    let previous = unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
    // Also if `start` panics
    let _restore = DropGuard::new(previous, |previous| {
        // SAFETY: as above.
        unsafe { SetErrorMode(previous) };
    });
    start()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_without_a_package_is_not_an_error() {
        assert_eq!(package_family_name(std::process::id()), Ok(None));
        // The idle process cannot be opened
        assert!(package_family_name(0).is_err());
    }
}
