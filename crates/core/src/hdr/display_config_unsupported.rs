//! Stand-in for `display_config` on platforms without the Windows Display Configuration API.

use super::controller::DisplayId;
use super::display::{Resolution, TargetName};
use super::status::HdrStatus;
use super::version::WindowsVersion;
use crate::error::{EasyHdrError, Result};

pub fn active_displays() -> Result<Vec<(DisplayId, Option<Resolution>)>> {
    Ok(Vec::new())
}

pub fn target_name(_display: DisplayId) -> Result<TargetName> {
    Ok(TargetName::default())
}

pub fn hdr_status(_version: WindowsVersion, _display: DisplayId) -> Result<HdrStatus> {
    Ok(HdrStatus {
        supported: false,
        enabled: false,
    })
}

pub fn set_hdr(_version: WindowsVersion, _display: DisplayId, _enable: bool) -> Result<()> {
    Err(EasyHdrError::HdrNotSupported)
}
