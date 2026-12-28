//! Brings the displays into the wanted HDR state, now or later.

use crate::error::{EasyHdrError, Result};
use crate::hdr::{DisplayState, HdrActivity, HdrControl};
use crate::utils::FailureLog;
use std::time::{Duration, Instant};
use tracing::{debug, error, info, warn};

/// Time between the last app stopping and HDR being switched off, so that an app that restarts
/// quickly does not make the displays flicker.
pub(super) const DISABLE_DEBOUNCE: Duration = Duration::from_millis(500);

/// How often to retry a switch that Windows or the driver rejected, and how long to wait between
/// attempts.
const SWITCH_RETRIES: u8 = 5;
pub(super) const RETRY_DELAY: Duration = Duration::from_secs(2);

/// Switches HDR and remembers what is still to be done
pub(super) struct HdrSwitch {
    hdr: Box<dyn HdrControl>,
    /// Last known state
    is_on: bool,
    pending: Option<PendingSwitch>,
    /// Number of displays `EasyHDR` switched to HDR and has not switched back yet
    enabled_displays: usize,
    refresh_log: FailureLog,
}

/// A switch that is due later
struct PendingSwitch {
    enable: bool,
    at: Instant,
    step: Step,
}

/// What to do when a pending switch is due
#[derive(Clone, Copy)]
enum Step {
    /// Switch: the debounce window is over, or it is time for a retry
    Switch { retries_left: u8 },
    /// Look for displays, and hold the switch back until more HDR-capable ones than
    /// `connected` are there
    AwaitDisplays { connected: usize },
}

impl HdrSwitch {
    pub fn new(hdr: Box<dyn HdrControl>) -> Self {
        let is_on = hdr.hdr_activity().is_on().unwrap_or(false);
        debug!("HDR is initially {}", on_or_off(is_on));
        Self {
            hdr,
            is_on,
            pending: None,
            enabled_displays: 0,
            refresh_log: FailureLog::default(),
        }
    }

    /// Whether HDR is on, as far as known.
    pub fn is_on(&self) -> bool {
        self.is_on
    }

    /// Whether the last enumeration found any HDR-capable display.
    pub fn has_displays(&self) -> bool {
        self.hdr.hdr_capable_count() > 0
    }

    /// The displays found by the last enumeration, and their current mode.
    pub fn displays(&self) -> Vec<DisplayState> {
        self.hdr.display_states()
    }

    /// Take note of a state reported by the monitor.
    pub fn record_state(&mut self, is_on: bool) {
        // Also reported for our own switches, which already updated the state
        if self.is_on != is_on {
            info!(
                "HDR is now {}, but not because of EasyHDR",
                on_or_off(is_on)
            );
            self.is_on = is_on;
        }
    }

    /// Switch HDR on now.
    pub fn enable(&mut self) {
        if self.pending.as_ref().is_some_and(|pending| !pending.enable) {
            info!("HDR no longer has to be switched off");
        }
        self.switch(true, SWITCH_RETRIES);
    }

    /// Switch HDR off after the debounce time.
    ///
    /// An application starting in the meantime cancels that.
    pub fn disable(&mut self, now: Instant) {
        self.disable_at(now + DISABLE_DEBOUNCE);
    }

    /// Switch HDR off when [`Self::run_pending`] is called at `at` or later.
    pub fn disable_at(&mut self, at: Instant) {
        self.pending = Some(PendingSwitch {
            enable: false,
            at,
            step: Step::Switch {
                retries_left: SWITCH_RETRIES,
            },
        });
    }

    /// When [`Self::run_pending`] has something to do.
    pub fn pending_at(&self) -> Option<Instant> {
        self.pending.as_ref().map(|pending| pending.at)
    }

    /// Perform a delayed switch once its time has come, if it leads to the `wanted` state.
    ///
    /// Returns whether it was attempted.
    pub fn run_pending(&mut self, now: Instant, wanted: bool) -> bool {
        let Some(pending) = self.pending.take_if(|pending| now >= pending.at) else {
            return false;
        };
        if pending.enable != wanted {
            return false;
        }
        match pending.step {
            Step::Switch { retries_left } => {
                self.switch(pending.enable, retries_left);
                true
            }
            Step::AwaitDisplays { connected } => {
                let step = if self.has_more_displays_than(connected) {
                    // Windows may still be restoring the HDR mode of the display
                    Step::Switch {
                        retries_left: SWITCH_RETRIES,
                    }
                } else {
                    pending.step
                };
                self.pending = Some(PendingSwitch {
                    at: now + RETRY_DELAY,
                    step,
                    ..pending
                });
                false
            }
        }
    }

    /// Switch HDR off now if that is still to come, because there will be no later.
    pub fn finish(&mut self) {
        let Some(pending) = self.pending.take_if(|pending| !pending.enable) else {
            return;
        };
        if let Step::AwaitDisplays { connected } = pending.step
            && !self.has_more_displays_than(connected)
        {
            info!("HDR stays on for the disconnected display(s), because EasyHDR exits");
            return;
        }
        self.switch(false, 0);
    }

    /// Look whether more HDR-capable displays than `connected` are there now.
    fn has_more_displays_than(&mut self, connected: usize) -> bool {
        self.refresh_displays();
        self.hdr.hdr_capable_count() > connected
    }

    /// Bring HDR into the wanted state on every display, scheduling a retry if that fails.
    ///
    /// Reads the real state first: the state monitor may have missed a change, and display IDs
    /// change when a driver restarts or a display is reconnected.
    fn switch(&mut self, enable: bool, retries_left: u8) {
        self.pending = None;
        self.refresh_displays();

        match self.reach_state(enable) {
            Ok(()) => {
                self.is_on = enable;
                if !enable {
                    self.await_missing_displays();
                }
            }
            Err(e @ EasyHdrError::HdrNotSupported) => {
                warn!(
                    "Waiting for a display to switch HDR {}: {e}",
                    on_or_off(enable)
                );
                self.schedule(enable, Step::AwaitDisplays { connected: 0 });
            }
            Err(e) => {
                // Some displays may have been switched
                self.is_on = self.hdr.hdr_activity().is_on().unwrap_or(self.is_on);
                if let Some(retries_left) = retries_left.checked_sub(1) {
                    warn!(
                        "Failed to switch HDR {}, trying again in {RETRY_DELAY:?}: {e}",
                        on_or_off(enable)
                    );
                    self.schedule(enable, Step::Switch { retries_left });
                } else {
                    error!("Failed to switch HDR {}, giving up: {e}", on_or_off(enable));
                }
            }
        }
    }

    /// Switch HDR unless every display is in the wanted state already.
    fn reach_state(&mut self, enable: bool) -> Result<()> {
        let capable = self.hdr.hdr_capable_count();
        if enable && capable == 0 {
            return Err(EasyHdrError::HdrNotSupported);
        }
        let wanted = if enable { capable } else { 0 };
        let reached = HdrActivity {
            active: wanted,
            unreadable: 0,
        };
        if self.hdr.hdr_activity() == reached {
            info!(
                "HDR is already {} for every connected display",
                on_or_off(enable)
            );
            return Ok(());
        }

        info!("Switching HDR {}", on_or_off(enable));
        if enable {
            // Displays missing since an earlier session still have to be switched off
            self.enabled_displays = self.enabled_displays.max(capable);
        }
        self.hdr.set_hdr(enable)
    }

    /// Windows remembers the HDR mode of a disconnected display. If one that `EasyHDR` switched
    /// on is missing when HDR is switched off, switch it off once it returns.
    fn await_missing_displays(&mut self) {
        let connected = self.hdr.hdr_capable_count();
        if connected < self.enabled_displays {
            let missing = self.enabled_displays - connected;
            info!("HDR is still on for {missing} disconnected display(s)");
            self.schedule(false, Step::AwaitDisplays { connected });
        } else {
            self.enabled_displays = 0;
        }
    }

    fn schedule(&mut self, enable: bool, step: Step) {
        self.pending = Some(PendingSwitch {
            enable,
            at: Instant::now() + RETRY_DELAY,
            step,
        });
    }

    /// Re-enumerate the displays, keeping the last known ones if that fails.
    pub fn refresh_displays(&mut self) {
        self.refresh_log.record(
            &self.hdr.refresh(),
            "Failed to refresh displays, using the last known ones",
            "The displays can be refreshed again",
        );
    }
}

fn on_or_off(is_on: bool) -> &'static str {
    if is_on { "on" } else { "off" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hdr::fake::FakeHdr;

    #[test]
    fn rejected_switch_is_given_up_eventually() {
        let hdr = FakeHdr::default();
        hdr.edit(|display| display.failing = true);
        let mut switch = HdrSwitch::new(Box::new(hdr.clone()));
        switch.enable();

        for _ in 0..SWITCH_RETRIES {
            assert!(switch.run_pending(Instant::now() + RETRY_DELAY, true));
        }
        hdr.edit(|display| display.failing = false);
        assert!(!switch.run_pending(Instant::now() + RETRY_DELAY, true));
        assert_eq!(hdr.active(), [false; 2]);
    }

    #[test]
    fn switch_is_retried_while_the_displays_do_not_answer() {
        let hdr = FakeHdr::default();
        hdr.edit(|display| display.unreadable = true);
        let mut switch = HdrSwitch::new(Box::new(hdr.clone()));
        switch.enable();
        assert!(!switch.is_on());

        hdr.edit(|display| display.unreadable = false);
        assert!(!switch.run_pending(Instant::now(), true), "too early");
        assert!(switch.run_pending(Instant::now() + RETRY_DELAY, true));
        assert!(switch.is_on());
    }

    #[test]
    fn an_unreadable_display_does_not_keep_the_others_from_switching() {
        let hdr = FakeHdr::default();
        hdr.0.lock()[0].unreadable = true;
        let mut switch = HdrSwitch::new(Box::new(hdr.clone()));

        switch.enable();
        assert_eq!(hdr.active(), [false, true]);
        assert!(switch.is_on());
        switch.disable(Instant::now());
        switch.run_pending(Instant::now() + DISABLE_DEBOUNCE, false);
        assert_eq!(hdr.active(), [false, false]);
    }
}
