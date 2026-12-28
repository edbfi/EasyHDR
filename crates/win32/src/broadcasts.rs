//! A hidden window that receives what Windows announces to all windows.

use crate::{Broadcast, Error, Result};
use std::cell::OnceCell;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, PostQuitMessage,
    RegisterClassW, WINDOW_EX_STYLE, WM_DESTROY, WM_DISPLAYCHANGE, WM_SETTINGCHANGE, WNDCLASSW,
    WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, PCWSTR};

thread_local! {
    /// What the window of this thread calls. Never replaced and only borrowed as shared, because
    /// Windows can call the window procedure again before it returns.
    static ON_BROADCAST: OnceCell<Box<dyn Fn(Broadcast)>> = const { OnceCell::new() };
}

/// Create a hidden window, and call `on_broadcast` for everything that is announced to it until it
/// is destroyed.
///
/// Handles all messages of the thread, so it needs one of its own. `on_broadcast` lives as long as
/// the thread. Windows waits for it, and cannot handle a panic, which therefore ends the process.
///
/// Fails if the process has used `class_name` before, because a window class stays.
///
/// # Panics
///
/// If the thread has called this before.
pub fn receive_broadcasts(
    class_name: &str,
    title: &str,
    on_broadcast: impl Fn(Broadcast) + 'static,
) -> Result<()> {
    create_window(class_name, title, on_broadcast)?;
    handle_messages();
    Ok(())
}

fn create_window(
    class_name: &str,
    title: &str,
    on_broadcast: impl Fn(Broadcast) + 'static,
) -> Result<HWND> {
    let is_first = ON_BROADCAST.with(|cell| cell.set(Box::new(on_broadcast)).is_ok());
    assert!(is_first, "a thread can only have one window");

    let class_name = HSTRING::from(class_name);
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    // SAFETY: the class name is null-terminated and outlives the call, which copies it.
    // `window_proc` has the required signature and exists as long as the process.
    if unsafe { RegisterClassW(&raw const class) } == 0 {
        return Err(Error::from_thread());
    }

    // Message-only windows do not receive broadcasts, so this is an ordinary window that is never
    // shown and placed off-screen.
    // SAFETY: both names are null-terminated and outlive the call. `window_proc` expects nothing
    // from the window.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            &class_name,
            &HSTRING::from(title),
            WS_OVERLAPPEDWINDOW,
            -32000,
            -32000,
            1,
            1,
            None,
            None,
            None,
            None,
        )
    }
}

fn handle_messages() {
    let mut message = MSG::default();
    // SAFETY: `message` is a live local variable. The result is negative on errors.
    while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {
        // SAFETY: `GetMessageW` filled in the message.
        unsafe { DispatchMessageW(&raw const message) };
    }
}

/// # Safety
///
/// Only to be called by Windows, which passes a valid window and matching message parameters.
unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let broadcast = match message {
        WM_DISPLAYCHANGE => Broadcast::DisplayChange,
        WM_SETTINGCHANGE => Broadcast::SettingChange,
        WM_DESTROY => {
            // SAFETY: the call takes no pointers and only affects this thread.
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        // SAFETY: the parameters are passed on unchanged.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    };
    // Fails while the thread ends. Then nobody is interested any more.
    let _ = ON_BROADCAST.try_with(|on_broadcast| {
        if let Some(on_broadcast) = on_broadcast.get() {
            on_broadcast(broadcast);
        }
    });
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SendMessageW, WM_CLOSE};

    /// Only sends messages to the window created here, because `EasyHDR` itself may be running.
    #[test]
    #[expect(clippy::unwrap_used, reason = "Test code")]
    fn announcements_are_passed_on_until_the_window_is_closed() {
        let (sender, broadcasts) = mpsc::channel();
        let on_broadcast = move |broadcast| sender.send(broadcast).unwrap();
        let window = create_window("EasyHDR_Test", "EasyHDR Test", on_broadcast).unwrap();
        // SAFETY: the window belongs to this thread, and the parameters contain no pointers.
        unsafe {
            SendMessageW(window, WM_SETTINGCHANGE, None, None);
            SendMessageW(window, WM_DISPLAYCHANGE, None, None);
        }
        // Checked before the message loop runs, which would let in what Windows announces itself
        let broadcasts: Vec<_> = broadcasts.try_iter().collect();
        assert_eq!(
            broadcasts,
            [Broadcast::SettingChange, Broadcast::DisplayChange]
        );

        // SAFETY: as above. This ends the message loop.
        unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
        handle_messages();
    }
}
