//! What Slint does not offer for the native window

use crate::MainWindow;
use slint::{Color, ComponentHandle};
use tracing::debug;
use win32::Window;

/// Make the native title bar part of the window: in its color, and without the name and the icon,
/// which the window shows right below.
///
/// Returns whether there is a native window already. Its title and icon stay, for the taskbar and
/// Alt+Tab. Windows 10 cannot change the color.
pub fn style_title_bar(window: &MainWindow, color: Color) -> bool {
    let handle = window.window().window_handle();
    let Some(window) = Window::of(&handle) else {
        return false;
    };

    let without_name = window.hide_title_and_icon();
    let colored = window.set_title_bar_color([color.red(), color.green(), color.blue()]);
    // Windows 11 draws the small icon in spite of that. Slint sets no other icon, so make it the
    // big one, which the taskbar and Alt+Tab use.
    window.make_small_icon_big();

    for result in [without_name, colored] {
        if let Err(e) = result {
            debug!("The title bar keeps some of its default look: {e}");
        }
    }
    true
}

/// Put the window in front of all others. Windows only allows that right after the user clicked
/// something of `EasyHDR`, such as the tray icon.
pub fn bring_to_front(window: &MainWindow) {
    let handle = window.window().window_handle();
    if let Some(window) = Window::of(&handle)
        && !window.bring_to_front()
    {
        debug!("Windows did not let the window come to the front");
    }
}
