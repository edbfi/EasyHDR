//! Dialog for adding installed Store apps, which Windows calls UWP applications

use super::platform::InstalledStoreApp;
use super::{SharedController, app_list, icons, platform, read_config, reason, with_window};
use crate::{MainWindow, StoreApp, StoreAppPicker};
use easyhdr::config::{MonitoredApp, UwpApp};
use easyhdr::error::Result;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::collections::HashSet;
use std::thread;
use tracing::{info, warn};
use uuid::Uuid;

pub(super) fn connect(window: &MainWindow, controller: &SharedController) {
    let picker = window.global::<StoreAppPicker>();

    let shared = controller.clone();
    picker.on_load(with_window(window, move |window| load(window, &shared)));
    picker.on_search(with_window(window, search));

    let window_weak = window.as_weak();
    picker.on_toggle(move |package_family_name| {
        if let Some(window) = window_weak.upgrade() {
            select(&window, |app| {
                if app.package_family_name == package_family_name {
                    !app.selected
                } else {
                    app.selected
                }
            });
        }
    });
    picker.on_select_shown(with_window(window, |window| {
        let query = Query::from(window);
        select(window, |app| app.selected || query.matches(app));
    }));
    picker.on_clear_selection(with_window(window, |window| select(window, |_| false)));

    let controller = controller.clone();
    picker.on_add_selected(with_window(window, move |window| {
        add_selected(window, &controller);
    }));
}

/// Start with an empty dialog, and find the installed apps in the background
fn load(window: &MainWindow, controller: &SharedController) {
    let picker = window.global::<StoreAppPicker>();
    picker.set_query("".into());
    picker.set_error("".into());
    show_apps(window, Vec::new());
    if picker.get_loading() {
        // The dialog was closed and opened again in the meantime
        return;
    }
    picker.set_loading(true);

    let window = window.as_weak();
    let controller = controller.clone();
    thread::spawn(move || {
        let found = platform::installed_store_apps();
        // `Weak::upgrade` returns `None` off the GUI thread
        let shown =
            window.upgrade_in_event_loop(move |window| show_found(&window, &controller, found));
        if let Err(e) = shown {
            warn!("Failed to show the installed Store apps: {e}");
        }
    });
}

pub(super) fn show_found(
    window: &MainWindow,
    controller: &SharedController,
    found: Result<Vec<InstalledStoreApp>>,
) {
    let picker = window.global::<StoreAppPicker>();
    picker.set_loading(false);
    match found {
        Ok(found) => {
            info!("Found {} Store apps", found.len());
            let listed = read_config(controller, |config| listed_packages(&config.monitored_apps));
            let mut apps: Vec<_> = found.into_iter().map(|app| row(app, &listed)).collect();
            // Those that cannot be chosen come last, where the arrow keys do not have to pass them
            apps.sort_by_cached_key(|app| (app.in_list, app.display_name.to_lowercase()));
            show_apps(window, apps);
        }
        Err(e) => {
            warn!("Failed to find the installed Store apps: {e}");
            picker.set_error(reason(&e).into());
        }
    }
}

fn listed_packages(apps: &[MonitoredApp]) -> HashSet<String> {
    let package = |app: &MonitoredApp| match app {
        MonitoredApp::Uwp(app) => Some(app.package_family_name.clone()),
        MonitoredApp::Win32(_) => None,
    };
    apps.iter().filter_map(package).collect()
}

fn row(app: InstalledStoreApp, listed: &HashSet<String>) -> StoreApp {
    StoreApp {
        in_list: listed.contains(&app.package_family_name),
        icon: icons::to_image(app.icon.as_deref(), &app.display_name),
        package_family_name: app.package_family_name.into(),
        app_id: app.app_id.into(),
        display_name: app.display_name.into(),
        publisher: app.publisher.into(),
        selected: false,
    }
}

fn show_apps(window: &MainWindow, apps: Vec<StoreApp>) {
    let picker = window.global::<StoreAppPicker>();
    picker.set_found(ModelRc::new(VecModel::from(apps)));
    search(window);
    count_selected(window);
}

/// Show the apps that match the search. Those that do not match stay selected.
fn search(window: &MainWindow) {
    let picker = window.global::<StoreAppPicker>();
    let query = Query::from(window);
    let found = picker.get_found();
    let shown: Vec<_> = found.iter().filter(|app| query.matches(app)).collect();
    picker.set_choosable_count(row_count(shown.iter().filter(|app| !app.in_list)));
    picker.set_shown(ModelRc::new(VecModel::from(shown)));
}

/// Words that have to be in the name or the publisher of an app
struct Query(Vec<String>);

impl Query {
    fn from(window: &MainWindow) -> Self {
        let query = window.global::<StoreAppPicker>().get_query();
        Self(query.split_whitespace().map(str::to_lowercase).collect())
    }

    fn matches(&self, app: &StoreApp) -> bool {
        let text = format!("{} {}", app.display_name, app.publisher).to_lowercase();
        self.0.iter().all(|word| text.contains(word))
    }
}

/// Set the selection of every app that can be added
fn select(window: &MainWindow, selected: impl Fn(&StoreApp) -> bool) {
    let picker = window.global::<StoreAppPicker>();
    for apps in [picker.get_found(), picker.get_shown()] {
        for (index, app) in apps.iter().enumerate() {
            let selected = !app.in_list && selected(&app);
            if selected != app.selected {
                apps.set_row_data(index, StoreApp { selected, ..app });
            }
        }
    }
    count_selected(window);
}

fn count_selected(window: &MainWindow) {
    let picker = window.global::<StoreAppPicker>();
    let found = picker.get_found();
    picker.set_selected_count(row_count(found.iter().filter(|app| app.selected)));
}

fn row_count<T>(rows: impl Iterator<Item = T>) -> i32 {
    i32::try_from(rows.count()).unwrap_or(i32::MAX)
}

fn add_selected(window: &MainWindow, controller: &SharedController) {
    let found = window.global::<StoreAppPicker>().get_found();
    let apps = found.iter().filter(|app| app.selected).map(|app| {
        let app = MonitoredApp::Uwp(UwpApp {
            id: Uuid::new_v4(),
            display_name: app.display_name.to_string(),
            package_family_name: app.package_family_name.to_string(),
            app_id: app.app_id.to_string(),
            enabled: true,
            icon_data: icons::to_rgba(&app.icon),
        });
        icons::save(&app);
        (app.display_name().to_string(), Ok(app))
    });
    app_list::add_apps(window, controller, apps);
}
