use std::time::{Duration, Instant};

use eframe::egui;

use crate::installer::registry::RegistryManager;
use crate::installer::Installer;
use crate::launcher::cleaner::RobloxCleaner;
use crate::launcher::updater::RobloxUpdater;
use crate::tray::TrayCompanion;
use crate::ui::app::MainWindow;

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
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);

        ui.label(
            egui::RichText::new("Roblox Deployment Channel (Player Client CDN):")
                .strong()
                .size(12.0),
        );
        let prev_channel = self.config.roblox_channel.clone();
        ui.horizontal_wrapped(|ui| {
            for ch in ["LIVE", "zcanary", "zwinplayer64"] {
                let is_sel = self.config.roblox_channel.eq_ignore_ascii_case(ch);
                if ui.selectable_label(is_sel, ch).clicked() {
                    self.config.roblox_channel = ch.to_string();
                }
            }
            ui.label("Custom:");
            ui.add(
                egui::TextEdit::singleline(&mut self.config.roblox_channel)
                    .hint_text("LIVE")
                    .desired_width(130.0),
            );
            if ui.small_button("Reset to LIVE").clicked() {
                self.config.roblox_channel = "LIVE".to_string();
            }
            if ui
                .small_button("Check Channel Update")
                .on_hover_text("Check the selected deployment channel for the latest Player build")
                .clicked()
            {
                self.config.roblox_channel = RobloxUpdater::normalize_channel_name(&self.config.roblox_channel);
                let _ = self.config.save();
                self.last_saved_config = self.config.clone();
                self.start_update_check();
            }
        });
        if self.config.roblox_channel != prev_channel && self.config.autosave_enabled {
            let _ = self.config.save();
            self.last_saved_config = self.config.clone();
        }
        ui.weak(format!(
            "Resolved Version Endpoint: {}",
            RobloxUpdater::version_api_url_for_channel(&self.config.roblox_channel)
        ));

        ui.add_space(8.0);
        if ui
            .checkbox(
                &mut self.config.auto_pin_on_update,
                "Auto-retain previous Player build for 1-click rollback on update",
            )
            .on_hover_text(
                "Automatically keeps the prior working Roblox Player build reference when Player updates so you can roll back in 1 click (never affects Roblox Studio).",
            )
            .changed()
            && self.config.autosave_enabled
        {
            let _ = self.config.save();
            self.last_saved_config = self.config.clone();
        }

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Prune Unused Old Player Builds")
                .on_hover_text(
                    "Deletes superseded old Roblox Player folders inside %LocalAppData%\\Roblox\\Versions to reclaim disk space. Strictly preserves the newest build, any Pinned build, the Previous Rollback target, and all Roblox Studio builds.",
                )
                .clicked()
            {
                match RobloxUpdater::prune_old_player_versions(
                    self.config.pinned_player_version.as_deref(),
                ) {
                    Ok((removed, freed)) => {
                        self.invalidate_version_and_pack_caches();
                        if removed > 0 {
                            self.status_msg = Some((
                                format!(
                                    "Pruned {} old Roblox Player version(s), freeing {}.",
                                    removed,
                                    RobloxCleaner::format_bytes(freed)
                                ),
                                false,
                                Instant::now(),
                            ));
                        } else {
                            self.status_msg = Some((
                                "No removable old Player builds found (newest, pinned, and rollback versions preserved).".to_string(),
                                false,
                                Instant::now(),
                            ));
                        }
                    }
                    Err(e) => {
                        self.status_msg = Some((format!("Prune failed: {}", e), true, Instant::now()));
                    }
                }
            }
        });
    }

    pub(in crate::ui) fn render_tray_companion_card(&mut self, ui: &mut egui::Ui) {
        ui.add_space(14.0);
        ui.group(|ui| {
            let tray_active = cached_is_tray_running(ui.ctx());
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("Persistent System Tray Companion")
                        .strong()
                        .size(13.0),
                );
                let (dot_color, dot_text) = if tray_active {
                    (egui::Color32::from_rgb(80, 230, 140), "Tray Running")
                } else {
                    (egui::Color32::from_rgb(155, 165, 185), "Standby")
                };
                let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.5, dot_color);
                ui.colored_label(dot_color, dot_text);
            });
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(
                    "Runs a lightweight icon in your Windows notification area for 1-click Rejoin Last Server, Copy Server Link, Launch Player/Studio, or Kill All Roblox Processes even when this window is closed.",
                )
                .size(11.0)
                .weak(),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let label = if tray_active {
                    "System Tray Companion Active"
                } else {
                    "Start System Tray Companion"
                };
                if ui.add_enabled(!tray_active, egui::Button::new(label)).clicked() {
                    invalidate_tray_running_cache(ui.ctx());
                    match TrayCompanion::spawn_background_tray() {
                        Ok(_) => {
                            self.status_msg = Some((
                                "OxideStrap System Tray Companion started in notification area.".to_string(),
                                false,
                                Instant::now(),
                            ));
                        }
                        Err(e) => {
                            self.status_msg = Some((e, true, Instant::now()));
                        }
                    }
                }
                if tray_active && ui.button("Stop Tray Companion").clicked() {
                    invalidate_tray_running_cache(ui.ctx());
                    if TrayCompanion::stop_background_tray() {
                        self.status_msg = Some((
                            "Stopped OxideStrap System Tray Companion.".to_string(),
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
                    "Keep System Tray Companion Running When Closing Window (X)",
                )
                .on_hover_text(
                    "When checked, clicking X automatically keeps the lightweight Tray Companion active in the Windows notification area.",
                )
                .changed()
                && self.config.autosave_enabled
            {
                let _ = self.config.save();
                self.last_saved_config = self.config.clone();
            }

            let mut start_with_windows = *self.qol.cached_tray_startup_enabled.get_or_insert_with(|| {
                if crate::launcher::gpu_driver::is_test_harness_active() {
                    false
                } else {
                    RegistryManager::is_tray_startup_enabled()
                }
            });
            if ui
                .checkbox(
                    &mut start_with_windows,
                    "Start Tray Companion automatically with Windows (Sign-in)",
                )
                .on_hover_text(
                    r"Registers OxideStrapTray under HKCU\Software\Microsoft\Windows\CurrentVersion\Run to launch with --tray when you sign into Windows.",
                )
                .changed()
            {
                let target_exe = Installer::resolve_shortcut_target_exe();
                match RegistryManager::set_tray_startup_enabled(start_with_windows, &target_exe) {
                    Ok(()) => {
                        self.qol.cached_tray_startup_enabled = Some(start_with_windows);
                        let msg = if start_with_windows {
                            "Enabled Start Tray Companion with Windows sign-in."
                        } else {
                            "Disabled Start Tray Companion with Windows sign-in."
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
