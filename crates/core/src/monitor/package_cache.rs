//! Remembers which package each process belongs to, so that a process is not opened for every scan.

use super::process_records::Process;
use crate::error::BoxError;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tracing::trace;

/// Time until a failed lookup is repeated. It doubles with every further failure.
pub(super) const FIRST_RETRY: Duration = Duration::from_millis(250);
const MAX_RETRY: Duration = Duration::from_secs(60);

/// Package lookups by PID
#[derive(Default)]
pub(super) struct PackageCache {
    lookups: HashMap<u32, Lookup>,
    /// Number of the current scan
    scan: u64,
}

/// Result of the lookup for one process
struct Lookup {
    /// Used to notice that a PID was reused
    instance: u64,
    package: Package,
    /// Last scan that found the process
    seen_in: u64,
}

enum Package {
    /// Family name, or `None` for processes without package identity
    Known(Option<String>),
    /// Expected for protected processes, and for a moment also for others
    Unknown {
        retry_at: Instant,
        retry_delay: Duration,
    },
}

impl PackageCache {
    /// Package family name of a process, if it has one and it is known.
    ///
    /// Only calls `query`, which has to open the process, if the answer may be a new one.
    pub fn family_name(
        &mut self,
        process: &Process,
        now: Instant,
        mut query: impl FnMut(u32) -> Result<Option<String>, BoxError>,
    ) -> Option<&str> {
        let mut ask = |retry_delay: Duration| match query(process.pid) {
            Ok(family_name) => Package::Known(family_name),
            Err(e) => {
                trace!(
                    "Failed to look up the package of process {}, trying again in \
                     {retry_delay:?}: {e}",
                    process.pid
                );
                Package::Unknown {
                    retry_at: now + retry_delay,
                    retry_delay,
                }
            }
        };

        let lookup = self
            .lookups
            .entry(process.pid)
            .and_modify(|lookup| {
                if lookup.instance != process.instance {
                    lookup.instance = process.instance;
                    lookup.package = ask(FIRST_RETRY);
                } else if let Package::Unknown {
                    retry_at,
                    retry_delay,
                } = lookup.package
                    && now >= retry_at
                {
                    lookup.package = ask((2 * retry_delay).min(MAX_RETRY));
                }
            })
            .or_insert_with(|| Lookup {
                instance: process.instance,
                package: ask(FIRST_RETRY),
                seen_in: self.scan,
            });
        lookup.seen_in = self.scan;
        match &lookup.package {
            Package::Known(family_name) => family_name.as_deref(),
            Package::Unknown { .. } => None,
        }
    }

    /// End a scan: forget the processes that it did not ask for, because they have exited.
    pub fn finish_scan(&mut self) {
        self.lookups.retain(|_, lookup| lookup.seen_in == self.scan);
        self.scan += 1;
    }
}
