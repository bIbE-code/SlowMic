//! UI-agnostic QuicMic Core.
//!
//! Owns the application lifecycle, networking servers, audio output supervisor,
//! connection/pairing state, runtime settings, event broadcasting, and recent
//! log history. Host adapters (the temporary terminal adapter in `src/app/` and
//! the planned Tauri v2 desktop shell) interact exclusively through
//! `CoreRuntime`, `CoreHandle`, snapshots, and events.

mod events;
mod log_buffer;
mod network;
mod runtime;

pub use events::{
    noise_gate_db_to_linear, noise_gate_linear_to_db, AudioLevel, ClientTransport, CoreEvent,
    CoreLifecycle, CoreLogEntry, CoreLogLevel, CoreSettings, CoreSettingsUpdate, CoreSnapshot,
    CoreStats, UpdateInfo, NOISE_GATE_DB_MAX, NOISE_GATE_DB_MIN,
};
pub use log_buffer::{CoreLogBuffer, CoreLogLayer, DEFAULT_LOG_CAPACITY};
pub use network::{detect_lan_ip, parse_ip_arg, url_host};
pub use runtime::{CoreConfig, CoreHandle, CoreRuntime};

/// List available audio output device names for host UI/CLI selection.
pub fn list_output_devices() -> Vec<String> {
    crate::audio::list_output_devices()
}
