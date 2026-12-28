//! Shows how far an update is, and passes on what the user wants to do about it

mod announcements;
mod content;

use super::exit::Exit;
use super::platform::Notifier;
use super::quiet::Quiet;
use super::{SharedLibrary, notice, platform, settings, with_window};
use crate::{MainWindow, UpdateState, Updates};
use announcements::{Announcer, Circumstances};
use content::Content;
use easyhdr::update::{Command, UpdateStatus, UpdaterHandle};
use slint::ComponentHandle;
use std::rc::Rc;
use tracing::warn;

const RELEASES_URL: &str = "https://github.com/edbfi/EasyHDR/releases";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Pass on what the user wants to do about an update
pub(super) fn connect(window: &MainWindow, updater: &UpdaterHandle) {
    let shown = window.global::<Updates>();
    shown.set_version(VERSION.into());
    shown.set_build_id(env!("GIT_COMMIT_SHA").into());

    let tell = |command| {
        let updater = updater.clone();
        with_window(window, move |window| {
            settings::clear_error(window);
            updater.send(command);
        })
    };
    shown.on_check(tell(Command::Check));
    shown.on_download(tell(Command::Download));
    let install = tell(Command::Install);
    shown.on_install(with_window(window, move |window| {
        // At once, because the updater may still be busy with a check
        window
            .global::<Updates>()
            .set_state(UpdateState::Installing);
        install();
    }));
    shown.on_open_download_page(with_window(window, |window| open(window, RELEASES_URL)));
    shown.on_open_release_notes(with_window(window, |window| {
        window.global::<Updates>().set_updated_to("".into());
        open(window, &format!("{RELEASES_URL}/tag/{VERSION}"));
    }));
}

/// Stop showing the answer to a check by the user. A failed update is still to be dealt with.
pub(super) fn forget_answer(window: &MainWindow) {
    let updates = window.global::<Updates>();
    let has_answer = match updates.get_state() {
        UpdateState::UpToDate => true,
        UpdateState::Failed => !updates.get_has_failed(),
        _ => false,
    };
    if has_answer {
        updates.set_state(UpdateState::Idle);
    }
}

fn open(window: &MainWindow, url: &str) {
    settings::clear_error(window);
    if let Err(e) = platform::open_url(url) {
        warn!("Failed to open {url}: {e}");
        // Either of them is in front
        let problem = format!("{url} could not be opened: {}", e.reason());
        settings::show_error(window, &problem);
        notice::show_error(window, &problem);
        if !window.window().is_visible() {
            // After a click on a notification
            window.invoke_open();
        }
    }
}

/// Shows how far an update is, and announces it if the window does not show it
pub(super) struct UpdateView {
    library: SharedLibrary,
    exit: Rc<Exit>,
    quiet: Rc<Quiet>,
    announcer: Announcer,
}

impl UpdateView {
    pub(super) fn new(
        library: &SharedLibrary,
        exit: &Rc<Exit>,
        notifier: &Rc<Notifier>,
        quiet: &Rc<Quiet>,
    ) -> Self {
        Self {
            library: library.clone(),
            exit: exit.clone(),
            quiet: quiet.clone(),
            announcer: Announcer::new(library, notifier),
        }
    }

    pub(super) fn show(&self, window: &MainWindow, status: &UpdateStatus) {
        match status {
            UpdateStatus::Installing { .. } => self.exit.installation_began(),
            UpdateStatus::Installed => return self.exit.installed(),
            // Whatever else comes after "installing" means that nothing was replaced
            _ if self.exit.installation_ended() => return,
            _ => {}
        }

        let updates = window.global::<Updates>();
        let before = updates.get_state();
        if let Some(content) = Content::of(status) {
            // The window may have said so before the updater
            let is_installing = content.state == UpdateState::Installing;
            if content.show(&updates) || is_installing {
                self.announcer.withdraw();
            }
        }
        if let UpdateStatus::Updated = status {
            updates.set_updated_to(VERSION.into());
        }

        let window_is_hidden = !window.window().is_visible();
        let circumstances = Circumstances {
            before,
            window_is_hidden,
            // Not looked up for every progress of a download
            installs_itself: window_is_hidden
                && matches!(status, UpdateStatus::Ready { version }
                    if self.installs_itself(&version.to_string())),
        };
        if let Some(notification) = announcements::due(status, circumstances) {
            self.announcer.announce(notification);
        }
    }

    fn installs_itself(&self, version: &str) -> bool {
        self.quiet.is_idle()
            && self.library.read(|config| {
                let preferences = &config.preferences;
                preferences.automatic_updates && preferences.broken_update != version
            })
    }
}

#[cfg(test)]
mod tests;
