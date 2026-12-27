//! The rows of the list

use crate::AppListItem;
use crate::gui::icons;
use easyhdr::config::MonitoredApp;
use easyhdr::icons::Icon;
use easyhdr::library::AppLibrary;
use slint::{Model, VecModel};

/// Make `rows` equal to `items`, keeping the rows that stay
pub(super) fn update(rows: &VecModel<AppListItem>, items: Vec<AppListItem>) {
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

/// Rows for the applications in the library, sorted by name
pub(super) fn items(
    library: &AppLibrary,
    is_running: impl Fn(&MonitoredApp) -> bool,
) -> Vec<AppListItem> {
    let mut items: Vec<_> = library.config.read(|config| {
        let apps = config.monitored_apps.iter();
        apps.map(|app| item(app, is_running(app), library.icons.get(app.id()).as_ref()))
            .collect()
    });
    items.sort_by_cached_key(|item| item.display_name.to_lowercase());
    items
}

fn item(app: &MonitoredApp, running: bool, icon: Option<&Icon>) -> AppListItem {
    let source = match app {
        MonitoredApp::Win32(app) => app.exe_path.to_string_lossy().as_ref().into(),
        MonitoredApp::Uwp(_) => "Store app".into(),
    };
    AppListItem {
        id: app.id().to_string().into(),
        display_name: app.display_name().into(),
        source,
        enabled: app.is_enabled(),
        running,
        icon: icons::to_image(icon),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::test_support::{library, program, store_app};
    use tempfile::tempdir;

    #[test]
    fn rows_are_sorted_by_name_and_keep_their_app_id() {
        let dir = tempdir().unwrap();
        let apps = [program("Zeta"), program("Beta"), store_app("alpha")];
        let library = library(&dir, apps.to_vec());

        let items = items(&library, |app| app.display_name() == "Beta");

        let rows: Vec<_> = items
            .iter()
            .map(|item| {
                (
                    item.display_name.as_str(),
                    item.source.as_str(),
                    item.running,
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("alpha", "Store app", false),
                ("Beta", "Beta.exe", true),
                ("Zeta", "Zeta.exe", false)
            ]
        );
        for (item, app) in items.iter().zip([&apps[2], &apps[1], &apps[0]]) {
            assert_eq!(item.id, app.id().to_string());
        }
    }

    #[test]
    fn updating_rows_reaches_the_new_list_from_any_other() {
        let [a, b, c, d] = ["a", "b", "c", "d"].map(program);
        let list = |apps: &[&MonitoredApp]| -> Vec<AppListItem> {
            apps.iter().map(|app| item(app, false, None)).collect()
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
                update(&rows, to.clone());
                assert_eq!(rows.iter().collect::<Vec<_>>(), *to);
            }
        }
    }
}
