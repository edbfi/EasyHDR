//! Error types, and what to tell the user about them.

use std::error::Error;
use std::path::PathBuf;
use thiserror::Error;
use uuid::Uuid;

/// Any cause of an error. Made from a message with `.into()`.
pub type BoxError = Box<dyn Error + Send + Sync>;

/// Icon cache errors
#[derive(Debug, Error)]
#[non_exhaustive]
#[expect(missing_docs, reason = "the fields are self-explanatory")]
pub enum IconCacheError {
    /// Failed to read cached icon file
    #[error("Failed to read cached icon for app {app_id} from {path}")]
    CacheReadError {
        app_id: Uuid,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    /// Failed to write cached icon file
    #[error("Failed to write cached icon for app {app_id} to {path}")]
    CacheWriteError {
        app_id: Uuid,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    /// PNG encoding failed
    #[error("Failed to encode icon to PNG for app {app_id}")]
    PngEncodingError {
        app_id: Uuid,
        #[source]
        source: image::ImageError,
    },

    /// PNG decoding failed
    #[error("Failed to decode PNG icon for app {app_id}")]
    PngDecodingError {
        app_id: Uuid,
        #[source]
        source: image::ImageError,
    },

    /// Failed to remove cached icon
    #[error("Failed to remove cached icon for app {app_id} at {path}")]
    IconRemovalFailed {
        app_id: Uuid,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// Main error type for `EasyHDR` application
///
/// Every variant says what failed, and its source, if there is one, says why.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum EasyHdrError {
    /// No display supports HDR
    #[error("HDR not supported on this display")]
    HdrNotSupported,

    /// Failed to read or switch the HDR mode of a display
    #[error("Failed to control HDR: {0}")]
    HdrControl(#[source] BoxError),

    /// Failed to list the running processes
    #[error("Process monitoring error: {0}")]
    ProcessMonitor(#[source] BoxError),

    /// The file cannot be added as an application
    #[error("{0}")]
    InvalidProgram(String),

    /// Failed to change whether the application starts with Windows
    #[error("Auto-start error: {0}")]
    AutoStart(#[source] BoxError),

    /// Failed to look for a newer version
    #[error("Update check error: {0}")]
    UpdateCheck(#[source] BoxError),

    /// Failed to show something: the window, the tray icon or a page in the browser
    #[error("User interface error: {0}")]
    Gui(#[source] BoxError),

    /// Failed to set up the log
    #[error("Logging error: {0}")]
    Logging(#[source] BoxError),

    /// Only one instance may control HDR
    #[error("Another instance of EasyHDR is already running")]
    AlreadyRunning,

    /// Windows API error
    #[cfg(windows)]
    #[error("Windows API error: {0}")]
    Windows(#[from] windows::core::Error),

    /// IO error
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    /// JSON serialization/deserialization error
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// Failed to enumerate UWP packages
    #[error("Failed to enumerate UWP packages: {0}")]
    UwpEnumeration(#[source] BoxError),

    /// Failed to look up the package of a process
    #[error("UWP process detection failed: {0}")]
    UwpDetection(#[source] BoxError),

    /// Windows returned a package name of an unknown format
    #[error("Invalid package name: {0:?}")]
    InvalidPackageName(String),

    /// Icon cache error
    #[error("Icon cache error: {0}")]
    IconCache(#[from] IconCacheError),
}

impl EasyHdrError {
    /// What went wrong, without the technical category that the error message starts with
    pub fn reason(&self) -> String {
        self.source()
            .map_or_else(|| self.to_string(), ToString::to_string)
    }

    /// Message for the dialog about a failed start, with hints on how to solve the problem
    pub fn startup_advice(&self) -> String {
        match self {
            Self::HdrControl(e) => format!(
                "Unable to control HDR:\n\n{e}\n\n\
                 Please ensure:\n\
                 - Your display drivers are up to date\n\
                 - HDR is enabled in Windows display settings\n\
                 - Your display is properly connected"
            ),
            #[cfg(windows)]
            Self::Windows(e) => format!(
                "A Windows API error occurred:\n\n{e}\n\n\
                 Please ensure your Windows installation is up to date."
            ),
            _ => self.reason(),
        }
    }
}

/// Result type alias for `EasyHDR` operations
pub type Result<T> = std::result::Result<T, EasyHdrError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_leaves_out_the_category() {
        let error = EasyHdrError::AutoStart("access is denied".into());
        assert_eq!(error.to_string(), "Auto-start error: access is denied");
        assert_eq!(error.reason(), "access is denied");

        let error = EasyHdrError::InvalidProgram("Path is not a file".to_string());
        assert_eq!(error.reason(), "Path is not a file");
    }

    #[test]
    fn the_startup_dialog_gives_the_reason() {
        let advice = EasyHdrError::HdrControl("rejected".into()).startup_advice();
        for part in ["rejected", "display drivers are up to date"] {
            assert!(advice.contains(part), "{advice}");
        }

        let advice = EasyHdrError::Gui("no tray".into()).startup_advice();
        assert_eq!(advice, "no tray");
    }
}
