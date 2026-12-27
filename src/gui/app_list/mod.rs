//! List of monitored applications

mod add_outcome;
mod rows;

use super::{SharedLibrary, not_saved, notice, platform, reason, with_window};
use crate::{AppListItem, Apps, MainWindow, Notice};
use add_outcome::AddOutcome;
use easyhdr::config::{MonitoredApp, Win32App};
use easyhdr::controller::AppState;
use easyhdr::error::Result;
use easyhdr::icons::Icon;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use tracing::{debug, error, info, warn};
use uuid::Uuid;

/// An application, and its icon if there is one
pub(super) type AppWithIcon = (MonitoredApp, Option<Icon>);

pub(super) fn connect(window: &MainWindow, library: &SharedLibrary) {
    let apps = window.global::<Apps>();

    let shared = library.clone();
    apps.on_add_program(with_window(window, move |window| {
        add_programs(window, &shared, platform::pick_executables());
    }));

    let shared = library.clone();
    let window_weak = window.as_weak();
    apps.on_set_enabled(move |id, enabled| {
        if let (Some(window), Some(id)) = (window_weak.upgrade(), parse_id(&id)) {
            let saved = shared.set_app_enabled(id, enabled);
            refresh(&window, &shared);
            if let Err(e) = saved {
                notice::show_error(&window, &not_saved(&e));
            }
        }
    });

    // What "Undo" brings back: every app removed while the message was showing
    let removed = Rc::new(RefCell::new(Vec::new()));

    let shared = library.clone();
    let removed_apps = removed.clone();
    let window_weak = window.as_weak();
    apps.on_remove(move |id| {
        if let (Some(window), Some(id)) = (window_weak.upgrade(), parse_id(&id)) {
            remove(&window, &shared, id, &mut removed_apps.borrow_mut());
        }
    });

    let shared = library.clone();
    window
        .global::<Notice>()
        .on_undo(with_window(window, move |window| {
            let saved = restore(&shared, removed.take());
            refresh(window, &shared);
            match saved {
                Ok(()) => notice::dismiss(window),
                Err(e) => notice::show_error(window, &not_saved(&e)),
            }
        }));
}

/// Show the applications in the library, and which of them are running according to `state`
pub(super) fn show_state(window: &MainWindow, library: &SharedLibrary, state: &AppState) {
    show(window, library, |app| state.is_running(app));
}

/// Show the applications in the library and their icons after a change, without waiting for the
/// next state
pub(super) fn refresh(window: &MainWindow, library: &SharedLibrary) {
    let rows = window.global::<Apps>().get_list();
    let running: HashSet<_> = rows
        .iter()
        .filter(|row| row.running)
        .map(|row| row.id)
        .collect();
    show(window, library, |app| {
        app.is_enabled() && running.contains(app.id().to_string().as_str())
    });
}

/// Only touches the rows that changed: a new row loses the keyboard focus and its animations.
fn show(window: &MainWindow, library: &SharedLibrary, is_running: impl Fn(&MonitoredApp) -> bool) {
    let items = rows::items(library, is_running);
    debug!("Showing {} application(s)", items.len());

    let apps = window.global::<Apps>();
    let list = apps.get_list();
    match list.as_any().downcast_ref::<VecModel<AppListItem>>() {
        Some(rows) => rows::update(rows, items),
        None => apps.set_list(ModelRc::new(VecModel::from(items))),
    }
}

/// Add applications, each given with the name to report it by, and tell the user how it went
pub(super) fn add_apps(
    window: &MainWindow,
    library: &SharedLibrary,
    apps: impl IntoIterator<Item = (String, Result<AppWithIcon>)>,
) {
    let mut outcome = AddOutcome::default();
    for (name, app) in apps {
        let (app, icon) = match app {
            Ok(app) => app,
            Err(e) => {
                warn!("Failed to add application {name}: {e}");
                outcome.failed.push(format!("{name}: {}", reason(&e)));
                continue;
            }
        };
        let name = app.display_name().to_string();
        if library
            .config
            .read(|config| is_listed(&config.monitored_apps, &app))
        {
            outcome.already_listed.push(name);
            continue;
        }
        let saved = library.add_app(app, icon);
        outcome.added.push(name);
        outcome.not_saved = saved.err().map(|e| not_saved(&e));
    }
    info!("Adding applications: {outcome:?}");
    refresh(window, library);

    if let Some(summary) = outcome.summary() {
        if outcome.is_failure() {
            notice::show_error(window, &summary);
        } else {
            notice::show(window, &summary);
        }
    }
}

fn add_programs(window: &MainWindow, library: &SharedLibrary, paths: Vec<PathBuf>) {
    let apps = paths.into_iter().map(|path| {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let app = Win32App::from_exe_path(path);
        (name, app.map(|app| (MonitoredApp::Win32(app), None)))
    });
    add_apps(window, library, apps);
}

fn remove(window: &MainWindow, library: &SharedLibrary, id: Uuid, removed: &mut Vec<AppWithIcon>) {
    let Some(app) = library.app(id) else {
        warn!("App {id} is no longer in the list");
        return;
    };
    let icon = library.icons.get(id);
    let saved = library.remove_app(id);
    refresh(window, library);

    if !window.global::<Notice>().get_can_undo() {
        removed.clear();
    }
    removed.push((app, icon));
    let text = match removed.as_slice() {
        [(app, _)] => format!("Removed {}", app.display_name()),
        apps => format!("Removed {} apps", apps.len()),
    };
    match saved {
        Ok(()) => notice::offer_undo(window, &text, false),
        Err(e) => notice::offer_undo(window, &format!("{text}\n{}", not_saved(&e)), true),
    }
}

/// Fails if the last change could not be saved, because each one saves the whole list
fn restore(library: &SharedLibrary, removed: Vec<AppWithIcon>) -> Result<()> {
    let mut saved = Ok(());
    for (app, icon) in removed {
        saved = library.add_app(app, icon);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::test_support::{program, store_app};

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
}
