//! The executable, and swapping it with another version.

use super::digest::Sha256Digest;
use super::record::{Record, RecordFile};
use parking_lot::Mutex;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use tracing::{debug, error, info, warn};

/// How often to try to confirm a version, for as long as the other one waits
const CONFIRM_ATTEMPTS: u32 = 40;
/// A virus scanner may hold a new file for a moment
const FILE_ATTEMPTS: u32 = 10;
const FILE_PAUSE: Duration = Duration::from_millis(200);
/// How long the process of the old version may take to end, and with it to release its file
const CLEAN_UP_ATTEMPTS: u32 = 60;
const CLEAN_UP_PAUSE: Duration = Duration::from_millis(500);

/// The executable that the user starts, whatever its name is, and the directory next to it where
/// updates are prepared
///
/// The directory is on the same drive, so files move in one step. It only exists while there is
/// something in it.
#[derive(Debug, Clone)]
pub struct Installation {
    exe: PathBuf,
    dir: PathBuf,
    record: RecordFile,
    /// Keeps [`Self::finish`] from cleaning up what the next update has just prepared
    in_use: Arc<Mutex<()>>,
}

impl Installation {
    /// The executable of this process
    pub fn of_this_process() -> io::Result<Self> {
        std::env::current_exe().map(Self::at)
    }

    pub(super) fn at(exe: PathBuf) -> Self {
        let mut name = exe
            .file_name()
            .map_or_else(|| OsString::from("easyhdr.exe"), OsString::from);
        name.push(".update");
        let dir = exe.with_file_name(name);
        Self {
            record: RecordFile::in_dir(&dir),
            exe,
            dir,
            in_use: Arc::default(),
        }
    }

    pub(super) fn exe(&self) -> &Path {
        &self.exe
    }

    pub(super) fn record(&self) -> &RecordFile {
        &self.record
    }

    /// Create the file for the download with this digest, unless it is there already. Those of other
    /// versions are deleted.
    pub(super) fn prepare_download(&self, digest: &Sha256Digest) -> io::Result<PathBuf> {
        let name = digest.to_string().replace("sha256:", "")[..16].to_string() + ".exe";
        let path = self.dir.join(name);
        self.delete_downloads(Some(&path));

        // An empty directory could be deleted again
        let _in_use = self.in_use.lock();
        fs::create_dir_all(&self.dir)?;
        OpenOptions::new().create(true).append(true).open(&path)?;
        Ok(path)
    }

    /// Put `package` in the place of the executable, which can be running, and keep the old one.
    ///
    /// If this fails, everything is as it was before.
    pub(super) fn install(&self, package: &Path, from: &str, to: &str) -> io::Result<()> {
        let _in_use = self.in_use.lock();
        info!("Replacing version {from} at {:?} by {to}", self.exe);
        self.record.write(&Record {
            from: from.to_string(),
            to: to.to_string(),
            starts: 0,
            rolled_back: false,
        })?;
        replace(&self.exe, package, &self.backup()).inspect_err(|_| {
            // Otherwise the backup is all there is
            if self.exe.exists() {
                self.forget();
            }
        })
    }

    /// Put the old version back, and keep the new one until the next [`Self::clean_up`].
    pub(super) fn roll_back(&self, record: Record) -> io::Result<()> {
        info!("Putting version {} back", record.from);
        let backup = self.backup();
        fs::metadata(&backup)?;
        // Written first, so that this is completed if it is interrupted
        self.record.write(&Record {
            rolled_back: true,
            ..record
        })?;
        if self.exe.try_exists()? {
            replace(&self.exe, &backup, &self.rejected())
        } else {
            // A virus scanner may have removed the new version
            patiently(|| fs::rename(&backup, &self.exe))
        }
    }

    /// The version that is in place stays. What the update has left behind is deleted in the
    /// background, because the other version may still be running for a moment.
    pub(super) fn finish(&self) -> io::Result<()> {
        patiently(|| self.record.delete())?;
        let this = self.clone();
        thread::spawn(move || {
            for _ in 0..CLEAN_UP_ATTEMPTS {
                {
                    let _in_use = this.in_use.lock();
                    if !matches!(this.record.read(), Ok(None)) {
                        // The next update is under way already
                        return;
                    }
                    match this.clean_up() {
                        Ok(()) => return,
                        Err(e) => debug!("Failed to delete the replaced version for now: {e}"),
                    }
                }
                thread::sleep(CLEAN_UP_PAUSE);
            }
            // The next start tries again
            warn!("The replaced version could not be deleted");
        });
        Ok(())
    }

    /// Tell the other version, which waits for it, that this one stays.
    pub(super) fn confirm(&self) {
        for attempt in 1..=CONFIRM_ATTEMPTS {
            match self.finish() {
                Ok(()) => break,
                Err(e) if attempt == CONFIRM_ATTEMPTS => {
                    error!("Failed to confirm the update: {e}");
                }
                Err(e) => warn!("Failed to confirm the update, trying again: {e}"),
            }
        }
    }

    /// Delete the versions that were replaced. Not to be used while there is a record.
    pub(super) fn clean_up(&self) -> io::Result<()> {
        delete(&self.backup())?;
        delete(&self.rejected())?;
        delete(&self.record.temp_path())?;
        self.delete_dir_if_empty();
        Ok(())
    }

    /// Delete downloads, which are of no use any more.
    pub(super) fn discard_downloads(&self) {
        self.delete_downloads(None);
        self.delete_dir_if_empty();
    }

    fn forget(&self) {
        let forgotten = patiently(|| self.record.delete()).and_then(|()| self.clean_up());
        if let Err(e) = forgotten {
            warn!("Failed to clean up after an update: {e}");
        }
    }

    fn delete_downloads(&self, except: Option<&Path>) {
        let entries = fs::read_dir(&self.dir).into_iter().flatten().flatten();
        for path in entries.map(|entry| entry.path()) {
            let is_kept = [&self.backup(), &self.rejected()].contains(&&path)
                || path.extension().is_none_or(|extension| extension != "exe")
                || Some(path.as_path()) == except;
            if !is_kept && let Err(e) = delete(&path) {
                warn!("Failed to delete an old download: {e}");
            }
        }
    }

    fn delete_dir_if_empty(&self) {
        // Fails if there is anything in it, or if it does not exist
        let _ = fs::remove_dir(&self.dir);
    }

    /// The old version. It ends in `.exe`, so that the user can start it if everything else fails.
    fn backup(&self) -> PathBuf {
        self.dir.join("old.exe")
    }

    /// The new version, after the old one is back
    fn rejected(&self) -> PathBuf {
        self.dir.join("rejected.exe")
    }
}

/// Put `replacement` in the place of `target`, and keep the latter as `backup`.
///
/// Windows does not let anybody overwrite or delete the last name of a running executable. So
/// `target` gets a second name first, and then the first one goes to `replacement` in one step:
/// there is a complete file at `target` at any moment.
fn replace(target: &Path, replacement: &Path, backup: &Path) -> io::Result<()> {
    patiently(|| delete(backup))?;
    if let Err(e) = fs::hard_link(target, backup) {
        info!("This drive has no hard links, moving the files one by one: {e}");
        return replace_in_two_steps(target, replacement, backup);
    }
    patiently(|| fs::rename(replacement, target)).or_else(|e| {
        patiently(|| delete(backup))?;
        warn!("Failed to replace the executable in one step, moving the files one by one: {e}");
        replace_in_two_steps(target, replacement, backup)
    })
}

/// For drives such as exFAT. In between, there is only the `backup`.
fn replace_in_two_steps(target: &Path, replacement: &Path, backup: &Path) -> io::Result<()> {
    patiently(|| fs::rename(target, backup))?;
    patiently(|| fs::rename(replacement, target)).inspect_err(|_| {
        if let Err(e) = patiently(|| fs::rename(backup, target)) {
            warn!("The executable is now at {backup:?}, because it cannot be moved back: {e}");
        }
    })
}

pub(super) fn delete(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Repeat something with files that another program may be looking at.
pub(super) fn patiently<T>(mut action: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 1..FILE_ATTEMPTS {
        match action() {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                debug!("Trying again in {FILE_PAUSE:?}: {e}");
                thread::sleep(FILE_PAUSE);
            }
            result => return result,
        }
    }
    action()
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::super::digest::Fingerprint;
    use super::*;
    use tempfile::TempDir;

    /// A renamed executable in a folder with special characters
    fn installation() -> (TempDir, Installation) {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Prøve mappe 日本");
        fs::create_dir(&folder).unwrap();
        let exe = folder.join("My HDR (1).exe");
        fs::write(&exe, "old").unwrap();
        (dir, Installation::at(exe))
    }

    fn download(installation: &Installation) -> PathBuf {
        let digest = Fingerprint::of(installation.exe()).unwrap().sha256;
        let path = installation.prepare_download(&digest).unwrap();
        fs::write(&path, "new").unwrap();
        path
    }

    fn content(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    fn files(installation: &Installation) -> Vec<String> {
        let folder = installation.exe().parent().unwrap();
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_confirmed_update_leaves_only_the_new_executable() {
        let (_dir, installation) = installation();
        let package = download(&installation);
        installation.install(&package, "1.0.0", "2.0.0").unwrap();
        assert_eq!(content(installation.exe()), "new");
        assert_eq!(content(&installation.backup()), "old");
        let record = installation.record().read().unwrap().unwrap();
        assert_eq!((record.from, record.to), ("1.0.0".into(), "2.0.0".into()));

        installation.record().delete().unwrap();
        installation.clean_up().unwrap();
        assert_eq!(files(&installation), ["My HDR (1).exe"]);
    }

    #[test]
    fn the_old_version_can_come_back() {
        let (_dir, installation) = installation();
        // Left by an earlier attempt
        fs::create_dir(&installation.dir).unwrap();
        fs::write(installation.backup(), "older").unwrap();
        fs::write(installation.rejected(), "worse").unwrap();

        let package = download(&installation);
        installation.install(&package, "1.0.0", "2.0.0").unwrap();
        let record = installation.record().read().unwrap().unwrap();
        installation.roll_back(record).unwrap();

        assert_eq!(content(installation.exe()), "old");
        let record = installation.record().read().unwrap().unwrap();
        assert!(record.rolled_back);
        // There is no version to go back to any more
        assert!(installation.roll_back(record).is_err());
        assert_eq!(content(installation.exe()), "old");
    }

    #[test]
    fn the_old_version_comes_back_even_if_the_new_one_is_gone() {
        let (_dir, installation) = installation();
        let package = download(&installation);
        installation.install(&package, "1.0.0", "2.0.0").unwrap();
        fs::remove_file(installation.exe()).unwrap();
        let record = installation.record().read().unwrap().unwrap();
        installation.roll_back(record).unwrap();
        assert_eq!(content(installation.exe()), "old");
    }

    #[test]
    fn a_failed_swap_changes_nothing() {
        let (_dir, installation) = installation();
        fs::create_dir(&installation.dir).unwrap();
        let missing = installation.dir.join("missing.exe");
        assert!(installation.install(&missing, "1.0.0", "2.0.0").is_err());
        assert_eq!(content(installation.exe()), "old");
        assert_eq!(files(&installation), ["My HDR (1).exe"]);
    }

    #[test]
    fn drives_without_hard_links_work_too() {
        let (_dir, installation) = installation();
        let package = download(&installation);
        let (exe, backup) = (installation.exe(), installation.backup());
        replace_in_two_steps(exe, &package, &backup).unwrap();
        assert_eq!(
            (content(exe), content(&backup)),
            ("new".into(), "old".into())
        );

        // The replacement is gone now
        fs::remove_file(&backup).unwrap();
        assert!(replace_in_two_steps(exe, &package, &backup).is_err());
        assert_eq!(content(exe), "new");
    }

    #[test]
    fn only_the_current_download_is_kept() {
        let (_dir, installation) = installation();
        let first = download(&installation);
        assert_eq!(download(&installation), first);

        fs::write(installation.exe(), "other content, other digest").unwrap();
        let second = download(&installation);
        assert!(!first.exists());
        assert!(second.exists());

        installation.discard_downloads();
        assert_eq!(files(&installation), ["My HDR (1).exe"]);
    }
}
