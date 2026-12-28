//! Sets up the log: what goes into it, and what a line looks like.
//!
//! # Levels
//!
//! - `error`: something that the user relies on does not work, and `EasyHDR` has given up on it.
//! - `warn`: something went wrong, but `EasyHDR` tries again or does without it.
//! - `info`: what `EasyHDR` does and why, above all why HDR is switched or not. A few lines for
//!   each thing that happens, and none that repeat while nothing does. This is the default.
//! - `debug`: the details for finding the cause of a problem, such as events, states and timings,
//!   and failures that are to be expected.
//! - `trace`: whatever repeats with every poll or check.
//!
//! An error is logged where it is handled. Code that returns it to its caller leaves that to them.

mod rotating_file;

use rotating_file::RotatingFile;
use std::env;
use std::panic;
use std::path::Path;
use std::sync::Mutex;
use std::thread;
use time::macros::format_description;
use tracing::{error, warn};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::time::LocalTime;

/// Dependencies only log errors. Their warnings are meant for developers, such as the one about
/// graphics performance that `wgpu` logs at every start.
const DEFAULT_FILTER: &str = "error,easyhdr=info";

/// Log to `app.log` in `log_dir` from now on, including panics.
///
/// The `RUST_LOG` environment variable overrides which levels are logged. Without access to the
/// files, the application runs all the same, but without a log.
///
/// Only one process may use `log_dir` at a time.
pub fn init_logging(log_dir: &Path) {
    let requested = EnvFilter::try_from_default_env();
    // It is also an error if the variable is not set
    let mistake = requested
        .as_ref()
        .err()
        .filter(|_| env::var_os(EnvFilter::DEFAULT_ENV).is_some())
        .map(ToString::to_string);

    // The offset tells the time zone, and which of two equal times came first when the clocks
    // are set back
    let time = LocalTime::new(format_description!(
        "[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:3] \
         [offset_hour sign:mandatory]:[offset_minute]"
    ));
    let result = tracing_subscriber::fmt()
        .with_env_filter(requested.unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER)))
        .with_timer(time)
        .with_ansi(false)
        .with_writer(Mutex::new(RotatingFile::new(log_dir)))
        .try_init();
    if let Err(e) = result {
        eprintln!("Failed to set up logging: {e}");
    }

    log_panics();
    if let Some(e) = mistake {
        warn!("Using the default log levels, because RUST_LOG is invalid: {e}");
    }
}

/// Nobody sees the standard error output of a Windows application.
fn log_panics() {
    let default_hook = panic::take_hook();
    panic::set_hook(Box::new(move |panic| {
        let thread = thread::current();
        let name = thread.name().unwrap_or("unnamed");
        let message = panic.payload_as_str().unwrap_or("unknown reason");
        // There always is one at the moment
        if let Some(location) = panic.location() {
            error!("Panic in thread '{name}' at {location}: {message}");
        }
        default_hook(panic);
    }));
}
