use super::*;
use crate::gui::test_support::{TABS, TestApp};
use slint::platform::Key;

#[test]
fn storing_values_keeps_everything_that_the_dialog_does_not_show() {
    let mut preferences = UserPreferences {
        last_update_check_time: 42,
        cached_latest_version: "1.2.3".to_string(),
        monitoring_interval_ms: 700,
        auto_open_release_page: true,
        ..UserPreferences::default()
    };
    let changed = PreferenceValues {
        auto_start: true,
        start_minimized_to_tray: true,
        minimize_to_tray_on_minimize: false,
        minimize_to_tray_on_close: true,
        show_tray_notifications: false,
        show_update_notifications: false,
        automatic_updates: false,
    };

    store(&changed, &mut preferences);

    assert_eq!(values(&preferences), changed);
    assert_eq!(preferences.last_update_check_time, 42);
    assert_eq!(preferences.cached_latest_version, "1.2.3");
    assert_eq!(preferences.monitoring_interval_ms, 700);
    assert!(preferences.auto_open_release_page);
}

#[test]
fn every_setting_applies_and_is_saved_at_once() {
    let mut test = TestApp::new(vec![]);
    test.click("Settings");
    for label in [
        "Start when I sign in to Windows",
        "Start hidden in the tray",
        "Minimize to the tray",
        "Keep running in the tray when I close the window",
        "Notifications",
        "Notify me when HDR switches on or off",
        "Notify me about updates",
        "Updates",
        "Install updates automatically",
    ] {
        test.click(label);
    }

    let saved = test.saved_config().preferences;
    assert!(saved.auto_start);
    assert!(saved.start_minimized_to_tray);
    assert!(!saved.minimize_to_tray_on_minimize);
    assert!(saved.minimize_to_tray_on_close);
    assert!(!saved.show_tray_notifications);
    assert!(!saved.show_update_notifications);
    assert!(!saved.automatic_updates);
    assert_eq!(platform::auto_start(), Some(true));
    assert_eq!(test.commands().last(), Some(&Command::PreferencesChanged));
}

#[test]
fn a_setting_that_windows_refuses_goes_back() {
    let mut test = TestApp::new(vec![]);
    let label = "Start when I sign in to Windows";
    test.click("Settings");
    platform::refuse_auto_start(Some("Access is denied"));
    test.click(label);

    assert!(!test.is_checked(label));
    assert!(!test.saved_config().preferences.auto_start);
    let error = test.global::<Preferences>().get_error();
    assert!(error.contains("Access is denied"), "{error}");
    assert!(test.shows(&error));

    platform::refuse_auto_start(None);
    test.click(label);
    assert!(test.is_checked(label));
    assert_eq!(test.global::<Preferences>().get_error(), "");
}

#[test]
fn starting_with_windows_is_taken_back_if_it_cannot_be_saved() {
    let mut test = TestApp::new(vec![]);
    let label = "Start when I sign in to Windows";
    test.click("Settings");
    test.block_saving();
    test.click(label);

    assert_eq!(platform::auto_start(), Some(false));
    assert!(!test.is_checked(label));
    let auto_start = test.library.read(|c| c.preferences.auto_start);
    assert!(!auto_start);
}

#[test]
fn an_error_shows_on_every_tab() {
    let mut test = TestApp::new(vec![]);
    test.click("Settings");
    platform::refuse_auto_start(Some("Access is denied"));
    test.click("Start when I sign in to Windows");
    platform::refuse_auto_start(None);
    let error = test.global::<Preferences>().get_error();
    assert_ne!(error, "");
    for tab in TABS {
        test.click(tab);
        assert!(test.shows(&error), "{tab}");
    }
}

#[test]
fn the_tabs_can_be_operated_with_the_keyboard() {
    let mut test = TestApp::new(vec![]);
    let setting = "Notify me when HDR switches on or off";
    test.click("Settings");
    assert!(test.is_selected("General"));

    test.press(Key::Tab);
    for (key, tab) in [
        (Key::LeftArrow, "General"),
        (Key::RightArrow, "Notifications"),
        (Key::RightArrow, "Updates"),
        (Key::RightArrow, "Updates"),
        (Key::Home, "General"),
        (Key::End, "Updates"),
        (Key::LeftArrow, "Notifications"),
    ] {
        test.press(key);
        let selected: Vec<_> = TABS.into_iter().filter(|t| test.is_selected(t)).collect();
        assert_eq!(selected, [tab]);
    }

    // The tabs are a single stop on the way to the page
    assert!(test.is_checked(setting));
    test.press(Key::Tab);
    test.press(Key::Space);
    assert!(!test.is_checked(setting));
    // The arrow keys belong to the tabs only while those have the focus
    test.press(Key::RightArrow);
    assert!(test.is_selected("Notifications"));
}

/// The control that has the focus goes away with its page.
#[test]
fn the_keyboard_keeps_working_after_a_click_on_a_tab() {
    let mut test = TestApp::new(vec![]);
    test.click("Settings");
    test.press(Key::Tab);
    test.press(Key::Tab);
    test.click("Notifications");
    test.press(Key::RightArrow);
    assert!(test.is_selected("Updates"));
    test.press(Key::Escape);
    assert!(test.find("Close").is_none());
}

#[test]
fn the_settings_open_on_the_first_tab() {
    let mut test = TestApp::new(vec![]);
    test.click("Settings");
    test.click("Updates");
    test.click("Close");
    test.click("Settings");
    assert!(test.is_selected("General"));
}
