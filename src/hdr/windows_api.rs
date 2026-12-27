//! Display Configuration structures that Windows 11 24H2 added and the `windows` crate lacks.
//!
//! The layouts match wingdi.h of Windows SDK 10.0.26100 and were verified on real hardware. A
//! wrong field order makes Windows write the capabilities somewhere else, which breaks HDR
//! detection without any error.

#![expect(non_snake_case, reason = "Names match the Windows SDK")]

use std::mem::{offset_of, size_of};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_TYPE,
};

pub const DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2: DISPLAYCONFIG_DEVICE_INFO_TYPE =
    DISPLAYCONFIG_DEVICE_INFO_TYPE(15);
pub const DISPLAYCONFIG_DEVICE_INFO_SET_HDR_STATE: DISPLAYCONFIG_DEVICE_INFO_TYPE =
    DISPLAYCONFIG_DEVICE_INFO_TYPE(16);

/// Color capabilities and active color mode of a display target
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2 {
    pub header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    /// Capability flags, interpreted by `HdrStatus`
    pub value: u32,
    pub colorEncoding: u32,
    pub bitsPerColorChannel: u32,
    /// `DISPLAYCONFIG_ADVANCED_COLOR_MODE`, kept as an integer because Windows may write values
    /// that are not known here
    pub activeColorMode: u32,
}

/// Request to switch HDR; bit 0 of `value` is the wanted state
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct DISPLAYCONFIG_SET_HDR_STATE {
    pub header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    pub value: u32,
}

const _: () = {
    assert!(size_of::<DISPLAYCONFIG_DEVICE_INFO_HEADER>() == 20);

    assert!(size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2>() == 36);
    assert!(offset_of!(DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2, header) == 0);
    assert!(offset_of!(DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2, value) == 20);
    assert!(offset_of!(DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2, colorEncoding) == 24);
    assert!(offset_of!(DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2, bitsPerColorChannel) == 28);
    assert!(offset_of!(DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2, activeColorMode) == 32);

    assert!(size_of::<DISPLAYCONFIG_SET_HDR_STATE>() == 24);
    assert!(offset_of!(DISPLAYCONFIG_SET_HDR_STATE, header) == 0);
    assert!(offset_of!(DISPLAYCONFIG_SET_HDR_STATE, value) == 20);
};
