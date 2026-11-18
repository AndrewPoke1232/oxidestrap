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
        });

        if self.config.cursor_theme != prev_cursor_theme || self.config.custom_cursor_path != prev_cursor_path {
            let _ = self.config.save();
            self.last_saved_config = self.config.clone();
            match AssetModManager::apply_cursor_theme_to_installed(&self.config) {
                Ok(_) => {
                    self.status_msg = Some((
                        "Cursor theme updated and synced to Roblox client!".to_string(),
                        false,
                        Instant::now(),
                    ));
                }
                Err(e) => {
                    self.status_msg = Some((
                        format!("Cursor theme saved (applies on next launch: {})", e),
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

        ui.group(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("Toggleable Mod Packs & Conflict Checker")
                        .strong()
                        .size(13.5),
                );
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
                    "Organize custom skyboxes, textures, sounds, and UI files as independent folders under mods/packs/<PackName>/ and toggle them on or off without deleting files.",
                )
                .size(11.0)
                .weak(),
            );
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
                            let (packs, conflicts) = AssetModManager::scan_mod_packs(&self.config);
                            self.mod_packs_cache = (packs, conflicts, Instant::now());
                            let _ = open::that(&path);
                            self.status_msg = Some((
                                format!("Created mod pack folder at {}", path.display()),
                                false,
                                Instant::now(),
                            ));
                        }
                        Err(e) => {
                            self.status_msg = Some((e, true, Instant::now()));
                        }
                    }
                }
            });

            if !self.mod_packs_cache.1.is_empty() {
                ui.add_space(6.0);
                let first_conflicts: Vec<String> = self
                    .mod_packs_cache
                    .1
                    .iter()
                    .take(4)
                    .map(|c| format!("{} ({})", c.rel_path, c.packs.join(" vs ")))
                    .collect();
                ui.colored_label(
                    egui::Color32::from_rgb(255, 190, 75),
                    format!(
                        "[!] Asset Conflict Detected ({} overlapping file(s)): {}",
                        self.mod_packs_cache.1.len(),
                        first_conflicts.join("; ")
                    ),
                );
            }

            ui.add_space(6.0);
            let packs_snapshot = self.mod_packs_cache.0.clone();
            if packs_snapshot.is_empty() {
                ui.weak("No mod packs created yet in mods/packs/. Create one above or use the legacy mods/ folder below.");
            } else {
                let mut pack_toggled = false;
                for pack in packs_snapshot {
                    let mut is_enabled = pack.enabled;
                    ui.horizontal_wrapped(|ui| {
                        if ui.checkbox(&mut is_enabled, egui::RichText::new(&pack.name).strong()).changed() {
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
                    });
                }
                if pack_toggled {
                    let (packs, conflicts) = AssetModManager::scan_mod_packs(&self.config);
                    self.mod_packs_cache = (packs, conflicts, Instant::now());
                    if self.config.autosave_enabled {
                        let _ = self.config.save();
                        self.last_saved_config = self.config.clone();
                    }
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
                    self.config.font_theme = crate::config::FontTheme::Default;
                    self.config.custom_font_path = None;
                    self.config.sound_theme = crate::config::SoundTheme::Default;
                    self.config.custom_sound_path = None;
                    self.config.cursor_theme = CursorTheme::Default;
                    self.config.custom_cursor_path = None;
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
        assert_eq!((*w, *h), (64, 64));
        assert_eq!(*hotspot, [0.5, 0.5]);
        assert!(source.contains("Classic 2006"));
    }
}
