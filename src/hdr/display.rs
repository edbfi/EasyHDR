//! What the user knows a display by: its name, its shape and its mode.

/// Width and height in pixels, as the user sees them
pub type Resolution = (u32, u32);

/// An active display, for showing it to the user
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayState {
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
}
