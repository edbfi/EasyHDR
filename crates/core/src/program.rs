//! Recognizes programs by their executable: what they are called, and what their processes are.

mod version_info;

use crate::config::Win32App;
use std::path::{Path, PathBuf};
use thiserror::Error;
use uuid::Uuid;

/// The file cannot be added as an application
#[derive(Debug, Error)]
#[error("{problem}: {}", path.display())]
pub struct InvalidProgram {
    problem: &'static str,
    path: PathBuf,
}

/// Create an enabled entry for an executable, named after its version information.
pub fn recognize(exe_path: impl Into<PathBuf>) -> Result<Win32App, InvalidProgram> {
    let exe_path = exe_path.into();
    let invalid = |problem| InvalidProgram {
        problem,
        path: exe_path.clone(),
    };

    if !exe_path.exists() {
        return Err(invalid("Executable path does not exist"));
    }
    if !exe_path.is_file() {
        return Err(invalid("Path is not a file"));
    }
    let process_name =
        process_name(&exe_path).ok_or_else(|| invalid("Failed to extract filename from path"))?;

    Ok(Win32App {
        id: Uuid::new_v4(),
        display_name: display_name(&exe_path),
        process_name,
        enabled: true,
        exe_path,
    })
}

/// Name of the processes that run an executable: its file name in lowercase, without extension.
pub fn process_name(exe_path: &Path) -> Option<String> {
    Some(exe_path.file_stem()?.to_str()?.to_lowercase())
}

/// `FileDescription` of an executable, or its file name without extension
fn display_name(exe_path: &Path) -> String {
    version_info::file_description(exe_path).unwrap_or_else(|| {
        exe_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("Unknown Application")
            .to_string()
    })
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn missing_files_and_directories_are_rejected() {
        let missing = recognize("C:\\NonExistent\\app.exe").unwrap_err();
        assert!(missing.to_string().contains("does not exist"));

        let dir = tempfile::tempdir().unwrap();
        let directory = recognize(dir.path()).unwrap_err();
        assert!(directory.to_string().contains("not a file"));
    }

    #[test]
    fn the_process_is_named_after_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let exe_path = dir.path().join("My Game.EXE");
        std::fs::write(&exe_path, "").unwrap();

        let app = recognize(&exe_path).unwrap();
        assert_eq!(app.process_name, "my game");
        assert_eq!(app.display_name, "My Game");
        assert_eq!(app.exe_path, exe_path);
        assert!(app.enabled);
        assert_ne!(app.id, recognize(&exe_path).unwrap().id);
    }

    #[test]
    fn files_without_version_info_are_named_after_the_file() {
        for name in ["MyApp.exe", "MyApp"] {
            assert_eq!(display_name(Path::new(name)), "MyApp");
        }
        assert_eq!(display_name(Path::new("")), "Unknown Application");
    }

    #[cfg(windows)]
    #[test]
    fn executables_are_named_after_their_description() {
        let name = display_name(Path::new("C:\\Windows\\explorer.exe"));
        // "Windows Explorer" in English; other languages have their own name for it
        assert!(
            !["explorer", "Unknown Application"].contains(&name.as_str()),
            "{name}"
        );
    }
}
