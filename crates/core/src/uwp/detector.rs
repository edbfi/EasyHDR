//! Detection of UWP processes by their package name.

use crate::error::{EasyHdrError, Result};
use std::os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use windows::Win32::Foundation::{APPMODEL_ERROR_NO_PACKAGE, ERROR_SUCCESS, HANDLE};
use windows::Win32::Storage::Packaging::Appx::{GetPackageFullName, PACKAGE_FULL_NAME_MAX_LENGTH};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::core::PWSTR;

/// Open a process with the rights that [`detect_uwp_process`] needs.
///
/// Fails for protected processes and for processes that have exited.
#[expect(unsafe_code, reason = "Windows FFI for opening a process")]
pub fn open_process(pid: u32) -> Result<OwnedHandle> {
    // SAFETY: `OpenProcess` takes no pointers. If it succeeds, the handle is valid, and nothing else
    // owns it.
    let process = unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
            .map(|process| OwnedHandle::from_raw_handle(process.0))
    }?;
    Ok(process)
}

/// Package family name of a process, or `None` if it is a Win32 process
///
/// Fails if the handle does not allow the query, for which it needs
/// `PROCESS_QUERY_LIMITED_INFORMATION` rights. That says nothing about the package.
#[expect(unsafe_code, reason = "Windows FFI for UWP package detection")]
pub fn detect_uwp_process(process: BorrowedHandle<'_>) -> Result<Option<String>> {
    // One more for the null terminator
    let mut full_name = [0u16; PACKAGE_FULL_NAME_MAX_LENGTH as usize + 1];
    let mut length = PACKAGE_FULL_NAME_MAX_LENGTH + 1;
    // SAFETY: the handle stays open while it is borrowed, and `full_name` has room for `length`
    // units.
    let result = unsafe {
        GetPackageFullName(
            HANDLE(process.as_raw_handle()),
            &raw mut length,
            Some(PWSTR(full_name.as_mut_ptr())),
        )
    };
    match result {
        ERROR_SUCCESS => {}
        APPMODEL_ERROR_NO_PACKAGE => return Ok(None),
        error => {
            return Err(EasyHdrError::UwpProcessDetectionError(
                format!("GetPackageFullName failed with error code {error:?}").into(),
            ));
        }
    }

    let end = full_name.iter().position(|&unit| unit == 0);
    let full_name = String::from_utf16(&full_name[..end.unwrap_or(full_name.len())])
        .map_err(|e| EasyHdrError::UwpProcessDetectionError(Box::new(e)))?;
    extract_package_family_name(&full_name).map(Some)
}

/// Reduce `Name_Version_Architecture_ResourceId_PublisherId` to `Name_PublisherId`.
///
/// `ResourceId` is usually empty, as in `Microsoft.WindowsCalculator_10.2103.8.0_x64__8wekyb3d8bbwe`.
pub fn extract_package_family_name(full_name: &str) -> Result<String> {
    let mut parts = full_name.split('_');
    let (Some(name), Some(publisher_id), 3..) = (parts.next(), parts.next_back(), parts.count())
    else {
        return Err(EasyHdrError::PackageFamilyNameExtractionError(
            full_name.to_string(),
        ));
    };
    if name.is_empty() || publisher_id.is_empty() {
        return Err(EasyHdrError::InvalidPackageFamilyName(
            full_name.to_string(),
        ));
    }
    Ok(format!("{name}_{publisher_id}"))
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn family_name_is_the_name_and_publisher() {
        for (full_name, family_name) in [
            (
                "Microsoft.WindowsCalculator_10.2103.8.0_x64__8wekyb3d8bbwe",
                "Microsoft.WindowsCalculator_8wekyb3d8bbwe",
            ),
            (
                "Microsoft.Photos_2023.11110.8002.0_arm64__8wekyb3d8bbwe",
                "Microsoft.Photos_8wekyb3d8bbwe",
            ),
            (
                "Microsoft.DesktopAppInstaller_1.21.3133.0_neutral__8wekyb3d8bbwe",
                "Microsoft.DesktopAppInstaller_8wekyb3d8bbwe",
            ),
            (
                "Microsoft.Xbox.TCUI_1.24.10001.0_x64_split.scale-100_8wekyb3d8bbwe",
                "Microsoft.Xbox.TCUI_8wekyb3d8bbwe",
            ),
            // More parts than expected
            (
                "Microsoft.WindowsCalculator_10.2103.8.0_x64_extra_part__8wekyb3d8bbwe",
                "Microsoft.WindowsCalculator_8wekyb3d8bbwe",
            ),
        ] {
            assert_eq!(extract_package_family_name(full_name).unwrap(), family_name);
        }
    }

    #[test]
    fn full_names_with_missing_parts_are_rejected() {
        for full_name in [
            "",
            "Microsoft.WindowsCalculator",
            "Microsoft.WindowsCalculator_10.2103.8.0",
            "Microsoft.WindowsCalculator_10.2103.8.0_x64_8wekyb3d8bbwe",
        ] {
            assert!(matches!(
                extract_package_family_name(full_name),
                Err(EasyHdrError::PackageFamilyNameExtractionError(name)) if name == full_name
            ));
        }
    }

    #[test]
    fn empty_names_and_publishers_are_rejected() {
        for full_name in [
            "_10.2103.8.0_x64__8wekyb3d8bbwe",
            "Microsoft.WindowsCalculator_10.2103.8.0_x64__",
        ] {
            assert!(matches!(
                extract_package_family_name(full_name),
                Err(EasyHdrError::InvalidPackageFamilyName(name)) if name == full_name
            ));
        }
    }
}
