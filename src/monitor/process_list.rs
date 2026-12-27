//! Lists the running processes and the packages they belong to.

#![expect(unsafe_code, reason = "Windows FFI for listing and opening processes")]

use crate::error::{EasyHdrError, Result};
use crate::uwp::detect_uwp_process;
use tracing::warn;
use windows::Win32::Foundation::ERROR_NO_MORE_FILES;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::core::Owned;

/// A running process
pub struct Process {
    pub pid: u32,
    /// File name of the executable
    pub exe_name: String,
}

/// List all running processes, leaving out those with an invalid name.
pub fn running_processes() -> Result<Vec<Process>> {
    // SAFETY: the call takes no pointers, and `Owned` is the only owner of the new handle.
    let snapshot =
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map(|handle| Owned::new(handle)) }
            .map_err(|e| EasyHdrError::ProcessMonitorError(Box::new(e)))?;

    #[expect(
        clippy::cast_possible_truncation,
        reason = "The structure is 568 bytes long"
    )]
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut processes = Vec::new();

    // SAFETY: the snapshot is open, and `entry` is a live local variable that states its size.
    let mut next = unsafe { Process32FirstW(*snapshot, &raw mut entry) };
    while next.is_ok() {
        if let Some(exe_name) = decode_name(&entry.szExeFile) {
            processes.push(Process {
                pid: entry.th32ProcessID,
                exe_name,
            });
        }
        // SAFETY: as above.
        next = unsafe { Process32NextW(*snapshot, &raw mut entry) };
    }
    if let Err(e) = next
        && e.code() != ERROR_NO_MORE_FILES.to_hresult()
    {
        warn!("Failed to list all processes: {e}");
    }

    Ok(processes)
}

/// Package family name of a process, or `None` if it has no package identity.
///
/// Fails for protected system processes and for processes that have exited.
pub fn package_family_name(pid: u32) -> Result<Option<String>> {
    // SAFETY: the call takes no pointers, and `Owned` is the only owner of the new handle.
    let process = unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map(|handle| Owned::new(handle))
    }?;
    // SAFETY: the handle has the required access right and stays open during the call.
    unsafe { detect_uwp_process(*process) }
}

/// Decode a null-terminated file name.
fn decode_name(name: &[u16]) -> Option<String> {
    let name = name.split(|&unit| unit == 0).next()?;
    String::from_utf16(name).ok()
}
