//! Restartable Direction B lifecycle bridge between Tauri 2 and SlowMic Core.
//!
//! `CoreController` decouples the desktop shell lifetime from `CoreRuntime`:
//! - Core can be started, stopped, and restarted repeatedly inside one process.
//! - A single `tokio::sync::Mutex<CoreSlot>` serializes `start_core`,
//!   `stop_core`, `restart_core`, and `shutdown_for_exit` across `.await` points
//!   without ever holding a synchronous mutex across an `.await`.
//! - Each active Core owns a single `CoreEvent` bridge task that is canceled and
//!   joined before starting a new Core generation, preventing duplicate events
//!   or leaked tasks.
//! - Full application exit sets `app_exiting` and drains active Core shutdown
//!   (preserving the 1200 ms HTTP `503` grace period, 3 s server drain timeout,
//!   WebTransport close, and audio supervisor join) before `app.exit(...)`.

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
compile_error!("SlowMic Desktop only supports Windows and macOS.");

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::RwLock;
use qrcode::render::svg;
use qrcode::QrCode;
use serde::Serialize;
use slowmic::core::{
    check_for_update, is_portable_mode, list_output_devices, resolve_core_config, BuildInfo,
    ConfigStore, ConfigUpdateResult, CoreConfig, CoreEvent, CoreHandle, CoreLifecycle,
    CoreLogBuffer, CoreLogEntry, CoreRuntime, CoreSnapshot, Localizer, PersistentConfig,
    PersistentConfigPatch, UpdateCheckOutcome,
};
use tokio::sync::{broadcast, watch};
#[cfg(test)]
use tokio::task::JoinHandle;
use tracing::{error, info, warn};

const EXIT_PHASE_IDLE: u8 = 0;
const EXIT_PHASE_SHUTTING_DOWN: u8 = 1;
const EXIT_PHASE_READY_TO_EXIT: u8 = 2;

const BRIDGE_JOIN_TIMEOUT: Duration = Duration::from_millis(500);

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// Transition returned when `RunEvent::ExitRequested` or tray Exit asks to
/// terminate the desktop application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExitTransition {
    /// First exit request: caller prevents immediate exit, runs async Core
    /// shutdown on Tauri's runtime, calls `mark_ready_to_exit()`, then exits.
    StartShutdown,
    /// Async shutdown is already in flight: caller keeps preventing exit.
    AlreadyShuttingDown,
    /// Core shutdown already completed: allow process exit without re-entry.
    AllowImmediateExit,
}

/// High-level Core lifecycle state exposed to the desktop frontend and tray.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DesktopCoreStatus {
    Starting,
    Running,
    ShuttingDown,
    Stopped,
    Failed,
}

/// Snapshot payload returned to the desktop frontend.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct DesktopSnapshotResponse {
    pub status: DesktopCoreStatus,
    pub build: BuildInfo,
    pub snapshot: Option<CoreSnapshot>,
    pub error: Option<String>,
}

/// Localization dictionary payload returned to the desktop frontend.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct I18nBundleResponse {
    pub language: String,
    pub available_languages: Vec<String>,
    pub strings: BTreeMap<String, String>,
}

/// Sink notified by `CoreController` on Core events, status changes, and
/// language updates. Kept as a trait so production uses Tauri's `AppHandle`
/// while unit tests can inspect exact emitted events deterministically.
pub(crate) trait ShellEventSink: Send + Sync {
    fn emit_core_event(&self, event: &CoreEvent);
    fn emit_status_changed(&self, snapshot: &DesktopSnapshotResponse);
    fn emit_resync(&self);
    fn on_language_changed(&self, language: &str);
    fn on_appearance_changed(&self, _transparency: u8) {}
}

struct NoopEventSink;

impl ShellEventSink for NoopEventSink {
    fn emit_core_event(&self, _event: &CoreEvent) {}
    fn emit_status_changed(&self, _snapshot: &DesktopSnapshotResponse) {}
    fn emit_resync(&self) {}
    fn on_language_changed(&self, _language: &str) {}
}

/// Internal runtime abstraction allowing `CoreController` lifecycle tests to
/// exercise real concurrent start/stop/restart/bridge races without audio hardware.
trait ManagedCore: Send + Sync {
    fn handle(&self) -> Option<CoreHandle>;
    fn is_stopped(&self) -> bool {
        false
    }
    fn subscribe_events(&self) -> Option<broadcast::Receiver<CoreEvent>>;
    fn request_shutdown(&self);
    fn shutdown(self: Box<Self>) -> BoxFuture<Result<(), String>>;
}

trait CoreFactory: Send + Sync {
    fn start(&self, config: CoreConfig) -> BoxFuture<Result<Box<dyn ManagedCore>, String>>;
}

struct RealCore {
    handle: CoreHandle,
    runtime: CoreRuntime,
}

impl ManagedCore for RealCore {
    fn handle(&self) -> Option<CoreHandle> {
        Some(self.handle.clone())
    }

    fn is_stopped(&self) -> bool {
        self.handle.lifecycle() == CoreLifecycle::Stopped
    }

    fn subscribe_events(&self) -> Option<broadcast::Receiver<CoreEvent>> {
        Some(self.handle.subscribe_events())
    }

    fn request_shutdown(&self) {
        self.handle.request_shutdown();
    }

    fn shutdown(self: Box<Self>) -> BoxFuture<Result<(), String>> {
        Box::pin(async move { self.runtime.shutdown().await.map_err(|e| format!("{e:#}")) })
    }
}

struct RealCoreFactory;

impl CoreFactory for RealCoreFactory {
    fn start(&self, config: CoreConfig) -> BoxFuture<Result<Box<dyn ManagedCore>, String>> {
        Box::pin(async move {
            let runtime = CoreRuntime::start(config)
                .await
                .map_err(|e| format!("{e:#}"))?;
            let handle = runtime.handle();
            Ok(Box::new(RealCore { handle, runtime }) as Box<dyn ManagedCore>)
        })
    }
}

enum BridgeTask {
    #[cfg(not(test))]
    Tauri(tauri::async_runtime::JoinHandle<()>),
    #[cfg(test)]
    Tokio(JoinHandle<()>),
}

impl BridgeTask {
    fn spawn<F>(fut: F) -> Self
    where
        F: Future<Output = ()> + Send + 'static,
    {
        #[cfg(not(test))]
        {
            Self::Tauri(tauri::async_runtime::spawn(fut))
        }
        #[cfg(test)]
        {
            Self::Tokio(tokio::spawn(fut))
        }
    }

    async fn stop_and_join(self, timeout: Duration) {
        match self {
            #[cfg(not(test))]
            Self::Tauri(mut handle) => {
                if tokio::time::timeout(timeout, &mut handle).await.is_err() {
                    handle.abort();
                    let _ = handle.await;
                }
            }
            #[cfg(test)]
            Self::Tokio(mut handle) => {
                if tokio::time::timeout(timeout, &mut handle).await.is_err() {
                    handle.abort();
                    let _ = handle.await;
                }
            }
        }
    }
}

enum CoreSlot {
    Stopped,
    Running {
        core: Box<dyn ManagedCore>,
        bridge_cancel: watch::Sender<bool>,
        bridge_task: Option<BridgeTask>,
    },
    Failed(String),
}

/// Owns the restartable in-process `CoreRuntime`, configuration store, runtime
/// localization handle, event bridge, and exit state machine.
pub(crate) struct CoreController {
    factory: Arc<dyn CoreFactory>,
    slot: tokio::sync::Mutex<CoreSlot>,
    handle: RwLock<Option<CoreHandle>>,
    status: RwLock<DesktopCoreStatus>,
    runtime_error: RwLock<Option<String>>,
    config_error: RwLock<Option<String>>,
    app_exiting: AtomicBool,
    exit_phase: AtomicU8,
    window_visible: AtomicBool,
    generation: AtomicU64,
    config_store: Option<ConfigStore>,
    persisted_config: RwLock<PersistentConfig>,
    localizer: Localizer,
    log_buffer: CoreLogBuffer,
    sink: RwLock<Arc<dyn ShellEventSink>>,
}

impl CoreController {
    /// Initialize persistent configuration and localization state without
    /// blocking on audio or socket startup.
    pub(crate) fn new(log_buffer: CoreLogBuffer) -> Self {
        let (config_store, persisted_config, config_error) = match ConfigStore::default_store() {
            Ok(store) => match store.load_or_default() {
                Ok(load) => {
                    if !load.unknown_fields.is_empty() {
                        warn!(
                            fields = ?load.unknown_fields,
                            path = %load.path.display(),
                            "Ignoring unknown configuration fields"
                        );
                    }
                    info!(
                        path = %load.path.display(),
                        portable = is_portable_mode(),
                        existed = load.existed,
                        "Resolved SlowMic configuration store"
                    );
                    (Some(store), load.config, None)
                }
                Err(err) => {
                    error!("Failed to load configuration file: {err:#}");
                    (
                        Some(store),
                        PersistentConfig::default(),
                        Some(err.to_string()),
                    )
                }
            },
            Err(err) => {
                error!("Failed to resolve configuration directory: {err:#}");
                (None, PersistentConfig::default(), Some(err.to_string()))
            }
        };

        Self::from_parts(
            Arc::new(RealCoreFactory),
            config_store,
            persisted_config,
            config_error,
            log_buffer,
        )
    }

    fn from_parts(
        factory: Arc<dyn CoreFactory>,
        config_store: Option<ConfigStore>,
        persisted_config: PersistentConfig,
        config_error: Option<String>,
        log_buffer: CoreLogBuffer,
    ) -> Self {
        let localizer = Localizer::with_fallback(&persisted_config.appearance.language);
        Self {
            factory,
            slot: tokio::sync::Mutex::new(CoreSlot::Stopped),
            handle: RwLock::new(None),
            status: RwLock::new(DesktopCoreStatus::Stopped),
            runtime_error: RwLock::new(None),
            config_error: RwLock::new(config_error),
            app_exiting: AtomicBool::new(false),
            exit_phase: AtomicU8::new(EXIT_PHASE_IDLE),
            window_visible: AtomicBool::new(true),
            generation: AtomicU64::new(0),
            config_store,
            persisted_config: RwLock::new(persisted_config),
            localizer,
            log_buffer,
            sink: RwLock::new(Arc::new(NoopEventSink)),
        }
    }

    /// Attach the live shell sink once Tauri's `AppHandle` and tray are ready.
    pub(crate) fn attach_event_sink(&self, sink: Arc<dyn ShellEventSink>) {
        *self.sink.write() = sink;
    }

    fn emit_status_snapshot(&self) {
        let sink = self.sink.read().clone();
        let snap = self.snapshot();
        sink.emit_status_changed(&snap);
    }

    /// Start Core inside Tauri's Tokio runtime when currently `Stopped` or
    /// `Failed`. Concurrent or duplicate calls while already running are no-ops.
    pub(crate) async fn start_core(&self) -> DesktopSnapshotResponse {
        let mut slot = self.slot.lock().await;

        if self.app_exiting.load(Ordering::SeqCst) {
            return self.snapshot();
        }

        if let CoreSlot::Running { ref core, .. } = *slot {
            if !core.is_stopped() {
                return self.snapshot();
            }
        }

        // If a previous Core stopped unexpectedly on its own (e.g. a fatal server
        // exit), reap its old bridge task and handle cleanly before restarting.
        if let CoreSlot::Running {
            core,
            bridge_cancel,
            mut bridge_task,
        } = std::mem::replace(&mut *slot, CoreSlot::Stopped)
        {
            let _ = bridge_cancel.send(true);
            if let Some(task) = bridge_task.take() {
                task.stop_and_join(BRIDGE_JOIN_TIMEOUT).await;
            }
            if let Err(err) = core.shutdown().await {
                warn!("Dead Core cleanup before restart reported error: {err:#}");
            }
            *self.handle.write() = None;
        }

        *self.runtime_error.write() = None;
        *self.status.write() = DesktopCoreStatus::Starting;
        self.emit_status_snapshot();

        let persisted = self.persisted_config.read().clone();
        let core_config = match resolve_core_config(&persisted, Some(self.log_buffer.clone())) {
            Ok(cfg) => cfg,
            Err(err) => {
                let msg = format!("{err:#}");
                error!("Failed to resolve Core configuration: {msg}");
                *self.runtime_error.write() = Some(msg.clone());
                *self.status.write() = DesktopCoreStatus::Failed;
                *slot = CoreSlot::Failed(msg);
                self.emit_status_snapshot();
                return self.snapshot();
            }
        };

        match self.factory.start(core_config).await {
            Ok(core) => {
                if self.app_exiting.load(Ordering::SeqCst) {
                    *self.status.write() = DesktopCoreStatus::ShuttingDown;
                    self.emit_status_snapshot();
                    if let Err(err) = core.shutdown().await {
                        warn!("Core shutdown after cancelled startup reported error: {err:#}");
                    }
                    *self.handle.write() = None;
                    *self.status.write() = DesktopCoreStatus::Stopped;
                    *slot = CoreSlot::Stopped;
                    self.emit_status_snapshot();
                    return self.snapshot();
                }

                let gen = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
                let maybe_handle = core.handle();
                if let Some(ref handle) = maybe_handle {
                    handle.set_audio_level_enabled(self.window_visible.load(Ordering::Relaxed));
                    info!(
                        generation = gen,
                        url = %handle.snapshot().url,
                        "SlowMic Core started inside Tauri shell"
                    );
                } else {
                    info!(generation = gen, "SlowMic Core started inside Tauri shell");
                }

                *self.handle.write() = maybe_handle;

                let (bridge_cancel, bridge_cancel_rx) = watch::channel(false);
                let bridge_task = core.subscribe_events().map(|rx| {
                    let sink = self.sink.read().clone();
                    BridgeTask::spawn(run_event_bridge(rx, bridge_cancel_rx, sink))
                });

                *self.status.write() = DesktopCoreStatus::Running;
                *slot = CoreSlot::Running {
                    core,
                    bridge_cancel,
                    bridge_task,
                };
                self.emit_status_snapshot();
            }
            Err(msg) => {
                error!("Failed to start SlowMic Core: {msg}");
                *self.handle.write() = None;
                *self.runtime_error.write() = Some(msg.clone());
                *self.status.write() = DesktopCoreStatus::Failed;
                *slot = CoreSlot::Failed(msg);
                self.emit_status_snapshot();
            }
        }

        self.snapshot()
    }

    /// Gracefully stop Core without preventing future `start_core()` calls.
    /// Returns `Ok(true)` if a running Core was shut down, `Ok(false)` otherwise.
    pub(crate) async fn stop_core(&self) -> Result<bool, String> {
        if let Some(handle) = self.handle.read().clone() {
            handle.request_shutdown();
        }

        let mut slot = self.slot.lock().await;
        match std::mem::replace(&mut *slot, CoreSlot::Stopped) {
            CoreSlot::Running {
                core,
                bridge_cancel,
                mut bridge_task,
            } => {
                *self.status.write() = DesktopCoreStatus::ShuttingDown;
                self.emit_status_snapshot();

                core.request_shutdown();
                let shutdown_res = core.shutdown().await;

                // Ensure the event bridge exits cleanly before transitioning back to Stopped.
                let _ = bridge_cancel.send(true);
                if let Some(task) = bridge_task.take() {
                    task.stop_and_join(BRIDGE_JOIN_TIMEOUT).await;
                }

                *self.handle.write() = None;
                *self.status.write() = DesktopCoreStatus::Stopped;
                self.emit_status_snapshot();

                shutdown_res.map(|()| true)
            }
            CoreSlot::Failed(msg) => {
                *slot = CoreSlot::Failed(msg);
                *self.handle.write() = None;
                *self.status.write() = DesktopCoreStatus::Failed;
                Ok(false)
            }
            CoreSlot::Stopped => {
                *self.handle.write() = None;
                *self.status.write() = DesktopCoreStatus::Stopped;
                Ok(false)
            }
        }
    }

    /// Stop the current Core instance (if running) and start a fresh one using
    /// the latest persisted YAML configuration.
    pub(crate) async fn restart_core(&self) -> Result<DesktopSnapshotResponse, String> {
        self.stop_core().await?;
        Ok(self.start_core().await)
    }

    /// Mark the desktop application as exiting and wait for any active or
    /// in-flight Core shutdown to finish cleanly before terminating the process.
    pub(crate) async fn shutdown_for_exit(&self) -> Result<bool, String> {
        self.app_exiting.store(true, Ordering::SeqCst);
        self.stop_core().await
    }

    /// Advance the atomic exit state machine so `RunEvent::ExitRequested` runs
    /// async Core shutdown once and never re-enters an infinite exit loop.
    pub(crate) fn begin_exit_transition(&self) -> ExitTransition {
        match self.exit_phase.compare_exchange(
            EXIT_PHASE_IDLE,
            EXIT_PHASE_SHUTTING_DOWN,
            Ordering::SeqCst,
            Ordering::SeqCst,
        ) {
            Ok(_) => ExitTransition::StartShutdown,
            Err(EXIT_PHASE_READY_TO_EXIT) => ExitTransition::AllowImmediateExit,
            Err(_) => ExitTransition::AlreadyShuttingDown,
        }
    }

    /// Mark async Core shutdown finished so the subsequent `app.exit(...)`
    /// passes straight through `RunEvent::ExitRequested`.
    pub(crate) fn mark_ready_to_exit(&self) {
        self.exit_phase
            .store(EXIT_PHASE_READY_TO_EXIT, Ordering::SeqCst);
    }

    /// Capture the current status, Core snapshot, and any startup/config errors.
    pub(crate) fn snapshot(&self) -> DesktopSnapshotResponse {
        let handle = self.handle.read().clone();
        let snapshot = handle.as_ref().map(CoreHandle::snapshot);
        let status = match (snapshot.as_ref(), *self.status.read()) {
            (_, DesktopCoreStatus::ShuttingDown) => DesktopCoreStatus::ShuttingDown,
            (Some(snap), _) => match snap.lifecycle {
                CoreLifecycle::Running => DesktopCoreStatus::Running,
                CoreLifecycle::ShuttingDown => DesktopCoreStatus::ShuttingDown,
                CoreLifecycle::Stopped => DesktopCoreStatus::Stopped,
            },
            (None, current) => current,
        };
        let error = self
            .runtime_error
            .read()
            .clone()
            .or_else(|| self.config_error.read().clone());
        DesktopSnapshotResponse {
            status,
            build: BuildInfo::current(),
            snapshot,
            error,
        }
    }

    /// Return the current persistent configuration.
    pub(crate) fn persisted_config(&self) -> PersistentConfig {
        self.persisted_config.read().clone()
    }

    /// Validate, atomically persist, and live-apply a configuration patch.
    pub(crate) fn update_config(
        &self,
        patch: PersistentConfigPatch,
    ) -> Result<ConfigUpdateResult, String> {
        let store = self
            .config_store
            .as_ref()
            .ok_or_else(|| "Configuration storage is unavailable".to_string())?;

        let current = self.persisted_config.read().clone();
        let prev_lang = current.appearance.language.clone();
        let prev_transparency = current.appearance.glass_transparency;
        let live_handle = self.handle.read().clone();

        let result = store
            .update_and_save(&current, &patch, live_handle.as_ref())
            .map_err(|e| format!("{e:#}"))?;

        *self.persisted_config.write() = result.config.clone();
        *self.config_error.write() = None;

        if result.config.appearance.language != prev_lang {
            let _ = self
                .localizer
                .set_language(&result.config.appearance.language);
            let sink = self.sink.read().clone();
            sink.on_language_changed(&result.config.appearance.language);
        }

        if result.config.appearance.glass_transparency != prev_transparency {
            let sink = self.sink.read().clone();
            sink.on_appearance_changed(result.config.appearance.glass_transparency);
        }

        Ok(result)
    }

    /// Retrieve recent logs retained by Core (available even while Core is stopped).
    pub(crate) fn recent_logs(&self, limit: Option<usize>) -> Vec<CoreLogEntry> {
        self.log_buffer.recent(limit)
    }

    /// Enumerate available audio output devices for desktop settings selection.
    pub(crate) fn list_audio_devices(&self) -> Vec<String> {
        list_output_devices()
    }

    /// Render the active pairing URL+PIN payload as an inline SVG QR code.
    pub(crate) fn qr_svg(&self) -> Result<String, String> {
        let handle = self
            .handle
            .read()
            .clone()
            .ok_or_else(|| "Server is not running".to_string())?;
        let payload = handle.snapshot().qr_payload;
        render_qr_svg(&payload)
    }

    /// Return localization strings from the active `CoreHandle` or shell `Localizer`.
    pub(crate) fn i18n_bundle(&self, lang: Option<&str>) -> I18nBundleResponse {
        if let Some(handle) = self.handle.read().clone() {
            let active_lang = lang
                .map(str::to_string)
                .unwrap_or_else(|| handle.language());
            return I18nBundleResponse {
                language: active_lang,
                available_languages: handle.available_languages(),
                strings: handle.translation_bundle(lang),
            };
        }

        let active_lang = lang
            .map(str::to_string)
            .unwrap_or_else(|| self.localizer.language());
        I18nBundleResponse {
            language: active_lang,
            available_languages: self.localizer.available_languages(),
            strings: self.localizer.bundle(lang),
        }
    }

    /// Translate a tray/shell key using the active `CoreHandle` or shell `Localizer`.
    pub(crate) fn translate(&self, key: &str) -> String {
        if let Some(handle) = self.handle.read().clone() {
            handle.translate(key)
        } else {
            self.localizer.t(key)
        }
    }

    /// Translate a tray/shell key with `{name}` placeholder substitutions.
    pub(crate) fn translate_with(&self, key: &str, params: &[(&str, &str)]) -> String {
        if let Some(handle) = self.handle.read().clone() {
            handle.translate_with(key, params)
        } else {
            self.localizer.t_with(key, params)
        }
    }

    /// Track desktop window visibility and toggle 20 Hz VU meter emissions
    /// automatically so hidden windows consume zero VU CPU/IPC overhead.
    pub(crate) fn set_window_visible(&self, visible: bool) {
        self.window_visible.store(visible, Ordering::Relaxed);
        if let Some(handle) = self.handle.read().clone() {
            handle.set_audio_level_enabled(visible);
        }
    }

    /// Run a manual GitHub release check on demand. If a newer release is found
    /// while Core is running, update Core's snapshot state and emit `UpdateAvailable`.
    pub(crate) async fn check_for_updates(&self) -> UpdateCheckOutcome {
        let outcome = check_for_update().await;
        if let UpdateCheckOutcome::UpdateAvailable {
            ref latest_version, ..
        } = outcome
        {
            let live_handle = self.handle.read().clone();
            if let Some(handle) = live_handle {
                handle.set_update_available(latest_version.clone());
            }
        }
        outcome
    }
}

pub(crate) fn render_qr_svg(payload: &str) -> Result<String, String> {
    let code =
        QrCode::new(payload.as_bytes()).map_err(|e| format!("Failed to encode QR code: {e}"))?;
    let image = code
        .render::<svg::Color>()
        .min_dimensions(200, 200)
        .dark_color(svg::Color("#ffffff"))
        .light_color(svg::Color("#000000"))
        .build();
    // Strip the optional XML declaration so the SVG can be safely inserted inline.
    if let Some(idx) = image.find("<svg") {
        Ok(image[idx..].to_string())
    } else {
        Ok(image)
    }
}

async fn run_event_bridge(
    mut rx: broadcast::Receiver<CoreEvent>,
    mut cancel_rx: watch::Receiver<bool>,
    sink: Arc<dyn ShellEventSink>,
) {
    loop {
        if *cancel_rx.borrow() {
            break;
        }

        tokio::select! {
            changed = cancel_rx.changed() => {
                if changed.is_err() || *cancel_rx.borrow() {
                    break;
                }
            }
            recv = rx.recv() => {
                match recv {
                    Ok(event) => sink.emit_core_event(&event),
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        warn!(skipped, "Desktop Core event bridge lagged; requesting snapshot resync");
                        sink.emit_resync();
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        render_qr_svg, BoxFuture, CoreController, CoreFactory, DesktopCoreStatus, ExitTransition,
        ManagedCore, ShellEventSink,
    };
    use parking_lot::Mutex;
    use slowmic::core::{
        BuildInfo, ConfigStore, CoreConfig, CoreEvent, CoreHandle, CoreLifecycle, CoreLogBuffer,
        PersistentConfig, PersistentConfigPatch, RestartRequiredField,
    };
    use std::collections::VecDeque;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::{broadcast, Notify};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    enum MockStep {
        Succeed {
            event_tx: broadcast::Sender<CoreEvent>,
            shutdown_gate: Option<(Arc<Notify>, Arc<Notify>)>,
        },
        SucceedWithStopFlag {
            event_tx: broadcast::Sender<CoreEvent>,
            stopped: Arc<AtomicBool>,
        },
        Fail(String),
    }

    struct MockCore {
        event_tx: Option<broadcast::Sender<CoreEvent>>,
        shutdown_count: Arc<AtomicUsize>,
        shutdown_gate: Option<(Arc<Notify>, Arc<Notify>)>,
        stopped: Arc<AtomicBool>,
    }

    impl ManagedCore for MockCore {
        fn handle(&self) -> Option<CoreHandle> {
            None
        }

        fn is_stopped(&self) -> bool {
            self.stopped.load(Ordering::SeqCst)
        }

        fn subscribe_events(&self) -> Option<broadcast::Receiver<CoreEvent>> {
            self.event_tx.as_ref().map(broadcast::Sender::subscribe)
        }

        fn request_shutdown(&self) {}

        fn shutdown(mut self: Box<Self>) -> BoxFuture<Result<(), String>> {
            let count = Arc::clone(&self.shutdown_count);
            let gate = self.shutdown_gate.take();
            Box::pin(async move {
                if let Some((entered, proceed)) = gate {
                    entered.notify_one();
                    proceed.notified().await;
                }
                count.fetch_add(1, Ordering::SeqCst);
                drop(self.event_tx.take());
                Ok(())
            })
        }
    }

    struct MockFactory {
        steps: Mutex<VecDeque<MockStep>>,
        start_count: Arc<AtomicUsize>,
        shutdown_count: Arc<AtomicUsize>,
        started_configs: Arc<Mutex<Vec<CoreConfig>>>,
    }

    impl MockFactory {
        fn new(steps: Vec<MockStep>) -> Self {
            Self {
                steps: Mutex::new(steps.into_iter().collect()),
                start_count: Arc::new(AtomicUsize::new(0)),
                shutdown_count: Arc::new(AtomicUsize::new(0)),
                started_configs: Arc::new(Mutex::new(Vec::new())),
            }
        }
    }

    impl CoreFactory for MockFactory {
        fn start(&self, config: CoreConfig) -> BoxFuture<Result<Box<dyn ManagedCore>, String>> {
            self.start_count.fetch_add(1, Ordering::SeqCst);
            self.started_configs.lock().push(config);
            let step = self.steps.lock().pop_front().unwrap_or_else(|| {
                let (tx, _) = broadcast::channel(16);
                MockStep::Succeed {
                    event_tx: tx,
                    shutdown_gate: None,
                }
            });
            let shutdown_count = Arc::clone(&self.shutdown_count);
            Box::pin(async move {
                match step {
                    MockStep::Succeed {
                        event_tx,
                        shutdown_gate,
                    } => Ok(Box::new(MockCore {
                        event_tx: Some(event_tx),
                        shutdown_count,
                        shutdown_gate,
                        stopped: Arc::new(AtomicBool::new(false)),
                    }) as Box<dyn ManagedCore>),
                    MockStep::SucceedWithStopFlag { event_tx, stopped } => Ok(Box::new(MockCore {
                        event_tx: Some(event_tx),
                        shutdown_count,
                        shutdown_gate: None,
                        stopped,
                    })
                        as Box<dyn ManagedCore>),
                    MockStep::Fail(msg) => Err(msg),
                }
            })
        }
    }

    #[derive(Default)]
    struct RecordingSink {
        events: Mutex<Vec<CoreEvent>>,
        statuses: Mutex<Vec<DesktopCoreStatus>>,
        languages: Mutex<Vec<String>>,
        resyncs: AtomicUsize,
    }

    impl ShellEventSink for RecordingSink {
        fn emit_core_event(&self, event: &CoreEvent) {
            self.events.lock().push(event.clone());
        }

        fn emit_status_changed(&self, snapshot: &super::DesktopSnapshotResponse) {
            self.statuses.lock().push(snapshot.status);
        }

        fn emit_resync(&self) {
            self.resyncs.fetch_add(1, Ordering::SeqCst);
        }

        fn on_language_changed(&self, language: &str) {
            self.languages.lock().push(language.to_string());
        }
    }

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "slowmic-desktop-test-{label}-{}-{seq}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn exit_phase_transitions_prevent_duplicate_shutdown_and_exit_loop() {
        let controller = CoreController::from_parts(
            Arc::new(MockFactory::new(Vec::new())),
            None,
            PersistentConfig::default(),
            None,
            CoreLogBuffer::default(),
        );

        assert_eq!(
            controller.begin_exit_transition(),
            ExitTransition::StartShutdown
        );
        assert_eq!(
            controller.begin_exit_transition(),
            ExitTransition::AlreadyShuttingDown
        );

        controller.mark_ready_to_exit();
        assert_eq!(
            controller.begin_exit_transition(),
            ExitTransition::AllowImmediateExit
        );
    }

    #[tokio::test]
    async fn start_stop_start_lifecycle_restarts_cleanly() {
        let factory = Arc::new(MockFactory::new(Vec::new()));
        let controller = CoreController::from_parts(
            factory.clone(),
            None,
            PersistentConfig::default(),
            None,
            CoreLogBuffer::default(),
        );

        let s1 = controller.start_core().await;
        assert_eq!(s1.status, DesktopCoreStatus::Running);
        assert_eq!(factory.start_count.load(Ordering::SeqCst), 1);

        // Calling start_core while already running is a no-op.
        let s_dup = controller.start_core().await;
        assert_eq!(s_dup.status, DesktopCoreStatus::Running);
        assert_eq!(factory.start_count.load(Ordering::SeqCst), 1);

        // Stop leaves app intact and resets to Stopped.
        assert!(controller.stop_core().await.unwrap());
        assert_eq!(controller.snapshot().status, DesktopCoreStatus::Stopped);
        assert_eq!(factory.shutdown_count.load(Ordering::SeqCst), 1);

        // Second stop is idempotent.
        assert!(!controller.stop_core().await.unwrap());
        assert_eq!(factory.shutdown_count.load(Ordering::SeqCst), 1);

        // Restarting after stop starts a fresh Core generation.
        let s2 = controller.start_core().await;
        assert_eq!(s2.status, DesktopCoreStatus::Running);
        assert_eq!(factory.start_count.load(Ordering::SeqCst), 2);

        assert!(controller.stop_core().await.unwrap());
        assert_eq!(factory.shutdown_count.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn failed_start_can_recover_on_subsequent_start() {
        let (tx, _) = broadcast::channel(8);
        let factory = Arc::new(MockFactory::new(vec![
            MockStep::Fail("port 8443 already in use".to_string()),
            MockStep::Succeed {
                event_tx: tx,
                shutdown_gate: None,
            },
        ]));
        let controller = CoreController::from_parts(
            factory.clone(),
            None,
            PersistentConfig::default(),
            None,
            CoreLogBuffer::default(),
        );

        let failed = controller.start_core().await;
        assert_eq!(failed.status, DesktopCoreStatus::Failed);
        assert!(failed
            .error
            .as_deref()
            .unwrap()
            .contains("port 8443 already in use"));

        // stop_core on Failed does not clobber error; subsequent start_core retries cleanly.
        assert!(!controller.stop_core().await.unwrap());
        assert_eq!(controller.snapshot().status, DesktopCoreStatus::Failed);

        let recovered = controller.start_core().await;
        assert_eq!(recovered.status, DesktopCoreStatus::Running);
        assert_eq!(recovered.error, None);
        assert_eq!(factory.start_count.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn exit_app_while_stop_is_in_flight_waits_without_duplicate_shutdown() {
        let (tx, _) = broadcast::channel(8);
        let entered = Arc::new(Notify::new());
        let proceed = Arc::new(Notify::new());
        let factory = Arc::new(MockFactory::new(vec![MockStep::Succeed {
            event_tx: tx,
            shutdown_gate: Some((Arc::clone(&entered), Arc::clone(&proceed))),
        }]));
        let controller = Arc::new(CoreController::from_parts(
            factory.clone(),
            None,
            PersistentConfig::default(),
            None,
            CoreLogBuffer::default(),
        ));

        controller.start_core().await;

        let c_stop = Arc::clone(&controller);
        let stop_task = tokio::spawn(async move { c_stop.stop_core().await });
        entered.notified().await;

        // While stop_core is blocked in Core shutdown, exit starts waiting on the same slot.
        let c_exit = Arc::clone(&controller);
        let exit_task = tokio::spawn(async move { c_exit.shutdown_for_exit().await });
        tokio::task::yield_now().await;

        // Release shutdown barrier.
        proceed.notify_one();

        assert!(stop_task.await.unwrap().unwrap());
        assert!(!exit_task.await.unwrap().unwrap());
        assert_eq!(
            factory.shutdown_count.load(Ordering::SeqCst),
            1,
            "Core shutdown must execute exactly once"
        );

        // Once app_exiting is set, start_core refuses to start another generation.
        let after_exit = controller.start_core().await;
        assert_eq!(after_exit.status, DesktopCoreStatus::Stopped);
        assert_eq!(factory.start_count.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn bridge_tasks_never_duplicate_across_start_stop_cycles() {
        let (tx1, _) = broadcast::channel(16);
        let (tx2, _) = broadcast::channel(16);
        let factory = Arc::new(MockFactory::new(vec![
            MockStep::Succeed {
                event_tx: tx1.clone(),
                shutdown_gate: None,
            },
            MockStep::Succeed {
                event_tx: tx2.clone(),
                shutdown_gate: None,
            },
        ]));
        let sink = Arc::new(RecordingSink::default());
        let controller = CoreController::from_parts(
            factory,
            None,
            PersistentConfig::default(),
            None,
            CoreLogBuffer::default(),
        );
        controller.attach_event_sink(sink.clone());

        controller.start_core().await;
        assert_eq!(tx1.receiver_count(), 1, "exactly one active bridge task");
        tx1.send(CoreEvent::LifecycleChanged {
            state: CoreLifecycle::Running,
        })
        .unwrap();

        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if !sink.events.lock().is_empty() {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("bridge task must forward CoreEvent");

        // Restart swaps out the first bridge task completely before launching the second.
        let restarted = controller.restart_core().await.unwrap();
        assert_eq!(restarted.status, DesktopCoreStatus::Running);
        assert_eq!(tx1.receiver_count(), 0, "old bridge task must be dropped");
        assert_eq!(
            tx2.receiver_count(),
            1,
            "only one new bridge task may exist"
        );

        // Old channel no longer delivers duplicate events; new channel delivers cleanly.
        tx2.send(CoreEvent::AudioDeviceStatusChanged { ok: true })
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if sink.events.lock().len() >= 2 {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("second bridge task must forward events");

        controller.stop_core().await.unwrap();
        assert_eq!(tx2.receiver_count(), 0, "bridge task stopped cleanly");
    }

    #[test]
    fn render_qr_svg_produces_valid_svg_document() {
        let svg = render_qr_svg("https://192.168.1.42:8443#123456").unwrap();
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("</svg>"));
        assert!(svg.contains("#ffffff"));
        assert!(svg.contains("#000000"));
    }

    #[test]
    fn update_config_persists_yaml_syncs_language_and_flags_restart_fields() {
        let dir = TempDirGuard::new("update-cfg");
        let path = dir.0.join("config.yaml");
        let store = ConfigStore::new(path.clone());
        let sink = Arc::new(RecordingSink::default());

        let controller = CoreController::from_parts(
            Arc::new(MockFactory::new(Vec::new())),
            Some(store.clone()),
            PersistentConfig::default(),
            None,
            CoreLogBuffer::default(),
        );
        controller.attach_event_sink(sink.clone());

        let res = controller
            .update_config(PersistentConfigPatch {
                glass_transparency: Some(75),
                language: Some("ko".to_string()),
                port: Some(9443),
                ..Default::default()
            })
            .unwrap();

        assert!(res.restart_required);
        assert_eq!(res.restart_fields, vec![RestartRequiredField::NetworkPort]);
        assert_eq!(controller.persisted_config().appearance.language, "ko");
        assert_eq!(controller.translate("app.tray.start_server"), "서버 시작");
        assert_eq!(sink.languages.lock().as_slice(), &["ko"]);

        let reloaded = store.load_or_default().unwrap().config;
        assert_eq!(reloaded.appearance.glass_transparency, 75);
        assert_eq!(reloaded.network.port, 9443);
        assert_eq!(reloaded.appearance.language, "ko");
    }

    #[tokio::test]
    async fn unexpected_core_stop_allows_subsequent_start() {
        let (tx1, _) = broadcast::channel(8);
        let (tx2, _) = broadcast::channel(8);
        let stopped = Arc::new(AtomicBool::new(false));
        let factory = Arc::new(MockFactory::new(vec![
            MockStep::SucceedWithStopFlag {
                event_tx: tx1.clone(),
                stopped: Arc::clone(&stopped),
            },
            MockStep::Succeed {
                event_tx: tx2.clone(),
                shutdown_gate: None,
            },
        ]));
        let controller = CoreController::from_parts(
            factory.clone(),
            None,
            PersistentConfig::default(),
            None,
            CoreLogBuffer::default(),
        );

        let first = controller.start_core().await;
        assert_eq!(first.status, DesktopCoreStatus::Running);
        assert_eq!(tx1.receiver_count(), 1);

        // Simulate Core exiting unexpectedly on its own.
        stopped.store(true, Ordering::SeqCst);

        let second = controller.start_core().await;
        assert_eq!(second.status, DesktopCoreStatus::Running);
        assert_eq!(factory.start_count.load(Ordering::SeqCst), 2);
        assert_eq!(factory.shutdown_count.load(Ordering::SeqCst), 1);
        assert_eq!(tx1.receiver_count(), 0);
        assert_eq!(tx2.receiver_count(), 1);
    }

    #[tokio::test]
    async fn start_core_respects_persisted_update_check_setting() {
        let (tx1, _) = broadcast::channel(8);
        let (tx2, _) = broadcast::channel(8);
        let factory = Arc::new(MockFactory::new(vec![
            MockStep::Succeed {
                event_tx: tx1,
                shutdown_gate: None,
            },
            MockStep::Succeed {
                event_tx: tx2,
                shutdown_gate: None,
            },
        ]));

        let controller_default = CoreController::from_parts(
            factory.clone(),
            None,
            PersistentConfig::default(),
            None,
            CoreLogBuffer::default(),
        );
        let snap1 = controller_default.start_core().await;
        assert_eq!(snap1.status, DesktopCoreStatus::Running);

        let mut persisted = PersistentConfig::default();
        persisted.network.enable_update_check = true;
        let controller_enabled = CoreController::from_parts(
            factory.clone(),
            None,
            persisted,
            None,
            CoreLogBuffer::default(),
        );
        let snap2 = controller_enabled.start_core().await;
        assert_eq!(snap2.status, DesktopCoreStatus::Running);

        let configs = factory.started_configs.lock();
        assert_eq!(configs.len(), 2);
        assert!(!configs[0].enable_update_check);
        assert!(configs[1].enable_update_check);
    }

    #[test]
    fn snapshot_includes_current_build_edition_and_capabilities() {
        let controller = CoreController::from_parts(
            Arc::new(MockFactory::new(Vec::new())),
            None,
            PersistentConfig::default(),
            None,
            CoreLogBuffer::default(),
        );
        assert_eq!(controller.snapshot().build, BuildInfo::current());
    }
}
