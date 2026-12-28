//! Automatic updates: from a new release on GitHub to the new version running.
//!
//! [`Updater`] goes through the steps on a thread of its own. It takes [`Command`]s and answers with
//! an [`UpdateStatus`]. `plan` decides which step comes next, from what is known about the newer
//! version (`offer`), when GitHub may be asked again (`schedule`) and what earlier sessions have
//! learned ([`Memory`]). Each step has a module of its own:
//!
//! - `release` finds the latest release.
//! - `download` fetches its executable, and `digest` checks that it is the right one.
//! - `probe` finds out whether it starts on this PC.
//! - `installation` swaps the executables, and puts the old one back if it has to.
//! - `record` remembers a swap until the new version has proved itself.
//! - `handover` leads from the old process to the new one, which finds out in `launch` what is left
//!   to be done.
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
mod handover;
mod http;
mod installation;
mod launch;
mod memory;
mod messages;
mod offer;
mod plan;
mod probe;
mod process;
mod record;
mod release;
mod schedule;
#[cfg(test)]
mod test_server;
#[cfg(test)]
mod test_swap;
mod updater;

pub use error::UpdateError;
pub use handover::hand_over;
pub use installation::Installation;
pub use launch::{Launch, Start};
pub use memory::{Memory, UpdateSettings};
pub use messages::{Command, UpdateStatus, UpdaterHandle};
pub use probe::answer_probe;
pub use release::ReleaseFeed;
pub use updater::Updater;
