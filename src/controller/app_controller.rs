//! Reacts to applications starting and stopping, and manages the configuration on behalf of the
//! GUI.

use super::hdr_switch::HdrSwitch;
use crate::config::{AppConfig, ConfigManager, MonitoredApp};
use crate::error::Result;
use crate::hdr::{DisplayState, HdrControl};
use crate::monitor::{AppEvent, AppIdentifier, HdrStateEvent, ProcessEvent, WatchList};
use crate::utils::icon_cache::IconCache;
use parking_lot::{Mutex, RwLock};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::Instant;
use tracing::{debug, info, warn};
use uuid::Uuid;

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
    /// IDs of the monitored applications that are running
    pub active_apps: Vec<Uuid>,
    /// Tell the user that an HDR display was connected after there had been none.
    /// Set in one update only.
    pub show_hdr_available_notification: bool,
    /// Tell the user that no HDR display was found at startup. Set in one update only.
    pub show_no_hdr_warning: bool,
}

/// Application logic controller
pub struct AppController {
    /// Application configuration (public for GUI access)
    pub config: Arc<RwLock<AppConfig>>,
    hdr: HdrSwitch,
    /// Monitored apps that are currently running
    active_apps: HashSet<AppIdentifier>,
    gui_state_sender: mpsc::SyncSender<AppState>,
    /// For waking up the event loop
    event_sender: mpsc::SyncSender<AppEvent>,
    /// Shared with the process monitor
    watch_list: Arc<WatchList>,
    hdr_displays_available: bool,
    /// Notices for the next state update
    announce_hdr_displays: bool,
    warn_about_missing_hdr: bool,
}

impl AppController {
    /// Create a controller that switches HDR through `hdr` and tells the process monitor, through
    /// `watch_list`, what to watch.
    ///
    /// `event_sender` belongs to the channel that [`Self::spawn_event_loop`] receives from.
    pub fn new(
        config: AppConfig,
        gui_state_sender: mpsc::SyncSender<AppState>,
        event_sender: mpsc::SyncSender<AppEvent>,
        watch_list: Arc<WatchList>,
        hdr: Box<dyn HdrControl>,
    ) -> Self {
        let hdr = HdrSwitch::new(hdr);
        let hdr_displays_available = hdr.has_displays();

        let mut controller = Self {
            config: Arc::new(RwLock::new(config)),
            hdr,
            active_apps: HashSet::new(),
            gui_state_sender,
            event_sender,
            watch_list,
            hdr_displays_available,
            announce_hdr_displays: false,
            warn_about_missing_hdr: !hdr_displays_available,
        };
        controller.update_watch_list();
        controller
    }

    /// Handle events and delayed switches in a background thread until the application exits.
    pub fn spawn_event_loop(
        controller: Arc<Mutex<Self>>,
        events: mpsc::Receiver<AppEvent>,
    ) -> JoinHandle<()> {
        thread::spawn(move || {
            info!("Entering main event loop");
            while Self::handle_next(&controller, &events) {}
        })
    }

    /// Sleep until the next event or delayed switch, and handle it.
    ///
    /// Only locks the controller while it is awake, so that the GUI can use it. Returns whether
    /// there can be more events, which is always the case if the channel is the one that the
    /// controller sends to.
    fn handle_next(controller: &Mutex<Self>, events: &mpsc::Receiver<AppEvent>) -> bool {
        // If the GUI thread schedules a switch from here on, it also sends an event
        let pending_at = controller.lock().hdr.pending_at();
        let event = match pending_at {
            None => events.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(at) => events.recv_timeout(at.saturating_duration_since(Instant::now())),
        };

        let mut controller = controller.lock();
        match event {
            Ok(AppEvent::Process { event, generation }) => {
                controller.handle_process_event(event, generation, Instant::now());
            }
            Ok(AppEvent::HdrState(event)) => controller.handle_hdr_state_event(event),
            Ok(AppEvent::SwitchScheduled) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return false,
        }
        controller.run_pending_switch(Instant::now());
        true
    }

    /// Switch HDR on when the first monitored app starts, and off when the last one stops.
    /// `generation` is the one of the watch list that led to the event.
    fn handle_process_event(&mut self, event: ProcessEvent, generation: u64, now: Instant) {
        match event {
            ProcessEvent::Started(app) => {
                // The monitor announces all running apps again after the list has changed. The app
                // may have stopped since this event, which would then not be reported.
                let watched = self.watch_list.current();
                if watched.generation != generation || !watched.identifiers.contains(&app) {
                    debug!("Ignoring start of {app}, which the watch list has changed since");
                    return;
                }
                let was_idle = self.active_apps.is_empty();
                if !self.active_apps.insert(app.clone()) {
                    debug!("Application is already active: {app}");
                    return;
                }
                info!("Monitored application started: {app}");
                if was_idle {
                    self.hdr.enable();
                }
            }
            ProcessEvent::Stopped(app) => {
                if !self.active_apps.remove(&app) {
                    debug!("Ignoring stop of inactive application: {app}");
                    return;
                }
                info!("Monitored application stopped: {app}");
                if self.active_apps.is_empty() {
                    self.hdr.disable(now);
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
                info!("Displays changed: {hdr_capable_count} HDR-capable display(s) connected");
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

    /// Switch HDR off now if that is still to come. To be called before the process ends.
    ///
    /// While an app is running, HDR stays on: switching it would disturb the app.
    pub fn finish(&mut self) {
        if self.active_apps.is_empty() {
            self.hdr.finish();
        }
    }

    fn send_state_update(&mut self) {
        let active_apps = self
            .config
            .read()
            .monitored_apps
            .iter()
            .filter(|app| app.is_enabled() && self.active_apps.contains(&AppIdentifier::from(*app)))
            .map(|app| *app.id())
            .collect();
        let state = AppState {
            hdr_enabled: self.hdr.is_on(),
            hdr_available: self.hdr_displays_available,
            displays: self.hdr.displays(),
            active_apps,
            show_hdr_available_notification: std::mem::take(&mut self.announce_hdr_displays),
            show_no_hdr_warning: std::mem::take(&mut self.warn_about_missing_hdr),
        };

        debug!("Sending state update to GUI: {state:?}");
        if let Err(e) = self.gui_state_sender.send(state) {
            warn!("Failed to send state update to GUI: {e}");
        }
    }

    /// Send the state after startup to the GUI.
    pub fn send_initial_state(&mut self) {
        self.send_state_update();
    }

    /// Add an application to the configuration and monitor it.
    ///
    /// This and the other changes fail if they cannot be saved. They apply all the same, until
    /// the process ends.
    pub fn add_application(&mut self, app: MonitoredApp) -> Result<()> {
        info!(
            "Adding application: {} ({})",
            app.display_name(),
            AppIdentifier::from(&app)
        );
        self.config.write().monitored_apps.push(app);
        self.apply_app_changes()
    }

    /// Remove an application from the configuration and stop monitoring it.
    pub fn remove_application(&mut self, id: Uuid) -> Result<()> {
        info!("Removing application {id}");
        self.config
            .write()
            .monitored_apps
            .retain(|app| *app.id() != id);

        if let Err(e) =
            IconCache::new(IconCache::default_cache_dir()).and_then(|cache| cache.remove_icon(id))
        {
            warn!("Failed to remove the cached icon of application {id}: {e}");
        }

        self.apply_app_changes()
    }

    /// Start or stop monitoring an application without removing it.
    pub fn toggle_app_enabled(&mut self, id: Uuid, enabled: bool) -> Result<()> {
        info!("Setting application {id} to enabled={enabled}");
        if let Some(app) = self
            .config
            .write()
            .monitored_apps
            .iter_mut()
            .find(|app| *app.id() == id)
        {
            app.set_enabled(enabled);
        }
        self.apply_app_changes()
    }

    fn apply_app_changes(&mut self) -> Result<()> {
        let saved = ConfigManager::save(&self.config.read())
            .inspect_err(|e| warn!("Failed to save the configuration: {e}"));
        self.update_watch_list();
        self.send_state_update();
        saved
    }

    /// Make the process monitor watch the enabled applications from the config.
    ///
    /// Applications that are no longer monitored stop counting as active, because the monitor
    /// does not report when they exit.
    fn update_watch_list(&mut self) {
        self.watch_list.set_apps(&self.config.read().monitored_apps);
        let watched = self.watch_list.current().identifiers;
        debug!("Watching {} application(s)", watched.len());

        let was_active = !self.active_apps.is_empty();
        self.active_apps.retain(|app| watched.contains(app));
        if was_active && self.active_apps.is_empty() {
            // Called on the GUI thread: leave the slow switch to the event loop
            self.hdr.disable_at(Instant::now());
            self.wake_event_loop();
        }
    }

    fn wake_event_loop(&self) {
        // Must not block, because the event loop may be waiting for the controller. If the channel
        // is full, the event loop has enough to wake up for.
        if let Err(TrySendError::Disconnected(_)) =
            self.event_sender.try_send(AppEvent::SwitchScheduled)
        {
            warn!("Failed to schedule a switch because the event loop is gone");
        }
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::super::hdr_switch::{DISABLE_DEBOUNCE, RETRY_DELAY};
    use super::*;
    use crate::config::{UwpApp, Win32App};
    use crate::hdr::fake::FakeHdr;
    use crate::test_utils::{AppdataGuard, create_test_dir};
    use std::time::Duration;

    const TIMEOUT: Duration = Duration::from_secs(5);

    const PACKAGE: &str = "Microsoft.WindowsCalculator_8wekyb3d8bbwe";

    fn win32_app(process_name: &str) -> MonitoredApp {
        MonitoredApp::Win32(Win32App {
            id: Uuid::new_v4(),
            display_name: format!("Display name of {process_name}"),
            exe_path: format!("C:\\test\\{process_name}.exe").into(),
            process_name: process_name.to_string(),
            enabled: true,
            icon_data: None,
        })
    }

    fn uwp_app() -> MonitoredApp {
        MonitoredApp::Uwp(UwpApp {
            id: Uuid::new_v4(),
            display_name: "Calculator".to_string(),
            package_family_name: PACKAGE.to_string(),
            app_id: "App".to_string(),
            enabled: true,
            icon_data: None,
        })
    }

    fn disabled(mut app: MonitoredApp) -> MonitoredApp {
        app.set_enabled(false);
        app
    }

    fn win32(process_name: &str) -> AppIdentifier {
        AppIdentifier::Win32(process_name.to_string())
    }

    fn uwp() -> AppIdentifier {
        AppIdentifier::Uwp(PACKAGE.to_string())
    }

    /// A controller together with everything it is connected to
    struct Fixture {
        controller: AppController,
        hdr: FakeHdr,
        states: mpsc::Receiver<AppState>,
        event_sender: mpsc::SyncSender<AppEvent>,
        events: mpsc::Receiver<AppEvent>,
        watch_list: Arc<WatchList>,
    }

    impl Fixture {
        fn new(apps: Vec<MonitoredApp>) -> Self {
            Self::with_hdr(apps, FakeHdr::default())
        }

        fn with_hdr(apps: Vec<MonitoredApp>, hdr: FakeHdr) -> Self {
            let (state_tx, states) = mpsc::sync_channel(32);
            let (event_sender, events) = mpsc::sync_channel(32);
            let watch_list = Arc::<WatchList>::default();
            let config = AppConfig {
                monitored_apps: apps,
                ..Default::default()
            };
            let controller = AppController::new(
                config,
                state_tx,
                event_sender.clone(),
                Arc::clone(&watch_list),
                Box::new(hdr.clone()),
            );
            Self {
                controller,
                hdr,
                states,
                event_sender,
                events,
                watch_list,
            }
        }

        fn start(&mut self, app: AppIdentifier) {
            self.handle(ProcessEvent::Started(app), Instant::now());
        }

        fn handle(&mut self, event: ProcessEvent, now: Instant) {
            let generation = self.watch_list.current().generation;
            self.controller.handle_process_event(event, generation, now);
        }

        /// Stop an app within the debounce window
        fn stop(&mut self, app: AppIdentifier) {
            self.handle(ProcessEvent::Stopped(app), Instant::now());
        }

        fn stop_after_debounce(&mut self, app: AppIdentifier) {
            self.stop(app);
            self.run_pending_switch_after(DISABLE_DEBOUNCE);
        }

        fn run_pending_switch_after(&mut self, delay: Duration) {
            self.controller.run_pending_switch(Instant::now() + delay);
        }

        fn connect_displays(&mut self, count: usize) {
            self.controller
                .handle_hdr_state_event(HdrStateEvent::DisplayConfigurationChanged {
                    hdr_capable_count: count,
                });
        }

        /// Whether the controller considers HDR to be on
        fn is_on(&self) -> bool {
            self.controller.hdr.is_on()
        }

        fn watched(&self) -> HashSet<AppIdentifier> {
            self.watch_list.current().identifiers.as_ref().clone()
        }
    }

    #[test]
    fn hdr_is_on_while_any_monitored_app_runs() {
        for [first, second] in [[win32("app"), uwp()], [uwp(), win32("app")]] {
            let mut fixture = Fixture::new(vec![win32_app("app"), uwp_app()]);

            fixture.start(first.clone());
            assert_eq!(fixture.hdr.active(), [true; 2]);
            fixture.start(second.clone());
            assert_eq!(fixture.hdr.active(), [true; 2]);

            fixture.stop_after_debounce(first);
            assert_eq!(fixture.hdr.active(), [true; 2]);
            fixture.stop_after_debounce(second);
            assert_eq!(fixture.hdr.active(), [false; 2]);
        }
    }

    #[test]
    fn state_updates_list_the_running_apps() {
        let apps = [win32_app("app"), uwp_app()];
        let [app_id, uwp_id] = apps.each_ref().map(|app| *app.id());
        let mut fixture = Fixture::new(apps.to_vec());
        fixture.start(uwp());
        fixture.start(win32("app"));
        fixture.stop_after_debounce(uwp());
        fixture.stop_after_debounce(win32("app"));

        let states: Vec<_> = fixture
            .states
            .try_iter()
            .map(|state| (state.hdr_enabled, state.active_apps))
            .collect();
        let expected = [
            (true, vec![uwp_id]),
            (true, vec![app_id, uwp_id]),
            (true, vec![app_id]),
            // Until the debounce time is over
            (true, vec![]),
            (false, vec![]),
        ];
        assert_eq!(states, expected);
    }

    #[test]
    fn state_updates_say_whether_an_hdr_display_is_connected() {
        let mut fixture = Fixture::new(vec![]);
        for hdr_capable_count in [0, 1] {
            fixture
                .controller
                .handle_hdr_state_event(HdrStateEvent::DisplayConfigurationChanged {
                    hdr_capable_count,
                });
            let state = fixture.states.try_recv().unwrap();
            assert_eq!(state.hdr_available, hdr_capable_count > 0);
        }
    }

    #[test]
    fn state_updates_show_each_display_in_its_own_mode() {
        let mut fixture = Fixture::new(vec![]);
        fixture.hdr.0.lock()[1].active = true;
        fixture
            .controller
            .handle_hdr_state_event(HdrStateEvent::Enabled);
        fixture.hdr.0.lock()[0].disconnected = true;
        fixture.connect_displays(1);

        let shown = |state: AppState| {
            let displays = state.displays.into_iter();
            displays
                .map(|display| (display.name, display.hdr_on))
                .collect::<Vec<_>>()
        };
        let states: Vec<_> = fixture.states.try_iter().map(shown).collect();
        let [first, second] = ["Display 1", "Display 2"].map(ToString::to_string);
        let second = (second, Some(true));
        assert_eq!(
            states,
            [vec![(first, Some(false)), second.clone()], vec![second]]
        );
    }

    #[test]
    fn unmonitored_and_disabled_apps_are_ignored() {
        let mut fixture = Fixture::new(vec![disabled(win32_app("app")), disabled(uwp_app())]);
        for app in [win32("app"), uwp(), win32("other")] {
            fixture.start(app);
        }
        assert_eq!(fixture.hdr.active(), [false; 2]);
        assert_eq!(fixture.states.try_iter().count(), 0);
    }

    #[test]
    fn repeated_events_change_nothing() {
        let mut fixture = Fixture::new(vec![win32_app("app")]);
        fixture.stop(win32("app"));
        fixture.stop(win32("app"));
        assert_eq!(fixture.states.try_iter().count(), 0);

        fixture.start(win32("app"));
        fixture.start(win32("app"));
        assert_eq!(fixture.states.try_iter().count(), 1);

        fixture.stop_after_debounce(win32("app"));
        assert_eq!(fixture.hdr.active(), [false; 2]);
    }

    #[test]
    fn hdr_is_disabled_after_the_debounce_window() {
        let mut fixture = Fixture::new(vec![win32_app("app")]);
        fixture.start(win32("app"));
        fixture.stop(win32("app"));
        fixture.run_pending_switch_after(Duration::ZERO);
        assert!(fixture.is_on());

        fixture.run_pending_switch_after(DISABLE_DEBOUNCE);
        assert!(!fixture.is_on());
        assert_eq!(fixture.hdr.active(), [false; 2]);
    }

    #[test]
    fn hdr_is_disabled_when_exiting_within_the_debounce_window() {
        let mut test = Fixture::new(vec![win32_app("app")]);
        test.start(win32("app"));
        test.controller.finish();
        assert!(test.is_on(), "the app is still running");

        test.stop(win32("app"));
        test.controller.finish();
        assert!(!test.is_on());
    }

    #[test]
    fn hdr_is_disabled_on_a_returned_display_when_exiting() {
        let mut test = Fixture::new(vec![win32_app("app")]);
        test.start(win32("app"));
        test.hdr.0.lock()[0].disconnected = true;
        test.stop_after_debounce(win32("app"));
        test.hdr.0.lock()[0].disconnected = false;

        test.controller.finish();
        assert_eq!(test.hdr.active(), [false, false]);
    }

    #[test]
    fn change_of_one_display_does_not_switch_the_others() {
        let mut test = Fixture::new(vec![win32_app("app")]);
        test.start(win32("app"));
        test.hdr.0.lock()[0].active = false;

        test.controller
            .handle_hdr_state_event(HdrStateEvent::DisplaysChanged);
        assert_eq!(test.hdr.active(), [false, true]);
        let displays = test.states.try_iter().last().unwrap().displays;
        let modes: Vec<_> = displays.iter().map(|display| display.hdr_on).collect();
        assert_eq!(modes, [Some(false), Some(true)]);
    }

    #[test]
    fn restarting_within_the_debounce_window_keeps_hdr_on() {
        let mut fixture = Fixture::new(vec![win32_app("app")]);
        fixture.start(win32("app"));
        fixture.stop(win32("app"));
        fixture.start(win32("app"));

        fixture.run_pending_switch_after(DISABLE_DEBOUNCE);
        assert!(fixture.is_on());
        assert_eq!(fixture.hdr.active(), [true; 2]);
    }

    #[test]
    fn debouncing_does_not_delay_enabling_hdr() {
        let mut fixture = Fixture::new(vec![win32_app("app")]);
        fixture.start(win32("app"));
        fixture.stop_after_debounce(win32("app"));
        fixture.start(win32("app"));
        assert_eq!(fixture.hdr.active(), [true; 2]);
    }

    #[test]
    fn disabling_a_running_app_switches_hdr_off() {
        let temp_dir = create_test_dir();
        let _guard = AppdataGuard::new(&temp_dir);

        let app = win32_app("app");
        let id = *app.id();
        let mut fixture = Fixture::new(vec![app]);
        fixture.start(win32("app"));

        fixture.controller.toggle_app_enabled(id, false).unwrap();
        fixture.run_pending_switch_after(Duration::ZERO);
        assert_eq!(fixture.hdr.active(), [false; 2]);

        // The monitor announces the still running app again
        fixture.controller.toggle_app_enabled(id, true).unwrap();
        fixture.start(win32("app"));
        assert_eq!(fixture.hdr.active(), [true; 2]);
    }

    #[test]
    fn removing_a_running_app_switches_hdr_off() {
        let temp_dir = create_test_dir();
        let _guard = AppdataGuard::new(&temp_dir);

        let app = win32_app("app");
        let id = *app.id();
        let mut fixture = Fixture::new(vec![app]);
        fixture.start(win32("app"));

        fixture.controller.remove_application(id).unwrap();
        fixture.run_pending_switch_after(Duration::ZERO);
        assert_eq!(fixture.hdr.active(), [false; 2]);
    }

    /// The state monitor can miss changes, so the real state decides.
    #[test]
    fn starting_an_app_enables_hdr_despite_a_stale_state() {
        let hdr = FakeHdr::default();
        hdr.edit(|display| display.active = true);
        let mut fixture = Fixture::with_hdr(vec![win32_app("app")], hdr);
        fixture.hdr.edit(|display| display.active = false);

        fixture.start(win32("app"));
        assert_eq!(fixture.hdr.active(), [true; 2]);
    }

    #[test]
    fn rejected_switch_is_retried_while_it_is_wanted() {
        let mut fixture = Fixture::new(vec![win32_app("app")]);

        fixture.hdr.0.lock()[1].failing = true;
        fixture.start(win32("app"));
        assert_eq!(fixture.hdr.active(), [true, false]);
        fixture.hdr.0.lock()[1].failing = false;
        fixture.run_pending_switch_after(RETRY_DELAY);
        assert_eq!(fixture.hdr.active(), [true; 2]);

        fixture.hdr.0.lock()[1].failing = true;
        fixture.stop_after_debounce(win32("app"));
        assert!(fixture.is_on());
        fixture.hdr.0.lock()[1].failing = false;
        fixture.run_pending_switch_after(RETRY_DELAY);
        assert_eq!(fixture.hdr.active(), [false; 2]);
        assert!(!fixture.is_on());
    }

    #[test]
    fn rejected_switch_is_not_retried_once_the_app_stopped() {
        let mut fixture = Fixture::new(vec![win32_app("app")]);
        fixture.hdr.edit(|display| display.failing = true);
        fixture.start(win32("app"));
        fixture.stop_after_debounce(win32("app"));

        fixture.hdr.edit(|display| display.failing = false);
        fixture.run_pending_switch_after(RETRY_DELAY);
        assert_eq!(fixture.hdr.active(), [false; 2]);
    }

    /// Windows restores the HDR mode of a display that was disconnected when the app stopped.
    #[test]
    fn hdr_is_disabled_on_a_display_that_returns_after_the_app_stopped() {
        for missing in [1, 2] {
            let mut fixture = Fixture::new(vec![win32_app("app")]);
            fixture.start(win32("app"));

            fixture.hdr.0.lock()[..missing]
                .iter_mut()
                .for_each(|display| display.disconnected = true);
            fixture.stop_after_debounce(win32("app"));
            fixture.run_pending_switch_after(RETRY_DELAY);
            assert!(fixture.hdr.active()[0]);

            // Running the app again in the meantime makes no difference
            fixture.start(win32("app"));
            fixture.stop_after_debounce(win32("app"));
            assert!(fixture.hdr.active()[0]);

            fixture.hdr.edit(|display| display.disconnected = false);
            fixture.run_pending_switch_after(2 * RETRY_DELAY);
            fixture.run_pending_switch_after(3 * RETRY_DELAY);
            assert_eq!(fixture.hdr.active(), [false; 2]);
        }
    }

    #[test]
    fn hdr_is_enabled_on_a_display_connected_while_the_app_runs() {
        let hdr = FakeHdr::default();
        hdr.edit(|display| display.disconnected = true);
        let mut fixture = Fixture::with_hdr(vec![win32_app("app")], hdr);
        fixture.start(win32("app"));

        fixture.hdr.edit(|display| display.disconnected = false);
        fixture.run_pending_switch_after(RETRY_DELAY);
        // Windows gets time to restore the mode of the display first
        assert_eq!(fixture.hdr.active(), [false; 2]);
        fixture.run_pending_switch_after(2 * RETRY_DELAY);
        assert_eq!(fixture.hdr.active(), [true; 2]);
    }

    #[test]
    fn hdr_is_enabled_on_a_second_display_connected_while_the_app_runs() {
        let hdr = FakeHdr::default();
        hdr.0.lock()[1].disconnected = true;
        let mut fixture = Fixture::with_hdr(vec![win32_app("app")], hdr);
        fixture.start(win32("app"));
        assert_eq!(fixture.hdr.active(), [true, false]);

        fixture.hdr.0.lock()[1].disconnected = false;
        fixture.connect_displays(2);
        assert_eq!(fixture.hdr.active(), [true; 2]);
    }

    /// Only a returning display may trigger the late switch, not a choice made by the user.
    #[test]
    fn hdr_enabled_by_the_user_stays_on_while_no_app_runs() {
        let mut fixture = Fixture::new(vec![win32_app("app")]);
        fixture.start(win32("app"));
        fixture.hdr.0.lock()[0].disconnected = true;
        fixture.stop_after_debounce(win32("app"));

        fixture.hdr.0.lock()[1].active = true;
        fixture.run_pending_switch_after(RETRY_DELAY);
        assert!(fixture.hdr.active()[1]);
        fixture.controller.finish();
        assert!(fixture.hdr.active()[1]);
    }

    #[test]
    fn external_changes_are_passed_on_to_the_gui() {
        let mut fixture = Fixture::new(vec![]);
        for (event, enabled) in [
            (HdrStateEvent::Enabled, true),
            (HdrStateEvent::Disabled, false),
        ] {
            fixture.controller.handle_hdr_state_event(event);
            assert_eq!(fixture.states.try_recv().unwrap().hdr_enabled, enabled);
        }
    }

    #[test]
    fn notices_about_hdr_displays_are_sent_once() {
        let hdr = FakeHdr::default();
        hdr.edit(|display| display.disconnected = true);
        let mut fixture = Fixture::with_hdr(vec![], hdr);

        fixture.controller.send_initial_state();
        fixture.connect_displays(1);
        fixture.connect_displays(2);

        let notices: Vec<_> = fixture
            .states
            .try_iter()
            .map(|state| {
                (
                    state.show_no_hdr_warning,
                    state.show_hdr_available_notification,
                )
            })
            .collect();
        assert_eq!(notices, [(true, false), (false, true), (false, false)]);
    }

    #[test]
    fn app_changes_update_the_config_and_the_watch_list() {
        let temp_dir = create_test_dir();
        let _guard = AppdataGuard::new(&temp_dir);

        let mut fixture = Fixture::new(vec![win32_app("App1"), disabled(win32_app("app2"))]);
        assert_eq!(fixture.watched(), [win32("app1")].into());

        let app = uwp_app();
        let id = *app.id();
        fixture.controller.add_application(app).unwrap();
        assert_eq!(fixture.watched(), [win32("app1"), uwp()].into());

        for (enabled, watched) in [
            (false, HashSet::from([win32("app1")])),
            (true, [win32("app1"), uwp()].into()),
        ] {
            fixture.controller.toggle_app_enabled(id, enabled).unwrap();
            assert_eq!(fixture.watched(), watched);
            let config = ConfigManager::load().unwrap();
            assert_eq!(config.monitored_apps[2].is_enabled(), enabled);
        }

        fixture.controller.remove_application(id).unwrap();
        assert_eq!(fixture.watched(), [win32("app1")].into());
        assert_eq!(ConfigManager::load().unwrap().monitored_apps.len(), 2);
    }

    #[test]
    fn event_loop_handles_all_kinds_of_events() {
        let Fixture {
            controller,
            hdr,
            states,
            event_sender,
            events,
            ..
        } = Fixture::new(vec![win32_app("app")]);
        let generation = controller.watch_list.current().generation;
        AppController::spawn_event_loop(Arc::new(Mutex::new(controller)), events);
        let send = |event| event_sender.send(event).unwrap();
        let next_state = || states.recv_timeout(TIMEOUT).unwrap();

        let process = |event| AppEvent::Process { event, generation };
        send(process(ProcessEvent::Started(win32("app"))));
        assert!(next_state().hdr_enabled);
        send(AppEvent::HdrState(HdrStateEvent::Disabled));
        assert!(!next_state().hdr_enabled);

        // Within the debounce window, so the event loop also has to do the delayed switch
        send(process(ProcessEvent::Stopped(win32("app"))));
        assert_eq!(next_state().active_apps, Vec::<Uuid>::new());
        next_state();
        assert_eq!(hdr.active(), [false; 2]);
    }

    #[test]
    fn event_loop_sleeps_until_the_pending_switch() {
        let mut fixture = Fixture::new(vec![win32_app("app")]);
        fixture.start(win32("app"));
        fixture.stop(win32("app"));
        let due = fixture.controller.hdr.pending_at().unwrap();
        let hdr = fixture.hdr.clone();
        let (controller, events) = (Mutex::new(fixture.controller), fixture.events);

        let mut wakeups = 0;
        while hdr.active() != [false; 2] {
            assert!(AppController::handle_next(&controller, &events));
            wakeups += 1;
        }
        assert!(Instant::now() >= due);
        // A timer may fire a moment early
        assert!(wakeups <= 3, "{wakeups} wakeups");
        assert_eq!(controller.lock().hdr.pending_at(), None);
    }

    #[test]
    fn event_loop_sleeps_while_there_is_nothing_to_do() {
        let Fixture {
            controller,
            event_sender,
            events,
            ..
        } = Fixture::new(vec![]);
        let (woken_sender, woken) = mpsc::channel();
        thread::spawn(move || {
            let controller = Mutex::new(controller);
            while AppController::handle_next(&controller, &events) {
                woken_sender.send(()).unwrap();
            }
        });

        assert!(woken.recv_timeout(Duration::from_millis(300)).is_err());
        event_sender
            .send(AppEvent::HdrState(HdrStateEvent::Enabled))
            .unwrap();
        woken.recv_timeout(TIMEOUT).unwrap();
        assert!(woken.recv_timeout(Duration::from_millis(300)).is_err());
    }

    /// The event loop sleeps without a timeout when the GUI thread schedules the switch.
    #[test]
    fn disabling_an_app_wakes_the_event_loop() {
        let temp_dir = create_test_dir();
        let _guard = AppdataGuard::new(&temp_dir);

        let app = win32_app("app");
        let id = *app.id();
        let mut fixture = Fixture::new(vec![app]);
        fixture.start(win32("app"));
        let hdr = fixture.hdr.clone();
        let controller = Arc::new(Mutex::new(fixture.controller));
        AppController::spawn_event_loop(Arc::clone(&controller), fixture.events);
        thread::sleep(Duration::from_millis(100));

        controller.lock().toggle_app_enabled(id, false).unwrap();
        let deadline = Instant::now() + TIMEOUT;
        while hdr.active() != [false; 2] {
            assert!(Instant::now() < deadline, "HDR was not switched off");
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// The event loop may be waiting for the controller that the GUI thread has locked.
    #[test]
    fn waking_the_event_loop_does_not_block() {
        let temp_dir = create_test_dir();
        let _guard = AppdataGuard::new(&temp_dir);

        let app = win32_app("app");
        let id = *app.id();
        let mut fixture = Fixture::new(vec![app]);
        fixture.start(win32("app"));
        while fixture
            .event_sender
            .try_send(AppEvent::SwitchScheduled)
            .is_ok()
        {}

        fixture.controller.toggle_app_enabled(id, false).unwrap();
        assert!(fixture.controller.hdr.pending_at().is_some());
    }

    /// Its end would never be reported if the app stopped before it was enabled again.
    #[test]
    fn start_from_before_the_app_was_disabled_and_enabled_is_ignored() {
        let temp_dir = create_test_dir();
        let _guard = AppdataGuard::new(&temp_dir);
        let app = win32_app("app");
        let id = *app.id();
        let mut fixture = Fixture::new(vec![app]);
        let outdated = fixture.watch_list.current().generation;
        for enabled in [false, true] {
            fixture.controller.toggle_app_enabled(id, enabled).unwrap();
        }

        let started = ProcessEvent::Started(win32("app"));
        fixture
            .controller
            .handle_process_event(started, outdated, Instant::now());
        assert_eq!(fixture.hdr.active(), [false; 2]);

        // The monitor announces it again if it still runs
        fixture.start(win32("app"));
        assert_eq!(fixture.hdr.active(), [true; 2]);
    }
}
