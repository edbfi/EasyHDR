//! Lists the running processes and the packages they belong to.

#![expect(unsafe_code, reason = "Windows FFI for listing and opening processes")]

use super::process_monitor::ProcessSource;
use super::process_records::{Layout, Process, parse};
use crate::error::{EasyHdrError, Result, StringError};
use crate::uwp::detect_uwp_process;
use std::time::Duration;
use tracing::{debug, info};
use windows::Wdk::System::SystemInformation::{
    NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS, SystemProcessInformation,
};
use windows::Win32::Foundation::STATUS_INFO_LENGTH_MISMATCH;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::core::Owned;

/// Not in the `windows` crate yet
#[expect(non_upper_case_globals, reason = "Named like the constants of Windows")]
const SystemBasicProcessInformation: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(252);

/// How often to try again with a larger buffer. More processes may start between two attempts.
const MAX_ATTEMPTS: usize = 5;

/// Far more than any list needs: with all threads, 200 processes take about 300 KB.
const MAX_BUFFER_SIZE: usize = 64 << 20;

/// How many times in a row the basic list has to fail before it counts as not available. A single
/// failure may be due to a lack of resources.
const MAX_FAILURES: u32 = 3;

/// The kind of list to ask Windows for
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListKind {
    /// Only names and IDs. Takes 0.04 ms, but needs Windows 11 build 26100.4770.
    Basic,
    /// Also resource usage and all threads. Takes 0.7 ms, and works on every Windows version.
    Full,
}

impl ListKind {
    fn class(self) -> SYSTEM_INFORMATION_CLASS {
        match self {
            Self::Basic => SystemBasicProcessInformation,
            Self::Full => SystemProcessInformation,
        }
    }

    fn layout(self) -> Layout {
        match self {
            Self::Basic => Layout::BASIC,
            Self::Full => Layout::FULL,
        }
    }
}

/// Settles on the cheapest kind of list that works
#[derive(Default)]
struct Preference {
    /// Of the basic list, in a row
    failures: u32,
}

impl Preference {
    fn kind(&self) -> ListKind {
        if self.failures < MAX_FAILURES {
            ListKind::Basic
        } else {
            ListKind::Full
        }
    }

    fn record<T>(&mut self, used: ListKind, result: &Result<T>) {
        if used == ListKind::Full {
            return;
        }
        match result {
            Ok(_) => self.failures = 0,
            Err(e) => {
                self.failures += 1;
                debug!("Failed to list processes in the fast way: {e}");
                if self.kind() == ListKind::Full {
                    info!("Using the slower way to list processes from now on: {e}");
                }
            }
        }
    }
}

/// Lists the running processes, in the cheapest way that works
pub struct ProcessList {
    preference: Preference,
    /// Reused by every scan. Made of `u64` because Windows wants it to be aligned.
    buffer: Vec<u64>,
}

impl Default for ProcessList {
    fn default() -> Self {
        Self {
            preference: Preference::default(),
            buffer: vec![0; (64 << 10) / size_of::<u64>()],
        }
    }
}

impl ProcessSource for ProcessList {
    fn scan(&mut self) -> Result<Vec<Process<'_>>> {
        let mut kind = self.preference.kind();
        let mut length = self.query(kind);
        if length.is_err() && kind == ListKind::Basic {
            self.preference.record(kind, &length);
            kind = ListKind::Full;
            length = self.query(kind);
        }
        let length = length?;

        let start = self.buffer.as_ptr();
        // SAFETY: `query` makes sure that the buffer is at least `length` bytes long, and every
        // byte of a `u64` is a valid `u8`.
        let list = unsafe { std::slice::from_raw_parts(start.cast::<u8>(), length) };
        let processes = parse(list, start.addr(), kind.layout());
        self.preference.record(kind, &processes);
        processes
    }

    fn interval(&self) -> Duration {
        match self.preference.kind() {
            ListKind::Basic => Duration::from_millis(100),
            ListKind::Full => Duration::from_millis(250),
        }
    }
}

impl ProcessList {
    /// Fill the buffer with the list of processes, and return the length of the list in bytes.
    fn query(&mut self, kind: ListKind) -> Result<usize> {
        for _ in 0..MAX_ATTEMPTS {
            let size = size_of_val(self.buffer.as_slice());
            let mut length = 0;
            // SAFETY: the buffer is writable for `size` bytes, and `length` is a live local
            // variable.
            let status = unsafe {
                NtQuerySystemInformation(
                    kind.class(),
                    self.buffer.as_mut_ptr().cast(),
                    u32::try_from(size).unwrap_or(u32::MAX),
                    &raw mut length,
                )
            };
            let length = length as usize;
            if status != STATUS_INFO_LENGTH_MISMATCH {
                status
                    .ok()
                    .map_err(|e| EasyHdrError::ProcessMonitorError(Box::new(e)))?;
                if length > size {
                    return Err(EasyHdrError::ProcessMonitorError(StringError::new(
                        "The list of processes is longer than the buffer",
                    )));
                }
                return Ok(length);
            }

            // Leave room for processes that start in the meantime
            let new_size = (length + length / 4).max(2 * size);
            if new_size > MAX_BUFFER_SIZE {
                break;
            }
            self.buffer.resize(new_size.div_ceil(size_of::<u64>()), 0);
        }
        Err(EasyHdrError::ProcessMonitorError(StringError::new(
            "The list of processes does not fit into the buffer",
        )))
    }
}

/// Package family name of a process, or `None` if it has no package identity.
///
/// Fails for protected processes and for processes that have exited.
pub fn package_family_name(pid: u32) -> Result<Option<String>> {
    // SAFETY: the call takes no pointers, and `Owned` is the only owner of the new handle.
    let process = unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map(|handle| Owned::new(handle))
    }?;
    // SAFETY: the handle has the required access right and stays open during the call.
    unsafe { detect_uwp_process(*process) }
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn list(kind: ListKind) -> ProcessList {
        let mut list = ProcessList::default();
        if kind == ListKind::Full {
            list.preference.failures = MAX_FAILURES;
        }
        list
    }

    #[test]
    fn basic_list_is_given_up_after_repeated_failures() {
        let failure = || Err::<(), _>(EasyHdrError::ProcessMonitorError(StringError::new("no")));
        let mut list = list(ListKind::Basic);

        for _ in 1..MAX_FAILURES {
            list.preference.record(ListKind::Basic, &failure());
            assert_eq!(list.preference.kind(), ListKind::Basic);
        }
        list.preference.record(ListKind::Basic, &Ok(()));

        for _ in 0..MAX_FAILURES {
            assert_eq!(list.preference.kind(), ListKind::Basic);
            assert_eq!(list.interval(), Duration::from_millis(100));
            list.preference.record(ListKind::Basic, &failure());
            // The full list that stands in for it says nothing about the basic one
            list.preference.record(ListKind::Full, &Ok(()));
        }
        assert_eq!(list.preference.kind(), ListKind::Full);
        assert_eq!(list.interval(), Duration::from_millis(250));
    }

    /// Where Windows has no basic list, this checks the fallback instead.
    #[test]
    fn own_process_is_listed() {
        let own_path = std::env::current_exe().unwrap();
        let own_name = own_path.file_stem().unwrap().to_str().unwrap();

        let instances = [ListKind::Basic, ListKind::Full].map(|kind| {
            let mut list = list(kind);
            // Too small, so it has to grow
            list.buffer.truncate(1);
            let instances = [(); 2].map(|()| {
                let processes = list.scan().unwrap();
                assert!(processes.len() > 5, "{} processes", processes.len());
                let own = processes.iter().find(|p| p.pid == std::process::id());
                let own = own.unwrap();
                assert!(own.name.stem().matches(&own_name.to_lowercase()));
                own.instance
            });
            println!("{kind:?} list, {} failures", list.preference.failures);
            assert_eq!(instances[0], instances[1]);
            instances[0]
        });
        assert!(instances.iter().all(|&instance| instance != 0));
    }

    /// Other processes have other instance numbers, so they can tell reused PIDs apart.
    #[test]
    fn instances_differ_between_processes() {
        for kind in [ListKind::Basic, ListKind::Full] {
            let mut list = list(kind);
            let processes = list.scan().unwrap();
            let instances: std::collections::HashSet<_> =
                processes.iter().map(|process| process.instance).collect();
            // Some processes are created within the same tick of the clock while Windows starts
            assert!(instances.len() > processes.len() / 2);
        }
    }
}
