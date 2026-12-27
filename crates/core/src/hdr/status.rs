//! Interpretation of the color information Windows reports for a display.

/// Whether a display can show HDR, and whether it currently does
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct HdrStatus {
    pub supported: bool,
    pub enabled: bool,
}

#[cfg(any(windows, test))]
impl HdrStatus {
    /// Interpret the flags of `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO` (before Windows 11 24H2).
    ///
    /// Wide color enforcement means that advanced color is on without the display supporting HDR.
    pub fn from_color_info(flags: u32) -> Self {
        const ADVANCED_COLOR_SUPPORTED: u32 = 1 << 0;
        const ADVANCED_COLOR_ENABLED: u32 = 1 << 1;
        const WIDE_COLOR_ENFORCED: u32 = 1 << 2;

        let supported = flags & ADVANCED_COLOR_SUPPORTED != 0 && flags & WIDE_COLOR_ENFORCED == 0;
        Self {
            supported,
            enabled: supported && flags & ADVANCED_COLOR_ENABLED != 0,
        }
    }

    /// Interpret `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2` (Windows 11 24H2 and later).
    ///
    /// Only this version tells HDR apart from wide color gamut (WCG).
    pub fn from_color_info_2(flags: u32, active_color_mode: u32) -> Self {
        const HIGH_DYNAMIC_RANGE_SUPPORTED: u32 = 1 << 4;
        /// `DISPLAYCONFIG_ADVANCED_COLOR_MODE_HDR`; 0 is SDR and 1 is WCG
        const COLOR_MODE_HDR: u32 = 2;

        Self {
            supported: flags & HIGH_DYNAMIC_RANGE_SUPPORTED != 0,
            enabled: active_color_mode == COLOR_MODE_HDR,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(supported: bool, enabled: bool) -> HdrStatus {
        HdrStatus { supported, enabled }
    }

    #[test]
    fn legacy_flags() {
        for (flags, expected) in [
            (0b0000, status(false, false)),
            (0b0001, status(true, false)),
            (0b0010, status(false, false)),
            (0b0011, status(true, true)),
            // Wide color enforced
            (0b0101, status(false, false)),
            (0b0111, status(false, false)),
            // Force disabled does not affect support
            (0b1001, status(true, false)),
        ] {
            assert_eq!(HdrStatus::from_color_info(flags), expected, "{flags:#06b}");
        }
    }

    #[test]
    fn color_info_2_flags() {
        // Only bit 4 means HDR: bit 0 is advanced color and bit 6 is wide color
        for bit in 0..32 {
            let supported = HdrStatus::from_color_info_2(1 << bit, 0).supported;
            assert_eq!(supported, bit == 4, "bit {bit}");
        }
        for (mode, enabled) in [(0, false), (1, false), (2, true), (3, false)] {
            assert_eq!(
                HdrStatus::from_color_info_2(0x50, mode),
                status(true, enabled)
            );
        }
    }
}
