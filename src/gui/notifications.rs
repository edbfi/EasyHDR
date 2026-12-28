//! What the notifications of Windows say, and what a click on them does

use crate::{MainWindow, UpdateState, Updates};
use slint::ComponentHandle;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub subject: Subject,
    pub title: &'static str,
    /// May be empty
    pub text: String,
    pub picture: Option<Picture>,
    pub button: Option<Button>,
}

/// A notification takes the place of an earlier one about the same subject
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    Hdr,
    Displays,
    Update,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picture {
    Sun,
    Moon,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Download,
    Restart,
    OpenDownloadPage,
}

impl Button {
    const ALL: [Self; 3] = [Self::Download, Self::Restart, Self::OpenDownloadPage];

    #[cfg_attr(not(windows), allow(dead_code, reason = "only Windows has them"))]
    pub fn with_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|button| button.label() == label)
    }

    #[cfg_attr(not(windows), allow(dead_code, reason = "only Windows has them"))]
    pub fn label(self) -> &'static str {
        match self {
            Self::Download => "Download",
            Self::Restart => "Restart to update",
            Self::OpenDownloadPage => "Open download page",
        }
    }
}

impl Notification {
    /// `apps` has the names of the apps that HDR is on for
    pub(super) fn hdr(is_on: bool, apps: &str) -> Self {
        let (title, picture) = if is_on {
            ("HDR on", Picture::Sun)
        } else {
            ("HDR off", Picture::Moon)
        };
        Self {
            subject: Subject::Hdr,
            title,
            text: if is_on {
                apps.to_string()
            } else {
                String::new()
            },
            picture: Some(picture),
            button: None,
        }
    }

    pub(super) fn no_hdr_display() -> Self {
        let text = "EasyHDR starts working once you connect one.";
        Self::plain(Subject::Displays, "No HDR display", text)
    }

    pub(super) fn hdr_display_connected() -> Self {
        let text = "EasyHDR is ready.";
        Self::plain(Subject::Displays, "HDR display connected", text)
    }

    pub(super) fn update_available(version: &str) -> Self {
        Self {
            button: Some(Button::Download),
            ..Self::update("Update available", format!("Version {version}"))
        }
    }

    pub(super) fn update_to_download_by_hand(version: &str) -> Self {
        let text = format!("Version {version}. EasyHDR cannot write to its folder.");
        Self {
            button: Some(Button::OpenDownloadPage),
            ..Self::update("Update available", text)
        }
    }

    pub(super) fn update_ready(version: &str) -> Self {
        Self {
            button: Some(Button::Restart),
            ..Self::update("Update ready", format!("Version {version}"))
        }
    }

    pub(super) fn updated(version: &str) -> Self {
        Self::update("Update installed", format!("Version {version}"))
    }

    pub(super) fn update_failed(problem: String) -> Self {
        Self::update("Update failed", problem)
    }

    fn update(title: &'static str, text: String) -> Self {
        Self {
            text,
            ..Self::plain(Subject::Update, title, "")
        }
    }

    fn plain(subject: Subject, title: &'static str, text: &str) -> Self {
        Self {
            subject,
            title,
            text: text.to_string(),
            picture: None,
            button: None,
        }
    }
}

/// Do what the same button in the window does, or open the window if that is not possible any more.
/// `None` stands for a click beside the button.
#[cfg_attr(not(windows), allow(dead_code, reason = "only Windows has them"))]
pub(super) fn clicked(window: &MainWindow, button: Option<Button>) {
    let updates = window.global::<Updates>();
    match (button, updates.get_state()) {
        (Some(Button::Download), UpdateState::Available) => {
            updates.invoke_download();
            // Shows how far it is, and whether something goes wrong
            window.invoke_open();
        }
        (Some(Button::Restart), UpdateState::Ready) => updates.invoke_install(),
        (Some(Button::OpenDownloadPage), _) => updates.invoke_open_download_page(),
        _ => window.invoke_open(),
    }
}

#[cfg(test)]
mod tests;
