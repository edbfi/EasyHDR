//! Tells which package a process belongs to.

use crate::BoxError;
use win32::Process;

/// Package family name of a process, or `None` if it has no package identity.
///
/// Fails for protected processes and for processes that have exited. That says nothing about the
/// package.
pub fn package_family_name(pid: u32) -> Result<Option<String>, BoxError> {
    Ok(Process::open(pid)?.package_family_name()?)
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
