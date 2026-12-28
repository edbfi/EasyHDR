//! Keeps the log readable while something that is done again and again fails every time.

use std::fmt::Display;
use tracing::{info, warn};

/// Logs only the first of several failures in a row, and when they are over
#[derive(Debug, Default)]
pub(crate) struct FailureLog {
    is_failing: bool,
}

impl FailureLog {
    /// Log `failure` and its cause, or `recovery`, if `result` is not like the one before it.
    pub fn record<T, E: Display>(&mut self, result: &Result<T, E>, failure: &str, recovery: &str) {
        let failed_before = std::mem::replace(&mut self.is_failing, result.is_err());
        match result {
            Err(e) if !failed_before => warn!("{failure}: {e}"),
            Ok(_) if failed_before => info!("{recovery}"),
            _ => {}
        }
    }
}
