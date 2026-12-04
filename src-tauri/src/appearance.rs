//! Native OS window presentation and platform-specific UX:
//! - macOS: `ActivationPolicy::Accessory` menu bar `NSPanel` popover anchored
//!   to the tray icon via `tauri-plugin-positioner` with resign-key dismissal,
//!   rendered as an opaque pitch-black `#000000` surface with `0px` square corners.
//! - Windows: opaque pitch-black `#000000` frameless floating window with DWM
//!   square corners (`DWMWCP_DONOTROUND`) and no OS border tint (`DWMWA_COLOR_NONE`),
//!   preserving user drag position.

use std::sync::atomic::AtomicU64;
#[cfg(target_os = "macos")]
use std::sync::atomic::Ordering;
use std::sync::Arc;
#[cfg(target_os = "macos")]
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(target_os = "macos")]
use tauri::PhysicalPosition;
use tauri::{AppHandle, Manager, WebviewWindow};
#[cfg(target_os = "macos")]
use tracing::warn;

use crate::core_bridge::CoreController;

#[cfg(any(target_os = "macos", test))]
const REOPEN_DEBOUNCE_MS: u64 = 250;

/// Return current Unix epoch milliseconds for lightweight click/focus debounce.
#[cfg(target_os = "macos")]
pub(crate) fn current_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Prevent a tray left-click from immediately reopening the macOS popover right
/// after clicking the tray icon caused `window_did_resign_key` to hide it.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn should_suppress_reopen_after_resign(last_resign_ms: u64, now_ms: u64) -> bool {
    last_resign_ms > 0 && now_ms.saturating_sub(last_resign_ms) < REOPEN_DEBOUNCE_MS
}

#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, Copy)]
pub(crate) struct RectI32 {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Compute screen-clamped window top-left coordinates anchored directly below
/// a tray icon rectangle on macOS.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn anchor_popover_below_rect(
    tray: RectI32,
    win_size: (i32, i32),
    monitor: RectI32,
) -> (i32, i32) {
    let (win_w, win_h) = win_size;
    let raw_x = tray.x + (tray.width / 2) - (win_w / 2);
    let raw_y = tray.y + tray.height;
    let max_x = monitor.x + (monitor.width - win_w).max(0);
    let max_y = monitor.y + (monitor.height - win_h).max(0);
    (raw_x.clamp(monitor.x, max_x), raw_y.clamp(monitor.y, max_y))
}

#[cfg(target_os = "windows")]
fn configure_windows_opaque_square_window(window: &WebviewWindow) {
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: *mut std::ffi::c_void,
            dw_attribute: u32,
            pv_attribute: *const std::ffi::c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_DONOTROUND: u32 = 1;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;

    if let Ok(hwnd) = window.hwnd() {
        let corner_pref = DWMWCP_DONOTROUND;
        let border_none = DWMWA_COLOR_NONE;
        // SAFETY: `hwnd.0` is a valid top-level HWND owned by Tauri on the main thread,
        // and each attribute pointer references a stack `u32` of size `size_of::<u32>()`.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd.0,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&corner_pref as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd.0,
                DWMWA_BORDER_COLOR,
                (&border_none as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
}

#[cfg(target_os = "macos")]
#[allow(clippy::unused_unit)]
mod macos_panel {
    use super::*;
    use tauri_nspanel::{
        tauri_panel, CollectionBehavior, ManagerExt, PanelLevel, StyleMask, WebviewWindowExt,
    };

    tauri_panel! {
        panel!(SlowMicPanel {
            config: {
                can_become_key_window: true,
                can_become_main_window: false,
                is_floating_panel: true,
                becomes_key_only_if_needed: false,
                hides_on_deactivate: false
            }
        })

        panel_event!(SlowMicPanelDelegate {
            window_did_resign_key(notification: &NSNotification) -> (),
            window_should_close(sender: &NSWindow) -> Bool
        })
    }

    /// Convert the `main` Tauri window into an opaque square floating `NSPanel`
    /// popover configured to sit across all Spaces / full-screen apps and auto-dismiss on focus loss.
    pub(crate) fn setup_macos_panel(
        app: &AppHandle,
        window: &WebviewWindow,
        controller: &Arc<CoreController>,
        last_resign_ms: Arc<AtomicU64>,
    ) {
        let panel = match window.to_panel::<SlowMicPanel>() {
            Ok(panel) => panel,
            Err(err) => {
                warn!("Failed to convert main window to NSPanel: {err}");
                return;
            }
        };

        panel.set_level(PanelLevel::Status.value());
        panel.set_floating_panel(true);
        panel.set_hides_on_deactivate(false);
        panel.set_released_when_closed(false);
        panel.set_transparent(false);
        panel.set_has_shadow(true);
        panel.set_corner_radius(0.0);

        if let Err(err) = panel.add_style_mask(StyleMask::empty().nonactivating_panel().into()) {
            warn!("Failed to add NonactivatingPanel style mask: {err}");
        }

        panel.set_collection_behavior(
            CollectionBehavior::new()
                .can_join_all_spaces()
                .full_screen_auxiliary()
                .transient()
                .value(),
        );

        let delegate = SlowMicPanelDelegate::new();

        let resign_app = app.clone();
        let resign_ctrl = Arc::clone(controller);
        let resign_stamp = Arc::clone(&last_resign_ms);
        delegate.window_did_resign_key(move |_| {
            resign_stamp.store(current_epoch_ms(), Ordering::SeqCst);
            if let Ok(p) = resign_app.get_webview_panel("main") {
                p.hide();
            }
            resign_ctrl.set_window_visible(false);
        });

        let close_app = app.clone();
        let close_ctrl = Arc::clone(controller);
        delegate.window_should_close(move |_| {
            if let Ok(p) = close_app.get_webview_panel("main") {
                p.hide();
            }
            close_ctrl.set_window_visible(false);
            Bool::NO
        });

        panel.set_event_handler(Some(delegate.as_ref()));
    }

    pub(crate) fn show_popover(app: &AppHandle, controller: &CoreController) {
        position_popover_near_tray(app);
        if let Ok(panel) = app.get_webview_panel("main") {
            panel.show_and_make_key();
        } else if let Some(window) = app.get_webview_window("main") {
            let _ = window.show();
            let _ = window.set_focus();
        }
        controller.set_window_visible(true);
    }

    pub(crate) fn hide_popover(app: &AppHandle, controller: &CoreController) {
        if let Ok(panel) = app.get_webview_panel("main") {
            panel.hide();
        } else if let Some(window) = app.get_webview_window("main") {
            let _ = window.hide();
        }
        controller.set_window_visible(false);
    }

    pub(crate) fn toggle_popover(
        app: &AppHandle,
        controller: &CoreController,
        last_resign_ms: &AtomicU64,
    ) {
        let is_visible = app
            .get_webview_panel("main")
            .map(|p| p.is_visible())
            .or_else(|_| {
                app.get_webview_window("main")
                    .map(|w| w.is_visible().unwrap_or(false))
                    .ok_or(())
            })
            .unwrap_or(false);

        if is_visible {
            hide_popover(app, controller);
            return;
        }

        let resigned_at = last_resign_ms.swap(0, Ordering::SeqCst);
        if should_suppress_reopen_after_resign(resigned_at, current_epoch_ms()) {
            return;
        }

        show_popover(app, controller);
    }

    pub(crate) fn position_popover_near_tray(app: &AppHandle) {
        use tauri_plugin_positioner::{Position, WindowExt};

        let Some(window) = app.get_webview_window("main") else {
            return;
        };

        // Prefer live tray event coordinates tracked by `tauri-plugin-positioner`.
        if window
            .move_window_constrained(Position::TrayBottomCenter)
            .is_ok()
        {
            return;
        }

        // Before the first tray click/hover, try reading the icon rect directly
        // from Tauri's tray handle and fall back to TopRight if unavailable.
        if let Some(tray) = app.tray_by_id("slowmic-tray") {
            if let Ok(Some(rect)) = tray.rect() {
                if let (Ok(win_size), Ok(Some(monitor))) =
                    (window.outer_size(), window.current_monitor())
                {
                    let scale = monitor.scale_factor();
                    let rect_pos = rect.position.to_physical::<i32>(scale);
                    let rect_size = rect.size.to_physical::<i32>(scale);
                    let mon_pos = monitor.position();
                    let mon_size = monitor.size();

                    let (x, y) = anchor_popover_below_rect(
                        RectI32 {
                            x: rect_pos.x,
                            y: rect_pos.y,
                            width: rect_size.width,
                            height: rect_size.height,
                        },
                        (win_size.width as i32, win_size.height as i32),
                        RectI32 {
                            x: mon_pos.x,
                            y: mon_pos.y,
                            width: mon_size.width as i32,
                            height: mon_size.height as i32,
                        },
                    );
                    let _ = window.set_position(PhysicalPosition::new(x, y));
                    return;
                }
            }
        }

        let _ = window.move_window(Position::TopRight);
    }
}

/// Initialize platform-specific desktop shell behavior (macOS opaque square `NSPanel`
/// popover or Windows centered opaque square window).
pub(crate) fn setup_native_window(
    app: &AppHandle,
    window: &WebviewWindow,
    controller: &Arc<CoreController>,
    last_resign_ms: Arc<AtomicU64>,
) {
    let win_for_main = window.clone();
    let app_for_main = app.clone();
    let ctrl_for_main = Arc::clone(controller);

    let _ = window.run_on_main_thread(move || {
        let _ = win_for_main.set_background_color(Some(tauri::window::Color(0, 0, 0, 255)));

        #[cfg(target_os = "macos")]
        {
            macos_panel::setup_macos_panel(
                &app_for_main,
                &win_for_main,
                &ctrl_for_main,
                last_resign_ms,
            );
            macos_panel::show_popover(&app_for_main, &ctrl_for_main);
        }

        #[cfg(target_os = "windows")]
        {
            let _ = (app_for_main, ctrl_for_main, last_resign_ms);
            configure_windows_opaque_square_window(&win_for_main);
            let _ = win_for_main.center();
        }
    });
}

/// Show and focus the main desktop popover/floating window and re-enable VU updates.
pub(crate) fn show_popover_window(app: &AppHandle, controller: &Arc<CoreController>) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    #[cfg(target_os = "macos")]
    {
        let handle = app.clone();
        let ctrl = Arc::clone(controller);
        let _ = window.run_on_main_thread(move || {
            macos_panel::show_popover(&handle, &ctrl);
        });
    }
    #[cfg(target_os = "windows")]
    {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        controller.set_window_visible(true);
    }
}

/// Hide the desktop popover/floating window without stopping Core and pause VU updates.
pub(crate) fn hide_popover_window(app: &AppHandle, controller: &Arc<CoreController>) {
    #[cfg(target_os = "macos")]
    {
        if let Some(window) = app.get_webview_window("main") {
            let handle = app.clone();
            let ctrl = Arc::clone(controller);
            let _ = window.run_on_main_thread(move || {
                macos_panel::hide_popover(&handle, &ctrl);
            });
            return;
        }
        controller.set_window_visible(false);
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.hide();
        }
        controller.set_window_visible(false);
    }
}

/// Toggle visibility when the user left-clicks the tray icon.
pub(crate) fn toggle_popover_window(
    app: &AppHandle,
    controller: &Arc<CoreController>,
    last_resign_ms: &Arc<AtomicU64>,
) {
    #[cfg(target_os = "macos")]
    {
        if let Some(window) = app.get_webview_window("main") {
            let handle = app.clone();
            let ctrl = Arc::clone(controller);
            let stamp = Arc::clone(last_resign_ms);
            let _ = window.run_on_main_thread(move || {
                macos_panel::toggle_popover(&handle, &ctrl, &stamp);
            });
        }
    }
    #[cfg(target_os = "windows")]
    {
        let _ = last_resign_ms;
        if let Some(window) = app.get_webview_window("main") {
            let visible = window.is_visible().unwrap_or(false);
            if visible {
                hide_popover_window(app, controller);
            } else {
                show_popover_window(app, controller);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{anchor_popover_below_rect, should_suppress_reopen_after_resign, RectI32};

    #[test]
    fn reopen_debounce_suppresses_click_right_after_resign_key() {
        assert!(!should_suppress_reopen_after_resign(0, 10_000));
        assert!(should_suppress_reopen_after_resign(10_000, 10_100));
        assert!(!should_suppress_reopen_after_resign(10_000, 10_300));
    }

    #[test]
    fn popover_anchor_stays_clamped_within_monitor_bounds() {
        let monitor = RectI32 {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        // Near right edge of 1920x1080 screen: 420px window must not overflow past x = 1500.
        let (x, y) = anchor_popover_below_rect(
            RectI32 {
                x: 1850,
                y: 0,
                width: 28,
                height: 25,
            },
            (420, 540),
            monitor,
        );
        assert_eq!(x, 1500);
        assert_eq!(y, 25);

        // Centered icon keeps popover centered beneath icon.
        let (cx, cy) = anchor_popover_below_rect(
            RectI32 {
                x: 900,
                y: 0,
                width: 40,
                height: 25,
            },
            (420, 540),
            monitor,
        );
        assert_eq!(cx, 710);
        assert_eq!(cy, 25);
    }
}
