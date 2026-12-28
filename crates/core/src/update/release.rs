//! The latest release on GitHub.

use super::digest::Fingerprint;
use super::error::UpdateError;
use super::http;
use reqwest::blocking::{Client, Response};
use reqwest::header::ACCEPT;
use semver::Version;
use serde::Deserialize;
use std::time::{Duration, SystemTime};
use tracing::debug;

#[cfg(all(feature = "update-source-override", not(debug_assertions)))]
compile_error!("update-source-override is for tests, and has no place in an optimized release");

const LATEST_RELEASE: &str = "https://api.github.com/repos/edbfi/EasyHDR/releases/latest";
const EXECUTABLE: &str = "easyhdr.exe";

/// A published version
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Release {
    pub version: Version,
    /// Missing in the first minutes, because the executable is built after the release is
    /// published
    pub package: Option<Package>,
}

/// The executable of a release
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Package {
    pub url: String,
    pub fingerprint: Fingerprint,
}

/// What came of a request, and how long GitHub wants to be left alone after it
pub(super) struct Answer {
    pub release: Result<Release, UpdateError>,
    pub wait: Option<Duration>,
}

/// Where new versions are announced
pub struct ReleaseFeed {
    client: Client,
    url: String,
}

/// The parts of a release in GitHub's API that matter here
#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    prerelease: bool,
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

impl ReleaseFeed {
    /// The releases of `EasyHDR`. Nothing can change that in a release build: only the feature for
    /// testing updates reads another address from the environment.
    pub fn of_easyhdr(version: &Version) -> Result<Self, UpdateError> {
        #[cfg(feature = "update-source-override")]
        if let Ok(url) = std::env::var("EASYHDR_TEST_RELEASE_URL") {
            tracing::warn!("This is a test build that updates from {url}");
            return Self::new(url, version);
        }
        Self::new(LATEST_RELEASE, version)
    }

    pub(super) fn new(url: impl Into<String>, version: &Version) -> Result<Self, UpdateError> {
        Ok(Self {
            client: http::client(&version.to_string()).map_err(http::connection_error)?,
            url: url.into(),
        })
    }

    pub(super) fn client(&self) -> &Client {
        &self.client
    }

    /// Ask for the latest release. This counts towards the 60 requests that GitHub allows per hour
    /// and address, even if nothing has changed: `ETag`s only help those who log in.
    pub(super) fn latest(&self) -> Answer {
        debug!("Checking for updates at {}", self.url);
        let response = self
            .client
            .get(&self.url)
            .header(ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .send();
        let wait = response.as_ref().ok().and_then(|response| {
            // Even if the rest of the answer gets lost
            http::requested_wait(response.headers(), SystemTime::now())
        });
        let release = response
            .map_err(http::connection_error)
            .and_then(http::check)
            .and_then(read);
        let wait = match &release {
            Err(UpdateError::RateLimited { wait }) => Some(*wait),
            _ => wait,
        };
        Answer { release, wait }
    }
}

fn read(response: Response) -> Result<Release, UpdateError> {
    let body = response.bytes().map_err(http::connection_error)?;
    let release: GitHubRelease =
        serde_json::from_slice(&body).map_err(|e| UpdateError::Response(e.into()))?;
    release.try_into()
}

impl TryFrom<GitHubRelease> for Release {
    type Error = UpdateError;

    fn try_from(release: GitHubRelease) -> Result<Self, UpdateError> {
        if release.prerelease {
            return Err(UpdateError::Response(
                "the latest release is a prerelease".into(),
            ));
        }
        let tag = &release.tag_name;
        let version = Version::parse(tag.trim_start_matches('v'))
            .map_err(|e| UpdateError::Response(format!("version {tag:?}: {e}").into()))?;
        let package = release
            .assets
            .into_iter()
            .find(|asset| asset.name == EXECUTABLE && asset.state == "uploaded")
            .and_then(GitHubAsset::into_package)
            .transpose()?;
        Ok(Self { version, package })
    }
}

impl GitHubAsset {
    /// `None` as long as GitHub has not computed the digest: nothing is installed without it.
    fn into_package(self) -> Option<Result<Package, UpdateError>> {
        let digest = self.digest?;
        let package = digest.parse().map(|sha256| Package {
            url: self.browser_download_url,
            fingerprint: Fingerprint {
                size: self.size,
                sha256,
            },
        });
        Some(package.map_err(|e| UpdateError::Response(e.into())))
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::super::test_server::{Reply, TestServer, release_json};
    use super::*;
    use std::assert_matches;

    fn latest(reply: Reply) -> Answer {
        let server = TestServer::start(move |_| reply.clone());
        ReleaseFeed::new(server.url("/latest"), &Version::new(0, 2, 0))
            .unwrap()
            .latest()
    }

    fn parse(json: &str) -> Result<Release, UpdateError> {
        latest(Reply::ok(json)).release
    }

    #[test]
    fn a_release_comes_with_its_executable() {
        let release = parse(&release_json("0.3.0", "https://example.org/exe", b"abc")).unwrap();
        assert_eq!(release.version, Version::new(0, 3, 0));
        let package = release.package.unwrap();
        assert_eq!(package.url, "https://example.org/exe");
        assert_eq!(package.fingerprint.size, 3);
        assert_eq!(
            parse(&release_json("v1.2.3", "", b"")).unwrap().version,
            Version::new(1, 2, 3)
        );
    }

    #[test]
    fn a_release_can_lack_its_executable_at_first() {
        let complete = release_json("0.3.0", "", b"abc");
        for (part, missing) in [
            ("easyhdr.exe", "notes.txt"),
            ("\"uploaded\"", "\"starter\""),
            ("\"digest\":", "\"other\":"),
        ] {
            let json = complete.replace(part, missing);
            assert_ne!(json, complete);
            assert_eq!(parse(&json).unwrap().package, None, "{missing}");
        }
    }

    #[test]
    fn unusable_answers_are_errors() {
        let complete = release_json("0.3.0", "", b"abc");
        for json in [
            "",
            "{}",
            &complete.replace("0.3.0", "nightly"),
            &complete.replace("sha256:", "md5:"),
            &complete.replace("\"prerelease\": false", "\"prerelease\": true"),
        ] {
            assert_matches!(parse(json), Err(UpdateError::Response(_)), "{json}");
        }
        assert_matches!(
            latest(Reply::status(500)).release,
            Err(UpdateError::Response(_))
        );
    }

    #[test]
    fn a_refusal_says_how_long_to_wait() {
        let refused = |reply| match latest(reply).release {
            Err(UpdateError::RateLimited { wait }) => Some(wait.as_secs()),
            _ => None,
        };
        assert_eq!(
            refused(Reply::status(403).with("retry-after", "300")),
            Some(300)
        );
        assert_eq!(refused(Reply::status(429)), Some(60));
        // Not from GitHub's limit, but a company's filter, for example
        assert_eq!(refused(Reply::status(403)), None);
    }

    #[test]
    fn the_last_request_before_the_limit_is_a_warning() {
        let json = release_json("0.3.0", "", b"abc");
        let reply = Reply::ok(&json)
            .with("x-ratelimit-remaining", "0")
            .with("x-ratelimit-reset", "0");
        assert!(latest(reply.clone()).wait.is_some());
        assert!(latest(Reply::ok(&json)).wait.is_none());

        // Also if the connection is lost after it
        let answer = latest(reply.cut_after(10));
        assert_matches!(answer.release, Err(UpdateError::Connection(_)));
        assert!(answer.wait.is_some());
    }

    #[test]
    fn an_unreachable_server_is_a_connection_error() {
        let feed = ReleaseFeed::new("http://127.0.0.1:1/", &Version::new(0, 2, 0)).unwrap();
        assert_matches!(feed.latest().release, Err(UpdateError::Connection(_)));
    }
}
