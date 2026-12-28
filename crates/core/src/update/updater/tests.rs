#![expect(clippy::unwrap_used)]

use super::super::memory::Memory;
use super::super::test_server::{Reply, TestServer, release_json};
use super::*;
use parking_lot::Mutex;
use std::fs;
use std::io;
use tempfile::TempDir;

const CONTENT: &[u8] = b"new version";
const NEW: Version = Version::new(2, 0, 0);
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

struct Settings {
    is_automatic: bool,
    memory: Memory,
}

impl UpdateSettings for Mutex<Settings> {
    fn is_automatic(&self) -> bool {
        self.lock().is_automatic
    }

    fn memory(&self) -> Memory {
        self.lock().memory.clone()
    }

    fn remember(&self, memory: &Memory) -> io::Result<()> {
        self.lock().memory = memory.clone();
        Ok(())
    }
}

struct Fixture {
    updater: Updater,
    settings: Arc<Mutex<Settings>>,
    offer: Arc<Mutex<Offer>>,
    server: TestServer,
    statuses: mpsc::Receiver<UpdateStatus>,
    exe: PathBuf,
    dir: TempDir,
}

impl Fixture {
    /// Version 1.0.0, while 2.0.0 is the latest
    fn new() -> Self {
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
        let settings = Arc::new(Mutex::new(Settings {
            is_automatic: true,
            memory: Memory::default(),
        }));
        let version = Version::new(1, 0, 0);
        let (sender, statuses) = mpsc::channel();
        let mut updater = Updater::new(
            version.clone(),
            Arc::<Mutex<Settings>>::clone(&settings),
            ReleaseFeed::new(server.url("/latest"), &version),
            Installation::at(exe.clone()),
            || true,
            move |status| sender.send(status).unwrap(),
        );
        updater.probe = |_, _| Ok(());
        Self {
            updater,
            settings,
            offer,
            server,
            statuses,
            exe,
            dir,
        }
    }

    fn manual() -> Self {
        let test = Self::new();
        test.settings.lock().is_automatic = false;
        test
    }

    /// With what an earlier session has remembered
    fn remembering(memory: Memory) -> Self {
        let mut test = Self::new();
        test.settings.lock().memory = memory;
        test.restart(Moment::now());
        test
    }

    fn restart(&mut self, now: Moment) {
        self.updater.plan = Plan::new(Arc::<Mutex<Settings>>::clone(&self.settings), now);
    }

    fn memory(&self) -> Memory {
        self.settings.memory()
    }

    /// Whatever has happened, nobody has been disturbed for long enough.
    fn has_long_been_quiet(&mut self) {
        let long_ago = Instant::now().checked_sub(Duration::from_mins(1)).unwrap();
        self.updater.plan.set_quiet(false, long_ago);
        self.updater.plan.set_quiet(true, long_ago);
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
        let wait = self.updater.plan.next().0 - Instant::now();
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
    assert_eq!(test.memory().latest_version, Some(NEW));
    assert_eq!(test.installed(), "old version");

    assert!(test.updater.handle(Command::Install).is_break());
    assert_eq!(test.seen(), ["installing", "installed"]);
    assert_eq!(test.installed(), "new version");
}

#[test]
fn an_installation_without_a_click_stops_for_the_user_until_the_last_moment() {
    let mut test = Fixture::new();
    test.scheduled_check();
    test.seen();
    let (sender, commands) = mpsc::channel();

    test.has_long_been_quiet();
    sender.send(Command::SetQuiet(false)).unwrap();
    assert!(test.updater.install(Some(&commands)).is_continue());
    assert_eq!(test.seen(), ["installing", "ready"]);
    assert_eq!(test.installed(), "old version");

    // What another command has reported is not covered by "ready"
    test.has_long_been_quiet();
    test.offer.lock().tag = "1.0.0";
    sender.send(Command::Check).unwrap();
    assert!(test.updater.install(Some(&commands)).is_continue());
    assert_eq!(test.seen(), ["installing", "checking", "up to date"]);

    test.offer.lock().tag = "2.0.0";
    test.scheduled_check();
    test.seen();
    test.has_long_been_quiet();
    test.updater.can_restart = Box::new(|| false);
    assert!(test.updater.handle_next(&commands).is_continue());
    assert_eq!(test.seen(), NOTHING);

    test.has_long_been_quiet();
    test.updater.can_restart = Box::new(|| true);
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
    test.has_long_been_quiet();
    assert!(!test.updater.plan.may_install_itself(Instant::now()));
    test.command(Command::Install);
    assert_eq!(test.installed(), "new version");
}

#[test]
fn switching_automatic_updates_on_starts_the_download() {
    let mut test = Fixture::manual();
    assert_eq!(test.command(Command::PreferencesChanged), NOTHING);
    test.scheduled_check();
    test.settings.lock().is_automatic = true;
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
    // Nothing newer is known
    assert_eq!(test.memory().latest_version, Some(Version::new(0, 9, 0)));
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
    fs::write(&test.updater.plan.ready().unwrap().path, "NEW VERSION").unwrap();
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
    assert_eq!(test.memory().broken_version, Some(NEW));

    assert_eq!(test.scheduled_check(), NOTHING);
    assert_eq!(test.command(Command::Download), ["downloading", "ready"]);

    test.offer.lock().tag = "2.0.1";
    assert_eq!(test.scheduled_check(), ["downloading", "ready"]);
}

#[test]
fn a_version_that_was_rolled_back_is_remembered() {
    let failed = "2.0.0".to_string();
    let mut test = Fixture::new();
    let (_sender, commands) = mpsc::channel();
    let flow = test
        .updater
        .settle_last_update(Start::RolledBack { failed }, &commands);
    assert!(flow.is_continue());
    assert_eq!(test.seen(), ["rolled back"]);
    assert_eq!(test.memory().broken_version, Some(NEW));
    // What went wrong stays visible, but the user can try again
    assert_eq!(test.scheduled_check(), NOTHING);
    assert_eq!(test.command(Command::Download), ["downloading", "ready"]);
    test.has_long_been_quiet();
    assert!(!test.updater.plan.may_install_itself(Instant::now()));
}

#[test]
fn trying_a_broken_version_again_takes_one_click() {
    let mut test = Fixture::remembering(Memory {
        broken_version: Some(NEW),
        ..Memory::default()
    });
    assert_eq!(
        test.command(Command::Download),
        ["checking", "available", "downloading", "ready"]
    );
}

/// The old version would take a download for a new version that hangs.
#[test]
fn nothing_comes_before_the_confirmation() {
    let mut test = Fixture::new();
    // The first check has been due for a while
    let now = Moment::now();
    let instant = now.instant.checked_sub(Duration::from_mins(1)).unwrap();
    test.restart(Moment { instant, ..now });
    let (sender, commands) = mpsc::channel();
    sender.send(Command::SetQuiet(true)).unwrap();
    sender.send(Command::ConfirmStart).unwrap();
    let flow = test.updater.settle_last_update(Start::Updated, &commands);
    assert!(flow.is_continue());
    assert_eq!(test.seen(), ["updated"]);
    assert_eq!(test.server.requests().len(), 0);

    assert!(test.updater.handle_next(&commands).is_continue());
    assert_eq!(test.seen(), ["downloading", "ready"]);
    // It was quiet all the time
    assert_eq!(test.updater.plan.next().1, Due::Installation);
    // And only said once
    assert_eq!(test.command(Command::ConfirmStart), NOTHING);
}

#[test]
fn a_click_confirms_a_new_version_as_well() {
    let mut test = Fixture::new();
    let (sender, commands) = mpsc::channel();
    sender.send(Command::Check).unwrap();
    let flow = test.updater.settle_last_update(Start::Updated, &commands);
    assert!(flow.is_continue());
    assert_eq!(test.seen(), ["updated", "checking", "downloading", "ready"]);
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
        test.restart(Moment::now());
    }
    assert_eq!(test.server.requests().len(), 1);

    // Unless the clock was wrong
    test.offer.lock().refusal = None;
    test.settings.lock().memory.no_check_before = u64::MAX;
    test.restart(Moment::now());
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
    let mut test = Fixture::remembering(Memory {
        broken_version: Some(NEW),
        ..Memory::default()
    });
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
