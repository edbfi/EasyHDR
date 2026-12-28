//! A newer version, and how far it has come.

use super::messages::UpdateStatus;
use super::release::{Package, Release};
use semver::Version;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Offer {
    /// Its executable is not there yet
    Announced { version: Version, since: Instant },
    /// Its executable can be downloaded
    Available { version: Version, package: Package },
    /// It only has to be installed
    Ready(Download),
}

/// The executable of a newer version on the disk
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Download {
    pub version: Version,
    pub package: Package,
    pub path: PathBuf,
}

impl Offer {
    pub fn new(Release { version, package }: Release, now: Instant) -> Self {
        match package {
            Some(package) => Self::Available { version, package },
            None => Self::Announced {
                version,
                since: now,
            },
        }
    }

    pub fn version(&self) -> &Version {
        match self {
            Self::Announced { version, .. }
            | Self::Available { version, .. }
            | Self::Ready(Download { version, .. }) => version,
        }
    }

    pub fn package(&self) -> Option<&Package> {
        match self {
            Self::Announced { .. } => None,
            Self::Available { package, .. } | Self::Ready(Download { package, .. }) => {
                Some(package)
            }
        }
    }

    /// Whether `release` is nothing new. Its executable can appear or change later.
    pub fn is_of(&self, release: &Release) -> bool {
        *self.version() == release.version && self.package() == release.package.as_ref()
    }

    pub fn status(&self) -> UpdateStatus {
        let version = self.version().clone();
        match self {
            Self::Announced { .. } => UpdateStatus::Announced { version },
            Self::Available { .. } => UpdateStatus::Available { version },
            Self::Ready(_) => UpdateStatus::Ready { version },
        }
    }
}
