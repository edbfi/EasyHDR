//! The version information of an executable.

use std::path::Path;
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::core::HSTRING;

/// Version information as Windows read it from a file.
///
/// Not made from other bytes, because Windows trusts the lengths in it. Reading needs `&mut`,
/// because Windows converts the text of 16-bit programs in the spare room of the block.
///
/// Made of `u32`, because Windows expects the block to be aligned like that.
pub struct VersionInfo(Vec<u32>);

impl VersionInfo {
    /// Read the version information of a file, if it has any.
    pub fn read(path: &Path) -> Option<Self> {
        let path = HSTRING::from(path);
        // SAFETY: `path` is null-terminated.
        let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
        if size == 0 {
            return None;
        }
        let mut info = vec![0; (size as usize).div_ceil(size_of::<u32>())];
        // SAFETY: `path` is null-terminated, and `info` has room for `size` bytes. Windows writes
        // no more, even if the file has more to say by now.
        unsafe { GetFileVersionInfoW(&path, None, size, info.as_mut_ptr().cast()) }.ok()?;
        // The block starts with its own length, which Windows trusts later
        let length = info[0] & 0xFFFF;
        (length <= size).then_some(Self(info))
    }

    /// Pairs of language and code page that there should be text for
    pub fn translations(&mut self) -> Vec<[u16; 2]> {
        let listed = self.query("\\VarFileInfo\\Translation", size_of::<u8>());
        let (listed, _) = listed.unwrap_or_default().as_chunks();
        listed
            .iter()
            .map(|&[a, b, c, d]| [u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])])
            .collect()
    }

    /// Text such as the `FileDescription`, for a pair of language and code page
    pub fn text(&mut self, [language, code_page]: [u16; 2], name: &str) -> Option<String> {
        let key = format!("\\StringFileInfo\\{language:04X}{code_page:04X}\\{name}");
        let (text, _) = self.query(&key, size_of::<u16>())?.as_chunks::<2>();
        let text = text.split(|unit| *unit == [0, 0]).next()?;
        String::from_utf16le(text.as_flattened()).ok()
    }

    /// Look up a value. Windows gives the length of text in UTF-16 units, but of other values in
    /// bytes, so it is multiplied by `unit_size`.
    fn query(&mut self, key: &str, unit_size: usize) -> Option<&[u8]> {
        let Self(info) = self;
        let mut value = std::ptr::null_mut();
        let mut length = 0;
        // SAFETY: Windows wrote `info` itself, and it is at least as long as it says at its start,
        // see `read`. Whatever else a malformed file says is for Windows to check. Nothing else
        // borrows `info` while Windows may write to it, and `key` becomes null-terminated.
        let found = unsafe {
            VerQueryValueW(
                info.as_mut_ptr().cast_const().cast(),
                &HSTRING::from(key),
                &raw mut value,
                &raw mut length,
            )
        };
        if !found.as_bool() {
            return None;
        }

        // `value` points into `info`. A malformed file can make it too long, so it only serves as an
        // offset.
        let start = value.addr().checked_sub(info.as_ptr().addr())?;
        bytemuck::cast_slice(info).get(start..start.checked_add(length as usize * unit_size)?)
    }
}
