//! What happens when the user operates the window

use super::platform;
use super::test_support::{
    TestApp, display, elapse, icon, program, state, store_app, store_app_with_icon,
};
use super::{icons, read_config, state_sync, store_app_picker};
use crate::{
    Apps, Display, HdrStatus, MainWindow, Notice, Preferences, StoreAppPicker, UpdateState, Updates,
};
use easyhdr::config::MonitoredApp;
use easyhdr::controller::AppState;
use slint::platform::duration_until_next_timer_update;
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, Timer, TimerMode};
use std::sync::mpsc;
use std::time::Duration;

const SECOND: Duration = Duration::from_secs(1);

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
        &test.controller,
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

    let enshrouded = *test.controller.lock().config.read().monitored_apps[0].id();
    test.receive(AppState {
        active_apps: vec![enshrouded],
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
    assert_eq!(platform::toasts(), ["HDR is on for Enshrouded"]);

    test.receive(state(false));
    assert!(!test.shows("Enshrouded, running"));
    assert!(test.shows(off));
    assert_eq!(test.global::<HdrStatus>().get_reason(), "");
    assert_eq!(platform::tray_status(), "HDR is off");
}

#[test]
fn an_app_that_runs_without_hdr_is_explained() {
    let mut test = TestApp::new(vec![program("Enshrouded")]);
    let enshrouded = *test.controller.lock().config.read().monitored_apps[0].id();
    test.receive(AppState {
        active_apps: vec![enshrouded],
        ..state(false)
    });
    assert!(!displays(&test)[0].on);
    let summary = test.global::<HdrStatus>().get_summary();
    assert!(summary.contains("Enshrouded is running, but HDR is switched off in Windows."));
}

#[test]
fn hdr_displays_can_differ() {
    let mut test = TestApp::new(vec![]);
    let names = ["A", "B", "C", "D", "E"];
    test.receive(AppState {
        displays: vec![
            display(names[0], None),
            display(names[1], Some(true)),
            display(names[2], Some(false)),
            display(names[3], None),
            display(names[4], None),
        ],
        ..state(true)
    });

    let shown: Vec<_> = displays(&test)
        .into_iter()
        .map(|display| (display.name.to_string(), display.hdr, display.on))
        .collect();
    let expected = [("B", true, true), ("C", true, false), ("A", false, false)];
    assert_eq!(
        shown,
        expected.map(|(name, hdr, on)| (name.to_string(), hdr, on))
    );
    assert_eq!(test.global::<HdrStatus>().get_more(), 2);
    // Those without a place in the header are not lost
    let summary = test.global::<HdrStatus>().get_summary();
    assert!(summary.ends_with("A: SDR. B: HDR on. C: HDR off. D: SDR. E: SDR."));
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
    let is_enabled =
        |test: &TestApp| read_config(&test.controller, |c| c.monitored_apps[0].is_enabled());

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

    let enabled = read_config(&test.controller, |config| {
        let apps = config.monitored_apps.iter();
        apps.map(|app| (app.display_name().to_string(), app.is_enabled()))
            .collect::<Vec<_>>()
    });
    assert_eq!(enabled, [("b".to_string(), true), ("c".to_string(), false)]);
}

#[test]
fn removed_apps_can_be_restored_for_a_few_seconds() {
    let apps = vec![program("a"), store_app_with_icon("b", 7), program("c")];
    let mut test = TestApp::new(apps.clone());

    test.click("Remove a");
    assert_eq!(notice(&test), "Removed a");
    test.click("Remove b");
    assert_eq!(notice(&test), "Removed 2 apps");
    assert_eq!(listed(&test), ["c"]);

    test.click("Undo");
    assert_eq!(listed(&test), ["a", "b", "c"]);
    assert_eq!(notice(&test), "");
    let mut restored = read_config(&test.controller, |config| config.monitored_apps.clone());
    restored.sort_by_key(|app| app.display_name().to_string());
    assert_eq!(restored, apps);
    // The icon is back on the disk as well
    let saved = test.saved_config();
    let icon_of_b = saved
        .monitored_apps
        .iter()
        .find(|app| app.display_name() == "b");
    assert_eq!(icon_of_b.unwrap().icon_data(), Some(icon(7).as_slice()));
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
        "Notify me when HDR switches on or off",
        "Open the download page as well",
        "Notify me when an update is available",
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
    assert!(saved.auto_open_release_page);
    assert_eq!(platform::auto_start(), Some(true));
    // Without notifications, there is nothing to open a page for
    assert!(!test.is_enabled("Open the download page as well"));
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
fn reloading_icons_shows_that_it_is_running() {
    let mut test = TestApp::new(vec![]);
    test.click("Settings");
    test.scroll_down();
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
    assert!(read_config(&test.controller, |c| c.monitored_apps[0].is_enabled()));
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
    assert!(is_inside(&test, "Close"));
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
    test.click("Settings");
    let mut controls = test.controls();
    test.press(Key::Escape);
    open_picker(&mut test);
    controls.extend(test.controls());
    test.press(Key::Escape);
    test.click("Remove a");
    controls.extend(test.controls());

    let mut checked = 0;
    for control in controls.iter().filter(|control| control.is_valid()) {
        let label = control.accessible_label().unwrap_or_default();
        assert_ne!(label, "", "{:?}", control.id());
        let size = control.size();
        assert!(
            size.width >= 32.0 && size.height >= 32.0,
            "{label}: {size:?}"
        );
        checked += 1;
    }
    assert!(checked > 5);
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

        // The controller sends more states than fit into the channel, while it holds the lock that
        // the window needs to apply them
        let (sender, receiver) = mpsc::sync_channel(1);
        let states = state_sync::announce(&test.window, receiver);
        state_sync::connect(&test.window, &test.controller, platform::TrayIcon, states);
        let controller = test.controller.clone();
        let sending = std::thread::spawn(move || {
            let _lock = controller.lock();
            for hdr_on in [false, false, false, false, true] {
                sender.send(state(hdr_on)).unwrap();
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
    assert_eq!(
        saved.monitored_apps[0].icon_data(),
        Some(icon(9).as_slice())
    );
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
        &test.controller,
        platform::installed_store_apps(),
    );
    test.settle();
    assert!(test.shows("No Store apps are installed"));
}

// Updates, tray and exit

#[test]
fn checking_for_updates_shows_progress_and_the_result() {
    let mut test = TestApp::new(vec![]);
    let hint = |test: &TestApp| {
        test.control("Settings")
            .accessible_description()
            .unwrap_or_default()
    };
    assert_eq!(hint(&test), "");
    test.click("Settings");
    test.click("Check for updates");
    assert!(test.shows("Checking for updates…"));
    assert!(!test.is_enabled("Check for updates"));

    let updates = test.global::<Updates>();
    updates.set_latest_version("9.9.9".into());
    updates.set_state(UpdateState::Available);
    elapse(SECOND);
    assert!(test.shows("Version 9.9.9 is available"));
    test.click("Open download page");
    assert_eq!(platform::opened_urls().len(), 1);

    test.press(Key::Escape);
    assert_eq!(hint(&test), "Version 9.9.9 is available");
}

#[test]
fn the_answer_to_an_update_check_is_gone_the_next_time() {
    let mut test = TestApp::new(vec![]);
    for (answer, text) in [
        (UpdateState::UpToDate, "This is the latest version"),
        (UpdateState::Failed, "The check failed. Is this PC online?"),
    ] {
        test.click("Settings");
        test.global::<Updates>().set_state(answer);
        test.settle();
        assert!(test.shows(text));
        test.press(Key::Escape);
        test.click("Settings");
        assert!(!test.shows(text));
        test.press(Key::Escape);
    }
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
    let photos = store_app_with_icon("Photos", 3);
    let mut test = TestApp::new(vec![photos.clone()]);
    icons::save(&photos);
    let setting = "Keep running in the tray when I close the window";
    test.click("Settings");
    test.click(setting);
    test.click("Close");

    let window = test.window.clone_strong();
    window.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(!window.window().is_visible());
    assert!(!platform::has_exited());
    let has_icon = |test: &TestApp| {
        read_config(&test.controller, |config| {
            let icon = config
                .monitored_apps
                .first()
                .and_then(MonitoredApp::icon_data);
            icon.is_some()
        })
    };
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
