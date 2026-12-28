//! What all requests to GitHub have in common.

use super::error::UpdateError;
use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use reqwest::header::{HeaderMap, RETRY_AFTER};
use semver::Version;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How long a connection may take, or stay silent
const TIMEOUT: Duration = Duration::from_secs(30);
/// The least that GitHub asks for if it does not say how long to wait
const MIN_WAIT: Duration = Duration::from_mins(1);
/// GitHub counts by the hour. Anything much longer is a mistake, or a wrong clock.
pub(super) const MAX_WAIT: Duration = Duration::from_hours(24);

/// Made for each use, because hours pass between two of them. Only talks HTTPS, except to the servers
/// of tests.
pub(super) fn client(version: &Version) -> reqwest::Result<Client> {
    Client::builder()
        .timeout(TIMEOUT)
        .https_only(!cfg!(any(test, feature = "update-source-override")))
        .user_agent(format!("EasyHDR/{version}"))
        .build()
}

/// Sort out the answers that are none.
pub(super) fn check(response: Response) -> Result<Response, UpdateError> {
    let is_refused = matches!(
        response.status(),
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS
    );
    if is_refused && let Some(wait) = requested_wait(response.headers(), SystemTime::now()) {
        return Err(UpdateError::RateLimited { wait });
    }
    if response.status() == StatusCode::TOO_MANY_REQUESTS {
        return Err(UpdateError::RateLimited { wait: MIN_WAIT });
    }
    response
        .error_for_status()
        .map_err(|e| UpdateError::Response(e.into()))
}

/// How long GitHub wants no more requests, if it says so. Also part of the last answer before the
/// limit.
pub(super) fn requested_wait(headers: &HeaderMap, now: SystemTime) -> Option<Duration> {
    let number = |name: &str| headers.get(name)?.to_str().ok()?.trim().parse::<u64>().ok();
    let wait = if let Some(seconds) = number(RETRY_AFTER.as_str()) {
        Duration::from_secs(seconds)
    } else if number("x-ratelimit-remaining")? == 0 {
        let now = now.duration_since(UNIX_EPOCH).unwrap_or_default();
        Duration::from_secs(number("x-ratelimit-reset")?).saturating_sub(now)
    } else {
        return None;
    };
    Some(wait.clamp(MIN_WAIT, MAX_WAIT))
}

pub(super) fn connection_error(error: reqwest::Error) -> UpdateError {
    UpdateError::Connection(error.into())
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn github_says_when_to_come_back() {
        let now = UNIX_EPOCH + Duration::from_secs(1_000_000);
        let wait = |headers: &[(&'static str, &str)]| {
            let headers = headers
                .iter()
                .map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap()))
                .collect();
            requested_wait(&headers, now).map(|wait| wait.as_secs())
        };
        let used_up = ("x-ratelimit-remaining", "0");

        assert_eq!(wait(&[]), None);
        assert_eq!(
            wait(&[
                ("x-ratelimit-remaining", "1"),
                ("x-ratelimit-reset", "1000900")
            ]),
            None
        );
        assert_eq!(
            wait(&[used_up, ("x-ratelimit-reset", "1000900")]),
            Some(900)
        );
        assert_eq!(
            wait(&[
                ("retry-after", "120"),
                used_up,
                ("x-ratelimit-reset", "1000900")
            ]),
            Some(120)
        );
        // In the past, and in the far future
        assert_eq!(wait(&[used_up, ("x-ratelimit-reset", "5")]), Some(60));
        assert_eq!(wait(&[("retry-after", "99999999")]), Some(24 * 60 * 60));
    }
}
