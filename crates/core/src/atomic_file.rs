//! Files that are always complete, even if the process or Windows stops while writing them.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

/// Replace a file, or create it together with its directory.
pub(crate) fn write(path: &Path, contents: &[u8]) -> io::Result<()> {
    let directory = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(directory)?;
    // In the same directory, because a rename is only atomic within a file system. Its name is
    // unique, because two threads may write the same file.
    let mut file = tempfile::Builder::new()
        .suffix(".tmp")
        // The default marks the file as temporary for Windows, and it would stay so
        .make_in(directory, |path| File::create_new(path))?;
    file.write_all(contents)?;
    // Otherwise the rename could reach the disk before the contents do
    file.as_file().sync_all()?;
    // `NamedTempFile::persist` fails while any program reads the old file. This only fails if the
    // program does not allow it.
    let temp_path = file.into_temp_path().keep()?;
    fs::rename(&temp_path, path).inspect_err(|_| {
        let _ = fs::remove_file(&temp_path);
    })
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_file_can_be_replaced_while_it_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new").join("file");
        write(&path, b"old").unwrap();
        let reader = File::open(&path).unwrap();
        write(&path, b"new").unwrap();

        assert_eq!(io::read_to_string(reader).unwrap(), "old");
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    }

    #[test]
    fn a_failure_leaves_no_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("directory");
        fs::create_dir(&path).unwrap();
        fs::write(path.join("file"), "").unwrap();

        assert!(write(&path, b"new").is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
