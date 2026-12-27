//! Stand-in for `process_list` on platforms other than Windows.

use crate::error::{EasyHdrError, Result, StringError};

pub struct Process {
    pub pid: u32,
    pub exe_name: String,
}

pub fn running_processes() -> Result<Vec<Process>> {
    Err(unsupported())
}

pub fn package_family_name(_pid: u32) -> Result<Option<String>> {
    Err(unsupported())
}

fn unsupported() -> EasyHdrError {
    EasyHdrError::ProcessMonitorError(StringError::new(
        "Process monitoring is only supported on Windows",
    ))
}
