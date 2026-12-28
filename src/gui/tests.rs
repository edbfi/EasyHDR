//! What concerns the window as a whole, or several of its parts

use super::platform;
use super::test_support::{SECOND, TABS, TestApp, listed, open_picker, program, state};
use crate::{HdrStatus, MainWindow, StoreAppPicker};
use easyhdr::config::AppConfig;
use slint::platform::Key;
use slint::{ComponentHandle, Model, Timer, TimerMode};
use std::time::Duration;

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

        let send = test.sinks.state;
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
