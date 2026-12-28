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
    ToastActivatedEventArgs, ToastFailedEventArgs, ToastNotification, ToastNotificationManager,
};
use windows::core::{HSTRING, IInspectable, Interface, Ref, Result, h};

const GROUP: &HSTRING = h!("EasyHDR");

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
    failure_handler: i64,
}

impl Drop for Toast {
    fn drop(&mut self) {
        // Windows would keep some handles open for each one
        let removed = self
            .native
            .RemoveActivated(self.click_handler)
            .and_then(|()| self.native.RemoveFailed(self.failure_handler));
        if let Err(e) = removed {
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

    /// Take the notification about a subject back, because it is out of date.
    pub fn take_back(&self, subject: Subject) {
        // Forgotten first: nothing may be borrowed while Windows is at work, see `try_show`
        let Some(toast) = self
            .shown
            .borrow_mut()
            .extract_if(.., |toast| toast.subject == subject)
            .next()
        else {
            return;
        };
        drop(toast);
        let removed = ToastNotificationManager::History().and_then(|history| {
            history.RemoveGroupedTagWithId(tag(subject), GROUP, AppIdentity::id())
        });
        if let Err(e) = removed {
            debug!("Failed to take a notification back: {e}");
        }
    }

    /// Take all notifications back, because nothing can react to a click any more.
    pub fn clear(&self) {
        if !self.shown.take().is_empty() {
            clear_history();
        }
    }

    fn try_show(&self, notification: &Notification) -> Result<()> {
        if self.shown.borrow().is_empty() {
            if let Err(e) = self.identity.register() {
                warn!("Failed to tell Windows the name and the icon for notifications: {e}");
            }
            // Those of a session that did not end properly
            clear_history();
        }

        let picture = notification
            .picture
            .map(|picture| self.identity.picture(picture));
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(xml(notification, picture.as_deref())))?;
        let native = ToastNotification::CreateToastNotification(&document)?;
        native.SetGroup(GROUP)?;
        native.SetTag(tag(notification.subject))?;
        native.SetExpiresOnReboot(true)?;
        let toast = Toast {
            subject: notification.subject,
            click_handler: native.Activated(&self.click_handler())?,
            failure_handler: native.Failed(&failure_handler())?,
            native,
        };
        ToastNotificationManager::CreateToastNotifierWithId(AppIdentity::id())?
            .Show(&toast.native)?;

        // Borrowed only now, because Windows can pass on other messages in the meantime, such as
        // one that ends the app
        let mut shown = self.shown.borrow_mut();
        let replaced: Vec<_> = shown
            .extract_if(.., |other| other.subject == toast.subject)
            .collect();
        shown.push(toast);
        drop(shown);
        drop(replaced);
        Ok(())
    }

    /// Windows calls it on a thread of its own.
    fn click_handler(&self) -> TypedEventHandler<ToastNotification, IInspectable> {
        let window = self.window.clone();
        TypedEventHandler::new(move |_, arguments: Ref<IInspectable>| {
            let arguments = arguments.ok()?.cast::<ToastActivatedEventArgs>()?;
            let button = Button::with_label(&arguments.Arguments()?.to_string_lossy());
            let passed_on =
                window.upgrade_in_event_loop(move |window| notifications::clicked(&window, button));
            if let Err(e) = passed_on {
                warn!("Failed to react to a click on a notification: {e}");
            }
            Ok(())
        })
    }
}

/// Windows reports most problems only after a notification was handed over.
fn failure_handler() -> TypedEventHandler<ToastNotification, ToastFailedEventArgs> {
    TypedEventHandler::new(|_, failure: Ref<ToastFailedEventArgs>| {
        let reason = failure.ok()?.ErrorCode()?;
        warn!(
            "Windows could not show a notification: {}",
            reason.message()
        );
        Ok(())
    })
}

fn clear_history() {
    let cleared = ToastNotificationManager::History()
        .and_then(|history| history.ClearWithId(AppIdentity::id()));
    if let Err(e) = cleared {
        debug!("Failed to clear the notifications: {e}");
    }
}

/// Windows replaces a notification by another one with the same tag.
fn tag(subject: Subject) -> &'static HSTRING {
    match subject {
        Subject::Hdr => h!("hdr"),
        Subject::Displays => h!("displays"),
        Subject::Update => h!("update"),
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
            r#"<actions><action content="{0}" arguments="{0}"/></actions>"#,
            button.label()
        )
    });
    format!(
        r#"<toast launch="open"><visual><binding template="ToastGeneric">{content}</binding></visual>{actions}<audio silent="true"/></toast>"#
    )
}

/// The names of apps can have any characters, even those that XML has no way to write.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars().filter(|&character| is_in_xml(character)) {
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

fn is_in_xml(character: char) -> bool {
    !character.is_control() && !matches!(character, '\u{FFFE}' | '\u{FFFF}')
}

/// Only what has another meaning in a URL has to be replaced.
fn file_url(path: &Path) -> String {
    let path = path.to_string_lossy();
    let (mut url, path) = match path.strip_prefix(r"\\") {
        // On another computer, which takes the place of the host
        Some(shared) => ("file://".to_string(), shared),
        None => ("file:///".to_string(), &*path),
    };
    for character in path.chars() {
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
        for apps in [
            "",
            "Tom & Jerry's <\"Best\"> 100%",
            "a\u{0}b\u{1f}c\u{FFFF}",
        ] {
            let notification = Notification::hdr(true, apps);
            let xml = HSTRING::from(xml(&notification, Some(picture)));
            let document = XmlDocument::new().unwrap();
            document.LoadXml(&xml).unwrap();
            let shown = document.InnerText().unwrap().to_string_lossy();
            let readable: String = apps
                .chars()
                .filter(|&character| is_in_xml(character))
                .collect();
            assert_eq!(shown, format!("HDR on{readable}"));
        }
        let document = XmlDocument::new().unwrap();
        let with_button = xml(&Notification::update_ready("1.2.3"), None);
        document.LoadXml(&HSTRING::from(with_button)).unwrap();

        assert_eq!(
            file_url(picture),
            "file:///C:/Users/Æ & Ø %231/100 %25/日本/sun.png"
        );
        assert_eq!(
            file_url(Path::new(r"\\server\home\sun.png")),
            "file://server/home/sun.png"
        );
    }
}
