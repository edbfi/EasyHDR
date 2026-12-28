//! Universal Windows Platform (UWP) applications: installed packages and their icons.
//!
//! Packages are identified by their family name, which stays the same across updates.

pub mod enumerator;
pub mod icon;

pub use enumerator::{UwpPackageInfo, enumerate_packages};
pub use icon::load_logo;
