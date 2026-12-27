//! Icons on disk, as `%APPDATA%\EasyHDR\icon_cache\{app id}.png`.

use crate::error::{IconCacheError, Result};
use crate::utils::{app_data_dir, rgba_icon};
use image::{ExtendedColorType, ImageFormat};
use std::fs;
use std::io::{self, Cursor, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tracing::debug;
use uuid::Uuid;

/// Directory of cached icons
///
/// Can be shared between threads: every app has its own file, and writes are atomic.
#[derive(Debug)]
pub struct IconCache {
    cache_dir: PathBuf,
}

impl IconCache {
    /// Open a cache, creating its directory if needed.
    pub fn new(cache_dir: impl Into<PathBuf>) -> Result<Self> {
        let cache_dir = cache_dir.into();
        if let Err(source) = fs::create_dir_all(&cache_dir) {
            let path = cache_dir;
            return Err(IconCacheError::CacheDirectoryCreationFailed { path, source }.into());
        }
        Ok(Self { cache_dir })
    }

    /// Cache directory of the app (`%APPDATA%\EasyHDR\icon_cache`)
    pub fn default_cache_dir() -> PathBuf {
        app_data_dir().join("icon_cache")
    }

    /// Load an icon as 32x32 RGBA.
    ///
    /// Returns `None` if the icon is not cached or older than `source_path`, the executable it
    /// comes from.
    pub fn load_icon(&self, app_id: Uuid, source_path: Option<&Path>) -> Result<Option<Vec<u8>>> {
        let path = self.icon_path(app_id);
        if !path.exists() {
            return Ok(None);
        }
        if let Some(source_path) = source_path
            && modified(source_path)? > modified(&path)?
        {
            debug!("Cached icon of app {app_id} is older than {source_path:?}");
            return Ok(None);
        }

        let png = fs::read(&path).map_err(|source| IconCacheError::CacheReadError {
            app_id,
            path,
            source,
        })?;
        decode_png(&png)
            .map(Some)
            .map_err(|source| IconCacheError::PngDecodingError { app_id, source }.into())
    }

    /// Save an icon, which must be 32x32 RGBA (4096 bytes).
    pub fn save_icon(&self, app_id: Uuid, rgba_bytes: &[u8]) -> Result<()> {
        if rgba_bytes.len() != rgba_icon::BYTES {
            let actual = rgba_bytes.len();
            return Err(IconCacheError::InvalidIconSize { actual }.into());
        }
        let png = encode_png(rgba_bytes)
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
        self.cache_dir.join(format!("{app_id}.png"))
    }

    fn write_atomically(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        // In the same directory, because a rename is only atomic within a file system
        let mut file = tempfile::Builder::new()
            .suffix(".tmp")
            .tempfile_in(&self.cache_dir)?;
        file.write_all(contents)?;
        file.persist(path)?;
        Ok(())
    }
}

fn modified(path: &Path) -> std::result::Result<SystemTime, IconCacheError> {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .map_err(|source| IconCacheError::MetadataError {
            path: path.to_path_buf(),
            source,
        })
}

fn encode_png(rgba_bytes: &[u8]) -> image::ImageResult<Vec<u8>> {
    let mut png = Vec::new();
    image::write_buffer_with_format(
        &mut Cursor::new(&mut png),
        rgba_bytes,
        rgba_icon::SIZE,
        rgba_icon::SIZE,
        ExtendedColorType::Rgba8,
        ImageFormat::Png,
    )?;
    Ok(png)
}

fn decode_png(png: &[u8]) -> image::ImageResult<Vec<u8>> {
    let image = image::load_from_memory(png)?;
    Ok(rgba_icon::from_image(image.into_rgba8()))
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::error::EasyHdrError;
    use crate::test_utils::create_test_dir;
    use proptest::prelude::*;
    use std::time::Duration;
    use tempfile::TempDir;

    fn test_cache() -> (TempDir, IconCache) {
        let dir = create_test_dir();
        let cache = IconCache::new(dir.path()).unwrap();
        (dir, cache)
    }

    #[test]
    fn save_icon_rejects_other_sizes() {
        let (_dir, cache) = test_cache();
        for size in [100, 5000] {
            let error = cache.save_icon(Uuid::new_v4(), &vec![0; size]).unwrap_err();
            assert!(matches!(
                error,
                EasyHdrError::IconCache(IconCacheError::InvalidIconSize { actual }) if actual == size
            ));
        }
    }

    #[test]
    fn save_icon_replaces_the_file_and_leaves_no_others() {
        let (dir, cache) = test_cache();
        let app_id = Uuid::new_v4();
        cache.save_icon(app_id, &[100; 4096]).unwrap();
        cache.save_icon(app_id, &[200; 4096]).unwrap();

        assert_eq!(
            cache.load_icon(app_id, None).unwrap(),
            Some(vec![200; 4096])
        );
        let files: Vec<_> = fs::read_dir(dir.path())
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
        cache.save_icon(app_id, &[128; 4096]).unwrap();
        let exe_path = dir.path().join("app.exe");
        let exe = fs::File::create(&exe_path).unwrap();

        exe.set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();
        assert!(cache.load_icon(app_id, Some(&exe_path)).unwrap().is_some());

        exe.set_modified(SystemTime::now() + Duration::from_secs(60))
            .unwrap();
        assert_eq!(cache.load_icon(app_id, Some(&exe_path)).unwrap(), None);
        assert!(cache.load_icon(app_id, None).unwrap().is_some());
    }

    #[test]
    fn load_icon_reports_corrupt_files() {
        let (dir, cache) = test_cache();
        let app_id = Uuid::new_v4();
        fs::write(dir.path().join(format!("{app_id}.png")), "not a PNG").unwrap();

        let error = cache.load_icon(app_id, None).unwrap_err();
        assert!(matches!(
            error,
            EasyHdrError::IconCache(IconCacheError::PngDecodingError { app_id: id, .. }) if id == app_id
        ));
    }

    #[test]
    fn remove_icon_is_idempotent() {
        let (_dir, cache) = test_cache();
        let app_id = Uuid::new_v4();
        cache.save_icon(app_id, &[128; 4096]).unwrap();
        for _ in 0..2 {
            cache.remove_icon(app_id).unwrap();
            assert_eq!(cache.load_icon(app_id, None).unwrap(), None);
        }
    }

    proptest! {
        #[test]
        fn png_round_trip_is_lossless(icon in prop::collection::vec(any::<u8>(), 4096)) {
            prop_assert_eq!(decode_png(&encode_png(&icon).unwrap()).unwrap(), icon);
        }
    }
}
