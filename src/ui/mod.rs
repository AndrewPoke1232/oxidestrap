pub mod app;
pub mod cursor_overlay;
pub mod flag_assets;
pub mod globe_geo;
pub mod highlighter;
pub mod i18n;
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

/// Allows dragging the main window from any non-interactive surface while keeping
/// buttons, sliders, text inputs, scrollbars, and top-bar double-click maximize intact.
pub fn handle_anywhere_window_drag(
    ctx: &eframe::egui::Context,
    drag_armed: &mut bool,
    is_maximized: &mut bool,
    modal_blocking: bool,
) {
    let double_clicked_top = !modal_blocking
        && !ctx.is_using_pointer()
        && ctx.input(|i| {
            i.pointer
                .button_double_clicked(eframe::egui::PointerButton::Primary)
                && i.pointer.interact_pos().map_or(false, |p| p.y <= 42.0)
        });
    if double_clicked_top {
        *drag_armed = false;
        *is_maximized = !*is_maximized;
        ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Maximized(*is_maximized));
        return;
    }

    let (primary_pressed, primary_down, press_origin, latest_pos) = ctx.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.press_origin(),
            i.pointer.latest_pos(),
        )
    });
    if evaluate_anywhere_window_drag(
        drag_armed,
        primary_pressed,
        primary_down,
        ctx.is_using_pointer(),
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
}


