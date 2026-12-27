//! System tray icon, showing the HDR state and giving access to the main window

use crate::MainWindow;
use easyhdr::error::{EasyHdrError, Result, StringError};
use image::ImageFormat;
use slint::{ComponentHandle, Weak};
use std::cell::RefCell;
use std::fmt::Display;
use std::sync::Arc;
use tracing::{info, warn};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};

/// The two halves of the logo in one size: the sun while HDR is on, and the moon while it is off
struct Artwork {
    size: i32,
    on: &'static [u8],
    off: &'static [u8],
}

macro_rules! artwork {
    ($size:literal) => {
        Artwork {
            size: $size,
            on: include_bytes!(concat!("../../../assets/tray/on-", $size, ".png")),
            off: include_bytes!(concat!("../../../assets/tray/off-", $size, ".png")),
        }
    };
}

/// For a scale of 100, 125, 150 and 200 %. Windows would blur a single one that it has to resize.
///
/// Rendered from `assets/svg/tray-*.svg`. The smallest ones have their own drawing, on the pixel
/// grid.
const ARTWORKS: [Artwork; 4] = [artwork!(16), artwork!(20), artwork!(24), artwork!(32)];

/// Tray icon with a context menu: "Open", the HDR state, and "Exit"
pub struct TrayIcon {
    tray: tray_icon::TrayIcon,
    status_item: MenuItem,
    shown_status: RefCell<String>,
}

impl TrayIcon {
    pub fn new(window: &MainWindow) -> Result<Self> {
        let open_item = MenuItem::new("Open", true, None);
        let status_item = MenuItem::new("HDR is off", false, None);
        let exit_item = MenuItem::new("Exit", true, None);

        let menu = Menu::new();
        menu.append_items(&[
            &open_item,
            &status_item,
            &PredefinedMenuItem::separator(),
            &exit_item,
        ])
        .map_err(tray_error("create tray menu"))?;

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            // A left click opens the window instead
            .with_menu_on_left_click(false)
            .with_icon(load_icon(false)?)
            .with_tooltip("EasyHDR")
            .build()
            .map_err(tray_error("build tray icon"))?;

        handle_menu_events(
            window.as_weak(),
            open_item.id().clone(),
            exit_item.id().clone(),
        );
        handle_clicks(window.as_weak());

        info!("System tray icon created");
        Ok(Self {
            tray,
            status_item,
            shown_status: RefCell::default(),
        })
    }

    /// Reflect the HDR state in the icon, its tooltip and the menu
    pub fn show_status(&self, hdr_enabled: bool, status: &str) {
        if self.shown_status.borrow().as_str() == status {
            return;
        }
        let updated = load_icon(hdr_enabled).and_then(|icon| {
            self.tray
                .set_icon(Some(icon))
                .map_err(tray_error("set tray icon"))
        });
        if let Err(e) = updated {
            warn!("Failed to update tray icon: {e}");
        }

        let tooltip = fit(format!("EasyHDR: {status}"));
        if let Err(e) = self.tray.set_tooltip(Some(tooltip)) {
            warn!("Failed to update tray tooltip: {e}");
        }
        // A single ampersand marks the next letter as a shortcut
        self.status_item.set_text(status.replace('&', "&&"));
        info!("Tray updated: {status}");
        self.shown_status.replace(status.to_string());
    }
}

fn handle_menu_events(window: Weak<MainWindow>, open_id: MenuId, exit_id: MenuId) {
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        if event.id == open_id {
            open(&window);
        } else if event.id == exit_id {
            match window.upgrade() {
                Some(window) => window.invoke_exit(),
                None => std::process::exit(0),
            }
        }
    })));
}

fn handle_clicks(window: Weak<MainWindow>) {
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            open(&window);
        }
    }));
}

fn open(window: &Weak<MainWindow>) {
    if let Some(window) = window.upgrade() {
        window.invoke_open();
    } else {
        warn!("Failed to open the window: it no longer exists");
    }
}

/// Shorten a tooltip to the 127 UTF-16 units that Windows can show
fn fit(mut tooltip: String) -> String {
    while tooltip.encode_utf16().count() > 127 {
        tooltip.pop();
    }
    tooltip
}

fn load_icon(hdr_enabled: bool) -> Result<Icon> {
    let artwork = artwork_for(small_icon_size());
    let png = if hdr_enabled { artwork.on } else { artwork.off };
    let image = image::load_from_memory_with_format(png, ImageFormat::Png)
        .map_err(tray_error("decode tray icon"))?
        .into_rgba8();
    let (width, height) = image.dimensions();
    Icon::from_rgba(image.into_raw(), width, height).map_err(tray_error("create tray icon"))
}

/// The artwork that is at least as large as `size`, or else the largest one
fn artwork_for(size: i32) -> &'static Artwork {
    let [.., largest] = &ARTWORKS;
    ARTWORKS
        .iter()
        .find(|artwork| artwork.size >= size)
        .unwrap_or(largest)
}

/// Width of the icons in the notification area, in pixels
#[expect(unsafe_code, reason = "Windows FFI for reading the icon size")]
fn small_icon_size() -> i32 {
    // SAFETY: the call takes no pointers and has no preconditions.
    unsafe { GetSystemMetrics(SM_CXSMICON) }
}

fn tray_error<E: Display>(action: &str) -> impl FnOnce(E) -> EasyHdrError {
    move |e| EasyHdrError::ConfigError(StringError::new(format!("Failed to {action}: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_tooltips_are_cut_between_characters() {
        assert_eq!(fit("HDR is off".to_string()), "HDR is off");
        assert_eq!(fit("😀".repeat(100)), "😀".repeat(63));
    }

    #[test]
    fn embedded_icons_are_valid() {
        for hdr_enabled in [true, false] {
            load_icon(hdr_enabled).unwrap();
        }
        for Artwork { size, on, off } in ARTWORKS {
            for png in [on, off] {
                let image = image::load_from_memory_with_format(png, ImageFormat::Png).unwrap();
                let expected = u32::try_from(size).unwrap();
                assert_eq!((image.width(), image.height()), (expected, expected));
            }
        }
    }

    #[test]
    fn icon_is_not_smaller_than_needed() {
        for (needed, expected) in [(16, 16), (17, 20), (28, 32), (48, 32)] {
            assert_eq!(artwork_for(needed).size, expected);
        }
    }
}
