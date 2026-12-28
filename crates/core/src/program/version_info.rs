//! The description in the version information of an executable.

use std::path::Path;
use win32::VersionInfo;

/// Tried before the languages that the file lists: US English as Unicode and Windows-1252, and
/// language neutral
const PREFERRED_LANGUAGES: [[u16; 2]; 3] = [[0x0409, 0x04B0], [0x0409, 0x04E4], [0x0000, 0x04B0]];

/// `FileDescription` of an executable, in English if there is a choice
///
/// The property `System.FileDescription` of the Windows Runtime would need no `unsafe`, but it
/// prefers another language, and cannot be read for hidden files.
pub(super) fn file_description(path: &Path) -> Option<String> {
    let mut info = VersionInfo::read(path)?;
    PREFERRED_LANGUAGES
        .into_iter()
        .chain(info.translations())
        .find_map(|language| {
            let text = info.text(language, "FileDescription")?;
            // Some programs have a description of nothing but spaces, or pad it with them
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_string())
        })
}
