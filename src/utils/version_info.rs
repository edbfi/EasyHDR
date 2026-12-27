//! Display names from the version information of executables.

use std::path::Path;

/// `FileDescription` of an executable, or its file name without extension.
pub fn extract_display_name_from_exe(path: &Path) -> String {
    file_description(path).unwrap_or_else(|| {
        path.file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("Unknown Application")
            .to_string()
    })
}

#[cfg(not(windows))]
fn file_description(_path: &Path) -> Option<String> {
    None
}

#[cfg(windows)]
#[expect(unsafe_code, reason = "Windows FFI for version info extraction")]
fn file_description(path: &Path) -> Option<String> {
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
    let listed = query(&info, "\\VarFileInfo\\Translation", Length::Bytes).unwrap_or_default();
    let (listed, _) = listed.as_chunks::<2>();

    PREFERRED_LANGUAGES
        .iter()
        .chain(listed)
        .find_map(|[language, code_page]| {
            let key = format!("\\StringFileInfo\\{language:04X}{code_page:04X}\\FileDescription");
            let text = query(&info, &key, Length::Utf16Units)?;
            let text = text.split(|&unit| unit == 0).next()?;
            String::from_utf16(text)
                .ok()
                .filter(|text| !text.is_empty())
        })
}

/// What Windows counts in the length of a value: bytes for binary values, but not for strings
#[cfg(windows)]
#[derive(Clone, Copy)]
enum Length {
    Bytes,
    Utf16Units,
}

/// Look up a value made of 16-bit units.
#[cfg(windows)]
#[expect(unsafe_code, reason = "Windows FFI for version info extraction")]
fn query(info: &[u8], key: &str, counted_in: Length) -> Option<Vec<u16>> {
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

    // `value` points into `info`. A malformed file can make it misaligned or too long, so it only
    // serves as an offset.
    let start = value.addr().checked_sub(info.as_ptr().addr())?;
    let byte_length = match counted_in {
        Length::Bytes => length as usize,
        Length::Utf16Units => length as usize * 2,
    };
    let (units, _) = info
        .get(start..start.checked_add(byte_length)?)?
        .as_chunks::<2>();
    Some(units.iter().copied().map(u16::from_ne_bytes).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_without_version_info_are_named_after_the_file() {
        for name in ["MyApp.exe", "MyApp"] {
            assert_eq!(extract_display_name_from_exe(Path::new(name)), "MyApp");
        }
        assert_eq!(
            extract_display_name_from_exe(Path::new("")),
            "Unknown Application"
        );
    }

    #[cfg(windows)]
    #[test]
    fn executables_are_named_after_their_description() {
        let name = extract_display_name_from_exe(Path::new("C:\\Windows\\explorer.exe"));
        // "Windows Explorer" in English; other languages have their own name for it
        assert!(
            !["explorer", "Unknown Application"].contains(&name.as_str()),
            "{name}"
        );
    }
}
