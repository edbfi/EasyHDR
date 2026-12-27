//! Icon extraction from Win32 executables.

#[cfg(windows)]
mod shell;

use super::Icon;
use std::path::Path;

/// Icon of an executable, or a placeholder if it has no usable icon.
#[cfg(windows)]
pub(super) fn extract_icon(path: &Path) -> Icon {
    shell::icon_of(path).unwrap_or_else(|e| {
        tracing::warn!("Using a placeholder for the icon of {path:?}: {e}");
        Icon::placeholder()
    })
}

/// Always the placeholder: only Windows can extract icons.
#[cfg(not(windows))]
pub(super) fn extract_icon(_path: &Path) -> Icon {
    Icon::placeholder()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn missing_files_get_the_placeholder() {
        let icon = extract_icon(Path::new("C:\\NonExistent\\app.exe"));
        assert_eq!(icon, Icon::placeholder());
    }

    #[test]
    fn executables_have_their_own_icon() {
        let icon = extract_icon(Path::new("C:\\Windows\\explorer.exe"));
        assert_ne!(icon, Icon::placeholder());
    }
}
