//! Puts the HDR state into words, for the window, the tray and notifications

use super::displays::is_on;
use easyhdr::config::MonitoredApp;
use easyhdr::hdr::DisplayState;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Status {
    pub headline: String,
    pub detail: String,
    /// The apps that HDR is on for, in as few words as possible
    pub reason: String,
}

impl Status {
    /// Everything there is to say, for tooltips and screen readers
    pub fn summary(&self, displays: &[DisplayState], hdr_on: bool) -> String {
        let displays = displays.iter().map(|display| {
            let mode = match (display.supports_hdr, is_on(display, hdr_on)) {
                (false, _) => "SDR",
                (true, false) => "HDR off",
                (true, true) => "HDR on",
            };
            format!(" {}: {mode}.", display.name)
        });
        format!(
            "{}. {}{}",
            self.headline,
            self.detail,
            displays.collect::<String>()
        )
    }
}

/// Describe whether HDR is on, and why
///
/// `running` holds the names of the monitored apps that are running.
pub(super) fn describe(
    hdr_on: bool,
    display_available: bool,
    running: &[&str],
    apps: &[MonitoredApp],
) -> Status {
    let headline = match (hdr_on, running) {
        (true, []) => "HDR is on".to_string(),
        (true, running) => format!("HDR is on for {}", join(running)),
        (false, _) if !display_available => "No HDR display connected".to_string(),
        (false, _) => "HDR is off".to_string(),
    };
    let detail = match (hdr_on, running) {
        (true, []) => "None of the apps in your list is running.".to_string(),
        (true, [_]) => "It switches off when you close it.".to_string(),
        (true, _) => "It switches off when you close all of them.".to_string(),
        (false, _) if !display_available => {
            "EasyHDR starts working as soon as you connect one.".to_string()
        }
        (false, []) if apps.is_empty() => {
            "Add an app, and HDR switches on while it runs.".to_string()
        }
        (false, []) if !apps.iter().any(MonitoredApp::is_enabled) => {
            "All apps in your list are switched off.".to_string()
        }
        (false, []) => "It switches on when one of your apps starts.".to_string(),
        (false, [name]) => format!("{name} is running, but HDR is switched off in Windows."),
        (false, running) => {
            format!(
                "{} are running, but HDR is switched off in Windows.",
                join(running)
            )
        }
    };
    let reason = match (hdr_on, running) {
        (false, _) | (true, []) => String::new(),
        (true, [name]) => format!("for {name}"),
        (true, [first, rest @ ..]) => format!("for {first} +{}", rest.len()),
    };
    Status {
        headline,
        detail,
        reason,
    }
}

fn join(names: &[&str]) -> String {
    match names {
        [first, second] => format!("{first} and {second}"),
        [first, rest @ ..] if !rest.is_empty() => format!("{first} and {} more apps", rest.len()),
        names => names.concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::test_support::{display, program};

    fn describe_with(hdr_on: bool, available: bool, running: &[&str]) -> (String, String) {
        let status = describe(hdr_on, available, running, &[program("Enshrouded")]);
        (status.headline, status.detail)
    }

    #[test]
    fn the_headline_names_the_apps_that_need_hdr() {
        let headline = |running: &[&str]| describe_with(true, true, running).0;
        assert_eq!(headline(&[]), "HDR is on");
        assert_eq!(headline(&["Enshrouded"]), "HDR is on for Enshrouded");
        assert_eq!(headline(&["A", "B"]), "HDR is on for A and B");
        assert_eq!(
            headline(&["A", "B", "C"]),
            "HDR is on for A and 2 more apps"
        );
    }

    #[test]
    fn the_reason_is_short() {
        let reason = |hdr_on, running: &[&str]| describe(hdr_on, true, running, &[]).reason;
        assert_eq!(reason(true, &[]), "");
        assert_eq!(reason(true, &["Enshrouded"]), "for Enshrouded");
        assert_eq!(reason(true, &["Enshrouded", "B", "C"]), "for Enshrouded +2");
        assert_eq!(reason(false, &["Enshrouded"]), "");
    }

    #[test]
    fn the_summary_covers_every_display() {
        let displays = [
            display("A", Some(true)),
            display("B", Some(false)),
            display("C", None),
        ];
        assert_eq!(
            describe(true, true, &["mpv"], &[]).summary(&displays, true),
            "HDR is on for mpv. It switches off when you close it. A: HDR on. B: HDR off. C: SDR."
        );
    }

    #[test]
    fn a_running_app_without_hdr_is_explained() {
        assert_eq!(
            describe_with(false, true, &["Enshrouded"]).1,
            "Enshrouded is running, but HDR is switched off in Windows."
        );
        assert_eq!(
            describe_with(false, true, &["A", "B"]).1,
            "A and B are running, but HDR is switched off in Windows."
        );
        assert_eq!(
            describe_with(false, false, &["Enshrouded"]).0,
            "No HDR display connected"
        );
    }

    #[test]
    fn the_detail_says_what_it_takes_to_switch_hdr_on() {
        let detail = |apps: &[MonitoredApp]| describe(false, true, &[], apps).detail;
        let mut disabled = program("Enshrouded");
        disabled.set_enabled(false);

        assert_eq!(
            detail(&[]),
            "Add an app, and HDR switches on while it runs."
        );
        assert_eq!(
            detail(&[disabled.clone()]),
            "All apps in your list are switched off."
        );
        assert_eq!(
            detail(&[disabled, program("mpv")]),
            "It switches on when one of your apps starts."
        );
    }
}
