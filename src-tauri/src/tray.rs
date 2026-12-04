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

const TRAY_ICON_ID: &str = "slowmic-tray";
const MENU_SHOW_WINDOW: &str = "tray_show_window";
const MENU_HIDE_WINDOW: &str = "tray_hide_window";
const MENU_TOGGLE_SERVER: &str = "tray_toggle_server";
const MENU_RESTART_SERVER: &str = "tray_restart_server";
const MENU_EXIT_APP: &str = "tray_exit_app";

#[cfg(target_os = "macos")]
const TRAY_ICON_MACOS_BYTES: &[u8] = include_bytes!("../icons/tray-macos.png");
#[cfg(target_os = "windows")]
const TRAY_ICON_DARK_BYTES: &[u8] = include_bytes!("../icons/tray-dark.png");
#[cfg(target_os = "windows")]
const TRAY_ICON_LIGHT_BYTES: &[u8] = include_bytes!("../icons/tray-light.png");

#[cfg(target_os = "windows")]
fn windows_taskbar_uses_light_theme() -> bool {
    use std::ffi::c_void;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            hkey: *mut c_void,
            lp_sub_key: *const u16,
            lp_value: *const u16,
            dw_flags: u32,
            pdw_type: *mut u32,
            pv_data: *mut c_void,
            pcb_data: *mut u32,
        ) -> i32;
    }

    const HKEY_CURRENT_USER: *mut c_void = 0x8000_0001usize as *mut c_void;
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    const SUB_KEY: &[u16] = &[
        b'S' as u16,
        b'o' as u16,
        b'f' as u16,
        b't' as u16,
        b'w' as u16,
        b'a' as u16,
        b'r' as u16,
        b'e' as u16,
        b'\\' as u16,
        b'M' as u16,
        b'i' as u16,
        b'c' as u16,
        b'r' as u16,
        b'o' as u16,
        b's' as u16,
        b'o' as u16,
        b'f' as u16,
        b't' as u16,
        b'\\' as u16,
        b'W' as u16,
        b'i' as u16,
        b'n' as u16,
        b'd' as u16,
        b'o' as u16,
        b'w' as u16,
        b's' as u16,
        b'\\' as u16,
        b'C' as u16,
        b'u' as u16,
        b'r' as u16,
        b'r' as u16,
        b'e' as u16,
        b'n' as u16,
        b't' as u16,
        b'V' as u16,
        b'e' as u16,
        b'r' as u16,
        b's' as u16,
        b'i' as u16,
        b'o' as u16,
        b'n' as u16,
        b'\\' as u16,
        b'T' as u16,
        b'h' as u16,
        b'e' as u16,
        b'm' as u16,
        b'e' as u16,
        b's' as u16,
        b'\\' as u16,
        b'P' as u16,
        b'e' as u16,
        b'r' as u16,
        b's' as u16,
        b'o' as u16,
        b'n' as u16,
        b'a' as u16,
        b'l' as u16,
        b'i' as u16,
        b'z' as u16,
        b'e' as u16,
        0,
    ];
    const VALUE_NAME: &[u16] = &[
        b'S' as u16,
        b'y' as u16,
        b's' as u16,
        b't' as u16,
        b'e' as u16,
        b'm' as u16,
        b'U' as u16,
        b's' as u16,
        b'e' as u16,
        b's' as u16,
        b'L' as u16,
        b'i' as u16,
        b'g' as u16,
        b'h' as u16,
        b't' as u16,
        b'T' as u16,
        b'h' as u16,
        b'e' as u16,
        b'm' as u16,
        b'e' as u16,
        0,
    ];

    let mut value: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    // SAFETY: `SUB_KEY` and `VALUE_NAME` are static null-terminated UTF-16 strings, and
    // `value` is a stack `u32` whose byte size matches `size`.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            SUB_KEY.as_ptr(),
            VALUE_NAME.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    status == 0 && value != 0
}

fn load_tray_icon(app: &AppHandle) -> Option<tauri::image::Image<'_>> {
    #[cfg(target_os = "windows")]
    let bytes = if windows_taskbar_uses_light_theme() {
        TRAY_ICON_LIGHT_BYTES
    } else {
        TRAY_ICON_DARK_BYTES
    };
    #[cfg(target_os = "macos")]
    let bytes = TRAY_ICON_MACOS_BYTES;

    match tauri::image::Image::from_bytes(bytes) {
        Ok(icon) => Some(icon),
        Err(err) => {
            warn!("Failed to decode embedded tray icon: {err}");
            app.default_window_icon().cloned()
        }
    }
}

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

    /// Update the Windows tray icon when the OS taskbar theme changes.
    /// On macOS the template icon adapts automatically to light/dark menu bars.
    pub(crate) fn sync_theme(&self, app: &AppHandle) {
        #[cfg(target_os = "windows")]
        {
            if let Some(tray) = app.tray_by_id(TRAY_ICON_ID) {
                let _ = tray.set_icon(load_tray_icon(app));
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = app;
        }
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

    let mut builder = TrayIconBuilder::with_id(TRAY_ICON_ID)
        .menu(&menu)
        .tooltip(app_name)
        .show_menu_on_left_click(false);

    if let Some(icon) = load_tray_icon(app) {
        builder = builder.icon(icon);
    }

    #[cfg(target_os = "macos")]
    {
        builder = builder.icon_as_template(true);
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
