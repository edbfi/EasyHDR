//! Window position and size across restarts

use super::{SharedController, read_config, update_config};
use crate::MainWindow;
use easyhdr::config::{ConfigManager, WindowState};
use slint::{ComponentHandle, PhysicalPosition, PhysicalSize};
use tracing::{error, info, warn};

pub(super) fn restore(window: &MainWindow, controller: &SharedController) {
    let saved = read_config(controller, |config| config.window_state.clone());
    let state = clamp(&saved);
    if state == saved {
        info!("Restoring window state: {state:?}");
    } else {
        warn!("Saved window state {saved:?} is out of bounds, using {state:?}");
    }

    let window = window.window();
    window.set_size(PhysicalSize::new(state.width, state.height));
    window.set_position(PhysicalPosition::new(state.x, state.y));
}

pub(super) fn save(window: &MainWindow, controller: &SharedController) {
    let position = window.window().position();
    let size = window.window().size();
    let state = WindowState {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    };
    info!("Saving window state: {state:?}");
    update_config(controller, |config| {
        config.window_state = state;
        if let Err(e) = ConfigManager::save(config) {
            error!("Failed to save window state: {e}");
        }
    });
}

/// Limit a saved state to a usable size and a plausible position
///
/// Negative positions are valid: monitors can be left of or above the primary one.
fn clamp(state: &WindowState) -> WindowState {
    WindowState {
        x: state.x.clamp(-1000, 10_000),
        y: state.y.clamp(-1000, 10_000),
        width: state.width.clamp(200, 4096),
        height: state.height.clamp(150, 2160),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(x: i32, y: i32, width: u32, height: u32) -> WindowState {
        WindowState {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn only_implausible_window_states_are_adjusted() {
        let left_of_primary_monitor = state(-500, 100, 600, 500);
        assert_eq!(clamp(&left_of_primary_monitor), left_of_primary_monitor);

        assert_eq!(
            clamp(&state(-32_000, -32_000, 0, 0)),
            state(-1000, -1000, 200, 150)
        );
        assert_eq!(
            clamp(&state(20_000, 20_000, 9000, 9000)),
            state(10_000, 10_000, 4096, 2160)
        );
    }
}
