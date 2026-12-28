//! Stand-ins for platforms other than Windows: there are no displays, and everything that cannot
//! be left out fails.

use crate::{ActivePath, Broadcast, ColorInfo, ColorInfo2, DisplayId, Listing, PathCount};
use crate::{ProcessListKind, TargetName};
use std::path::Path;
use windows_result::{HRESULT, WIN32_ERROR};

pub use windows_result::{Error, Result};

/// Same as on Windows
pub const ERROR_ACCESS_DENIED: WIN32_ERROR = WIN32_ERROR(5);
/// Same as on Windows
pub const ERROR_INSUFFICIENT_BUFFER: WIN32_ERROR = WIN32_ERROR(122);

fn unsupported<T>() -> Result<T> {
    const E_NOTIMPL: HRESULT = HRESULT(0x8000_4001_u32.cast_signed());
    Err(Error::from_hresult(E_NOTIMPL))
}

/// Finds none.
pub fn count_active_paths() -> Result<PathCount> {
    Ok(PathCount::default())
}

/// Finds none.
pub fn active_paths(_count: PathCount) -> Result<Vec<ActivePath>> {
    Ok(Vec::new())
}

/// Always fails.
pub fn target_name(_id: DisplayId) -> Result<TargetName> {
    unsupported()
}

/// Always fails.
pub fn color_info(_id: DisplayId) -> Result<ColorInfo> {
    unsupported()
}

/// Always fails.
pub fn color_info_2(_id: DisplayId) -> Result<ColorInfo2> {
    unsupported()
}

/// Always fails.
pub fn set_advanced_color_state(_id: DisplayId, _enable: bool) -> Result<()> {
    unsupported()
}

/// Always fails.
pub fn set_hdr_state(_id: DisplayId, _enable: bool) -> Result<()> {
    unsupported()
}

/// Always fails.
pub fn list_processes(_kind: ProcessListKind, _buffer: &mut [u64]) -> Result<Listing> {
    unsupported()
}

/// Always fails.
pub fn receive_broadcasts(
    _class_name: &str,
    _title: &str,
    _on_broadcast: impl Fn(Broadcast) + 'static,
) -> Result<()> {
    unsupported()
}

/// Only calls `start`.
pub fn without_error_dialogs<T>(start: impl FnOnce() -> T) -> T {
    start()
}

/// Does not exist
pub enum Process {}

impl Process {
    /// Always fails.
    pub fn open(_pid: u32) -> Result<Self> {
        unsupported()
    }

    /// Cannot be called.
    pub fn package_family_name(&self) -> Result<Option<String>> {
        match *self {}
    }
}

/// Does not exist
pub enum VersionInfo {}

impl VersionInfo {
    /// Always `None`
    pub fn read(_path: &Path) -> Option<Self> {
        None
    }

    /// Cannot be called.
    pub fn translations(&mut self) -> Vec<[u16; 2]> {
        match *self {}
    }

    /// Cannot be called.
    pub fn text(&mut self, _translation: [u16; 2], _name: &str) -> Option<String> {
        match *self {}
    }
}

/// Keeps nobody away
pub struct NamedMutex(());

impl NamedMutex {
    /// Always the first one
    pub fn create(_name: &str) -> Result<(Self, bool)> {
        Ok((Self(()), true))
    }
}
