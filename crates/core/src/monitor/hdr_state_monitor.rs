//! Reports HDR and display changes that happen outside of this application.
//!
//! Windows announces them with `WM_DISPLAYCHANGE` and `WM_SETTINGCHANGE`, often before the
//! Display Configuration API reports the new state. The monitor therefore looks at once and then
//! ten more times, 500 ms after the end of the last look. It does so even after it found a change,
//! because a display may return, or its HDR mode be restored, a moment later.

use crate::failure_log::FailureLog;
use crate::hdr::{DisplayId, DisplayState, Displays, HdrActivity};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};
use tracing::error;
use win32::Broadcast;

/// Number of rechecks after an announcement
const MAX_RECHECKS: u32 = 10;
const RECHECK_INTERVAL: Duration = Duration::from_millis(500);

/// Minimum time between enumerations of the displays, because display changes come in bursts
const REFRESH_DEBOUNCE: Duration = Duration::from_secs(1);

/// A change of the displays
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HdrStateEvent {
    /// HDR was enabled
    Enabled,
    /// HDR was disabled
    Disabled,
    /// HDR-capable displays were added, removed or replaced
    DisplayConfigurationChanged {
        /// Number of HDR-capable displays now available
        hdr_capable_count: usize,
    },
    /// Something else about the displays changed, for example the mode of one of several
    DisplaysChanged,
}

/// Watches the displays for changes
pub struct HdrStateMonitor {
    displays: Box<dyn Displays>,
    /// Receives every change
    on_event: Box<dyn Fn(HdrStateEvent) + Send>,
    hdr_active: bool,
    /// HDR-capable displays found last. Comparing their number is not enough: Win+P can replace
    /// one display by another.
    hdr_displays: Vec<DisplayId>,
    /// All displays as the user last saw them
    display_states: Vec<DisplayState>,
    last_refresh: Option<Instant>,
    refresh_log: FailureLog,
    rechecks_left: u32,
}

/// Why the monitor looks at the displays
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trigger {
    DisplayChange,
    SettingChange,
    Recheck,
}

impl HdrStateMonitor {
    /// Create a monitor that reports changes from the current state of the displays to `on_event`,
    /// which must not wait for anything.
    pub fn new(
        displays: Box<dyn Displays>,
        on_event: impl Fn(HdrStateEvent) + Send + 'static,
    ) -> Self {
        let display_states = displays.states();
        Self {
            displays,
            on_event: Box::new(on_event),
            hdr_active: is_on(&display_states).unwrap_or(false),
            hdr_displays: hdr_displays(&display_states),
            display_states,
            last_refresh: None,
            refresh_log: FailureLog::default(),
            rechecks_left: 0,
        }
    }

    /// Start monitoring in the background: one thread waits for the announcements of Windows, and
    /// another one looks at the displays, so that Windows never has to wait for them.
    pub fn start(self) {
        let (trigger_sender, triggers) = mpsc::channel();
        thread::spawn(move || self.run(&triggers));

        thread::spawn(move || {
            let result = win32::receive_broadcasts(
                "EasyHDR_HdrStateMonitor",
                "EasyHDR HDR State Monitor",
                pass_on(trigger_sender),
            );
            match result {
                Ok(()) => error!("HDR state monitor stopped"),
                Err(e) => error!("HDR state monitor failed: {e}"),
            }
        });
    }

    /// Look at the displays whenever something is announced, and several times after that, until
    /// nothing can be announced any more.
    fn run(mut self, announcements: &mpsc::Receiver<Trigger>) {
        let mut next_recheck: Option<Instant> = None;
        loop {
            let announcement = match next_recheck {
                None => announcements
                    .recv()
                    .map_err(|_| RecvTimeoutError::Disconnected),
                Some(at) => {
                    announcements.recv_timeout(at.saturating_duration_since(Instant::now()))
                }
            };
            let trigger = match announcement {
                Ok(trigger) => trigger,
                Err(RecvTimeoutError::Timeout) => Trigger::Recheck,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            // Counts from the end of a look, so that slow ones do not shorten the time in which
            // later changes are found
            next_recheck = self
                .handle(trigger, Instant::now())
                .then(|| Instant::now() + RECHECK_INTERVAL);
        }
    }

    /// Look at the displays, and report what has changed.
    ///
    /// Returns whether to look again after [`RECHECK_INTERVAL`].
    fn handle(&mut self, trigger: Trigger, now: Instant) -> bool {
        let is_refreshed = trigger != Trigger::SettingChange && self.refresh_displays(now);
        // Read before sending anything, so that a change the receiver misses is found by a recheck
        let display_states = self.displays.states();

        let displays_change = if is_refreshed {
            self.check_displays(&display_states)
        } else {
            None
        };
        let hdr_change = self.check_hdr_state(&display_states);
        let other_change = (displays_change.is_none()
            && hdr_change.is_none()
            && display_states != self.display_states)
            .then_some(HdrStateEvent::DisplaysChanged);
        self.display_states = display_states;

        [displays_change, hdr_change, other_change]
            .into_iter()
            .flatten()
            .for_each(&self.on_event);

        self.rechecks_left = if trigger == Trigger::Recheck {
            self.rechecks_left.saturating_sub(1)
        } else {
            MAX_RECHECKS
        };
        self.rechecks_left > 0
    }

    /// Enumerate the displays again, unless that was done a moment ago. Returns whether it was
    /// done now.
    fn refresh_displays(&mut self, now: Instant) -> bool {
        if self
            .last_refresh
            .is_some_and(|last| now.saturating_duration_since(last) < REFRESH_DEBOUNCE)
        {
            return false;
        }
        let result = self.displays.refresh();
        self.refresh_log.record(
            &result,
            "Failed to enumerate displays",
            "The displays can be enumerated again",
        );
        if result.is_err() {
            return false;
        }
        self.last_refresh = Some(now);
        true
    }

    /// Look for a change of the HDR-capable displays.
    fn check_displays(&mut self, states: &[DisplayState]) -> Option<HdrStateEvent> {
        let hdr_displays = hdr_displays(states);
        if hdr_displays == self.hdr_displays {
            return None;
        }
        let hdr_capable_count = hdr_displays.len();
        self.hdr_displays = hdr_displays;
        Some(HdrStateEvent::DisplayConfigurationChanged { hdr_capable_count })
    }

    /// Look whether HDR was switched on or off.
    ///
    /// A state that cannot be read counts as unchanged: a later recheck will see the real one.
    fn check_hdr_state(&mut self, states: &[DisplayState]) -> Option<HdrStateEvent> {
        let active = is_on(states)?;
        if active == self.hdr_active {
            return None;
        }
        self.hdr_active = active;
        Some(if active {
            HdrStateEvent::Enabled
        } else {
            HdrStateEvent::Disabled
        })
    }
}

/// Tell the monitor what Windows has announced.
fn pass_on(triggers: mpsc::Sender<Trigger>) -> impl Fn(Broadcast) {
    move |broadcast| {
        let trigger = match broadcast {
            Broadcast::DisplayChange => Trigger::DisplayChange,
            Broadcast::SettingChange => Trigger::SettingChange,
        };
        // Without the monitor, nobody is interested any more
        let _ = triggers.send(trigger);
    }
}

fn is_on(states: &[DisplayState]) -> Option<bool> {
    HdrActivity::of(states).is_on()
}

fn hdr_displays(states: &[DisplayState]) -> Vec<DisplayId> {
    let hdr_displays = states.iter().filter(|display| display.supports_hdr);
    hdr_displays.map(|display| display.id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hdr::HdrError;
    use crate::hdr::fake::FakeHdr;

    fn monitor(hdr: &FakeHdr) -> (HdrStateMonitor, mpsc::Receiver<HdrStateEvent>) {
        let (tx, rx) = mpsc::channel();
        let on_event = move |event| tx.send(event).expect("the test waits for events");
        (HdrStateMonitor::new(Box::new(hdr.clone()), on_event), rx)
    }

    fn received(events: &mpsc::Receiver<HdrStateEvent>) -> Vec<HdrStateEvent> {
        events.try_iter().collect()
    }

    fn displays(hdr_capable_count: usize) -> HdrStateEvent {
        HdrStateEvent::DisplayConfigurationChanged { hdr_capable_count }
    }

    /// Only a change of the displays makes the monitor enumerate them again.
    #[test]
    fn announcements_keep_their_meaning() {
        let (sender, triggers) = mpsc::channel();
        let pass_on = pass_on(sender);
        pass_on(Broadcast::DisplayChange);
        pass_on(Broadcast::SettingChange);
        let expected = [Trigger::DisplayChange, Trigger::SettingChange];
        assert_eq!(triggers.try_iter().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn hdr_changes_are_reported_once() {
        let hdr = FakeHdr::default();
        let (mut monitor, events) = monitor(&hdr);
        let now = Instant::now();

        for (active, event) in [
            (true, HdrStateEvent::Enabled),
            (false, HdrStateEvent::Disabled),
        ] {
            hdr.0.lock()[0].active = active;
            monitor.handle(Trigger::SettingChange, now);
            assert_eq!(received(&events), [event]);
            monitor.handle(Trigger::SettingChange, now);
            assert_eq!(received(&events), []);
        }
    }

    /// The last recheck used to lock its counter twice, which hung the monitor for good.
    #[test]
    fn monitor_survives_the_last_recheck() {
        let hdr = FakeHdr::default();
        let (mut monitor, events) = monitor(&hdr);
        let now = Instant::now();

        for trigger in [Trigger::DisplayChange, Trigger::SettingChange] {
            assert!(monitor.handle(trigger, now));
            for _ in 1..MAX_RECHECKS {
                assert!(monitor.handle(Trigger::Recheck, now));
            }
            assert!(!monitor.handle(Trigger::Recheck, now));
        }

        hdr.edit(|display| display.active = true);
        monitor.handle(Trigger::DisplayChange, now);
        assert_eq!(received(&events), [HdrStateEvent::Enabled]);
    }

    /// Stopping at the first change missed displays whose HDR mode was restored later.
    #[test]
    fn rechecks_continue_after_a_change() {
        let hdr = FakeHdr::default();
        let (mut monitor, events) = monitor(&hdr);
        let now = Instant::now();

        monitor.handle(Trigger::DisplayChange, now);
        hdr.edit(|display| display.active = true);
        assert!(monitor.handle(Trigger::Recheck, now));
        hdr.edit(|display| display.active = false);
        assert!(monitor.handle(Trigger::Recheck, now));
        assert_eq!(
            received(&events),
            [HdrStateEvent::Enabled, HdrStateEvent::Disabled]
        );
    }

    #[test]
    fn display_returning_during_the_debounce_is_found_by_a_recheck() {
        let hdr = FakeHdr::default();
        let (mut monitor, events) = monitor(&hdr);
        let now = Instant::now();

        hdr.0.lock()[0].disconnected = true;
        monitor.handle(Trigger::DisplayChange, now);
        assert_eq!(received(&events), [displays(1)]);

        hdr.0.lock()[0].disconnected = false;
        monitor.handle(Trigger::DisplayChange, now);
        // The fake shows its displays without a refresh
        assert_eq!(received(&events), [HdrStateEvent::DisplaysChanged]);
        monitor.handle(Trigger::Recheck, now + REFRESH_DEBOUNCE);
        assert_eq!(received(&events), [displays(2)]);
    }

    #[test]
    fn replaced_display_is_a_change() {
        let hdr = FakeHdr::default();
        hdr.0.lock()[1].disconnected = true;
        let (mut monitor, events) = monitor(&hdr);

        hdr.edit(|display| display.disconnected = !display.disconnected);
        monitor.handle(Trigger::DisplayChange, Instant::now());
        assert_eq!(received(&events), [displays(1)]);
    }

    /// Displays cannot be read for a moment while a driver restarts.
    #[test]
    fn unreadable_state_does_not_count_as_switched_off() {
        let hdr = FakeHdr::default();
        hdr.edit(|display| display.active = true);
        let (mut monitor, events) = monitor(&hdr);

        hdr.edit(|display| display.unreadable = true);
        monitor.handle(Trigger::DisplayChange, Instant::now());
        assert_eq!(received(&events), [HdrStateEvent::DisplaysChanged]);
    }

    #[test]
    fn change_of_one_of_several_displays_is_reported_once() {
        let hdr = FakeHdr::default();
        hdr.edit(|display| display.active = true);
        let (mut monitor, events) = monitor(&hdr);

        hdr.0.lock()[0].active = false;
        for expected in [&[HdrStateEvent::DisplaysChanged][..], &[]] {
            monitor.handle(Trigger::SettingChange, Instant::now());
            assert_eq!(received(&events), expected);
        }
    }

    /// HDR is on as soon as one display is in HDR, whatever the others say.
    #[test]
    fn readable_displays_count_while_another_one_does_not_answer() {
        let hdr = FakeHdr::default();
        let (mut monitor, events) = monitor(&hdr);
        hdr.0.lock()[0].unreadable = true;
        hdr.0.lock()[1].active = true;

        monitor.handle(Trigger::SettingChange, Instant::now());
        assert_eq!(received(&events), [HdrStateEvent::Enabled]);
    }

    /// No displays, but finding that out takes a while. Reports when each look started and ended.
    struct SlowDisplays(mpsc::Sender<(Instant, Instant)>);

    impl Displays for SlowDisplays {
        fn refresh(&mut self) -> Result<(), HdrError> {
            Ok(())
        }

        fn states(&self) -> Vec<DisplayState> {
            let start = Instant::now();
            thread::sleep(RECHECK_INTERVAL / 2);
            // The test ends before the monitor does
            let _ = self.0.send((start, Instant::now()));
            Vec::new()
        }
    }

    #[test]
    fn slow_looks_do_not_shorten_the_time_between_rechecks() {
        let (look_sender, looks) = mpsc::channel();
        let monitor = HdrStateMonitor::new(Box::new(SlowDisplays(look_sender)), drop);
        let next_look = || looks.recv_timeout(10 * RECHECK_INTERVAL).expect("a look");
        next_look();
        let (announce, announcements) = mpsc::channel();
        thread::spawn(move || monitor.run(&announcements));

        announce.send(Trigger::DisplayChange).expect("it waits");
        let [(_, first_end), (second_start, second_end), (third_start, _)] =
            [(); 3].map(|()| next_look());
        assert!(second_start - first_end >= RECHECK_INTERVAL);
        assert!(third_start - second_end >= RECHECK_INTERVAL);
    }

    #[test]
    fn changes_after_an_announcement_are_found_without_another_one() {
        let hdr = FakeHdr::default();
        let (monitor, events) = monitor(&hdr);
        let (announce, announcements) = mpsc::channel();
        let monitoring = thread::spawn(move || monitor.run(&announcements));
        let timeout = 10 * RECHECK_INTERVAL;

        hdr.edit(|display| display.active = true);
        announce.send(Trigger::SettingChange).expect("it waits");
        assert_eq!(events.recv_timeout(timeout), Ok(HdrStateEvent::Enabled));
        hdr.edit(|display| display.active = false);
        assert_eq!(events.recv_timeout(timeout), Ok(HdrStateEvent::Disabled));

        // The window is gone
        drop(announce);
        monitoring.join().expect("the monitor ends");
    }
}
