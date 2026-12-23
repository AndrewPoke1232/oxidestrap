use std::path::PathBuf;
use std::time::Instant;

use eframe::egui;

use crate::backup::BackupManager;
use crate::profiles::{BuiltInPreset, ProfileManager};
use crate::ui::app::MainWindow;

impl MainWindow {
    pub(in crate::ui) fn render_quick_join_bar(&mut self, ui: &mut egui::Ui) {
        let palette = crate::ui::themes::ThemePalette::for_config(&self.config);
        egui::Frame::none()
            .fill(palette.card_bg)
            .stroke(egui::Stroke::new(1.0_f32, palette.card_border))
            .rounding(6.0)
            .inner_margin(egui::Margin::symmetric(10.0, 8.0))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("Direct Quick-Join (Place ID / URL / Job ID):")
                            .strong()
                            .size(12.0)
                            .color(palette.accent_secondary),
                    );

                    let place_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.quick_join_place_input)
                            .hint_text("Place ID, placeId:jobId, roblox.com/games/..., or roblox://")
                            .desired_width(290.0),
                    );
                    let job_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.quick_join_job_input)
                            .hint_text("Optional Server Job ID")
                            .desired_width(185.0),
                    );

                    let enter_submitted = (place_resp.lost_focus() || job_resp.lost_focus())
                        && ui.input(|i| i.key_pressed(egui::Key::Enter));

                    let join_btn = egui::Button::new(
                        egui::RichText::new("[Join Server]")
                            .size(12.0)
                            .strong()
                            .color(egui::Color32::from_rgb(80, 235, 145)),
                    );
                    if ui
                        .add(join_btn)
                        .on_hover_text("Launch Roblox directly into the specified Place ID / Job ID via OxideStrap")
                        .clicked()
                        || enter_submitted
                    {
                        self.launch_quick_join_from_inputs();
                    }

                    if ui
                        .small_button("Paste & Join")
                        .on_hover_text("Paste Place ID, roblox.com URL, or roblox:// link from clipboard and join immediately")
                        .clicked()
                    {
                        if let Some(clip) = super::read_clipboard_text() {
                            let trimmed = clip.trim().to_string();
                            if !trimmed.is_empty() {
                                self.quick_join_place_input = trimmed;
                                self.launch_quick_join_from_inputs();
                            } else {
                                self.status_msg = Some(("Clipboard is empty.".to_string(), true, Instant::now()));
                            }
                        } else {
                            self.status_msg = Some(("No text found in clipboard.".to_string(), true, Instant::now()));
                        }
                    }
                });
            });
    }

    fn launch_quick_join_from_inputs(&mut self) {
        match crate::launcher::protocol::LaunchParams::parse_quick_join_input(
            &self.quick_join_place_input,
            Some(&self.quick_join_job_input),
        ) {
            Ok(uri) => {
                let _ = self.config.save();
                let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("OxideStrap.exe"));
                let mut cmd = std::process::Command::new(exe);
                cmd.arg(&uri);
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x0000_0020); // NORMAL_PRIORITY_CLASS
                }
                if cmd.spawn().is_err() {
                    let _ = open::that(&uri);
                }
                self.cached_roblox_running = true;
                self.status_msg = Some((
                    format!("Launching quick-join target ({})...", uri),
                    false,
                    Instant::now(),
                ));
            }
            Err(err) => {
                self.status_msg = Some((err, true, Instant::now()));
            }
        }
    }

    pub(in crate::ui) fn render_profiles_and_migration_card(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.0);
        ui.group(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("Configuration Profiles, Presets & Migration")
                        .strong()
                        .size(13.0)
                        .color(egui::Color32::from_rgb(0, 215, 255)),
                );
                let active_label = self
                    .config
                    .active_profile_name
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Default");
                ui.colored_label(
                    egui::Color32::from_rgb(135, 235, 175),
                    format!("[Active: {}]", active_label),
                );
            });
            ui.add_space(4.0);

            // 1-Click Quick Presets
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Quick Presets:").strong().size(11.5));
                for preset in [
                    BuiltInPreset::BalancedDefault,
                    BuiltInPreset::CompetitiveFps,
                    BuiltInPreset::MaxGraphics,
                    BuiltInPreset::AfkLowPower,
                ] {
                    if ui.small_button(preset.display_name()).clicked() {
                        let msg = preset.apply_to_config(&mut self.config);
                        self.refresh_after_config_replace();
                        self.status_msg = Some((msg.to_string(), false, Instant::now()));
                    }
                }
            });

            ui.add_space(6.0);

            // Saved Named Profiles + Save As + Export/Import
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Saved Profiles:").strong().size(11.5));
                if self.available_profiles.is_empty() {
                    ui.weak("(none saved yet)");
                } else {
                    let profiles_snapshot = self.available_profiles.clone();
                    for name in profiles_snapshot {
                        let is_active = self.config.active_profile_name.as_deref() == Some(name.as_str());
                        if ui.selectable_label(is_active, &name).clicked() {
                            match ProfileManager::load_profile(&name, &self.config) {
                                Ok(loaded) => {
                                    self.config = loaded;
                                    self.refresh_after_config_replace();
                                    self.status_msg = Some((
                                        format!("Loaded profile '{}'.", name),
                                        false,
                                        Instant::now(),
                                    ));
                                }
                                Err(e) => {
                                    self.status_msg = Some((e, true, Instant::now()));
                                }
                            }
                        }
                        if ui
                            .small_button("x")
                            .on_hover_text(format!("Delete saved profile '{}'", name))
                            .clicked()
                        {
                            match ProfileManager::delete_profile(&name) {
                                Ok(_) => {
                                    let was_active = self.config.active_profile_name.as_deref() == Some(name.as_str());
                                    if was_active {
                                        self.config.active_profile_name = None;
                                    }
                                    let pruned = ProfileManager::prune_rules_for_deleted_profile(
                                        &mut self.config,
                                        &name,
                                    );
                                    if self.qol.selected_rule_profile.as_deref() == Some(name.as_str()) {
                                        self.qol.selected_rule_profile = None;
                                    }
                                    if was_active || pruned > 0 {
                                        let _ = self.config.save();
                                        self.last_saved_config = self.config.clone();
                                    }
                                    self.available_profiles = ProfileManager::list_profiles();
                                    let msg = if pruned > 0 {
                                        format!(
                                            "Deleted profile '{}' and removed {} bound PlaceId rule(s).",
                                            name, pruned
                                        )
                                    } else {
                                        format!("Deleted profile '{}'.", name)
                                    };
                                    self.status_msg = Some((msg, false, Instant::now()));
                                }
                                Err(e) => {
                                    self.status_msg = Some((e, true, Instant::now()));
                                }
                            }
                        }
                    }
                }
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_profile_name_input)
                        .hint_text("Profile name (e.g. PvP, StudioWork)...")
                        .desired_width(185.0),
                );
                if ui.small_button("Save Current as Profile").clicked() {
                    let name = self.new_profile_name_input.clone();
                    match ProfileManager::save_profile(&name, &self.config) {
                        Ok(path) => {
                            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                                self.config.active_profile_name = Some(stem.to_string());
                            }
                            self.new_profile_name_input.clear();
                            self.available_profiles = ProfileManager::list_profiles();
                            let _ = self.config.save();
                            self.last_saved_config = self.config.clone();
                            self.status_msg = Some((
                                "Saved named configuration profile!".to_string(),
                                false,
                                Instant::now(),
                            ));
                        }
                        Err(e) => {
                            self.status_msg = Some((e, true, Instant::now()));
                        }
                    }
                }

                ui.separator();

                if ui
                    .small_button("Export Settings JSON...")
                    .on_hover_text("Save your full OxideStrap configuration & FastFlags to a shareable .json file")
                    .clicked()
                {
                    if let Some(path) = super::pick_config_save_file() {
                        match ProfileManager::export_config_to_path(&self.config, &path) {
                            Ok(_) => {
                                self.status_msg = Some((
                                    format!("Exported configuration to {}", path.display()),
                                    false,
                                    Instant::now(),
                                ));
                            }
                            Err(e) => {
                                self.status_msg = Some((e, true, Instant::now()));
                            }
                        }
                    }
                }

                if ui
                    .small_button("Import Settings JSON...")
                    .on_hover_text("Load an OxideStrap .json configuration file")
                    .clicked()
                {
                    if let Some(path) = super::pick_config_open_file() {
                        match ProfileManager::import_config_from_path(&path, &self.config) {
                            Ok(loaded) => {
                                self.config = loaded;
                                self.refresh_after_config_replace();
                                self.status_msg = Some((
                                    format!("Imported settings from {}", path.display()),
                                    false,
                                    Instant::now(),
                                ));
                            }
                            Err(e) => {
                                self.status_msg = Some((e, true, Instant::now()));
                            }
                        }
                    }
                }
            });

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Portable Full Backup (.zip):").strong().size(11.5));
                if ui
                    .small_button("Export Full Backup (.zip)...")
                    .on_hover_text(
                        "Exports config, Studio flags, saved profiles, mods & mod packs, custom font/sound/cursor assets, favorite servers, and notes into one portable .zip",
                    )
                    .clicked()
                {
                    if self.config.autosave_enabled {
                        let _ = self.save_active_editor_flags();
                        let _ = self.config.save();
                        self.last_saved_config = self.config.clone();
                    }
                    if let Some(path) = super::pick_backup_zip_save_file() {
                        match BackupManager::export_full_backup(&self.config, &path) {
                            Ok(sum) => {
                                self.status_msg = Some((
                                    format!(
                                        "Exported full backup ({} profile(s), {} mod file(s), {} custom asset(s), {} favorite(s)) to {}",
                                        sum.profiles_count,
                                        sum.mod_files_count,
                                        sum.custom_assets_count,
                                        sum.favorite_servers_count,
                                        path.display()
                                    ),
                                    false,
                                    Instant::now(),
                                ));
                            }
                            Err(e) => {
                                self.status_msg = Some((e, true, Instant::now()));
                            }
                        }
                    }
                }

                if ui
                    .small_button("Import Full Backup (.zip)...")
                    .on_hover_text(
                        "Restores a portable OxideStrap .zip backup (config, profiles, mods, custom assets, favorite servers, and notes) with automatic path remapping",
                    )
                    .clicked()
                {
                    if let Some(path) = super::pick_backup_zip_open_file() {
                        match BackupManager::import_full_backup(&self.config, &path) {
                            Ok((imported_cfg, imported_state, sum)) => {
                                self.config = imported_cfg;
                                self.state = imported_state;
                                self.available_profiles = ProfileManager::list_profiles();
                                self.cursor_preview_cache = None;
                                self.cursor_maker_preview = None;
                                self.reload_studio_flags_after_import();
                                self.invalidate_version_and_pack_caches();
                                self.refresh_after_config_replace();
                                self.status_msg = Some((
                                    format!(
                                        "Restored full backup ({} profile(s), {} mod file(s), {} custom asset(s), {} favorite(s))!",
                                        sum.profiles_count,
                                        sum.mod_files_count,
                                        sum.custom_assets_count,
                                        sum.favorite_servers_count
                                    ),
                                    false,
                                    Instant::now(),
                                ));
                            }
                            Err(e) => {
                                self.status_msg = Some((e, true, Instant::now()));
                            }
                        }
                    }
                }
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("Per-Game Auto-Profiles (PlaceId Rules):")
                    .strong()
                    .size(11.5),
            );
            ui.weak(
                "Launching a bound Place ID automatically applies that saved profile and restores your previous default afterward.",
            );
            ui.add_space(3.0);

            if self.qol.selected_rule_profile.is_none() && !self.available_profiles.is_empty() {
                self.qol.selected_rule_profile = Some(self.available_profiles[0].clone());
            }

            ui.horizontal_wrapped(|ui| {
                let selected_label = self
                    .qol
                    .selected_rule_profile
                    .as_deref()
                    .unwrap_or("(select profile)");
                egui::ComboBox::from_id_salt("place_rule_profile_combo")
                    .selected_text(selected_label)
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        for prof in &self.available_profiles {
                            ui.selectable_value(
                                &mut self.qol.selected_rule_profile,
                                Some(prof.clone()),
                                prof,
                            );
                        }
                    });

                ui.add(
                    egui::TextEdit::singleline(&mut self.qol.place_rule_input)
                        .hint_text("Place ID(s) or roblox.com/games/... URLs (comma/space separated)")
                        .desired_width(295.0),
                );

                let can_bind = !self.available_profiles.is_empty()
                    && self.qol.selected_rule_profile.is_some();
                if ui
                    .add_enabled(can_bind, egui::Button::new("Bind Place ID(s)").small())
                    .clicked()
                {
                    if let Some(prof) = self.qol.selected_rule_profile.clone() {
                        match ProfileManager::bind_place_profiles_batch(
                            &mut self.config,
                            &self.qol.place_rule_input,
                            &prof,
                        ) {
                            Ok(bound_ids) => {
                                self.qol.place_rule_input.clear();
                                let _ = self.config.save();
                                self.last_saved_config = self.config.clone();
                                self.status_msg = Some((
                                    format!(
                                        "Bound {} Place ID(s) to profile '{}'.",
                                        bound_ids.len(),
                                        prof
                                    ),
                                    false,
                                    Instant::now(),
                                ));
                            }
                            Err(e) => {
                                self.status_msg = Some((e, true, Instant::now()));
                            }
                        }
                    }
                }
            });

            if !self.config.place_profile_rules.is_empty() {
                ui.add_space(4.0);
                let rules_snapshot: Vec<(u64, String)> = self
                    .config
                    .place_profile_rules
                    .iter()
                    .map(|(&pid, prof)| (pid, prof.clone()))
                    .collect();
                for (pid, prof) in rules_snapshot {
                    ui.horizontal_wrapped(|ui| {
                        ui.monospace(format!("Place #{}", pid));
                        ui.label("->");
                        ui.colored_label(egui::Color32::from_rgb(0, 215, 255), &prof);
                        if ui.small_button("Unbind").clicked() {
                            if ProfileManager::unbind_place_profile(&mut self.config, pid) {
                                let _ = self.config.save();
                                self.last_saved_config = self.config.clone();
                                self.status_msg = Some((
                                    format!("Removed auto-profile rule for Place #{}.", pid),
                                    false,
                                    Instant::now(),
                                ));
                            }
                        }
                    });
                }
            }

            // 1-Click Bloxstrap Importer (only shows extra details when Bloxstrap data exists)
            if let Some(bs) = self.bloxstrap_detected.clone() {
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 205, 95),
                        egui::RichText::new(format!(
                            "Bloxstrap Installation Detected (Settings: {}, ClientFlags: {}, Mod Files: {})",
                            if bs.settings_path.is_some() { "Yes" } else { "No" },
                            if bs.client_settings_path.is_some() { "Yes" } else { "No" },
                            bs.mod_file_count
                        ))
                        .size(11.5),
                    );
                    if ui.small_button("Import Bloxstrap Settings & Mods").clicked() {
                        match ProfileManager::import_from_bloxstrap(&mut self.config, true) {
                            Ok(report) => {
                                self.refresh_after_config_replace();
                                self.status_msg = Some((
                                    format!(
                                        "Imported Bloxstrap setup ({} FastFlags, {} mod file(s)).",
                                        report.imported_flags_count, report.imported_mods_count
                                    ),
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
            }
        });
    }
}
