//! Logging to `%APPDATA%\EasyHDR\app.log`, with one file for each of the last 10 sessions.

use crate::error::{EasyHdrError, Result};
use crate::utils::app_data_dir;
use std::fs;
use std::path::Path;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::{EnvFilter, fmt};

/// Number of old log files to keep (`app.log.1` through `app.log.9`)
const MAX_OLD_LOGS: u8 = 9;

/// Initialize the logging system.
///
/// The `RUST_LOG` environment variable overrides the default level, INFO.
pub fn init_logging() -> Result<()> {
    let log_dir = app_data_dir();
    fs::create_dir_all(&log_dir)?;
    rotate_logs(&log_dir)?;

    // The appender can only rotate by time, not by session
    let file_appender = RollingFileAppender::builder()
        .rotation(Rotation::NEVER)
        .filename_prefix("app")
        .filename_suffix("log")
        .build(log_dir)
        .map_err(|e| EasyHdrError::ConfigError(Box::new(e)))?;

    let subscriber = fmt()
        .with_writer(file_appender)
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_ansi(false)
        .with_target(true)
        .with_thread_ids(true)
        .with_file(true)
        .with_line_number(true)
        .finish();
    tracing::subscriber::set_global_default(subscriber)
        .map_err(|e| EasyHdrError::ConfigError(Box::new(e)))
}

/// Rename `app.log` to `app.log.1`, `app.log.1` to `app.log.2` and so on, and delete the oldest.
fn rotate_logs(log_dir: &Path) -> Result<()> {
    let current = log_dir.join("app.log");
    let old = |age: u8| log_dir.join(format!("app.log.{age}"));
    if !current.exists() {
        return Ok(());
    }

    if old(MAX_OLD_LOGS).exists() {
        fs::remove_file(old(MAX_OLD_LOGS))?;
    }
    for age in (1..MAX_OLD_LOGS).rev() {
        if old(age).exists() {
            fs::rename(old(age), old(age + 1))?;
        }
    }
    fs::rename(current, old(1))?;
    Ok(())
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::test_utils::create_test_dir;

    #[test]
    fn rotation_keeps_the_last_sessions() {
        let dir = create_test_dir();
        rotate_logs(dir.path()).unwrap();

        for session in 1..=12 {
            fs::write(dir.path().join("app.log"), format!("session {session}")).unwrap();
            rotate_logs(dir.path()).unwrap();

            let kept = session.min(MAX_OLD_LOGS);
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), usize::from(kept));
            for age in 1..=kept {
                let log = fs::read_to_string(dir.path().join(format!("app.log.{age}"))).unwrap();
                assert_eq!(log, format!("session {}", session + 1 - age));
            }
        }
    }
}
