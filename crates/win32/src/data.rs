//! Plain data that the functions take and return, the same on every platform.

use bytemuck::{Pod, Zeroable};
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

/// How much there is to say about the displays that are part of the desktop
#[derive(Debug, Clone, Copy, Default)]
pub struct PathCount {
    /// Number of connections between a part of the desktop and a display
    pub paths: u32,
    /// Number of modes that they use
    pub modes: u32,
}

/// A display that is part of the desktop
#[derive(Debug, Clone, Copy)]
pub struct ActivePath {
    /// The display
    pub display: DisplayId,
    /// Width and height of its part of the desktop, if Windows tells
    pub size: Option<(u32, u32)>,
    /// Whether the image is turned by 90 or 270 degrees
    pub is_sideways: bool,
}

/// What Windows calls a display
#[derive(Debug, Clone)]
pub struct TargetName {
    /// Empty if the display does not report a name
    pub friendly: String,
    /// Whether it is connected inside of the computer
    pub is_internal: bool,
}

/// `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO`, without the header
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct ColorInfo {
    /// What the display supports, and what is on
    pub flags: u32,
    /// `DISPLAYCONFIG_COLOR_ENCODING`
    pub encoding: u32,
    /// Color depth
    pub bits_per_channel: u32,
}

/// `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2`, without the header. The `windows` crate lacks it.
///
/// The order matches wingdi.h of Windows SDK 10.0.26100 and was verified on real hardware. A wrong
/// one breaks HDR detection without any error.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct ColorInfo2 {
    /// What the display supports, and what is on
    pub flags: u32,
    /// `DISPLAYCONFIG_COLOR_ENCODING`
    pub encoding: u32,
    /// Color depth
    pub bits_per_channel: u32,
    /// `DISPLAYCONFIG_ADVANCED_COLOR_MODE`
    pub active_color_mode: u32,
}

/// A kind of process list that Windows can write
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessListKind {
    /// `SystemBasicProcessInformation`: only names and IDs. Takes 0.04 ms, but needs Windows 11
    /// build 26100.4770.
    Basic,
    /// `SystemProcessInformation`: also resource usage and all threads. Takes 0.7 ms, and works on
    /// every Windows version.
    Full,
}

/// What became of a process list, with its length in bytes according to Windows
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listing {
    /// It is in the buffer.
    Written(usize),
    /// The buffer is too small for it.
    DoesNotFit(usize),
}

/// Something that Windows announces to all windows
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broadcast {
    /// `WM_DISPLAYCHANGE`
    DisplayChange,
    /// `WM_SETTINGCHANGE`
    SettingChange,
}
