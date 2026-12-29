use std::time::{Duration, Instant};

use eframe::egui;

use crate::installer::registry::RegistryManager;
use crate::installer::Installer;
use crate::launcher::cleaner::RobloxCleaner;
use crate::launcher::updater::RobloxUpdater;
use crate::tray::TrayCompanion;
use crate::ui::app::MainWindow;
use crate::ui::i18n::{effective_language, tr_owned, tr_str};
use crate::ui::icons::{
    icon_button, icon_button_colored, icon_heading, icon_small_button, paint_ui_icon, UiIcon,
};
use crate::ui::style::StyleManager;
use crate::ui::themes::ThemePalette;

const TRAY_RUNNING_CACHE_ID: &str = "oxidestrap_tray_running_ttl_cache";
const TRAY_RUNNING_CACHE_TTL: Duration = Duration::from_secs(2);

fn cached_bool_ttl_probe<F: FnOnce() -> bool>(
    ctx: &egui::Context,
    id: egui::Id,
    ttl: Duration,
    force_refresh: bool,
    probe: F,
) -> bool {
    if !force_refresh {
        if let Some((cached_val, checked_at)) = ctx.data_mut(|d| d.get_temp::<(bool, Instant)>(id))
        {
            if checked_at.elapsed() < ttl {
                return cached_val;
            }
        }
    }
    let val = probe();
    ctx.data_mut(|d| d.insert_temp(id, (val, Instant::now())));
    val
}

fn cached_is_tray_running(ctx: &egui::Context) -> bool {
    cached_bool_ttl_probe(
        ctx,
        egui::Id::new(TRAY_RUNNING_CACHE_ID),
        TRAY_RUNNING_CACHE_TTL,
        false,
        TrayCompanion::is_tray_running,
    )
}

fn invalidate_tray_running_cache(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.remove::<(bool, Instant)>(egui::Id::new(TRAY_RUNNING_CACHE_ID));
    });
}

impl MainWindow {
    pub(in crate::ui) fn render_channel_and_pruner_controls(&mut self, ui: &mut egui::Ui) {
        let ui_lang = effective_language(&self.config);
        let palette = ThemePalette::for_config(&self.config);

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);

        icon_heading(
            ui,
            &palette,
            UiIcon::Download,
            tr_str(ui_lang, "Roblox Deployment Channel (Player Client CDN):"),
        );
        ui.add_space(3.0);
        let mut channel_button_clicked = false;
        let mut channel_text_committed = false;
        ui.horizontal_wrapped(|ui| {
            for ch in ["LIVE", "zcanary", "zwinplayer64"] {
                let is_sel = self.config.roblox_channel.eq_ignore_ascii_case(ch);
                if ui.selectable_label(is_sel, ch).clicked() && !is_sel {
                    self.config.roblox_channel = ch.to_string();
                    channel_button_clicked = true;
                }
            }
            ui.label(tr_str(ui_lang, "Custom:"));
            let channel_resp = ui.add(
                egui::TextEdit::singleline(&mut self.config.roblox_channel)
                    .hint_text("LIVE")
                    .desired_width(130.0),
            );
            if channel_resp.changed() {
                self.user_mutated_config_or_flags = true;
                self.qol.channel_dirty_since = Some(Instant::now());
                ui.ctx().request_repaint_after(Duration::from_millis(360));
            }
            if self.qol.channel_dirty_since.is_some()
                && (channel_resp.lost_focus()
                    || (channel_resp.has_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))))
            {
                channel_text_committed = true;
            }
            if icon_small_button(
                ui,
                UiIcon::Refresh,
                palette.accent_secondary,
                tr_str(ui_lang, "Reset to LIVE"),
            )
            .clicked()
            {
                self.config.roblox_channel = "LIVE".to_string();
                channel_button_clicked = true;
            }
            if icon_small_button(
                ui,
                UiIcon::Sync,
                palette.accent_primary,
                tr_str(ui_lang, "Check Channel Update"),
            )
            .on_hover_text(tr_str(
                ui_lang,
                "Check the selected deployment channel for the latest Player build",
            ))
            .clicked()
            {
                self.config.roblox_channel =
                    RobloxUpdater::normalize_channel_name(&self.config.roblox_channel);
                self.qol.channel_dirty_since = None;
                self.save_config_checked();
                self.start_update_check();
            }
        });
        if channel_button_clicked
            || channel_text_committed
            || self
                .qol
                .channel_dirty_since
                .map_or(false, |t| t.elapsed() >= Duration::from_millis(350))
        {
            self.qol.channel_dirty_since = None;
            self.save_config_if_autosave();
        }
        ui.weak(tr_owned(
            ui_lang,
            &format!(
                "Resolved Version Endpoint: {}",
                RobloxUpdater::version_api_url_for_channel(&self.config.roblox_channel)
            ),
        ));

        ui.add_space(8.0);
        if ui
            .checkbox(
                &mut self.config.auto_pin_on_update,
                tr_str(
                    ui_lang,
                    "Auto-retain previous Player build for 1-click rollback on update",
                ),
            )
            .on_hover_text(tr_str(
                ui_lang,
                "Automatically keeps the prior working Roblox Player build reference when Player updates so you can roll back in 1 click (never affects Roblox Studio).",
            ))
            .changed()
        {
            self.save_config_if_autosave();
        }

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if icon_button(
                ui,
                &palette,
                UiIcon::FolderClean,
                tr_str(ui_lang, "Prune Unused Old Player Builds"),
            )
            .on_hover_text(tr_str(
                ui_lang,
                "Deletes superseded old Roblox Player folders inside %LocalAppData%\\Roblox\\Versions to reclaim disk space. Strictly preserves the newest build, any Pinned build, the Previous Rollback target, and all Roblox Studio builds.",
            ))
            .clicked()
            {
                match RobloxUpdater::prune_old_player_versions(
                    self.config.pinned_player_version.as_deref(),
                ) {
                    Ok((removed, freed)) => {
                        self.invalidate_version_and_pack_caches();
                        if removed > 0 {
                            self.status_msg = Some((
                                tr_owned(
                                    ui_lang,
                                    &format!(
                                        "Pruned {} old Roblox Player version(s), freeing {}.",
                                        removed,
                                        RobloxCleaner::format_bytes(freed)
                                    ),
                                ),
                                false,
                                Instant::now(),
                            ));
                        } else {
                            self.status_msg = Some((
                                tr_str(
                                    ui_lang,
                                    "No removable old Player builds found (newest, pinned, and rollback versions preserved).",
                                )
                                .to_string(),
                                false,
                                Instant::now(),
                            ));
                        }
                    }
                    Err(e) => {
                        self.status_msg = Some((
                            tr_owned(ui_lang, &format!("Prune failed: {}", e)),
                            true,
                            Instant::now(),
                        ));
                    }
                }
            }
        });
    }

    pub(in crate::ui) fn render_tray_companion_card(&mut self, ui: &mut egui::Ui) {
        let ui_lang = effective_language(&self.config);
        let palette = ThemePalette::for_config(&self.config);

        ui.add_space(14.0);
        StyleManager::card_frame(&palette).show(ui, |ui| {
            let tray_active = cached_is_tray_running(ui.ctx());
            ui.horizontal_wrapped(|ui| {
                let (icon_rect, _) =
                    ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                if ui.is_rect_visible(icon_rect) {
                    paint_ui_icon(ui.painter(), icon_rect, UiIcon::Layers, palette.accent_primary);
                }
                ui.label(
                    egui::RichText::new(tr_str(ui_lang, "Persistent System Tray Companion"))
                        .strong()
                        .size(13.5)
                        .color(palette.accent_primary),
                );
                let (dot_color, dot_text) = if tray_active {
                    (
                        egui::Color32::from_rgb(80, 230, 140),
                        tr_str(ui_lang, "Tray Running"),
                    )
                } else {
                    (palette.text_muted, tr_str(ui_lang, "Standby"))
                };
                let (dot_rect, _) =
                    ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.5, dot_color);
                ui.colored_label(dot_color, dot_text);
            });
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(tr_str(
                    ui_lang,
                    "Runs a lightweight icon in your Windows notification area for 1-click Rejoin Last Server, Copy Server Link, Launch Player/Studio, or Kill All Roblox Processes even when this window is closed.",
                ))
                .size(11.0)
                .color(palette.text_muted),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let label = if tray_active {
                    tr_str(ui_lang, "System Tray Companion Active")
                } else {
                    tr_str(ui_lang, "Start System Tray Companion")
                };
                let start_icon = if tray_active {
                    UiIcon::Check
                } else {
                    UiIcon::Play
                };
                if ui
                    .add_enabled_ui(!tray_active, |ui| {
                        icon_button(ui, &palette, start_icon, label)
                    })
                    .inner
                    .clicked()
                {
                    invalidate_tray_running_cache(ui.ctx());
                    match TrayCompanion::spawn_background_tray() {
                        Ok(_) => {
                            self.status_msg = Some((
                                tr_str(
                                    ui_lang,
                                    "OxideStrap System Tray Companion started in notification area.",
                                )
                                .to_string(),
                                false,
                                Instant::now(),
                            ));
                        }
                        Err(e) => {
                            self.status_msg = Some((e, true, Instant::now()));
                        }
                    }
                }
                if tray_active
                    && icon_button_colored(
                        ui,
                        UiIcon::Close,
                        egui::Color32::from_rgb(255, 115, 115),
                        tr_str(ui_lang, "Stop Tray Companion"),
                        palette.text_primary,
                    )
                    .clicked()
                {
                    invalidate_tray_running_cache(ui.ctx());
                    if TrayCompanion::stop_background_tray() {
                        self.status_msg = Some((
                            tr_str(ui_lang, "Stopped OxideStrap System Tray Companion.")
                                .to_string(),
                            false,
                            Instant::now(),
                        ));
                    }
                }
            });
            ui.add_space(4.0);
            if ui
                .checkbox(
                    &mut self.config.close_to_tray,
                    tr_str(
                        ui_lang,
                        "Keep System Tray Companion Running When Closing Window (X)",
                    ),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "When checked, clicking X automatically keeps the lightweight Tray Companion active in the Windows notification area.",
                ))
                .changed()
            {
                self.save_config_if_autosave();
            }

            let mut start_with_windows =
                *self.qol.cached_tray_startup_enabled.get_or_insert_with(|| {
                    if crate::launcher::gpu_driver::is_test_harness_active() {
                        false
                    } else {
                        RegistryManager::is_tray_startup_enabled()
                    }
                });
            if ui
                .checkbox(
                    &mut start_with_windows,
                    tr_str(
                        ui_lang,
                        "Start Tray Companion automatically with Windows (Sign-in)",
                    ),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    r"Registers OxideStrapTray under HKCU\Software\Microsoft\Windows\CurrentVersion\Run to launch with --tray when you sign into Windows.",
                ))
                .changed()
            {
                let target_exe = Installer::resolve_shortcut_target_exe();
                match RegistryManager::set_tray_startup_enabled(start_with_windows, &target_exe) {
                    Ok(()) => {
                        self.qol.cached_tray_startup_enabled = Some(start_with_windows);
                        let msg = if start_with_windows {
                            tr_str(
                                ui_lang,
                                "Enabled Start Tray Companion with Windows sign-in.",
                            )
                        } else {
                            tr_str(
                                ui_lang,
                                "Disabled Start Tray Companion with Windows sign-in.",
                            )
                        };
                        self.status_msg = Some((msg.to_string(), false, Instant::now()));
                    }
                    Err(e) => {
                        self.status_msg = Some((e, true, Instant::now()));
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tray_running_ttl_cache_avoids_repeated_probes_and_invalidates() {
        let ctx = egui::Context::default();
        let id = egui::Id::new(TRAY_RUNNING_CACHE_ID);
        let mut probe_calls = 0usize;

        let first = cached_bool_ttl_probe(&ctx, id, Duration::from_secs(2), false, || {
            probe_calls += 1;
            true
        });
        let second = cached_bool_ttl_probe(&ctx, id, Duration::from_secs(2), false, || {
            probe_calls += 1;
            false
        });
        assert!(first);
        assert!(second, "Within 2s TTL, cached tray state must be returned without re-probing");
        assert_eq!(probe_calls, 1);

        invalidate_tray_running_cache(&ctx);
        let third = cached_bool_ttl_probe(&ctx, id, Duration::from_secs(2), false, || {
            probe_calls += 1;
            false
        });
        assert!(!third, "Invalidation must force an immediate fresh probe");
        assert_eq!(probe_calls, 2);
    }
}
