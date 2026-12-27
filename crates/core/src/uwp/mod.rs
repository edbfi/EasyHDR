//! Universal Windows Platform (UWP) applications: installed packages, their icons and processes.
//!
//! Packages are identified by their family name, which stays the same across updates.

pub mod detector;
pub mod enumerator;
pub mod icon;

pub use detector::{detect_uwp_process, extract_package_family_name, open_process};
pub use enumerator::{UwpPackageInfo, enumerate_packages};
pub use icon::{extract_icon, extract_icon_from_stream};
