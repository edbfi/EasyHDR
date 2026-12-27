//! The HDR operations the rest of the application depends on.

use super::{DisplayId, DisplayState};
use crate::error::Result;

/// The HDR-capable displays by their current mode; the remaining ones are in SDR
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HdrActivity {
    /// Number of displays in HDR
    pub active: usize,
    /// Number of displays that do not tell their mode, for example while a driver restarts
    pub unreadable: usize,
}

impl HdrActivity {
    /// Whether HDR is on for any display, or `None` if that cannot be told.
    pub fn is_on(self) -> Option<bool> {
        match self {
            Self { active: 1.., .. } => Some(true),
            Self { unreadable: 0, .. } => Some(false),
            _ => None,
        }
    }
}

/// Reads and switches the HDR mode of the connected displays.
///
/// Keeping these operations behind a trait lets the application logic be tested without switching
/// the HDR mode of the machine running the tests.
pub trait HdrControl: Send {
    /// Re-enumerate the displays.
    fn refresh(&mut self) -> Result<()>;

    /// HDR-capable displays found by the last enumeration.
    fn hdr_displays(&self) -> Vec<DisplayId>;

    /// Number of HDR-capable displays found by the last enumeration.
    fn hdr_capable_count(&self) -> usize {
        self.hdr_displays().len()
    }

    /// Every display found by the last enumeration, with or without HDR, and its current mode.
    fn display_states(&self) -> Vec<DisplayState>;

    /// Read on how many of the HDR-capable displays HDR is currently active.
    fn hdr_activity(&self) -> HdrActivity;

    /// Switch HDR on every HDR-capable display found by the last `refresh`.
    ///
    /// Fails if there is none or if any of them rejected the change.
    fn set_hdr(&mut self, enable: bool) -> Result<()>;
}

/// `HdrControl` with an imaginary display: every switch succeeds and touches no hardware.
///
/// **For test use only.**
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct NullHdrControl {
    active: bool,
}

impl HdrControl for NullHdrControl {
    fn refresh(&mut self) -> Result<()> {
        Ok(())
    }

    fn hdr_displays(&self) -> Vec<DisplayId> {
        vec![DisplayId {
            adapter_low: 0,
            adapter_high: 0,
            target: 0,
        }]
    }

    fn display_states(&self) -> Vec<DisplayState> {
        vec![DisplayState {
            name: "Display 1".to_string(),
            resolution: None,
            supports_hdr: true,
            hdr_on: Some(self.active),
        }]
    }

    fn hdr_activity(&self) -> HdrActivity {
        HdrActivity {
            active: self.active.into(),
            unreadable: 0,
        }
    }

    fn set_hdr(&mut self, enable: bool) -> Result<()> {
        self.active = enable;
        Ok(())
    }
}
