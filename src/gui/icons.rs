//! Application icons: conversion for Slint, memory use while hidden, and reloading

use super::{SharedLibrary, app_list, platform, settings, with_window};
use crate::{IconReload, Icons, MainWindow};
use easyhdr::config::MonitoredApp;
use easyhdr::error::Result;
use easyhdr::icons::Icon;
use easyhdr::library::AppLibrary;
use easyhdr::utils::memory_profiler;
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, Weak};
use std::collections::HashMap;
use std::thread;
use tracing::{debug, warn};

pub(super) fn connect(window: &MainWindow, library: &SharedLibrary) {
    let library = library.clone();
    window
        .global::<Icons>()
        .on_reload(with_window(window, move |window| {
            read_again(window, &library);
        }));
}

/// Convert an icon, giving an empty image if there is none
pub(super) fn to_image(icon: Option<&Icon>) -> Image {
    icon.map_or_default(|icon| {
        let pixels = icon.as_rgba();
        Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
            pixels,
            Icon::SIZE,
            Icon::SIZE,
        ))
    })
}

/// The inverse of [`to_image`]
pub(super) fn from_image(image: &Image) -> Option<Icon> {
    Icon::from_rgba(image.to_rgba8()?.as_bytes())
}

/// Free the icons while the window is hidden
pub(super) fn release(library: &SharedLibrary) {
    library.icons.release();
    debug!("Released application icons");
    memory_profiler::log_usage(library.icons.usage());
}

/// Load the icons freed by [`release`]
pub(super) fn load(library: &SharedLibrary) {
    library.load_icons();
    debug!("Loaded application icons");
    memory_profiler::log_usage(library.icons.usage());
}

/// Replace the saved icons with new ones from the applications, in the background
fn read_again(window: &MainWindow, library: &SharedLibrary) {
    settings::clear_error(window);
    window.global::<Icons>().set_state(IconReload::Running);

    let window = window.as_weak();
    let library = library.clone();
    thread::spawn(move || {
        let result = renew(&library);
        show_when_read(&window, library, result);
    });
}

fn show_when_read(window: &Weak<MainWindow>, library: SharedLibrary, result: Result<()>) {
    // `Weak::upgrade` returns `None` off the GUI thread
    let shown = window.upgrade_in_event_loop(move |window| {
        show_read(&window, &library, result);
    });
    if let Err(e) = shown {
        warn!("Failed to show the reloaded icons: {e}");
    }
}

fn show_read(window: &MainWindow, library: &SharedLibrary, result: Result<()>) {
    // Even after a failure, some icons may be new. With the window hidden in the meantime, the
    // icons are loaded once it returns.
    if window.window().is_visible() {
        release(library);
        load(library);
        app_list::refresh(window, library);
    }
    let state = match result {
        Ok(()) => IconReload::Done,
        Err(e) => {
            warn!("Failed to reload icons: {e}");
            IconReload::Failed
        }
    };
    window.global::<Icons>().set_state(state);
}

/// Stop saying that the icons are new. A failure stays, and so does a reload that is running.
pub(super) fn forget_result(window: &MainWindow) {
    let icons = window.global::<Icons>();
    if icons.get_state() == IconReload::Done {
        icons.set_state(IconReload::Idle);
    }
}

/// Icons that cannot be read stay as they are, and so do those of apps added in the meantime.
fn renew(library: &AppLibrary) -> Result<()> {
    let apps = library.read(|config| config.monitored_apps.clone());
    // Enumerating takes hundreds of milliseconds, so only do it if needed
    let has_store_apps = apps.iter().any(|app| matches!(app, MonitoredApp::Uwp(_)));
    let (store_apps, result) = if has_store_apps {
        match platform::installed_store_apps() {
            Ok(store_apps) => (store_apps, Ok(())),
            // The icons of the other apps can still be replaced
            Err(e) => (Vec::new(), Err(e)),
        }
    } else {
        (Vec::new(), Ok(()))
    };
    let store_icons: HashMap<_, _> = store_apps
        .into_iter()
        .filter_map(|app| Some((app.package_family_name, app.icon?)))
        .collect();
    library.icons.renew(&apps, &store_icons)?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::test_support::{TestApp, icon, store_app};

    #[test]
    fn icons_survive_the_conversion() {
        let image = to_image(Some(&icon(255)));
        assert_eq!((image.size().width, image.size().height), (32, 32));
        assert_eq!(from_image(&image), Some(icon(255)));

        assert_eq!(to_image(None), Image::default());
        assert_eq!(from_image(&Image::default()), None);
    }

    #[test]
    fn reloading_replaces_the_saved_icons() {
        let app = store_app("Photos");
        platform::install_store_apps(vec![("Photos", Some(icon(2)))]);
        let test = TestApp::new(vec![app.clone()]);
        test.window.show().unwrap();
        test.library.icons.add(&app, Some(icon(1)));

        show_read(&test.window, &test.library, renew(&test.library));

        assert_eq!(test.global::<Icons>().get_state(), IconReload::Done);
        assert_eq!(test.library.icons.get(app.id()), Some(icon(2)));
    }

    #[test]
    fn reloading_icons_shows_that_it_is_running() {
        let mut test = TestApp::new(vec![]);
        test.click("Settings");
        test.click("Reload icons");
        assert!(!test.is_enabled("Reload icons"));
        assert!(test.shows("Reading the icons of your apps…"));
    }
}
