#![expect(clippy::unwrap_used)]

use super::super::test_server::{Reply, TestServer, release_json};
use super::*;
use crate::app_dirs::AppDirs;
use crate::config::{AppConfig, ConfigFile, ConfigStore};
use crate::icons::IconStore;
use crate::monitor::WatchList;
use parking_lot::Mutex;
use std::fs;
use tempfile::TempDir;

const CONTENT: &[u8] = b"new version";
const HOUR: u64 = 60 * 60;

/// What the server has to offer
#[derive(Clone)]
struct Offer {
    tag: &'static str,
    has_package: bool,
    content: &'static [u8],
    refusal: Option<Reply>,
    /// Whether GitHub allows no request after this one
    is_last: bool,
}

struct Fixture {
    updater: Updater,
    offer: Arc<Mutex<Offer>>,
    server: TestServer,
    statuses: mpsc::Receiver<UpdateStatus>,
    exe: PathBuf,
    dir: TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self::started(Start::Normal)
    }

    /// Version 1.0.0, while 2.0.0 is the latest
    fn started(start: Start) -> Self {
        let offer = Arc::new(Mutex::new(Offer {
            tag: "2.0.0",
            has_package: true,
            content: CONTENT,
            refusal: None,
            is_last: false,
        }));
        let offered = Arc::clone(&offer);
        let server = TestServer::start(move |request| {
            let offer = offered.lock().clone();
            if let Some(refusal) = offer.refusal {
                return refusal;
            }
            if request.starts_with("GET /exe") {
                return Reply::ok(offer.content);
            }
            let host = request
                .lines()
                .find_map(|line| line.strip_prefix("host: "))
                .unwrap();
            let json = release_json(offer.tag, &format!("http://{host}/exe"), CONTENT);
            let reply = Reply::ok(if offer.has_package {
                json
            } else {
                json.replace("easyhdr.exe", "something else")
            });
            if offer.is_last {
                reply
                    .with("x-ratelimit-remaining", "0")
                    .with("x-ratelimit-reset", "0")
            } else {
                reply
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("easyhdr.exe");
        fs::write(&exe, "old version").unwrap();
        let dirs = AppDirs::at(dir.path().join("data"));
        let library = AppLibrary::new(
            ConfigStore::new(ConfigFile::new(dirs.config_file()), AppConfig::default()),
            IconStore::new(dirs.icon_cache()),
            Arc::new(WatchList::new(mpsc::channel().0)),
        );
        let version = Version::new(1, 0, 0);
        let (sender, statuses) = mpsc::channel();
        let mut updater = Updater::new(
            version.clone(),
            Arc::new(library),
            ReleaseFeed::new(server.url("/latest"), &version),
            Installation::at(exe.clone()),
            start,
            move |status| sender.send(status).unwrap(),
        );
        updater.probe = |_, _| Ok(());
        updater.can_restart = || true;
        updater.settle_last_update();
        Self {
            updater,
            offer,
            server,
            statuses,
            exe,
            dir,
        }
    }

    fn manual() -> Self {
        let test = Self::new();
        test.prefer(|preferences| preferences.automatic_updates = false);
        test
    }

    fn prefer(&self, change: impl FnOnce(&mut UserPreferences)) {
        self.updater.library.update_preferences(change).unwrap();
    }

    fn preferences(&self) -> UserPreferences {
        self.updater
            .library
            .read(|config| config.preferences.clone())
    }

    fn command(&mut self, command: Command) -> Vec<&'static str> {
        let _ = self.updater.handle(command);
        self.seen()
    }

    fn scheduled_check(&mut self) -> Vec<&'static str> {
        self.updater.check(false);
        self.seen()
    }

    /// The names of the statuses since the last time, without repetitions
    fn seen(&self) -> Vec<&'static str> {
        let mut names: Vec<_> = self
            .statuses
            .try_iter()
            .map(|status| name(&status))
            .collect();
        names.dedup();
        names
    }

    fn hours_until_check(&self) -> u64 {
        let wait = self.updater.next_check - Instant::now();
        (wait.as_secs() + 1) / HOUR
    }

    fn installed(&self) -> String {
        fs::read_to_string(&self.exe).unwrap()
    }

    fn has_leftovers(&self) -> bool {
        self.dir.path().join("easyhdr.exe.update").exists()
    }
}

fn name(status: &UpdateStatus) -> &'static str {
    match status {
        UpdateStatus::Idle => "idle",
        UpdateStatus::Checking => "checking",
        UpdateStatus::UpToDate => "up to date",
        UpdateStatus::Announced { .. } => "announced",
        UpdateStatus::Available { .. } => "available",
        UpdateStatus::Downloading { .. } => "downloading",
        UpdateStatus::Ready { .. } => "ready",
        UpdateStatus::Installing { .. } => "installing",
        UpdateStatus::Installed => "installed",
        UpdateStatus::Updated => "updated",
        UpdateStatus::RolledBack { .. } => "rolled back",
        UpdateStatus::CheckFailed { .. } => "check failed",
        UpdateStatus::Failed { error, .. } => match error {
            UpdateError::Corrupt(_) => "corrupt",
            UpdateError::DoesNotStart(_) => "does not start",
            UpdateError::RateLimited { .. } => "rate limited",
            _ => "failed",
        },
    }
}

const NOTHING: [&str; 0] = [];

#[test]
fn an_update_goes_from_the_check_to_the_swap() {
    let mut test = Fixture::new();
    assert_eq!(test.scheduled_check(), ["downloading", "ready"]);
    assert_eq!(test.preferences().cached_latest_version, "2.0.0");
    assert_eq!(test.installed(), "old version");

    assert!(test.updater.handle(Command::Install).is_break());
    assert_eq!(test.seen(), ["installing", "installed"]);
    assert_eq!(test.installed(), "new version");
}

#[test]
fn an_update_installs_itself_only_when_nobody_is_disturbed() {
    let mut test = Fixture::new();
    test.command(Command::SetQuiet(true));
    assert_eq!(test.updater.install_at(), None);
    test.scheduled_check();
    let at = test.updater.install_at().unwrap();
    // Being told twice does not start the time again
    test.command(Command::SetQuiet(true));
    assert_eq!(test.updater.install_at(), Some(at));

    test.command(Command::SetQuiet(false));
    assert_eq!(test.updater.install_at(), None);
    test.command(Command::SetQuiet(true));
    assert!(test.updater.install_at().unwrap() >= at);

    test.prefer(|preferences| preferences.automatic_updates = false);
    assert_eq!(test.updater.install_at(), None);
    test.prefer(|preferences| preferences.automatic_updates = true);
    assert!(test.updater.install_at().is_some());
}

#[test]
fn an_installation_without_a_click_stops_for_the_user_until_the_last_moment() {
    let mut test = Fixture::new();
    test.scheduled_check();
    test.seen();
    let (sender, commands) = mpsc::channel();
    let long_quiet = Instant::now().checked_sub(QUIET_PERIOD);

    test.updater.quiet_since = long_quiet;
    sender.send(Command::SetQuiet(false)).unwrap();
    assert!(test.updater.install(Some(&commands)).is_continue());
    assert_eq!(test.seen(), ["installing", "ready"]);
    assert_eq!(test.installed(), "old version");

    // What another command has reported is not covered by "ready"
    test.updater.quiet_since = long_quiet;
    test.offer.lock().tag = "1.0.0";
    sender.send(Command::Check).unwrap();
    assert!(test.updater.install(Some(&commands)).is_continue());
    assert_eq!(test.seen(), ["installing", "checking", "up to date"]);

    test.offer.lock().tag = "2.0.0";
    test.scheduled_check();
    test.seen();
    test.updater.quiet_since = long_quiet;
    test.updater.can_restart = || false;
    assert!(test.updater.handle_next(&commands).is_continue());
    assert_eq!(test.seen(), NOTHING);

    test.updater.quiet_since = long_quiet;
    test.updater.can_restart = || true;
    assert!(test.updater.handle_next(&commands).is_break());
    assert_eq!(test.seen(), ["installing", "installed"]);
}

#[test]
fn without_automatic_updates_every_step_takes_a_click() {
    let mut test = Fixture::manual();
    assert_eq!(test.scheduled_check(), ["available"]);
    // Only news
    assert_eq!(test.scheduled_check(), NOTHING);
    assert_eq!(test.command(Command::Download), ["downloading", "ready"]);
    test.command(Command::SetQuiet(true));
    assert_eq!(test.updater.install_at(), None);
    test.command(Command::Install);
    assert_eq!(test.installed(), "new version");
}

#[test]
fn switching_automatic_updates_on_starts_the_download() {
    let mut test = Fixture::manual();
    assert_eq!(test.command(Command::PreferencesChanged), NOTHING);
    test.scheduled_check();
    test.prefer(|preferences| preferences.automatic_updates = true);
    assert_eq!(
        test.command(Command::PreferencesChanged),
        ["downloading", "ready"]
    );
    assert_eq!(test.command(Command::PreferencesChanged), NOTHING);
}

#[test]
fn only_a_check_by_the_user_reports_that_there_is_nothing() {
    let mut test = Fixture::new();
    for tag in ["1.0.0", "0.9.0"] {
        test.offer.lock().tag = tag;
        assert_eq!(test.scheduled_check(), NOTHING);
        assert_eq!(test.command(Command::Check), ["checking", "up to date"]);
    }
    test.offer.lock().refusal = Some(Reply::status(500));
    assert_eq!(test.scheduled_check(), NOTHING);
    assert_eq!(test.command(Command::Check), ["checking", "check failed"]);
}

#[test]
fn a_release_without_an_executable_is_tried_again_soon() {
    let mut test = Fixture::new();
    test.offer.lock().has_package = false;
    assert_eq!(test.scheduled_check(), ["announced"]);
    assert_eq!(test.hours_until_check(), 0);
    assert_eq!(test.scheduled_check(), NOTHING);

    test.offer.lock().has_package = true;
    assert_eq!(test.scheduled_check(), ["downloading", "ready"]);
    assert_eq!(test.hours_until_check(), 6);
}

#[test]
fn a_withdrawn_release_is_forgotten() {
    let mut test = Fixture::new();
    test.scheduled_check();
    test.offer.lock().tag = "1.0.0";
    assert_eq!(test.scheduled_check(), ["idle"]);
    assert!(!test.has_leftovers());
    assert_eq!(test.command(Command::Install), NOTHING);
}

#[test]
fn a_corrupt_download_is_not_installed_and_tried_less_and_less_often() {
    let mut test = Fixture::new();
    test.offer.lock().content = b"other bytes";
    for hours in [1, 2, 4, 6] {
        assert_eq!(test.scheduled_check(), ["downloading", "corrupt"]);
        assert_eq!(test.hours_until_check(), hours);
    }
    assert_eq!(test.command(Command::Install), NOTHING);
    assert_eq!(test.installed(), "old version");
}

#[test]
fn a_download_that_changed_on_the_disk_is_not_installed() {
    let mut test = Fixture::new();
    test.scheduled_check();
    fs::write(&test.updater.ready.as_ref().unwrap().path, "NEW VERSION").unwrap();
    assert_eq!(test.command(Command::Install), ["installing", "corrupt"]);
    assert_eq!(test.installed(), "old version");
    // The next download replaces it
    assert_eq!(test.command(Command::Download), ["downloading", "ready"]);
}

#[test]
fn a_version_that_does_not_start_is_only_installed_again_by_a_click() {
    let mut test = Fixture::new();
    test.updater.probe = |_, _| Err(UpdateError::DoesNotStart("crashed".to_string()));
    test.scheduled_check();
    assert_eq!(
        test.command(Command::Install),
        ["installing", "does not start"]
    );
    assert_eq!(test.installed(), "old version");
    assert_eq!(test.preferences().broken_update, "2.0.0");

    assert_eq!(test.scheduled_check(), NOTHING);
    assert_eq!(test.command(Command::Download), ["downloading", "ready"]);

    test.offer.lock().tag = "2.0.1";
    assert_eq!(test.scheduled_check(), ["downloading", "ready"]);
}

#[test]
fn a_version_that_was_rolled_back_is_remembered() {
    let failed = "2.0.0".to_string();
    let mut test = Fixture::started(Start::RolledBack { failed });
    assert_eq!(test.seen(), ["rolled back"]);
    assert_eq!(test.preferences().broken_update, "2.0.0");
    // What went wrong stays visible, but the user can try again
    assert_eq!(test.scheduled_check(), NOTHING);
    assert_eq!(test.command(Command::Download), ["downloading", "ready"]);
    test.command(Command::SetQuiet(true));
    assert_eq!(test.updater.install_at(), None);
}

#[test]
fn trying_a_broken_version_again_takes_one_click() {
    let mut test = Fixture::new();
    test.prefer(|preferences| preferences.broken_update = "2.0.0".to_string());
    assert_eq!(
        test.command(Command::Download),
        ["checking", "available", "downloading", "ready"]
    );
}

#[test]
fn a_new_version_says_so_once() {
    let mut test = Fixture::started(Start::Updated);
    assert_eq!(test.seen(), NOTHING);
    assert_eq!(test.command(Command::ConfirmStart), ["updated"]);
    assert_eq!(test.command(Command::ConfirmStart), NOTHING);
}

/// The old version would take a download for a new version that hangs.
#[test]
fn nothing_comes_before_the_confirmation() {
    let mut test = Fixture::started(Start::Updated);
    test.updater.next_check = Instant::now();
    let (sender, commands) = mpsc::channel();
    sender.send(Command::SetQuiet(true)).unwrap();
    sender.send(Command::ConfirmStart).unwrap();
    for _ in 0..2 {
        assert!(test.updater.handle_next(&commands).is_continue());
    }
    assert_eq!(test.seen(), ["updated"]);
    assert!(test.updater.handle_next(&commands).is_continue());
    assert_eq!(test.seen(), ["downloading", "ready"]);
}

#[test]
fn github_is_left_alone_as_long_as_it_wants() {
    let mut test = Fixture::new();
    test.offer.lock().refusal = Some(Reply::status(403).with("retry-after", "7200"));
    assert_eq!(test.scheduled_check(), NOTHING);
    assert_eq!(test.hours_until_check(), 2);

    // Also if the user asks, and after a restart
    for _ in 0..2 {
        assert_eq!(test.command(Command::Check), ["check failed"]);
    }
    assert_eq!(test.server.requests().len(), 1);

    // Unless the clock was wrong
    test.offer.lock().refusal = None;
    test.prefer(|preferences| preferences.no_update_check_before = u64::MAX);
    assert_eq!(test.scheduled_check(), ["downloading", "ready"]);
}

#[test]
fn the_last_request_before_the_limit_does_not_stop_the_download() {
    let mut test = Fixture::new();
    test.offer.lock().is_last = true;
    assert_eq!(test.scheduled_check(), ["downloading", "ready"]);
    // What is known counts, even if GitHub does not answer now
    assert_eq!(test.command(Command::Check), ["ready"]);
}

#[test]
fn an_offer_outlives_a_failed_check() {
    let mut test = Fixture::manual();
    test.scheduled_check();
    test.offer.lock().refusal = Some(Reply::status(500));
    assert_eq!(test.command(Command::Check), ["checking", "available"]);
}

#[test]
fn trying_again_without_an_executable_has_an_answer() {
    let mut test = Fixture::new();
    test.prefer(|preferences| preferences.broken_update = "2.0.0".to_string());
    test.offer.lock().has_package = false;
    assert_eq!(test.scheduled_check(), NOTHING);
    assert_eq!(test.command(Command::Download), ["announced"]);
}

#[test]
fn a_file_in_the_place_of_the_folder_is_reported() {
    let mut test = Fixture::new();
    fs::write(test.dir.path().join("easyhdr.exe.update"), "").unwrap();
    assert_eq!(test.scheduled_check(), ["failed"]);
    assert_eq!(test.installed(), "old version");
}
