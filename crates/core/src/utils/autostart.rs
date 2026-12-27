//! Auto-start with Windows, through the `Run` key of the current user.

use crate::error::Result;

cfg_select! {
    windows => {
        use crate::error::EasyHdrError;
        use std::io;
        use tracing::info;
        use winreg::RegKey;
        use winreg::enums::{HKEY_CURRENT_USER, KEY_WRITE};

        const RUN_KEY_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

        /// Tests use their own entry, to leave the one of an installed `EasyHDR` alone.
        const APP_NAME: &str = if cfg!(test) {
            "EasyHDR-test"
        } else {
            "EasyHDR"
        };

        /// Start the current executable with Windows.
        pub fn enable() -> Result<()> {
            let exe_path = std::env::current_exe()
                .map_err(|e| error("Failed to determine application location", &e))?;
            // Unquoted, Windows would split a path like C:\Program Files\EasyHDR at the space
            let command = format!("\"{}\"", exe_path.display());

            run_key(KEY_WRITE)?
                .set_value(APP_NAME, &command)
                .map_err(|e| {
                    error("Failed to enable auto-start. Please check your permissions", &e)
                })?;
            info!("Auto-start runs {command}");
            Ok(())
        }

        /// No longer start with Windows.
        pub fn disable() -> Result<()> {
            match run_key(KEY_WRITE)?.delete_value(APP_NAME) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(error(
                    "Failed to disable auto-start. Please check your permissions",
                    &e,
                )),
                _ => Ok(()),
            }
        }

        fn run_key(access: u32) -> Result<RegKey> {
            RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey_with_flags(RUN_KEY_PATH, access)
                .map_err(|e| {
                    error(
                        "Failed to access Windows auto-start registry. Please check your permissions",
                        &e,
                    )
                })
        }

        fn error(problem: &str, cause: &io::Error) -> EasyHdrError {
            EasyHdrError::AutoStart(format!("{problem}: {cause}").into())
        }
    }
    _ => {
        /// Does nothing: only Windows has auto-start.
        pub fn enable() -> Result<()> {
            Ok(())
        }

        /// Does nothing: only Windows has auto-start.
        pub fn disable() -> Result<()> {
            Ok(())
        }
    }
}

#[cfg(all(test, windows))]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;
    use winreg::enums::KEY_READ;

    fn command() -> io::Result<String> {
        run_key(KEY_READ).unwrap().get_value(APP_NAME)
    }

    /// One test, because tests run in parallel and there is only one registry entry.
    #[test]
    fn enable_and_disable_are_idempotent() {
        for _ in 0..2 {
            disable().unwrap();
            assert_eq!(command().unwrap_err().kind(), io::ErrorKind::NotFound);
        }
        let exe_path = std::env::current_exe().unwrap();
        for _ in 0..2 {
            enable().unwrap();
            assert_eq!(command().unwrap(), format!("\"{}\"", exe_path.display()));
        }
        disable().unwrap();
        assert!(command().is_err());
    }
}
