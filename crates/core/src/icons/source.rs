//! Where icons come from: the programs and Store apps themselves.

mod executable;

use super::Icon;
use crate::config::UwpApp;
use std::env;
use std::fs::File;
use std::path::{Path, PathBuf};
use tracing::debug;
use uuid::Uuid;

/// Icon of an executable, or `None` if it cannot be read, for example because its drive is not
/// connected
///
/// Does not ask Windows, which would be another way to wait for something on the GUI thread.
pub(super) fn of_program(exe_path: &Path) -> Option<Icon> {
    let file = File::open(exe_path)
        .inspect_err(|e| debug!("Failed to read the icon of {exe_path:?}: {e}"))
        .ok()?;
    let icon = executable::first_icon(file).or_else(|| of_windows_program(exe_path));
    if icon.is_none() {
        debug!("{exe_path:?} has no icon");
    }
    icon
}

/// Windows keeps the resources of some of its own programs, such as Remote Desktop, in other files.
fn of_windows_program(exe_path: &Path) -> Option<Icon> {
    let windows = PathBuf::from(env::var_os("SystemRoot")?);
    let is_inside = |directory: &Path| directory.as_os_str().eq_ignore_ascii_case(&windows);
    if !exe_path.ancestors().any(is_inside) {
        return None;
    }
    let file = windows
        .join("SystemResources")
        .join(exe_path.file_name()?)
        .with_added_extension("mun");
    executable::first_icon(File::open(file).ok()?)
}

/// Icons of Store apps, by the ID of the application. Those that cannot be read are missing.
///
/// Takes hundreds of milliseconds, unless there are no `apps`. Only Windows has them.
#[cfg_attr(
    not(windows),
    expect(unused_variables, reason = "Only used on Windows")
)]
pub(super) fn of_store_apps(apps: &[&UwpApp]) -> Vec<(Uuid, Icon)> {
    cfg_select! {
        windows => {
            if apps.is_empty() {
                return Vec::new();
            }
            let packages = crate::uwp::enumerate_packages().unwrap_or_else(|e| {
                tracing::warn!(
                    "The icons of Store apps are missing, because the packages cannot be listed: {e}"
                );
                Vec::new()
            });
            let icon = |app: &UwpApp| {
                packages
                    .iter()
                    .find(|package| package.package_family_name == app.package_family_name)?
                    .load_logo()
            };
            apps.iter()
                .filter_map(|app| {
                    let icon = icon(app);
                    if icon.is_none() {
                        debug!("No icon found for {}", app.display_name);
                    }
                    Some((app.id, icon?))
                })
                .collect()
        }
        _ => { Vec::new() }
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn missing_files_and_other_files_have_no_icon() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.exe");
        assert_eq!(of_program(&path), None);
        for contents in ["", "MZ", "not a program"] {
            fs::write(&path, contents).unwrap();
            assert_eq!(of_program(&path), None);
        }
    }

    /// Windows itself would go on to give out the old one, also after a restart of the app.
    #[cfg(windows)]
    #[test]
    fn an_updated_program_has_a_new_icon() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.exe");
        let [old, new] = ["regedit.exe", "explorer.exe"].map(|name| {
            fs::copy(Path::new("C:\\Windows").join(name), &path).unwrap();
            of_program(&path).unwrap()
        });
        assert_ne!(old, new);
    }

    /// As it is while a program is downloaded or copied
    #[cfg(windows)]
    #[test]
    fn an_incomplete_program_has_no_icon() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.exe");
        let program = fs::read("C:\\Windows\\regedit.exe").unwrap();
        for part in 0..16 {
            fs::write(&path, &program[..program.len() * part / 64]).unwrap();
            assert_eq!(of_program(&path), None, "{part}/64");
        }
    }

    #[cfg(windows)]
    #[test]
    fn programs_of_windows_have_an_icon() {
        for name in ["mstsc.exe", "Taskmgr.exe"] {
            let path = Path::new("c:\\WINDOWS\\system32").join(name);
            assert!(of_program(&path).is_some(), "{name}");
        }
        // Has no icon, and only the name of a program that has one
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mstsc.exe");
        fs::copy("C:\\Windows\\System32\\svchost.exe", &path).unwrap();
        assert_eq!(of_program(&path), None);
    }

    /// It has a mask instead of an alpha channel. Such icons used to be invisible.
    #[cfg(windows)]
    #[test]
    fn icons_without_an_alpha_channel_are_visible() {
        let icon = of_program(Path::new("C:\\Windows\\System32\\certutil.exe")).unwrap();
        let (pixels, _) = icon.as_rgba().as_chunks::<4>();
        assert!(pixels.iter().any(|pixel| pixel[3] == 255));
        assert!(pixels.iter().any(|pixel| pixel[3] == 0));
    }
}
