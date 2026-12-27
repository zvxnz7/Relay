//! Portable controller operations shared by the Android and iOS applications.
//!
//! The platform owns the private identity's secure storage and native media UI.
//! This crate owns authenticated Relay connections and never opens a host endpoint.

pub mod controller;
mod ffi;
pub mod files;
pub mod session;
pub mod terminal;
pub mod wire;
