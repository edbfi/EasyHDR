//! What the Display Configuration API of Windows says about the displays.
//!
//! Windows 11 24H2 added requests that treat HDR separately from wide color gamut. Older versions
//! only know "advanced color".

use super::display::{DisplayId, Resolution, TargetName};
use super::error::HdrError;
use super::status::HdrStatus;
use super::version::WindowsVersion;
use tracing::{debug, trace};
use win32::{ActivePath, ERROR_INSUFFICIENT_BUFFER};

/// How often to ask for the displays if more of them appear while asking
const QUERY_ATTEMPTS: usize = 3;

/// List the displays that are part of the desktop, with their resolution if it is known.
pub fn active_displays() -> Result<Vec<(DisplayId, Option<Resolution>)>, HdrError> {
    let mut attempt = 1;
    let paths = loop {
        let count =
            win32::count_active_paths().map_err(|e| failed("GetDisplayConfigBufferSizes", &e))?;
        match win32::active_paths(count) {
            Err(e)
                if e.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult()
                    && attempt < QUERY_ATTEMPTS =>
            {
                attempt += 1;
            }
            result => break result.map_err(|e| failed("QueryDisplayConfig", &e))?,
        }
    };
    Ok(paths
        .iter()
        .map(|path| (path.display, resolution(path)))
        .collect())
}

fn resolution(path: &ActivePath) -> Option<Resolution> {
    let (width, height) = path.size?;
    if width == 0 || height == 0 {
        return None;
    }
    // The documentation does not say whether the size is the one before or after the rotation
    Some(if path.is_sideways {
        Resolution {
            width: width.min(height),
            height: width.max(height),
        }
    } else {
        Resolution { width, height }
    })
}

/// Read what a display calls itself.
pub fn target_name(id: DisplayId) -> Result<TargetName, HdrError> {
    let name = win32::target_name(id).map_err(|e| failed("Reading the name of a display", &e))?;
    Ok(TargetName {
        friendly: name.friendly.trim().to_string(),
        built_in: name.is_internal,
    })
}

/// Read whether a display supports HDR and whether it is on.
pub fn hdr_status(version: WindowsVersion, id: DisplayId) -> Result<HdrStatus, HdrError> {
    if version == WindowsVersion::Windows11_24H2 {
        match read_color_info_2(id) {
            Ok(status) => return Ok(status),
            Err(e) => debug!("Falling back to the legacy color information of {id}: {e}"),
        }
    }
    read_color_info(id)
}

fn read_color_info_2(id: DisplayId) -> Result<HdrStatus, HdrError> {
    let info =
        win32::color_info_2(id).map_err(|e| failed("Reading the advanced color info 2", &e))?;
    trace!("{id}: flags={:#010x}, {info:?}", info.flags);
    Ok(HdrStatus::from_color_info_2(
        info.flags,
        info.active_color_mode,
    ))
}

fn read_color_info(id: DisplayId) -> Result<HdrStatus, HdrError> {
    let info = win32::color_info(id).map_err(|e| failed("Reading the advanced color info", &e))?;
    trace!("{id}: flags={:#010x}, {info:?}", info.flags);
    Ok(HdrStatus::from_color_info(info.flags))
}

/// Switch HDR on one display. Windows applies the change shortly after this returns.
pub fn set_hdr(version: WindowsVersion, id: DisplayId, enable: bool) -> Result<(), HdrError> {
    match version {
        WindowsVersion::Windows11_24H2 => {
            win32::set_hdr_state(id, enable).map_err(|e| failed("Setting the HDR state", &e))
        }
        WindowsVersion::Windows10 | WindowsVersion::Windows11 => {
            win32::set_advanced_color_state(id, enable)
                .map_err(|e| failed("Setting the advanced color state", &e))
        }
    }
}

fn failed(operation: &str, e: &win32::Error) -> HdrError {
    HdrError::Refused(format!("{operation} failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolutions_are_the_way_the_user_sees_them() {
        let landscape = Resolution {
            width: 3840,
            height: 2160,
        };
        let portrait = Resolution {
            width: 2160,
            height: 3840,
        };
        for (size, is_sideways, expected) in [
            (Some((3840, 2160)), false, Some(landscape)),
            (Some((3840, 2160)), true, Some(portrait)),
            (Some((2160, 3840)), true, Some(portrait)),
            (Some((0, 2160)), false, None),
            (Some((3840, 0)), true, None),
            (None, false, None),
        ] {
            let path = ActivePath {
                display: DisplayId::default(),
                size,
                is_sideways,
            };
            assert_eq!(resolution(&path), expected, "{path:?}");
        }
    }
}
