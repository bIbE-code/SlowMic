//! Dynamic system tray controller for Direction B desktop lifecycle.
//!
//! Keeps tray menu labels synchronized with the active language (`en`/`ko`),
//! updates server Start/Stop/Restart availability as `CoreController`
//! transitions between states, tracks tray coordinates for `tauri-plugin-positioner`,
//! and toggles the anchored popover / floating window on left-click while
//! reserving right-click for the context menu.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::AppHandle;
use tauri::Wry;
use tracing::warn;

use slowmic::core::BuildInfo;

use crate::appearance;
use crate::core_bridge::{CoreController, DesktopCoreStatus};
use crate::trigger_safe_app_exit;

const MENU_SHOW_WINDOW: &str = "tray_show_window";
const MENU_HIDE_WINDOW: &str = "tray_hide_window";
const MENU_TOGGLE_SERVER: &str = "tray_toggle_server";
const MENU_RESTART_SERVER: &str = "tray_restart_server";
const MENU_EXIT_APP: &str = "tray_exit_app";

/// Holds live `MenuItem` handles so tray text and enabled states can update
/// dynamically at runtime without recreating the tray icon.
pub(crate) struct TrayController {
    show_item: MenuItem<Wry>,
    hide_item: MenuItem<Wry>,
    toggle_server_item: MenuItem<Wry>,
    restart_server_item: MenuItem<Wry>,
    exit_item: MenuItem<Wry>,
    server_is_running: AtomicBool,
}

impl TrayController {
    /// Synchronize Start/Stop/Restart tray items with the latest Core status.
    pub(crate) fn sync_status(&self, status: DesktopCoreStatus, controller: &CoreController) {
        match status {
            DesktopCoreStatus::Running => {
                self.server_is_running.store(true, Ordering::SeqCst);
                let _ = self
                    .toggle_server_item
                    .set_text(controller.translate("app.tray.stop_server"));
                let _ = self.toggle_server_item.set_enabled(true);
                let _ = self.restart_server_item.set_enabled(true);
            }
            DesktopCoreStatus::Stopped | DesktopCoreStatus::Failed => {
                self.server_is_running.store(false, Ordering::SeqCst);
                let _ = self
                    .toggle_server_item
                    .set_text(controller.translate("app.tray.start_server"));
                let _ = self.toggle_server_item.set_enabled(true);
                let _ = self.restart_server_item.set_enabled(false);
            }
            DesktopCoreStatus::Starting | DesktopCoreStatus::ShuttingDown => {
                let _ = self.toggle_server_item.set_enabled(false);
                let _ = self.restart_server_item.set_enabled(false);
            }
        }
    }

    /// Refresh all tray labels immediately after a runtime language change.
    pub(crate) fn sync_language(&self, controller: &CoreController) {
        let app_name = BuildInfo::current().display_name;
        let _ = self
            .show_item
            .set_text(controller.translate_with("app.tray.show_ui", &[("app", app_name)]));
        let _ = self
            .hide_item
            .set_text(controller.translate("app.tray.hide_ui"));
        let _ = self
            .restart_server_item
            .set_text(controller.translate("app.tray.restart_server"));
        let _ = self
            .exit_item
            .set_text(controller.translate_with("app.tray.exit_app", &[("app", app_name)]));

        let toggle_key = if self.server_is_running.load(Ordering::SeqCst) {
            "app.tray.stop_server"
        } else {
            "app.tray.start_server"
        };
        let _ = self
            .toggle_server_item
            .set_text(controller.translate(toggle_key));
    }
}

/// Register the persistent system tray icon and dynamic Direction B menu.
pub(crate) fn setup_tray(
    app: &AppHandle,
    controller: &Arc<CoreController>,
    last_resign_ms: Arc<AtomicU64>,
) -> tauri::Result<Arc<TrayController>> {
    let app_name = BuildInfo::current().display_name;
    let show_item = MenuItem::with_id(
        app,
        MENU_SHOW_WINDOW,
        controller.translate_with("app.tray.show_ui", &[("app", app_name)]),
        true,
        None::<&str>,
    )?;
    let hide_item = MenuItem::with_id(
        app,
        MENU_HIDE_WINDOW,
        controller.translate("app.tray.hide_ui"),
        true,
        None::<&str>,
    )?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let toggle_server_item = MenuItem::with_id(
        app,
        MENU_TOGGLE_SERVER,
        controller.translate("app.tray.start_server"),
        false,
        None::<&str>,
    )?;
    let restart_server_item = MenuItem::with_id(
        app,
        MENU_RESTART_SERVER,
        controller.translate("app.tray.restart_server"),
        false,
        None::<&str>,
    )?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let exit_item = MenuItem::with_id(
        app,
        MENU_EXIT_APP,
        controller.translate_with("app.tray.exit_app", &[("app", app_name)]),
        true,
        None::<&str>,
    )?;

    let menu = Menu::with_items(
        app,
        &[
            &show_item,
            &hide_item,
            &sep1,
            &toggle_server_item,
            &restart_server_item,
            &sep2,
            &exit_item,
        ],
    )?;

    let tray_controller = Arc::new(TrayController {
        show_item,
        hide_item,
        toggle_server_item,
        restart_server_item,
        exit_item,
        server_is_running: AtomicBool::new(false),
    });

    let mut builder = TrayIconBuilder::with_id("slowmic-tray")
        .menu(&menu)
        .tooltip(app_name)
        .show_menu_on_left_click(false);

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    #[cfg(target_os = "macos")]
    {
        builder = builder.icon_as_template(false);
    }

    let menu_core = Arc::clone(controller);
    let menu_tray = Arc::clone(&tray_controller);
    builder = builder.on_menu_event(move |app, event| match event.id.as_ref() {
        MENU_SHOW_WINDOW => appearance::show_popover_window(app, &menu_core),
        MENU_HIDE_WINDOW => appearance::hide_popover_window(app, &menu_core),
        MENU_TOGGLE_SERVER => {
            let ctrl = Arc::clone(&menu_core);
            if menu_tray.server_is_running.load(Ordering::SeqCst) {
                tauri::async_runtime::spawn(async move {
                    if let Err(err) = ctrl.stop_core().await {
                        warn!("Tray server stop reported error: {err}");
                    }
                });
            } else {
                tauri::async_runtime::spawn(async move {
                    ctrl.start_core().await;
                });
            }
        }
        MENU_RESTART_SERVER => {
            let ctrl = Arc::clone(&menu_core);
            tauri::async_runtime::spawn(async move {
                if let Err(err) = ctrl.restart_core().await {
                    warn!("Tray server restart reported error: {err}");
                }
            });
        }
        MENU_EXIT_APP => trigger_safe_app_exit(app, &menu_core),
        _ => {}
    });

    let click_core = Arc::clone(controller);
    builder = builder.on_tray_icon_event(move |tray, event| {
        tauri_plugin_positioner::on_tray_event(tray.app_handle(), &event);

        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            appearance::toggle_popover_window(tray.app_handle(), &click_core, &last_resign_ms);
        }
    });

    builder.build(app)?;
    Ok(tray_controller)
}
