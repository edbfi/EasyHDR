//! Decides when HDR is on: reacts to applications starting and stopping, and to the displays.

use super::hdr_switch::HdrSwitch;
use crate::config::MonitoredApp;
use crate::event::AppEvent;
use crate::hdr::{DisplayState, HdrControl};
use crate::monitor::{AppIdentifier, HdrStateEvent, ProcessEvent, WatchedApps};
use std::collections::HashSet;
use std::ops::ControlFlow;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

/// Application state for GUI updates
#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Independent facts, not a state machine"
)]
pub struct AppState {
    /// Whether HDR is currently enabled
    pub hdr_enabled: bool,
    /// Whether an HDR-capable display is connected
    pub hdr_available: bool,
    /// Every display that is part of the desktop
    pub displays: Vec<DisplayState>,
    /// The monitored applications that are running
    pub active_apps: HashSet<AppIdentifier>,
    /// Tell the user that an HDR display was connected after there had been none.
    /// Set in one update only.
    pub show_hdr_available_notification: bool,
    /// Tell the user that no HDR display was found at startup. Set in one update only.
    pub show_no_hdr_warning: bool,
}

impl AppState {
    /// Whether an application is running. Disabled ones do not count: another entry in the list
    /// may stand for the same application.
    pub fn is_running(&self, app: &MonitoredApp) -> bool {
        app.is_enabled() && self.active_apps.contains(&app.into())
    }
}

/// Application logic controller
///
/// Belongs to the thread that handles the events. A switch can take a while, and more so if a
/// driver does not answer. Only exiting has to wait for that, see [`ControllerHandle::finish`].
pub struct AppController {
    hdr: HdrSwitch,
    /// Receives every new state
    on_state: Box<dyn Fn(AppState) + Send>,
    watched: WatchedApps,
    /// Monitored apps that are currently running
    active_apps: HashSet<AppIdentifier>,
    hdr_displays_available: bool,
    /// Notices for the next state update
    announce_hdr_displays: bool,
    warn_about_missing_hdr: bool,
}

impl AppController {
    /// Create a controller that switches HDR through `hdr` and passes every new state on to
    /// `on_state`, which must not wait for anything.
    ///
    /// The first state is the answer to the first watch list.
    pub fn new(hdr: Box<dyn HdrControl>, on_state: impl Fn(AppState) + Send + 'static) -> Self {
        let hdr = HdrSwitch::new(hdr);
        let hdr_displays_available = hdr.has_displays();
        Self {
            hdr,
            on_state: Box::new(on_state),
            watched: WatchedApps::default(),
            active_apps: HashSet::new(),
            hdr_displays_available,
            announce_hdr_displays: false,
            warn_about_missing_hdr: !hdr_displays_available,
        }
    }

    /// Handle events and delayed switches in a background thread, until the application exits.
    pub fn spawn(mut self, events: mpsc::Receiver<AppEvent>) -> JoinHandle<()> {
        thread::spawn(move || {
            debug!("Waiting for events");
            while self.handle_next(&events) {}
        })
    }

    /// Sleep until the next event or delayed switch, and handle it.
    ///
    /// Returns whether there can be more events.
    fn handle_next(&mut self, events: &mpsc::Receiver<AppEvent>) -> bool {
        let event = match self.hdr.pending_at() {
            None => events.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(at) => events.recv_timeout(at.saturating_duration_since(Instant::now())),
        };
        match event {
            Ok(event) => {
                if self.handle(event, Instant::now()).is_break() {
                    return false;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return false,
        }
        self.run_pending_switch(Instant::now());
        true
    }

    fn handle(&mut self, event: AppEvent, now: Instant) -> ControlFlow<()> {
        match event {
            AppEvent::WatchListChanged(watched) => self.handle_watch_list(watched, now),
            AppEvent::Process { event, generation } => {
                self.handle_process_event(event, generation, now);
            }
            AppEvent::HdrState(event) => self.handle_hdr_state_event(event),
            AppEvent::Exiting { done } => {
                self.finish();
                // Nobody waits any more if this fails
                let _ = done.send(());
                // An application that starts now must not switch HDR on again
                return ControlFlow::Break(());
            }
        }
        ControlFlow::Continue(())
    }

    /// Applications that are no longer watched stop counting as active, because the monitor does
    /// not report when they exit.
    fn handle_watch_list(&mut self, watched: WatchedApps, now: Instant) {
        let was_active = !self.active_apps.is_empty();
        self.active_apps
            .retain(|app| watched.identifiers.contains(app));
        self.watched = watched;
        if was_active && self.active_apps.is_empty() {
            info!("The running apps are no longer monitored");
            // Without the debounce time, but only after the GUI has the new state
            self.hdr.disable_at(now);
        }
        self.send_state_update();
    }

    /// Switch HDR on when the first monitored app starts, and off when the last one stops.
    /// `generation` is the one of the watch list that led to the event.
    fn handle_process_event(&mut self, event: ProcessEvent, generation: u64, now: Instant) {
        match event {
            ProcessEvent::Started(app) => {
                // The monitor announces all running apps again after the list has changed. The app
                // may have stopped since this event, which would then not be reported.
                if self.watched.generation != generation || !self.watched.identifiers.contains(&app)
                {
                    debug!("Ignoring start of {app}, which is not based on the current watch list");
                    return;
                }
                let was_idle = self.active_apps.is_empty();
                if !self.active_apps.insert(app.clone()) {
                    debug!("Ignoring start of {app}, which is already running");
                    return;
                }
                info!("Monitored app started: {app}");
                if was_idle {
                    self.hdr.enable();
                } else {
                    info!("HDR stays as it is, because another monitored app was running already");
                }
            }
            ProcessEvent::Stopped(app) => {
                if !self.active_apps.remove(&app) {
                    debug!("Ignoring stop of {app}, which is not running");
                    return;
                }
                info!("Monitored app stopped: {app}");
                if self.active_apps.is_empty() {
                    self.hdr.disable(now);
                } else {
                    info!("HDR stays as it is, because another monitored app is still running");
                }
            }
        }
        self.send_state_update();
    }

    fn handle_hdr_state_event(&mut self, event: HdrStateEvent) {
        // The GUI shows them. The monitor that sent the event has a list of its own.
        self.hdr.refresh_displays();
        match event {
            HdrStateEvent::Enabled => self.hdr.record_state(true),
            HdrStateEvent::Disabled => self.hdr.record_state(false),
            HdrStateEvent::DisplaysChanged => {}
            HdrStateEvent::DisplayConfigurationChanged { hdr_capable_count } => {
                info!("Displays changed, {hdr_capable_count} connected display(s) support HDR");
                let available = hdr_capable_count > 0;
                self.announce_hdr_displays |= available && !self.hdr_displays_available;
                self.hdr_displays_available = available;

                // Some of the displays may be new
                if available && !self.active_apps.is_empty() {
                    self.hdr.enable();
                }
            }
        }
        self.send_state_update();
    }

    /// Perform a delayed switch once its time has come, if it is still wanted.
    fn run_pending_switch(&mut self, now: Instant) {
        if self.hdr.run_pending(now, !self.active_apps.is_empty()) {
            self.send_state_update();
        }
    }

    /// Switch HDR off now if that is still to come, because there will be no later.
    ///
    /// While an app is running, HDR stays on: switching it would disturb the app.
    fn finish(&mut self) {
        if self.active_apps.is_empty() {
            self.hdr.finish();
        } else {
            info!("HDR stays as it is, because a monitored app is still running");
        }
    }

    fn send_state_update(&mut self) {
        let state = AppState {
            hdr_enabled: self.hdr.is_on(),
            hdr_available: self.hdr_displays_available,
            displays: self.hdr.displays(),
            active_apps: self.active_apps.clone(),
            show_hdr_available_notification: std::mem::take(&mut self.announce_hdr_displays),
            show_no_hdr_warning: std::mem::take(&mut self.warn_about_missing_hdr),
        };
        debug!("New state: {state:?}");
        (self.on_state)(state);
    }
}

/// How long to wait for the controller before the process ends. Far more than it needs, unless a
/// driver hangs.
const EXIT_TIMEOUT: Duration = Duration::from_secs(10);

/// Lets the rest of the application wait for the controller before the process ends
#[derive(Debug, Clone)]
pub struct ControllerHandle {
    event_sender: mpsc::Sender<AppEvent>,
}

impl ControllerHandle {
    /// Create a handle for the controller that receives from the channel of `event_sender`.
    pub fn new(event_sender: mpsc::Sender<AppEvent>) -> Self {
        Self { event_sender }
    }

    /// Let the controller handle what has happened up to now, and switch HDR off if that is still
    /// to come. To be called before the process ends.
    pub fn finish(&self) {
        let (done, finished) = mpsc::channel();
        if self.event_sender.send(AppEvent::Exiting { done }).is_ok() {
            // If the controller is gone, there is nothing to wait for
            if finished.recv_timeout(EXIT_TIMEOUT) == Err(RecvTimeoutError::Timeout) {
                warn!("Exiting although the controller is still busy");
            }
        }
    }
}

#[cfg(test)]
mod tests;
