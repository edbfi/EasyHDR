//! Automatic updates: from a new release on GitHub to the new version running.
//!
//! [`Updater`] goes through the steps on a thread of its own, and leaves each of them to one
//! module:
//!
//! - `release` finds the latest release, and `schedule` says when to look again.
//! - `download` fetches its executable, and `digest` checks that it is the right one.
//! - `installation` swaps the executables, and puts the old one back if it has to.
//! - `record` remembers a swap until the new version has proved itself.
//! - `relaunch` hands over from the old process to the new one.
//!
//! The process can end at any moment without leaving the user without a working executable:
//!
//! 1. Everything is prepared in a directory next to the executable. It has to match the size and
//!    the digest that GitHub reports, and to start and answer, before anything is replaced.
//! 2. The old executable gets a second name, and the new one takes over the first in one step.
//! 3. The old process watches the new one start. If that fails, it puts the old version back. If
//!    the old process is gone by then, the new version does it itself after a few failed starts.

mod digest;
mod download;
mod error;
mod http;
mod installation;
mod record;
mod relaunch;
mod release;
mod schedule;
#[cfg(test)]
mod test_server;
mod updater;

pub use error::UpdateError;
pub use installation::Installation;
pub use relaunch::{Launch, Start, answer_probe, hand_over};
pub use release::ReleaseFeed;
pub use updater::{Command, UpdateStatus, Updater, UpdaterHandle};
