use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use eframe::egui;
use serde::Serialize;

use crate::config::{atomic_write_file_strict, AppState, ServerHistoryEntry, ServerHistorySort};
use crate::launcher::server_tracker::ServerTracker;
use crate::tray::TrayCompanion;
use crate::ui::app::MainWindow;
use crate::ui::i18n::{effective_language, tr, tr_owned, tr_str, UiKey};
use crate::ui::icons::{icon_only_button, icon_small_button, paint_ui_icon, UiIcon};
use crate::ui::overlay_hud::is_high_ping_alert;
use crate::ui::style::StyleManager;
use crate::ui::tabs::{
    pick_server_history_csv_save_file, pick_server_history_json_save_file,
};
use crate::ui::themes::ThemePalette;

pub const SERVER_HISTORY_PAGE_SIZE: usize = 20;

/// UTF-8 safe truncation for displayed Server Job IDs (never panics on multibyte chars).
pub(crate) fn truncate_job_id_display(jid: &str) -> String {
    if jid.chars().count() > 12 {
        let prefix: String = jid.chars().take(12).collect();
        format!("{}...", prefix)
    } else {
        jid.to_string()
    }
}

/// Resolves the `(place_id, job_id)` pair for joining a Recent Game Servers row.
/// Never mixes an entry's `place_id` with an unrelated `last_job_id` from a different place.
pub(crate) fn resolve_history_join_target(
    entry_place_id: Option<u64>,
    entry_job_id: Option<&str>,
    last_place_id: Option<u64>,
    last_job_id: Option<&str>,
) -> (Option<u64>, Option<String>) {
    match entry_place_id {
        Some(pid) => (Some(pid), entry_job_id.map(|s| s.to_string())),
        None => (
            last_place_id,
            entry_job_id.or(last_job_id).map(|s| s.to_string()),
        ),
    }
}

#[allow(dead_code)]
pub fn sort_and_filter_server_history<'a>(
    entries: &'a [ServerHistoryEntry],
    state: &AppState,
    query: &str,
    sort: ServerHistorySort,
    hide_ip: bool,
) -> Vec<&'a ServerHistoryEntry> {
    sort_and_filter_server_history_with_filters(entries, state, query, sort, hide_ip, false, None)
}

fn sort_and_filter_server_history_indices(
    entries: &[ServerHistoryEntry],
    state: &AppState,
    query: &str,
    sort: ServerHistorySort,
    hide_ip: bool,
    favorites_only: bool,
    max_ping_ms: Option<u32>,
) -> Vec<usize> {
    let q = query.trim().to_ascii_lowercase();
    let mut filtered: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter_map(|(idx, entry)| {
            if favorites_only && !state.is_server_favorite(entry) {
                return None;
            }
            if let Some(max_p) = max_ping_ms {
                if !entry.ping_ms.map_or(false, |p| p <= max_p) {
                    return None;
                }
            }
            if q.is_empty() {
                return Some(idx);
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
            if game.contains(&q)
                || loc.contains(&q)
                || user.contains(&q)
                || note.contains(&q)
                || place.contains(&q)
                || ip_ok
            {
                Some(idx)
            } else {
                None
            }
        })
        .collect();

    match sort {
        ServerHistorySort::FavoritesFirst => {
            filtered.sort_by(|&ai, &bi| {
                let a = &entries[ai];
                let b = &entries[bi];
                let fa = state.is_server_favorite(a);
                let fb = state.is_server_favorite(b);
                fb.cmp(&fa).then_with(|| b.timestamp.cmp(&a.timestamp))
            });
        }
        ServerHistorySort::Newest => {
            filtered.sort_by(|&ai, &bi| entries[bi].timestamp.cmp(&entries[ai].timestamp));
        }
        ServerHistorySort::LowestPing => {
            filtered.sort_by(|&ai, &bi| {
                let a = &entries[ai];
                let b = &entries[bi];
                let pa = a.ping_ms.unwrap_or(u32::MAX);
                let pb = b.ping_ms.unwrap_or(u32::MAX);
                pa.cmp(&pb).then_with(|| b.timestamp.cmp(&a.timestamp))
            });
        }
    }

    filtered
}

pub fn sort_and_filter_server_history_with_filters<'a>(
    entries: &'a [ServerHistoryEntry],
    state: &AppState,
    query: &str,
    sort: ServerHistorySort,
    hide_ip: bool,
    favorites_only: bool,
    max_ping_ms: Option<u32>,
) -> Vec<&'a ServerHistoryEntry> {
    sort_and_filter_server_history_indices(
        entries,
        state,
        query,
        sort,
        hide_ip,
        favorites_only,
        max_ping_ms,
    )
    .into_iter()
    .map(|idx| &entries[idx])
    .collect()
}

pub fn format_roblox_web_url(place_id: u64) -> String {
    format!("https://www.roblox.com/games/{}", place_id)
}

pub fn format_place_job_pair(place_id: u64, job_id: Option<&str>) -> String {
    match job_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(jid) => format!("{}:{}", place_id, jid),
        None => place_id.to_string(),
    }
}

pub fn escape_csv_field(field: &str) -> String {
    if field.contains(',') || field.contains('"') || field.contains('\n') || field.contains('\r') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

#[derive(Debug, Clone, Serialize)]
struct ExportedServerHistoryRow {
    place_id: Option<u64>,
    job_id: Option<String>,
    game_name: String,
    username: Option<String>,
    server_ip: String,
    location: String,
    ping_ms: Option<u32>,
    best_ping_ms: Option<u32>,
    visit_count: u32,
    timestamp: u64,
    favorite: bool,
    note: Option<String>,
    roblox_deep_link: Option<String>,
    roblox_web_url: Option<String>,
    place_job_pair: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct ExportedServerHistoryPayload {
    exported_at_unix: u64,
    favorites_only: bool,
    privacy_masked: bool,
    total_exported: usize,
    entries: Vec<ExportedServerHistoryRow>,
}

fn collect_export_rows(
    state: &AppState,
    favorites_only: bool,
    hide_ip: bool,
) -> Vec<ExportedServerHistoryRow> {
    state
        .server_history
        .iter()
        .filter(|e| !favorites_only || state.is_server_favorite(e))
        .map(|entry| {
            let pid_valid = entry.place_id.filter(|&p| p > 0);
            ExportedServerHistoryRow {
                place_id: entry.place_id,
                job_id: entry.job_id.clone(),
                game_name: entry.display_game_name(),
                username: entry.username.clone(),
                server_ip: ServerTracker::format_server_ip_display(&entry.server_ip, hide_ip),
                location: entry.location.clone(),
                ping_ms: entry.ping_ms,
                best_ping_ms: entry.best_ping_ms.or(entry.ping_ms),
                visit_count: entry.visit_count.max(1),
                timestamp: entry.timestamp,
                favorite: state.is_server_favorite(entry),
                note: state.get_server_note(entry).map(str::to_string),
                roblox_deep_link: pid_valid
                    .map(|pid| TrayCompanion::format_join_uri(pid, entry.job_id.as_deref())),
                roblox_web_url: pid_valid.map(format_roblox_web_url),
                place_job_pair: pid_valid
                    .map(|pid| format_place_job_pair(pid, entry.job_id.as_deref())),
            }
        })
        .collect()
}

pub fn export_server_history_json(
    state: &AppState,
    favorites_only: bool,
    hide_ip: bool,
) -> Result<String, String> {
    let entries = collect_export_rows(state, favorites_only, hide_ip);
    let payload = ExportedServerHistoryPayload {
        exported_at_unix: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        favorites_only,
        privacy_masked: hide_ip,
        total_exported: entries.len(),
        entries,
    };
    serde_json::to_string_pretty(&payload)
        .map_err(|e| format!("Failed to serialize server history JSON: {}", e))
}

pub fn export_server_history_csv(
    state: &AppState,
    favorites_only: bool,
    hide_ip: bool,
) -> String {
    let rows = collect_export_rows(state, favorites_only, hide_ip);
    let mut lines = Vec::with_capacity(rows.len() + 1);
    lines.push(
        "game_name,place_id,job_id,location,server_ip,ping_ms,best_ping_ms,visit_count,favorite,note,username,timestamp,roblox_deep_link,roblox_web_url,place_job_pair"
            .to_string(),
    );
    for r in rows {
        let fields = [
            escape_csv_field(&r.game_name),
            escape_csv_field(&r.place_id.map(|p| p.to_string()).unwrap_or_default()),
            escape_csv_field(r.job_id.as_deref().unwrap_or("")),
            escape_csv_field(&r.location),
            escape_csv_field(&r.server_ip),
            escape_csv_field(&r.ping_ms.map(|p| p.to_string()).unwrap_or_default()),
            escape_csv_field(&r.best_ping_ms.map(|p| p.to_string()).unwrap_or_default()),
            escape_csv_field(&r.visit_count.to_string()),
            escape_csv_field(if r.favorite { "true" } else { "false" }),
            escape_csv_field(r.note.as_deref().unwrap_or("")),
            escape_csv_field(r.username.as_deref().unwrap_or("")),
            escape_csv_field(&r.timestamp.to_string()),
            escape_csv_field(r.roblox_deep_link.as_deref().unwrap_or("")),
            escape_csv_field(r.roblox_web_url.as_deref().unwrap_or("")),
            escape_csv_field(r.place_job_pair.as_deref().unwrap_or("")),
        ];
        lines.push(fields.join(","));
    }
    let mut out = lines.join("\r\n");
    out.push_str("\r\n");
    out
}

pub fn export_server_history_to_file(
    path: &Path,
    state: &AppState,
    favorites_only: bool,
    hide_ip: bool,
    as_csv: bool,
) -> Result<usize, String> {
    let count = state
        .server_history
        .iter()
        .filter(|e| !favorites_only || state.is_server_favorite(e))
        .count();
    let content = if as_csv {
        export_server_history_csv(state, favorites_only, hide_ip)
    } else {
        export_server_history_json(state, favorites_only, hide_ip)?
    };
    atomic_write_file_strict(path, &content)
        .map_err(|e| format!("Failed to write server history export: {}", e))?;
    Ok(count)
}

#[allow(dead_code)]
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
    #[allow(dead_code)]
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

    pub(in crate::ui) fn poll_history_join_check_result(&mut self) {
        let completed = self
            .qol
            .history_join_check_result
            .try_lock()
            .ok()
            .and_then(|mut g| g.take());
        if let Some((place_opt, job_opt, loc, entry_key, server_is_closed)) = completed {
            self.finish_history_server_join(
                place_opt,
                job_opt,
                loc,
                entry_key,
                server_is_closed,
            );
        }
    }

    fn finish_history_server_join(
        &mut self,
        place_opt: Option<u64>,
        job_opt: Option<String>,
        loc: String,
        entry_key: String,
        server_is_closed: bool,
    ) {
        let ui_lang = effective_language(&self.config);
        if server_is_closed {
            self.selected_server_history.remove(&entry_key);
            if let Some(removed_entry) = self.state.remove_server_history_by_key(&entry_key) {
                self.state_disk_cache = None;
                self.user_mutated_state = true;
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
                    tr_owned(
                        ui_lang,
                        &format!(
                            "Server in {} has ended and was automatically removed.",
                            loc
                        ),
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
            let mut cmd = std::process::Command::new(current_exe);
            cmd.arg(&direct_link);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0000_0020); // NORMAL_PRIORITY_CLASS
            }
            if cmd.spawn().is_err() {
                let _ = open::that(&direct_link);
            }
            self.cached_roblox_running = true;
            self.status_msg = Some((
                tr_owned(ui_lang, &format!("Joining server in {}...", loc)),
                false,
                Instant::now(),
            ));
        } else {
            self.launch_roblox();
            self.status_msg = Some((
                tr_owned(
                    ui_lang,
                    &format!("Launching Roblox Client (Server {})...", loc),
                ),
                false,
                Instant::now(),
            ));
        }
    }

    pub(in crate::ui) fn render_recent_servers_panel(&mut self, ui: &mut egui::Ui) {
        self.poll_history_join_check_result();
        let ui_lang = effective_language(&self.config);
        let palette = ThemePalette::for_config(&self.config);
        StyleManager::card_frame(&palette).show(ui, |ui| {
            let history_len = self.state.server_history.len();
            if !self.selected_server_history.is_empty() {
                let valid_keys: HashSet<String> = self
                    .state
                    .server_history
                    .iter()
                    .map(|e| e.entry_key())
                    .collect();
                self.selected_server_history
                    .retain(|k| valid_keys.contains(k));
            }
            let selected_count = self.selected_server_history.len();

            ui.horizontal_wrapped(|ui| {
                let (hdr_icon_rect, _) =
                    ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                if ui.is_rect_visible(hdr_icon_rect) {
                    paint_ui_icon(
                        ui.painter(),
                        hdr_icon_rect,
                        UiIcon::History,
                        palette.accent_primary,
                    );
                }
                ui.label(
                    egui::RichText::new(tr_owned(
                        ui_lang,
                        &format!("Recent Game Servers ({})", history_len),
                    ))
                    .strong()
                    .size(13.5)
                    .color(palette.accent_primary),
                );
                ui.colored_label(
                    palette.accent_secondary,
                    egui::RichText::new(tr_str(ui_lang, "| Live Ping, Favorites & Notes"))
                        .size(11.0),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !self.state.server_history.is_empty() {
                        if ui
                            .small_button(tr_str(ui_lang, "Clear All"))
                            .on_hover_text(tr_str(
                                ui_lang,
                                "Remove all recorded servers from history",
                            ))
                            .clicked()
                        {
                            self.state.clear_server_history();
                            self.state_disk_cache = None;
                            self.user_mutated_state = true;
                            self.selected_server_history.clear();
                            self.status_msg = Some((
                                tr_str(ui_lang, "Game server history cleared.").to_string(),
                                false,
                                Instant::now(),
                            ));
                        }

                        if !self.state.favorite_servers.is_empty()
                            && ui
                                .small_button(tr_str(ui_lang, "Clear Unstarred"))
                                .on_hover_text(tr_str(
                                    ui_lang,
                                    "Clear recent servers while preserving all Starred favorites",
                                ))
                                .clicked()
                        {
                            let removed = self.state.clear_unstarred_server_history();
                            self.state_disk_cache = None;
                            self.user_mutated_state = true;
                            self.selected_server_history.clear();
                            self.status_msg = Some((
                                tr_owned(
                                    ui_lang,
                                    &format!(
                                        "Cleared {} unstarred server(s); favorites preserved.",
                                        removed
                                    ),
                                ),
                                false,
                                Instant::now(),
                            ));
                        }

                        if selected_count > 0 {
                            let del_sel_lbl = tr_owned(
                                ui_lang,
                                &format!("Delete Selected ({})", selected_count),
                            );
                            if icon_small_button(
                                ui,
                                UiIcon::Trash,
                                egui::Color32::from_rgb(255, 110, 110),
                                &del_sel_lbl,
                            )
                            .on_hover_text(tr_str(
                                ui_lang,
                                "Delete all checked game servers from history",
                            ))
                            .clicked()
                            {
                                let keys_to_remove = self.selected_server_history.clone();
                                let removed_n =
                                    self.state.remove_selected_server_history(&keys_to_remove);
                                self.state_disk_cache = None;
                                self.user_mutated_state = true;
                                self.selected_server_history.clear();
                                self.status_msg = Some((
                                    tr_owned(
                                        ui_lang,
                                        &format!(
                                            "Deleted {} selected game server(s) from history.",
                                            removed_n
                                        ),
                                    ),
                                    false,
                                    Instant::now(),
                                ));
                            }

                            if ui.small_button(tr_str(ui_lang, "Deselect")).clicked() {
                                self.selected_server_history.clear();
                            }
                        }

                        if selected_count < history_len
                            && ui.small_button(tr_str(ui_lang, "Select All")).clicked()
                        {
                            for e in &self.state.server_history {
                                self.selected_server_history.insert(e.entry_key());
                            }
                        }

                        let probing = self
                            .history_probe_active
                            .load(std::sync::atomic::Ordering::SeqCst);
                        let probe_label = if probing {
                            tr_str(ui_lang, "Probing...")
                        } else {
                            tr_str(ui_lang, "Refresh Ping")
                        };
                        if ui
                            .add_enabled_ui(!probing, |ui| {
                                icon_small_button(
                                    ui,
                                    UiIcon::Refresh,
                                    palette.accent_primary,
                                    probe_label,
                                )
                            })
                            .inner
                            .on_hover_text(tr_str(
                                ui_lang,
                                "Probe all recent servers now for live ping (ms) and remove any closed servers",
                            ))
                            .clicked()
                        {
                            self.spawn_server_history_probe();
                        }

                        if ui
                            .small_button(tr_str(ui_lang, "Export CSV..."))
                            .on_hover_text(tr_str(
                                ui_lang,
                                "Export full or favorites server history as RFC 4180 CSV",
                            ))
                            .clicked()
                        {
                            if let Some(path) = pick_server_history_csv_save_file(
                                self.qol.history_export_favorites_only,
                            ) {
                                match export_server_history_to_file(
                                    &path,
                                    &self.state,
                                    self.qol.history_export_favorites_only,
                                    self.config.hide_server_ip,
                                    true,
                                ) {
                                    Ok(n) => {
                                        self.status_msg = Some((
                                            tr_owned(
                                                ui_lang,
                                                &format!(
                                                    "Exported {} server(s) to CSV: {:?}",
                                                    n, path
                                                ),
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
                        }

                        if ui
                            .small_button(tr_str(ui_lang, "Export JSON..."))
                            .on_hover_text(tr_str(
                                ui_lang,
                                "Export full or favorites server history as JSON",
                            ))
                            .clicked()
                        {
                            if let Some(path) = pick_server_history_json_save_file(
                                self.qol.history_export_favorites_only,
                            ) {
                                match export_server_history_to_file(
                                    &path,
                                    &self.state,
                                    self.qol.history_export_favorites_only,
                                    self.config.hide_server_ip,
                                    false,
                                ) {
                                    Ok(n) => {
                                        self.status_msg = Some((
                                            tr_owned(
                                                ui_lang,
                                                &format!(
                                                    "Exported {} server(s) to JSON: {:?}",
                                                    n, path
                                                ),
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
                        }

                        let scope_lbl = if self.qol.history_export_favorites_only {
                            tr_str(ui_lang, "Export: Favorites")
                        } else {
                            tr_str(ui_lang, "Export: All")
                        };
                        if ui
                            .selectable_label(self.qol.history_export_favorites_only, scope_lbl)
                            .on_hover_text(tr_str(
                                ui_lang,
                                "Toggle export scope between All servers and Favorites Only",
                            ))
                            .clicked()
                        {
                            self.qol.history_export_favorites_only =
                                !self.qol.history_export_favorites_only;
                        }
                    }
                });
            });

            if !self.state.server_history.is_empty() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(tr_str(ui_lang, "Search / Sort:"))
                            .size(11.0)
                            .color(palette.text_muted),
                    );
                    let search_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.qol.history_search)
                            .hint_text(tr_str(
                                ui_lang,
                                "Filter by game, region, username, note, or Place ID...",
                            ))
                            .desired_width(210.0),
                    );
                    if self.qol.focus_tab_search_requested {
                        search_resp.request_focus();
                        self.qol.focus_tab_search_requested = false;
                    }
                    if !self.qol.history_search.is_empty()
                        && ui.small_button(tr_str(ui_lang, "Clear")).clicked()
                    {
                        self.qol.history_search.clear();
                        self.qol.history_page = 0;
                    }

                    ui.separator();
                    for sort_mode in [
                        ServerHistorySort::FavoritesFirst,
                        ServerHistorySort::Newest,
                        ServerHistorySort::LowestPing,
                    ] {
                        if ui
                            .selectable_label(
                                self.qol.history_sort == sort_mode,
                                tr_str(ui_lang, sort_mode.label()),
                            )
                            .clicked()
                        {
                            self.qol.history_sort = sort_mode;
                            self.qol.history_page = 0;
                        }
                    }

                    ui.separator();
                    if ui
                        .selectable_label(
                            self.qol.history_favorites_only,
                            tr_str(ui_lang, "Favorites Only"),
                        )
                        .on_hover_text(tr_str(ui_lang, "Show only starred favorite servers"))
                        .clicked()
                    {
                        self.qol.history_favorites_only = !self.qol.history_favorites_only;
                        self.qol.history_page = 0;
                    }

                    ui.label(
                        egui::RichText::new(tr_str(ui_lang, "Max Ping (ms):"))
                            .size(11.0)
                            .color(palette.text_muted),
                    );
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.qol.history_max_ping_ms)
                                .hint_text("100")
                                .desired_width(54.0),
                        )
                        .changed()
                    {
                        self.qol.history_max_ping_ms.retain(|c| c.is_ascii_digit());
                        self.qol.history_page = 0;
                    }
                });
            }

            // Closed-Server Auto-Removal Notification Banner
            if !self.removed_closed_servers_log.is_empty() {
                ui.add_space(4.0);
                let mut clear_notices = false;
                let warn_amber = egui::Color32::from_rgb(255, 185, 95);
                StyleManager::inset_frame(&palette)
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        egui::Color32::from_rgb(205, 120, 60),
                    ))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            let (warn_rect, _) = ui.allocate_exact_size(
                                egui::vec2(13.0, 13.0),
                                egui::Sense::hover(),
                            );
                            if ui.is_rect_visible(warn_rect) {
                                paint_ui_icon(
                                    ui.painter(),
                                    warn_rect,
                                    UiIcon::Warning,
                                    warn_amber,
                                );
                            }
                            ui.label(
                                egui::RichText::new(tr_str(ui_lang, "Auto-Removed Closed Server"))
                                    .strong()
                                    .size(11.0)
                                    .color(warn_amber),
                            );
                            if let Some((latest_msg, _)) = self.removed_closed_servers_log.last() {
                                ui.label(
                                    egui::RichText::new(tr_owned(ui_lang, latest_msg))
                                        .size(11.0)
                                        .color(palette.text_primary),
                                );
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button(tr_str(ui_lang, "Dismiss")).clicked() {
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
                    palette.text_muted,
                    tr_str(
                        ui_lang,
                        "No active recent servers recorded. Join any Roblox experience and OxideStrap will automatically track its Experience Name, Location, Live Ping (ms), IP, and Instance ID here, and auto-remove servers once they close.",
                    ),
                );
            } else {
                let now_secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();

                let max_ping_filter = self
                    .qol
                    .history_max_ping_ms
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|&p| p > 0);
                let filtered_indices = sort_and_filter_server_history_indices(
                    &self.state.server_history,
                    &self.state,
                    &self.qol.history_search,
                    self.qol.history_sort,
                    self.config.hide_server_ip,
                    self.qol.history_favorites_only,
                    max_ping_filter,
                );

                let total_filtered = filtered_indices.len();
                let total_pages = if total_filtered == 0 {
                    1
                } else {
                    (total_filtered + SERVER_HISTORY_PAGE_SIZE - 1) / SERVER_HISTORY_PAGE_SIZE
                };
                if self.qol.history_page >= total_pages {
                    self.qol.history_page = total_pages.saturating_sub(1);
                }

                if total_filtered > SERVER_HISTORY_PAGE_SIZE {
                    ui.horizontal_wrapped(|ui| {
                        let show_all_lbl =
                            tr_owned(ui_lang, &format!("Show All ({})", total_filtered));
                        if ui
                            .selectable_label(self.qol.history_show_all, show_all_lbl)
                            .clicked()
                        {
                            self.qol.history_show_all = !self.qol.history_show_all;
                        }
                        if !self.qol.history_show_all {
                            ui.separator();
                            if ui
                                .add_enabled(
                                    self.qol.history_page > 0,
                                    egui::Button::new(tr_str(ui_lang, "Prev")).small(),
                                )
                                .clicked()
                            {
                                self.qol.history_page = self.qol.history_page.saturating_sub(1);
                            }
                            ui.weak(tr_owned(
                                ui_lang,
                                &format!("Page {} / {}", self.qol.history_page + 1, total_pages),
                            ));
                            if ui
                                .add_enabled(
                                    self.qol.history_page + 1 < total_pages,
                                    egui::Button::new(tr_str(ui_lang, "Next")).small(),
                                )
                                .clicked()
                            {
                                self.qol.history_page += 1;
                            }
                        }
                    });
                    ui.add_space(4.0);
                }

                let visible_indices: &[usize] = if self.qol.history_show_all {
                    &filtered_indices
                } else {
                    let start = self.qol.history_page * SERVER_HISTORY_PAGE_SIZE;
                    let end = (start + SERVER_HISTORY_PAGE_SIZE).min(total_filtered);
                    &filtered_indices[start..end]
                };

                let mut join_action: Option<(Option<u64>, Option<String>, String, String, u64)> =
                    None;
                let mut copy_link_action: Option<(String, String)> = None;
                let mut copy_ip_action: Option<String> = None;
                let mut web_place_action: Option<u64> = None;
                let mut remove_single_key: Option<String> = None;
                let mut toggle_fav_entry: Option<ServerHistoryEntry> = None;
                let mut save_note_action: Option<(ServerHistoryEntry, String)> = None;

                egui::ScrollArea::vertical()
                    .id_salt("server_history_scroll")
                    .max_height(245.0)
                    .auto_shrink([false, false])
                    .drag_to_scroll(false)
                    .show(ui, |ui| {
                        if visible_indices.is_empty() {
                            ui.weak(tr_str(
                                ui_lang,
                                "No servers match your current search filter.",
                            ));
                            return;
                        }
                        for (idx, &entry_idx) in visible_indices.iter().enumerate() {
                            if idx > 0 {
                                ui.add_space(4.0);
                            }
                            let entry = &self.state.server_history[entry_idx];
                            let key = entry.entry_key();
                            let stable = entry.stable_id();
                            let mut is_checked = self.selected_server_history.contains(&key);
                            let is_fav = self.state.is_server_favorite(entry);
                            let note_text = self.state.get_server_note(entry);
                            let game_title = entry.display_game_name();

                            let age_secs = now_secs.saturating_sub(entry.timestamp);
                            let age_str = if age_secs < 60 {
                                tr_str(ui_lang, "just now").to_string()
                            } else if age_secs < 3600 {
                                tr_owned(ui_lang, &format!("{}m ago", age_secs / 60))
                            } else if age_secs < 86400 {
                                tr_owned(ui_lang, &format!("{}h ago", age_secs / 3600))
                            } else {
                                tr_owned(ui_lang, &format!("{}d ago", age_secs / 86400))
                            };

                            let card_bg = if is_checked {
                                palette.button_hover_fill
                            } else if is_fav {
                                palette.hero_card_bg
                            } else {
                                palette.card_bg
                            };
                            let card_stroke = if is_checked {
                                palette.accent_primary
                            } else if is_fav {
                                egui::Color32::from_rgb(225, 180, 65)
                            } else {
                                palette.card_border
                            };

                            StyleManager::inset_frame(&palette)
                                .fill(card_bg)
                                .stroke(egui::Stroke::new(1.0_f32, card_stroke))
                                .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                                .show(ui, |ui| {
                                    // Row 1: Checkbox + Star + Experience Name + Region + Ping + Age + Username
                                    ui.horizontal_wrapped(|ui| {
                                        if ui
                                            .checkbox(&mut is_checked, "")
                                            .on_hover_text(tr_str(
                                                ui_lang,
                                                "Select this server entry for batch deletion",
                                            ))
                                            .changed()
                                        {
                                            if is_checked {
                                                self.selected_server_history.insert(key.clone());
                                            } else {
                                                self.selected_server_history.remove(&key);
                                            }
                                        }

                                        let (star_icon, star_color) = if is_fav {
                                            (
                                                UiIcon::StarFilled,
                                                egui::Color32::from_rgb(255, 215, 75),
                                            )
                                        } else {
                                            (UiIcon::StarOutline, palette.text_muted)
                                        };
                                        if icon_only_button(ui, star_icon, star_color, 20.0)
                                            .on_hover_text(if is_fav {
                                                tr_str(ui_lang, "Unstar favorite server")
                                            } else {
                                                tr_str(
                                                    ui_lang,
                                                    "Star favorite server (pins above & protects from Clear Unstarred)",
                                                )
                                            })
                                            .clicked()
                                        {
                                            toggle_fav_entry = Some(entry.clone());
                                        }

                                        ui.label(
                                            egui::RichText::new(&game_title)
                                                .strong()
                                                .size(12.5)
                                                .color(palette.title_color),
                                        );
                                        ui.label("|");
                                        ui.colored_label(
                                            palette.accent_primary,
                                            egui::RichText::new(&entry.location)
                                                .strong()
                                                .size(12.0),
                                        );
                                        ui.label("|");

                                        if let Some(ping) = entry.ping_ms {
                                            let high_ping = is_high_ping_alert(
                                                Some(ping),
                                                self.config.high_ping_alert_threshold_ms,
                                            );
                                            let ping_color = if high_ping {
                                                egui::Color32::from_rgb(255, 75, 75)
                                            } else if ping < 60 {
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
                                            ui.painter().circle_filled(
                                                dot_rect.center(),
                                                3.2,
                                                ping_color,
                                            );
                                            ui.colored_label(
                                                ping_color,
                                                egui::RichText::new(format!("{} ms", ping))
                                                    .size(11.5)
                                                    .strong(),
                                            );
                                            if high_ping {
                                                let warn_red = egui::Color32::from_rgb(255, 95, 95);
                                                let (warn_rect, _) = ui.allocate_exact_size(
                                                    egui::vec2(12.0, 12.0),
                                                    egui::Sense::hover(),
                                                );
                                                if ui.is_rect_visible(warn_rect) {
                                                    paint_ui_icon(
                                                        ui.painter(),
                                                        warn_rect,
                                                        UiIcon::Warning,
                                                        warn_red,
                                                    );
                                                }
                                                ui.colored_label(
                                                    warn_red,
                                                    egui::RichText::new(tr(
                                                        ui_lang,
                                                        UiKey::HudBadgeHighPing,
                                                    ))
                                                    .size(10.5)
                                                    .strong(),
                                                );
                                            }
                                        } else {
                                            let probing = self
                                                .history_probe_active
                                                .load(std::sync::atomic::Ordering::Relaxed);
                                            ui.colored_label(
                                                palette.text_muted,
                                                egui::RichText::new(if probing {
                                                    tr_str(ui_lang, "Ping: Probing...")
                                                } else {
                                                    tr_str(ui_lang, "Ping: N/A")
                                                })
                                                .size(11.0),
                                            );
                                        }

                                        ui.label("|");
                                        ui.weak(tr_owned(
                                            ui_lang,
                                            &format!("Visits: {}", entry.visit_count.max(1)),
                                        ));
                                        if let Some(best_p) = entry.best_ping_ms.or(entry.ping_ms) {
                                            ui.label("|");
                                            ui.weak(tr_owned(
                                                ui_lang,
                                                &format!("Best: {} ms", best_p),
                                            ));
                                        }

                                        ui.label("|");
                                        ui.weak(age_str);
                                        if let Some(ref user) = entry.username {
                                            ui.label("|");
                                            ui.colored_label(
                                                palette.accent_secondary,
                                                egui::RichText::new(tr_owned(
                                                    ui_lang,
                                                    &format!("User: {}", user),
                                                ))
                                                .size(11.0)
                                                .strong(),
                                            );
                                        }
                                        if let Some(n) = note_text {
                                            ui.label("|");
                                            ui.colored_label(
                                                egui::Color32::from_rgb(255, 210, 105),
                                                egui::RichText::new(tr_owned(
                                                    ui_lang,
                                                    &format!("Note: {}", n),
                                                ))
                                                .size(11.0),
                                            );
                                        }
                                    });

                                    // Inline custom note editor if active on this server
                                    if self.qol.editing_note_key.as_deref()
                                        == Some(stable.as_str())
                                    {
                                        ui.add_space(3.0);
                                        ui.horizontal(|ui| {
                                            ui.add_space(22.0);
                                            let note_resp = ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.qol.editing_note_buf,
                                                )
                                                .hint_text(tr_str(
                                                    ui_lang,
                                                    "Custom server label (empty clears)...",
                                                ))
                                                .desired_width(240.0),
                                            );
                                            let submit = note_resp.lost_focus()
                                                && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                            if ui
                                                .small_button(tr_str(ui_lang, "Save Note"))
                                                .clicked()
                                                || submit
                                            {
                                                save_note_action = Some((
                                                    entry.clone(),
                                                    self.qol.editing_note_buf.clone(),
                                                ));
                                                self.qol.editing_note_key = None;
                                            }
                                            if ui
                                                .small_button(tr_str(ui_lang, "Cancel"))
                                                .clicked()
                                                || ui.input(|i| i.key_pressed(egui::Key::Escape))
                                            {
                                                self.qol.editing_note_key = None;
                                            }
                                        });
                                    }

                                    ui.add_space(3.0);

                                    let entry_ip_disp = ServerTracker::format_server_ip_display(
                                        &entry.server_ip,
                                        self.config.hide_server_ip,
                                    );

                                    // Row 2: Metadata left
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_space(22.0);
                                        ui.label(
                                            egui::RichText::new(format!("IP: {}", entry_ip_disp))
                                                .monospace()
                                                .size(10.5)
                                                .color(palette.text_muted),
                                        );
                                        if let Some(pid) = entry.place_id {
                                            ui.label("|");
                                            ui.weak(tr_owned(
                                                ui_lang,
                                                &format!("Place ID: {}", pid),
                                            ));
                                        }
                                        if let Some(ref jid) = entry.job_id {
                                            let short_jid = truncate_job_id_display(jid);
                                            ui.label("|");
                                            ui.label(
                                                egui::RichText::new(format!("Job: {}", short_jid))
                                                    .size(10.0)
                                                    .color(palette.text_muted),
                                            )
                                            .on_hover_text(tr_owned(
                                                ui_lang,
                                                &format!("Full Server Instance Job ID: {}", jid),
                                            ));
                                        }
                                    });

                                    ui.add_space(3.0);

                                    // Row 3: Clean Action Buttons (non-overlapping with metadata row above)
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_space(22.0);

                                        let hover_info = match (entry.place_id, &entry.job_id) {
                                            (Some(pid), Some(jid)) => tr_owned(
                                                ui_lang,
                                                &format!(
                                                    "Launch Roblox directly into this server:\nExperience: {}\nPlace ID: {}\nJob ID: {}\nIP: {}",
                                                    game_title, pid, jid, entry_ip_disp
                                                ),
                                            ),
                                            (Some(pid), None) => tr_owned(
                                                ui_lang,
                                                &format!(
                                                    "Launch Roblox into {} (Place ID: {}, Server IP: {})",
                                                    game_title, pid, entry_ip_disp
                                                ),
                                            ),
                                            _ => tr_owned(
                                                ui_lang,
                                                &format!(
                                                    "Launch Roblox (LastPlaceId fallback for Server IP: {})",
                                                    entry_ip_disp
                                                ),
                                            ),
                                        };
                                        if icon_small_button(
                                            ui,
                                            UiIcon::Play,
                                            egui::Color32::from_rgb(90, 235, 155),
                                            tr_str(ui_lang, "Join"),
                                        )
                                        .on_hover_text(hover_info)
                                        .clicked()
                                        {
                                            let (target_place, target_job) =
                                                resolve_history_join_target(
                                                    entry.place_id,
                                                    entry.job_id.as_deref(),
                                                    self.state.last_place_id,
                                                    self.state.last_job_id.as_deref(),
                                                );
                                            join_action = Some((
                                                target_place,
                                                target_job,
                                                entry.location.clone(),
                                                key.clone(),
                                                entry.timestamp,
                                            ));
                                        }

                                        if let Some(pid) =
                                            entry.place_id.or(self.state.last_place_id)
                                        {
                                            let link = TrayCompanion::format_join_uri(
                                                pid,
                                                entry.job_id.as_deref(),
                                            );
                                            if icon_small_button(
                                                ui,
                                                UiIcon::Link,
                                                palette.accent_secondary,
                                                tr_str(ui_lang, "Copy Link"),
                                            )
                                            .on_hover_text(tr_str(
                                                ui_lang,
                                                "Copy direct roblox:// server join link to clipboard",
                                            ))
                                            .clicked()
                                            {
                                                copy_link_action = Some((
                                                    link,
                                                    tr_str(
                                                        ui_lang,
                                                        "Server join link copied to clipboard!",
                                                    )
                                                    .to_string(),
                                                ));
                                            }

                                            let web_url = format_roblox_web_url(pid);
                                            if ui
                                                .button(
                                                    egui::RichText::new(tr_str(
                                                        ui_lang,
                                                        "Copy Web URL",
                                                    ))
                                                    .size(11.0),
                                                )
                                                .on_hover_text(tr_str(
                                                    ui_lang,
                                                    "Copy https://www.roblox.com/games/... URL to clipboard",
                                                ))
                                                .clicked()
                                            {
                                                copy_link_action = Some((
                                                    web_url,
                                                    tr_str(
                                                        ui_lang,
                                                        "Roblox web URL copied to clipboard!",
                                                    )
                                                    .to_string(),
                                                ));
                                            }

                                            let pair = format_place_job_pair(
                                                pid,
                                                entry.job_id.as_deref(),
                                            );
                                            if ui
                                                .button(
                                                    egui::RichText::new(tr_str(
                                                        ui_lang,
                                                        "Copy placeId:jobId",
                                                    ))
                                                    .size(11.0),
                                                )
                                                .on_hover_text(tr_str(
                                                    ui_lang,
                                                    "Copy placeId:jobId quick-join token to clipboard",
                                                ))
                                                .clicked()
                                            {
                                                copy_link_action = Some((
                                                    pair,
                                                    tr_str(
                                                        ui_lang,
                                                        "Copied placeId:jobId to clipboard!",
                                                    )
                                                    .to_string(),
                                                ));
                                            }
                                        }

                                        if let Some(pid) = entry.place_id {
                                            if icon_small_button(
                                                ui,
                                                UiIcon::ExternalLink,
                                                palette.accent_secondary,
                                                tr_str(ui_lang, "Web Page"),
                                            )
                                            .on_hover_text(tr_str(
                                                ui_lang,
                                                "Open experience page on roblox.com in browser",
                                            ))
                                            .clicked()
                                            {
                                                web_place_action = Some(pid);
                                            }
                                        }

                                        if !self.config.hide_server_ip
                                            && ui
                                                .button(
                                                    egui::RichText::new(tr_str(ui_lang, "Copy IP"))
                                                        .size(11.0),
                                                )
                                                .on_hover_text(tr_str(
                                                    ui_lang,
                                                    "Copy server IP address to clipboard",
                                                ))
                                                .clicked()
                                        {
                                            copy_ip_action = Some(entry.server_ip.clone());
                                        }

                                        if icon_small_button(
                                            ui,
                                            UiIcon::Edit,
                                            palette.accent_secondary,
                                            tr_str(ui_lang, "Note"),
                                        )
                                        .on_hover_text(tr_str(
                                            ui_lang,
                                            "Add or edit a personal label for this server",
                                        ))
                                        .clicked()
                                        {
                                            self.qol.editing_note_key = Some(stable.clone());
                                            self.qol.editing_note_buf =
                                                note_text.unwrap_or_default().to_string();
                                        }

                                        if icon_only_button(
                                            ui,
                                            UiIcon::Close,
                                            egui::Color32::from_rgb(255, 115, 115),
                                            20.0,
                                        )
                                        .on_hover_text(tr_str(
                                            ui_lang,
                                            "Remove this server from Recent Game Servers",
                                        ))
                                        .clicked()
                                        {
                                            remove_single_key = Some(key.clone());
                                        }
                                    });
                                });
                        }
                    });

                if let Some(fav_entry) = toggle_fav_entry {
                    let now_fav = self.state.toggle_server_favorite(&fav_entry);
                    self.state_disk_cache = None;
                    self.user_mutated_state = true;
                    let msg = if now_fav {
                        tr_owned(
                            ui_lang,
                            &format!(
                                "Starred favorite server: {}",
                                fav_entry.display_game_name()
                            ),
                        )
                    } else {
                        tr_owned(
                            ui_lang,
                            &format!("Unstarred server: {}", fav_entry.display_game_name()),
                        )
                    };
                    self.status_msg = Some((msg, false, Instant::now()));
                }

                if let Some((note_entry, new_note)) = save_note_action {
                    self.state.set_server_note(&note_entry, &new_note);
                    self.state_disk_cache = None;
                    self.user_mutated_state = true;
                    self.status_msg = Some((
                        if new_note.trim().is_empty() {
                            tr_str(ui_lang, "Removed custom server note.").to_string()
                        } else {
                            tr_owned(
                                ui_lang,
                                &format!("Saved note for {}.", note_entry.display_game_name()),
                            )
                        },
                        false,
                        Instant::now(),
                    ));
                }

                if let Some(rem_key) = remove_single_key {
                    self.selected_server_history.remove(&rem_key);
                    if let Some(removed_entry) = self.state.remove_server_history_by_key(&rem_key) {
                        self.state_disk_cache = None;
                        self.user_mutated_state = true;
                        self.status_msg = Some((
                            tr_owned(
                                ui_lang,
                                &format!(
                                    "Removed server {} ({}) from history.",
                                    removed_entry.display_game_name(),
                                    removed_entry.server_ip
                                ),
                            ),
                            false,
                            Instant::now(),
                        ));
                    }
                }

                if let Some(ip_str) = copy_ip_action {
                    ui.output_mut(|o| o.copied_text = ip_str.clone());
                    self.status_msg = Some((
                        tr_owned(
                            ui_lang,
                            &format!("Copied server IP {} to clipboard.", ip_str),
                        ),
                        false,
                        Instant::now(),
                    ));
                }

                if let Some(pid) = web_place_action {
                    let url = format!("https://www.roblox.com/games/{}", pid);
                    let _ = open::that(&url);
                }

                if let Some((link, status_label)) = copy_link_action {
                    ui.output_mut(|o| o.copied_text = link);
                    self.status_msg = Some((status_label, false, Instant::now()));
                }

                if let Some((place_opt, job_opt, loc, entry_key, entry_ts)) = join_action {
                    let needs_api_check = !crate::launcher::gpu_driver::is_test_harness_active()
                        && matches!((place_opt, job_opt.as_deref()), (Some(pid), Some(jid)) if pid > 0 && !jid.is_empty());
                    if needs_api_check {
                        if self
                            .qol
                            .history_join_check_active
                            .compare_exchange(
                                false,
                                true,
                                std::sync::atomic::Ordering::SeqCst,
                                std::sync::atomic::Ordering::SeqCst,
                            )
                            .is_ok()
                        {
                            let active_flag =
                                std::sync::Arc::clone(&self.qol.history_join_check_active);
                            let result_slot =
                                std::sync::Arc::clone(&self.qol.history_join_check_result);
                            let ctx_clone = ui.ctx().clone();
                            let pid = place_opt.unwrap_or(0);
                            let jid = job_opt.clone().unwrap_or_default();
                            let loc_status = loc.clone();
                            self.status_msg = Some((
                                tr_owned(
                                    ui_lang,
                                    &format!("Checking server status in {}...", loc_status),
                                ),
                                false,
                                Instant::now(),
                            ));
                            std::thread::spawn(move || {
                                let _guard = crate::ui::app::ResetBoolOnDrop(active_flag);
                                let api_closed = ServerTracker::is_job_closed_on_roblox_api(
                                    pid, &jid, entry_ts,
                                );
                                let server_is_closed = api_closed == Some(true)
                                    || (now_secs.saturating_sub(entry_ts) >= 12 * 3600
                                        && api_closed != Some(false));
                                if let Ok(mut g) = result_slot.lock() {
                                    *g = Some((
                                        Some(pid),
                                        Some(jid),
                                        loc,
                                        entry_key,
                                        server_is_closed,
                                    ));
                                }
                                drop(_guard);
                                ctx_clone.request_repaint();
                            });
                        }
                    } else {
                        self.finish_history_server_join(
                            place_opt,
                            job_opt,
                            loc,
                            entry_key,
                            false,
                        );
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

    struct ServerHistoryDirGuard(std::path::PathBuf);
    impl ServerHistoryDirGuard {
        fn new(label: &str) -> Self {
            static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let dir = std::env::temp_dir().join(format!(
                "oxidestrap_sh_panel_{}_{}_{}",
                label,
                std::process::id(),
                seq
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            crate::config::Paths::set_test_oxidestrap_dir(Some(dir.clone()));
            Self(dir)
        }
    }
    impl Drop for ServerHistoryDirGuard {
        fn drop(&mut self) {
            crate::config::Paths::set_test_oxidestrap_dir(None);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn test_sort_and_filter_server_history_and_privacy_mask() {
        let _dir_guard = ServerHistoryDirGuard::new("sort_filter");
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
            visit_count: 1,
            best_ping_ms: Some(45),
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
            visit_count: 1,
            best_ping_ms: Some(12),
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

        // Favorites-Only & Max Ping filters
        let fav_low = sort_and_filter_server_history_with_filters(
            &entries,
            &state,
            "",
            ServerHistorySort::Newest,
            false,
            true,
            Some(45),
        );
        assert_eq!(fav_low.len(), 1);
        assert_eq!(fav_low[0].stable_id(), older_fav.stable_id());

        let fav_too_tight = sort_and_filter_server_history_with_filters(
            &entries,
            &state,
            "",
            ServerHistorySort::Newest,
            false,
            true,
            Some(40),
        );
        assert!(fav_too_tight.is_empty());
    }

    #[test]
    fn test_server_history_export_and_link_formatting() {
        let _dir_guard = ServerHistoryDirGuard::new("export_links");
        assert_eq!(
            format_roblox_web_url(1818),
            "https://www.roblox.com/games/1818"
        );
        assert_eq!(
            format_place_job_pair(1818, Some("job-99")),
            "1818:job-99"
        );
        assert_eq!(format_place_job_pair(1818, None), "1818");
        assert_eq!(escape_csv_field("plain"), "plain");
        assert_eq!(
            escape_csv_field("Anime, \"Pro\"\nLine"),
            "\"Anime, \"\"Pro\"\"\nLine\""
        );
        assert_eq!(escape_csv_field("=CMD|'calc'!A0"), "=CMD|'calc'!A0");

        let mut state = AppState::default();
        let fav = ServerHistoryEntry {
            place_id: Some(1818),
            job_id: Some("job-csv-1".to_string()),
            game_name: Some("Anime, \"Pro\" Arena".to_string()),
            username: Some("Tester".to_string()),
            server_ip: "203.0.113.42".to_string(),
            location: "Tokyo, Japan".to_string(),
            ping_ms: Some(33),
            timestamp: 1000,
            visit_count: 4,
            best_ping_ms: Some(19),
        };
        let non_fav = ServerHistoryEntry {
            place_id: Some(9999),
            job_id: Some("job-other".to_string()),
            game_name: Some("Other".to_string()),
            username: None,
            server_ip: "198.51.100.88".to_string(),
            location: "Dallas, US".to_string(),
            ping_ms: Some(77),
            timestamp: 900,
            visit_count: 1,
            best_ping_ms: Some(77),
        };
        state.favorite_servers.insert(fav.stable_id());
        state.set_server_note(&fav, "Note with \"quotes\", commas\nand newline");
        state.server_history = vec![fav, non_fav];

        let json_favs = export_server_history_json(&state, true, true).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json_favs).unwrap();
        assert_eq!(parsed["total_exported"], 1);
        assert_eq!(parsed["entries"][0]["visit_count"], 4);
        assert_eq!(parsed["entries"][0]["best_ping_ms"], 19);
        assert_eq!(
            parsed["entries"][0]["server_ip"],
            "[Hidden by Privacy Mode]"
        );

        let csv_favs = export_server_history_csv(&state, true, true);
        assert!(csv_favs.contains("\r\n"));
        assert!(csv_favs.contains("\"Anime, \"\"Pro\"\" Arena\""));
        assert!(csv_favs.contains("[Hidden by Privacy Mode]"));
        assert!(!csv_favs.contains("203.0.113.42"));
        assert!(!csv_favs.contains("198.51.100.88"));
    }

    #[test]
    fn test_truncate_job_id_display_is_utf8_safe() {
        assert_eq!(truncate_job_id_display("short-id"), "short-id");
        assert_eq!(truncate_job_id_display("123456789012"), "123456789012");
        assert_eq!(truncate_job_id_display("1234567890123"), "123456789012...");
        // Multibyte Japanese + emoji strings where byte index 12 lands mid-codepoint
        let jp = "日本語テストサーバー識別子ロング";
        let truncated = truncate_job_id_display(jp);
        assert_eq!(truncated, "日本語テストサーバー識別...");
        let emojis = "🚀🎮🔥🌟🎯💎🏆🌈🎵🎉🎈🎁🔮";
        let truncated_emoji = truncate_job_id_display(emojis);
        assert_eq!(truncated_emoji, "🚀🎮🔥🌟🎯💎🏆🌈🎵🎉🎈🎁...");
    }

    #[test]
    fn test_resolve_history_join_target_never_mixes_unrelated_last_job_id() {
        // Entry has Place A and NO job_id -> must NOT borrow last_job_id from unrelated Place B
        let (place, job) =
            resolve_history_join_target(Some(1111), None, Some(2222), Some("job-from-place-b"));
        assert_eq!(place, Some(1111));
        assert_eq!(job, None);

        // Entry has Place A and explicit job_id -> preserves both
        let (place2, job2) = resolve_history_join_target(
            Some(1111),
            Some("job-a"),
            Some(2222),
            Some("job-from-place-b"),
        );
        assert_eq!(place2, Some(1111));
        assert_eq!(job2.as_deref(), Some("job-a"));

        // Entry has NO place_id -> falls back to last_place_id + last_job_id
        let (place3, job3) =
            resolve_history_join_target(None, None, Some(2222), Some("job-from-place-b"));
        assert_eq!(place3, Some(2222));
        assert_eq!(job3.as_deref(), Some("job-from-place-b"));
    }
}
