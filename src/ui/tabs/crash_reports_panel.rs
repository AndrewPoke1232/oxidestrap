use std::time::{Duration, Instant};

use eframe::egui;

use crate::config::Paths;
use crate::launcher::crash_reports::{CrashReport, CrashReportManager, CrashTarget};
use crate::ui::app::{ActiveTab, MainWindow};
use crate::ui::i18n::{effective_language, tr_owned, tr_str};
use crate::ui::icons::{
    icon_button, icon_button_colored, icon_heading, paint_ui_icon, UiIcon,
};
use crate::ui::style::StyleManager;
use crate::ui::themes::ThemePalette;

impl MainWindow {
    pub(in crate::ui) fn refresh_crash_reports_cache(&mut self, force: bool) {
        if !force
            && self
                .qol
                .cached_crash_reports
                .1
                .map_or(false, |t| t.elapsed() < Duration::from_secs(3))
        {
            return;
        }
        let reports = CrashReportManager::list_reports();
        if let Some(ref sel) = self.qol.selected_crash_report_id {
            if !reports.iter().any(|r| &r.id == sel) {
                self.qol.selected_crash_report_id = reports.first().map(|r| r.id.clone());
            }
        } else {
            self.qol.selected_crash_report_id = reports.first().map(|r| r.id.clone());
        }
        self.qol.cached_crash_reports = (reports, Some(Instant::now()));
    }

    pub(in crate::ui) fn mark_unread_crash_report_cleared(&mut self) {
        if self.state.last_unread_crash_report_id.is_some() {
            self.state.last_unread_crash_report_id = None;
            self.user_mutated_state = true;
            if !crate::launcher::gpu_driver::is_test_harness_active() {
                let _ = crate::config::AppState::update_atomic(|disk_state| {
                    disk_state.last_unread_crash_report_id = None;
                });
                self.state_disk_cache = None;
            }
        }
    }

    pub(in crate::ui) fn poll_crash_submit_result(&mut self) {
        let finished = self
            .qol
            .crash_submit_result
            .try_lock()
            .ok()
            .and_then(|mut g| g.take());
        let Some((local_id, result)) = finished else {
            return;
        };
        let ui_lang = effective_language(&self.config);
        self.qol.crash_submit_target_id = None;
        match result {
            Ok(receipt) => {
                self.refresh_crash_reports_cache(true);
                if self.state.last_unread_crash_report_id.as_deref() == Some(local_id.as_str()) {
                    self.mark_unread_crash_report_cleared();
                }
                let dup_note = if receipt.deduplicated {
                    " (matched existing crash group)"
                } else {
                    ""
                };
                self.status_msg = Some((
                    tr_owned(
                        ui_lang,
                        &format!(
                            "Sent crash report to OxideStrap developers (ID: {}){} -- thank you!",
                            receipt.report_id, dup_note
                        ),
                    ),
                    false,
                    Instant::now(),
                ));
            }
            Err(err) => {
                self.refresh_crash_reports_cache(true);
                self.status_msg = Some((err, true, Instant::now()));
            }
        }
    }

    pub(in crate::ui) fn start_submit_crash_report_to_developers(
        &mut self,
        ctx: &egui::Context,
        report: &CrashReport,
    ) {
        if self
            .qol
            .crash_submit_active
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::SeqCst,
            )
            .is_err()
        {
            return;
        }
        let local_id = report.id.clone();
        self.qol.crash_submit_target_id = Some(local_id.clone());
        let mut cloned = report.clone();
        let active_flag = std::sync::Arc::clone(&self.qol.crash_submit_active);
        let result_slot = std::sync::Arc::clone(&self.qol.crash_submit_result);
        let ctx_clone = ctx.clone();
        std::thread::spawn(move || {
            let _guard = crate::ui::app::ResetBoolOnDrop(active_flag);
            let res = CrashReportManager::submit_report_to_developers(&mut cloned);
            if let Ok(mut g) = result_slot.lock() {
                *g = Some((local_id, res));
            }
            ctx_clone.request_repaint();
        });
    }

    pub(in crate::ui) fn open_github_crash_issue(
        &mut self,
        ui: &mut egui::Ui,
        report: &CrashReport,
    ) {
        let ui_lang = effective_language(&self.config);
        let full_md = report.format_markdown();
        ui.output_mut(|o| o.copied_text = full_md);
        let (url, compacted) = report.build_github_issue_url(&self.config.github_repo);
        if !crate::launcher::gpu_driver::is_test_harness_active() {
            let _ = open::that(&url);
        }
        let msg = if compacted {
            tr_str(
                ui_lang,
                "Opened pre-filled GitHub Issue & copied the full untruncated crash report to clipboard (paste if needed).",
            )
        } else {
            tr_str(
                ui_lang,
                "Opened pre-filled GitHub Issue & copied crash report to clipboard!",
            )
        };
        self.status_msg = Some((msg.to_string(), false, Instant::now()));
    }

    /// Shows a compact dismissible banner on the Dashboard whenever an unread crash report
    /// was captured for Roblox Player, Roblox Studio, or an OxideStrap panic.
    pub(in crate::ui) fn render_dashboard_unread_crash_banner(&mut self, ui: &mut egui::Ui) {
        self.poll_crash_submit_result();
        if self
            .state
            .last_unread_crash_report_id
            .as_deref()
            .map_or(true, |id| id.trim().is_empty())
        {
            return;
        }
        self.refresh_crash_reports_cache(false);
        let Some(report_idx) = self
            .state
            .last_unread_crash_report_id
            .as_deref()
            .and_then(|uid| self.qol.cached_crash_reports.0.iter().position(|r| r.id == uid))
        else {
            return;
        };

        let ui_lang = effective_language(&self.config);
        let palette = ThemePalette::for_config(&self.config);
        let is_sending = self
            .qol
            .crash_submit_active
            .load(std::sync::atomic::Ordering::SeqCst);
        let mut do_send_devs = false;
        let mut do_view = false;
        let mut do_github = false;
        let mut do_copy = false;
        let mut do_dismiss = false;

        {
            let report = &self.qol.cached_crash_reports.0[report_idx];
            StyleManager::card_frame(&palette)
                .stroke(egui::Stroke::new(
                    1.3_f32,
                    egui::Color32::from_rgb(235, 95, 95),
                ))
                .show(ui, |ui| {
                    let warn_red = egui::Color32::from_rgb(255, 130, 125);
                    ui.horizontal_wrapped(|ui| {
                        let (icon_rect, _) =
                            ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                        if ui.is_rect_visible(icon_rect) {
                            paint_ui_icon(ui.painter(), icon_rect, UiIcon::Warning, warn_red);
                        }
                        ui.label(
                            egui::RichText::new(tr_owned(
                                ui_lang,
                                &format!(
                                    "Crash Report Captured ({}): {} ({})",
                                    report.target.display_name(),
                                    report.crash_reason,
                                    report.exit_code_hex
                                ),
                            ))
                            .strong()
                            .size(12.5)
                            .color(warn_red),
                        );
                    });
                    ui.add_space(3.0);
                    ui.label(
                        egui::RichText::new(tr_owned(
                            ui_lang,
                            &format!("Probable Cause: {}", report.probable_cause),
                        ))
                        .size(11.0)
                        .color(palette.text_primary),
                    );
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        let sent_green = egui::Color32::from_rgb(100, 245, 165);
                        if let Some(ref sent_id) = report.uploaded_report_id {
                            let (chk_rect, _) = ui
                                .allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                            if ui.is_rect_visible(chk_rect) {
                                paint_ui_icon(ui.painter(), chk_rect, UiIcon::Check, sent_green);
                            }
                            ui.colored_label(
                                sent_green,
                                egui::RichText::new(tr_owned(
                                    ui_lang,
                                    &format!("Sent to Developers: {}", sent_id),
                                ))
                                .strong(),
                            );
                        } else {
                            let send_label = if is_sending {
                                tr_str(ui_lang, "Sending Report...")
                            } else {
                                tr_str(ui_lang, "Send Report to Developers")
                            };
                            if ui
                                .add_enabled_ui(!is_sending, |ui| {
                                    icon_button_colored(
                                        ui,
                                        UiIcon::Sync,
                                        sent_green,
                                        send_label,
                                        sent_green,
                                    )
                                })
                                .inner
                                .on_hover_text(tr_str(
                                    ui_lang,
                                    "Sends this privacy-redacted crash report straight to OxideStrap's developer inbox in 1 click -- no GitHub account required!",
                                ))
                                .clicked()
                            {
                                do_send_devs = true;
                            }
                        }
                        if icon_button(
                            ui,
                            &palette,
                            UiIcon::BugReport,
                            tr_str(ui_lang, "View Crash Report"),
                        )
                        .clicked()
                        {
                            do_view = true;
                        }
                        if icon_button(
                            ui,
                            &palette,
                            UiIcon::ExternalLink,
                            tr_str(ui_lang, "Report on GitHub"),
                        )
                        .on_hover_text(tr_str(
                            ui_lang,
                            "Opens a pre-filled GitHub Issue on AndrewPoke1232/oxidestrap",
                        ))
                        .clicked()
                        {
                            do_github = true;
                        }
                        if icon_button(
                            ui,
                            &palette,
                            UiIcon::Code,
                            tr_str(ui_lang, "Copy Report"),
                        )
                        .clicked()
                        {
                            do_copy = true;
                        }
                        if icon_button_colored(
                            ui,
                            UiIcon::Close,
                            palette.text_muted,
                            tr_str(ui_lang, "Dismiss"),
                            palette.text_primary,
                        )
                        .clicked()
                        {
                            do_dismiss = true;
                        }
                    });
                });
        }
        ui.add_space(8.0);

        if do_send_devs {
            let report = self.qol.cached_crash_reports.0[report_idx].clone();
            self.start_submit_crash_report_to_developers(ui.ctx(), &report);
        } else if do_github {
            let report = self.qol.cached_crash_reports.0[report_idx].clone();
            self.open_github_crash_issue(ui, &report);
            self.mark_unread_crash_report_cleared();
        } else if do_view {
            let report_id = self.qol.cached_crash_reports.0[report_idx].id.clone();
            self.qol.selected_crash_report_id = Some(report_id);
            self.qol.dev_console_show_crash_reports = true;
            self.current_tab = ActiveTab::DeveloperConsole;
            self.mark_unread_crash_report_cleared();
        } else if do_copy {
            let md = self.qol.cached_crash_reports.0[report_idx].format_markdown();
            ui.output_mut(|o| o.copied_text = md);
            self.status_msg = Some((
                tr_str(
                    ui_lang,
                    "Copied sanitized crash report (Markdown) to clipboard!",
                )
                .to_string(),
                false,
                Instant::now(),
            ));
        } else if do_dismiss {
            self.mark_unread_crash_report_cleared();
        }
    }

    pub(in crate::ui) fn render_crash_reports_view(&mut self, ui: &mut egui::Ui) {
        self.poll_crash_submit_result();
        self.refresh_crash_reports_cache(false);

        let ui_lang = effective_language(&self.config);
        let palette = ThemePalette::for_config(&self.config);

        // Crash Reporting Preferences (consolidated from Integrations alongside Crash Reports)
        StyleManager::card_frame(&palette).show(ui, |ui| {
            icon_heading(
                ui,
                &palette,
                UiIcon::Settings,
                tr_str(ui_lang, "Crash Reporting Preferences"),
            );
            ui.add_space(3.0);
            if ui
                .checkbox(
                    &mut self.config.enable_crash_reports,
                    tr_str(
                        ui_lang,
                        "Automatic Crash Reports (Roblox Player, Studio & OxideStrap Panics)",
                    ),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Saves privacy-redacted local crash reports (exit code, FastFlags, hardware, Crashpad dump metadata, and log tail) with 1-click Send Report to Developers -- works even when RobloxCrashHandler.exe is disabled.",
                ))
                .changed()
            {
                self.save_config_if_autosave();
            }
            if ui
                .add_enabled(
                    self.config.enable_crash_reports,
                    egui::Checkbox::new(
                        &mut self.config.auto_send_crash_reports,
                        tr_str(
                            ui_lang,
                            "Auto-Send Crash Reports to OxideStrap Developers (No Account Needed)",
                        ),
                    ),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Enabled by default: automatically sends privacy-redacted crash reports (Roblox Player, Studio, and OxideStrap crashes) to OxideStrap's developer inbox so crashes get fixed faster. Turn this off anytime here -- no account required, and all usernames, paths, cookies, and tokens are stripped.",
                ))
                .changed()
            {
                self.save_config_if_autosave();
            }
        });
        ui.add_space(6.0);

        // Top toolbar
        StyleManager::card_frame(&palette).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if icon_button(ui, &palette, UiIcon::Refresh, tr_str(ui_lang, "Refresh")).clicked()
                {
                    self.refresh_crash_reports_cache(true);
                }
                if icon_button(
                    ui,
                    &palette,
                    UiIcon::BugReport,
                    tr_str(ui_lang, "Capture Player Snapshot"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Immediately snapshot the latest Roblox Player log, FastFlags, Crash Doctor status, and hardware info",
                ))
                .clicked()
                {
                    match CrashReportManager::capture_manual_snapshot(
                        CrashTarget::RobloxPlayer,
                        &self.config,
                    ) {
                        Ok(rep) => {
                            self.qol.selected_crash_report_id = Some(rep.id.clone());
                            self.refresh_crash_reports_cache(true);
                            self.status_msg = Some((
                                tr_owned(
                                    ui_lang,
                                    &format!("Saved Roblox Player diagnostic snapshot ({})", rep.id),
                                ),
                                false,
                                Instant::now(),
                            ));
                        }
                        Err(e) => self.status_msg = Some((e, true, Instant::now())),
                    }
                }
                if icon_button(
                    ui,
                    &palette,
                    UiIcon::BugReport,
                    tr_str(ui_lang, "Capture Studio Snapshot"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Immediately snapshot the latest Roblox Studio log, Studio FastFlags, and hardware info",
                ))
                .clicked()
                {
                    match CrashReportManager::capture_manual_snapshot(
                        CrashTarget::RobloxStudio,
                        &self.config,
                    ) {
                        Ok(rep) => {
                            self.qol.selected_crash_report_id = Some(rep.id.clone());
                            self.refresh_crash_reports_cache(true);
                            self.status_msg = Some((
                                tr_owned(
                                    ui_lang,
                                    &format!("Saved Roblox Studio diagnostic snapshot ({})", rep.id),
                                ),
                                false,
                                Instant::now(),
                            ));
                        }
                        Err(e) => self.status_msg = Some((e, true, Instant::now())),
                    }
                }
                if icon_button(
                    ui,
                    &palette,
                    UiIcon::FolderClean,
                    tr_str(ui_lang, "Open Reports Folder"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Open %LocalAppData%\\OxideStrap\\crash_reports in File Explorer",
                ))
                .clicked()
                {
                    let dir = Paths::crash_reports_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    if !crate::launcher::gpu_driver::is_test_harness_active() {
                        let _ = open::that(&dir);
                    }
                }
                let toolbar_report_count = self.qol.cached_crash_reports.0.len();
                if toolbar_report_count > 0
                    && icon_button_colored(
                        ui,
                        UiIcon::Trash,
                        egui::Color32::from_rgb(255, 115, 115),
                        &tr_owned(ui_lang, &format!("Clear All ({})", toolbar_report_count)),
                        palette.text_primary,
                    )
                    .on_hover_text(tr_str(
                        ui_lang,
                        "Delete all locally saved crash report JSON files",
                    ))
                    .clicked()
                {
                    let n = CrashReportManager::clear_all_reports();
                    self.mark_unread_crash_report_cleared();
                    self.qol.selected_crash_report_id = None;
                    self.refresh_crash_reports_cache(true);
                    self.status_msg = Some((
                        tr_owned(ui_lang, &format!("Cleared {} saved crash report(s).", n)),
                        false,
                        Instant::now(),
                    ));
                }
            });
            ui.add_space(3.0);
            ui.label(
                egui::RichText::new(tr_str(
                    ui_lang,
                    "Automatic crash capture covers Roblox Player, Roblox Studio, and OxideStrap panics (even if RobloxCrashHandler.exe is disabled). All usernames, cookies, and auth tickets are redacted before saving or submitting.",
                ))
                .size(10.5)
                .color(palette.text_muted),
            );
        });

        ui.add_space(8.0);

        if self.qol.cached_crash_reports.0.is_empty() {
            StyleManager::card_frame(&palette).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let (chk_rect, _) =
                        ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    let ok_green = egui::Color32::from_rgb(130, 230, 165);
                    if ui.is_rect_visible(chk_rect) {
                        paint_ui_icon(ui.painter(), chk_rect, UiIcon::Check, ok_green);
                    }
                    ui.label(
                        egui::RichText::new(tr_str(ui_lang, "No crash reports captured yet."))
                            .strong()
                            .size(13.0)
                            .color(ok_green),
                    );
                });
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(tr_str(
                        ui_lang,
                        "Whenever Roblox Player, Roblox Studio, or OxideStrap crashes unexpectedly, OxideStrap will automatically save a redacted report here so you can inspect it or submit it to GitHub in one click. You can also click Capture Player/Studio Snapshot above anytime after a freeze.",
                    ))
                    .size(11.0)
                    .color(palette.text_muted),
                );
            });
            return;
        }

        // Report selector list (borrows cached_crash_reports directly with zero Vec<CrashReport> clone)
        let total_reports = self.qol.cached_crash_reports.0.len();
        ui.label(
            egui::RichText::new(tr_owned(
                ui_lang,
                &format!("Saved Crash Reports ({} / 25 max):", total_reports),
            ))
            .strong()
            .size(12.0)
            .color(palette.title_color),
        );
        ui.add_space(4.0);

        let mut clicked_report_id: Option<String> = None;
        {
            let selected_id_ref = self.qol.selected_crash_report_id.as_deref();
            egui::ScrollArea::vertical()
                .id_salt("crash_reports_list_scroll")
                .max_height(155.0)
                .show(ui, |ui| {
                    for rep in &self.qol.cached_crash_reports.0 {
                        let selected = selected_id_ref == Some(rep.id.as_str());
                        let badge_color = match rep.target {
                            CrashTarget::RobloxPlayer => egui::Color32::from_rgb(85, 235, 145),
                            CrashTarget::RobloxStudio => palette.accent_primary,
                            CrashTarget::OxideStrap => palette.accent_secondary,
                        };
                        let tag = if rep.is_manual_snapshot {
                            tr_str(ui_lang, "SNAPSHOT")
                        } else {
                            tr_str(ui_lang, "CRASH")
                        };
                        let status_tag = if rep.uploaded_report_id.is_some() {
                            "[Sent]"
                        } else if rep.auto_send_eligible && !rep.is_manual_snapshot {
                            "[Queued]"
                        } else {
                            "[Local]"
                        };
                        let ts_short: String = rep.captured_at_utc.chars().take(19).collect();
                        let row_label = format!(
                            "{} {} | {} | {} | {} | {}",
                            status_tag,
                            rep.target.display_name(),
                            rep.exit_code_hex,
                            rep.crash_reason,
                            tag,
                            ts_short,
                        );
                        let full_hover = format!(
                            "{} ({})\nStatus: {}\nExit Code: {} ({})\nReason: {}\nCaptured: {} UTC",
                            rep.target.display_name(),
                            tag,
                            status_tag,
                            rep.exit_code_hex,
                            rep.exit_code_name,
                            rep.crash_reason,
                            ts_short,
                        );
                        let row_w = ui.available_width().max(120.0);
                        let btn = egui::Button::new(
                            egui::RichText::new(row_label)
                                .size(11.0)
                                .monospace()
                                .color(if selected {
                                    palette.title_color
                                } else {
                                    badge_color
                                }),
                        )
                        .wrap_mode(egui::TextWrapMode::Truncate)
                        .fill(if selected {
                            palette.selection_fill
                        } else {
                            palette.input_bg
                        })
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            if selected {
                                palette.selection_stroke
                            } else {
                                palette.card_border
                            },
                        ))
                        .min_size(egui::vec2(row_w, 24.0));
                        if ui
                            .add_sized(egui::vec2(row_w, 24.0), btn)
                            .on_hover_text(full_hover)
                            .clicked()
                        {
                            clicked_report_id = Some(rep.id.clone());
                        }
                    }
                });
        }
        if let Some(clicked_id) = clicked_report_id {
            if self.state.last_unread_crash_report_id.as_deref() == Some(clicked_id.as_str()) {
                self.mark_unread_crash_report_cleared();
            }
            self.qol.selected_crash_report_id = Some(clicked_id);
        }

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);

        let selected_idx = self
            .qol
            .selected_crash_report_id
            .as_deref()
            .and_then(|id| self.qol.cached_crash_reports.0.iter().position(|r| r.id == id))
            .unwrap_or(0);
        if selected_idx >= self.qol.cached_crash_reports.0.len() {
            return;
        }

        let is_sending = self
            .qol
            .crash_submit_active
            .load(std::sync::atomic::Ordering::SeqCst);
        let mut do_send_devs = false;
        let mut do_github = false;
        let mut do_copy = false;
        let mut do_open_file = false;
        let mut do_delete = false;

        {
            let report = &self.qol.cached_crash_reports.0[selected_idx];

            // Selected report actions header
            ui.horizontal_wrapped(|ui| {
                let sent_green = egui::Color32::from_rgb(100, 245, 165);
                if let Some(ref sent_id) = report.uploaded_report_id {
                    let (chk_rect, _) =
                        ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    if ui.is_rect_visible(chk_rect) {
                        paint_ui_icon(ui.painter(), chk_rect, UiIcon::Check, sent_green);
                    }
                    ui.colored_label(
                        sent_green,
                        egui::RichText::new(tr_owned(
                            ui_lang,
                            &format!("Sent to Developers: {}", sent_id),
                        ))
                        .strong()
                        .size(12.0),
                    );
                } else {
                    let send_label = if is_sending {
                        tr_str(ui_lang, "Sending Report to Developers...")
                    } else {
                        tr_str(
                            ui_lang,
                            "Send Report to Developers (1-Click, No Account Needed)",
                        )
                    };
                    if ui
                        .add_enabled_ui(!is_sending, |ui| {
                            icon_button_colored(ui, UiIcon::Sync, sent_green, send_label, sent_green)
                        })
                        .inner
                        .on_hover_text(tr_str(
                            ui_lang,
                            "Sends this redacted crash report directly to OxideStrap's developer inbox (no GitHub login or copy-pasting needed; protected by anti-spam Proof-of-Work and double redaction)",
                        ))
                        .clicked()
                    {
                        do_send_devs = true;
                    }
                }
                if icon_button(
                    ui,
                    &palette,
                    UiIcon::ExternalLink,
                    tr_str(ui_lang, "Open Pre-Filled GitHub Issue"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Opens github.com/AndrewPoke1232/oxidestrap/issues/new pre-filled with this redacted crash report and copies the complete Markdown report to your clipboard",
                ))
                .clicked()
                {
                    do_github = true;
                }
                if icon_button(
                    ui,
                    &palette,
                    UiIcon::Code,
                    tr_str(ui_lang, "Copy Full Report (Markdown)"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Copy complete redacted crash report to clipboard for pasting into chat or GitHub",
                ))
                .clicked()
                {
                    do_copy = true;
                }
                if icon_button(
                    ui,
                    &palette,
                    UiIcon::ExternalLink,
                    tr_str(ui_lang, "Open JSON File"),
                )
                .clicked()
                {
                    do_open_file = true;
                }
                if icon_button_colored(
                    ui,
                    UiIcon::Trash,
                    egui::Color32::from_rgb(255, 115, 115),
                    tr_str(ui_lang, "Delete Report"),
                    palette.text_primary,
                )
                .clicked()
                {
                    do_delete = true;
                }
            });

            if report.uploaded_report_id.is_none()
                && report.auto_send_eligible
                && !report.is_manual_snapshot
            {
                ui.add_space(3.0);
                let queue_status = if let Some(ref err) = report.last_upload_error {
                    if self.config.auto_send_crash_reports {
                        format!(
                            "Queued for automatic retry (attempts: {}): {}",
                            report.upload_attempts, err
                        )
                    } else {
                        format!(
                            "Last auto-send attempt failed (attempts: {}): {} (auto-send is off).",
                            report.upload_attempts, err
                        )
                    }
                } else if !self.config.auto_send_crash_reports {
                    "Queued locally (auto-send is currently off; click Send Report to Developers above to submit manually).".to_string()
                } else if report.upload_attempts > 0 {
                    format!(
                        "Queued for automatic retry (attempts: {}).",
                        report.upload_attempts
                    )
                } else {
                    "Queued for automatic submission to OxideStrap developers (retries automatically on startup, or click Send now).".to_string()
                };
                ui.label(
                    egui::RichText::new(queue_status)
                        .size(10.5)
                        .color(palette.text_muted),
                );
            }

            ui.add_space(6.0);

            // Detailed structured view
            egui::ScrollArea::vertical()
                .id_salt("crash_report_detail_scroll")
                .show(ui, |ui| {
                    StyleManager::inset_frame(&palette)
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            egui::Color32::from_rgb(210, 95, 95),
                        ))
                        .show(ui, |ui| {
                            let warn_red = egui::Color32::from_rgb(255, 145, 130);
                            ui.horizontal_wrapped(|ui| {
                                let (icon_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(14.0, 14.0),
                                    egui::Sense::hover(),
                                );
                                if ui.is_rect_visible(icon_rect) {
                                    paint_ui_icon(
                                        ui.painter(),
                                        icon_rect,
                                        UiIcon::Warning,
                                        warn_red,
                                    );
                                }
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} - {} ({})",
                                        report.target.display_name(),
                                        report.crash_reason,
                                        report.exit_code_hex
                                    ))
                                    .strong()
                                    .size(12.5)
                                    .color(warn_red),
                                );
                            });
                            ui.add_space(3.0);
                            ui.label(
                                egui::RichText::new(tr_owned(
                                    ui_lang,
                                    &format!("Probable Cause: {}", report.probable_cause),
                                ))
                                .size(11.5)
                                .color(egui::Color32::from_rgb(255, 215, 160)),
                            );
                        });

                    ui.add_space(6.0);
                    let mut meta_rows: Vec<(&str, String)> = vec![
                        (tr_str(ui_lang, "Report ID:"), report.id.clone()),
                        (
                            tr_str(ui_lang, "Captured (UTC):"),
                            report.captured_at_utc.clone(),
                        ),
                        (
                            tr_str(ui_lang, "Exit Code:"),
                            format!("{} ({})", report.exit_code_hex, report.exit_code_name),
                        ),
                    ];
                    if let Some(secs) = report.session_duration_secs {
                        meta_rows.push((tr_str(ui_lang, "Session Uptime:"), format!("{}s", secs)));
                    }
                    meta_rows.push((
                        tr_str(ui_lang, "OxideStrap / Roblox:"),
                        format!(
                            "OxideStrap v{} | Roblox: {} | Safe Mode: {}",
                            report.oxidestrap_version,
                            report.roblox_version.as_deref().unwrap_or("N/A"),
                            report.safe_mode
                        ),
                    ));
                    if report.place_id.is_some() || report.job_id.is_some() {
                        meta_rows.push((
                            tr_str(ui_lang, "Experience:"),
                            format!(
                                "PlaceId={} | JobId={}",
                                report
                                    .place_id
                                    .map(|p| p.to_string())
                                    .unwrap_or_else(|| "N/A".to_string()),
                                report.job_id.as_deref().unwrap_or("N/A")
                            ),
                        ));
                    }
                    meta_rows.push((
                        tr_str(ui_lang, "OS / Hardware:"),
                        format!("{} | {}", report.os_version, report.hardware_summary),
                    ));
                    meta_rows.push((
                        tr_str(ui_lang, "CPU / GPU SDKs:"),
                        format!(
                            "{} | {}",
                            report.cpu_pinning_strategy, report.vendor_gpu_sdks
                        ),
                    ));
                    meta_rows.push((
                        tr_str(ui_lang, "Renderer / FPS:"),
                        format!(
                            "{} | {} FPS | Boost: {}",
                            report.rendering_api,
                            report.target_fps,
                            report.active_network_boost.as_deref().unwrap_or("None")
                        ),
                    ));
                    if let Some(ref lf) = report.log_file_name {
                        meta_rows.push((tr_str(ui_lang, "Matched Log:"), lf.clone()));
                    }
                    if !report.crash_dumps_detected.is_empty() {
                        meta_rows.push((
                            tr_str(ui_lang, "Crashpad Dumps:"),
                            report.crash_dumps_detected.join(", "),
                        ));
                    }

                    let meta_avail = ui.available_width();
                    if meta_avail < 460.0 {
                        for (lbl, val) in &meta_rows {
                            ui.strong(*lbl);
                            ui.add(
                                egui::Label::new(egui::RichText::new(val).monospace()).wrap(),
                            );
                            ui.add_space(3.0);
                        }
                    } else {
                        let val_w = (meta_avail - 148.0).max(160.0);
                        egui::Grid::new("crash_report_meta_grid")
                            .num_columns(2)
                            .spacing([14.0, 4.0])
                            .show(ui, |ui| {
                                for (lbl, val) in &meta_rows {
                                    ui.strong(*lbl);
                                    ui.allocate_ui(egui::vec2(val_w, 0.0), |ui| {
                                        ui.set_max_width(val_w);
                                        ui.add(
                                            egui::Label::new(egui::RichText::new(val).monospace())
                                                .wrap(),
                                        );
                                    });
                                    ui.end_row();
                                }
                            });
                    }

                    if let Some(ref msg) = report.panic_message {
                        ui.add_space(8.0);
                        ui.collapsing(
                            tr_str(ui_lang, "OxideStrap Panic Details & Backtrace"),
                            |ui| {
                                if let Some(ref loc) = report.panic_location {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(tr_owned(
                                                ui_lang,
                                                &format!("Location: {}", loc),
                                            ))
                                            .monospace(),
                                        )
                                        .wrap(),
                                    );
                                }
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(tr_owned(
                                            ui_lang,
                                            &format!("Message: {}", msg),
                                        ))
                                        .monospace(),
                                    )
                                    .wrap(),
                                );
                                if let Some(ref bt) = report.panic_backtrace {
                                    ui.add_space(4.0);
                                    let mut bt_view = bt.clone();
                                    ui.add(
                                        egui::TextEdit::multiline(&mut bt_view)
                                            .font(egui::TextStyle::Monospace)
                                            .desired_rows(10)
                                            .desired_width(f32::INFINITY)
                                            .interactive(false),
                                    );
                                }
                            },
                        );
                    }

                    if !report.crash_doctor_issues.is_empty() {
                        ui.add_space(6.0);
                        ui.collapsing(
                            tr_owned(
                                ui_lang,
                                &format!(
                                    "Crash Doctor Warnings ({})",
                                    report.crash_doctor_issues.len()
                                ),
                            ),
                            |ui| {
                                for issue in &report.crash_doctor_issues {
                                    ui.colored_label(
                                        egui::Color32::from_rgb(255, 195, 110),
                                        format!("* {}", issue),
                                    );
                                }
                            },
                        );
                    }

                    if !report.error_highlights.is_empty() {
                        ui.add_space(6.0);
                        egui::CollapsingHeader::new(tr_owned(
                            ui_lang,
                            &format!(
                                "Key Error & Crash Lines ({})",
                                report.error_highlights.len()
                            ),
                        ))
                        .default_open(true)
                        .show(ui, |ui| {
                            let mut text = report.error_highlights.join("\n");
                            ui.add(
                                egui::TextEdit::multiline(&mut text)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_rows(8)
                                    .desired_width(f32::INFINITY)
                                    .interactive(false),
                            );
                        });
                    }

                    if !report.active_fastflags.is_empty() {
                        ui.add_space(6.0);
                        ui.collapsing(
                            tr_owned(
                                ui_lang,
                                &format!(
                                    "Active FastFlags Snapshot ({})",
                                    report.active_fastflags_count
                                ),
                            ),
                            |ui| {
                                let mut json_text =
                                    serde_json::to_string_pretty(&report.active_fastflags)
                                        .unwrap_or_default();
                                ui.add(
                                    egui::TextEdit::multiline(&mut json_text)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_rows(8)
                                        .desired_width(f32::INFINITY)
                                        .interactive(false),
                                );
                            },
                        );
                    }

                    if !report.sanitized_log_tail.is_empty() {
                        ui.add_space(6.0);
                        ui.collapsing(
                            tr_owned(
                                ui_lang,
                                &format!(
                                    "Sanitized Session Log Tail ({} lines)",
                                    report.sanitized_log_tail.len()
                                ),
                            ),
                            |ui| {
                                let mut tail_text = report.sanitized_log_tail.join("\n");
                                ui.add(
                                    egui::TextEdit::multiline(&mut tail_text)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_rows(12)
                                        .desired_width(f32::INFINITY)
                                        .interactive(false),
                                );
                            },
                        );
                    }
                });
        }

        if do_send_devs {
            let report = self.qol.cached_crash_reports.0[selected_idx].clone();
            self.start_submit_crash_report_to_developers(ui.ctx(), &report);
        } else if do_github {
            let report = self.qol.cached_crash_reports.0[selected_idx].clone();
            self.open_github_crash_issue(ui, &report);
        } else if do_copy {
            let md = self.qol.cached_crash_reports.0[selected_idx].format_markdown();
            ui.output_mut(|o| o.copied_text = md);
            self.status_msg = Some((
                tr_str(
                    ui_lang,
                    "Copied full sanitized crash report (Markdown) to clipboard!",
                )
                .to_string(),
                false,
                Instant::now(),
            ));
        } else if do_open_file {
            if let Some(p) = CrashReportManager::report_file_path(
                &self.qol.cached_crash_reports.0[selected_idx].id,
            ) {
                if !crate::launcher::gpu_driver::is_test_harness_active() {
                    let _ = open::that(&p);
                }
            }
        } else if do_delete {
            let del_id = self.qol.cached_crash_reports.0[selected_idx].id.clone();
            let _ = CrashReportManager::delete_report(&del_id);
            if self.state.last_unread_crash_report_id.as_deref() == Some(del_id.as_str()) {
                self.mark_unread_crash_report_cleared();
            }
            self.qol.selected_crash_report_id = None;
            self.refresh_crash_reports_cache(true);
            self.status_msg = Some((
                tr_owned(
                    ui_lang,
                    &format!("Deleted crash report '{}'.", del_id),
                ),
                false,
                Instant::now(),
            ));
        }
    }
}
