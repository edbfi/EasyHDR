//! The configuration in use, together with its file.

use crate::config::file::ConfigFile;
use crate::config::models::AppConfig;
use crate::error::Result;
use parking_lot::Mutex;

/// Holds the configuration, and saves every change
pub struct ConfigStore {
    file: ConfigFile,
    config: Mutex<AppConfig>,
}

impl ConfigStore {
    /// Use `config`, which `file` is to be updated with when it changes.
    pub fn new(file: ConfigFile, config: AppConfig) -> Self {
        Self {
            file,
            config: Mutex::new(config),
        }
    }

    /// Load the configuration from its file, see [`ConfigFile::load`].
    pub fn open(file: ConfigFile) -> Result<Self> {
        let config = file.load()?;
        Ok(Self::new(file, config))
    }

    /// Read from the configuration. `read` must not use the store itself.
    pub fn read<T>(&self, read: impl FnOnce(&AppConfig) -> T) -> T {
        read(&self.config.lock())
    }

    /// Change the configuration without saving it. The next change that is saved includes this one.
    /// `change` must not use the store itself.
    pub fn change_unsaved(&self, change: impl FnOnce(&mut AppConfig)) {
        change(&mut self.config.lock());
    }

    /// Change the configuration and save it. `change` must not use the store itself.
    ///
    /// If saving fails, the change applies all the same, until the process ends.
    pub fn update(&self, change: impl FnOnce(&mut AppConfig)) -> Result<()> {
        // Locked until it is saved, so that the file never ends up with the older of two changes
        let mut config = self.config.lock();
        change(&mut config);
        self.file.save(&config)
    }
}
