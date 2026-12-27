//! Icons from the Windows shell, converted with GDI.

#![expect(unsafe_code, reason = "Windows FFI for icon extraction")]

use crate::utils::rgba_icon;
use image::RgbaImage;
use std::path::Path;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    GetDIBits, GetObjectW, HDC,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::UI::Shell::{
    ExtractIconExW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, HICON, ICONINFO};
use windows::core::{Error, HSTRING, Owned, Result};

/// The large icon of a file as 32x32 RGBA
pub(super) fn icon_of(path: &Path) -> Result<Vec<u8>> {
    let path = HSTRING::from(path);
    let icon = first_icon_in(&path)
        .or_else(|| icon_shown_for(&path))
        .ok_or_else(Error::from_thread)?;
    Ok(scale(&image_from(*icon)?))
}

/// The first icon resource of an executable
fn first_icon_in(path: &HSTRING) -> Option<Owned<HICON>> {
    let mut icon = HICON::default();
    // SAFETY: `path` is null-terminated, and `icon` has room for the one icon requested.
    unsafe { ExtractIconExW(path, 0, Some(&raw mut icon), None, 1) };
    own(icon)
}

/// The icon that Explorer shows for a file
fn icon_shown_for(path: &HSTRING) -> Option<Owned<HICON>> {
    let mut info = SHFILEINFOW::default();
    // SAFETY: `path` is null-terminated, and `info` is as large as the size passed.
    unsafe {
        SHGetFileInfoW(
            path,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&raw mut info),
            size_of_u32::<SHFILEINFOW>(),
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    own(info.hIcon)
}

/// Take ownership of an icon that the shell created for us.
fn own(icon: HICON) -> Option<Owned<HICON>> {
    // SAFETY: the callers pass an icon that they have to destroy, and do not use it again.
    (!icon.is_invalid()).then(|| unsafe { Owned::new(icon) })
}

struct DeviceContext(HDC);

impl Drop for DeviceContext {
    fn drop(&mut self) {
        // SAFETY: this is the only owner of the device context.
        let _ = unsafe { DeleteDC(self.0) };
    }
}

fn image_from(icon: HICON) -> Result<RgbaImage> {
    let mut info = ICONINFO::default();
    // SAFETY: `icon` is valid, and `info` is writable.
    unsafe { GetIconInfo(icon, &raw mut info)? };
    // SAFETY: `GetIconInfo` created both bitmaps for the caller to delete.
    let (color, _mask) = unsafe { (Owned::new(info.hbmColor), Owned::new(info.hbmMask)) };

    let mut bitmap = BITMAP::default();
    // SAFETY: `color` is a bitmap, and `bitmap` is as large as the size passed.
    let bytes_written = unsafe {
        GetObjectW(
            (*color).into(),
            size_of_u32::<BITMAP>().cast_signed(),
            Some((&raw mut bitmap).cast()),
        )
    };
    if bytes_written == 0 {
        return Err(Error::from_thread());
    }

    // SAFETY: creating a device context has no preconditions.
    let device = DeviceContext(unsafe { CreateCompatibleDC(None) });
    if device.0.is_invalid() {
        return Err(Error::from_thread());
    }

    let mut format = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of_u32::<BITMAPINFOHEADER>(),
            biWidth: bitmap.bmWidth,
            // A negative height stores the top row first
            biHeight: -bitmap.bmHeight,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let height = bitmap.bmHeight.unsigned_abs();
    let mut image = RgbaImage::new(bitmap.bmWidth.unsigned_abs(), height);
    // SAFETY: `image` has the 4 bytes per pixel that `format` asks for, and `color` is not
    // selected into a device context.
    let rows_copied = unsafe {
        GetDIBits(
            device.0,
            *color,
            0,
            height,
            Some(image.as_mut_ptr().cast()),
            &raw mut format,
            DIB_RGB_COLORS,
        )
    };
    if rows_copied == 0 {
        return Err(Error::from_thread());
    }

    // GDI writes BGRA
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(image)
}

/// Nearest-neighbor scaling, which keeps small icons sharp
fn scale(image: &RgbaImage) -> Vec<u8> {
    let (width, height) = image.dimensions();
    RgbaImage::from_fn(rgba_icon::SIZE, rgba_icon::SIZE, |x, y| {
        *image.get_pixel(x * width / rgba_icon::SIZE, y * height / rgba_icon::SIZE)
    })
    .into_raw()
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "Windows structures are far smaller than 4 GB"
)]
const fn size_of_u32<T>() -> u32 {
    size_of::<T>() as u32
}
