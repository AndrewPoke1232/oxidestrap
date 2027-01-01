pub mod app;
pub mod aurora_volumetric;
pub mod cursor_overlay;
pub mod flag_assets;
pub mod globe_geo;
pub mod highlighter;
pub mod i18n;
pub mod icons;
pub mod installer_wizard;
pub mod multi_cursor;
pub mod overlay_hud;
pub mod splash;
pub mod style;
pub mod tabs;
pub mod theme_media;
pub mod themes;

/// Focuses and restores an already-running OxideStrap main window (if one exists in another PID)
/// so clicking a shortcut or Tray icon never opens duplicate menu windows.
pub fn focus_existing_main_window() -> bool {
    if crate::launcher::gpu_driver::is_test_harness_active() {
        return false;
    }
    #[cfg(windows)]
    unsafe {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{
            CloseHandle, BOOL, HWND, INVALID_HANDLE_VALUE, LPARAM,
        };
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, SetForegroundWindow,
            ShowWindow, SW_RESTORE, SW_SHOW,
        };

        let self_exe_basename: Vec<u16> = match std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_os_string()))
        {
            Some(name) if !name.is_empty() => name.encode_wide().collect(),
            _ => return false,
        };

        unsafe fn pid_matches_exe_basename(pid: u32, expected_basename: &[u16]) -> bool {
            if pid == 0 || pid == 4 || expected_basename.is_empty() {
                return false;
            }
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                return false;
            }
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
            CloseHandle(handle);
            if ok == 0 || len == 0 {
                return false;
            }
            let wide = &buf[..(len as usize).min(buf.len())];
            let basename = match wide
                .iter()
                .rposition(|&c| c == b'\\' as u16 || c == b'/' as u16)
            {
                Some(idx) => &wide[idx + 1..],
                None => wide,
            };
            basename.len() == expected_basename.len()
                && basename.iter().zip(expected_basename.iter()).all(|(&a, &b)| {
                    if a <= 0x7F && b <= 0x7F {
                        (a as u8).eq_ignore_ascii_case(&(b as u8))
                    } else {
                        a == b
                    }
                })
        }

        struct FocusSearch<'a> {
            self_pid: u32,
            self_exe_basename: &'a [u16],
            found: HWND,
        }

        unsafe extern "system" fn find_main_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let st = &mut *(lparam as *mut FocusSearch<'_>);
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != 0 && pid != st.self_pid {
                let mut buf = [0u16; 128];
                let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
                if len > 0 {
                    let title = String::from_utf16_lossy(&buf[..len as usize]);
                    if (title.starts_with("OxideStrap (v")
                        || title.starts_with("OxideStrap - Early Testing"))
                        && pid_matches_exe_basename(pid, st.self_exe_basename)
                    {
                        st.found = hwnd;
                        return 0;
                    }
                }
            }
            1
        }

        let mut search = FocusSearch {
            self_pid: GetCurrentProcessId(),
            self_exe_basename: &self_exe_basename,
            found: std::ptr::null_mut(),
        };
        EnumWindows(
            Some(find_main_proc),
            &mut search as *mut FocusSearch<'_> as LPARAM,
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
            EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
            PostMessageW, ShowWindow, SW_HIDE, WM_CLOSE,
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
                let is_minimized = IsIconic(hwnd) != 0;
                let has_window_size = GetWindowRect(hwnd, &mut rect) != 0
                    && (rect.right - rect.left) > 50
                    && (rect.bottom - rect.top) > 50;
                if is_minimized || has_window_size {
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

/// Pointer travel threshold (in logical pixels) before a press over empty window
/// space escalates into a native OS window drag (`ViewportCommand::StartDrag`),
/// preserving normal clicks and double-clicks below this distance.
pub const ANYWHERE_DRAG_THRESHOLD_PX: f32 = 3.0;

/// Evaluates whether a primary pointer gesture over non-interactive window space
/// should initiate a native OS window drag (`ViewportCommand::StartDrag`).
pub fn evaluate_anywhere_window_drag(
    drag_armed: &mut bool,
    primary_pressed: bool,
    primary_down: bool,
    is_using_pointer: bool,
    modal_blocking: bool,
    press_origin: Option<eframe::egui::Pos2>,
    latest_pos: Option<eframe::egui::Pos2>,
) -> bool {
    if !primary_down || modal_blocking {
        *drag_armed = false;
        return false;
    }
    if primary_pressed {
        *drag_armed = !is_using_pointer;
    }
    if is_using_pointer {
        *drag_armed = false;
        return false;
    }
    if *drag_armed {
        if let (Some(origin), Some(pos)) = (press_origin, latest_pos) {
            if origin.distance(pos) >= ANYWHERE_DRAG_THRESHOLD_PX {
                *drag_armed = false;
                return true;
            }
        }
    }
    false
}

/// Hit-test width along the 4 straight edges of a borderless window (logical pixels).
pub const BORDER_RESIZE_EDGE_PX: f32 = 6.0;

/// Hit-test corner square size for diagonal borderless window resizing (logical pixels).
pub const BORDER_RESIZE_CORNER_PX: f32 = 12.0;

/// Outer rim thickness along the top-right corner so resizing never steals clicks from the Close button.
const TOP_RIGHT_RESIZE_RIM_PX: f32 = 4.5;

/// Detects which of the 8 borderless window resize edges or corners `pos` lies on.
/// Returns `None` when maximized, blocked by a modal, on degenerate windows, outside `screen_rect`,
/// or inside the protected inner Close-button area of the top-right corner.
pub fn detect_window_resize_direction(
    screen_rect: eframe::egui::Rect,
    pos: eframe::egui::Pos2,
    is_maximized: bool,
    modal_blocking: bool,
) -> Option<eframe::egui::ResizeDirection> {
    if is_maximized
        || modal_blocking
        || !(screen_rect.width() > 40.0 && screen_rect.height() > 40.0)
        || !screen_rect.contains(pos)
    {
        return None;
    }

    let left_dist = pos.x - screen_rect.left();
    let right_dist = screen_rect.right() - pos.x;
    let top_dist = pos.y - screen_rect.top();
    let bottom_dist = screen_rect.bottom() - pos.y;

    if left_dist <= BORDER_RESIZE_CORNER_PX && top_dist <= BORDER_RESIZE_CORNER_PX {
        return Some(eframe::egui::ResizeDirection::NorthWest);
    }
    if right_dist <= BORDER_RESIZE_CORNER_PX && top_dist <= BORDER_RESIZE_CORNER_PX {
        // Protect the inner top-right Close button: only the outer 4.5px rim triggers NorthEast.
        if right_dist <= TOP_RIGHT_RESIZE_RIM_PX || top_dist <= TOP_RIGHT_RESIZE_RIM_PX {
            return Some(eframe::egui::ResizeDirection::NorthEast);
        }
        return None;
    }
    if left_dist <= BORDER_RESIZE_CORNER_PX && bottom_dist <= BORDER_RESIZE_CORNER_PX {
        return Some(eframe::egui::ResizeDirection::SouthWest);
    }
    if right_dist <= BORDER_RESIZE_CORNER_PX && bottom_dist <= BORDER_RESIZE_CORNER_PX {
        return Some(eframe::egui::ResizeDirection::SouthEast);
    }

    if left_dist <= BORDER_RESIZE_EDGE_PX {
        return Some(eframe::egui::ResizeDirection::West);
    }
    if right_dist <= BORDER_RESIZE_EDGE_PX {
        return Some(eframe::egui::ResizeDirection::East);
    }
    if top_dist <= BORDER_RESIZE_EDGE_PX {
        return Some(eframe::egui::ResizeDirection::North);
    }
    if bottom_dist <= BORDER_RESIZE_EDGE_PX {
        return Some(eframe::egui::ResizeDirection::South);
    }

    None
}

/// Maps a borderless window `ResizeDirection` to the matching OS resize cursor icon.
pub fn resize_direction_cursor_icon(
    dir: eframe::egui::ResizeDirection,
) -> eframe::egui::CursorIcon {
    match dir {
        eframe::egui::ResizeDirection::North | eframe::egui::ResizeDirection::South => {
            eframe::egui::CursorIcon::ResizeVertical
        }
        eframe::egui::ResizeDirection::East | eframe::egui::ResizeDirection::West => {
            eframe::egui::CursorIcon::ResizeHorizontal
        }
        eframe::egui::ResizeDirection::NorthWest | eframe::egui::ResizeDirection::SouthEast => {
            eframe::egui::CursorIcon::ResizeNwSe
        }
        eframe::egui::ResizeDirection::NorthEast | eframe::egui::ResizeDirection::SouthWest => {
            eframe::egui::CursorIcon::ResizeNeSw
        }
    }
}

/// Handles 8-edge native OS resizing for borderless windows, setting the resize cursor on hover,
/// disarming window drag, and emitting `ViewportCommand::BeginResize` on primary press.
/// Returns `true` when the pointer is active on a resize edge and callers should skip window drag.
pub fn handle_borderless_window_resize(
    ctx: &eframe::egui::Context,
    is_maximized: bool,
    modal_blocking: bool,
    drag_armed: &mut bool,
) -> bool {
    if is_maximized || modal_blocking {
        return false;
    }

    let (pointer_pos, primary_pressed) = ctx.input(|i| {
        let pos = i.pointer.hover_pos().or_else(|| {
            if i.pointer.primary_pressed() {
                i.pointer.interact_pos()
            } else {
                None
            }
        });
        (pos, i.pointer.primary_pressed())
    });
    let Some(pos) = pointer_pos else {
        return false;
    };
    let Some(dir) =
        detect_window_resize_direction(ctx.screen_rect(), pos, is_maximized, modal_blocking)
    else {
        return false;
    };

    if ctx.is_using_pointer() {
        return false;
    }

    ctx.set_cursor_icon(resize_direction_cursor_icon(dir));
    *drag_armed = false;
    if primary_pressed {
        ctx.send_viewport_cmd(eframe::egui::ViewportCommand::BeginResize(dir));
    }
    true
}

/// Paints a subtle 3-line diagonal corner resize grip in the bottom-right corner of the window.
/// No-op when `is_maximized` is true or the window rect is degenerate.
pub fn paint_window_resize_grip(
    painter: &eframe::egui::Painter,
    screen_rect: eframe::egui::Rect,
    color: eframe::egui::Color32,
    is_maximized: bool,
) {
    if is_maximized || !(screen_rect.width() > 40.0 && screen_rect.height() > 40.0) {
        return;
    }
    let corner = screen_rect.max - eframe::egui::vec2(4.0, 4.0);
    let stroke = eframe::egui::Stroke::new(1.2_f32, color);
    for offset in [4.0_f32, 8.0, 12.0] {
        painter.line_segment(
            [
                eframe::egui::pos2(corner.x - offset, corner.y),
                eframe::egui::pos2(corner.x, corner.y - offset),
            ],
            stroke,
        );
    }
}

/// Allows dragging the main window from any non-interactive surface while keeping
/// buttons, sliders, text inputs, scrollbars, and top-bar double-click maximize intact.
#[allow(dead_code)]
pub fn handle_anywhere_window_drag(
    ctx: &eframe::egui::Context,
    drag_armed: &mut bool,
    is_maximized: &mut bool,
    modal_blocking: bool,
) {
    handle_anywhere_window_drag_with_bounds(
        ctx,
        drag_armed,
        is_maximized,
        modal_blocking,
        42.0,
        152.0,
    );
}

/// Allows dragging the main window from any non-interactive surface with caller-specified
/// live titlebar height and right-side control cluster width for double-click maximize exclusion.
pub fn handle_anywhere_window_drag_with_bounds(
    ctx: &eframe::egui::Context,
    drag_armed: &mut bool,
    is_maximized: &mut bool,
    modal_blocking: bool,
    titlebar_height: f32,
    reserved_right_width: f32,
) {
    let top_drag_rect =
        titlebar_drag_rect(ctx.screen_rect(), titlebar_height, reserved_right_width);
    let (primary_pressed, primary_down, press_origin, latest_pos, double_clicked_in_rect) =
        ctx.input(|i| {
            let dbl = i
                .pointer
                .button_double_clicked(eframe::egui::PointerButton::Primary)
                && i.pointer
                    .interact_pos()
                    .map_or(false, |p| top_drag_rect.contains(p));
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.press_origin(),
                i.pointer.latest_pos(),
                dbl,
            )
        });
    let using_pointer = ctx.is_using_pointer();
    let double_click_eligible = *drag_armed || (primary_pressed && !using_pointer);
    let double_clicked_top = !modal_blocking
        && double_click_eligible
        && !using_pointer
        && double_clicked_in_rect;
    if double_clicked_top {
        *drag_armed = false;
        *is_maximized = !*is_maximized;
        ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Maximized(*is_maximized));
        return;
    }

    if evaluate_anywhere_window_drag(
        drag_armed,
        primary_pressed,
        primary_down,
        using_pointer,
        modal_blocking,
        press_origin,
        latest_pos,
    ) {
        ctx.send_viewport_cmd(eframe::egui::ViewportCommand::StartDrag);
    }
}

/// Handles subsequent closing frames once `is_closing` is latched, hiding the window as
/// soon as `close_requested()` becomes true so normal winit exit completes in one paint.
pub fn handle_closing_repaint(ctx: &eframe::egui::Context) {
    if ctx.input(|i| i.viewport().close_requested()) {
        hide_current_process_windows();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn test_anywhere_drag_arms_only_on_non_interactive_press_and_fires_once() {
        let mut armed = false;
        let origin = Some(pos2(300.0, 220.0));

        // Initial press on empty area: arms, does not start drag yet (< 3px)
        assert!(!evaluate_anywhere_window_drag(
            &mut armed,
            true,
            true,
            false,
            false,
            origin,
            Some(pos2(301.0, 221.0)),
        ));
        assert!(armed);

        // Moving >= 3px initiates drag once and disarms so subsequent frames do not spam StartDrag
        assert!(evaluate_anywhere_window_drag(
            &mut armed,
            false,
            true,
            false,
            false,
            origin,
            Some(pos2(304.0, 220.0)),
        ));
        assert!(!armed);

        // Still holding button on next frame does not re-trigger
        assert!(!evaluate_anywhere_window_drag(
            &mut armed,
            false,
            true,
            false,
            false,
            origin,
            Some(pos2(350.0, 260.0)),
        ));
    }

    #[test]
    fn test_anywhere_drag_ignores_widget_drags_even_after_leaving_widget() {
        let mut armed = false;
        let origin = Some(pos2(120.0, 80.0));

        // Initial press starts on a button/slider/TextEdit (is_using_pointer == true)
        assert!(!evaluate_anywhere_window_drag(
            &mut armed,
            true,
            true,
            true,
            false,
            origin,
            origin,
        ));
        assert!(!armed);

        // Even if pointer leaves widget and egui drops pointer capture, window drag stays disarmed
        assert!(!evaluate_anywhere_window_drag(
            &mut armed,
            false,
            true,
            false,
            false,
            origin,
            Some(pos2(160.0, 100.0)),
        ));
        assert!(!armed);
    }

    #[test]
    fn test_anywhere_drag_blocked_by_modals_and_release() {
        let mut armed = false;
        let origin = Some(pos2(400.0, 300.0));

        assert!(!evaluate_anywhere_window_drag(
            &mut armed,
            true,
            true,
            false,
            true,
            origin,
            Some(pos2(420.0, 310.0)),
        ));
        assert!(!armed);

        // Arm cleanly, then release pointer before threshold -> must disarm cleanly
        assert!(!evaluate_anywhere_window_drag(
            &mut armed,
            true,
            true,
            false,
            false,
            origin,
            origin,
        ));
        assert!(armed);
        assert!(!evaluate_anywhere_window_drag(
            &mut armed,
            false,
            false,
            false,
            false,
            origin,
            Some(pos2(420.0, 320.0)),
        ));
        assert!(!armed);
    }

    #[test]
    fn test_full_egui_context_anywhere_drag_across_panels_and_scroll_area() {
        use eframe::egui;

        #[derive(Clone, Copy)]
        struct FrameCoords {
            btn_rect: egui::Rect,
            slider_rect: egui::Rect,
            edit_rect: egui::Rect,
            empty_card_pos: egui::Pos2,
            static_label_pos: egui::Pos2,
            status_right_pos: egui::Pos2,
        }

        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::apply_theme(&ctx);
        let screen = egui::Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(780.0, 580.0));
        let mut drag_armed = false;
        let mut is_maximized = false;
        let mut slider_val = 50.0_f32;
        let mut text_buf = "hello".to_string();

        let mut step_frame =
            |events: Vec<egui::Event>| -> (Vec<egui::ViewportCommand>, FrameCoords) {
                let mut coords = FrameCoords {
                    btn_rect: egui::Rect::NOTHING,
                    slider_rect: egui::Rect::NOTHING,
                    edit_rect: egui::Rect::NOTHING,
                    empty_card_pos: pos2(680.0, 220.0),
                    static_label_pos: pos2(160.0, 120.0),
                    status_right_pos: pos2(700.0, 566.0),
                };
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                };
                let out = ctx.run(raw, |ctx| {
                    egui::TopBottomPanel::bottom("test_status").show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            let _ = ui.add(
                                egui::Label::new("Status: Ready").sense(egui::Sense::click()),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let r = ui.weak("Native Rust | Auto-Save: ON");
                                    coords.status_right_pos = r.rect.center();
                                },
                            );
                        });
                    });

                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("OXIDESTRAP");
                            let _ = ui.button("Save");
                        });
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .drag_to_scroll(false)
                            .show(ui, |ui| {
                                let card_resp = ui.group(|ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.heading("Overview");
                                    coords.static_label_pos = ui
                                        .label(
                                            "Static non-interactive paragraph inside scrollable card",
                                        )
                                        .rect
                                        .center();
                                    ui.horizontal(|ui| {
                                        coords.btn_rect = ui.button("Action").rect;
                                        coords.slider_rect = ui
                                            .add(egui::Slider::new(&mut slider_val, 0.0..=100.0))
                                            .rect;
                                        coords.edit_rect = ui
                                            .add(egui::TextEdit::singleline(&mut text_buf))
                                            .rect;
                                    });
                                    ui.add_space(180.0);
                                });
                                coords.empty_card_pos = pos2(
                                    card_resp.response.rect.right() - 40.0,
                                    card_resp.response.rect.bottom() - 40.0,
                                );
                            });
                    });

                    handle_anywhere_window_drag(ctx, &mut drag_armed, &mut is_maximized, false);
                });
                let cmds = out
                    .viewport_output
                    .get(&egui::ViewportId::ROOT)
                    .map(|v| v.commands.clone())
                    .unwrap_or_default();
                (cmds, coords)
            };

        // Warm-up layout frames so widget rects resolve
        step_frame(vec![]);
        let (_, coords) = step_frame(vec![]);

        let has_start_drag = |cmds: &[egui::ViewportCommand]| {
            cmds.iter()
                .any(|c| matches!(c, egui::ViewportCommand::StartDrag))
        };

        // 1. Drag from empty card space inside ScrollArea emits StartDrag cleanly
        let (cmds_hover, _) = step_frame(vec![egui::Event::PointerMoved(coords.empty_card_pos)]);
        assert!(!has_start_drag(&cmds_hover));
        let (cmds_press, _) = step_frame(vec![egui::Event::PointerButton {
            pos: coords.empty_card_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(!has_start_drag(&cmds_press));
        let (cmds_drag, _) = step_frame(vec![egui::Event::PointerMoved(
            coords.empty_card_pos + egui::vec2(12.0, 8.0),
        )]);
        assert!(has_start_drag(&cmds_drag));
        step_frame(vec![egui::Event::PointerButton {
            pos: coords.empty_card_pos + egui::vec2(12.0, 8.0),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);

        // 2. Drag from static paragraph label inside ScrollArea card emits StartDrag cleanly
        step_frame(vec![egui::Event::PointerMoved(coords.static_label_pos)]);
        step_frame(vec![egui::Event::PointerButton {
            pos: coords.static_label_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        let (cmds_label_drag, _) = step_frame(vec![egui::Event::PointerMoved(
            coords.static_label_pos + egui::vec2(10.0, 8.0),
        )]);
        assert!(has_start_drag(&cmds_label_drag));
        step_frame(vec![egui::Event::PointerButton {
            pos: coords.static_label_pos + egui::vec2(10.0, 8.0),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);

        // 3. Drag from non-interactive bottom status bar label emits StartDrag cleanly
        step_frame(vec![egui::Event::PointerMoved(coords.status_right_pos)]);
        step_frame(vec![egui::Event::PointerButton {
            pos: coords.status_right_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        let (cmds_status_drag, _) = step_frame(vec![egui::Event::PointerMoved(
            coords.status_right_pos + egui::vec2(-10.0, -6.0),
        )]);
        assert!(has_start_drag(&cmds_status_drag));
        step_frame(vec![egui::Event::PointerButton {
            pos: coords.status_right_pos + egui::vec2(-10.0, -6.0),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);

        // 4. Pressing & dragging on Action button, Slider, or TextEdit must NEVER emit StartDrag
        for widget_center in [
            coords.btn_rect.center(),
            coords.slider_rect.center(),
            coords.edit_rect.center(),
        ] {
            step_frame(vec![egui::Event::PointerMoved(widget_center)]);
            let (p_cmds, _) = step_frame(vec![egui::Event::PointerButton {
                pos: widget_center,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }]);
            assert!(!has_start_drag(&p_cmds));
            let (d_cmds, _) = step_frame(vec![egui::Event::PointerMoved(
                widget_center + egui::vec2(25.0, 15.0),
            )]);
            assert!(!has_start_drag(&d_cmds));
            step_frame(vec![egui::Event::PointerButton {
                pos: widget_center + egui::vec2(25.0, 15.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
    }

    #[test]
    fn test_top_bar_double_click_maximize_ignores_buttons_and_right_controls() {
        use eframe::egui;

        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::apply_theme(&ctx);
        let screen = egui::Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(780.0, 580.0));
        let mut drag_armed = false;
        let mut is_maximized = false;
        let mut top_btn_rect = egui::Rect::NOTHING;
        let mut sim_time = 0.0_f64;

        let step = |sim_time: &mut f64,
                    drag_armed: &mut bool,
                    is_maximized: &mut bool,
                    top_btn_rect: &mut egui::Rect,
                    dt: f64,
                    events: Vec<egui::Event>|
         -> Vec<egui::ViewportCommand> {
            *sim_time += dt;
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(*sim_time),
                events,
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                egui::TopBottomPanel::top("test_top").show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        *top_btn_rect = ui.button("TabBtn").rect;
                        ui.add_space(200.0);
                    });
                });
                egui::CentralPanel::default().show(ctx, |_| {});
                handle_anywhere_window_drag(ctx, drag_armed, is_maximized, false);
            });
            out.viewport_output
                .get(&egui::ViewportId::ROOT)
                .map(|v| v.commands.clone())
                .unwrap_or_default()
        };

        let has_maximize = |cmds: &[egui::ViewportCommand]| {
            cmds.iter()
                .any(|c| matches!(c, egui::ViewportCommand::Maximized(_)))
        };

        let double_click_at = |sim_time: &mut f64,
                               drag_armed: &mut bool,
                               is_maximized: &mut bool,
                               top_btn_rect: &mut egui::Rect,
                               pt: egui::Pos2|
         -> bool {
            let _ = step(sim_time, drag_armed, is_maximized, top_btn_rect, 1.0, vec![egui::Event::PointerMoved(pt)]);
            let c1 = step(
                sim_time,
                drag_armed,
                is_maximized,
                top_btn_rect,
                0.02,
                vec![egui::Event::PointerButton {
                    pos: pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            let c2 = step(
                sim_time,
                drag_armed,
                is_maximized,
                top_btn_rect,
                0.02,
                vec![egui::Event::PointerButton {
                    pos: pt,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            let c3 = step(
                sim_time,
                drag_armed,
                is_maximized,
                top_btn_rect,
                0.04,
                vec![egui::Event::PointerButton {
                    pos: pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            let c4 = step(
                sim_time,
                drag_armed,
                is_maximized,
                top_btn_rect,
                0.02,
                vec![egui::Event::PointerButton {
                    pos: pt,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            has_maximize(&c1) || has_maximize(&c2) || has_maximize(&c3) || has_maximize(&c4)
        };

        // Warm up layout
        let _ = step(&mut sim_time, &mut drag_armed, &mut is_maximized, &mut top_btn_rect, 0.016, vec![]);
        let _ = step(&mut sim_time, &mut drag_armed, &mut is_maximized, &mut top_btn_rect, 0.016, vec![]);

        // 1. Rapidly clicking a top-bar button must NOT toggle maximize
        let btn_center = top_btn_rect.center();
        assert!(
            !double_click_at(&mut sim_time, &mut drag_armed, &mut is_maximized, &mut top_btn_rect, btn_center),
            "Rapidly clicking a top-bar button must never trigger window maximize"
        );
        assert!(!is_maximized);

        // 2. Rapidly clicking inside right-side titlebar button cluster (x > 780 - 152) must NOT toggle maximize
        assert!(
            !double_click_at(&mut sim_time, &mut drag_armed, &mut is_maximized, &mut top_btn_rect, pos2(740.0, 16.0)),
            "Double-clicking right-side titlebar control region must never trigger maximize"
        );
        assert!(!is_maximized);

        // 3. Double-clicking empty space in the draggable titlebar DOES toggle maximize cleanly
        assert!(
            double_click_at(&mut sim_time, &mut drag_armed, &mut is_maximized, &mut top_btn_rect, pos2(360.0, 16.0)),
            "Double-clicking empty draggable titlebar space should toggle maximize"
        );
        assert!(is_maximized);
    }

    #[test]
    fn test_detect_window_resize_direction_all_8_edges_and_close_button_safety() {
        use eframe::egui::{self, ResizeDirection};

        let rect = egui::Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(800.0, 600.0));

        // 4 corners
        assert_eq!(
            detect_window_resize_direction(rect, pos2(2.0, 2.0), false, false),
            Some(ResizeDirection::NorthWest)
        );
        assert_eq!(
            detect_window_resize_direction(rect, pos2(10.0, 10.0), false, false),
            Some(ResizeDirection::NorthWest)
        );
        assert_eq!(
            detect_window_resize_direction(rect, pos2(2.0, 598.0), false, false),
            Some(ResizeDirection::SouthWest)
        );
        assert_eq!(
            detect_window_resize_direction(rect, pos2(10.0, 590.0), false, false),
            Some(ResizeDirection::SouthWest)
        );
        assert_eq!(
            detect_window_resize_direction(rect, pos2(798.0, 598.0), false, false),
            Some(ResizeDirection::SouthEast)
        );
        assert_eq!(
            detect_window_resize_direction(rect, pos2(790.0, 590.0), false, false),
            Some(ResizeDirection::SouthEast)
        );

        // Top-right corner: outer 4.5px rim triggers NorthEast, inner Close-button area stays None
        assert_eq!(
            detect_window_resize_direction(rect, pos2(798.0, 2.0), false, false),
            Some(ResizeDirection::NorthEast)
        );
        assert_eq!(
            detect_window_resize_direction(rect, pos2(797.0, 10.0), false, false),
            Some(ResizeDirection::NorthEast)
        );
        assert_eq!(
            detect_window_resize_direction(rect, pos2(790.0, 2.0), false, false),
            Some(ResizeDirection::NorthEast)
        );
        assert_eq!(
            detect_window_resize_direction(rect, pos2(792.0, 8.0), false, false),
            None,
            "Inner top-right Close-button region must never be hijacked by NorthEast resize"
        );
        assert_eq!(
            detect_window_resize_direction(rect, pos2(795.0, 10.0), false, false),
            None,
            "Top-right interior edge inside 12px corner must not fall through to East resize"
        );

        // 4 straight edges
        assert_eq!(
            detect_window_resize_direction(rect, pos2(400.0, 3.0), false, false),
            Some(ResizeDirection::North)
        );
        assert_eq!(
            detect_window_resize_direction(rect, pos2(400.0, 597.0), false, false),
            Some(ResizeDirection::South)
        );
        assert_eq!(
            detect_window_resize_direction(rect, pos2(3.0, 300.0), false, false),
            Some(ResizeDirection::West)
        );
        assert_eq!(
            detect_window_resize_direction(rect, pos2(797.0, 300.0), false, false),
            Some(ResizeDirection::East)
        );

        // Interior, outside, degenerate, maximized, and modal-blocked cases
        assert_eq!(
            detect_window_resize_direction(rect, pos2(400.0, 300.0), false, false),
            None
        );
        assert_eq!(
            detect_window_resize_direction(rect, pos2(-1.0, 300.0), false, false),
            None
        );
        assert_eq!(
            detect_window_resize_direction(rect, pos2(801.0, 300.0), false, false),
            None
        );
        assert_eq!(
            detect_window_resize_direction(rect, pos2(798.0, 598.0), true, false),
            None
        );
        assert_eq!(
            detect_window_resize_direction(rect, pos2(798.0, 598.0), false, true),
            None
        );
        let tiny = egui::Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(40.0, 40.0));
        assert_eq!(
            detect_window_resize_direction(tiny, pos2(2.0, 2.0), false, false),
            None
        );

        // Cursor icon mapping for all 8 directions
        assert_eq!(
            resize_direction_cursor_icon(ResizeDirection::North),
            egui::CursorIcon::ResizeVertical
        );
        assert_eq!(
            resize_direction_cursor_icon(ResizeDirection::South),
            egui::CursorIcon::ResizeVertical
        );
        assert_eq!(
            resize_direction_cursor_icon(ResizeDirection::East),
            egui::CursorIcon::ResizeHorizontal
        );
        assert_eq!(
            resize_direction_cursor_icon(ResizeDirection::West),
            egui::CursorIcon::ResizeHorizontal
        );
        assert_eq!(
            resize_direction_cursor_icon(ResizeDirection::NorthWest),
            egui::CursorIcon::ResizeNwSe
        );
        assert_eq!(
            resize_direction_cursor_icon(ResizeDirection::SouthEast),
            egui::CursorIcon::ResizeNwSe
        );
        assert_eq!(
            resize_direction_cursor_icon(ResizeDirection::NorthEast),
            egui::CursorIcon::ResizeNeSw
        );
        assert_eq!(
            resize_direction_cursor_icon(ResizeDirection::SouthWest),
            egui::CursorIcon::ResizeNeSw
        );
    }

    #[test]
    fn test_handle_borderless_window_resize_disarms_drag_and_emits_begin_resize() {
        use eframe::egui::{self, ResizeDirection};

        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(780.0, 580.0));
        let mut drag_armed = true;
        let mut slider_val = 50.0_f32;

        let mut run_step = |is_maximized: bool,
                            modal_blocking: bool,
                            drag_armed: &mut bool,
                            events: Vec<egui::Event>|
         -> (bool, egui::CursorIcon, Vec<egui::ViewportCommand>, egui::Rect) {
            let mut active = false;
            let mut slider_rect = egui::Rect::NOTHING;
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    slider_rect = ui.add(egui::Slider::new(&mut slider_val, 0.0..=100.0)).rect;
                });
                active =
                    handle_borderless_window_resize(ctx, is_maximized, modal_blocking, drag_armed);
            });
            let cmds = out
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .map(|v| v.commands.clone())
                .unwrap_or_default();
            (active, out.platform_output.cursor_icon, cmds, slider_rect)
        };

        // Warm up layout and capture slider rect
        let _ = run_step(false, false, &mut drag_armed, vec![]);
        let (_, _, _, slider_rect) = run_step(false, false, &mut drag_armed, vec![]);

        // 1. Hovering SouthEast corner sets ResizeNwSe, disarms drag_armed, does NOT emit BeginResize
        drag_armed = true;
        let (active, cursor, cmds, _) = run_step(
            false,
            false,
            &mut drag_armed,
            vec![egui::Event::PointerMoved(pos2(775.0, 575.0))],
        );
        assert!(active);
        assert!(!drag_armed, "Border resize hover must disarm window drag");
        assert_eq!(cursor, egui::CursorIcon::ResizeNwSe);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::BeginResize(_))),
            "Hover alone must not emit BeginResize"
        );

        // 2. Primary press on SouthEast corner emits BeginResize(SouthEast) and disarms drag
        drag_armed = true;
        let (active, cursor, cmds, _) = run_step(
            false,
            false,
            &mut drag_armed,
            vec![egui::Event::PointerButton {
                pos: pos2(775.0, 575.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(active);
        assert!(!drag_armed);
        assert_eq!(cursor, egui::CursorIcon::ResizeNwSe);
        assert!(
            cmds.contains(&egui::ViewportCommand::BeginResize(
                ResizeDirection::SouthEast
            )),
            "Press on SouthEast corner must emit BeginResize(SouthEast), got {:?}",
            cmds
        );
        let _ = run_step(
            false,
            false,
            &mut drag_armed,
            vec![egui::Event::PointerButton {
                pos: pos2(775.0, 575.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );

        // 3. Maximized and modal-blocked states suppress resize completely
        let (active_max, _, cmds_max, _) = run_step(
            true,
            false,
            &mut drag_armed,
            vec![egui::Event::PointerButton {
                pos: pos2(775.0, 575.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!active_max);
        assert!(cmds_max.is_empty());

        let (active_modal, _, cmds_modal, _) = run_step(
            false,
            true,
            &mut drag_armed,
            vec![egui::Event::PointerButton {
                pos: pos2(775.0, 575.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!active_modal);
        assert!(cmds_modal.is_empty());

        // Release mouse before widget drag test
        let _ = run_step(
            false,
            false,
            &mut drag_armed,
            vec![egui::Event::PointerButton {
                pos: pos2(400.0, 300.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );

        // 4. Active widget drag (slider) crossing onto window edge must NOT trigger resize
        let slider_pt = slider_rect.center();
        let _ = run_step(
            false,
            false,
            &mut drag_armed,
            vec![egui::Event::PointerMoved(slider_pt)],
        );
        let _ = run_step(
            false,
            false,
            &mut drag_armed,
            vec![egui::Event::PointerButton {
                pos: slider_pt,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let (active_mid_drag, _, cmds_mid_drag, _) = run_step(
            false,
            false,
            &mut drag_armed,
            vec![egui::Event::PointerMoved(pos2(778.0, 300.0))],
        );
        assert!(
            !active_mid_drag,
            "Mid-widget drag crossing an edge must not be hijacked by window resize"
        );
        assert!(
            !cmds_mid_drag
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::BeginResize(_)))
        );

        // 5. Corner resize grip paints 3 diagonal segments when normal, 0 when maximized
        let grip_out_normal = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("test_resize_grip_normal"),
                ));
                paint_window_resize_grip(&painter, screen, egui::Color32::GRAY, false);
            },
        );
        assert_eq!(grip_out_normal.shapes.len(), 3);
        for clipped in &grip_out_normal.shapes {
            assert!(
                screen.contains_rect(clipped.shape.visual_bounding_rect()),
                "Resize grip line must stay inside window rect"
            );
        }

        let grip_out_max = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("test_resize_grip_max"),
                ));
                paint_window_resize_grip(&painter, screen, egui::Color32::GRAY, true);
            },
        );
        assert!(grip_out_max.shapes.is_empty());
    }
}


