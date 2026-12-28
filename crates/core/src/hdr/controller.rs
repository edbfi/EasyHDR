//! HDR control of the displays connected to this machine.

use super::display_config;
use super::{DisplayState, HdrActivity, HdrControl, Resolution, WindowsVersion};
use crate::error::{EasyHdrError, Result};
use std::fmt;
use std::time::Duration;
use tracing::{debug, info, trace, warn};

/// Time Windows needs to apply a switch before the new state can be read
const SWITCH_SETTLE_TIME: Duration = Duration::from_millis(100);

/// Identifies a display to Windows.
///
/// Only valid until the displays change: a restarted driver or a reconnected display gets new IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayId {
    /// Low part of the adapter LUID
    pub adapter_low: u32,
    /// High part of the adapter LUID
    pub adapter_high: i32,
    /// Target ID on that adapter
    pub target: u32,
}

impl fmt::Display for DisplayId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "display (adapter={:#x}:{:#x}, target={})",
            self.adapter_low, self.adapter_high, self.target
        )
    }
}

/// An active display
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayTarget {
    /// Identifies the display to Windows
    pub id: DisplayId,
    /// Name of the model, or what stands in for it
    pub name: String,
    /// `None` if Windows does not tell
    pub resolution: Option<Resolution>,
    /// Whether the display supports HDR
    pub supports_hdr: bool,
}

/// Controls HDR on the real displays
pub struct HdrController {
    windows_version: WindowsVersion,
    /// Displays found by the last enumeration
    displays: Vec<DisplayTarget>,
}

impl HdrController {
    /// Create a controller and enumerate the displays.
    pub fn new() -> Result<Self> {
        let mut controller = Self {
            windows_version: WindowsVersion::detect()?,
            displays: Vec::new(),
        };
        controller.refresh()?;
        Ok(controller)
    }

    /// Displays found by the last enumeration.
    pub fn displays(&self) -> &[DisplayTarget] {
        &self.displays
    }

    /// Read whether HDR is on for one display.
    pub fn is_hdr_enabled(&self, id: DisplayId) -> Result<bool> {
        display_config::hdr_status(self.windows_version, id).map(|status| status.enabled)
    }

    /// Whether a display supports HDR.
    ///
    /// If Windows does not tell, for example while a driver restarts, the last answer counts, so
    /// that a display which is in HDR does not seem to be gone.
    fn supports_hdr(&self, id: DisplayId) -> bool {
        display_config::hdr_status(self.windows_version, id).map_or_else(
            |e| {
                let known = self.displays.iter().find(|display| display.id == id);
                let supported = known.is_some_and(|display| display.supports_hdr);
                debug!("Assuming that HDR support of {id} is {supported}: {e}");
                supported
            },
            |status| status.supported,
        )
    }

    fn switch(&self, id: DisplayId, enable: bool) -> Result<()> {
        display_config::set_hdr(self.windows_version, id, enable)?;
        std::thread::sleep(SWITCH_SETTLE_TIME);
        Ok(())
    }
}

impl HdrControl for HdrController {
    fn refresh(&mut self) -> Result<()> {
        self.displays = display_config::active_displays()?
            .into_iter()
            .enumerate()
            .map(|(index, (id, resolution))| DisplayTarget {
                id,
                name: display_name(id, index),
                resolution,
                supports_hdr: self.supports_hdr(id),
            })
            .collect();

        trace!(
            "Found {} active display(s), {} of them HDR-capable",
            self.displays.len(),
            self.hdr_capable_count()
        );
        Ok(())
    }

    fn hdr_displays(&self) -> Vec<DisplayId> {
        self.displays
            .iter()
            .filter(|display| display.supports_hdr)
            .map(|display| display.id)
            .collect()
    }

    fn display_states(&self) -> Vec<DisplayState> {
        self.displays
            .iter()
            .map(|display| DisplayState {
                name: display.name.clone(),
                resolution: display.resolution,
                supports_hdr: display.supports_hdr,
                hdr_on: if display.supports_hdr {
                    self.is_hdr_enabled(display.id).ok()
                } else {
                    Some(false)
                },
            })
            .collect()
    }

    fn hdr_activity(&self) -> HdrActivity {
        let mut activity = HdrActivity::default();
        for id in self.hdr_displays() {
            match self.is_hdr_enabled(id) {
                Ok(enabled) => activity.active += usize::from(enabled),
                Err(e) => {
                    debug!("Failed to read the HDR state of {id}: {e}");
                    activity.unreadable += 1;
                }
            }
        }
        activity
    }

    fn set_hdr(&mut self, enable: bool) -> Result<()> {
        let state = if enable { "on" } else { "off" };
        // Try every display, even if one of them fails
        let results = self
            .displays
            .iter()
            .filter(|display| display.supports_hdr)
            .map(|DisplayTarget { id, name, .. }| {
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
fn overall_result(results: Vec<Result<()>>) -> Result<()> {
    if results.is_empty() {
        return Err(EasyHdrError::HdrNotSupported);
    }
    results.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::assert_matches;

    #[test]
    fn switching_fails_if_any_display_rejects_it() {
        let rejected = || EasyHdrError::HdrControl("rejected".into());

        assert!(overall_result(vec![Ok(()), Ok(())]).is_ok());
        assert!(overall_result(vec![Ok(()), Err(rejected())]).is_err());
        assert!(overall_result(vec![Err(rejected()), Ok(())]).is_err());
    }

    #[test]
    fn switching_without_hdr_displays_is_not_supported() {
        assert_matches!(
            overall_result(Vec::new()),
            Err(EasyHdrError::HdrNotSupported)
        );
    }

    /// Tests that use the real displays of the machine
    #[cfg(windows)]
    mod real_displays {
        use super::*;
        use parking_lot::Mutex;

        /// Held by every test here, because they share the displays. Nextest runs them in processes of
        /// their own, so .config/nextest.toml makes them take turns there.
        static DISPLAYS: Mutex<()> = Mutex::new(());

        /// Restores the HDR state of every display, even if the test panics.
        struct RestoreHdr<'a> {
            controller: &'a HdrController,
            initial: Vec<(DisplayId, bool)>,
        }

        impl<'a> RestoreHdr<'a> {
            fn new(controller: &'a HdrController) -> Self {
                let initial = controller
                    .hdr_displays()
                    .into_iter()
                    .map(|display| {
                        let enabled = controller
                            .is_hdr_enabled(display)
                            .expect("the state must be known before it is changed");
                        (display, enabled)
                    })
                    .collect();
                Self {
                    controller,
                    initial,
                }
            }
        }

        impl Drop for RestoreHdr<'_> {
            fn drop(&mut self) {
                for &(id, enabled) in &self.initial {
                    if let Err(e) = self.controller.switch(id, enabled) {
                        eprintln!("Failed to restore HDR for {id}: {e}");
                    }
                }
            }
        }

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
            controller.displays.push(DisplayTarget {
                id: unknown,
                name: String::new(),
                resolution: None,
                supports_hdr: true,
            });
            assert!(controller.supports_hdr(unknown));
            assert!(controller.switch(unknown, true).is_err());
        }

        #[test]
        fn every_display_has_a_name() {
            let _displays = DISPLAYS.lock();
            let controller = HdrController::new().expect("displays can be enumerated");
            let states = controller.display_states();
            eprintln!("{states:#?}");

            assert_eq!(states.len(), controller.displays().len());
            assert!(states.iter().all(|state| !state.name.is_empty()));
        }

        /// Does nothing on machines without an HDR display, such as CI runners.
        #[test]
        fn switched_state_can_be_read_back() {
            let _displays = DISPLAYS.lock();
            let controller = HdrController::new().expect("displays can be enumerated");
            let Some(display) = controller.hdr_displays().first().copied() else {
                eprintln!("No HDR-capable display, nothing to test");
                return;
            };
            let restore = RestoreHdr::new(&controller);
            let initial = controller.is_hdr_enabled(display).expect("readable state");

            for enable in [!initial, initial] {
                controller
                    .switch(display, enable)
                    .expect("HDR can be switched");
                std::thread::sleep(Duration::from_millis(200));
                let enabled = controller.is_hdr_enabled(display).expect("readable state");
                assert_eq!(enabled, enable);
            }
            drop(restore);
        }
    }
}
