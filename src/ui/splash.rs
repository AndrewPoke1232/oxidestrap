use std::sync::{Arc, Mutex};
use std::thread;
use eframe::egui;

use crate::config::AppConfig;
use crate::launcher::fast_launch::FastLaunchEngine;
use crate::launcher::protocol::LaunchParams;

pub struct SplashState {
    pub progress: f32,
    pub status: String,
    pub handshake_info: String,
    pub elapsed_ms: Option<u64>,
    pub finished: bool,
    pub error: Option<String>,
    pub child_pid: Option<u32>,
}

pub struct SplashApp {
    state: Arc<Mutex<SplashState>>,
    config: AppConfig,
    is_studio: bool,
    preview_mode: bool,
    start_time: std::time::Instant,
    icon_tex: Option<egui::TextureHandle>,
}

impl SplashApp {
    /// Spawns the Player loader HUD as a dedicated child process with --splash
    pub fn spawn_loader_process() -> std::io::Result<std::process::Child> {
        let current_exe = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("OxideStrap.exe"));
        std::process::Command::new(current_exe)
            .arg("--splash")
            .spawn()
    }

    /// Spawns the Studio loader HUD as a dedicated child process with --splash-studio
    pub fn spawn_studio_loader_process(place_path: Option<&std::path::Path>) -> std::io::Result<std::process::Child> {
        let current_exe = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("OxideStrap.exe"));
        let mut cmd = std::process::Command::new(current_exe);
        cmd.arg("--splash-studio");
        if let Some(p) = place_path {
            cmd.arg(p);
        }
        cmd.spawn()
    }

    /// Opens a safe visual preview of the Player or Studio Splash HUD without launching Roblox.
    pub fn run_preview(is_studio: bool, config: AppConfig) -> Result<(), eframe::Error> {
        let params = if is_studio {
            LaunchParams::parse("roblox-studio:1+launchmode:edit+task:EditPlace+placeId:1818")
        } else {
            LaunchParams::parse("roblox-player:1+launchmode:play+placeId:1818")
        };
        Self::run_internal(params, config, true)
    }

    pub fn run(params: LaunchParams, config: AppConfig) -> Result<(), eframe::Error> {
        Self::run_internal(params, config, false)
    }

    fn run_internal(params: LaunchParams, config: AppConfig, preview_mode: bool) -> Result<(), eframe::Error> {
        let is_studio = params.is_studio;
        // Windows OS Compatibility Advisory Check
        if !preview_mode {
            let os_info = crate::launcher::os_compat::OsInfo::detect();
            if !os_info.is_roblox_supported() {
                if !crate::launcher::os_compat::OsInfo::show_native_advisory_dialog() {
                    return Ok(());
                }
            }
        }

        let handshake_summary = params.handshake_summary();
        let state = Arc::new(Mutex::new(SplashState {
            progress: 0.08,
            status: format!("{}...", handshake_summary),
            handshake_info: handshake_summary,
            elapsed_ms: None,
            finished: false,
            error: None,
            child_pid: None,
        }));

        let egui_ctx_slot: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
        let start_time = std::time::Instant::now();

        if !preview_mode {
            let egui_ctx_worker = Arc::clone(&egui_ctx_slot);
            let state_clone = Arc::clone(&state);
            let params_clone = params.clone();
            let config_clone = config.clone();

            // Spawn launch thread (wakes UI immediately on every stage callback)
            thread::spawn(move || {
                let wake_ui = |slot: &Arc<Mutex<Option<egui::Context>>>| {
                    if let Ok(guard) = slot.lock() {
                        if let Some(ref c) = *guard {
                            c.request_repaint();
                        }
                    }
                };

                let res = if is_studio {
                    FastLaunchEngine::launch_studio_with_params(&params_clone, &config_clone, |pct, msg| {
                        if let Ok(mut s) = state_clone.lock() {
                            s.progress = pct;
                            s.status = msg.to_string();
                        }
                        wake_ui(&egui_ctx_worker);
                    })
                } else {
                    FastLaunchEngine::launch(&params_clone, &config_clone, |pct, msg| {
                        if let Ok(mut s) = state_clone.lock() {
                            s.progress = pct;
                            s.status = msg.to_string();
                        }
                        wake_ui(&egui_ctx_worker);
                    })
                };

                let elapsed = start_time.elapsed().as_millis() as u64;
                match res {
                    Ok(result) => {
                        if let Ok(mut s) = state_clone.lock() {
                            s.progress = 1.0;
                            s.elapsed_ms = Some(elapsed);
                            s.status = if is_studio {
                                match result.child_pid {
                                    Some(pid) => format!("Roblox Studio spawned (PID {}) in {}ms", pid, elapsed),
                                    None => format!("Roblox Studio launched in {}ms!", elapsed),
                                }
                            } else {
                                match result.child_pid {
                                    Some(pid) => format!("Roblox client spawned (PID {}) in {}ms", pid, elapsed),
                                    None => format!("Roblox launched in {}ms!", elapsed),
                                }
                            };
                            s.finished = true;
                            s.child_pid = result.child_pid;
                        }
                        wake_ui(&egui_ctx_worker);

                        // Spawn detached background watcher for Player Discord RPC & live server tracking
                        if !is_studio {
                            if let Some(pid) = result.child_pid {
                                if !crate::launcher::process::is_watcher_running(pid) {
                                    let _ = crate::rpc::discord::DiscordRpc::spawn_background_watcher(pid);
                                }
                            }
                        }
                    }
                    Err(err) => {
                        if let Ok(mut s) = state_clone.lock() {
                            s.elapsed_ms = Some(elapsed);
                            s.error = Some(err);
                            s.finished = true;
                        }
                        wake_ui(&egui_ctx_worker);
                    }
                }
            });
        }

        // Distinct splash geometry for Studio Workbench vs Player Beta Client
        let (win_w, win_h) = if is_studio {
            (544.0_f32, 312.0_f32)
        } else {
            (510.0_f32, 278.0_f32)
        };
        let (screen_w, screen_h) = unsafe {
            let w = windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSCREEN,
            );
            let h = windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows_sys::Win32::UI::WindowsAndMessaging::SM_CYSCREEN,
            );
            (w as f32, h as f32)
        };

        let pos_x = ((screen_w - win_w) / 2.0).max(0.0);
        let pos_y = ((screen_h - win_h) / 2.0).max(0.0);
        let title = if is_studio {
            if preview_mode {
                "OxideStrap Studio (Preview)"
            } else {
                "OxideStrap Studio"
            }
        } else if preview_mode {
            "OxideStrap (Preview)"
        } else {
            "OxideStrap"
        };

        let mut viewport = egui::ViewportBuilder::default()
            .with_inner_size([win_w, win_h])
            .with_position([pos_x, pos_y])
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_icon(crate::assets::icon_data::get_icon_data())
            .with_title(title)
            .with_active(true);
        if !preview_mode {
            viewport = viewport.with_always_on_top();
        }

        let options = eframe::NativeOptions {
            viewport,
            vsync: true,
            ..Default::default()
        };

        let state_for_app = Arc::clone(&state);
        eframe::run_native(
            title,
            options,
            Box::new(move |cc| {
                crate::ui::style::StyleManager::setup_splash_fonts(&cc.egui_ctx);
                crate::ui::style::StyleManager::apply_theme(&cc.egui_ctx);
                if let Ok(mut guard) = egui_ctx_slot.lock() {
                    *guard = Some(cc.egui_ctx.clone());
                }
                Ok(Box::new(SplashApp {
                    state: state_for_app,
                    config,
                    is_studio,
                    preview_mode,
                    start_time,
                    icon_tex: None,
                }))
            }),
        )
    }

    fn render_btn(ui: &mut egui::Ui, is_minimize: bool) -> egui::Response {
        let size = egui::vec2(26.0, 22.0);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        let painter = ui.painter();
        let is_hovered = response.hovered();

        if is_hovered {
            let bg = if is_minimize {
                egui::Color32::from_rgb(45, 50, 68)
            } else {
                egui::Color32::from_rgb(220, 50, 50)
            };
            painter.rect_filled(rect, 4.0, bg);
        }

        let stroke_color = if is_hovered && !is_minimize {
            egui::Color32::WHITE
        } else {
            egui::Color32::from_rgb(200, 205, 220)
        };
        let stroke = egui::Stroke::new(1.3_f32, stroke_color);
        let center = rect.center();

        if is_minimize {
            let p1 = egui::pos2(center.x - 4.5, center.y);
            let p2 = egui::pos2(center.x + 4.5, center.y);
            painter.line_segment([p1, p2], stroke);
        } else {
            let r = 4.0;
            painter.line_segment(
                [egui::pos2(center.x - r, center.y - r), egui::pos2(center.x + r, center.y + r)],
                stroke,
            );
            painter.line_segment(
                [egui::pos2(center.x - r, center.y + r), egui::pos2(center.x + r, center.y - r)],
                stroke,
            );
        }

        response
    }
}

impl eframe::App for SplashApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0] // Transparent background for rounded frame
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        let elapsed = self.start_time.elapsed().as_secs_f32();
        let min_display_time = 0.28_f32;

        let (progress, status, handshake_info, elapsed_ms, finished, error) = if self.preview_mode {
            let cycle = elapsed % 5.4;
            let base_handshake = self.state.lock().map(|s| s.handshake_info.clone()).unwrap_or_default();
            let (p, msg, done) = if cycle < 3.4 {
                let p = (0.10 + (cycle / 3.4) * 0.90).min(0.99);
                let msg = if self.is_studio {
                    if p < 0.32 {
                        "Preview: Validating Studio Website Edit Handshake..."
                    } else if p < 0.62 {
                        "Preview: Injecting isolated Studio ClientAppSettings.json FastFlags..."
                    } else if p < 0.88 {
                        "Preview: Syncing Studio Engine XML FPS & GPU Flip-Model..."
                    } else {
                        "Preview: Launching RobloxStudioBeta.exe (Press Esc or Cancel to close)"
                    }
                } else if p < 0.35 {
                    "Preview: Validating Roblox Player Handshake..."
                } else if p < 0.70 {
                    "Preview: Applying ClientAppSettings.json FastFlags..."
                } else {
                    "Preview: Launching RobloxPlayerBeta.exe (Press Esc or Cancel to close)"
                };
                (p, msg.to_string(), false)
            } else {
                let ready_msg = if self.is_studio {
                    "Preview Ready: Roblox Studio splash (Press Esc or Cancel to close)"
                } else {
                    "Preview Ready: Player Beta splash (Press Esc or Cancel to close)"
                };
                (1.0, ready_msg.to_string(), true)
            };
            let ms = if done { Some(148) } else { None };
            (p, msg, base_handshake, ms, done, None)
        } else {
            let s = self.state.lock().unwrap();
            (
                s.progress,
                s.status.clone(),
                s.handshake_info.clone(),
                s.elapsed_ms,
                s.finished,
                s.error.clone(),
            )
        };

        let visual_progress = if finished {
            1.0_f32
        } else {
            progress.clamp(0.0, 0.99)
        };

        // Auto-close promptly once real execution completes
        if !self.preview_mode && finished && error.is_none() && elapsed >= min_display_time {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        // Worker wakes UI immediately via request_repaint(); 20ms fallback keeps progress bar smooth
        if self.preview_mode {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        } else if !finished || elapsed < min_display_time {
            ctx.request_repaint_after(std::time::Duration::from_millis(20));
        }

        if self.is_studio {
            self.render_studio_splash(ctx, visual_progress, &status, &handshake_info, elapsed_ms, finished, error);
            return;
        }

        // --- Custom Framed Window Rendering (Player Beta Splash) ---
        let window_rect = ctx.screen_rect();
        if window_rect.width() > 0.0 && window_rect.height() > 0.0 {
            let outer_frame = egui::Frame::none()
                .fill(egui::Color32::from_rgba_premultiplied(16, 18, 26, 230))
                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(38, 42, 54)))
                .rounding(egui::Rounding::same(10.0));
            let outer_shape = outer_frame.paint(window_rect);
            ctx.layer_painter(egui::LayerId::background()).add(outer_shape);
        }

        // --- Docked Bottom Status Bar Panel ---
        let bottom_frame = egui::Frame::none()
            .rounding(egui::Rounding {
                nw: 0.0,
                ne: 0.0,
                sw: 10.0,
                se: 10.0,
            })
            .inner_margin(egui::Margin {
                left: 14.0,
                right: 14.0,
                top: 3.0,
                bottom: 8.0,
            });

        egui::TopBottomPanel::bottom("splash_status_bar")
            .frame(bottom_frame)
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.separator();
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    let fps_text = if self.config.target_fps >= crate::config::UNLIMITED_FPS {
                        "Uncapped (9999 FPS)".to_string()
                    } else {
                        format!("{} FPS", self.config.target_fps)
                    };
                    let api_str = match self.config.rendering_api {
                        crate::config::RenderingApi::Direct3D11 => "Direct3D 11",
                        crate::config::RenderingApi::Vulkan => "Vulkan",
                        crate::config::RenderingApi::Direct3D10 => "Direct3D 10",
                        crate::config::RenderingApi::Automatic => "Automatic",
                    };
                    ui.colored_label(
                        egui::Color32::from_rgb(0, 210, 255),
                        egui::RichText::new(format!("Profile: {} | {}", fps_text, api_str)).size(11.5),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(
                                egui::RichText::new("Cancel")
                                    .size(11.5)
                                    .color(egui::Color32::from_rgb(200, 205, 220)),
                            )
                            .clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        ui.add_space(6.0);
                        let arch_tag = match std::env::consts::ARCH {
                            "x86_64" => "x64",
                            "x86" => "x32",
                            "aarch64" => "ARM64",
                            other => other,
                        };
                        ui.weak(format!("Native Rust ({})", arch_tag));
                    });
                });
            });

        // --- Main Central Panel ---
        let central_frame = egui::Frame::none()
            .rounding(egui::Rounding {
                nw: 10.0,
                ne: 10.0,
                sw: 0.0,
                se: 0.0,
            })
            .inner_margin(egui::Margin {
                left: 12.0,
                right: 12.0,
                top: 12.0,
                bottom: 4.0,
            });

        egui::CentralPanel::default().frame(central_frame).show(ctx, |ui| {
            // --- Custom Title Bar ---
            let titlebar_id = ui.id().with("custom_titlebar");
            let titlebar_rect = ui.available_rect_before_wrap();
            let titlebar_height = 28.0;
            let bar_rect = egui::Rect::from_min_size(
                titlebar_rect.min,
                egui::vec2(titlebar_rect.width(), titlebar_height),
            );

            let response = ui.interact(bar_rect, titlebar_id, egui::Sense::click_and_drag());
            if response.drag_started_by(egui::PointerButton::Primary) || response.dragged_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }

            let icon_tex = self.icon_tex.get_or_insert_with(|| {
                ctx.load_texture(
                    "splash_app_icon",
                    crate::assets::icon_data::get_color_image(),
                    egui::TextureOptions::LINEAR,
                )
            });

            ui.horizontal(|ui| {
                ui.add_space(2.0);
                ui.image((icon_tex.id(), egui::vec2(19.0, 19.0)));
                ui.add_space(3.0);
                ui.label(
                    egui::RichText::new("OXIDESTRAP")
                        .font(crate::ui::style::StyleManager::title_font(14.5))
                        .color(egui::Color32::from_rgb(240, 245, 255)),
                );

                let badge_frame = egui::Frame::none()
                    .fill(egui::Color32::from_rgba_premultiplied(30, 36, 52, 220))
                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(52, 64, 96)))
                    .rounding(4.0)
                    .inner_margin(egui::Margin::symmetric(6.0, 2.0));
                let arch_label = match std::env::consts::ARCH {
                    "x86_64" => "x86_64",
                    "x86" => "x32 (32-bit)",
                    "aarch64" => "ARM64",
                    "arm" => "ARM32",
                    other => other,
                };
                badge_frame.show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(format!("EARLY TESTING v{} | {}", env!("CARGO_PKG_VERSION"), arch_label))
                            .size(10.5)
                            .color(egui::Color32::from_rgb(120, 185, 255))
                            .strong(),
                    );
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if Self::render_btn(ui, false).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if Self::render_btn(ui, true).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                });
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(8.0);

            if let Some(err) = error {
                ui.group(|ui| {
                    ui.colored_label(egui::Color32::from_rgb(255, 90, 90), format!("Launch Error: {}", err));
                    ui.add_space(10.0);
                    if ui.button("Dismiss").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            } else {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.image((icon_tex.id(), egui::vec2(38.0, 38.0)));
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("Launching Roblox Client...")
                                        .size(15.0)
                                        .strong()
                                        .color(egui::Color32::from_rgb(230, 235, 245)),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let status_color = if finished {
                                        egui::Color32::from_rgb(80, 220, 120)
                                    } else {
                                        egui::Color32::from_rgb(0, 210, 255)
                                    };
                                    let badge_text = if finished {
                                        match elapsed_ms {
                                            Some(ms) => format!("Ready ({}ms)", ms),
                                            None => "Ready".to_string(),
                                        }
                                    } else {
                                        "Active".to_string()
                                    };
                                    ui.colored_label(
                                        status_color,
                                        egui::RichText::new(badge_text).size(11.5).strong(),
                                    );
                                    let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                                    ui.painter().circle_filled(dot_rect.center(), 3.5, status_color);
                                });
                            });
                            ui.add_space(2.0);
                            ui.label(
                                egui::RichText::new(status)
                                    .size(12.0)
                                    .color(egui::Color32::from_rgb(170, 185, 210)),
                            );
                            ui.add_space(1.0);
                            ui.label(
                                egui::RichText::new(handshake_info)
                                    .size(11.0)
                                    .color(egui::Color32::from_rgb(115, 195, 240)),
                            );
                        });
                    });

                    ui.add_space(10.0);

                    let progress_bar = egui::ProgressBar::new(visual_progress)
                        .show_percentage()
                        .animate(true);
                    ui.add(progress_bar);
                });

                ui.add_space(8.0);

                ui.group(|ui| {
                    let stages = [
                        ("URI Handshake", 0.0_f32, 0.30_f32),
                        ("FastFlags & GPU", 0.30_f32, 0.65_f32),
                        ("Asset Mods", 0.65_f32, 0.90_f32),
                        ("Client Spawn", 0.90_f32, 1.01_f32),
                    ];
                    ui.horizontal_wrapped(|ui| {
                        for (idx, (label, start_p, end_p)) in stages.iter().enumerate() {
                            if idx > 0 {
                                ui.weak("|");
                            }
                            let is_done = visual_progress >= *end_p || finished;
                            let is_active = !is_done && visual_progress >= *start_p;
                            let (dot_color, text_color) = if is_done {
                                (
                                    egui::Color32::from_rgb(80, 220, 120),
                                    egui::Color32::from_rgb(80, 220, 120),
                                )
                            } else if is_active {
                                (
                                    egui::Color32::from_rgb(0, 210, 255),
                                    egui::Color32::from_rgb(230, 235, 245),
                                )
                            } else {
                                (
                                    egui::Color32::from_rgb(100, 108, 125),
                                    egui::Color32::from_rgb(140, 145, 160),
                                )
                            };
                            let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot_rect.center(), 3.5, dot_color);
                            ui.colored_label(
                                text_color,
                                egui::RichText::new(*label).size(11.0).strong(),
                            );
                        }
                    });
                });
            }
        });
    }
}

impl SplashApp {
    /// Dedicated Roblox Studio splash design: Indigo/Cobalt architectural palette, left accent rail,
    /// isolated Studio FastFlags pill, and a 2x2 Studio workbench stage grid distinct from Player Beta.
    #[allow(clippy::too_many_arguments)]
    fn render_studio_splash(
        &mut self,
        ctx: &egui::Context,
        visual_progress: f32,
        status: &str,
        handshake_info: &str,
        elapsed_ms: Option<u64>,
        finished: bool,
        error: Option<String>,
    ) {
        let studio_cobalt = egui::Color32::from_rgb(70, 138, 255);
        let studio_violet = egui::Color32::from_rgb(148, 110, 255);
        let studio_gold = egui::Color32::from_rgb(255, 196, 82);
        let studio_bg = egui::Color32::from_rgba_premultiplied(13, 15, 30, 242);

        let window_rect = ctx.screen_rect();
        if window_rect.width() > 0.0 && window_rect.height() > 0.0 {
            let outer_frame = egui::Frame::none()
                .fill(studio_bg)
                .stroke(egui::Stroke::new(1.2_f32, studio_cobalt))
                .rounding(egui::Rounding::same(10.0));
            let bg_painter = ctx.layer_painter(egui::LayerId::background());
            bg_painter.add(outer_frame.paint(window_rect));

            // Top architectural blueprint accent bar & left cobalt rail
            let top_stripe = egui::Rect::from_min_max(
                egui::pos2(window_rect.min.x + 12.0, window_rect.min.y + 1.5),
                egui::pos2(window_rect.max.x - 12.0, window_rect.min.y + 4.0),
            );
            bg_painter.rect_filled(top_stripe, 1.5, studio_cobalt);

            let left_rail = egui::Rect::from_min_max(
                egui::pos2(window_rect.min.x + 2.0, window_rect.min.y + 16.0),
                egui::pos2(window_rect.min.x + 5.5, window_rect.max.y - 16.0),
            );
            bg_painter.rect_filled(left_rail, 2.0, studio_violet);
        }

        let bottom_frame = egui::Frame::none()
            .rounding(egui::Rounding {
                nw: 0.0,
                ne: 0.0,
                sw: 10.0,
                se: 10.0,
            })
            .inner_margin(egui::Margin {
                left: 18.0,
                right: 16.0,
                top: 4.0,
                bottom: 9.0,
            });

        egui::TopBottomPanel::bottom("studio_splash_status_bar")
            .frame(bottom_frame)
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.separator();
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let fps_text = if self.config.target_fps >= crate::config::UNLIMITED_FPS {
                        "Uncapped (9999 FPS)".to_string()
                    } else {
                        format!("{} FPS", self.config.target_fps)
                    };
                    let api_str = match self.config.rendering_api {
                        crate::config::RenderingApi::Direct3D11 => "Direct3D 11",
                        crate::config::RenderingApi::Vulkan => "Vulkan",
                        crate::config::RenderingApi::Direct3D10 => "Direct3D 10",
                        crate::config::RenderingApi::Automatic => "Automatic",
                    };
                    ui.colored_label(
                        studio_cobalt,
                        egui::RichText::new(format!("Studio Profile: {} | {} | Studio Flags", fps_text, api_str)).size(11.5),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(
                                egui::RichText::new("Cancel")
                                    .size(11.5)
                                    .color(egui::Color32::from_rgb(210, 218, 240)),
                            )
                            .clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        ui.add_space(6.0);
                        let arch_tag = match std::env::consts::ARCH {
                            "x86_64" => "x64",
                            "x86" => "x32",
                            "aarch64" => "ARM64",
                            other => other,
                        };
                        ui.colored_label(
                            egui::Color32::from_rgb(135, 145, 185),
                            egui::RichText::new(format!("Studio Engine ({})", arch_tag)).size(11.0),
                        );
                    });
                });
            });

        let central_frame = egui::Frame::none()
            .rounding(egui::Rounding {
                nw: 10.0,
                ne: 10.0,
                sw: 0.0,
                se: 0.0,
            })
            .inner_margin(egui::Margin {
                left: 16.0,
                right: 14.0,
                top: 14.0,
                bottom: 4.0,
            });

        egui::CentralPanel::default().frame(central_frame).show(ctx, |ui| {
            let titlebar_id = ui.id().with("studio_custom_titlebar");
            let titlebar_rect = ui.available_rect_before_wrap();
            let bar_rect = egui::Rect::from_min_size(
                titlebar_rect.min,
                egui::vec2(titlebar_rect.width(), 28.0),
            );
            let response = ui.interact(bar_rect, titlebar_id, egui::Sense::click_and_drag());
            if response.drag_started_by(egui::PointerButton::Primary) || response.dragged_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }

            let icon_tex = self.icon_tex.get_or_insert_with(|| {
                ctx.load_texture(
                    "splash_studio_app_icon",
                    crate::assets::icon_data::get_color_image(),
                    egui::TextureOptions::LINEAR,
                )
            });

            ui.horizontal(|ui| {
                ui.add_space(2.0);
                ui.image((icon_tex.id(), egui::vec2(19.0, 19.0)));
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("OXIDESTRAP STUDIO")
                        .font(crate::ui::style::StyleManager::title_font(14.5))
                        .color(egui::Color32::from_rgb(235, 240, 255)),
                );

                let arch_label = match std::env::consts::ARCH {
                    "x86_64" => "x86_64",
                    "x86" => "x32",
                    "aarch64" => "ARM64",
                    other => other,
                };
                let badge_frame = egui::Frame::none()
                    .fill(egui::Color32::from_rgb(26, 30, 58))
                    .stroke(egui::Stroke::new(1.0_f32, studio_violet))
                    .rounding(4.0)
                    .inner_margin(egui::Margin::symmetric(6.0, 2.0));
                badge_frame.show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(format!("WORKBENCH v{} | {}", env!("CARGO_PKG_VERSION"), arch_label))
                            .size(10.5)
                            .color(studio_gold)
                            .strong(),
                    );
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if Self::render_btn(ui, false).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if Self::render_btn(ui, true).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                });
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(8.0);

            if let Some(err) = error {
                egui::Frame::none()
                    .fill(egui::Color32::from_rgb(26, 20, 34))
                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(220, 75, 95)))
                    .rounding(6.0)
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 105, 115),
                            egui::RichText::new(format!("Studio Launch Error: {}", err)).strong(),
                        );
                        ui.add_space(10.0);
                        if ui.button("Dismiss").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                return;
            }

            // Studio Workbench Card (Blueprint dark-indigo border)
            egui::Frame::none()
                .fill(egui::Color32::from_rgb(19, 22, 42))
                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(56, 86, 165)))
                .rounding(6.0)
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("Launching Roblox Studio...")
                                        .size(15.5)
                                        .strong()
                                        .color(egui::Color32::from_rgb(235, 240, 255)),
                                );
                                egui::Frame::none()
                                    .fill(egui::Color32::from_rgb(26, 44, 64))
                                    .stroke(egui::Stroke::new(1.0_f32, studio_cobalt))
                                    .rounding(3.0)
                                    .inner_margin(egui::Margin::symmetric(5.0, 1.0))
                                    .show(ui, |ui| {
                                        ui.colored_label(
                                            egui::Color32::from_rgb(130, 205, 255),
                                            egui::RichText::new("Isolated Studio Flags").size(10.0).strong(),
                                        );
                                    });

                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let status_color = if finished {
                                        egui::Color32::from_rgb(90, 225, 150)
                                    } else {
                                        studio_gold
                                    };
                                    let badge_text = if finished {
                                        match elapsed_ms {
                                            Some(ms) => format!("Ready ({}ms)", ms),
                                            None => "Ready".to_string(),
                                        }
                                    } else {
                                        "Preparing".to_string()
                                    };
                                    ui.colored_label(
                                        status_color,
                                        egui::RichText::new(badge_text).size(11.5).strong(),
                                    );
                                });
                            });
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(status)
                                    .size(12.0)
                                    .color(egui::Color32::from_rgb(185, 198, 230)),
                            );
                            ui.add_space(2.0);
                            ui.label(
                                egui::RichText::new(handshake_info)
                                    .size(11.0)
                                    .color(studio_cobalt),
                            );
                        });
                    });

                    ui.add_space(10.0);
                    ui.scope(|ui| {
                        ui.visuals_mut().selection.bg_fill = studio_cobalt;
                        ui.add(
                            egui::ProgressBar::new(visual_progress)
                                .desired_height(14.0)
                                .show_percentage()
                                .animate(true),
                        );
                    });
                });

            ui.add_space(8.0);

            // 2x2 Studio Workbench Stage Grid (structurally distinct from Player horizontal row)
            egui::Frame::none()
                .fill(egui::Color32::from_rgb(17, 19, 36))
                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(46, 54, 96)))
                .rounding(6.0)
                .inner_margin(8.0)
                .show(ui, |ui| {
                    let stages = [
                        ("[1] Studio Handshake", 0.0_f32, 0.32_f32),
                        ("[2] Studio FastFlags", 0.32_f32, 0.62_f32),
                        ("[3] Engine & GPU Sync", 0.62_f32, 0.88_f32),
                        ("[4] Launch Studio", 0.88_f32, 1.01_f32),
                    ];
                    egui::Grid::new("studio_splash_stage_grid")
                        .num_columns(2)
                        .spacing([24.0, 6.0])
                        .show(ui, |ui| {
                            for (idx, (label, start_p, end_p)) in stages.iter().enumerate() {
                                let is_done = visual_progress >= *end_p || finished;
                                let is_active = !is_done && visual_progress >= *start_p;
                                let (dot_color, text_color) = if is_done {
                                    (
                                        egui::Color32::from_rgb(90, 225, 150),
                                        egui::Color32::from_rgb(120, 235, 175),
                                    )
                                } else if is_active {
                                    (studio_gold, egui::Color32::from_rgb(240, 245, 255))
                                } else {
                                    (
                                        egui::Color32::from_rgb(90, 96, 130),
                                        egui::Color32::from_rgb(135, 142, 175),
                                    )
                                };
                                ui.horizontal(|ui| {
                                    let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                                    ui.painter().circle_filled(dot_rect.center(), 3.5, dot_color);
                                    ui.colored_label(
                                        text_color,
                                        egui::RichText::new(*label).size(11.0).strong(),
                                    );
                                });
                                if idx % 2 == 1 {
                                    ui.end_row();
                                }
                            }
                        });
                });
        });
    }
}
