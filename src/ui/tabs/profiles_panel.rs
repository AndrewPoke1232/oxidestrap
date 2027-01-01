use std::path::PathBuf;
use std::time::Instant;

use eframe::egui;

use crate::backup::BackupManager;
use crate::profiles::{BuiltInPreset, ProfileManager};
use crate::ui::app::MainWindow;
use crate::ui::i18n::{effective_language, tr_owned, tr_str};
use crate::ui::icons::{
    icon_button_colored, icon_only_button, icon_small_button, paint_ui_icon, UiIcon,
};
use crate::ui::style::StyleManager;
use crate::ui::themes::ThemePalette;

impl MainWindow {
    pub(in crate::ui) fn render_quick_join_bar(&mut self, ui: &mut egui::Ui) {
        let ui_lang = effective_language(&self.config);
        let palette = ThemePalette::for_config(&self.config);
        StyleManager::card_frame(&palette).show(ui, |ui| {
            let avail = ui.available_width().max(120.0);
            ui.horizontal_wrapped(|ui| {
                let (icon_rect, _) =
                    ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                if ui.is_rect_visible(icon_rect) {
                    paint_ui_icon(ui.painter(), icon_rect, UiIcon::Link, palette.accent_secondary);
                }
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(tr_str(
                            ui_lang,
                            "Direct Quick-Join (Place ID / URL / Job ID):",
                        ))
                        .strong()
                        .size(12.0)
                        .color(palette.accent_secondary),
                    )
                    .wrap(),
                );
            });
            ui.add_space(4.0);

            // Keep singleline TextEdits strictly inside `avail` so they never push ScrollArea width past viewport
            let inputs_side_by_side = avail >= 380.0;
            let (place_w, job_w) = if inputs_side_by_side {
                let p_w = ((avail - 10.0) * 0.58).clamp(150.0, 290.0);
                let j_w = (avail - p_w - 10.0).clamp(110.0, 190.0);
                (p_w, j_w)
            } else {
                let full_w = (avail - 8.0).max(120.0);
                (full_w, full_w)
            };

            let mut enter_submitted = false;
            if inputs_side_by_side {
                ui.horizontal(|ui| {
                    let place_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.quick_join_place_input)
                            .hint_text(tr_str(
                                ui_lang,
                                "Place ID, placeId:jobId, roblox.com/games/..., or roblox://",
                            ))
                            .desired_width(place_w),
                    );
                    let job_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.quick_join_job_input)
                            .hint_text(tr_str(ui_lang, "Optional Server Job ID"))
                            .desired_width(job_w),
                    );
                    enter_submitted = (place_resp.lost_focus() || job_resp.lost_focus())
                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                });
            } else {
                let place_resp = ui.add(
                    egui::TextEdit::singleline(&mut self.quick_join_place_input)
                        .hint_text(tr_str(
                            ui_lang,
                            "Place ID, placeId:jobId, roblox.com/games/..., or roblox://",
                        ))
                        .desired_width(place_w),
                );
                ui.add_space(4.0);
                let job_resp = ui.add(
                    egui::TextEdit::singleline(&mut self.quick_join_job_input)
                        .hint_text(tr_str(ui_lang, "Optional Server Job ID"))
                        .desired_width(job_w),
                );
                enter_submitted = (place_resp.lost_focus() || job_resp.lost_focus())
                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
            }
            ui.add_space(4.0);

            ui.horizontal_wrapped(|ui| {
                let green = egui::Color32::from_rgb(80, 235, 145);
                if icon_button_colored(
                    ui,
                    UiIcon::Play,
                    green,
                    tr_str(ui_lang, "Join Server"),
                    green,
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Launch Roblox directly into the specified Place ID / Job ID via OxideStrap",
                ))
                .clicked()
                    || enter_submitted
                {
                    self.launch_quick_join_from_inputs();
                }

                if self.config.use_rustudio_for_studio || self.cached_rustudio_exe.is_some() {
                    if icon_small_button(
                        ui,
                        UiIcon::Code,
                        palette.accent_primary,
                        tr_str(ui_lang, "Edit in RuStudio"),
                    )
                    .on_hover_text(tr_str(
                        ui_lang,
                        "Open the entered Place ID, roblox.com/games/..., or create.roblox.com/.../places/... link directly in RuStudio",
                    ))
                    .clicked()
                    {
                        match crate::launcher::protocol::LaunchParams::parse_studio_edit_place_id(
                            &self.quick_join_place_input,
                        ) {
                            Ok(place_id) => {
                                self.launch_rustudio_place_id(place_id);
                            }
                            Err(err) => {
                                self.status_msg = Some((err, true, Instant::now()));
                            }
                        }
                    }
                }

                if icon_small_button(
                    ui,
                    UiIcon::Link,
                    palette.accent_secondary,
                    tr_str(ui_lang, "Paste & Join"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Paste Place ID, roblox.com URL, or roblox:// link from clipboard and join immediately",
                ))
                .clicked()
                {
                    if let Some(clip) = super::read_clipboard_text() {
                        let trimmed = clip.trim().to_string();
                        if !trimmed.is_empty() {
                            self.quick_join_place_input = trimmed;
                            self.launch_quick_join_from_inputs();
                        } else {
                            self.status_msg = Some((
                                tr_str(ui_lang, "Clipboard is empty.").to_string(),
                                true,
                                Instant::now(),
                            ));
                        }
                    } else {
                        self.status_msg = Some((
                            tr_str(ui_lang, "No text found in clipboard.").to_string(),
                            true,
                            Instant::now(),
                        ));
                    }
                }
            });
        });
    }

    fn launch_quick_join_from_inputs(&mut self) {
        let ui_lang = effective_language(&self.config);
        match crate::launcher::protocol::LaunchParams::parse_quick_join_input(
            &self.quick_join_place_input,
            Some(&self.quick_join_job_input),
        ) {
            Ok(uri) => {
                if self.config != self.last_saved_config {
                    self.save_config_checked();
                }
                let exe =
                    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("OxideStrap.exe"));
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
                    tr_owned(
                        ui_lang,
                        &format!("Launching quick-join target ({})...", uri),
                    ),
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
        let ui_lang = effective_language(&self.config);
        let palette = ThemePalette::for_config(&self.config);

        ui.add_space(10.0);
        StyleManager::card_frame(&palette).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let (icon_rect, _) =
                    ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                if ui.is_rect_visible(icon_rect) {
                    paint_ui_icon(ui.painter(), icon_rect, UiIcon::Users, palette.accent_primary);
                }
                ui.label(
                    egui::RichText::new(tr_str(
                        ui_lang,
                        "Configuration Profiles, Presets & Migration",
                    ))
                    .strong()
                    .size(13.5)
                    .color(palette.accent_primary),
                );
                let active_label = self
                    .config
                    .active_profile_name
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Default");
                let active_color = egui::Color32::from_rgb(135, 235, 175);
                let (chk_rect, _) =
                    ui.allocate_exact_size(egui::vec2(13.0, 13.0), egui::Sense::hover());
                if ui.is_rect_visible(chk_rect) {
                    paint_ui_icon(ui.painter(), chk_rect, UiIcon::Check, active_color);
                }
                ui.colored_label(
                    active_color,
                    tr_owned(ui_lang, &format!("Active: {}", active_label)),
                );
            });
            ui.add_space(4.0);

            // 1-Click Quick Presets
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(tr_str(ui_lang, "Quick Presets:"))
                        .strong()
                        .size(11.5),
                );
                for preset in [
                    BuiltInPreset::BalancedDefault,
                    BuiltInPreset::CompetitiveFps,
                    BuiltInPreset::MaxGraphics,
                    BuiltInPreset::AfkLowPower,
                ] {
                    if ui
                        .small_button(tr_str(ui_lang, preset.display_name()))
                        .clicked()
                    {
                        let msg = preset.apply_to_config(&mut self.config);
                        self.refresh_after_config_replace();
                        self.status_msg = Some((
                            tr_str(ui_lang, msg).to_string(),
                            false,
                            Instant::now(),
                        ));
                    }
                }
            });

            ui.add_space(6.0);

            // Saved Named Profiles + Save As + Export/Import
            let profiles_row_max_w = ui.available_width().max(120.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(tr_str(ui_lang, "Saved Profiles:"))
                        .strong()
                        .size(11.5),
                );
                if self.available_profiles.is_empty() {
                    ui.weak(tr_str(ui_lang, "(none saved yet)"));
                } else {
                    let profiles_snapshot = self.available_profiles.clone();
                    let btn_font = egui::TextStyle::Button.resolve(ui.style());
                    let chip_h = ui.spacing().interact_size.y;
                    for name in profiles_snapshot {
                        let is_active =
                            self.config.active_profile_name.as_deref() == Some(name.as_str());
                        let name_w = ui.fonts(|f| {
                            f.layout_no_wrap(name.clone(), btn_font.clone(), egui::Color32::WHITE)
                                .size()
                                .x
                        });
                        let chip_w = (name_w + 34.0).min(profiles_row_max_w);
                        ui.allocate_ui_with_layout(
                            egui::vec2(chip_w, chip_h),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                if ui.selectable_label(is_active, &name).clicked() {
                                    match ProfileManager::load_profile(&name, &self.config) {
                                        Ok(loaded) => {
                                            self.config = loaded;
                                            self.refresh_after_config_replace();
                                            self.status_msg = Some((
                                                tr_owned(
                                                    ui_lang,
                                                    &format!("Loaded profile '{}'.", name),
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
                                if icon_only_button(
                                    ui,
                                    UiIcon::Close,
                                    egui::Color32::from_rgb(255, 115, 115),
                                    18.0,
                                )
                                .on_hover_text(tr_owned(
                                    ui_lang,
                                    &format!("Delete saved profile '{}'", name),
                                ))
                                .clicked()
                                {
                                    match ProfileManager::delete_profile(&name) {
                                        Ok(_) => {
                                            let was_active =
                                                self.config.active_profile_name.as_deref()
                                                    == Some(name.as_str());
                                            if was_active {
                                                self.config.active_profile_name = None;
                                            }
                                            let pruned =
                                                ProfileManager::prune_rules_for_deleted_profile(
                                                    &mut self.config,
                                                    &name,
                                                );
                                            if self.qol.selected_rule_profile.as_deref()
                                                == Some(name.as_str())
                                            {
                                                self.qol.selected_rule_profile = None;
                                            }
                                            if was_active || pruned > 0 {
                                                self.save_config_checked();
                                            }
                                            self.available_profiles =
                                                ProfileManager::list_profiles();
                                            let msg = if pruned > 0 {
                                                tr_owned(
                                                    ui_lang,
                                                    &format!(
                                                        "Deleted profile '{}' and removed {} bound PlaceId rule(s).",
                                                        name, pruned
                                                    ),
                                                )
                                            } else {
                                                tr_owned(
                                                    ui_lang,
                                                    &format!("Deleted profile '{}'.", name),
                                                )
                                            };
                                            self.status_msg = Some((msg, false, Instant::now()));
                                        }
                                        Err(e) => {
                                            self.status_msg = Some((e, true, Instant::now()));
                                        }
                                    }
                                }
                            },
                        );
                    }
                }
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let prof_input_w = ui.available_width().clamp(120.0, 185.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_profile_name_input)
                        .hint_text(tr_str(
                            ui_lang,
                            "Profile name (e.g. PvP, StudioWork)...",
                        ))
                        .desired_width(prof_input_w),
                );
                if icon_small_button(
                    ui,
                    UiIcon::Plus,
                    palette.accent_primary,
                    tr_str(ui_lang, "Save Current as Profile"),
                )
                .clicked()
                {
                    let name = self.new_profile_name_input.clone();
                    match ProfileManager::save_profile(&name, &self.config) {
                        Ok(path) => {
                            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                                self.config.active_profile_name = Some(stem.to_string());
                            }
                            self.new_profile_name_input.clear();
                            self.available_profiles = ProfileManager::list_profiles();
                            self.save_config_checked();
                            self.status_msg = Some((
                                tr_str(ui_lang, "Saved named configuration profile!").to_string(),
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

                if icon_small_button(
                    ui,
                    UiIcon::ExternalLink,
                    palette.accent_secondary,
                    tr_str(ui_lang, "Export Settings JSON..."),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Save your full OxideStrap configuration & FastFlags to a shareable .json file",
                ))
                .clicked()
                {
                    if let Some(path) = super::pick_config_save_file() {
                        match ProfileManager::export_config_to_path(&self.config, &path) {
                            Ok(_) => {
                                self.status_msg = Some((
                                    tr_owned(
                                        ui_lang,
                                        &format!("Exported configuration to {}", path.display()),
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

                if icon_small_button(
                    ui,
                    UiIcon::Download,
                    palette.accent_secondary,
                    tr_str(ui_lang, "Import Settings JSON..."),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Load an OxideStrap .json configuration file",
                ))
                .clicked()
                {
                    if let Some(path) = super::pick_config_open_file() {
                        match ProfileManager::import_config_from_path(&path, &self.config) {
                            Ok(loaded) => {
                                self.config = loaded;
                                self.refresh_after_config_replace();
                                self.status_msg = Some((
                                    tr_owned(
                                        ui_lang,
                                        &format!("Imported settings from {}", path.display()),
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
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(tr_str(ui_lang, "Portable Full Backup (.zip):"))
                        .strong()
                        .size(11.5),
                );
                if icon_small_button(
                    ui,
                    UiIcon::Package,
                    palette.accent_primary,
                    tr_str(ui_lang, "Export Full Backup (.zip)..."),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Exports config, Studio flags, saved profiles, mods & mod packs, custom font/sound/cursor assets, favorite servers, and notes into one portable .zip",
                ))
                .clicked()
                {
                    if self.config.autosave_enabled {
                        let _ = self.save_active_editor_flags();
                        self.save_config_checked();
                    }
                    if let Some(path) = super::pick_backup_zip_save_file() {
                        match BackupManager::export_full_backup(&self.config, &path) {
                            Ok(sum) => {
                                self.status_msg = Some((
                                    tr_owned(
                                        ui_lang,
                                        &format!(
                                            "Exported full backup ({} profile(s), {} mod file(s), {} custom asset(s), {} favorite(s)) to {}",
                                            sum.profiles_count,
                                            sum.mod_files_count,
                                            sum.custom_assets_count,
                                            sum.favorite_servers_count,
                                            path.display()
                                        ),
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

                if icon_small_button(
                    ui,
                    UiIcon::Download,
                    palette.accent_primary,
                    tr_str(ui_lang, "Import Full Backup (.zip)..."),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Restores a portable OxideStrap .zip backup (config, profiles, mods, custom assets, favorite servers, and notes) with automatic path remapping",
                ))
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
                                    tr_owned(
                                        ui_lang,
                                        &format!(
                                            "Restored full backup ({} profile(s), {} mod file(s), {} custom asset(s), {} favorite(s))!",
                                            sum.profiles_count,
                                            sum.mod_files_count,
                                            sum.custom_assets_count,
                                            sum.favorite_servers_count
                                        ),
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
                egui::RichText::new(tr_str(ui_lang, "Per-Game Auto-Profiles (PlaceId Rules):"))
                    .strong()
                    .size(11.5),
            );
            ui.weak(tr_str(
                ui_lang,
                "Launching a bound Place ID automatically applies that saved profile and restores your previous default afterward.",
            ));
            ui.add_space(3.0);

            if self.qol.selected_rule_profile.is_none() && !self.available_profiles.is_empty() {
                self.qol.selected_rule_profile = Some(self.available_profiles[0].clone());
            }

            ui.horizontal_wrapped(|ui| {
                let selected_label = self
                    .qol
                    .selected_rule_profile
                    .as_deref()
                    .unwrap_or_else(|| tr_str(ui_lang, "(select profile)"));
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

                let rule_input_w = ui.available_width().clamp(120.0, 295.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.qol.place_rule_input)
                        .hint_text(tr_str(
                            ui_lang,
                            "Place ID(s) or roblox.com/games/... URLs (comma/space separated)",
                        ))
                        .desired_width(rule_input_w),
                );

                let can_bind = !self.available_profiles.is_empty()
                    && self.qol.selected_rule_profile.is_some();
                if ui
                    .add_enabled_ui(can_bind, |ui| {
                        icon_small_button(
                            ui,
                            UiIcon::Link,
                            palette.accent_primary,
                            tr_str(ui_lang, "Bind Place ID(s)"),
                        )
                    })
                    .inner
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
                                self.save_config_checked();
                                self.status_msg = Some((
                                    tr_owned(
                                        ui_lang,
                                        &format!(
                                            "Bound {} Place ID(s) to profile '{}'.",
                                            bound_ids.len(),
                                            prof
                                        ),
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
                        let (arr_rect, _) =
                            ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                        if ui.is_rect_visible(arr_rect) {
                            paint_ui_icon(
                                ui.painter(),
                                arr_rect,
                                UiIcon::ArrowRight,
                                palette.text_muted,
                            );
                        }
                        ui.colored_label(palette.accent_primary, &prof);
                        if icon_small_button(
                            ui,
                            UiIcon::Close,
                            egui::Color32::from_rgb(255, 115, 115),
                            tr_str(ui_lang, "Unbind"),
                        )
                        .clicked()
                        {
                            if ProfileManager::unbind_place_profile(&mut self.config, pid) {
                                self.save_config_checked();
                                self.status_msg = Some((
                                    tr_owned(
                                        ui_lang,
                                        &format!("Removed auto-profile rule for Place #{}.", pid),
                                    ),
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
                    let yes_str = tr_str(ui_lang, "Yes");
                    let no_str = tr_str(ui_lang, "No");
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 205, 95),
                        egui::RichText::new(tr_owned(
                            ui_lang,
                            &format!(
                                "Bloxstrap Installation Detected (Settings: {}, ClientFlags: {}, Mod Files: {})",
                                if bs.settings_path.is_some() { yes_str } else { no_str },
                                if bs.client_settings_path.is_some() { yes_str } else { no_str },
                                bs.mod_file_count
                            ),
                        ))
                        .size(11.5),
                    );
                    if icon_small_button(
                        ui,
                        UiIcon::Download,
                        palette.accent_primary,
                        tr_str(ui_lang, "Import Bloxstrap Settings & Mods"),
                    )
                    .clicked()
                    {
                        match ProfileManager::import_from_bloxstrap(&mut self.config, true) {
                            Ok(report) => {
                                self.refresh_after_config_replace();
                                self.status_msg = Some((
                                    tr_owned(
                                        ui_lang,
                                        &format!(
                                            "Imported Bloxstrap setup ({} FastFlags, {} mod file(s)).",
                                            report.imported_flags_count, report.imported_mods_count
                                        ),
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
