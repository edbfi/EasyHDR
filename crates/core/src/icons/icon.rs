//! The one format that icons have in memory: 32x32 pixels, 8-bit RGBA.

use image::imageops::{self, FilterType};
use image::{ImageFormat, ImageResult, RgbaImage};
use std::fmt;
use std::io::Cursor;
use std::sync::Arc;

/// An icon of 32x32 pixels, cheap to clone
#[derive(Clone, PartialEq, Eq)]
pub struct Icon(Arc<[u8; Icon::BYTES]>);

impl Icon {
    /// Width and height in pixels
    pub const SIZE: u32 = 32;

    /// Length of the pixel data
    pub const BYTES: usize = (Self::SIZE * Self::SIZE * 4) as usize;

    /// Use pixel data, unless its length is wrong.
    pub fn from_rgba(rgba: &[u8]) -> Option<Self> {
        rgba.try_into().ok().map(|rgba| Self(Arc::new(rgba)))
    }

    /// Scale an image to the icon size.
    pub fn from_image(image: &RgbaImage) -> Self {
        let scaled;
        let image = if image.dimensions() == (Self::SIZE, Self::SIZE) {
            image
        } else {
            scaled = imageops::resize(image, Self::SIZE, Self::SIZE, FilterType::Lanczos3);
            &scaled
        };
        Self::from_rgba(image).expect("the image has the size of an icon")
    }

    /// Gray square with a border, for applications whose icon cannot be loaded
    pub fn placeholder() -> Self {
        const BORDER: image::Rgba<u8> = image::Rgba([64, 64, 64, 255]);
        const INTERIOR: image::Rgba<u8> = image::Rgba([128, 128, 128, 255]);

        let is_edge = |position| position == 0 || position == Self::SIZE - 1;
        Self::from_image(&RgbaImage::from_fn(Self::SIZE, Self::SIZE, |x, y| {
            if is_edge(x) || is_edge(y) {
                BORDER
            } else {
                INTERIOR
            }
        }))
    }

    /// The pixels, row by row
    pub fn as_rgba(&self) -> &[u8; Self::BYTES] {
        &self.0
    }

    pub(super) fn from_png(png: &[u8]) -> ImageResult<Self> {
        let image = image::load_from_memory_with_format(png, ImageFormat::Png)?;
        Ok(Self::from_image(&image.into_rgba8()))
    }

    pub(super) fn to_png(&self) -> ImageResult<Vec<u8>> {
        let mut png = Cursor::new(Vec::new());
        image::write_buffer_with_format(
            &mut png,
            self.as_rgba(),
            Self::SIZE,
            Self::SIZE,
            image::ExtendedColorType::Rgba8,
            ImageFormat::Png,
        )?;
        Ok(png.into_inner())
    }
}

/// Without the pixels, which would fill several screens
impl fmt::Debug for Icon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Icon").finish_non_exhaustive()
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn placeholder_is_an_opaque_square_with_a_border() {
        let icon = Icon::placeholder();
        let (pixels, _) = icon.as_rgba().as_chunks::<4>();
        let pixel = |x: usize, y: usize| pixels[y * 32 + x];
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
            let icon = Icon::from_image(&RgbaImage::from_pixel(size, size, color));
            let (pixels, _) = icon.as_rgba().as_chunks();
            assert!(pixels.iter().all(|pixel| *pixel == color.0));
        }
    }

    #[test]
    fn pixel_data_of_another_size_is_no_icon() {
        for length in [0, 100, 5000] {
            assert_eq!(Icon::from_rgba(&vec![0; length]), None);
        }
    }

    proptest! {
        #[test]
        fn png_round_trip_is_lossless(rgba in prop::collection::vec(any::<u8>(), Icon::BYTES)) {
            let icon = Icon::from_rgba(&rgba).unwrap();
            prop_assert_eq!(Icon::from_png(&icon.to_png().unwrap()).unwrap(), icon);
        }
    }
}
