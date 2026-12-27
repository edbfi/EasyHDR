//! Detects when monitored applications start and stop by polling the running processes.
//!
//! Win32 apps match by executable name only, so every process with that name counts. UWP apps
//! match by package family name. A process can match both ways: Notepad and Xbox app games, for
//! example, are ordinary executables that also run with package identity.

use super::process_list::{self, Process};
use super::{AppIdentifier, WatchState};
use crate::config::MonitoredApp;
use crate::error::Result;
use parking_lot::RwLock;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tracing::{debug, error, trace};

/// Windows processes that run with the identity of a package they work for.
///
/// `dllhost`, for example, stays around for as long as Explorer uses the context menu extension
/// of Notepad, so it does not mean that the app itself is running.
const PACKAGE_HOST_PROCESSES: [&str; 3] = ["backgroundtaskhost", "dllhost", "runtimebroker"];

/// Events emitted by the process monitor
///
/// `Started` may be repeated for an app that is already running (after the watch list
/// changes), so receivers must treat it as idempotent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessEvent {
    /// A monitored application has started
    Started(AppIdentifier),
    /// A monitored application has stopped
    Stopped(AppIdentifier),
}

/// Polls the running processes and reports the monitored ones that start and stop
pub struct ProcessMonitor {
    watch_state: Arc<RwLock<WatchState>>,
    event_sender: mpsc::SyncSender<ProcessEvent>,
    interval: Duration,
    /// Package lookups by PID, so that each process is opened only once
    packages: HashMap<u32, CachedPackage>,
    /// Watched applications found by the last poll
    running: HashSet<AppIdentifier>,
    /// Watch list generation the last events were based on
    synced_generation: u64,
    poll_cycle_count: Arc<AtomicU64>,
}

/// Result of a package lookup for one process
struct CachedPackage {
    /// Used to notice that a PID was reused
    process_name: String,
    /// `None` for processes without package identity
    family_name: Option<String>,
}

impl ProcessMonitor {
    /// Create a monitor that polls at `interval`, unless the watch state sets another one.
    pub fn new(interval: Duration, event_sender: mpsc::SyncSender<ProcessEvent>) -> Self {
        Self {
            watch_state: Arc::default(),
            event_sender,
            interval,
            packages: HashMap::new(),
            running: HashSet::new(),
            synced_generation: 0,
            poll_cycle_count: Arc::default(),
        }
    }

    /// Replace the list of applications to watch.
    pub fn update_watch_list(&self, apps: &[MonitoredApp]) {
        self.watch_state.write().set_apps(apps);
    }

    /// The shared watch state, for changing it while the monitor runs.
    pub fn watch_state(&self) -> Arc<RwLock<WatchState>> {
        Arc::clone(&self.watch_state)
    }

    /// Time between polls, as set by the watch state or else at creation.
    pub fn poll_interval(&self) -> Duration {
        let interval = self.watch_state.read().poll_interval;
        interval.unwrap_or(self.interval)
    }

    /// Counter of completed polls, for tests that need to know that the monitor is working.
    #[doc(hidden)]
    pub fn poll_cycle_count(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.poll_cycle_count)
    }

    /// Start polling in a background thread.
    pub fn start(mut self) -> JoinHandle<()> {
        thread::spawn(move || {
            loop {
                if let Err(e) = self.poll() {
                    error!("Error polling processes: {e}");
                }
                thread::sleep(self.poll_interval());
            }
        })
    }

    fn poll(&mut self) -> Result<()> {
        let processes = process_list::running_processes()?;
        self.process_snapshot(processes, process_list::package_family_name);
        self.poll_cycle_count.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// Report what changed between the last snapshot of the running processes and this one.
    fn process_snapshot(
        &mut self,
        processes: Vec<Process>,
        query_package: impl Fn(u32) -> Result<Option<String>>,
    ) {
        let (watched, generation) = {
            let state = self.watch_state.read();
            (Arc::clone(&state.identifiers), state.generation)
        };
        let running = self.find_watched(&watched, processes, query_package);
        debug!("Found {} monitored applications", running.len());

        // An app that was disabled and re-enabled between two polls never left `running`, but the
        // controller has forgotten it. Announce it again.
        let announce_all = generation != self.synced_generation;
        self.synced_generation = generation;

        for app in &running {
            if announce_all || !self.running.contains(app) {
                self.send_event(ProcessEvent::Started(app.clone()));
            }
        }
        for app in self.running.difference(&running) {
            // The controller forgets apps that are no longer watched by itself
            if watched.contains(app) {
                self.send_event(ProcessEvent::Stopped(app.clone()));
            }
        }
        self.running = running;
    }

    /// Find the watched applications that `processes` belong to.
    ///
    /// Looking up a package means opening the process, so that is only done if a UWP app is
    /// watched.
    fn find_watched(
        &mut self,
        watched: &HashSet<AppIdentifier>,
        processes: Vec<Process>,
        query_package: impl Fn(u32) -> Result<Option<String>>,
    ) -> HashSet<AppIdentifier> {
        let watches_packages = watched.iter().any(|id| matches!(id, AppIdentifier::Uwp(_)));
        // Only processes that still exist stay cached
        let mut known_packages = std::mem::take(&mut self.packages);
        let mut running = HashSet::new();

        for Process { pid, exe_name } in processes {
            let process_name = process_name(&exe_name);
            // The package of a host process does not count, so it need not be opened either
            if !watches_packages || PACKAGE_HOST_PROCESSES.contains(&process_name.as_str()) {
                running.extend(matching_apps(&process_name, None, watched));
                continue;
            }

            let family_name = known_packages
                .remove(&pid)
                .filter(|package| package.process_name == process_name)
                .map_or_else(|| query_package(pid), |package| Ok(package.family_name));
            let known = family_name.as_ref().ok().and_then(Option::as_deref);
            running.extend(matching_apps(&process_name, known, watched));

            match family_name {
                Ok(family_name) => {
                    let package = CachedPackage {
                        process_name,
                        family_name,
                    };
                    self.packages.insert(pid, package);
                }
                // Expected for protected system processes. Not cached, so the next poll retries.
                Err(e) => trace!("Failed to look up the package of process {pid}: {e}"),
            }
        }
        running
    }

    fn send_event(&self, event: ProcessEvent) {
        debug!("Reporting {event:?}");
        if let Err(e) = self.event_sender.send(event) {
            error!("Failed to send process event: {e}");
        }
    }
}

/// The watched applications that a process counts as: by its name, by its package, or both.
fn matching_apps(
    process_name: &str,
    family_name: Option<&str>,
    watched: &HashSet<AppIdentifier>,
) -> impl Iterator<Item = AppIdentifier> {
    let by_name = AppIdentifier::Win32(process_name.to_owned());
    let by_package = family_name
        .filter(|_| !PACKAGE_HOST_PROCESSES.contains(&process_name))
        .map(|family_name| AppIdentifier::Uwp(family_name.to_owned()));
    [Some(by_name), by_package]
        .into_iter()
        .flatten()
        .filter(|app| watched.contains(app))
}

/// Lowercase executable name without directory and extension.
fn process_name(path: &str) -> String {
    // `std::path::Path` only accepts '\' as a separator on Windows
    let file_name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    file_name
        .rsplit_once('.')
        .map_or(file_name, |(stem, _)| stem)
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{UwpApp, Win32App};
    use crate::error::{EasyHdrError, StringError};
    use proptest::prelude::*;
    use std::cell::RefCell;
    use uuid::Uuid;

    const PACKAGE: &str = "Test.App_8wekyb3d8bbwe";

    fn win32_app(process_name: &str) -> MonitoredApp {
        MonitoredApp::Win32(Win32App {
            id: Uuid::new_v4(),
            display_name: process_name.to_string(),
            exe_path: format!("C:\\test\\{process_name}.exe").into(),
            process_name: process_name.to_string(),
            enabled: true,
            icon_data: None,
        })
    }

    fn uwp_app() -> MonitoredApp {
        MonitoredApp::Uwp(UwpApp {
            id: Uuid::new_v4(),
            display_name: "Test".to_string(),
            package_family_name: PACKAGE.to_string(),
            app_id: "App".to_string(),
            enabled: true,
            icon_data: None,
        })
    }

    fn started(name: &str) -> ProcessEvent {
        ProcessEvent::Started(AppIdentifier::Win32(name.to_string()))
    }

    fn stopped(name: &str) -> ProcessEvent {
        ProcessEvent::Stopped(AppIdentifier::Win32(name.to_string()))
    }

    fn monitor(apps: &[MonitoredApp]) -> (ProcessMonitor, mpsc::Receiver<ProcessEvent>) {
        let (tx, rx) = mpsc::sync_channel(32);
        let monitor = ProcessMonitor::new(Duration::from_secs(1), tx);
        monitor.update_watch_list(apps);
        (monitor, rx)
    }

    fn processes(names: &[&str]) -> Vec<Process> {
        (1..)
            .zip(names)
            .map(|(pid, name)| Process {
                pid,
                exe_name: format!("{name}.exe"),
            })
            .collect()
    }

    /// Process one snapshot without any packages and return the events in a stable order.
    fn events_for(
        (monitor, rx): &mut (ProcessMonitor, mpsc::Receiver<ProcessEvent>),
        names: &[&str],
    ) -> Vec<ProcessEvent> {
        monitor.process_snapshot(processes(names), |_| Ok(None));
        let mut events: Vec<_> = rx.try_iter().collect();
        events.sort_by_key(|event| format!("{event:?}"));
        events
    }

    #[test]
    fn process_names() {
        for (path, expected) in [
            ("C:\\Windows\\System32\\notepad.exe", "notepad"),
            ("C:\\Program Files (x86)\\Game Name\\game.exe", "game"),
            ("\\\\server\\share\\app.exe", "app"),
            ("..\\..\\game.exe", "game"),
            ("/usr/bin/app.exe", "app"),
            ("MyApp.EXE", "myapp"),
            ("GaMe.ExE", "game"),
            ("process", "process"),
            ("my.app.exe", "my.app"),
            ("app (1).exe", "app (1)"),
            ("app[test].exe", "app[test]"),
            ("", ""),
        ] {
            assert_eq!(process_name(path), expected, "{path}");
        }
    }

    proptest! {
        #[test]
        fn process_name_is_the_lowercase_file_stem(
            dirs in prop::collection::vec("[a-zA-Z0-9_-]+", 0..5),
            name in "[a-zA-Z0-9_-]+"
        ) {
            let path = format!("C:\\{}\\{name}.exe", dirs.join("\\"));
            prop_assert_eq!(process_name(&path), name.to_lowercase());
        }
    }

    #[test]
    fn only_changes_of_watched_apps_are_reported() {
        let mut monitor = monitor(&[win32_app("app1"), win32_app("App2"), win32_app("app3")]);

        assert_eq!(
            events_for(&mut monitor, &["explorer", "app1", "APP2", "app2"]),
            [started("app1"), started("app2")]
        );
        assert_eq!(events_for(&mut monitor, &["app1", "app2"]), []);
        assert_eq!(
            events_for(&mut monitor, &["app2", "app3", "chrome"]),
            [started("app3"), stopped("app1")]
        );
        assert_eq!(
            events_for(&mut monitor, &[]),
            [stopped("app2"), stopped("app3")]
        );
    }

    #[test]
    fn nothing_is_reported_without_watched_apps() {
        let mut disabled = win32_app("app");
        disabled.set_enabled(false);

        for apps in [vec![], vec![disabled]] {
            assert_eq!(events_for(&mut monitor(&apps), &["app", "game"]), []);
        }
    }

    /// The controller forgets an app that is disabled, so it must hear about it again.
    #[test]
    fn replacing_the_watch_list_announces_running_apps_again() {
        let apps = [win32_app("app")];
        let mut monitor = monitor(&apps);
        assert_eq!(events_for(&mut monitor, &["app"]), [started("app")]);
        assert_eq!(events_for(&mut monitor, &["app"]), []);

        monitor.0.update_watch_list(&apps);
        assert_eq!(events_for(&mut monitor, &["app"]), [started("app")]);
    }

    #[test]
    fn packaged_process_matches_by_name_and_by_package() {
        let by_name = AppIdentifier::Win32("notepad".to_string());
        let by_package = AppIdentifier::Uwp(PACKAGE.to_string());

        for watched in [
            HashSet::from([by_name.clone(), by_package.clone()]),
            [by_name.clone()].into(),
            [by_package.clone()].into(),
            [].into(),
        ] {
            let matches: HashSet<_> = matching_apps("notepad", Some(PACKAGE), &watched).collect();
            assert_eq!(matches, watched);
        }

        let watched = [by_name.clone(), by_package].into();
        let matches: Vec<_> = matching_apps("notepad", None, &watched).collect();
        assert_eq!(matches, [by_name]);
    }

    #[test]
    fn package_hosts_only_match_by_name() {
        for host in ["dllhost", "runtimebroker", "backgroundtaskhost"] {
            let by_name = AppIdentifier::Win32(host.to_string());
            let watched = [by_name.clone(), AppIdentifier::Uwp(PACKAGE.to_string())].into();
            let matches: Vec<_> = matching_apps(host, Some(PACKAGE), &watched).collect();
            assert_eq!(matches, [by_name]);
        }
    }

    #[test]
    fn packaged_process_is_reported() {
        let (mut monitor, rx) = monitor(&[uwp_app()]);
        monitor.process_snapshot(processes(&["CalculatorApp"]), |_| Ok(Some(PACKAGE.into())));
        let app = AppIdentifier::Uwp(PACKAGE.to_string());
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [ProcessEvent::Started(app)]
        );
    }

    #[test]
    fn processes_are_only_opened_for_uwp_apps() {
        let (mut monitor, _rx) = monitor(&[win32_app("app")]);
        monitor.process_snapshot(processes(&["app"]), |_| panic!("opened a process"));
    }

    #[test]
    fn packages_are_looked_up_once_per_process() {
        let (mut monitor, _rx) = monitor(&[uwp_app()]);
        let opened = RefCell::new(Vec::new());
        let mut opened_for = |names: &[&str]| {
            monitor.process_snapshot(processes(names), |pid| {
                opened.borrow_mut().push(pid);
                if pid == 2 {
                    return Err(EasyHdrError::ProcessMonitorError(StringError::new(
                        "protected",
                    )));
                }
                Ok(None)
            });
            opened.take()
        };

        assert_eq!(opened_for(&["a", "protected", "c"]), [1, 2, 3]);
        assert_eq!(opened_for(&["a", "protected", "c"]), [2], "failed lookup");
        assert_eq!(opened_for(&["a", "protected", "d"]), [2, 3], "reused PID");
        assert_eq!(opened_for(&["a"]), [] as [u32; 0]);
        assert_eq!(opened_for(&["a", "protected", "d"]), [2, 3], "exited");
    }

    /// Every poll used to leak one handle per running process.
    #[test]
    #[cfg(windows)]
    #[expect(
        unsafe_code,
        clippy::unwrap_used,
        reason = "Windows FFI for counting this process's handles"
    )]
    fn polling_does_not_leak_handles() {
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

        fn handle_count() -> u32 {
            let mut count = 0;
            // SAFETY: the pseudo handle is always valid, and `count` is a live local variable.
            unsafe { GetProcessHandleCount(GetCurrentProcess(), &raw mut count) }.unwrap();
            count
        }

        // Processes are only opened if a UWP app is watched
        let (mut monitor, _rx) = monitor(&[uwp_app()]);
        monitor.poll().unwrap();
        assert!(!monitor.packages.is_empty());

        let before = handle_count();
        for _ in 0..20 {
            // Look every process up again
            monitor.packages.clear();
            monitor.poll().unwrap();
        }
        // Tests running in parallel open a few handles of their own
        let leaked = handle_count().saturating_sub(before);
        assert!(leaked < 200, "{leaked} handles leaked in 20 polls");
    }

    /// Covers the real process list, unlike the tests above.
    #[test]
    #[cfg(windows)]
    #[expect(clippy::unwrap_used, reason = "Test code")]
    fn own_process_is_found() {
        let own_path = std::env::current_exe().unwrap();
        let own_name = process_name(own_path.to_str().unwrap());

        let (mut monitor, rx) = monitor(&[win32_app(&own_name)]);
        monitor.poll().unwrap();
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [started(&own_name)]);
    }
}
