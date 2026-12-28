//! What `EasyHDR` needs to run.

use anyhow::{Context, Result, ensure};
use easyhdr::hdr::{WindowsVersion, version};
use tracing::info;

/// Minimum supported Windows build number (Windows 10 21H2)
pub const MIN_WINDOWS_BUILD: u32 = 19044;

/// Verifies that this is Windows 10 21H2 or later.
pub fn verify_windows_version() -> Result<()> {
    ensure!(cfg!(windows), "EasyHDR is a Windows-only application");

    let build = version::build_number().context("Failed to detect the Windows version")?;
    info!(
        "Windows build {build}, treated as {:?}",
        WindowsVersion::from_build_number(build)
    );
    ensure!(
        build >= MIN_WINDOWS_BUILD,
        "Windows build {build} is too old. Minimum required: {MIN_WINDOWS_BUILD}"
    );
    Ok(())
}
