//! UI-agnostic QuicMic Core.
//!
//! Owns the application lifecycle, networking servers, audio output supervisor,
//! connection/pairing state, runtime settings, event broadcasting, and recent
//! log history. Host adapters (the temporary terminal adapter in `src/app/` and
//! the planned Tauri v2 desktop shell) interact exclusively through
//! `CoreRuntime`, `CoreHandle`, snapshots, and events.

mod config;
mod events;
mod i18n;
mod log_buffer;
mod network;
mod runtime;

pub use crate::update_check::{check_for_update, releases_url, UpdateCheckOutcome};
pub use config::{
    default_config_dir, default_config_path, resolve_core_config, AppearanceConfig, AudioConfig,
    CliOverrides, ConfigError, ConfigLoadResult, ConfigStore, ConfigUpdateResult, NetworkConfig,
    PersistentConfig, PersistentConfigPatch, RestartRequiredField, CURRENT_SCHEMA_VERSION,
    DEFAULT_GAIN, DEFAULT_GLASS_TRANSPARENCY, DEFAULT_LATENCY_THRESHOLD_MS, DEFAULT_NOISE_GATE_DB,
    DEFAULT_PORT, GLASS_TRANSPARENCY_MAX, GLASS_TRANSPARENCY_MIN,
};
pub use events::{
    noise_gate_db_to_linear, noise_gate_linear_to_db, AudioLevel, ClientTransport, CoreEvent,
    CoreLifecycle, CoreLogEntry, CoreLogLevel, CoreSettings, CoreSettingsUpdate, CoreSnapshot,
    CoreStats, UpdateInfo, NOISE_GATE_DB_MAX, NOISE_GATE_DB_MIN,
};
pub use i18n::{
    global_catalog, normalize_language_code, I18nCatalog, I18nError, Localizer, DEFAULT_LANGUAGE,
    FALLBACK_LANGUAGE,
};
pub use log_buffer::{CoreLogBuffer, CoreLogLayer, DEFAULT_LOG_CAPACITY};
pub use network::{detect_lan_ip, parse_ip_arg, url_host};
pub use runtime::{CoreConfig, CoreHandle, CoreRuntime};

/// List available audio output device names for host UI/CLI selection.
pub fn list_output_devices() -> Vec<String> {
    crate::audio::list_output_devices()
}
