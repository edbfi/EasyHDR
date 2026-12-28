//! Application logic: decides when HDR is on and keeps the GUI informed.

mod app_controller;
mod event;
mod hdr_switch;

pub use app_controller::{AppController, AppState};
pub use event::{AppEvent, ControllerHandle};
