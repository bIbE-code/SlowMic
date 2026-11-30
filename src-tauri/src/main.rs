//! Single-process Tauri 2 desktop entry point for QuicMic (Direction B + Phase 3 UX).
//!
//! Runs Core on Tauri's Tokio-compatible async runtime inside the same process,
//! presents a translucent glassmorphic popover (macOS menu bar accessory `NSPanel`)
//! or frameless floating window (Windows), and ensures full asynchronous Core
//! shutdown completes before process exit.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod appearance;
mod commands;
mod core_bridge;
mod tray;

use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Weak};

use quicmic::core::{CoreEvent, CoreLifecycle, CoreLogBuffer};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};
use tracing::warn;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

use core_bridge::{
    CoreController, DesktopCoreStatus, DesktopSnapshotResponse, ExitTransition, ShellEventSink,
};
use tray::TrayController;

const EVENT_CORE: &str = "quicmic://core-event";
const EVENT_STATUS_CHANGED: &str = "quicmic://status-changed";
const EVENT_RESYNC: &str = "quicmic://resync";

struct TauriShellSink {
    app: AppHandle,
    tray: Arc<TrayController>,
    controller: Weak<CoreController>,
}

impl ShellEventSink for TauriShellSink {
    fn emit_core_event(&self, event: &CoreEvent) {
        if let CoreEvent::LifecycleChanged { state } = event {
            if let Some(ctrl) = self.controller.upgrade() {
                let mapped = match state {
                    CoreLifecycle::Running => DesktopCoreStatus::Running,
                    CoreLifecycle::ShuttingDown => DesktopCoreStatus::ShuttingDown,
                    CoreLifecycle::Stopped => DesktopCoreStatus::Stopped,
                };
                self.tray.sync_status(mapped, &ctrl);
            }
        }
        if let Err(err) = self.app.emit(EVENT_CORE, event) {
            warn!("Failed to emit Core event to desktop UI: {err}");
        }
    }

    fn emit_status_changed(&self, snapshot: &DesktopSnapshotResponse) {
        if let Some(ctrl) = self.controller.upgrade() {
            self.tray.sync_status(snapshot.status, &ctrl);
        }
        if let Err(err) = self.app.emit(EVENT_STATUS_CHANGED, snapshot) {
            warn!("Failed to emit status snapshot to desktop UI: {err}");
        }
    }

    fn emit_resync(&self) {
        if let Err(err) = self.app.emit(EVENT_RESYNC, ()) {
            warn!("Failed to emit resync notice to desktop UI: {err}");
        }
    }

    fn on_language_changed(&self, _language: &str) {
        if let Some(ctrl) = self.controller.upgrade() {
            self.tray.sync_language(&ctrl);
        }
    }

    fn on_appearance_changed(&self, transparency: u8) {
        if let Some(window) = self.app.get_webview_window("main") {
            appearance::apply_glass_transparency(&window, transparency);
        }
    }
}

/// Begin an asynchronous, non-blocking graceful Core shutdown and exit the
/// Tauri application once Core reports completion. Safe to invoke from the
/// tray menu, commands, or `RunEvent::ExitRequested`.
pub(crate) fn trigger_safe_app_exit(app: &AppHandle, controller: &Arc<CoreController>) {
    if controller.begin_exit_transition() == ExitTransition::StartShutdown {
        spawn_shutdown_then_exit(app.clone(), Arc::clone(controller), 0);
    }
}

fn spawn_shutdown_then_exit(app: AppHandle, controller: Arc<CoreController>, exit_code: i32) {
    tauri::async_runtime::spawn(async move {
        if let Err(err) = controller.shutdown_for_exit().await {
            warn!("Graceful Core shutdown reported error before exit: {err}");
        }
        controller.mark_ready_to_exit();
        app.exit(exit_code);
    });
}

fn main() {
    let log_buffer = CoreLogBuffer::default();
    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::registry()
        .with(env_filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(false)
                .compact(),
        )
        .with(log_buffer.layer())
        .init();

    let controller = Arc::new(CoreController::new(log_buffer));
    let setup_controller = Arc::clone(&controller);
    let window_controller = Arc::clone(&controller);
    let run_controller = Arc::clone(&controller);

    let builder = tauri::Builder::default().plugin(tauri_plugin_positioner::init());

    #[cfg(target_os = "macos")]
    let builder = builder.plugin(tauri_nspanel::init());

    let app = builder
        .manage(controller)
        .invoke_handler(tauri::generate_handler![
            commands::start_core,
            commands::stop_core,
            commands::restart_core,
            commands::exit_app,
            commands::request_core_shutdown,
            commands::get_core_snapshot,
            commands::get_recent_logs,
            commands::list_audio_devices,
            commands::get_qr_svg,
            commands::get_config,
            commands::update_config,
            commands::get_i18n_bundle,
            commands::set_vu_active,
            commands::preview_glass_transparency,
            commands::hide_window,
            commands::check_for_updates,
        ])
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let last_resign_ms = Arc::new(AtomicU64::new(0));
            let tray =
                tray::setup_tray(app.handle(), &setup_controller, Arc::clone(&last_resign_ms))?;

            if let Some(main_window) = app.get_webview_window("main") {
                let initial_transparency = setup_controller
                    .persisted_config()
                    .appearance
                    .glass_transparency;
                appearance::setup_native_window(
                    app.handle(),
                    &main_window,
                    &setup_controller,
                    last_resign_ms,
                    initial_transparency,
                );
            }

            let sink = Arc::new(TauriShellSink {
                app: app.handle().clone(),
                tray,
                controller: Arc::downgrade(&setup_controller),
            });
            setup_controller.attach_event_sink(sink);

            let starter = Arc::clone(&setup_controller);
            tauri::async_runtime::spawn(async move {
                starter.start_core().await;
            });

            Ok(())
        })
        .on_window_event(move |window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                // Closing the desktop window hides it to the tray so streaming continues.
                api.prevent_close();
                appearance::hide_popover_window(window.app_handle(), &window_controller);
            }
        })
        .build(tauri::generate_context!())
        .expect("Failed to build QuicMic desktop shell");

    app.run(move |app_handle, event| {
        if let RunEvent::ExitRequested { code, api, .. } = event {
            match run_controller.begin_exit_transition() {
                ExitTransition::StartShutdown => {
                    api.prevent_exit();
                    spawn_shutdown_then_exit(
                        app_handle.clone(),
                        Arc::clone(&run_controller),
                        code.unwrap_or(0),
                    );
                }
                ExitTransition::AlreadyShuttingDown => {
                    api.prevent_exit();
                }
                ExitTransition::AllowImmediateExit => {}
            }
        }
    });
}
