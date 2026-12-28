//! What happens when the user operates the window

use super::notifications::{self, Button, Notification, Subject};
use super::platform;
use super::quiet::Quiet;
use super::test_support::{TestApp, display, elapse, icon, program, state, store_app};
use super::{state_sync, store_app_picker};
use crate::{Apps, Display, HdrStatus, MainWindow, Notice, Preferences, StoreAppPicker, Updates};
use easyhdr::config::{AppConfig, UserPreferences};
use easyhdr::controller::AppState;
use easyhdr::monitor::AppIdentifier;
use easyhdr::update::{Command, UpdateError, UpdateStatus, UpdaterHandle};
use semver::Version;
use slint::platform::duration_until_next_timer_update;
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, Timer, TimerMode};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

const SECOND: Duration = Duration::from_secs(1);
/// The tabs of the settings
const TABS: [&str; 3] = ["General", "Notifications", "Updates"];

fn listed(test: &TestApp) -> Vec<String> {
    let list = test.global::<Apps>().get_list();
    list.iter().map(|app| app.display_name.into()).collect()
}

fn displays(test: &TestApp) -> Vec<Display> {
    test.global::<HdrStatus>().get_displays().iter().collect()
}

/// Run the event loop until `done`, or for a few seconds at most
fn run_until(window: &MainWindow, done: impl Fn(&MainWindow) -> bool + 'static) {
    let window = window.as_weak();
    let poll = Timer::default();
    poll.start(TimerMode::Repeated, Duration::from_millis(5), move || {
        if done(&window.unwrap()) {
            slint::quit_event_loop().unwrap();
        }
    });
    let limit = Timer::default();
    limit.start(TimerMode::SingleShot, 10 * SECOND, || {
        slint::quit_event_loop().unwrap();
    });
    slint::run_event_loop_until_quit().unwrap();
}

fn notice(test: &TestApp) -> String {
    test.global::<Notice>().get_text().into()
}

/// Open the picker, with the search for apps finished
fn open_picker(test: &mut TestApp) {
    test.click("Add Store app");
    store_app_picker::show_found(
        &test.window,
        &test.library,
        platform::installed_store_apps(),
    );
    test.settle();
}

// Main window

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
fn the_title_bar_has_the_color_of_the_window() {
    let test = TestApp::new(vec![]);
    let color = test.window.get_title_bar_color();
    assert_eq!(platform::title_bar(), Some(color));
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

// Settings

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

#[test]
fn reloading_icons_shows_that_it_is_running() {
    let mut test = TestApp::new(vec![]);
    test.click("Settings");
    test.click("Reload icons");
    assert!(!test.is_enabled("Reload icons"));
    assert!(test.shows("Reading the icons of your apps…"));
}

// Dialogs

#[test]
fn dialogs_close_with_their_button_and_with_esc() {
    let mut test = TestApp::new(vec![program("a")]);
    for (open, close) in [("Settings", "Close"), ("Add Store app", "Cancel")] {
        for by_key in [false, true] {
            assert!(test.find(close).is_none());
            test.click(open);
            assert!(test.find(close).is_some(), "{open} opens");
            if by_key {
                test.press(Key::Escape);
            } else {
                test.click(close);
            }
            assert!(
                test.find(close).is_none(),
                "{open} closes, by key: {by_key}"
            );
        }
    }
}

#[test]
fn the_window_behind_a_dialog_is_out_of_reach() {
    let mut test = TestApp::new(vec![program("a")]);
    platform::choose_executables(vec![test.executable("game.exe")]);
    test.click("Settings");

    for label in [
        "Remove a",
        "Switch HDR for a",
        "Add program",
        "Add Store app",
    ] {
        test.click(label);
    }
    // Neither does Tab leave the dialog
    for _ in 0..40 {
        test.press(Key::Tab);
        test.press(Key::Delete);
    }

    assert_eq!(listed(&test), ["a"]);
    let is_enabled = |c: &AppConfig| c.monitored_apps[0].is_enabled();
    assert!(test.library.read(is_enabled));
    assert!(test.find("Cancel").is_none());
    assert!(test.find("Close").is_some());
}

#[test]
fn dialogs_fit_the_smallest_window() {
    platform::install_store_apps(vec![("Photos", None)]);
    let mut test = TestApp::new(vec![program("a")]);
    test.resize(460.0, 400.0);
    let is_inside = |test: &TestApp, label: &str| {
        let control = test.control(label);
        let (origin, size) = (control.absolute_position(), control.size());
        origin.x >= 0.0
            && origin.y >= 0.0
            && origin.x + size.width <= 460.0
            && origin.y + size.height <= 400.0
    };

    for label in ["Add program", "Settings", "Remove a"] {
        assert!(is_inside(&test, label), "{label}");
    }
    test.click("Settings");
    let close = test.control("Close").absolute_position();
    // Every control is within reach without scrolling
    for (tab, last) in [
        ("General", "Reload icons"),
        ("Notifications", "Notify me about updates"),
        ("Updates", "Install updates automatically"),
    ] {
        test.click(tab);
        if tab == "General" {
            test.click(last);
        }
        for label in TABS.into_iter().chain([last, "Close"]) {
            assert!(is_inside(&test, label), "{label} on {tab}");
        }
        let control = test.control(last);
        assert!(control.absolute_position().y + control.size().height <= close.y);
        assert_eq!(test.control("Close").absolute_position(), close, "{tab}");
    }
    test.press(Key::Escape);
    open_picker(&mut test);
    for label in ["Search", "Photos", "Select all", "Cancel", "Add"] {
        assert!(is_inside(&test, label), "{label}");
    }
}

#[test]
fn controls_have_a_name_and_are_large_enough() {
    platform::install_store_apps(vec![("Photos", None)]);
    let mut test = TestApp::new(vec![program("a")]);
    let mut checked = 0;
    let mut check = |test: &TestApp| {
        for control in test.controls() {
            let label = control.accessible_label().unwrap_or_default();
            assert_ne!(label, "", "{:?}", control.id());
            let size = control.size();
            assert!(
                size.width >= 32.0 && size.height >= 32.0,
                "{label}: {size:?}"
            );
            checked += 1;
        }
    };
    test.click("Settings");
    for tab in TABS {
        test.click(tab);
        check(&test);
    }
    test.press(Key::Escape);
    open_picker(&mut test);
    check(&test);
    test.press(Key::Escape);
    test.click("Remove a");
    check(&test);
    assert!(checked > 20);
}

// Store app picker

#[test]
fn the_picker_shows_that_it_is_loading() {
    let mut test = TestApp::new(vec![]);
    test.click("Add Store app");
    assert!(test.shows("Looking for installed apps…"));
    assert!(!test.is_enabled("Add"));
    assert!(!test.is_enabled("Select all"));
}

#[test]
fn background_threads_reach_the_window_through_its_event_loop() {
    // In its own thread, because the backend with an event loop cannot share one with the others
    let test = std::thread::spawn(|| {
        i_slint_backend_testing::init_integration_test_with_system_time();
        let test = TestApp::on_current_backend(vec![]);
        let picker = test.global::<StoreAppPicker>();

        picker.invoke_load();
        assert!(
            picker.get_loading(),
            "loading returns before the apps are read"
        );

        run_until(&test.window, |window| {
            !window.global::<StoreAppPicker>().get_loading()
        });
        // The worker thread has no fake apps, so it reports an error
        assert!(!picker.get_loading());
        assert_eq!(picker.get_error(), "Access is denied");

        let (send, states) = state_sync::channel(&test.window);
        let quiet = Rc::new(Quiet::new(UpdaterHandle::new(mpsc::channel().0)));
        let notifier = Rc::new(platform::Notifier::new(&test.window, "".into()));
        state_sync::connect(
            &test.window,
            &test.library,
            platform::TrayIcon,
            &notifier,
            &quiet,
            states,
        );
        let sending = std::thread::spawn(move || {
            for hdr_on in [false, false, true] {
                send(state(hdr_on));
            }
        });
        let is_on = |window: &MainWindow| {
            let first = window.global::<HdrStatus>().get_displays().row_data(0);
            first.is_some_and(|display| display.on)
        };
        assert!(!is_on(&test.window));
        run_until(&test.window, is_on);
        assert!(is_on(&test.window));
        sending.join().unwrap();
    });
    test.join().unwrap();
}

#[test]
fn store_apps_are_added_with_their_icon() {
    platform::install_store_apps(vec![("Photos", Some(icon(9))), ("Halo", None)]);
    let mut test = TestApp::new(vec![]);
    open_picker(&mut test);
    assert!(!test.is_enabled("Add"));

    test.click("Photos");
    assert!(test.is_checked("Photos"));
    test.click("Add 1 app");

    assert!(test.find("Cancel").is_none());
    assert_eq!(notice(&test), "Added Photos");
    let row = test.global::<Apps>().get_list().row_data(0).unwrap();
    assert_eq!(row.icon.size().width, 32);
    // The only place to load it from after a restart
    let saved = test.saved_config();
    assert_eq!(test.saved_icon(&saved.monitored_apps[0]), Some(icon(9)));
}

#[test]
fn listed_apps_are_not_offered_again() {
    platform::install_store_apps(vec![("Halo", None), ("Photos", None)]);
    let mut test = TestApp::new(vec![store_app("Photos")]);
    open_picker(&mut test);

    assert!(!test.is_enabled("Photos"));
    test.click("Photos");
    assert_eq!(test.global::<StoreAppPicker>().get_selected_count(), 0);

    test.click("Select all");
    test.click("Add 1 app");
    assert_eq!(listed(&test), ["Halo", "Photos"]);
}

#[test]
fn searching_narrows_the_list_and_keeps_the_selection() {
    platform::install_store_apps(vec![("Forza", None), ("Halo", None), ("Photos", None)]);
    let mut test = TestApp::new(vec![]);
    open_picker(&mut test);
    test.click("Halo");

    // The search field has the focus from the start
    test.type_text("studio pho");
    assert!(test.find("Halo").is_none());
    assert!(test.find("Photos").is_some());
    assert!(test.is_enabled("Add 1 app"));

    test.type_text("x");
    assert!(test.shows("No app matches “studio phox”"));
    test.press(Key::Backspace);

    test.click("Clear selection");
    assert!(!test.is_enabled("Add"));
    test.click("Select all");
    test.click("Add 1 app");
    assert_eq!(listed(&test), ["Photos"]);
}

#[test]
fn the_picker_can_be_operated_with_the_keyboard() {
    let names = ["Calculator", "Forza", "Halo", "Photos"];
    platform::install_store_apps(names.map(|name| (name, None)).to_vec());
    let mut test = TestApp::new(vec![store_app("Calculator")]);
    open_picker(&mut test);

    test.press(Key::Tab);
    test.press(Key::DownArrow);
    test.press(Key::Space);
    // The last one that is not in the list yet
    test.press(Key::End);
    test.press(Key::DownArrow);
    test.press(Key::Space);

    let checked = names.map(|name| test.is_checked(name));
    assert_eq!(checked, [false, false, true, true]);
}

#[test]
fn a_failed_search_for_apps_can_be_repeated() {
    let mut test = TestApp::new(vec![]);
    open_picker(&mut test);
    assert!(test.shows("The installed apps could not be read"));

    test.click("Try again");
    assert!(test.shows("Looking for installed apps…"));
    platform::install_store_apps(vec![]);
    store_app_picker::show_found(
        &test.window,
        &test.library,
        platform::installed_store_apps(),
    );
    test.settle();
    assert!(test.shows("No Store apps are installed"));
}

// Updates, tray and exit

fn version() -> Version {
    Version::new(9, 8, 7)
}

fn downloading(percent: u64) -> UpdateStatus {
    UpdateStatus::Downloading {
        version: version(),
        received: percent * 260_000,
        total: 26_000_000,
    }
}

fn ready() -> UpdateStatus {
    UpdateStatus::Ready { version: version() }
}

fn installing() -> UpdateStatus {
    UpdateStatus::Installing { version: version() }
}

fn failed(error: UpdateError) -> UpdateStatus {
    UpdateStatus::Failed {
        version: Some(version().to_string()),
        error,
    }
}

fn offline() -> UpdateError {
    UpdateError::Connection("offline".into())
}

fn prefer(test: &TestApp, change: impl FnOnce(&mut UserPreferences)) {
    test.library.update_preferences(change).unwrap();
}

/// Let closing the window keep the app in the tray, and close it
fn hide(test: &mut TestApp) {
    prefer(test, |preferences| {
        preferences.minimize_to_tray_on_close = true;
    });
    close(test);
    assert!(!is_open(test));
}

fn close(test: &mut TestApp) {
    let window = test.window.clone_strong();
    window.window().dispatch_event(WindowEvent::CloseRequested);
    test.settle();
}

fn exit_from_tray(test: &mut TestApp) {
    test.window.invoke_exit();
    test.settle();
}

fn is_open(test: &TestApp) -> bool {
    test.window.window().is_visible()
}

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
    test.update(failed(UpdateError::DoesNotStart(String::new())));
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

#[test]
fn a_click_on_a_notification_does_the_same_as_in_the_window() {
    let mut test = TestApp::new(vec![]);
    let click = |test: &mut TestApp, button| {
        notifications::clicked(&test.window, button);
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

#[test]
fn the_answer_to_an_update_check_is_gone_the_next_time() {
    let mut test = TestApp::new(vec![]);
    let no_connection = || UpdateStatus::Failed {
        version: None,
        error: offline(),
    };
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

#[test]
fn exiting_from_the_tray_saves_how_the_window_was_before() {
    let mut test = TestApp::new(vec![]);
    test.resize(700.0, 600.0);
    elapse(SECOND);
    test.click("Settings");
    test.click("Keep running in the tray when I close the window");
    test.click("Close");
    let window = test.window.clone_strong();
    window.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(!window.window().is_visible());
    // Windows gives hidden and minimized windows a size and position of its own
    test.resize(10.0, 10.0);
    elapse(SECOND);

    test.window.invoke_exit();

    assert!(platform::has_exited());
    let saved = test.saved_config().window_state;
    assert_eq!((saved.width, saved.height), (700, 600));
}

#[test]
fn closing_hides_or_exits_as_configured() {
    let photos = store_app("Photos");
    let mut test = TestApp::new(vec![photos.clone()]);
    test.library.icons.add(&photos, Some(icon(3)));
    let setting = "Keep running in the tray when I close the window";
    test.click("Settings");
    test.click(setting);
    test.click("Close");

    let window = test.window.clone_strong();
    window.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(!window.window().is_visible());
    assert!(!platform::has_exited());
    let has_icon = |test: &TestApp| test.library.icons.get(photos.id()).is_some();
    assert!(!has_icon(&test));

    window.invoke_open();
    assert!(window.window().is_visible());
    assert!(has_icon(&test));
    test.click("Settings");
    test.click(setting);
    test.click("Close");
    window.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(platform::has_exited());
}

#[test]
fn nothing_wakes_the_gui_while_the_window_is_hidden() {
    let mut test = TestApp::new(vec![program("a")]);
    elapse(SECOND);
    assert!(duration_until_next_timer_update().is_some());

    test.click("Settings");
    test.click("Keep running in the tray when I close the window");
    test.click("Close");
    let window = test.window.clone_strong();
    window.window().dispatch_event(WindowEvent::CloseRequested);
    elapse(SECOND);
    assert_eq!(duration_until_next_timer_update(), None);

    // States still arrive, and need no timer either
    test.receive(state(true));
    elapse(SECOND);
    assert!(displays(&test)[0].on);
    assert_eq!(platform::tray_status(), "HDR is on");
    assert_eq!(duration_until_next_timer_update(), None);

    window.invoke_open();
    assert!(duration_until_next_timer_update().is_some());
}
