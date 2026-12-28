//! Icons in the resources of an executable.
//!
//! Reads the file itself, because the icons that Windows gives out can come from a cache, which does
//! not notice an update of the program.

use crate::icons::Icon;
use image::{DynamicImage, ImageFormat, ImageReader, ImageResult, Limits, RgbaImage};
use object::LittleEndian as LE;
use object::pe::{
    IMAGE_DIRECTORY_ENTRY_RESOURCE, IMAGE_NT_OPTIONAL_HDR32_MAGIC, ImageDosHeader,
    ImageNtHeaders32, ImageNtHeaders64, ImageResourceDataEntry, ImageResourceDirectory,
    ImageResourceDirectoryEntry, RT_GROUP_ICON, RT_ICON,
};
use object::read::pe::{ImageNtHeaders, SectionTable, optional_header_magic};
use object::read::{ReadCache, ReadRef};
use std::io::{Cursor, Read, Seek};

/// Larger ones are not icons
const MAX_BYTES: u32 = 10_000_000;

/// Width and height of the largest image to decode. Icons have up to 256 pixels, but a small PNG can
/// claim to have billions.
const MAX_SIZE: u32 = 1024;

/// Memory for decoding an image, which is enough for [`MAX_SIZE`]
const MAX_MEMORY: u64 = 16 << 20;

/// An image in a group of icons. It starts with width, height, number of colors, a reserved byte,
/// color planes and bits per pixel, as in an icon file, and ends with the ID of its data.
type GroupEntry = [u8; 14];

/// The first icon of an executable, which is the one that Windows shows
pub(super) fn first_icon(file: impl Read + Seek) -> Option<Icon> {
    let file = ReadCache::new(file);
    let resources = if optional_header_magic(&file).ok()? == IMAGE_NT_OPTIONAL_HDR32_MAGIC {
        Resources::find::<ImageNtHeaders32>(&file)
    } else {
        Resources::find::<ImageNtHeaders64>(&file)
    }?;
    let group = resources.data(*resources.of_type(RT_GROUP_ICON)?.first()?)?;
    let best = best_image(group)?;
    let id = u32::from(u16::from_le_bytes([best[12], best[13]]));
    let mut images = resources.of_type(RT_ICON)?.iter();
    let image = resources.data(*images.find(|image| image.name_or_id.get(LE) == id)?)?;
    Some(Icon::from_image(&decode(best, image)?)).filter(Icon::is_visible)
}

/// The resources of an executable, a tree of types, names and languages
///
/// Only reads what is asked for, because programs can be very large.
struct Resources<'data, R> {
    file: R,
    sections: SectionTable<'data>,
    /// Where the tree starts, which is what the offsets in it refer to
    start: u64,
}

impl<'data, R: ReadRef<'data>> Resources<'data, R> {
    fn find<Headers: ImageNtHeaders>(file: R) -> Option<Self> {
        let mut offset = ImageDosHeader::parse(file).ok()?.nt_headers_offset().into();
        let (headers, directories) = Headers::parse(file, &mut offset).ok()?;
        let sections = headers.sections(file, offset).ok()?;
        let directory = directories.get(IMAGE_DIRECTORY_ENTRY_RESOURCE)?;
        let (start, _) = directory.file_range(&sections).ok()?;
        Some(Self {
            file,
            sections,
            start: start.into(),
        })
    }

    fn table(&self, offset: u32) -> Option<&'data [ImageResourceDirectoryEntry]> {
        let mut offset = self.start + u64::from(offset);
        let header: &ImageResourceDirectory = self.file.read(&mut offset).ok()?;
        let named = header.number_of_named_entries.get(LE);
        let count = usize::from(named) + usize::from(header.number_of_id_entries.get(LE));
        self.file.read_slice(&mut offset, count).ok()
    }

    fn of_type(&self, id: u16) -> Option<&'data [ImageResourceDirectoryEntry]> {
        let mut types = self.table(0)?.iter();
        let resources = types.find(|entry| entry.name_or_id.get(LE) == u32::from(id))?;
        self.table(resources.data_offset())
    }

    /// The data of a resource, in the first language
    fn data(&self, resource: ImageResourceDirectoryEntry) -> Option<&'data [u8]> {
        let language = self.table(resource.data_offset())?.first()?;
        let entry = self.start + u64::from(language.data_offset());
        let entry: &ImageResourceDataEntry = self.file.read_at(entry).ok()?;
        let size = entry.size.get(LE);
        let address = entry.offset_to_data.get(LE);
        let (start, available) = self.sections.pe_file_range_at(address)?;
        if size > available.min(MAX_BYTES) {
            return None;
        }
        self.file.read_bytes_at(start.into(), size.into()).ok()
    }
}

/// The smallest image that does not have to be enlarged, or else the largest, in the most colors.
/// Of equal ones, Windows takes the first.
fn best_image(group: &[u8]) -> Option<&GroupEntry> {
    let (header, images) = group.split_first_chunk::<6>()?;
    let count = u16::from_le_bytes([header[4], header[5]]);
    let (images, _) = images.as_chunks();
    let images = images.iter().take(count.into());
    images.rev().max_by_key(|image: &&GroupEntry| {
        // 0 stands for 256
        let width = u32::from(image[0].wrapping_sub(1)) + 1;
        let is_enough = width >= Icon::SIZE;
        let closeness = if is_enough { 256 - width } else { width };
        let bits_per_pixel = u16::from_le_bytes([image[6], image[7]]);
        (is_enough, closeness, bits_per_pixel)
    })
}

/// Decode an image as the only one in an icon file.
fn decode(entry: &GroupEntry, image: &[u8]) -> Option<RgbaImage> {
    const HEADER: [u8; 6] = [0, 0, 1, 0, 1, 0];
    const OFFSET: u32 = 22;

    let decoded = if image.starts_with(b"\x89PNG") {
        // As part of an icon file, it would have to have an alpha channel
        decode_as(ImageFormat::Png, image)
    } else {
        let image = with_one_transparency(image)?;
        let size = u32::try_from(image.len()).ok()?;
        let (size, offset) = (size.to_le_bytes(), OFFSET.to_le_bytes());
        let file = [&HEADER, &entry[..8], &size, &offset, &image].concat();
        decode_as(ImageFormat::Ico, &file)
    };
    decoded.map(DynamicImage::into_rgba8).ok()
}

fn decode_as(format: ImageFormat, image: &[u8]) -> ImageResult<DynamicImage> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIZE);
    limits.max_image_height = Some(MAX_SIZE);
    limits.max_alloc = Some(MAX_MEMORY);
    let mut reader = ImageReader::with_format(Cursor::new(image), format);
    reader.limits(limits);
    reader.decode()
}

/// Every bitmap has a mask, and one with 32 bits per pixel also an alpha channel. Windows only uses
/// the mask if the alpha channel is empty, but the decoder would apply both.
///
/// Leaves bitmaps alone that have more than the usual header in front of their pixels, and refuses
/// those that are larger than an icon can be. Only a PNG may have up to [`MAX_SIZE`] pixels.
fn with_one_transparency(image: &[u8]) -> Option<Vec<u8>> {
    const HEADER_BYTES: usize = 40;
    const UNCOMPRESSED: u32 = 0;

    let mut image = image.to_vec();
    let (header, rest) = image.split_first_chunk_mut::<HEADER_BYTES>()?;
    let (fields, _) = header.as_chunks();
    let field = |index: usize| u32::from_le_bytes(fields[index]);
    // The height includes the mask
    let (width, height, bits_per_pixel) = (field(1), field(2) / 2, field(3) >> 16);
    if width > 256 || height > 256 {
        return None;
    }
    let is_usual = field(0) as usize == HEADER_BYTES && field(4) == UNCOMPRESSED;
    if is_usual && bits_per_pixel == 32 {
        let length = (width * height * 4) as usize;
        let (pixels, _) = rest.get_mut(..length)?.as_chunks_mut::<4>();
        if pixels.iter().any(|pixel| pixel[3] > 0) {
            image.truncate(HEADER_BYTES + length);
        } else {
            for pixel in pixels {
                pixel[3] = 255;
            }
        }
    }
    Some(image)
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Entry for an image of this size, with an ID to tell them apart
    fn entry(size: u8, bits_per_pixel: u8, id: u8) -> GroupEntry {
        let mut entry = [0; 14];
        entry[..2].fill(size);
        entry[6] = bits_per_pixel;
        entry[12] = id;
        entry
    }

    /// A group of these entries, and something after it
    fn group(entries: &[GroupEntry]) -> Vec<u8> {
        let count = u8::try_from(entries.len()).unwrap();
        [&[0, 0, 1, 0, count, 0], entries.as_flattened(), &[0; 28]].concat()
    }

    #[test]
    fn the_image_that_loses_least_is_taken() {
        for (images, best) in [
            // Enough pixels come first, then the closest size, then colors
            (&[(16, 32), (48, 32), (32, 8), (0, 32)][..], 2),
            (&[(16, 32), (0, 32), (48, 4)], 2),
            (&[(32, 4), (32, 32), (32, 8)], 1),
            // Of equal ones the first
            (&[(16, 8), (32, 8), (32, 8)], 1),
            // The largest, if all are too small
            (&[(16, 32), (24, 8)], 1),
        ] {
            let entries = images.iter().zip(0..);
            let entries = entries.map(|(&(size, bits), id)| entry(size, bits, id));
            let group = group(&entries.collect::<Vec<_>>());
            assert_eq!(best_image(&group).unwrap()[12], best, "{images:?}");
        }
        assert_eq!(best_image(&group(&[])), None);
    }

    /// One of 439 KB took 18 seconds and 2 GB.
    #[test]
    fn only_images_of_a_reasonable_size_are_decoded() {
        for (size, is_decoded) in [(MAX_SIZE, true), (MAX_SIZE + 1, false)] {
            for (width, height) in [(size, 1), (1, size)] {
                let mut png = Cursor::new(Vec::new());
                let image = RgbaImage::new(width, height);
                image.write_to(&mut png, ImageFormat::Png).unwrap();
                let image = decode(&entry(0, 32, 0), png.get_ref());
                assert_eq!(image.is_some(), is_decoded, "{width}x{height}");
            }
        }
    }

    /// Alpha values of a decoded bitmap of 2x2 pixels, whose mask hides the left column
    fn decoded_alpha(alpha: [u8; 4]) -> Vec<u8> {
        let mut image = vec![0; 40];
        for (field, value) in [(0, 40), (4, 2), (8, 4), (12, 1), (14, 32)] {
            image[field] = value;
        }
        image.extend(alpha.iter().flat_map(|&alpha| [1, 2, 3, alpha]));
        image.extend([0b1000_0000, 0, 0, 0].repeat(2));
        let image = decode(&entry(2, 32, 0), &image).unwrap();
        image.pixels().map(|pixel| pixel[3]).collect()
    }

    #[test]
    fn the_mask_only_counts_without_an_alpha_channel() {
        // The bottom row comes first
        assert_eq!(decoded_alpha([10, 20, 30, 40]), [30, 40, 10, 20]);
        assert_eq!(decoded_alpha([0; 4]), [0, 255, 0, 255]);
    }
}
