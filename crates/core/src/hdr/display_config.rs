//! Safe wrappers around the Windows Display Configuration API.
//!
//! Windows 11 24H2 added requests that treat HDR separately from wide color gamut. Older versions
//! only know "advanced color".

#![expect(unsafe_code, reason = "Windows FFI for the Display Configuration API")]

use super::display::{DisplayId, Resolution, TargetName};
use super::error::HdrError;
use super::status::HdrStatus;
use super::version::WindowsVersion;
use bytemuck::{Pod, Zeroable};
use std::mem::offset_of;
use tracing::{debug, trace};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE,
    DISPLAYCONFIG_DEVICE_INFO_TYPE, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO,
    DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_ROTATION_ROTATE90, DISPLAYCONFIG_ROTATION_ROTATE270,
    DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE, DISPLAYCONFIG_TARGET_DEVICE_NAME,
    DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY, DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo,
    GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, LUID, WIN32_ERROR};

/// How often to ask for the displays if more of them appear while asking
const QUERY_ATTEMPTS: usize = 3;

/// List the displays that are part of the desktop, with their resolution if it is known.
pub fn active_displays() -> Result<Vec<(DisplayId, Option<Resolution>)>, HdrError> {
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
    let info: TargetDeviceName = get(id)?;
    let name = info.friendly_name;
    let length = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    Ok(TargetName {
        friendly: String::from_utf16_lossy(&name[..length]).trim().to_string(),
        built_in: [
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
        ]
        .contains(&DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY(
            info.output_technology,
        )),
    })
}

type ActivePaths = (
    WIN32_ERROR,
    Vec<DISPLAYCONFIG_PATH_INFO>,
    Vec<DISPLAYCONFIG_MODE_INFO>,
);

/// Ask for the number of active paths and then for the paths themselves and their modes.
fn query_active_paths() -> Result<ActivePaths, HdrError> {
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
    let info: ColorInfo2 = get(id)?;
    trace!("{id}: flags={:#010x}, {info:?}", info.flags);
    Ok(HdrStatus::from_color_info_2(
        info.flags,
        info.active_color_mode,
    ))
}

fn read_color_info(id: DisplayId) -> Result<HdrStatus, HdrError> {
    let info: ColorInfo = get(id)?;
    trace!("{id}: flags={:#010x}, {info:?}", info.flags);
    Ok(HdrStatus::from_color_info(info.flags))
}

/// Switch HDR on one display. Windows applies the change shortly after this returns.
pub fn set_hdr(version: WindowsVersion, id: DisplayId, enable: bool) -> Result<(), HdrError> {
    // Bit 0 is the wanted state for both kinds
    let value = u32::from(enable);
    match version {
        WindowsVersion::Windows11_24H2 => set(id, HdrState { value }),
        WindowsVersion::Windows10 | WindowsVersion::Windows11 => {
            set(id, AdvancedColorState { value })
        }
    }
}

/// The fields that follow the header in the structure for one kind of request
///
/// `Pod` means that they have no gaps, and that any value that Windows writes is valid. Windows
/// refuses a request of the wrong size, but does not notice a wrong kind or order of the same size.
trait Request: Pod {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE;
    /// For error messages
    const OPERATION: &str;
}

/// `DISPLAYCONFIG_TARGET_DEVICE_NAME`
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TargetDeviceName {
    flags: u32,
    output_technology: i32,
    edid_ids: [u16; 2],
    connector_instance: u32,
    friendly_name: [u16; 64],
    device_path: [u16; 128],
}

impl Request for TargetDeviceName {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
    const OPERATION: &str = "Reading the name of a display";
}

/// `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO`
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct ColorInfo {
    flags: u32,
    encoding: u32,
    bits_per_channel: u32,
}

impl Request for ColorInfo {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
    const OPERATION: &str = "Reading the advanced color info";
}

/// `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2`, which the `windows` crate lacks
///
/// The order matches wingdi.h of Windows SDK 10.0.26100 and was verified on real hardware. A wrong
/// one breaks HDR detection without any error.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct ColorInfo2 {
    flags: u32,
    encoding: u32,
    bits_per_channel: u32,
    active_color_mode: u32,
}

impl Request for ColorInfo2 {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(15);
    const OPERATION: &str = "Reading the advanced color info 2";
}

/// `DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE`
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct AdvancedColorState {
    value: u32,
}

impl Request for AdvancedColorState {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE;
    const OPERATION: &str = "Setting the advanced color state";
}

/// `DISPLAYCONFIG_SET_HDR_STATE`, from the same SDK as [`ColorInfo2`]
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct HdrState {
    value: u32,
}

impl Request for HdrState {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(16);
    const OPERATION: &str = "Setting the HDR state";
}

/// What `DisplayConfigGetDeviceInfo` and `DisplayConfigSetDeviceInfo` take
#[repr(C)]
struct Packet<T> {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    fields: T,
}

// The packets against the structures that the `windows` crate knows
const _: () = {
    type Name = DISPLAYCONFIG_TARGET_DEVICE_NAME;
    type NamePacket = Packet<TargetDeviceName>;
    type Color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO;
    type State = DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE;

    assert!(size_of::<NamePacket>() == size_of::<Name>());
    assert!(offset_of!(NamePacket, fields.output_technology) == offset_of!(Name, outputTechnology));
    assert!(
        offset_of!(NamePacket, fields.friendly_name) == offset_of!(Name, monitorFriendlyDeviceName)
    );

    assert!(size_of::<Packet<ColorInfo>>() == size_of::<Color>());
    assert!(offset_of!(Packet<ColorInfo>, fields.flags) == offset_of!(Color, Anonymous));
    assert!(offset_of!(Packet<ColorInfo>, fields.encoding) == offset_of!(Color, colorEncoding));
    assert!(
        offset_of!(Packet<ColorInfo>, fields.bits_per_channel)
            == offset_of!(Color, bitsPerColorChannel)
    );

    assert!(size_of::<Packet<AdvancedColorState>>() == size_of::<State>());

    // The `windows` crate lacks these two
    assert!(size_of::<Packet<ColorInfo2>>() == 36);
    assert!(offset_of!(Packet<ColorInfo2>, fields.flags) == 20);
    assert!(offset_of!(Packet<ColorInfo2>, fields.encoding) == 24);
    assert!(offset_of!(Packet<ColorInfo2>, fields.bits_per_channel) == 28);
    assert!(offset_of!(Packet<ColorInfo2>, fields.active_color_mode) == 32);
    assert!(size_of::<Packet<HdrState>>() == 24);
};

impl<T: Request> Packet<T> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "The packets are at most a few hundred bytes long"
    )]
    fn new(id: DisplayId, fields: T) -> Self {
        const {
            // A gap, before or after the fields, would not be initialized
            assert!(
                size_of::<Self>() == size_of::<DISPLAYCONFIG_DEVICE_INFO_HEADER>() + size_of::<T>()
            );
        }
        Self {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: T::KIND,
                size: size_of::<Self>() as u32,
                adapterId: LUID {
                    LowPart: id.adapter_low,
                    HighPart: id.adapter_high,
                },
                id: id.target,
            },
            fields,
        }
    }
}

fn get<T: Request>(id: DisplayId) -> Result<T, HdrError> {
    let mut packet = Packet::new(id, T::zeroed());
    // SAFETY: the pointer covers the whole packet, and Windows writes no more than the size in its
    // header. Any value is valid for the fields, which are `Pod`.
    let result = unsafe { DisplayConfigGetDeviceInfo((&raw mut packet).cast()) };
    check(T::OPERATION, WIN32_ERROR(result.cast_unsigned()))?;
    Ok(packet.fields)
}

fn set<T: Request>(id: DisplayId, fields: T) -> Result<(), HdrError> {
    let packet = Packet::new(id, fields);
    // SAFETY: the pointer covers the whole packet, and Windows reads no more than the size in its
    // header.
    let result = unsafe { DisplayConfigSetDeviceInfo((&raw const packet).cast()) };
    check(T::OPERATION, WIN32_ERROR(result.cast_unsigned()))
}

fn check(operation: &str, result: WIN32_ERROR) -> Result<(), HdrError> {
    result
        .ok()
        .map_err(|e| HdrError::Refused(format!("{operation} failed: {e}")))
}
