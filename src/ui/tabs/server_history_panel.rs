use std::path::PathBuf;
use std::time::Instant;

use eframe::egui;

use crate::config::{AppState, ServerHistoryEntry, ServerHistorySort};
use crate::launcher::server_tracker::ServerTracker;
use crate::ui::app::MainWindow;

pub fn sort_and_filter_server_history<'a>(
    entries: &'a [ServerHistoryEntry],
    state: &AppState,
    query: &str,
    sort: ServerHistorySort,
    hide_ip: bool,
) -> Vec<&'a ServerHistoryEntry> {
    let q = query.trim().to_ascii_lowercase();
    let mut filtered: Vec<&'a ServerHistoryEntry> = entries
        .iter()
        .filter(|entry| {
            if q.is_empty() {
                return true;
            }
            let game = entry.display_game_name().to_ascii_lowercase();
            let loc = entry.location.to_ascii_lowercase();
            let user = entry
                .username
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase();
            let note = state
                .get_server_note(entry)
                .unwrap_or("")
                .to_ascii_lowercase();
            let place = entry.place_id.map(|p| p.to_string()).unwrap_or_default();
            let ip_ok = !hide_ip && entry.server_ip.to_ascii_lowercase().contains(&q);
            game.contains(&q)
                || loc.contains(&q)
                || user.contains(&q)
                || note.contains(&q)
                || place.contains(&q)
                || ip_ok
        })
        .collect();

    match sort {
        ServerHistorySort::FavoritesFirst => {
            filtered.sort_by(|a, b| {
                let fa = state.is_server_favorite(a);
                let fb = state.is_server_favorite(b);
                fb.cmp(&fa).then_with(|| b.timestamp.cmp(&a.timestamp))
            });
        }
        ServerHistorySort::Newest => {
            filtered.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        }
        ServerHistorySort::LowestPing => {
            filtered.sort_by(|a, b| {
                let pa = a.ping_ms.unwrap_or(u32::MAX);
                let pb = b.ping_ms.unwrap_or(u32::MAX);
                pa.cmp(&pb).then_with(|| b.timestamp.cmp(&a.timestamp))
            });
        }
    }

    filtered
}

pub fn format_duration_compact(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{}h {:02}m {:02}s", h, m, s)
    } else if m > 0 {
        format!("{}m {:02}s", m, s)
    } else {
        format!("{}s", s)
    }
}

impl MainWindow {
    pub(in crate::ui) fn cached_session_uptime_text(&mut self, pid: u32) -> Option<String> {
        if pid == 0 || crate::launcher::gpu_driver::is_test_harness_active() {
            return None;
        }
        let start_opt = *self.qol.pid_start_secs.entry(pid).or_insert_with(|| {
            crate::rpc::discord::DiscordRpc::get_process_creation_time(pid)
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
        });
        let start_secs = start_opt?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs();
        Some(format_duration_compact(now.saturating_sub(start_secs)))
    }

    pub(in crate::ui) fn render_recent_servers_panel(&mut self, ui: &mut egui::Ui) {
        ui.group(|ui| {
            let history_len = self.state.server_history.len();
            let all_keys: Vec<String> = self
                .state
                .server_history
                .iter()
                .map(|e| e.entry_key())
                .collect();
            self.selected_server_history
                .retain(|k| all_keys.contains(k));
            let selected_count = self.selected_server_history.len();

            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "Recent Game Servers (Server History: {})",
                        history_len
                    ))
                    .strong()
                    .size(13.0),
                );
                ui.colored_label(
                    egui::Color32::from_rgb(95, 210, 255),
                    egui::RichText::new("| Live Ping, Favorites & Notes").size(11.0),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !self.state.server_history.is_empty() {
                        if ui
                            .small_button("Clear All")
                            .on_hover_text("Remove all recorded servers from history")
                            .clicked()
                        {
                            self.state.clear_server_history();
                            self.selected_server_history.clear();
                            self.status_msg = Some((
                                "Game server history cleared.".to_string(),
                                false,
                                Instant::now(),
                            ));
                        }

                        if !self.state.favorite_servers.is_empty()
                            && ui
                                .small_button("Clear Unstarred")
                                .on_hover_text("Clear recent servers while preserving all Starred favorites")
                                .clicked()
                        {
                            let removed = self.state.clear_unstarred_server_history();
                            self.selected_server_history.clear();
                            self.status_msg = Some((
                                format!("Cleared {} unstarred server(s); favorites preserved.", removed),
                                false,
                                Instant::now(),
                            ));
                        }

                        if selected_count > 0 {
                            let del_sel_btn = egui::Button::new(
                                egui::RichText::new(format!("[X] Delete Selected ({})", selected_count))
                                    .size(11.0)
                                    .strong()
                                    .color(egui::Color32::from_rgb(255, 110, 110)),
                            );
                            if ui
                                .add(del_sel_btn)
                                .on_hover_text("Delete all checked game servers from history")
                                .clicked()
                            {
                                let keys_to_remove = self.selected_server_history.clone();
                                let removed_n =
                                    self.state.remove_selected_server_history(&keys_to_remove);
                                self.selected_server_history.clear();
                                self.status_msg = Some((
                                    format!(
                                        "Deleted {} selected game server(s) from history.",
                                        removed_n
                                    ),
                                    false,
                                    Instant::now(),
                                ));
                            }

                            if ui.small_button("Deselect").clicked() {
                                self.selected_server_history.clear();
                            }
                        }

                        if selected_count < history_len && ui.small_button("Select All").clicked() {
                            for k in &all_keys {
                                self.selected_server_history.insert(k.clone());
                            }
                        }

                        let probing = self
                            .history_probe_active
                            .load(std::sync::atomic::Ordering::SeqCst);
                        let probe_label = if probing { "Probing..." } else { "Refresh Ping" };
                        if ui
                            .add_enabled(
                                !probing,
                                egui::Button::new(egui::RichText::new(probe_label).size(11.0)),
                            )
                            .on_hover_text(
                                "Probe all recent servers now for live ping (ms) and remove any closed servers",
                            )
                            .clicked()
                        {
                            self.spawn_server_history_probe();
                        }
                    }
                });
            });

            if !self.state.server_history.is_empty() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Search / Sort:").size(11.0).weak());
                    let search_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.qol.history_search)
                            .hint_text("Filter by game, region, username, note, or Place ID...")
                            .desired_width(245.0),
                    );
                    if self.qol.focus_tab_search_requested {
                        search_resp.request_focus();
                        self.qol.focus_tab_search_requested = false;
                    }
                    if !self.qol.history_search.is_empty() && ui.small_button("Clear").clicked() {
                        self.qol.history_search.clear();
                    }

                    ui.separator();
                    for sort_mode in [
                        ServerHistorySort::FavoritesFirst,
                        ServerHistorySort::Newest,
                        ServerHistorySort::LowestPing,
                    ] {
                        if ui
                            .selectable_label(self.qol.history_sort == sort_mode, sort_mode.label())
                            .clicked()
                        {
                            self.qol.history_sort = sort_mode;
                        }
                    }
                });
            }

            // Closed-Server Auto-Removal Notification Banner
            if !self.removed_closed_servers_log.is_empty() {
                ui.add_space(4.0);
                let mut clear_notices = false;
                egui::Frame::none()
                    .fill(egui::Color32::from_rgb(44, 26, 20))
                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(190, 95, 55)))
                    .rounding(5.0)
                    .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new("[Auto-Removed Closed Server]")
                                    .strong()
                                    .size(11.0)
                                    .color(egui::Color32::from_rgb(255, 185, 95)),
                            );
                            if let Some((latest_msg, _)) = self.removed_closed_servers_log.last() {
                                ui.label(
                                    egui::RichText::new(latest_msg)
                                        .size(11.0)
                                        .color(egui::Color32::from_rgb(240, 215, 195)),
                                );
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("Dismiss").clicked() {
                                        clear_notices = true;
                                    }
                                },
                            );
                        });
                    });
                if clear_notices {
                    for (msg, _) in self.removed_closed_servers_log.drain(..) {
                        self.dismissed_closed_server_notices.insert(msg);
                    }
                    self.state.dismiss_auto_removed_server_notice();
                    self.state_disk_cache = None;
                }
            }

            ui.add_space(6.0);

            if self.state.server_history.is_empty() {
                ui.colored_label(
                    egui::Color32::from_rgb(140, 145, 165),
                    "No active recent servers recorded. Join any Roblox experience and OxideStrap will automatically track its Experience Name, Location, Live Ping (ms), IP, and Instance ID here, and auto-remove servers once they close.",
                );
            } else {
                let now_secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();

                let visible_entries: Vec<ServerHistoryEntry> = sort_and_filter_server_history(
                    &self.state.server_history,
                    &self.state,
                    &self.qol.history_search,
                    self.qol.history_sort,
                    self.config.hide_server_ip,
                )
                .into_iter()
                .take(20)
                .cloned()
                .collect();

                let mut join_action: Option<(Option<u64>, Option<String>, String, String, u64)> =
                    None;
                let mut copy_link_action: Option<String> = None;
                let mut copy_ip_action: Option<String> = None;
                let mut web_place_action: Option<u64> = None;
                let mut remove_single_key: Option<String> = None;
                let mut toggle_fav_entry: Option<ServerHistoryEntry> = None;
                let mut save_note_action: Option<(ServerHistoryEntry, String)> = None;

                egui::ScrollArea::vertical()
                    .id_salt("server_history_scroll")
                    .max_height(245.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if visible_entries.is_empty() {
                            ui.weak("No servers match your current search filter.");
                            return;
                        }
                        for (idx, entry) in visible_entries.iter().enumerate() {
                            if idx > 0 {
                                ui.add_space(4.0);
                            }
                            let key = entry.entry_key();
                            let stable = entry.stable_id();
                            let mut is_checked = self.selected_server_history.contains(&key);
                            let is_fav = self.state.is_server_favorite(entry);
                            let note_text = self.state.get_server_note(entry).map(str::to_string);
                            let game_title = entry.display_game_name();

                            let age_secs = now_secs.saturating_sub(entry.timestamp);
                            let age_str = if age_secs < 60 {
                                "just now".to_string()
                            } else if age_secs < 3600 {
                                format!("{}m ago", age_secs / 60)
                            } else if age_secs < 86400 {
                                format!("{}h ago", age_secs / 3600)
                            } else {
                                format!("{}d ago", age_secs / 86400)
                            };

                            let card_bg = if is_checked {
                                egui::Color32::from_rgb(24, 34, 52)
                            } else if is_fav {
                                egui::Color32::from_rgb(24, 27, 40)
                            } else {
                                egui::Color32::from_rgb(18, 21, 30)
                            };
                            let card_stroke = if is_checked {
                                egui::Color32::from_rgb(0, 185, 245)
                            } else if is_fav {
                                egui::Color32::from_rgb(225, 180, 65)
                            } else {
                                egui::Color32::from_rgb(38, 44, 58)
                            };

                            egui::Frame::none()
                                .fill(card_bg)
                                .stroke(egui::Stroke::new(1.0_f32, card_stroke))
                                .rounding(6.0)
                                .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                                .show(ui, |ui| {
                                    // Row 1: Checkbox + Star + Experience Name + Region + Ping + Age + Username
                                    ui.horizontal_wrapped(|ui| {
                                        if ui
                                            .checkbox(&mut is_checked, "")
                                            .on_hover_text("Select this server entry for batch deletion")
                                            .changed()
                                        {
                                            if is_checked {
                                                self.selected_server_history.insert(key.clone());
                                            } else {
                                                self.selected_server_history.remove(&key);
                                            }
                                        }

                                        let star_lbl = if is_fav {
                                            egui::RichText::new("[*]")
                                                .strong()
                                                .color(egui::Color32::from_rgb(255, 215, 75))
                                        } else {
                                            egui::RichText::new("[ ]")
                                                .color(egui::Color32::from_rgb(140, 150, 175))
                                        };
                                        if ui
                                            .small_button(star_lbl)
                                            .on_hover_text(if is_fav {
                                                "Unstar favorite server"
                                            } else {
                                                "Star favorite server (pins above & protects from Clear Unstarred)"
                                            })
                                            .clicked()
                                        {
                                            toggle_fav_entry = Some(entry.clone());
                                        }

                                        ui.label(
                                            egui::RichText::new(&game_title)
                                                .strong()
                                                .size(12.5)
                                                .color(egui::Color32::from_rgb(240, 245, 255)),
                                        );
                                        ui.label("|");
                                        ui.colored_label(
                                            egui::Color32::from_rgb(0, 210, 255),
                                            egui::RichText::new(&entry.location).strong().size(12.0),
                                        );
                                        ui.label("|");

                                        if let Some(ping) = entry.ping_ms {
                                            let ping_color = if ping < 60 {
                                                egui::Color32::from_rgb(80, 225, 125)
                                            } else if ping < 120 {
                                                egui::Color32::from_rgb(255, 215, 0)
                                            } else {
                                                egui::Color32::from_rgb(255, 100, 100)
                                            };
                                            let (dot_rect, _) = ui.allocate_exact_size(
                                                egui::vec2(7.0, 7.0),
                                                egui::Sense::hover(),
                                            );
                                            ui.painter().circle_filled(dot_rect.center(), 3.2, ping_color);
                                            ui.colored_label(
                                                ping_color,
                                                egui::RichText::new(format!("{} ms", ping))
                                                    .size(11.5)
                                                    .strong(),
                                            );
                                        } else {
                                            ui.colored_label(
                                                egui::Color32::from_rgb(140, 150, 170),
                                                egui::RichText::new("Ping: Probing...").size(11.0),
                                            );
                                        }

                                        ui.label("|");
                                        ui.weak(age_str);
                                        if let Some(ref user) = entry.username {
                                            ui.label("|");
                                            ui.colored_label(
                                                egui::Color32::from_rgb(165, 220, 255),
                                                egui::RichText::new(format!("User: {}", user))
                                                    .size(11.0)
                                                    .strong(),
                                            );
                                        }
                                        if let Some(ref n) = note_text {
                                            ui.label("|");
                                            ui.colored_label(
                                                egui::Color32::from_rgb(255, 210, 105),
                                                egui::RichText::new(format!("Note: {}", n)).size(11.0),
                                            );
                                        }
                                    });

                                    // Inline custom note editor if active on this server
                                    if self.qol.editing_note_key.as_deref() == Some(stable.as_str()) {
                                        ui.add_space(3.0);
                                        ui.horizontal(|ui| {
                                            ui.add_space(22.0);
                                            let note_resp = ui.add(
                                                egui::TextEdit::singleline(&mut self.qol.editing_note_buf)
                                                    .hint_text("Custom server label (empty clears)...")
                                                    .desired_width(240.0),
                                            );
                                            let submit = note_resp.lost_focus()
                                                && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                            if ui.small_button("Save Note").clicked() || submit {
                                                save_note_action = Some((
                                                    entry.clone(),
                                                    self.qol.editing_note_buf.clone(),
                                                ));
                                                self.qol.editing_note_key = None;
                                            }
                                            if ui.small_button("Cancel").clicked()
                                                || ui.input(|i| i.key_pressed(egui::Key::Escape))
                                            {
                                                self.qol.editing_note_key = None;
                                            }
                                        });
                                    }

                                    ui.add_space(3.0);

                                    // Row 2: Metadata left + Actions right
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_space(22.0);
                                        let entry_ip_disp =
                                            ServerTracker::format_server_ip_display(
                                                &entry.server_ip,
                                                self.config.hide_server_ip,
                                            );
                                        ui.label(
                                            egui::RichText::new(format!("IP: {}", entry_ip_disp))
                                                .monospace()
                                                .size(10.5)
                                                .color(egui::Color32::from_rgb(175, 185, 205)),
                                        );
                                        if let Some(pid) = entry.place_id {
                                            ui.label("|");
                                            ui.weak(format!("Place ID: {}", pid));
                                        }
                                        if let Some(ref jid) = entry.job_id {
                                            let short_jid = if jid.len() > 12 {
                                                format!("{}...", &jid[..12])
                                            } else {
                                                jid.clone()
                                            };
                                            ui.label("|");
                                            ui.label(
                                                egui::RichText::new(format!("Job: {}", short_jid))
                                                    .size(10.0)
                                                    .weak(),
                                            )
                                            .on_hover_text(format!("Full Server Instance Job ID: {}", jid));
                                        }

                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let remove_btn = egui::Button::new(
                                                    egui::RichText::new("[X] Remove")
                                                        .size(11.0)
                                                        .color(egui::Color32::from_rgb(255, 115, 115)),
                                                );
                                                if ui
                                                    .add(remove_btn)
                                                    .on_hover_text("Remove this server from Recent Game Servers")
                                                    .clicked()
                                                {
                                                    remove_single_key = Some(key.clone());
                                                }

                                                ui.add_space(4.0);

                                                if ui
                                                    .button(egui::RichText::new("Note").size(11.0))
                                                    .on_hover_text("Add or edit a personal label for this server")
                                                    .clicked()
                                                {
                                                    self.qol.editing_note_key = Some(stable.clone());
                                                    self.qol.editing_note_buf =
                                                        note_text.clone().unwrap_or_default();
                                                }

                                                ui.add_space(4.0);

                                                if !self.config.hide_server_ip
                                                    && ui
                                                        .button(egui::RichText::new("Copy IP").size(11.0))
                                                        .on_hover_text("Copy server IP address to clipboard")
                                                        .clicked()
                                                {
                                                    copy_ip_action = Some(entry.server_ip.clone());
                                                }

                                                if let Some(pid) = entry.place_id {
                                                    ui.add_space(4.0);
                                                    if ui
                                                        .button(egui::RichText::new("Web Page").size(11.0))
                                                        .on_hover_text("Open experience page on roblox.com in browser")
                                                        .clicked()
                                                    {
                                                        web_place_action = Some(pid);
                                                    }
                                                }

                                                if let Some(pid) =
                                                    entry.place_id.or(self.state.last_place_id)
                                                {
                                                    ui.add_space(4.0);
                                                    let link = if let Some(ref jid) = entry.job_id {
                                                        format!(
                                                            "roblox://experiences/start?placeId={}&gameInstanceId={}",
                                                            pid, jid
                                                        )
                                                    } else {
                                                        format!(
                                                            "roblox://experiences/start?placeId={}",
                                                            pid
                                                        )
                                                    };
                                                    if ui
                                                        .button(egui::RichText::new("Copy Link").size(11.0))
                                                        .on_hover_text(
                                                            "Copy direct roblox:// server join link to clipboard",
                                                        )
                                                        .clicked()
                                                    {
                                                        copy_link_action = Some(link);
                                                    }
                                                }

                                                ui.add_space(4.0);

                                                let play_btn = egui::Button::new(
                                                    egui::RichText::new("[>] Join")
                                                        .size(11.5)
                                                        .strong()
                                                        .color(egui::Color32::from_rgb(90, 235, 155)),
                                                );
                                                let hover_info = match (entry.place_id, &entry.job_id) {
                                                    (Some(pid), Some(jid)) => format!(
                                                        "Launch Roblox directly into this server:\nExperience: {}\nPlace ID: {}\nJob ID: {}\nIP: {}",
                                                        game_title, pid, jid, entry_ip_disp
                                                    ),
                                                    (Some(pid), None) => format!(
                                                        "Launch Roblox into {} (Place ID: {}, Server IP: {})",
                                                        game_title, pid, entry_ip_disp
                                                    ),
                                                    _ => format!(
                                                        "Launch Roblox (LastPlaceId fallback for Server IP: {})",
                                                        entry_ip_disp
                                                    ),
                                                };
                                                if ui
                                                    .add(play_btn)
                                                    .on_hover_text(hover_info)
                                                    .clicked()
                                                {
                                                    join_action = Some((
                                                        entry.place_id.or(self.state.last_place_id),
                                                        entry
                                                            .job_id
                                                            .clone()
                                                            .or_else(|| self.state.last_job_id.clone()),
                                                        entry.location.clone(),
                                                        key.clone(),
                                                        entry.timestamp,
                                                    ));
                                                }
                                            },
                                        );
                                    });
                                });
                        }
                    });

                if let Some(fav_entry) = toggle_fav_entry {
                    let now_fav = self.state.toggle_server_favorite(&fav_entry);
                    self.state_disk_cache = None;
                    let msg = if now_fav {
                        format!("Starred favorite server: {}", fav_entry.display_game_name())
                    } else {
                        format!("Unstarred server: {}", fav_entry.display_game_name())
                    };
                    self.status_msg = Some((msg, false, Instant::now()));
                }

                if let Some((note_entry, new_note)) = save_note_action {
                    self.state.set_server_note(&note_entry, &new_note);
                    self.state_disk_cache = None;
                    self.status_msg = Some((
                        if new_note.trim().is_empty() {
                            "Removed custom server note.".to_string()
                        } else {
                            format!("Saved note for {}.", note_entry.display_game_name())
                        },
                        false,
                        Instant::now(),
                    ));
                }

                if let Some(rem_key) = remove_single_key {
                    self.selected_server_history.remove(&rem_key);
                    if let Some(removed_entry) = self.state.remove_server_history_by_key(&rem_key) {
                        self.status_msg = Some((
                            format!(
                                "Removed server {} ({}) from history.",
                                removed_entry.display_game_name(),
                                removed_entry.server_ip
                            ),
                            false,
                            Instant::now(),
                        ));
                    }
                }

                if let Some(ip_str) = copy_ip_action {
                    ui.output_mut(|o| o.copied_text = ip_str.clone());
                    self.status_msg = Some((
                        format!("Copied server IP {} to clipboard.", ip_str),
                        false,
                        Instant::now(),
                    ));
                }

                if let Some(pid) = web_place_action {
                    let url = format!("https://www.roblox.com/games/{}", pid);
                    let _ = open::that(&url);
                }

                if let Some(link) = copy_link_action {
                    ui.output_mut(|o| o.copied_text = link);
                    self.status_msg = Some((
                        "Server join link copied to clipboard!".to_string(),
                        false,
                        Instant::now(),
                    ));
                }

                if let Some((place_opt, job_opt, loc, entry_key, entry_ts)) = join_action {
                    let mut server_is_closed = false;
                    if let (Some(pid), Some(ref jid)) = (place_opt, &job_opt) {
                        if pid > 0 && !jid.is_empty() {
                            let api_closed = ServerTracker::is_job_closed_on_roblox_api(
                                pid, jid, entry_ts,
                            );
                            if api_closed == Some(true)
                                || (now_secs.saturating_sub(entry_ts) >= 12 * 3600
                                    && api_closed != Some(false))
                            {
                                server_is_closed = true;
                            }
                        }
                    }

                    if server_is_closed {
                        self.selected_server_history.remove(&entry_key);
                        if let Some(removed_entry) =
                            self.state.remove_server_history_by_key(&entry_key)
                        {
                            let desc = format!(
                                "{} ({} - {})",
                                removed_entry.display_game_name(),
                                removed_entry.server_ip,
                                removed_entry.location
                            );
                            let now = Instant::now();
                            self.removed_closed_servers_log.push((
                                format!("Closed server automatically removed: {}", desc),
                                now,
                            ));
                            self.status_msg = Some((
                                format!(
                                    "Server in {} has ended and was automatically removed.",
                                    loc
                                ),
                                true,
                                now,
                            ));
                        }
                    } else if let Some(pid) = place_opt {
                        let direct_link = if let Some(jid) = job_opt {
                            format!(
                                "roblox://experiences/start?placeId={}&gameInstanceId={}",
                                pid, jid
                            )
                        } else {
                            format!("roblox://experiences/start?placeId={}", pid)
                        };
                        let current_exe = std::env::current_exe()
                            .unwrap_or_else(|_| PathBuf::from("OxideStrap.exe"));
                        if std::process::Command::new(current_exe)
                            .arg(&direct_link)
                            .spawn()
                            .is_err()
                        {
                            let _ = open::that(&direct_link);
                        }
                        self.cached_roblox_running = true;
                        self.status_msg = Some((
                            format!("Joining server in {}...", loc),
                            false,
                            Instant::now(),
                        ));
                    } else {
                        self.launch_roblox();
                        self.status_msg = Some((
                            format!("Launching Roblox Client (Server {})...", loc),
                            false,
                            Instant::now(),
                        ));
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
    fn test_format_duration_compact_ranges() {
        assert_eq!(format_duration_compact(0), "0s");
        assert_eq!(format_duration_compact(42), "42s");
        assert_eq!(format_duration_compact(65), "1m 05s");
        assert_eq!(format_duration_compact(3661), "1h 01m 01s");
    }

    #[test]
    fn test_sort_and_filter_server_history_and_privacy_mask() {
        let mut state = AppState::default();
        let older_fav = ServerHistoryEntry {
            place_id: Some(1001),
            job_id: Some("job-a".to_string()),
            game_name: Some("Alpha Arena".to_string()),
            username: Some("player1".to_string()),
            server_ip: "128.116.10.50".to_string(),
            location: "Los Angeles, US".to_string(),
            ping_ms: Some(45),
            timestamp: 100,
        };
        let newer_low_ping = ServerHistoryEntry {
            place_id: Some(2002),
            job_id: Some("job-b".to_string()),
            game_name: Some("Beta Obby".to_string()),
            username: Some("player2".to_string()),
            server_ip: "128.116.20.99".to_string(),
            location: "Dallas, US".to_string(),
            ping_ms: Some(12),
            timestamp: 300,
        };
        let entries = vec![older_fav.clone(), newer_low_ping.clone()];
        state.toggle_server_favorite(&older_fav);
        state.set_server_note(&older_fav, "vip trading hub");

        let fav_first = sort_and_filter_server_history(
            &entries,
            &state,
            "",
            ServerHistorySort::FavoritesFirst,
            false,
        );
        assert_eq!(fav_first[0].stable_id(), older_fav.stable_id());

        let newest = sort_and_filter_server_history(
            &entries,
            &state,
            "",
            ServerHistorySort::Newest,
            false,
        );
        assert_eq!(newest[0].stable_id(), newer_low_ping.stable_id());

        let lowest_ping = sort_and_filter_server_history(
            &entries,
            &state,
            "",
            ServerHistorySort::LowestPing,
            false,
        );
        assert_eq!(lowest_ping[0].stable_id(), newer_low_ping.stable_id());

        // Search by custom note finds older_fav
        let by_note = sort_and_filter_server_history(
            &entries,
            &state,
            "trading hub",
            ServerHistorySort::FavoritesFirst,
            true,
        );
        assert_eq!(by_note.len(), 1);
        assert_eq!(by_note[0].stable_id(), older_fav.stable_id());

        // Privacy mask hides raw IP from text search
        let by_masked_ip = sort_and_filter_server_history(
            &entries,
            &state,
            "128.116.20.99",
            ServerHistorySort::Newest,
            true,
        );
        assert!(by_masked_ip.is_empty());
    }
}
