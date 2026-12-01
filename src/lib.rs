//! SlowMic library crate exposing the UI-agnostic `core` boundary.
//!
//! Internal subsystems (`audio`, `server`, `tls`, `update_check`) remain
//! private to the library so the Tauri v2 desktop shell interacts exclusively
//! through `slowmic::core`.

mod audio;
pub mod core;
mod server;
mod tls;
mod update_check;
