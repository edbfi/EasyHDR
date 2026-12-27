//! System tray icon, showing the HDR state and giving access to the main window

use crate::MainWindow;
use easyhdr::error::{EasyHdrError, Result, StringError};
use image::ImageFormat;
use slint::{ComponentHandle, Weak};
use std::fmt::Display;
use std::sync::Arc;
use tracing::{error, info, warn};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, TrayIconBuilder, TrayIconEvent};

const ICON_HDR_ON: &[u8] = include_bytes!("../../assets/icon_hdr_on.ico");
const ICON_HDR_OFF: &[u8] = include_bytes!("../../assets/icon_hdr_off.ico");

/// Tray icon with a context menu: "Open", the HDR state, and "Exit"
pub struct TrayIcon {
    tray: tray_icon::TrayIcon,
    status_item: MenuItem,
}

impl TrayIcon {
    pub fn new(window: &MainWindow) -> Result<Self> {
        let open_item = MenuItem::new("Open", true, None);
        let status_item = MenuItem::new(status_text(false), false, None);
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
        Ok(Self { tray, status_item })
    }

    /// Reflect the HDR state in the icon and the menu
    pub fn show_hdr_state(&self, hdr_enabled: bool) {
        let updated = load_icon(hdr_enabled).and_then(|icon| {
            self.tray
                .set_icon(Some(icon))
                .map_err(tray_error("set tray icon"))
        });
        if let Err(e) = updated {
            warn!("Failed to update tray icon: {e}");
        }

        let status = status_text(hdr_enabled);
        self.status_item.set_text(status);
        info!("Tray updated: {status}");
    }
}

fn handle_menu_events(window: Weak<MainWindow>, open_id: MenuId, exit_id: MenuId) {
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        if event.id == open_id {
            restore_window(&window);
        } else if event.id == exit_id {
            // The monitor threads loop forever without a shutdown signal. Config changes are saved
            // as they happen; only the window position and size are not saved here.
            info!("Exit menu item clicked, exiting");
            std::process::exit(0);
        }
    })));
}

fn handle_clicks(window: Weak<MainWindow>) {
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            ..
        } = event
        {
            restore_window(&window);
        }
    }));
}

fn restore_window(window: &Weak<MainWindow>) {
    info!("Restoring main window from tray");
    let Some(window) = window.upgrade() else {
        warn!("Failed to restore window: it no longer exists");
        return;
    };
    if let Err(e) = window.show() {
        error!("Failed to show window: {e}");
    }
    window.window().request_redraw();
}

fn status_text(hdr_enabled: bool) -> &'static str {
    if hdr_enabled {
        "Current HDR State: ON"
    } else {
        "Current HDR State: OFF"
    }
}

fn load_icon(hdr_enabled: bool) -> Result<Icon> {
    let ico = if hdr_enabled {
        ICON_HDR_ON
    } else {
        ICON_HDR_OFF
    };
    let image = image::load_from_memory_with_format(ico, ImageFormat::Ico)
        .map_err(tray_error("decode tray icon"))?
        .into_rgba8();
    let (width, height) = image.dimensions();
    Icon::from_rgba(image.into_raw(), width, height).map_err(tray_error("create tray icon"))
}

fn tray_error<E: Display>(action: &str) -> impl FnOnce(E) -> EasyHdrError {
    move |e| EasyHdrError::ConfigError(StringError::new(format!("Failed to {action}: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_icons_are_valid() {
        for hdr_enabled in [true, false] {
            load_icon(hdr_enabled).unwrap();
        }
    }
}
