#![expect(clippy::unwrap_used)]

use super::super::test_server::fingerprint;
use super::*;
use std::assert_matches;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

const NEW: Version = Version::new(2, 0, 0);

struct Settings {
    is_automatic: AtomicBool,
    memory: Memory,
}

impl UpdateSettings for Settings {
    fn is_automatic(&self) -> bool {
        self.is_automatic.load(Ordering::Relaxed)
    }

    fn memory(&self) -> Memory {
        self.memory.clone()
    }

    fn remember(&self, _: &Memory) -> io::Result<()> {
        Ok(())
    }
}

fn plan(memory: Memory) -> (Plan, Arc<Settings>, Instant) {
    let settings = Arc::new(Settings {
        is_automatic: true.into(),
        memory,
    });
    let now = Moment::now();
    let plan = Plan::new(Arc::<Settings>::clone(&settings), now);
    (plan, settings, now.instant)
}

fn release() -> Release {
    Release {
        version: NEW,
        package: Some(Package {
            url: "https://example.org/exe".to_string(),
            fingerprint: fingerprint(b"new"),
        }),
    }
}

/// Consider the release, and carry out the download that has to follow.
fn download(plan: &mut Plan, now: Instant, result: Result<PathBuf, UpdateError>) -> UpdateStatus {
    match plan.consider(release(), false, now) {
        Some(Step::Download(version, package)) => plan.downloaded(version, package, result, now),
        other => panic!("not a download: {other:?}"),
    }
}

#[test]
fn an_update_installs_itself_only_when_nobody_is_disturbed() {
    let (mut plan, settings, now) = plan(Memory::default());
    let second = Duration::from_secs(1);
    plan.set_quiet(true, now);
    assert_eq!(plan.next().1, Due::Check);
    download(&mut plan, now, Ok("new.exe".into()));
    // Being told twice does not start the time again
    plan.set_quiet(true, now + second);
    assert_eq!(plan.next(), (now + QUIET_PERIOD, Due::Installation));
    assert!(!plan.may_install_itself(now + Duration::from_secs(29)));
    assert!(plan.may_install_itself(now + QUIET_PERIOD));

    plan.set_quiet(false, now);
    assert_eq!(plan.next().1, Due::Check);
    plan.set_quiet(true, now + second);
    assert_eq!(plan.next().0, now + second + QUIET_PERIOD);

    settings.is_automatic.store(false, Ordering::Relaxed);
    assert_eq!(plan.next().1, Due::Check);
    settings.is_automatic.store(true, Ordering::Relaxed);
    assert_eq!(plan.next().1, Due::Installation);
}

#[test]
fn a_server_that_refuses_a_download_is_left_alone_even_after_a_click() {
    let (mut plan, _, now) = plan(Memory::default());
    let wait = Duration::from_hours(8);
    let refused = Err(UpdateError::RateLimited { wait });
    download(&mut plan, now, refused);
    assert_eq!(plan.next(), (now + wait, Due::Check));

    let hour = Duration::from_hours(1);
    assert_matches!(
        plan.download(now + hour),
        Some(Step::Report(UpdateStatus::Failed {
            error: UpdateError::RateLimited { wait: left },
            ..
        })) if left == Duration::from_hours(7)
    );
    assert_matches!(plan.download(now + wait + hour), Some(Step::Download(..)));
}

#[test]
fn a_download_that_does_not_start_stays_on_offer() {
    let (mut plan, _, now) = plan(Memory::default());
    download(&mut plan, now, Ok("new.exe".into()));
    let download = plan.ready().cloned().unwrap();
    let error = UpdateError::DoesNotStart("crashed".to_string());
    plan.installation_failed(download, error, now);
    assert_eq!(plan.ready(), None);
    assert!(plan.is_offer_broken());
    assert_matches!(plan.preferences_changed(now), None);
    assert_matches!(plan.download(now), Some(Step::Download(..)));
}

/// The user knows of the version, so they hear of its new executable, although it needs a click.
#[test]
fn a_new_executable_of_a_broken_version_is_offered() {
    let (mut plan, _, now) = plan(Memory::default());
    download(&mut plan, now, Ok("new.exe".into()));
    let download = plan.ready().cloned().unwrap();
    let error = UpdateError::DoesNotStart("crashed".to_string());
    plan.installation_failed(download, error, now);
    assert_matches!(plan.consider(release(), false, now), None);

    let mut repaired = release();
    repaired.package.as_mut().unwrap().fingerprint = fingerprint(b"repaired");
    assert_matches!(
        plan.consider(repaired, false, now),
        Some(Step::Report(UpdateStatus::Available { version })) if version == NEW
    );
}
