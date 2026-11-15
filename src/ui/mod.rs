pub mod app;
pub mod highlighter;
pub mod installer_wizard;
pub mod multi_cursor;
pub mod splash;
pub mod style;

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

/// Immediately hides all visible top-level windows belonging to this process so
/// clicking the Close (X) button removes the UI from screen & taskbar in <0.1ms
/// without waiting for OpenGL/winit event-loop teardown.
pub fn hide_current_process_windows() {
    if crate::launcher::gpu_driver::is_test_harness_active() {
        return;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
        use windows_sys::Win32::System::Threading::GetCurrentProcessId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowThreadProcessId, IsWindowVisible, ShowWindow, SW_HIDE,
        };

        unsafe extern "system" fn hide_owned_window(hwnd: HWND, target_pid: LPARAM) -> BOOL {
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == target_pid as u32 && IsWindowVisible(hwnd) != 0 {
                ShowWindow(hwnd, SW_HIDE);
            }
            1
        }

        let current_pid = GetCurrentProcessId() as isize;
        EnumWindows(Some(hide_owned_window), current_pid);
    }
}


