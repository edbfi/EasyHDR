use super::*;
use crate::HdrStatus;
use crate::gui::platform;
use crate::gui::test_support::{TestApp, display, displays, program, state};
use easyhdr::monitor::AppIdentifier;
use slint::Model;
use std::collections::HashSet;

const NONE: [&str; 0] = [];

/// With notifications about updates
fn titles(previous: Option<&AppState>, state: &AppState, hdr_changes: bool) -> Vec<&'static str> {
    let wanted = Wanted::by(&UserPreferences {
        show_tray_notifications: hdr_changes,
        ..UserPreferences::default()
    });
    notifications(previous, state, "mpv", wanted)
        .map(|notification| notification.title)
        .collect()
}

#[test]
fn hdr_changes_are_announced_if_the_user_wants_them() {
    let [on, off] = [true, false].map(state);
    assert_eq!(titles(Some(&off), &on, true), ["HDR on"]);
    assert_eq!(titles(Some(&on), &off, true), ["HDR off"]);
    assert_eq!(titles(Some(&off), &on, false), NONE);
}

#[test]
fn initial_and_unchanged_states_are_not_announced() {
    assert_eq!(titles(None, &state(true), true), NONE);
    assert_eq!(titles(Some(&state(true)), &state(true), true), NONE);
}

#[test]
fn display_notices_only_need_one_kind_of_notification_to_be_on() {
    let available = state(false);
    let missing = AppState {
        hdr_available: false,
        ..state(false)
    };
    for (previous, state, expected) in [
        (None, &missing, &["No HDR display"][..]),
        (Some(&missing), &available, &["HDR display connected"]),
        // Announced already, or nothing to announce
        (None, &available, &[]),
        (Some(&missing), &missing, &[]),
        (Some(&available), &available, &[]),
        (Some(&available), &missing, &[]),
    ] {
        assert_eq!(titles(previous, state, false), expected);

        let nothing = Wanted::by(&UserPreferences {
            show_tray_notifications: false,
            show_update_notifications: false,
            ..UserPreferences::default()
        });
        assert_eq!(notifications(previous, state, "", nothing).count(), 0);
    }
}

#[test]
fn the_window_says_whether_hdr_is_on_and_why() {
    let mut test = TestApp::new(vec![program("Enshrouded"), program("mpv")]);
    let off = "HDR is off. It switches on when one of your apps starts. OLED 34: HDR off. Office 24: SDR.";
    assert!(test.shows(off));
    assert!(!displays(&test)[0].on);

    let enshrouded = test.library.read(|c| (&c.monitored_apps[0]).into());
    test.receive(AppState {
        active_apps: [enshrouded].into(),
        ..state(true)
    });
    assert!(test.shows(
        "HDR is on for Enshrouded. It switches off when you close it. OLED 34: HDR on. Office 24: SDR."
    ));
    assert!(displays(&test)[0].on);
    assert_eq!(test.global::<HdrStatus>().get_reason(), "for Enshrouded");
    assert!(test.shows("Enshrouded, running"));
    assert!(test.shows("mpv"));
    assert_eq!(platform::tray_status(), "HDR is on for Enshrouded");
    assert_eq!(
        platform::notifications(),
        [Notification::hdr(true, "Enshrouded")]
    );

    test.receive(state(false));
    assert!(!test.shows("Enshrouded, running"));
    assert!(test.shows(off));
    assert_eq!(test.global::<HdrStatus>().get_reason(), "");
    assert_eq!(platform::tray_status(), "HDR is off");
}

/// New rows would show the other state at once instead of fading to it.
#[test]
fn a_display_that_changes_keeps_its_row() {
    let mut test = TestApp::new(vec![]);
    let rows = test.global::<HdrStatus>().get_displays();
    test.receive(state(true));
    assert!(rows.row_data(0).unwrap().on);
    assert_eq!(rows, test.global::<HdrStatus>().get_displays());
}

#[test]
fn a_missing_hdr_display_shows_until_one_is_connected() {
    let mut test = TestApp::new(vec![program("mpv")]);
    test.receive(AppState {
        hdr_available: false,
        displays: vec![display("Office 24", None)],
        ..state(false)
    });
    assert_eq!(displays(&test).len(), 1);
    assert!(!test.global::<HdrStatus>().get_available());
    assert_eq!(platform::tray_status(), "No HDR display connected");

    test.receive(state(false));
    assert!(test.global::<HdrStatus>().get_available());
    assert_eq!(platform::tray_status(), "HDR is off");
}

#[test]
fn hdr_notifications_name_the_apps_and_are_gone_after_the_exit() {
    let mut test = TestApp::new(vec![program("a"), program("b")]);
    let running = ["a", "b"].map(|name| AppIdentifier::Win32(name.to_string()));
    test.receive(AppState {
        active_apps: HashSet::from(running),
        ..state(true)
    });
    test.receive(state(false));
    let expected = [
        Notification::hdr(true, "a and b"),
        Notification::hdr(false, ""),
    ];
    assert_eq!(platform::notifications(), expected);

    assert!(!platform::has_cleared_notifications());
    test.window.invoke_exit();
    assert!(platform::has_cleared_notifications());
}
