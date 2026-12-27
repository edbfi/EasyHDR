//! List of monitored applications

use super::{
    SharedController, icons, not_saved, notice, platform, read_config, reason, with_window,
};
use crate::{AppListItem, Apps, MainWindow, Notice};
use easyhdr::config::{MonitoredApp, Win32App};
use easyhdr::error::Result;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use tracing::{debug, error, info, warn};
use uuid::Uuid;

pub(super) fn connect(window: &MainWindow, controller: &SharedController) {
    let apps = window.global::<Apps>();

    let shared = controller.clone();
    apps.on_add_program(with_window(window, move |window| {
        add_programs(window, &shared, platform::pick_executables());
    }));

    let shared = controller.clone();
    let window_weak = window.as_weak();
    apps.on_set_enabled(move |id, enabled| {
        if let (Some(window), Some(id)) = (window_weak.upgrade(), parse_id(&id)) {
            let saved = shared.lock().toggle_app_enabled(id, enabled);
            if let Err(e) = saved {
                notice::show_error(&window, &not_saved(&e));
            }
        }
    });

    // What "Undo" brings back: every app removed while the message was showing
    let removed = Rc::new(RefCell::new(Vec::new()));

    let shared = controller.clone();
    let removed_apps = removed.clone();
    let window_weak = window.as_weak();
    apps.on_remove(move |id| {
        if let (Some(window), Some(id)) = (window_weak.upgrade(), parse_id(&id)) {
            remove(&window, &shared, id, &mut removed_apps.borrow_mut());
        }
    });

    let shared = controller.clone();
    window
        .global::<Notice>()
        .on_undo(with_window(window, move |window| {
            match restore(&shared, removed.take()) {
                Ok(()) => notice::dismiss(window),
                Err(e) => notice::show_error(window, &not_saved(&e)),
            }
        }));
}

/// Show the configured applications, marking those whose ID is in `running`
///
/// Only touches the rows that changed: a new row loses the keyboard focus and its animations.
pub(super) fn refresh(window: &MainWindow, controller: &SharedController, running: &[Uuid]) {
    let items = read_config(controller, |config| {
        list_items(&config.monitored_apps, running)
    });
    debug!("Showing {} application(s)", items.len());

    let apps = window.global::<Apps>();
    let list = apps.get_list();
    match list.as_any().downcast_ref::<VecModel<AppListItem>>() {
        Some(rows) => update_rows(rows, items),
        None => apps.set_list(ModelRc::new(VecModel::from(items))),
    }
}

/// Show the icons that are loaded now
pub(super) fn refresh_icons(window: &MainWindow, controller: &SharedController) {
    let list = window.global::<Apps>().get_list();
    read_config(controller, |config| {
        for (index, row) in list.iter().enumerate() {
            let app = config
                .monitored_apps
                .iter()
                .find(|app| row.id == app.id().to_string());
            if let Some(app) = app {
                let icon = icons::to_image(app.icon_data(), app.display_name());
                list.set_row_data(index, AppListItem { icon, ..row });
            }
        }
    });
}

/// Add applications, each given with the name to report it by, and tell the user how it went
pub(super) fn add_apps(
    window: &MainWindow,
    controller: &SharedController,
    apps: impl IntoIterator<Item = (String, Result<MonitoredApp>)>,
) {
    let mut outcome = AddOutcome::default();
    for (name, app) in apps {
        let app = match app {
            Ok(app) => app,
            Err(e) => {
                warn!("Failed to add application {name}: {e}");
                outcome.failed.push(format!("{name}: {}", reason(&e)));
                continue;
            }
        };
        let name = app.display_name().to_string();
        if read_config(controller, |config| is_listed(&config.monitored_apps, &app)) {
            outcome.already_listed.push(name);
            continue;
        }
        let saved = controller.lock().add_application(app);
        outcome.added.push(name);
        outcome.not_saved = saved.err().map(|e| not_saved(&e));
    }
    info!("Adding applications: {outcome:?}");

    if let Some(summary) = outcome.summary() {
        if outcome.failed.is_empty() && outcome.not_saved.is_none() {
            notice::show(window, &summary);
        } else {
            notice::show_error(window, &summary);
        }
    }
}

fn add_programs(window: &MainWindow, controller: &SharedController, paths: Vec<PathBuf>) {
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

fn remove(
    window: &MainWindow,
    controller: &SharedController,
    id: Uuid,
    removed: &mut Vec<MonitoredApp>,
) {
    let app = read_config(controller, |config| {
        let app = config.monitored_apps.iter().find(|app| *app.id() == id);
        app.cloned()
    });
    let Some(app) = app else {
        warn!("App {id} is no longer in the list");
        return;
    };
    let saved = controller.lock().remove_application(id);

    if !window.global::<Notice>().get_can_undo() {
        removed.clear();
    }
    removed.push(app);
    let text = match removed.as_slice() {
        [app] => format!("Removed {}", app.display_name()),
        apps => format!("Removed {} apps", apps.len()),
    };
    match saved {
        Ok(()) => notice::offer_undo(window, &text, false),
        Err(e) => notice::offer_undo(window, &format!("{text}\n{}", not_saved(&e)), true),
    }
}

/// Fails if the last change could not be saved, because each one saves the whole list
fn restore(controller: &SharedController, removed: Vec<MonitoredApp>) -> Result<()> {
    let mut saved = Ok(());
    for app in removed {
        info!("Restoring {app}");
        // Removing an app also deletes its icon from the disk
        icons::save(&app);
        saved = controller.lock().add_application(app);
    }
    saved
}

/// Rows are sorted by name, so callbacks identify them by ID rather than by their position.
fn parse_id(id: &str) -> Option<Uuid> {
    id.parse()
        .inspect_err(|e| error!("Invalid application ID {id:?}: {e}"))
        .ok()
}

fn is_listed(apps: &[MonitoredApp], new: &MonitoredApp) -> bool {
    apps.iter().any(|app| match (app, new) {
        (MonitoredApp::Win32(app), MonitoredApp::Win32(new)) => {
            app.exe_path.as_os_str().eq_ignore_ascii_case(&new.exe_path)
        }
        (MonitoredApp::Uwp(app), MonitoredApp::Uwp(new)) => {
            app.package_family_name == new.package_family_name
        }
        _ => false,
    })
}

/// Names of the applications by what happened to them, for failures with the reason
#[derive(Debug, Default)]
struct AddOutcome {
    added: Vec<String>,
    already_listed: Vec<String>,
    failed: Vec<String>,
    /// Why the list is not on the disk
    not_saved: Option<String>,
}

impl AddOutcome {
    fn summary(&self) -> Option<String> {
        let added = match self.added.as_slice() {
            [] => None,
            [name] => Some(format!("Added {name}")),
            names => Some(format!("Added {} apps", names.len())),
        };
        let already_listed = match self.already_listed.as_slice() {
            [] => None,
            [name] => Some(format!("{name} is already in your list")),
            names => Some(format!("{} apps are already in your list", names.len())),
        };
        let failed = self
            .failed
            .iter()
            .map(|failure| format!("Could not add {failure}"));

        let lines: Vec<_> = added
            .into_iter()
            .chain(already_listed)
            .chain(failed)
            .chain(self.not_saved.clone())
            .collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }
}

/// Make `rows` equal to `items`, keeping the rows that stay
fn update_rows(rows: &VecModel<AppListItem>, items: Vec<AppListItem>) {
    for index in (0..rows.row_count()).rev() {
        let is_gone = |row: &AppListItem| !items.iter().any(|item| item.id == row.id);
        if rows.row_data(index).as_ref().is_some_and(is_gone) {
            rows.remove(index);
        }
    }
    let count = items.len();
    for (index, item) in items.into_iter().enumerate() {
        match rows.row_data(index) {
            Some(row) if row == item => {}
            Some(row) if row.id == item.id => rows.set_row_data(index, item),
            _ => rows.insert(index, item),
        }
    }
    while rows.row_count() > count {
        rows.remove(count);
    }
}

/// List rows for `apps`, sorted by name
fn list_items(apps: &[MonitoredApp], running: &[Uuid]) -> Vec<AppListItem> {
    let mut items: Vec<_> = apps.iter().map(|app| list_item(app, running)).collect();
    items.sort_by_cached_key(|item| item.display_name.to_lowercase());
    items
}

fn list_item(app: &MonitoredApp, running: &[Uuid]) -> AppListItem {
    let source = match app {
        MonitoredApp::Win32(app) => app.exe_path.to_string_lossy().as_ref().into(),
        MonitoredApp::Uwp(_) => "Store app".into(),
    };
    AppListItem {
        id: app.id().to_string().into(),
        display_name: app.display_name().into(),
        source,
        enabled: app.is_enabled(),
        running: app.is_enabled() && running.contains(app.id()),
        icon: icons::to_image(app.icon_data(), app.display_name()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::test_support::{program, store_app};

    fn names(items: &[AppListItem]) -> Vec<&str> {
        items
            .iter()
            .map(|item| item.display_name.as_str())
            .collect()
    }

    #[test]
    fn rows_are_sorted_by_name_and_keep_their_app_id() {
        let apps = [program("Zeta"), program("Beta"), store_app("alpha")];

        let items = list_items(&apps, &[]);

        assert_eq!(names(&items), ["alpha", "Beta", "Zeta"]);
        assert_eq!(items[0].source, "Store app");
        assert_eq!(items[1].source, "Beta.exe");
        for (item, app) in items.iter().zip([&apps[2], &apps[1], &apps[0]]) {
            assert_eq!(item.id, app.id().to_string());
        }
    }

    #[test]
    fn only_enabled_apps_are_marked_as_running() {
        let mut disabled = program("mpv");
        disabled.set_enabled(false);
        let apps = [program("Enshrouded"), program("Notepad"), disabled];
        let running = [*apps[0].id(), *apps[2].id()];

        let items = list_items(&apps, &running);

        let marks: Vec<_> = items.iter().map(|item| item.running).collect();
        assert_eq!(names(&items), ["Enshrouded", "mpv", "Notepad"]);
        assert_eq!(marks, [true, false, false]);
    }

    #[test]
    fn updating_rows_reaches_the_new_list_from_any_other() {
        let [a, b, c, d] = ["a", "b", "c", "d"].map(program);
        let list = |apps: &[&MonitoredApp]| -> Vec<AppListItem> {
            apps.iter().map(|app| list_item(app, &[])).collect()
        };
        let lists = [
            list(&[]),
            list(&[&b]),
            list(&[&a, &b, &c, &d]),
            list(&[&a, &d]),
            list(&[&d, &c, &a]),
        ];
        for from in &lists {
            for to in &lists {
                let rows = VecModel::from(from.clone());
                update_rows(&rows, to.clone());
                assert_eq!(rows.iter().collect::<Vec<_>>(), *to);
            }
        }
    }

    #[test]
    fn the_same_app_is_not_listed_twice() {
        let apps = [program("Notepad"), store_app("Photos")];
        let MonitoredApp::Win32(mut other_case) = program("Notepad") else {
            unreachable!()
        };
        other_case.exe_path = "NOTEPAD.EXE".into();

        assert!(is_listed(&apps, &MonitoredApp::Win32(other_case)));
        assert!(is_listed(&apps, &store_app("Photos")));
        assert!(!is_listed(&apps, &program("Photos")));
    }

    #[test]
    fn the_summary_covers_everything_that_happened() {
        let strings = |names: &[&str]| names.iter().map(ToString::to_string).collect::<Vec<_>>();
        let summary = |added: &[&str], already_listed: &[&str], failed: &[&str]| {
            let outcome = AddOutcome {
                added: strings(added),
                already_listed: strings(already_listed),
                failed: strings(failed),
                not_saved: None,
            };
            outcome.summary().unwrap_or_default()
        };

        assert_eq!(summary(&[], &[], &[]), "");
        assert_eq!(summary(&["mpv"], &[], &[]), "Added mpv");
        assert_eq!(summary(&["a", "b"], &[], &[]), "Added 2 apps");
        assert_eq!(summary(&[], &["mpv"], &[]), "mpv is already in your list");
        assert_eq!(
            summary(&["mpv"], &["a", "b"], &["c.exe: broken", "d.exe: missing"]),
            "Added mpv\n2 apps are already in your list\nCould not add c.exe: broken\nCould not add d.exe: missing"
        );
    }
}
