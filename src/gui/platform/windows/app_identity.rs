//! The name and the icon that Windows shows with the notifications of the app
//!
//! A packaged app would bring them along. For a single executable, they are in the registry of the
//! user, under an ID. They do not depend on where the executable is.

use crate::gui::notifications::Picture;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use tracing::info;
use windows::core::{HSTRING, h};
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

const KEYS: &str = r"Software\Classes\AppUserModelId";
const NAME: &str = "EasyHDR";

const ICON: ImageFile = ImageFile {
    name: "app.png",
    content: include_bytes!("../../../../assets/notifications/app.png"),
};
const SUN: ImageFile = ImageFile {
    name: "hdr-on.png",
    content: include_bytes!("../../../../assets/notifications/hdr-on.png"),
};
const MOON: ImageFile = ImageFile {
    name: "hdr-off.png",
    content: include_bytes!("../../../../assets/notifications/hdr-off.png"),
};

/// An image that Windows can only read from the disk
struct ImageFile {
    name: &'static str,
    content: &'static [u8],
}

pub struct AppIdentity {
    /// Has the images
    directory: PathBuf,
}

impl AppIdentity {
    pub fn new(directory: PathBuf) -> Self {
        Self { directory }
    }

    pub fn id() -> &'static HSTRING {
        h!("EasyHDR")
    }

    pub fn picture(&self, picture: Picture) -> PathBuf {
        let image = match picture {
            Picture::Sun => SUN,
            Picture::Moon => MOON,
        };
        self.directory.join(image.name)
    }

    /// Write what is missing or different, usually nothing.
    pub fn register(&self) -> io::Result<()> {
        self.register_as(&Self::id().to_string_lossy())
    }

    fn register_as(&self, id: &str) -> io::Result<()> {
        let icon = self.directory.join(ICON.name);
        let icon = icon.to_string_lossy();
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(format!(r"{KEYS}\{id}"))?;
        for (name, value) in [("DisplayName", NAME), ("IconUri", &icon)] {
            if key
                .get_value::<String, _>(name)
                .is_ok_and(|current| current == value)
            {
                continue;
            }
            info!("Setting the {name} for notifications to {value}");
            key.set_value(name, &value)?;
        }

        // Without them, there still is the name
        fs::create_dir_all(&self.directory)?;
        for image in [ICON, SUN, MOON] {
            write_if_different(&self.directory.join(image.name), image.content)?;
        }
        Ok(())
    }
}

fn write_if_different(path: &Path, content: &[u8]) -> io::Result<()> {
    if fs::read(path).is_ok_and(|current| current == content) {
        return Ok(());
    }
    fs::write(path, content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registering_repairs_what_is_missing_or_different() {
        const ID: &str = "EasyHDR-test";
        /// Leaves nothing behind, even if the test fails
        struct TestKey;
        impl Drop for TestKey {
            fn drop(&mut self) {
                let keys = RegKey::predef(HKEY_CURRENT_USER).open_subkey(KEYS).unwrap();
                // It may not exist yet
                let _ = keys.delete_subkey_all(ID);
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let identity = AppIdentity::new(dir.path().join("notifications"));

        let _test_key = TestKey;
        identity.register_as(ID).unwrap();
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(format!(r"{KEYS}\{ID}"))
            .unwrap();
        key.set_value("DisplayName", &"Old name").unwrap();
        key.delete_value("IconUri").unwrap();
        fs::remove_file(identity.picture(Picture::Moon)).unwrap();
        fs::write(identity.picture(Picture::Sun), "").unwrap();
        identity.register_as(ID).unwrap();

        assert_eq!(
            fs::read(identity.picture(Picture::Moon)).unwrap(),
            MOON.content
        );
        assert_eq!(
            fs::read(identity.picture(Picture::Sun)).unwrap(),
            SUN.content
        );
        let icon: String = key.get_value("IconUri").unwrap();
        assert_eq!(fs::read(icon).unwrap(), ICON.content);
        assert_eq!(key.get_value::<String, _>("DisplayName").unwrap(), NAME);
    }
}
