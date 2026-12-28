//! Fetching the executable of a release.

use super::digest::Fingerprint;
use super::error::UpdateError;
use super::http;
use super::release::Package;
use reqwest::StatusCode;
use reqwest::blocking::Response;
use reqwest::header::RANGE;
use semver::Version;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::thread;
use std::time::Duration;
use tracing::{debug, info, warn};

/// How often to reconnect until the next scheduled attempt
const ATTEMPTS: u32 = 5;

pub(super) struct Downloader {
    /// The one that asks
    version: Version,
    /// Before the first reconnect. Doubles with every further one.
    pause: Duration,
}

impl Downloader {
    pub fn new(version: Version, pause: Duration) -> Self {
        Self { version, pause }
    }

    /// Download a package, and make sure that it is complete and safely on the disk.
    ///
    /// Continues with what an earlier attempt left at `path`, and leaves it there if the connection
    /// is lost. `on_progress` receives the number of bytes that are there.
    pub fn download(
        &self,
        package: &Package,
        path: &Path,
        on_progress: &mut dyn FnMut(u64),
    ) -> Result<(), UpdateError> {
        let is_continued = stored_size(package, path)? > 0;
        self.fetch(package, path, on_progress)?;
        let Err(mut error) = verify_or_delete(&package.fingerprint, path) else {
            return Ok(());
        };
        if is_continued {
            // Only the new part may be fine, for example after a power failure
            info!("Starting the download again: {error}");
            self.fetch(package, path, on_progress)?;
            match verify_or_delete(&package.fingerprint, path) {
                Ok(()) => return Ok(()),
                Err(e) => error = e,
            }
        }
        Err(error)
    }

    /// Get all bytes, reconnecting if necessary.
    fn fetch(
        &self,
        package: &Package,
        path: &Path,
        on_progress: &mut dyn FnMut(u64),
    ) -> Result<(), UpdateError> {
        let mut attempt = 1;
        loop {
            match self.fetch_rest(package, path, on_progress) {
                Err(UpdateError::Connection(e)) if attempt < ATTEMPTS => {
                    let pause = self.pause * 2_u32.pow(attempt - 1);
                    warn!("The download was interrupted, continuing in {pause:?}: {e}");
                    thread::sleep(pause);
                    attempt += 1;
                }
                result => return result,
            }
        }
    }

    fn fetch_rest(
        &self,
        package: &Package,
        path: &Path,
        on_progress: &mut dyn FnMut(u64),
    ) -> Result<(), UpdateError> {
        let size = package.fingerprint.size;
        let stored = stored_size(package, path)?;
        on_progress(stored);
        if stored == size {
            return Ok(());
        }

        let client = http::client(&self.version).map_err(http::connection_error)?;
        let mut request = client.get(&package.url);
        if stored > 0 {
            info!("Continuing the download at {stored} of {size} bytes");
            request = request.header(RANGE, format!("bytes={stored}-"));
        } else {
            info!("Downloading {size} bytes from {}", package.url);
        }
        let response = http::check(request.send().map_err(http::connection_error)?)?;

        // A server may ignore the range and send everything
        let continues = response.status() == StatusCode::PARTIAL_CONTENT;
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .append(continues)
            .truncate(!continues)
            .open(path)
            .map_err(UpdateError::storage)?;
        let start = if continues { stored } else { 0 };
        let received = copy(response, &mut file, start, size, on_progress)?;
        file.sync_all().map_err(UpdateError::storage)?;
        if received < size {
            let lost = format!("it ended after {received} of {size} bytes");
            return Err(UpdateError::Connection(lost.into()));
        }
        Ok(())
    }
}

/// How much of the package is there. A file that is too long cannot be a part of it.
fn stored_size(package: &Package, path: &Path) -> Result<u64, UpdateError> {
    match fs::metadata(path) {
        Ok(file) if file.len() <= package.fingerprint.size => Ok(file.len()),
        Ok(_) => {
            fs::remove_file(path).map_err(UpdateError::storage)?;
            Ok(0)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(e) => Err(UpdateError::storage(e)),
    }
}

/// Store what arrives, but not more than was announced. Returns how much there is, together with
/// the bytes that were there at the `start`.
fn copy(
    response: Response,
    file: &mut File,
    start: u64,
    size: u64,
    on_progress: &mut dyn FnMut(u64),
) -> Result<u64, UpdateError> {
    // One byte more shows that it is another file
    let mut response = response.take(size - start + 1);
    let mut received = start;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match response.read(&mut buffer) {
            Ok(0) => return Ok(received),
            Ok(count) => {
                file.write_all(&buffer[..count])
                    .map_err(UpdateError::storage)?;
                received += count as u64;
                on_progress(received.min(size));
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => {
                debug!("Lost the connection after {received} bytes");
                return Err(UpdateError::Connection(e.into()));
            }
        }
    }
}

/// A file that does not match is of no use for the next attempt either.
fn verify_or_delete(fingerprint: &Fingerprint, path: &Path) -> Result<(), UpdateError> {
    fingerprint.verify(path).inspect_err(|_| {
        if let Err(e) = fs::remove_file(path) {
            warn!("Failed to delete a broken download: {e}");
        }
    })
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::super::test_server::{Reply, TestServer, fingerprint};
    use super::*;
    use std::assert_matches;
    use std::path::PathBuf;
    use tempfile::TempDir;

    const CONTENT: &[u8] = b"the executable of a new version";

    struct Fixture {
        server: TestServer,
        path: PathBuf,
        progress: Vec<u64>,
        _dir: TempDir,
    }

    impl Fixture {
        fn new(answer: impl Fn(&str) -> Reply + Send + 'static) -> Self {
            let dir = tempfile::tempdir().unwrap();
            Self {
                server: TestServer::start(answer),
                path: dir.path().join("file"),
                progress: Vec::new(),
                _dir: dir,
            }
        }

        fn download(&mut self) -> Result<(), UpdateError> {
            let package = Package {
                url: self.server.url("/exe"),
                fingerprint: fingerprint(CONTENT),
            };
            Downloader::new(Version::new(0, 2, 0), Duration::ZERO).download(
                &package,
                &self.path,
                &mut |received| self.progress.push(received),
            )
        }

        fn stored(&self) -> Option<Vec<u8>> {
            fs::read(&self.path).ok()
        }
    }

    /// The answer of a server that can continue
    fn part(request: &str) -> Reply {
        let start = request
            .lines()
            .find_map(|line| line.strip_prefix("range: bytes=")?.strip_suffix('-'))
            .map(|start| start.parse::<usize>().unwrap());
        match start {
            Some(start) => Reply::status(206).body(&CONTENT[start..]),
            None => Reply::ok(CONTENT),
        }
    }

    #[test]
    fn progress_ends_with_the_complete_file() {
        let mut test = Fixture::new(part);
        test.download().unwrap();
        assert_eq!(test.stored().unwrap(), CONTENT);
        assert_eq!(test.progress.first(), Some(&0));
        assert_eq!(test.progress.last(), Some(&(CONTENT.len() as u64)));

        // Nothing is left to be fetched
        test.download().unwrap();
        assert_eq!(test.server.requests().len(), 1);
    }

    #[test]
    fn a_lost_connection_is_continued() {
        let mut test = Fixture::new(|request| part(request).cut_after(10));
        test.download().unwrap();
        assert_eq!(test.stored().unwrap(), CONTENT);
        let requests = test.server.requests();
        assert_eq!(requests.len(), 4);
        assert!(requests[1].contains("range: bytes=10-"), "{}", requests[1]);
        assert!(test.progress.is_sorted());
    }

    #[test]
    fn what_arrived_is_kept_when_the_connection_does_not_come_back() {
        let mut test = Fixture::new(|request| part(request).cut_after(1));
        assert_matches!(test.download(), Err(UpdateError::Connection(_)));
        assert_eq!(test.stored().unwrap(), &CONTENT[..5]);
        assert_matches!(test.download(), Err(UpdateError::Connection(_)));
        assert_eq!(test.stored().unwrap(), &CONTENT[..10]);
    }

    #[test]
    fn a_server_can_ignore_the_range() {
        let mut test = Fixture::new(|_| Reply::ok(CONTENT));
        fs::write(&test.path, &CONTENT[..7]).unwrap();
        test.download().unwrap();
        assert_eq!(test.stored().unwrap(), CONTENT);
    }

    #[test]
    fn wrong_content_is_deleted() {
        let changed = CONTENT.to_ascii_uppercase();
        let longer = [CONTENT, b"!"].concat();
        for content in [changed, longer] {
            let mut test = Fixture::new(move |_| Reply::ok(&content));
            assert_matches!(test.download(), Err(UpdateError::Corrupt(_)));
            assert_eq!(test.stored(), None);
            assert_eq!(test.server.requests().len(), 1);
        }
    }

    #[test]
    fn a_broken_first_part_is_downloaded_again() {
        for stored in [&b"garbage"[..], &[b'x'; CONTENT.len()], &[b'x'; 999]] {
            let mut test = Fixture::new(part);
            fs::write(&test.path, stored).unwrap();
            test.download().unwrap();
            assert_eq!(test.stored().unwrap(), CONTENT);
        }
    }

    #[test]
    fn refusals_are_not_retried() {
        let mut test = Fixture::new(|_| Reply::status(429).with("retry-after", "90"));
        assert_matches!(
            test.download(),
            Err(UpdateError::RateLimited { wait }) if wait.as_secs() == 90
        );
        let mut test = Fixture::new(|_| Reply::status(404));
        assert_matches!(test.download(), Err(UpdateError::Response(_)));
        assert_eq!(test.server.requests().len(), 1);
    }
}
