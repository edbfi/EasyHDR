//! The hidden window that receives the announcements of Windows.
//!
//! Windows can call the window procedure again while it is still running, so it only posts a
//! message to its own window. The message loop does the work and is the only owner of the monitor.

#![expect(unsafe_code, reason = "Windows FFI for a window and its messages")]

use super::{HdrStateMonitor, RecheckTimer, Trigger};
use std::time::Instant;
use tracing::warn;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, KillTimer, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, SetTimer, UnregisterClassW, WINDOW_EX_STYLE, WM_APP,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{Error, PCWSTR, Result, w};

const CLASS_NAME: PCWSTR = w!("EasyHDR_HdrStateMonitor");
const RECHECK_TIMER_ID: usize = 1;
const RECHECK_INTERVAL_MS: u32 = 500;

/// Posted by the window procedure for `WM_DISPLAYCHANGE` and `WM_SETTINGCHANGE`
const WM_CHECK_DISPLAYS: u32 = WM_APP;
const WM_CHECK_SETTINGS: u32 = WM_APP + 1;

/// Create the window and handle its messages until it is destroyed.
pub(super) fn run(monitor: HdrStateMonitor) -> Result<()> {
    let window = create_window()?;
    handle_messages(window, monitor);
    // SAFETY: the window is destroyed, so nothing uses the class anymore.
    unsafe { UnregisterClassW(CLASS_NAME, None) }
}

fn create_window() -> Result<HWND> {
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

fn handle_messages(window: HWND, mut monitor: HdrStateMonitor) {
    let mut message = MSG::default();
    // SAFETY: `message` is a live local variable. The result is negative on errors.
    while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {
        let trigger = match message.message {
            WM_CHECK_DISPLAYS => Trigger::DisplayChange,
            WM_CHECK_SETTINGS => Trigger::SettingChange,
            WM_TIMER if message.wParam.0 == RECHECK_TIMER_ID => Trigger::Recheck,
            _ => {
                // SAFETY: `GetMessageW` filled in the message.
                unsafe { DispatchMessageW(&raw const message) };
                continue;
            }
        };
        update_timer(window, monitor.handle(trigger, Instant::now()));
    }
}

fn update_timer(window: HWND, timer: RecheckTimer) {
    match timer {
        RecheckTimer::Restart => {
            // SAFETY: the window belongs to this thread. Setting a timer again restarts it.
            if unsafe { SetTimer(Some(window), RECHECK_TIMER_ID, RECHECK_INTERVAL_MS, None) } == 0 {
                warn!(
                    "Failed to start the recheck timer: {}",
                    Error::from_thread()
                );
            }
        }
        RecheckTimer::Stop => {
            // Fails if the timer is not running, which is fine
            // SAFETY: the window belongs to this thread.
            let _ = unsafe { KillTimer(Some(window), RECHECK_TIMER_ID) };
        }
        RecheckTimer::Keep => {}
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
    let check = match message {
        WM_DISPLAYCHANGE => WM_CHECK_DISPLAYS,
        WM_SETTINGCHANGE => WM_CHECK_SETTINGS,
        WM_DESTROY => {
            // SAFETY: the call takes no pointers and only affects this thread.
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        // SAFETY: the parameters are passed on unchanged.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    };
    // SAFETY: the window is valid during the call, and the message carries no pointers.
    if let Err(e) = unsafe { PostMessageW(Some(window), check, WPARAM(0), LPARAM(0)) } {
        warn!("Failed to schedule a display check: {e}");
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::AppEvent;
    use crate::hdr::fake::FakeHdr;
    use crate::monitor::HdrStateEvent;
    use std::sync::mpsc;
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_CLOSE};

    /// Only sends messages to the window created here, because `EasyHDR` itself may be running.
    #[test]
    #[expect(clippy::unwrap_used, reason = "Test code")]
    fn announcement_reaches_the_monitor() {
        let hdr = FakeHdr::default();
        let (tx, events) = mpsc::channel();
        let monitor = HdrStateMonitor::new(Box::new(hdr.clone()), tx);
        hdr.edit(|display| display.active = true);

        let window = create_window().unwrap();
        // SAFETY: the window belongs to this thread, and the parameters contain no pointers.
        unsafe {
            SendMessageW(window, WM_SETTINGCHANGE, None, None);
            // Ends the message loop. Queued behind the check, because destroying a window discards
            // the messages posted to it.
            PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
        }
        handle_messages(window, monitor);

        let events: Vec<_> = events.try_iter().collect();
        assert!(
            matches!(events[..], [AppEvent::HdrState(HdrStateEvent::Enabled)]),
            "{events:?}"
        );
    }
}
