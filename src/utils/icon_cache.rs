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

    /// Remove all icons.
    pub fn clear_cache(&self) -> Result<()> {
        self.icon_files()
            .and_then(|files| files.iter().try_for_each(fs::remove_file))
            .map_err(|source| {
                let path = self.cache_dir.clone();
                IconCacheError::CacheClearFailed { path, source }.into()
            })
    }

    /// Count the icons and their size on disk.
    pub fn get_cache_stats(&self) -> Result<CacheStats> {
        self.icon_files()
            .and_then(|files| {
                let sizes = files.iter().map(|file| Ok(fs::metadata(file)?.len()));
                Ok(CacheStats {
                    count: files.len(),
                    size_bytes: sizes.sum::<io::Result<u64>>()?,
                })
            })
            .map_err(|source| {
                let path = self.cache_dir.clone();
                IconCacheError::CacheStatsFailed { path, source }.into()
            })
    }

    fn icon_path(&self, app_id: Uuid) -> PathBuf {
        self.cache_dir.join(format!("{app_id}.png"))
    }

    fn icon_files(&self) -> io::Result<Vec<PathBuf>> {
        let entries = match fs::read_dir(&self.cache_dir) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries?,
        };
        let mut files = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if path.extension().is_some_and(|extension| extension == "png") {
                files.push(path);
            }
        }
        Ok(files)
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

/// Size of the icon cache
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheStats {
    /// Number of cached icons
    pub count: usize,
    /// Total size of all cached icons in bytes
    pub size_bytes: u64,
}

impl CacheStats {
    /// Size for display, for example "42 KB" or "1.5 MB"
    #[expect(
        clippy::cast_precision_loss,
        reason = "exact values aren't needed for display"
    )]
    pub fn size_human_readable(&self) -> String {
        const KB: u64 = 1024;
        const MB: u64 = 1024 * KB;

        match self.size_bytes {
            bytes @ MB.. => format!("{:.1} MB", bytes as f64 / MB as f64),
            bytes @ KB.. => format!("{} KB", bytes / KB),
            bytes => format!("{bytes} bytes"),
        }
    }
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

    #[test]
    fn stats_and_clearing_only_consider_icons() {
        let (dir, cache) = test_cache();
        let other_file = dir.path().join("readme.txt");
        fs::write(&other_file, "not an icon").unwrap();
        let empty = CacheStats {
            count: 0,
            size_bytes: 0,
        };
        assert_eq!(cache.get_cache_stats().unwrap(), empty);

        cache.save_icon(Uuid::new_v4(), &[128; 4096]).unwrap();
        let one_icon = cache.get_cache_stats().unwrap();
        cache.save_icon(Uuid::new_v4(), &[128; 4096]).unwrap();
        let two_icons = cache.get_cache_stats().unwrap();
        assert_eq!((one_icon.count, two_icons.count), (1, 2));
        assert!(one_icon.size_bytes > 0);
        assert_eq!(two_icons.size_bytes, one_icon.size_bytes * 2);

        for _ in 0..2 {
            cache.clear_cache().unwrap();
            assert_eq!(cache.get_cache_stats().unwrap(), empty);
        }
        assert!(other_file.exists());
    }

    #[test]
    fn a_deleted_directory_counts_as_empty() {
        let (dir, cache) = test_cache();
        dir.close().unwrap();
        cache.clear_cache().unwrap();
        assert_eq!(cache.get_cache_stats().unwrap().count, 0);
    }

    #[test]
    fn sizes_are_human_readable() {
        for (size_bytes, text) in [
            (512, "512 bytes"),
            (1024, "1 KB"),
            (43_500, "42 KB"),
            (1_572_864, "1.5 MB"),
        ] {
            let stats = CacheStats {
                count: 1,
                size_bytes,
            };
            assert_eq!(stats.size_human_readable(), text);
        }
    }

    proptest! {
        #[test]
        fn png_round_trip_is_lossless(icon in prop::collection::vec(any::<u8>(), 4096)) {
            prop_assert_eq!(decode_png(&encode_png(&icon).unwrap()).unwrap(), icon);
        }
    }
}
