//! Windows implementation of Loki desktop automation.
//!
//! The crate is empty off Windows so the workspace still builds on macOS.
//! Later subtasks add `uia`, `input` and `screenshot` modules.
#![cfg(windows)]

pub mod app;
mod driver;
pub mod input;
mod screenshot;
mod uia;
mod window;

pub use driver::WindowsDriver;
