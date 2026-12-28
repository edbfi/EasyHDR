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
    /// Whether to leave the files alone
    is_paused: bool,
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
            is_paused: false,
        }
    }

    /// Ignore what is written, and keep no file open meanwhile.
    pub fn set_paused(&mut self, is_paused: bool) {
        self.is_paused = is_paused;
        self.current = None;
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
    /// The old logs only move once the full one is out of the way. If that fails, the next write
    /// tries it again, and must not push out one of them each time.
    fn rotate(&self) -> io::Result<OpenLog> {
        let current = self.current_path();
        let full = self.old_path(0);
        if fs::rename(&current, &full).is_err() {
            // A program that shows the log can prevent that, but not this
            fs::copy(&current, &full)?;
            File::create(&current)?;
        }
        // Each one takes the place of the next older one. A log that another program holds stays
        // where it is, and the others move past it, so that only the oldest gets lost.
        let mut free = None;
        for age in (0..=MAX_OLD_LOGS).rev() {
            let log = self.old_path(age);
            let moved = match free {
                Some(free) => fs::rename(&log, self.old_path(free)),
                None => fs::remove_file(&log),
            };
            if moved.is_ok() || !log.exists() {
                free = Some(age);
            }
        }
        self.open()
    }

    fn append(&mut self, lines: &[u8]) -> io::Result<()> {
        if self.is_paused {
            return Ok(());
        }
        let mut log = match self.current.take() {
            Some(log) => log,
            None => self.open()?,
        };
        let length = lines.len() as u64;
        if log.bytes > 0 && log.bytes + length > self.max_bytes {
            drop(log);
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

    /// In one piece, as the subscriber does
    fn write_line(log: &mut RotatingFile, number: u8) -> io::Result<()> {
        log.write_all(format!("line {number:03}\n").as_bytes())
    }

    fn read(directory: &Path, name: &str) -> String {
        fs::read_to_string(directory.join(name)).unwrap()
    }

    #[test]
    fn a_paused_log_belongs_to_another_process() {
        let dir = tempfile::tempdir().unwrap();
        let [mut log, mut other] = [small_log(dir.path()), small_log(dir.path())];
        write_line(&mut log, 1).unwrap();
        log.set_paused(true);
        write_line(&mut log, 2).unwrap();
        for number in 3..=4 {
            write_line(&mut other, number).unwrap();
        }
        drop(other);

        // Not to the file that was open before, which is an old one now
        log.set_paused(false);
        write_line(&mut log, 6).unwrap();
        assert_eq!(read(dir.path(), "app.log.1"), "line 001\nline 003\n");
        assert_eq!(read(dir.path(), "app.log"), "line 004\nline 006\n");
    }

    #[test]
    fn full_logs_are_replaced_and_the_oldest_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = small_log(dir.path());
        for number in 1..=25 {
            write_line(&mut log, number).unwrap();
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
            write_line(&mut small_log(dir.path()), number).unwrap();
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
        assert!(write_line(&mut log, 1).is_err());

        fs::remove_file(&blocked).unwrap();
        write_line(&mut log, 2).unwrap();
        assert_eq!(read(&blocked, "app.log"), "line 002\n");
    }

    #[test]
    fn failed_rotations_do_not_push_out_the_old_logs() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = small_log(dir.path());
        for number in 1..=4 {
            write_line(&mut log, number).unwrap();
        }
        // In the way of the full log
        fs::create_dir(dir.path().join("app.log.0")).unwrap();
        for number in 5..=15 {
            assert!(write_line(&mut log, number).is_err());
        }

        assert_eq!(read(dir.path(), "app.log.1"), "line 001\nline 002\n");
        assert_eq!(read(dir.path(), "app.log"), "line 003\nline 004\n");
    }

    /// Open a log so that it cannot be renamed, as some editors and `Get-Content -Wait` do
    #[cfg(windows)]
    fn hold(directory: &Path, name: &str) -> File {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ_WRITE: u32 = 3;
        OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ_WRITE)
            .open(directory.join(name))
            .unwrap()
    }

    #[test]
    #[cfg(windows)]
    fn a_log_that_cannot_be_renamed_is_copied() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = small_log(dir.path());
        write_line(&mut log, 1).unwrap();
        write_line(&mut log, 2).unwrap();
        let _reader = hold(dir.path(), "app.log");
        write_line(&mut log, 3).unwrap();

        assert_eq!(read(dir.path(), "app.log.1"), "line 001\nline 002\n");
        assert_eq!(read(dir.path(), "app.log"), "line 003\n");
    }

    #[test]
    #[cfg(windows)]
    fn an_old_log_that_is_held_costs_none_of_the_newer_ones() {
        for held in 1..=MAX_OLD_LOGS {
            let dir = tempfile::tempdir().unwrap();
            let mut log = small_log(dir.path());
            for number in 1..=25 {
                write_line(&mut log, number).unwrap();
            }
            let _reader = hold(dir.path(), &format!("app.log.{held}"));
            // Three rotations, with two lines in each log
            for number in 26..=31 {
                write_line(&mut log, number).unwrap();
            }

            let logs: String = fs::read_dir(dir.path())
                .unwrap()
                .map(|log| fs::read_to_string(log.unwrap().path()).unwrap())
                .collect();
            for number in 15..=31 {
                let line = format!("line {number:03}\n");
                assert_eq!(logs.matches(&line).count(), 1, "{line} with {held} held");
            }
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 10);
        }
    }
}
