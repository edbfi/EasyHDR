//! Icon extraction from Win32 executables.

#[cfg(windows)]
mod shell;

use std::path::Path;

/// Icon of an executable as 32x32 RGBA, or a placeholder if it has no usable icon.
///
/// Always `None` on platforms other than Windows.
#[cfg(windows)]
pub fn extract_icon_from_exe(path: &Path) -> Option<Vec<u8>> {
    let icon = shell::icon_of(path).unwrap_or_else(|e| {
        tracing::warn!("Using a placeholder for the icon of {path:?}: {e}");
        super::rgba_icon::placeholder()
    });
    Some(icon)
}

/// Icon of an executable, which only Windows can extract.
#[cfg(not(windows))]
pub fn extract_icon_from_exe(_path: &Path) -> Option<Vec<u8>> {
    None
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::utils::rgba_icon;

    #[test]
    fn missing_files_get_the_placeholder() {
        let icon = extract_icon_from_exe(Path::new("C:\\NonExistent\\app.exe"));
        assert_eq!(icon, Some(rgba_icon::placeholder()));
    }

    #[test]
    fn executables_have_their_own_icon() {
        let icon = extract_icon_from_exe(Path::new("C:\\Windows\\explorer.exe"))
            .expect("Windows always returns an icon");
        assert_eq!(icon.len(), rgba_icon::BYTES);
        assert_ne!(icon, rgba_icon::placeholder());
    }
}
