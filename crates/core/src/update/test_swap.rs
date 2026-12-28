//! An update for tests that was installed, but has not been started yet.

#![expect(clippy::unwrap_used)]

use super::installation::Installation;
use super::record::Record;
use semver::Version;
use std::fs;
use tempfile::TempDir;

pub const OLD: Version = Version::new(1, 0, 0);
pub const NEW: Version = Version::new(2, 0, 0);

/// The files of an update, which are no programs
pub struct Swap {
    pub installation: Installation,
    pub dir: TempDir,
}

impl Swap {
    /// After the swap, before the new version was started
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("easyhdr.exe");
        let package = dir.path().join("package.exe");
        fs::write(&exe, "old").unwrap();
        fs::write(&package, "new").unwrap();
        let installation = Installation::at(exe);
        fs::create_dir(dir.path().join("easyhdr.exe.update")).unwrap();
        installation
            .install(&package, &OLD.to_string(), &NEW.to_string())
            .unwrap();
        Self { installation, dir }
    }

    pub fn record(&self) -> Option<Record> {
        self.installation.record().read().unwrap()
    }

    pub fn installed(&self) -> String {
        fs::read_to_string(self.installation.exe()).unwrap()
    }
}
