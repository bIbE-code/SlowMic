//! Lifecycle bridge between the single-process Tauri 2 shell and QuicMic Core.
//!
//! `CoreController` guarantees:
//! - Core starts at most once inside Tauri's Tokio-compatible async runtime.
//! - Sync mutexes (`parking_lot`) are never held across `.await` points; the
//!   runtime lifecycle slot uses `tokio::sync::Mutex`.
//! - Window hiding or closing leaves Core running; only an explicit shutdown
//!   or application exit awaits `CoreRuntime::shutdown()`, preserving the full
//!   1200 ms HTTP `503` grace period, 3 s server timeout, and audio thread join.
//! - Exit-event reentrancy is prevented by an atomic `ExitPhase` state machine.

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
compile_error!("QuicMic Desktop only supports Windows and macOS.");

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use parking_lot::RwLock;
use quicmic::core::{
    resolve_core_config, CliOverrides, ConfigStore, CoreHandle, CoreLogBuffer, CoreRuntime,
    CoreSnapshot, Localizer, PersistentConfig,
};
use serde::Serialize;
use tracing::{error, info, warn};

const EXIT_PHASE_IDLE: u8 = 0;
const EXIT_PHASE_SHUTTING_DOWN: u8 = 1;
const EXIT_PHASE_READY_TO_EXIT: u8 = 2;

/// Transition returned when `RunEvent::ExitRequested` or the tray Exit action
/// asks to terminate the desktop application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExitTransition {
    /// First exit request: caller should prevent immediate exit, run async Core
    /// shutdown on Tauri's runtime, call `mark_ready_to_exit()`, then exit.
    StartShutdown,
    /// Async shutdown is already in flight: caller should continue preventing
    /// immediate exit until shutdown finishes.
    AlreadyShuttingDown,
    /// Core shutdown already finished: allow the process exit to proceed.
    AllowImmediateExit,
}

/// High-level Core lifecycle state exposed to the minimal desktop UI.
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

enum CoreSlot {
    Unstarted,
    Running(CoreRuntime),
    Stopped,
    Failed(String),
}

/// Owns the in-process `CoreRuntime`, configuration store, and exit state
/// machine in Tauri managed state.
pub(crate) struct CoreController {
    runtime: tokio::sync::Mutex<CoreSlot>,
    handle: RwLock<Option<CoreHandle>>,
    status: RwLock<DesktopCoreStatus>,
    startup_error: RwLock<Option<String>>,
    shutdown_requested: AtomicBool,
    exit_phase: AtomicU8,
    persisted_config: RwLock<PersistentConfig>,
    localizer: Localizer,
    log_buffer: CoreLogBuffer,
}

impl CoreController {
    /// Initialize persistent configuration + localization state without blocking
    /// on audio or socket startup.
    pub(crate) fn new(log_buffer: CoreLogBuffer) -> Self {
        let store = ConfigStore::default_store();
        let (persisted_config, startup_error) = match store {
            Ok(store) => match store.load_or_default() {
                Ok(load) => {
                    if !load.unknown_fields.is_empty() {
                        warn!(
                            fields = ?load.unknown_fields,
                            path = %load.path.display(),
                            "Ignoring unknown configuration fields"
                        );
                    }
                    (load.config, None)
                }
                Err(err) => {
                    error!("Failed to load configuration file: {err:#}");
                    (PersistentConfig::default(), Some(err.to_string()))
                }
            },
            Err(err) => {
                error!("Failed to resolve configuration directory: {err:#}");
                (PersistentConfig::default(), Some(err.to_string()))
            }
        };

        let localizer = Localizer::with_fallback(&persisted_config.appearance.language);

        Self {
            runtime: tokio::sync::Mutex::new(CoreSlot::Unstarted),
            handle: RwLock::new(None),
            status: RwLock::new(DesktopCoreStatus::Starting),
            startup_error: RwLock::new(startup_error),
            shutdown_requested: AtomicBool::new(false),
            exit_phase: AtomicU8::new(EXIT_PHASE_IDLE),
            persisted_config: RwLock::new(persisted_config),
            localizer,
            log_buffer,
        }
    }

    #[cfg(test)]
    fn new_for_test(persisted_config: PersistentConfig, log_buffer: CoreLogBuffer) -> Self {
        let localizer = Localizer::with_fallback(&persisted_config.appearance.language);
        Self {
            runtime: tokio::sync::Mutex::new(CoreSlot::Unstarted),
            handle: RwLock::new(None),
            status: RwLock::new(DesktopCoreStatus::Starting),
            startup_error: RwLock::new(None),
            shutdown_requested: AtomicBool::new(false),
            exit_phase: AtomicU8::new(EXIT_PHASE_IDLE),
            persisted_config: RwLock::new(persisted_config),
            localizer,
            log_buffer,
        }
    }

    /// Start Core once inside Tauri's Tokio runtime. Concurrent or duplicate calls
    /// are no-ops. If shutdown was requested before or during startup, Core is
    /// shut down immediately before returning.
    pub(crate) async fn start_once(&self) {
        let mut slot = self.runtime.lock().await;
        if !matches!(*slot, CoreSlot::Unstarted) {
            return;
        }

        if self.shutdown_requested.load(Ordering::SeqCst) {
            *slot = CoreSlot::Stopped;
            *self.status.write() = DesktopCoreStatus::Stopped;
            return;
        }

        let persisted = self.persisted_config.read().clone();
        let core_config = match resolve_core_config(
            &persisted,
            &CliOverrides::default(),
            Some(self.log_buffer.clone()),
        ) {
            Ok(cfg) => cfg,
            Err(err) => {
                let msg = format!("{err:#}");
                error!("Failed to resolve Core configuration: {msg}");
                *self.startup_error.write() = Some(msg.clone());
                *self.status.write() = DesktopCoreStatus::Failed;
                *slot = CoreSlot::Failed(msg);
                return;
            }
        };

        match CoreRuntime::start(core_config).await {
            Ok(runtime) => {
                if self.shutdown_requested.load(Ordering::SeqCst) {
                    *self.status.write() = DesktopCoreStatus::ShuttingDown;
                    if let Err(err) = runtime.shutdown().await {
                        warn!("Core shutdown after cancelled startup reported error: {err:#}");
                    }
                    *self.status.write() = DesktopCoreStatus::Stopped;
                    *slot = CoreSlot::Stopped;
                    return;
                }

                let handle = runtime.handle();
                info!(url = %handle.snapshot().url, "QuicMic Core started inside Tauri shell");
                *self.handle.write() = Some(handle);
                *self.status.write() = DesktopCoreStatus::Running;
                *slot = CoreSlot::Running(runtime);
            }
            Err(err) => {
                let msg = format!("{err:#}");
                error!("Failed to start QuicMic Core: {msg}");
                *self.startup_error.write() = Some(msg.clone());
                *self.status.write() = DesktopCoreStatus::Failed;
                *slot = CoreSlot::Failed(msg);
            }
        }
    }

    /// Gracefully shut down Core at most once, awaiting full server drain and
    /// audio supervisor termination. Returns `Ok(true)` if an active runtime was
    /// shut down, or `Ok(false)` if already stopped/unstarted.
    pub(crate) async fn shutdown_once(&self) -> Result<bool, String> {
        self.shutdown_requested.store(true, Ordering::SeqCst);

        if let Some(handle) = self.handle.read().clone() {
            handle.request_shutdown();
        }

        let mut slot = self.runtime.lock().await;
        let previous = std::mem::replace(&mut *slot, CoreSlot::Stopped);
        match previous {
            CoreSlot::Running(runtime) => {
                *self.status.write() = DesktopCoreStatus::ShuttingDown;
                let res = runtime.shutdown().await;
                *self.handle.write() = None;
                *self.status.write() = DesktopCoreStatus::Stopped;
                res.map(|()| true).map_err(|e| format!("{e:#}"))
            }
            CoreSlot::Unstarted => {
                *self.handle.write() = None;
                *self.status.write() = DesktopCoreStatus::Stopped;
                Ok(false)
            }
            CoreSlot::Stopped => {
                *self.status.write() = DesktopCoreStatus::Stopped;
                Ok(false)
            }
            CoreSlot::Failed(msg) => {
                *slot = CoreSlot::Failed(msg);
                Ok(false)
            }
        }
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

    /// Capture the current snapshot for the desktop UI.
    pub(crate) fn snapshot(&self) -> DesktopSnapshotResponse {
        let handle = self.handle.read().clone();
        let snapshot = handle.as_ref().map(CoreHandle::snapshot);
        let status = match (snapshot.as_ref(), *self.status.read()) {
            (Some(snap), _) => match snap.lifecycle {
                quicmic::core::CoreLifecycle::Running => DesktopCoreStatus::Running,
                quicmic::core::CoreLifecycle::ShuttingDown => DesktopCoreStatus::ShuttingDown,
                quicmic::core::CoreLifecycle::Stopped => DesktopCoreStatus::Stopped,
            },
            (None, current) => current,
        };
        let error = self.startup_error.read().clone();
        DesktopSnapshotResponse {
            status,
            snapshot,
            error,
        }
    }

    /// Return the loaded persistent YAML configuration.
    pub(crate) fn persisted_config(&self) -> PersistentConfig {
        self.persisted_config.read().clone()
    }

    /// Return localization strings from the active `CoreHandle` or startup `Localizer`.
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

    /// Translate a tray/shell key using the active `CoreHandle` or startup `Localizer`.
    pub(crate) fn translate(&self, key: &str) -> String {
        if let Some(handle) = self.handle.read().clone() {
            handle.translate(key)
        } else {
            self.localizer.t(key)
        }
    }

    /// Pause 20 Hz VU meter emissions whenever the desktop window is hidden.
    pub(crate) fn pause_vu_if_running(&self) {
        if let Some(handle) = self.handle.read().clone() {
            handle.set_audio_level_enabled(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CoreController, CoreSlot, DesktopCoreStatus, ExitTransition};
    use quicmic::core::{CoreLogBuffer, PersistentConfig};

    #[test]
    fn exit_phase_transitions_prevent_duplicate_shutdown_and_exit_loop() {
        let controller =
            CoreController::new_for_test(PersistentConfig::default(), CoreLogBuffer::default());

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
    async fn shutdown_before_start_prevents_late_startup() {
        let controller =
            CoreController::new_for_test(PersistentConfig::default(), CoreLogBuffer::default());

        assert!(!controller.shutdown_once().await.unwrap());
        controller.start_once().await;

        assert_eq!(controller.snapshot().status, DesktopCoreStatus::Stopped);
        assert!(matches!(
            *controller.runtime.lock().await,
            CoreSlot::Stopped
        ));
    }

    #[tokio::test]
    async fn shutdown_once_is_idempotent_when_unstarted() {
        let controller =
            CoreController::new_for_test(PersistentConfig::default(), CoreLogBuffer::default());

        assert!(!controller.shutdown_once().await.unwrap());
        assert!(!controller.shutdown_once().await.unwrap());
        assert_eq!(controller.snapshot().status, DesktopCoreStatus::Stopped);
    }
}
