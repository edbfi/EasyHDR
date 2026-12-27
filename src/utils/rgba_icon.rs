//! The one format that icons have in memory: 32x32 pixels, 8-bit RGBA.

use image::RgbaImage;
use image::imageops::{self, FilterType};

/// Width and height in pixels
pub(crate) const SIZE: u32 = 32;

/// Length of the pixel data
pub(crate) const BYTES: usize = (SIZE * SIZE * 4) as usize;

/// Scale an image to the icon size.
pub(crate) fn from_image(image: RgbaImage) -> Vec<u8> {
    if image.dimensions() == (SIZE, SIZE) {
        return image.into_raw();
    }
    imageops::resize(&image, SIZE, SIZE, FilterType::Lanczos3).into_raw()
}

/// Gray square with a border, for apps whose icon cannot be loaded
#[cfg(any(windows, test))]
pub(crate) fn placeholder() -> Vec<u8> {
    const BORDER: image::Rgba<u8> = image::Rgba([64, 64, 64, 255]);
    const INTERIOR: image::Rgba<u8> = image::Rgba([128, 128, 128, 255]);

    RgbaImage::from_fn(SIZE, SIZE, |x, y| {
        let is_edge = |position| position == 0 || position == SIZE - 1;
        if is_edge(x) || is_edge(y) {
            BORDER
        } else {
            INTERIOR
        }
    })
    .into_raw()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_is_an_opaque_square_with_a_border() {
        let icon = placeholder();
        assert_eq!(icon.len(), BYTES);
        let pixel = |x: usize, y: usize| &icon[(y * 32 + x) * 4..][..4];
        for (x, y) in [(0, 0), (31, 5), (5, 31)] {
            assert_eq!(pixel(x, y), [64, 64, 64, 255]);
        }
        assert_eq!(pixel(1, 1), [128, 128, 128, 255]);
        assert_eq!(pixel(30, 30), [128, 128, 128, 255]);
    }

    #[test]
    fn images_are_scaled_to_the_icon_size() {
        let color = image::Rgba([10, 20, 30, 255]);
        for size in [1, 32, 48] {
            let icon = from_image(RgbaImage::from_pixel(size, size, color));
            assert_eq!(icon.len(), BYTES);
            assert!(icon.as_chunks().0.iter().all(|pixel| *pixel == color.0));
        }
    }
}
