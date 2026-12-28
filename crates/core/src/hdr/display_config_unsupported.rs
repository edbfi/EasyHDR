//! Stand-in for `display_config` on platforms without the Windows Display Configuration API.

use super::display::{DisplayId, Resolution, TargetName};
use super::error::HdrError;
use super::status::HdrStatus;
use super::version::WindowsVersion;

pub fn active_displays() -> Result<Vec<(DisplayId, Option<Resolution>)>, HdrError> {
    Ok(Vec::new())
}

pub fn target_name(_display: DisplayId) -> Result<TargetName, HdrError> {
    Ok(TargetName::default())
}

pub fn hdr_status(_version: WindowsVersion, _display: DisplayId) -> Result<HdrStatus, HdrError> {
    Ok(HdrStatus {
        supported: false,
        enabled: false,
    })
}

pub fn set_hdr(
    _version: WindowsVersion,
    _display: DisplayId,
    _enable: bool,
) -> Result<(), HdrError> {
    Err(HdrError::NotSupported)
}
