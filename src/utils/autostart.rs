//! Auto-start with Windows, through the `Run` key of the current user.

use crate::error::Result;

#[cfg(windows)]
use {
    crate::error::EasyHdrError,
    std::io,
    tracing::info,
    winreg::RegKey,
    winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE},
};

#[cfg(windows)]
const RUN_KEY_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Tests use their own entry, to leave the one of an installed `EasyHDR` alone.
#[cfg(windows)]
const APP_NAME: &str = if cfg!(test) {
    "EasyHDR-test"
} else {
    "EasyHDR"
};

/// Auto-start manager for Windows registry operations
pub struct AutoStartManager;

#[cfg(windows)]
impl AutoStartManager {
    /// Whether the registry entry exists
    pub fn is_enabled() -> Result<bool> {
        match run_key(KEY_READ)?.get_value::<String, _>(APP_NAME) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(config_error("Failed to check auto-start status", &e)),
        }
    }

    /// Start the current executable with Windows.
    pub fn enable() -> Result<()> {
        let exe_path = std::env::current_exe()
            .map_err(|e| config_error("Failed to determine application location", &e))?;
        // Unquoted, Windows would split a path like C:\Program Files\EasyHDR at the space
        let command = format!("\"{}\"", exe_path.display());

        run_key(KEY_WRITE)?
            .set_value(APP_NAME, &command)
            .map_err(|e| {
                config_error(
                    "Failed to enable auto-start. Please check your permissions",
                    &e,
                )
            })?;
        info!("Auto-start runs {command}");
        Ok(())
    }

    /// Remove the registry entry, if there is one.
    pub fn disable() -> Result<()> {
        match run_key(KEY_WRITE)?.delete_value(APP_NAME) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(config_error(
                "Failed to disable auto-start. Please check your permissions",
                &e,
            )),
            _ => Ok(()),
        }
    }
}

#[cfg(windows)]
fn run_key(access: u32) -> Result<RegKey> {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(RUN_KEY_PATH, access)
        .map_err(|e| {
            config_error(
                "Failed to access Windows auto-start registry. Please check your permissions",
                &e,
            )
        })
}

#[cfg(windows)]
fn config_error(problem: &str, cause: &io::Error) -> EasyHdrError {
    EasyHdrError::ConfigError(format!("{problem}: {cause}").into())
}

/// Stubs: only Windows has auto-start
#[cfg(not(windows))]
impl AutoStartManager {
    /// Always `false`
    pub fn is_enabled() -> Result<bool> {
        Ok(false)
    }

    /// Does nothing
    pub fn enable() -> Result<()> {
        Ok(())
    }

    /// Does nothing
    pub fn disable() -> Result<()> {
        Ok(())
    }
}

#[cfg(all(test, windows))]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// One test, because tests run in parallel and there is only one registry entry.
    #[test]
    fn enable_and_disable_are_idempotent() {
        for _ in 0..2 {
            AutoStartManager::disable().unwrap();
            assert!(!AutoStartManager::is_enabled().unwrap());
        }
        for _ in 0..2 {
            AutoStartManager::enable().unwrap();
            assert!(AutoStartManager::is_enabled().unwrap());
        }

        let command: String = run_key(KEY_READ).unwrap().get_value(APP_NAME).unwrap();
        let exe_path = std::env::current_exe().unwrap();
        assert_eq!(command, format!("\"{}\"", exe_path.display()));

        AutoStartManager::disable().unwrap();
        assert!(!AutoStartManager::is_enabled().unwrap());
    }
}
