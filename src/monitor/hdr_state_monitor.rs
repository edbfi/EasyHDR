//! Reports HDR and display changes that happen outside of this application.
//!
//! Windows announces them with `WM_DISPLAYCHANGE` and `WM_SETTINGCHANGE`, often before the
//! Display Configuration API reports the new state. The monitor therefore looks at once and then
//! every 500 ms for 5 seconds. It does so even after it found a change, because a display may
//! return, or its HDR mode be restored, a moment later.

#![cfg_attr(
    not(any(windows, test)),
    allow(dead_code, reason = "Only Windows announces display changes")
)]

#[cfg(windows)]
mod window;

use super::AppEvent;
use crate::hdr::{DisplayId, DisplayState, HdrControl};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

/// Number of rechecks after an announcement, 500 ms apart
const MAX_RECHECKS: u32 = 10;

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
    hdr: Box<dyn HdrControl>,
    event_sender: mpsc::SyncSender<AppEvent>,
    hdr_active: bool,
    /// HDR-capable displays found last. Comparing their number is not enough: Win+P can replace
    /// one display by another.
    hdr_displays: Vec<DisplayId>,
    /// All displays as the user last saw them
    display_states: Vec<DisplayState>,
    last_refresh: Option<Instant>,
    rechecks_left: u32,
}

/// Why the monitor looks at the displays
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trigger {
    DisplayChange,
    SettingChange,
    Recheck,
}

/// What to do with the timer that triggers rechecks
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecheckTimer {
    Restart,
    Stop,
    Keep,
}

impl HdrStateMonitor {
    /// Create a monitor that reports changes from the current state of the displays.
    pub fn new(hdr: Box<dyn HdrControl>, event_sender: mpsc::SyncSender<AppEvent>) -> Self {
        Self {
            hdr_active: hdr.hdr_activity().is_on().unwrap_or(false),
            display_states: hdr.display_states(),
            hdr_displays: hdr.hdr_displays(),
            hdr,
            event_sender,
            last_refresh: None,
            rechecks_left: 0,
        }
    }

    /// Start monitoring in a background thread.
    pub fn start(self) -> JoinHandle<()> {
        thread::spawn(move || {
            #[cfg(windows)]
            match window::run(self) {
                Ok(()) => info!("HDR state monitor stopped"),
                Err(e) => tracing::error!("HDR state monitor failed: {e}"),
            }
            #[cfg(not(windows))]
            {
                drop(self);
                info!("HDR state monitoring is only supported on Windows");
            }
        })
    }

    fn handle(&mut self, trigger: Trigger, now: Instant) -> RecheckTimer {
        // Refreshes the displays that the state check queries, so this comes first
        let mut reported = trigger != Trigger::SettingChange && self.check_displays(now);
        reported |= self.check_hdr_state();
        self.check_display_states(reported);

        if trigger != Trigger::Recheck {
            self.rechecks_left = MAX_RECHECKS;
            return RecheckTimer::Restart;
        }
        self.rechecks_left = self.rechecks_left.saturating_sub(1);
        if self.rechecks_left == 0 {
            RecheckTimer::Stop
        } else {
            RecheckTimer::Keep
        }
    }

    /// Report a change of the HDR-capable displays. Returns whether there was one.
    fn check_displays(&mut self, now: Instant) -> bool {
        if self
            .last_refresh
            .is_some_and(|last| now.saturating_duration_since(last) < REFRESH_DEBOUNCE)
        {
            return false;
        }
        if let Err(e) = self.hdr.refresh() {
            warn!("Failed to enumerate displays: {e}");
            return false;
        }
        self.last_refresh = Some(now);

        let hdr_displays = self.hdr.hdr_displays();
        if hdr_displays == self.hdr_displays {
            return false;
        }
        let hdr_capable_count = hdr_displays.len();
        self.hdr_displays = hdr_displays;
        self.send_event(HdrStateEvent::DisplayConfigurationChanged { hdr_capable_count });
        true
    }

    /// Report that HDR was switched on or off. Returns whether it was.
    ///
    /// A state that cannot be read counts as unchanged: a later recheck will see the real one.
    fn check_hdr_state(&mut self) -> bool {
        let Some(active) = self.hdr.hdr_activity().is_on() else {
            return false;
        };
        if active == self.hdr_active {
            return false;
        }
        self.hdr_active = active;
        self.send_event(if active {
            HdrStateEvent::Enabled
        } else {
            HdrStateEvent::Disabled
        });
        true
    }

    /// Report any other change that the user can see, unless this check already `reported` one:
    /// every event makes the receiver look at all displays.
    fn check_display_states(&mut self, reported: bool) {
        let display_states = self.hdr.display_states();
        if display_states != self.display_states {
            self.display_states = display_states;
            if !reported {
                self.send_event(HdrStateEvent::DisplaysChanged);
            }
        }
    }

    fn send_event(&self, event: HdrStateEvent) {
        debug!("Reporting {event:?}");
        if let Err(e) = self.event_sender.send(AppEvent::HdrState(event)) {
            warn!("Failed to send HDR state event: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hdr::fake::FakeHdr;

    fn monitor(hdr: &FakeHdr) -> (HdrStateMonitor, mpsc::Receiver<AppEvent>) {
        let (tx, rx) = mpsc::sync_channel(32);
        (HdrStateMonitor::new(Box::new(hdr.clone()), tx), rx)
    }

    fn received(events: &mpsc::Receiver<AppEvent>) -> Vec<HdrStateEvent> {
        let hdr_state = |event| match event {
            AppEvent::HdrState(event) => event,
            other => panic!("unexpected event: {other:?}"),
        };
        events.try_iter().map(hdr_state).collect()
    }

    fn displays(hdr_capable_count: usize) -> HdrStateEvent {
        HdrStateEvent::DisplayConfigurationChanged { hdr_capable_count }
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
            assert_eq!(monitor.handle(trigger, now), RecheckTimer::Restart);
            for _ in 1..MAX_RECHECKS {
                assert_eq!(monitor.handle(Trigger::Recheck, now), RecheckTimer::Keep);
            }
            assert_eq!(monitor.handle(Trigger::Recheck, now), RecheckTimer::Stop);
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
        assert_eq!(monitor.handle(Trigger::Recheck, now), RecheckTimer::Keep);
        hdr.edit(|display| display.active = false);
        assert_eq!(monitor.handle(Trigger::Recheck, now), RecheckTimer::Keep);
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
}
