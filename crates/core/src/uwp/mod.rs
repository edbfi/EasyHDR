//! Universal Windows Platform (UWP) applications: installed packages and their icons.
//!
//! Packages are identified by their family name, which stays the same across updates.

mod enumerator;
mod icon;

pub use enumerator::{UwpPackageInfo, enumerate_packages};
