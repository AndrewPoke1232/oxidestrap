use std::time::{Duration, Instant};

use eframe::egui;

use crate::config::{CursorHotspotMode, CursorTheme};
use crate::launcher::cleaner::RobloxCleaner;
use crate::mods::asset_manager::AssetModManager;
use crate::mods::cursor_decoder;
use crate::ui::app::MainWindow;

pub(in crate::ui) struct CursorPreviewFrameTex {
    pub width: u32,
    pub height: u32,
    pub delay_ms: u32,
    pub native_hotspot: Option<(u16, u16)>,
    pub auto_hotspot_px: (u32, u32),
    pub tex: egui::TextureHandle,
}

pub(in crate::ui) struct CursorPreviewData {
    pub format_label: String,
    pub source_label: String,
    pub is_animated: bool,
    pub frames: Vec<CursorPreviewFrameTex>,
    pub anim_playing: bool,
    pub anim_idx: usize,
    pub anim_last_step: Instant,
    pub test_clicks: u32,
    pub last_test_click: Option<Instant>,
}

impl MainWindow {
    pub(in crate::ui) fn render_mods_extra_panels(&mut self, ui: &mut egui::Ui) {
        // --- Mouse Cursor Customization ---
        ui.add_space(14.0);
        let prev_cursor_theme = self.config.cursor_theme.clone();
        let prev_cursor_path = self.config.custom_cursor_path.clone();
        let prev_cursor_overlay = self.config.monitor_hz_cursor_overlay;
        let prev_hotspot_mode = self.config.custom_cursor_hotspot_mode;
        let prev_hotspot_x = self.config.custom_cursor_hotspot_x;
        let prev_hotspot_y = self.config.custom_cursor_hotspot_y;
        let prev_size_px = self.config.custom_cursor_size_px;
        let prev_frame_idx = self.config.custom_cursor_frame_index;

        ui.group(|ui| {
            ui.label(
                egui::RichText::new("In-Game Mouse Cursor Theme")
                    .strong()
                    .size(13.5),
            );
            ui.add_space(4.0);
            ui.label("Customize Roblox's keyboard/mouse cursors cleanly with automatic vanilla backup & restore.");
            ui.add_space(6.0);

            ui.horizontal_wrapped(|ui| {
                ui.radio_value(
                    &mut self.config.cursor_theme,
                    CursorTheme::Default,
                    "Default (Vanilla Roblox)",
                );
                ui.radio_value(
                    &mut self.config.cursor_theme,
                    CursorTheme::Classic2006,
                    "Classic 2006 Arrow",
                );
                ui.radio_value(
                    &mut self.config.cursor_theme,
                    CursorTheme::Crosshair,
                    "Precision Cyan Crosshair",
                );
                ui.radio_value(
                    &mut self.config.cursor_theme,
                    CursorTheme::Custom,
                    "Custom Cursor (.cur, .ani, .gif, .png, .ico)",
                );
            });

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("Browse Cursor File (.cur, .ani, .gif, .png, .ico)...")
                    .clicked()
                {
                    if let Some(p) = super::pick_cursor_file() {
                        self.config.custom_cursor_path = Some(p.to_string_lossy().to_string());
                        self.config.cursor_theme = CursorTheme::Custom;
                        self.config.custom_cursor_hotspot_mode = CursorHotspotMode::Auto;
                        self.config.custom_cursor_frame_index = 0;
                    }
                }
                if self.config.cursor_theme != CursorTheme::Default
                    && ui.button("Reset to Vanilla Cursor").clicked()
                {
                    self.config.cursor_theme = CursorTheme::Default;
                    self.config.custom_cursor_path = None;
                    self.config.custom_cursor_hotspot_mode = CursorHotspotMode::Auto;
                    self.config.custom_cursor_hotspot_x = 0.0;
                    self.config.custom_cursor_hotspot_y = 0.0;
                    self.config.custom_cursor_size_px = 0;
                    self.config.custom_cursor_frame_index = 0;
                }
            });

            if self.config.cursor_theme == CursorTheme::Custom {
                if let Some(ref p) = self.config.custom_cursor_path {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("Selected Cursor File:").strong().size(11.0));
                        ui.monospace(egui::RichText::new(p).size(10.5));
                    });
                } else {
                    ui.colored_label(
                        egui::Color32::YELLOW,
                        "[!] Click 'Browse Cursor File...' above to pick a .cur, .ani, .gif, .png, .ico, .webp, or .jpg cursor.",
                    );
                }
            }

            // Live Visual Cursor Preview, Interactive Click-Point (Hotspot) Adjuster & Click-Test Pads
            ui.add_space(8.0);
            Self::render_cursor_live_preview(self, ui);

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(4.0);
            ui.checkbox(
                &mut self.config.monitor_hz_cursor_overlay,
                "Roblox Studio Monitor-Hz Cursor Overlay (Experimental - Smooth Studio Viewport Cursor)",
            )
            .on_hover_text(
                "Roblox Studio only (regular Roblox Player already paces its cursor natively). Draws the cursor (including live animated .ani and .gif cursors with your exact hotspot) inside a click-through DWM VBlank-synced overlay at your monitor's full refresh rate (60-360+ Hz) whenever Studio hides the OS cursor inside Play-Solo / Run 3D viewports, even if viewport FPS drops to 20-30 FPS. Stays visible and pinned smoothly during Right-Click camera orbit (LockCurrentPosition), follows free right-click drags, and stays hidden over Studio UI panels (Ribbon, Explorer, Properties, Script Editor, Edit mode), Shift-Lock, and First-Person. Note: pure external Win32 mode cannot detect custom script MouseIcon overrides (if a script changes Mouse.Icon to a custom rbxassetid:// image, toggle this off or use SystemCursors). Takes full effect on next Roblox Studio launch.",
            );
            ui.label(
                egui::RichText::new(
                    "Experimental (Roblox Studio only, external Win32): decouples Studio Play-Solo viewport cursor motion from low viewport FPS synced to monitor Hz (zero hooks, zero Studio plugins) and plays animated .ani/.gif custom cursors live.",
                )
                .size(10.5)
                .weak(),
            );
        });

        let cursor_changed = self.config.cursor_theme != prev_cursor_theme
            || self.config.custom_cursor_path != prev_cursor_path
            || self.config.monitor_hz_cursor_overlay != prev_cursor_overlay
            || self.config.custom_cursor_hotspot_mode != prev_hotspot_mode
            || (self.config.custom_cursor_hotspot_x - prev_hotspot_x).abs() > 1e-5
            || (self.config.custom_cursor_hotspot_y - prev_hotspot_y).abs() > 1e-5
            || self.config.custom_cursor_size_px != prev_size_px
            || self.config.custom_cursor_frame_index != prev_frame_idx;

        if cursor_changed {
            self.qol.cursor_config_dirty = true;
        }

        // Flush config & re-bake Roblox ArrowCursor.png once pointer drag finishes (avoids disk spam while dragging)
        let pointer_down = ui.ctx().input(|i| i.pointer.any_down());
        if self.qol.cursor_config_dirty && !pointer_down {
            self.qol.cursor_config_dirty = false;
            let _ = self.config.save();
            self.last_saved_config = self.config.clone();
            let studio_res = AssetModManager::sync_studio_cursor_overlay_to_installed(&self.config);
            let player_res = AssetModManager::apply_cursor_theme_to_installed(&self.config);
            match (player_res, studio_res) {
                (Ok(_), Ok(_)) => {
                    self.status_msg = Some((
                        if self.config.monitor_hz_cursor_overlay != prev_cursor_overlay {
                            if self.config.monitor_hz_cursor_overlay {
                                "Enabled Roblox Studio Monitor-Hz Cursor Overlay (applies on next Studio launch)!".to_string()
                            } else {
                                "Disabled Roblox Studio Monitor-Hz Cursor Overlay and restored vanilla Studio cursors!".to_string()
                            }
                        } else {
                            "Cursor theme & click-point hotspot synced to Roblox client!".to_string()
                        },
                        false,
                        Instant::now(),
                    ));
                }
                (Err(e), _) | (_, Err(e)) => {
                    self.status_msg = Some((
                        format!("Cursor setting saved (applies on next launch: {})", e),
                        false,
                        Instant::now(),
                    ));
                }
            }
        }

        // --- Modular Mod Packs Manager & Conflict Checker ---
        ui.add_space(14.0);
        if self.mod_packs_cache.2.elapsed() >= Duration::from_secs(2) {
            let (packs, conflicts) = AssetModManager::scan_mod_packs(&self.config);
            self.mod_packs_cache = (packs, conflicts, Instant::now());
        }

        let is_hovering_files = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let dropped_files = ui.ctx().input(|i| i.raw.dropped_files.clone());
        if !dropped_files.is_empty() {
            self.handle_mods_dropped_files(&dropped_files);
        }

        let group_stroke = if is_hovering_files {
            egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(0, 210, 255))
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke
        };

        egui::Frame::group(ui.style())
            .stroke(group_stroke)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("Toggleable Mod Packs & Conflict Checker")
                            .strong()
                            .size(13.5),
                    );
                    if ui.small_button("Import .zip Pack...").clicked() {
                        if let Some(zip_path) = super::pick_mod_pack_zip_file() {
                            match AssetModManager::import_mod_pack_from_zip(&zip_path) {
                                Ok(pack) => {
                                    self.refresh_mod_packs_after_mutation(Some(format!(
                                        "Imported mod pack '{}' ({} file(s)).",
                                        pack.name, pack.file_count
                                    )));
                                }
                                Err(e) => {
                                    self.status_msg = Some((e, true, Instant::now()));
                                }
                            }
                        }
                    }
                    if ui.small_button("Rescan Packs").clicked() {
                        let (packs, conflicts) = AssetModManager::scan_mod_packs(&self.config);
                        self.mod_packs_cache = (packs, conflicts, Instant::now());
                    }
                    if ui.small_button("Open Mod Packs Folder").clicked() {
                        let dir = crate::config::Paths::mod_packs_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = open::that(dir);
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Organize custom skyboxes, textures, sounds, and UI files as independent folders under mods/packs/<PackName>/, reorder priority (#1 wins conflicts), or drag & drop .zip packs, folders, or asset files here.",
                    )
                    .size(11.0)
                    .weak(),
                );

                if is_hovering_files {
                    ui.add_space(4.0);
                    ui.colored_label(
                        egui::Color32::from_rgb(0, 215, 255),
                        "[DROP HERE] Release .zip mod pack, folder, or asset files to install into mods/packs/",
                    );
                }

                ui.add_space(6.0);

                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_mod_pack_name_input)
                            .hint_text("New pack folder name (e.g. DarkSkyPack)...")
                            .desired_width(220.0),
                    );
                    if ui.small_button("Create Mod Pack").clicked() {
                        let raw_name = self.new_mod_pack_name_input.clone();
                        match AssetModManager::create_mod_pack(&raw_name) {
                            Ok(path) => {
                                self.new_mod_pack_name_input.clear();
                                self.refresh_mod_packs_after_mutation(Some(format!(
                                    "Created mod pack folder at {}",
                                    path.display()
                                )));
                                let _ = open::that(&path);
                            }
                            Err(e) => {
                                self.status_msg = Some((e, true, Instant::now()));
                            }
                        }
                    }
                });

                let conflicts_snapshot = self.mod_packs_cache.1.clone();
                if !conflicts_snapshot.is_empty() {
                    ui.add_space(6.0);
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 190, 75),
                        format!(
                            "[!] Asset Conflict Detected ({} overlapping file(s)) - highest priority (#1) wins:",
                            conflicts_snapshot.len(),
                        ),
                    );
                    for c in conflicts_snapshot.iter().take(6) {
                        let winner = c.winner().unwrap_or("Unknown");
                        let overridden: Vec<&str> =
                            c.packs.iter().skip(1).map(String::as_str).collect();
                        ui.label(
                            egui::RichText::new(format!(
                                "  {} -> Conflict Winner: {} (overrides {})",
                                c.rel_path,
                                winner,
                                overridden.join(", ")
                            ))
                            .size(11.0)
                            .color(egui::Color32::from_rgb(255, 210, 115)),
                        );
                    }
                    if conflicts_snapshot.len() > 6 {
                        ui.weak(format!(
                            "  ... and {} more overlapping asset path(s).",
                            conflicts_snapshot.len() - 6
                        ));
                    }
                }

                ui.add_space(6.0);
                let packs_snapshot = self.mod_packs_cache.0.clone();
                if packs_snapshot.is_empty() {
                    ui.weak("No mod packs created yet in mods/packs/. Import a .zip pack, drop files here, or create one above.");
                } else {
                    let mut pack_toggled = false;
                    let mut pending_move: Option<(String, isize)> = None;
                    let total_packs = packs_snapshot.len();

                    for (idx, pack) in packs_snapshot.into_iter().enumerate() {
                        let mut is_enabled = pack.enabled;
                        let win_count = conflicts_snapshot
                            .iter()
                            .filter(|c| c.winner().map_or(false, |w| w.eq_ignore_ascii_case(&pack.name)))
                            .count();
                        let overridden_count = conflicts_snapshot
                            .iter()
                            .filter(|c| {
                                c.packs
                                    .iter()
                                    .skip(1)
                                    .any(|p| p.eq_ignore_ascii_case(&pack.name))
                            })
                            .count();

                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(format!("#{}", idx + 1))
                                    .strong()
                                    .color(if idx == 0 {
                                        egui::Color32::from_rgb(0, 215, 255)
                                    } else {
                                        egui::Color32::from_rgb(175, 185, 205)
                                    }),
                            );
                            if ui
                                .checkbox(&mut is_enabled, egui::RichText::new(&pack.name).strong())
                                .changed()
                            {
                                if is_enabled {
                                    self.config
                                        .disabled_mod_packs
                                        .retain(|n| !n.eq_ignore_ascii_case(&pack.name));
                                } else if !self
                                    .config
                                    .disabled_mod_packs
                                    .iter()
                                    .any(|n| n.eq_ignore_ascii_case(&pack.name))
                                {
                                    self.config.disabled_mod_packs.push(pack.name.clone());
                                }
                                pack_toggled = true;
                            }
                            ui.weak(format!(
                                "({} file(s), {})",
                                pack.file_count,
                                RobloxCleaner::format_bytes(pack.total_bytes)
                            ));
                            if win_count > 0 {
                                ui.colored_label(
                                    egui::Color32::from_rgb(80, 230, 140),
                                    format!("[Winner: {}]", win_count),
                                );
                            }
                            if overridden_count > 0 {
                                ui.colored_label(
                                    egui::Color32::from_rgb(255, 190, 75),
                                    format!("[Overridden: {}]", overridden_count),
                                );
                            }
                            if ui
                                .add_enabled(idx > 0, egui::Button::new("Move Up").small())
                                .clicked()
                            {
                                pending_move = Some((pack.name.clone(), -1));
                            }
                            if ui
                                .add_enabled(
                                    idx + 1 < total_packs,
                                    egui::Button::new("Move Down").small(),
                                )
                                .clicked()
                            {
                                pending_move = Some((pack.name.clone(), 1));
                            }
                        });
                    }

                    if let Some((pack_name, delta)) = pending_move {
                        if AssetModManager::move_mod_pack(&mut self.config, &pack_name, delta) {
                            let dir_label = if delta < 0 { "up" } else { "down" };
                            self.refresh_mod_packs_after_mutation(Some(format!(
                                "Moved mod pack '{}' {} in priority order.",
                                pack_name, dir_label
                            )));
                        }
                    } else if pack_toggled {
                        self.refresh_mod_packs_after_mutation(None);
                    }
                }

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .checkbox(
                            &mut self.config.apply_mods_to_studio,
                            "Also apply enabled mods to Roblox Studio on launch",
                        )
                        .changed()
                        && self.config.autosave_enabled
                    {
                        let _ = self.config.save();
                        self.last_saved_config = self.config.clone();
                    }

                    ui.separator();

                    if ui
                        .button("Reset All Mods to Vanilla")
                        .on_hover_text(
                            "Restores default Roblox font, default death sound, vanilla cursor, and disables toggleable mod packs",
                        )
                        .clicked()
                    {
                        self.audio_preview.stop();
                        self.config.font_theme = crate::config::FontTheme::Default;
                        self.config.custom_font_path = None;
                        self.config.sound_theme = crate::config::SoundTheme::Default;
                        self.config.custom_sound_path = None;
                        self.config.cursor_theme = CursorTheme::Default;
                        self.config.custom_cursor_path = None;
                        self.config.custom_cursor_hotspot_mode = CursorHotspotMode::Auto;
                        self.config.custom_cursor_hotspot_x = 0.0;
                        self.config.custom_cursor_hotspot_y = 0.0;
                        self.config.custom_cursor_size_px = 0;
                        self.config.custom_cursor_frame_index = 0;
                        self.config.monitor_hz_cursor_overlay = false;
                        for pack in &self.mod_packs_cache.0 {
                            if !self
                                .config
                                .disabled_mod_packs
                                .iter()
                                .any(|n| n.eq_ignore_ascii_case(&pack.name))
                            {
                                self.config.disabled_mod_packs.push(pack.name.clone());
                            }
                        }
                        let _ = self.config.save();
                        self.last_saved_config = self.config.clone();
                        crate::ui::style::StyleManager::apply_preview_font(ui.ctx(), &self.config);
                        let _ = AssetModManager::apply_font_theme_to_installed(&self.config);
                        let _ = AssetModManager::apply_sound_theme_to_installed(&self.config);
                        let _ = AssetModManager::apply_cursor_theme_to_installed(&self.config);
                        let _ = AssetModManager::sync_studio_cursor_overlay_to_installed(&self.config);
                        let (packs, conflicts) = AssetModManager::scan_mod_packs(&self.config);
                        self.mod_packs_cache = (packs, conflicts, Instant::now());
                        self.status_msg = Some((
                            "Restored vanilla Roblox font, sound, cursor, and disabled active mod packs.".to_string(),
                            false,
                            Instant::now(),
                        ));
                    }
                });
            });
    }

    fn refresh_mod_packs_after_mutation(&mut self, status: Option<String>) {
        AssetModManager::sync_mod_pack_order(&mut self.config);
        let (packs, conflicts) = AssetModManager::scan_mod_packs(&self.config);
        self.mod_packs_cache = (packs, conflicts, Instant::now());
        if self.config.autosave_enabled {
            let _ = self.config.save();
            self.last_saved_config = self.config.clone();
        }
        if let Some(msg) = status {
            self.status_msg = Some((msg, false, Instant::now()));
        }
    }

    fn handle_mods_dropped_files(&mut self, dropped_files: &[egui::DroppedFile]) {
        let mut zip_paths = Vec::new();
        let mut dir_paths = Vec::new();
        let mut loose_files = Vec::new();

        for dropped in dropped_files {
            let Some(ref path) = dropped.path else {
                continue;
            };
            if path.is_dir() {
                dir_paths.push(path.clone());
            } else if path.is_file() {
                let is_zip = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map_or(false, |ext| ext.eq_ignore_ascii_case("zip"));
                if is_zip {
                    zip_paths.push(path.clone());
                } else {
                    loose_files.push(path.clone());
                }
            }
        }

        let mut imported_names = Vec::new();
        let mut errors = Vec::new();

        for zip_path in zip_paths {
            match AssetModManager::import_mod_pack_from_zip(&zip_path) {
                Ok(pack) => imported_names.push(pack.name),
                Err(e) => errors.push(e),
            }
        }
        for dir_path in dir_paths {
            match AssetModManager::import_mod_pack_from_dir(&dir_path) {
                Ok(pack) => imported_names.push(pack.name),
                Err(e) => errors.push(e),
            }
        }
        if !loose_files.is_empty() {
            match AssetModManager::import_mod_files_as_pack(&loose_files) {
                Ok(pack) => imported_names.push(pack.name),
                Err(e) => errors.push(e),
            }
        }

        if !imported_names.is_empty() {
            let msg = if errors.is_empty() {
                format!("Installed mod pack(s): {}", imported_names.join(", "))
            } else {
                format!(
                    "Installed: {} (Errors: {})",
                    imported_names.join(", "),
                    errors.join("; ")
                )
            };
            self.refresh_mod_packs_after_mutation(Some(msg));
        } else if !errors.is_empty() {
            self.status_msg = Some((errors.join("; "), true, Instant::now()));
        }
    }

    fn cursor_preview_cache_key(&self) -> String {
        let custom_meta = self
            .config
            .custom_cursor_path
            .as_deref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| {
                let secs = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                format!("{}:{}", m.len(), secs)
            })
            .unwrap_or_default();
        format!(
            "{:?}|{}|{}",
            self.config.cursor_theme,
            self.config.custom_cursor_path.as_deref().unwrap_or(""),
            custom_meta
        )
    }

    fn render_cursor_live_preview(window: &mut MainWindow, ui: &mut egui::Ui) {
        let key = window.cursor_preview_cache_key();
        let needs_reload = window
            .cursor_preview_cache
            .as_ref()
            .map_or(true, |(cached_key, _)| cached_key != &key);

        if needs_reload {
            let loaded = match AssetModManager::load_cursor_asset_for_preview(&window.config) {
                Ok((asset, source_label)) => {
                    let mut frame_textures = Vec::with_capacity(asset.frames.len());
                    for (idx, frame) in asset.frames.iter().enumerate() {
                        let auto_hotspot_px = if window.config.cursor_theme == CursorTheme::Custom {
                            cursor_decoder::detect_auto_hotspot_px(frame)
                        } else {
                            (frame.width / 2, frame.height / 2)
                        };
                        let color_img = egui::ColorImage::from_rgba_unmultiplied(
                            [frame.width as usize, frame.height as usize],
                            &frame.rgba,
                        );
                        let tex = ui.ctx().load_texture(
                            format!("cursor_preview_{}_{}", key, idx),
                            color_img,
                            egui::TextureOptions::NEAREST,
                        );
                        frame_textures.push(CursorPreviewFrameTex {
                            width: frame.width,
                            height: frame.height,
                            delay_ms: frame.delay_ms,
                            native_hotspot: frame.native_hotspot,
                            auto_hotspot_px,
                            tex,
                        });
                    }
                    Ok(CursorPreviewData {
                        format_label: asset.format_label.to_string(),
                        source_label,
                        is_animated: asset.is_animated,
                        frames: frame_textures,
                        anim_playing: true,
                        anim_idx: 0,
                        anim_last_step: Instant::now(),
                        test_clicks: 0,
                        last_test_click: None,
                    })
                }
                Err(err) => Err(err),
            };
            window.cursor_preview_cache = Some((key, loaded));
        }

        let uv_full = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        let ppp = ui.ctx().pixels_per_point().max(1.0);
        let is_custom = window.config.cursor_theme == CursorTheme::Custom;

        egui::Frame::none()
            .fill(egui::Color32::from_rgb(16, 20, 30))
            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(45, 58, 82)))
            .rounding(6.0)
            .inner_margin(egui::Margin::same(8.0))
            .show(ui, |ui| {
                match window.cursor_preview_cache.as_mut().map(|(_, r)| r) {
                    Some(Ok(data)) if !data.frames.is_empty() => {
                        // Advance animated preview clock cleanly when .ani or .gif is playing
                        if data.is_animated && data.anim_playing {
                            let cur_delay = data.frames[data.anim_idx % data.frames.len()]
                                .delay_ms
                                .clamp(20, 5000);
                            let elapsed_ms = data.anim_last_step.elapsed().as_millis() as u64;
                            if elapsed_ms >= cur_delay as u64 {
                                data.anim_idx = (data.anim_idx + 1) % data.frames.len();
                                data.anim_last_step = Instant::now();
                            }
                            ui.ctx().request_repaint_after(Duration::from_millis(
                                (cur_delay as u64).min(60),
                            ));
                        } else if !data.is_animated {
                            data.anim_idx = 0;
                        } else {
                            data.anim_idx = window
                                .config
                                .custom_cursor_frame_index
                                .min(data.frames.len() - 1);
                        }

                        if window.config.custom_cursor_frame_index >= data.frames.len() {
                            window.config.custom_cursor_frame_index = 0;
                        }

                        let display_idx = data.anim_idx.min(data.frames.len() - 1);
                        let fw = data.frames[display_idx].width.max(1);
                        let fh = data.frames[display_idx].height.max(1);
                        let native_hs = data.frames[display_idx].native_hotspot;
                        let auto_hs = data.frames[display_idx].auto_hotspot_px;
                        let tex_id = data.frames[display_idx].tex.id();

                        // Resolve effective click-point hotspot in source frame pixels
                        let (src_hx, src_hy) = if !is_custom {
                            (fw / 2, fh / 2)
                        } else {
                            match window.config.custom_cursor_hotspot_mode {
                                CursorHotspotMode::Auto => auto_hs,
                                CursorHotspotMode::TopLeft => (0, 0),
                                CursorHotspotMode::Center => (fw / 2, fh / 2),
                                CursorHotspotMode::Custom => {
                                    let nx = window.config.custom_cursor_hotspot_x.clamp(0.0, 1.0);
                                    let ny = window.config.custom_cursor_hotspot_y.clamp(0.0, 1.0);
                                    (
                                        (nx * fw.saturating_sub(1) as f32).round() as u32,
                                        (ny * fh.saturating_sub(1) as f32).round() as u32,
                                    )
                                }
                            }
                        };

                        // Compute effective scaled dimensions & baked Roblox canvas preview info
                        let max_dim = fw.max(fh);
                        let desired_max = if is_custom && window.config.custom_cursor_size_px > 0 {
                            window.config.custom_cursor_size_px.clamp(16, 96)
                        } else if is_custom && max_dim > 80 {
                            48
                        } else {
                            max_dim
                        };
                        let scale_f = (desired_max as f32) / (max_dim as f32);
                        let scaled_w = ((fw as f32) * scale_f).round().max(1.0);
                        let scaled_h = ((fh as f32) * scale_f).round().max(1.0);
                        let scaled_hx = ((src_hx as f32) * scale_f).round().min(scaled_w - 1.0);
                        let scaled_hy = ((src_hy as f32) * scale_f).round().min(scaled_h - 1.0);

                        let baked_half = (scaled_hx as u32)
                            .max((scaled_w as u32).saturating_sub(scaled_hx as u32))
                            .max(scaled_hy as u32)
                            .max((scaled_h as u32).saturating_sub(scaled_hy as u32))
                            .clamp(16, 96);
                        let baked_canvas = baked_half * 2;

                        let draw_size = egui::vec2(
                            (scaled_w / ppp).min(96.0),
                            (scaled_h / ppp).min(96.0),
                        );
                        let hotspot_norm = [
                            (scaled_hx / scaled_w).clamp(0.0, 1.0),
                            (scaled_hy / scaled_h).clamp(0.0, 1.0),
                        ];

                        let hit_flash = data
                            .last_test_click
                            .map_or(false, |t| t.elapsed() < Duration::from_millis(450));
                        if hit_flash {
                            ui.ctx().request_repaint_after(Duration::from_millis(60));
                        }

                        // Row 1: Dark & Light Hover + Live Click-Accuracy Test Pads
                        ui.horizontal_wrapped(|ui| {
                            let swatches = [
                                (
                                    "Dark (Hover & Click Target)",
                                    egui::Color32::from_rgb(20, 24, 34),
                                    egui::Color32::from_rgb(56, 70, 96),
                                ),
                                (
                                    "Light (Hover & Click Target)",
                                    egui::Color32::from_rgb(220, 226, 236),
                                    egui::Color32::from_rgb(140, 152, 174),
                                ),
                            ];
                            let pad_size = egui::vec2(
                                (draw_size.x + 88.0).max(152.0),
                                (draw_size.y + 46.0).max(112.0),
                            );
                            for (swatch_label, fill, border) in swatches {
                                let (rect, resp) = ui.allocate_exact_size(
                                    pad_size,
                                    egui::Sense::click(),
                                );
                                let painter = ui.painter().with_clip_rect(rect);
                                painter.rect_filled(rect, egui::Rounding::same(5.0), fill);
                                painter.rect_stroke(
                                    rect,
                                    egui::Rounding::same(5.0),
                                    egui::Stroke::new(1.0_f32, border),
                                );

                                let label_color = if fill.r() > 128 {
                                    egui::Color32::from_rgb(52, 60, 76)
                                } else {
                                    egui::Color32::from_rgb(145, 160, 185)
                                };
                                painter.text(
                                    egui::pos2(rect.left() + 6.0, rect.top() + 4.0),
                                    egui::Align2::LEFT_TOP,
                                    swatch_label,
                                    egui::FontId::proportional(9.5),
                                    label_color,
                                );

                                // Mini live Click-Test target button centered inside the pad
                                let btn_rect = egui::Rect::from_center_size(
                                    rect.center() + egui::vec2(0.0, 6.0),
                                    egui::vec2(72.0, 22.0),
                                );
                                let hover_on_btn = resp
                                    .hover_pos()
                                    .map_or(false, |p| btn_rect.contains(p));
                                if resp.clicked() && hover_on_btn {
                                    data.test_clicks = data.test_clicks.saturating_add(1);
                                    data.last_test_click = Some(Instant::now());
                                }
                                let btn_fill = if hit_flash {
                                    egui::Color32::from_rgb(40, 195, 110)
                                } else if hover_on_btn {
                                    egui::Color32::from_rgb(0, 155, 225)
                                } else if fill.r() > 128 {
                                    egui::Color32::from_rgb(185, 195, 212)
                                } else {
                                    egui::Color32::from_rgb(38, 48, 68)
                                };
                                painter.rect_filled(btn_rect, egui::Rounding::same(4.0), btn_fill);
                                painter.rect_stroke(
                                    btn_rect,
                                    egui::Rounding::same(4.0),
                                    egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0, 210, 255)),
                                );
                                let btn_txt = if hit_flash {
                                    format!("Hit! #{}", data.test_clicks)
                                } else {
                                    "Click Me".to_string()
                                };
                                let btn_txt_color = if hit_flash || hover_on_btn || fill.r() <= 128 {
                                    egui::Color32::WHITE
                                } else {
                                    egui::Color32::from_rgb(20, 26, 38)
                                };
                                painter.text(
                                    btn_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    btn_txt,
                                    egui::FontId::proportional(10.5),
                                    btn_txt_color,
                                );

                                let active_hover = resp.hovered();
                                let anchor_pos = if active_hover {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::None);
                                    resp.hover_pos().unwrap_or(rect.center())
                                } else {
                                    rect.left_bottom() + egui::vec2(26.0, -24.0)
                                };

                                // Place sprite so its resolved click tip sits directly under the mouse
                                let min_pos = anchor_pos
                                    - egui::vec2(
                                        draw_size.x * hotspot_norm[0],
                                        draw_size.y * hotspot_norm[1],
                                    );
                                let img_rect = egui::Rect::from_min_size(min_pos, draw_size);
                                painter.image(tex_id, img_rect, uv_full, egui::Color32::WHITE);
                            }

                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Live Cursor Preview [{}]",
                                        data.format_label
                                    ))
                                    .strong()
                                    .size(12.0)
                                    .color(egui::Color32::from_rgb(0, 215, 255)),
                                );
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} ({} x {} px)",
                                        data.source_label, fw, fh
                                    ))
                                    .size(11.0),
                                );
                                if is_custom {
                                    let baked_info = if data.is_animated {
                                        format!(
                                            "Live Animated Overlay: Auto-enabled for Player & Studio ({} frames, Windowed & Fullscreen)",
                                            data.frames.len()
                                        )
                                    } else {
                                        format!(
                                            "Baked Roblox PNG: {} x {} px (click tip centered at {}, {})",
                                            baked_canvas, baked_canvas, baked_half, baked_half
                                        )
                                    };
                                    ui.label(
                                        egui::RichText::new(baked_info)
                                            .size(10.5)
                                            .color(egui::Color32::from_rgb(140, 235, 185)),
                                    );
                                }
                                ui.label(
                                    egui::RichText::new(
                                        "Hover Dark or Light and aim your cursor tip at 'Click Me' to verify alignment live!",
                                    )
                                    .size(10.5)
                                    .weak(),
                                );
                            });
                        });

                        // Row 2: Interactive Click-Point (Hotspot), Size & Frame Adjuster (Custom Cursor only)
                        if is_custom {
                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(
                                    "Click-Point (Hotspot) & Size Adjuster -- Click or drag on the cursor below to set the exact click tip",
                                )
                                .strong()
                                .size(11.5)
                                .color(egui::Color32::from_rgb(120, 220, 255)),
                            );
                            ui.add_space(5.0);

                            let mut pending_custom_px: Option<(u32, u32)> = None;

                            ui.horizontal_wrapped(|ui| {
                                // Zoomed interactive 144x144 checkerboard alignment canvas
                                let editor_box = 144.0_f32;
                                let (ed_rect, ed_resp) = ui.allocate_exact_size(
                                    egui::vec2(editor_box, editor_box),
                                    egui::Sense::click_and_drag(),
                                );
                                let ed_painter = ui.painter().with_clip_rect(ed_rect);

                                // Checkerboard transparency grid
                                let cell = 12.0_f32;
                                let cols = (editor_box / cell).ceil() as usize;
                                for r in 0..cols {
                                    for c in 0..cols {
                                        let col = if (r + c) % 2 == 0 {
                                            egui::Color32::from_rgb(38, 44, 56)
                                        } else {
                                            egui::Color32::from_rgb(54, 62, 78)
                                        };
                                        let cell_rect = egui::Rect::from_min_size(
                                            ed_rect.min
                                                + egui::vec2(c as f32 * cell, r as f32 * cell),
                                            egui::vec2(cell, cell),
                                        );
                                        ed_painter.rect_filled(cell_rect, egui::Rounding::ZERO, col);
                                    }
                                }

                                // Fit cursor frame cleanly inside padded alignment square
                                let inner_max = editor_box - 12.0;
                                let fit_scale = (inner_max / fw as f32).min(inner_max / fh as f32);
                                let sprite_rect = egui::Rect::from_center_size(
                                    ed_rect.center(),
                                    egui::vec2(fw as f32 * fit_scale, fh as f32 * fit_scale),
                                );
                                ed_painter.image(tex_id, sprite_rect, uv_full, egui::Color32::WHITE);
                                ed_painter.rect_stroke(
                                    sprite_rect,
                                    egui::Rounding::ZERO,
                                    egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(90, 110, 140)),
                                );

                                // Click or drag anywhere inside editor box to place the exact click tip
                                if ed_resp.clicked() || ed_resp.dragged() {
                                    if let Some(pos) = ed_resp.interact_pointer_pos() {
                                        let rx = ((pos.x - sprite_rect.left()) / sprite_rect.width())
                                            .clamp(0.0, 1.0);
                                        let ry = ((pos.y - sprite_rect.top()) / sprite_rect.height())
                                            .clamp(0.0, 1.0);
                                        let px = (rx * fw.saturating_sub(1) as f32).round() as u32;
                                        let py = (ry * fh.saturating_sub(1) as f32).round() as u32;
                                        pending_custom_px = Some((px, py));
                                    }
                                }

                                // Draw bright high-contrast click-point crosshair on top of the zoomed sprite
                                let cur_x_frac = if fw > 1 {
                                    src_hx as f32 / (fw - 1) as f32
                                } else {
                                    0.5
                                };
                                let cur_y_frac = if fh > 1 {
                                    src_hy as f32 / (fh - 1) as f32
                                } else {
                                    0.5
                                };
                                let cross_pos = egui::pos2(
                                    sprite_rect.left() + cur_x_frac * sprite_rect.width(),
                                    sprite_rect.top() + cur_y_frac * sprite_rect.height(),
                                );
                                let cross_shadow = egui::Stroke::new(3.0_f32, egui::Color32::BLACK);
                                let cross_fg =
                                    egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(255, 65, 95));
                                let arm = 10.0_f32;
                                ed_painter.line_segment(
                                    [cross_pos - egui::vec2(arm, 0.0), cross_pos + egui::vec2(arm, 0.0)],
                                    cross_shadow,
                                );
                                ed_painter.line_segment(
                                    [cross_pos - egui::vec2(0.0, arm), cross_pos + egui::vec2(0.0, arm)],
                                    cross_shadow,
                                );
                                ed_painter.line_segment(
                                    [cross_pos - egui::vec2(arm, 0.0), cross_pos + egui::vec2(arm, 0.0)],
                                    cross_fg,
                                );
                                ed_painter.line_segment(
                                    [cross_pos - egui::vec2(0.0, arm), cross_pos + egui::vec2(0.0, arm)],
                                    cross_fg,
                                );
                                ed_painter.circle_stroke(
                                    cross_pos,
                                    4.0,
                                    egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(0, 235, 255)),
                                );
                                ed_painter.rect_stroke(
                                    ed_rect,
                                    egui::Rounding::same(4.0),
                                    egui::Stroke::new(1.2_f32, egui::Color32::from_rgb(70, 95, 130)),
                                );

                                ui.vertical(|ui| {
                                    let native_note = if window.config.custom_cursor_hotspot_mode
                                        == CursorHotspotMode::Auto
                                        && native_hs.is_some()
                                    {
                                        " (Native .cur/.ani header)"
                                    } else {
                                        ""
                                    };
                                    ui.monospace(
                                        egui::RichText::new(format!(
                                            "Click Point: ({}, {}) px{}",
                                            src_hx, src_hy, native_note
                                        ))
                                        .size(11.0),
                                    );

                                    // Preset buttons
                                    ui.horizontal_wrapped(|ui| {
                                        ui.selectable_value(
                                            &mut window.config.custom_cursor_hotspot_mode,
                                            CursorHotspotMode::Auto,
                                            "Auto",
                                        );
                                        ui.selectable_value(
                                            &mut window.config.custom_cursor_hotspot_mode,
                                            CursorHotspotMode::TopLeft,
                                            "Top-Left (0,0)",
                                        );
                                        ui.selectable_value(
                                            &mut window.config.custom_cursor_hotspot_mode,
                                            CursorHotspotMode::Center,
                                            "Center",
                                        );
                                        if ui.small_button("Up").clicked() {
                                            pending_custom_px =
                                                Some((src_hx, src_hy.saturating_sub(1)));
                                        }
                                        if ui.small_button("Down").clicked() {
                                            pending_custom_px =
                                                Some((src_hx, src_hy.saturating_add(1)));
                                        }
                                        if ui.small_button("Left").clicked() {
                                            pending_custom_px =
                                                Some((src_hx.saturating_sub(1), src_hy));
                                        }
                                        if ui.small_button("Right").clicked() {
                                            pending_custom_px =
                                                Some((src_hx.saturating_add(1), src_hy));
                                        }
                                    });

                                    // Fine X / Y pixel sliders
                                    let mut edit_hx = src_hx;
                                    let mut edit_hy = src_hy;
                                    if ui
                                        .add(
                                            egui::Slider::new(&mut edit_hx, 0..=fw.saturating_sub(1))
                                                .text("Tip X (px)"),
                                        )
                                        .changed()
                                    {
                                        pending_custom_px = Some((edit_hx, src_hy));
                                    }
                                    if ui
                                        .add(
                                            egui::Slider::new(&mut edit_hy, 0..=fh.saturating_sub(1))
                                                .text("Tip Y (px)"),
                                        )
                                        .changed()
                                    {
                                        pending_custom_px = Some((src_hx, edit_hy));
                                    }

                                    // Cursor size override (Auto vs 16-96px)
                                    ui.horizontal_wrapped(|ui| {
                                        let mut auto_size = window.config.custom_cursor_size_px == 0;
                                        if ui.checkbox(&mut auto_size, "Auto Size").changed() {
                                            window.config.custom_cursor_size_px =
                                                if auto_size { 0 } else { desired_max.clamp(16, 96) };
                                        }
                                        if !auto_size {
                                            let mut sz_px =
                                                window.config.custom_cursor_size_px.clamp(16, 96);
                                            if ui
                                                .add(
                                                    egui::Slider::new(&mut sz_px, 16..=96)
                                                        .text("px"),
                                                )
                                                .changed()
                                            {
                                                window.config.custom_cursor_size_px = sz_px;
                                            }
                                        }
                                    });

                                    // Animated .ani / .gif frame controls
                                    if data.is_animated {
                                        let total_frames = data.frames.len();
                                        ui.horizontal_wrapped(|ui| {
                                            let play_lbl =
                                                if data.anim_playing { "Pause" } else { "Play" };
                                            if ui.small_button(play_lbl).clicked() {
                                                data.anim_playing = !data.anim_playing;
                                                data.anim_last_step = Instant::now();
                                            }
                                            let mut static_frame_1 =
                                                (window.config.custom_cursor_frame_index + 1)
                                                    .clamp(1, total_frames);
                                            if ui
                                                .add(
                                                    egui::Slider::new(
                                                        &mut static_frame_1,
                                                        1..=total_frames,
                                                    )
                                                    .text("Preview Frame"),
                                                )
                                                .on_hover_text(
                                                    "Inspect individual frames here. Animated .ani and .gif cursors automatically play all frames live in both Roblox Player and Roblox Studio (windowed or fullscreen) with live hot-reload.",
                                                )
                                                .changed()
                                            {
                                                window.config.custom_cursor_frame_index =
                                                    static_frame_1 - 1;
                                                data.anim_playing = false;
                                                data.anim_idx = static_frame_1 - 1;
                                            }
                                        });
                                    }
                                });
                            });

                            if let Some((new_x, new_y)) = pending_custom_px {
                                let cx = new_x.min(fw.saturating_sub(1));
                                let cy = new_y.min(fh.saturating_sub(1));
                                window.config.custom_cursor_hotspot_mode =
                                    CursorHotspotMode::Custom;
                                window.config.custom_cursor_hotspot_x = if fw > 1 {
                                    (cx as f32) / ((fw - 1) as f32)
                                } else {
                                    0.0
                                };
                                window.config.custom_cursor_hotspot_y = if fh > 1 {
                                    (cy as f32) / ((fh - 1) as f32)
                                } else {
                                    0.0
                                };
                            }
                        }
                    }
                    Some(Err(err_msg)) => {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 195, 85),
                            format!("Cursor preview unavailable: {}", err_msg),
                        );
                    }
                    _ => {}
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use crate::config::CursorTheme;

    #[test]
    fn test_cursor_preview_renders_across_themes_without_panicking() {
        let _sb = ModsPanelTestSandbox::new("cursor_preview");
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut cfg = crate::config::AppConfig::default();
        cfg.cursor_theme = CursorTheme::Classic2006;
        let mut window = crate::ui::app::MainWindow::new_fast_with_config(cfg, warm_slot);

        let ctx = eframe::egui::Context::default();
        let _ = ctx.run(eframe::egui::RawInput::default(), |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                window.render_mods_extra_panels(ui);
            });
        });

        let cached = window
            .cursor_preview_cache
            .as_ref()
            .expect("Cursor preview cache must populate");
        let data = cached.1.as_ref().expect("Classic2006 preview must decode");
        assert_eq!((data.frames[0].width, data.frames[0].height), (80, 80));
        assert_eq!(data.frames[0].auto_hotspot_px, (40, 40));
        assert!(data.source_label.contains("Classic 2006"));
    }

    struct ModsPanelTestSandbox {
        _proc: crate::launcher::process::ProcessTestGuard,
        root: std::path::PathBuf,
    }

    impl ModsPanelTestSandbox {
        fn new(label: &str) -> Self {
            let _proc = crate::launcher::process::ProcessTestGuard::acquire_with_safety_guard();
            let root = std::env::temp_dir().join(format!(
                "oxidestrap_mods_panel_test_{}_{}",
                label,
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("mods").join("packs")).unwrap();
            crate::config::Paths::set_test_oxidestrap_dir(Some(root.clone()));
            crate::config::Paths::set_test_roblox_versions_dir(Some(root.join("Versions")));
            crate::config::Paths::set_test_roblox_studio_dir(Some(root.join("Studio")));
            Self { _proc, root }
        }
    }

    impl Drop for ModsPanelTestSandbox {
        fn drop(&mut self) {
            crate::config::Paths::set_test_roblox_studio_dir(None);
            crate::config::Paths::set_test_roblox_versions_dir(None);
            crate::config::Paths::set_test_oxidestrap_dir(None);
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn collect_text_shapes(shape: &eframe::egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            eframe::egui::epaint::Shape::Vec(children) => {
                for child in children {
                    collect_text_shapes(child, out);
                }
            }
            eframe::egui::epaint::Shape::Text(ts) => {
                out.push(ts.galley.text().to_string());
            }
            _ => {}
        }
    }

    #[test]
    fn test_mods_panel_renders_play_test_audio_priority_controls_and_conflict_winner() {
        let _sb = ModsPanelTestSandbox::new("render_controls");
        let packs_dir = crate::config::Paths::mod_packs_dir();
        std::fs::create_dir_all(packs_dir.join("PackLow/content/textures")).unwrap();
        std::fs::create_dir_all(packs_dir.join("PackHigh/content/textures")).unwrap();
        std::fs::write(packs_dir.join("PackLow/content/textures/sky.png"), b"LOW").unwrap();
        std::fs::write(packs_dir.join("PackHigh/content/textures/sky.png"), b"HIGH").unwrap();

        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut cfg = crate::config::AppConfig::default();
        cfg.mod_pack_order = vec!["PackHigh".into(), "PackLow".into()];
        let mut window = crate::ui::app::MainWindow::new_fast_with_config(cfg, warm_slot);

        let ctx = eframe::egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts(&ctx);
        let screen = Some(eframe::egui::Rect::from_min_size(
            eframe::egui::Pos2::ZERO,
            eframe::egui::vec2(1000.0, 2600.0),
        ));
        // Switch to Mods tab via Ctrl+4 and render full UI frame
        let mut raw = eframe::egui::RawInput::default();
        raw.screen_rect = screen;
        raw.modifiers.ctrl = true;
        raw.events.push(eframe::egui::Event::Key {
            key: eframe::egui::Key::Num4,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: raw.modifiers,
        });
        let _ = ctx.run(raw, |ctx| window.update_ui(ctx));
        let mut frame_raw = eframe::egui::RawInput::default();
        frame_raw.screen_rect = screen;
        let out = ctx.run(frame_raw, |ctx| window.update_ui(ctx));

        let mut texts = Vec::new();
        for clipped in &out.shapes {
            collect_text_shapes(&clipped.shape, &mut texts);
        }
        let joined = texts.join("\n");
        assert!(joined.contains("Play Test Audio"), "Missing Play Test Audio:\n{}", joined);
        assert!(joined.contains("Import .zip Pack..."), "Missing Import .zip Pack:\n{}", joined);
        assert!(joined.contains("Move Up"), "Missing Move Up:\n{}", joined);
        assert!(joined.contains("Move Down"), "Missing Move Down:\n{}", joined);
        assert!(
            joined.contains("Conflict Winner: PackHigh (overrides PackLow)"),
            "Missing Conflict Winner text:\n{}",
            joined
        );
    }

    #[test]
    fn test_mods_panel_drag_and_drop_zip_dir_and_loose_files() {
        use std::io::Write;
        let sb = ModsPanelTestSandbox::new("drag_drop");

        // 1. Zip archive fixture
        let zip_path = sb.root.join("DroppedZip.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file("DroppedZip/content/textures/zip_sky.png", zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"ZIP_SKY").unwrap();
            writer.finish().unwrap();
        }

        // 2. Folder fixture
        let dir_path = sb.root.join("DroppedFolder");
        std::fs::create_dir_all(dir_path.join("textures")).unwrap();
        std::fs::write(dir_path.join("textures/dir_sky.png"), b"DIR_SKY").unwrap();

        // 3. Loose file fixture
        let loose_png = sb.root.join("loose_crosshair.png");
        std::fs::write(&loose_png, b"LOOSE_PNG").unwrap();

        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let cfg = crate::config::AppConfig::default();
        let mut window = crate::ui::app::MainWindow::new_fast_with_config(cfg, warm_slot);
        let ctx = eframe::egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts(&ctx);
        let screen = Some(eframe::egui::Rect::from_min_size(
            eframe::egui::Pos2::ZERO,
            eframe::egui::vec2(1000.0, 2600.0),
        ));

        // Switch to Mods tab via Ctrl+4 first
        let mut nav_raw = eframe::egui::RawInput::default();
        nav_raw.screen_rect = screen;
        nav_raw.modifiers.ctrl = true;
        nav_raw.events.push(eframe::egui::Event::Key {
            key: eframe::egui::Key::Num4,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: nav_raw.modifiers,
        });
        let _ = ctx.run(nav_raw, |ctx| window.update_ui(ctx));

        // Deliver dropped files onto the Mods tab
        let mut drop_raw = eframe::egui::RawInput::default();
        drop_raw.screen_rect = screen;
        drop_raw.dropped_files = vec![
            eframe::egui::DroppedFile {
                path: Some(zip_path),
                ..Default::default()
            },
            eframe::egui::DroppedFile {
                path: Some(dir_path),
                ..Default::default()
            },
            eframe::egui::DroppedFile {
                path: Some(loose_png),
                ..Default::default()
            },
        ];
        let _ = ctx.run(drop_raw, |ctx| window.update_ui(ctx));

        let packs_dir = crate::config::Paths::mod_packs_dir();
        assert!(packs_dir.join("DroppedZip/content/textures/zip_sky.png").is_file());
        assert!(packs_dir.join("DroppedFolder/content/textures/dir_sky.png").is_file());
        assert!(packs_dir.join("loose_crosshair/content/textures/loose_crosshair.png").is_file());
        assert!(window.config.mod_pack_order.iter().any(|n| n == "DroppedZip"));
        assert!(window.config.mod_pack_order.iter().any(|n| n == "DroppedFolder"));
        assert!(window.config.mod_pack_order.iter().any(|n| n == "loose_crosshair"));
    }
}
