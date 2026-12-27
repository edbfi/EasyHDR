//! Finds the watched applications among the running processes, and notices when they start and
//! stop.
//!
//! Win32 apps match by executable name only, so every process with that name counts. UWP apps
//! match by package family name. A process can match both ways: Notepad and Xbox app games, for
//! example, are ordinary executables that also run with package identity.

use super::process_records::{ImageName, Process};
use super::{AppIdentifier, ProcessEvent, WatchedApps};
use crate::error::Result;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use tracing::trace;

/// Windows processes that run with the identity of a package they work for.
///
/// `dllhost`, for example, stays around for as long as Explorer uses the context menu extension
/// of Notepad, so it does not mean that the app itself is running.
const PACKAGE_HOST_PROCESSES: [&str; 3] = ["backgroundtaskhost", "dllhost", "runtimebroker"];

/// Time until a failed package lookup is repeated. It doubles with every further failure.
const FIRST_LOOKUP_RETRY: Duration = Duration::from_millis(250);
const MAX_LOOKUP_RETRY: Duration = Duration::from_secs(60);

/// Remembers which watched applications run
#[derive(Default)]
pub struct AppTracker {
    /// Package lookups by PID, so that a process is not opened for every scan
    packages: HashMap<u32, PackageLookup>,
    /// Watched applications found by the last scan
    running: HashSet<AppIdentifier>,
    /// Watch list generation the last events were based on
    synced_generation: u64,
    /// Number of the current scan
    scan: u64,
}

/// Result of a package lookup for one process
struct PackageLookup {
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

impl AppTracker {
    /// Take note of the running `processes`, and return what changed since the last scan.
    ///
    /// Looking up a package with `query_package` means opening the process, so that is only done
    /// if a UWP app is watched.
    pub fn update(
        &mut self,
        watched: &WatchedApps,
        processes: &[Process],
        now: Instant,
        query_package: impl FnMut(u32) -> Result<Option<String>>,
    ) -> Vec<ProcessEvent> {
        let running = self.find_watched(&watched.identifiers, processes, now, query_package);
        trace!("Found {} monitored applications", running.len());

        // An app that was disabled and re-enabled between two scans never left `running`, but the
        // controller has forgotten it. Announce it again.
        let announce_all = watched.generation != self.synced_generation;
        self.synced_generation = watched.generation;

        let started = running
            .iter()
            .filter(|app| announce_all || !self.running.contains(app))
            .cloned()
            .map(ProcessEvent::Started);
        let stopped = self
            .running
            .difference(&running)
            // The controller forgets apps that are no longer watched by itself
            .filter(|app| watched.identifiers.contains(app))
            .cloned()
            .map(ProcessEvent::Stopped);
        let events = started.chain(stopped).collect();
        self.running = running;
        events
    }

    /// Find the watched applications that `processes` belong to.
    fn find_watched(
        &mut self,
        watched: &HashSet<AppIdentifier>,
        processes: &[Process],
        now: Instant,
        mut query_package: impl FnMut(u32) -> Result<Option<String>>,
    ) -> HashSet<AppIdentifier> {
        self.scan += 1;
        let watches_packages = watched.iter().any(|id| matches!(id, AppIdentifier::Uwp(_)));
        let mut running = HashSet::new();

        for process in processes {
            // The idle process: it has no name and cannot be opened
            if process.pid == 0 {
                continue;
            }
            let name = process.name.stem();
            // The package of a host process does not count
            let family_name = if watches_packages && !is_package_host(name) {
                self.package_family_name(process, now, &mut query_package)
            } else {
                None
            };
            for app in matching_apps(name, family_name, watched) {
                // Many processes may belong to one app
                if !running.contains(app) {
                    running.insert(app.clone());
                }
            }
        }

        // Only processes that still exist stay cached
        self.packages
            .retain(|_, lookup| lookup.seen_in == self.scan);
        running
    }

    /// Package family name of a process, if it has one and it is known.
    fn package_family_name(
        &mut self,
        process: &Process,
        now: Instant,
        mut query_package: impl FnMut(u32) -> Result<Option<String>>,
    ) -> Option<&str> {
        let mut query = |retry_delay: Duration| {
            query_package(process.pid).map_or_else(
                |e| {
                    trace!(
                        "Failed to look up the package of process {}, trying again in \
                         {retry_delay:?}: {e}",
                        process.pid
                    );
                    Package::Unknown {
                        retry_at: now + retry_delay,
                        retry_delay,
                    }
                },
                Package::Known,
            )
        };

        let lookup = self
            .packages
            .entry(process.pid)
            .and_modify(|lookup| {
                if lookup.instance != process.instance {
                    lookup.instance = process.instance;
                    lookup.package = query(FIRST_LOOKUP_RETRY);
                } else if let Package::Unknown {
                    retry_at,
                    retry_delay,
                } = lookup.package
                    && now >= retry_at
                {
                    lookup.package = query((2 * retry_delay).min(MAX_LOOKUP_RETRY));
                }
            })
            .or_insert_with(|| PackageLookup {
                instance: process.instance,
                package: query(FIRST_LOOKUP_RETRY),
                seen_in: self.scan,
            });
        lookup.seen_in = self.scan;
        match &lookup.package {
            Package::Known(family_name) => family_name.as_deref(),
            Package::Unknown { .. } => None,
        }
    }
}

fn is_package_host(name: ImageName) -> bool {
    PACKAGE_HOST_PROCESSES.iter().any(|host| name.matches(host))
}

/// The watched applications that a process counts as: by its name, by its package, or both.
fn matching_apps<'a>(
    name: ImageName,
    family_name: Option<&str>,
    watched: &'a HashSet<AppIdentifier>,
) -> impl Iterator<Item = &'a AppIdentifier> {
    watched.iter().filter(move |app| match app {
        AppIdentifier::Win32(watched_name) => name.matches(watched_name),
        AppIdentifier::Uwp(watched_family) => family_name == Some(watched_family),
    })
}

#[cfg(test)]
#[cfg(target_pointer_width = "64")]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::super::process_records::{Layout, fake, parse};
    use super::*;
    use crate::error::{EasyHdrError, StringError};
    use std::sync::Arc;

    const PACKAGE: &str = "Test.App_8wekyb3d8bbwe";

    fn win32(name: &str) -> AppIdentifier {
        AppIdentifier::Win32(name.to_string())
    }

    fn uwp() -> AppIdentifier {
        AppIdentifier::Uwp(PACKAGE.to_string())
    }

    fn started(name: &str) -> ProcessEvent {
        ProcessEvent::Started(win32(name))
    }

    fn stopped(name: &str) -> ProcessEvent {
        ProcessEvent::Stopped(win32(name))
    }

    fn protected() -> EasyHdrError {
        EasyHdrError::ProcessMonitorError(StringError::new("protected"))
    }

    /// A tracker with its watch list, whose clock only moves when told to
    struct Fixture {
        tracker: AppTracker,
        watched: WatchedApps,
        now: Instant,
    }

    impl Fixture {
        fn new(apps: impl IntoIterator<Item = AppIdentifier>) -> Self {
            let mut fixture = Self {
                tracker: AppTracker::default(),
                watched: WatchedApps::default(),
                now: Instant::now(),
            };
            fixture.watch(apps);
            fixture
        }

        fn watch(&mut self, apps: impl IntoIterator<Item = AppIdentifier>) {
            self.watched.identifiers = Arc::new(apps.into_iter().collect());
            self.watched.generation += 1;
        }

        fn scan(
            &mut self,
            processes: &[(u32, u64, &str)],
            query_package: impl FnMut(u32) -> Result<Option<String>>,
        ) -> Vec<ProcessEvent> {
            let buffer = fake::list(Layout::BASIC, processes);
            let processes = if processes.is_empty() {
                Vec::new()
            } else {
                parse(&buffer, fake::BASE, Layout::BASIC).unwrap()
            };
            self.tracker
                .update(&self.watched, &processes, self.now, query_package)
        }

        /// Scan processes without any packages, and return the events in a stable order.
        fn events_for(&mut self, names: &[&str]) -> Vec<ProcessEvent> {
            let names: Vec<_> = names.iter().map(|name| format!("{name}.exe")).collect();
            let processes: Vec<_> = (1..)
                .zip(&names)
                .map(|(pid, name)| (pid, 0, name.as_str()))
                .collect();
            let mut events = self.scan(&processes, |_| Ok(None));
            events.sort_by_key(|event| format!("{event:?}"));
            events
        }

        /// Scan processes and return the PIDs of those that were opened.
        fn opened_for(
            &mut self,
            processes: &[(u32, u64, &str)],
            result: impl Fn() -> Result<Option<String>>,
        ) -> Vec<u32> {
            let mut opened = Vec::new();
            self.scan(processes, |pid| {
                opened.push(pid);
                result()
            });
            opened
        }
    }

    #[test]
    fn only_changes_of_watched_apps_are_reported() {
        let mut fixture = Fixture::new(["app1", "app2", "app3"].map(win32));

        assert_eq!(
            fixture.events_for(&["explorer", "app1", "APP2", "app2"]),
            [started("app1"), started("app2")]
        );
        assert_eq!(fixture.events_for(&["app1", "app2"]), []);
        assert_eq!(
            fixture.events_for(&["app2", "app3", "chrome"]),
            [started("app3"), stopped("app1")]
        );
        assert_eq!(fixture.events_for(&[]), [stopped("app2"), stopped("app3")]);
    }

    /// The controller forgets an app that is disabled, so it must hear about it again.
    #[test]
    fn replacing_the_watch_list_announces_running_apps_again() {
        let mut fixture = Fixture::new([win32("app")]);
        assert_eq!(fixture.events_for(&["app"]), [started("app")]);
        assert_eq!(fixture.events_for(&["app"]), []);

        fixture.watch([win32("app")]);
        assert_eq!(fixture.events_for(&["app"]), [started("app")]);
    }

    #[test]
    fn packaged_process_matches_by_name_and_by_package() {
        for watched in [
            vec![win32("notepad"), uwp()],
            vec![win32("notepad")],
            vec![uwp()],
        ] {
            let mut fixture = Fixture::new(watched.clone());
            let events: HashSet<_> = fixture
                .scan(&[(1, 0, "Notepad.exe")], |_| Ok(Some(PACKAGE.into())))
                .into_iter()
                .collect();
            let expected = watched.into_iter().map(ProcessEvent::Started).collect();
            assert_eq!(events, expected);
        }

        let mut fixture = Fixture::new([win32("notepad"), uwp()]);
        assert_eq!(fixture.events_for(&["notepad"]), [started("notepad")]);
    }

    #[test]
    fn package_hosts_only_match_by_name() {
        for host in ["dllhost", "RuntimeBroker", "backgroundTaskHost"] {
            let app = win32(&host.to_lowercase());
            let mut fixture = Fixture::new([app.clone(), uwp()]);
            let events = fixture.scan(&[(1, 0, host)], |_| panic!("opened a host process"));
            assert_eq!(events, [ProcessEvent::Started(app)]);
        }
    }

    #[test]
    fn processes_are_only_opened_for_uwp_apps() {
        let mut fixture = Fixture::new([win32("app")]);
        fixture.scan(&[(1, 0, "app.exe")], |_| panic!("opened a process"));
    }

    #[test]
    fn packages_are_looked_up_once_per_process() {
        let mut fixture = Fixture::new([uwp()]);
        let none = [0_u32; 0];
        let mut opened_for = |processes: &[_]| fixture.opened_for(processes, || Ok(None));

        assert_eq!(opened_for(&[(0, 0, ""), (1, 7, "a"), (2, 8, "b")]), [1, 2]);
        assert_eq!(opened_for(&[(0, 0, ""), (1, 7, "a"), (2, 8, "b")]), none);
        assert_eq!(opened_for(&[(1, 7, "a"), (2, 9, "b")]), [2], "reused PID");
        assert_eq!(opened_for(&[(1, 7, "a")]), none);
        assert_eq!(opened_for(&[(1, 7, "a"), (2, 9, "b")]), [2], "exited");
    }

    /// Protected processes must not be opened several times a second.
    #[test]
    fn failed_lookups_are_repeated_less_and_less_often() {
        let mut fixture = Fixture::new([uwp()]);
        let start = fixture.now;
        let mut opened_after = Vec::new();
        for tenth in 0..3000 {
            fixture.now = start + tenth * Duration::from_millis(100);
            if !fixture
                .opened_for(&[(1, 0, "protected")], || Err(protected()))
                .is_empty()
            {
                opened_after.push(tenth);
            }
        }
        assert_eq!(
            opened_after,
            [0, 3, 8, 18, 38, 78, 158, 318, 638, 1238, 1838, 2438]
        );

        // Another process with the same PID gets its own chance at once
        let opened = fixture.opened_for(&[(1, 1, "other")], || Err(protected()));
        assert_eq!(opened, [1]);
    }

    #[test]
    fn app_is_reported_once_its_package_can_be_read() {
        let process = [(1, 0, "game.exe")];
        let mut fixture = Fixture::new([uwp()]);
        assert_eq!(fixture.scan(&process, |_| Err(protected())), []);

        fixture.now += FIRST_LOOKUP_RETRY;
        assert_eq!(
            fixture.scan(&process, |_| Ok(Some(PACKAGE.into()))),
            [ProcessEvent::Started(uwp())]
        );
        assert_eq!(fixture.scan(&process, |_| panic!("opened again")), []);
    }
}
