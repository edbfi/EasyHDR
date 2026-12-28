//! Watches the running processes for monitored applications that start and stop.
//!
//! Windows only tells administrators about new processes, so the monitor lists all of them
//! several times a second.

use super::app_tracker::AppTracker;
use super::process_list::{self, ProcessList};
use super::process_records::Process;
use super::{AppIdentifier, WatchList, WatchedApps};
use crate::error::Result;
use crate::event::AppEvent;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

/// Events emitted by the process monitor
///
/// `Started` may be repeated for an app that is already running (after the watch list
/// changes), so receivers must treat it as idempotent.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ProcessEvent {
    /// A monitored application has started
    Started(AppIdentifier),
    /// A monitored application has stopped
    Stopped(AppIdentifier),
}

/// Lists the running processes
pub(super) trait ProcessSource: Send {
    /// List all processes, or fail if any of them cannot be listed.
    fn scan(&mut self) -> Result<Vec<Process<'_>>>;

    /// Time to wait between two scans, depending on what a scan costs.
    fn interval(&self) -> Duration;
}

/// Scans the running processes and reports the monitored ones that start and stop
pub struct ProcessMonitor {
    watch_list: Arc<WatchList>,
    event_sender: mpsc::Sender<AppEvent>,
    source: Box<dyn ProcessSource>,
    tracker: AppTracker,
    /// Whether the last scan failed, to log only the first one of several failures
    failing: bool,
    poll_cycle_count: Arc<AtomicU64>,
}

impl ProcessMonitor {
    /// Create a monitor with an empty watch list.
    pub fn new(event_sender: mpsc::Sender<AppEvent>) -> Self {
        Self::with_source(event_sender, Box::new(ProcessList::default()))
    }

    fn with_source(event_sender: mpsc::Sender<AppEvent>, source: Box<dyn ProcessSource>) -> Self {
        Self {
            watch_list: Arc::new(WatchList::new(event_sender.clone())),
            event_sender,
            source,
            tracker: AppTracker::default(),
            failing: false,
            poll_cycle_count: Arc::default(),
        }
    }

    /// The watch list, for changing it while the monitor runs.
    pub fn watch_list(&self) -> Arc<WatchList> {
        Arc::clone(&self.watch_list)
    }

    /// Counter of completed polls, for tests that need to know that the monitor is working.
    #[doc(hidden)]
    pub fn poll_cycle_count(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.poll_cycle_count)
    }

    /// Start monitoring in a background thread.
    pub fn start(mut self) -> JoinHandle<()> {
        thread::spawn(move || {
            loop {
                let watched = self.watch_list.current();
                let timeout = if watched.identifiers.is_empty() {
                    self.forget_processes(&watched);
                    None
                } else {
                    self.poll_and_log_failure(&watched);
                    Some(self.source.interval())
                };
                self.watch_list.wait_for_change(watched.generation, timeout);
            }
        })
    }

    /// Scan the running processes once.
    ///
    /// If that fails, all applications count as running or stopped as before.
    pub fn poll(&mut self) -> Result<()> {
        let watched = self.watch_list.current();
        self.poll_for(&watched)
    }

    fn poll_for(&mut self, watched: &WatchedApps) -> Result<()> {
        let processes = self.source.scan()?;
        let events = self.tracker.update(
            watched,
            &processes,
            Instant::now(),
            process_list::package_family_name,
        );
        for event in events {
            debug!("Reporting {event:?}");
            if let Err(e) = self.event_sender.send(AppEvent::Process {
                event,
                generation: watched.generation,
            }) {
                debug!("Failed to send process event: {e}");
            }
        }
        self.poll_cycle_count.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn poll_and_log_failure(&mut self, watched: &WatchedApps) {
        let result = self.poll_for(watched);
        let failed_before = std::mem::replace(&mut self.failing, result.is_err());
        match result {
            Err(e) if !failed_before => warn!("Failed to list the running processes: {e}"),
            Ok(()) if failed_before => info!("The running processes can be listed again"),
            _ => {}
        }
    }

    /// Drop what is known about the processes, because it gets outdated while no app is watched.
    fn forget_processes(&mut self, watched: &WatchedApps) {
        debug!("Not looking at the processes, because no app is watched");
        self.tracker
            .update(watched, &[], Instant::now(), |_| Ok(None));
    }
}

#[cfg(test)]
#[cfg(target_pointer_width = "64")]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::super::process_records::{Layout, fake, parse};
    use super::*;
    use crate::config::{MonitoredApp, Win32App};
    use parking_lot::Mutex;
    use uuid::Uuid;

    /// Longer than any test takes, so that a scan before that must have another reason
    const LONG: Duration = Duration::from_secs(600);
    const SHORT: Duration = Duration::from_millis(1);
    const TIMEOUT: Duration = Duration::from_secs(10);

    /// A process list in memory
    #[derive(Clone)]
    struct FakeSource {
        list: Arc<Mutex<Vec<u8>>>,
        copy: Vec<u8>,
        scans: Arc<AtomicU64>,
        interval: Duration,
    }

    impl FakeSource {
        fn new(interval: Duration, names: &[&str]) -> Self {
            let source = Self {
                list: Arc::default(),
                copy: Vec::new(),
                scans: Arc::default(),
                interval,
            };
            source.set(names);
            source
        }

        fn set(&self, names: &[&str]) {
            let processes: Vec<_> = (1..)
                .zip(names)
                .map(|(pid, name)| (pid, 0, *name))
                .collect();
            *self.list.lock() = fake::list(Layout::BASIC, &processes);
        }

        /// Cut the list off within its last record.
        fn truncate(&self) {
            let mut list = self.list.lock();
            let length = list.len() - 8;
            list.truncate(length);
        }

        fn scans(&self) -> u64 {
            self.scans.load(Ordering::Relaxed)
        }

        fn wait_for_scans(&self, count: u64) {
            let deadline = Instant::now() + TIMEOUT;
            while self.scans() < count {
                assert!(Instant::now() < deadline, "{} scans", self.scans());
                thread::sleep(SHORT);
            }
        }
    }

    impl ProcessSource for FakeSource {
        fn scan(&mut self) -> Result<Vec<Process<'_>>> {
            self.copy.clone_from(&self.list.lock());
            self.scans.fetch_add(1, Ordering::Relaxed);
            parse(&self.copy, fake::BASE, Layout::BASIC)
        }

        fn interval(&self) -> Duration {
            self.interval
        }
    }

    fn app(process_name: &str, enabled: bool) -> MonitoredApp {
        MonitoredApp::Win32(Win32App {
            id: Uuid::new_v4(),
            display_name: process_name.to_string(),
            exe_path: format!("C:\\test\\{process_name}.exe").into(),
            process_name: process_name.to_string(),
            enabled,
        })
    }

    fn started(generation: u64, name: &str) -> (u64, ProcessEvent) {
        let app = AppIdentifier::Win32(name.into());
        (generation, ProcessEvent::Started(app))
    }

    fn stopped(generation: u64, name: &str) -> (u64, ProcessEvent) {
        let app = AppIdentifier::Win32(name.into());
        (generation, ProcessEvent::Stopped(app))
    }

    /// What a monitor reports about processes, with the generation of the watch list
    struct Events(mpsc::Receiver<AppEvent>);

    impl Events {
        fn next(&self) -> (u64, ProcessEvent) {
            loop {
                let event = self.0.recv_timeout(TIMEOUT).unwrap();
                if let AppEvent::Process { event, generation } = event {
                    return (generation, event);
                }
            }
        }

        fn queued(&self) -> Vec<(u64, ProcessEvent)> {
            let process_event = |event| match event {
                AppEvent::Process { event, generation } => Some((generation, event)),
                _ => None,
            };
            self.0.try_iter().filter_map(process_event).collect()
        }
    }

    fn monitor(source: &FakeSource) -> (ProcessMonitor, Events) {
        let (tx, rx) = mpsc::channel();
        (
            ProcessMonitor::with_source(tx, Box::new(source.clone())),
            Events(rx),
        )
    }

    /// A partial list used to end HDR for the apps that were missing from it.
    #[test]
    fn failed_scan_does_not_look_like_apps_exiting() {
        let source = FakeSource::new(LONG, &["other.exe", "App.exe"]);
        let (mut monitor, events) = monitor(&source);
        monitor.watch_list().set_apps(&[app("App", true)]);
        monitor.poll().unwrap();
        assert_eq!(events.queued(), [started(1, "app")]);

        source.truncate();
        for _ in 0..3 {
            assert!(monitor.poll().is_err());
        }
        assert_eq!(events.queued(), []);

        // Still known as running, so it is neither announced again nor forgotten
        source.set(&["App.exe"]);
        monitor.poll().unwrap();
        assert_eq!(events.queued(), []);
        source.set(&["other.exe"]);
        monitor.poll().unwrap();
        assert_eq!(events.queued(), [stopped(1, "app")]);
    }

    #[test]
    fn monitor_keeps_scanning_after_a_failure() {
        let source = FakeSource::new(SHORT, &["app.exe"]);
        source.truncate();
        let (monitor, events) = monitor(&source);
        monitor.watch_list().set_apps(&[app("app", true)]);
        monitor.start();
        source.wait_for_scans(3);

        source.set(&["app.exe"]);
        assert_eq!(events.next(), started(1, "app"));
        source.set(&["other.exe"]);
        assert_eq!(events.next(), stopped(1, "app"));
    }

    #[test]
    fn nothing_is_scanned_while_no_app_is_enabled() {
        let source = FakeSource::new(SHORT, &["app.exe"]);
        let (monitor, events) = monitor(&source);
        let watch_list = monitor.watch_list();
        watch_list.set_apps(&[app("app", false)]);
        monitor.start();
        thread::sleep(Duration::from_millis(100));
        assert_eq!(source.scans(), 0);

        watch_list.set_apps(&[app("app", true)]);
        assert_eq!(events.next(), started(2, "app"));

        watch_list.set_apps(&[]);
        // A scan may have been under way
        thread::sleep(Duration::from_millis(50));
        let scans = source.scans();
        thread::sleep(Duration::from_millis(100));
        assert_eq!(source.scans(), scans);
    }

    #[test]
    fn changing_the_watch_list_wakes_the_monitor() {
        let source = FakeSource::new(LONG, &["app1.exe", "app2.exe"]);
        let (monitor, events) = monitor(&source);
        let watch_list = monitor.watch_list();
        watch_list.set_apps(&[app("app1", true)]);
        monitor.start();
        assert_eq!(events.next(), started(1, "app1"));

        watch_list.set_apps(&[app("app2", true)]);
        assert_eq!(events.next(), started(2, "app2"));
        assert_eq!(source.scans(), 2);
    }

    /// Every poll used to leak one handle per running process.
    #[test]
    #[cfg(windows)]
    #[expect(
        unsafe_code,
        reason = "Windows FFI for counting this process's handles"
    )]
    fn polling_does_not_leak_handles() {
        use crate::config::UwpApp;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

        fn handle_count() -> u32 {
            let mut count = 0;
            // SAFETY: the pseudo handle is always valid, and `count` is a live local variable.
            unsafe { GetProcessHandleCount(GetCurrentProcess(), &raw mut count) }.unwrap();
            count
        }

        let (tx, _rx) = mpsc::channel();
        let mut monitor = ProcessMonitor::new(tx);
        // Processes are only opened if a UWP app is watched
        let uwp_app = UwpApp::new("Test", "Test.App_8wekyb3d8bbwe", "App");
        monitor.watch_list().set_apps(&[MonitoredApp::Uwp(uwp_app)]);
        monitor.poll().unwrap();

        let before = handle_count();
        for _ in 0..20 {
            // Look every process up again
            monitor.tracker = AppTracker::default();
            monitor.poll().unwrap();
        }
        // A leak is one handle for each process and poll, so thousands of them. Tests running in
        // parallel open some hundreds of their own, above all those with a web server.
        let leaked = handle_count().saturating_sub(before);
        assert!(leaked < 1000, "{leaked} handles leaked in 20 polls");
    }

    /// Covers the real process list, unlike the tests above.
    #[test]
    #[cfg(windows)]
    fn own_process_is_found() {
        let own_path = std::env::current_exe().unwrap();
        let own_name = own_path.file_stem().unwrap().to_str().unwrap();

        let (tx, events) = mpsc::channel();
        let mut monitor = ProcessMonitor::new(tx);
        monitor.watch_list().set_apps(&[app(own_name, true)]);
        monitor.poll().unwrap();
        assert_eq!(
            Events(events).queued(),
            [started(1, &own_name.to_lowercase())]
        );
    }
}
