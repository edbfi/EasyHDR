//! Safe wrappers around the Windows Display Configuration API.
//!
//! Windows 11 24H2 added requests that treat HDR separately from wide color gamut. Older versions
//! only know "advanced color".

#![expect(unsafe_code, reason = "Windows FFI for the Display Configuration API")]

use super::controller::DisplayId;
use super::display::{Resolution, TargetName};
use super::status::HdrStatus;
use super::version::WindowsVersion;
use super::windows_api::{
    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2, DISPLAYCONFIG_DEVICE_INFO_SET_HDR_STATE,
    DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2, DISPLAYCONFIG_SET_HDR_STATE,
};
use crate::error::{EasyHdrError, Result, StringError};
use tracing::{debug, warn};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE,
    DISPLAYCONFIG_DEVICE_INFO_TYPE, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO,
    DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_ROTATION_ROTATE90, DISPLAYCONFIG_ROTATION_ROTATE270,
    DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE, DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE_0,
    DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo,
    GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, LUID, WIN32_ERROR};

/// How often to ask for the displays if more of them appear while asking
const QUERY_ATTEMPTS: usize = 3;

/// List the displays that are part of the desktop, with their resolution if it is known.
pub fn active_displays() -> Result<Vec<(DisplayId, Option<Resolution>)>> {
    let (mut result, mut paths, mut modes) = query_active_paths()?;
    for _ in 1..QUERY_ATTEMPTS {
        if result != ERROR_INSUFFICIENT_BUFFER {
            break;
        }
        (result, paths, modes) = query_active_paths()?;
    }
    check("QueryDisplayConfig", result)?;

    Ok(paths
        .iter()
        .map(|path| {
            let id = DisplayId {
                adapter_low: path.targetInfo.adapterId.LowPart,
                adapter_high: path.targetInfo.adapterId.HighPart,
                target: path.targetInfo.id,
            };
            (id, resolution(path, &modes))
        })
        .collect())
}

fn resolution(
    path: &DISPLAYCONFIG_PATH_INFO,
    modes: &[DISPLAYCONFIG_MODE_INFO],
) -> Option<Resolution> {
    // SAFETY: both union members are views of the same `u32`. It is a plain index because the
    // query does not ask for virtual modes.
    let index = unsafe { path.sourceInfo.Anonymous.modeInfoIdx };
    // An index that means "none" is out of range
    let mode = modes
        .get(index as usize)
        .filter(|mode| mode.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)?;
    // SAFETY: the type says that Windows filled in this member. All its fields are integers.
    let source = unsafe { mode.Anonymous.sourceMode };
    let (width, height) = (source.width, source.height);
    if width == 0 || height == 0 {
        return None;
    }
    let is_portrait = [
        DISPLAYCONFIG_ROTATION_ROTATE90,
        DISPLAYCONFIG_ROTATION_ROTATE270,
    ]
    .contains(&path.targetInfo.rotation);
    // The documentation does not say whether the size is the one before or after the rotation
    Some(if is_portrait {
        (width.min(height), width.max(height))
    } else {
        (width, height)
    })
}

/// Read what a display calls itself.
pub fn target_name(id: DisplayId) -> Result<TargetName> {
    let mut info = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: header::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(
            DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            id,
        ),
        ..Default::default()
    };
    // SAFETY: the pointer covers the whole structure, and its header holds the matching type and
    // size. Every field is an integer, so any value Windows writes is valid.
    let result = unsafe { DisplayConfigGetDeviceInfo((&raw mut info).cast()) };
    check(
        "Reading the name of a display",
        WIN32_ERROR(result.cast_unsigned()),
    )?;

    let name = info.monitorFriendlyDeviceName;
    let length = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    Ok(TargetName {
        friendly: String::from_utf16_lossy(&name[..length]).trim().to_string(),
        built_in: [
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
        ]
        .contains(&info.outputTechnology),
    })
}

type ActivePaths = (
    WIN32_ERROR,
    Vec<DISPLAYCONFIG_PATH_INFO>,
    Vec<DISPLAYCONFIG_MODE_INFO>,
);

/// Ask for the number of active paths and then for the paths themselves and their modes.
fn query_active_paths() -> Result<ActivePaths> {
    let mut path_count = 0;
    let mut mode_count = 0;
    // SAFETY: both pointers refer to live local variables.
    let result = unsafe {
        GetDisplayConfigBufferSizes(
            QDC_ONLY_ACTIVE_PATHS,
            &raw mut path_count,
            &raw mut mode_count,
        )
    };
    check("GetDisplayConfigBufferSizes", result)?;

    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
    // SAFETY: the buffers hold as many elements as the counts say, and Windows writes no more.
    let result = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &raw mut path_count,
            paths.as_mut_ptr(),
            &raw mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    };
    // A display can also disappear between the two calls
    paths.truncate(path_count as usize);
    modes.truncate(mode_count as usize);
    Ok((result, paths, modes))
}

/// Read whether a display supports HDR and whether it is on.
pub fn hdr_status(version: WindowsVersion, id: DisplayId) -> Result<HdrStatus> {
    if version == WindowsVersion::Windows11_24H2 {
        match read_color_info_2(id) {
            Ok(status) => return Ok(status),
            Err(e) => warn!("Falling back to the legacy color information of {id}: {e}"),
        }
    }
    read_color_info(id)
}

fn read_color_info_2(id: DisplayId) -> Result<HdrStatus> {
    let mut info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2 {
        header: header::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2>(
            DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2,
            id,
        ),
        ..Default::default()
    };
    // SAFETY: the pointer covers the whole structure, and its header holds the matching type and
    // size. Every field is an integer, so any value Windows writes is valid.
    let result = unsafe { DisplayConfigGetDeviceInfo((&raw mut info).cast()) };
    check(
        "Reading the advanced color info 2",
        WIN32_ERROR(result.cast_unsigned()),
    )?;

    debug!(
        "{id}: color info 2: flags={:#010x}, encoding={}, bits per channel={}, color mode={}",
        info.value, info.colorEncoding, info.bitsPerColorChannel, info.activeColorMode
    );
    Ok(HdrStatus::from_color_info_2(
        info.value,
        info.activeColorMode,
    ))
}

fn read_color_info(id: DisplayId) -> Result<HdrStatus> {
    let mut info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
        header: header::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>(
            DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
            id,
        ),
        ..Default::default()
    };
    // SAFETY: as in `read_color_info_2`.
    let result = unsafe { DisplayConfigGetDeviceInfo((&raw mut info).cast()) };
    check(
        "Reading the advanced color info",
        WIN32_ERROR(result.cast_unsigned()),
    )?;

    // SAFETY: both union members are views of the same `u32`.
    let flags = unsafe { info.Anonymous.value };
    debug!(
        "{id}: color info: flags={flags:#010x}, encoding={}, bits per channel={}",
        info.colorEncoding.0, info.bitsPerColorChannel
    );
    Ok(HdrStatus::from_color_info(flags))
}

/// Switch HDR on one display. Windows applies the change shortly after this returns.
pub fn set_hdr(version: WindowsVersion, id: DisplayId, enable: bool) -> Result<()> {
    let value = u32::from(enable);
    let result = match version {
        WindowsVersion::Windows11_24H2 => {
            let request = DISPLAYCONFIG_SET_HDR_STATE {
                header: header::<DISPLAYCONFIG_SET_HDR_STATE>(
                    DISPLAYCONFIG_DEVICE_INFO_SET_HDR_STATE,
                    id,
                ),
                value,
            };
            // SAFETY: the pointer covers the whole structure, and its header holds the matching
            // type and size.
            unsafe { DisplayConfigSetDeviceInfo((&raw const request).cast()) }
        }
        WindowsVersion::Windows10 | WindowsVersion::Windows11 => {
            let request = DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE {
                header: header::<DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE>(
                    DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE,
                    id,
                ),
                Anonymous: DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE_0 { value },
            };
            // SAFETY: as above.
            unsafe { DisplayConfigSetDeviceInfo((&raw const request).cast()) }
        }
    };
    check("Setting the HDR state", WIN32_ERROR(result.cast_unsigned()))
}

/// Header of a request whose complete structure is `T`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "The structures are a few dozen bytes long"
)]
fn header<T>(
    kind: DISPLAYCONFIG_DEVICE_INFO_TYPE,
    id: DisplayId,
) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: kind,
        size: size_of::<T>() as u32,
        adapterId: LUID {
            LowPart: id.adapter_low,
            HighPart: id.adapter_high,
        },
        id: id.target,
    }
}

fn check(operation: &str, result: WIN32_ERROR) -> Result<()> {
    result.ok().map_err(|e| {
        EasyHdrError::HdrControlFailed(StringError::new(format!("{operation} failed: {e}")))
    })
}
