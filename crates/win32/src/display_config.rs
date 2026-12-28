//! The Display Configuration API.

use crate::{ActivePath, ColorInfo, ColorInfo2, DisplayId, PathCount, Result, TargetName};
use bytemuck::{Pod, Zeroable};
use std::mem::offset_of;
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
use windows::Win32::Foundation::{LUID, WIN32_ERROR};

/// `GetDisplayConfigBufferSizes`: how much [`active_paths`] will find
pub fn count_active_paths() -> Result<PathCount> {
    let mut count = PathCount::default();
    // SAFETY: both pointers refer to live local variables.
    unsafe {
        GetDisplayConfigBufferSizes(
            QDC_ONLY_ACTIVE_PATHS,
            &raw mut count.paths,
            &raw mut count.modes,
        )
    }
    .ok()?;
    Ok(count)
}

/// `QueryDisplayConfig`: the displays that are part of the desktop.
///
/// Fails with [`ERROR_INSUFFICIENT_BUFFER`](crate::ERROR_INSUFFICIENT_BUFFER) if there are more than
/// `count` says, for example because another one was connected since.
pub fn active_paths(mut count: PathCount) -> Result<Vec<ActivePath>> {
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); count.paths as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); count.modes as usize];
    // SAFETY: the buffers hold as many elements as the counts say, and Windows writes no more.
    unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &raw mut count.paths,
            paths.as_mut_ptr(),
            &raw mut count.modes,
            modes.as_mut_ptr(),
            None,
        )
    }
    .ok()?;
    // A display can also have disappeared
    paths.truncate(count.paths as usize);
    modes.truncate(count.modes as usize);

    Ok(paths
        .iter()
        .map(|path| ActivePath {
            display: DisplayId {
                adapter_low: path.targetInfo.adapterId.LowPart,
                adapter_high: path.targetInfo.adapterId.HighPart,
                target: path.targetInfo.id,
            },
            size: source_size(path, &modes),
            is_sideways: [
                DISPLAYCONFIG_ROTATION_ROTATE90,
                DISPLAYCONFIG_ROTATION_ROTATE270,
            ]
            .contains(&path.targetInfo.rotation),
        })
        .collect())
}

fn source_size(
    path: &DISPLAYCONFIG_PATH_INFO,
    modes: &[DISPLAYCONFIG_MODE_INFO],
) -> Option<(u32, u32)> {
    // SAFETY: both union members are views of the same `u32`. It is a plain index because the
    // query does not ask for virtual modes.
    let index = unsafe { path.sourceInfo.Anonymous.modeInfoIdx };
    // An index that means "none" is out of range
    let mode = modes
        .get(index as usize)
        .filter(|mode| mode.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)?;
    // SAFETY: the type says that Windows filled in this member. All its fields are integers.
    let source = unsafe { mode.Anonymous.sourceMode };
    Some((source.width, source.height))
}

/// Read what a display calls itself.
pub fn target_name(id: DisplayId) -> Result<TargetName> {
    let info: TargetDeviceName = get(id)?;
    let name = info.friendly_name;
    let length = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    Ok(TargetName {
        friendly: String::from_utf16_lossy(&name[..length]),
        is_internal: [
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

/// Read the color information of a display.
pub fn color_info(id: DisplayId) -> Result<ColorInfo> {
    get(id)
}

/// Read the color information that tells HDR apart from wide color gamut. Needs Windows 11 24H2.
pub fn color_info_2(id: DisplayId) -> Result<ColorInfo2> {
    get(id)
}

/// Switch advanced color on one display. Windows applies the change shortly after this returns.
pub fn set_advanced_color_state(id: DisplayId, enable: bool) -> Result<()> {
    let value = u32::from(enable);
    set(id, AdvancedColorState { value })
}

/// Switch HDR on one display, as [`set_advanced_color_state`] does. Needs Windows 11 24H2.
pub fn set_hdr_state(id: DisplayId, enable: bool) -> Result<()> {
    let value = u32::from(enable);
    set(id, HdrState { value })
}

/// The fields that follow the header in the structure for one kind of request
///
/// `Pod` means that they have no gaps, and that any value that Windows writes is valid. Windows
/// refuses a request of the wrong size, but does not notice a wrong kind or order of the same size.
trait Request: Pod {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE;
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
}

impl Request for ColorInfo {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
}

impl Request for ColorInfo2 {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(15);
}

/// `DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE`, where bit 0 is the wanted state
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct AdvancedColorState {
    value: u32,
}

impl Request for AdvancedColorState {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE;
}

/// `DISPLAYCONFIG_SET_HDR_STATE`, from the same SDK as [`ColorInfo2`]. Bit 0 is the wanted state.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct HdrState {
    value: u32,
}

impl Request for HdrState {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(16);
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

fn get<T: Request>(id: DisplayId) -> Result<T> {
    let mut packet = Packet::new(id, T::zeroed());
    // SAFETY: the pointer covers the whole packet, and Windows writes no more than the size in its
    // header. Any value is valid for the fields, which are `Pod`.
    let result = unsafe { DisplayConfigGetDeviceInfo((&raw mut packet).cast()) };
    WIN32_ERROR(result.cast_unsigned()).ok()?;
    Ok(packet.fields)
}

fn set<T: Request>(id: DisplayId, fields: T) -> Result<()> {
    let packet = Packet::new(id, fields);
    // SAFETY: the pointer covers the whole packet, and Windows reads no more than the size in its
    // header.
    let result = unsafe { DisplayConfigSetDeviceInfo((&raw const packet).cast()) };
    WIN32_ERROR(result.cast_unsigned()).ok()
}
