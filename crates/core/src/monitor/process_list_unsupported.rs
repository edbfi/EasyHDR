//! Stand-in for `process_list` on platforms other than Windows.

use super::process_monitor::ProcessSource;
use super::process_records::Process;
use crate::error::{EasyHdrError, Result, StringError};
use std::time::Duration;

#[derive(Default)]
pub struct ProcessList {}

impl ProcessSource for ProcessList {
    fn scan(&mut self) -> Result<Vec<Process<'_>>> {
        Err(unsupported())
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(1)
    }
}

pub fn package_family_name(_pid: u32) -> Result<Option<String>> {
    Err(unsupported())
}

fn unsupported() -> EasyHdrError {
    EasyHdrError::ProcessMonitorError(StringError::new(
        "Process monitoring is only supported on Windows",
    ))
}
