use super::*;
use crate::gui::notifications::Subject;
use crate::gui::test_support::{
    TestApp, downloading, failed, hide, installing, offline, prefer, program, ready, state, version,
};
use easyhdr::controller::AppState;
use easyhdr::monitor::AppIdentifier;
use easyhdr::update::UpdateError;
use slint::platform::Key;
use std::collections::HashSet;

#[test]
fn the_brand_bar_leads_through_an_update() {
    let mut test = TestApp::new(vec![]);
    let texts = ["Download update", "Restart to update", "Retry update"];
    let offered = |test: &TestApp| -> Vec<_> {
        texts
            .into_iter()
            .filter(|text| test.find(text).is_some())
            .collect()
    };
    assert_eq!(offered(&test), [""; 0]);

    test.update(UpdateStatus::Available { version: version() });
    assert_eq!(offered(&test), ["Download update"]);
    test.click("Download update");
    test.update(downloading(64));
    assert!(test.shows("Downloading version 9.8.7"));
    assert_eq!(test.global::<Updates>().get_percent(), 64);
    assert_eq!(offered(&test), [""; 0]);

    test.update(failed(offline()));
    assert_eq!(offered(&test), ["Retry update"]);
    // The moon stays where the download stopped
    assert_eq!(test.global::<Updates>().get_percent(), 64);
    test.click("Retry update");
    test.update(ready());
    assert_eq!(offered(&test), ["Restart to update"]);
    test.click("Restart to update");
    // Even if the updater is busy
    let state = test.global::<Updates>().get_state();
    assert_eq!(state, crate::UpdateState::Installing);
    assert_eq!(
        test.commands(),
        [Command::Download, Command::Download, Command::Install]
    );
    test.update(installing());
    assert_eq!(offered(&test), [""; 0]);
    test.update(UpdateStatus::Installed);
    assert!(platform::has_quit_event_loop());
    assert!(!platform::has_exited());
}

#[test]
fn the_settings_lead_through_an_update() {
    let mut test = TestApp::new(vec![]);
    test.click("Settings");
    test.click("Updates");
    test.click("Check for updates");
    assert_eq!(test.commands(), [Command::Check]);
    test.update(UpdateStatus::Checking);
    assert!(test.shows("Checking for updates…"));
    assert!(!test.is_enabled("Check for updates"));
    test.update(UpdateStatus::Announced { version: version() });
    assert!(test.shows("Version 9.8.7 is out. Its download is not there yet."));

    test.update(UpdateStatus::Available { version: version() });
    assert!(test.shows("Version 9.8.7 is available"));
    test.click("Download");
    test.update(downloading(64));
    assert!(test.shows("Downloading version 9.8.7, 17 of 26 MB"));
    test.update(ready());
    assert!(test.shows("Version 9.8.7 is ready"));
    assert!(!test.shows("Downloading version 9.8.7, 26 of 26 MB"));
    test.update(failed(UpdateError::Corrupt(String::new())));
    test.click("Try again");
    assert_eq!(test.commands(), [Command::Download, Command::Download]);
}

#[test]
fn an_update_that_waits_for_the_user_shows_on_the_other_tabs() {
    let mut test = TestApp::new(vec![]);
    test.click("Settings");
    let note = |test: &TestApp| -> String {
        let description = test.control("Updates").accessible_description();
        description.unwrap_or_default().into()
    };
    let stopped = "The download stopped. Is this PC online?";
    for (status, expected) in [
        (UpdateStatus::Checking, ""),
        (downloading(64), ""),
        (ready(), "Version 9.8.7 is ready"),
        (installing(), ""),
        (failed(offline()), stopped),
        (UpdateStatus::UpToDate, ""),
        (
            UpdateStatus::Available { version: version() },
            "Version 9.8.7 is available",
        ),
    ] {
        test.update(status);
        assert_eq!(note(&test), expected);
        for text in [
            "Version 9.8.7 is ready",
            stopped,
            "Version 9.8.7 is available",
        ] {
            // The dot, which says it too
            assert_eq!(test.shows(text), text == expected, "{text}");
        }
    }
}

#[test]
fn an_update_that_cannot_be_installed_leads_to_the_download_page() {
    let mut test = TestApp::new(vec![]);
    let denied = || std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    for error in [
        UpdateError::NotWritable(denied()),
        UpdateError::Replace(denied()),
    ] {
        test.update(failed(error));
        test.click("Open download page");
    }
    assert_eq!(platform::opened_urls().len(), 2);
    assert_eq!(test.commands(), []);
}

#[test]
fn after_an_update_the_release_notes_are_offered_once() {
    let mut test = TestApp::new(vec![]);
    test.update(UpdateStatus::Updated);
    // The window shows it
    assert_eq!(platform::notifications(), []);
    let label = concat!("Updated to ", env!("CARGO_PKG_VERSION"));
    test.click(label);
    let page = concat!("/releases/tag/", env!("CARGO_PKG_VERSION"));
    assert!(platform::opened_urls()[0].ends_with(page));
    assert!(test.find(label).is_none());
}

#[test]
fn the_answer_to_an_update_check_is_gone_the_next_time() {
    let mut test = TestApp::new(vec![]);
    let no_connection = || UpdateStatus::CheckFailed { error: offline() };
    for (answer, text) in [
        (UpdateStatus::UpToDate, "This is the latest version"),
        (
            no_connection(),
            "GitHub could not be reached. Is this PC online?",
        ),
    ] {
        test.click("Settings");
        test.click("Updates");
        test.update(answer);
        assert!(test.shows(text));
        test.press(Key::Escape);
        test.click("Settings");
        test.click("Updates");
        assert!(!test.shows(text));
        test.press(Key::Escape);
    }

    // A failed update is still to be dealt with
    test.update(failed(offline()));
    test.click("Settings");
    test.click("Updates");
    assert!(test.find("Try again").is_some());
    assert!(test.shows("The download stopped. Is this PC online?"));
}

/// Titles of the notifications up to now
fn announced() -> Vec<&'static str> {
    let shown = platform::notifications();
    shown
        .iter()
        .map(|notification| notification.title)
        .collect()
}

#[test]
fn notifications_only_tell_what_the_window_does_not() {
    let mut test = TestApp::new(vec![]);
    let available = || UpdateStatus::Available { version: version() };
    test.update(UpdateStatus::Checking);
    test.update(available());
    assert_eq!(announced(), [""; 0]);

    // Found without being asked, but only news once
    test.update(available());
    test.update(available());
    assert_eq!(announced(), ["Update available"]);

    hide(&mut test);
    test.update(downloading(10));
    test.update(failed(offline()));
    // Installs itself in a moment
    test.update(ready());
    assert_eq!(announced().len(), 1);
    test.update(UpdateStatus::Updated);
    test.update(UpdateStatus::RolledBack {
        failed: version().to_string(),
    });
    assert_eq!(announced()[1..], ["Update installed", "Update failed"]);

    prefer(&test, |preferences| {
        preferences.show_update_notifications = false;
    });
    test.update(UpdateStatus::Updated);
    assert_eq!(announced().len(), 3);
}

#[test]
fn an_update_that_waits_is_announced_while_the_window_is_hidden() {
    let mut test = TestApp::new(vec![program("game")]);
    test.update(ready());
    assert_eq!(announced(), [""; 0]);

    hide(&mut test);
    // Waits for the app to be closed
    let game = AppIdentifier::Win32("game".to_string());
    test.receive(AppState {
        active_apps: HashSet::from([game]),
        ..state(false)
    });
    test.update(ready());
    test.update(ready());
    assert_eq!(announced(), ["Update ready"]);

    // Waits for a click
    test.receive(state(false));
    prefer(&test, |preferences| preferences.automatic_updates = false);
    test.update(UpdateStatus::Available { version: version() });
    test.update(ready());
    assert_eq!(announced()[1..], ["Update available", "Update ready"]);
}

#[test]
fn a_notification_comes_back_when_it_is_true_again() {
    let mut test = TestApp::new(vec![]);
    hide(&mut test);
    prefer(&test, |preferences| preferences.automatic_updates = false);
    // Whatever goes wrong with an installation, but not with a download in the background
    let problem = || failed(UpdateError::Corrupt(String::new()));
    for _ in 0..2 {
        test.update(downloading(10));
        test.update(problem());
        test.update(ready());
        test.update(installing());
        test.update(problem());
        assert_eq!(platform::standing_notifications(), [Subject::Update]);
    }
    let once = ["Update ready", "Update failed"];
    assert_eq!(announced(), [once, once].concat());

    // Nobody has asked for the next attempts, which fail in the same way
    prefer(&test, |preferences| preferences.automatic_updates = true);
    for _ in 0..3 {
        test.update(ready());
        test.update(installing());
        test.update(problem());
    }
    assert_eq!(announced().len(), 4);
}

/// The new version did not start before the installation, or only after it.
#[test]
fn a_version_that_does_not_start_looks_the_same_whenever_that_turns_out() {
    let shown = |status| {
        let mut test = TestApp::new(vec![]);
        hide(&mut test);
        platform::reset();
        test.update(status);
        let updates = test.global::<Updates>();
        (
            updates.get_state(),
            updates.get_latest_version(),
            updates.get_problem(),
            updates.get_needs_download_page(),
            platform::notifications(),
        )
    };
    let before = shown(failed(UpdateError::DoesNotStart(String::new())));
    let after = shown(UpdateStatus::RolledBack {
        failed: version().to_string(),
    });
    assert_eq!(before.4[0].text, before.2.as_str());
    assert_eq!(before, after);
}
