//! The hidden window that receives the announcements of Windows.

#![expect(unsafe_code, reason = "Windows FFI for a window and its messages")]

use super::Trigger;
use std::cell::OnceCell;
use std::sync::mpsc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, PostQuitMessage,
    RegisterClassW, WINDOW_EX_STYLE, WM_DESTROY, WM_DISPLAYCHANGE, WM_SETTINGCHANGE, WNDCLASSW,
    WS_OVERLAPPEDWINDOW,
};
use windows::core::{Error, PCWSTR, Result, w};

const CLASS_NAME: PCWSTR = w!("EasyHDR_HdrStateMonitor");

thread_local! {
    /// Where the window of this thread passes the announcements on to
    static TRIGGERS: OnceCell<mpsc::Sender<Trigger>> = const { OnceCell::new() };
}

/// Create the window and pass the announcements on to `triggers` until it is destroyed.
///
/// Needs a thread of its own. Works only once in a process, because the window class stays.
pub(super) fn run(triggers: mpsc::Sender<Trigger>) -> Result<()> {
    create_window(triggers)?;
    handle_messages();
    Ok(())
}

fn create_window(triggers: mpsc::Sender<Trigger>) -> Result<HWND> {
    let is_first = TRIGGERS.with(|cell| cell.set(triggers).is_ok());
    assert!(is_first, "a thread can only have one window");

    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    // SAFETY: the class name is a static string, and `window_proc` has the required signature.
    if unsafe { RegisterClassW(&raw const class) } == 0 {
        return Err(Error::from_thread());
    }

    // Message-only windows do not receive broadcasts, so this is an ordinary window that is never
    // shown and placed off-screen.
    // SAFETY: the class was registered above, and both names are static strings.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS_NAME,
            w!("EasyHDR HDR State Monitor"),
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
    let trigger = match message {
        WM_DISPLAYCHANGE => Trigger::DisplayChange,
        WM_SETTINGCHANGE => Trigger::SettingChange,
        WM_DESTROY => {
            // SAFETY: the call takes no pointers and only affects this thread.
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        // SAFETY: the parameters are passed on unchanged.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    };
    // Fails while the thread ends. Then, or without the monitor, nobody is interested any more.
    let _ = TRIGGERS.try_with(|triggers| triggers.get().map(|triggers| triggers.send(trigger)));
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::super::{HdrStateEvent, HdrStateMonitor};
    use super::*;
    use crate::hdr::fake::FakeHdr;
    use std::time::Instant;
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SendMessageW, WM_CLOSE};

    /// Only sends messages to the window created here, because `EasyHDR` itself may be running.
    #[test]
    #[expect(clippy::unwrap_used, reason = "Test code")]
    fn announcement_reaches_the_monitor() {
        let hdr = FakeHdr::default();
        let (event_sender, events) = mpsc::channel();
        let mut monitor = HdrStateMonitor::new(Box::new(hdr.clone()), move |event| {
            event_sender.send(event).unwrap();
        });
        hdr.edit(|display| display.active = true);

        let (trigger_sender, triggers) = mpsc::channel();
        let window = create_window(trigger_sender).unwrap();
        // SAFETY: the window belongs to this thread, and the parameters contain no pointers.
        unsafe {
            SendMessageW(window, WM_SETTINGCHANGE, None, None);
            // Ends the message loop
            PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
        }
        handle_messages();
        for trigger in triggers.try_iter() {
            monitor.handle(trigger, Instant::now());
        }

        let events: Vec<_> = events.try_iter().collect();
        assert_eq!(events, [HdrStateEvent::Enabled]);
    }
}
