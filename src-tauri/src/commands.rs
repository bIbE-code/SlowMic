//! Tauri commands exposing Direction B Core lifecycle control, configuration
//! persistence, localization, logs, audio devices, and QR rendering.

use std::sync::Arc;

use slowmic::core::{
    ConfigUpdateResult, CoreLogEntry, PersistentConfig, PersistentConfigPatch, UpdateCheckOutcome,
};
use tauri::{AppHandle, State, WebviewWindow};

use crate::appearance;
use crate::core_bridge::{CoreController, DesktopSnapshotResponse, I18nBundleResponse};
use crate::trigger_safe_app_exit;

#[tauri::command]
pub(crate) async fn start_core(
    controller: State<'_, Arc<CoreController>>,
) -> Result<DesktopSnapshotResponse, String> {
    Ok(controller.start_core().await)
}

#[tauri::command]
pub(crate) async fn stop_core(
    controller: State<'_, Arc<CoreController>>,
) -> Result<DesktopSnapshotResponse, String> {
    controller.stop_core().await?;
    Ok(controller.snapshot())
}

#[tauri::command]
pub(crate) async fn restart_core(
    controller: State<'_, Arc<CoreController>>,
) -> Result<DesktopSnapshotResponse, String> {
    controller.restart_core().await
}

#[tauri::command]
pub(crate) fn exit_app(app: AppHandle, controller: State<'_, Arc<CoreController>>) {
    trigger_safe_app_exit(&app, &controller);
}

/// Compatibility alias kept for the minimal Phase 0 frontend button.
#[tauri::command]
pub(crate) async fn request_core_shutdown(
    controller: State<'_, Arc<CoreController>>,
) -> Result<bool, String> {
    controller.stop_core().await
}

#[tauri::command]
pub(crate) fn get_core_snapshot(
    controller: State<'_, Arc<CoreController>>,
) -> DesktopSnapshotResponse {
    controller.snapshot()
}

#[tauri::command]
pub(crate) fn get_recent_logs(
    controller: State<'_, Arc<CoreController>>,
    limit: Option<usize>,
) -> Vec<CoreLogEntry> {
    controller.recent_logs(limit)
}

#[tauri::command]
pub(crate) fn list_audio_devices(controller: State<'_, Arc<CoreController>>) -> Vec<String> {
    controller.list_audio_devices()
}

#[tauri::command]
pub(crate) fn get_qr_svg(controller: State<'_, Arc<CoreController>>) -> Result<String, String> {
    controller.qr_svg()
}

#[tauri::command]
pub(crate) fn get_config(controller: State<'_, Arc<CoreController>>) -> PersistentConfig {
    controller.persisted_config()
}

#[tauri::command]
pub(crate) fn update_config(
    controller: State<'_, Arc<CoreController>>,
    patch: PersistentConfigPatch,
) -> Result<ConfigUpdateResult, String> {
    controller.update_config(patch)
}

#[tauri::command]
pub(crate) fn get_i18n_bundle(
    controller: State<'_, Arc<CoreController>>,
    lang: Option<String>,
) -> I18nBundleResponse {
    controller.i18n_bundle(lang.as_deref())
}

#[tauri::command]
pub(crate) fn set_vu_active(controller: State<'_, Arc<CoreController>>, enabled: bool) {
    controller.set_window_visible(enabled);
}

#[tauri::command]
pub(crate) fn preview_glass_transparency(window: WebviewWindow, transparency: u8) {
    appearance::apply_glass_transparency(&window, transparency);
}

#[tauri::command]
pub(crate) fn hide_window(app: AppHandle, controller: State<'_, Arc<CoreController>>) {
    appearance::hide_popover_window(&app, &controller);
}

#[tauri::command]
pub(crate) async fn check_for_updates(
    controller: State<'_, Arc<CoreController>>,
) -> Result<UpdateCheckOutcome, String> {
    Ok(controller.check_for_updates().await)
}
