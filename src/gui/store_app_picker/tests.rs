use super::*;
use crate::Apps;
use crate::gui::test_support::{TestApp, icon, listed, notice, open_picker, store_app};
use slint::platform::Key;

#[test]
fn the_picker_shows_that_it_is_loading() {
    let mut test = TestApp::new(vec![]);
    test.click("Add Store app");
    assert!(test.shows("Looking for installed apps…"));
    assert!(!test.is_enabled("Add"));
    assert!(!test.is_enabled("Select all"));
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
    show_found(
        &test.window,
        &test.library,
        platform::installed_store_apps(),
    );
    test.settle();
    assert!(test.shows("No Store apps are installed"));
}
