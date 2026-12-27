#![expect(clippy::unwrap_used)]

use super::super::hdr_switch::{DISABLE_DEBOUNCE, RETRY_DELAY};
use super::*;
use crate::hdr::fake::FakeHdr;
use std::sync::Arc;

const TIMEOUT: Duration = Duration::from_secs(5);

fn win32(process_name: &str) -> AppIdentifier {
    AppIdentifier::Win32(process_name.to_string())
}

fn uwp() -> AppIdentifier {
    AppIdentifier::Uwp("Microsoft.WindowsCalculator_8wekyb3d8bbwe".to_string())
}

/// A controller together with everything it is connected to
struct Fixture {
    controller: AppController,
    hdr: FakeHdr,
    states: mpsc::Receiver<AppState>,
    generation: u64,
}

impl Fixture {
    fn new(watched: impl IntoIterator<Item = AppIdentifier>) -> Self {
        Self::with_hdr(watched, FakeHdr::default())
    }

    fn with_hdr(watched: impl IntoIterator<Item = AppIdentifier>, hdr: FakeHdr) -> Self {
        let (state_sender, states) = mpsc::channel();
        let controller = AppController::new(Box::new(hdr.clone()), move |state| {
            // Some tests do not look at the states
            let _ = state_sender.send(state);
        });
        let mut fixture = Self {
            controller,
            hdr,
            states,
            generation: 0,
        };
        fixture.watch(watched);
        fixture
    }

    /// Replace the watch list
    fn watch(&mut self, apps: impl IntoIterator<Item = AppIdentifier>) {
        self.generation += 1;
        let watched = watched(self.generation, apps);
        let _ = self
            .controller
            .handle(AppEvent::WatchListChanged(watched), Instant::now());
    }

    fn start(&mut self, app: AppIdentifier) {
        self.handle(ProcessEvent::Started(app), self.generation);
    }

    /// Stop an app within the debounce window
    fn stop(&mut self, app: AppIdentifier) {
        self.handle(ProcessEvent::Stopped(app), self.generation);
    }

    fn handle(&mut self, event: ProcessEvent, generation: u64) {
        let _ = self
            .controller
            .handle(AppEvent::Process { event, generation }, Instant::now());
    }

    fn stop_after_debounce(&mut self, app: AppIdentifier) {
        self.stop(app);
        self.run_pending_switch_after(DISABLE_DEBOUNCE);
    }

    fn run_pending_switch_after(&mut self, delay: Duration) {
        self.controller.run_pending_switch(Instant::now() + delay);
    }

    fn report(&mut self, event: HdrStateEvent) {
        let _ = self
            .controller
            .handle(AppEvent::HdrState(event), Instant::now());
    }

    fn connect_displays(&mut self, hdr_capable_count: usize) {
        self.report(HdrStateEvent::DisplayConfigurationChanged { hdr_capable_count });
    }

    /// Whether the controller considers HDR to be on
    fn is_on(&self) -> bool {
        self.controller.hdr.is_on()
    }

    /// The states since the last call
    fn new_states(&self) -> Vec<AppState> {
        self.states.try_iter().collect()
    }
}

fn watched(generation: u64, apps: impl IntoIterator<Item = AppIdentifier>) -> WatchedApps {
    WatchedApps {
        identifiers: Arc::new(apps.into_iter().collect()),
        generation,
    }
}

#[test]
fn hdr_is_on_while_any_monitored_app_runs() {
    for [first, second] in [[win32("app"), uwp()], [uwp(), win32("app")]] {
        let mut fixture = Fixture::new([win32("app"), uwp()]);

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
    let mut fixture = Fixture::new([win32("app"), uwp()]);
    fixture.start(uwp());
    fixture.start(win32("app"));
    fixture.stop_after_debounce(uwp());
    fixture.stop_after_debounce(win32("app"));

    let states: Vec<_> = fixture
        .new_states()
        .into_iter()
        .map(|state| (state.hdr_enabled, state.active_apps))
        .collect();
    let expected = [
        // The answer to the watch list
        (false, [].into()),
        (true, [uwp()].into()),
        (true, [win32("app"), uwp()].into()),
        (true, [win32("app")].into()),
        // Until the debounce time is over
        (true, [].into()),
        (false, [].into()),
    ];
    assert_eq!(states, expected);
}

#[test]
fn state_updates_say_whether_an_hdr_display_is_connected() {
    let mut fixture = Fixture::new([]);
    fixture.new_states();
    for hdr_capable_count in [0, 1] {
        fixture.connect_displays(hdr_capable_count);
        let state = fixture.states.try_recv().unwrap();
        assert_eq!(state.hdr_available, hdr_capable_count > 0);
    }
}

#[test]
fn state_updates_show_each_display_in_its_own_mode() {
    let mut fixture = Fixture::new([]);
    fixture.new_states();
    fixture.hdr.0.lock()[1].active = true;
    fixture.report(HdrStateEvent::Enabled);
    fixture.hdr.0.lock()[0].disconnected = true;
    fixture.connect_displays(1);

    let shown = |state: AppState| {
        let displays = state.displays.into_iter();
        displays
            .map(|display| (display.name, display.hdr_on))
            .collect::<Vec<_>>()
    };
    let states: Vec<_> = fixture.new_states().into_iter().map(shown).collect();
    let [first, second] = ["Display 1", "Display 2"].map(ToString::to_string);
    let second = (second, Some(true));
    assert_eq!(
        states,
        [vec![(first, Some(false)), second.clone()], vec![second]]
    );
}

#[test]
fn apps_that_are_not_watched_are_ignored() {
    let mut fixture = Fixture::new([win32("app")]);
    fixture.start(win32("other"));
    assert_eq!(fixture.hdr.active(), [false; 2]);
}

#[test]
fn repeated_events_change_nothing() {
    let mut fixture = Fixture::new([win32("app")]);
    fixture.new_states();
    fixture.stop(win32("app"));
    fixture.stop(win32("app"));
    assert_eq!(fixture.new_states().len(), 0);

    fixture.start(win32("app"));
    fixture.start(win32("app"));
    assert_eq!(fixture.new_states().len(), 1);

    fixture.stop_after_debounce(win32("app"));
    assert_eq!(fixture.hdr.active(), [false; 2]);
}

#[test]
fn hdr_is_disabled_after_the_debounce_window() {
    let mut fixture = Fixture::new([win32("app")]);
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
    let mut test = Fixture::new([win32("app")]);
    test.start(win32("app"));
    test.controller.finish();
    assert!(test.is_on(), "the app is still running");

    test.stop(win32("app"));
    test.controller.finish();
    assert!(!test.is_on());
}

#[test]
fn hdr_is_disabled_on_a_returned_display_when_exiting() {
    let mut test = Fixture::new([win32("app")]);
    test.start(win32("app"));
    test.hdr.0.lock()[0].disconnected = true;
    test.stop_after_debounce(win32("app"));
    test.hdr.0.lock()[0].disconnected = false;

    test.controller.finish();
    assert_eq!(test.hdr.active(), [false, false]);
}

#[test]
fn change_of_one_display_does_not_switch_the_others() {
    let mut test = Fixture::new([win32("app")]);
    test.start(win32("app"));
    test.hdr.0.lock()[0].active = false;

    test.report(HdrStateEvent::DisplaysChanged);
    assert_eq!(test.hdr.active(), [false, true]);
    let displays = test.new_states().pop().unwrap().displays;
    let modes: Vec<_> = displays.iter().map(|display| display.hdr_on).collect();
    assert_eq!(modes, [Some(false), Some(true)]);
}

#[test]
fn restarting_within_the_debounce_window_keeps_hdr_on() {
    let mut fixture = Fixture::new([win32("app")]);
    fixture.start(win32("app"));
    fixture.stop(win32("app"));
    fixture.start(win32("app"));

    fixture.run_pending_switch_after(DISABLE_DEBOUNCE);
    assert!(fixture.is_on());
    assert_eq!(fixture.hdr.active(), [true; 2]);
}

#[test]
fn debouncing_does_not_delay_enabling_hdr() {
    let mut fixture = Fixture::new([win32("app")]);
    fixture.start(win32("app"));
    fixture.stop_after_debounce(win32("app"));
    fixture.start(win32("app"));
    assert_eq!(fixture.hdr.active(), [true; 2]);
}

#[test]
fn hdr_is_disabled_once_no_running_app_is_watched() {
    let mut fixture = Fixture::new([win32("app"), uwp()]);
    fixture.start(win32("app"));
    fixture.start(uwp());

    fixture.watch([uwp()]);
    fixture.run_pending_switch_after(DISABLE_DEBOUNCE);
    assert_eq!(fixture.hdr.active(), [true; 2]);
    fixture.watch([]);
    fixture.run_pending_switch_after(Duration::ZERO);
    assert_eq!(fixture.hdr.active(), [false; 2]);

    // The monitor announces the still running app again
    fixture.watch([win32("app")]);
    fixture.start(win32("app"));
    assert_eq!(fixture.hdr.active(), [true; 2]);
}

/// The state monitor can miss changes, so the real state decides.
#[test]
fn starting_an_app_enables_hdr_despite_a_stale_state() {
    let hdr = FakeHdr::default();
    hdr.edit(|display| display.active = true);
    let mut fixture = Fixture::with_hdr([win32("app")], hdr);
    fixture.hdr.edit(|display| display.active = false);

    fixture.start(win32("app"));
    assert_eq!(fixture.hdr.active(), [true; 2]);
}

#[test]
fn rejected_switch_is_retried_while_it_is_wanted() {
    let mut fixture = Fixture::new([win32("app")]);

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
    let mut fixture = Fixture::new([win32("app")]);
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
        let mut fixture = Fixture::new([win32("app")]);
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
    let mut fixture = Fixture::with_hdr([win32("app")], hdr);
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
    let mut fixture = Fixture::with_hdr([win32("app")], hdr);
    fixture.start(win32("app"));
    assert_eq!(fixture.hdr.active(), [true, false]);

    fixture.hdr.0.lock()[1].disconnected = false;
    fixture.connect_displays(2);
    assert_eq!(fixture.hdr.active(), [true; 2]);
}

/// Only a returning display may trigger the late switch, not a choice made by the user.
#[test]
fn hdr_enabled_by_the_user_stays_on_while_no_app_runs() {
    let mut fixture = Fixture::new([win32("app")]);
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
    let mut fixture = Fixture::new([]);
    fixture.new_states();
    for (event, enabled) in [
        (HdrStateEvent::Enabled, true),
        (HdrStateEvent::Disabled, false),
    ] {
        fixture.report(event);
        assert_eq!(fixture.states.try_recv().unwrap().hdr_enabled, enabled);
    }
}

#[test]
fn notices_about_hdr_displays_are_sent_once() {
    let hdr = FakeHdr::default();
    hdr.edit(|display| display.disconnected = true);
    let mut fixture = Fixture::with_hdr([], hdr);

    fixture.connect_displays(1);
    fixture.connect_displays(2);

    let notices: Vec<_> = fixture
        .new_states()
        .into_iter()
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
fn event_loop_handles_all_kinds_of_events() {
    let fixture = Fixture::new([]);
    let hdr = fixture.hdr;
    fixture.states.try_iter().for_each(drop);
    let (event_sender, events) = mpsc::channel();
    let event_loop = fixture.controller.spawn(events);
    let send = |event| event_sender.send(event).unwrap();
    let next_state = || fixture.states.recv_timeout(TIMEOUT).unwrap();

    let generation = 2;
    send(AppEvent::WatchListChanged(watched(
        generation,
        [win32("app")],
    )));
    assert!(!next_state().hdr_enabled);
    let process = |event| AppEvent::Process { event, generation };
    send(process(ProcessEvent::Started(win32("app"))));
    assert!(next_state().hdr_enabled);
    send(AppEvent::HdrState(HdrStateEvent::Disabled));
    assert!(!next_state().hdr_enabled);

    // Within the debounce window, so the event loop also has to do the delayed switch
    send(process(ProcessEvent::Stopped(win32("app"))));
    assert_eq!(next_state().active_apps, HashSet::new());
    next_state();
    assert_eq!(hdr.active(), [false; 2]);

    // Nothing can send events any more
    drop(event_sender);
    event_loop.join().unwrap();
}

#[test]
fn event_loop_sleeps_until_the_pending_switch() {
    let mut fixture = Fixture::new([win32("app")]);
    fixture.start(win32("app"));
    fixture.stop(win32("app"));
    let due = fixture.controller.hdr.pending_at().unwrap();
    let (_event_sender, events) = mpsc::channel();

    let mut wakeups = 0;
    while fixture.hdr.active() != [false; 2] {
        assert!(fixture.controller.handle_next(&events));
        wakeups += 1;
    }
    assert!(Instant::now() >= due);
    // A timer may fire a moment early
    assert!(wakeups <= 3, "{wakeups} wakeups");
    assert_eq!(fixture.controller.hdr.pending_at(), None);
}

#[test]
fn event_loop_sleeps_while_there_is_nothing_to_do() {
    let mut fixture = Fixture::new([]);
    let (event_sender, events) = mpsc::channel();
    let (woken_sender, woken) = mpsc::channel();
    thread::spawn(move || {
        while fixture.controller.handle_next(&events) {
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

/// Its end would never be reported if the app stopped before it was enabled again.
#[test]
fn start_from_before_the_app_was_disabled_and_enabled_is_ignored() {
    let mut fixture = Fixture::new([win32("app")]);
    let outdated = fixture.generation;
    fixture.watch([]);
    fixture.watch([win32("app")]);

    fixture.handle(ProcessEvent::Started(win32("app")), outdated);
    assert_eq!(fixture.hdr.active(), [false; 2]);

    // The monitor announces it again if it still runs
    fixture.start(win32("app"));
    assert_eq!(fixture.hdr.active(), [true; 2]);
}

/// The monitor does not report the end of an app that stopped while it was disabled. If it was
/// disabled and enabled in quick succession, the controller must see both.
#[test]
fn app_that_was_disabled_for_a_moment_no_longer_counts_as_running() {
    let mut fixture = Fixture::new([win32("app")]);
    fixture.start(win32("app"));
    fixture.watch([]);
    fixture.watch([win32("app")]);

    fixture.run_pending_switch_after(Duration::ZERO);
    assert_eq!(fixture.hdr.active(), [false; 2]);
}

#[test]
fn finishing_waits_until_hdr_is_off() {
    let mut fixture = Fixture::new([win32("app")]);
    fixture.start(win32("app"));
    fixture.stop(win32("app"));
    let hdr = fixture.hdr.clone();
    let (event_sender, events) = mpsc::channel();
    let handle = ControllerHandle::new(event_sender);
    let event_loop = fixture.controller.spawn(events);

    handle.finish();
    assert_eq!(hdr.active(), [false; 2]);
    // The window and the end of the GUI event loop may both ask for it
    handle.finish();
    drop(handle);
    event_loop.join().unwrap();
}

#[test]
fn nothing_switches_hdr_on_again_while_exiting() {
    let fixture = Fixture::new([win32("app")]);
    let hdr = fixture.hdr.clone();
    let (event_sender, events) = mpsc::channel();
    let (done, _finished) = mpsc::channel();
    event_sender.send(AppEvent::Exiting { done }).unwrap();
    let started = AppEvent::Process {
        event: ProcessEvent::Started(win32("app")),
        generation: fixture.generation,
    };
    event_sender.send(started).unwrap();
    drop(event_sender);

    fixture.controller.spawn(events).join().unwrap();
    assert_eq!(hdr.active(), [false; 2]);
}

#[test]
fn finishing_does_not_wait_for_a_controller_that_is_gone() {
    let (event_sender, events) = mpsc::channel();
    drop(events);
    ControllerHandle::new(event_sender).finish();
}
