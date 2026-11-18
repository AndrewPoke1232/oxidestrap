pub mod app;
pub mod highlighter;
pub mod installer_wizard;
pub mod multi_cursor;
pub mod overlay_hud;
pub mod splash;
pub mod style;
pub mod tabs;

/// Focuses and restores an already-running OxideStrap main window (if one exists in another PID)
/// so clicking a shortcut or Tray icon never opens duplicate menu windows.
pub fn focus_existing_main_window() -> bool {
    if crate::launcher::gpu_driver::is_test_harness_active() {
        return false;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
        use windows_sys::Win32::System::Threading::GetCurrentProcessId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, SetForegroundWindow,
            ShowWindow, SW_RESTORE, SW_SHOW,
        };

        struct FocusSearch {
            self_pid: u32,
            found: HWND,
        }

        unsafe extern "system" fn find_main_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let st = &mut *(lparam as *mut FocusSearch);
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != 0 && pid != st.self_pid {
                let mut buf = [0u16; 128];
                let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
                if len > 0 {
                    let title = String::from_utf16_lossy(&buf[..len as usize]);
                    if title.starts_with("OxideStrap - Early Testing") {
                        st.found = hwnd;
                        return 0;
                    }
                }
            }
            1
        }

        let mut search = FocusSearch {
            self_pid: GetCurrentProcessId(),
            found: std::ptr::null_mut(),
        };
        EnumWindows(
            Some(find_main_proc),
            &mut search as *mut FocusSearch as LPARAM,
        );
        if !search.found.is_null() {
            if IsIconic(search.found) != 0 {
                ShowWindow(search.found, SW_RESTORE);
            } else {
                ShowWindow(search.found, SW_SHOW);
            }
            let _ = SetForegroundWindow(search.found);
            return true;
        }
    }
    false
}

/// Returns a titlebar drag region trimmed on the right so OS window dragging
/// never steals pointer events from top-right close/minimize/maximize buttons.
pub fn titlebar_drag_rect(
    titlebar_rect: eframe::egui::Rect,
    height: f32,
    reserved_right_width: f32,
) -> eframe::egui::Rect {
    let drag_w = (titlebar_rect.width() - reserved_right_width).max(0.0);
    eframe::egui::Rect::from_min_size(titlebar_rect.min, eframe::egui::vec2(drag_w, height))
}

fn enumerate_owned_windows_action(hide_window: bool, post_wm_close: bool) {
    if crate::launcher::gpu_driver::is_test_harness_active() {
        return;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT, WPARAM};
        use windows_sys::Win32::System::Threading::GetCurrentProcessId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, PostMessageW,
            ShowWindow, SW_HIDE, WM_CLOSE,
        };

        struct WindowActionState {
            target_pid: u32,
            hide_window: bool,
            post_wm_close: bool,
        }

        unsafe extern "system" fn apply_owned_window_action(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let state = &*(lparam as *const WindowActionState);
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == state.target_pid && IsWindowVisible(hwnd) != 0 {
                let mut rect = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if GetWindowRect(hwnd, &mut rect) != 0
                    && (rect.right - rect.left) > 50
                    && (rect.bottom - rect.top) > 50
                {
                    if state.post_wm_close {
                        let _ = PostMessageW(hwnd, WM_CLOSE, 0 as WPARAM, 0 as LPARAM);
                    }
                    if state.hide_window {
                        ShowWindow(hwnd, SW_HIDE);
                    }
                }
            }
            1
        }

        let state = WindowActionState {
            target_pid: GetCurrentProcessId(),
            hide_window,
            post_wm_close,
        };
        EnumWindows(
            Some(apply_owned_window_action),
            &state as *const WindowActionState as LPARAM,
        );
    }
}

/// Immediately hides all visible top-level windows belonging to this process so
/// closing after `close_requested()` removes the UI from screen and taskbar in <1ms.
pub fn hide_current_process_windows() {
    enumerate_owned_windows_action(true, false);
}

/// Requests native `WM_CLOSE` on visible owned windows without hiding `WS_VISIBLE` early,
/// preserving Win32 `WM_PAINT` delivery so winit/eframe finishes closing instead of idling hidden.
pub fn post_close_current_process_windows() {
    enumerate_owned_windows_action(false, true);
}

/// Arms a single exit backstop after state flush in case the event loop is minimized
/// or stalled on a graphics teardown path.
pub fn arm_fast_close_watchdog(timeout: std::time::Duration) {
    if cfg!(test) || crate::launcher::gpu_driver::is_test_harness_active() {
        return;
    }
    static ARMED: std::sync::Once = std::sync::Once::new();
    ARMED.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("fast-close-watchdog".to_string())
            .spawn(move || {
                std::thread::sleep(timeout);
                std::process::exit(0);
            });
    });
}

/// Drives unified fast window close for `MainWindow` and `SplashApp`.
/// Only hides immediately when `close_requested()` is already latched for this frame;
/// otherwise posts `WM_CLOSE` + `ViewportCommand::Close` so Win32 delivers the closing paint.
pub fn drive_fast_close_frame(ctx: &eframe::egui::Context) {
    if ctx.input(|i| i.viewport().close_requested()) {
        hide_current_process_windows();
    } else {
        post_close_current_process_windows();
    }
    arm_fast_close_watchdog(std::time::Duration::from_millis(600));
    ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Close);
    ctx.request_repaint();
}

/// Handles subsequent closing frames once `is_closing` is latched, hiding the window as
/// soon as `close_requested()` becomes true so normal winit exit completes in one paint.
pub fn handle_closing_repaint(ctx: &eframe::egui::Context) {
    if ctx.input(|i| i.viewport().close_requested()) {
        hide_current_process_windows();
    }
}


