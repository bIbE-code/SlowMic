//! Minimal Tauri commands exposing Core state, YAML config, i18n, and
//! explicit graceful shutdown to the desktop frontend.

use std::sync::Arc;

use quicmic::core::PersistentConfig;
use tauri::State;

use crate::core_bridge::{CoreController, DesktopSnapshotResponse, I18nBundleResponse};

#[tauri::command]
pub(crate) fn get_core_snapshot(
    controller: State<'_, Arc<CoreController>>,
) -> DesktopSnapshotResponse {
    controller.snapshot()
}

#[tauri::command]
pub(crate) fn get_config(controller: State<'_, Arc<CoreController>>) -> PersistentConfig {
    controller.persisted_config()
}

#[tauri::command]
pub(crate) fn get_i18n_bundle(
    controller: State<'_, Arc<CoreController>>,
    lang: Option<String>,
) -> I18nBundleResponse {
    controller.i18n_bundle(lang.as_deref())
}

#[tauri::command]
pub(crate) async fn request_core_shutdown(
    controller: State<'_, Arc<CoreController>>,
) -> Result<bool, String> {
    controller.shutdown_once().await
}
