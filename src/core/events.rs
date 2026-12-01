//! Public Core state snapshots, settings, events, and telemetry data types.
//!
//! All types in this module are pure, UI-agnostic Rust structs and enums with
//! `Serialize` support so any future adapter (such as Tauri v2) can expose them
//! directly without Core depending on any GUI framework.

use serde::Serialize;

use super::config::AppearanceConfig;

/// High-level lifecycle state of a running SlowMic Core instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CoreLifecycle {
    Running,
    ShuttingDown,
    Stopped,
}

/// Edition compiled into the binary (`lite` for zero-DSP passthrough, `standard`
/// for the future SLOW audio pipeline).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppEdition {
    Lite,
    Standard,
}

/// Compile-time capability flags exposed to the single shared desktop UI so
/// Lite hides SLOW-only controls without duplicating frontend code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AppCapabilities {
    pub slow_dsp: bool,
}

/// Build-time edition, display title, version, and capability metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BuildInfo {
    pub edition: AppEdition,
    pub display_name: &'static str,
    pub version: &'static str,
    pub capabilities: AppCapabilities,
}

impl BuildInfo {
    /// Construct build metadata for the given `slow` feature state.
    pub const fn for_slow_dsp(slow_dsp: bool) -> Self {
        if slow_dsp {
            Self {
                edition: AppEdition::Standard,
                display_name: "SlowMic",
                version: env!("CARGO_PKG_VERSION"),
                capabilities: AppCapabilities { slow_dsp: true },
            }
        } else {
            Self {
                edition: AppEdition::Lite,
                display_name: "SlowMic Lite",
                version: env!("CARGO_PKG_VERSION"),
                capabilities: AppCapabilities { slow_dsp: false },
            }
        }
    }

    /// Return build metadata matching the active compile-time `slow` feature.
    pub const fn current() -> Self {
        Self::for_slow_dsp(cfg!(feature = "slow"))
    }
}

/// Active transport protocol used by the connected client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientTransport {
    WebTransport,
    WebSocket,
}

impl ClientTransport {
    pub(crate) fn to_u8(self) -> u8 {
        match self {
            Self::WebTransport => 1,
            Self::WebSocket => 2,
        }
    }

    pub(crate) fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::WebTransport),
            2 => Some(Self::WebSocket),
            _ => None,
        }
    }
}

/// Runtime audio settings mirrored between Core, HTTP API, and UI adapters.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CoreSettings {
    /// Linear noise-gate amplitude (`0.0` = disabled, `1.0` = full scale).
    pub noise_gate: f32,
    /// Noise-gate threshold in dB (`-100.0` = disabled, `0.0` = max).
    pub noise_gate_db: f32,
    /// Linear gain multiplier (`1.0` = unity).
    pub gain: f32,
    /// Output buffer latency-recovery threshold in milliseconds (`50..=500`).
    pub latency_threshold_ms: u32,
}

/// Partial settings update accepted by `CoreHandle::update_settings`.
#[derive(Debug, Clone, Default)]
pub struct CoreSettingsUpdate {
    /// Update noise gate using dB (`-100.0..=0.0`, where `-100.0` disables the gate).
    pub noise_gate_db: Option<f32>,
    /// Update noise gate directly using linear amplitude (`0.0..=1.0`).
    /// Ignored if `noise_gate_db` is also provided.
    pub noise_gate_linear: Option<f32>,
    /// Linear gain multiplier (`0.1..=6.3`).
    pub gain: Option<f32>,
    /// Latency-recovery threshold in milliseconds (`50..=500`, legacy `0` -> `500`).
    pub latency_threshold_ms: Option<u32>,
}

/// Live stream telemetry snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CoreStats {
    pub packets_received: u64,
    pub packets_lost: u64,
    pub loss_percent: f64,
    pub buffer_level: usize,
    pub buffer_ms: u64,
    pub buffer_capacity: usize,
}

/// Normalized audio input level sample suitable for VU meter rendering.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct AudioLevel {
    /// Peak sample amplitude in `0.0..=1.0`.
    pub peak: f32,
    /// RMS amplitude in `0.0..=1.0`.
    pub rms: f32,
}

impl Default for AudioLevel {
    fn default() -> Self {
        Self {
            peak: 0.0,
            rms: 0.0,
        }
    }
}

/// Information about a newer SlowMic release discovered by the update check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateInfo {
    pub latest_version: String,
    pub releases_url: String,
}

/// Log severity level stored in the Core log ring buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CoreLogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

/// Structured log entry retained by Core for UI inspection and live streaming.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CoreLogEntry {
    /// Monotonic sequence number assigned by `CoreLogBuffer`.
    pub id: u64,
    /// Unix epoch timestamp in milliseconds.
    pub timestamp_ms: u64,
    pub level: CoreLogLevel,
    pub target: String,
    pub message: String,
}

/// Complete, self-contained state snapshot that a UI adapter can fetch on attach
/// or reopen without retaining any prior UI state.
#[derive(Debug, Clone, Serialize)]
pub struct CoreSnapshot {
    pub lifecycle: CoreLifecycle,
    pub url: String,
    pub qr_payload: String,
    pub lan_ip: String,
    pub port: u16,
    pub pairing_pin: String,
    pub cert_hash_base64: String,
    pub connected: bool,
    pub active_transport: Option<ClientTransport>,
    pub audio_device_ok: bool,
    pub source_sample_rate: u32,
    pub settings: CoreSettings,
    pub appearance: AppearanceConfig,
    pub stats: CoreStats,
    pub audio_level: AudioLevel,
    pub update_available: Option<UpdateInfo>,
}

/// Asynchronous event stream emitted by Core for UI adapters.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CoreEvent {
    LifecycleChanged {
        state: CoreLifecycle,
    },
    ClientPaired,
    ClientConnected {
        transport: ClientTransport,
        remote_addr: String,
        sample_rate: u32,
    },
    ClientDisconnected {
        transport: ClientTransport,
        packets_received: u64,
        packets_lost: u64,
    },
    ClientAudioState {
        reason: String,
    },
    SettingsChanged {
        settings: CoreSettings,
    },
    AppearanceChanged {
        appearance: AppearanceConfig,
    },
    LanguageChanged {
        language: String,
    },
    AudioDeviceStatusChanged {
        ok: bool,
    },
    AudioLevel {
        level: AudioLevel,
    },
    UpdateAvailable {
        info: UpdateInfo,
    },
    Log {
        entry: CoreLogEntry,
    },
}

/// Noise-gate threshold range accepted in dB (-100 dB disables the gate, 0 dB is max).
pub const NOISE_GATE_DB_MIN: f32 = -100.0;
pub const NOISE_GATE_DB_MAX: f32 = 0.0;

/// Convert a noise-gate threshold from dB to linear amplitude (`0.0..=1.0`).
/// `-100 dB` (or lower) maps to a hard `0.0` (gate disabled). Non-finite values
/// fall back to `0.0` so invalid input never propagates `NaN`.
pub fn noise_gate_db_to_linear(db: f32) -> f32 {
    if !db.is_finite() {
        return 0.0;
    }
    let db = db.clamp(NOISE_GATE_DB_MIN, NOISE_GATE_DB_MAX);
    if db <= NOISE_GATE_DB_MIN {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

/// Convert a linear noise-gate amplitude (`0.0..=1.0`) back to dB (`-100.0..=0.0`).
pub fn noise_gate_linear_to_db(linear: f32) -> f32 {
    if !linear.is_finite() || linear <= 0.0 {
        NOISE_GATE_DB_MIN
    } else {
        (20.0 * linear.log10()).clamp(NOISE_GATE_DB_MIN, NOISE_GATE_DB_MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::{AppCapabilities, AppEdition, BuildInfo};

    #[test]
    fn build_info_maps_lite_and_standard_editions() {
        let lite = BuildInfo::for_slow_dsp(false);
        assert_eq!(lite.edition, AppEdition::Lite);
        assert_eq!(lite.display_name, "SlowMic Lite");
        assert_eq!(lite.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(lite.capabilities, AppCapabilities { slow_dsp: false });

        let standard = BuildInfo::for_slow_dsp(true);
        assert_eq!(standard.edition, AppEdition::Standard);
        assert_eq!(standard.display_name, "SlowMic");
        assert_eq!(standard.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(standard.capabilities, AppCapabilities { slow_dsp: true });

        assert_eq!(
            BuildInfo::current(),
            BuildInfo::for_slow_dsp(cfg!(feature = "slow"))
        );
    }
}
