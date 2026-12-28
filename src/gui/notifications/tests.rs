use super::*;
use crate::gui::platform;
use crate::gui::test_support::{
    TestApp, downloading, hide, installing, is_open, prefer, ready, version,
};
use easyhdr::update::{Command, UpdateStatus};

#[test]
fn a_click_on_a_notification_does_the_same_as_in_the_window() {
    let mut test = TestApp::new(vec![]);
    let click = |test: &mut TestApp, button| {
        clicked(&test.window, button);
        test.settle();
    };
    // So that every step is announced
    prefer(&test, |preferences| preferences.automatic_updates = false);
    hide(&mut test);
    test.update(UpdateStatus::Available { version: version() });
    assert_eq!(platform::standing_notifications(), [Subject::Update]);
    click(&mut test, Some(Button::Download));
    // The window shows the rest
    assert!(is_open(&test));
    hide(&mut test);
    test.update(downloading(10));
    assert_eq!(platform::standing_notifications(), []);
    test.update(ready());
    assert_eq!(platform::standing_notifications(), [Subject::Update]);
    click(&mut test, Some(Button::Restart));
    test.update(installing());
    assert_eq!(platform::standing_notifications(), []);
    assert_eq!(test.commands(), [Command::Download, Command::Install]);
    click(&mut test, Some(Button::OpenDownloadPage));
    assert_eq!(platform::opened_urls().len(), 1);
    assert!(!is_open(&test));

    // Things have changed since the notification
    click(&mut test, Some(Button::Restart));
    assert_eq!(test.commands(), []);
    assert!(is_open(&test));
    hide(&mut test);
    click(&mut test, None);
    assert!(is_open(&test));
}
