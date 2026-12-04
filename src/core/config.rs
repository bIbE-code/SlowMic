//! Persistent YAML configuration management for SlowMic Core.
//!
//! Owns the on-disk YAML schema, validation bounds, OS config directory
//! resolution (Windows `%APPDATA%\SlowMic\config.yaml`, Windows portable
//! `<exe_dir>\user\config.yaml` when a sibling `user/` directory exists, and
//! macOS `~/Library/Application Support/SlowMic/config.yaml`), schema
//! versioning and migration hooks, atomic saves, and `CoreConfig` resolution.
//!
//! Filesystem I/O lives strictly here — never on audio/network hot paths or
//! inside `run_core_supervisor`. Ephemeral secrets (session tokens, pairing
//! PINs, TLS private keys) are deliberately excluded from persistence.

use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Deserializer, Serialize};
use tracing::warn;

use crate::{audio, server};

use super::events::{NOISE_GATE_DB_MAX, NOISE_GATE_DB_MIN};
use super::i18n::{global_catalog, normalize_language_code, DEFAULT_LANGUAGE};
use super::log_buffer::CoreLogBuffer;
use super::network::parse_ip_arg;
use super::runtime::{CoreConfig, CoreHandle};

/// Current persistent YAML configuration schema version.
pub const CURRENT_SCHEMA_VERSION: u32 = 1;

/// Glass transparency bounds in percentage:
/// - `0`: fully opaque (solid background tint, maximum legibility)
/// - `100`: fully transparent (native desktop backdrop cleared)
pub const GLASS_TRANSPARENCY_MIN: u8 = 0;
pub const GLASS_TRANSPARENCY_MAX: u8 = 100;
pub const DEFAULT_GLASS_TRANSPARENCY: u8 = 30;

/// Default audio/network values matching the built-in Core defaults.
pub const DEFAULT_PORT: u16 = 8443;
pub const DEFAULT_NOISE_GATE_DB: f32 = -50.0;
pub const DEFAULT_GAIN: f32 = 1.0;
pub const DEFAULT_LATENCY_THRESHOLD_MS: u32 = 150;

const CONFIG_APP_DIR: &str = "SlowMic";
const CONFIG_FILE_NAME: &str = "config.yaml";
#[cfg(any(target_os = "windows", test))]
const PORTABLE_USER_DIR: &str = "user";

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Persistent UI appearance preferences stored for future desktop shells (e.g.
/// Tauri v2). Core validates and persists them without applying visual effects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    /// Window/popover glass transparency percentage (`0..=100`).
    /// `0` means fully opaque; `100` means fully transparent (native backdrop cleared).
    pub glass_transparency: u8,
    /// Preferred UI/application language code (`"en"` or `"ko"`).
    pub language: String,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            glass_transparency: DEFAULT_GLASS_TRANSPARENCY,
            language: DEFAULT_LANGUAGE.to_string(),
        }
    }
}

/// Persistent user-configurable audio settings matching the implemented Core
/// and client parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    /// Optional case-insensitive substring match for the output device name.
    /// `None` selects the platform default (`"CABLE Input"` on Windows,
    /// `"BlackHole"` on macOS).
    pub device: Option<String>,
    /// Noise-gate threshold in dB (`-100.0..=0.0`, where `-100.0` disables the gate).
    pub noise_gate_db: f32,
    /// Linear audio gain multiplier (`0.1..=6.3`, `1.0` = unity).
    pub gain: f32,
    /// Server output ring latency-recovery threshold in ms (`50..=500`).
    pub latency_threshold_ms: u32,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            device: None,
            noise_gate_db: DEFAULT_NOISE_GATE_DB,
            gain: DEFAULT_GAIN,
            latency_threshold_ms: DEFAULT_LATENCY_THRESHOLD_MS,
        }
    }
}

/// Persistent user-configurable network settings. Ephemeral pairing PINs,
/// session tokens, and TLS keys are never stored here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    /// Port used for both HTTPS (TCP) and WebTransport (UDP) (`1..=65535`).
    pub port: u16,
    /// Optional explicit LAN IP literal (`192.168.1.42`, `fe80::1`, or `[fe80::1]`).
    /// `None` enables automatic LAN IP detection at startup.
    pub bind_ip: Option<String>,
    /// Whether Core runs the best-effort startup check for a newer GitHub release.
    pub enable_update_check: bool,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            bind_ip: None,
            enable_update_check: false,
        }
    }
}

/// Complete persistent YAML configuration stored at `config.yaml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistentConfig {
    /// Explicit configuration schema version (`CURRENT_SCHEMA_VERSION = 1`).
    pub schema_version: u32,
    pub appearance: AppearanceConfig,
    pub audio: AudioConfig,
    pub network: NetworkConfig,
}

impl Default for PersistentConfig {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            appearance: AppearanceConfig::default(),
            audio: AudioConfig::default(),
            network: NetworkConfig::default(),
        }
    }
}

/// Deserialize an `Option<Option<T>>` field so JSON `null` becomes `Some(None)`
/// (explicitly clear/reset), while an omitted field remains `None` (unchanged).
fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

/// Partial update patch suitable for future Tauri settings commands.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct PersistentConfigPatch {
    pub glass_transparency: Option<u8>,
    pub language: Option<String>,
    /// `None` = unchanged, `Some(None)` = reset to platform default, `Some(Some(name))` = set explicit device.
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub device: Option<Option<String>>,
    pub noise_gate_db: Option<f32>,
    pub gain: Option<f32>,
    pub latency_threshold_ms: Option<u32>,
    pub port: Option<u16>,
    /// `None` = unchanged, `Some(None)` = auto-detect LAN IP, `Some(Some(ip))` = bind explicit IP.
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub bind_ip: Option<Option<String>>,
    pub enable_update_check: Option<bool>,
}

/// Settings categories whose change cannot be hot-reloaded on an active server
/// without restarting the affected subsystem or Core instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RestartRequiredField {
    /// Retained for schema/API compatibility; `audio.device` switches live without restart.
    AudioDevice,
    NetworkPort,
    NetworkBindIp,
    UpdateCheck,
}

/// Outcome returned after applying and persisting a configuration patch.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConfigUpdateResult {
    pub config: PersistentConfig,
    pub restart_required: bool,
    pub restart_fields: Vec<RestartRequiredField>,
}

/// Metadata returned when loading configuration at startup.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigLoadResult {
    pub config: PersistentConfig,
    pub path: PathBuf,
    /// `true` when an existing `config.yaml` was loaded; `false` when the file
    /// did not exist yet and built-in defaults were initialized in memory.
    pub existed: bool,
    /// Non-`None` when an older schema version was migrated in memory.
    pub migrated_from: Option<u32>,
    /// Dotted key paths of unknown YAML fields tolerated for forward compatibility.
    pub unknown_fields: Vec<String>,
}

/// Errors produced during configuration resolution, parsing, validation, or I/O.
#[derive(Debug)]
pub enum ConfigError {
    ConfigDirUnavailable(String),
    Io {
        path: PathBuf,
        action: &'static str,
        source: std::io::Error,
    },
    Parse {
        path: PathBuf,
        source: serde_yaml_ng::Error,
    },
    InvalidStructure {
        path: PathBuf,
        message: String,
    },
    UnsupportedSchemaVersion {
        path: PathBuf,
        found: u32,
        supported: u32,
    },
    Validation {
        field: &'static str,
        message: String,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ConfigDirUnavailable(reason) => {
                write!(f, "Could not resolve configuration directory: {reason}")
            }
            Self::Io {
                path,
                action,
                source,
            } => write!(f, "Failed to {action} '{}': {source}", path.display()),
            Self::Parse { path, source } => {
                write!(
                    f,
                    "Failed to parse YAML configuration '{}': {source}",
                    path.display()
                )
            }
            Self::InvalidStructure { path, message } => {
                write!(
                    f,
                    "Invalid YAML configuration structure in '{}': {message}",
                    path.display()
                )
            }
            Self::UnsupportedSchemaVersion {
                path,
                found,
                supported,
            } => write!(
                f,
                "Unsupported schema_version {found} in '{}' (supported: {supported})",
                path.display()
            ),
            Self::Validation { field, message } => {
                write!(f, "Invalid configuration value for '{field}': {message}")
            }
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Parse { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl PersistentConfig {
    /// Normalize derived fields (e.g. canonicalize language codes) and validate
    /// every user-configurable setting against SlowMic's documented ranges.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.schema_version != CURRENT_SCHEMA_VERSION {
            return Err(ConfigError::Validation {
                field: "schema_version",
                message: format!(
                    "expected {CURRENT_SCHEMA_VERSION}, got {}",
                    self.schema_version
                ),
            });
        }

        if !(GLASS_TRANSPARENCY_MIN..=GLASS_TRANSPARENCY_MAX)
            .contains(&self.appearance.glass_transparency)
        {
            return Err(ConfigError::Validation {
                field: "appearance.glass_transparency",
                message: format!(
                    "must be between {GLASS_TRANSPARENCY_MIN} and {GLASS_TRANSPARENCY_MAX} (got {})",
                    self.appearance.glass_transparency
                ),
            });
        }

        let catalog = global_catalog();
        if !catalog.is_supported(&self.appearance.language) {
            return Err(ConfigError::Validation {
                field: "appearance.language",
                message: format!(
                    "unsupported language '{}' (supported: {})",
                    self.appearance.language,
                    catalog.available_languages().join(", ")
                ),
            });
        }

        if let Some(ref device) = self.audio.device {
            if device.trim().is_empty() {
                return Err(ConfigError::Validation {
                    field: "audio.device",
                    message:
                        "device name cannot be empty or whitespace-only (use null for default)"
                            .to_string(),
                });
            }
        }

        if !self.audio.noise_gate_db.is_finite()
            || !(NOISE_GATE_DB_MIN..=NOISE_GATE_DB_MAX).contains(&self.audio.noise_gate_db)
        {
            return Err(ConfigError::Validation {
                field: "audio.noise_gate_db",
                message: format!(
                    "must be a finite number in {NOISE_GATE_DB_MIN}..={NOISE_GATE_DB_MAX} dB (got {})",
                    self.audio.noise_gate_db
                ),
            });
        }

        if !self.audio.gain.is_finite()
            || !(server::GAIN_MIN..=server::GAIN_MAX).contains(&self.audio.gain)
        {
            return Err(ConfigError::Validation {
                field: "audio.gain",
                message: format!(
                    "must be a finite number in {}..={} (got {})",
                    server::GAIN_MIN,
                    server::GAIN_MAX,
                    self.audio.gain
                ),
            });
        }

        if !(audio::LATENCY_THRESHOLD_MIN_MS..=audio::LATENCY_THRESHOLD_MAX_MS)
            .contains(&self.audio.latency_threshold_ms)
        {
            return Err(ConfigError::Validation {
                field: "audio.latency_threshold_ms",
                message: format!(
                    "must be in {}..={} ms (got {})",
                    audio::LATENCY_THRESHOLD_MIN_MS,
                    audio::LATENCY_THRESHOLD_MAX_MS,
                    self.audio.latency_threshold_ms
                ),
            });
        }

        if self.network.port == 0 {
            return Err(ConfigError::Validation {
                field: "network.port",
                message: "port must be between 1 and 65535 (cannot be 0)".to_string(),
            });
        }

        if let Some(ref raw_ip) = self.network.bind_ip {
            parse_ip_arg(raw_ip).map_err(|e| ConfigError::Validation {
                field: "network.bind_ip",
                message: e.to_string(),
            })?;
        }

        Ok(())
    }

    /// Apply a partial patch without mutating `self`, returning the validated new
    /// config and whether any modified field requires restarting Core.
    pub fn apply_patch(
        &self,
        patch: &PersistentConfigPatch,
    ) -> Result<ConfigUpdateResult, ConfigError> {
        let mut next = self.clone();

        if let Some(transparency) = patch.glass_transparency {
            next.appearance.glass_transparency = transparency;
        }
        if let Some(ref lang) = patch.language {
            next.appearance.language = normalize_language_code(lang);
        }
        if let Some(ref device) = patch.device {
            next.audio.device = device.clone();
        }
        if let Some(ng) = patch.noise_gate_db {
            next.audio.noise_gate_db = ng;
        }
        if let Some(gain) = patch.gain {
            next.audio.gain = gain;
        }
        if let Some(lt) = patch.latency_threshold_ms {
            next.audio.latency_threshold_ms = lt;
        }
        if let Some(port) = patch.port {
            next.network.port = port;
        }
        if let Some(ref bind_ip) = patch.bind_ip {
            next.network.bind_ip = bind_ip.clone();
        }
        if let Some(enable_update_check) = patch.enable_update_check {
            next.network.enable_update_check = enable_update_check;
        }

        next.validate()?;

        let mut restart_fields = Vec::new();
        if next.network.port != self.network.port {
            restart_fields.push(RestartRequiredField::NetworkPort);
        }
        if next.network.bind_ip != self.network.bind_ip {
            restart_fields.push(RestartRequiredField::NetworkBindIp);
        }
        if next.network.enable_update_check != self.network.enable_update_check {
            restart_fields.push(RestartRequiredField::UpdateCheck);
        }

        Ok(ConfigUpdateResult {
            config: next,
            restart_required: !restart_fields.is_empty(),
            restart_fields,
        })
    }
}

/// Detect whether Windows portable mode is active by checking for a sibling
/// `user/` directory next to the running executable.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn detect_windows_portable_dir(exe_path: Option<&Path>) -> Option<PathBuf> {
    let exe_dir = exe_path?.parent()?;
    let candidate = exe_dir.join(PORTABLE_USER_DIR);
    candidate.is_dir().then_some(candidate)
}

/// Resolve the Windows configuration directory (`%APPDATA%\SlowMic`).
#[cfg(any(target_os = "windows", test))]
pub(crate) fn resolve_windows_config_dir(appdata: Option<&OsStr>) -> Result<PathBuf, ConfigError> {
    let base = appdata
        .filter(|v| !v.is_empty())
        .ok_or_else(|| ConfigError::ConfigDirUnavailable("APPDATA is not set".to_string()))?;
    Ok(PathBuf::from(base).join(CONFIG_APP_DIR))
}

/// Resolve the Windows configuration directory, preferring `<exe_dir>\user`
/// when portable mode is active and falling back to `%APPDATA%\SlowMic`.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn resolve_windows_config_dir_with_exe(
    exe_path: Option<&Path>,
    appdata: Option<&OsStr>,
) -> Result<(PathBuf, bool), ConfigError> {
    if let Some(portable_dir) = detect_windows_portable_dir(exe_path) {
        return Ok((portable_dir, true));
    }
    resolve_windows_config_dir(appdata).map(|dir| (dir, false))
}

/// Resolve the macOS configuration directory (`$HOME/Library/Application Support/SlowMic`).
#[cfg(any(target_os = "macos", test))]
pub(crate) fn resolve_macos_config_dir(home: Option<&OsStr>) -> Result<PathBuf, ConfigError> {
    let base = home
        .filter(|v| !v.is_empty())
        .ok_or_else(|| ConfigError::ConfigDirUnavailable("HOME is not set".to_string()))?;
    Ok(PathBuf::from(base)
        .join("Library")
        .join("Application Support")
        .join(CONFIG_APP_DIR))
}

/// Return `true` when Windows portable mode (`<exe_dir>\user\`) is active.
/// Always `false` on macOS.
pub fn is_portable_mode() -> bool {
    #[cfg(target_os = "windows")]
    {
        detect_windows_portable_dir(std::env::current_exe().ok().as_deref()).is_some()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Return the OS-appropriate SlowMic configuration directory:
/// - Windows (portable): `<exe_dir>\user` when a sibling `user/` directory exists
/// - Windows (standard): `%APPDATA%\SlowMic`
/// - macOS: `~/Library/Application Support/SlowMic`
pub fn default_config_dir() -> Result<PathBuf, ConfigError> {
    #[cfg(target_os = "windows")]
    {
        resolve_windows_config_dir_with_exe(
            std::env::current_exe().ok().as_deref(),
            std::env::var_os("APPDATA").as_deref(),
        )
        .map(|(dir, _)| dir)
    }
    #[cfg(target_os = "macos")]
    {
        resolve_macos_config_dir(std::env::var_os("HOME").as_deref())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        compile_error!("SlowMic only supports Windows and macOS.");
    }
}

/// Return the default full path to `config.yaml`.
pub fn default_config_path() -> Result<PathBuf, ConfigError> {
    Ok(default_config_dir()?.join(CONFIG_FILE_NAME))
}

/// Owns loading and atomic YAML persistence for [`PersistentConfig`].
#[derive(Debug, Clone)]
pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn default_store() -> Result<Self, ConfigError> {
        Ok(Self::new(default_config_path()?))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Load and validate `config.yaml`, or initialize built-in defaults if the
    /// file does not exist yet.
    ///
    /// Never overwrites an existing file — if the YAML is malformed, structurally
    /// invalid, has an unsupported schema version, or contains out-of-range
    /// values, an error is returned while leaving the on-disk file untouched.
    pub fn load_or_default(&self) -> Result<ConfigLoadResult, ConfigError> {
        let raw = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(ConfigLoadResult {
                    config: PersistentConfig::default(),
                    path: self.path.clone(),
                    existed: false,
                    migrated_from: None,
                    unknown_fields: Vec::new(),
                });
            }
            Err(err) => {
                return Err(ConfigError::Io {
                    path: self.path.clone(),
                    action: "read configuration file",
                    source: err,
                });
            }
        };

        parse_yaml_str(&self.path, &raw)
    }

    /// Validate `config`, create parent directories if missing, and write YAML
    /// atomically via a temporary sibling file + `sync_all` + atomic replace.
    pub fn save(&self, config: &PersistentConfig) -> Result<(), ConfigError> {
        let mut normalized = config.clone();
        normalized.appearance.language = normalize_language_code(&normalized.appearance.language);
        normalized.validate()?;

        let body = serde_yaml_ng::to_string(&normalized).map_err(|source| ConfigError::Parse {
            path: self.path.clone(),
            source,
        })?;
        let rendered = format!(
            "# SlowMic persistent configuration (schema_version: {CURRENT_SCHEMA_VERSION})\n\
             # appearance.glass_transparency: 0 = fully opaque, 100 = fully transparent\n\
             {body}"
        );

        let parent = self.path.parent().ok_or_else(|| ConfigError::Io {
            path: self.path.clone(),
            action: "resolve configuration parent directory",
            source: std::io::Error::new(std::io::ErrorKind::InvalidInput, "path has no parent"),
        })?;
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|source| ConfigError::Io {
                path: parent.to_path_buf(),
                action: "create configuration directory",
                source,
            })?;
        }

        let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let file_name = self
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(CONFIG_FILE_NAME);
        let tmp_path = parent.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));

        let write_result = (|| -> Result<(), std::io::Error> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp_path)?;
            file.write_all(rendered.as_bytes())?;
            file.sync_all()?;
            drop(file);
            replace_file_atomically(&tmp_path, &self.path)?;
            Ok(())
        })();

        if let Err(source) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(ConfigError::Io {
                path: self.path.clone(),
                action: "save configuration file",
                source,
            });
        }

        Ok(())
    }

    /// Validate a partial update against `current`, atomically persist the new
    /// configuration to disk first, and then apply runtime-mutable changes to a
    /// running `CoreHandle` if supplied.
    pub fn update_and_save(
        &self,
        current: &PersistentConfig,
        patch: &PersistentConfigPatch,
        live_handle: Option<&CoreHandle>,
    ) -> Result<ConfigUpdateResult, ConfigError> {
        let result = current.apply_patch(patch)?;
        self.save(&result.config)?;

        if let Some(handle) = live_handle {
            if let Some(transparency) = patch.glass_transparency {
                let _ = handle.set_glass_transparency(transparency);
            }
            if let Some(ref lang) = patch.language {
                let _ = handle.set_language(lang);
            }
            if patch.noise_gate_db.is_some()
                || patch.gain.is_some()
                || patch.latency_threshold_ms.is_some()
            {
                handle.update_settings(super::events::CoreSettingsUpdate {
                    noise_gate_db: patch.noise_gate_db,
                    noise_gate_linear: None,
                    gain: patch.gain,
                    latency_threshold_ms: patch.latency_threshold_ms,
                });
            }
            if patch.device.is_some() && result.config.audio.device != current.audio.device {
                handle.set_output_device(result.config.audio.device.clone());
            }
        }

        Ok(result)
    }
}

fn replace_file_atomically(tmp_path: &Path, dest_path: &Path) -> std::io::Result<()> {
    #[cfg(not(windows))]
    {
        fs::rename(tmp_path, dest_path)
    }
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;

        const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
        const MOVEFILE_WRITE_THROUGH: u32 = 0x8;

        #[link(name = "kernel32")]
        extern "system" {
            fn MoveFileExW(
                lpExistingFileName: *const u16,
                lpNewFileName: *const u16,
                dwFlags: u32,
            ) -> i32;
        }

        fn to_wide(path: &Path) -> Vec<u16> {
            OsStr::new(path)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        }

        let src = to_wide(tmp_path);
        let dst = to_wide(dest_path);
        // SAFETY: Both `src` and `dst` are valid NUL-terminated UTF-16 buffers that outlive the call.
        let ok = unsafe {
            MoveFileExW(
                src.as_ptr(),
                dst.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

/// Parse and validate a YAML string without modifying disk state.
fn parse_yaml_str(path: &Path, raw: &str) -> Result<ConfigLoadResult, ConfigError> {
    let value: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(raw).map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source,
        })?;

    if value.is_null() {
        return Err(ConfigError::InvalidStructure {
            path: path.to_path_buf(),
            message: "configuration file is empty; expected a YAML mapping with schema_version"
                .to_string(),
        });
    }

    let Some(map) = value.as_mapping() else {
        return Err(ConfigError::InvalidStructure {
            path: path.to_path_buf(),
            message: "top-level YAML value must be a mapping".to_string(),
        });
    };

    let version_val = map
        .get(serde_yaml_ng::Value::String("schema_version".to_string()))
        .ok_or_else(|| ConfigError::InvalidStructure {
            path: path.to_path_buf(),
            message: format!(
                "missing required 'schema_version' field (expected {CURRENT_SCHEMA_VERSION})"
            ),
        })?;

    let raw_version = version_val
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| ConfigError::InvalidStructure {
            path: path.to_path_buf(),
            message: "'schema_version' must be a positive integer".to_string(),
        })?;

    let (migrated_value, migrated_from) = migrate_yaml_value(path, raw_version, value)?;
    let unknown_fields = collect_unknown_fields(&migrated_value);
    for field in &unknown_fields {
        warn!(field = %field, path = %path.display(), "Ignoring unknown configuration field");
    }

    let mut config: PersistentConfig =
        serde_yaml_ng::from_value(migrated_value).map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source,
        })?;
    config.appearance.language = normalize_language_code(&config.appearance.language);
    config.validate()?;

    Ok(ConfigLoadResult {
        config,
        path: path.to_path_buf(),
        existed: true,
        migrated_from,
        unknown_fields,
    })
}

/// Versioned schema migration hook.
///
/// Today `schema_version` `1` is the initial and only active version; older (`0`)
/// or newer (`> 1`) versions fail with explicit diagnostics while preserving
/// the user's file. Future versions plug step-by-step transforms into
/// `migrate_schema_step`.
fn migrate_yaml_value(
    path: &Path,
    found_version: u32,
    value: serde_yaml_ng::Value,
) -> Result<(serde_yaml_ng::Value, Option<u32>), ConfigError> {
    migrate_yaml_value_to(path, found_version, CURRENT_SCHEMA_VERSION, value)
}

fn migrate_yaml_value_to(
    path: &Path,
    found_version: u32,
    target_version: u32,
    mut value: serde_yaml_ng::Value,
) -> Result<(serde_yaml_ng::Value, Option<u32>), ConfigError> {
    if found_version == 0 || found_version > target_version {
        return Err(ConfigError::UnsupportedSchemaVersion {
            path: path.to_path_buf(),
            found: found_version,
            supported: target_version,
        });
    }
    if found_version == target_version {
        return Ok((value, None));
    }

    for current in found_version..target_version {
        value = migrate_schema_step(path, current, target_version, value)?;
    }

    Ok((value, Some(found_version)))
}

fn migrate_schema_step(
    path: &Path,
    from_version: u32,
    target_version: u32,
    _value: serde_yaml_ng::Value,
) -> Result<serde_yaml_ng::Value, ConfigError> {
    // Future step transforms (e.g. `1 => migrate_v1_to_v2(value)`) belong here.
    Err(ConfigError::UnsupportedSchemaVersion {
        path: path.to_path_buf(),
        found: from_version,
        supported: target_version,
    })
}

fn collect_unknown_fields(value: &serde_yaml_ng::Value) -> Vec<String> {
    let mut unknown = Vec::new();
    let Some(root) = value.as_mapping() else {
        return unknown;
    };

    for (key, child) in root {
        let key_str = key.as_str().unwrap_or("<non-string>");
        match key_str {
            "schema_version" => {}
            "appearance" => collect_unknown_nested(
                child,
                "appearance",
                &["glass_transparency", "language"],
                &mut unknown,
            ),
            "audio" => collect_unknown_nested(
                child,
                "audio",
                &["device", "noise_gate_db", "gain", "latency_threshold_ms"],
                &mut unknown,
            ),
            "network" => collect_unknown_nested(
                child,
                "network",
                &["port", "bind_ip", "enable_update_check"],
                &mut unknown,
            ),
            other => unknown.push(other.to_string()),
        }
    }
    unknown.sort();
    unknown
}

fn collect_unknown_nested(
    value: &serde_yaml_ng::Value,
    prefix: &str,
    known: &[&str],
    unknown: &mut Vec<String>,
) {
    let Some(map) = value.as_mapping() else {
        return;
    };
    for (key, _) in map {
        let key_str = key.as_str().unwrap_or("<non-string>");
        if !known.contains(&key_str) {
            unknown.push(format!("{prefix}.{key_str}"));
        }
    }
}

/// Resolve persisted YAML settings into a runtime [`CoreConfig`].
pub fn resolve_core_config(
    persisted: &PersistentConfig,
    log_buffer: Option<CoreLogBuffer>,
) -> anyhow::Result<CoreConfig> {
    persisted.validate()?;

    let ip = match persisted.network.bind_ip.as_deref() {
        Some(raw) => Some(parse_ip_arg(raw)?),
        None => None,
    };

    let language = global_catalog().resolve_language(&persisted.appearance.language)?;

    Ok(CoreConfig {
        port: persisted.network.port,
        device: persisted.audio.device.clone(),
        ip,
        pin: None,
        noise_gate_db: persisted.audio.noise_gate_db,
        gain: persisted.audio.gain,
        latency_threshold_ms: persisted.audio.latency_threshold_ms,
        enable_update_check: persisted.network.enable_update_check,
        glass_transparency: persisted.appearance.glass_transparency,
        language,
        log_buffer,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        detect_windows_portable_dir, is_portable_mode, migrate_yaml_value_to, parse_yaml_str,
        resolve_core_config, resolve_macos_config_dir, resolve_windows_config_dir,
        resolve_windows_config_dir_with_exe, ConfigError, ConfigStore, PersistentConfig,
        PersistentConfigPatch, RestartRequiredField, CONFIG_FILE_NAME, CURRENT_SCHEMA_VERSION,
        DEFAULT_GAIN, DEFAULT_GLASS_TRANSPARENCY, DEFAULT_LATENCY_THRESHOLD_MS,
        DEFAULT_NOISE_GATE_DB, DEFAULT_PORT,
    };
    use std::ffi::OsStr;
    use std::fs;
    use std::net::{IpAddr, Ipv4Addr};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "slowmic-config-test-{}-{}-{seq}",
                label,
                std::process::id()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &PathBuf {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn default_config_is_valid_and_matches_known_defaults() {
        let cfg = PersistentConfig::default();
        cfg.validate().expect("default config must validate");
        assert_eq!(cfg.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(
            cfg.appearance.glass_transparency,
            DEFAULT_GLASS_TRANSPARENCY
        );
        assert_eq!(cfg.appearance.language, "en");
        assert_eq!(cfg.audio.device, None);
        assert_eq!(cfg.audio.noise_gate_db, DEFAULT_NOISE_GATE_DB);
        assert_eq!(cfg.audio.gain, DEFAULT_GAIN);
        assert_eq!(cfg.audio.latency_threshold_ms, DEFAULT_LATENCY_THRESHOLD_MS);
        assert_eq!(cfg.network.port, DEFAULT_PORT);
        assert_eq!(cfg.network.bind_ip, None);
        assert!(!cfg.network.enable_update_check);
    }

    #[test]
    fn save_and_reload_roundtrip_preserves_all_fields() {
        let dir = TempDirGuard::new("roundtrip");
        let path = dir.path().join("nested").join("config.yaml");
        let store = ConfigStore::new(path.clone());

        let mut cfg = PersistentConfig::default();
        cfg.appearance.glass_transparency = 75;
        cfg.appearance.language = "ko".to_string();
        cfg.audio.device = Some("BlackHole 2ch".to_string());
        cfg.audio.noise_gate_db = -42.5;
        cfg.audio.gain = 2.25;
        cfg.audio.latency_threshold_ms = 220;
        cfg.network.port = 9443;
        cfg.network.bind_ip = Some("[fe80::1]".to_string());
        cfg.network.enable_update_check = true;

        store.save(&cfg).expect("save must succeed");
        assert!(path.exists());

        let loaded = store.load_or_default().expect("reload must succeed");
        assert!(loaded.existed);
        assert_eq!(loaded.migrated_from, None);
        assert!(loaded.unknown_fields.is_empty());
        assert_eq!(loaded.config, cfg);
    }

    #[test]
    fn missing_file_returns_defaults_without_creating_file() {
        let dir = TempDirGuard::new("missing");
        let path = dir.path().join("absent").join("config.yaml");
        let store = ConfigStore::new(path.clone());

        let loaded = store
            .load_or_default()
            .expect("missing file returns defaults");
        assert!(!loaded.existed);
        assert_eq!(loaded.config, PersistentConfig::default());
        assert!(
            !path.exists(),
            "loading missing config must not create file unexpectedly"
        );
    }

    #[test]
    fn malformed_yaml_fails_and_preserves_original_file() {
        let dir = TempDirGuard::new("malformed");
        let path = dir.path().join("config.yaml");
        let malformed = "schema_version: 1\nappearance:\n  glass_transparency: [\n";
        fs::write(&path, malformed).unwrap();

        let store = ConfigStore::new(path.clone());
        let err = store
            .load_or_default()
            .expect_err("malformed YAML must fail cleanly");
        assert!(matches!(err, ConfigError::Parse { .. }));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            malformed,
            "original malformed file must be preserved"
        );
    }

    #[test]
    fn invalid_glass_transparency_rejected_and_preserves_file() {
        let dir = TempDirGuard::new("transparency");
        let path = dir.path().join("config.yaml");

        for invalid_yaml in [
            "schema_version: 1\nappearance:\n  glass_transparency: 101\n",
            "schema_version: 1\nappearance:\n  glass_transparency: -1\n",
        ] {
            fs::write(&path, invalid_yaml).unwrap();
            let store = ConfigStore::new(path.clone());
            assert!(store.load_or_default().is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), invalid_yaml);
        }

        // Direct in-memory validation rejects > 100 too.
        let mut cfg = PersistentConfig::default();
        cfg.appearance.glass_transparency = 101;
        assert!(matches!(
            cfg.validate(),
            Err(ConfigError::Validation {
                field: "appearance.glass_transparency",
                ..
            })
        ));
    }

    #[test]
    fn invalid_audio_and_network_values_rejected() {
        type MutateCase = (&'static str, fn(&mut PersistentConfig));
        let cases: Vec<MutateCase> = vec![
            ("appearance.language", |c| {
                c.appearance.language = "fr".to_string()
            }),
            ("audio.device", |c| c.audio.device = Some("   ".to_string())),
            ("audio.noise_gate_db", |c| c.audio.noise_gate_db = f32::NAN),
            ("audio.noise_gate_db", |c| c.audio.noise_gate_db = 5.0),
            ("audio.gain", |c| c.audio.gain = 99.0),
            ("audio.gain", |c| c.audio.gain = 0.0),
            ("audio.latency_threshold_ms", |c| {
                c.audio.latency_threshold_ms = 0
            }),
            ("audio.latency_threshold_ms", |c| {
                c.audio.latency_threshold_ms = 501
            }),
            ("network.port", |c| c.network.port = 0),
            ("network.bind_ip", |c| {
                c.network.bind_ip = Some("not-an-ip".to_string())
            }),
        ];

        for (expected_field, mutate) in cases {
            let mut cfg = PersistentConfig::default();
            mutate(&mut cfg);
            let err = cfg.validate().expect_err("invalid field must be rejected");
            match err {
                ConfigError::Validation { field, .. } => assert_eq!(field, expected_field),
                other => panic!("unexpected error variant: {other:?}"),
            }
        }
    }

    #[test]
    fn unknown_fields_are_tolerated_and_reported() {
        let dir = TempDirGuard::new("unknown");
        let path = dir.path().join("config.yaml");
        let yaml = "\
schema_version: 1
future_top_level: true
appearance:
  glass_transparency: 40
  language: ko
  future_blur_radius: 16
audio:
  gain: 1.5
  future_agc: true
network:
  port: 8443
";
        fs::write(&path, yaml).unwrap();

        let loaded = ConfigStore::new(path).load_or_default().unwrap();
        assert_eq!(loaded.config.appearance.glass_transparency, 40);
        assert_eq!(loaded.config.appearance.language, "ko");
        assert_eq!(loaded.config.audio.gain, 1.5);
        assert_eq!(
            loaded.unknown_fields,
            vec![
                "appearance.future_blur_radius",
                "audio.future_agc",
                "future_top_level",
            ]
        );
    }

    #[test]
    fn schema_version_validation_and_migration_hook() {
        let path = PathBuf::from("config.yaml");

        // Missing schema_version -> explicit InvalidStructure.
        let err = parse_yaml_str(&path, "appearance:\n  language: ko\n").unwrap_err();
        assert!(matches!(err, ConfigError::InvalidStructure { .. }));

        // Unsupported version 0 or future version 99 -> UnsupportedSchemaVersion.
        for v in [0, 99] {
            let err = parse_yaml_str(&path, &format!("schema_version: {v}\n")).unwrap_err();
            assert!(matches!(
                err,
                ConfigError::UnsupportedSchemaVersion { found, supported: 1, .. } if found == v
            ));
        }

        // Migration helper reports unsupported step if target exceeds supported rules.
        let val: serde_yaml_ng::Value = serde_yaml_ng::from_str("schema_version: 1\n").unwrap();
        assert!(matches!(
            migrate_yaml_value_to(&path, 1, 2, val),
            Err(ConfigError::UnsupportedSchemaVersion { .. })
        ));
    }

    #[test]
    fn atomic_save_replaces_existing_file_without_leaving_temp_files() {
        let dir = TempDirGuard::new("atomic");
        let path = dir.path().join("config.yaml");
        let store = ConfigStore::new(path.clone());

        let first = PersistentConfig::default();
        store.save(&first).unwrap();

        let mut second = PersistentConfig::default();
        second.appearance.glass_transparency = 85;
        second.appearance.language = "ko".to_string();
        store.save(&second).unwrap();

        let loaded = store.load_or_default().unwrap();
        assert_eq!(loaded.config, second);

        // No temporary `.tmp.*` sibling files left behind.
        let entries: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["config.yaml"]);
    }

    #[test]
    fn resolve_core_config_maps_all_persisted_fields() {
        let mut persisted = PersistentConfig::default();
        persisted.appearance.glass_transparency = 60;
        persisted.appearance.language = "ko".to_string();
        persisted.audio.device = Some("YAML Device".to_string());
        persisted.audio.noise_gate_db = -35.0;
        persisted.audio.gain = 2.5;
        persisted.audio.latency_threshold_ms = 240;
        persisted.network.port = 9000;
        persisted.network.bind_ip = Some("127.0.0.1".to_string());
        persisted.network.enable_update_check = true;

        let resolved = resolve_core_config(&persisted, None).unwrap();
        assert_eq!(resolved.port, 9000);
        assert_eq!(resolved.device.as_deref(), Some("YAML Device"));
        assert_eq!(resolved.ip, Some(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert_eq!(resolved.pin, None);
        assert_eq!(resolved.noise_gate_db, -35.0);
        assert_eq!(resolved.gain, 2.5);
        assert_eq!(resolved.latency_threshold_ms, 240);
        assert!(resolved.enable_update_check);
        assert_eq!(resolved.glass_transparency, 60);
        assert_eq!(resolved.language, "ko");
    }

    #[test]
    fn config_dir_resolution_for_windows_and_macos() {
        let win = resolve_windows_config_dir(Some(OsStr::new(r"C:\Users\Alice\AppData\Roaming")))
            .unwrap();
        assert_eq!(
            win,
            PathBuf::from(r"C:\Users\Alice\AppData\Roaming").join("SlowMic")
        );
        assert!(resolve_windows_config_dir(None).is_err());

        let mac = resolve_macos_config_dir(Some(OsStr::new("/Users/alice"))).unwrap();
        assert_eq!(
            mac,
            PathBuf::from("/Users/alice/Library/Application Support/SlowMic")
        );
        assert!(resolve_macos_config_dir(Some(OsStr::new(""))).is_err());
    }

    #[test]
    fn patch_classifies_runtime_vs_restart_required_fields() {
        let base = PersistentConfig::default();

        // Runtime-mutable only (including audio output device hot-swap) -> restart_required = false.
        let runtime_only = base
            .apply_patch(&PersistentConfigPatch {
                glass_transparency: Some(80),
                language: Some("ko-KR".to_string()),
                device: Some(Some("BlackHole".to_string())),
                noise_gate_db: Some(-40.0),
                gain: Some(2.0),
                latency_threshold_ms: Some(120),
                ..Default::default()
            })
            .unwrap();
        assert!(!runtime_only.restart_required);
        assert!(runtime_only.restart_fields.is_empty());
        assert_eq!(runtime_only.config.appearance.language, "ko");
        assert_eq!(
            runtime_only.config.audio.device.as_deref(),
            Some("BlackHole")
        );

        // Changing port/bind_ip/update_check requires restart.
        let needs_restart = base
            .apply_patch(&PersistentConfigPatch {
                port: Some(9001),
                bind_ip: Some(Some("127.0.0.1".to_string())),
                enable_update_check: Some(true),
                ..Default::default()
            })
            .unwrap();
        assert!(needs_restart.restart_required);
        assert_eq!(
            needs_restart.restart_fields,
            vec![
                RestartRequiredField::NetworkPort,
                RestartRequiredField::NetworkBindIp,
                RestartRequiredField::UpdateCheck,
            ]
        );
    }

    #[test]
    fn patch_json_distinguishes_omitted_null_and_value() {
        let omitted: PersistentConfigPatch = serde_json::from_str("{}").unwrap();
        assert_eq!(omitted.device, None);
        assert_eq!(omitted.bind_ip, None);

        let cleared: PersistentConfigPatch =
            serde_json::from_str(r#"{"device": null, "bind_ip": null}"#).unwrap();
        assert_eq!(cleared.device, Some(None));
        assert_eq!(cleared.bind_ip, Some(None));

        let explicit: PersistentConfigPatch =
            serde_json::from_str(r#"{"device": "VB-Cable", "bind_ip": "192.168.1.50"}"#).unwrap();
        assert_eq!(explicit.device, Some(Some("VB-Cable".to_string())));
        assert_eq!(explicit.bind_ip, Some(Some("192.168.1.50".to_string())));

        let mut current = PersistentConfig::default();
        current.audio.device = Some("VB-Cable".to_string());
        current.network.bind_ip = Some("192.168.1.50".to_string());

        let unchanged = current.apply_patch(&omitted).unwrap();
        assert!(!unchanged.restart_required);
        assert_eq!(unchanged.config.audio.device.as_deref(), Some("VB-Cable"));
        assert_eq!(
            unchanged.config.network.bind_ip.as_deref(),
            Some("192.168.1.50")
        );

        let reset = current.apply_patch(&cleared).unwrap();
        assert!(reset.restart_required);
        assert_eq!(reset.config.audio.device, None);
        assert_eq!(reset.config.network.bind_ip, None);
        assert_eq!(
            reset.restart_fields,
            vec![RestartRequiredField::NetworkBindIp]
        );
    }

    #[test]
    fn windows_portable_mode_activates_when_sibling_user_dir_exists() {
        let dir = TempDirGuard::new("win-portable-on");
        let exe_path = dir.path().join("SlowMic-Lite.exe");
        let user_dir = dir.path().join("user");
        fs::create_dir_all(&user_dir).unwrap();

        assert_eq!(
            detect_windows_portable_dir(Some(&exe_path)).as_deref(),
            Some(user_dir.as_path())
        );

        // Portable mode succeeds even when APPDATA is unset or points elsewhere.
        let (resolved_no_appdata, portable_no_appdata) =
            resolve_windows_config_dir_with_exe(Some(&exe_path), None).unwrap();
        assert!(portable_no_appdata);
        assert_eq!(resolved_no_appdata, user_dir);

        let (resolved_with_appdata, portable_with_appdata) = resolve_windows_config_dir_with_exe(
            Some(&exe_path),
            Some(OsStr::new(r"C:\Users\Alice\AppData\Roaming")),
        )
        .unwrap();
        assert!(portable_with_appdata);
        assert_eq!(resolved_with_appdata, user_dir);
    }

    #[test]
    fn windows_portable_mode_falls_back_when_user_dir_absent_or_file() {
        let dir = TempDirGuard::new("win-portable-off");
        let exe_path = dir.path().join("SlowMic-Lite.exe");
        let appdata = dir.path().join("appdata");

        // Absent `user/` directory -> standard %APPDATA%\SlowMic.
        assert_eq!(detect_windows_portable_dir(Some(&exe_path)), None);
        let (resolved_absent, portable_absent) =
            resolve_windows_config_dir_with_exe(Some(&exe_path), Some(appdata.as_os_str()))
                .unwrap();
        assert!(!portable_absent);
        assert_eq!(resolved_absent, appdata.join("SlowMic"));

        // Plain file named `user` (not a directory) -> still falls back to %APPDATA%\SlowMic.
        fs::write(dir.path().join("user"), b"not-a-dir").unwrap();
        assert_eq!(detect_windows_portable_dir(Some(&exe_path)), None);
        let (resolved_file, portable_file) =
            resolve_windows_config_dir_with_exe(Some(&exe_path), Some(appdata.as_os_str()))
                .unwrap();
        assert!(!portable_file);
        assert_eq!(resolved_file, appdata.join("SlowMic"));

        // Missing exe_path -> falls back cleanly to %APPDATA%\SlowMic.
        let (resolved_no_exe, portable_no_exe) =
            resolve_windows_config_dir_with_exe(None, Some(appdata.as_os_str())).unwrap();
        assert!(!portable_no_exe);
        assert_eq!(resolved_no_exe, appdata.join("SlowMic"));
    }

    #[test]
    fn windows_portable_config_store_roundtrips_without_touching_appdata() {
        let dir = TempDirGuard::new("win-portable-roundtrip");
        let exe_path = dir.path().join("SlowMic-Lite.exe");
        let user_dir = dir.path().join("user");
        let appdata_dir = dir.path().join("appdata");
        fs::create_dir_all(&user_dir).unwrap();

        let (config_dir, is_portable) =
            resolve_windows_config_dir_with_exe(Some(&exe_path), Some(appdata_dir.as_os_str()))
                .unwrap();
        assert!(is_portable);

        let store = ConfigStore::new(config_dir.join(CONFIG_FILE_NAME));
        let mut cfg = PersistentConfig::default();
        cfg.appearance.language = "ko".to_string();
        cfg.network.port = 9443;
        store.save(&cfg).unwrap();

        assert!(user_dir.join("config.yaml").exists());
        assert!(!appdata_dir.join("SlowMic").exists());

        let reloaded = store.load_or_default().unwrap();
        assert!(reloaded.existed);
        assert_eq!(reloaded.config, cfg);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_is_never_portable_mode() {
        assert!(!is_portable_mode());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn non_windows_portable_mode_helper_compiles() {
        let _ = is_portable_mode();
    }
}
