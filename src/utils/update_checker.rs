//! Update checks against the GitHub releases.

use crate::error::{EasyHdrError, Result};
use reqwest::blocking::{Client, Response};
use semver::Version;
use serde::Deserialize;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tracing::info;

/// The parts of a GitHub release that matter here
#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    prerelease: bool,
}

/// Result of an update check
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateCheckResult {
    /// Current version of the application
    pub current_version: Version,
    /// Latest version available on GitHub
    pub latest_version: Version,
    /// Whether an update is available
    pub update_available: bool,
    /// URL to the releases page
    pub releases_url: String,
}

/// Update checker for a GitHub repository
pub struct UpdateChecker {
    repo_owner: String,
    repo_name: String,
    current_version: Version,
    min_check_interval_secs: u64,
}

impl UpdateChecker {
    /// Create an update checker that allows one check per interval.
    pub fn new(
        repo_owner: impl Into<String>,
        repo_name: impl Into<String>,
        current_version: Version,
        min_check_interval_secs: u64,
    ) -> Self {
        Self {
            repo_owner: repo_owner.into(),
            repo_name: repo_name.into(),
            current_version,
            min_check_interval_secs,
        }
    }

    /// Whether enough time has passed since the last check (a Unix timestamp, 0 for never)
    pub fn should_check(&self, last_check_time: u64) -> bool {
        let elapsed = Self::current_timestamp().saturating_sub(last_check_time);
        last_check_time == 0 || elapsed >= self.min_check_interval_secs
    }

    /// Current Unix timestamp in seconds
    pub fn current_timestamp() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }

    /// Compare the latest GitHub release with the current version.
    pub fn check_for_updates(&self) -> Result<UpdateCheckResult> {
        let release = self.latest_release().map_err(config_error)?;
        self.compare(&release)
    }

    fn latest_release(&self) -> reqwest::Result<GitHubRelease> {
        let url = format!(
            "https://api.github.com/repos/{}/{}/releases/latest",
            self.repo_owner, self.repo_name
        );
        info!("Checking for updates at {url}");
        Client::builder()
            .timeout(Duration::from_secs(10))
            .user_agent(format!("EasyHDR/{}", self.current_version))
            .build()?
            .get(url)
            .send()
            .and_then(Response::error_for_status)?
            .json()
    }

    fn compare(&self, release: &GitHubRelease) -> Result<UpdateCheckResult> {
        if release.prerelease {
            return Err(config_error("Latest release is a prerelease"));
        }
        let latest_version =
            Version::parse(release.tag_name.trim_start_matches('v')).map_err(config_error)?;
        info!(
            "Running version {}, latest is {latest_version}",
            self.current_version
        );

        Ok(UpdateCheckResult {
            update_available: latest_version > self.current_version,
            current_version: self.current_version.clone(),
            latest_version,
            releases_url: format!(
                "https://github.com/{}/{}/releases",
                self.repo_owner, self.repo_name
            ),
        })
    }
}

fn config_error(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> EasyHdrError {
    EasyHdrError::ConfigError(error.into())
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn checker() -> UpdateChecker {
        UpdateChecker::new("edbfi", "EasyHDR", Version::new(0, 2, 0), 60)
    }

    #[test]
    fn checks_are_rate_limited() {
        let now = UpdateChecker::current_timestamp();
        assert!(checker().should_check(0));
        assert!(!checker().should_check(now));
        assert!(checker().should_check(now - 61));
    }

    #[test]
    fn only_newer_releases_are_updates() {
        for (tag, update_available) in [("v0.10.0", true), ("0.2.0", false), ("v0.1.9", false)] {
            let release = GitHubRelease {
                tag_name: tag.to_string(),
                prerelease: false,
            };
            let result = checker().compare(&release).unwrap();
            assert_eq!(result.update_available, update_available, "{tag}");
        }
    }

    #[test]
    fn prereleases_and_other_tags_are_errors() {
        for (tag, prerelease) in [("v1.0.0", true), ("nightly", false)] {
            let release = GitHubRelease {
                tag_name: tag.to_string(),
                prerelease,
            };
            assert!(checker().compare(&release).is_err(), "{tag}");
        }
    }
}
