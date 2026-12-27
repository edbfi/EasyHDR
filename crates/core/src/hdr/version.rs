//! Windows version detection, which decides the HDR API to use.

use crate::error::Result;

/// Windows versions that differ in how HDR is controlled
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsVersion {
    /// Windows 10
    Windows10,
    /// Windows 11 (before 24H2)
    Windows11,
    /// Windows 11 24H2 or later (build 26100+)
    Windows11_24H2,
}

impl WindowsVersion {
    /// Detect the version of the running system.
    pub fn detect() -> Result<Self> {
        build_number().map(Self::from_build_number)
    }

    /// Classify a Windows build number.
    ///
    /// ```
    /// use easyhdr::hdr::WindowsVersion;
    ///
    /// let version = WindowsVersion::from_build_number(26100);
    /// assert_eq!(version, WindowsVersion::Windows11_24H2);
    /// ```
    pub fn from_build_number(build_number: u32) -> Self {
        match build_number {
            26100.. => Self::Windows11_24H2,
            22000.. => Self::Windows11,
            _ => Self::Windows10,
        }
    }
}

/// Build number of the running system, for example 22631.
///
/// `RtlGetVersion` reports the real version, whereas `GetVersionExW` depends on the application
/// manifest.
#[cfg(windows)]
#[expect(unsafe_code, reason = "Windows FFI for RtlGetVersion")]
pub fn build_number() -> Result<u32> {
    use windows::Wdk::System::SystemServices::RtlGetVersion;
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;

    #[expect(
        clippy::cast_possible_truncation,
        reason = "The structure is 276 bytes long"
    )]
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a live local variable and states its own size.
    unsafe { RtlGetVersion(&raw mut info) }.ok()?;
    Ok(info.dwBuildNumber)
}

/// Pretends to be Windows 11 23H2, so that code depending on the version can be tested.
#[cfg(not(windows))]
#[expect(clippy::unnecessary_wraps, reason = "Fails on Windows")]
pub fn build_number() -> Result<u32> {
    Ok(22631)
}

#[cfg(test)]
mod tests {
    use super::WindowsVersion::{self, Windows10, Windows11, Windows11_24H2};

    #[test]
    fn build_numbers_around_the_thresholds() {
        for (build, expected) in [
            (0, Windows10),
            (21999, Windows10),
            (22000, Windows11),
            (26099, Windows11),
            (26100, Windows11_24H2),
            (u32::MAX, Windows11_24H2),
        ] {
            assert_eq!(
                WindowsVersion::from_build_number(build),
                expected,
                "{build}"
            );
        }
    }
}
