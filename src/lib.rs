//! QuicMic library crate exposing the UI-agnostic `core` boundary.
//!
//! Internal subsystems (`audio`, `server`, `tls`, `update_check`) remain
//! private to the library so host adapters (the temporary terminal binary in
//! `src/main.rs` and the planned Tauri v2 desktop shell) interact exclusively
//! through `quicmic::core`.

mod audio;
pub mod core;
mod server;
mod tls;
mod update_check;
