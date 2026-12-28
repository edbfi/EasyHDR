//! The description in the version information of an executable.

use std::path::Path;

#[cfg(not(windows))]
pub(super) fn file_description(_path: &Path) -> Option<String> {
    None
}

/// `FileDescription` of an executable, in English if there is a choice
///
/// The property `System.FileDescription` of the Windows Runtime would need no `unsafe`, but it
/// prefers another language, and cannot be read for hidden files.
#[cfg(windows)]
#[expect(unsafe_code, reason = "Windows FFI for version info extraction")]
pub(super) fn file_description(path: &Path) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW};
    use windows::core::HSTRING;

    // Tried before the languages that the file lists: US English as Unicode and Windows-1252, and
    // language neutral
    const PREFERRED_LANGUAGES: [[u16; 2]; 3] =
        [[0x0409, 0x04B0], [0x0409, 0x04E4], [0x0000, 0x04B0]];

    let path = HSTRING::from(path);
    // SAFETY: `path` is null-terminated.
    let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
    if size == 0 {
        return None;
    }
    let mut info = vec![0u8; size as usize];
    // SAFETY: `path` is null-terminated, and `info` has room for `size` bytes.
    unsafe { GetFileVersionInfoW(&path, None, size, info.as_mut_ptr().cast()) }.ok()?;

    // Pairs of language and code page
    let listed = query(&info, "\\VarFileInfo\\Translation", size_of::<u8>()).unwrap_or_default();
    let (listed, _) = listed.as_chunks();
    let listed = listed
        .iter()
        .map(|&[a, b, c, d]| [u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])]);

    PREFERRED_LANGUAGES
        .into_iter()
        .chain(listed)
        .find_map(|[language, code_page]| {
            let key = format!("\\StringFileInfo\\{language:04X}{code_page:04X}\\FileDescription");
            let (text, _) = query(&info, &key, size_of::<u16>())?.as_chunks::<2>();
            let text = text.split(|unit| *unit == [0, 0]).next()?;
            let text = String::from_utf16le(text.as_flattened()).ok()?;
            // Some programs have a description of nothing but spaces, or pad it with them
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_string())
        })
}

/// Look up a value. Windows gives the length of text in UTF-16 units, but of other values in bytes,
/// so it is multiplied by `unit_size`.
#[cfg(windows)]
#[expect(unsafe_code, reason = "Windows FFI for version info extraction")]
fn query<'a>(info: &'a [u8], key: &str, unit_size: usize) -> Option<&'a [u8]> {
    use windows::Win32::Storage::FileSystem::VerQueryValueW;
    use windows::core::HSTRING;

    let mut value = std::ptr::null_mut();
    let mut length = 0;
    // SAFETY: `info` holds complete version information, and `key` becomes null-terminated.
    let found = unsafe {
        VerQueryValueW(
            info.as_ptr().cast(),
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
    info.get(start..start.checked_add(length as usize * unit_size)?)
}
