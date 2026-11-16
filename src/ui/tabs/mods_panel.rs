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
        });
    }
}
