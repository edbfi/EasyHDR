use super::*;
use crate::gui::test_support::{
    SECOND, TestApp, displays, elapse, icon, program, state, store_app,
};
use slint::platform::{WindowEvent, duration_until_next_timer_update};

#[test]
fn the_title_bar_has_the_color_of_the_window() {
    let test = TestApp::new(vec![]);
    let color = test.window.get_title_bar_color();
    assert_eq!(platform::title_bar(), Some(color));
}

#[test]
fn closing_hides_or_exits_as_configured() {
    let photos = store_app("Photos");
    let mut test = TestApp::new(vec![photos.clone()]);
    test.give_icon(&photos, &icon(3));
    let setting = "Keep running in the tray when I close the window";
    test.click("Settings");
    test.click(setting);
    test.click("Close");

    let window = test.window.clone_strong();
    window.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(!window.window().is_visible());
    assert!(!platform::has_exited());
    let has_icon = |test: &TestApp| test.library.icon(photos.id()).is_some();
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
fn nothing_wakes_the_gui_while_the_window_is_hidden() {
    let mut test = TestApp::new(vec![program("a")]);
    elapse(SECOND);
    assert!(duration_until_next_timer_update().is_some());

    test.click("Settings");
    test.click("Keep running in the tray when I close the window");
    test.click("Close");
    let window = test.window.clone_strong();
    window.window().dispatch_event(WindowEvent::CloseRequested);
    // Until the working set is trimmed
    elapse(10 * SECOND);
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

#[test]
fn the_working_set_is_trimmed_once_the_window_has_been_out_of_sight_for_a_while() {
    let mut test = TestApp::new(vec![]);
    let minimize = |test: &TestApp, minimized| {
        test.window.window().set_minimized(minimized);
        elapse(SECOND);
    };

    // To the tray, and back at once
    minimize(&test, true);
    assert!(!test.window.window().is_visible());
    test.window.invoke_open();
    elapse(10 * SECOND);
    assert_eq!(platform::working_set_trims(), 0);

    minimize(&test, true);
    elapse(10 * SECOND);
    assert_eq!(platform::working_set_trims(), 1);
    test.window.invoke_open();

    // To the taskbar
    test.click("Settings");
    test.click("Minimize to the tray");
    test.click("Close");
    minimize(&test, true);
    assert!(test.window.window().is_visible());
    minimize(&test, false);
    elapse(10 * SECOND);
    assert_eq!(platform::working_set_trims(), 1);
    minimize(&test, true);
    elapse(10 * SECOND);
    assert_eq!(platform::working_set_trims(), 2);
}
