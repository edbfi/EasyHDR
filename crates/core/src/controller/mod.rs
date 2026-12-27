//! Application logic: decides when HDR is on and keeps the GUI informed.

pub mod app_controller;
mod hdr_switch;

pub use app_controller::{AppController, AppState, ControllerHandle};
