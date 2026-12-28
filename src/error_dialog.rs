//! The last thing that a failed start shows.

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
