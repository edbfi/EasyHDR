//! List of monitored applications

use super::{SharedController, icons, platform, read_config, with_window};
use crate::{AppListItem, MainWindow};
use easyhdr::config::{MonitoredApp, Win32App};
use easyhdr::error::Result;
use slint::{ModelRc, VecModel};
use tracing::{debug, error, info, warn};
use uuid::Uuid;

pub(super) fn connect(window: &MainWindow, controller: &SharedController) {
    let shared = controller.clone();
    window.on_add_application(with_window(window, move |window| {
        add_from_file_picker(window, &shared);
    }));

    let shared = controller.clone();
    window.on_remove_application(move |id| {
        edit_app(&id, |id| shared.lock().remove_application(id));
    });

    let shared = controller.clone();
    window.on_toggle_enabled(move |id, enabled| {
        edit_app(&id, |id| shared.lock().toggle_app_enabled(id, enabled));
    });
}

/// Show the configured applications in the window
pub(super) fn refresh(window: &MainWindow, controller: &SharedController) {
    let items = read_config(controller, |config| list_items(&config.monitored_apps));
    debug!("Showing {} application(s)", items.len());
    window.set_app_list(ModelRc::new(VecModel::from(items)));
}

/// Add applications, each given with the name to report it by, and tell the user about failures
pub(super) fn add_apps(
    window: &MainWindow,
    controller: &SharedController,
    apps: impl IntoIterator<Item = (String, Result<MonitoredApp>)>,
) {
    let mut added = 0;
    let mut failures = Vec::new();
    for (name, app) in apps {
        match app.and_then(|app| controller.lock().add_application(app)) {
            Ok(()) => added += 1,
            Err(e) => {
                warn!("Failed to add application {name}: {e}");
                failures.push(format!("{name}: {e}"));
            }
        }
    }
    info!("Added {added} application(s), {} failed", failures.len());

    if let Some(summary) = failure_summary(added, &failures) {
        platform::show_error(&summary);
    }
    if added > 0 {
        refresh(window, controller);
    }
}

fn add_from_file_picker(window: &MainWindow, controller: &SharedController) {
    let paths = platform::pick_executables();
    let apps = paths.into_iter().map(|path| {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        (name, Win32App::from_exe_path(path).map(MonitoredApp::Win32))
    });
    add_apps(window, controller, apps);
}

/// Apply `edit` to the application shown in a list row
///
/// Rows are sorted by name, so they are identified by ID rather than by their position.
fn edit_app(id: &str, edit: impl FnOnce(Uuid) -> Result<()>) {
    match id.parse() {
        Ok(id) => {
            if let Err(e) = edit(id) {
                platform::report_error(&e);
            }
        }
        Err(e) => {
            error!("Invalid application ID {id:?}: {e}");
            platform::show_error("Invalid application ID");
        }
    }
}

fn failure_summary(added: usize, failures: &[String]) -> Option<String> {
    if failures.is_empty() {
        return None;
    }
    let failed = failures.len();
    let details = failures.join("\n");
    Some(if added > 0 {
        format!(
            "Added {added} application(s) successfully.\n\nFailed to add {failed} application(s):\n{details}"
        )
    } else {
        format!("Failed to add all {failed} application(s):\n{details}")
    })
}

/// List rows for `apps`, sorted by name
fn list_items(apps: &[MonitoredApp]) -> Vec<AppListItem> {
    let mut items: Vec<_> = apps.iter().map(list_item).collect();
    items.sort_by_cached_key(|item| item.display_name.to_lowercase());
    items
}

fn list_item(app: &MonitoredApp) -> AppListItem {
    let (exe_path, app_type) = match app {
        MonitoredApp::Win32(app) => (app.exe_path.to_string_lossy().into_owned(), "win32"),
        MonitoredApp::Uwp(app) => (format!("Package: {}", app.package_family_name), "uwp"),
    };
    AppListItem {
        id: app.id().to_string().into(),
        display_name: app.display_name().into(),
        exe_path: exe_path.into(),
        enabled: app.is_enabled(),
        icon: icons::to_image(app.icon_data().as_deref(), app.display_name()),
        app_type: app_type.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easyhdr::config::UwpApp;

    fn win32_app(name: &str) -> MonitoredApp {
        MonitoredApp::Win32(Win32App {
            id: Uuid::new_v4(),
            display_name: name.to_string(),
            exe_path: format!("{name}.exe").into(),
            process_name: name.to_lowercase(),
            enabled: false,
            icon_data: None,
        })
    }

    #[test]
    fn rows_are_sorted_by_name_and_keep_their_app_id() {
        let uwp = MonitoredApp::Uwp(UwpApp {
            id: Uuid::new_v4(),
            display_name: "alpha".to_string(),
            package_family_name: "Alpha_123".to_string(),
            app_id: "App".to_string(),
            enabled: true,
            icon_data: None,
        });
        let apps = [win32_app("Zeta"), win32_app("Beta"), uwp];

        let items = list_items(&apps);

        let rows: Vec<_> = items
            .iter()
            .map(|i| {
                (
                    i.display_name.as_str(),
                    i.exe_path.as_str(),
                    i.app_type.as_str(),
                    i.enabled,
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("alpha", "Package: Alpha_123", "uwp", true),
                ("Beta", "Beta.exe", "win32", false),
                ("Zeta", "Zeta.exe", "win32", false),
            ]
        );
        for (item, app) in items.iter().zip([&apps[2], &apps[1], &apps[0]]) {
            assert_eq!(item.id, app.id().to_string());
        }
    }

    #[test]
    fn failure_summary_covers_partial_and_total_failure() {
        let failures = ["a.exe: broken".to_string(), "b.exe: missing".to_string()];

        assert_eq!(failure_summary(3, &[]), None);
        assert_eq!(
            failure_summary(1, &failures).unwrap(),
            "Added 1 application(s) successfully.\n\nFailed to add 2 application(s):\na.exe: broken\nb.exe: missing"
        );
        assert_eq!(
            failure_summary(0, &failures).unwrap(),
            "Failed to add all 2 application(s):\na.exe: broken\nb.exe: missing"
        );
    }
}
