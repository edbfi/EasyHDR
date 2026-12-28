//! The last thing that a failed start shows.

use easyhdr::hdr::HdrError;
use easyhdr::single_instance::SingleInstanceError;

/// Shows an error dialog and exits the application.
pub fn show_and_exit(message: &str) -> ! {
    cfg_select! {
        windows => {
            rfd::MessageDialog::new()
                .set_title("EasyHDR - Error")
                .set_description(message)
                .set_buttons(rfd::MessageButtons::Ok)
                .set_level(rfd::MessageLevel::Error)
                .show();
        }
        _ => { eprintln!("ERROR: {message}"); }
    }

    std::process::exit(1)
}

/// Why this instance does not start, and what to do about it.
pub fn single_instance_advice(error: &SingleInstanceError) -> String {
    match error {
        SingleInstanceError::AlreadyRunning => format!(
            "{error}.\n\n\
             Please close the existing instance before starting a new one.\n\n\
             Check the system tray for the EasyHDR icon."
        ),
        #[cfg(windows)]
        SingleInstanceError::Windows(e) => format!(
            "Failed to start EasyHDR:\n\n\
             A Windows API error occurred:\n\n{e}\n\n\
             Please ensure your Windows installation is up to date."
        ),
    }
}

/// Why the displays cannot be found, and what to do about it.
pub fn hdr_advice(error: &HdrError) -> String {
    format!(
        "Failed to initialize EasyHDR:\n\n\
         Unable to control HDR:\n\n{error}\n\n\
         Please ensure:\n\
         - Your display drivers are up to date\n\
         - HDR is enabled in Windows display settings\n\
         - Your display is properly connected"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_advice_includes_the_reason() {
        let advice = hdr_advice(&HdrError::Refused("rejected".into()));
        for part in ["\n\nrejected\n\n", "display drivers are up to date"] {
            assert!(advice.contains(part), "{advice}");
        }

        let advice = single_instance_advice(&SingleInstanceError::AlreadyRunning);
        assert!(advice.starts_with("Another instance of EasyHDR is already running.\n\n"));
    }
}
