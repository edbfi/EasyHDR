//! Dialog for adding installed UWP applications

use super::{SharedController, app_list, platform, with_window};
use crate::{MainWindow, UwpPackageListItem};
use easyhdr::config::{MonitoredApp, UwpApp};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use tracing::{info, warn};
use uuid::Uuid;

pub(super) fn connect(window: &MainWindow, controller: &SharedController) {
    window.on_add_uwp_application(with_window(window, load_packages));

    let controller = controller.clone();
    window.on_uwp_picker_add_selected(with_window(window, move |window| {
        add_selected(window, &controller);
    }));
    window.on_uwp_picker_cancel(with_window(window, |window| {
        window.set_uwp_package_list(ModelRc::default());
    }));
    window.on_uwp_picker_select_all(with_window(window, |window| {
        select_all(&window.get_uwp_package_list(), true);
    }));
    window.on_uwp_picker_deselect_all(with_window(window, |window| {
        select_all(&window.get_uwp_package_list(), false);
    }));

    let window_weak = window.as_weak();
    window.on_uwp_picker_toggle_selection(move |index, selected| {
        if let (Some(window), Ok(index)) = (window_weak.upgrade(), usize::try_from(index)) {
            select(&window.get_uwp_package_list(), index, selected);
        }
    });
}

fn load_packages(window: &MainWindow) {
    window.set_uwp_picker_loading(true);
    window.set_uwp_picker_error("".into());
    window.set_uwp_package_list(ModelRc::default());

    match platform::installed_uwp_packages() {
        Ok(mut packages) => {
            info!("Found {} UWP packages", packages.len());
            packages.sort_by_cached_key(|package| package.display_name.to_lowercase());
            window.set_uwp_package_list(ModelRc::new(VecModel::from(packages)));
        }
        Err(e) => {
            warn!("Failed to enumerate UWP packages: {e}");
            window.set_uwp_picker_error(format!("Failed to load UWP applications: {e}").into());
        }
    }
    window.set_uwp_picker_loading(false);
}

fn add_selected(window: &MainWindow, controller: &SharedController) {
    let packages = window.get_uwp_package_list();
    let apps = packages
        .iter()
        .filter(|package| package.selected)
        .map(|package| {
            let app = UwpApp {
                id: Uuid::new_v4(),
                display_name: package.display_name.to_string(),
                package_family_name: package.package_family_name.to_string(),
                app_id: package.app_id.to_string(),
                enabled: true,
                icon_data: None,
            };
            (app.display_name.clone(), Ok(MonitoredApp::Uwp(app)))
        });
    app_list::add_apps(window, controller, apps);
}

fn select(packages: &ModelRc<UwpPackageListItem>, index: usize, selected: bool) {
    if let Some(package) = packages.row_data(index) {
        packages.set_row_data(
            index,
            UwpPackageListItem {
                selected,
                ..package
            },
        );
    }
}

fn select_all(packages: &ModelRc<UwpPackageListItem>, selected: bool) {
    for index in 0..packages.row_count() {
        select(packages, index, selected);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selection(packages: &ModelRc<UwpPackageListItem>) -> Vec<bool> {
        packages.iter().map(|package| package.selected).collect()
    }

    #[test]
    fn packages_are_selected_one_by_one_or_all_at_once() {
        let packages = ModelRc::new(VecModel::from(vec![UwpPackageListItem::default(); 3]));

        select(&packages, 1, true);
        select(&packages, 7, true);
        assert_eq!(selection(&packages), [false, true, false]);

        select_all(&packages, true);
        assert_eq!(selection(&packages), [true; 3]);

        select_all(&packages, false);
        assert_eq!(selection(&packages), [false; 3]);
    }
}
