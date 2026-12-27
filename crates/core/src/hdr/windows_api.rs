//! Display Configuration requests that Windows 11 24H2 added and the `windows` crate lacks.
//!
//! The fields match wingdi.h of Windows SDK 10.0.26100 and were verified on real hardware. A wrong
//! order breaks HDR detection without any error.

use windows::Win32::Devices::Display::DISPLAYCONFIG_DEVICE_INFO_TYPE;

/// Reads the capability flags, the color encoding, the bits per color channel and the active color
/// mode. `HdrStatus` interprets the flags and the mode.
pub const DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2: DISPLAYCONFIG_DEVICE_INFO_TYPE =
    DISPLAYCONFIG_DEVICE_INFO_TYPE(15);

/// Switches HDR; bit 0 of the only field is the wanted state
pub const DISPLAYCONFIG_DEVICE_INFO_SET_HDR_STATE: DISPLAYCONFIG_DEVICE_INFO_TYPE =
    DISPLAYCONFIG_DEVICE_INFO_TYPE(16);
