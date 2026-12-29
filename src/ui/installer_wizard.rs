//! OxideStrap Windows-Only Hardware & Architecture Diagnostic Installer GUI
//!
//! Opens a dedicated Windows installer window that inspects the current machine's
//! Operating System architecture (`x32` vs `x64` vs `ARM64`) and CPU compatibility
//! (`SSE2`, `SSE4.1`, `SSE4.2`, `AVX`, `AVX2`, `FMA`, `BMI1`, `BMI2`), clearly displays
//! which OxideStrap executable (`x64` vs `x32`) is the right one for the current device,
//! and installs or extracts the right binary in one click.

use std::path::PathBuf;
use std::time::{Duration, Instant};
use eframe::egui;

use crate::config::Paths;
use crate::installer::hardware_probe::{
    HardwareDiagnosticReport, NativeOsArch, RecommendedBinary,
};
use crate::installer::{Installer, ProtocolRegistrationChoice, ShortcutOptions};
use crate::ui::i18n::{effective_language, tr_str, AppLanguage};
use crate::ui::style;

pub fn installer_window_title() -> String {
    format!("OxideStrap Installer (v{})", env!("CARGO_PKG_VERSION"))
}

pub(crate) fn format_installer_error_message(err: &str) -> String {
    let lower = err.to_ascii_lowercase();
    if lower.contains("in use")
        || lower.contains("locked")
        || lower.contains("denied")
        || lower.contains("sharing")
        || lower.contains("being used by another process")
        || lower.contains("replace")
        || lower.contains("rename")
    {
        format!(
            "Installation failed because OxideStrap.exe appears to be running or locked. Please close any running OxideStrap window or Tray icon and try again. Details: {}",
            err
        )
    } else {
        format!("Installation failed: {}", err)
    }
}

fn is_another_oxidestrap_gui_running() -> bool {
    if crate::launcher::gpu_driver::is_test_harness_active() {
        return false;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
        use windows_sys::Win32::System::Threading::GetCurrentProcessId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowTextW, GetWindowThreadProcessId,
        };

        let self_pid = GetCurrentProcessId();
        let oxidestrap_pids = crate::launcher::process::find_pids_by_exe("OxideStrap.exe");
        if oxidestrap_pids.iter().all(|&p| p == self_pid) {
            return false;
        }

        struct SearchState<'a> {
            self_pid: u32,
            oxidestrap_pids: &'a [u32],
            found: bool,
        }

        unsafe extern "system" fn check_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let st = &mut *(lparam as *mut SearchState<'_>);
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != 0 && pid != st.self_pid && st.oxidestrap_pids.contains(&pid) {
                let mut buf = [0u16; 128];
                let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
                if len > 0 {
                    let title = String::from_utf16_lossy(&buf[..len as usize]);
                    if title.starts_with("OxideStrap (v")
                        || title.starts_with("OxideStrap - Early Testing")
                    {
                        st.found = true;
                        return 0;
                    }
                }
            }
            1
        }

        let mut search = SearchState {
            self_pid,
            oxidestrap_pids: &oxidestrap_pids,
            found: false,
        };
        EnumWindows(
            Some(check_proc),
            &mut search as *mut SearchState<'_> as LPARAM,
        );
        search.found
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub struct InstallerPayloads {
    pub x64_bytes: &'static [u8],
    pub x32_bytes: &'static [u8],
}

pub struct InstallerWizardApp {
    report: HardwareDiagnosticReport,
    selected_binary: RecommendedBinary,
    payloads: InstallerPayloads,
    scan_start: Instant,
    status_message: Option<(String, bool)>,
    installed_path: Option<PathBuf>,
    extracted_path: Option<PathBuf>,
    icon_tex: Option<egui::TextureHandle>,
    opt_register_player_protocol: bool,
    opt_register_studio_protocol: bool,
    opt_desktop_shortcut: bool,
    opt_taskbar_shortcut: bool,
    desktop_already_exists: bool,
    taskbar_already_exists: bool,
    pending_shortcut_confirm_launch: Option<bool>,
    ui_theme: crate::config::UiTheme,
    custom_theme: Option<crate::config::CustomTheme>,
    theme_ambient_effects: bool,
    ui_language: AppLanguage,
}

impl InstallerWizardApp {
    pub fn run(payloads: InstallerPayloads) -> Result<(), eframe::Error> {
        let report = HardwareDiagnosticReport::gather();
        let selected_binary = report.recommended_binary;
        let desktop_already_exists = Installer::has_desktop_shortcut();
        let taskbar_already_exists = Installer::has_taskbar_shortcut();

        let win_w = 780.0;
        let win_h = 720.0;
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

        let win_title = installer_window_title();
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([win_w, win_h])
                .with_min_inner_size([700.0, 600.0])
                .with_position([pos_x, pos_y])
                .with_icon(crate::assets::icon_data::get_icon_data())
                .with_title(win_title.clone())
                .with_active(true),
            vsync: true,
            ..Default::default()
        };

        let cfg = crate::config::AppConfig::load();
        let ui_theme = cfg.ui_theme;
        let custom_theme = cfg.active_custom_theme().cloned();
        let theme_ambient_effects = cfg.theme_ambient_effects;
        let ui_language = effective_language(&cfg);
        let opt_register_player_protocol = cfg.register_player_protocol;
        let opt_register_studio_protocol = cfg.register_studio_protocol;

        eframe::run_native(
            &win_title,
            options,
            Box::new(move |cc| {
                style::StyleManager::setup_minimal_ascii_fonts(&cc.egui_ctx);
                style::StyleManager::ensure_fonts_for_language(&cc.egui_ctx, ui_language);
                style::StyleManager::apply_theme_for_config(&cc.egui_ctx, &cfg);
                Ok(Box::new(Self {
                    report,
                    selected_binary,
                    payloads,
                    scan_start: Instant::now(),
                    status_message: None,
                    installed_path: None,
                    extracted_path: None,
                    icon_tex: None,
                    opt_register_player_protocol,
                    opt_register_studio_protocol,
                    opt_desktop_shortcut: true,
                    opt_taskbar_shortcut: true,
                    desktop_already_exists,
                    taskbar_already_exists,
                    pending_shortcut_confirm_launch: None,
                    ui_theme,
                    custom_theme,
                    theme_ambient_effects,
                    ui_language,
                }))
            }),
        )
    }

    fn resolve_payload_for(
        &self,
        bin: RecommendedBinary,
    ) -> Option<std::borrow::Cow<'static, [u8]>> {
        let embedded = match bin {
            RecommendedBinary::X64 => self.payloads.x64_bytes,
            RecommendedBinary::X32 => self.payloads.x32_bytes,
        };
        if !embedded.is_empty() {
            return Some(std::borrow::Cow::Borrowed(embedded));
        }

        // Fallback if launched via `OxideStrap.exe --installer` from a workspace/dist directory
        if let Ok(cur_exe) = std::env::current_exe() {
            if let Some(dir) = cur_exe.parent() {
                let candidates = [
                    dir.join(bin.relative_dist_path()),
                    dir.parent()
                        .unwrap_or(dir)
                        .join(bin.relative_dist_path()),
                    dir.parent()
                        .and_then(|p| p.parent())
                        .unwrap_or(dir)
                        .join(bin.relative_dist_path()),
                ];
                for c in &candidates {
                    if c.is_file() {
                        if let Ok(bytes) = std::fs::read(c) {
                            if !bytes.is_empty() {
                                return Some(std::borrow::Cow::Owned(bytes));
                            }
                        }
                    }
                }
            }
            // If current exe matches requested architecture, use current_exe bytes
            let cur_is_64 = cfg!(target_pointer_width = "64");
            if (bin == RecommendedBinary::X64 && cur_is_64)
                || (bin == RecommendedBinary::X32 && !cur_is_64)
            {
                if let Ok(bytes) = std::fs::read(&cur_exe) {
                    if !bytes.is_empty() {
                        return Some(std::borrow::Cow::Owned(bytes));
                    }
                }
            }
        }
        None
    }

    fn request_install(&mut self, launch_after: bool) {
        self.desktop_already_exists = Installer::has_desktop_shortcut();
        self.taskbar_already_exists = Installer::has_taskbar_shortcut();

        let conflict_desktop = self.opt_desktop_shortcut && self.desktop_already_exists;
        let conflict_taskbar = self.opt_taskbar_shortcut && self.taskbar_already_exists;

        if conflict_desktop || conflict_taskbar {
            self.pending_shortcut_confirm_launch = Some(launch_after);
        } else {
            self.perform_install(launch_after, true);
        }
    }

    fn perform_install(&mut self, launch_after: bool, overwrite_existing_shortcuts: bool) {
        if self.selected_binary == RecommendedBinary::X64 && !self.report.x64_binary_compatible {
            self.status_message = Some((
                "Cannot install the 64-Bit (x64) executable on a 32-Bit (x32) Windows OS. Please select the Recommended 32-Bit (x32) executable.".to_string(),
                true,
            ));
            return;
        }

        let payload = match self.resolve_payload_for(self.selected_binary) {
            Some(bytes) => bytes,
            None => {
                self.status_message = Some((
                    format!(
                        "Could not locate embedded or local binary payload for {}.",
                        self.selected_binary.label()
                    ),
                    true,
                ));
                return;
            }
        };

        let shortcut_opts = ShortcutOptions {
            create_desktop: self.opt_desktop_shortcut,
            pin_taskbar: self.opt_taskbar_shortcut,
            overwrite_existing_desktop: overwrite_existing_shortcuts,
            overwrite_existing_taskbar: overwrite_existing_shortcuts,
        };
        let protocol_choice = ProtocolRegistrationChoice {
            register_player: self.opt_register_player_protocol,
            register_studio: self.opt_register_studio_protocol,
        };

        match Installer::install_payload_bytes_with_protocol_choices(
            &payload,
            shortcut_opts,
            protocol_choice,
        ) {
            Ok(target_exe) => {
                self.installed_path = Some(target_exe.clone());
                self.desktop_already_exists = Installer::has_desktop_shortcut();
                self.taskbar_already_exists = Installer::has_taskbar_shortcut();
                let arch_tag = match self.selected_binary {
                    RecommendedBinary::X64 => "x64 (64-Bit Native)",
                    RecommendedBinary::X32 => "x32 (32-Bit Native)",
                };
                if launch_after {
                    if is_another_oxidestrap_gui_running() {
                        self.status_message = Some((
                            format!(
                                "Installed OxideStrap [{}] at: {}. An older OxideStrap window is still open -- close it and reopen OxideStrap to run the updated version.",
                                arch_tag,
                                target_exe.display()
                            ),
                            false,
                        ));
                    } else {
                        match std::process::Command::new(&target_exe).arg("--menu").spawn() {
                            Ok(_) => {
                                self.status_message = Some((
                                    format!(
                                        "Installed & launched OxideStrap [{}] at: {}",
                                        arch_tag,
                                        target_exe.display()
                                    ),
                                    false,
                                ));
                            }
                            Err(spawn_err) => {
                                self.status_message = Some((
                                    format!(
                                        "Installed OxideStrap [{}] at: {}, but failed to launch it: {}",
                                        arch_tag,
                                        target_exe.display(),
                                        spawn_err
                                    ),
                                    true,
                                ));
                            }
                        }
                    }
                } else {
                    self.status_message = Some((
                        format!(
                            "Successfully installed OxideStrap [{}] to: {}",
                            arch_tag,
                            target_exe.display()
                        ),
                        false,
                    ));
                }
            }
            Err(e) => {
                self.status_message = Some((format_installer_error_message(&e), true));
            }
        }
    }

    fn perform_extract_next_to_installer(&mut self, bin: RecommendedBinary) {
        let payload = match self.resolve_payload_for(bin) {
            Some(bytes) => bytes,
            None => {
                self.status_message = Some((
                    format!("No binary payload available to extract for {}.", bin.label()),
                    true,
                ));
                return;
            }
        };

        let out_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| Paths::oxidestrap_dir());

        let out_file = out_dir.join(bin.standalone_filename());
        match std::fs::write(&out_file, payload.as_ref()) {
            Ok(_) => {
                self.extracted_path = Some(out_file.clone());
                self.status_message = Some((
                    format!(
                        "Extracted standalone executable ({:.2} MB) to: {}",
                        payload.len() as f64 / (1024.0 * 1024.0),
                        out_file.display()
                    ),
                    false,
                ));
            }
            Err(e) => {
                self.status_message = Some((
                    format!("Failed to extract {} to disk: {}", bin.standalone_filename(), e),
                    true,
                ));
            }
        }
    }
}

impl eframe::App for InstallerWizardApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.icon_tex.is_none() {
            let icon = crate::assets::icon_data::get_icon_data();
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [icon.width as usize, icon.height as usize],
                &icon.rgba,
            );
            self.icon_tex = Some(ctx.load_texture(
                "installer_header_icon",
                image,
                egui::TextureOptions::LINEAR,
            ));
        }

        let elapsed = self.scan_start.elapsed().as_secs_f32();
        let scan_duration = 0.65_f32;
        let scan_progress = (elapsed / scan_duration).clamp(0.0, 1.0);
        if scan_progress < 1.0 {
            ctx.request_repaint_after(Duration::from_millis(16));
        }

        let palette = if let Some(ref ct) = self.custom_theme {
            crate::ui::themes::ThemePalette::from_custom(ct)
        } else {
            crate::ui::themes::ThemePalette::for_theme(self.ui_theme)
        };
        let has_backdrop = self.theme_ambient_effects
            || self
                .custom_theme
                .as_ref()
                .and_then(|c| c.background_media.as_ref())
                .is_some();
        if has_backdrop {
            let screen = ctx.screen_rect();
            let bg_painter = ctx.layer_painter(egui::LayerId::background());
            bg_painter.rect_filled(screen, egui::Rounding::ZERO, palette.window_bg);
            let animated = if let Some(ref ct) = self.custom_theme {
                crate::ui::themes::paint_custom_theme_backdrop(
                    ctx,
                    &bg_painter,
                    screen,
                    egui::Rounding::ZERO,
                    ct,
                    self.theme_ambient_effects,
                    crate::ui::themes::BackdropMode::WindowAmbient,
                    elapsed as f64,
                )
            } else {
                crate::ui::themes::paint_theme_backdrop(
                    &bg_painter,
                    screen,
                    egui::Rounding::ZERO,
                    self.ui_theme,
                    crate::ui::themes::BackdropMode::WindowAmbient,
                    elapsed as f64,
                );
                crate::ui::themes::ThemePalette::is_animated(self.ui_theme)
            };
            if animated && !crate::launcher::gpu_driver::is_test_harness_active() {
                ctx.request_repaint_after(Duration::from_millis(33));
            }
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(if has_backdrop {
                        egui::Color32::TRANSPARENT
                    } else {
                        palette.window_bg
                    })
                    .inner_margin(egui::Margin::symmetric(18.0, 14.0)),
            )
            .show(ctx, |ui| {
                // Top Header Banner
                egui::Frame::none()
                    .fill(palette.card_bg)
                    .stroke(egui::Stroke::new(1.0_f32, palette.card_border))
                    .rounding(egui::Rounding::same(8.0))
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if let Some(ref tex) = self.icon_tex {
                                ui.add(
                                    egui::Image::new(tex)
                                        .fit_to_exact_size(egui::vec2(38.0, 38.0))
                                        .rounding(6.0),
                                );
                                ui.add_space(6.0);
                            }
                            let lang = self.ui_language;
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(tr_str(lang, "OXIDESTRAP INSTALLER"))
                                            .size(17.0)
                                            .strong()
                                            .color(palette.title_color),
                                    );
                                    ui.colored_label(
                                        palette.accent_primary,
                                        egui::RichText::new(format!("[v{} | WINDOWS x32 / x64 PROBE]", env!("CARGO_PKG_VERSION")))
                                            .size(11.0)
                                            .strong(),
                                    );
                                });
                                ui.label(
                                    egui::RichText::new(tr_str(
                                        lang,
                                        "Automatically detects whether your Windows OS is x32 (32-bit) or x64 (64-bit), verifies CPU instruction set compatibility, and selects the right OxideStrap executable.",
                                    ))
                                    .size(11.5)
                                    .color(palette.text_muted),
                                );
                            });

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui
                                    .button(tr_str(lang, "Re-Scan PC"))
                                    .on_hover_text(tr_str(
                                        lang,
                                        "Re-run hardware and OS architecture detection on this computer",
                                    ))
                                    .clicked()
                                {
                                    self.report = HardwareDiagnosticReport::gather();
                                    self.selected_binary = self.report.recommended_binary;
                                    self.desktop_already_exists = Installer::has_desktop_shortcut();
                                    self.taskbar_already_exists = Installer::has_taskbar_shortcut();
                                    self.scan_start = Instant::now();
                                }
                            });
                        });
                    });

                ui.add_space(8.0);

                // Scan Progress Bar
                let scan_status_text = if scan_progress < 0.35 {
                    "Scanning Windows Kernel & Native OS Architecture (x32 vs x64)..."
                } else if scan_progress < 0.75 {
                    "Probing Processor Model, Logical Cores & SIMD Instruction Sets (SSE2 / AVX2)..."
                } else if scan_progress < 1.0 {
                    "Matching Hardware Profile Against OxideStrap x64 & x32 Executables..."
                } else {
                    "[DIAGNOSTIC COMPLETE] System Architecture & CPU Compatibility Verified"
                };

                egui::Frame::none()
                    .fill(egui::Color32::from_rgb(17, 21, 30))
                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(38, 48, 68)))
                    .rounding(egui::Rounding::same(6.0))
                    .inner_margin(egui::Margin::symmetric(12.0, 6.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let dot_color = if scan_progress < 1.0 {
                                egui::Color32::from_rgb(0, 210, 255)
                            } else {
                                egui::Color32::from_rgb(75, 235, 140)
                            };
                            ui.colored_label(dot_color, egui::RichText::new(scan_status_text).size(11.5).strong());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    egui::RichText::new(format!("{:.0}%", scan_progress * 100.0))
                                        .size(11.0)
                                        .monospace()
                                        .color(egui::Color32::from_rgb(150, 175, 210)),
                                );
                            });
                        });
                    });

                ui.add_space(8.0);

                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        // =========================================================================
                        // SECTION 1: HARDWARE & OS ARCHITECTURE DETECTION REPORT
                        // =========================================================================
                        egui::Frame::none()
                            .fill(egui::Color32::from_rgb(18, 22, 32))
                            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(44, 54, 76)))
                            .rounding(egui::Rounding::same(7.0))
                            .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new("1. DETECTED SYSTEM & CPU COMPATIBILITY REPORT")
                                        .size(12.5)
                                        .strong()
                                        .color(egui::Color32::from_rgb(0, 210, 255)),
                                );
                                ui.add_space(6.0);

                                egui::Grid::new("installer_hw_report_grid")
                                    .num_columns(2)
                                    .spacing([18.0, 6.0])
                                    .striped(true)
                                    .show(ui, |ui| {
                                        // Row 1: Windows OS Edition
                                        ui.label(
                                            egui::RichText::new("Windows Operating System:")
                                                .size(11.5)
                                                .color(egui::Color32::from_rgb(165, 175, 195)),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(&self.report.os_product_name)
                                                    .size(12.0)
                                                    .strong()
                                                    .color(egui::Color32::WHITE),
                                            );
                                            if self.report.os_info.is_roblox_supported() {
                                                ui.colored_label(
                                                    egui::Color32::from_rgb(80, 230, 135),
                                                    egui::RichText::new("[Supported Windows 10/11]").size(11.0).strong(),
                                                );
                                            } else {
                                                ui.colored_label(
                                                    egui::Color32::from_rgb(255, 185, 60),
                                                    egui::RichText::new("[Legacy Windows 7/8 Advisory]").size(11.0).strong(),
                                                );
                                            }
                                        });
                                        ui.end_row();

                                        // Row 2: OS Architecture (x32 vs x64)
                                        ui.label(
                                            egui::RichText::new("Detected OS Architecture:")
                                                .size(11.5)
                                                .color(egui::Color32::from_rgb(165, 175, 195)),
                                        );
                                        let arch_color = match self.report.native_os_arch {
                                            NativeOsArch::X64 => egui::Color32::from_rgb(0, 225, 255),
                                            NativeOsArch::X32 => egui::Color32::from_rgb(255, 200, 75),
                                            NativeOsArch::Arm64 => egui::Color32::from_rgb(190, 145, 255),
                                        };
                                        ui.horizontal(|ui| {
                                            ui.colored_label(
                                                arch_color,
                                                egui::RichText::new(self.report.native_os_arch.display_title())
                                                    .size(12.5)
                                                    .strong(),
                                            );
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "(Installer Process: {})",
                                                    self.report.installer_process_arch
                                                ))
                                                .size(10.5)
                                                .color(egui::Color32::from_rgb(135, 145, 165)),
                                            );
                                        });
                                        ui.end_row();

                                        // Row 3: Processor Model
                                        ui.label(
                                            egui::RichText::new("Processor (CPU) Model:")
                                                .size(11.5)
                                                .color(egui::Color32::from_rgb(165, 175, 195)),
                                        );
                                        let clock_suffix = self
                                            .report
                                            .cpu_base_mhz
                                            .map(|mhz| format!(" @ {} MHz", mhz))
                                            .unwrap_or_default();
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{}{} ({} Logical Cores, {})",
                                                self.report.cpu_brand,
                                                clock_suffix,
                                                self.report.cpu_logical_cores,
                                                self.report.cpu_vendor
                                            ))
                                            .size(11.5)
                                            .strong()
                                            .color(egui::Color32::from_rgb(230, 238, 250)),
                                        );
                                        ui.end_row();

                                        // Row 4: Instruction Sets
                                        ui.label(
                                            egui::RichText::new("CPU Instruction Sets:")
                                                .size(11.5)
                                                .color(egui::Color32::from_rgb(165, 175, 195)),
                                        );
                                        ui.horizontal_wrapped(|ui| {
                                            let flags = [
                                                ("SSE2", self.report.cpu_features.sse2),
                                                ("SSE4.1", self.report.cpu_features.sse41),
                                                ("SSE4.2", self.report.cpu_features.sse42),
                                                ("AVX", self.report.cpu_features.avx),
                                                ("AVX2", self.report.cpu_features.avx2),
                                                ("FMA", self.report.cpu_features.fma),
                                                ("BMI1", self.report.cpu_features.bmi1),
                                                ("BMI2", self.report.cpu_features.bmi2),
                                            ];
                                            for (name, supported) in flags {
                                                let (fg, bg) = if supported {
                                                    (
                                                        egui::Color32::from_rgb(95, 245, 155),
                                                        egui::Color32::from_rgb(20, 52, 36),
                                                    )
                                                } else {
                                                    (
                                                        egui::Color32::from_rgb(120, 130, 148),
                                                        egui::Color32::from_rgb(25, 29, 38),
                                                    )
                                                };
                                                egui::Frame::none()
                                                    .fill(bg)
                                                    .rounding(egui::Rounding::same(3.0))
                                                    .inner_margin(egui::Margin::symmetric(5.0, 2.0))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            egui::RichText::new(format!(
                                                                "{}: {}",
                                                                name,
                                                                if supported { "YES" } else { "NO" }
                                                            ))
                                                            .size(10.0)
                                                            .monospace()
                                                            .strong()
                                                            .color(fg),
                                                        );
                                                    });
                                            }
                                        });
                                        ui.end_row();

                                        // Row 5: CPU Compatibility Status
                                        ui.label(
                                            egui::RichText::new("CPU Compatibility Status:")
                                                .size(11.5)
                                                .color(egui::Color32::from_rgb(165, 175, 195)),
                                        );
                                        ui.colored_label(
                                            egui::Color32::from_rgb(85, 240, 145),
                                            egui::RichText::new(self.report.cpu_compat_tier.badge_text())
                                                .size(11.5)
                                                .strong(),
                                        );
                                        ui.end_row();
                                    });
                            });

                        ui.add_space(10.0);

                        // =========================================================================
                        // SECTION 2: THE RIGHT EXECUTABLE FOR THIS DEVICE (VERDICT BANNER)
                        // =========================================================================
                        egui::Frame::none()
                            .fill(egui::Color32::from_rgb(15, 38, 32))
                            .stroke(egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(65, 225, 145)))
                            .rounding(egui::Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(14.0, 11.0))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        egui::RichText::new("RIGHT EXECUTABLE FOR THIS DEVICE:")
                                            .size(12.0)
                                            .strong()
                                            .color(egui::Color32::from_rgb(165, 245, 200)),
                                    );
                                    ui.label(
                                        egui::RichText::new(self.report.recommended_binary.label())
                                            .size(14.0)
                                            .strong()
                                            .color(egui::Color32::from_rgb(95, 255, 165)),
                                    );
                                });
                                ui.add_space(3.0);
                                ui.label(
                                    egui::RichText::new(&self.report.recommendation_reason)
                                        .size(11.5)
                                        .color(egui::Color32::from_rgb(215, 232, 225)),
                                );
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Distribution Path: {}   |   Standalone File: {}",
                                            self.report.recommended_binary.relative_dist_path(),
                                            self.report.recommended_binary.standalone_filename()
                                        ))
                                        .size(11.0)
                                        .monospace()
                                        .color(egui::Color32::from_rgb(130, 225, 255)),
                                    );
                                });
                            });

                        ui.add_space(10.0);

                        // =========================================================================
                        // SECTION 3: EXECUTABLE COMPARISON & SELECTION (x64 vs x32)
                        // =========================================================================
                        ui.label(
                            egui::RichText::new("2. SELECT OR EXTRACT EXECUTABLE BUILD (x64 vs x32)")
                                .size(12.5)
                                .strong()
                                .color(egui::Color32::from_rgb(0, 210, 255)),
                        );
                        ui.add_space(5.0);

                        for candidate in [RecommendedBinary::X64, RecommendedBinary::X32] {
                            let is_recommended = self.report.recommended_binary == candidate;
                            let is_selected = self.selected_binary == candidate;
                            let is_compatible = match candidate {
                                RecommendedBinary::X64 => self.report.x64_binary_compatible,
                                RecommendedBinary::X32 => self.report.x32_binary_compatible,
                            };
                            let payload_len = match candidate {
                                RecommendedBinary::X64 => self.payloads.x64_bytes.len(),
                                RecommendedBinary::X32 => self.payloads.x32_bytes.len(),
                            };

                            let card_bg = if is_selected {
                                egui::Color32::from_rgb(20, 32, 48)
                            } else {
                                egui::Color32::from_rgb(17, 20, 29)
                            };
                            let card_border = if is_selected {
                                egui::Color32::from_rgb(0, 205, 255)
                            } else if is_recommended {
                                egui::Color32::from_rgb(60, 175, 115)
                            } else {
                                egui::Color32::from_rgb(42, 50, 68)
                            };

                            egui::Frame::none()
                                .fill(card_bg)
                                .stroke(egui::Stroke::new(
                                    if is_selected { 1.5_f32 } else { 1.0_f32 },
                                    card_border,
                                ))
                                .rounding(egui::Rounding::same(6.0))
                                .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        let mut radio_sel = is_selected;
                                        if ui
                                            .add_enabled(
                                                is_compatible,
                                                egui::Checkbox::new(&mut radio_sel, ""),
                                            )
                                            .clicked()
                                            && is_compatible
                                        {
                                            self.selected_binary = candidate;
                                        }

                                        ui.label(
                                            egui::RichText::new(candidate.label())
                                                .size(12.5)
                                                .strong()
                                                .color(egui::Color32::WHITE),
                                        );

                                        if is_recommended {
                                            ui.colored_label(
                                                egui::Color32::from_rgb(80, 245, 145),
                                                egui::RichText::new("[RECOMMENDED FOR THIS PC]")
                                                    .size(11.0)
                                                    .strong(),
                                            );
                                        } else if is_compatible {
                                            ui.colored_label(
                                                egui::Color32::from_rgb(0, 205, 255),
                                                egui::RichText::new("[COMPATIBLE VIA WOW64 SUBSYSTEM]")
                                                    .size(11.0)
                                                    .strong(),
                                            );
                                        } else {
                                            ui.colored_label(
                                                egui::Color32::from_rgb(255, 95, 95),
                                                egui::RichText::new("[INCOMPATIBLE WITH 32-BIT OS]")
                                                    .size(11.0)
                                                    .strong(),
                                            );
                                        }

                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .small_button(format!(
                                                        "Extract {} Here",
                                                        candidate.standalone_filename()
                                                    ))
                                                    .on_hover_text(
                                                        "Save this standalone executable right next to OxideStrap-Installer.exe",
                                                    )
                                                    .clicked()
                                                {
                                                    self.perform_extract_next_to_installer(candidate);
                                                }

                                                if is_compatible && !is_selected {
                                                    if ui.small_button("Select Build").clicked() {
                                                        self.selected_binary = candidate;
                                                    }
                                                }
                                            },
                                        );
                                    });

                                    ui.add_space(2.0);
                                    let size_text = if payload_len > 0 {
                                        format!(
                                            "Embedded in Installer ({:.2} MB)  |  Repo Path: {}",
                                            payload_len as f64 / (1024.0 * 1024.0),
                                            candidate.relative_dist_path()
                                        )
                                    } else {
                                        format!("Repo Path: {}", candidate.relative_dist_path())
                                    };
                                    ui.label(
                                        egui::RichText::new(size_text)
                                            .size(10.5)
                                            .monospace()
                                            .color(egui::Color32::from_rgb(155, 170, 195)),
                                    );
                                });
                            ui.add_space(6.0);
                        }

                        ui.add_space(6.0);

                        // =========================================================================
                        // SECTION 4: ROBLOX INTEGRATION, SHORTCUT OPTIONS & INSTALL ACTIONS
                        // =========================================================================
                        let lang = self.ui_language;
                        let target_install_path = Installer::get_target_exe_path();
                        egui::Frame::none()
                            .fill(egui::Color32::from_rgb(19, 24, 35))
                            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(48, 60, 86)))
                            .rounding(egui::Rounding::same(7.0))
                            .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{}: {}",
                                        tr_str(lang, "Target Install Destination"),
                                        target_install_path.display()
                                    ))
                                    .size(11.0)
                                    .monospace()
                                    .color(egui::Color32::from_rgb(175, 190, 215)),
                                );
                                ui.add_space(6.0);

                                // Plain-English Roblox Player vs Studio Protocol Registration Choices
                                egui::Frame::none()
                                    .fill(egui::Color32::from_rgb(15, 20, 30))
                                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(40, 54, 78)))
                                    .rounding(egui::Rounding::same(6.0))
                                    .inner_margin(egui::Margin::symmetric(10.0, 7.0))
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(tr_str(
                                                lang,
                                                "Roblox Website Integration (Choose what OxideStrap should connect to):",
                                            ))
                                            .size(11.5)
                                            .strong()
                                            .color(egui::Color32::from_rgb(115, 215, 255)),
                                        );
                                        ui.add_space(4.0);
                                        ui.checkbox(
                                            &mut self.opt_register_player_protocol,
                                            tr_str(
                                                lang,
                                                "Connect to Roblox Player (Recommended - boosts FPS & applies your settings when you click Play on the website)",
                                            ),
                                        );
                                        ui.add_space(2.0);
                                        ui.checkbox(
                                            &mut self.opt_register_studio_protocol,
                                            tr_str(
                                                lang,
                                                "Connect to Roblox Studio (Optional - applies Studio optimizations & automatic updates)",
                                            ),
                                        );
                                    });

                                ui.add_space(6.0);

                                // Desktop & Taskbar Shortcut Selection (Either, Both, or Neither)
                                egui::Frame::none()
                                    .fill(egui::Color32::from_rgb(15, 20, 30))
                                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(40, 54, 78)))
                                    .rounding(egui::Rounding::same(6.0))
                                    .inner_margin(egui::Margin::symmetric(10.0, 7.0))
                                    .show(ui, |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                egui::RichText::new(tr_str(
                                                    lang,
                                                    "Shortcut Placement (Choose Desktop, Taskbar, or Both):",
                                                ))
                                                .size(11.5)
                                                .strong()
                                                .color(egui::Color32::from_rgb(115, 215, 255)),
                                            );
                                            if ui.small_button(tr_str(lang, "Both")).clicked() {
                                                self.opt_desktop_shortcut = true;
                                                self.opt_taskbar_shortcut = true;
                                            }
                                            if ui.small_button(tr_str(lang, "Desktop Only")).clicked() {
                                                self.opt_desktop_shortcut = true;
                                                self.opt_taskbar_shortcut = false;
                                            }
                                            if ui.small_button(tr_str(lang, "Taskbar Only")).clicked() {
                                                self.opt_desktop_shortcut = false;
                                                self.opt_taskbar_shortcut = true;
                                            }
                                            if ui.small_button(tr_str(lang, "None")).clicked() {
                                                self.opt_desktop_shortcut = false;
                                                self.opt_taskbar_shortcut = false;
                                            }
                                        });
                                        ui.add_space(4.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.checkbox(
                                                &mut self.opt_desktop_shortcut,
                                                tr_str(lang, "Send Shortcut to Desktop"),
                                            );
                                            if self.desktop_already_exists {
                                                ui.colored_label(
                                                    egui::Color32::from_rgb(255, 200, 85),
                                                    egui::RichText::new(tr_str(lang, "(Already on Desktop)")).size(11.0),
                                                );
                                            }
                                            ui.add_space(16.0);
                                            ui.checkbox(
                                                &mut self.opt_taskbar_shortcut,
                                                tr_str(lang, "Pin Shortcut to Windows Taskbar"),
                                            );
                                            if self.taskbar_already_exists {
                                                ui.colored_label(
                                                    egui::Color32::from_rgb(255, 200, 85),
                                                    egui::RichText::new(tr_str(lang, "(Already on Taskbar)")).size(11.0),
                                                );
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new(tr_str(
                                                lang,
                                                "Missed this option? You can also send OxideStrap to your Desktop or Taskbar anytime inside the OxideStrap menu.",
                                            ))
                                            .size(10.5)
                                            .color(egui::Color32::from_rgb(145, 160, 185)),
                                        );
                                    });

                                ui.add_space(8.0);

                                ui.horizontal_wrapped(|ui| {
                                    let sel_tag = match self.selected_binary {
                                        RecommendedBinary::X64 => "x64 - 64-Bit Native",
                                        RecommendedBinary::X32 => "x32 - 32-Bit Native",
                                    };
                                    let primary_btn = egui::Button::new(
                                        egui::RichText::new(format!(
                                            "[>] {} ({})",
                                            tr_str(lang, "Install & Launch OxideStrap"),
                                            sel_tag
                                        ))
                                        .size(13.0)
                                        .strong()
                                        .color(egui::Color32::BLACK),
                                    )
                                    .fill(egui::Color32::from_rgb(75, 235, 145))
                                    .min_size(egui::vec2(290.0, 34.0));

                                    if ui
                                        .add(primary_btn)
                                        .on_hover_text(tr_str(
                                            lang,
                                            "Install the selected OxideStrap executable to %LocalAppData%\\OxideStrap, connect your selected Roblox protocols, create selected shortcuts, and open OxideStrap",
                                        ))
                                        .clicked()
                                    {
                                        self.request_install(true);
                                    }

                                    let install_only_btn = egui::Button::new(
                                        egui::RichText::new(format!(
                                            "{} ({})",
                                            tr_str(lang, "Install Only"),
                                            sel_tag
                                        ))
                                        .size(12.0)
                                        .strong()
                                        .color(egui::Color32::from_rgb(225, 235, 250)),
                                    )
                                    .fill(egui::Color32::from_rgb(35, 50, 76))
                                    .stroke(egui::Stroke::new(
                                        1.0_f32,
                                        egui::Color32::from_rgb(75, 130, 210),
                                    ))
                                    .min_size(egui::vec2(170.0, 34.0));

                                    if ui
                                        .add(install_only_btn)
                                        .on_hover_text(tr_str(
                                            lang,
                                            "Install the selected executable and connect your selected protocols without launching the main window yet",
                                        ))
                                        .clicked()
                                    {
                                        self.request_install(false);
                                    }

                                    if ui
                                        .add_sized(
                                            [145.0, 34.0],
                                            egui::Button::new(tr_str(lang, "Open Install Folder")),
                                        )
                                        .on_hover_text(tr_str(
                                            lang,
                                            "Open %LocalAppData%\\OxideStrap in Windows File Explorer",
                                        ))
                                        .clicked()
                                    {
                                        let dir = Paths::oxidestrap_dir();
                                        let _ = std::fs::create_dir_all(&dir);
                                        let _ = open::that(dir);
                                    }
                                });

                                if let Some((ref msg, is_err)) = self.status_message {
                                    ui.add_space(8.0);
                                    let (bg, border, fg) = if is_err {
                                        (
                                            egui::Color32::from_rgb(48, 20, 24),
                                            egui::Color32::from_rgb(235, 80, 80),
                                            egui::Color32::from_rgb(255, 165, 165),
                                        )
                                    } else {
                                        (
                                            egui::Color32::from_rgb(16, 42, 30),
                                            egui::Color32::from_rgb(70, 225, 135),
                                            egui::Color32::from_rgb(140, 255, 185),
                                        )
                                    };
                                    egui::Frame::none()
                                        .fill(bg)
                                        .stroke(egui::Stroke::new(1.0_f32, border))
                                        .rounding(egui::Rounding::same(5.0))
                                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                                        .show(ui, |ui| {
                                            ui.colored_label(
                                                fg,
                                                egui::RichText::new(msg).size(11.5).strong(),
                                            );
                                        });
                                }
                            });
                    });
            });

        // Confirmation dialog if selected shortcut(s) already exist on Desktop / Taskbar
        if let Some(launch_after) = self.pending_shortcut_confirm_launch {
            let mut action: Option<bool> = None;
            let mut cancel = false;
            let where_str = match (
                self.opt_desktop_shortcut && self.desktop_already_exists,
                self.opt_taskbar_shortcut && self.taskbar_already_exists,
            ) {
                (true, true) => "Desktop and Taskbar",
                (true, false) => "Desktop",
                (false, true) => "Taskbar",
                (false, false) => "Desktop/Taskbar",
            };

            egui::Window::new("Shortcut Already Exists")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(440.0);
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 200, 80),
                        egui::RichText::new(format!(
                            "OxideStrap is already on your {}!",
                            where_str
                        ))
                        .size(13.5)
                        .strong(),
                    );
                    ui.add_space(6.0);
                    ui.label(format!(
                        "An OxideStrap shortcut is already present on your {}. Would you like to replace/refresh it, or keep your existing shortcut as is?",
                        where_str
                    ));
                    ui.add_space(12.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(
                                egui::RichText::new("Yes, Replace Shortcut & Install")
                                    .strong()
                                    .color(egui::Color32::from_rgb(80, 240, 150)),
                            )
                            .clicked()
                        {
                            action = Some(true);
                        }
                        if ui.button("Keep Existing Shortcut & Install").clicked() {
                            action = Some(false);
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });

            if let Some(overwrite) = action {
                self.pending_shortcut_confirm_launch = None;
                self.perform_install(launch_after, overwrite);
            } else if cancel {
                self.pending_shortcut_confirm_launch = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_installer_window_title_has_no_early_testing() {
        let title = installer_window_title();
        assert_eq!(title, format!("OxideStrap Installer (v{})", env!("CARGO_PKG_VERSION")));
        assert!(!title.to_ascii_lowercase().contains("early testing"));
    }

    #[test]
    fn test_format_installer_error_prompts_close_when_binary_locked() {
        let locked_msg = format_installer_error_message(
            "The process cannot access the file because it is being used by another process (os error 32)",
        );
        assert!(locked_msg.contains("close any running OxideStrap"));
        assert!(locked_msg.contains("os error 32"));

        let generic_msg = format_installer_error_message("Disk full");
        assert_eq!(generic_msg, "Installation failed: Disk full");
    }
}
