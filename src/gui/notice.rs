//! The message bar of the main window

use super::with_window;
use crate::{MainWindow, Notice};
use slint::ComponentHandle;

pub(super) fn connect(window: &MainWindow) {
    window
        .global::<Notice>()
        .on_dismiss(with_window(window, dismiss));
}

pub(super) fn show(window: &MainWindow, text: &str) {
    set(window, text, false, false);
}

/// Show a message that stays until the user dismisses it
pub(super) fn show_error(window: &MainWindow, text: &str) {
    set(window, text, true, false);
}

/// Show a message with an "Undo" button
pub(super) fn offer_undo(window: &MainWindow, text: &str, is_error: bool) {
    set(window, text, is_error, true);
}

pub(super) fn dismiss(window: &MainWindow) {
    set(window, "", false, false);
}

fn set(window: &MainWindow, text: &str, is_error: bool, can_undo: bool) {
    let notice = window.global::<Notice>();
    notice.set_is_error(is_error);
    notice.set_can_undo(can_undo);
    notice.set_text(text.into());
    // Restarts the time that the message stays
    notice.set_serial(notice.get_serial().wrapping_add(1));
}
