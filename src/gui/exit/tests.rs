use super::*;
use crate::gui::test_support::{
    SECOND, TestApp, close, downloading, elapse, exit_from_tray, failed, hide, installing, is_open,
    offline, ready,
};
use easyhdr::update::UpdateStatus;
use slint::platform::Key;

#[test]
fn exiting_during_a_download_asks_first() {
    let mut test = TestApp::new(vec![]);
    test.update(downloading(64));
    for exit in [close, exit_from_tray] {
        // Staying is the default, also by keyboard
        for key in [Key::Escape, Key::Return] {
            exit(&mut test);
            assert!(test.shows("Exit during the update?"));
            assert!(test.shows(
                "Version 9.8.7 is 64% downloaded. If you exit now, the download continues next time."
            ));
            test.press(key);
            assert!(test.find("Exit anyway").is_none());
            assert!(is_open(&test));
        }
    }
    assert!(!platform::has_exited());

    close(&mut test);
    test.click("Exit anyway");
    assert!(platform::has_exited());
}

#[test]
fn the_question_opens_the_window_only_for_as_long_as_it_takes() {
    let mut test = TestApp::new(vec![]);
    test.update(downloading(64));
    hide(&mut test);
    test.window.invoke_exit();
    test.settle();
    assert!(is_open(&test));
    test.click("Keep downloading");
    assert!(!is_open(&test));

    // Closing the window to the tray is an answer too
    test.window.invoke_exit();
    test.settle();
    close(&mut test);
    assert!(!is_open(&test));
    test.window.invoke_open();
    test.settle();
    assert!(test.find("Exit anyway").is_none());
    assert!(!platform::has_exited());
    // The next time, it is asked again
    exit_from_tray(&mut test);
    assert!(test.find("Exit anyway").is_some());
}

#[test]
fn the_question_replaces_other_dialogs_and_follows_the_download() {
    let mut test = TestApp::new(vec![]);
    test.update(downloading(64));
    test.click("Settings");
    test.window.invoke_exit();
    test.settle();
    assert!(test.find("Close").is_none());

    test.update(ready());
    assert!(test.shows("Version 9.8.7 is downloaded now. You can also install it next time."));
    test.click("Keep running");
    test.window.invoke_exit();
    // With the download done, there is nothing to ask
    assert!(platform::has_exited());
}

#[test]
fn a_failed_download_changes_the_question() {
    let mut test = TestApp::new(vec![]);
    test.update(downloading(64));
    close(&mut test);
    test.update(failed(offline()));
    assert!(test.shows("The download has stopped. EasyHDR can try again next time."));
    test.click("Exit");
    assert!(platform::has_exited());
}

#[test]
fn exiting_during_the_installation_waits_for_it_and_does_not_restart() {
    for result in [
        UpdateStatus::Installed,
        failed(offline()),
        ready(),
        UpdateStatus::Checking,
    ] {
        let mut test = TestApp::new(vec![]);
        test.update(installing());
        close(&mut test);
        assert!(test.shows("Finishing the update"));
        assert!(test.find("Exit anyway").is_none());
        test.press(Key::Escape);
        assert!(test.shows("Finishing the update"));
        assert!(!platform::has_exited());

        test.update(result);
        assert!(platform::has_exited());
        assert!(!platform::has_quit_event_loop());
        platform::reset();
    }
}

#[test]
fn an_installation_that_begins_under_the_question_ends_with_an_exit() {
    let mut test = TestApp::new(vec![]);
    test.update(downloading(99));
    close(&mut test);
    test.update(installing());
    assert!(test.shows("Finishing the update"));
    test.update(UpdateStatus::Installed);
    assert!(platform::has_exited());
    assert!(!platform::has_quit_event_loop());
}

#[test]
fn a_restart_that_has_begun_is_not_interrupted() {
    let mut test = TestApp::new(vec![]);
    test.update(installing());
    test.update(UpdateStatus::Installed);
    assert!(platform::has_quit_event_loop());
    exit_from_tray(&mut test);
    assert!(!test.shows("Finishing the update"));
    assert!(!platform::has_exited());
}

#[test]
fn a_hidden_window_only_opens_if_the_installation_takes_long() {
    let mut test = TestApp::new(vec![]);
    hide(&mut test);
    test.update(installing());
    test.window.invoke_exit();
    test.settle();
    assert!(!is_open(&test));
    elapse(SECOND);
    assert!(is_open(&test));
    assert!(test.shows("Finishing the update"));
}
