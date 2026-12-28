use super::*;
use crate::gui::test_support::{
    SECOND, TestApp, elapse, icon, listed, notice, program, state, store_app,
};
use slint::LogicalPosition;
use slint::platform::{Key, WindowEvent};

#[test]
fn the_same_app_is_not_listed_twice() {
    let apps = [program("Notepad"), store_app("Photos")];
    let MonitoredApp::Win32(mut other_case) = program("Notepad") else {
        unreachable!()
    };
    other_case.exe_path = "NOTEPAD.EXE".into();

    assert!(is_listed(&apps, &MonitoredApp::Win32(other_case)));
    assert!(is_listed(&apps, &store_app("Photos")));
    assert!(!is_listed(&apps, &program("Photos")));
}

/// No state arrives when the window opens or the list changes.
#[test]
fn running_apps_stay_marked_until_they_are_disabled() {
    let mut test = TestApp::new(vec![program("a"), program("b")]);
    let both_run = AppState {
        active_apps: test
            .library
            .read(|config| config.monitored_apps.iter().map(Into::into).collect()),
        ..state(true)
    };
    test.receive(both_run.clone());

    test.window.hide().unwrap();
    test.window.invoke_open();
    test.settle();
    assert!(test.shows("a, running"));
    test.click("Switch HDR for a");
    assert!(!test.shows("a, running"));
    assert!(test.shows("b, running"));
    // Another entry may stand for the same program, so its state still lists it
    test.receive(both_run);
    assert!(!test.shows("a, running"));
}

#[test]
fn an_empty_list_offers_to_add_the_first_app() {
    let mut test = TestApp::new(vec![]);
    assert!(test.shows("Add your first app"));
    platform::choose_executables(vec![test.executable("game.exe")]);

    test.click("Add program");

    assert!(!test.shows("Add your first app"));
    assert_eq!(listed(&test).len(), 1);
    assert_eq!(notice(&test), format!("Added {}", listed(&test)[0]));
    assert_eq!(test.saved_config().monitored_apps.len(), 1);
}

#[test]
fn adding_programs_reports_duplicates_and_failures() {
    let mut test = TestApp::new(vec![]);
    let game = test.executable("game.exe");
    for paths in [vec![game.clone()], vec![game, "missing.exe".into()]] {
        platform::choose_executables(paths);
        test.click("Add program");
    }

    assert_eq!(listed(&test).len(), 1);
    assert!(notice(&test).contains("is already in your list\nCould not add missing.exe: "));
    // Errors stay until they are dismissed
    elapse(60 * SECOND);
    assert_ne!(notice(&test), "");
    test.click("Dismiss");
    assert_eq!(notice(&test), "");
}

#[test]
fn cancelling_the_file_dialog_changes_nothing() {
    let mut test = TestApp::new(vec![]);
    test.click("Add program");
    assert_eq!(listed(&test).len(), 0);
    assert_eq!(notice(&test), "");
}

#[test]
fn the_switch_of_a_row_reacts_within_its_whole_target() {
    let mut test = TestApp::new(vec![program("mpv")]);
    let label = "Switch HDR for mpv";
    let is_enabled = |test: &TestApp| test.library.read(|c| c.monitored_apps[0].is_enabled());

    for (x, y) in [
        (0.0, 0.0),
        (0.0, 15.0),
        (0.0, -15.0),
        (19.0, 0.0),
        (-19.0, 15.0),
    ] {
        let before = is_enabled(&test);
        assert_eq!(test.is_checked(label), before);
        test.click_beside(label, x, y);
        assert_eq!(is_enabled(&test), !before, "click at ({x}, {y})");
        assert_eq!(test.is_checked(label), !before);
        assert_eq!(test.saved_config().monitored_apps[0].is_enabled(), !before);
    }
}

#[test]
fn rows_keep_working_after_the_list_changed() {
    let mut test = TestApp::new(vec![program("a"), program("b"), program("c")]);
    test.click("Switch HDR for b");
    test.click("Remove a");
    test.click("Switch HDR for c");
    test.click("Switch HDR for b");

    let enabled = test.library.read(|config| {
        let apps = config.monitored_apps.iter();
        apps.map(|app| (app.display_name().to_string(), app.is_enabled()))
            .collect::<Vec<_>>()
    });
    assert_eq!(enabled, [("b".to_string(), true), ("c".to_string(), false)]);
}

#[test]
fn removed_apps_can_be_restored_for_a_few_seconds() {
    let apps = vec![program("a"), store_app("b"), program("c")];
    let mut test = TestApp::new(apps.clone());
    test.library.icons.add(&apps[1], Some(icon(7)));

    test.click("Remove a");
    assert_eq!(notice(&test), "Removed a");
    test.click("Remove b");
    assert_eq!(notice(&test), "Removed 2 apps");
    assert_eq!(listed(&test), ["c"]);

    test.click("Undo");
    assert_eq!(listed(&test), ["a", "b", "c"]);
    assert_eq!(notice(&test), "");
    let mut restored = test.library.read(|config| config.monitored_apps.clone());
    restored.sort_by_key(|app| app.display_name().to_string());
    assert_eq!(restored, apps);
    // The icon is back on the disk as well
    assert_eq!(test.saved_icon(&apps[1]), Some(icon(7)));
}

#[test]
fn changes_that_cannot_be_saved_are_reported() {
    let mut test = TestApp::new(vec![program("a")]);
    test.block_saving();
    let not_saved = "The change could not be saved";

    test.click("Switch HDR for a");
    assert!(notice(&test).starts_with(not_saved), "{}", notice(&test));

    test.click("Remove a");
    let message = notice(&test);
    assert!(message.starts_with("Removed a\n"), "{message}");
    assert!(message.contains(not_saved), "{message}");

    test.click("Undo");
    assert_eq!(listed(&test), ["a"]);
    assert!(notice(&test).starts_with(not_saved), "{}", notice(&test));

    let path = test.executable("b.exe");
    platform::choose_executables(vec![path]);
    test.click("Add program");
    let message = notice(&test);
    assert!(message.starts_with("Added b\n"), "{message}");
    assert!(message.contains(not_saved), "{message}");
}

#[test]
fn the_offer_to_undo_ends_but_not_under_the_pointer() {
    let mut test = TestApp::new(vec![program("a"), program("b")]);
    test.click("Remove a");
    let undo = test.control("Undo").absolute_position();
    let window = test.window.clone_strong();
    window.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(undo.x + 5.0, undo.y + 5.0),
    });
    test.settle();
    elapse(60 * SECOND);
    assert_eq!(notice(&test), "Removed a");

    window.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(5.0, 5.0),
    });
    test.settle();
    elapse(9 * SECOND);
    assert_eq!(notice(&test), "");
    assert!(test.find("Undo").is_none());

    // The next offer does not bring back the first app
    test.click("Remove b");
    test.click("Undo");
    assert_eq!(listed(&test), ["b"]);
}

#[test]
fn the_list_can_be_operated_with_the_keyboard() {
    let mut test = TestApp::new(vec![program("a"), program("b")]);
    // The displays, the button that removes the first app, and its switch
    for _ in 0..3 {
        test.press(Key::Tab);
    }
    test.press(Key::Space);
    assert!(!test.is_checked("Switch HDR for a"));
    // The row is still there, and so is the focus
    test.press(Key::Return);
    assert!(test.is_checked("Switch HDR for a"));

    // Removing a row moves the focus to "Undo"
    test.press(Key::Delete);
    assert_eq!(listed(&test), ["b"]);
    test.press(Key::Space);
    assert_eq!(listed(&test), ["a", "b"]);
}

#[test]
fn ctrl_z_restores_apps_that_the_mouse_removed() {
    let mut test = TestApp::new(vec![program("a"), program("b")]);
    test.click("Remove a");
    test.click("Remove b");
    test.press_keys(&[Key::Control.into(), "z".into()]);
    assert_eq!(listed(&test), ["a", "b"]);
}
