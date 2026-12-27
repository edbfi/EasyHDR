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
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };
    use windows::core::{HSTRING, PCWSTR, w};

    // The common combinations of language and code page
    const QUERIES: [PCWSTR; 3] = [
        w!("\\StringFileInfo\\040904B0\\FileDescription"), // US English, Unicode
        w!("\\StringFileInfo\\040904E4\\FileDescription"), // US English, Windows-1252
        w!("\\StringFileInfo\\000004B0\\FileDescription"), // Language neutral, Unicode
    ];

    let path = HSTRING::from(path);
    // SAFETY: `path` is null-terminated.
    let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
    if size == 0 {
        return None;
    }
    let mut info = vec![0u8; size as usize];
    // SAFETY: `path` is null-terminated, and `info` has room for `size` bytes.
    unsafe { GetFileVersionInfoW(&path, None, size, info.as_mut_ptr().cast()) }.ok()?;

    QUERIES.into_iter().find_map(|query| {
        let mut value = std::ptr::null_mut();
        let mut length = 0;
        // SAFETY: `info` holds complete version information, and `query` is null-terminated.
        let found =
            unsafe { VerQueryValueW(info.as_ptr().cast(), query, &raw mut value, &raw mut length) };
        if !found.as_bool() || value.is_null() || length == 0 {
            return None;
        }

        // SAFETY: for strings, `value` points to `length` UTF-16 units inside `info`.
        let text = unsafe { std::slice::from_raw_parts(value.cast::<u16>(), length as usize) };
        let text = text.split(|&unit| unit == 0).next()?;
        String::from_utf16(text)
            .ok()
            .filter(|text| !text.is_empty())
    })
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
        assert_eq!(name, "Windows Explorer");
    }
}
