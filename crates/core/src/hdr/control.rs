//! What the rest of the application can do with the displays.
//!
//! Keeping these operations behind traits lets the application logic be tested without switching
//! the HDR mode of the machine running the tests.

use super::{DisplayState, HdrActivity, HdrError};

/// Reads the connected displays.
pub trait Displays: Send {
    /// Re-enumerate the displays. If that fails, the last known ones remain.
    fn refresh(&mut self) -> Result<(), HdrError>;

    /// Every display found by the last enumeration, with or without HDR, and its current mode.
    fn states(&self) -> Vec<DisplayState>;

    /// Number of HDR-capable displays found by the last enumeration.
    ///
    /// Real displays need not be asked for their mode for that, unlike for [`Self::states`].
    fn hdr_capable_count(&self) -> usize {
        HdrActivity::of(&self.states()).capable
    }
}

/// Switches the HDR mode of the connected displays.
pub trait HdrControl: Displays {
    /// Switch HDR on every HDR-capable display found by the last [`Displays::refresh`].
    ///
    /// Fails if there is none or if any of them rejected the change.
    fn set_hdr(&mut self, enable: bool) -> Result<(), HdrError>;
}
