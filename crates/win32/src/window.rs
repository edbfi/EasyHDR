//! What a GUI toolkit does not offer for its native window.

use crate::Result;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::c_void;
use std::marker::PhantomData;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DwmSetWindowAttribute};
use windows::Win32::UI::Controls::{
    SetWindowThemeAttribute, WTA_NONCLIENT, WTA_OPTIONS, WTNCA_NODRAWCAPTION, WTNCA_NODRAWICON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, ICON_BIG, ICON_SMALL, SM_CXSMICON, SendMessageW, SetForegroundWindow,
    WM_GETICON, WM_SETICON,
};

/// A window that exists at least as long as its owner is borrowed
pub struct Window<'a> {
    handle: HWND,
    owner: PhantomData<&'a ()>,
}

impl<'a> Window<'a> {
    /// The native window of `owner`, if it has one already
    pub fn of(owner: &'a impl HasWindowHandle) -> Option<Self> {
        // Only `unsafe` code can make one of these from a handle that is not valid
        match owner.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(window) => Some(Self {
                handle: HWND(window.hwnd.get() as *mut c_void),
                owner: PhantomData,
            }),
            _ => None,
        }
    }

    /// Show neither the title nor the icon in the title bar.
    ///
    /// Windows 11 draws the small icon all the same, see [`Window::make_small_icon_big`].
    #[expect(
        clippy::cast_possible_truncation,
        reason = "The structure is a few bytes long"
    )]
    pub fn hide_title_and_icon(&self) -> Result<()> {
        let hidden = WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON;
        let options = WTA_OPTIONS {
            dwFlags: hidden,
            dwMask: hidden,
        };
        // SAFETY: the window exists. The pointer and the size describe a live `WTA_OPTIONS`, which
        // this attribute takes.
        unsafe {
            SetWindowThemeAttribute(
                self.handle,
                WTA_NONCLIENT,
                (&raw const options).cast(),
                size_of::<WTA_OPTIONS>() as u32,
            )
        }
    }

    /// Change the color of the title bar. Windows 10 cannot do that.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "The structure is a few bytes long"
    )]
    pub fn set_title_bar_color(&self, [red, green, blue]: [u8; 3]) -> Result<()> {
        let color = COLORREF(u32::from_le_bytes([red, green, blue, 0]));
        // SAFETY: the window exists. The pointer and the size describe a live `COLORREF`, which this
        // attribute takes.
        unsafe {
            DwmSetWindowAttribute(
                self.handle,
                DWMWA_CAPTION_COLOR,
                (&raw const color).cast(),
                size_of::<COLORREF>() as u32,
            )
        }
    }

    /// Make the small icon, if there is one, the big one instead.
    pub fn make_small_icon_big(&self) {
        let [small, big] = [ICON_SMALL, ICON_BIG].map(|kind| WPARAM(kind as usize));
        // SAFETY: the window exists, and these messages only pass icon handles. Windows checks a
        // handle whenever it is used, so it does no harm if the icon is destroyed.
        unsafe {
            let icon = SendMessageW(self.handle, WM_GETICON, Some(small), None);
            if icon.0 != 0 {
                SendMessageW(self.handle, WM_SETICON, Some(big), Some(LPARAM(icon.0)));
                SendMessageW(self.handle, WM_SETICON, Some(small), Some(LPARAM(0)));
            }
        }
    }

    /// Put the window in front of all others, and return whether Windows allowed it.
    pub fn bring_to_front(&self) -> bool {
        // SAFETY: the window exists.
        unsafe { SetForegroundWindow(self.handle) }.as_bool()
    }
}

/// Width of the icons in the notification area, in pixels
pub fn small_icon_width() -> i32 {
    // SAFETY: the call takes no pointers and has no preconditions.
    unsafe { GetSystemMetrics(SM_CXSMICON) }
}
