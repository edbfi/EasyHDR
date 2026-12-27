//! What Slint does not offer for the native window

#![expect(unsafe_code, reason = "Windows FFI for the native window")]

use crate::MainWindow;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{Color, ComponentHandle};
use std::ffi::c_void;
use tracing::debug;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DwmSetWindowAttribute};
use windows::Win32::UI::Controls::{
    SetWindowThemeAttribute, WTA_NONCLIENT, WTA_OPTIONS, WTNCA_NODRAWCAPTION, WTNCA_NODRAWICON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ICON_BIG, ICON_SMALL, SendMessageW, SetForegroundWindow, WM_GETICON, WM_SETICON,
};

/// Make the native title bar part of the window: in its color, and without the name and the icon,
/// which the window shows right below.
///
/// Returns whether there is a native window already. Its title and icon stay, for the taskbar and
/// Alt+Tab. Windows 10 cannot change the color.
#[expect(
    clippy::cast_possible_truncation,
    reason = "The structures are a few bytes long"
)]
pub fn style_title_bar(window: &MainWindow, color: Color) -> bool {
    let Some(window) = native_window(window) else {
        return false;
    };

    let hidden = WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON;
    let options = WTA_OPTIONS {
        dwFlags: hidden,
        dwMask: hidden,
    };
    // SAFETY: the window exists, see `native_window`. The pointer and the size describe a live
    // `WTA_OPTIONS`, which this attribute takes.
    let without_name = unsafe {
        SetWindowThemeAttribute(
            window,
            WTA_NONCLIENT,
            (&raw const options).cast(),
            size_of::<WTA_OPTIONS>() as u32,
        )
    };

    let color = COLORREF(u32::from_le_bytes([
        color.red(),
        color.green(),
        color.blue(),
        0,
    ]));
    // SAFETY: as above, with the `COLORREF` that this attribute takes.
    let colored = unsafe {
        DwmSetWindowAttribute(
            window,
            DWMWA_CAPTION_COLOR,
            (&raw const color).cast(),
            size_of::<COLORREF>() as u32,
        )
    };

    keep_icon_out_of_title_bar(window);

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
    if let Some(window) = native_window(window) {
        // SAFETY: the window exists, see `native_window`.
        let is_in_front = unsafe { SetForegroundWindow(window) };
        if !is_in_front.as_bool() {
            debug!("Windows did not let the window come to the front");
        }
    }
}

/// The window that Slint created on this thread, which owns it, if it exists already
fn native_window(window: &MainWindow) -> Option<HWND> {
    let handle = window.window().window_handle();
    match handle.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut c_void)),
        _ => None,
    }
}

/// Windows 11 draws the small icon of a window in its title bar in spite of `WTNCA_NODRAWICON`.
/// Slint sets no other icon, so make it the big one, which the taskbar and Alt+Tab use.
fn keep_icon_out_of_title_bar(window: HWND) {
    let [small, big] = [ICON_SMALL, ICON_BIG].map(|kind| WPARAM(kind as usize));
    // SAFETY: the window belongs to this thread, and these messages only pass icon handles. The
    // handle stays valid, because Slint's window keeps the icon as long as it exists.
    unsafe {
        let icon = SendMessageW(window, WM_GETICON, Some(small), None);
        if icon.0 != 0 {
            SendMessageW(window, WM_SETICON, Some(big), Some(LPARAM(icon.0)));
            SendMessageW(window, WM_SETICON, Some(small), Some(LPARAM(0)));
        }
    }
}
