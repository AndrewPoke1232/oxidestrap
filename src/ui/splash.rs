use std::sync::{Arc, Mutex};
use std::thread;
use eframe::egui;

use crate::config::AppConfig;
use crate::launcher::fast_launch::{FastLaunchEngine, StageState};
use crate::launcher::protocol::LaunchParams;

pub struct SplashState {
    pub progress: f32,
    pub status: String,
    pub handshake_info: String,
    pub stages: [StageState; 4],
    pub elapsed_ms: Option<u64>,
    pub finished: bool,
    pub error: Option<String>,
    pub child_pid: Option<u32>,
}

pub(crate) struct SplashCrashGuard {
    pub issues: Vec<crate::launcher::crash_doctor::DiagnosticIssue>,
    pub flags_text: String,
    pub params: LaunchParams,
    pub auto_profile_applied: bool,
}

pub struct SplashApp {
    state: Arc<Mutex<SplashState>>,
    config: AppConfig,
    is_studio: bool,
    safe_mode: bool,
    preview_mode: bool,
    auto_profile_applied: bool,
    #[allow(dead_code)]
    start_time: std::time::Instant,
    first_painted_at: Option<std::time::Instant>,
    rendered_frames: u32,
    icon_tex: Option<egui::TextureHandle>,
    is_closing: bool,
    pending_crash_guard: Option<SplashCrashGuard>,
    egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
}

pub(crate) fn resolve_splash_crash_guard_flags(
    config: &AppConfig,
    is_studio: bool,
    auto_profile_applied: bool,
) -> String {
    if is_studio {
        crate::fastflags::manager::FastFlagManager::get_live_studio_flags_json(config, None).0
    } else if auto_profile_applied
        || crate::config::AppState::load_raw().auto_profile_restore.is_some()
    {
        crate::fastflags::manager::FastFlagManager::generate_flags_pretty_json(config)
    } else {
        crate::fastflags::manager::FastFlagManager::get_live_flags_json(config, None).0
    }
}

pub(crate) fn splash_ready_to_auto_close(
    preview_mode: bool,
    rendered_frames: u32,
    finished: bool,
    has_error: bool,
    visible_elapsed_secs: f32,
    min_visible_secs: f32,
) -> bool {
    !preview_mode
        && rendered_frames >= 2
        && finished
        && !has_error
        && visible_elapsed_secs >= min_visible_secs
}

impl SplashApp {
    /// Spawns the Player loader HUD as a dedicated child process with --splash
    pub fn spawn_loader_process() -> std::io::Result<std::process::Child> {
        Self::spawn_loader_process_with_args(&["--splash"])
    }

    /// Spawns the Player loader HUD in Safe Mode (--splash --safe-mode)
    pub fn spawn_safe_mode_loader_process() -> std::io::Result<std::process::Child> {
        Self::spawn_loader_process_with_args(&["--splash", "--safe-mode"])
    }

    /// Spawns the loader HUD with explicit CLI flags
    pub fn spawn_loader_process_with_args(args: &[&str]) -> std::io::Result<std::process::Child> {
        let current_exe = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("OxideStrap.exe"));
        let mut cmd = std::process::Command::new(current_exe);
        cmd.args(args);
        cmd.spawn()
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

    fn spawn_launch_worker(
        state: Arc<Mutex<SplashState>>,
        egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
        params: LaunchParams,
        config: AppConfig,
        start_time: std::time::Instant,
        auto_profile_applied: bool,
    ) {
        let is_studio = params.is_studio;
        thread::spawn(move || {
            let wake_ui = |slot: &Arc<Mutex<Option<egui::Context>>>| {
                if let Ok(guard) = slot.lock() {
                    if let Some(ref c) = *guard {
                        c.request_repaint();
                    }
                }
            };

            let res = if is_studio {
                FastLaunchEngine::launch_studio_with_telemetry(
                    &params,
                    &config,
                    |pct, msg, stage_states| {
                        if let Ok(mut s) = state.lock() {
                            s.progress = pct;
                            s.status = msg.to_string();
                            s.stages = stage_states;
                        }
                        wake_ui(&egui_ctx_slot);
                    },
                )
            } else {
                FastLaunchEngine::launch_with_telemetry(
                    &params,
                    &config,
                    |pct, msg, stage_states| {
                        if let Ok(mut s) = state.lock() {
                            s.progress = pct;
                            s.status = msg.to_string();
                            s.stages = stage_states;
                        }
                        wake_ui(&egui_ctx_slot);
                    },
                )
            };

            let elapsed = start_time.elapsed().as_millis() as u64;
            match res {
                Ok(result) => {
                    if !is_studio && auto_profile_applied {
                        if let Some(pid) = result.child_pid {
                            crate::profiles::ProfileManager::register_auto_profile_pid(pid);
                        } else {
                            let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
                        }
                    }
                    if let Ok(mut s) = state.lock() {
                        s.progress = 1.0;
                        for st in &mut s.stages {
                            if *st == StageState::Active || *st == StageState::Pending {
                                *st = StageState::Done;
                            }
                        }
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
                    wake_ui(&egui_ctx_slot);

                    if !is_studio {
                        if let Some(pid) = result.child_pid {
                            if !crate::launcher::process::is_watcher_running(pid) {
                                let _ = crate::rpc::discord::DiscordRpc::spawn_background_watcher_with_mode(
                                    pid,
                                    params.safe_mode,
                                );
                            }
                        }
                    } else if !crate::launcher::gpu_driver::is_test_harness_active()
                        && config.enable_discord_rpc
                        && config.discord_enable_studio_rpc
                    {
                        if let Some(pid) = result.child_pid {
                            if !crate::launcher::process::is_watcher_running(pid) {
                                let _ = crate::rpc::discord::DiscordRpc::spawn_studio_background_watcher(pid);
                            }
                        }
                    }
                }
                Err(err) => {
                    if !is_studio && auto_profile_applied {
                        let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
                    }
                    if let Ok(mut s) = state.lock() {
                        for st in &mut s.stages {
                            if *st == StageState::Active {
                                *st = StageState::Failed;
                            }
                        }
                        s.elapsed_ms = Some(elapsed);
                        s.error = Some(err);
                        s.finished = true;
                    }
                    wake_ui(&egui_ctx_slot);
                }
            }
        });
    }

    fn run_internal(params: LaunchParams, mut config: AppConfig, preview_mode: bool) -> Result<(), eframe::Error> {
        let is_studio = params.is_studio;
        let safe_mode = params.safe_mode;
        // Windows OS Compatibility Advisory Check
        if !preview_mode {
            let os_info = crate::launcher::os_compat::OsInfo::detect();
            if !os_info.is_roblox_supported() {
                if !crate::launcher::os_compat::OsInfo::show_native_advisory_dialog() {
                    return Ok(());
                }
            }
        }

        let auto_profile_applied = if !preview_mode && !is_studio && !safe_mode {
            crate::profiles::ProfileManager::apply_place_profile_for_launch(
                &mut config,
                params.place_id,
                is_studio,
                safe_mode,
            )
        } else {
            false
        };

        let pending_crash_guard = if !preview_mode && !safe_mode && !params.skip_crash_guard {
            let flags_text = resolve_splash_crash_guard_flags(&config, is_studio, auto_profile_applied);
            let critical = crate::launcher::crash_doctor::CrashDoctor::diagnose_prelaunch_critical_flags(
                &config,
                Some(&flags_text),
            );
            if critical.is_empty() {
                None
            } else {
                Some(SplashCrashGuard {
                    issues: critical,
                    flags_text,
                    params: params.clone(),
                    auto_profile_applied,
                })
            }
        } else {
            None
        };

        let handshake_summary = params.handshake_summary();
        let initial_status = if pending_crash_guard.is_some() {
            "Pre-launch Crash Doctor detected critical FastFlag risks.".to_string()
        } else if safe_mode {
            format!("SAFE MODE | {}...", handshake_summary)
        } else {
            format!("{}...", handshake_summary)
        };
        let state = Arc::new(Mutex::new(SplashState {
            progress: 0.08,
            status: initial_status,
            handshake_info: handshake_summary,
            stages: [
                StageState::Active,
                StageState::Pending,
                StageState::Pending,
                StageState::Pending,
            ],
            elapsed_ms: None,
            finished: false,
            error: None,
            child_pid: None,
        }));

        let egui_ctx_slot: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
        let start_time = std::time::Instant::now();

        // Warm emoji/symbol system font buffers concurrently with GL/Win32 window creation
        thread::spawn(crate::ui::style::StyleManager::prewarm_system_fonts);

        if !preview_mode && pending_crash_guard.is_none() {
            Self::spawn_launch_worker(
                Arc::clone(&state),
                Arc::clone(&egui_ctx_slot),
                params.clone(),
                config.clone(),
                start_time,
                auto_profile_applied,
            );
        }

        // Slight size distinction while staying in the exact OxideStrap design system
        let (win_w, win_h) = if pending_crash_guard.is_some() {
            (540.0_f32, 380.0_f32)
        } else if is_studio {
            (526.0_f32, 290.0_f32)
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
        let ctx_slot_for_app = Arc::clone(&egui_ctx_slot);
        eframe::run_native(
            title,
            options,
            Box::new(move |cc| {
                crate::ui::style::StyleManager::setup_splash_fonts(&cc.egui_ctx);
                crate::ui::style::StyleManager::apply_theme_variant(&cc.egui_ctx, config.ui_theme);
                if let Ok(mut guard) = ctx_slot_for_app.lock() {
                    *guard = Some(cc.egui_ctx.clone());
                }
                Ok(Box::new(SplashApp {
                    state: state_for_app,
                    config,
                    is_studio,
                    safe_mode,
                    preview_mode,
                    auto_profile_applied,
                    start_time,
                    first_painted_at: None,
                    rendered_frames: 0,
                    icon_tex: None,
                    is_closing: false,
                    pending_crash_guard,
                    egui_ctx_slot: ctx_slot_for_app,
                }))
            }),
        )
    }

    fn cancel_launch(&mut self, ctx: &egui::Context) {
        let mut should_release = self.auto_profile_applied;
        if let Some(guard) = self.pending_crash_guard.take() {
            should_release = guard.auto_profile_applied;
        }
        if should_release {
            let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
        }
        self.begin_fast_close(ctx);
    }

    fn begin_fast_close(&mut self, ctx: &egui::Context) {
        if self.is_closing {
            return;
        }
        self.is_closing = true;
        crate::ui::drive_fast_close_frame(ctx);
    }

    fn render_btn(ui: &mut egui::Ui, is_minimize: bool) -> egui::Response {
        let size = egui::vec2(26.0, 22.0);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        let painter = ui.painter();
        let is_hovered = response.hovered();

        if is_hovered {
            let bg = if is_minimize {
                ui.visuals().widgets.hovered.bg_fill
            } else {
                egui::Color32::from_rgb(220, 50, 50)
            };
            painter.rect_filled(rect, 4.0, bg);
        }

        let stroke_color = if is_hovered && !is_minimize {
            egui::Color32::WHITE
        } else {
            ui.visuals().text_color()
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
        self.update_ui(ctx);
    }
}

impl SplashApp {
    pub fn update_ui(&mut self, ctx: &egui::Context) {
        if self.is_closing {
            crate::ui::handle_closing_repaint(ctx);
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested()) {
            self.cancel_launch(ctx);
            return;
        }

        let elapsed = self.start_time.elapsed().as_secs_f32();
        let min_visible_time = 0.85_f32;
        let visible_elapsed = self
            .first_painted_at
            .map(|t| t.elapsed().as_secs_f32())
            .unwrap_or(0.0);

        let (progress, status, handshake_info, stages, elapsed_ms, finished, error) = if self.preview_mode {
            let cycle = elapsed % 5.4;
            let base_handshake = self.state.lock().map(|s| s.handshake_info.clone()).unwrap_or_default();
            let (p, msg, stage_arr, done) = if cycle < 0.85 {
                let m = if self.is_studio {
                    "Preview: Locating Roblox Studio build & validating URI..."
                } else {
                    "Preview: Validating Roblox Player Handshake & build..."
                };
                (
                    0.12 + (cycle / 0.85) * 0.18,
                    m,
                    [StageState::Active, StageState::Pending, StageState::Pending, StageState::Pending],
                    false,
                )
            } else if cycle < 1.80 {
                let m = if self.is_studio {
                    "Preview: Injecting isolated Studio ClientAppSettings.json FastFlags..."
                } else {
                    "Preview: Applying ClientAppSettings.json FastFlags & GPU flip-model..."
                };
                (
                    0.34 + ((cycle - 0.85) / 0.95) * 0.28,
                    m,
                    [StageState::Done, StageState::Active, StageState::Pending, StageState::Pending],
                    false,
                )
            } else if cycle < 2.65 {
                let m = if self.is_studio {
                    "Preview: Syncing Studio Engine XML FPS & GPU presentation..."
                } else {
                    "Preview: Syncing Engine XML, sound themes & asset mods..."
                };
                (
                    0.66 + ((cycle - 1.80) / 0.85) * 0.22,
                    m,
                    [StageState::Done, StageState::Done, StageState::Active, StageState::Pending],
                    false,
                )
            } else if cycle < 3.40 {
                let m = if self.is_studio {
                    "Preview: Spawning RobloxStudioBeta.exe (Press Esc or Cancel to close)"
                } else {
                    "Preview: Spawning RobloxPlayerBeta.exe (Press Esc or Cancel to close)"
                };
                (
                    0.90 + ((cycle - 2.65) / 0.75) * 0.08,
                    m,
                    [StageState::Done, StageState::Done, StageState::Done, StageState::Active],
                    false,
                )
            } else {
                let m = if self.is_studio {
                    "Preview Ready: Roblox Studio splash (Press Esc or Cancel to close)"
                } else {
                    "Preview Ready: Player Beta splash (Press Esc or Cancel to close)"
                };
                (1.0, m, [StageState::Done; 4], true)
            };
            let ms = if done { Some(148) } else { None };
            (p, msg.to_string(), base_handshake, stage_arr, ms, done, None)
        } else {
            let s = self.state.lock().unwrap();
            (
                s.progress,
                s.status.clone(),
                s.handshake_info.clone(),
                s.stages,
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

        // Auto-close promptly once splash has genuinely rendered and held visibly for at least min_visible_time
        if self.pending_crash_guard.is_none()
            && splash_ready_to_auto_close(
                self.preview_mode,
                self.rendered_frames,
                finished,
                error.is_some(),
                visible_elapsed,
                min_visible_time,
            )
        {
            self.begin_fast_close(ctx);
            return;
        }

        // Worker wakes UI immediately via request_repaint(); keep pumping frames until min_visible_time passes
        if self.preview_mode {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        } else if self.pending_crash_guard.is_none()
            && (!finished || self.rendered_frames < 2 || visible_elapsed < min_visible_time)
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(25));
        }

        self.paint_outer_frame(ctx);
        self.render_bottom_bar(ctx);
        self.render_splash_body(
            ctx,
            visual_progress,
            &status,
            &handshake_info,
            stages,
            elapsed_ms,
            finished,
            error,
        );
        self.first_painted_at.get_or_insert_with(std::time::Instant::now);
        self.rendered_frames = self.rendered_frames.saturating_add(1);
    }

    /// Unified OxideStrap outer frame matching both the main menu and HUD notification overlay.
    fn paint_outer_frame(&self, ctx: &egui::Context) {
        crate::ui::style::StyleManager::paint_window_outer_frame_themed(
            ctx,
            false,
            self.config.ui_theme,
            self.config.theme_ambient_effects,
            self.start_time.elapsed().as_secs_f64(),
        );
    }

    /// Unified bottom status bar shared between Player Beta and Roblox Studio splash modes.
    fn render_bottom_bar(&mut self, ctx: &egui::Context) {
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
                    let palette = crate::ui::themes::ThemePalette::for_theme(self.config.ui_theme);
                    if self.safe_mode {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 200, 80),
                            egui::RichText::new("Safe Mode: Zero Custom FastFlags | Mods Disabled").size(11.5),
                        );
                    } else {
                        let profile_prefix = if self.is_studio { "Studio Profile" } else { "Profile" };
                        ui.colored_label(
                            palette.accent_primary,
                            egui::RichText::new(format!("{}: {} | {}", profile_prefix, fps_text, api_str)).size(11.5),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(
                                egui::RichText::new("Cancel")
                                    .size(11.5)
                                    .color(palette.text_primary),
                            )
                            .clicked()
                        {
                            self.cancel_launch(ctx);
                            return;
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
    }

    /// Unified themed pill badge ("EARLY TESTING v0.3.0 | <arch>" or mode tag).
    fn render_menu_blue_pill(
        ui: &mut egui::Ui,
        label: &str,
        palette: &crate::ui::themes::ThemePalette,
    ) {
        let badge_frame = egui::Frame::none()
            .fill(palette.pill_bg)
            .stroke(egui::Stroke::new(1.0_f32, palette.pill_border))
            .rounding(4.0)
            .inner_margin(egui::Margin::symmetric(6.0, 2.0));
        badge_frame.show(ui, |ui| {
            ui.label(
                egui::RichText::new(label)
                    .size(10.5)
                    .color(palette.pill_text)
                    .strong(),
            );
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_splash_body(
        &mut self,
        ctx: &egui::Context,
        visual_progress: f32,
        status: &str,
        handshake_info: &str,
        stages: [StageState; 4],
        elapsed_ms: Option<u64>,
        finished: bool,
        error: Option<String>,
    ) {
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
            // Draggable custom title bar matching Main Menu and Player Beta Splash (trimmed right so drag never steals X/Min clicks)
            let titlebar_id = ui.id().with("custom_titlebar");
            let titlebar_rect = ui.available_rect_before_wrap();
            let bar_rect = crate::ui::titlebar_drag_rect(titlebar_rect, 28.0, 68.0);
            let response = ui.interact(bar_rect, titlebar_id, egui::Sense::click_and_drag());
            if response.drag_started_by(egui::PointerButton::Primary) || response.dragged_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }

            let icon_id = self
                .icon_tex
                .get_or_insert_with(|| {
                    ctx.load_texture(
                        "splash_app_icon",
                        crate::assets::icon_data::get_color_image(),
                        egui::TextureOptions::LINEAR,
                    )
                })
                .id();

            let palette = crate::ui::themes::ThemePalette::for_theme(self.config.ui_theme);

            ui.horizontal(|ui| {
                ui.add_space(2.0);
                ui.image((icon_id, egui::vec2(19.0, 19.0)));
                ui.add_space(3.0);
                ui.label(
                    egui::RichText::new("OXIDESTRAP")
                        .font(crate::ui::style::StyleManager::title_font(14.5))
                        .color(palette.title_color),
                );

                let arch_label = match std::env::consts::ARCH {
                    "x86_64" => "x86_64",
                    "x86" => "x32 (32-bit)",
                    "aarch64" => "ARM64",
                    "arm" => "ARM32",
                    other => other,
                };
                Self::render_menu_blue_pill(
                    ui,
                    &format!("EARLY TESTING v{} | {}", env!("CARGO_PKG_VERSION"), arch_label),
                    &palette,
                );
                if self.safe_mode {
                    Self::render_menu_blue_pill(ui, "SAFE MODE", &palette);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if Self::render_btn(ui, false).clicked() {
                        self.cancel_launch(ctx);
                        return;
                    }
                    if Self::render_btn(ui, true).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                });
            });

            if self.is_closing {
                return;
            }

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(8.0);

            if let Some(mut guard) = self.pending_crash_guard.take() {
                let mut action_taken = false;
                ui.group(|ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 110, 110),
                        egui::RichText::new("Pre-Launch Crash Doctor Guard: Critical Flag Risk Detected")
                            .size(13.5)
                            .strong(),
                    );
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .max_height(135.0)
                        .show(ui, |ui| {
                            for issue in &guard.issues {
                                ui.label(
                                    egui::RichText::new(format!("- {}", issue.title))
                                        .strong()
                                        .size(11.5)
                                        .color(egui::Color32::from_rgb(255, 200, 90)),
                                );
                                ui.label(egui::RichText::new(&issue.description).size(11.0).color(palette.text_muted));
                                if !issue.affected_keys.is_empty() {
                                    ui.weak(format!("Keys: {}", issue.affected_keys.join(", ")));
                                }
                                ui.add_space(4.0);
                            }
                        });
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(
                                egui::RichText::new("Auto-Repair & Launch")
                                    .strong()
                                    .color(egui::Color32::from_rgb(80, 235, 145)),
                            )
                            .clicked()
                        {
                            let _ = crate::launcher::crash_doctor::CrashDoctor::auto_repair(
                                &mut self.config,
                                &mut guard.flags_text,
                            );
                            if self.is_studio {
                                if let Ok(mut parsed) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(
                                    &crate::fastflags::manager::FastFlagManager::strip_json_comments(&guard.flags_text),
                                ) {
                                    crate::fastflags::manager::FastFlagManager::sanitize_studio_flags_map(&mut parsed);
                                    guard.flags_text = crate::fastflags::manager::FastFlagManager::format_flags_map_categorized(&parsed);
                                }
                                if !guard.auto_profile_applied {
                                    let _ = crate::fastflags::manager::FastFlagManager::save_studio_from_json(
                                        &guard.flags_text,
                                        &mut self.config,
                                        None,
                                    );
                                }
                            } else if !guard.auto_profile_applied {
                                let _ = crate::fastflags::manager::FastFlagManager::save_from_json(
                                    &guard.flags_text,
                                    &mut self.config,
                                    None,
                                );
                                let _ = self.config.save();
                            } else {
                                if let Ok(map) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(
                                    &crate::fastflags::manager::FastFlagManager::strip_json_comments(&guard.flags_text),
                                ) {
                                    crate::fastflags::manager::FastFlagManager::sync_config_from_flags_map(
                                        &map,
                                        &mut self.config,
                                    );
                                }
                                let _ = self.config.save();
                            }
                            if let Ok(mut s) = self.state.lock() {
                                s.status = "Crash Doctor repaired flags; launching Roblox...".to_string();
                            }
                            Self::spawn_launch_worker(
                                Arc::clone(&self.state),
                                Arc::clone(&self.egui_ctx_slot),
                                guard.params.clone(),
                                self.config.clone(),
                                self.start_time,
                                guard.auto_profile_applied,
                            );
                            action_taken = true;
                        }
                        if ui
                            .button(
                                egui::RichText::new("Launch Anyway")
                                    .color(egui::Color32::from_rgb(255, 200, 100)),
                            )
                            .clicked()
                        {
                            if let Ok(mut s) = self.state.lock() {
                                s.status = "Launching despite Crash Doctor warning...".to_string();
                            }
                            Self::spawn_launch_worker(
                                Arc::clone(&self.state),
                                Arc::clone(&self.egui_ctx_slot),
                                guard.params.clone(),
                                self.config.clone(),
                                self.start_time,
                                guard.auto_profile_applied,
                            );
                            action_taken = true;
                        }
                        if ui.button("Cancel").clicked() {
                            if guard.auto_profile_applied {
                                let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
                            }
                            self.begin_fast_close(ctx);
                            action_taken = true;
                        }
                    });
                });
                if !action_taken {
                    self.pending_crash_guard = Some(guard);
                }
            } else if let Some(err) = error {
                ui.group(|ui| {
                    let prefix = if self.is_studio { "Studio Launch Error" } else { "Launch Error" };
                    ui.colored_label(egui::Color32::from_rgb(255, 90, 90), format!("{}: {}", prefix, err));
                    ui.add_space(10.0);
                    if ui.button("Dismiss").clicked() {
                        self.begin_fast_close(ctx);
                    }
                });
            } else {
                let heading = if self.is_studio {
                    "Launching Roblox Studio..."
                } else {
                    "Launching Roblox Client..."
                };

                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.image((icon_id, egui::vec2(38.0, 38.0)));
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(heading)
                                        .size(15.0)
                                        .strong()
                                        .color(palette.title_color),
                                );
                                if self.is_studio {
                                    Self::render_menu_blue_pill(ui, "ROBLOX STUDIO", &palette);
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let status_color = if finished {
                                        egui::Color32::from_rgb(80, 220, 120)
                                    } else {
                                        palette.accent_primary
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
                                    .color(palette.text_muted),
                            );
                            ui.add_space(1.0);
                            ui.label(
                                egui::RichText::new(handshake_info)
                                    .size(11.0)
                                    .color(palette.accent_secondary),
                            );
                            if self.is_studio {
                                ui.add_space(1.0);
                                ui.label(
                                    egui::RichText::new("Environment: Roblox Studio | Isolated Studio FastFlags")
                                        .size(10.5)
                                        .color(palette.pill_text),
                                );
                            }
                        });
                    });

                    ui.add_space(10.0);

                    // Identical loading bar across Player Beta and Roblox Studio splash modes
                    let progress_bar = egui::ProgressBar::new(visual_progress)
                        .show_percentage()
                        .animate(true);
                    ui.add(progress_bar);
                });
            }

            ui.add_space(8.0);

            ui.group(|ui| {
                let labels: [&str; 4] = if self.is_studio {
                    ["Studio URI", "Studio Flags", "Engine XML", "Studio Spawn"]
                } else {
                    ["URI Handshake", "FastFlags & GPU", "Asset Mods", "Client Spawn"]
                };
                ui.horizontal_wrapped(|ui| {
                    for idx in 0..4 {
                        if idx > 0 {
                            ui.weak("|");
                        }
                        let state = stages[idx];
                        let (dot_color, text_color, tip) = match state {
                            StageState::Done => (
                                egui::Color32::from_rgb(80, 220, 120),
                                egui::Color32::from_rgb(80, 220, 120),
                                "Completed",
                            ),
                            StageState::Active => (
                                palette.accent_primary,
                                palette.text_primary,
                                "Running...",
                            ),
                            StageState::Warned => (
                                egui::Color32::from_rgb(255, 195, 70),
                                egui::Color32::from_rgb(255, 195, 70),
                                "Completed with non-fatal warning",
                            ),
                            StageState::Failed => (
                                egui::Color32::from_rgb(255, 90, 90),
                                egui::Color32::from_rgb(255, 90, 90),
                                "Stage failed",
                            ),
                            StageState::Pending => (
                                egui::Color32::from_rgb(100, 108, 125),
                                egui::Color32::from_rgb(140, 145, 160),
                                "Pending",
                            ),
                        };
                        let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                        ui.painter().circle_filled(dot_rect.center(), 3.5, dot_color);
                        ui.colored_label(
                            text_color,
                            egui::RichText::new(labels[idx]).size(11.0).strong(),
                        )
                        .on_hover_text(format!("{}: {}", labels[idx], tip));
                    }
                });
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_splash_renders_before_auto_closing_for_player_and_studio() {
        assert!(!splash_ready_to_auto_close(false, 0, true, false, 1.5, 0.85));
        assert!(!splash_ready_to_auto_close(false, 1, true, false, 1.5, 0.85));
        assert!(!splash_ready_to_auto_close(false, 2, true, false, 0.40, 0.85));
        assert!(!splash_ready_to_auto_close(false, 2, false, false, 1.5, 0.85));
        assert!(!splash_ready_to_auto_close(false, 2, true, true, 1.5, 0.85));
        assert!(!splash_ready_to_auto_close(true, 10, true, false, 5.0, 0.85));
        assert!(splash_ready_to_auto_close(false, 2, true, false, 0.85, 0.85));

        for is_studio in [false, true] {
            let state = Arc::new(Mutex::new(SplashState {
                progress: 1.0,
                status: "Spawned".to_string(),
                handshake_info: "Ready".to_string(),
                stages: [StageState::Done; 4],
                elapsed_ms: Some(18),
                finished: true,
                error: None,
                child_pid: Some(1234),
            }));
            let mut splash = SplashApp {
                state,
                config: AppConfig::default(),
                is_studio,
                safe_mode: false,
                preview_mode: false,
                auto_profile_applied: false,
                start_time: std::time::Instant::now() - std::time::Duration::from_secs(2),
                first_painted_at: None,
                rendered_frames: 0,
                icon_tex: None,
                is_closing: false,
                pending_crash_guard: None,
                egui_ctx_slot: Arc::new(Mutex::new(None)),
            };
            let ctx = egui::Context::default();
            crate::ui::style::StyleManager::setup_splash_fonts(&ctx);

            // Frames 1 and 2 must paint shapes instead of closing immediately even when worker already finished
            let out1 = ctx.run(egui::RawInput::default(), |ctx| {
                splash.update_ui(ctx);
            });
            assert!(!splash.is_closing);
            assert_eq!(splash.rendered_frames, 1);
            assert!(splash.first_painted_at.is_some());
            assert!(!out1.shapes.is_empty());

            let out2 = ctx.run(egui::RawInput::default(), |ctx| {
                splash.update_ui(ctx);
            });
            assert!(!splash.is_closing);
            assert_eq!(splash.rendered_frames, 2);
            assert!(!out2.shapes.is_empty());

            // Once rendered >= 2 frames and visible duration has elapsed, next update_ui enters closing state
            splash.first_painted_at = Some(std::time::Instant::now() - std::time::Duration::from_secs(1));
            let out3 = ctx.run(egui::RawInput::default(), |ctx| {
                splash.update_ui(ctx);
            });
            assert!(splash.is_closing);
            assert!(out3.shapes.is_empty());
        }
    }

    #[test]
    fn test_splash_crash_guard_renders_and_cancel_restores_auto_profile() {
        struct GuardDir(std::path::PathBuf);
        impl Drop for GuardDir {
            fn drop(&mut self) {
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_splash_guard_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();
        let _g = GuardDir(temp_dir.clone());
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));

        let mut pvp = AppConfig::default();
        pvp.target_fps = 9999;
        crate::profiles::ProfileManager::save_profile("PvP", &pvp).unwrap();

        let mut def = AppConfig::default();
        def.target_fps = 240;
        def.place_profile_rules.insert(1818, "PvP".to_string());
        def.save().unwrap();

        let mut active_cfg = AppConfig::load();
        assert!(crate::profiles::ProfileManager::apply_place_profile_for_launch(
            &mut active_cfg,
            Some(1818),
            false,
            false
        ));
        assert_eq!(AppConfig::load().target_fps, 9999);

        let flags_text = r#"{"FFlagDebugGraphicsPreferVulkan":"True","FFlagDebugGraphicsPreferD3D11":"True"}"#.to_string();
        let issues = crate::launcher::crash_doctor::CrashDoctor::diagnose_prelaunch_critical_flags(
            &active_cfg,
            Some(&flags_text),
        );
        assert!(!issues.is_empty());

        let state = Arc::new(Mutex::new(SplashState {
            progress: 0.08,
            status: "Pre-launch Crash Doctor detected critical FastFlag risks.".to_string(),
            handshake_info: "Place #1818".to_string(),
            stages: [
                StageState::Active,
                StageState::Pending,
                StageState::Pending,
                StageState::Pending,
            ],
            elapsed_ms: None,
            finished: false,
            error: None,
            child_pid: None,
        }));
        let mut splash = SplashApp {
            state,
            config: active_cfg,
            is_studio: false,
            safe_mode: false,
            preview_mode: false,
            auto_profile_applied: true,
            start_time: std::time::Instant::now() - std::time::Duration::from_secs(2),
            first_painted_at: Some(std::time::Instant::now() - std::time::Duration::from_secs(2)),
            rendered_frames: 3,
            icon_tex: None,
            is_closing: false,
            pending_crash_guard: Some(SplashCrashGuard {
                issues,
                flags_text,
                params: LaunchParams::parse("roblox://experiences/start?placeId=1818"),
                auto_profile_applied: true,
            }),
            egui_ctx_slot: Arc::new(Mutex::new(None)),
        };

        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_splash_fonts(&ctx);
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            splash.update_ui(ctx);
        });
        assert!(!out.shapes.is_empty());
        assert!(!splash.is_closing, "Splash with pending crash guard must NOT auto-close");
        assert!(splash.pending_crash_guard.is_some());

        splash.cancel_launch(&ctx);
        assert!(splash.is_closing);
        assert_eq!(AppConfig::load().target_fps, 240);
        assert!(crate::config::AppState::load_raw().auto_profile_restore.is_none());
    }

    #[test]
    fn test_concurrent_unbound_launch_crash_guard_uses_config_not_disk_bound_flags() {
        struct GuardDir(std::path::PathBuf);
        impl Drop for GuardDir {
            fn drop(&mut self) {
                crate::config::Paths::set_test_roblox_versions_dir(None);
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_splash_unbound_guard_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let versions_dir = temp_dir.join("Versions");
        let v_dir = versions_dir.join("version-abc");
        std::fs::create_dir_all(v_dir.join("ClientSettings")).unwrap();
        std::fs::write(v_dir.join("RobloxPlayerBeta.exe"), b"MZ").unwrap();
        // Disk ClientAppSettings.json holds another session's bound profile with conflicting flags
        std::fs::write(
            v_dir.join("ClientSettings").join("ClientAppSettings.json"),
            r#"{"FFlagDebugGraphicsPreferVulkan":"True","FFlagDebugGraphicsPreferD3D11":"True"}"#,
        )
        .unwrap();

        let _g = GuardDir(temp_dir.clone());
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        crate::config::Paths::set_test_roblox_versions_dir(Some(versions_dir));

        let mut bound = AppConfig::default();
        bound.rendering_api = crate::config::RenderingApi::Vulkan;
        bound.custom_flags.insert(
            "FFlagDebugGraphicsPreferD3D11".to_string(),
            serde_json::json!("True"),
        );
        crate::profiles::ProfileManager::save_profile("ConflictBound", &bound).unwrap();

        let mut def = AppConfig::default();
        def.rendering_api = crate::config::RenderingApi::Direct3D11;
        def.target_fps = 144;
        def.place_profile_rules.insert(1818, "ConflictBound".to_string());
        def.save().unwrap();

        // Instance 1 is running bound Place 1818
        let mut cfg1 = AppConfig::load();
        assert!(crate::profiles::ProfileManager::apply_place_profile_for_launch(
            &mut cfg1,
            Some(1818),
            false,
            false
        ));

        // Instance 2 launches an unbound Place 9999 -> auto_profile_applied = false, cfg2 = original_config (clean D3D11)
        let mut cfg2 = AppConfig::load();
        let applied2 = crate::profiles::ProfileManager::apply_place_profile_for_launch(
            &mut cfg2,
            Some(9999),
            false,
            false
        );
        assert!(!applied2);
        assert_eq!(cfg2.rendering_api, crate::config::RenderingApi::Direct3D11);

        let flags_text = resolve_splash_crash_guard_flags(&cfg2, false, applied2);
        let issues = crate::launcher::crash_doctor::CrashDoctor::diagnose_prelaunch_critical_flags(
            &cfg2,
            Some(&flags_text),
        );
        assert!(
            issues.is_empty(),
            "Concurrent unbound launch must inspect original_config rather than active bound profile's ClientAppSettings.json on disk, got: {:?}",
            issues
        );
    }
}
