//! The HDR operations the rest of the application depends on.

use super::DisplayId;
use crate::error::Result;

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

    /// Number of HDR-capable displays on which HDR is currently active.
    fn hdr_active_count(&self) -> Result<usize>;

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

    fn hdr_active_count(&self) -> Result<usize> {
        Ok(self.active.into())
    }

    fn set_hdr(&mut self, enable: bool) -> Result<()> {
        self.active = enable;
        Ok(())
    }
}
