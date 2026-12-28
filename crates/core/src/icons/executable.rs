//! Icon extraction from Win32 executables.

#[cfg(windows)]
mod shell;

use super::Icon;
use std::path::Path;

/// Icon of an executable, or `None` if it cannot be read, for example because its drive is not
/// connected. Only Windows can extract icons.
#[cfg_attr(
    not(windows),
    expect(unused_variables, reason = "Only used on Windows")
)]
pub(super) fn extract_icon(path: &Path) -> Option<Icon> {
    cfg_select! {
        windows => {
            shell::icon_of(path)
                .inspect_err(|e| tracing::debug!("Failed to read the icon of {path:?}: {e}"))
                .ok()
        }
        _ => { None }
    }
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
