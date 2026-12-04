//! Core runtime ownership, asynchronous control handle, and graceful shutdown.
//!
//! `CoreRuntime` owns the HTTPS/WebSocket server, WebTransport server, audio
//! output supervisor, optional update-check task, and bounded event/log streams
//! without any dependency on terminal I/O or a GUI framework.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{broadcast, watch, Notify};
use tokio::task::JoinHandle;
use tracing::info;

use crate::{audio, server, tls, update_check};

use super::config::{
    AppearanceConfig, ConfigError, DEFAULT_GAIN, DEFAULT_GLASS_TRANSPARENCY,
    DEFAULT_LATENCY_THRESHOLD_MS, DEFAULT_NOISE_GATE_DB, DEFAULT_PORT, GLASS_TRANSPARENCY_MAX,
};
use super::events::{
    noise_gate_db_to_linear, AudioLevel, CoreEvent, CoreLifecycle, CoreLogEntry, CoreSettings,
    CoreSettingsUpdate, CoreSnapshot, CoreStats, UpdateInfo,
};
use super::i18n::{I18nError, Localizer, DEFAULT_LANGUAGE};
use super::log_buffer::CoreLogBuffer;
use super::network::{detect_lan_ip, url_host};

/// After shutdown is initiated, the HTTP API keeps replying 503 for this long
/// so a streaming client's ~1s liveness poll reliably observes the shutdown
/// before the process exits.
const SHUTDOWN_GRACE_PERIOD: Duration = Duration::from_millis(1200);
/// Maximum time to wait for both server tasks after initiating shutdown.
const SERVER_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);
/// Capacity of the Core event broadcast channel.
const CORE_EVENT_CAPACITY: usize = 256;
/// Cadence for optional VU meter level events when enabled by a visible UI.
const AUDIO_LEVEL_INTERVAL: Duration = Duration::from_millis(50);

/// UI-agnostic configuration used to start a `CoreRuntime`.
#[derive(Debug, Clone)]
pub struct CoreConfig {
    /// Port for both HTTPS (TCP) and WebTransport (UDP). Use `0` to let the OS
    /// pick an available ephemeral port (useful for automated tests).
    pub port: u16,
    /// Optional substring match for the audio output device name.
    pub device: Option<String>,
    /// Optional explicit LAN IP address (auto-detected when `None`).
    pub ip: Option<IpAddr>,
    /// Optional 6-digit pairing PIN (randomly generated when `None`).
    pub pin: Option<String>,
    /// Initial noise-gate threshold in dB (`-100.0` = disabled, `0.0` = max).
    pub noise_gate_db: f32,
    /// Initial linear gain multiplier (`1.0` = unity).
    pub gain: f32,
    /// Initial latency-recovery threshold in milliseconds (`50..=500`).
    pub latency_threshold_ms: u32,
    /// Run the best-effort background GitHub release check.
    pub enable_update_check: bool,
    /// Persistent desktop UI glass transparency percentage (`0..=100`).
    /// `0` = fully opaque; `100` = fully transparent.
    pub glass_transparency: u8,
    /// Initial active display language code (`"en"` or `"ko"`).
    pub language: String,
    /// Optional shared log buffer attached to the host's `tracing_subscriber`.
    pub log_buffer: Option<CoreLogBuffer>,
}

impl Default for CoreConfig {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            device: None,
            ip: None,
            pin: None,
            noise_gate_db: DEFAULT_NOISE_GATE_DB,
            gain: DEFAULT_GAIN,
            latency_threshold_ms: DEFAULT_LATENCY_THRESHOLD_MS,
            enable_update_check: false,
            glass_transparency: DEFAULT_GLASS_TRANSPARENCY,
            language: DEFAULT_LANGUAGE.to_string(),
            log_buffer: None,
        }
    }
}

/// Internal abstraction over the audio output supervisor so unit tests can
/// verify the complete Core lifecycle without requiring a virtual audio device.
trait AudioController: Send {
    fn device_switcher(&self) -> Arc<dyn Fn(Option<String>) + Send + Sync>;
    fn shutdown(self: Box<Self>) -> anyhow::Result<()>;
}

impl AudioController for audio::OutputSupervisorHandle {
    fn device_switcher(&self) -> Arc<dyn Fn(Option<String>) + Send + Sync> {
        audio::OutputSupervisorHandle::device_switcher(self)
    }

    fn shutdown(self: Box<Self>) -> anyhow::Result<()> {
        (*self).shutdown()
    }
}

type AudioStarter = Box<
    dyn FnOnce(
            Option<String>,
            Arc<audio::RingBuffer>,
            Arc<AtomicU32>,
            Arc<AtomicU32>,
            Arc<AtomicBool>,
            Arc<dyn Fn(bool) + Send + Sync>,
        ) -> anyhow::Result<Box<dyn AudioController>>
        + Send,
>;

struct CoreShared {
    stream: server::StreamState,
    url: String,
    qr_payload: String,
    lan_ip: String,
    port: u16,
    pairing_pin: String,
    cert_hash_base64: String,
    update_status: Arc<parking_lot::Mutex<Option<String>>>,
    log_buffer: CoreLogBuffer,
    event_tx: broadcast::Sender<CoreEvent>,
    lifecycle_rx: watch::Receiver<CoreLifecycle>,
    shutdown_cmd_tx: watch::Sender<bool>,
    vu_enabled: AtomicBool,
    vu_wake: Notify,
    last_vu_peak: AtomicU32,
    last_vu_rms: AtomicU32,
    glass_transparency: AtomicU8,
    localizer: Localizer,
    switch_output_device: Arc<dyn Fn(Option<String>) + Send + Sync>,
}

/// Thread-safe, clonable control handle for interacting with a running Core.
///
/// Designed to be stored by any host adapter (the temporary terminal adapter or
/// a future Tauri v2 desktop shell) without exposing internal server or audio
/// tasks. Dropping a `CoreHandle` never stops Core.
#[derive(Clone)]
pub struct CoreHandle {
    shared: Arc<CoreShared>,
}

impl CoreHandle {
    /// Return the current lifecycle state.
    pub fn lifecycle(&self) -> CoreLifecycle {
        *self.shared.lifecycle_rx.borrow()
    }

    /// Capture a complete, self-contained snapshot of the current Core state.
    ///
    /// Safe to call whenever a UI window opens or reopens after being hidden.
    pub fn snapshot(&self) -> CoreSnapshot {
        let stream = &self.shared.stream;
        let received = stream.packets_received.load(Ordering::Relaxed);
        let lost = stream.packets_lost.load(Ordering::Relaxed);
        let loss_pct = if received + lost > 0 {
            ((lost as f64) / ((received + lost) as f64) * 100.0 * 1000.0).round() / 1000.0
        } else {
            0.0
        };
        let buffer_level = stream.ring.len();
        let sample_rate = stream.source_sample_rate.load(Ordering::Relaxed).max(1);
        let buffer_ms = (buffer_level as u64 * 1000) / u64::from(sample_rate);

        let update_available = self
            .shared
            .update_status
            .lock()
            .clone()
            .map(|latest_version| UpdateInfo {
                latest_version,
                releases_url: update_check::releases_url(),
            });

        let audio_level = if self.shared.vu_enabled.load(Ordering::Relaxed) {
            AudioLevel {
                peak: f32::from_bits(self.shared.last_vu_peak.load(Ordering::Relaxed)),
                rms: f32::from_bits(self.shared.last_vu_rms.load(Ordering::Relaxed)),
            }
        } else {
            let raw_peak = stream.audio_peak.load(Ordering::Relaxed);
            AudioLevel {
                peak: (raw_peak as f32 / 32768.0).clamp(0.0, 1.0),
                rms: f32::from_bits(stream.audio_rms.load(Ordering::Relaxed)).clamp(0.0, 1.0),
            }
        };

        CoreSnapshot {
            lifecycle: self.lifecycle(),
            url: self.shared.url.clone(),
            qr_payload: self.shared.qr_payload.clone(),
            lan_ip: self.shared.lan_ip.clone(),
            port: self.shared.port,
            pairing_pin: self.shared.pairing_pin.clone(),
            cert_hash_base64: self.shared.cert_hash_base64.clone(),
            connected: stream.is_connected.load(Ordering::Relaxed),
            active_transport: stream.active_transport(),
            audio_device_ok: stream.device_ok.load(Ordering::Relaxed),
            source_sample_rate: sample_rate,
            settings: stream.current_settings(),
            appearance: self.appearance(),
            stats: CoreStats {
                packets_received: received,
                packets_lost: lost,
                loss_percent: loss_pct,
                buffer_level,
                buffer_ms,
                buffer_capacity: stream.ring.capacity(),
            },
            audio_level,
            update_available,
        }
    }

    /// Subscribe to live Core events (connections, settings, audio device,
    /// updates, logs, and optional VU meter ticks).
    pub fn subscribe_events(&self) -> broadcast::Receiver<CoreEvent> {
        self.shared.event_tx.subscribe()
    }

    /// Subscribe to lifecycle state transitions (`Running` -> `ShuttingDown` -> `Stopped`).
    pub fn subscribe_lifecycle(&self) -> watch::Receiver<CoreLifecycle> {
        self.shared.lifecycle_rx.clone()
    }

    /// Apply a partial runtime settings update, clamping/normalizing every value
    /// to the shared server/audio bounds and broadcasting `SettingsChanged`.
    pub fn update_settings(&self, update: CoreSettingsUpdate) -> CoreSettings {
        let stream = &self.shared.stream;

        if let Some(db) = update.noise_gate_db {
            let linear =
                noise_gate_db_to_linear(db).clamp(server::NOISE_GATE_MIN, server::NOISE_GATE_MAX);
            stream.noise_gate.store(linear.to_bits(), Ordering::Relaxed);
        } else if let Some(linear) = update.noise_gate_linear {
            let clamped = if linear.is_finite() {
                linear.clamp(server::NOISE_GATE_MIN, server::NOISE_GATE_MAX)
            } else {
                0.0
            };
            stream
                .noise_gate
                .store(clamped.to_bits(), Ordering::Relaxed);
        }

        if let Some(gain) = update.gain {
            let clamped = if gain.is_finite() {
                gain.clamp(server::GAIN_MIN, server::GAIN_MAX)
            } else {
                1.0
            };
            stream.gain.store(clamped.to_bits(), Ordering::Relaxed);
        }

        if let Some(lt) = update.latency_threshold_ms {
            let normalized = audio::normalize_latency_threshold(lt);
            stream
                .latency_threshold
                .store(normalized, Ordering::Relaxed);
        }

        let settings = stream.current_settings();
        let _ = self
            .shared
            .event_tx
            .send(CoreEvent::SettingsChanged { settings });
        settings
    }

    /// Enable or pause periodic `CoreEvent::AudioLevel` emissions.
    ///
    /// A future GUI/tray adapter enables this while its window/popover is
    /// visible and disables it when hidden so idle CPU/GPU usage stays minimal.
    pub fn set_audio_level_enabled(&self, enabled: bool) {
        let prev = self.shared.vu_enabled.swap(enabled, Ordering::Relaxed);
        if enabled && !prev {
            self.shared.vu_wake.notify_one();
        }
    }

    /// Retrieve recent structured logs retained by Core (oldest to newest).
    pub fn recent_logs(&self, limit: Option<usize>) -> Vec<CoreLogEntry> {
        self.shared.log_buffer.recent(limit)
    }

    /// Return the current appearance preferences (`glass_transparency` and `language`).
    pub fn appearance(&self) -> AppearanceConfig {
        AppearanceConfig {
            glass_transparency: self.shared.glass_transparency.load(Ordering::Relaxed),
            language: self.shared.localizer.language(),
        }
    }

    /// Update glass transparency (`0..=100`, where `0` = opaque and `100` = fully
    /// transparent) without touching platform window APIs directly.
    pub fn set_glass_transparency(&self, transparency: u8) -> Result<u8, ConfigError> {
        if transparency > GLASS_TRANSPARENCY_MAX {
            return Err(ConfigError::Validation {
                field: "appearance.glass_transparency",
                message: format!(
                    "must be between 0 and {GLASS_TRANSPARENCY_MAX} (got {transparency})"
                ),
            });
        }
        self.shared
            .glass_transparency
            .store(transparency, Ordering::Relaxed);
        let appearance = self.appearance();
        let _ = self
            .shared
            .event_tx
            .send(CoreEvent::AppearanceChanged { appearance });
        Ok(transparency)
    }

    /// Return the currently active normalized language code (e.g. `"en"`, `"ko"`).
    pub fn language(&self) -> String {
        self.shared.localizer.language()
    }

    /// Switch the active display language at runtime without restarting Core.
    pub fn set_language(&self, lang: &str) -> Result<String, I18nError> {
        let resolved = self.shared.localizer.set_language(lang)?;
        let _ = self.shared.event_tx.send(CoreEvent::LanguageChanged {
            language: resolved.clone(),
        });
        let _ = self.shared.event_tx.send(CoreEvent::AppearanceChanged {
            appearance: self.appearance(),
        });
        Ok(resolved)
    }

    /// List all supported localization language codes discovered in `locales/`.
    pub fn available_languages(&self) -> Vec<String> {
        self.shared.localizer.available_languages()
    }

    /// Look up a localized string for `key` using the active language.
    pub fn translate(&self, key: &str) -> String {
        self.shared.localizer.t(key)
    }

    /// Look up a localized string for `key` and substitute `{name}` placeholders.
    pub fn translate_with(&self, key: &str, params: &[(&str, &str)]) -> String {
        self.shared.localizer.t_with(key, params)
    }

    /// Export a complete key-value translation bundle (for a future Tauri frontend).
    pub fn translation_bundle(&self, lang: Option<&str>) -> BTreeMap<String, String> {
        self.shared.localizer.bundle(lang)
    }

    /// Request a graceful Core shutdown. Non-blocking and idempotent; safe to
    /// call from async tasks, UI commands, tray menu handlers, or Ctrl+C.
    pub fn request_shutdown(&self) {
        let _ = self.shared.shutdown_cmd_tx.send(true);
    }

    /// Switch the active audio output device without restarting Core or dropping clients.
    pub fn set_output_device(&self, device: Option<String>) {
        (self.shared.switch_output_device)(device);
    }

    /// Record a manually discovered newer release and notify subscribed UIs.
    pub fn set_update_available(&self, latest_version: String) {
        *self.shared.update_status.lock() = Some(latest_version.clone());
        let _ = self.shared.event_tx.send(CoreEvent::UpdateAvailable {
            info: UpdateInfo {
                latest_version,
                releases_url: update_check::releases_url(),
            },
        });
    }
}

/// Owns the running Core lifecycle task.
///
/// The host (terminal CLI or future Tauri application) owns `CoreRuntime` and
/// passes cloned `CoreHandle`s to UI/tray components. Closing a UI window drops
/// only UI subscribers — Core continues running until `request_shutdown()` or
/// `shutdown()` is invoked.
pub struct CoreRuntime {
    handle: CoreHandle,
    task: Option<JoinHandle<anyhow::Result<()>>>,
}

impl CoreRuntime {
    /// Start SlowMic Core using the real `cpal` audio output supervisor.
    ///
    /// Returns only after audio output, HTTPS (TCP), and WebTransport (UDP)
    /// have all completed initialization. On any startup failure, partial
    /// resources are cleaned up before returning `Err`.
    pub async fn start(config: CoreConfig) -> anyhow::Result<Self> {
        let starter: AudioStarter = Box::new(
            |device, ring, source_rate, threshold, device_ok, on_status| {
                let handle = audio::spawn_output_supervisor(
                    device,
                    ring,
                    source_rate,
                    threshold,
                    device_ok,
                    Some(on_status),
                )?;
                Ok(Box::new(handle))
            },
        );
        Self::start_with_audio(config, starter).await
    }

    async fn start_with_audio(
        config: CoreConfig,
        audio_starter: AudioStarter,
    ) -> anyhow::Result<Self> {
        // Install the ring-only rustls CryptoProvider once per process.
        if rustls::crypto::CryptoProvider::get_default().is_none() {
            let _ = rustls::crypto::ring::default_provider().install_default();
        }

        // Validate appearance/localization inputs before opening audio or sockets.
        if config.glass_transparency > GLASS_TRANSPARENCY_MAX {
            return Err(ConfigError::Validation {
                field: "appearance.glass_transparency",
                message: format!(
                    "must be between 0 and {GLASS_TRANSPARENCY_MAX} (got {})",
                    config.glass_transparency
                ),
            }
            .into());
        }
        let localizer = Localizer::new(&config.language)?;

        // Validate/generate pairing PIN early before opening audio or sockets.
        let pin = match config.pin {
            Some(pin) => {
                if pin.len() != 6 || !pin.bytes().all(|b| b.is_ascii_digit()) {
                    anyhow::bail!("--pin must be exactly 6 digits (0-9)");
                }
                pin
            }
            None => format!("{:06}", rand::random_range(0..1_000_000u32)),
        };

        // Detect or use the explicit LAN IP address.
        let lan_ip = match config.ip {
            Some(ip) => ip,
            None => detect_lan_ip()?,
        };

        let log_buffer = config.log_buffer.unwrap_or_default();
        let (event_tx, _) = broadcast::channel(CORE_EVENT_CAPACITY);
        log_buffer.attach_event_sender(event_tx.clone());

        // Create shared lock-free ring buffer and atomics.
        let ring = Arc::new(audio::RingBuffer::new(audio::RING_CAPACITY_SAMPLES));
        let is_connected = Arc::new(AtomicBool::new(false));
        let session_token: Arc<parking_lot::Mutex<Option<String>>> =
            Arc::new(parking_lot::Mutex::new(None));
        let noise_gate = Arc::new(AtomicU32::new(
            noise_gate_db_to_linear(config.noise_gate_db)
                .clamp(server::NOISE_GATE_MIN, server::NOISE_GATE_MAX)
                .to_bits(),
        ));
        let gain_clamped = if config.gain.is_finite() {
            config.gain.clamp(server::GAIN_MIN, server::GAIN_MAX)
        } else {
            1.0
        };
        let gain = Arc::new(AtomicU32::new(gain_clamped.to_bits()));
        let latency_threshold = Arc::new(AtomicU32::new(audio::normalize_latency_threshold(
            config.latency_threshold_ms,
        )));
        let packets_received = Arc::new(AtomicU64::new(0));
        let packets_lost = Arc::new(AtomicU64::new(0));
        let source_sample_rate = Arc::new(AtomicU32::new(48_000));
        let is_shutdown = Arc::new(AtomicBool::new(false));
        let device_ok = Arc::new(AtomicBool::new(false));
        let audio_peak = Arc::new(AtomicU32::new(0));
        let audio_rms = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        let active_transport = Arc::new(AtomicU8::new(0));
        let update_status: Arc<parking_lot::Mutex<Option<String>>> =
            Arc::new(parking_lot::Mutex::new(None));

        // Start audio output (supervised: auto-rebuilds if the device drops).
        let status_event_tx = event_tx.clone();
        let on_audio_status: Arc<dyn Fn(bool) + Send + Sync> = Arc::new(move |ok| {
            let _ = status_event_tx.send(CoreEvent::AudioDeviceStatusChanged { ok });
        });
        let audio_supervisor = match audio_starter(
            config.device.clone(),
            ring.clone(),
            source_sample_rate.clone(),
            latency_threshold.clone(),
            device_ok.clone(),
            on_audio_status,
        ) {
            Ok(supervisor) => supervisor,
            Err(err) => {
                log_buffer.detach_event_sender();
                return Err(err);
            }
        };

        let switch_output_device = audio_supervisor.device_switcher();

        // Generate in-memory ECDSA P-256 TLS identity.
        let (wt_identity, identity) = match tls::generate_identity(lan_ip) {
            Ok(pair) => pair,
            Err(err) => {
                let audio_res = audio_supervisor.shutdown();
                log_buffer.detach_event_sender();
                return Err(combine_startup_and_audio_error(err, audio_res));
            }
        };

        // Pre-bind HTTPS TCP listener so port conflicts fail before launching tasks
        // and port `0` resolves cleanly to the OS-assigned ephemeral port.
        let requested_addr = SocketAddr::new(lan_ip, config.port);
        let https_listener = match std::net::TcpListener::bind(requested_addr)
            .and_then(|l| l.set_nonblocking(true).map(|()| l))
        {
            Ok(listener) => listener,
            Err(err) => {
                let audio_res = audio_supervisor.shutdown();
                log_buffer.detach_event_sender();
                return Err(combine_startup_and_audio_error(err.into(), audio_res));
            }
        };
        let bound_port = match https_listener.local_addr() {
            Ok(addr) => addr.port(),
            Err(err) => {
                let audio_res = audio_supervisor.shutdown();
                log_buffer.detach_event_sender();
                return Err(combine_startup_and_audio_error(err.into(), audio_res));
            }
        };
        let bound_addr = SocketAddr::new(lan_ip, bound_port);

        let (cancel_tx, _) = tokio::sync::broadcast::channel(16);

        let stream_state = server::StreamState {
            ring,
            is_connected,
            session_token,
            noise_gate,
            gain,
            latency_threshold,
            packets_received,
            packets_lost,
            source_sample_rate,
            cancel_tx,
            is_shutdown,
            device_ok,
            audio_peak,
            audio_rms,
            active_transport,
            event_tx: Some(event_tx.clone()),
        };

        let app_state = server::AppState {
            stream: stream_state.clone(),
            tls_identity: identity.clone(),
            pairing_pin: pin.clone(),
            wt_port: bound_port,
            lan_ip: lan_ip.to_string(),
            pairing_throttle: Arc::new(parking_lot::Mutex::new(server::PairingThrottle::default())),
            update_status: update_status.clone(),
        };

        let router = server::build_router(app_state);
        let tls_config = match tls::build_rustls_config_async(&identity).await {
            Ok(cfg) => cfg,
            Err(err) => {
                let audio_res = audio_supervisor.shutdown();
                log_buffer.detach_event_sender();
                return Err(combine_startup_and_audio_error(err, audio_res));
            }
        };

        let axum_handle = axum_server::Handle::new();
        let (server_shutdown_tx, server_shutdown_rx) = watch::channel(false);
        let (https_ready_tx, https_ready_rx) = tokio::sync::oneshot::channel();
        let (wt_ready_tx, wt_ready_rx) = tokio::sync::oneshot::channel();

        let mut https_task = tokio::spawn(server::run_https_server(
            https_listener,
            router,
            tls_config,
            axum_handle.clone(),
            https_ready_tx,
        ));

        let mut wt_task = tokio::spawn(server::run_webtransport_server(
            wt_identity,
            bound_addr,
            stream_state.clone(),
            server_shutdown_rx,
            wt_ready_tx,
        ));

        // Do not report Core as started until both TCP and UDP listeners are ready.
        let startup_ready = tokio::try_join!(https_ready_rx, wt_ready_rx);
        let startup_result = match startup_ready {
            Ok((Ok(()), Ok(()))) => Ok(()),
            Ok((Err(error), _)) => Err(anyhow::anyhow!("HTTPS preparation failed: {error}")),
            Ok((_, Err(error))) => Err(anyhow::anyhow!("WebTransport preparation failed: {error}")),
            Err(error) => Err(anyhow::anyhow!(
                "A server task exited before reporting readiness: {error}"
            )),
        };

        if let Err(startup_error) = startup_result {
            stream_state.is_shutdown.store(true, Ordering::SeqCst);
            let _ = server_shutdown_tx.send(true);
            axum_handle.graceful_shutdown(Some(Duration::from_millis(200)));

            let cleanup = tokio::time::timeout(SERVER_SHUTDOWN_TIMEOUT, async {
                let _ = tokio::join!(&mut https_task, &mut wt_task);
            })
            .await;
            if cleanup.is_err() {
                https_task.abort();
                wt_task.abort();
                let _ = tokio::join!(&mut https_task, &mut wt_task);
            }

            let audio_res = audio_supervisor.shutdown();
            log_buffer.detach_event_sender();
            return Err(combine_startup_and_audio_error(startup_error, audio_res));
        }

        // Tracked optional background update check — cancelled cleanly on shutdown.
        let update_task = if config.enable_update_check {
            let slot = update_status.clone();
            let ev_tx = event_tx.clone();
            Some(tokio::spawn(async move {
                if let Some(tag) = update_check::latest_if_newer().await {
                    let releases_url = update_check::releases_url();
                    info!(
                        "A newer version {} is available (current {}). Releases: {}",
                        tag,
                        env!("CARGO_PKG_VERSION"),
                        releases_url
                    );
                    *slot.lock() = Some(tag.clone());
                    let _ = ev_tx.send(CoreEvent::UpdateAvailable {
                        info: UpdateInfo {
                            latest_version: tag,
                            releases_url,
                        },
                    });
                }
            }))
        } else {
            None
        };

        let url = format!("https://{}:{}", url_host(&lan_ip), bound_port);
        let qr_payload = format!("{url}#{pin}");
        let (lifecycle_tx, lifecycle_rx) = watch::channel(CoreLifecycle::Running);
        let (shutdown_cmd_tx, shutdown_cmd_rx) = watch::channel(false);

        let shared = Arc::new(CoreShared {
            stream: stream_state,
            url,
            qr_payload,
            lan_ip: lan_ip.to_string(),
            port: bound_port,
            pairing_pin: pin,
            cert_hash_base64: identity.cert_hash_base64,
            update_status,
            log_buffer,
            event_tx,
            lifecycle_rx,
            shutdown_cmd_tx,
            vu_enabled: AtomicBool::new(false),
            vu_wake: Notify::new(),
            last_vu_peak: AtomicU32::new(0.0f32.to_bits()),
            last_vu_rms: AtomicU32::new(0.0f32.to_bits()),
            glass_transparency: AtomicU8::new(config.glass_transparency),
            localizer,
            switch_output_device,
        });

        let handle = CoreHandle {
            shared: shared.clone(),
        };

        let task = tokio::spawn(run_core_supervisor(
            shared,
            https_task,
            wt_task,
            update_task,
            audio_supervisor,
            axum_handle,
            server_shutdown_tx,
            shutdown_cmd_rx,
            lifecycle_tx,
        ));

        Ok(Self {
            handle,
            task: Some(task),
        })
    }

    /// Return a clonable control handle to this running Core.
    pub fn handle(&self) -> CoreHandle {
        self.handle.clone()
    }

    /// Wait until Core stops (triggered either externally via
    /// `CoreHandle::request_shutdown()` or internally by an unexpected server
    /// exit) and return its final shutdown result.
    pub async fn wait(mut self) -> anyhow::Result<()> {
        match self.task.take() {
            Some(task) => task
                .await
                .map_err(|e| anyhow::anyhow!("Core supervisor task failed: {e}"))?,
            None => Ok(()),
        }
    }

    /// Request graceful shutdown and wait for Core to finish shutting down.
    pub async fn shutdown(self) -> anyhow::Result<()> {
        self.handle.request_shutdown();
        self.wait().await
    }
}

impl Drop for CoreRuntime {
    fn drop(&mut self) {
        // Ensure a dropped runtime never leaves servers or audio orphaned.
        if self.task.is_some() {
            self.handle.request_shutdown();
        }
    }
}

fn combine_startup_and_audio_error(
    startup_error: anyhow::Error,
    audio_result: anyhow::Result<()>,
) -> anyhow::Error {
    match audio_result {
        Ok(()) => startup_error,
        Err(audio_error) => {
            anyhow::anyhow!("{startup_error:#}; audio shutdown failed: {audio_error:#}")
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_core_supervisor(
    shared: Arc<CoreShared>,
    mut https_task: JoinHandle<anyhow::Result<()>>,
    mut wt_task: JoinHandle<anyhow::Result<()>>,
    mut update_task: Option<JoinHandle<()>>,
    audio_supervisor: Box<dyn AudioController>,
    axum_handle: axum_server::Handle<SocketAddr>,
    server_shutdown_tx: watch::Sender<bool>,
    mut shutdown_cmd_rx: watch::Receiver<bool>,
    lifecycle_tx: watch::Sender<CoreLifecycle>,
) -> anyhow::Result<()> {
    enum ShutdownTrigger {
        Requested,
        Https(ServerTaskResult),
        WebTransport(ServerTaskResult),
    }

    let mut vu_interval = tokio::time::interval(AUDIO_LEVEL_INTERVAL);
    vu_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let trigger = loop {
        if *shutdown_cmd_rx.borrow() {
            break ShutdownTrigger::Requested;
        }

        let vu_active = shared.vu_enabled.load(Ordering::Relaxed);

        tokio::select! {
            changed = shutdown_cmd_rx.changed() => {
                if changed.is_err() || *shutdown_cmd_rx.borrow() {
                    break ShutdownTrigger::Requested;
                }
            }
            result = &mut https_task => break ShutdownTrigger::Https(result),
            result = &mut wt_task => break ShutdownTrigger::WebTransport(result),
            _ = vu_interval.tick(), if vu_active => {
                let raw_peak = shared.stream.audio_peak.swap(0, Ordering::Relaxed);
                let raw_rms = shared.stream.audio_rms.swap(0.0f32.to_bits(), Ordering::Relaxed);
                let level = AudioLevel {
                    peak: (raw_peak as f32 / 32768.0).clamp(0.0, 1.0),
                    rms: f32::from_bits(raw_rms).clamp(0.0, 1.0),
                };
                shared.last_vu_peak.store(level.peak.to_bits(), Ordering::Relaxed);
                shared.last_vu_rms.store(level.rms.to_bits(), Ordering::Relaxed);
                let _ = shared.event_tx.send(CoreEvent::AudioLevel { level });
            }
            _ = shared.vu_wake.notified(), if !vu_active => {
                // Re-enter select with `vu_active == true` and reset interval
                // so the first sample is delivered cleanly.
                vu_interval.reset();
            }
        }
    };

    let _ = lifecycle_tx.send(CoreLifecycle::ShuttingDown);
    let _ = shared.event_tx.send(CoreEvent::LifecycleChanged {
        state: CoreLifecycle::ShuttingDown,
    });

    // Stop the optional update check task so no background task survives Core.
    if let Some(task) = update_task.take() {
        task.abort();
        let _ = task.await;
    }

    let had_client = shared.stream.is_connected.load(Ordering::SeqCst);

    // Reject new API requests and notify the active session immediately.
    shared.stream.is_shutdown.store(true, Ordering::SeqCst);
    let _ = shared.stream.cancel_tx.send(());

    // If HTTPS is still running, give the client time to observe HTTP 503.
    let https_exited_first = matches!(&trigger, ShutdownTrigger::Https(_));
    if had_client && !https_exited_first {
        tokio::time::sleep(SHUTDOWN_GRACE_PERIOD).await;
    }

    // Stop the WebTransport accept loop and close its endpoint.
    let _ = server_shutdown_tx.send(true);

    // Stop accepting new HTTPS connections and shut down gracefully.
    axum_handle.graceful_shutdown(Some(Duration::from_millis(200)));

    info!("Server shutdown initiated.");

    let (https_result, wt_result, unexpected_exit) = match trigger {
        ShutdownTrigger::Requested => (None, None, None),
        ShutdownTrigger::Https(result) => (
            Some(result),
            None,
            Some("HTTPS server exited unexpectedly."),
        ),
        ShutdownTrigger::WebTransport(result) => (
            None,
            Some(result),
            Some("WebTransport server exited unexpectedly."),
        ),
    };

    let server_result = collect_server_shutdown(
        https_task,
        wt_task,
        https_result,
        wt_result,
        unexpected_exit,
        SERVER_SHUTDOWN_TIMEOUT,
    )
    .await;

    // Always attempt audio shutdown, even if a server failed.
    let audio_result = audio_supervisor.shutdown();

    let _ = lifecycle_tx.send(CoreLifecycle::Stopped);
    let _ = shared.event_tx.send(CoreEvent::LifecycleChanged {
        state: CoreLifecycle::Stopped,
    });
    shared.log_buffer.detach_event_sender();

    match (server_result, audio_result) {
        (Ok(()), Ok(())) => {
            info!("Graceful shutdown complete. Exiting.");
            Ok(())
        }
        (Err(server_error), Ok(())) => Err(server_error),
        (Ok(()), Err(audio_error)) => Err(audio_error),
        (Err(server_error), Err(audio_error)) => {
            anyhow::bail!(
                "Server shutdown failed: {server_error:#}\nAudio shutdown failed: {audio_error:#}"
            );
        }
    }
}

type ServerTaskResult = Result<anyhow::Result<()>, tokio::task::JoinError>;

/// Wait for any remaining server tasks up to `timeout`, aborting only tasks
/// that have not completed, and aggregate every collected server/task error
/// without discarding earlier results when shutdown times out.
async fn collect_server_shutdown(
    mut https_task: JoinHandle<anyhow::Result<()>>,
    mut wt_task: JoinHandle<anyhow::Result<()>>,
    mut https_result: Option<ServerTaskResult>,
    mut wt_result: Option<ServerTaskResult>,
    unexpected_exit: Option<&'static str>,
    timeout: Duration,
) -> anyhow::Result<()> {
    let shutdown_wait = tokio::time::timeout(timeout, async {
        tokio::join!(
            async {
                if https_result.is_none() {
                    https_result = Some((&mut https_task).await);
                }
            },
            async {
                if wt_result.is_none() {
                    wt_result = Some((&mut wt_task).await);
                }
            },
        );
    })
    .await;

    let timed_out = shutdown_wait.is_err();
    if timed_out {
        if https_result.is_none() {
            https_task.abort();
        }
        if wt_result.is_none() {
            wt_task.abort();
        }
        tracing::warn!("Server shutdown timed out; abort requested for remaining server tasks.");
    }

    let mut server_errors = Vec::new();

    if let Some(name) = unexpected_exit {
        server_errors.push(name.to_string());
    }

    let record_result =
        |errors: &mut Vec<String>, name: &str, result: ServerTaskResult| match result {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                errors.push(format!("{name} server returned an error: {error:#}"));
            }
            Err(error) => {
                errors.push(format!("{name} server task failed: {error}"));
            }
        };

    if let Some(result) = https_result {
        record_result(&mut server_errors, "HTTPS", result);
    }

    if let Some(result) = wt_result {
        record_result(&mut server_errors, "WebTransport", result);
    }

    if timed_out {
        server_errors.push(format!(
            "Server shutdown exceeded the {} second deadline.",
            timeout.as_secs()
        ));
    }

    if server_errors.is_empty() {
        Ok(())
    } else {
        Err(anyhow::anyhow!(server_errors.join("\n")))
    }
}

#[cfg(test)]
mod tests {
    use super::{collect_server_shutdown, AudioController, AudioStarter, CoreConfig, CoreRuntime};
    use crate::core::events::{
        noise_gate_db_to_linear, CoreEvent, CoreLifecycle, CoreLogLevel, CoreSettingsUpdate,
    };
    use crate::core::log_buffer::CoreLogBuffer;
    use std::net::{IpAddr, Ipv4Addr, TcpListener};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    struct MockAudio {
        shutdown_called: Arc<AtomicBool>,
        device_ok: Arc<AtomicBool>,
        on_status: Arc<dyn Fn(bool) + Send + Sync>,
        switched_devices: Arc<parking_lot::Mutex<Vec<Option<String>>>>,
    }

    impl AudioController for MockAudio {
        fn device_switcher(&self) -> Arc<dyn Fn(Option<String>) + Send + Sync> {
            let switched = Arc::clone(&self.switched_devices);
            Arc::new(move |device| {
                switched.lock().push(device);
            })
        }

        fn shutdown(self: Box<Self>) -> anyhow::Result<()> {
            self.shutdown_called.store(true, Ordering::SeqCst);
            self.device_ok.store(false, Ordering::SeqCst);
            (self.on_status)(false);
            Ok(())
        }
    }

    fn mock_audio_starter_with_switches(
        init_count: Arc<AtomicUsize>,
        shutdown_called: Arc<AtomicBool>,
        fail_init: bool,
        switched_devices: Arc<parking_lot::Mutex<Vec<Option<String>>>>,
    ) -> AudioStarter {
        Box::new(
            move |_device,
                  _ring,
                  _sr,
                  _lt,
                  device_ok,
                  on_status|
                  -> anyhow::Result<Box<dyn AudioController>> {
                init_count.fetch_add(1, Ordering::SeqCst);
                if fail_init {
                    anyhow::bail!("mock audio device unavailable");
                }
                device_ok.store(true, Ordering::SeqCst);
                on_status(true);
                Ok(Box::new(MockAudio {
                    shutdown_called,
                    device_ok,
                    on_status,
                    switched_devices,
                }))
            },
        )
    }

    fn mock_audio_starter(
        init_count: Arc<AtomicUsize>,
        shutdown_called: Arc<AtomicBool>,
        fail_init: bool,
    ) -> AudioStarter {
        mock_audio_starter_with_switches(
            init_count,
            shutdown_called,
            fail_init,
            Arc::new(parking_lot::Mutex::new(Vec::new())),
        )
    }

    fn test_core_config(port: u16, log_buffer: Option<CoreLogBuffer>) -> CoreConfig {
        CoreConfig {
            port,
            device: None,
            ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            pin: Some("123456".to_string()),
            noise_gate_db: -50.0,
            gain: 1.0,
            latency_threshold_ms: 150,
            enable_update_check: false,
            log_buffer,
            ..Default::default()
        }
    }

    #[test]
    fn noise_gate_db_floor_disables_gate() {
        assert_eq!(noise_gate_db_to_linear(-100.0), 0.0);
        assert_eq!(noise_gate_db_to_linear(-250.0), 0.0);
        assert_eq!(noise_gate_db_to_linear(f32::NAN), 0.0);
    }

    #[test]
    fn noise_gate_db_max_is_unity() {
        assert!((noise_gate_db_to_linear(0.0) - 1.0).abs() < 1e-6);
        assert!((noise_gate_db_to_linear(12.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn noise_gate_db_converts_linearly() {
        assert!((noise_gate_db_to_linear(-6.0) - 0.5011872).abs() < 1e-4);
        assert!((noise_gate_db_to_linear(-20.0) - 0.1).abs() < 1e-5);
    }

    #[tokio::test]
    async fn core_start_rejects_invalid_pin_before_initializing_audio() {
        let init_count = Arc::new(AtomicUsize::new(0));
        let shutdown_called = Arc::new(AtomicBool::new(false));
        let mut cfg = test_core_config(0, None);
        cfg.pin = Some("123".to_string());

        let err = CoreRuntime::start_with_audio(
            cfg,
            mock_audio_starter(init_count.clone(), shutdown_called.clone(), false),
        )
        .await
        .err()
        .expect("invalid PIN must fail startup");

        assert!(err.to_string().contains("6 digits"));
        assert_eq!(init_count.load(Ordering::SeqCst), 0);
        assert!(!shutdown_called.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn core_start_propagates_audio_init_failure() {
        let init_count = Arc::new(AtomicUsize::new(0));
        let shutdown_called = Arc::new(AtomicBool::new(false));

        let err = CoreRuntime::start_with_audio(
            test_core_config(0, None),
            mock_audio_starter(init_count.clone(), shutdown_called.clone(), true),
        )
        .await
        .err()
        .expect("audio init failure must abort startup");

        assert!(err.to_string().contains("mock audio device unavailable"));
        assert_eq!(init_count.load(Ordering::SeqCst), 1);
        assert!(!shutdown_called.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn core_start_cleans_up_audio_when_port_is_already_bound() {
        let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = occupied.local_addr().unwrap().port();
        let init_count = Arc::new(AtomicUsize::new(0));
        let shutdown_called = Arc::new(AtomicBool::new(false));

        let res = CoreRuntime::start_with_audio(
            test_core_config(port, None),
            mock_audio_starter(init_count.clone(), shutdown_called.clone(), false),
        )
        .await;

        assert!(res.is_err(), "occupied port must fail startup");
        assert_eq!(init_count.load(Ordering::SeqCst), 1);
        assert!(
            shutdown_called.load(Ordering::SeqCst),
            "audio supervisor must be shut down on bind failure"
        );
        drop(occupied);
    }

    #[tokio::test]
    async fn core_lifecycle_snapshot_settings_events_vu_and_graceful_shutdown() {
        let init_count = Arc::new(AtomicUsize::new(0));
        let shutdown_called = Arc::new(AtomicBool::new(false));
        let log_buffer = CoreLogBuffer::new(16);

        let runtime = CoreRuntime::start_with_audio(
            test_core_config(0, Some(log_buffer.clone())),
            mock_audio_starter(init_count.clone(), shutdown_called.clone(), false),
        )
        .await
        .expect("Core should start on an ephemeral loopback port");

        assert_eq!(
            init_count.load(Ordering::SeqCst),
            1,
            "audio supervisor must initialize exactly once"
        );

        let handle = runtime.handle();
        let snap = handle.snapshot();
        assert_eq!(snap.lifecycle, CoreLifecycle::Running);
        assert_ne!(snap.port, 0);
        assert_eq!(snap.lan_ip, "127.0.0.1");
        assert_eq!(snap.pairing_pin, "123456");
        assert_eq!(snap.url, format!("https://127.0.0.1:{}", snap.port));
        assert_eq!(snap.qr_payload, format!("{}#123456", snap.url));
        assert!(!snap.cert_hash_base64.is_empty());
        assert!(!snap.connected);
        assert_eq!(snap.active_transport, None);
        assert!(snap.audio_device_ok);
        assert_eq!(snap.settings.latency_threshold_ms, 150);

        // Simulate a UI attaching, subscribing, then hiding/closing (dropping its receiver).
        {
            let _ui_events = handle.subscribe_events();
        }
        assert_eq!(
            handle.lifecycle(),
            CoreLifecycle::Running,
            "dropping UI event subscribers must never stop Core"
        );

        // Simulate UI reopening: re-subscribe and verify settings + log + VU events.
        let mut events = handle.subscribe_events();
        let mut lifecycle_rx = handle.subscribe_lifecycle();

        let updated = handle.update_settings(CoreSettingsUpdate {
            noise_gate_db: Some(-100.0),
            noise_gate_linear: None,
            gain: Some(99.0),
            latency_threshold_ms: Some(0),
        });
        assert_eq!(updated.noise_gate, 0.0);
        assert_eq!(updated.gain, crate::server::GAIN_MAX);
        assert_eq!(
            updated.latency_threshold_ms,
            crate::audio::LATENCY_THRESHOLD_MAX_MS
        );

        let ev = tokio::time::timeout(Duration::from_secs(1), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(ev, CoreEvent::SettingsChanged { settings } if settings == updated));

        // Verify log ring buffer capture and retrieval.
        log_buffer.push(CoreLogLevel::Info, "test".into(), "ui attached".into());
        assert_eq!(handle.recent_logs(Some(1)).len(), 1);
        let log_ev = tokio::time::timeout(Duration::from_secs(1), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(log_ev, CoreEvent::Log { entry } if entry.message == "ui attached"));

        // Enable VU meter streaming and verify an AudioLevel event arrives.
        handle.set_audio_level_enabled(true);
        runtime.handle.shared.stream.record_audio_level(16384, 0.5);
        let vu_ev = tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if let Ok(CoreEvent::AudioLevel { level }) = events.recv().await {
                    if level.peak > 0.0 {
                        return level;
                    }
                }
            }
        })
        .await
        .expect("enabled VU stream should emit AudioLevel event");
        assert!((vu_ev.peak - 0.5).abs() < 0.01);
        assert!((vu_ev.rms - 0.5).abs() < 0.01);
        handle.set_audio_level_enabled(false);

        // Idempotent shutdown requests.
        handle.request_shutdown();
        handle.request_shutdown();
        runtime
            .wait()
            .await
            .expect("graceful shutdown must succeed cleanly");

        assert_eq!(handle.lifecycle(), CoreLifecycle::Stopped);
        assert_eq!(*lifecycle_rx.borrow_and_update(), CoreLifecycle::Stopped);
        assert!(
            shutdown_called.load(Ordering::SeqCst),
            "audio supervisor must be shut down on Core stop"
        );
        assert!(!handle.snapshot().audio_device_ok);
    }

    #[tokio::test]
    async fn core_shutdown_releases_port_and_emits_lifecycle_and_device_events() {
        let init_count = Arc::new(AtomicUsize::new(0));
        let shutdown_called = Arc::new(AtomicBool::new(false));

        let runtime = CoreRuntime::start_with_audio(
            test_core_config(0, None),
            mock_audio_starter(init_count.clone(), shutdown_called.clone(), false),
        )
        .await
        .expect("Core should start on an ephemeral loopback port");

        let handle = runtime.handle();
        let port = handle.snapshot().port;
        let mut events = handle.subscribe_events();

        runtime
            .shutdown()
            .await
            .expect("explicit shutdown must complete cleanly");

        assert!(shutdown_called.load(Ordering::SeqCst));
        assert_eq!(handle.lifecycle(), CoreLifecycle::Stopped);

        // Collect all emitted events during shutdown and verify lifecycle + device transitions.
        let mut saw_shutting_down = false;
        let mut saw_device_down = false;
        let mut saw_stopped = false;
        while let Ok(ev) = events.try_recv() {
            match ev {
                CoreEvent::LifecycleChanged {
                    state: CoreLifecycle::ShuttingDown,
                } => saw_shutting_down = true,
                CoreEvent::AudioDeviceStatusChanged { ok: false } => saw_device_down = true,
                CoreEvent::LifecycleChanged {
                    state: CoreLifecycle::Stopped,
                } => saw_stopped = true,
                _ => {}
            }
        }
        assert!(saw_shutting_down, "expected ShuttingDown lifecycle event");
        assert!(saw_device_down, "expected AudioDeviceStatusChanged(false)");
        assert!(saw_stopped, "expected Stopped lifecycle event");

        // Verify the HTTPS TCP port was released cleanly and can be rebound immediately.
        let rebound = TcpListener::bind(("127.0.0.1", port));
        assert!(
            rebound.is_ok(),
            "TCP port {port} should be released after Core shutdown"
        );
    }

    #[tokio::test]
    async fn shutdown_preserves_https_error_when_wt_times_out() {
        let mut https_task = tokio::spawn(async {
            Err::<(), _>(anyhow::anyhow!("root io cause").context("https listener failed"))
        });
        let https_result = (&mut https_task).await;
        let wt_task = tokio::spawn(async {
            std::future::pending::<()>().await;
            Ok(())
        });

        let err = collect_server_shutdown(
            https_task,
            wt_task,
            Some(https_result),
            None,
            Some("HTTPS server exited unexpectedly."),
            Duration::from_millis(50),
        )
        .await
        .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("HTTPS server exited unexpectedly."));
        assert!(
            msg.contains("HTTPS server returned an error: https listener failed: root io cause")
        );
        assert!(msg.contains("Server shutdown exceeded"));
    }

    #[tokio::test]
    async fn shutdown_preserves_wt_panic_join_error_when_https_times_out() {
        let https_task = tokio::spawn(async {
            std::future::pending::<()>().await;
            Ok(())
        });
        let mut wt_task: tokio::task::JoinHandle<anyhow::Result<()>> = tokio::spawn(async {
            panic!("wt exploded");
        });
        let wt_result = (&mut wt_task).await;

        let err = collect_server_shutdown(
            https_task,
            wt_task,
            None,
            Some(wt_result),
            Some("WebTransport server exited unexpectedly."),
            Duration::from_millis(50),
        )
        .await
        .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("WebTransport server exited unexpectedly."));
        assert!(msg.contains("WebTransport server task failed:"));
        assert!(msg.contains("Server shutdown exceeded"));
    }

    #[tokio::test]
    async fn shutdown_signal_preserves_completed_server_error_when_other_times_out() {
        let https_task = tokio::spawn(async { Err(anyhow::anyhow!("https drain failed")) });
        let wt_task = tokio::spawn(async {
            std::future::pending::<()>().await;
            Ok(())
        });

        let err = collect_server_shutdown(
            https_task,
            wt_task,
            None,
            None,
            None,
            Duration::from_millis(50),
        )
        .await
        .unwrap_err();
        let msg = err.to_string();
        assert!(!msg.contains("exited unexpectedly"));
        assert!(msg.contains("HTTPS server returned an error: https drain failed"));
        assert!(msg.contains("Server shutdown exceeded"));
    }

    #[tokio::test]
    async fn shutdown_reports_unexpected_clean_exit_without_duplication() {
        let mut https_task = tokio::spawn(async { Ok(()) });
        let https_result = (&mut https_task).await;
        let wt_task = tokio::spawn(async { Ok(()) });

        let err = collect_server_shutdown(
            https_task,
            wt_task,
            Some(https_result),
            None,
            Some("HTTPS server exited unexpectedly."),
            Duration::from_millis(50),
        )
        .await
        .unwrap_err();
        assert_eq!(err.to_string(), "HTTPS server exited unexpectedly.");
    }

    #[tokio::test]
    async fn shutdown_signal_succeeds_when_both_servers_exit_cleanly() {
        let https_task = tokio::spawn(async { Ok(()) });
        let wt_task = tokio::spawn(async { Ok(()) });

        let res = collect_server_shutdown(
            https_task,
            wt_task,
            None,
            None,
            None,
            Duration::from_millis(50),
        )
        .await;
        assert!(res.is_ok());
    }

    #[tokio::test]
    async fn core_starts_with_default_persisted_config() {
        use crate::core::config::{resolve_core_config, ConfigStore};
        use std::sync::atomic::AtomicU64;

        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "slowmic-rt-default-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let path = dir.join("config.yaml");
        let store = ConfigStore::new(path);
        let loaded = store.load_or_default().unwrap();

        let mut cfg = resolve_core_config(&loaded.config, None).unwrap();
        cfg.port = 0;
        cfg.ip = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
        cfg.pin = Some("123456".to_string());
        cfg.enable_update_check = false;

        let init_count = Arc::new(AtomicUsize::new(0));
        let shutdown_called = Arc::new(AtomicBool::new(false));
        let runtime = CoreRuntime::start_with_audio(
            cfg,
            mock_audio_starter(init_count, shutdown_called.clone(), false),
        )
        .await
        .unwrap();

        let snap = runtime.handle().snapshot();
        assert_eq!(snap.appearance.glass_transparency, 30);
        assert_eq!(snap.appearance.language, "en");
        assert_eq!(runtime.handle().translate("settings.title"), "Settings");

        runtime.shutdown().await.unwrap();
        assert!(shutdown_called.load(Ordering::SeqCst));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn core_starts_with_persisted_yaml_settings() {
        use crate::core::config::{resolve_core_config, ConfigStore, PersistentConfig};
        use std::sync::atomic::AtomicU64;

        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "slowmic-rt-persisted-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let path = dir.join("config.yaml");
        let store = ConfigStore::new(path);

        let mut persisted = PersistentConfig::default();
        persisted.appearance.glass_transparency = 65;
        persisted.appearance.language = "ko".to_string();
        persisted.audio.gain = 2.0;
        persisted.audio.noise_gate_db = -40.0;
        persisted.audio.latency_threshold_ms = 220;
        store.save(&persisted).unwrap();

        let loaded = store.load_or_default().unwrap();
        let mut cfg = resolve_core_config(&loaded.config, None).unwrap();
        cfg.port = 0;
        cfg.ip = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
        cfg.pin = Some("123456".to_string());
        cfg.enable_update_check = false;

        let init_count = Arc::new(AtomicUsize::new(0));
        let shutdown_called = Arc::new(AtomicBool::new(false));
        let runtime = CoreRuntime::start_with_audio(
            cfg,
            mock_audio_starter(init_count, shutdown_called, false),
        )
        .await
        .unwrap();

        let handle = runtime.handle();
        let snap = handle.snapshot();
        assert_eq!(snap.appearance.glass_transparency, 65);
        assert_eq!(snap.appearance.language, "ko");
        assert!((snap.settings.gain - 2.0).abs() < 1e-6);
        assert!((snap.settings.noise_gate_db - (-40.0)).abs() < 0.05);
        assert_eq!(snap.settings.latency_threshold_ms, 220);
        assert_eq!(handle.translate("settings.title"), "설정");

        runtime.shutdown().await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn config_store_update_and_save_updates_live_core_and_persists() {
        use crate::core::config::{resolve_core_config, ConfigStore, PersistentConfigPatch};
        use std::sync::atomic::AtomicU64;

        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "slowmic-rt-update-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let path = dir.join("config.yaml");
        let store = ConfigStore::new(path);
        let initial = store.load_or_default().unwrap().config;

        let mut cfg = resolve_core_config(&initial, None).unwrap();
        cfg.port = 0;
        cfg.ip = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
        cfg.pin = Some("123456".to_string());
        cfg.enable_update_check = false;

        let init_count = Arc::new(AtomicUsize::new(0));
        let shutdown_called = Arc::new(AtomicBool::new(false));
        let runtime = CoreRuntime::start_with_audio(
            cfg,
            mock_audio_starter(init_count, shutdown_called, false),
        )
        .await
        .unwrap();
        let handle = runtime.handle();
        let mut events = handle.subscribe_events();

        let updated = store
            .update_and_save(
                &initial,
                &PersistentConfigPatch {
                    glass_transparency: Some(85),
                    language: Some("ko".to_string()),
                    gain: Some(1.75),
                    latency_threshold_ms: Some(180),
                    ..Default::default()
                },
                Some(&handle),
            )
            .unwrap();

        assert!(!updated.restart_required);
        assert_eq!(handle.appearance().glass_transparency, 85);
        assert_eq!(handle.language(), "ko");
        assert_eq!(handle.translate("settings.title"), "설정");
        assert!((handle.snapshot().settings.gain - 1.75).abs() < 1e-6);
        assert_eq!(handle.snapshot().settings.latency_threshold_ms, 180);

        let mut saw_lang = false;
        let mut saw_settings = false;
        while let Ok(ev) = events.try_recv() {
            match ev {
                CoreEvent::LanguageChanged { language } if language == "ko" => saw_lang = true,
                CoreEvent::SettingsChanged { settings } if settings.latency_threshold_ms == 180 => {
                    saw_settings = true;
                }
                _ => {}
            }
        }
        assert!(saw_lang, "expected LanguageChanged event");
        assert!(saw_settings, "expected SettingsChanged event");

        // Reload directly from disk to verify persistence.
        let reloaded = store.load_or_default().unwrap();
        assert_eq!(reloaded.config, updated.config);

        runtime.shutdown().await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn language_preference_survives_core_restart() {
        use crate::core::config::{resolve_core_config, ConfigStore, PersistentConfigPatch};
        use std::sync::atomic::AtomicU64;

        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "slowmic-rt-restart-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let path = dir.join("config.yaml");
        let store = ConfigStore::new(path);
        let initial = store.load_or_default().unwrap().config;

        let mut cfg1 = resolve_core_config(&initial, None).unwrap();
        cfg1.port = 0;
        cfg1.ip = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
        cfg1.pin = Some("123456".to_string());
        cfg1.enable_update_check = false;

        // First run: start with English, switch to Korean and persist, then shut down.
        let rt1 = CoreRuntime::start_with_audio(
            cfg1,
            mock_audio_starter(
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicBool::new(false)),
                false,
            ),
        )
        .await
        .unwrap();
        assert_eq!(rt1.handle().language(), "en");
        store
            .update_and_save(
                &initial,
                &PersistentConfigPatch {
                    language: Some("ko".to_string()),
                    ..Default::default()
                },
                Some(&rt1.handle()),
            )
            .unwrap();
        rt1.shutdown().await.unwrap();

        // Second run: reload from disk -> starts in Korean.
        let reloaded = store.load_or_default().unwrap().config;
        let mut cfg2 = resolve_core_config(&reloaded, None).unwrap();
        cfg2.port = 0;
        cfg2.ip = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
        cfg2.pin = Some("123456".to_string());
        cfg2.enable_update_check = false;

        let rt2 = CoreRuntime::start_with_audio(
            cfg2,
            mock_audio_starter(
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicBool::new(false)),
                false,
            ),
        )
        .await
        .unwrap();
        assert_eq!(rt2.handle().language(), "ko");
        assert_eq!(rt2.handle().translate("settings.title"), "설정");
        rt2.shutdown().await.unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn config_store_update_and_save_switches_output_device_live() {
        use crate::core::config::{resolve_core_config, ConfigStore, PersistentConfigPatch};
        use std::sync::atomic::AtomicU64;

        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "slowmic-rt-device-switch-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let path = dir.join("config.yaml");
        let store = ConfigStore::new(path);
        let initial = store.load_or_default().unwrap().config;

        let mut cfg = resolve_core_config(&initial, None).unwrap();
        cfg.port = 0;
        cfg.ip = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
        cfg.pin = Some("123456".to_string());
        cfg.enable_update_check = false;

        let switched_devices = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let runtime = CoreRuntime::start_with_audio(
            cfg,
            mock_audio_starter_with_switches(
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicBool::new(false)),
                false,
                Arc::clone(&switched_devices),
            ),
        )
        .await
        .unwrap();
        let handle = runtime.handle();

        let updated = store
            .update_and_save(
                &initial,
                &PersistentConfigPatch {
                    device: Some(Some("Studio Monitors".to_string())),
                    ..Default::default()
                },
                Some(&handle),
            )
            .unwrap();

        assert!(!updated.restart_required);
        assert!(updated.restart_fields.is_empty());
        assert_eq!(
            switched_devices.lock().as_slice(),
            &[Some("Studio Monitors".to_string())]
        );

        let cleared = store
            .update_and_save(
                &updated.config,
                &PersistentConfigPatch {
                    device: Some(None),
                    ..Default::default()
                },
                Some(&handle),
            )
            .unwrap();
        assert!(!cleared.restart_required);
        assert_eq!(
            switched_devices.lock().as_slice(),
            &[Some("Studio Monitors".to_string()), None]
        );

        runtime.shutdown().await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
