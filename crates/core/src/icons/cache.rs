//! Icons on disk, as `{app id}.png`.

use super::Icon;
use crate::error::{IconCacheError, Result};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tracing::debug;
use uuid::Uuid;

/// Directory of cached icons
///
/// Can be shared between threads: every app has its own file, and writes are atomic.
#[derive(Debug)]
pub struct IconCache {
    directory: PathBuf,
}

impl IconCache {
    /// Use a directory. It is created together with the first icon.
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    /// Load an icon.
    ///
    /// Returns `None` if the icon is not cached or older than `source_path`, the executable it
    /// comes from. An executable that is out of reach, for example on a drive that is not
    /// connected, does not count as newer: there is no better icon at the moment.
    pub fn load_icon(&self, app_id: Uuid, source_path: Option<&Path>) -> Result<Option<Icon>> {
        let path = self.icon_path(app_id);
        let png = match fs::read(&path) {
            Ok(png) => png,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(IconCacheError::CacheReadError {
                    app_id,
                    path,
                    source,
                }
                .into());
            }
        };
        if let Some(source_path) = source_path
            && let (Ok(source), Ok(icon)) = (modified(source_path), modified(&path))
            && source > icon
        {
            debug!("Cached icon of app {app_id} is older than {source_path:?}");
            return Ok(None);
        }
        Icon::from_png(&png)
            .map(Some)
            .map_err(|source| IconCacheError::PngDecodingError { app_id, source }.into())
    }

    /// Save an icon.
    pub fn save_icon(&self, app_id: Uuid, icon: &Icon) -> Result<()> {
        let png = icon
            .to_png()
            .map_err(|source| IconCacheError::PngEncodingError { app_id, source })?;

        let path = self.icon_path(app_id);
        self.write_atomically(&path, &png).map_err(|source| {
            IconCacheError::CacheWriteError {
                app_id,
                path,
                source,
            }
            .into()
        })
    }

    /// Remove an icon, if it is cached.
    pub fn remove_icon(&self, app_id: Uuid) -> Result<()> {
        let path = self.icon_path(app_id);
        match fs::remove_file(&path) {
            Err(source) if source.kind() != io::ErrorKind::NotFound => {
                Err(IconCacheError::IconRemovalFailed {
                    app_id,
                    path,
                    source,
                }
                .into())
            }
            _ => Ok(()),
        }
    }

    fn icon_path(&self, app_id: Uuid) -> PathBuf {
        self.directory.join(format!("{app_id}.png"))
    }

    fn write_atomically(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.directory)?;
        // In the same directory, because a rename is only atomic within a file system
        let mut file = tempfile::Builder::new()
            .suffix(".tmp")
            .tempfile_in(&self.directory)?;
        file.write_all(contents)?;
        file.persist(path)?;
        Ok(())
    }
}

fn modified(path: &Path) -> io::Result<SystemTime> {
    fs::metadata(path)?.modified()
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::error::EasyHdrError;
    use std::time::Duration;
    use tempfile::TempDir;

    fn icon(value: u8) -> Icon {
        Icon::from_rgba(&[value; Icon::BYTES]).unwrap()
    }

    fn test_cache() -> (TempDir, IconCache) {
        let dir = tempfile::tempdir().unwrap();
        let cache = IconCache::new(dir.path().join("icon_cache"));
        (dir, cache)
    }

    #[test]
    fn save_icon_replaces_the_file_and_leaves_no_others() {
        let (_dir, cache) = test_cache();
        let app_id = Uuid::new_v4();
        cache.save_icon(app_id, &icon(100)).unwrap();
        cache.save_icon(app_id, &icon(200)).unwrap();

        assert_eq!(cache.load_icon(app_id, None).unwrap(), Some(icon(200)));
        let files: Vec<_> = fs::read_dir(&cache.directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(files, [format!("{app_id}.png").as_str()]);
    }

    #[test]
    fn load_icon_misses_icons_that_are_not_cached() {
        let (_dir, cache) = test_cache();
        assert_eq!(cache.load_icon(Uuid::new_v4(), None).unwrap(), None);
    }

    #[test]
    fn load_icon_compares_the_age_with_the_executable() {
        let (dir, cache) = test_cache();
        let app_id = Uuid::new_v4();
        cache.save_icon(app_id, &icon(128)).unwrap();
        let exe_path = dir.path().join("app.exe");
        let exe = fs::File::create(&exe_path).unwrap();
        let load = |source: &Path| cache.load_icon(app_id, Some(source)).unwrap();

        exe.set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();
        assert_eq!(load(&exe_path), Some(icon(128)));

        exe.set_modified(SystemTime::now() + Duration::from_secs(60))
            .unwrap();
        assert_eq!(load(&exe_path), None);
        assert_eq!(cache.load_icon(app_id, None).unwrap(), Some(icon(128)));
    }

    /// Such icons used to be replaced by the placeholder for good.
    #[test]
    fn load_icon_keeps_the_icon_of_an_executable_that_is_out_of_reach() {
        let (dir, cache) = test_cache();
        let app_id = Uuid::new_v4();
        cache.save_icon(app_id, &icon(1)).unwrap();
        let missing = dir.path().join("missing.exe");
        assert_eq!(
            cache.load_icon(app_id, Some(&missing)).unwrap(),
            Some(icon(1))
        );
    }

    #[test]
    fn corrupt_files_are_reported_and_can_be_replaced() {
        let (_dir, cache) = test_cache();
        let app_id = Uuid::new_v4();
        cache.save_icon(app_id, &icon(1)).unwrap();
        fs::write(cache.icon_path(app_id), "not a PNG").unwrap();

        let error = cache.load_icon(app_id, None).unwrap_err();
        assert!(matches!(
            error,
            EasyHdrError::IconCache(IconCacheError::PngDecodingError { app_id: id, .. }) if id == app_id
        ));

        cache.save_icon(app_id, &icon(2)).unwrap();
        assert_eq!(cache.load_icon(app_id, None).unwrap(), Some(icon(2)));
    }

    #[test]
    fn remove_icon_is_idempotent_and_leaves_the_others() {
        let (_dir, cache) = test_cache();
        let (removed, kept) = (Uuid::new_v4(), Uuid::new_v4());
        cache.save_icon(removed, &icon(1)).unwrap();
        cache.save_icon(kept, &icon(2)).unwrap();
        for _ in 0..2 {
            cache.remove_icon(removed).unwrap();
            assert_eq!(cache.load_icon(removed, None).unwrap(), None);
        }
        assert_eq!(cache.load_icon(kept, None).unwrap(), Some(icon(2)));
    }
}
