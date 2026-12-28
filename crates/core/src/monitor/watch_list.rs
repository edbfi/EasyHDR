//! The applications to watch, as the library tells the process monitor and the controller.

use crate::config::MonitoredApp;
use crate::event::AppEvent;
use parking_lot::{Condvar, Mutex};
use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, mpsc};
use std::time::Duration;
use tracing::{debug, info};

/// Identifies a monitored application among the running processes
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AppIdentifier {
    /// Win32 application identified by process name (lowercase, no extension)
    Win32(String),
    /// UWP application identified by package family name
    Uwp(String),
}

impl fmt::Display for AppIdentifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Win32(name) => write!(f, "{name} (Win32)"),
            Self::Uwp(family_name) => write!(f, "{family_name} (UWP)"),
        }
    }
}

impl From<&MonitoredApp> for AppIdentifier {
    fn from(app: &MonitoredApp) -> Self {
        match app {
            MonitoredApp::Win32(app) => Self::Win32(app.process_name.to_lowercase()),
            MonitoredApp::Uwp(app) => Self::Uwp(app.package_family_name.clone()),
        }
    }
}

/// The applications that were watched at one moment
#[derive(Debug, Clone, Default)]
pub struct WatchedApps {
    /// The enabled applications, in an `Arc` so that this is cheap to clone
    pub identifiers: Arc<HashSet<AppIdentifier>>,
    /// Incremented whenever the watch list is replaced
    pub generation: u64,
}

/// The current watch list
#[derive(Debug)]
pub struct WatchList {
    apps: Mutex<WatchedApps>,
    changed: Condvar,
    event_sender: mpsc::Sender<AppEvent>,
}

impl WatchList {
    /// Create an empty list, which announces its changes to the receiver of `event_sender`.
    pub fn new(event_sender: mpsc::Sender<AppEvent>) -> Self {
        Self {
            apps: Mutex::default(),
            changed: Condvar::new(),
            event_sender,
        }
    }

    /// Watch the enabled ones of `apps` from now on, and wake up the process monitor.
    ///
    /// The controller hears of the new list before the process monitor can use it. It therefore
    /// knows the list that a process event is based on, or one that has replaced it.
    pub fn set_apps(&self, apps: &[MonitoredApp]) {
        let identifiers: Vec<_> = apps
            .iter()
            .filter(|app| app.is_enabled())
            .map(AppIdentifier::from)
            .collect();
        log_watched(&identifiers);
        {
            let mut current = self.apps.lock();
            current.identifiers = Arc::new(identifiers.into_iter().collect());
            current.generation += 1;
            // The process monitor waits for the lock, and an unbounded channel never blocks
            let event = AppEvent::WatchListChanged(current.clone());
            if self.event_sender.send(event).is_err() {
                debug!("Nothing reacts to the watch list, because the controller is gone");
            }
        }
        self.changed.notify_all();
    }

    /// The applications to watch now.
    pub fn current(&self) -> WatchedApps {
        self.apps.lock().clone()
    }

    /// Wait until the list is newer than `generation`, but not longer than `timeout`.
    pub(super) fn wait_for_change(&self, generation: u64, timeout: Option<Duration>) {
        let mut current = self.apps.lock();
        let unchanged = |apps: &mut WatchedApps| apps.generation == generation;
        match timeout {
            Some(timeout) => {
                self.changed
                    .wait_while_for(&mut current, unchanged, timeout);
            }
            None => self.changed.wait_while(&mut current, unchanged),
        }
    }
}

fn log_watched(apps: &[AppIdentifier]) {
    if apps.is_empty() {
        info!("No app is monitored, so nothing switches HDR");
    } else {
        let names: Vec<_> = apps.iter().map(ToString::to_string).collect();
        info!("Monitoring {}", names.join(", "));
    }
}
