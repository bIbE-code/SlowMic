//! Minimal single-process Tauri 2 desktop entry point for QuicMic.
//!
//! Runs Core on Tauri's Tokio-compatible async runtime inside the same process,
//! keeps Core alive when the window is closed/hidden to the tray, and ensures
//! full asynchronous Core shutdown completes before the desktop process exits.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod core_bridge;
mod tray;

use std::sync::Arc;

use quicmic::core::CoreLogBuffer;
use tauri::{AppHandle, RunEvent, WindowEvent};
use tracing::warn;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

use core_bridge::{CoreController, ExitTransition};

/// Begin an asynchronous, non-blocking graceful Core shutdown and exit the
/// Tauri application once Core reports completion. Safe to invoke from the
/// tray menu or `RunEvent::ExitRequested`.
pub(crate) fn trigger_safe_app_exit(app: &AppHandle, controller: &Arc<CoreController>) {
    if controller.begin_exit_transition() == ExitTransition::StartShutdown {
        spawn_shutdown_then_exit(app.clone(), Arc::clone(controller), 0);
    }
}

fn spawn_shutdown_then_exit(app: AppHandle, controller: Arc<CoreController>, exit_code: i32) {
    tauri::async_runtime::spawn(async move {
        if let Err(err) = controller.shutdown_once().await {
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

    let app = tauri::Builder::default()
        .manage(controller)
        .invoke_handler(tauri::generate_handler![
            commands::get_core_snapshot,
            commands::get_config,
            commands::get_i18n_bundle,
            commands::request_core_shutdown,
        ])
        .setup(move |app| {
            tray::setup_tray(app.handle(), &setup_controller)?;

            let starter = Arc::clone(&setup_controller);
            tauri::async_runtime::spawn(async move {
                starter.start_once().await;
            });

            Ok(())
        })
        .on_window_event(move |window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                // Closing the desktop window hides it to the tray so streaming continues.
                api.prevent_close();
                let _ = window.hide();
                window_controller.pause_vu_if_running();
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
