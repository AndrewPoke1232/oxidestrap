use std::time::{Duration, Instant};

use eframe::egui;

use crate::config::CursorTheme;
use crate::launcher::cleaner::RobloxCleaner;
use crate::mods::asset_manager::AssetModManager;
use crate::ui::app::MainWindow;

impl MainWindow {
    pub(in crate::ui) fn render_mods_extra_panels(&mut self, ui: &mut egui::Ui) {
        // --- Mouse Cursor Customization ---
        ui.add_space(14.0);
        let prev_cursor_theme = self.config.cursor_theme.clone();
        let prev_cursor_path = self.config.custom_cursor_path.clone();
        let prev_cursor_overlay = self.config.monitor_hz_cursor_overlay;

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
                    "Custom Cursor PNG (.png)",
                );
            });

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Browse Cursor PNG (.png)...").clicked() {
                    if let Some(p) = super::pick_png_file() {
                        self.config.custom_cursor_path = Some(p.to_string_lossy().to_string());
                        self.config.cursor_theme = CursorTheme::Custom;
                    }
                }
                if self.config.cursor_theme != CursorTheme::Default
                    && ui.button("Reset to Vanilla Cursor").clicked()
                {
                    self.config.cursor_theme = CursorTheme::Default;
                    self.config.custom_cursor_path = None;
                }
            });

            if self.config.cursor_theme == CursorTheme::Custom {
                if let Some(ref p) = self.config.custom_cursor_path {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("Selected Cursor PNG:").strong().size(11.0));
                        ui.monospace(egui::RichText::new(p).size(10.5));
                    });
                } else {
                    ui.colored_label(
                        egui::Color32::YELLOW,
                        "[!] Click 'Browse Cursor PNG (.png)...' above to pick a 32x32 or 64x64 .png cursor.",
                    );
                }
            }

            // Live Visual Cursor Preview Card (Dark & Light game background swatches + interactive hover pad)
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
                "Roblox Studio only (regular Roblox Player already paces its cursor natively). Draws the cursor inside a click-through DWM VBlank-synced overlay at your monitor's full refresh rate (60-360+ Hz) whenever Studio hides the OS cursor inside Play-Solo / Run 3D viewports, even if viewport FPS drops to 20-30 FPS. Stays visible and pinned smoothly during Right-Click camera orbit (LockCurrentPosition), follows free right-click drags, and stays hidden over Studio UI panels (Ribbon, Explorer, Properties, Script Editor, Edit mode), Shift-Lock, and First-Person. Note: pure external Win32 mode cannot detect custom script MouseIcon overrides (if a script changes Mouse.Icon to a custom rbxassetid:// image, toggle this off or use SystemCursors). Takes full effect on next Roblox Studio launch.",
            );
            ui.label(
                egui::RichText::new(
                    "Experimental (Roblox Studio only, external Win32): decouples Studio Play-Solo viewport cursor motion from low viewport FPS synced to monitor Hz (zero hooks, zero Studio plugins). Stays visible & pinned during Right-Click camera orbit and hides over Studio UI, Edit mode, Shift-Lock, or First-Person.",
                )
                .size(10.5)
                .weak(),
            );
        });

        if self.config.cursor_theme != prev_cursor_theme
            || self.config.custom_cursor_path != prev_cursor_path
            || self.config.monitor_hz_cursor_overlay != prev_cursor_overlay
        {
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
                            "Cursor theme updated and synced to Roblox client!".to_string()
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
            let loaded = match AssetModManager::load_cursor_preview_rgba(&window.config) {
                Ok((w, h, rgba, source_label)) => {
                    let hotspot_norm = AssetModManager::detect_cursor_hotspot_norm(
                        w,
                        h,
                        &rgba,
                        &window.config.cursor_theme,
                    );
                    let color_img = egui::ColorImage::from_rgba_unmultiplied(
                        [w as usize, h as usize],
                        &rgba,
                    );
                    let tex = ui.ctx().load_texture(
                        format!("cursor_preview_{}", key),
                        color_img,
                        egui::TextureOptions::LINEAR,
                    );
                    Ok((w, h, source_label, hotspot_norm, tex))
                }
                Err(err) => Err(err),
            };
            window.cursor_preview_cache = Some((key, loaded));
        }

        let uv_full = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        let ppp = ui.ctx().pixels_per_point().max(1.0);

        egui::Frame::none()
            .fill(egui::Color32::from_rgb(16, 20, 30))
            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(45, 58, 82)))
            .rounding(6.0)
            .inner_margin(egui::Margin::same(8.0))
            .show(ui, |ui| {
                match window.cursor_preview_cache.as_ref().map(|(_, r)| r) {
                    Some(Ok((w, h, source_label, hotspot_norm, tex))) => {
                        // Raw 1:1 physical pixel dimensions (caps oversized >96pt custom uploads cleanly)
                        let raw_w = *w as f32 / ppp;
                        let raw_h = *h as f32 / ppp;
                        let max_pt = 96.0_f32;
                        let draw_size = if raw_w > max_pt || raw_h > max_pt {
                            let scale = (max_pt / raw_w).min(max_pt / raw_h);
                            egui::vec2(raw_w * scale, raw_h * scale)
                        } else {
                            egui::vec2(raw_w, raw_h)
                        };

                        ui.horizontal_wrapped(|ui| {
                            let swatches = [
                                ("Dark", egui::Color32::from_rgb(20, 24, 34), egui::Color32::from_rgb(56, 70, 96)),
                                ("Light", egui::Color32::from_rgb(220, 226, 236), egui::Color32::from_rgb(140, 152, 174)),
                            ];
                            let pad_size = egui::vec2(
                                (draw_size.x + 48.0).max(112.0),
                                (draw_size.y + 32.0).max(96.0),
                            );
                            for (swatch_label, fill, border) in swatches {
                                let (rect, resp) = ui.allocate_exact_size(
                                    pad_size,
                                    egui::Sense::hover(),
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

                                let active_hover = resp.hovered();
                                let anchor_pos = if active_hover {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::None);
                                    resp.hover_pos().unwrap_or(rect.center())
                                } else {
                                    rect.center()
                                };

                                // Place the sprite so its hotspot pixel aligns exactly on the cursor pointer
                                let min_pos = anchor_pos
                                    - egui::vec2(
                                        draw_size.x * hotspot_norm[0],
                                        draw_size.y * hotspot_norm[1],
                                    );
                                let img_rect = egui::Rect::from_min_size(min_pos, draw_size);
                                painter.image(tex.id(), img_rect, uv_full, egui::Color32::WHITE);
                            }

                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new("Live Raw Cursor Preview (1:1 Native)")
                                        .strong()
                                        .size(12.0)
                                        .color(egui::Color32::from_rgb(0, 215, 255)),
                                );
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} ({} x {} px)",
                                        source_label, w, h
                                    ))
                                    .size(11.0),
                                );
                                ui.label(
                                    egui::RichText::new(
                                        "Hover inside Dark or Light to test raw cursor quality and hotspot alignment live.",
                                    )
                                    .size(10.5)
                                    .weak(),
                                );
                            });
                        });
                    }
                    Some(Err(err_msg)) => {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 195, 85),
                            format!("Cursor preview unavailable: {}", err_msg),
                        );
                    }
                    None => {}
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
        let (w, h, source, hotspot, _) = cached.1.as_ref().expect("Classic2006 preview must decode");
        assert_eq!((*w, *h), (80, 80));
        assert_eq!(*hotspot, [0.5, 0.5]);
        assert!(source.contains("Classic 2006"));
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
