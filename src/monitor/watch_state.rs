//! The applications to watch, shared between the application controller and the process monitor.

use crate::config::MonitoredApp;
use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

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
            Self::Win32(name) => write!(f, "Win32: {name}"),
            Self::Uwp(family_name) => write!(f, "UWP: {family_name}"),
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

/// What the process monitor watches, and how often
#[derive(Clone, Debug, Default)]
pub struct WatchState {
    /// The enabled applications, in an `Arc` so that each poll can take a cheap snapshot
    pub identifiers: Arc<HashSet<AppIdentifier>>,
    /// Incremented whenever the watch list is replaced
    pub generation: u64,
    /// Time between polls; `None` keeps the interval the monitor was created with
    pub poll_interval: Option<Duration>,
}

impl WatchState {
    /// Watch the enabled ones of `apps` from now on.
    pub fn set_apps(&mut self, apps: &[MonitoredApp]) {
        self.identifiers = Arc::new(
            apps.iter()
                .filter(|app| app.is_enabled())
                .map(AppIdentifier::from)
                .collect(),
        );
        self.generation += 1;
    }
}
