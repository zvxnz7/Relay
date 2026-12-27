//! Tauri commands, grouped by domain.
//!
//! Every command is registered in `lib.rs` and exposed to the frontend
//! through Tauri's invoke system. Commands never panic on expected failure
//! paths; they return `AppError` instead.

pub mod app;
pub mod background;
pub mod connections;
pub mod devices;
pub mod management;
pub mod native;
pub mod session;
pub mod shortcuts;
pub mod updates;
