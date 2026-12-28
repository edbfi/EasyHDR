//! Notifications of Windows, with the name and the icon of the app

use super::app_identity::AppIdentity;
use crate::MainWindow;
use crate::gui::notifications::{self, Button, Notification, Subject};
use slint::{ComponentHandle, Weak};
use std::cell::RefCell;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use tracing::{debug, warn};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{
    ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
};
use windows::core::{HSTRING, IInspectable, Interface, Ref, Result, h};

/// Shows notifications. Costs nothing until the first one.
///
/// Nothing depends on them, so a failure is logged and otherwise ignored.
pub struct Notifier {
    window: Weak<MainWindow>,
    identity: AppIdentity,
    /// The last one about each subject. There are none before Windows knows the app.
    shown: RefCell<Vec<Toast>>,
}

/// A notification that can still be clicked
struct Toast {
    subject: Subject,
    native: ToastNotification,
    click_handler: i64,
}

impl Drop for Toast {
    fn drop(&mut self) {
        // Windows would keep some handles open for each one
        if let Err(e) = self.native.RemoveActivated(self.click_handler) {
            debug!("Failed to forget a notification: {e}");
        }
    }
}

impl Notifier {
    /// `directory` is for the images, which Windows only reads from files.
    pub fn new(window: &MainWindow, directory: PathBuf) -> Self {
        Self {
            window: window.as_weak(),
            identity: AppIdentity::new(directory),
            shown: RefCell::default(),
        }
    }

    pub fn show(&self, notification: &Notification) {
        debug!("Showing a notification: {}", notification.title);
        if let Err(e) = self.try_show(notification) {
            warn!("Failed to show a notification: {e}");
        }
    }

    /// Take all notifications back, because nothing can react to a click any more.
    pub fn clear(&self) {
        if self.shown.take().is_empty() {
            return;
        }
        if let Err(e) = clear_history() {
            warn!("Failed to clear the notifications: {e}");
        }
    }

    fn try_show(&self, notification: &Notification) -> Result<()> {
        let mut shown = self.shown.borrow_mut();
        if shown.is_empty() {
            if let Err(e) = self.identity.register() {
                warn!("Failed to tell Windows the name and the icon for notifications: {e}");
            }
            // Those of a session that did not end properly
            clear_history()?;
        }

        let picture = notification
            .picture
            .map(|picture| self.identity.picture(picture));
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(xml(notification, picture.as_deref())))?;
        let native = ToastNotification::CreateToastNotification(&document)?;
        native.SetGroup(h!("EasyHDR"))?;
        native.SetTag(tag(notification.subject))?;
        native.SetExpiresOnReboot(true)?;
        let click_handler = native.Activated(&self.click_handler())?;
        let toast = Toast {
            subject: notification.subject,
            native,
            click_handler,
        };
        ToastNotificationManager::CreateToastNotifierWithId(AppIdentity::id())?
            .Show(&toast.native)?;

        shown.retain(|other| other.subject != toast.subject);
        shown.push(toast);
        Ok(())
    }

    /// Windows calls it on a thread of its own.
    fn click_handler(&self) -> TypedEventHandler<ToastNotification, IInspectable> {
        let window = self.window.clone();
        TypedEventHandler::new(move |_, arguments: Ref<IInspectable>| {
            let arguments = arguments.ok()?.cast::<ToastActivatedEventArgs>()?;
            let button = button(&arguments.Arguments()?.to_string_lossy());
            let passed_on =
                window.upgrade_in_event_loop(move |window| notifications::clicked(&window, button));
            if let Err(e) = passed_on {
                warn!("Failed to react to a click on a notification: {e}");
            }
            Ok(())
        })
    }
}

fn clear_history() -> Result<()> {
    ToastNotificationManager::History()?.ClearWithId(AppIdentity::id())
}

/// Windows replaces a notification by another one with the same tag.
fn tag(subject: Subject) -> &'static HSTRING {
    match subject {
        Subject::Hdr => h!("hdr"),
        Subject::Displays => h!("displays"),
        Subject::Update => h!("update"),
    }
}

/// The button that has these arguments, see [`arguments`]
fn button(name: &str) -> Option<Button> {
    [Button::Download, Button::Restart, Button::OpenDownloadPage]
        .into_iter()
        .find(|&button| arguments(button) == name)
}

fn arguments(button: Button) -> &'static str {
    match button {
        Button::Download => "download",
        Button::Restart => "restart",
        Button::OpenDownloadPage => "page",
    }
}

fn xml(notification: &Notification, picture: Option<&Path>) -> String {
    let mut content = String::new();
    if let Some(picture) = picture {
        let picture = escape(&file_url(picture));
        content += r#"<image placement="appLogoOverride" src=""#;
        content.extend([&picture, r#""/>"#]);
    }
    for text in [notification.title, &notification.text] {
        if !text.is_empty() {
            content.extend(["<text>", &escape(text), "</text>"]);
        }
    }
    let actions = notification.button.map_or_else(String::new, |button| {
        format!(
            r#"<actions><action content="{}" arguments="{}"/></actions>"#,
            button.label(),
            arguments(button)
        )
    });
    format!(
        r#"<toast launch="open"><visual><binding template="ToastGeneric">{content}</binding></visual>{actions}<audio silent="true"/></toast>"#
    )
}

/// The names of apps can have any characters, even those that XML has no way to write.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars().filter(|character| !character.is_control()) {
        match character {
            '&' => escaped += "&amp;",
            '<' => escaped += "&lt;",
            '>' => escaped += "&gt;",
            '"' => escaped += "&quot;",
            other => escaped.push(other),
        }
    }
    escaped
}

/// Only what has another meaning in a URL has to be replaced.
fn file_url(path: &Path) -> String {
    let mut url = "file:///".to_string();
    for character in path.to_string_lossy().chars() {
        match character {
            '\\' => url.push('/'),
            '%' | '#' | '?' => {
                // Writing to a string cannot fail
                let _ = write!(url, "%{:02X}", u32::from(character));
            }
            other => url.push(other),
        }
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notifications_are_valid_for_any_name_and_path() {
        let picture = Path::new(r"C:\Users\Æ & Ø #1\100 %\日本\sun.png");
        for apps in ["", "Tom & Jerry's <\"Best\"> 100%", "a\u{0}b\u{1f}c"] {
            let notification = Notification::hdr(true, apps);
            let xml = HSTRING::from(xml(&notification, Some(picture)));
            let document = XmlDocument::new().unwrap();
            document.LoadXml(&xml).unwrap();
            let shown = document.InnerText().unwrap().to_string_lossy();
            let readable: String = apps.chars().filter(|c| !c.is_control()).collect();
            assert_eq!(shown, format!("HDR on{readable}"));
        }
        assert_eq!(
            file_url(picture),
            "file:///C:/Users/Æ & Ø %231/100 %25/日本/sun.png"
        );
    }

    #[test]
    fn every_button_is_recognized() {
        for known in [Button::Download, Button::Restart, Button::OpenDownloadPage] {
            assert_eq!(button(arguments(known)), Some(known));
        }
        assert_eq!(button("open"), None);
    }
}
