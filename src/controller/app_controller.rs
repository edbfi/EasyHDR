//! Reacts to applications starting and stopping, and manages the configuration on behalf of the
//! GUI.

use super::hdr_switch::HdrSwitch;
use crate::config::{AppConfig, ConfigManager, MonitoredApp, UserPreferences};
use crate::error::Result;
use crate::hdr::HdrControl;
use crate::monitor::{AppIdentifier, HdrStateEvent, ProcessEvent, WatchState};
use crate::utils::icon_cache::IconCache;
use parking_lot::{Mutex, RwLock};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};
use uuid::Uuid;

/// Accepted range for the process monitoring interval, matching the settings dialog.
const MIN_POLL_INTERVAL_MS: u64 = 500;
const MAX_POLL_INTERVAL_MS: u64 = 2000;

/// Longest time that delayed switches and HDR state events wait for the event loop
const EVENT_LOOP_TICK: Duration = Duration::from_millis(100);

/// Application state for GUI updates
#[derive(Debug, Clone)]
pub struct AppState {
    /// Whether HDR is currently enabled
    pub hdr_enabled: bool,
    /// Display names of the monitored applications that are running
    pub active_apps: Vec<String>,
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
    /// Shared with the process monitor
    watch_state: Arc<RwLock<WatchState>>,
    hdr_displays_available: bool,
    /// Notices for the next state update
    announce_hdr_displays: bool,
    warn_about_missing_hdr: bool,
}

impl AppController {
    /// Create a controller that switches HDR through `hdr` and tells the process monitor, through
    /// `watch_state`, what to watch.
    pub fn new(
        config: AppConfig,
        gui_state_sender: mpsc::SyncSender<AppState>,
        watch_state: Arc<RwLock<WatchState>>,
        hdr: Box<dyn HdrControl>,
    ) -> Self {
        let hdr = HdrSwitch::new(hdr);
        let hdr_displays_available = hdr.has_displays();

        let mut controller = Self {
            config: Arc::new(RwLock::new(config)),
            hdr,
            active_apps: HashSet::new(),
            gui_state_sender,
            watch_state,
            hdr_displays_available,
            announce_hdr_displays: false,
            warn_about_missing_hdr: !hdr_displays_available,
        };
        controller.apply_monitoring_interval();
        controller.update_watch_list();
        controller
    }

    /// Handle events in a background thread until the process monitor is gone.
    ///
    /// Only locks the controller while handling an event, so that the GUI can use it.
    pub fn spawn_event_loop(
        controller: Arc<Mutex<Self>>,
        process_events: mpsc::Receiver<ProcessEvent>,
        hdr_state_events: mpsc::Receiver<HdrStateEvent>,
    ) -> JoinHandle<()> {
        thread::spawn(move || {
            info!("Entering main event loop");
            loop {
                match process_events.recv_timeout(EVENT_LOOP_TICK) {
                    Ok(event) => controller
                        .lock()
                        .handle_process_event(event, Instant::now()),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                for event in hdr_state_events.try_iter() {
                    controller.lock().handle_hdr_state_event(event);
                }
                controller.lock().run_pending_switch(Instant::now());
            }
            warn!("Main event loop exited because the process monitor is gone");
        })
    }

    /// Switch HDR on when the first monitored app starts, and off when the last one stops.
    fn handle_process_event(&mut self, event: ProcessEvent, now: Instant) {
        match event {
            ProcessEvent::Started(app) => {
                if !self.watch_state.read().identifiers.contains(&app) {
                    debug!("Ignoring start of unmonitored application: {app}");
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
        match event {
            HdrStateEvent::Enabled => self.hdr.record_state(true),
            HdrStateEvent::Disabled => self.hdr.record_state(false),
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

    fn send_state_update(&mut self) {
        let active_apps = self
            .config
            .read()
            .monitored_apps
            .iter()
            .filter(|app| app.is_enabled() && self.active_apps.contains(&AppIdentifier::from(*app)))
            .map(|app| app.display_name().to_string())
            .collect();
        let state = AppState {
            hdr_enabled: self.hdr.is_on(),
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
    pub fn add_application(&mut self, app: MonitoredApp) -> Result<()> {
        info!(
            "Adding application: {} ({})",
            app.display_name(),
            AppIdentifier::from(&app)
        );
        self.config.write().monitored_apps.push(app);
        self.apply_app_changes();
        Ok(())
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

        self.apply_app_changes();
        Ok(())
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
        self.apply_app_changes();
        Ok(())
    }

    /// Replace the user preferences.
    pub fn update_preferences(&mut self, preferences: UserPreferences) -> Result<()> {
        info!("Updating user preferences");
        self.config.write().preferences = preferences;
        self.save_config();
        self.apply_monitoring_interval();
        Ok(())
    }

    fn apply_app_changes(&mut self) {
        self.save_config();
        self.update_watch_list();
        self.send_state_update();
    }

    /// Save the configuration. If that fails, the application continues with the one in memory.
    fn save_config(&self) {
        if let Err(e) = ConfigManager::save(&self.config.read()) {
            warn!("Failed to save the configuration, changes will be lost on restart: {e}");
        }
    }

    /// Make the process monitor use the monitoring interval from the config.
    pub fn apply_monitoring_interval(&self) {
        let configured_ms = self.config.read().preferences.monitoring_interval_ms;
        let interval_ms = configured_ms.clamp(MIN_POLL_INTERVAL_MS, MAX_POLL_INTERVAL_MS);
        if interval_ms != configured_ms {
            warn!(
                "Monitoring interval of {configured_ms} ms is not supported, using {interval_ms} ms"
            );
        }
        self.watch_state.write().poll_interval = Some(Duration::from_millis(interval_ms));
    }

    /// Make the process monitor watch the enabled applications from the config.
    ///
    /// Applications that are no longer monitored stop counting as active, because the monitor
    /// does not report when they exit.
    fn update_watch_list(&mut self) {
        let watched = {
            let mut state = self.watch_state.write();
            state.set_apps(&self.config.read().monitored_apps);
            Arc::clone(&state.identifiers)
        };
        debug!("Watching {} application(s)", watched.len());

        let was_active = !self.active_apps.is_empty();
        self.active_apps.retain(|app| watched.contains(app));
        if was_active && self.active_apps.is_empty() {
            // Called on the GUI thread: leave the slow switch to the event loop
            self.hdr.disable_at(Instant::now());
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
        watch_state: Arc<RwLock<WatchState>>,
    }

    impl Fixture {
        fn new(apps: Vec<MonitoredApp>) -> Self {
            Self::with_hdr(apps, FakeHdr::default())
        }

        fn with_hdr(apps: Vec<MonitoredApp>, hdr: FakeHdr) -> Self {
            let (state_tx, states) = mpsc::sync_channel(32);
            let watch_state = Arc::<RwLock<WatchState>>::default();
            let config = AppConfig {
                monitored_apps: apps,
                ..Default::default()
            };
            let controller = AppController::new(
                config,
                state_tx,
                Arc::clone(&watch_state),
                Box::new(hdr.clone()),
            );
            Self {
                controller,
                hdr,
                states,
                watch_state,
            }
        }

        fn start(&mut self, app: AppIdentifier) {
            self.controller
                .handle_process_event(ProcessEvent::Started(app), Instant::now());
        }

        /// Stop an app within the debounce window
        fn stop(&mut self, app: AppIdentifier) {
            self.controller
                .handle_process_event(ProcessEvent::Stopped(app), Instant::now());
        }

        fn stop_after_debounce(&mut self, app: AppIdentifier) {
            self.controller.handle_process_event(
                ProcessEvent::Stopped(app),
                Instant::now() + DISABLE_DEBOUNCE,
            );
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
            self.watch_state.read().identifiers.as_ref().clone()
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
        let mut fixture = Fixture::new(vec![win32_app("app"), uwp_app()]);
        fixture.start(uwp());
        fixture.start(win32("app"));
        fixture.stop_after_debounce(uwp());
        fixture.stop_after_debounce(win32("app"));

        let states: Vec<_> = fixture
            .states
            .try_iter()
            .map(|state| (state.hdr_enabled, state.active_apps.join(", ")))
            .collect();
        let expected = [
            (true, "Calculator"),
            (true, "Display name of app, Calculator"),
            (true, "Display name of app"),
            (false, ""),
        ];
        assert_eq!(states, expected.map(|(on, apps)| (on, apps.to_string())));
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
    fn monitoring_interval_applies_immediately() {
        let temp_dir = create_test_dir();
        let _guard = AppdataGuard::new(&temp_dir);

        let mut fixture = Fixture::new(vec![]);
        // Values outside of the supported range can only come from an edited config file
        for (interval_ms, expected_ms) in [(700, 700), (1, 500), (60_000, 2000)] {
            let preferences = UserPreferences {
                monitoring_interval_ms: interval_ms,
                ..Default::default()
            };
            fixture.controller.update_preferences(preferences).unwrap();
            assert_eq!(
                fixture.watch_state.read().poll_interval,
                Some(Duration::from_millis(expected_ms))
            );
            let config = ConfigManager::load().unwrap();
            assert_eq!(config.preferences.monitoring_interval_ms, interval_ms);
        }
    }

    #[test]
    fn event_loop_handles_events_until_the_process_monitor_is_gone() {
        let Fixture {
            controller,
            hdr,
            states,
            ..
        } = Fixture::new(vec![win32_app("app")]);
        let (process_tx, process_rx) = mpsc::sync_channel(32);
        let (hdr_state_tx, hdr_state_rx) = mpsc::sync_channel(32);
        let event_loop = AppController::spawn_event_loop(
            Arc::new(Mutex::new(controller)),
            process_rx,
            hdr_state_rx,
        );
        let next_state = || states.recv_timeout(Duration::from_secs(5)).unwrap();

        process_tx
            .send(ProcessEvent::Started(win32("app")))
            .unwrap();
        assert!(next_state().hdr_enabled);
        hdr_state_tx.send(HdrStateEvent::Disabled).unwrap();
        assert!(!next_state().hdr_enabled);

        // Within the debounce window, so the event loop also has to do the delayed switch
        process_tx
            .send(ProcessEvent::Stopped(win32("app")))
            .unwrap();
        assert_eq!(next_state().active_apps, Vec::<String>::new());
        next_state();
        assert_eq!(hdr.active(), [false; 2]);

        drop(process_tx);
        event_loop.join().unwrap();
    }
}
