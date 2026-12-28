//! What the versions tell each other about a swap that has not proved itself yet.

use super::installation::{delete, patiently};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Exists from right before a swap until the new version runs, or the old one is back
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Record {
    /// The version that was replaced
    pub from: String,
    /// The version that replaces it
    pub to: String,
    /// How often the new version was started
    pub starts: u32,
    /// Whether the old version is to be put back, or is back already
    pub rolled_back: bool,
}

impl Record {
    /// For a record that cannot be read. The backup is all that is known about the old version.
    pub fn lost(to: &str) -> Self {
        Self {
            from: "unknown".to_string(),
            to: to.to_string(),
            starts: 0,
            rolled_back: false,
        }
    }
}

/// The file of the record. Both the old and the new version have to understand it, so fields can be
/// added, but not changed.
#[derive(Debug, Clone)]
pub(super) struct RecordFile(PathBuf);

impl RecordFile {
    pub fn in_dir(dir: &Path) -> Self {
        Self(dir.join("update.json"))
    }

    /// `None` if there is no swap to be finished
    pub fn read(&self) -> io::Result<Option<Record>> {
        match fs::read(&self.0) {
            Ok(json) => Ok(Some(serde_json::from_slice(&json)?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn write(&self, record: &Record) -> io::Result<()> {
        if let Some(directory) = self.0.parent() {
            fs::create_dir_all(directory)?;
        }
        let temp_path = self.temp_path();
        let mut file = fs::File::create(&temp_path)?;
        serde_json::to_writer_pretty(&mut file, record)?;
        // The swap must not reach the disk before the record does
        file.sync_all()?;
        drop(file);
        patiently(|| fs::rename(&temp_path, &self.0))
    }

    pub fn delete(&self) -> io::Result<()> {
        delete(&self.0)
    }

    /// What an interrupted [`Self::write`] can leave behind
    pub fn temp_path(&self) -> PathBuf {
        self.0.with_extension("json.tmp")
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_record_lasts_until_it_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let file = RecordFile::in_dir(dir.path());
        assert_eq!(file.read().unwrap(), None);
        file.delete().unwrap();

        let mut record = Record {
            from: "0.2.1".to_string(),
            to: "0.3.0".to_string(),
            starts: 0,
            rolled_back: false,
        };
        for starts in [0, 1] {
            record.starts = starts;
            file.write(&record).unwrap();
            assert_eq!(file.read().unwrap().as_ref(), Some(&record));
        }
        file.delete().unwrap();
        assert_eq!(file.read().unwrap(), None);
    }

    /// The version that reads it can be a much later one.
    #[test]
    fn the_format_is_stable() {
        let dir = tempfile::tempdir().unwrap();
        let json =
            r#"{"from":"0.3.0","to":"0.4.0","starts":1,"rolled_back":true,"added_later":[]}"#;
        fs::write(dir.path().join("update.json"), json).unwrap();
        let record = RecordFile::in_dir(dir.path()).read().unwrap().unwrap();
        assert_eq!(
            record,
            Record {
                from: "0.3.0".to_string(),
                to: "0.4.0".to_string(),
                starts: 1,
                rolled_back: true,
            }
        );
    }
}
