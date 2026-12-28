//! HDR control of the displays connected to this machine.

use super::display::on_or_off;
use super::display_config;
use super::{DisplayId, DisplayState, Displays, HdrControl, HdrError, WindowsVersion};
use std::time::Duration;
use tracing::{debug, info, trace, warn};

/// Time Windows needs to apply a switch before the new state can be read
const SWITCH_SETTLE_TIME: Duration = Duration::from_millis(100);

/// Controls HDR on the real displays
///
/// Clones start with the same displays, and enumerate them on their own from then on.
#[derive(Clone)]
pub struct HdrController {
    windows_version: WindowsVersion,
    /// Displays found by the last enumeration, without their mode: that may change at any time
    displays: Vec<DisplayState>,
}

impl HdrController {
    /// Create a controller and enumerate the displays.
    pub fn new() -> Result<Self, HdrError> {
        let windows_version = WindowsVersion::detect()
            .ok_or_else(|| HdrError::Refused("Windows did not report its version".into()))?;
        let mut controller = Self {
            windows_version,
            displays: Vec::new(),
        };
        controller.refresh()?;
        Ok(controller)
    }

    fn hdr_displays(&self) -> impl Iterator<Item = &DisplayState> {
        self.displays.iter().filter(|display| display.supports_hdr)
    }

    /// Read whether HDR is on for one display.
    fn is_hdr_enabled(&self, id: DisplayId) -> Result<bool, HdrError> {
        display_config::hdr_status(self.windows_version, id).map(|status| status.enabled)
    }

    /// Read whether a display is in HDR, for [`DisplayState::hdr_on`].
    fn read_mode(
        &self,
        &DisplayState {
            id, supports_hdr, ..
        }: &DisplayState,
    ) -> Option<bool> {
        if !supports_hdr {
            return Some(false);
        }
        self.is_hdr_enabled(id)
            .inspect_err(|e| debug!("Failed to read the HDR state of {id}: {e}"))
            .ok()
    }

    /// Whether a display supports HDR.
    ///
    /// If Windows does not tell, for example while a driver restarts, the last answer counts, so
    /// that a display which is in HDR does not seem to be gone.
    fn supports_hdr(&self, id: DisplayId) -> bool {
        display_config::hdr_status(self.windows_version, id).map_or_else(
            |e| {
                let supported = self.hdr_displays().any(|display| display.id == id);
                debug!("Assuming that HDR support of {id} is {supported}: {e}");
                supported
            },
            |status| status.supported,
        )
    }

    fn switch(&self, id: DisplayId, enable: bool) -> Result<(), HdrError> {
        display_config::set_hdr(self.windows_version, id, enable)?;
        std::thread::sleep(SWITCH_SETTLE_TIME);
        Ok(())
    }
}

impl Displays for HdrController {
    fn refresh(&mut self) -> Result<(), HdrError> {
        self.displays = display_config::active_displays()?
            .into_iter()
            .enumerate()
            .map(|(index, (id, resolution))| DisplayState {
                id,
                name: display_name(id, index),
                resolution,
                supports_hdr: self.supports_hdr(id),
                hdr_on: None,
            })
            .collect();

        trace!(
            "Found {} active display(s), {} of them HDR-capable",
            self.displays.len(),
            self.hdr_capable_count()
        );
        Ok(())
    }

    fn states(&self) -> Vec<DisplayState> {
        self.displays
            .iter()
            .map(|display| DisplayState {
                hdr_on: self.read_mode(display),
                ..display.clone()
            })
            .collect()
    }

    fn hdr_capable_count(&self) -> usize {
        self.hdr_displays().count()
    }
}

impl HdrControl for HdrController {
    fn set_hdr(&mut self, enable: bool) -> Result<(), HdrError> {
        let state = on_or_off(enable);
        // Try every display, even if one of them fails
        let results = self
            .hdr_displays()
            .map(|DisplayState { id, name, .. }| {
                self.switch(*id, enable)
                    .inspect(|()| info!("{name}: HDR switched {state}"))
                    .inspect_err(|e| warn!("{name}: failed to switch HDR {state} for {id}: {e}"))
            })
            .collect();
        overall_result(results)
    }
}

fn display_name(id: DisplayId, index: usize) -> String {
    display_config::target_name(id)
        .inspect_err(|e| debug!("Failed to read the name of {id}: {e}"))
        .unwrap_or_default()
        .or_stand_in(index)
}

/// Combine the results of switching each display, as described at [`HdrControl::set_hdr`].
fn overall_result(results: Vec<Result<(), HdrError>>) -> Result<(), HdrError> {
    if results.is_empty() {
        return Err(HdrError::NotSupported);
    }
    results.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::assert_matches;

    #[test]
    fn switching_fails_if_any_display_rejects_it() {
        let rejected = || HdrError::Refused("rejected".into());

        assert!(overall_result(vec![Ok(()), Ok(())]).is_ok());
        assert!(overall_result(vec![Ok(()), Err(rejected())]).is_err());
        assert!(overall_result(vec![Err(rejected()), Ok(())]).is_err());
    }

    #[test]
    fn switching_without_hdr_displays_is_not_supported() {
        assert_matches!(overall_result(Vec::new()), Err(HdrError::NotSupported));
    }

    /// Tests that use the real displays of the machine
    #[cfg(windows)]
    mod real_displays {
        use super::*;
        use parking_lot::Mutex;
        use std::mem::DropGuard;

        /// Held by every test here, because they share the displays. Nextest runs them in processes of
        /// their own, so .config/nextest.toml makes them take turns there.
        static DISPLAYS: Mutex<()> = Mutex::new(());

        #[test]
        fn unknown_display_is_an_error() {
            let _displays = DISPLAYS.lock();
            let mut controller = HdrController::new().expect("displays can be enumerated");
            let unknown = DisplayId {
                adapter_low: u32::MAX,
                adapter_high: -1,
                target: u32::MAX,
            };

            assert!(controller.is_hdr_enabled(unknown).is_err());
            assert!(!controller.supports_hdr(unknown));
            // A display that was HDR-capable a moment ago does not disappear
            controller.displays.push(DisplayState {
                id: unknown,
                name: String::new(),
                resolution: None,
                supports_hdr: true,
                hdr_on: None,
            });
            assert!(controller.supports_hdr(unknown));
            assert!(controller.switch(unknown, true).is_err());
        }

        #[test]
        fn every_display_has_a_name() {
            let _displays = DISPLAYS.lock();
            let controller = HdrController::new().expect("displays can be enumerated");
            let states = controller.states();
            eprintln!("{states:#?}");

            assert_eq!(states.len(), controller.displays.len());
            assert!(states.iter().all(|state| !state.name.is_empty()));
        }

        /// Does nothing on machines without an HDR display, such as CI runners.
        #[test]
        fn switched_state_can_be_read_back() {
            let _displays = DISPLAYS.lock();
            let controller = HdrController::new().expect("displays can be enumerated");
            let Some(display) = controller.hdr_displays().next().map(|display| display.id) else {
                eprintln!("No HDR-capable display, nothing to test");
                return;
            };
            let initial_states: Vec<_> = controller
                .hdr_displays()
                .map(|display| {
                    let enabled = controller
                        .is_hdr_enabled(display.id)
                        .expect("the state must be known before it is changed");
                    (display.id, enabled)
                })
                .collect();
            // Restores every display, even if the test panics
            let _restore = DropGuard::new(initial_states, |states| {
                for (id, enabled) in states {
                    if let Err(e) = controller.switch(id, enabled) {
                        eprintln!("Failed to restore HDR for {id}: {e}");
                    }
                }
            });
            let initial = controller.is_hdr_enabled(display).expect("readable state");

            for enable in [!initial, initial] {
                controller
                    .switch(display, enable)
                    .expect("HDR can be switched");
                std::thread::sleep(Duration::from_millis(200));
                let enabled = controller.is_hdr_enabled(display).expect("readable state");
                assert_eq!(enabled, enable);
            }
        }
    }
}
