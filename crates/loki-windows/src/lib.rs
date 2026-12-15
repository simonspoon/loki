//! Windows implementation of Loki desktop automation.
//!
//! The crate is empty off Windows so the workspace still builds on macOS.
//! Later subtasks add `window`, `uia`, `input` and `screenshot` modules.
#![cfg(windows)]

pub mod app;
mod driver;
pub mod input;

pub use driver::WindowsDriver;
