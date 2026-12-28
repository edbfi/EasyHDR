//! What is known about a display: its identity, its name, its shape and its mode.

use std::fmt;

/// Identifies a display to Windows.
///
/// Only valid until the displays change: a restarted driver or a reconnected display gets new IDs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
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

/// Size in pixels, as the user sees it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resolution {
    /// Pixels from left to right
    pub width: u32,
    /// Pixels from top to bottom
    pub height: u32,
}

impl fmt::Display for Resolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

/// A display that is part of the desktop
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayState {
    /// Identifies the display to Windows
    pub id: DisplayId,
    /// Name of the model, or what stands in for it
    pub name: String,
    /// `None` if Windows does not tell
    pub resolution: Option<Resolution>,
    /// Whether the display supports HDR
    pub supports_hdr: bool,
    /// Whether the display is in HDR, or `None` if it does not tell, for example while a driver
    /// restarts
    pub hdr_on: Option<bool>,
}

/// For the log
impl fmt::Display for DisplayState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (", self.name)?;
        match self.resolution {
            Some(resolution) => write!(f, "{resolution}")?,
            None => f.write_str("unknown resolution")?,
        }
        f.write_str("): ")?;
        match (self.supports_hdr, self.hdr_on) {
            (false, _) => f.write_str("does not support HDR"),
            (true, Some(is_on)) => write!(f, "HDR is {}", on_or_off(is_on)),
            (true, None) => f.write_str("supports HDR"),
        }
    }
}

pub(crate) fn on_or_off(is_on: bool) -> &'static str {
    if is_on { "on" } else { "off" }
}

/// The HDR-capable displays by their current mode; the remaining ones are in SDR
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct HdrActivity {
    /// Number of displays that support HDR
    pub capable: usize,
    /// Number of displays in HDR
    pub active: usize,
    /// Number of displays that do not tell their mode, for example while a driver restarts
    pub unreadable: usize,
}

impl HdrActivity {
    /// Count the HDR-capable ones among `displays`.
    pub fn of(displays: &[DisplayState]) -> Self {
        let mut activity = Self::default();
        for display in displays.iter().filter(|display| display.supports_hdr) {
            activity.capable += 1;
            match display.hdr_on {
                Some(is_on) => activity.active += usize::from(is_on),
                None => activity.unreadable += 1,
            }
        }
        activity
    }

    /// Whether HDR is on for any display, or `None` if that cannot be told.
    pub fn is_on(self) -> Option<bool> {
        match self {
            Self { active: 1.., .. } => Some(true),
            Self { unreadable: 0, .. } => Some(false),
            _ => None,
        }
    }

    /// Whether HDR is known to be on, or off, for every display that supports it.
    pub fn is_everywhere(self, on: bool) -> bool {
        self.unreadable == 0 && self.active == if on { self.capable } else { 0 }
    }
}

/// What Windows calls a display
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct TargetName {
    /// Empty if the display does not report a name, as most built-in panels do
    pub friendly: String,
    /// Whether it is part of the computer
    pub built_in: bool,
}

impl TargetName {
    /// A name to show for the display at `index`
    pub fn or_stand_in(self, index: usize) -> String {
        if !self.friendly.is_empty() {
            self.friendly
        } else if self.built_in {
            "Built-in display".to_string()
        } else {
            format!("Display {}", index + 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_without_a_name_get_one() {
        for (friendly, built_in, expected) in [
            ("OLED 34", false, "OLED 34"),
            ("Color LCD", true, "Color LCD"),
            ("", true, "Built-in display"),
            ("", false, "Display 2"),
        ] {
            let name = TargetName {
                friendly: friendly.to_string(),
                built_in,
            };
            assert_eq!(name.or_stand_in(1), expected);
        }
    }

    #[test]
    fn the_log_tells_the_shape_and_mode_of_a_display() {
        let resolution = Resolution {
            width: 3440,
            height: 1440,
        };
        for (resolution, supports_hdr, hdr_on, expected) in [
            (
                Some(resolution),
                true,
                Some(true),
                "A (3440x1440): HDR is on",
            ),
            (
                Some(resolution),
                true,
                Some(false),
                "A (3440x1440): HDR is off",
            ),
            (None, true, None, "A (unknown resolution): supports HDR"),
            (
                None,
                false,
                Some(false),
                "A (unknown resolution): does not support HDR",
            ),
        ] {
            let display = DisplayState {
                id: DisplayId::default(),
                name: "A".to_string(),
                resolution,
                supports_hdr,
                hdr_on,
            };
            assert_eq!(display.to_string(), expected);
        }
    }
}
