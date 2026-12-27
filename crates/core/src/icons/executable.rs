//! Icon extraction from Win32 executables.

#[cfg(windows)]
mod shell;

use super::Icon;
use std::path::Path;
use tracing::warn;

/// Icon of an executable, or `None` if it cannot be read, for example because its drive is not
/// connected. Only Windows can extract icons.
pub(super) fn extract_icon(path: &Path) -> Option<Icon> {
    let icon = cfg_select! {
        windows => { shell::icon_of(path) }
        _ => { Err::<Icon, _>("not supported on this platform") }
    };
    icon.inspect_err(|e| warn!("Failed to read the icon of {path:?}: {e}"))
        .ok()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn missing_files_have_no_icon() {
        assert_eq!(extract_icon(Path::new("C:\\NonExistent\\app.exe")), None);
    }

    #[test]
    fn executables_have_an_icon() {
        assert!(extract_icon(Path::new("C:\\Windows\\explorer.exe")).is_some());
    }
}
