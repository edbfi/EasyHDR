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
use std::io::{self, Write};
use std::panic;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use time::macros::format_description;
use tracing::{error, warn};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::ParseError;
use tracing_subscriber::fmt::time::LocalTime;

/// The files of this process, once it logs
static LOG: Mutex<Option<RotatingFile>> = Mutex::new(None);

/// Dependencies only log errors. Their warnings are meant for developers, such as the one about
/// graphics performance that `wgpu` logs at every start.
const DEFAULT_FILTER: &str = "error,easyhdr=info";

/// Log to `app.log` in `log_dir` from now on, including panics.
///
/// The `RUST_LOG` environment variable overrides which levels are logged. Without access to the
/// files, the application runs all the same, but without a log.
///
/// Only one process may use `log_dir` at a time, see [`pause`].
pub fn init_logging(log_dir: &Path) {
    let (filter, mistake) = filter();
    // The offset tells the time zone, and which of two equal times came first when the clocks
    // are set back
    let time = LocalTime::new(format_description!(
        "[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:3] \
         [offset_hour sign:mandatory]:[offset_minute]"
    ));
    let result = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_timer(time)
        .with_ansi(false)
        .with_writer(|| Log)
        // Reporting a failed write can panic, and the panic hook would wait for the writer forever
        .log_internal_errors(false)
        .try_init();
    if result.is_err() {
        // Something else has set up logging already
        return;
    }
    *lock() = Some(RotatingFile::new(log_dir));

    log_panics();
    if let Some(e) = mistake {
        warn!("Using the default log levels, because RUST_LOG is invalid: {e}");
    }
}

/// Close the log and lose everything that is logged from now on, because another process is about
/// to use the files.
pub fn pause() {
    set_paused(true);
}

/// Continue the log after [`pause`]. The other process must have ended.
pub fn resume() {
    set_paused(false);
}

fn set_paused(is_paused: bool) {
    if let Some(log) = lock().as_mut() {
        log.set_paused(is_paused);
    }
}

fn lock() -> MutexGuard<'static, Option<RotatingFile>> {
    LOG.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes to [`LOG`]
struct Log;

impl Write for Log {
    fn write(&mut self, lines: &[u8]) -> io::Result<usize> {
        match lock().as_mut() {
            Some(log) => log.write(lines),
            None => Ok(lines.len()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What to log, and what is wrong with `RUST_LOG` if that cannot be used.
fn filter() -> (EnvFilter, Option<ParseError>) {
    let default = || EnvFilter::new(DEFAULT_FILTER);
    match env::var(EnvFilter::DEFAULT_ENV) {
        Ok(levels) if !levels.is_empty() => match EnvFilter::try_new(levels) {
            Ok(filter) => (filter, None),
            Err(e) => (default(), Some(e)),
        },
        _ => (default(), None),
    }
}

/// Nobody sees the standard error output of a Windows application.
fn log_panics() {
    let default_hook = panic::take_hook();
    panic::set_hook(Box::new(move |panic| {
        let thread = thread::current();
        let name = thread.name().unwrap_or("unnamed");
        let message = panic.payload_as_str().unwrap_or("unknown reason");
        let place = panic
            .location()
            .map_or_else(|| "an unknown place".to_string(), ToString::to_string);
        error!("Panic in thread '{name}' at {place}: {message}");
        default_hook(panic);
    }));
}
