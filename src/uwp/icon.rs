//! Icons of UWP packages, as 32x32 RGBA.
//!
//! Package directories are protected, so icons that cannot be read are normal and become a
//! placeholder.

use crate::error::{EasyHdrError, Result};
use crate::utils::rgba_icon;
use image::{RgbaImage, imageops};
use std::path::Path;
use tracing::{debug, warn};
use windows::Storage::Streams::{DataReader, RandomAccessStreamReference};

const MAX_LOGO_BYTES: u64 = 10_000_000;

/// Load a logo file. Returns a placeholder if that fails.
pub fn extract_icon(logo_path: &Path) -> Result<Vec<u8>> {
    let icon = std::fs::read(logo_path)
        .map_err(EasyHdrError::from)
        .and_then(|logo| decode(&logo));
    Ok(icon.unwrap_or_else(|e| {
        debug!("Using a placeholder for the logo {logo_path:?}: {e}");
        rgba_icon::placeholder()
    }))
}

/// Load a logo from a package. Returns a placeholder if that fails.
pub fn extract_icon_from_stream(stream_ref: &RandomAccessStreamReference) -> Result<Vec<u8>> {
    let icon = read(stream_ref).and_then(|logo| decode(&logo));
    Ok(icon.unwrap_or_else(|e| {
        warn!("Using a placeholder for a package logo: {e}");
        rgba_icon::placeholder()
    }))
}

fn read(stream_ref: &RandomAccessStreamReference) -> Result<Vec<u8>> {
    let stream = stream_ref.OpenReadAsync()?.join()?;
    let size = stream.Size()?;
    let length = u32::try_from(size)
        .ok()
        .filter(|_| (1..=MAX_LOGO_BYTES).contains(&size))
        .ok_or_else(|| {
            EasyHdrError::UwpIconExtractionError(format!("invalid size of {size} bytes"))
        })?;

    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(length)?.join()?;
    let mut logo = vec![0; length as usize];
    reader.ReadBytes(&mut logo)?;
    Ok(logo)
}

fn decode(logo: &[u8]) -> Result<Vec<u8>> {
    let image = image::load_from_memory(logo)
        .map_err(|e| EasyHdrError::UwpIconExtractionError(e.to_string()))?;
    Ok(rgba_icon::from_image(crop_transparent_padding(
        image.into_rgba8(),
    )))
}

/// Crop an image to its visible pixels, so that the artwork fills the icon.
///
/// Returns the image unchanged if less than 4 pixels would remain in either direction.
fn crop_transparent_padding(image: RgbaImage) -> RgbaImage {
    // Nearly transparent pixels, such as faint shadows, count as padding
    let visible = || {
        image
            .enumerate_pixels()
            .filter(|(_, _, pixel)| pixel[3] > 10)
    };
    let (Some(left), Some(right), Some(top), Some(bottom)) = (
        visible().map(|(x, _, _)| x).min(),
        visible().map(|(x, _, _)| x).max(),
        visible().map(|(_, y, _)| y).min(),
        visible().map(|(_, y, _)| y).max(),
    ) else {
        return image;
    };

    let (width, height) = (right - left + 1, bottom - top + 1);
    if width < 4 || height < 4 {
        return image;
    }
    imageops::crop_imm(&image, left, top, width, height).to_image()
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::test_utils::create_test_dir;
    use image::Rgba;

    const RED: Rgba<u8> = Rgba([255, 0, 0, 255]);

    /// Transparent image with a red rectangle
    fn padded(size: u32, (left, top): (u32, u32), (width, height): (u32, u32)) -> RgbaImage {
        RgbaImage::from_fn(size, size, |x, y| {
            if (left..left + width).contains(&x) && (top..top + height).contains(&y) {
                RED
            } else {
                Rgba([0; 4])
            }
        })
    }

    #[test]
    fn logos_fill_the_icon() {
        let dir = create_test_dir();
        let logo_path = dir.path().join("logo.png");
        padded(48, (16, 16), (16, 16)).save(&logo_path).unwrap();
        assert_eq!(extract_icon(&logo_path).unwrap(), RED.0.repeat(32 * 32));
    }

    #[test]
    fn unreadable_logos_become_the_placeholder() {
        let dir = create_test_dir();
        let logo_path = dir.path().join("logo.png");
        std::fs::write(&logo_path, "not a PNG").unwrap();
        for path in [
            logo_path.as_path(),
            Path::new("/nonexistent/icon.png"),
            Path::new(r"C:\System Volume Information\test.png"),
        ] {
            assert_eq!(extract_icon(path).unwrap(), rgba_icon::placeholder());
        }
    }

    #[test]
    fn padding_is_cropped() {
        for (offset, visible) in [
            ((16, 16), (16, 16)),
            ((5, 10), (10, 20)),
            ((0, 0), (40, 40)),
        ] {
            let cropped = crop_transparent_padding(padded(40, offset, visible));
            assert_eq!(cropped, RgbaImage::from_pixel(visible.0, visible.1, RED));
        }
    }

    #[test]
    fn images_with_little_to_show_are_not_cropped() {
        for visible in [(0, 0), (3, 20)] {
            let image = padded(32, (5, 5), visible);
            assert_eq!(crop_transparent_padding(image.clone()), image);
        }
    }
}
