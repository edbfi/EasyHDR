//! Displays for tests of the code that depends on `HdrControl`.

use super::{DisplayId, DisplayState, HdrActivity, HdrControl};
use crate::error::{EasyHdrError, Result, StringError};
use parking_lot::Mutex;
use std::sync::Arc;

/// A display whose state can be changed and whose requests can fail
#[derive(Clone, Copy, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Every combination is possible"
)]
pub struct FakeDisplay {
    pub active: bool,
    /// Reject switches
    pub failing: bool,
    /// Fail to report the state and to switch, like a display whose driver does not answer
    pub unreadable: bool,
    pub disconnected: bool,
}

/// Two HDR-capable displays, shared between the test and the code under test
#[derive(Clone, Default)]
pub struct FakeHdr(pub Arc<Mutex<[FakeDisplay; 2]>>);

impl FakeHdr {
    pub fn edit(&self, edit: impl FnMut(&mut FakeDisplay)) {
        self.0.lock().iter_mut().for_each(edit);
    }

    /// Active state per display, including disconnected ones
    pub fn active(&self) -> [bool; 2] {
        self.0.lock().map(|display| display.active)
    }
}

impl HdrControl for FakeHdr {
    fn refresh(&mut self) -> Result<()> {
        Ok(())
    }

    fn hdr_displays(&self) -> Vec<DisplayId> {
        (0..)
            .zip(self.0.lock().iter())
            .filter(|(_, display)| !display.disconnected)
            .map(|(target, _)| DisplayId {
                adapter_low: 0,
                adapter_high: 0,
                target,
            })
            .collect()
    }

    fn display_states(&self) -> Vec<DisplayState> {
        (1..)
            .zip(self.0.lock().iter())
            .filter(|(_, display)| !display.disconnected)
            .map(|(number, display)| DisplayState {
                name: format!("Display {number}"),
                resolution: None,
                supports_hdr: true,
                hdr_on: (!display.unreadable).then_some(display.active),
            })
            .collect()
    }

    fn hdr_activity(&self) -> HdrActivity {
        let mut activity = HdrActivity::default();
        for display in self.0.lock().iter().filter(|d| !d.disconnected) {
            if display.unreadable {
                activity.unreadable += 1;
            } else {
                activity.active += usize::from(display.active);
            }
        }
        activity
    }

    fn set_hdr(&mut self, enable: bool) -> Result<()> {
        let mut result = Ok(());
        for display in self.0.lock().iter_mut().filter(|d| !d.disconnected) {
            if display.failing || display.unreadable {
                result = Err(rejected());
            } else {
                display.active = enable;
            }
        }
        result
    }
}

fn rejected() -> EasyHdrError {
    EasyHdrError::HdrControlFailed(StringError::new("rejected"))
}
