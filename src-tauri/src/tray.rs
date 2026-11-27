//! Minimal system tray foundation for showing/hiding the main window,
//! explicitly stopping Core, and triggering a graceful application exit.

use std::sync::Arc;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
#[cfg(target_os = "windows")]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
use tauri::{AppHandle, Manager};
use tracing::warn;

use crate::core_bridge::CoreController;
use crate::trigger_safe_app_exit;

const MENU_SHOW_WINDOW: &str = "tray_show_window";
const MENU_HIDE_WINDOW: &str = "tray_hide_window";
const MENU_SHUTDOWN_SERVER: &str = "tray_shutdown_server";
const MENU_EXIT_APP: &str = "tray_exit_app";

/// Register the persistent system tray icon and menu without blocking Core.
pub(crate) fn setup_tray(app: &AppHandle, controller: &Arc<CoreController>) -> tauri::Result<()> {
    let show_label = controller.translate("app.tray.show_ui");
    let hide_label = controller.translate("app.tray.hide_ui");
    let shutdown_label = "Stop Server";
    let exit_label = controller.translate("app.tray.exit_server");

    let show_item = MenuItem::with_id(app, MENU_SHOW_WINDOW, show_label, true, None::<&str>)?;
    let hide_item = MenuItem::with_id(app, MENU_HIDE_WINDOW, hide_label, true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let shutdown_item = MenuItem::with_id(
        app,
        MENU_SHUTDOWN_SERVER,
        shutdown_label,
        true,
        None::<&str>,
    )?;
    let exit_item = MenuItem::with_id(app, MENU_EXIT_APP, exit_label, true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[&show_item, &hide_item, &sep, &shutdown_item, &exit_item],
    )?;

    let mut builder = TrayIconBuilder::with_id("quicmic-tray")
        .menu(&menu)
        .tooltip("QuicMic");

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    // macOS attaches the menu directly to left clicks for now; Windows opens
    // the context menu on right click and restores/focuses the window on left click.
    #[cfg(target_os = "macos")]
    {
        builder = builder.show_menu_on_left_click(true);
    }
    #[cfg(target_os = "windows")]
    {
        builder = builder.show_menu_on_left_click(false);
    }

    let menu_controller = Arc::clone(controller);
    builder = builder.on_menu_event(move |app, event| match event.id.as_ref() {
        MENU_SHOW_WINDOW => show_main_window(app),
        MENU_HIDE_WINDOW => hide_main_window(app, &menu_controller),
        MENU_SHUTDOWN_SERVER => {
            let ctrl = Arc::clone(&menu_controller);
            tauri::async_runtime::spawn(async move {
                if let Err(err) = ctrl.shutdown_once().await {
                    warn!("Tray server shutdown reported error: {err}");
                }
            });
        }
        MENU_EXIT_APP => trigger_safe_app_exit(app, &menu_controller),
        _ => {}
    });

    #[cfg(target_os = "windows")]
    {
        builder = builder.on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });
    }

    builder.build(app)?;
    Ok(())
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn hide_main_window(app: &AppHandle, controller: &CoreController) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    controller.pause_vu_if_running();
}
