//! A log file that is replaced by a new one when it is full.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Size of a full log file. Together with the old ones, the log takes up to 10 MiB.
const MAX_BYTES: u64 = 1 << 20;

/// Number of old log files to keep (`app.log.1` through `app.log.9`)
const MAX_OLD_LOGS: u8 = 9;

/// Appends to `app.log`, also across restarts
///
/// A full `app.log` becomes `app.log.1`, which becomes `app.log.2` and so on. Every write has to
/// be a whole number of lines, because they are not split between files.
///
/// After a failure, the next write starts by opening the file again.
pub(super) struct RotatingFile {
    directory: PathBuf,
    max_bytes: u64,
    current: Option<OpenLog>,
}

struct OpenLog {
    file: File,
    bytes: u64,
}

impl RotatingFile {
    /// Use the files in `directory`. It is created with the first write.
    pub fn new(directory: &Path) -> Self {
        Self {
            directory: directory.to_path_buf(),
            max_bytes: MAX_BYTES,
            current: None,
        }
    }

    fn current_path(&self) -> PathBuf {
        self.directory.join("app.log")
    }

    fn old_path(&self, age: u8) -> PathBuf {
        self.directory.join(format!("app.log.{age}"))
    }

    fn open(&self) -> io::Result<OpenLog> {
        fs::create_dir_all(&self.directory)?;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.current_path())?;
        let bytes = file.metadata()?.len();
        Ok(OpenLog { file, bytes })
    }

    /// Turn `app.log` into the newest of the old logs, and start a new one.
    ///
    /// What matters most is that the log goes on and stays small, so an old log that cannot be
    /// moved gets lost.
    fn rotate(&self) -> io::Result<OpenLog> {
        for age in (1..MAX_OLD_LOGS).rev() {
            // Also fails for logs that do not exist yet
            let _ = fs::rename(self.old_path(age), self.old_path(age + 1));
        }
        let path = self.current_path();
        if fs::rename(&path, self.old_path(1)).is_err() {
            // A program that shows the log can prevent that, but not this
            let _ = fs::copy(&path, self.old_path(1));
        }
        File::create(path)?;
        self.open()
    }

    fn append(&mut self, lines: &[u8]) -> io::Result<()> {
        let mut log = match self.current.take() {
            Some(log) => log,
            None => self.open()?,
        };
        let length = lines.len() as u64;
        if log.bytes > 0 && log.bytes + length > self.max_bytes {
            log = self.rotate()?;
        }
        log.file.write_all(lines)?;
        log.bytes += length;
        self.current = Some(log);
        Ok(())
    }
}

impl Write for RotatingFile {
    fn write(&mut self, lines: &[u8]) -> io::Result<usize> {
        self.append(lines).map(|()| lines.len())
    }

    /// Nothing is buffered, so that the log is complete even if the process is killed.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Has room for two of the lines in the tests
    fn small_log(directory: &Path) -> RotatingFile {
        RotatingFile {
            max_bytes: 20,
            ..RotatingFile::new(directory)
        }
    }

    fn read(directory: &Path, name: &str) -> String {
        fs::read_to_string(directory.join(name)).unwrap()
    }

    #[test]
    fn full_logs_are_replaced_and_the_oldest_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = small_log(dir.path());
        for number in 1..=25 {
            writeln!(log, "line {number:03}").unwrap();
        }

        assert_eq!(read(dir.path(), "app.log"), "line 025\n");
        assert_eq!(read(dir.path(), "app.log.1"), "line 023\nline 024\n");
        assert_eq!(read(dir.path(), "app.log.9"), "line 007\nline 008\n");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 10);
    }

    #[test]
    fn a_restart_continues_the_log() {
        let dir = tempfile::tempdir().unwrap();
        for number in 1..=3 {
            writeln!(small_log(dir.path()), "line {number:03}").unwrap();
        }

        assert_eq!(read(dir.path(), "app.log.1"), "line 001\nline 002\n");
        assert_eq!(read(dir.path(), "app.log"), "line 003\n");
    }

    #[test]
    fn the_log_goes_on_once_the_directory_can_be_used() {
        let dir = tempfile::tempdir().unwrap();
        let blocked = dir.path().join("EasyHDR");
        fs::write(&blocked, "").unwrap();
        let mut log = small_log(&blocked);
        assert!(writeln!(log, "lost").is_err());

        fs::remove_file(&blocked).unwrap();
        writeln!(log, "kept").unwrap();
        assert_eq!(read(&blocked, "app.log"), "kept\n");
    }

    /// As some editors and `Get-Content -Wait` do
    #[test]
    #[cfg(windows)]
    fn a_log_that_cannot_be_renamed_is_copied() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ_WRITE: u32 = 3;

        let dir = tempfile::tempdir().unwrap();
        let mut log = small_log(dir.path());
        writeln!(log, "line 001").unwrap();
        writeln!(log, "line 002").unwrap();
        let _reader = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ_WRITE)
            .open(dir.path().join("app.log"))
            .unwrap();
        writeln!(log, "line 003").unwrap();

        assert_eq!(read(dir.path(), "app.log.1"), "line 001\nline 002\n");
        assert_eq!(read(dir.path(), "app.log"), "line 003\n");
    }
}
