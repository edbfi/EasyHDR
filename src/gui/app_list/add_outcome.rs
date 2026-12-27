//! What to tell the user after adding applications

/// Names of the applications by what happened to them, for failures with the reason
#[derive(Debug, Default)]
pub(super) struct AddOutcome {
    pub added: Vec<String>,
    pub already_listed: Vec<String>,
    pub failed: Vec<String>,
    /// Why the list is not on the disk
    pub not_saved: Option<String>,
}

impl AddOutcome {
    /// Whether anything went wrong
    pub fn is_failure(&self) -> bool {
        !self.failed.is_empty() || self.not_saved.is_some()
    }

    /// One line for each thing that happened, or `None` if nothing did
    pub fn summary(&self) -> Option<String> {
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

#[cfg(test)]
mod tests {
    use super::*;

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
