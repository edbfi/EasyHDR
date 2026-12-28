//! Enumeration of the UWP packages that are installed for the current user.

use super::icon;
use crate::error::{EasyHdrError, Result};
use crate::icons::Icon;
use tracing::{debug, warn};
use windows::ApplicationModel::Core::AppListEntry;
use windows::ApplicationModel::Package;
use windows::Foundation::Size;
use windows::Management::Deployment::PackageManager;
use windows::Storage::Streams::RandomAccessStreamReference;
use windows::core::HSTRING;

/// Metadata for an installed UWP package
#[derive(Debug, Clone)]
pub struct UwpPackageInfo {
    /// User-visible display name (e.g., "Calculator")
    pub display_name: String,
    /// Stable package identifier (e.g., "`Microsoft.WindowsCalculator_8wekyb3d8bbwe`")
    pub package_family_name: String,
    /// Application ID within the package
    pub app_id: String,
    /// Publisher display name (e.g., "Microsoft Corporation")
    pub publisher_display_name: String,
    /// Logo, if the package has one
    logo_stream: Option<RandomAccessStreamReference>,
}

impl UwpPackageInfo {
    /// Load the logo, or `None` if there is none that can be read.
    pub fn load_logo(&self) -> Option<Icon> {
        icon::load_logo(self.logo_stream.as_ref()?)
    }
}

/// List the applications among the packages of the current user.
///
/// Does not need administrator rights. Packages that cannot be read are skipped.
pub fn enumerate_packages() -> Result<Vec<UwpPackageInfo>> {
    // The empty security ID stands for the current user. All others need administrator rights.
    let packages = PackageManager::new()
        .and_then(|manager| manager.FindPackagesByUserSecurityId(&HSTRING::new()))
        .map_err(|e| EasyHdrError::UwpEnumeration(Box::new(e)))?;

    Ok(packages
        .into_iter()
        .filter_map(|package| {
            package_info(&package).unwrap_or_else(|e| {
                warn!("Skipping a package that cannot be read: {e}");
                None
            })
        })
        .collect())
}

/// Metadata of a package, or `None` if it has no app in the Start menu
///
/// These are frameworks, parts of Windows, codecs and language packs, two thirds of all packages.
fn package_info(package: &Package) -> windows::core::Result<Option<UwpPackageInfo>> {
    if package.IsFramework()? {
        return Ok(None);
    }
    let display_name = package.DisplayName()?.to_string_lossy();
    if display_name.is_empty() {
        return Ok(None);
    }

    let entries = package.GetAppListEntriesAsync()?.join()?;
    let Some(app) = entries.into_iter().next() else {
        return Ok(None);
    };

    let logo_stream = logo(&app)
        .inspect_err(|e| debug!("Package '{display_name}' has no logo: {e}"))
        .ok();
    Ok(Some(UwpPackageInfo {
        package_family_name: package.Id()?.FamilyName()?.to_string_lossy(),
        // By convention. The real ID is in the package manifest.
        app_id: "App".to_string(),
        publisher_display_name: package.PublisherDisplayName()?.to_string_lossy(),
        logo_stream,
        display_name,
    }))
}

/// Logo of an app, in the scale that suits the display
fn logo(app: &AppListEntry) -> windows::core::Result<RandomAccessStreamReference> {
    // Larger than the 32x32 pixels needed, because Windows returns the largest logo that fits.
    // Asking for 32x32 can return one of 16x16 or 24x24.
    app.DisplayInfo()?.GetLogo(Size {
        Width: 48.0,
        Height: 48.0,
    })
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn packages_have_names() {
        for package in enumerate_packages().unwrap() {
            assert_ne!(package.display_name, "");
            assert!(package.package_family_name.contains('_'), "{package:?}");
        }
    }
}
