use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};
use eframe::egui;

use crate::config::{
    AppConfig, AppState, FontTheme, LightingTech, MenuStyle, MsaaLevel, NetworkPredictionMode, Paths,
    PhysicsSendRate, RenderingApi, SoundTheme, TextureQuality,
};
use crate::fastflags::manager::FastFlagManager;
use crate::installer::Installer;
use crate::launcher::display::DisplayManager;
use crate::launcher::fps_optimizer::{HardwareFpsSpecs, SmartFpsOptimizer};
use crate::launcher::updater::{
    OxideStrapReleaseInfo, OxideStrapUpdater, RobloxStudioUpdater, RobloxUpdater,
};
use crate::mods::asset_manager::AssetModManager;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingShortcutPrompt {
    Desktop,
    Taskbar,
    Both {
        desktop_exists: bool,
        taskbar_exists: bool,
    },
}

/// RAII guard that resets a background worker's `AtomicBool` to `false` on scope exit
/// (including unwinds/panics), so UI buttons can never wedge permanently.
pub(crate) struct ResetBoolOnDrop(pub std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Drop for ResetBoolOnDrop {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(windows)]
pub fn pick_json_file() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OPENFILENAMEW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST,
    };

    let mut file_buf = [0u16; 1024];
    let filter: Vec<u16> = "JSON Files (*.json)\0*.json\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "Select JSON File to Append FastFlags\0".encode_utf16().collect();

    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;

    let success = unsafe { GetOpenFileNameW(&mut ofn) };
    if success != 0 {
        let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
        let os_str = OsString::from_wide(&file_buf[..len]);
        Some(PathBuf::from(os_str))
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn pick_json_file() -> Option<PathBuf> {
    None
}

#[cfg(windows)]
pub fn pick_font_file() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OPENFILENAMEW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST,
    };

    let mut file_buf = [0u16; 1024];
    let filter: Vec<u16> = "Font Files (*.ttf;*.otf)\0*.ttf;*.otf\0TrueType Fonts (*.ttf)\0*.ttf\0OpenType Fonts (*.otf)\0*.otf\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "Select Custom Font File (.ttf / .otf)\0".encode_utf16().collect();

    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;

    let success = unsafe { GetOpenFileNameW(&mut ofn) };
    if success != 0 {
        let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
        let os_str = OsString::from_wide(&file_buf[..len]);
        Some(PathBuf::from(os_str))
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn pick_font_file() -> Option<PathBuf> {
    None
}

#[cfg(windows)]
pub fn pick_sound_file() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OPENFILENAMEW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST,
    };

    let mut file_buf = [0u16; 1024];
    let filter: Vec<u16> = "Audio Files (*.ogg;*.mp3;*.wav)\0*.ogg;*.mp3;*.wav\0Ogg Vorbis (*.ogg)\0*.ogg\0MP3 Audio (*.mp3)\0*.mp3\0Wave Audio (*.wav)\0*.wav\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "Select Custom Audio File (.ogg / .mp3 / .wav)\0".encode_utf16().collect();

    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;

    let success = unsafe { GetOpenFileNameW(&mut ofn) };
    if success != 0 {
        let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
        let os_str = OsString::from_wide(&file_buf[..len]);
        Some(PathBuf::from(os_str))
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn pick_sound_file() -> Option<PathBuf> {
    None
}

#[cfg(windows)]
pub fn pick_place_file() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OPENFILENAMEW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST,
    };

    let mut file_buf = [0u16; 1024];
    let filter: Vec<u16> = "Roblox Studio Files (*.rbxl;*.rbxlx;*.rbxm;*.rbxmx)\0*.rbxl;*.rbxlx;*.rbxm;*.rbxmx\0Roblox Models (*.rbxm;*.rbxmx)\0*.rbxm;*.rbxmx\0Roblox Places (*.rbxl;*.rbxlx)\0*.rbxl;*.rbxlx\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "Select Roblox Place or Model File (.rbxl / .rbxlx / .rbxm / .rbxmx)\0".encode_utf16().collect();

    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;

    let success = unsafe { GetOpenFileNameW(&mut ofn) };
    if success != 0 {
        let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
        let os_str = OsString::from_wide(&file_buf[..len]);
        Some(PathBuf::from(os_str))
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn pick_place_file() -> Option<PathBuf> {
    None
}

#[cfg(windows)]
pub fn pick_rustudio_exe() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OPENFILENAMEW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST,
    };

    let mut file_buf = [0u16; 1024];
    let filter: Vec<u16> = "RuStudio Executable (rustudio.exe)\0rustudio.exe;*.exe\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "Select RuStudio Executable (rustudio.exe)\0"
        .encode_utf16()
        .collect();

    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;

    let success = unsafe { GetOpenFileNameW(&mut ofn) };
    if success != 0 {
        let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
        let os_str = OsString::from_wide(&file_buf[..len]);
        Some(PathBuf::from(os_str))
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn pick_rustudio_exe() -> Option<PathBuf> {
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum ActiveTab {
    Dashboard,
    FastFlags,
    DeveloperConsole,
    Mods,
    Themes,
    Integrations,
    Installation,
    AboutDonate,
}

impl ActiveTab {
    pub(in crate::ui) fn as_config_key(self) -> &'static str {
        match self {
            ActiveTab::Dashboard => "Dashboard",
            ActiveTab::FastFlags => "FastFlags",
            ActiveTab::DeveloperConsole => "DeveloperConsole",
            ActiveTab::Mods => "Mods",
            ActiveTab::Themes => "Themes",
            ActiveTab::Integrations => "Integrations",
            ActiveTab::Installation => "Installation",
            ActiveTab::AboutDonate => "AboutDonate",
        }
    }

    pub(in crate::ui) fn from_config_key(raw: &str) -> Option<Self> {
        let norm: String = raw
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        match norm.as_str() {
            "dashboard" => Some(ActiveTab::Dashboard),
            "fastflags" | "fastflagsfps" | "performance" | "performancefastflags" => Some(ActiveTab::FastFlags),
            "developerconsole" | "devconsole" | "console" | "consolecrashes" | "crashes" => Some(ActiveTab::DeveloperConsole),
            "mods" | "modsassets" => Some(ActiveTab::Mods),
            "themes" => Some(ActiveTab::Themes),
            "integrations" | "social" | "profiles" | "socialprofiles" => Some(ActiveTab::Integrations),
            "installation" | "setup" | "maintenance" | "setupmaintenance" => Some(ActiveTab::Installation),
            "aboutdonate" | "about" | "donate" | "settings" | "settingsabout" => Some(ActiveTab::AboutDonate),
            _ => None,
        }
    }

    pub(in crate::ui) fn resolve_startup_tab(cfg: &AppConfig) -> Self {
        use crate::config::StartupTab;
        match cfg.startup_tab {
            StartupTab::RememberLast => cfg
                .last_active_tab
                .as_deref()
                .and_then(Self::from_config_key)
                .unwrap_or(ActiveTab::Dashboard),
            StartupTab::Dashboard => ActiveTab::Dashboard,
            StartupTab::FastFlags => ActiveTab::FastFlags,
            StartupTab::DeveloperConsole => ActiveTab::DeveloperConsole,
            StartupTab::Mods => ActiveTab::Mods,
            StartupTab::Themes => ActiveTab::Themes,
            StartupTab::Integrations => ActiveTab::Integrations,
            StartupTab::Installation => ActiveTab::Installation,
            StartupTab::AboutDonate => ActiveTab::AboutDonate,
        }
    }
}

#[derive(Copy, Clone)]
enum WindowControl {
    Minimize,
    Maximize,
    Close,
}

#[derive(Debug, Clone)]
pub enum EditorTokenContext {
    Key {
        token: String,
        token_start: usize,
        token_end: usize,
        inside_quotes: bool,
    },
    Value {
        token: String,
        token_start: usize,
        token_end: usize,
        is_boolean: bool,
        inside_quotes: bool,
    },
}

impl EditorTokenContext {
    pub fn token(&self) -> &str {
        match self {
            EditorTokenContext::Key { token, .. } => token,
            EditorTokenContext::Value { token, .. } => token,
        }
    }
}

pub(in crate::ui) struct StartupWarmData {
    state: AppState,
    cached_roblox_running: bool,
    cached_studio_running: bool,
    is_registered: bool,
    is_studio_registered: bool,
    model_assoc_status: crate::installer::registry::ModelAssociationStatus,
    installed_version: Option<String>,
    installed_studio_version: Option<String>,
    cached_rustudio_exe: Option<PathBuf>,
    desktop_shortcut_exists: bool,
    taskbar_shortcut_exists: bool,
    hw_specs: HardwareFpsSpecs,
    monitors: Vec<crate::launcher::display::MonitorInfo>,
    os_info: crate::launcher::os_compat::OsInfo,
    discord_pipe_available: bool,
    active_sessions: Vec<crate::launcher::server_tracker::RobloxSession>,
    flags_editor: (String, Option<PathBuf>),
    studio_flags: (String, Option<PathBuf>),
}

pub(in crate::ui) struct PendingFlagImportDiff {
    pub source_label: String,
    pub diff: crate::fastflags::manager::FastFlagImportDiff,
}

pub struct MainWindow {
    pub(in crate::ui) config: AppConfig,
    pub(in crate::ui) last_saved_config: AppConfig,
    pub(in crate::ui) state: AppState,
    pub(in crate::ui) state_disk_cache: Option<(SystemTime, u64)>,
    pub(in crate::ui) current_tab: ActiveTab,
    pub(in crate::ui) installed_version: Option<String>,
    pub(in crate::ui) installed_studio_version: Option<String>,
    is_registered: bool,
    is_studio_registered: bool,
    model_assoc_status: crate::installer::registry::ModelAssociationStatus,
    pub(in crate::ui) status_msg: Option<(String, bool, Instant)>, // (message, is_error, timestamp)
    is_maximized: bool,
    // FastFlags live code editor state
    pub(in crate::ui) editing_studio_flags: bool,
    player_flags_stash: Option<(String, String, Option<PathBuf>)>,
    studio_flags_stash: Option<(String, String, Option<PathBuf>)>,
    pub(in crate::ui) flags_editor_text: String,
    pub(in crate::ui) flags_editor_last_clean_text: String,
    flags_disk_path: Option<PathBuf>,
    pub(in crate::ui) flags_syntax_error: Option<String>,
    pub(in crate::ui) flags_unified_search: String,
    flags_unified_search_id: Option<egui::Id>,
    flags_selected_category: Option<crate::fastflags::catalog::FlagCategory>,
    flags_selected_scope: Option<crate::fastflags::catalog::FlagScope>,
    flags_filter_state: crate::fastflags::catalog::CompactFastFlagFilterState,
    flags_alt_sel_start: Option<usize>,
    flags_alt_sel_end: Option<usize>,
    show_catalog_library: bool,
    pub(in crate::ui) player_undo_history: crate::fastflags::manager::FastFlagUndoHistory,
    pub(in crate::ui) studio_undo_history: crate::fastflags::manager::FastFlagUndoHistory,
    pub(in crate::ui) pending_import_diff: Option<PendingFlagImportDiff>,
    multi_cursors: Vec<usize>,
    flags_last_primary_cursor: Option<usize>,
    flags_disk_last_modified: Option<SystemTime>,
    flags_disk_last_poll: Instant,
    flags_cursor_current_pos: Option<egui::Pos2>,
    flags_cursor_current_height: f32,
    flags_cursor_last_move: Instant,
    flags_cursor_last_target: Option<egui::Pos2>,
    autocomplete_selected_index: usize,
    autocomplete_dismissed_token: Option<String>,
    autocomplete_click_suppressed: bool,
    fps_slider_dragging: bool,
    last_watcher_check: Option<Instant>,
    last_state_refresh: Option<Instant>,
    last_ui_ping_poll: Option<Instant>,
    ui_ping_poll_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    // Async installer state
    install_task_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    install_progress_pct: std::sync::Arc<std::sync::Mutex<f32>>,
    install_status_msg: std::sync::Arc<std::sync::Mutex<String>>,
    install_result: std::sync::Arc<std::sync::Mutex<Option<Result<String, String>>>>,
    update_check_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    update_check_result: std::sync::Arc<std::sync::Mutex<Option<Result<String, String>>>>,
    roblox_update_checked: Option<Result<String, String>>,
    roblox_update_checked_time: Option<Instant>,
    // Async Roblox Studio installer & update checker state
    studio_install_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    studio_install_pct: std::sync::Arc<std::sync::Mutex<f32>>,
    studio_install_msg: std::sync::Arc<std::sync::Mutex<String>>,
    studio_install_result: std::sync::Arc<std::sync::Mutex<Option<Result<String, String>>>>,
    studio_update_check_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    studio_update_check_result: std::sync::Arc<std::sync::Mutex<Option<Result<String, String>>>>,
    studio_update_checked: Option<Result<String, String>>,
    studio_update_checked_time: Option<Instant>,
    // Desktop & Taskbar shortcut state + "Already Exists" prompt
    cached_desktop_shortcut_exists: bool,
    cached_taskbar_shortcut_exists: bool,
    last_shortcut_poll: Instant,
    pub(in crate::ui) pending_shortcut_prompt: Option<PendingShortcutPrompt>,
    // Detected PC components for 1-Click Smart Maximize FPS
    cached_hw_specs: HardwareFpsSpecs,
    launcher_update_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    launcher_update_result: std::sync::Arc<std::sync::Mutex<Option<Result<OxideStrapReleaseInfo, String>>>>,
    launcher_update_status: Option<Result<OxideStrapReleaseInfo, String>>,
    launcher_update_status_time: Option<Instant>,
    self_update_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    self_update_result: std::sync::Arc<std::sync::Mutex<Option<Result<std::path::PathBuf, String>>>>,
    pub(in crate::ui) launcher_check_manual: bool,
    pub(in crate::ui) update_prompt: Option<OxideStrapReleaseInfo>,
    update_prompt_seen_tag: Option<String>,
    last_auto_launcher_check: Instant,
    pub(in crate::ui) cached_roblox_running: bool,
    cached_studio_running: bool,
    pub(in crate::ui) cached_rustudio_exe: Option<PathBuf>,
    cached_discord_pipe_available: bool,
    pub(in crate::ui) cached_active_sessions: Vec<crate::launcher::server_tracker::RobloxSession>,
    custom_version_hash_input: String,
    // Compatibility advisory & pre-launch Crash Doctor guard dialogs
    pub(in crate::ui) show_os_warning_modal: bool,
    pub(in crate::ui) show_vc_runtime_modal: bool,
    vc_runtime_installing: std::sync::Arc<std::sync::atomic::AtomicBool>,
    vc_runtime_result: std::sync::Arc<std::sync::Mutex<Option<Result<String, String>>>>,
    vc_runtime_status: Option<String>,
    pub(in crate::ui) crash_doctor_guard_issues: Option<Vec<crate::launcher::crash_doctor::DiagnosticIssue>>,
    icon_tex: Option<egui::TextureHandle>,
    pub(in crate::ui) cached_monitors: Vec<crate::launcher::display::MonitorInfo>,
    last_monitor_scan: Instant,
    os_info: crate::launcher::os_compat::OsInfo,
    pub(in crate::ui) active_preview_theme: Option<crate::config::FontTheme>,
    pub(in crate::ui) active_preview_custom_path: Option<String>,
    pub(in crate::ui) active_ui_theme: crate::config::UiTheme,
    pub(in crate::ui) active_ui_scale: f32,
    pub(in crate::ui) active_compact_density: bool,
    pub(in crate::ui) flags_editor_id: Option<egui::Id>,
    online_flags: std::sync::Arc<std::sync::RwLock<crate::fastflags::catalog::CompactFlagCatalog>>,
    is_syncing_online_flags: std::sync::Arc<std::sync::atomic::AtomicBool>,
    online_flags_load_requested: bool,
    // Developer console state
    log_mirror: crate::launcher::log_watcher::LogMirror,
    dev_console_search: String,
    dev_console_level_filter: Option<crate::launcher::log_watcher::LogLevel>,
    dev_console_channel_filter: Option<String>,
    dev_console_auto_scroll: bool,
    dev_console_case_sensitive: bool,
    dev_console_use_regex: bool,
    dev_console_regex_error: Option<String>,
    dev_console_cached_gen: u64,
    dev_console_cached_search: String,
    dev_console_cached_level: Option<crate::launcher::log_watcher::LogLevel>,
    dev_console_cached_channel: Option<String>,
    dev_console_cached_case_sensitive: bool,
    dev_console_cached_use_regex: bool,
    dev_console_cached_entries: Vec<std::sync::Arc<crate::launcher::log_watcher::LogEntry>>,
    dev_console_error_indices: Vec<usize>,
    dev_console_error_cursor: Option<usize>,
    dev_console_scroll_to_row: Option<usize>,
    // Recent Game Servers selection, live ping probe & closed-server auto-removal state
    pub(in crate::ui) selected_server_history: std::collections::HashSet<String>,
    last_history_ping_poll: Option<Instant>,
    pub(in crate::ui) history_probe_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    history_probe_results: std::sync::Arc<std::sync::Mutex<Option<Vec<(String, Option<u32>, Option<String>, bool)>>>>,
    pub(in crate::ui) removed_closed_servers_log: Vec<(String, Instant)>,
    pub(in crate::ui) dismissed_closed_server_notices: std::collections::HashSet<String>,
    // FastFlags smooth scroll, visual line highlight & section navigation state
    flags_highlighted_keys: Vec<String>,
    flags_highlight_start: Option<Instant>,
    flags_pending_scroll_to_editor: bool,
    flags_pending_section_scroll: Option<u8>,
    flags_collapse_visual_presets: bool,
    pub(in crate::ui) flags_cached_hash: u64,
    flags_cached_len: usize,
    flags_cached_section_counts: Vec<(crate::fastflags::manager::FlagSection, usize, String)>,
    flags_cached_line_meta: Vec<(usize, usize, Option<String>, bool)>,
    flags_cached_section_banners: Vec<(usize, crate::fastflags::manager::FlagSection, bool)>,
    flags_cached_parsed_map: Result<std::sync::Arc<serde_json::Map<String, serde_json::Value>>, String>,
    flags_cached_network_boost: Option<crate::fastflags::manager::NetworkBoostProfile>,
    cached_studio_player_diff: Option<(
        u64,
        u64,
        usize,
        Result<std::sync::Arc<crate::fastflags::manager::FlagSyncDiffReport>, String>,
    )>,
    cached_titlebar_tier: Option<(u32, u32, u64, bool, bool, usize)>,
    boot_instant: Instant,
    startup_ws_trimmed: bool,
    last_interaction_at: Instant,
    last_ws_trim_at: Option<Instant>,
    last_orphan_sweep: Option<Instant>,
    last_evicted_tab: ActiveTab,
    last_evicted_mods_subtab: crate::ui::tabs::ModsSubTab,
    last_evicted_social_subtab: crate::ui::tabs::SocialProfilesSubTab,
    // Fast-close & non-blocking startup/shortcut background channels
    is_closing: bool,
    pending_startup_update_checks: bool,
    startup_warm_slot: Option<std::sync::Arc<std::sync::Mutex<Option<StartupWarmData>>>>,
    pub(in crate::ui) user_mutated_config_or_flags: bool,
    pub(in crate::ui) user_mutated_state: bool,
    shortcut_probe_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    shortcut_probe_results: std::sync::Arc<std::sync::Mutex<Option<(bool, bool)>>>,
    // Quick-join, profiles, Bloxstrap migration & modular mod packs state
    pub(in crate::ui) quick_join_place_input: String,
    pub(in crate::ui) quick_join_job_input: String,
    pub(in crate::ui) new_profile_name_input: String,
    pub(in crate::ui) new_mod_pack_name_input: String,
    pub(in crate::ui) available_profiles: Vec<String>,
    pub(in crate::ui) bloxstrap_detected: Option<crate::profiles::BloxstrapDetection>,
    pub(in crate::ui) mod_packs_cache: (
        Vec<crate::mods::asset_manager::ModPackInfo>,
        Vec<crate::mods::asset_manager::ModConflict>,
        Option<Instant>,
    ),
    pub(in crate::ui) cursor_preview_cache: Option<(
        String,
        Result<crate::ui::tabs::mods_panel::CursorPreviewData, String>,
    )>,
    pub(in crate::ui) cursor_maker_preview:
        Option<crate::ui::tabs::mods_panel::CursorMakerPreviewCache>,
    pub(in crate::ui) audio_preview: crate::mods::audio_preview::AudioPreviewPlayer,
    pub(in crate::ui) qol: crate::ui::tabs::QolUiState,
    cached_perf_diag: Option<(
        crate::launcher::perf_runtime::CpuTopologyReport,
        crate::launcher::perf_runtime::TimerDiagnostics,
        crate::launcher::gpu_driver::VendorGpuApiStatus,
        crate::launcher::perf_runtime::InputLatencyAuditReport,
        Instant,
    )>,
    latency_bench_rx: Option<
        std::sync::mpsc::Receiver<(
            crate::launcher::perf_runtime::TimerJitterResult,
            crate::launcher::perf_runtime::MousePollResult,
        )>,
    >,
    latency_bench_result: Option<(
        crate::launcher::perf_runtime::TimerJitterResult,
        crate::launcher::perf_runtime::MousePollResult,
    )>,
    hud_live_preview: crate::ui::overlay_hud::NativeHudCardCache,
    hud_preview_sample_idx: usize,
    hud_preview_started_at: Instant,
    pub(in crate::ui) session_effect_seed: u64,
    last_display_power_gen: u64,
    cached_main_hwnd: isize,
    cached_window_visibility: crate::launcher::process::WindowVisibilityState,
    last_visibility_probe: Option<Instant>,
    last_visible_time_secs: f64,
    is_window_visible_this_frame: bool,
    is_focused_this_frame: bool,
    has_pointer_this_frame: bool,
    dashboard_hud_cards: Vec<crate::ui::overlay_hud::NativeHudCardCache>,
    pub(in crate::ui) show_first_install_modal: bool,
    first_install_connect_player: bool,
    first_install_connect_studio: bool,
    first_install_desktop_shortcut: bool,
    first_install_taskbar_shortcut: bool,
    pub(in crate::ui) post_update_notes_modal: Option<crate::config::PostUpdateReleaseNotes>,
    post_update_notes_show_full: bool,
    post_update_notes_checked: bool,
}

impl MainWindow {
    fn init_session_effect_seed() -> u64 {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return 0x517C_C1B7_2722_0A95;
        }
        let nanos = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0xA5A5_5A5A_1234_5678);
        let pid = std::process::id() as u64;
        let inst_jitter = Instant::now().elapsed().as_nanos() as u64;
        let mixed = crate::config::CustomTheme::next_deterministic_seed(
            nanos ^ pid.rotate_left(32) ^ inst_jitter.wrapping_mul(0x9E37_79B9_7F4A_7C15),
        );
        if mixed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            mixed
        }
    }

    #[allow(dead_code)]
    pub fn log_mirror(&self) -> &crate::launcher::log_watcher::LogMirror {
        &self.log_mirror
    }

    fn placeholder_hw_specs() -> HardwareFpsSpecs {
        HardwareFpsSpecs {
            cpu_brand: "Detecting processor...".to_string(),
            cpu_threads: std::thread::available_parallelism()
                .map(|n| n.get() as u32)
                .unwrap_or(4),
            has_avx2: true,
            total_ram_mb: 8192,
            avail_ram_mb: 4096,
            gpu_name: "Detecting graphics adapter...".to_string(),
            gpu_vram_mb: 0,
            gpu_is_dedicated: false,
            gpu_vendor: "Generic".to_string(),
            max_monitor_hz: 60,
            ..Default::default()
        }
    }

    fn clean_transient_state_if_idle(roblox_running: bool) -> AppState {
        if !roblox_running && crate::config::Paths::server_state_file().exists() {
            crate::launcher::server_tracker::ActiveServerState::clear();
        }
        AppState::load()
    }

    fn apply_startup_config_reconcile(
        config: &mut AppConfig,
        flags_editor_text: &mut String,
        flags_disk_path: &Option<PathBuf>,
    ) {
        let has_disk_flags = flags_disk_path.as_ref().map_or(false, |p| p.exists())
            || (flags_disk_path.as_deref() == Some(Paths::roblox_client_settings_file().as_path())
                && Paths::oxidestrap_mods_client_settings_file().is_file());
        if has_disk_flags {
            if let Ok(map) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(flags_editor_text) {
                FastFlagManager::sync_config_from_flags_map(&map, config);
            }
        } else {
            if let Ok(reconciled) = FastFlagManager::update_preset_in_json(
                flags_editor_text,
                &crate::fastflags::manager::PresetUpdate::Rendering(config.rendering_api.clone()),
            ) {
                *flags_editor_text = reconciled;
            }
            if let Ok(reconciled) = FastFlagManager::update_preset_in_json(
                flags_editor_text,
                &crate::fastflags::manager::PresetUpdate::Fps(config.target_fps),
            ) {
                *flags_editor_text = reconciled;
            }
        }
    }

    fn spawn_online_flag_catalog_sync(
        online_flags: &std::sync::Arc<std::sync::RwLock<crate::fastflags::catalog::CompactFlagCatalog>>,
        is_syncing: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return;
        }
        if is_syncing.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let flags_clone = std::sync::Arc::clone(online_flags);
        let syncing_clone = std::sync::Arc::clone(is_syncing);
        std::thread::spawn(move || {
            let _guard = ResetBoolOnDrop(syncing_clone);
            let mut need_fetch = true;
            if let Some(cached) = crate::fastflags::catalog::CompactFlagCatalog::load_cached() {
                if cached.len() > 100 {
                    need_fetch = false;
                }
                if let Ok(mut lock) = flags_clone.write() {
                    *lock = cached;
                }
            }
            if need_fetch {
                if let Ok(fetched) = crate::fastflags::catalog::CompactFlagCatalog::fetch_and_cache() {
                    if let Ok(mut lock) = flags_clone.write() {
                        *lock = fetched;
                    }
                }
            }
        });
    }

    pub(in crate::ui) fn ensure_online_flag_catalog_loaded(&mut self) {
        if self.online_flags_load_requested {
            return;
        }
        self.online_flags_load_requested = true;
        Self::spawn_online_flag_catalog_sync(&self.online_flags, &self.is_syncing_online_flags);
    }

    #[allow(dead_code)]
    pub fn new() -> Self {
        let mut config = AppConfig::load();
        let cached_roblox_running = crate::launcher::process::is_roblox_running();
        let cached_studio_running = crate::launcher::process::is_roblox_studio_running();
        crate::launcher::process::set_multi_instance_enabled(config.multi_instance_enabled);

        let state = Self::clean_transient_state_if_idle(cached_roblox_running);
        let is_registered = Installer::is_installed();
        let mut is_studio_registered = Installer::is_studio_registered();
        let mut model_assoc_status = Installer::model_file_association_status();
        if !crate::launcher::gpu_driver::is_test_harness_active()
            && is_registered
            && config.register_studio_protocol
        {
            let target_exe = Installer::get_target_exe_path();
            if !is_studio_registered
                && crate::installer::registry::RegistryManager::register_studio_protocols(&target_exe).is_ok()
            {
                is_studio_registered = Installer::is_studio_registered();
                model_assoc_status = Installer::model_file_association_status();
            } else if matches!(
                model_assoc_status,
                crate::installer::registry::ModelAssociationStatus::NotRegistered
            ) && !crate::installer::registry::RegistryManager::has_foreign_model_association()
            {
                if crate::installer::registry::RegistryManager::register_model_file_associations(&target_exe).is_ok() {
                    model_assoc_status = Installer::model_file_association_status();
                }
            }
        }
        let installed_version = RobloxUpdater::resolve_player_version_for_launch(&config)
            .or_else(RobloxUpdater::get_installed_version_fast)
            .map(|(v, _)| v);
        let installed_studio_version = RobloxUpdater::find_local_studio().map(|s| s.version_name);
        let cached_desktop_shortcut_exists = Installer::has_desktop_shortcut();
        let cached_taskbar_shortcut_exists = Installer::has_taskbar_shortcut();
        let cached_hw_specs = SmartFpsOptimizer::detect_hardware_specs();
        let (mut flags_editor_text, flags_disk_path) = FastFlagManager::get_live_flags_json(&config, None);
        Self::apply_startup_config_reconcile(&mut config, &mut flags_editor_text, &flags_disk_path);
        let flags_disk_last_modified = Self::resolve_flags_watch_path(false, flags_disk_path.as_ref(), &config)
            .and_then(|p| std::fs::metadata(&p).and_then(|m| m.modified()).ok());
        let last_saved_config = config.clone();
        let flags_editor_last_clean_text = flags_editor_text.clone();
        // Start instantly with lightweight curated list; defer 29,000+ cache load until FastFlags/sync is opened
        let online_flags = std::sync::Arc::new(std::sync::RwLock::new(
            crate::fastflags::catalog::CompactFlagCatalog::fallback_curated(),
        ));
        let is_syncing_online_flags = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

        let cached_monitors = DisplayManager::get_connected_monitors();
        let os_info = crate::launcher::os_compat::OsInfo::detect();
        let cached_discord_pipe_available = crate::rpc::discord::DiscordRpc::is_discord_pipe_available();
        let cached_active_sessions = if cached_roblox_running {
            crate::launcher::server_tracker::ActiveServerState::get_active_sessions()
        } else {
            Vec::new()
        };

        let (studio_init_text, studio_init_path) = FastFlagManager::get_live_studio_flags_json(&config, None);
        let mut win = Self::build_window_struct(
            config,
            last_saved_config,
            state,
            installed_version,
            installed_studio_version,
            is_registered,
            is_studio_registered,
            cached_desktop_shortcut_exists,
            cached_taskbar_shortcut_exists,
            cached_hw_specs,
            cached_monitors,
            os_info,
            cached_discord_pipe_available,
            cached_active_sessions,
            cached_roblox_running,
            cached_studio_running,
            flags_editor_text,
            flags_editor_last_clean_text,
            flags_disk_path,
            flags_disk_last_modified,
            studio_init_text,
            studio_init_path,
            online_flags,
            is_syncing_online_flags,
            None,
            None,
            false,
        );
        win.model_assoc_status = model_assoc_status;
        win.maybe_check_post_update_notes_after_state_ready();
        if !crate::launcher::gpu_driver::is_test_harness_active() {
            std::thread::spawn(move || {
                crate::launcher::perf_runtime::recover_stale_power_mode_if_idle();
                crate::launcher::perf_runtime::recover_stale_mouse_accel_if_idle();
                crate::launcher::perf_runtime::recover_stale_game_mode_if_idle();
                crate::launcher::gpu_driver::amd_adlx::recover_stale_amd_adlx_if_idle();
                let fresh_cfg = AppConfig::load();
                let _ = crate::launcher::process::configure_crash_handler_for_installed(
                    fresh_cfg.disable_crash_handler,
                );
                let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_fps(
                    fresh_cfg.target_fps,
                );
                if !crate::launcher::process::is_roblox_running() {
                    let active_profile = fresh_cfg
                        .active_network_boost
                        .as_deref()
                        .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key);
                    let _ = FastFlagManager::apply_engine_xml_boost_profile_for_target_xml_only(
                        fresh_cfg.target_fps,
                        active_profile,
                        false,
                    );
                }
                if !crate::launcher::process::is_roblox_studio_running() {
                    FastFlagManager::sync_to_installed_studio(&fresh_cfg);
                }
                let _ = AssetModManager::apply_font_theme_to_installed(&fresh_cfg);
                let _ = AssetModManager::apply_sound_theme_to_installed(&fresh_cfg);
            });
            if win.config.auto_alert_roblox_update {
                win.start_update_check();
                win.start_studio_update_check();
            }
            if win.config.auto_check_launcher_updates {
                win.launcher_check_manual = false;
                win.last_auto_launcher_check = Instant::now();
                win.start_launcher_update_check();
            }
        }
        win.refresh_flags_disk_timestamp();
        win
    }

    pub(in crate::ui) fn new_fast_with_config(
        mut config: AppConfig,
        warm_slot: std::sync::Arc<std::sync::Mutex<Option<StartupWarmData>>>,
    ) -> Self {
        crate::launcher::process::set_multi_instance_enabled(config.multi_instance_enabled);
        if !crate::launcher::gpu_driver::is_test_harness_active() {
            std::thread::spawn(|| {
                crate::launcher::perf_runtime::recover_stale_power_mode_if_idle();
                crate::launcher::perf_runtime::recover_stale_mouse_accel_if_idle();
                crate::launcher::perf_runtime::recover_stale_game_mode_if_idle();
                crate::launcher::gpu_driver::amd_adlx::recover_stale_amd_adlx_if_idle();
            });
        }
        let warm_ready = warm_slot.try_lock().ok().and_then(|mut g| g.take());

        let (
            state,
            cached_roblox_running,
            cached_studio_running,
            is_registered,
            is_studio_registered,
            model_assoc_status,
            installed_version,
            installed_studio_version,
            warm_rustudio_exe,
            cached_desktop_shortcut_exists,
            cached_taskbar_shortcut_exists,
            cached_hw_specs,
            cached_monitors,
            os_info,
            cached_discord_pipe_available,
            cached_active_sessions,
            flags_pair,
            studio_pair,
            still_warming,
        ) = if let Some(w) = warm_ready {
            (
                w.state,
                w.cached_roblox_running,
                w.cached_studio_running,
                w.is_registered,
                w.is_studio_registered,
                w.model_assoc_status,
                w.installed_version,
                w.installed_studio_version,
                w.cached_rustudio_exe,
                w.desktop_shortcut_exists,
                w.taskbar_shortcut_exists,
                w.hw_specs,
                w.monitors,
                w.os_info,
                w.discord_pipe_available,
                w.active_sessions,
                w.flags_editor,
                w.studio_flags,
                None,
            )
        } else {
            let state = AppState::load();
            let installed_version = RobloxUpdater::resolve_player_version_for_launch(&config)
                .map(|(v, _)| v)
                .or_else(|| state.cached_version_guid.clone());
            let installed_studio_version = state.cached_studio_version.clone();
            let flags_pair = FastFlagManager::get_live_flags_json(&config, None);
            let studio_pair = FastFlagManager::get_live_studio_flags_json(&config, None);
            (
                state,
                false,
                false,
                true,
                true,
                crate::installer::registry::ModelAssociationStatus::NotRegistered,
                installed_version,
                installed_studio_version,
                None,
                false,
                false,
                Self::placeholder_hw_specs(),
                Vec::new(),
                crate::launcher::os_compat::OsInfo::detect(),
                false,
                Vec::new(),
                flags_pair,
                studio_pair,
                Some(warm_slot),
            )
        };

        let (mut flags_editor_text, flags_disk_path) = flags_pair;
        Self::apply_startup_config_reconcile(&mut config, &mut flags_editor_text, &flags_disk_path);
        let flags_disk_last_modified = Self::resolve_flags_watch_path(false, flags_disk_path.as_ref(), &config)
            .and_then(|p| std::fs::metadata(&p).and_then(|m| m.modified()).ok());
        let last_saved_config = config.clone();
        let flags_editor_last_clean_text = flags_editor_text.clone();
        let (studio_init_text, studio_init_path) = studio_pair;

        let online_flags = std::sync::Arc::new(std::sync::RwLock::new(
            crate::fastflags::catalog::CompactFlagCatalog::fallback_curated(),
        ));
        let is_syncing_online_flags = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

        let initial_preview_theme = Some(config.font_theme.clone());
        let initial_preview_custom = config.custom_font_path.clone();

        let mut win = Self::build_window_struct(
            config,
            last_saved_config,
            state,
            installed_version,
            installed_studio_version,
            is_registered,
            is_studio_registered,
            cached_desktop_shortcut_exists,
            cached_taskbar_shortcut_exists,
            cached_hw_specs,
            cached_monitors,
            os_info,
            cached_discord_pipe_available,
            cached_active_sessions,
            cached_roblox_running,
            cached_studio_running,
            flags_editor_text,
            flags_editor_last_clean_text,
            flags_disk_path,
            flags_disk_last_modified,
            studio_init_text,
            studio_init_path,
            online_flags,
            is_syncing_online_flags,
            initial_preview_theme,
            initial_preview_custom,
            !crate::launcher::gpu_driver::is_test_harness_active(),
        );
        win.model_assoc_status = model_assoc_status;
        if let Some(p) = warm_rustudio_exe {
            win.cached_rustudio_exe = Some(p);
        }
        win.startup_warm_slot = still_warming;
        if win.startup_warm_slot.is_none() {
            win.maybe_check_post_update_notes_after_state_ready();
        }
        win
    }

    #[allow(clippy::too_many_arguments)]
    fn build_window_struct(
        config: AppConfig,
        last_saved_config: AppConfig,
        state: AppState,
        installed_version: Option<String>,
        installed_studio_version: Option<String>,
        is_registered: bool,
        is_studio_registered: bool,
        cached_desktop_shortcut_exists: bool,
        cached_taskbar_shortcut_exists: bool,
        cached_hw_specs: HardwareFpsSpecs,
        cached_monitors: Vec<crate::launcher::display::MonitorInfo>,
        os_info: crate::launcher::os_compat::OsInfo,
        cached_discord_pipe_available: bool,
        cached_active_sessions: Vec<crate::launcher::server_tracker::RobloxSession>,
        cached_roblox_running: bool,
        cached_studio_running: bool,
        flags_editor_text: String,
        flags_editor_last_clean_text: String,
        flags_disk_path: Option<PathBuf>,
        flags_disk_last_modified: Option<SystemTime>,
        studio_init_text: String,
        studio_init_path: Option<PathBuf>,
        online_flags: std::sync::Arc<std::sync::RwLock<crate::fastflags::catalog::CompactFlagCatalog>>,
        is_syncing_online_flags: std::sync::Arc<std::sync::atomic::AtomicBool>,
        active_preview_theme: Option<crate::config::FontTheme>,
        active_preview_custom_path: Option<String>,
        pending_startup_update_checks: bool,
    ) -> Self {
        let custom_version_hash_input = config.pinned_player_version.clone().unwrap_or_default();
        let initial_ui_theme = config.ui_theme;
        let initial_ui_scale = crate::config::sanitize_ui_scale(config.ui_scale);
        let initial_tab = ActiveTab::resolve_startup_tab(&config);
        let initial_compact_density = config.compact_density;
        let mut qol = crate::ui::tabs::QolUiState::default();
        qol.last_persisted_tab = Some(initial_tab.as_config_key().to_string());
        let initial_mods_subtab = qol.mods_sub_tab;
        let player_undo_history =
            crate::fastflags::manager::FastFlagUndoHistory::new(flags_editor_text.clone());
        let studio_undo_history =
            crate::fastflags::manager::FastFlagUndoHistory::new(studio_init_text.clone());
        let show_vc_runtime_modal = !cfg!(test)
            && !crate::launcher::gpu_driver::is_test_harness_active()
            && !state.vc_runtime_prompt_dismissed
            && !crate::launcher::os_compat::is_vc_runtime_installed();
        let show_first_install_modal = !is_registered
            && !state.first_install_prompt_completed
            && !crate::launcher::gpu_driver::is_test_harness_active();
        let last_display_power_gen = crate::launcher::process::start_display_power_on_watcher()
            .load(std::sync::atomic::Ordering::Relaxed);
        let cached_rustudio_exe = config.rustudio_exe_path.clone().filter(|p| p.is_file());
        Self {
            config,
            last_saved_config,
            state,
            state_disk_cache: None,
            current_tab: initial_tab,
            installed_version,
            installed_studio_version,
            is_registered,
            is_studio_registered,
            model_assoc_status: crate::installer::registry::ModelAssociationStatus::NotRegistered,
            status_msg: None,
            is_maximized: false,
            editing_studio_flags: false,
            player_flags_stash: Some((
                flags_editor_text.clone(),
                flags_editor_last_clean_text.clone(),
                flags_disk_path.clone(),
            )),
            studio_flags_stash: Some((
                studio_init_text.clone(),
                studio_init_text,
                studio_init_path,
            )),
            flags_editor_text,
            flags_editor_last_clean_text,
            flags_disk_path,
            flags_syntax_error: None,
            flags_unified_search: String::new(),
            flags_unified_search_id: None,
            flags_selected_category: None,
            flags_selected_scope: None,
            flags_filter_state: crate::fastflags::catalog::CompactFastFlagFilterState::default(),
            flags_alt_sel_start: None,
            flags_alt_sel_end: None,
            show_catalog_library: false,
            player_undo_history,
            studio_undo_history,
            pending_import_diff: None,
            multi_cursors: Vec::new(),
            flags_last_primary_cursor: None,
            flags_disk_last_modified,
            flags_disk_last_poll: Instant::now(),
            flags_cursor_current_pos: None,
            flags_cursor_current_height: 17.5,
            flags_cursor_last_move: Instant::now(),
            flags_cursor_last_target: None,
            autocomplete_selected_index: 0,
            autocomplete_dismissed_token: None,
            autocomplete_click_suppressed: false,
            fps_slider_dragging: false,
            last_watcher_check: None,
            last_state_refresh: Some(Instant::now()),
            last_ui_ping_poll: None,
            ui_ping_poll_active: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            install_task_active: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            install_progress_pct: std::sync::Arc::new(std::sync::Mutex::new(0.0)),
            install_status_msg: std::sync::Arc::new(std::sync::Mutex::new(String::new())),
            install_result: std::sync::Arc::new(std::sync::Mutex::new(None)),
            update_check_active: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            update_check_result: std::sync::Arc::new(std::sync::Mutex::new(None)),
            roblox_update_checked: None,
            roblox_update_checked_time: None,
            studio_install_active: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            studio_install_pct: std::sync::Arc::new(std::sync::Mutex::new(0.0)),
            studio_install_msg: std::sync::Arc::new(std::sync::Mutex::new(String::new())),
            studio_install_result: std::sync::Arc::new(std::sync::Mutex::new(None)),
            studio_update_check_active: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            studio_update_check_result: std::sync::Arc::new(std::sync::Mutex::new(None)),
            studio_update_checked: None,
            studio_update_checked_time: None,
            cached_desktop_shortcut_exists,
            cached_taskbar_shortcut_exists,
            last_shortcut_poll: Instant::now(),
            pending_shortcut_prompt: None,
            cached_hw_specs,
            launcher_update_active: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            launcher_update_result: std::sync::Arc::new(std::sync::Mutex::new(None)),
            launcher_update_status: None,
            launcher_update_status_time: None,
            self_update_active: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            self_update_result: std::sync::Arc::new(std::sync::Mutex::new(None)),
            launcher_check_manual: false,
            update_prompt: None,
            update_prompt_seen_tag: None,
            last_auto_launcher_check: Instant::now(),
            cached_roblox_running,
            cached_studio_running,
            cached_rustudio_exe,
            cached_discord_pipe_available,
            cached_active_sessions,
            custom_version_hash_input,
            show_os_warning_modal: false,
            show_vc_runtime_modal,
            vc_runtime_installing: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            vc_runtime_result: std::sync::Arc::new(std::sync::Mutex::new(None)),
            vc_runtime_status: None,
            crash_doctor_guard_issues: None,
            icon_tex: None,
            cached_monitors,
            last_monitor_scan: Instant::now(),
            os_info,
            active_preview_theme,
            active_preview_custom_path,
            active_ui_theme: initial_ui_theme,
            active_ui_scale: initial_ui_scale,
            active_compact_density: initial_compact_density,
            flags_editor_id: None,
            online_flags,
            is_syncing_online_flags,
            online_flags_load_requested: false,
            log_mirror: {
                if !crate::launcher::gpu_driver::is_test_harness_active() {
                    crate::launcher::log_watcher::LogMirror::start_deferred(
                        crate::launcher::log_watcher::LogTargetFilter::Auto,
                    )
                } else {
                    crate::launcher::log_watcher::LogMirror::new()
                }
            },
            dev_console_search: String::new(),
            dev_console_level_filter: None,
            dev_console_channel_filter: None,
            dev_console_auto_scroll: true,
            dev_console_case_sensitive: false,
            dev_console_use_regex: false,
            dev_console_regex_error: None,
            dev_console_cached_gen: u64::MAX,
            dev_console_cached_search: String::new(),
            dev_console_cached_level: None,
            dev_console_cached_channel: None,
            dev_console_cached_case_sensitive: false,
            dev_console_cached_use_regex: false,
            dev_console_cached_entries: Vec::new(),
            dev_console_error_indices: Vec::new(),
            dev_console_error_cursor: None,
            dev_console_scroll_to_row: None,
            selected_server_history: std::collections::HashSet::new(),
            last_history_ping_poll: None,
            history_probe_active: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            history_probe_results: std::sync::Arc::new(std::sync::Mutex::new(None)),
            removed_closed_servers_log: Vec::new(),
            dismissed_closed_server_notices: std::collections::HashSet::new(),
            flags_highlighted_keys: Vec::new(),
            flags_highlight_start: None,
            flags_pending_scroll_to_editor: false,
            flags_pending_section_scroll: None,
            flags_collapse_visual_presets: false,
            flags_cached_hash: 0,
            flags_cached_len: usize::MAX,
            flags_cached_section_counts: Vec::new(),
            flags_cached_line_meta: Vec::new(),
            flags_cached_section_banners: Vec::new(),
            flags_cached_parsed_map: Ok(std::sync::Arc::new(serde_json::Map::new())),
            flags_cached_network_boost: None,
            cached_studio_player_diff: None,
            cached_titlebar_tier: None,
            boot_instant: Instant::now(),
            startup_ws_trimmed: false,
            last_interaction_at: Instant::now(),
            last_ws_trim_at: None,
            last_orphan_sweep: None,
            last_evicted_tab: initial_tab,
            last_evicted_mods_subtab: initial_mods_subtab,
            last_evicted_social_subtab: qol.social_sub_tab,
            is_closing: false,
            pending_startup_update_checks,
            startup_warm_slot: None,
            user_mutated_config_or_flags: false,
            user_mutated_state: false,
            shortcut_probe_active: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            shortcut_probe_results: std::sync::Arc::new(std::sync::Mutex::new(None)),
            quick_join_place_input: String::new(),
            quick_join_job_input: String::new(),
            new_profile_name_input: String::new(),
            new_mod_pack_name_input: String::new(),
            available_profiles: if crate::launcher::gpu_driver::is_test_harness_active() {
                Vec::new()
            } else {
                crate::profiles::ProfileManager::list_profiles()
            },
            bloxstrap_detected: if crate::launcher::gpu_driver::is_test_harness_active() {
                None
            } else {
                crate::profiles::ProfileManager::detect_bloxstrap()
            },
            mod_packs_cache: (Vec::new(), Vec::new(), None),
            cursor_preview_cache: None,
            cursor_maker_preview: None,
            audio_preview: crate::mods::audio_preview::AudioPreviewPlayer::default(),
            qol,
            cached_perf_diag: None,
            latency_bench_rx: None,
            latency_bench_result: None,
            hud_live_preview: crate::ui::overlay_hud::NativeHudCardCache::default(),
            hud_preview_sample_idx: 0,
            hud_preview_started_at: Instant::now(),
            session_effect_seed: Self::init_session_effect_seed(),
            last_display_power_gen,
            cached_main_hwnd: 0,
            cached_window_visibility: crate::launcher::process::WindowVisibilityState::Visible,
            last_visibility_probe: None,
            last_visible_time_secs: 0.0,
            is_window_visible_this_frame: true,
            is_focused_this_frame: true,
            has_pointer_this_frame: false,
            dashboard_hud_cards: Vec::new(),
            show_first_install_modal,
            first_install_connect_player: true,
            first_install_connect_studio: true,
            first_install_desktop_shortcut: true,
            first_install_taskbar_shortcut: true,
            post_update_notes_modal: None,
            post_update_notes_show_full: false,
            post_update_notes_checked: false,
        }
    }

    pub fn sanitize_captured_window_geometry(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) -> Option<(f32, f32, f32, f32)> {
        if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() {
            return None;
        }
        if x <= -10000.0 || y <= -10000.0 || x.abs() > 16384.0 || y.abs() > 16384.0 {
            return None;
        }
        if w < 400.0 || h < 300.0 || w > 8192.0 || h > 8192.0 {
            return None;
        }
        Some((x.round(), y.round(), w.round(), h.round()))
    }

    /// Converts egui viewport coordinates (which `egui-winit` divides by `ctx.zoom_factor()`)
    /// back into unscaled OS logical points before persisting so `ui_scale != 1.0` never
    /// compounds shrink/grow drift across restarts.
    pub fn capture_window_geometry_for_zoom(
        outer_min_x: f32,
        outer_min_y: f32,
        inner_w: f32,
        inner_h: f32,
        zoom_factor: f32,
    ) -> Option<(f32, f32, f32, f32)> {
        let zoom = if zoom_factor.is_finite() {
            zoom_factor.clamp(0.5, 4.0)
        } else {
            1.0
        };
        Self::sanitize_captured_window_geometry(
            outer_min_x * zoom,
            outer_min_y * zoom,
            inner_w * zoom,
            inner_h * zoom,
        )
    }

    #[cfg(windows)]
    fn query_system_dpi_scale() -> f32 {
        unsafe {
            use windows_sys::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, LOGPIXELSX};
            use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

            let user32: [u16; 11] = [
                b'u' as u16, b's' as u16, b'e' as u16, b'r' as u16, b'3' as u16, b'2' as u16,
                b'.' as u16, b'd' as u16, b'l' as u16, b'l' as u16, 0,
            ];
            let hmod = GetModuleHandleW(user32.as_ptr());
            if !hmod.is_null() {
                if let Some(proc_addr) = GetProcAddress(hmod, b"GetDpiForSystem\0".as_ptr()) {
                    let get_dpi_for_system: unsafe extern "system" fn() -> u32 =
                        std::mem::transmute(proc_addr);
                    let dpi = get_dpi_for_system();
                    if (96..=480).contains(&dpi) {
                        return (dpi as f32 / 96.0).clamp(1.0, 4.0);
                    }
                }
            }

            let hdc = GetDC(std::ptr::null_mut());
            if !hdc.is_null() {
                let dpi = GetDeviceCaps(hdc, LOGPIXELSX as i32);
                ReleaseDC(std::ptr::null_mut(), hdc);
                if (96..=480).contains(&dpi) {
                    return (dpi as f32 / 96.0).clamp(1.0, 4.0);
                }
            }
        }
        1.0
    }

    #[cfg(not(windows))]
    fn query_system_dpi_scale() -> f32 {
        1.0
    }

    pub fn resolve_restored_window_geometry_in_bounds(
        cfg: &AppConfig,
        primary_w: f32,
        primary_h: f32,
        work_rects: &[(f32, f32, f32, f32)],
    ) -> (f32, f32, f32, f32) {
        let safe_pw = if primary_w.is_finite() && primary_w >= 640.0 {
            primary_w
        } else {
            1280.0
        };
        let safe_ph = if primary_h.is_finite() && primary_h >= 440.0 {
            primary_h
        } else {
            800.0
        };
        let win_w = cfg
            .window_width
            .filter(|w| w.is_finite() && *w >= 400.0 && *w <= 8192.0)
            .map(|w| w.clamp(640.0, 7680.0))
            .unwrap_or(780.0);
        let win_h = cfg
            .window_height
            .filter(|h| h.is_finite() && *h >= 300.0 && *h <= 8192.0)
            .map(|h| h.clamp(440.0, 4320.0))
            .unwrap_or(580.0);

        let default_x = ((safe_pw - win_w) * 0.5).max(0.0);
        let default_y = ((safe_ph - win_h) * 0.5).max(0.0);

        let (Some(x), Some(y)) = (cfg.window_x, cfg.window_y) else {
            return (default_x, default_y, win_w, win_h);
        };
        if !x.is_finite() || !y.is_finite() || x <= -10000.0 || y <= -10000.0 {
            return (default_x, default_y, win_w, win_h);
        }

        let on_screen = if work_rects.is_empty() {
            x >= -win_w + 80.0 && y >= -win_h + 60.0 && x <= safe_pw - 80.0 && y <= safe_ph - 60.0
        } else {
            let right = x + win_w;
            let bottom = y + win_h;
            work_rects.iter().any(|&(ml, mt, mr, mb)| {
                let ix = (right.min(mr) - x.max(ml)).max(0.0);
                let iy = (bottom.min(mb) - y.max(mt)).max(0.0);
                ix >= 80.0 && iy >= 60.0
            })
        };

        if on_screen {
            (x, y, win_w, win_h)
        } else {
            (default_x, default_y, win_w, win_h)
        }
    }

    #[cfg(windows)]
    fn query_monitor_work_rects() -> Vec<(f32, f32, f32, f32)> {
        use windows_sys::Win32::Foundation::{BOOL, LPARAM, RECT};
        use windows_sys::Win32::Graphics::Gdi::{
            EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
        };

        unsafe extern "system" fn mon_cb(
            hmon: HMONITOR,
            _hdc: HDC,
            _lprc: *mut RECT,
            lparam: LPARAM,
        ) -> BOOL {
            let rects = &mut *(lparam as *mut Vec<(f32, f32, f32, f32)>);
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(hmon, &mut info) != 0 {
                let r = info.rcWork;
                rects.push((r.left as f32, r.top as f32, r.right as f32, r.bottom as f32));
            }
            1
        }

        let mut rects = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(mon_cb),
                &mut rects as *mut Vec<(f32, f32, f32, f32)> as LPARAM,
            );
        }
        rects
    }

    #[cfg(not(windows))]
    fn query_monitor_work_rects() -> Vec<(f32, f32, f32, f32)> {
        Vec::new()
    }

    #[allow(dead_code)]
    pub fn run() -> Result<(), eframe::Error> {
        Self::run_with_config(AppConfig::load())
    }

    pub fn run_with_config(config: AppConfig) -> Result<(), eframe::Error> {
        let warm_slot: std::sync::Arc<std::sync::Mutex<Option<StartupWarmData>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let egui_ctx_slot: std::sync::Arc<std::sync::Mutex<Option<egui::Context>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));

        if !crate::launcher::gpu_driver::is_test_harness_active() {
            let warm_bg = std::sync::Arc::clone(&warm_slot);
            let ctx_bg = std::sync::Arc::clone(&egui_ctx_slot);
            let cfg_bg = config.clone();
            std::thread::spawn(move || {
                let cached_roblox_running = crate::launcher::process::is_roblox_running();
                let cached_studio_running = crate::launcher::process::is_roblox_studio_running();
                let state = Self::clean_transient_state_if_idle(cached_roblox_running);
                let prev_unread_crash_id = state.last_unread_crash_report_id.clone();
                let is_registered = Installer::is_installed();
                let mut is_studio_registered = Installer::is_studio_registered();
                let mut model_assoc_status = Installer::model_file_association_status();
                if is_registered && cfg_bg.register_studio_protocol {
                    let target_exe = Installer::get_target_exe_path();
                    if !is_studio_registered
                        && crate::installer::registry::RegistryManager::register_studio_protocols(&target_exe).is_ok()
                    {
                        is_studio_registered = Installer::is_studio_registered();
                        model_assoc_status = Installer::model_file_association_status();
                    } else if matches!(
                        model_assoc_status,
                        crate::installer::registry::ModelAssociationStatus::NotRegistered
                    ) && !crate::installer::registry::RegistryManager::has_foreign_model_association()
                    {
                        if crate::installer::registry::RegistryManager::register_model_file_associations(&target_exe).is_ok() {
                            model_assoc_status = Installer::model_file_association_status();
                        }
                    }
                }
                let installed_version = RobloxUpdater::resolve_player_version_for_launch(&cfg_bg)
                    .or_else(RobloxUpdater::get_installed_version_fast)
                    .map(|(v, _)| v);
                let installed_studio_version = RobloxUpdater::find_local_studio().map(|s| s.version_name);
                let cached_rustudio_exe =
                    crate::launcher::fast_launch::FastLaunchEngine::resolve_rustudio_exe(&cfg_bg);
                let desktop_shortcut_exists = Installer::has_desktop_shortcut();
                let taskbar_shortcut_exists = Installer::has_taskbar_shortcut();
                let hw_specs = SmartFpsOptimizer::detect_hardware_specs();
                let monitors = DisplayManager::get_connected_monitors();
                let os_info = crate::launcher::os_compat::OsInfo::detect();
                let discord_pipe_available = crate::rpc::discord::DiscordRpc::is_discord_pipe_available();
                let active_sessions = if cached_roblox_running {
                    crate::launcher::server_tracker::ActiveServerState::get_active_sessions()
                } else {
                    Vec::new()
                };
                let flags_editor = FastFlagManager::get_live_flags_json(&cfg_bg, None);
                let studio_flags = FastFlagManager::get_live_studio_flags_json(&cfg_bg, None);

                if let Ok(mut guard) = warm_bg.lock() {
                    *guard = Some(StartupWarmData {
                        state,
                        cached_roblox_running,
                        cached_studio_running,
                        is_registered,
                        is_studio_registered,
                        model_assoc_status,
                        installed_version,
                        installed_studio_version,
                        cached_rustudio_exe,
                        desktop_shortcut_exists,
                        taskbar_shortcut_exists,
                        hw_specs,
                        monitors,
                        os_info,
                        discord_pipe_available,
                        active_sessions,
                        flags_editor,
                        studio_flags,
                    });
                }
                if let Ok(guard) = ctx_bg.lock() {
                    if let Some(ref ctx) = *guard {
                        ctx.request_repaint();
                    }
                }

                // Heavy system/driver/mod maintenance runs off the UI startup critical path.
                // Reload fresh config and re-check running Roblox processes right before writing XML/mods.
                crate::launcher::process::clean_orphan_roblox_zombies();
                let fresh_cfg = AppConfig::load();
                let flushed = crate::launcher::crash_reports::CrashReportManager::flush_pending_auto_sends(
                    &fresh_cfg,
                );
                let unread_changed =
                    AppState::load_raw().last_unread_crash_report_id != prev_unread_crash_id;
                if flushed > 0 || unread_changed {
                    if let Ok(guard) = ctx_bg.lock() {
                        if let Some(ref ctx) = *guard {
                            ctx.request_repaint();
                        }
                    }
                }
                let _ = crate::launcher::process::configure_crash_handler_for_installed(
                    fresh_cfg.disable_crash_handler,
                );
                let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_fps(
                    fresh_cfg.target_fps,
                );
                if !crate::launcher::process::is_roblox_running() {
                    let active_profile = fresh_cfg
                        .active_network_boost
                        .as_deref()
                        .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key);
                    let _ = FastFlagManager::apply_engine_xml_boost_profile_for_target_xml_only(
                        fresh_cfg.target_fps,
                        active_profile,
                        false,
                    );
                }
                if !crate::launcher::process::is_roblox_studio_running() {
                    FastFlagManager::sync_to_installed_studio(&fresh_cfg);
                }
                let _ = AssetModManager::apply_font_theme_to_installed(&fresh_cfg);
                let _ = AssetModManager::apply_sound_theme_to_installed(&fresh_cfg);
            });
        }

        let dpi_scale = Self::query_system_dpi_scale();
        let (screen_w, screen_h) = unsafe {
            let w = windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSCREEN,
            );
            let h = windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows_sys::Win32::UI::WindowsAndMessaging::SM_CYSCREEN,
            );
            (w as f32 / dpi_scale, h as f32 / dpi_scale)
        };
        let work_rects: Vec<(f32, f32, f32, f32)> = Self::query_monitor_work_rects()
            .into_iter()
            .map(|(l, t, r, b)| (l / dpi_scale, t / dpi_scale, r / dpi_scale, b / dpi_scale))
            .collect();
        let (pos_x, pos_y, win_w, win_h) =
            Self::resolve_restored_window_geometry_in_bounds(&config, screen_w, screen_h, &work_rects);

        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([win_w, win_h])
                .with_min_inner_size([640.0, 440.0])
                .with_position([pos_x, pos_y])
                .with_resizable(true)
                .with_decorations(false)
                .with_transparent(true)
                .with_icon(crate::assets::icon_data::get_icon_data())
                .with_title(format!("OxideStrap (v{})", env!("CARGO_PKG_VERSION")))
                .with_active(true),
            vsync: true,
            ..Default::default()
        };

        let config_for_creator = config;
        let warm_for_creator = std::sync::Arc::clone(&warm_slot);
        let ctx_for_creator = std::sync::Arc::clone(&egui_ctx_slot);

        eframe::run_native(
            "OxideStrap",
            options,
            Box::new(move |cc| {
                if let Ok(mut guard) = ctx_for_creator.lock() {
                    *guard = Some(cc.egui_ctx.clone());
                }
                crate::ui::style::StyleManager::setup_fonts_lazy_boot(&cc.egui_ctx, &config_for_creator);
                crate::ui::style::StyleManager::apply_theme_for_config(&cc.egui_ctx, &config_for_creator);
                crate::ui::style::StyleManager::apply_ui_scale_and_density(
                    &cc.egui_ctx,
                    config_for_creator.ui_scale,
                    config_for_creator.compact_density,
                );
                Ok(Box::new(MainWindow::new_fast_with_config(
                    config_for_creator,
                    warm_for_creator,
                )))
            }),
        )
    }

    fn has_fastflag_config_changed(a: &AppConfig, b: &AppConfig) -> bool {
        FastFlagManager::generate_flags(a) != FastFlagManager::generate_flags(b)
    }

    fn resolve_flags_watch_path(
        editing_studio_flags: bool,
        flags_disk_path: Option<&PathBuf>,
        config: &AppConfig,
    ) -> Option<PathBuf> {
        let path = if editing_studio_flags {
            flags_disk_path
                .cloned()
                .or_else(|| FastFlagManager::resolve_studio_client_app_settings_path(None))
        } else {
            flags_disk_path
                .cloned()
                .or_else(|| FastFlagManager::resolve_client_app_settings_path_for_config(Some(config), None))
        };
        if !editing_studio_flags
            && path.as_deref() == Some(Paths::roblox_client_settings_file().as_path())
        {
            let mods_file = Paths::oxidestrap_mods_client_settings_file();
            if mods_file.is_file() {
                return Some(mods_file);
            }
        }
        path
    }

    fn refresh_flags_disk_timestamp(&mut self) {
        let target_path = Self::resolve_flags_watch_path(
            self.editing_studio_flags,
            self.flags_disk_path.as_ref(),
            &self.config,
        );

        if let Some(path) = target_path {
            if let Ok(meta) = std::fs::metadata(&path) {
                if let Ok(modified) = meta.modified() {
                    self.flags_disk_last_modified = Some(modified);
                }
            }
        }
        self.flags_disk_last_poll = Instant::now();
    }

    pub(in crate::ui) fn switch_fastflags_profile_target(&mut self, to_studio: bool) {
        if self.editing_studio_flags == to_studio {
            return;
        }
        if self.qol.flags_live_autosave_since.take().is_some() {
            self.sync_and_autosave_live_editor();
        }
        // Stash current editor state before switching
        let current_tuple = (
            self.flags_editor_text.clone(),
            self.flags_editor_last_clean_text.clone(),
            self.flags_disk_path.clone(),
        );
        if self.editing_studio_flags {
            self.studio_flags_stash = Some(current_tuple);
        } else {
            self.player_flags_stash = Some(current_tuple);
        }

        self.editing_studio_flags = to_studio;
        self.flags_syntax_error = None;
        self.multi_cursors.clear();
        self.flags_alt_sel_start = None;
        self.flags_alt_sel_end = None;

        if to_studio {
            if let Some((text, clean, path)) = self.studio_flags_stash.clone() {
                self.flags_editor_text = text;
                self.flags_editor_last_clean_text = clean;
                self.flags_disk_path = path;
            } else {
                let (text, path) = FastFlagManager::get_live_studio_flags_json(&self.config, None);
                self.flags_editor_text = text.clone();
                self.flags_editor_last_clean_text = text;
                self.flags_disk_path = path;
            }
        } else if let Some((text, clean, path)) = self.player_flags_stash.clone() {
            self.flags_editor_text = text;
            self.flags_editor_last_clean_text = clean;
            self.flags_disk_path = path;
        } else {
            let (text, path) = FastFlagManager::get_live_flags_json(&self.config, None);
            self.flags_editor_text = text.clone();
            self.flags_editor_last_clean_text = text;
            self.flags_disk_path = path;
        }
        self.refresh_flags_disk_timestamp();
    }

    pub(in crate::ui) fn active_undo_history(&self) -> &crate::fastflags::manager::FastFlagUndoHistory {
        if self.editing_studio_flags {
            &self.studio_undo_history
        } else {
            &self.player_undo_history
        }
    }

    pub(in crate::ui) fn active_undo_history_mut(
        &mut self,
    ) -> &mut crate::fastflags::manager::FastFlagUndoHistory {
        if self.editing_studio_flags {
            &mut self.studio_undo_history
        } else {
            &mut self.player_undo_history
        }
    }

    pub(in crate::ui) fn record_active_flags_mutation(&mut self, next_text: String) {
        self.user_mutated_config_or_flags = true;
        let prev = self.flags_editor_text.clone();
        self.active_undo_history_mut().ensure_baseline(&prev);
        self.flags_editor_text = next_text;
        let updated = self.flags_editor_text.clone();
        self.active_undo_history_mut().record(&updated);
    }

    pub(in crate::ui) fn can_undo_flags(&self) -> bool {
        self.active_undo_history().can_undo()
    }

    pub(in crate::ui) fn can_redo_flags(&self) -> bool {
        self.active_undo_history().can_redo()
    }

    fn clear_textedit_internal_undoer(&self, ctx: &egui::Context) {
        let target_id = self
            .flags_editor_id
            .unwrap_or_else(|| egui::Id::new("flags_main_code_editor"));
        if let Some(mut state) = egui::text_edit::TextEditState::load(ctx, target_id) {
            state.clear_undoer();
            state.store(ctx, target_id);
        }
    }

    pub(in crate::ui) fn perform_flags_undo(&mut self, ctx: &egui::Context) -> bool {
        let restored = self.active_undo_history_mut().undo().map(|s| s.to_string());
        if let Some(text) = restored {
            self.flags_editor_text = text;
            self.clear_textedit_internal_undoer(ctx);
            self.sync_and_autosave_live_editor();
            self.status_msg = Some((
                "Undid FastFlags editor change.".to_string(),
                false,
                Instant::now(),
            ));
            true
        } else {
            false
        }
    }

    pub(in crate::ui) fn perform_flags_redo(&mut self, ctx: &egui::Context) -> bool {
        let restored = self.active_undo_history_mut().redo().map(|s| s.to_string());
        if let Some(text) = restored {
            self.flags_editor_text = text;
            self.clear_textedit_internal_undoer(ctx);
            self.sync_and_autosave_live_editor();
            self.status_msg = Some((
                "Redid FastFlags editor change.".to_string(),
                false,
                Instant::now(),
            ));
            true
        } else {
            false
        }
    }

    pub(in crate::ui) fn save_active_editor_flags(&mut self) -> Result<(usize, PathBuf), String> {
        let before_map = FastFlagManager::parse_flags_map_lenient(&self.flags_editor_text);
        if self.editing_studio_flags {
            let res = FastFlagManager::save_studio_from_json(&self.flags_editor_text, &mut self.config, None)?;
            let (sanitized_json, _) = FastFlagManager::get_live_studio_flags_json(&self.config, None);
            let after_map = FastFlagManager::parse_flags_map_lenient(&sanitized_json);
            if before_map != after_map {
                self.flags_editor_text = sanitized_json.clone();
                self.flags_editor_last_clean_text = sanitized_json;
                self.flags_highlighted_keys
                    .retain(|k| after_map.as_ref().map_or(false, |m| m.contains_key(k)));
            }
            self.studio_flags_stash = Some((
                self.flags_editor_text.clone(),
                self.flags_editor_text.clone(),
                Some(res.1.clone()),
            ));
            Ok(res)
        } else {
            let res = FastFlagManager::save_from_json(&self.flags_editor_text, &mut self.config, None)?;
            let canonical_json = FastFlagManager::get_live_flags_json(&self.config, None).0;
            let after_map = FastFlagManager::parse_flags_map_lenient(&canonical_json);
            if before_map != after_map {
                self.flags_editor_text = canonical_json.clone();
                self.flags_editor_last_clean_text = canonical_json;
                self.flags_highlighted_keys
                    .retain(|k| after_map.as_ref().map_or(false, |m| m.contains_key(k)));
            }
            self.player_flags_stash = Some((
                self.flags_editor_text.clone(),
                self.flags_editor_text.clone(),
                Some(res.1.clone()),
            ));
            Ok(res)
        }
    }

    pub(crate) fn should_request_theme_animation_repaint(
        is_minimized: bool,
        is_window_visible: bool,
        in_test_harness: bool,
        needs_theme_repaint: bool,
        themes_tab_animating: bool,
    ) -> bool {
        !is_minimized
            && is_window_visible
            && !in_test_harness
            && (needs_theme_repaint || themes_tab_animating)
    }

    pub(in crate::ui) fn adaptive_theme_animation_interval(
        current_tab: ActiveTab,
        ui_theme: crate::config::UiTheme,
        has_custom_animated_gif: bool,
        is_focused: bool,
        has_pointer: bool,
        since_last_interaction: Duration,
    ) -> Duration {
        let actively_interacting =
            is_focused && (has_pointer || since_last_interaction < Duration::from_secs(2));
        if actively_interacting || current_tab == ActiveTab::Themes {
            Duration::from_millis(33)
        } else if crate::ui::themes::ThemePalette::prefers_calm_fps(ui_theme)
            && !has_custom_animated_gif
        {
            Duration::from_millis(50)
        } else {
            Duration::from_millis(42)
        }
    }

    fn adaptive_hud_repaint_interval(&self) -> Option<Duration> {
        if !self.is_window_visible_this_frame {
            return None;
        }
        let actively_interacting = self.is_focused_this_frame
            && (self.has_pointer_this_frame
                || self.last_interaction_at.elapsed() < Duration::from_secs(2));
        if actively_interacting {
            Some(Duration::from_millis(33))
        } else {
            Some(Duration::from_millis(42))
        }
    }

    pub(in crate::ui) fn should_run_startup_ws_trim(
        in_test_harness: bool,
        startup_ws_trimmed: bool,
        uptime: Duration,
    ) -> bool {
        !in_test_harness && !startup_ws_trimmed && uptime >= Duration::from_secs(4)
    }

    pub(in crate::ui) fn should_trim_ws_on_themes_exit(
        in_test_harness: bool,
        since_last_trim: Option<Duration>,
    ) -> bool {
        !in_test_harness
            && since_last_trim.map_or(true, |elapsed| elapsed >= Duration::from_secs(15))
    }

    pub(in crate::ui) fn should_keep_log_mirror_active(
        current_tab: ActiveTab,
        is_minimized: bool,
        is_focused: bool,
        has_pointer: bool,
    ) -> bool {
        current_tab == ActiveTab::DeveloperConsole && !is_minimized && (is_focused || has_pointer)
    }

    pub(in crate::ui) fn should_spawn_server_history_probe(
        current_tab: ActiveTab,
        is_minimized: bool,
        is_focused: bool,
        has_history: bool,
        elapsed: Duration,
        in_test_harness: bool,
    ) -> bool {
        current_tab == ActiveTab::Dashboard
            && !is_minimized
            && is_focused
            && has_history
            && elapsed >= Duration::from_millis(5000)
            && !in_test_harness
    }

    pub(crate) fn format_game_dvr_status_line(
        game_dvr_capture_enabled: Option<bool>,
    ) -> Option<(&'static str, bool)> {
        match game_dvr_capture_enabled {
            Some(false) => Some(("Windows GameDVR Capture: Off (Optimal)", false)),
            Some(true) => Some((
                "Windows GameDVR Capture: Active (May reduce FPS / disable MPO Direct Flip -- disable in Windows Settings > Gaming > Captures if unused)",
                true,
            )),
            None => None,
        }
    }

    fn cached_allowlist_audit(
        ctx: &egui::Context,
        raw_json: &str,
        hash: u64,
        len: usize,
        is_studio: bool,
    ) -> std::sync::Arc<crate::fastflags::manager::AllowlistAuditReport> {
        #[derive(Clone)]
        struct CachedAllowlistAudit {
            hash: u64,
            len: usize,
            is_studio: bool,
            report: std::sync::Arc<crate::fastflags::manager::AllowlistAuditReport>,
        }

        let cache_id = egui::Id::new("oxidestrap_fastflags_allowlist_audit_cache");
        if let Some(cached) = ctx.data_mut(|d| d.get_temp::<CachedAllowlistAudit>(cache_id)) {
            if cached.hash == hash && cached.len == len && cached.is_studio == is_studio {
                return cached.report;
            }
        }
        let report = std::sync::Arc::new(FastFlagManager::audit_flags_allowlist(raw_json, is_studio));
        ctx.data_mut(|d| {
            d.insert_temp(
                cache_id,
                CachedAllowlistAudit {
                    hash,
                    len,
                    is_studio,
                    report: std::sync::Arc::clone(&report),
                },
            );
        });
        report
    }

    pub(crate) fn should_poll_background_watchers(
        cached_roblox_running: bool,
        cached_studio_running: bool,
        is_test_harness: bool,
        last_watcher_elapsed: Duration,
    ) -> bool {
        (cached_roblox_running || cached_studio_running)
            && !is_test_harness
            && last_watcher_elapsed >= Duration::from_millis(2000)
    }

    pub(crate) fn studio_watcher_pids_to_attach<F, G>(
        cached_studio_running: bool,
        enable_crash_reports: bool,
        enable_discord_rpc: bool,
        discord_enable_studio_rpc: bool,
        get_studio_pids: F,
        is_watcher_running: G,
    ) -> Vec<u32>
    where
        F: FnOnce() -> Vec<u32>,
        G: Fn(u32) -> bool,
    {
        if !cached_studio_running
            || (!enable_crash_reports && (!enable_discord_rpc || !discord_enable_studio_rpc))
        {
            return Vec::new();
        }
        get_studio_pids()
            .into_iter()
            .filter(|&pid| !is_watcher_running(pid))
            .collect()
    }

    pub(crate) fn is_safe_https_url(url: &str) -> bool {
        let trimmed = url.trim();
        trimmed
            .get(..8)
            .map_or(false, |prefix| prefix.eq_ignore_ascii_case("https://"))
            && trimmed.len() > 8
            && !trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    }

    pub(crate) fn format_dev_console_timestamp(ts: &str) -> &str {
        if ts.is_ascii() && ts.contains('T') {
            ts.get(11..19).unwrap_or(ts)
        } else {
            ts
        }
    }

    pub(crate) fn format_autocomplete_default_hint(default_val: &str) -> String {
        if default_val.chars().count() > 8 {
            let prefix: String = default_val.chars().take(5).collect();
            format!("{}...", prefix)
        } else {
            default_val.to_string()
        }
    }

    /// Saves `self.config` and updates `self.last_saved_config` ONLY on `Ok(())`,
    /// surfacing disk errors in `self.status_msg`.
    pub(in crate::ui) fn save_config_checked(&mut self) -> bool {
        self.user_mutated_config_or_flags = true;
        match self.config.save() {
            Ok(()) => {
                self.last_saved_config = self.config.clone();
                true
            }
            Err(e) => {
                self.status_msg = Some((
                    format!("Failed to save config: {}", e),
                    true,
                    Instant::now(),
                ));
                false
            }
        }
    }

    /// Persists `self.config` when Auto-Save is enabled; when Auto-Save is OFF,
    /// leaves `self.last_saved_config` untouched so manual Save stays armed.
    pub(in crate::ui) fn save_config_if_autosave(&mut self) -> bool {
        self.user_mutated_config_or_flags = true;
        if self.config.autosave_enabled {
            self.save_config_checked()
        } else {
            false
        }
    }

    pub(in crate::ui) fn save_settings(&mut self) {
        self.user_mutated_config_or_flags = true;
        self.qol.flags_live_autosave_since = None;
        self.qol.channel_dirty_since = None;
        self.qol.cursor_rename_dirty_since = None;
        let prev_saved = self.last_saved_config.clone();
        crate::launcher::process::set_multi_instance_enabled(self.config.multi_instance_enabled);
        let _ = crate::launcher::process::configure_crash_handler_for_installed(self.config.disable_crash_handler);

        if let Err(e) = self.config.save() {
            self.status_msg = Some((format!("Failed to save config: {}", e), true, Instant::now()));
        } else {
            self.last_saved_config = self.config.clone();
            self.status_msg = Some(("Settings successfully saved!".to_string(), false, Instant::now()));

            let fastflag_cfg_changed = Self::has_fastflag_config_changed(&self.config, &prev_saved);
            if self.flags_editor_text != self.flags_editor_last_clean_text {
                // The user explicitly edited the raw FastFlags JSON editor: save to the active profile (Player or Studio)
                if let Ok((_, target_path)) = self.save_active_editor_flags() {
                    self.flags_disk_path = Some(target_path);
                    self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                    self.last_saved_config = self.config.clone();
                    self.refresh_flags_disk_timestamp();
                }
            } else if !self.editing_studio_flags && fastflag_cfg_changed {
                // FastFlag presets were changed for Player: update live Player flags editor and apply to Roblox version
                if let Some((_, ref path)) = RobloxUpdater::resolve_player_version_for_launch(&self.config) {
                    let _ = FastFlagManager::apply_to_version(path, &self.config);
                } else {
                    let _ = FastFlagManager::sync_authoritative_mirrors_only(&self.config);
                }
                let (pretty, path_opt) = FastFlagManager::get_live_flags_json(&self.config, None);
                self.record_active_flags_mutation(pretty);
                self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                if path_opt.is_some() {
                    self.flags_disk_path = path_opt;
                }
                self.player_flags_stash = Some((
                    self.flags_editor_text.clone(),
                    self.flags_editor_last_clean_text.clone(),
                    self.flags_disk_path.clone(),
                ));
                self.flags_syntax_error = None;
                self.refresh_flags_disk_timestamp();
            }

            if self.editing_studio_flags && fastflag_cfg_changed {
                // Player preset controls changed while the Studio FastFlags editor tab is open:
                // still regenerate/apply Player flags and refresh player_flags_stash.
                if let Some((_, ref path)) = RobloxUpdater::resolve_player_version_for_launch(&self.config) {
                    let _ = FastFlagManager::apply_to_version(path, &self.config);
                } else {
                    let _ = FastFlagManager::sync_authoritative_mirrors_only(&self.config);
                }
                let (pretty, path_opt) = FastFlagManager::get_live_flags_json(&self.config, None);
                self.player_undo_history.record(&pretty);
                self.player_flags_stash = Some((pretty.clone(), pretty, path_opt));
            }

            let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_fps(self.config.target_fps);
            if !self.cached_roblox_running {
                let active_profile = self
                    .config
                    .active_network_boost
                    .as_deref()
                    .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key);
                let _ = FastFlagManager::apply_engine_xml_boost_profile_for_target_xml_only(
                    self.config.target_fps,
                    active_profile,
                    false,
                );
            }
            let _ = AssetModManager::apply_font_theme_to_installed(&self.config);
            let _ = AssetModManager::apply_sound_theme_to_installed(&self.config);
            let _ = AssetModManager::apply_cursor_theme_to_installed(&self.config);
            let _ = AssetModManager::sync_studio_cursor_overlay_to_installed(&self.config);
        }
    }

    #[allow(dead_code)]
    pub fn replace_config_and_refresh(&mut self, config: AppConfig) {
        self.config = config;
        self.refresh_after_config_replace();
    }

    #[allow(dead_code)]
    pub fn flags_editor_text(&self) -> &str {
        &self.flags_editor_text
    }

    #[allow(dead_code)]
    pub fn studio_flags_stash_text(&self) -> Option<&str> {
        self.studio_flags_stash.as_ref().map(|(t, _, _)| t.as_str())
    }

    #[allow(dead_code)]
    pub fn current_config(&self) -> &AppConfig {
        &self.config
    }

    pub fn refresh_after_config_replace(&mut self) {
        self.user_mutated_config_or_flags = true;
        self.config.roblox_channel = RobloxUpdater::normalize_channel_name(&self.config.roblox_channel);
        crate::launcher::process::set_multi_instance_enabled(self.config.multi_instance_enabled);
        let _ = crate::launcher::process::configure_crash_handler_for_installed(
            self.config.disable_crash_handler,
        );
        self.save_config_checked();

        if let Some((_, ref path)) = RobloxUpdater::resolve_player_version_for_launch(&self.config) {
            let _ = FastFlagManager::apply_profile_to_version(path, &self.config);
        } else {
            if let Some(ref disk_path) = self.flags_disk_path {
                if disk_path.file_name().and_then(|n| n.to_str()) == Some("ClientAppSettings.json")
                    && disk_path
                        .parent()
                        .and_then(|p| p.file_name())
                        .and_then(|n| n.to_str())
                        == Some("ClientSettings")
                {
                    if let Some(ver_dir) = disk_path.parent().and_then(|p| p.parent()) {
                        if ver_dir != crate::config::Paths::roblox_dir()
                            && ver_dir != crate::config::Paths::bloxstrap_dir().join("Modifications")
                            && ver_dir != crate::config::Paths::mods_dir()
                        {
                            let _ = FastFlagManager::apply_profile_to_version(ver_dir, &self.config);
                        }
                    }
                }
            }
            let _ = FastFlagManager::sync_authoritative_mirrors_only(&self.config);
        }
        self.installed_version = RobloxUpdater::resolve_player_version_for_launch(&self.config)
            .or_else(RobloxUpdater::get_installed_version_fast)
            .map(|(v, _)| v);
        let (pretty, path_opt) = FastFlagManager::get_live_flags_json(&self.config, None);
        self.player_flags_stash = Some((pretty.clone(), pretty.clone(), path_opt.clone()));
        self.player_undo_history.reset(pretty.clone());
        if !self.editing_studio_flags {
            self.flags_editor_text = pretty;
            self.flags_editor_last_clean_text = self.flags_editor_text.clone();
            if path_opt.is_some() {
                self.flags_disk_path = path_opt;
            }
            self.flags_syntax_error = None;
            self.refresh_flags_disk_timestamp();
        }
        let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_fps(self.config.target_fps);
        if !self.cached_roblox_running {
            let active_profile = self
                .config
                .active_network_boost
                .as_deref()
                .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key);
            let _ = FastFlagManager::apply_engine_xml_boost_profile_for_target_xml_only(
                self.config.target_fps,
                active_profile,
                false,
            );
        }
        let _ = AssetModManager::apply_font_theme_to_installed(&self.config);
        let _ = AssetModManager::apply_sound_theme_to_installed(&self.config);
        let _ = AssetModManager::apply_cursor_theme_to_installed(&self.config);
        let _ = AssetModManager::sync_studio_cursor_overlay_to_installed(&self.config);
        self.mod_packs_cache.2 = None;
    }

    pub(in crate::ui) fn reload_studio_flags_after_import(&mut self) {
        let (studio_pretty, studio_path_opt) = FastFlagManager::get_live_studio_flags_json(&self.config, None);
        self.studio_flags_stash = Some((
            studio_pretty.clone(),
            studio_pretty.clone(),
            studio_path_opt.clone(),
        ));
        self.studio_undo_history.reset(studio_pretty.clone());
        if self.editing_studio_flags {
            self.flags_editor_text = studio_pretty;
            self.flags_editor_last_clean_text = self.flags_editor_text.clone();
            if studio_path_opt.is_some() {
                self.flags_disk_path = studio_path_opt;
            }
            self.flags_syntax_error = None;
            self.refresh_flags_disk_timestamp();
        }
    }

    pub(in crate::ui) fn persist_window_ergonomics(&mut self, write_disk: bool) {
        let cur_tab = self.current_tab.as_config_key().to_string();
        self.config.last_active_tab = Some(cur_tab);
        if self.qol.geometry_dirty_since.is_some() {
            if let Some((gx, gy, gw, gh)) = self.qol.last_geometry_snapshot {
                self.config.window_x = Some(gx);
                self.config.window_y = Some(gy);
                self.config.window_width = Some(gw);
                self.config.window_height = Some(gh);
            }
            self.qol.geometry_dirty_since = None;
        }

        // Only update the 5 ergonomics fields on last_saved_config so check_autosave()
        // NEVER skips pending FastFlags/XML/mod updates.
        self.last_saved_config.window_x = self.config.window_x;
        self.last_saved_config.window_y = self.config.window_y;
        self.last_saved_config.window_width = self.config.window_width;
        self.last_saved_config.window_height = self.config.window_height;
        self.last_saved_config.last_active_tab = self.config.last_active_tab.clone();

        if write_disk {
            let _lock = crate::config::ConfigFileLock::acquire();
            let mut disk_cfg = match AppConfig::try_load_unlocked() {
                Ok(cfg) => cfg,
                Err(_) if !Paths::config_file().exists() => self.last_saved_config.clone(),
                Err(_) => return,
            };
            disk_cfg.window_x = self.config.window_x;
            disk_cfg.window_y = self.config.window_y;
            disk_cfg.window_width = self.config.window_width;
            disk_cfg.window_height = self.config.window_height;
            disk_cfg.last_active_tab = self.config.last_active_tab.clone();
            let _ = disk_cfg.save_unlocked();
        }
    }

    pub(in crate::ui) fn reset_saved_window_geometry(&mut self, ctx: &egui::Context) {
        self.config.window_x = None;
        self.config.window_y = None;
        self.config.window_width = None;
        self.config.window_height = None;
        let (vp_outer, vp_inner) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().inner_rect));
        let vp_zoom = ctx.zoom_factor();
        self.qol.last_geometry_snapshot = vp_outer.zip(vp_inner).and_then(|(outer, inner)| {
            Self::capture_window_geometry_for_zoom(
                outer.min.x,
                outer.min.y,
                inner.width(),
                inner.height(),
                vp_zoom,
            )
        });
        self.qol.geometry_dirty_since = None;
        self.persist_window_ergonomics(true);
    }

    fn flush_pending_autosave_on_exit(&mut self) {
        self.fps_slider_dragging = false;
        self.qol.channel_dirty_since = None;
        self.qol.cursor_rename_dirty_since = None;
        self.qol.flags_live_autosave_since = None;
        if self.config.autosave_enabled {
            self.run_autosave_if_dirty();
            if self.flags_editor_text != self.flags_editor_last_clean_text {
                if let Ok((_, target_path)) = self.save_active_editor_flags() {
                    self.flags_disk_path = Some(target_path);
                    self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                    self.last_saved_config = self.config.clone();
                }
            }
            if self.config != self.last_saved_config {
                self.save_config_checked();
            }
        }
        self.persist_window_ergonomics(true);
    }

    fn begin_fast_close(&mut self, ctx: &egui::Context) {
        if self.is_closing {
            return;
        }
        self.is_closing = true;
        self.flush_pending_autosave_on_exit();
        self.audio_preview.stop();
        self.log_mirror.signal_stop();
        crate::ui::drive_fast_close_frame(ctx);
    }

    fn poll_startup_warm_and_shortcuts(&mut self) {
        let warm_opt = self
            .startup_warm_slot
            .as_ref()
            .and_then(|slot| slot.try_lock().ok().and_then(|mut guard| guard.take()));
        if let Some(warm) = warm_opt {
            self.startup_warm_slot = None;
            if !self.user_mutated_state {
                self.state = warm.state;
                self.state_disk_cache = None;
            }
            self.cached_roblox_running = warm.cached_roblox_running;
            self.cached_studio_running = warm.cached_studio_running;
            self.is_registered = warm.is_registered;
            self.is_studio_registered = warm.is_studio_registered;
            self.model_assoc_status = warm.model_assoc_status;
            if !self.is_registered
                && !self.state.first_install_prompt_completed
                && !crate::launcher::gpu_driver::is_test_harness_active()
            {
                self.show_first_install_modal = true;
            }
            self.maybe_check_post_update_notes_after_state_ready();
            if warm.installed_version.is_some() {
                self.installed_version = warm.installed_version;
            }
            if warm.installed_studio_version.is_some() {
                self.installed_studio_version = warm.installed_studio_version;
            }
            self.cached_rustudio_exe = warm.cached_rustudio_exe;
            self.cached_desktop_shortcut_exists = warm.desktop_shortcut_exists;
            self.cached_taskbar_shortcut_exists = warm.taskbar_shortcut_exists;
            self.cached_hw_specs = warm.hw_specs;
            if !warm.monitors.is_empty() {
                self.cached_monitors = warm.monitors;
            }
            self.os_info = warm.os_info;
            self.cached_discord_pipe_available = warm.discord_pipe_available;
            self.cached_active_sessions = warm.active_sessions;
            if !self.user_mutated_config_or_flags {
                if !self.editing_studio_flags
                    && self.flags_editor_text == self.flags_editor_last_clean_text
                {
                    let (mut text, path) = warm.flags_editor;
                    Self::apply_startup_config_reconcile(&mut self.config, &mut text, &path);
                    self.last_saved_config = self.config.clone();
                    self.flags_editor_text = text.clone();
                    self.flags_editor_last_clean_text = text.clone();
                    self.flags_disk_path = path.clone();
                    self.player_undo_history.reset(text);
                    self.player_flags_stash = Some((
                        self.flags_editor_text.clone(),
                        self.flags_editor_last_clean_text.clone(),
                        path,
                    ));
                }
                let (studio_text, studio_path) = warm.studio_flags;
                if self.editing_studio_flags
                    && self.flags_editor_text == self.flags_editor_last_clean_text
                {
                    self.flags_editor_text = studio_text.clone();
                    self.flags_editor_last_clean_text = studio_text.clone();
                    self.flags_disk_path = studio_path.clone();
                    self.studio_undo_history.reset(studio_text.clone());
                } else if !self.studio_undo_history.can_undo() && !self.studio_undo_history.can_redo() {
                    self.studio_undo_history.reset(studio_text.clone());
                }
                self.studio_flags_stash = Some((studio_text.clone(), studio_text, studio_path));
                self.refresh_flags_disk_timestamp();
            }
        }

        if let Ok(mut guard) = self.shortcut_probe_results.try_lock() {
            if let Some((desk, task)) = guard.take() {
                self.cached_desktop_shortcut_exists = desk;
                self.cached_taskbar_shortcut_exists = task;
            }
        }
    }

    fn spawn_shortcut_probe(&mut self) {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return;
        }
        if self.shortcut_probe_active.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let active_flag = std::sync::Arc::clone(&self.shortcut_probe_active);
        let result_slot = std::sync::Arc::clone(&self.shortcut_probe_results);
        std::thread::spawn(move || {
            let _guard = ResetBoolOnDrop(active_flag);
            let desk = Installer::has_desktop_shortcut();
            let task = Installer::has_taskbar_shortcut();
            if let Ok(mut guard) = result_slot.lock() {
                *guard = Some((desk, task));
            }
        });
    }

    fn check_autosave(&mut self) {
        if self.is_closing {
            return;
        }
        if self.fps_slider_dragging
            || self.qol.channel_dirty_since.is_some()
            || self.qol.cursor_rename_dirty_since.is_some()
            || self.qol.flags_live_autosave_since.is_some()
        {
            return;
        }
        self.run_autosave_if_dirty();
    }

    fn run_autosave_if_dirty(&mut self) {
        if self.config.autosave_enabled && !self.fps_slider_dragging && self.config != self.last_saved_config {
            self.user_mutated_config_or_flags = true;
            let prev_saved = self.last_saved_config.clone();
            crate::launcher::process::set_multi_instance_enabled(self.config.multi_instance_enabled);
            if self.config.disable_crash_handler != prev_saved.disable_crash_handler {
                let _ = crate::launcher::process::configure_crash_handler_for_installed(self.config.disable_crash_handler);
            }
            if let Ok(()) = self.config.save() {
                self.last_saved_config = self.config.clone();

                let fastflag_cfg_changed = Self::has_fastflag_config_changed(&self.config, &prev_saved);
                if self.flags_editor_text != self.flags_editor_last_clean_text {
                    if let Ok((_, target_path)) = self.save_active_editor_flags() {
                        self.flags_disk_path = Some(target_path);
                        self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                        self.last_saved_config = self.config.clone();
                        self.refresh_flags_disk_timestamp();
                    }
                } else if !self.editing_studio_flags && fastflag_cfg_changed {
                    if let Some((_, ref path)) = RobloxUpdater::resolve_player_version_for_launch(&self.config) {
                        let _ = FastFlagManager::apply_to_version(path, &self.config);
                    } else {
                        let _ = FastFlagManager::sync_authoritative_mirrors_only(&self.config);
                    }
                    let (pretty, path_opt) = FastFlagManager::get_live_flags_json(&self.config, None);
                    self.record_active_flags_mutation(pretty);
                    self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                    if path_opt.is_some() {
                        self.flags_disk_path = path_opt;
                    }
                    self.player_flags_stash = Some((
                        self.flags_editor_text.clone(),
                        self.flags_editor_last_clean_text.clone(),
                        self.flags_disk_path.clone(),
                    ));
                    self.flags_syntax_error = None;
                    self.refresh_flags_disk_timestamp();
                }

                if self.editing_studio_flags && fastflag_cfg_changed {
                    if let Some((_, ref path)) = RobloxUpdater::resolve_player_version_for_launch(&self.config) {
                        let _ = FastFlagManager::apply_to_version(path, &self.config);
                    } else {
                        let _ = FastFlagManager::sync_authoritative_mirrors_only(&self.config);
                    }
                    let (pretty, path_opt) = FastFlagManager::get_live_flags_json(&self.config, None);
                    self.player_undo_history.record(&pretty);
                    self.player_flags_stash = Some((pretty.clone(), pretty, path_opt));
                }

                if self.config.target_fps != prev_saved.target_fps
                    || self.config.active_network_boost != prev_saved.active_network_boost
                {
                    let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_fps(self.config.target_fps);
                    if !self.cached_roblox_running {
                        let active_profile = self
                            .config
                            .active_network_boost
                            .as_deref()
                            .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key);
                        let _ = FastFlagManager::apply_engine_xml_boost_profile_for_target_xml_only(
                            self.config.target_fps,
                            active_profile,
                            false,
                        );
                    }
                }
                if self.config.font_theme != prev_saved.font_theme || self.config.custom_font_path != prev_saved.custom_font_path {
                    let _ = AssetModManager::apply_font_theme_to_installed(&self.config);
                }
                if self.config.sound_theme != prev_saved.sound_theme || self.config.custom_sound_path != prev_saved.custom_sound_path {
                    let _ = AssetModManager::apply_sound_theme_to_installed(&self.config);
                }
                if self.config.monitor_hz_cursor_overlay != prev_saved.monitor_hz_cursor_overlay
                    || self.config.apply_mods_to_studio != prev_saved.apply_mods_to_studio
                    || self.config.cursor_theme != prev_saved.cursor_theme
                    || self.config.custom_cursor_path != prev_saved.custom_cursor_path
                    || self.config.active_custom_cursor_theme_id != prev_saved.active_custom_cursor_theme_id
                    || self.config.custom_cursor_themes != prev_saved.custom_cursor_themes
                {
                    let _ = AssetModManager::sync_studio_cursor_overlay_to_installed(&self.config);
                }
            }
        }
    }

    fn sync_online_flags(&mut self) {
        if self.is_syncing_online_flags.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        self.online_flags_load_requested = true;
        let flags_clone = std::sync::Arc::clone(&self.online_flags);
        let syncing_clone = std::sync::Arc::clone(&self.is_syncing_online_flags);
        self.status_msg = Some(("Fetching all available FastFlags from Roblox CDN...".to_string(), false, Instant::now()));
        std::thread::spawn(move || {
            let _guard = ResetBoolOnDrop(syncing_clone);
            if let Ok(fetched) = crate::fastflags::catalog::CompactFlagCatalog::fetch_and_cache() {
                if let Ok(mut lock) = flags_clone.write() {
                    *lock = fetched;
                }
            }
        });
    }

    pub(in crate::ui) fn trigger_flags_highlight(&mut self, keys: Vec<String>, scroll_for_engine_boost: bool) {
        if keys.is_empty() {
            return;
        }
        if !self.config.highlight_updated_flags {
            self.flags_highlighted_keys.clear();
            self.flags_highlight_start = None;
            if scroll_for_engine_boost && self.config.auto_scroll_on_engine_boost {
                self.flags_pending_scroll_to_editor = true;
            }
            return;
        }
        // Keep accumulating all newly clicked/modified flags until the user focuses the editor or dismisses the highlight
        for k in keys {
            if !self.flags_highlighted_keys.contains(&k) {
                self.flags_highlighted_keys.push(k);
            }
        }
        self.flags_highlight_start = Some(Instant::now());
        if scroll_for_engine_boost && self.config.auto_scroll_on_engine_boost {
            self.flags_pending_scroll_to_editor = true;
        }
    }

    fn clear_flags_highlight(&mut self) {
        self.flags_highlighted_keys.clear();
        self.flags_highlight_start = None;
        self.flags_pending_scroll_to_editor = false;
    }

    fn push_auto_removed_notice_if_new(&mut self) {
        if let Some((ref notice_desc, notice_ts)) = self.state.last_auto_removed_server_notice {
            let now_unix = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            if now_unix.saturating_sub(notice_ts) < 45 {
                let msg = format!("Closed server automatically removed: {}", notice_desc);
                if !self.dismissed_closed_server_notices.contains(&msg)
                    && !self.removed_closed_servers_log.iter().any(|(m, _)| m == &msg)
                {
                    self.removed_closed_servers_log.push((msg, Instant::now()));
                }
            }
        }
    }

    pub(in crate::ui) fn sync_and_autosave_live_editor(&mut self) {
        let stripped = FastFlagManager::strip_json_comments(&self.flags_editor_text);
        match serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&stripped) {
            Ok(map) => {
                self.flags_syntax_error = None;
                if !self.editing_studio_flags {
                    FastFlagManager::sync_config_from_flags_map(&map, &mut self.config);
                }
                if self.config.autosave_enabled {
                    if let Ok((_, target_path)) = self.save_active_editor_flags() {
                        self.flags_disk_path = Some(target_path);
                        self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                        self.last_saved_config = self.config.clone();
                        self.refresh_flags_disk_timestamp();
                    }
                }
            }
            Err(e) => {
                self.flags_syntax_error = Some(e.to_string());
            }
        }
    }

    fn apply_preset_update(&mut self, update: crate::fastflags::manager::PresetUpdate) {
        if self.editing_studio_flags {
            return;
        }
        if let Ok(updated_json) = FastFlagManager::update_preset_in_json(&self.flags_editor_text, &update) {
            self.record_active_flags_mutation(updated_json);
            self.flags_syntax_error = None;

            let highlight_keys: Vec<String> = match &update {
                crate::fastflags::manager::PresetUpdate::Fps(_) => vec![
                    "DFIntTaskSchedulerTargetFps".to_string(),
                    "FFlagTaskSchedulerLimitTargetFpsTo240".to_string(),
                ],
                crate::fastflags::manager::PresetUpdate::Rendering(_) => vec![
                    "FFlagDebugGraphicsPreferD3D11".to_string(),
                    "FFlagDebugGraphicsPreferVulkan".to_string(),
                    "FFlagDebugGraphicsPreferD3D11FL10".to_string(),
                ],
                crate::fastflags::manager::PresetUpdate::Lighting(_) => vec![
                    "FFlagDebugForceFutureIsBrightPhase3".to_string(),
                    "DFFlagDebugRenderForceTechnologyVoxel".to_string(),
                ],
                crate::fastflags::manager::PresetUpdate::TextureQuality(_) => vec![
                    "DFFlagTextureQualityOverrideEnabled".to_string(),
                    "DFIntTextureQualityOverride".to_string(),
                ],
                crate::fastflags::manager::PresetUpdate::Msaa(_) => {
                    vec!["FIntAntialiasingQuality".to_string()]
                }
                crate::fastflags::manager::PresetUpdate::DisablePostFx(_) => {
                    vec!["FFlagDisablePostFx".to_string()]
                }
                crate::fastflags::manager::PresetUpdate::DisableGrass(_) => vec![
                    "FIntFRMMaxGrassDistance".to_string(),
                    "FIntFRMMinGrassDistance".to_string(),
                ],
                crate::fastflags::manager::PresetUpdate::MenuStyle(_) => {
                    vec!["FFlagEnableInGameMenuChrome".to_string()]
                }
                crate::fastflags::manager::PresetUpdate::ClassicBubbleChat(_) => {
                    vec!["FFlagEnableBubbleChatFromChatService".to_string()]
                }
                crate::fastflags::manager::PresetUpdate::DisableFaceAnim(_) => vec![
                    "FFlagDisableFaceAnim".to_string(),
                    "DFFlagEnableDynamicHeadByDefault".to_string(),
                ],
                crate::fastflags::manager::PresetUpdate::PhysicsSendRate(_) => {
                    vec!["DFIntS2PhysicsSenderRate".to_string()]
                }
                crate::fastflags::manager::PresetUpdate::NetworkPrediction(_) => vec![
                    "DFIntMaxAcceptableUpdateDelay".to_string(),
                    "DFIntClientPacketMaxDelayMs".to_string(),
                ],
                crate::fastflags::manager::PresetUpdate::HighThroughputPackets(_) => {
                    vec!["DFIntLargePacketQueueSizeCutoffMB".to_string()]
                }
            };
            self.trigger_flags_highlight(highlight_keys, false);

            if self.config.autosave_enabled {
                let mut preserved_config = self.config.clone();
                if let Ok((_, target_path)) = FastFlagManager::save_from_json(&self.flags_editor_text, &mut self.config, None) {
                    preserved_config.custom_flags = self.config.custom_flags.clone();
                    self.config = preserved_config;
                    self.flags_disk_path = Some(target_path);
                    self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                    self.last_saved_config = self.config.clone();
                    let _ = self.config.save();
                    self.refresh_flags_disk_timestamp();
                }
            }
        }
    }

    pub fn check_external_flags_disk_update(&mut self, ctx: &egui::Context) {
        if self.editing_studio_flags
            || self.fps_slider_dragging
            || self.flags_editor_text != self.flags_editor_last_clean_text
            || AppState::state_file_may_have_auto_profile_restore()
        {
            return;
        }
        let Some(path) = Self::resolve_flags_watch_path(
            self.editing_studio_flags,
            self.flags_disk_path.as_ref(),
            &self.config,
        ) else {
            return;
        };

        if !path.exists() {
            return;
        }
        if let Ok(meta) = std::fs::metadata(&path) {
            if let Ok(modified) = meta.modified() {
                let is_newer = match self.flags_disk_last_modified {
                    Some(last) => modified > last,
                    None => true,
                };
                if is_newer {
                    if let Ok(content) = std::fs::read_to_string(&path) {
                        if content != self.flags_editor_text {
                            self.record_active_flags_mutation(content.clone());
                            self.flags_editor_last_clean_text = content;
                            self.flags_disk_last_modified = Some(modified);
                            if self.flags_disk_path.is_none() {
                                self.flags_disk_path = Some(path.clone());
                            }
                            let stripped = FastFlagManager::strip_json_comments(&self.flags_editor_text);
                            if let Ok(parsed) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&stripped) {
                                FastFlagManager::sync_config_from_flags_map(&parsed, &mut self.config);
                                self.last_saved_config = self.config.clone();
                                self.player_flags_stash = Some((
                                    self.flags_editor_text.clone(),
                                    self.flags_editor_last_clean_text.clone(),
                                    self.flags_disk_path.clone(),
                                ));
                                self.flags_syntax_error = None;
                                self.status_msg = Some((
                                    "Synchronized with ClientAppSettings.json.".to_string(),
                                    false,
                                    Instant::now(),
                                ));
                            } else if let Err(e) = serde_json::from_str::<serde_json::Value>(&self.flags_editor_text) {
                                self.flags_syntax_error = Some(format!("External file JSON syntax error: {}", e));
                            }
                            ctx.request_repaint();
                        } else {
                            self.flags_disk_last_modified = Some(modified);
                        }
                    }
                }
            }
        }
    }

    fn reset_to_presets(&mut self) {
        let pretty = if self.editing_studio_flags {
            self.config.studio_custom_flags.clear();
            FastFlagManager::generate_studio_flags_pretty_json(&self.config)
        } else {
            FastFlagManager::generate_flags_pretty_json(&self.config)
        };
        self.record_active_flags_mutation(pretty);
        self.flags_syntax_error = None;
        if self.config.autosave_enabled {
            if let Ok((_, target_path)) = self.save_active_editor_flags() {
                self.flags_disk_path = Some(target_path);
                self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                self.last_saved_config = self.config.clone();
                self.refresh_flags_disk_timestamp();
            }
        }
    }

    #[allow(dead_code)]
    fn get_monitors(&self) -> &[crate::launcher::display::MonitorInfo] {
        &self.cached_monitors
    }

    pub(in crate::ui) fn insert_flag_presets_batch(
        &mut self,
        entries: &[(&str, serde_json::Value)],
        highlight: bool,
    ) {
        if entries.is_empty() {
            return;
        }
        let cleaned = FastFlagManager::strip_json_comments(&self.flags_editor_text);
        let mut map: serde_json::Map<String, serde_json::Value> = match serde_json::from_str(&cleaned) {
            Ok(m) => m,
            Err(_) => serde_json::Map::new(),
        };
        let mut keys = Vec::with_capacity(entries.len());
        for (key, val) in entries {
            map.insert((*key).to_string(), val.clone());
            keys.push((*key).to_string());
        }
        if self.editing_studio_flags {
            FastFlagManager::sanitize_studio_flags_map(&mut map);
            FastFlagManager::scrub_fake_community_flags(&mut map);
            keys.retain(|k| map.contains_key(k));
        }
        let formatted = FastFlagManager::format_flags_map_categorized(&map);
        self.record_active_flags_mutation(formatted);
        self.flags_syntax_error = None;
        if highlight && !keys.is_empty() {
            self.trigger_flags_highlight(keys.clone(), false);
        }
        if !self.editing_studio_flags {
            FastFlagManager::sync_config_from_flags_map(&map, &mut self.config);
        }
        if self.config.autosave_enabled {
            if let Ok((_, target_path)) = self.save_active_editor_flags() {
                self.flags_disk_path = Some(target_path);
                self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                self.last_saved_config = self.config.clone();
                self.refresh_flags_disk_timestamp();
            }
        }
        let msg = if keys.is_empty() {
            "No compatible preset flags applied.".to_string()
        } else if keys.len() == 1 {
            format!("Applied preset flag '{}' (highlighted in Live Code Editor).", keys[0])
        } else {
            format!("Applied {} preset flags (highlighted in Live Code Editor).", keys.len())
        };
        self.status_msg = Some((msg, false, Instant::now()));
    }

    fn insert_flag_preset(&mut self, key: &str, val: serde_json::Value) {
        self.insert_flag_presets_batch(&[(key, val)], true);
    }

    pub(in crate::ui) fn apply_engineering_preset(
        &mut self,
        preset: &crate::fastflags::presets::EngineeringPreset,
    ) {
        let mut map = FastFlagManager::parse_flags_map_lenient(&self.flags_editor_text)
            .unwrap_or_default();
        if crate::fastflags::presets::apply_preset_to_map(&mut map, preset.id) {
            let formatted = FastFlagManager::format_flags_map_categorized(&map);
            self.record_active_flags_mutation(formatted);
            self.flags_syntax_error = None;
            let highlight_keys: Vec<String> =
                preset.flags.iter().map(|(k, _)| (*k).to_string()).collect();
            self.trigger_flags_highlight(highlight_keys, false);
            if !self.editing_studio_flags {
                FastFlagManager::sync_config_from_flags_map(&map, &mut self.config);
            }
            if self.config.autosave_enabled {
                if let Ok((_, target_path)) = self.save_active_editor_flags() {
                    self.flags_disk_path = Some(target_path);
                    self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                    self.last_saved_config = self.config.clone();
                    self.refresh_flags_disk_timestamp();
                }
            }
            self.status_msg = Some((
                format!(
                    "Applied Engineering Preset '{}' ({} flags).",
                    preset.name,
                    preset.flags.len()
                ),
                false,
                Instant::now(),
            ));
        }
    }

    fn duplicate_lines(&mut self, sel_min: usize, sel_max: usize) {
        let lines: Vec<&str> = self.flags_editor_text.split('\n').collect();
        if sel_min >= 1 && sel_max <= lines.len() && sel_min <= sel_max {
            let mut new_lines = Vec::new();
            for (idx, line) in lines.iter().enumerate() {
                let line_num = idx + 1;
                new_lines.push(line.to_string());
                if line_num == sel_max {
                    for dup_idx in (sel_min - 1)..sel_max {
                        new_lines.push(lines[dup_idx].to_string());
                    }
                }
            }
            self.record_active_flags_mutation(new_lines.join("\n"));
            self.flags_alt_sel_start = None;
            self.flags_alt_sel_end = None;
            self.sync_and_autosave_live_editor();
            self.status_msg = Some((format!("Duplicated lines {}-{}", sel_min, sel_max), false, Instant::now()));
        }
    }

    fn delete_lines(&mut self, sel_min: usize, sel_max: usize) {
        let lines: Vec<&str> = self.flags_editor_text.split('\n').collect();
        if sel_min >= 1 && sel_max <= lines.len() && sel_min <= sel_max {
            let mut new_lines = Vec::new();
            for (idx, line) in lines.iter().enumerate() {
                let line_num = idx + 1;
                if line_num < sel_min || line_num > sel_max {
                    new_lines.push(line.to_string());
                }
            }
            self.record_active_flags_mutation(new_lines.join("\n"));
            self.flags_alt_sel_start = None;
            self.flags_alt_sel_end = None;
            self.sync_and_autosave_live_editor();
            self.status_msg = Some((format!("Deleted lines {}-{}", sel_min, sel_max), false, Instant::now()));
        }
    }

    fn toggle_comment_lines(&mut self, sel_min: usize, sel_max: usize) {
        let lines: Vec<&str> = self.flags_editor_text.split('\n').collect();
        if sel_min >= 1 && sel_max <= lines.len() && sel_min <= sel_max {
            let all_commented = (sel_min - 1..sel_max).all(|i| lines[i].trim_start().starts_with("//"));
            let mut new_lines = Vec::new();
            for (idx, line) in lines.iter().enumerate() {
                let line_num = idx + 1;
                if line_num >= sel_min && line_num <= sel_max {
                    if all_commented {
                        if let Some(pos) = line.find("//") {
                            let mut s = line[..pos].to_string();
                            let rest = &line[pos + 2..];
                            let rest = rest.strip_prefix(' ').unwrap_or(rest);
                            s.push_str(rest);
                            new_lines.push(s);
                        } else {
                            new_lines.push(line.to_string());
                        }
                    } else {
                        new_lines.push(format!("// {}", line));
                    }
                } else {
                    new_lines.push(line.to_string());
                }
            }
            self.record_active_flags_mutation(new_lines.join("\n"));
            self.sync_and_autosave_live_editor();
            self.status_msg = Some((format!("Toggled comments on lines {}-{}", sel_min, sel_max), false, Instant::now()));
        }
    }

    fn append_flag_to_editor(&mut self, flag_name: &str, default_val: serde_json::Value) {
        let cleaned = FastFlagManager::strip_json_comments(&self.flags_editor_text);
        let mut map: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&cleaned)
            .unwrap_or_default();
        map.insert(flag_name.to_string(), default_val);
        let formatted = FastFlagManager::format_flags_map_categorized(&map);
        self.record_active_flags_mutation(formatted);
        self.flags_syntax_error = None;
        self.trigger_flags_highlight(vec![flag_name.to_string()], false);
        if !self.editing_studio_flags {
            FastFlagManager::sync_config_from_flags_map(&map, &mut self.config);
        }
        if self.config.autosave_enabled {
            if let Ok((_, target_path)) = self.save_active_editor_flags() {
                self.flags_disk_path = Some(target_path);
                self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                self.last_saved_config = self.config.clone();
                self.refresh_flags_disk_timestamp();
            }
        }
        self.status_msg = Some((
            format!("Added {} to FastFlags (highlighted in Live Code Editor)!", flag_name),
            false,
            Instant::now(),
        ));
    }

    #[allow(dead_code)]
    fn import_and_append_file(&mut self, path: &std::path::Path) {
        match FastFlagManager::append_flags_from_file(&self.flags_editor_text, path) {
            Ok((merged, count)) => {
                self.record_active_flags_mutation(merged);
                self.flags_syntax_error = None;
                let file_name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".to_string());
                self.status_msg = Some((
                    format!("Appended {} flags from {}!", count, file_name),
                    false,
                    Instant::now(),
                ));
                self.sync_and_autosave_live_editor();
            }
            Err(e) => {
                self.status_msg = Some((format!("Import failed: {}", e), true, Instant::now()));
            }
        }
    }

    pub(in crate::ui) fn begin_import_diff_preview(&mut self, path: &std::path::Path) {
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "imported.json".to_string());
        match FastFlagManager::preview_import_merge_from_file(&self.flags_editor_text, path) {
            Ok(diff) => {
                self.pending_import_diff = Some(PendingFlagImportDiff {
                    source_label: file_name,
                    diff,
                });
            }
            Err(e) => {
                self.status_msg = Some((format!("Import preview failed: {}", e), true, Instant::now()));
            }
        }
    }

    #[allow(dead_code)]
    pub(in crate::ui) fn begin_import_diff_preview_from_str(
        &mut self,
        source_label: &str,
        imported_json: &str,
    ) -> Result<(), String> {
        match FastFlagManager::preview_import_merge(&self.flags_editor_text, imported_json) {
            Ok(diff) => {
                self.pending_import_diff = Some(PendingFlagImportDiff {
                    source_label: source_label.to_string(),
                    diff,
                });
                Ok(())
            }
            Err(e) => {
                self.status_msg = Some((format!("Import preview failed: {}", e), true, Instant::now()));
                Err(e)
            }
        }
    }

    pub(in crate::ui) fn confirm_pending_import_diff(&mut self) -> Result<usize, String> {
        let Some(pending) = self.pending_import_diff.take() else {
            return Err("No pending FastFlags import diff to confirm.".to_string());
        };
        let mut highlight_keys: Vec<String> =
            pending.diff.added.iter().map(|(k, _)| k.clone()).collect();
        for ch in &pending.diff.modified {
            highlight_keys.push(ch.key.clone());
        }
        let imported_count = pending.diff.imported_count;
        self.record_active_flags_mutation(pending.diff.merged_json);
        self.flags_syntax_error = None;
        self.trigger_flags_highlight(highlight_keys, false);
        self.sync_and_autosave_live_editor();
        self.status_msg = Some((
            format!(
                "Merged {} flags from {} (+{} added, ~{} modified, ={} unchanged).",
                imported_count,
                pending.source_label,
                pending.diff.added.len(),
                pending.diff.modified.len(),
                pending.diff.unchanged_count
            ),
            false,
            Instant::now(),
        ));
        Ok(imported_count)
    }

    pub(in crate::ui) fn cancel_pending_import_diff(&mut self) {
        self.pending_import_diff = None;
    }

    pub(in crate::ui) fn current_player_flags_json(&self) -> String {
        if !self.editing_studio_flags {
            self.flags_editor_text.clone()
        } else if let Some((ref txt, _, _)) = self.player_flags_stash {
            txt.clone()
        } else {
            FastFlagManager::get_live_flags_json(&self.config, None).0
        }
    }

    pub(in crate::ui) fn current_studio_flags_json(&self) -> String {
        if self.editing_studio_flags {
            self.flags_editor_text.clone()
        } else if let Some((ref txt, _, _)) = self.studio_flags_stash {
            txt.clone()
        } else {
            FastFlagManager::get_live_studio_flags_json(&self.config, None).0
        }
    }

    #[allow(dead_code)]
    pub(in crate::ui) fn compute_live_player_studio_diff(
        &self,
    ) -> Result<crate::fastflags::manager::FlagSyncDiffReport, String> {
        let player_raw = self.current_player_flags_json();
        let studio_raw = self.current_studio_flags_json();
        let player_map = FastFlagManager::parse_flags_map_lenient(&player_raw)
            .map_err(|e| format!("Player JSON error: {}", e))?;
        let studio_map = FastFlagManager::parse_flags_map_lenient(&studio_raw)
            .map_err(|e| format!("Studio JSON error: {}", e))?;
        let catalog_guard = self.online_flags.read().ok();
        let catalog_ref = catalog_guard.as_deref();
        Ok(FastFlagManager::compute_player_studio_diff_compact(
            &player_map,
            &studio_map,
            catalog_ref,
        ))
    }

    fn cached_live_player_studio_diff(
        &mut self,
    ) -> Result<std::sync::Arc<crate::fastflags::manager::FlagSyncDiffReport>, String> {
        use std::hash::{Hash, Hasher};
        self.ensure_online_flag_catalog_loaded();
        let player_raw = self.current_player_flags_json();
        let studio_raw = self.current_studio_flags_json();
        let mut hp = std::collections::hash_map::DefaultHasher::new();
        player_raw.hash(&mut hp);
        let p_hash = hp.finish();
        let mut hs = std::collections::hash_map::DefaultHasher::new();
        studio_raw.hash(&mut hs);
        let s_hash = hs.finish();
        let cat_len = self.online_flags.read().map(|c| c.len()).unwrap_or(0);
        if let Some((cp, cs, cl, ref cached)) = self.cached_studio_player_diff {
            if cp == p_hash && cs == s_hash && cl == cat_len {
                return cached.clone();
            }
        }
        let res = (|| {
            let player_map = FastFlagManager::parse_flags_map_lenient(&player_raw)
                .map_err(|e| format!("Player JSON error: {}", e))?;
            let studio_map = FastFlagManager::parse_flags_map_lenient(&studio_raw)
                .map_err(|e| format!("Studio JSON error: {}", e))?;
            let catalog_guard = self.online_flags.read().ok();
            let catalog_ref = catalog_guard.as_deref();
            Ok(std::sync::Arc::new(
                FastFlagManager::compute_player_studio_diff_compact(
                    &player_map,
                    &studio_map,
                    catalog_ref,
                ),
            ))
        })();
        self.cached_studio_player_diff = Some((p_hash, s_hash, cat_len, res.clone()));
        res
    }

    pub(in crate::ui) fn apply_player_to_studio_sync(
        &mut self,
        selected_keys: Option<&[String]>,
    ) -> Result<crate::fastflags::manager::FlagSyncCopyResult, String> {
        let player_raw = self.current_player_flags_json();
        let studio_raw = self.current_studio_flags_json();
        let player_map = FastFlagManager::parse_flags_map_lenient(&player_raw)
            .map_err(|e| format!("Player JSON error: {}", e))?;
        let mut studio_map = FastFlagManager::parse_flags_map_lenient(&studio_raw)
            .map_err(|e| format!("Studio JSON error: {}", e))?;

        let result = FastFlagManager::sync_player_to_studio_map(
            &player_map,
            &mut studio_map,
            selected_keys,
        );

        if !result.copied_keys.is_empty() {
            let formatted = FastFlagManager::format_flags_map_categorized(&studio_map);
            self.studio_undo_history.ensure_baseline(&studio_raw);
            self.studio_undo_history.record(&formatted);

            self.config.studio_custom_flags = studio_map
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();

            if self.editing_studio_flags {
                self.flags_editor_text = formatted.clone();
                self.flags_syntax_error = None;
                self.trigger_flags_highlight(result.copied_keys.clone(), false);
            }

            if self.config.autosave_enabled {
                let saved = FastFlagManager::save_studio_from_json(
                    &formatted,
                    &mut self.config,
                    None,
                )?;
                let target_path = saved.1;
                self.studio_flags_stash = Some((
                    formatted.clone(),
                    formatted.clone(),
                    Some(target_path.clone()),
                ));
                if self.editing_studio_flags {
                    self.flags_disk_path = Some(target_path);
                    self.flags_editor_last_clean_text = formatted;
                    self.refresh_flags_disk_timestamp();
                }
                self.last_saved_config = self.config.clone();
            } else {
                let prev_clean_and_path = self
                    .studio_flags_stash
                    .as_ref()
                    .map(|(_, c, p)| (c.clone(), p.clone()))
                    .unwrap_or_else(|| (studio_raw, None));
                self.studio_flags_stash = Some((
                    formatted,
                    prev_clean_and_path.0,
                    prev_clean_and_path.1,
                ));
            }
        }

        let summary = format!(
            "Player -> Studio sync: copied {} flag(s), skipped {} incompatible.",
            result.copied_keys.len(),
            result.skipped_incompatible.len()
        );
        self.status_msg = Some((summary, false, Instant::now()));
        Ok(result)
    }

    pub(in crate::ui) fn apply_studio_to_player_sync(
        &mut self,
        selected_keys: Option<&[String]>,
    ) -> Result<crate::fastflags::manager::FlagSyncCopyResult, String> {
        let studio_raw = self.current_studio_flags_json();
        let player_raw = self.current_player_flags_json();
        let studio_map = FastFlagManager::parse_flags_map_lenient(&studio_raw)
            .map_err(|e| format!("Studio JSON error: {}", e))?;
        let mut player_map = FastFlagManager::parse_flags_map_lenient(&player_raw)
            .map_err(|e| format!("Player JSON error: {}", e))?;

        let result = {
            let catalog_guard = self.online_flags.read().ok();
            let catalog_ref = catalog_guard.as_deref();
            FastFlagManager::sync_studio_to_player_map_compact(
                &studio_map,
                &mut player_map,
                selected_keys,
                catalog_ref,
            )
        };

        if !result.copied_keys.is_empty() {
            let formatted = FastFlagManager::format_flags_map_categorized(&player_map);
            self.player_undo_history.ensure_baseline(&player_raw);
            self.player_undo_history.record(&formatted);

            FastFlagManager::sync_config_from_flags_map(&player_map, &mut self.config);

            if !self.editing_studio_flags {
                self.flags_editor_text = formatted.clone();
                self.flags_syntax_error = None;
                self.trigger_flags_highlight(result.copied_keys.clone(), false);
            }

            if self.config.autosave_enabled {
                let saved = FastFlagManager::save_from_json(
                    &formatted,
                    &mut self.config,
                    None,
                )?;
                let target_path = saved.1;
                self.player_flags_stash = Some((
                    formatted.clone(),
                    formatted.clone(),
                    Some(target_path.clone()),
                ));
                if !self.editing_studio_flags {
                    self.flags_disk_path = Some(target_path);
                    self.flags_editor_last_clean_text = formatted;
                    self.refresh_flags_disk_timestamp();
                }
                self.last_saved_config = self.config.clone();
            } else {
                let prev_clean_and_path = self
                    .player_flags_stash
                    .as_ref()
                    .map(|(_, c, p)| (c.clone(), p.clone()))
                    .unwrap_or_else(|| (player_raw, None));
                self.player_flags_stash = Some((
                    formatted,
                    prev_clean_and_path.0,
                    prev_clean_and_path.1,
                ));
            }
        }

        let summary = format!(
            "Studio -> Player sync: copied {} flag(s), skipped {} incompatible.",
            result.copied_keys.len(),
            result.skipped_incompatible.len()
        );
        self.status_msg = Some((summary, false, Instant::now()));
        Ok(result)
    }

    fn get_autocomplete_context(&self, cursor_char_idx: usize) -> Option<EditorTokenContext> {
        let text = &self.flags_editor_text;
        if text.is_empty() {
            return None;
        }
        let chars: Vec<char> = text.chars().collect();
        let total_chars = chars.len();
        let cursor = cursor_char_idx.min(total_chars);

        // Find line start and end
        let mut line_start = cursor;
        while line_start > 0 && chars[line_start - 1] != '\n' {
            line_start -= 1;
        }
        let mut line_end = cursor;
        while line_end < total_chars && chars[line_end] != '\n' {
            line_end += 1;
        }

        let line_text: String = chars[line_start..line_end].iter().collect();
        let trimmed_line = line_text.trim();
        if trimmed_line == "{" || trimmed_line == "}" {
            return None;
        }

        // Check if there is a colon on this line before cursor
        let colon_pos = chars[line_start..cursor].iter().position(|&c| c == ':');

        if let Some(rel_colon) = colon_pos {
            let abs_colon = line_start + rel_colon;
            // Check if cursor is after a trailing comma on this line
            let has_comma_before_cursor = chars[abs_colon..cursor].iter().any(|&c| c == ',');
            if has_comma_before_cursor {
                return None;
            }

            // Extract key before colon to see if it's boolean
            let key_str: String = chars[line_start..abs_colon]
                .iter()
                .filter(|&&c| c.is_alphanumeric() || c == '_')
                .collect();
            let is_boolean = key_str.starts_with("FFlag")
                || key_str.starts_with("DFFlag")
                || key_str.starts_with("SFFlag")
                || crate::fastflags::catalog::FlagCatalog::ALL_FLAGS.iter().any(|f| f.name == key_str && f.flag_type.eq_ignore_ascii_case("bool"));

            // Check if inside quotes after colon
            let quotes_before = chars[abs_colon + 1..cursor].iter().filter(|&&c| c == '"').count();
            if quotes_before == 1 {
                let quote_open_rel = chars[abs_colon + 1..cursor].iter().position(|&c| c == '"').unwrap();
                let quote_open_abs = abs_colon + 1 + quote_open_rel;
                let quote_close_rel = chars[cursor..line_end].iter().position(|&c| c == '"');
                let quote_close_abs = if let Some(qc) = quote_close_rel {
                    cursor + qc
                } else {
                    line_end
                };

                let token: String = chars[quote_open_abs + 1..quote_close_abs].iter().collect();
                Some(EditorTokenContext::Value {
                    token,
                    token_start: quote_open_abs + 1,
                    token_end: quote_close_abs,
                    is_boolean,
                    inside_quotes: true,
                })
            } else if quotes_before == 0 {
                // Not inside quotes, but after colon (e.g. ` "Key": |` or ` "Key": Tr|`)
                let mut start = cursor;
                while start > abs_colon + 1 && chars[start - 1].is_alphanumeric() {
                    start -= 1;
                }
                let mut end = cursor;
                while end < line_end && chars[end].is_alphanumeric() {
                    end += 1;
                }
                let token: String = chars[start..end].iter().collect();
                Some(EditorTokenContext::Value {
                    token,
                    token_start: start,
                    token_end: end,
                    is_boolean,
                    inside_quotes: false,
                })
            } else {
                // quotes_before >= 2: cursor is after the value closing quote (e.g. `"Key": "True"|`)
                None
            }
        } else {
            // Key context (before colon or on new line)
            let quotes_before = chars[line_start..cursor].iter().filter(|&&c| c == '"').count();
            if quotes_before == 1 {
                let quote_open_rel = chars[line_start..cursor].iter().position(|&c| c == '"').unwrap();
                let quote_open_abs = line_start + quote_open_rel;
                let quote_close_rel = chars[cursor..line_end].iter().position(|&c| c == '"');
                let quote_close_abs = if let Some(qc) = quote_close_rel {
                    cursor + qc
                } else {
                    chars[cursor..line_end].iter().position(|&c| c == ':').map(|cp| cursor + cp).unwrap_or(line_end)
                };

                let token: String = chars[quote_open_abs + 1..quote_close_abs].iter().collect();
                Some(EditorTokenContext::Key {
                    token,
                    token_start: quote_open_abs + 1,
                    token_end: quote_close_abs,
                    inside_quotes: true,
                })
            } else if quotes_before == 0 {
                let line_prefix = &chars[line_start..cursor];
                let is_whitespace_only = line_prefix.iter().all(|c| c.is_whitespace());
                if is_whitespace_only && (cursor == line_end || chars[cursor..line_end].iter().all(|c| c.is_whitespace())) {
                    return Some(EditorTokenContext::Key {
                        token: String::new(),
                        token_start: cursor,
                        token_end: cursor,
                        inside_quotes: false,
                    });
                }

                let mut start = cursor;
                while start > line_start && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') {
                    start -= 1;
                }
                let mut end = cursor;
                while end < line_end && (chars[end].is_alphanumeric() || chars[end] == '_') {
                    end += 1;
                }
                let token: String = chars[start..end].iter().collect();
                Some(EditorTokenContext::Key {
                    token,
                    token_start: start,
                    token_end: end,
                    inside_quotes: false,
                })
            } else {
                // quotes_before >= 2: cursor is after the key closing quote (e.g. ` "Key"|:`)
                None
            }
        }
    }

    #[allow(dead_code)]
    fn get_caret_token_info(&self, cursor_char_idx: usize) -> Option<(String, usize, usize)> {
        match self.get_autocomplete_context(cursor_char_idx) {
            Some(EditorTokenContext::Key { token, token_start, token_end, .. }) => Some((token, token_start, token_end)),
            Some(EditorTokenContext::Value { token, token_start, token_end, .. }) => Some((token, token_start, token_end)),
            None => None,
        }
    }

    fn commit_autocomplete_suggestion(
        &mut self,
        ctx: &egui::Context,
        flag: &crate::fastflags::catalog::CatalogFlag,
        context: &EditorTokenContext,
    ) {
        let chars: Vec<char> = self.flags_editor_text.chars().collect();
        let total_chars = chars.len();

        match context {
            EditorTokenContext::Key { token_start, token_end, inside_quotes, .. } => {
                let mut line_start = *token_start;
                while line_start > 0 && chars[line_start - 1] != '\n' {
                    line_start -= 1;
                }
                let mut line_end = *token_end;
                while line_end < total_chars && chars[line_end] != '\n' {
                    line_end += 1;
                }

                let has_colon_after = chars[*token_end..line_end].iter().any(|&c| c == ':');

                let replace_start = if *inside_quotes {
                    if *token_start > line_start && chars[*token_start - 1] == '"' {
                        *token_start - 1
                    } else {
                        *token_start
                    }
                } else if *token_start > line_start && chars[*token_start - 1] == '"' {
                    *token_start - 1
                } else {
                    *token_start
                };

                let replace_end = if *inside_quotes {
                    if *token_end < line_end && chars[*token_end] == '"' {
                        *token_end + 1
                    } else {
                        *token_end
                    }
                } else if *token_end < line_end && chars[*token_end] == '"' {
                    *token_end + 1
                } else {
                    *token_end
                };

                let (replacement, new_cursor_pos) = if has_colon_after {
                    let r = format!("\"{}\"", flag.name);
                    let c = replace_start + r.chars().count();
                    (r, c)
                } else {
                    let line_prefix: String = chars[line_start..replace_start].iter().collect();
                    let indent = if line_prefix.trim().is_empty() && !line_prefix.is_empty() {
                        ""
                    } else if line_prefix.is_empty() {
                        "  "
                    } else {
                        ""
                    };
                    let r = format!("{}\"{}\": {},", indent, flag.name, flag.default_val_str);
                    let colon_idx = r.find(':').unwrap_or(0);
                    let val_offset = if flag.default_val_str.starts_with('"') {
                        colon_idx + 3 // directly inside value quote: `"Flag": "|True",`
                    } else {
                        colon_idx + 2 // on the number: `"Flag": |0,`
                    };
                    let c = replace_start + val_offset;
                    (r, c)
                };

                let prefix: String = chars[..replace_start].iter().collect();
                let suffix: String = chars[replace_end..].iter().collect();
                self.record_active_flags_mutation(format!("{}{}{}", prefix, replacement, suffix));
                self.autocomplete_dismissed_token = None;
                self.flags_last_primary_cursor = Some(new_cursor_pos);

                let target_id = self.flags_editor_id.unwrap_or_else(|| egui::Id::new("flags_main_code_editor"));
                let mut state = egui::text_edit::TextEditState::load(ctx, target_id).unwrap_or_default();
                state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(new_cursor_pos))));
                state.store(ctx, target_id);
            }
            EditorTokenContext::Value { token_start, token_end, inside_quotes, .. } => {
                let (replace_start, replace_end, replacement, new_cursor_pos) = if *inside_quotes {
                    let r = flag.name.to_string();
                    let c = *token_start + r.chars().count();
                    (*token_start, *token_end, r, c)
                } else {
                    let r = if flag.default_val_str.starts_with('"') {
                        format!("\"{}\"", flag.name)
                    } else {
                        flag.name.to_string()
                    };
                    let c = *token_start + r.chars().count();
                    (*token_start, *token_end, r, c)
                };

                let prefix: String = chars[..replace_start].iter().collect();
                let suffix: String = chars[replace_end..].iter().collect();
                self.record_active_flags_mutation(format!("{}{}{}", prefix, replacement, suffix));
                self.autocomplete_dismissed_token = None;
                self.flags_last_primary_cursor = Some(new_cursor_pos);

                let target_id = self.flags_editor_id.unwrap_or_else(|| egui::Id::new("flags_main_code_editor"));
                let mut state = egui::text_edit::TextEditState::load(ctx, target_id).unwrap_or_default();
                state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(new_cursor_pos))));
                state.store(ctx, target_id);
            }
        }

        self.sync_and_autosave_live_editor();
    }

    pub const FPS_SLIDER_MIN: u32 = 0;
    pub const FPS_SLIDER_MAX_FINITE: u32 = 500;
    pub const FPS_SLIDER_UNCAPPED_POS: f64 = 501.0;

    pub fn fps_to_slider_pos(target_fps: u32) -> f64 {
        if target_fps > Self::FPS_SLIDER_MAX_FINITE {
            Self::FPS_SLIDER_UNCAPPED_POS
        } else {
            target_fps as f64
        }
    }

    pub fn slider_pos_to_fps(pos: f64) -> u32 {
        if pos >= (Self::FPS_SLIDER_MAX_FINITE as f64) + 0.5 {
            crate::config::UNLIMITED_FPS
        } else {
            (pos.round() as i64).clamp(Self::FPS_SLIDER_MIN as i64, Self::FPS_SLIDER_MAX_FINITE as i64) as u32
        }
    }

    pub fn parse_fps_slider_text(text: &str) -> Option<f64> {
        let lower = text.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return None;
        }
        if lower.contains("uncap") || lower.contains("unlim") || lower == "max" {
            return Some(Self::FPS_SLIDER_UNCAPPED_POS);
        }
        let cleaned = lower
            .trim_end_matches("fps")
            .trim_end_matches("hz")
            .trim();
        let parsed = cleaned.parse::<f64>().ok()?;
        if !parsed.is_finite() {
            return None;
        }
        if parsed >= crate::config::UNLIMITED_FPS as f64 {
            Some(Self::FPS_SLIDER_UNCAPPED_POS)
        } else if parsed >= Self::FPS_SLIDER_MAX_FINITE as f64 {
            Some(Self::FPS_SLIDER_MAX_FINITE as f64)
        } else if parsed <= Self::FPS_SLIDER_MIN as f64 {
            Some(Self::FPS_SLIDER_MIN as f64)
        } else {
            Some(parsed.round())
        }
    }

    pub fn compute_autocomplete_popup_layout(
        caret_screen_pos: egui::Pos2,
        caret_height: f32,
        editor_rect: egui::Rect,
        screen_rect: egui::Rect,
        match_count: usize,
    ) -> (egui::Pos2, egui::Pos2, f32, f32, f32) {
        let list_width = 288.0_f32.min((screen_rect.width() - 20.0).max(160.0));
        let doc_width = 244.0_f32;
        let item_height = 23.0_f32;
        let header_height = 28.0_f32;
        let visible_items = match_count.clamp(1, 6);
        let list_height = (visible_items as f32) * item_height;
        let total_list_height = header_height + list_height + 10.0;
        let caret_clearance = 6.0_f32;
        let edge_pad = 10.0_f32;

        let below_y = caret_screen_pos.y + caret_height + caret_clearance;
        let space_below = (screen_rect.max.y - edge_pad) - below_y;
        let space_above = (caret_screen_pos.y - caret_clearance) - (screen_rect.min.y + edge_pad);

        let max_list_y = (screen_rect.max.y - total_list_height - edge_pad)
            .max(screen_rect.min.y + edge_pad);
        let list_y = if space_below >= total_list_height || space_below >= space_above {
            below_y.clamp(screen_rect.min.y + edge_pad, max_list_y)
        } else {
            (caret_screen_pos.y - total_list_height - caret_clearance)
                .clamp(screen_rect.min.y + edge_pad, max_list_y)
        };

        let min_x = editor_rect.min.x.max(screen_rect.min.x + edge_pad);
        let max_x = (screen_rect.max.x - list_width - edge_pad).max(min_x);
        // Anchor just right of the caret so existing flag keys on the left stay visible
        let list_x = (caret_screen_pos.x + 10.0).clamp(min_x, max_x);

        let gap = 8.0_f32;
        let right_doc_x = list_x + list_width + gap;
        let left_doc_x = list_x - doc_width - gap;
        let doc_height_est = 132.0_f32;

        let (doc_x, doc_y) = if right_doc_x + doc_width <= screen_rect.max.x - edge_pad {
            let max_doc_y = (screen_rect.max.y - doc_height_est - edge_pad).max(screen_rect.min.y + edge_pad);
            (right_doc_x, list_y.min(max_doc_y))
        } else if left_doc_x >= screen_rect.min.x + edge_pad {
            let max_doc_y = (screen_rect.max.y - doc_height_est - edge_pad).max(screen_rect.min.y + edge_pad);
            (left_doc_x, list_y.min(max_doc_y))
        } else {
            // Compact stacked fallback only on very narrow viewports, still avoiding the caret line
            let stacked_below_y = list_y + total_list_height + 6.0;
            if stacked_below_y + doc_height_est <= screen_rect.max.y - edge_pad
                && list_y > caret_screen_pos.y
            {
                (list_x, stacked_below_y)
            } else {
                let stacked_above_y = (list_y - doc_height_est - 6.0).max(screen_rect.min.y + edge_pad);
                (list_x, stacked_above_y)
            }
        };

        (
            egui::pos2(list_x, list_y),
            egui::pos2(doc_x, doc_y),
            list_width,
            list_height,
            doc_width,
        )
    }

    fn render_roblox_studio_autocomplete_popup(
        &mut self,
        ui: &mut egui::Ui,
        caret_screen_pos: egui::Pos2,
        caret_height: f32,
        editor_rect: egui::Rect,
        context: &EditorTokenContext,
        matches: &[&'static crate::fastflags::catalog::CatalogFlag],
    ) {
        if matches.is_empty() {
            return;
        }

        let screen_rect = ui.ctx().screen_rect();
        let (list_pos, doc_pos, list_width, list_height, doc_width) =
            Self::compute_autocomplete_popup_layout(
                caret_screen_pos,
                caret_height,
                editor_rect,
                screen_rect,
                matches.len(),
            );

        // Active OxideStrap UI theme palette
        let palette = crate::ui::themes::ThemePalette::for_config(&self.config);
        let menu_bg = palette.window_bg;
        let container_bg = palette.card_bg;
        let border_subtle = palette.card_border;
        let accent_blue = palette.button_hover_stroke;
        let accent_cyan = palette.accent_primary;
        let hover_fill = palette.button_hover_fill;
        let select_fill = palette.selection_fill;
        let select_stroke = palette.selection_stroke;
        let text_primary = palette.text_primary;
        let text_muted = palette.text_muted;

        let item_height = 23.0_f32;
        let selected_idx = self.autocomplete_selected_index.min(matches.len().saturating_sub(1));
        let mut clicked_flag = None;
        let mut close_clicked = false;

        egui::Area::new(egui::Id::new("autocomplete_floating_area"))
            .order(egui::Order::Foreground)
            .fixed_pos(list_pos)
            .interactable(true)
            .show(ui.ctx(), |ui| {
                egui::Frame::none()
                    .fill(menu_bg)
                    .stroke(egui::Stroke::new(1.0_f32, border_subtle))
                    .rounding(egui::Rounding::same(8.0))
                    .inner_margin(egui::Margin::same(0.0))
                    .show(ui, |ui| {
                        ui.set_width(list_width);

                        // Header Dock matching OxideStrap menu card header
                        egui::Frame::none()
                            .fill(container_bg)
                            .rounding(egui::Rounding {
                                nw: 8.0,
                                ne: 8.0,
                                sw: 0.0,
                                se: 0.0,
                            })
                            .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.colored_label(
                                        accent_cyan,
                                        egui::RichText::new("OXIDE AUTOCOMPLETE")
                                            .size(10.0)
                                            .strong(),
                                    );
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("x")
                                                        .size(10.5)
                                                        .color(text_muted),
                                                )
                                                .frame(false),
                                            )
                                            .on_hover_text("Dismiss (Esc)")
                                            .clicked()
                                        {
                                            close_clicked = true;
                                        }
                                        ui.label(
                                            egui::RichText::new(format!("{}/{}", selected_idx + 1, matches.len()))
                                                .size(9.5)
                                                .color(text_muted),
                                        );
                                    });
                                });
                            });

                        let divider_rect = ui.available_rect_before_wrap();
                        let top_line = egui::Rect::from_min_size(
                            divider_rect.min,
                            egui::vec2(list_width, 1.0),
                        );
                        ui.painter().rect_filled(top_line, 0.0, border_subtle);
                        ui.add_space(3.0);

                        // Candidate List Dock
                        egui::ScrollArea::vertical()
                            .max_height(list_height)
                            .drag_to_scroll(false)
                            .show(ui, |ui| {
                                for (i, flag) in matches.iter().enumerate() {
                                    let is_cur_sel = i == selected_idx;
                                    let (badge_text, badge_fg, badge_bg) = if flag.name.starts_with("DFInt") || flag.name.starts_with("FInt") || flag.flag_type == "int" {
                                        ("[#]", egui::Color32::from_rgb(80, 230, 140), egui::Color32::from_rgb(14, 45, 28))
                                    } else if flag.name.starts_with("DFString") || flag.name.starts_with("FString") || flag.flag_type == "string" {
                                        ("[S]", egui::Color32::from_rgb(255, 195, 75), egui::Color32::from_rgb(48, 34, 14))
                                    } else if flag.name.starts_with("FFlag") || flag.name.starts_with("DFFlag") || flag.name.starts_with("SFFlag") || flag.flag_type == "bool" || flag.flag_type == "Bool" {
                                        ("[B]", accent_cyan, egui::Color32::from_rgb(12, 42, 62))
                                    } else {
                                        ("[F]", egui::Color32::from_rgb(145, 190, 255), egui::Color32::from_rgb(24, 38, 68))
                                    };

                                    let (row_outer, response) = ui.allocate_exact_size(
                                        egui::vec2(list_width, item_height),
                                        egui::Sense::click(),
                                    );
                                    let rect = row_outer.shrink2(egui::vec2(4.0, 1.0));
                                    if is_cur_sel {
                                        ui.painter().rect(
                                            rect,
                                            egui::Rounding::same(5.0),
                                            select_fill,
                                            egui::Stroke::new(1.0_f32, select_stroke),
                                        );
                                        let accent_pill = egui::Rect::from_min_max(
                                            egui::pos2(rect.min.x + 1.0, rect.min.y + 3.0),
                                            egui::pos2(rect.min.x + 3.5, rect.max.y - 3.0),
                                        );
                                        ui.painter().rect_filled(accent_pill, 1.5, accent_cyan);
                                    } else if response.hovered() {
                                        ui.painter().rect_filled(rect, egui::Rounding::same(5.0), hover_fill);
                                    }

                                    if response.clicked() {
                                        clicked_flag = Some(*flag);
                                    }

                                    // Badge pill
                                    let badge_rect = egui::Rect::from_min_size(
                                        egui::pos2(rect.min.x + 7.0, rect.center().y - 8.0),
                                        egui::vec2(21.0, 16.0),
                                    );
                                    ui.painter().rect_filled(badge_rect, 4.0, badge_bg);
                                    ui.painter().text(
                                        badge_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        badge_text,
                                        egui::FontId::monospace(9.5),
                                        badge_fg,
                                    );

                                    // Concise display name with clean clipping so it never collides with default hint
                                    let right_hint_space = 52.0_f32;
                                    let text_x = rect.min.x + 33.0;
                                    let max_name_chars = (((rect.max.x - right_hint_space - text_x) / 6.6).floor() as usize).max(12);
                                    let display_name = if flag.name.chars().count() > max_name_chars {
                                        let trunc: String = flag.name.chars().take(max_name_chars.saturating_sub(3)).collect();
                                        format!("{}...", trunc)
                                    } else {
                                        flag.name.to_string()
                                    };

                                    let name_color = if is_cur_sel { egui::Color32::WHITE } else { text_primary };
                                    ui.painter().text(
                                        egui::pos2(text_x, rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        display_name,
                                        egui::FontId::monospace(11.0),
                                        name_color,
                                    );

                                    let val_hint = Self::format_autocomplete_default_hint(flag.default_val_str);
                                    ui.painter().text(
                                        egui::pos2(rect.max.x - 6.0, rect.center().y),
                                        egui::Align2::RIGHT_CENTER,
                                        val_hint,
                                        egui::FontId::monospace(9.5),
                                        if is_cur_sel { egui::Color32::from_rgb(205, 225, 255) } else { text_muted },
                                    );
                                }
                            });
                        ui.add_space(4.0);
                    });
            });

        // Side-by-Side Documentation Card (skip if neither side nor non-overlapping vertical space fits)
        let total_list_h = 28.0 + list_height + 10.0;
        let doc_height_est = 132.0_f32;
        let list_rect = egui::Rect::from_min_size(list_pos, egui::vec2(list_width, total_list_h));
        let doc_rect = egui::Rect::from_min_size(doc_pos, egui::vec2(doc_width, doc_height_est));
        let doc_fits_cleanly = !list_rect.intersects(doc_rect)
            && doc_rect.min.x >= screen_rect.min.x + 4.0
            && doc_rect.max.x <= screen_rect.max.x - 4.0
            && doc_rect.min.y >= screen_rect.min.y + 4.0
            && doc_rect.max.y <= screen_rect.max.y - 4.0;
        let selected_flag = matches[selected_idx];
        if doc_fits_cleanly {
            egui::Area::new(egui::Id::new("autocomplete_doc_area"))
                .order(egui::Order::Foreground)
                .fixed_pos(doc_pos)
                .interactable(false)
                .show(ui.ctx(), |ui| {
                    egui::Frame::none()
                        .fill(menu_bg)
                        .stroke(egui::Stroke::new(1.0_f32, accent_blue))
                        .rounding(egui::Rounding::same(8.0))
                        .inner_margin(egui::Margin::same(0.0))
                        .show(ui, |ui| {
                            ui.set_width(doc_width);

                            egui::Frame::none()
                                .fill(container_bg)
                                .rounding(egui::Rounding {
                                    nw: 8.0,
                                    ne: 8.0,
                                    sw: 0.0,
                                    se: 0.0,
                                })
                                .inner_margin(egui::Margin::symmetric(9.0, 5.0))
                                .show(ui, |ui| {
                                    let default_hint = Self::format_autocomplete_default_hint(
                                        selected_flag.default_val_str,
                                    );
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(selected_flag.category.as_str())
                                                .size(10.0)
                                                .color(accent_cyan)
                                                .strong(),
                                        );
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(format!("Default: {}", default_hint))
                                                        .size(9.5)
                                                        .color(egui::Color32::from_rgb(135, 200, 255)),
                                                )
                                                .truncate(),
                                            );
                                        });
                                    });
                                });

                            egui::Frame::none()
                                .inner_margin(egui::Margin::symmetric(9.0, 7.0))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(selected_flag.name)
                                                .font(egui::FontId::monospace(10.5))
                                                .color(egui::Color32::WHITE)
                                                .strong(),
                                        )
                                        .wrap(),
                                    );
                                    ui.add_space(3.0);
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(selected_flag.description)
                                                .size(10.5)
                                                .color(text_primary),
                                        )
                                        .wrap(),
                                    );
                                    ui.add_space(5.0);
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new("Tab/Enter Insert | Esc Close | Ctrl+Space")
                                                .size(9.0)
                                                .color(text_muted),
                                        )
                                        .wrap(),
                                    );
                                });
                        });
                });
        }

        if close_clicked {
            self.autocomplete_dismissed_token = Some(context.token().to_string());
            self.autocomplete_click_suppressed = true;
        } else if let Some(flag) = clicked_flag {
            self.commit_autocomplete_suggestion(ui.ctx(), flag, context);
        }
    }

    fn start_install_task(&self) {
        if self.install_task_active.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        if let Ok(mut p) = self.install_progress_pct.lock() {
            *p = 0.05;
        }
        if let Ok(mut m) = self.install_status_msg.lock() {
            *m = "Connecting to Roblox CDN...".to_string();
        }
        if let Ok(mut r) = self.install_result.lock() {
            *r = None;
        }

        let active_flag = self.install_task_active.clone();
        let pct_arc = self.install_progress_pct.clone();
        let msg_arc = self.install_status_msg.clone();
        let res_arc = self.install_result.clone();
        let channel = RobloxUpdater::normalize_channel_name(&self.config.roblox_channel);

        std::thread::spawn(move || {
            let _guard = ResetBoolOnDrop(active_flag);
            let res = RobloxUpdater::install_latest_for_channel(&channel, |pct, msg| {
                if let Ok(mut p) = pct_arc.lock() {
                    *p = pct;
                }
                if let Ok(mut m) = msg_arc.lock() {
                    *m = msg.to_string();
                }
            });
            if let Ok(mut r) = res_arc.lock() {
                *r = Some(res.map(|(guid, _)| guid));
            }
        });
    }

    pub(in crate::ui) fn start_update_check(&self) {
        if self.update_check_active.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let active_flag = self.update_check_active.clone();
        let res_arc = self.update_check_result.clone();
        let auto_alert = self.config.auto_alert_roblox_update;
        let installed = self.installed_version.clone();
        let channel = RobloxUpdater::normalize_channel_name(&self.config.roblox_channel);
        std::thread::spawn(move || {
            let _guard = ResetBoolOnDrop(active_flag);
            let res = RobloxUpdater::fetch_latest_version_for_channel(&channel);
            if let Ok(ref remote) = res {
                let latest_guid = &remote.client_version_upload;
                let is_newer = match installed {
                    Some(ref inst) => inst != latest_guid,
                    None => true,
                };
                if is_newer && auto_alert {
                    let mut should_notify = false;
                    let _ = AppState::update_atomic(|state| {
                        if state.last_notified_roblox_version.as_deref() != Some(latest_guid) {
                            state.last_notified_roblox_version = Some(latest_guid.clone());
                            should_notify = true;
                        }
                    });
                    if should_notify {
                        crate::launcher::notification::OsNotifier::send_notification(
                            "Roblox Update Available",
                            &format!(
                                "A new Roblox client update ({}) has been released! Open OxideStrap to update.",
                                latest_guid
                            ),
                        );
                    }
                }
            }
            if let Ok(mut r) = res_arc.lock() {
                *r = Some(res.map(|r| r.client_version_upload));
            }
        });
    }

    fn start_studio_install_task(&self) {
        if self
            .studio_install_active
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        if let Ok(mut p) = self.studio_install_pct.lock() {
            *p = 0.05;
        }
        if let Ok(mut m) = self.studio_install_msg.lock() {
            *m = "Connecting to Roblox Studio CDN...".to_string();
        }
        if let Ok(mut r) = self.studio_install_result.lock() {
            *r = None;
        }

        let active_flag = self.studio_install_active.clone();
        let pct_arc = self.studio_install_pct.clone();
        let msg_arc = self.studio_install_msg.clone();
        let res_arc = self.studio_install_result.clone();

        std::thread::spawn(move || {
            let _guard = ResetBoolOnDrop(active_flag);
            let res = RobloxStudioUpdater::install_latest_studio(|pct, msg| {
                if let Ok(mut p) = pct_arc.lock() {
                    *p = pct;
                }
                if let Ok(mut m) = msg_arc.lock() {
                    *m = msg.to_string();
                }
            });
            if let Ok(mut r) = res_arc.lock() {
                *r = Some(res.map(|(guid, _)| guid));
            }
        });
    }

    fn start_studio_update_check(&self) {
        if self
            .studio_update_check_active
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        let active_flag = self.studio_update_check_active.clone();
        let res_arc = self.studio_update_check_result.clone();
        let auto_alert = self.config.auto_alert_roblox_update;
        let installed = self.installed_studio_version.clone();

        std::thread::spawn(move || {
            let _guard = ResetBoolOnDrop(active_flag);
            let res = RobloxStudioUpdater::fetch_latest_studio_version();
            if let Ok(ref remote) = res {
                let latest_guid = &remote.client_version_upload;
                let is_newer = match installed {
                    Some(ref inst) => inst != latest_guid,
                    None => false,
                };
                if is_newer && auto_alert {
                    let mut should_notify = false;
                    let _ = AppState::update_atomic(|state| {
                        if state.last_notified_studio_version.as_deref() != Some(latest_guid) {
                            state.last_notified_studio_version = Some(latest_guid.clone());
                            should_notify = true;
                        }
                    });
                    if should_notify {
                        crate::launcher::notification::OsNotifier::send_notification(
                            "Roblox Studio Update Available",
                            &format!(
                                "A new Roblox Studio build ({}) is available! Open OxideStrap to update.",
                                latest_guid
                            ),
                        );
                    }
                }
            }
            if let Ok(mut r) = res_arc.lock() {
                *r = Some(res.map(|r| r.client_version_upload));
            }
        });
    }

    fn request_shortcut_action(&mut self, want_desktop: bool, want_taskbar: bool) {
        self.cached_desktop_shortcut_exists = Installer::has_desktop_shortcut();
        self.cached_taskbar_shortcut_exists = Installer::has_taskbar_shortcut();

        match (want_desktop, want_taskbar) {
            (true, false) => {
                if self.cached_desktop_shortcut_exists {
                    self.pending_shortcut_prompt = Some(PendingShortcutPrompt::Desktop);
                } else {
                    self.execute_shortcut_action(true, false);
                }
            }
            (false, true) => {
                if self.cached_taskbar_shortcut_exists {
                    self.pending_shortcut_prompt = Some(PendingShortcutPrompt::Taskbar);
                } else {
                    self.execute_shortcut_action(false, true);
                }
            }
            (true, true) => {
                if self.cached_desktop_shortcut_exists || self.cached_taskbar_shortcut_exists {
                    self.pending_shortcut_prompt = Some(PendingShortcutPrompt::Both {
                        desktop_exists: self.cached_desktop_shortcut_exists,
                        taskbar_exists: self.cached_taskbar_shortcut_exists,
                    });
                } else {
                    self.execute_shortcut_action(true, true);
                }
            }
            (false, false) => {}
        }
    }

    fn execute_shortcut_action(&mut self, do_desktop: bool, do_taskbar: bool) {
        let target_exe = Installer::resolve_shortcut_target_exe();
        let mut errs = Vec::new();
        let mut done = Vec::new();

        if do_desktop {
            match Installer::send_shortcut_to_desktop(&target_exe) {
                Ok(_) => done.push("Desktop"),
                Err(e) => errs.push(e),
            }
        }
        if do_taskbar {
            match Installer::pin_shortcut_to_taskbar(&target_exe) {
                Ok(_) => done.push("Taskbar"),
                Err(e) => errs.push(e),
            }
        }

        self.cached_desktop_shortcut_exists = Installer::has_desktop_shortcut();
        self.cached_taskbar_shortcut_exists = Installer::has_taskbar_shortcut();
        self.last_shortcut_poll = Instant::now();

        if !done.is_empty() && !errs.is_empty() {
            self.status_msg = Some((
                format!(
                    "OxideStrap shortcut added to {}! {}",
                    done.join(" and "),
                    errs.join(" | ")
                ),
                false,
                Instant::now(),
            ));
        } else if !errs.is_empty() {
            self.status_msg = Some((errs.join(" | "), true, Instant::now()));
        } else if !done.is_empty() {
            self.status_msg = Some((
                format!(
                    "OxideStrap shortcut added to {}!",
                    done.join(" and ")
                ),
                false,
                Instant::now(),
            ));
        }
    }

    fn trigger_unified_max_fps(&mut self) {
        self.trigger_smart_fps_mode(crate::launcher::fps_optimizer::SmartFpsMode::UnifiedMaxFpsVulkan);
    }

    #[allow(dead_code)]
    fn trigger_lossless_maximize_fps(&mut self) {
        self.trigger_smart_fps_mode(crate::launcher::fps_optimizer::SmartFpsMode::LosslessZeroDowngrade);
    }

    #[allow(dead_code)]
    fn trigger_ultra_low_input_lag(&mut self) {
        self.trigger_smart_fps_mode(crate::launcher::fps_optimizer::SmartFpsMode::UltraLowInputLag);
    }

    #[allow(dead_code)]
    fn trigger_smart_maximize_fps(&mut self) {
        self.trigger_smart_fps_mode(crate::launcher::fps_optimizer::SmartFpsMode::BalancedHardwareAuto);
    }

    fn trigger_smart_fps_mode(&mut self, mode: crate::launcher::fps_optimizer::SmartFpsMode) {
        if self.editing_studio_flags {
            self.switch_fastflags_profile_target(false);
        }
        self.cached_hw_specs = SmartFpsOptimizer::detect_hardware_specs();
        let res = match mode {
            crate::launcher::fps_optimizer::SmartFpsMode::UnifiedMaxFpsVulkan => {
                SmartFpsOptimizer::apply_unified_max_fps_vulkan(&self.flags_editor_text, &mut self.config)
            }
            crate::launcher::fps_optimizer::SmartFpsMode::LosslessZeroDowngrade => {
                SmartFpsOptimizer::apply_lossless_maximize_fps(&self.flags_editor_text, &mut self.config)
            }
            crate::launcher::fps_optimizer::SmartFpsMode::UltraLowInputLag => {
                SmartFpsOptimizer::apply_ultra_low_input_lag(&self.flags_editor_text, &mut self.config)
            }
            crate::launcher::fps_optimizer::SmartFpsMode::BalancedHardwareAuto => {
                SmartFpsOptimizer::apply_smart_maximize_fps(&self.flags_editor_text, &mut self.config)
            }
        };
        match res {
            Ok((plan, updated_json)) => {
                self.record_active_flags_mutation(updated_json);
                self.flags_syntax_error = None;
                self.trigger_flags_highlight(
                    vec![
                        "DFIntTaskSchedulerTargetFps".to_string(),
                        "FFlagTaskSchedulerLimitTargetFpsTo240".to_string(),
                        "FFlagDebugGraphicsPreferD3D11".to_string(),
                        "FFlagDebugGraphicsPreferVulkan".to_string(),
                        "FIntAntialiasingQuality".to_string(),
                        "DFIntS2PhysicsSenderRate".to_string(),
                        "FIntTaskSchedulerThreadMin".to_string(),
                    ],
                    false,
                );

                let mut preserved_config = self.config.clone();
                if let Ok((_, target_path)) = self.save_active_editor_flags() {
                    preserved_config.custom_flags = self.config.custom_flags.clone();
                    self.config = preserved_config;
                    self.flags_disk_path = Some(target_path);
                    self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                }
                if let Some((_, ref path)) = RobloxUpdater::resolve_player_version_for_launch(&self.config) {
                    let _ = FastFlagManager::apply_to_version(path, &self.config);
                }
                let _ = crate::launcher::process::configure_crash_handler_for_installed(
                    self.config.disable_crash_handler,
                );
                self.cached_perf_diag = None;
                self.save_config_checked();
                self.refresh_flags_disk_timestamp();

                let fps_str = if plan.target_fps >= crate::config::UNLIMITED_FPS {
                    "Uncapped (9999 FPS)".to_string()
                } else {
                    format!("{} FPS", plan.target_fps)
                };
                let api_str = match plan.rendering_api {
                    crate::config::RenderingApi::Vulkan => "Vulkan",
                    crate::config::RenderingApi::Direct3D11 => "Direct3D 11",
                    crate::config::RenderingApi::Direct3D10 => "Direct3D 10",
                    crate::config::RenderingApi::Automatic => "Automatic",
                };
                let label = match mode {
                    crate::launcher::fps_optimizer::SmartFpsMode::UnifiedMaxFpsVulkan => format!(
                        "Maximized FPS & Minimized Latency ({} + {} + Crash Handler Off + All Optimizations)!",
                        fps_str, api_str
                    ),
                    crate::launcher::fps_optimizer::SmartFpsMode::LosslessZeroDowngrade => format!(
                        "Zero-Downgrade FPS Boost applied ({} -> {}, 100% Native Visuals)!",
                        plan.tier.display_name(),
                        fps_str
                    ),
                    crate::launcher::fps_optimizer::SmartFpsMode::UltraLowInputLag => format!(
                        "Ultra-Low Input Lag preset applied ({}, GPU Ultra + 1:1 Pointer + 0.5ms Timer, 100% Native Visuals)!",
                        fps_str
                    ),
                    crate::launcher::fps_optimizer::SmartFpsMode::BalancedHardwareAuto => format!(
                        "Maximized FPS for your PC ({} -> {})!",
                        plan.tier.display_name(),
                        fps_str
                    ),
                };
                self.status_msg = Some((label, false, Instant::now()));
            }
            Err(e) => {
                self.status_msg = Some((
                    format!("Smart FPS Optimizer error: {}", e),
                    true,
                    Instant::now(),
                ));
            }
        }
    }

    fn trigger_restore_smart_fps(&mut self) {
        if self.editing_studio_flags {
            self.switch_fastflags_profile_target(false);
        }
        match SmartFpsOptimizer::restore_previous_settings(&self.flags_editor_text, &mut self.config) {
            Ok(restored_json) => {
                self.record_active_flags_mutation(restored_json);
                self.flags_syntax_error = None;
                let mut preserved_config = self.config.clone();
                if let Ok((_, target_path)) = self.save_active_editor_flags() {
                    preserved_config.custom_flags = self.config.custom_flags.clone();
                    self.config = preserved_config;
                    self.flags_disk_path = Some(target_path);
                    self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                }
                if let Some((_, ref path)) = RobloxUpdater::resolve_player_version_for_launch(&self.config) {
                    let _ = FastFlagManager::apply_to_version(path, &self.config);
                }
                let _ = crate::launcher::process::configure_crash_handler_for_installed(
                    self.config.disable_crash_handler,
                );
                self.cached_perf_diag = None;
                self.save_config_checked();
                self.refresh_flags_disk_timestamp();
                self.status_msg = Some((
                    "Restored your previous FPS & Graphics settings!".to_string(),
                    false,
                    Instant::now(),
                ));
            }
            Err(e) => {
                self.status_msg = Some((e, true, Instant::now()));
            }
        }
    }

    fn render_gpu_recommendation_strip(
        &self,
        ui: &mut egui::Ui,
        palette: &crate::ui::themes::ThemePalette,
        ui_lang: crate::ui::i18n::AppLanguage,
        show_reason_inline: bool,
    ) {
        use crate::ui::i18n::tr_str;
        use crate::ui::icons::{paint_ui_icon, UiIcon};

        let specs = &self.cached_hw_specs;
        let (rec_badge, rec_color) = match specs.recommended_api {
            RenderingApi::Vulkan => (tr_str(ui_lang, "Recommended: Vulkan"), palette.accent_primary),
            _ => (
                tr_str(ui_lang, "Recommended: DirectX 11"),
                palette.accent_secondary,
            ),
        };
        let vk_suffix = if specs.vulkan_hw_verified && specs.vulkan_api_major > 0 {
            format!(" | Vulkan {}.{}", specs.vulkan_api_major, specs.vulkan_api_minor)
        } else {
            String::new()
        };
        let gpu_line = format!(
            "GPU: {} ({}){}",
            specs.gpu_name,
            specs.gpu_vram_label(),
            vk_suffix
        );

        let rec_icon = crate::ui::icons::icon_for_rendering_api(&specs.recommended_api);
        let rec_icon_color =
            crate::ui::icons::color_for_rendering_api(&specs.recommended_api, palette);
        let avail_w = ui.available_width().max(120.0);
        let gpu_text_w = ui
            .fonts(|f| {
                f.layout_no_wrap(
                    gpu_line.clone(),
                    egui::FontId::monospace(10.8),
                    palette.text_primary,
                )
                .size()
                .x
            });
        let pill_text_w = ui
            .fonts(|f| {
                f.layout_no_wrap(
                    rec_badge.to_string(),
                    egui::FontId::proportional(10.5),
                    rec_color,
                )
                .size()
                .x
            });
        let pill_total_w = 12.0 + 4.0 + pill_text_w + 14.0;
        let inline_pill_fits = (14.0 + 8.0 + gpu_text_w + 8.0 + pill_total_w) <= avail_w;

        let render_rec_pill = |ui: &mut egui::Ui| {
            let pill = egui::Frame::none()
                .fill(palette.pill_bg)
                .stroke(egui::Stroke::new(1.0_f32, rec_color))
                .rounding(4.0)
                .inner_margin(egui::Margin::symmetric(6.0, 1.5));
            let pill_resp = pill
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let (badge_icon_rect, _) =
                            ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                        if ui.is_rect_visible(badge_icon_rect) {
                            paint_ui_icon(ui.painter(), badge_icon_rect, rec_icon, rec_icon_color);
                        }
                        ui.label(
                            egui::RichText::new(rec_badge)
                                .size(10.5)
                                .strong()
                                .color(rec_color),
                        );
                    });
                })
                .response;
            if !specs.recommended_api_reason.is_empty() && !show_reason_inline {
                pill_resp.on_hover_text(&specs.recommended_api_reason);
            }
        };

        ui.horizontal_wrapped(|ui| {
            let (icon_rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            if ui.is_rect_visible(icon_rect) {
                paint_ui_icon(ui.painter(), icon_rect, UiIcon::CpuGpu, palette.accent_primary);
            }
            ui.add(
                egui::Label::new(
                    egui::RichText::new(gpu_line)
                        .size(10.8)
                        .monospace()
                        .color(palette.text_primary),
                )
                .wrap(),
            );
            if inline_pill_fits {
                render_rec_pill(ui);
            }
        });
        if !inline_pill_fits {
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                render_rec_pill(ui);
                if show_reason_inline && !specs.recommended_api_reason.is_empty() {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&specs.recommended_api_reason)
                                .size(10.5)
                                .color(palette.text_muted),
                        )
                        .wrap(),
                    );
                }
            });
        } else if show_reason_inline && !specs.recommended_api_reason.is_empty() {
            ui.add_space(2.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(&specs.recommended_api_reason)
                        .size(10.5)
                        .color(palette.text_muted),
                )
                .wrap(),
            );
        }
    }

    fn render_smart_fps_card(&mut self, ui: &mut egui::Ui) {
        use crate::ui::i18n::tr_str;
        use crate::ui::icons::{paint_ui_icon, UiIcon};

        let mut do_unified = false;
        let mut do_restore = false;
        let ui_lang = crate::ui::i18n::effective_language(&self.config);
        let palette = crate::ui::themes::ThemePalette::for_config(&self.config);
        let is_default_midnight = self.config.active_custom_theme().is_none()
            && self.config.ui_theme == crate::config::UiTheme::OxideMidnight;
        let headline_color = if is_default_midnight {
            egui::Color32::from_rgb(80, 245, 190)
        } else {
            palette.accent_primary
        };
        let cta_fill = if is_default_midnight {
            egui::Color32::from_rgb(75, 238, 155)
        } else {
            palette.accent_primary
        };
        let rec_api_short = match self.cached_hw_specs.recommended_api {
            RenderingApi::Vulkan => "Vulkan",
            _ => "DirectX 11",
        };
        let active_api_short = match self.config.rendering_api {
            RenderingApi::Vulkan => "Vulkan",
            RenderingApi::Direct3D11 => "DirectX 11",
            RenderingApi::Direct3D10 => "DirectX 10",
            RenderingApi::Automatic => rec_api_short,
        };

        egui::Frame::none()
            .fill(palette.hero_card_bg)
            .stroke(egui::Stroke::new(1.2_f32, palette.hero_card_border))
            .rounding(7.0)
            .inner_margin(egui::Margin::symmetric(12.0, 9.0))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                    if ui.is_rect_visible(icon_rect) {
                        paint_ui_icon(ui.painter(), icon_rect, UiIcon::Lightning, headline_color);
                    }
                    ui.label(
                        egui::RichText::new(tr_str(
                            ui_lang,
                            "1-Click Smart FPS Maximizer & Unlocker (All-In-One Max FPS + Lowest Latency)",
                        ))
                        .strong()
                        .size(13.0)
                        .color(headline_color),
                    );
                    if self.config.smart_fps_backup.is_some() {
                        let api_icon =
                            crate::ui::icons::icon_for_rendering_api(&self.config.rendering_api);
                        let api_color = crate::ui::icons::color_for_rendering_api(
                            &self.config.rendering_api,
                            &palette,
                        );
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let (api_rect, _) = ui.allocate_exact_size(
                                egui::vec2(13.0, 13.0),
                                egui::Sense::hover(),
                            );
                            if ui.is_rect_visible(api_rect) {
                                paint_ui_icon(ui.painter(), api_rect, api_icon, api_color);
                            }
                            ui.colored_label(
                                palette.accent_secondary,
                                egui::RichText::new(format!(
                                    "ACTIVE - MAX FPS + {} + LOW LATENCY",
                                    active_api_short.to_ascii_uppercase()
                                ))
                                .size(11.0)
                                .strong(),
                            );
                        });
                    }
                });

                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(tr_str(
                        ui_lang,
                        "One click unlocks Uncapped FPS (9999), automatically chooses Vulkan or DirectX 11 based on your detected GPU, disables Roblox Crash Handler, and enables every OS/CPU/Timer/Memory/Power/Game Mode/GPU/Input/Network optimization while preserving 100% native visuals and your 1-10 in-game Graphics slider.",
                    ))
                    .size(11.0)
                    .color(palette.text_muted),
                );

                ui.add_space(4.0);
                self.render_gpu_recommendation_strip(ui, &palette, ui_lang, true);
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(format!(
                        "{}: {}",
                        tr_str(ui_lang, "Detected PC Components"),
                        self.cached_hw_specs.hardware_summary_line()
                    ))
                    .size(10.5)
                    .monospace()
                    .color(palette.accent_secondary),
                );

                ui.add_space(6.0);
                let avail_cta_w = ui.available_width().max(120.0);
                let cta_max_w = avail_cta_w.min(360.0);
                let restore_max_w = avail_cta_w.min(190.0);
                ui.horizontal_wrapped(|ui| {
                    let unified_btn = egui::Button::new(
                        egui::RichText::new(format!(
                            "{} (Uncapped + {} + All Optimizations)",
                            tr_str(ui_lang, "Maximize FPS & Minimize Latency"),
                            rec_api_short
                        ))
                        .size(12.5)
                        .strong()
                        .color(egui::Color32::from_rgb(16, 16, 22)),
                    )
                    .wrap()
                    .fill(cta_fill)
                    .min_size(egui::vec2(cta_max_w, 32.0));

                    if ui
                        .add(unified_btn)
                        .on_hover_text(tr_str(
                            ui_lang,
                            "Applies ALL optimizations in one click: Uncapped 9999 FPS (FastFlags + GlobalBasicSettings XML), GPU-detected Vulkan or DirectX 11 backend selection, Disable Roblox Crash Handler, 0.5ms kernel timer, P-Core/X3D V-Cache pinning, Working-Set memory protection, Best Performance power + Windows Game Mode, 3-vendor GPU Ultra Low Latency & Max Perf, session 1:1 raw mouse linearity, FSO compat cleanup, and Max Responsiveness engine tuning (100% Native Visuals, 1-click Undo).",
                        ))
                        .clicked()
                    {
                        do_unified = true;
                    }

                    if self.config.smart_fps_backup.is_some() {
                        if ui
                            .add(
                                egui::Button::new(tr_str(ui_lang, "Undo / Restore Previous Settings"))
                                    .wrap()
                                    .min_size(egui::vec2(restore_max_w, 32.0)),
                            )
                            .on_hover_text(tr_str(
                                ui_lang,
                                "Revert back to the exact FPS, Rendering API, Crash Handler, and optimization settings you had before clicking Maximize FPS",
                            ))
                            .clicked()
                        {
                            do_restore = true;
                        }
                    }
                });

                if let Some(ref summary) = self.config.smart_fps_summary {
                    ui.add_space(5.0);
                    ui.colored_label(
                        egui::Color32::from_rgb(145, 240, 180),
                        egui::RichText::new(format!(
                            "{}: {}",
                            tr_str(ui_lang, "Applied Smart Tuning"),
                            summary
                        ))
                        .size(10.5),
                    );
                }
            });

        if do_unified {
            self.trigger_unified_max_fps();
        } else if do_restore {
            self.trigger_restore_smart_fps();
        }
    }

    fn render_smart_fps_compact_bar(&mut self, ui: &mut egui::Ui) {
        use crate::ui::i18n::tr_str;
        use crate::ui::icons::{icon_small_button, paint_ui_icon, UiIcon};

        let mut do_unified = false;
        let mut do_restore = false;
        let ui_lang = crate::ui::i18n::effective_language(&self.config);
        let palette = crate::ui::themes::ThemePalette::for_config(&self.config);
        let is_default_midnight = self.config.active_custom_theme().is_none()
            && self.config.ui_theme == crate::config::UiTheme::OxideMidnight;
        let headline_color = if is_default_midnight {
            egui::Color32::from_rgb(80, 245, 190)
        } else {
            palette.accent_primary
        };
        let cta_fill = if is_default_midnight {
            egui::Color32::from_rgb(75, 238, 155)
        } else {
            palette.accent_primary
        };
        let rec_api_short = match self.cached_hw_specs.recommended_api {
            RenderingApi::Vulkan => "Vulkan",
            _ => "DirectX 11",
        };

        egui::Frame::none()
            .fill(palette.hero_card_bg)
            .stroke(egui::Stroke::new(1.1_f32, palette.hero_card_border))
            .rounding(7.0)
            .inner_margin(egui::Margin::symmetric(10.0, 7.0))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    if ui.is_rect_visible(icon_rect) {
                        paint_ui_icon(ui.painter(), icon_rect, UiIcon::Lightning, headline_color);
                    }
                    ui.label(
                        egui::RichText::new(tr_str(ui_lang, "1-Click Smart FPS Maximizer"))
                            .strong()
                            .size(12.5)
                            .color(headline_color),
                    );
                    if self.config.smart_fps_backup.is_some() {
                        ui.colored_label(
                            palette.accent_secondary,
                            egui::RichText::new(tr_str(ui_lang, "ACTIVE: MAX FPS + LOW LATENCY"))
                                .size(11.0)
                                .strong(),
                        );
                    }
                    let unified_btn = egui::Button::new(
                        egui::RichText::new(tr_str(ui_lang, "Maximize FPS & Minimize Latency"))
                            .size(12.0)
                            .strong()
                            .color(egui::Color32::from_rgb(16, 16, 22)),
                    )
                    .wrap()
                    .fill(cta_fill);
                    if ui
                        .add(unified_btn)
                        .on_hover_text(format!(
                            "One-click Uncapped FPS + smart GPU-detected {} selection + OS/CPU/GPU/Input latency optimizations (100% native visuals, 1-click Undo).",
                            rec_api_short
                        ))
                        .clicked()
                    {
                        do_unified = true;
                    }
                    if self.config.smart_fps_backup.is_some()
                        && ui
                            .button(tr_str(ui_lang, "Undo / Restore"))
                            .on_hover_text(tr_str(
                                ui_lang,
                                "Restore your previous FPS, Rendering API, and optimization settings",
                            ))
                            .clicked()
                    {
                        do_restore = true;
                    }
                    if icon_small_button(
                        ui,
                        UiIcon::Sliders,
                        palette.accent_primary,
                        tr_str(ui_lang, "Tune Performance"),
                    )
                    .on_hover_text(tr_str(
                        ui_lang,
                        "Open Performance & FastFlags for full hardware summary, FPS, GPU, and latency settings",
                    ))
                    .clicked()
                    {
                        self.current_tab = ActiveTab::FastFlags;
                        self.qol.perf_sub_tab = crate::ui::tabs::PerformanceSubTab::VisualTuning;
                    }
                });
                ui.add_space(4.0);
                self.render_gpu_recommendation_strip(ui, &palette, ui_lang, false);
            });

        if do_unified {
            self.trigger_unified_max_fps();
        } else if do_restore {
            self.trigger_restore_smart_fps();
        }
    }

    fn spawn_install_and_play_splash(&mut self, is_studio: bool) {
        let _ = self.config.save();
        if self.config.autosave_enabled {
            let _ = self.save_active_editor_flags();
        }
        if crate::launcher::gpu_driver::is_test_harness_active() {
            self.status_msg = Some((
                if is_studio {
                    "Roblox Studio Splash Installer started (test harness)!".to_string()
                } else {
                    "Roblox Player Splash Installer started (test harness)!".to_string()
                },
                false,
                Instant::now(),
            ));
            return;
        }
        match crate::ui::splash::SplashApp::spawn_install_and_play_loader(is_studio) {
            Ok(_) => {
                self.status_msg = Some((
                    if is_studio {
                        "Opened Splash Window to install & launch the latest Roblox Studio!".to_string()
                    } else {
                        "Opened Splash Window to install & launch the latest Roblox Player!".to_string()
                    },
                    false,
                    Instant::now(),
                ));
            }
            Err(e) => {
                self.status_msg = Some((
                    format!("Failed to start Splash Installer: {}", e),
                    true,
                    Instant::now(),
                ));
            }
        }
    }

    fn render_auto_update_controls_row(&mut self, ui: &mut egui::Ui) {
        let both_on = self.config.auto_update_roblox_player && self.config.auto_update_roblox_studio;
        let any_on = self.config.auto_update_roblox_player || self.config.auto_update_roblox_studio;
        let is_installing_player = self.install_task_active.load(std::sync::atomic::Ordering::SeqCst);
        let is_installing_studio = self.studio_install_active.load(std::sync::atomic::Ordering::SeqCst);

        ui.horizontal_wrapped(|ui| {
            let (toggle_lbl, toggle_fill, toggle_txt_color) = if both_on {
                (
                    "Auto-Update Player & Studio: ON",
                    egui::Color32::from_rgb(56, 175, 110),
                    egui::Color32::from_rgb(12, 16, 20),
                )
            } else if any_on {
                (
                    "Auto-Update Player & Studio: PARTIAL",
                    egui::Color32::from_rgb(205, 160, 60),
                    egui::Color32::from_rgb(16, 16, 20),
                )
            } else {
                (
                    "Auto-Update Player & Studio: OFF",
                    egui::Color32::from_rgb(65, 72, 90),
                    egui::Color32::from_rgb(230, 235, 245),
                )
            };

            let toggle_btn = egui::Button::new(
                egui::RichText::new(toggle_lbl)
                    .size(11.5)
                    .strong()
                    .color(toggle_txt_color),
            )
            .fill(toggle_fill);

            if ui
                .add(toggle_btn)
                .on_hover_text(
                    "When ON, launching a Roblox game or Roblox Studio automatically checks for newer builds in the Splash Window and lets you choose Install & Play (live Splash progress -> launches new version) or Skip (play current version).",
                )
                .clicked()
            {
                let next = !both_on;
                self.config.auto_update_roblox_player = next;
                self.config.auto_update_roblox_studio = next;
                let _ = self.config.save();
                self.last_saved_config = self.config.clone();
                self.status_msg = Some((
                    if next {
                        "Auto-Update ON for Roblox Player & Studio (Splash will prompt Install & Play or Skip on new builds).".to_string()
                    } else {
                        "Auto-Update OFF for Roblox Player & Studio (launches installed version directly).".to_string()
                    },
                    false,
                    Instant::now(),
                ));
            }

            let upd_both_btn = egui::Button::new(
                egui::RichText::new("Update Player & Studio Now").size(11.5),
            );
            if ui
                .add_enabled(!is_installing_player || !is_installing_studio, upd_both_btn)
                .on_hover_text("Check and download the latest official Roblox Player and Roblox Studio builds now")
                .clicked()
            {
                if !is_installing_player {
                    self.start_install_task();
                }
                if !is_installing_studio {
                    self.start_studio_install_task();
                }
                self.status_msg = Some((
                    "Updating Roblox Player and Roblox Studio from setup.rbxcdn.com...".to_string(),
                    false,
                    Instant::now(),
                ));
            }
        });
    }

    fn render_shortcut_buttons_inline(&mut self, ui: &mut egui::Ui) {
        let mut req: Option<(bool, bool)> = None;
        ui.horizontal_wrapped(|ui| {
            let desk_label = if self.cached_desktop_shortcut_exists {
                "Send to Desktop (Already There)"
            } else {
                "Send Shortcut to Desktop"
            };
            if ui
                .button(egui::RichText::new(desk_label).size(11.5))
                .on_hover_text("Place an OxideStrap shortcut on your Windows Desktop (prompts first if already present)")
                .clicked()
            {
                req = Some((true, false));
            }

            let task_label = if self.cached_taskbar_shortcut_exists {
                "Pin to Taskbar (Already There)"
            } else {
                "Pin Shortcut to Taskbar"
            };
            if ui
                .button(egui::RichText::new(task_label).size(11.5))
                .on_hover_text("Pin an OxideStrap shortcut to your Windows Taskbar (prompts first if already present)")
                .clicked()
            {
                req = Some((false, true));
            }

            let sc_palette = crate::ui::themes::ThemePalette::for_config(&self.config);
            if ui
                .button(
                    egui::RichText::new("Send to Both (Desktop & Taskbar)")
                        .size(11.5)
                        .strong()
                        .color(sc_palette.accent_primary),
                )
                .on_hover_text("Place OxideStrap on both your Desktop and Windows Taskbar (prompts if either is already there)")
                .clicked()
            {
                req = Some((true, true));
            }
        });
        if let Some((want_d, want_t)) = req {
            self.request_shortcut_action(want_d, want_t);
        }
    }

    pub(in crate::ui) fn start_launcher_update_check(&self) {
        if self.launcher_update_active.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let active_flag = self.launcher_update_active.clone();
        let res_arc = self.launcher_update_result.clone();
        let repo = self.config.github_repo.clone();
        std::thread::spawn(move || {
            let _guard = ResetBoolOnDrop(active_flag);
            let res = OxideStrapUpdater::check_for_updates_for_repo(&repo);
            if let Ok(mut r) = res_arc.lock() {
                *r = Some(res);
            }
        });
    }

    fn start_self_update_task(&mut self) {
        if self.self_update_active.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let active_flag = self.self_update_active.clone();
        let res_arc = self.self_update_result.clone();
        let repo = self.config.github_repo.clone();
        std::thread::spawn(move || {
            let _guard = ResetBoolOnDrop(active_flag);
            // Re-queries GitHub right before downloading and verifies size + SHA-256 before installing anything
            let res = OxideStrapUpdater::download_and_apply_verified_update(&repo);
            if let Ok(mut guard) = res_arc.lock() {
                *guard = Some(res);
            }
        });
    }

    pub(in crate::ui) fn trigger_rollback_to_previous_player_build(&mut self) {
        match RobloxUpdater::rollback_to_previous_player_version(&mut self.config, &mut self.state) {
            Ok(crate::launcher::updater::PlayerRollbackOutcome::SwitchedLocal {
                rolled_back_to,
                version_dir,
                ..
            }) => {
                self.installed_version = Some(rolled_back_to.clone());
                self.custom_version_hash_input = rolled_back_to.clone();
                self.last_saved_config = self.config.clone();
                let _ = FastFlagManager::apply_to_version(&version_dir, &self.config);
                if !self.editing_studio_flags {
                    self.flags_disk_path = Some(version_dir.join("ClientSettings").join("ClientAppSettings.json"));
                    if self.flags_editor_text == self.flags_editor_last_clean_text {
                        let (pretty, path_opt) = FastFlagManager::get_live_flags_json(&self.config, None);
                        self.flags_editor_text = pretty.clone();
                        self.flags_editor_last_clean_text = pretty.clone();
                        if path_opt.is_some() {
                            self.flags_disk_path = path_opt.clone();
                        }
                        self.player_flags_stash = Some((pretty.clone(), pretty, path_opt));
                    }
                    self.refresh_flags_disk_timestamp();
                }
                self.invalidate_version_and_pack_caches();
                self.status_msg = Some((
                    format!(
                        "Rolled back and pinned Roblox Player to {} (Roblox Studio unaffected).",
                        rolled_back_to
                    ),
                    false,
                    Instant::now(),
                ));
            }
            Ok(crate::launcher::updater::PlayerRollbackOutcome::NeedsDownload { target_version }) => {
                self.start_install_specific_version_task(target_version.clone());
                self.status_msg = Some((
                    format!(
                        "Previous Player build {} was not on disk; downloading & pinning it now...",
                        target_version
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

    fn start_install_specific_version_task(&mut self, version_guid: String) {
        let trimmed = version_guid.trim().to_string();
        if trimmed.is_empty() {
            self.status_msg = Some(("Please enter a valid Roblox Player version hash (e.g. version-xxxxxxxxxxxxxxxx).".to_string(), true, Instant::now()));
            return;
        }
        if self.install_task_active.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        self.config.pinned_player_version = Some(trimmed.clone());
        self.save_config_checked();

        if let Ok(mut p) = self.install_progress_pct.lock() {
            *p = 0.05;
        }
        if let Ok(mut m) = self.install_status_msg.lock() {
            *m = format!("Downloading Roblox Player build {}...", trimmed);
        }
        if let Ok(mut r) = self.install_result.lock() {
            *r = None;
        }

        let active_flag = self.install_task_active.clone();
        let pct_arc = self.install_progress_pct.clone();
        let msg_arc = self.install_status_msg.clone();
        let res_arc = self.install_result.clone();
        let guid_clone = trimmed.clone();

        std::thread::spawn(move || {
            let _guard = ResetBoolOnDrop(active_flag);
            let res = RobloxUpdater::download_and_install(&guid_clone, |pct, msg| {
                if let Ok(mut p) = pct_arc.lock() {
                    *p = pct;
                }
                if let Ok(mut m) = msg_arc.lock() {
                    *m = msg.to_string();
                }
            });
            if let Ok(mut r) = res_arc.lock() {
                *r = Some(res.map(|_| guid_clone));
            }
        });
    }

    pub(in crate::ui) fn spawn_server_history_probe(&self) {
        if self.state.server_history.is_empty() {
            return;
        }
        if self
            .history_probe_active
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        let mut entries_snapshot: Vec<crate::config::ServerHistoryEntry> =
            self.state.server_history.iter().take(50).cloned().collect();
        // Probe newest servers first (top of Recent Game Servers updates immediately instead of last!)
        entries_snapshot.sort_by_key(|e| (e.game_name.is_some(), std::cmp::Reverse(e.timestamp)));
        let active_ips: Vec<String> = self
            .cached_active_sessions
            .iter()
            .filter_map(|s| s.server_ip.clone())
            .collect();
        let active_jobs: Vec<String> = self
            .cached_active_sessions
            .iter()
            .filter_map(|s| s.job_id.clone())
            .collect();
        let last_active_ip = if self.cached_roblox_running
            && self.state.server_status == crate::config::ServerStatus::InGame
        {
            self.state.last_server_ip.clone()
        } else {
            None
        };

        let active_flag = std::sync::Arc::clone(&self.history_probe_active);
        let results_arc = std::sync::Arc::clone(&self.history_probe_results);

        std::thread::spawn(move || {
            let _guard = ResetBoolOnDrop(active_flag);
            let mut batch_results = Vec::with_capacity(entries_snapshot.len());
            for entry in entries_snapshot {
                let key = entry.entry_key();
                let is_connected = active_ips.iter().any(|ip| ip == &entry.server_ip)
                    || last_active_ip.as_deref() == Some(entry.server_ip.as_str())
                    || entry
                        .job_id
                        .as_ref()
                        .map_or(false, |j| active_jobs.iter().any(|aj| aj == j));

                let resolved_name = if entry.game_name.is_some() {
                    None
                } else if let Some(pid) = entry.place_id {
                    crate::launcher::server_tracker::ServerTracker::resolve_game_name(pid)
                } else {
                    None
                };

                let (ping_ms, is_closed) =
                    crate::launcher::server_tracker::ServerTracker::probe_server_status(
                        &entry.server_ip,
                        entry.place_id,
                        entry.job_id.as_deref(),
                        entry.timestamp,
                        is_connected,
                    );

                batch_results.push((key, ping_ms, resolved_name, is_closed));
            }

            if let Ok(mut guard) = results_arc.lock() {
                *guard = Some(batch_results);
            }
        });
    }

    pub(in crate::ui) fn show_active_server_hud(&mut self) {
        if let Some((title, message)) =
            crate::launcher::server_tracker::ActiveServerState::load_hud_reshow_payload(&self.config)
        {
            self.cached_active_sessions =
                crate::launcher::server_tracker::ActiveServerState::get_active_sessions();
            crate::launcher::notification::OsNotifier::show_topmost_overlay_banner(&title, &message);
            self.status_msg = Some((
                "Displayed Active Server HUD overlay (--notify-overlay).".to_string(),
                false,
                Instant::now(),
            ));
        } else {
            self.status_msg = Some((
                "No active In-Game Roblox server session found for HUD.".to_string(),
                true,
                Instant::now(),
            ));
        }
    }

    pub(in crate::ui) fn evaluate_prelaunch_crash_guard(&mut self) -> bool {
        let player_flags_text = if !self.editing_studio_flags {
            self.flags_editor_text.clone()
        } else if let Some((ref cur, _, _)) = self.player_flags_stash {
            cur.clone()
        } else {
            FastFlagManager::get_live_flags_json(&self.config, None).0
        };
        let critical = crate::launcher::crash_doctor::CrashDoctor::diagnose_prelaunch_critical_flags(
            &self.config,
            Some(&player_flags_text),
        );
        if critical.is_empty() {
            self.crash_doctor_guard_issues = None;
            true
        } else {
            self.crash_doctor_guard_issues = Some(critical);
            false
        }
    }

    pub(in crate::ui) fn launch_roblox(&mut self) {
        let os_info = crate::launcher::os_compat::OsInfo::detect();
        if !os_info.is_roblox_supported() {
            self.show_os_warning_modal = true;
            return;
        }
        if !self.evaluate_prelaunch_crash_guard() {
            return;
        }
        if self.config != self.last_saved_config {
            self.save_config_checked();
        }
        if self.config.autosave_enabled
            && !self.editing_studio_flags
            && self.flags_editor_text != self.flags_editor_last_clean_text
        {
            if let Ok((_, target_path)) = self.save_active_editor_flags() {
                self.flags_disk_path = Some(target_path);
                self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                self.last_saved_config = self.config.clone();
                self.refresh_flags_disk_timestamp();
            }
        }
        // Crash guard already ran cleanly above; pass --skip-crash-guard to avoid duplicate scan
        self.spawn_loader_with_args(&["--splash", "--skip-crash-guard"]);
        self.cached_roblox_running = true;
        self.last_state_refresh = None;
    }

    pub(in crate::ui) fn launch_roblox_safe_mode(&mut self) {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            self.status_msg = Some((
                "Roblox Safe Mode launcher started (test harness)!".to_string(),
                false,
                Instant::now(),
            ));
            return;
        }
        // Safe Mode never mutates saved config.json or FastFlags before spawning
        match crate::ui::splash::SplashApp::spawn_safe_mode_loader_process() {
            Ok(_) => {
                self.cached_roblox_running = true;
                self.last_state_refresh = None;
                self.status_msg = Some((
                    "Roblox Safe Mode launcher started (zero custom FastFlags, mods disabled)!".to_string(),
                    false,
                    Instant::now(),
                ));
            }
            Err(e) => {
                self.status_msg = Some((
                    format!("Failed to start Safe Mode launcher: {}", e),
                    true,
                    Instant::now(),
                ));
            }
        }
    }

    pub(in crate::ui) fn refresh_rustudio_detection(&mut self) {
        self.cached_rustudio_exe =
            crate::launcher::fast_launch::FastLaunchEngine::resolve_rustudio_exe(&self.config);
    }

    pub(in crate::ui) fn is_rustudio_active(&self) -> bool {
        self.config.use_rustudio_for_studio && self.cached_rustudio_exe.is_some()
    }

    pub(in crate::ui) fn launch_roblox_studio(&mut self, place: Option<&std::path::Path>) {
        self.launch_roblox_studio_with_mode(place, &[]);
    }

    pub(in crate::ui) fn launch_roblox_studio_with_mode(
        &mut self,
        place: Option<&std::path::Path>,
        extra_flags: &[&str],
    ) {
        if self.config != self.last_saved_config {
            self.save_config_checked();
        }
        if self.config.autosave_enabled
            && self.editing_studio_flags
            && self.flags_editor_text != self.flags_editor_last_clean_text
        {
            if let Ok((_, target_path)) = self.save_active_editor_flags() {
                self.flags_disk_path = Some(target_path);
                self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                self.last_saved_config = self.config.clone();
                self.refresh_flags_disk_timestamp();
            }
        }
        let forced_official = extra_flags
            .iter()
            .any(|f| f.eq_ignore_ascii_case("--official-studio"));
        let forced_rustudio = extra_flags
            .iter()
            .any(|f| f.eq_ignore_ascii_case("--rustudio"));
        let using_rustudio = !forced_official && (forced_rustudio || self.is_rustudio_active());

        if crate::launcher::gpu_driver::is_test_harness_active() {
            self.cached_studio_running = true;
            let msg = if using_rustudio {
                "RuStudio launcher started (test harness)!"
            } else {
                "Roblox Studio splash launcher started (test harness)!"
            };
            self.status_msg = Some((msg.to_string(), false, Instant::now()));
            return;
        }
        match crate::ui::splash::SplashApp::spawn_studio_loader_process_with_flags(place, extra_flags) {
            Ok(_) => {
                self.cached_studio_running = true;
                let msg = if using_rustudio {
                    "Launching RuStudio (fast native editor)!"
                } else {
                    "Roblox Studio splash launcher started with Studio FastFlags!"
                };
                self.status_msg = Some((msg.to_string(), false, Instant::now()));
            }
            Err(err) => {
                self.status_msg = Some((
                    format!("Failed to start Studio launcher: {}", err),
                    true,
                    Instant::now(),
                ));
            }
        }
    }

    pub(in crate::ui) fn launch_rustudio_place_id(&mut self, place_id: u64) {
        if self.config != self.last_saved_config {
            self.save_config_checked();
        }
        if self.cached_rustudio_exe.is_none() {
            self.refresh_rustudio_detection();
        }
        if self.cached_rustudio_exe.is_none() {
            self.status_msg = Some((
                "RuStudio not found -- install RuStudio or pick rustudio.exe in Setup & Maintenance.".to_string(),
                true,
                Instant::now(),
            ));
            return;
        }
        if crate::launcher::gpu_driver::is_test_harness_active() {
            self.status_msg = Some((
                format!("Opening Place #{} in RuStudio (test harness)!", place_id),
                false,
                Instant::now(),
            ));
            return;
        }
        match crate::ui::splash::SplashApp::spawn_rustudio_place_loader(place_id) {
            Ok(_) => {
                self.status_msg = Some((
                    format!("Opening Place #{} directly in RuStudio...", place_id),
                    false,
                    Instant::now(),
                ));
            }
            Err(err) => {
                self.status_msg = Some((
                    format!("Failed to launch RuStudio for Place #{}: {}", place_id, err),
                    true,
                    Instant::now(),
                ));
            }
        }
    }

    pub(in crate::ui) fn ensure_flags_metadata_cache(&mut self) {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.flags_editor_text.hash(&mut h);
        let hash = h.finish();
        let len = self.flags_editor_text.len();
        if self.flags_cached_hash == hash && self.flags_cached_len == len {
            return;
        }
        self.flags_cached_hash = hash;
        self.flags_cached_len = len;
        let stripped_json = FastFlagManager::strip_json_comments(&self.flags_editor_text);
        self.flags_cached_parsed_map =
            serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&stripped_json)
                .map(std::sync::Arc::new)
                .map_err(|e| e.to_string());
        self.flags_cached_network_boost =
            FastFlagManager::detect_active_network_boost(&self.flags_editor_text);
        self.flags_cached_section_counts = FastFlagManager::count_flags_by_section(&self.flags_editor_text);

        self.flags_cached_line_meta.clear();
        let mut char_cursor = 0usize;
        for raw_line in self.flags_editor_text.split('\n') {
            let line_len = raw_line.chars().count();
            let trimmed = raw_line.trim();
            let is_blank = trimmed.is_empty();
            let extracted_key = if trimmed.starts_with('"') {
                if let Some(end_q) = trimmed[1..].find('"') {
                    let after_q = trimmed[1 + end_q + 1..].trim_start();
                    if after_q.starts_with(':') {
                        Some(trimmed[1..1 + end_q].to_string())
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
            self.flags_cached_line_meta
                .push((char_cursor, char_cursor + line_len, extracted_key, is_blank));
            char_cursor += line_len + 1;
        }

        self.flags_cached_section_banners.clear();
        let mut prev_section: Option<crate::fastflags::manager::FlagSection> = None;
        for idx in 0..self.flags_cached_line_meta.len() {
            if let Some(ref key) = self.flags_cached_line_meta[idx].2 {
                let sec = FastFlagManager::classify_flag_section(key);
                if prev_section != Some(sec) {
                    if idx > 0 && self.flags_cached_line_meta[idx - 1].3 {
                        self.flags_cached_section_banners
                            .push((self.flags_cached_line_meta[idx - 1].0, sec, true));
                    } else if prev_section.is_none() && idx > 0 {
                        self.flags_cached_section_banners
                            .push((self.flags_cached_line_meta[0].1, sec, false));
                    }
                    prev_section = Some(sec);
                }
            }
        }
    }

    fn next_caret_blink_delay(idle_time: f32) -> Duration {
        if idle_time < 0.45 {
            Duration::from_secs_f32((0.45 - idle_time).max(0.032))
        } else {
            let cycle_t = (idle_time - 0.45) % 1.0;
            if cycle_t >= 0.25 && cycle_t <= 0.72 {
                // Steady dark phase (alpha == 0.0): sleep until fade-in edge instead of spinning at 60 FPS
                Duration::from_secs_f32((0.75 - cycle_t).max(0.032))
            } else if cycle_t < 0.17 || cycle_t >= 0.83 {
                // Steady solid bright phase (alpha == 1.0): sleep until fade-out edge
                let next_edge = if cycle_t < 0.17 { 0.20 - cycle_t } else { 1.20 - cycle_t };
                Duration::from_secs_f32(next_edge.max(0.032))
            } else {
                // Smooth fade ramp
                Duration::from_millis(33)
            }
        }
    }

    fn spawn_loader(&mut self) {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            self.status_msg = Some(("Roblox loader started! (test harness)".to_string(), false, Instant::now()));
            return;
        }
        match crate::ui::splash::SplashApp::spawn_loader_process() {
            Ok(_) => {
                self.status_msg = Some(("Roblox loader started!".to_string(), false, Instant::now()));
            }
            Err(e) => {
                self.status_msg = Some((format!("Failed to spawn loader: {}", e), true, Instant::now()));
            }
        }
    }

    fn spawn_loader_with_args(&mut self, args: &[&str]) {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            self.status_msg = Some(("Roblox loader started! (test harness)".to_string(), false, Instant::now()));
            return;
        }
        match crate::ui::splash::SplashApp::spawn_loader_process_with_args(args) {
            Ok(_) => {
                self.status_msg = Some(("Roblox loader started!".to_string(), false, Instant::now()));
            }
            Err(e) => {
                self.status_msg = Some((format!("Failed to spawn loader: {}", e), true, Instant::now()));
            }
        }
    }

    fn render_control_button(
        ui: &mut egui::Ui,
        control: WindowControl,
        is_maximized: bool,
    ) -> egui::Response {
        let size = egui::vec2(26.0, 22.0);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        let painter = ui.painter();
        let is_hovered = response.hovered();

        if is_hovered {
            let bg = match control {
                WindowControl::Close => egui::Color32::from_rgb(220, 50, 50),
                _ => ui.visuals().widgets.hovered.bg_fill,
            };
            painter.rect_filled(rect, 4.0, bg);
        }

        let stroke_color = if is_hovered && matches!(control, WindowControl::Close) {
            egui::Color32::WHITE
        } else {
            ui.visuals().text_color()
        };
        let stroke = egui::Stroke::new(1.3_f32, stroke_color);
        let center = rect.center();

        match control {
            WindowControl::Minimize => {
                let p1 = egui::pos2(center.x - 4.5, center.y);
                let p2 = egui::pos2(center.x + 4.5, center.y);
                painter.line_segment([p1, p2], stroke);
            }
            WindowControl::Maximize => {
                if is_maximized {
                    let front = egui::Rect::from_center_size(
                        egui::pos2(center.x - 1.0, center.y + 1.0),
                        egui::vec2(7.0, 7.0),
                    );
                    painter.rect_stroke(front, 0.0, stroke);
                    let back_tl = egui::pos2(front.min.x + 2.0, front.min.y - 2.0);
                    let back_tr = egui::pos2(front.max.x + 2.0, front.min.y - 2.0);
                    let back_br = egui::pos2(front.max.x + 2.0, front.max.y - 2.0);
                    painter.line_segment([egui::pos2(back_tl.x, front.min.y), back_tl], stroke);
                    painter.line_segment([back_tl, back_tr], stroke);
                    painter.line_segment([back_tr, back_br], stroke);
                    painter.line_segment([back_br, egui::pos2(front.max.x, back_br.y)], stroke);
                } else {
                    let box_rect = egui::Rect::from_center_size(center, egui::vec2(8.5, 8.5));
                    painter.rect_stroke(box_rect, 0.0, stroke);
                }
            }
            WindowControl::Close => {
                let r = 4.0;
                painter.line_segment(
                    [egui::pos2(center.x - r, center.y - r), egui::pos2(center.x + r, center.y + r)],
                    stroke,
                );
                painter.line_segment(
                    [egui::pos2(center.x - r, center.y + r), egui::pos2(center.x + r, center.y - r)],
                    stroke,
                );
            }
        }

        response
    }
}

impl eframe::App for MainWindow {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0] // Transparent background for rounded window
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.update_ui(ctx);
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(gl) = gl {
            crate::ui::aurora_volumetric::destroy_gl_aurora(gl);
        }
        crate::ui::hide_current_process_windows();
        if !self.is_closing {
            self.flush_pending_autosave_on_exit();
        }
        self.audio_preview.stop();
        self.log_mirror.signal_stop();
    }
}

impl MainWindow {
    pub fn update_ui(&mut self, ctx: &egui::Context) {
        if self.is_closing {
            crate::ui::handle_closing_repaint(ctx);
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.config.close_to_tray && !self.qol.force_quit_requested {
                let _ = crate::tray::TrayCompanion::spawn_background_tray();
            }
            self.begin_fast_close(ctx);
            return;
        }
        if let Some(os_max) = ctx.input(|i| i.viewport().maximized) {
            self.is_maximized = os_max;
        }
        if self.config != self.last_saved_config
            || self.flags_editor_text != self.flags_editor_last_clean_text
        {
            self.user_mutated_config_or_flags = true;
        }
        self.poll_startup_warm_and_shortcuts();
        self.poll_history_join_check_result();
        self.poll_crash_submit_result();
        self.handle_global_shortcuts(ctx);
        let active_ui_lang = crate::ui::i18n::effective_language(&self.config);
        crate::ui::style::StyleManager::ensure_fonts_for_language(ctx, active_ui_lang);

        // Keep dynamic font preview in sync when viewing Mods -> Fonts & Sounds
        if (self.active_preview_theme.as_ref() != Some(&self.config.font_theme)
            || self.active_preview_custom_path != self.config.custom_font_path)
            && self.current_tab == ActiveTab::Mods
            && self.qol.mods_sub_tab == crate::ui::tabs::ModsSubTab::FontsSounds
        {
            crate::ui::style::StyleManager::apply_preview_font(ctx, &self.config);
            self.active_preview_theme = Some(self.config.font_theme.clone());
            self.active_preview_custom_path = self.config.custom_font_path.clone();
        }

        // Check background installation progress and results
        if self.install_task_active.load(std::sync::atomic::Ordering::SeqCst)
            || self.update_check_active.load(std::sync::atomic::Ordering::SeqCst)
            || self.studio_install_active.load(std::sync::atomic::Ordering::SeqCst)
            || self.studio_update_check_active.load(std::sync::atomic::Ordering::SeqCst)
            || self.launcher_update_active.load(std::sync::atomic::Ordering::SeqCst)
            || self.qol.crash_submit_active.load(std::sync::atomic::Ordering::Relaxed)
        {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let studio_res = self.studio_install_result.lock().ok().and_then(|mut g| g.take());
        if let Some(res) = studio_res {
            match res {
                Ok(guid) => {
                    self.installed_studio_version = Some(guid.clone());
                    if let Ok(updated) = AppState::update_atomic(|state| {
                        state.last_notified_studio_version = None;
                        state.clone()
                    }) {
                        self.state = updated;
                        self.state_disk_cache = None;
                        self.user_mutated_state = true;
                    }
                    self.invalidate_version_and_pack_caches();
                    if let Some(studio_info) = RobloxUpdater::find_local_studio() {
                        let _ = FastFlagManager::apply_to_studio_version(
                            &studio_info.version_dir,
                            &self.config,
                        );
                    }
                    self.status_msg = Some((
                        format!("Roblox Studio {} installed successfully!", guid),
                        false,
                        Instant::now(),
                    ));
                }
                Err(e) => {
                    self.status_msg = Some((
                        format!("Roblox Studio installation failed: {}", e),
                        true,
                        Instant::now(),
                    ));
                }
            }
        }

        if let Ok(mut res_guard) = self.studio_update_check_result.lock() {
            if let Some(res) = res_guard.take() {
                match &res {
                    Ok(ver) => {
                        if self.installed_studio_version.as_deref() == Some(ver.as_str()) {
                            self.status_msg = Some((
                                format!("Roblox Studio is up to date ({})", ver),
                                false,
                                Instant::now(),
                            ));
                        } else if self.installed_studio_version.is_some() {
                            self.status_msg = Some((
                                format!(
                                    "New Roblox Studio build available ({})! [Download & Update Studio Now]",
                                    ver
                                ),
                                false,
                                Instant::now(),
                            ));
                        } else {
                            self.status_msg = Some((
                                format!(
                                    "Roblox Studio is not installed yet (Latest official build: {}).",
                                    ver
                                ),
                                false,
                                Instant::now(),
                            ));
                        }
                    }
                    Err(e) => {
                        self.status_msg = Some((
                            format!("Roblox Studio update check failed: {}", e),
                            true,
                            Instant::now(),
                        ));
                    }
                }
                self.studio_update_checked = Some(res);
                self.studio_update_checked_time = Some(Instant::now());
            }
        }
        let player_res = self.install_result.lock().ok().and_then(|mut g| g.take());
        if let Some(res) = player_res {
            match res {
                Ok(guid) => {
                    self.installed_version = Some(guid.clone());
                    if let Ok(updated) = AppState::update_atomic(|state| {
                        state.last_notified_roblox_version = None;
                        state.clone()
                    }) {
                        self.state = updated;
                        self.state_disk_cache = None;
                        self.user_mutated_state = true;
                    }
                    self.invalidate_version_and_pack_caches();
                    if let Some((_, ref path)) = RobloxUpdater::resolve_player_version_for_launch(&self.config)
                        .or_else(RobloxUpdater::get_installed_version_fast)
                    {
                        let _ = FastFlagManager::apply_to_version(path, &self.config);
                    }
                    self.status_msg = Some((format!("Roblox {} installed successfully!", guid), false, Instant::now()));
                }
                Err(e) => {
                    self.status_msg = Some((format!("Installation failed: {}", e), true, Instant::now()));
                }
            }
        }

        if let Ok(mut res_guard) = self.update_check_result.lock() {
            if let Some(res) = res_guard.take() {
                match &res {
                    Ok(ver) => {
                        if self.installed_version.as_deref() == Some(ver.as_str()) {
                            self.status_msg = Some((format!("Roblox Client is up to date ({})", ver), false, Instant::now()));
                        } else {
                            self.status_msg = Some((format!("New Roblox build available ({})! [Download & Update Now]", ver), false, Instant::now()));
                        }
                    }
                    Err(e) => {
                        self.status_msg = Some((format!("Roblox update check failed: {}", e), true, Instant::now()));
                    }
                }
                self.roblox_update_checked = Some(res);
                self.roblox_update_checked_time = Some(Instant::now());
            }
        }

        let launcher_res = self.launcher_update_result.lock().ok().and_then(|mut g| g.take());
        if let Some(res) = launcher_res {
            let was_manual = self.launcher_check_manual;
            self.launcher_check_manual = false;
            match &res {
                Ok(info) => {
                    if info.is_newer {
                        let suffix = if let Some(ref asset) = info.asset_name {
                            format!(" (Ready for 1-Click Self-Update: {})", asset)
                        } else {
                            String::new()
                        };
                        self.status_msg = Some((
                            format!("New OxideStrap version available: {}{}", info.tag_name, suffix),
                            false,
                            Instant::now(),
                        ));
                        if info.download_url.is_none() && was_manual && Self::is_safe_https_url(&info.html_url) {
                            let _ = open::that(&info.html_url);
                        }

                        // Automatic background check: ASK the user (never installs silently).
                        // Skipped versions and versions already prompted this session stay quiet.
                        let skipped = self.config.skipped_launcher_version.as_deref()
                            == Some(info.tag_name.as_str());
                        let already_prompted = self.update_prompt_seen_tag.as_deref()
                            == Some(info.tag_name.as_str());
                        if !was_manual
                            && self.config.auto_check_launcher_updates
                            && info.download_url.is_some()
                            && !skipped
                            && !already_prompted
                        {
                            self.update_prompt_seen_tag = Some(info.tag_name.clone());
                            self.update_prompt = Some(info.clone());
                            crate::launcher::notification::OsNotifier::send_notification(
                                "OxideStrap Update Available",
                                &format!(
                                    "OxideStrap {} is ready. Open OxideStrap to choose Update Now, Later, or Skip.",
                                    info.tag_name
                                ),
                            );
                        }
                    } else if let Some(ref pending_tag) = info.pending_publish_tag {
                        if was_manual {
                            self.status_msg = Some((
                                format!(
                                    "OxideStrap {} is still being published - try again in a minute.",
                                    pending_tag
                                ),
                                false,
                                Instant::now(),
                            ));
                        }
                    } else if was_manual {
                        self.status_msg = Some((
                            format!("OxideStrap {} is the latest release", OxideStrapUpdater::CURRENT_VERSION),
                            false,
                            Instant::now(),
                        ));
                    }
                }
                Err(e) => {
                    if was_manual {
                        self.status_msg = Some((format!("Update check notice: {}", e), true, Instant::now()));
                    }
                }
            }
            self.launcher_update_status = Some(res);
            self.launcher_update_status_time = Some(Instant::now());
        }

        let self_upd_res = self.self_update_result.lock().ok().and_then(|mut g| g.take());
        if let Some(res) = self_upd_res {
            self.update_prompt = None;
            match res {
                Ok(updated_path) => {
                    // Flush autosave ONCE and hide the old window BEFORE spawning the new binary
                    // so the new process never races config writes or triggers single-instance exit.
                    self.flush_pending_autosave_on_exit();
                    crate::ui::hide_current_process_windows();
                    let mut cmd = std::process::Command::new(&updated_path);
                    #[cfg(windows)]
                    {
                        use std::os::windows::process::CommandExt;
                        cmd.creation_flags(0x0000_0020); // NORMAL_PRIORITY_CLASS
                    }
                    if cmd.spawn().is_ok() {
                        self.is_closing = true;
                        self.audio_preview.stop();
                        self.log_mirror.signal_stop();
                        crate::ui::drive_fast_close_frame(ctx);
                        return;
                    } else {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        self.status_msg = Some((
                            format!(
                                "Self-update complete ({})! Restart OxideStrap to run the new version.",
                                updated_path.display()
                            ),
                            false,
                            Instant::now(),
                        ));
                    }
                }
                Err(e) => {
                    self.status_msg = Some((format!("Self-update failed: {}", e), true, Instant::now()));
                }
            }
        }

        // Auto-dismiss bottom status bar message and update notices (errors stay longer so they can be read)
        if let Some((_, is_err_msg, t)) = self.status_msg {
            let ttl = if is_err_msg { Duration::from_secs(10) } else { Duration::from_secs(4) };
            if t.elapsed() >= ttl {
                self.status_msg = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }

        if let Some(t) = self.roblox_update_checked_time {
            if t.elapsed() >= Duration::from_secs(4) {
                if let Some(Ok(ref ver)) = self.roblox_update_checked {
                    if self.installed_version.as_deref() == Some(ver.as_str()) {
                        self.roblox_update_checked = None;
                        self.roblox_update_checked_time = None;
                    }
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }

        if let Some(t) = self.studio_update_checked_time {
            if t.elapsed() >= Duration::from_secs(4) {
                if let Some(Ok(ref ver)) = self.studio_update_checked {
                    if self.installed_studio_version.as_deref() == Some(ver.as_str()) {
                        self.studio_update_checked = None;
                        self.studio_update_checked_time = None;
                    }
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }

        if let Some(t) = self.launcher_update_status_time {
            if t.elapsed() >= Duration::from_secs(4) {
                if let Some(Ok(ref info)) = self.launcher_update_status {
                    if !info.is_newer {
                        self.launcher_update_status = None;
                        self.launcher_update_status_time = None;
                    }
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }

        let (is_minimized, is_focused, has_pointer, has_user_input) = ctx.input(|i| {
            let interacted = i.pointer.any_pressed()
                || i.pointer.any_down()
                || i.pointer.delta().length_sq() > 0.01
                || i.raw_scroll_delta.length_sq() > 0.01
                || i.events.iter().any(|ev| {
                    matches!(
                        ev,
                        egui::Event::Key { .. }
                            | egui::Event::Text(_)
                            | egui::Event::PointerButton { .. }
                            | egui::Event::PointerMoved(_)
                            | egui::Event::MouseWheel { .. }
                    )
                });
            (
                i.viewport().minimized == Some(true),
                i.viewport().focused.unwrap_or(true),
                i.pointer.has_pointer(),
                interacted,
            )
        });
        if has_user_input {
            self.last_interaction_at = Instant::now();
        }
        self.is_focused_this_frame = is_focused;
        self.has_pointer_this_frame = has_pointer;
        let prev_minimized_id = egui::Id::new("oxidestrap_prev_minimized_state");
        let was_minimized = ctx.data_mut(|d| {
            let prev = d.get_temp::<bool>(prev_minimized_id).unwrap_or(false);
            if prev != is_minimized {
                d.insert_temp(prev_minimized_id, is_minimized);
            }
            prev
        });

        let in_test_harness = crate::launcher::gpu_driver::is_test_harness_active();
        let cur_display_gen = crate::launcher::process::start_display_power_on_watcher()
            .load(std::sync::atomic::Ordering::Relaxed);
        if cur_display_gen != self.last_display_power_gen {
            self.last_display_power_gen = cur_display_gen;
            self.session_effect_seed =
                crate::config::CustomTheme::next_deterministic_seed(self.session_effect_seed);
        }
        if self.cached_main_hwnd == 0 && !in_test_harness {
            self.cached_main_hwnd = crate::launcher::process::find_current_process_main_hwnd();
        }
        if is_minimized != was_minimized
            || self
                .last_visibility_probe
                .map_or(true, |t| t.elapsed() >= Duration::from_millis(150))
        {
            self.last_visibility_probe = Some(Instant::now());
            self.cached_window_visibility = if is_minimized {
                crate::launcher::process::WindowVisibilityState::FullyOccluded
            } else if self.cached_main_hwnd != 0 {
                crate::launcher::process::probe_hwnd_visibility(self.cached_main_hwnd)
            } else {
                crate::launcher::process::WindowVisibilityState::Visible
            };
        }
        let is_window_visible = !is_minimized
            && self.cached_window_visibility
                == crate::launcher::process::WindowVisibilityState::Visible;
        self.is_window_visible_this_frame = is_window_visible;

        if is_minimized && !was_minimized {
            crate::ui::theme_media::clear_context_texture_cache(ctx);
            crate::ui::theme_media::clear_global_media_cache();
            self.cursor_preview_cache = None;
            self.cursor_maker_preview = None;
            self.hud_live_preview.clear();
            self.dashboard_hud_cards.clear();
            if !self.dev_console_cached_entries.is_empty() {
                self.dev_console_cached_entries.clear();
                self.dev_console_cached_entries.shrink_to_fit();
                self.dev_console_cached_gen = u64::MAX;
            }
            let any_install_busy = self.install_task_active.load(std::sync::atomic::Ordering::Relaxed)
                || self.studio_install_active.load(std::sync::atomic::Ordering::Relaxed)
                || self.self_update_active.load(std::sync::atomic::Ordering::Relaxed);
            if !any_install_busy {
                crate::launcher::process::set_current_process_eco_qos(true, false);
                if self
                    .last_ws_trim_at
                    .map_or(true, |t| t.elapsed() >= Duration::from_secs(10))
                {
                    crate::launcher::process::trim_current_process_working_set();
                    self.last_ws_trim_at = Some(Instant::now());
                }
            }
        } else if !is_minimized && was_minimized {
            crate::launcher::process::restore_current_process_normal_qos();
        }

        // One-time post-warmup trim releases unused OpenGL shader compiler pages (e.g. nvgpucomp64.dll) to Standby
        if Self::should_run_startup_ws_trim(
            in_test_harness,
            self.startup_ws_trimmed,
            self.boot_instant.elapsed(),
        ) {
            self.startup_ws_trimmed = true;
            crate::launcher::process::trim_current_process_working_set();
            self.last_ws_trim_at = Some(Instant::now());
        }

        // Tab-exit memory eviction & lazy FastFlags catalog activation
        if self.last_evicted_tab != self.current_tab
            || self.last_evicted_mods_subtab != self.qol.mods_sub_tab
            || self.last_evicted_social_subtab != self.qol.social_sub_tab
        {
            if self.last_evicted_tab == ActiveTab::Dashboard
                && self.current_tab != ActiveTab::Dashboard
                && !self.dashboard_hud_cards.is_empty()
            {
                self.dashboard_hud_cards.clear();
            }
            if self.last_evicted_tab == ActiveTab::Themes && self.current_tab != ActiveTab::Themes {
                let active_media = self
                    .config
                    .active_custom_theme()
                    .and_then(|ct| ct.background_media.as_deref())
                    .map(std::path::PathBuf::from);
                crate::ui::theme_media::evict_unused_theme_media(active_media.as_deref());
                if Self::should_trim_ws_on_themes_exit(
                    in_test_harness,
                    self.last_ws_trim_at.map(|t| t.elapsed()),
                ) {
                    crate::launcher::process::trim_current_process_working_set();
                    self.last_ws_trim_at = Some(Instant::now());
                }
            }
            if (self.last_evicted_tab == ActiveTab::Mods
                && self.last_evicted_mods_subtab == crate::ui::tabs::ModsSubTab::Cursors)
                && (self.current_tab != ActiveTab::Mods
                    || self.qol.mods_sub_tab != crate::ui::tabs::ModsSubTab::Cursors)
            {
                self.cursor_preview_cache = None;
                self.cursor_maker_preview = None;
            }
            if (self.last_evicted_tab == ActiveTab::Integrations
                && self.last_evicted_social_subtab
                    == crate::ui::tabs::SocialProfilesSubTab::ServerHud)
                && (self.current_tab != ActiveTab::Integrations
                    || self.qol.social_sub_tab
                        != crate::ui::tabs::SocialProfilesSubTab::ServerHud)
            {
                self.hud_live_preview.clear();
            }
            if self.last_evicted_tab == ActiveTab::DeveloperConsole
                && self.current_tab != ActiveTab::DeveloperConsole
                && !self.dev_console_cached_entries.is_empty()
            {
                self.dev_console_cached_entries.clear();
                self.dev_console_cached_entries.shrink_to_fit();
                self.dev_console_cached_gen = u64::MAX;
            }
            self.last_evicted_tab = self.current_tab;
            self.last_evicted_mods_subtab = self.qol.mods_sub_tab;
            self.last_evicted_social_subtab = self.qol.social_sub_tab;
        }
        if self.current_tab == ActiveTab::FastFlags {
            self.ensure_online_flag_catalog_loaded();
        }

        self.log_mirror.set_ui_active(Self::should_keep_log_mirror_active(
            self.current_tab,
            is_minimized,
            is_focused,
            has_pointer,
        ));

        // Periodic check for external modifications to ClientAppSettings.json (fast when editing FastFlags, relaxed otherwise)
        let flags_poll_interval = if self.current_tab == ActiveTab::FastFlags {
            Duration::from_millis(500)
        } else {
            Duration::from_millis(2500)
        };
        if !is_minimized && self.flags_disk_last_poll.elapsed() >= flags_poll_interval {
            self.flags_disk_last_poll = Instant::now();
            if !self.editing_studio_flags {
                self.check_external_flags_disk_update(ctx);
            }
        }

        // Periodic monitor scan: refresh list every 15 seconds when visible and focused
        if !is_minimized && is_focused && self.last_monitor_scan.elapsed() >= Duration::from_secs(15) {
            self.cached_monitors = DisplayManager::get_connected_monitors();
            self.last_monitor_scan = Instant::now();
        }

        // Automatic OxideStrap update check every 30 minutes while the app stays open (never installs by itself)
        if self.config.auto_check_launcher_updates
            && !crate::launcher::gpu_driver::is_test_harness_active()
            && self.update_prompt.is_none()
            && self.last_auto_launcher_check.elapsed() >= Duration::from_secs(30 * 60)
            && !self.launcher_update_active.load(std::sync::atomic::Ordering::SeqCst)
            && !self.self_update_active.load(std::sync::atomic::Ordering::SeqCst)
        {
            self.last_auto_launcher_check = Instant::now();
            self.launcher_check_manual = false;
            self.start_launcher_update_check();
        }

        // "Update available" consent dialog: the user decides -- Update Now, Remind Me Later, or Skip This Version
        if let Some(info) = self.update_prompt.clone() {
            let is_self_updating = self.self_update_active.load(std::sync::atomic::Ordering::SeqCst);
            let mut do_update = false;
            let mut do_later = false;
            let mut do_skip = false;
            let mut do_notes = false;
            let mut auto_check_pref = self.config.auto_check_launcher_updates;

            let modal_max_w = (ctx.screen_rect().width() - 32.0).clamp(260.0, 470.0);
            let modal_max_h = (ctx.screen_rect().height() - 96.0).clamp(120.0, 520.0);
            egui::Window::new("OxideStrap Update Available")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(modal_max_w);
                    egui::ScrollArea::vertical()
                        .id_salt("modal_update_available_scroll")
                        .max_height(modal_max_h)
                        .show(ui, |ui| {
                            ui.set_max_width(modal_max_w);
                            ui.colored_label(
                                egui::Color32::from_rgb(0, 210, 255),
                                egui::RichText::new(format!("OxideStrap {} is ready to install!", info.tag_name))
                                    .strong()
                                    .size(15.0),
                            );
                            ui.add_space(6.0);
                            ui.label(format!(
                                "You are running {}. This release is fully published and OxideStrap verifies its file size and SHA-256 before installing anything. OxideStrap restarts itself when the update finishes. Your settings are kept.",
                                OxideStrapUpdater::CURRENT_VERSION
                            ));
                            if let Some(ref name) = info.asset_name {
                                let size_txt = info
                                    .asset_size
                                    .map(|s| format!(" ({:.1} MB)", s as f64 / 1_048_576.0))
                                    .unwrap_or_default();
                                ui.add_space(3.0);
                                ui.weak(format!("Download: {}{}", name, size_txt));
                            }
                            ui.add_space(10.0);

                            if is_self_updating {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spinner();
                                    ui.colored_label(
                                        egui::Color32::from_rgb(0, 215, 255),
                                        "Downloading, verifying & installing update...",
                                    );
                                });
                            } else {
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("Update Now")
                                                    .strong()
                                                    .color(egui::Color32::BLACK),
                                            )
                                            .fill(egui::Color32::from_rgb(75, 238, 155))
                                            .min_size(egui::vec2(120.0, 28.0)),
                                        )
                                        .clicked()
                                    {
                                        do_update = true;
                                    }
                                    if ui
                                        .add_sized([130.0, 28.0], egui::Button::new("Remind Me Later"))
                                        .clicked()
                                    {
                                        do_later = true;
                                    }
                                    if ui
                                        .add_sized([130.0, 28.0], egui::Button::new("Skip This Version"))
                                        .clicked()
                                    {
                                        do_skip = true;
                                    }
                                    if ui.small_button("Release Notes").clicked() {
                                        do_notes = true;
                                    }
                                });
                            }
                            ui.add_space(8.0);
                            ui.checkbox(
                                &mut auto_check_pref,
                                "Check for updates automatically (always asks before installing)",
                            );
                        });
                });

            if auto_check_pref != self.config.auto_check_launcher_updates {
                self.config.auto_check_launcher_updates = auto_check_pref;
                self.config.auto_update_oxidestrap = auto_check_pref;
                self.save_config_if_autosave();
            }
            if do_notes && Self::is_safe_https_url(&info.html_url) {
                let _ = open::that(&info.html_url);
            }
            if do_update {
                self.start_self_update_task();
            } else if do_later {
                self.update_prompt = None;
            } else if do_skip {
                self.config.skipped_launcher_version = Some(info.tag_name.clone());
                self.save_config_checked();
                self.update_prompt = None;
                self.status_msg = Some((
                    format!("Skipped OxideStrap {}. You can still update anytime from Support & Donate / About.", info.tag_name),
                    false,
                    Instant::now(),
                ));
            }
        }

        // Render "Shortcut Already Exists" confirmation dialog if triggered from the menu
        if let Some(prompt) = self.pending_shortcut_prompt {
            let mut exec_pair: Option<(bool, bool)> = None;
            let mut close_prompt = false;

            let modal_max_w = (ctx.screen_rect().width() - 32.0).clamp(260.0, 450.0);
            let modal_max_h = (ctx.screen_rect().height() - 96.0).clamp(120.0, 520.0);
            egui::Window::new("Shortcut Already Exists")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(modal_max_w);
                    egui::ScrollArea::vertical()
                        .id_salt("modal_shortcut_exists_scroll")
                        .max_height(modal_max_h)
                        .show(ui, |ui| {
                            ui.set_max_width(modal_max_w);
                            match prompt {
                                PendingShortcutPrompt::Desktop => {
                                    ui.colored_label(
                                        egui::Color32::from_rgb(255, 200, 80),
                                        egui::RichText::new("OxideStrap is already on your Desktop!")
                                            .strong()
                                            .size(14.0),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        "An OxideStrap shortcut already exists on your Windows Desktop. Would you like to replace/refresh it anyway, or keep the existing shortcut?",
                                    );
                                    ui.add_space(12.0);
                                    ui.horizontal_wrapped(|ui| {
                                        if ui
                                            .button(
                                                egui::RichText::new("Yes, Replace Desktop Shortcut")
                                                    .strong()
                                                    .color(egui::Color32::from_rgb(80, 240, 150)),
                                            )
                                            .clicked()
                                        {
                                            exec_pair = Some((true, false));
                                        }
                                        if ui.button("No, Keep Existing").clicked() {
                                            close_prompt = true;
                                        }
                                    });
                                }
                                PendingShortcutPrompt::Taskbar => {
                                    ui.colored_label(
                                        egui::Color32::from_rgb(255, 200, 80),
                                        egui::RichText::new("OxideStrap is already on your Taskbar!")
                                            .strong()
                                            .size(14.0),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        "An OxideStrap shortcut is already pinned in your Windows Taskbar folder. Would you like to replace/refresh it anyway, or keep the existing shortcut?",
                                    );
                                    ui.add_space(12.0);
                                    ui.horizontal_wrapped(|ui| {
                                        if ui
                                            .button(
                                                egui::RichText::new("Yes, Replace Taskbar Shortcut")
                                                    .strong()
                                                    .color(egui::Color32::from_rgb(80, 240, 150)),
                                            )
                                            .clicked()
                                        {
                                            exec_pair = Some((false, true));
                                        }
                                        if ui.button("No, Keep Existing").clicked() {
                                            close_prompt = true;
                                        }
                                    });
                                }
                                PendingShortcutPrompt::Both {
                                    desktop_exists,
                                    taskbar_exists,
                                } => {
                                    let loc_label = match (desktop_exists, taskbar_exists) {
                                        (true, true) => "both your Desktop and Taskbar",
                                        (true, false) => "your Desktop",
                                        (false, true) => "your Taskbar",
                                        (false, false) => "your Desktop/Taskbar",
                                    };
                                    ui.colored_label(
                                        egui::Color32::from_rgb(255, 200, 80),
                                        egui::RichText::new(format!(
                                            "OxideStrap is already on {}!",
                                            loc_label
                                        ))
                                        .strong()
                                        .size(14.0),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(format!(
                                        "OxideStrap already has a shortcut on {}. Would you like to replace/refresh both shortcuts, or only add what is missing?",
                                        loc_label
                                    ));
                                    ui.add_space(12.0);
                                    ui.horizontal_wrapped(|ui| {
                                        if ui
                                            .button(
                                                egui::RichText::new("Replace & Refresh Both")
                                                    .strong()
                                                    .color(egui::Color32::from_rgb(80, 240, 150)),
                                            )
                                            .clicked()
                                        {
                                            exec_pair = Some((true, true));
                                        }
                                        if !(desktop_exists && taskbar_exists) {
                                            if ui.button("Only Add Missing Shortcut").clicked() {
                                                exec_pair = Some((!desktop_exists, !taskbar_exists));
                                            }
                                        }
                                        if ui.button("Cancel (Keep Existing)").clicked() {
                                            close_prompt = true;
                                        }
                                    });
                                }
                            }
                        });
                });

            if let Some((do_d, do_t)) = exec_pair {
                self.pending_shortcut_prompt = None;
                self.execute_shortcut_action(do_d, do_t);
            } else if close_prompt {
                self.pending_shortcut_prompt = None;
            }
        }

        // Render optional Microsoft Visual C++ Runtime headless installer prompt if VCRUNTIME140.dll is missing
        if self.show_vc_runtime_modal {
            let installing = self
                .vc_runtime_installing
                .load(std::sync::atomic::Ordering::SeqCst);
            if installing {
                ctx.request_repaint_after(Duration::from_millis(150));
            }
            if let Ok(mut guard) = self.vc_runtime_result.lock() {
                if let Some(res) = guard.take() {
                    self.vc_runtime_installing
                        .store(false, std::sync::atomic::Ordering::SeqCst);
                    match res {
                        Ok(msg) => {
                            self.vc_runtime_status = Some(msg.clone());
                            self.state.vc_runtime_prompt_dismissed = true;
                            self.user_mutated_state = true;
                            let _ = AppState::update_atomic(|state| {
                                state.vc_runtime_prompt_dismissed = true;
                            });
                            self.state_disk_cache = None;
                            self.status_msg = Some((msg, false, Instant::now()));
                            self.show_vc_runtime_modal = false;
                        }
                        Err(err) => {
                            self.vc_runtime_status = Some(err);
                        }
                    }
                }
            }

            if self.show_vc_runtime_modal {
                let is_busy = self
                    .vc_runtime_installing
                    .load(std::sync::atomic::Ordering::SeqCst);
                let modal_max_w = (ctx.screen_rect().width() - 32.0).clamp(260.0, 450.0);
                let modal_max_h = (ctx.screen_rect().height() - 96.0).clamp(120.0, 520.0);
                egui::Window::new("Install Microsoft Visual C++ Runtime?")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                    .show(ctx, |ui| {
                        ui.set_max_width(modal_max_w);
                        egui::ScrollArea::vertical()
                            .id_salt("modal_vc_runtime_scroll")
                            .max_height(modal_max_h)
                            .show(ui, |ui| {
                                ui.set_max_width(modal_max_w);
                                ui.label(
                                    egui::RichText::new("VCRUNTIME140.dll was not found on this PC")
                                        .color(egui::Color32::from_rgb(120, 200, 255))
                                        .strong()
                                        .size(14.0),
                                );
                                ui.add_space(6.0);
                                ui.label(
                                    "OxideStrap runs standalone without it, but Roblox and other apps may require \
                                    Microsoft's Visual C++ 2015-2022 Redistributable.\n\n\
                                    Would you like OxideStrap to download and install it silently in the background?",
                                );
                                if let Some(ref status) = self.vc_runtime_status {
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new(status)
                                            .color(egui::Color32::from_rgb(255, 190, 110))
                                            .size(12.0),
                                    );
                                }
                                ui.add_space(12.0);
                                if is_busy {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spinner();
                                        ui.label("Downloading and installing Microsoft Visual C++ Runtime silently...");
                                    });
                                } else {
                                    ui.horizontal_wrapped(|ui| {
                                        if ui
                                            .button(
                                                egui::RichText::new("Yes, Install Silently")
                                                    .color(egui::Color32::from_rgb(110, 235, 150))
                                                    .strong(),
                                            )
                                            .clicked()
                                        {
                                            if !self
                                                .vc_runtime_installing
                                                .swap(true, std::sync::atomic::Ordering::SeqCst)
                                            {
                                                self.vc_runtime_status = None;
                                                let flag = std::sync::Arc::clone(&self.vc_runtime_installing);
                                                let slot = std::sync::Arc::clone(&self.vc_runtime_result);
                                                let ctx_clone = ctx.clone();
                                                std::thread::spawn(move || {
                                                    let _guard = ResetBoolOnDrop(flag);
                                                    let res =
                                                        crate::launcher::os_compat::install_vc_redist_headlessly();
                                                    if let Ok(mut g) = slot.lock() {
                                                        *g = Some(res);
                                                    }
                                                    drop(_guard);
                                                    ctx_clone.request_repaint();
                                                });
                                            }
                                        }
                                        ui.add_space(8.0);
                                        if ui.button("No, Skip").clicked() {
                                            self.show_vc_runtime_modal = false;
                                            self.state.vc_runtime_prompt_dismissed = true;
                                            self.user_mutated_state = true;
                                            let _ = AppState::update_atomic(|state| {
                                                state.vc_runtime_prompt_dismissed = true;
                                            });
                                            self.state_disk_cache = None;
                                        }
                                    });
                                }
                            });
                    });
            }
        }

        // Render OS Compatibility Warning modal if triggered on Windows 7/8
        if self.show_os_warning_modal {
            let modal_max_w = (ctx.screen_rect().width() - 32.0).clamp(260.0, 440.0);
            let modal_max_h = (ctx.screen_rect().height() - 96.0).clamp(120.0, 520.0);
            egui::Window::new("Windows OS Compatibility Advisory")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(modal_max_w);
                    egui::ScrollArea::vertical()
                        .id_salt("modal_os_warning_scroll")
                        .max_height(modal_max_h)
                        .show(ui, |ui| {
                            ui.set_max_width(modal_max_w);
                            ui.label(
                                egui::RichText::new("Roblox Corporation Dropped Windows 7/8 Support")
                                    .color(egui::Color32::from_rgb(255, 180, 50))
                                    .strong()
                                    .size(14.0),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                "Roblox Corporation officially deprecated Windows 7, 8, and 8.1 in 2024. \
                                The Roblox 64-bit client with Hyperion (Byfron) Anti-Cheat strictly mandates 64-bit Windows 10 or Windows 11.\n\n\
                                Running Roblox on this version of Windows will likely cause it to crash immediately or fail to launch."
                            );
                            ui.add_space(12.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui.button(egui::RichText::new("Launch Anyway").color(egui::Color32::from_rgb(255, 200, 100))).clicked() {
                                    self.show_os_warning_modal = false;
                                    if self.evaluate_prelaunch_crash_guard() {
                                        self.spawn_loader();
                                    }
                                }
                                ui.add_space(8.0);
                                if ui.button("Dismiss").clicked() {
                                    self.show_os_warning_modal = false;
                                }
                            });
                        });
                });
        }

        // Pre-Launch Crash Doctor Guard modal (blocks launch when critical FastFlag conflicts/deprecated flags exist)
        if let Some(issues) = self.crash_doctor_guard_issues.clone() {
            let modal_max_w = (ctx.screen_rect().width() - 32.0).clamp(260.0, 480.0);
            let modal_max_h = (ctx.screen_rect().height() - 96.0).clamp(120.0, 520.0);
            let inner_list_h = (modal_max_h * 0.5).clamp(80.0, 180.0);
            egui::Window::new("Pre-Launch Crash Doctor Guard")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(modal_max_w);
                    egui::ScrollArea::vertical()
                        .id_salt("modal_crash_doctor_body_scroll")
                        .max_height(modal_max_h)
                        .show(ui, |ui| {
                            ui.set_max_width(modal_max_w);
                            ui.label(
                                egui::RichText::new("Critical FastFlag Crash Risk Detected Before Launch")
                                    .color(egui::Color32::from_rgb(255, 100, 100))
                                    .strong()
                                    .size(14.0),
                            );
                            ui.add_space(6.0);
                            egui::ScrollArea::vertical()
                                .id_salt("modal_crash_doctor_issues_scroll")
                                .max_height(inner_list_h)
                                .show(ui, |ui| {
                                    for issue in &issues {
                                        ui.label(
                                            egui::RichText::new(format!("- {}", issue.title))
                                                .strong()
                                                .color(egui::Color32::from_rgb(255, 200, 90)),
                                        );
                                        ui.label(&issue.description);
                                        if !issue.affected_keys.is_empty() {
                                            ui.weak(format!("Affected keys: {}", issue.affected_keys.join(", ")));
                                        }
                                        ui.weak(format!("Recommended: {}", issue.recommended_action));
                                        ui.add_space(6.0);
                                    }
                                });
                            ui.add_space(10.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .button(
                                        egui::RichText::new("1-Click Auto-Repair & Launch")
                                            .strong()
                                            .color(egui::Color32::from_rgb(80, 235, 145)),
                                    )
                                    .clicked()
                                {
                                    let mut player_flags = if !self.editing_studio_flags {
                                        self.flags_editor_text.clone()
                                    } else if let Some((ref cur, _, _)) = self.player_flags_stash {
                                        cur.clone()
                                    } else {
                                        FastFlagManager::get_live_flags_json(&self.config, None).0
                                    };
                                    let report = crate::launcher::crash_doctor::CrashDoctor::auto_repair(
                                        &mut self.config,
                                        &mut player_flags,
                                    );
                                    self.save_config_checked();
                                    if let Ok((_, target_path)) = FastFlagManager::save_from_json(
                                        &player_flags,
                                        &mut self.config,
                                        None,
                                    ) {
                                        self.player_flags_stash = Some((
                                            player_flags.clone(),
                                            player_flags.clone(),
                                            Some(target_path.clone()),
                                        ));
                                        if !self.editing_studio_flags {
                                            self.record_active_flags_mutation(player_flags);
                                            self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                                            self.flags_disk_path = Some(target_path);
                                            self.flags_syntax_error = None;
                                            self.refresh_flags_disk_timestamp();
                                        } else {
                                            self.player_undo_history.record(&player_flags);
                                        }
                                    }
                                    self.crash_doctor_guard_issues = None;
                                    self.spawn_loader();
                                    self.cached_roblox_running = true;
                                    self.last_state_refresh = None;
                                    self.status_msg = Some((
                                        format!(
                                            "Crash Doctor repaired {} issue(s); launching Roblox...",
                                            report.repaired_issues
                                        ),
                                        false,
                                        Instant::now(),
                                    ));
                                }
                                if ui
                                    .button(
                                        egui::RichText::new("Launch Anyway")
                                            .color(egui::Color32::from_rgb(255, 200, 100)),
                                    )
                                    .clicked()
                                {
                                    self.crash_doctor_guard_issues = None;
                                    self.save_config_checked();
                                    if self.config.autosave_enabled && !self.editing_studio_flags {
                                        if let Ok((_, target_path)) = self.save_active_editor_flags() {
                                            self.flags_disk_path = Some(target_path);
                                            self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                                            self.last_saved_config = self.config.clone();
                                            self.refresh_flags_disk_timestamp();
                                        }
                                    }
                                    self.spawn_loader_with_args(&["--splash", "--skip-crash-guard"]);
                                    self.cached_roblox_running = true;
                                    self.last_state_refresh = None;
                                }
                                if ui.button("Cancel").clicked() {
                                    self.crash_doctor_guard_issues = None;
                                }
                            });
                        });
                });
        }

        // FastFlags Import Diff Preview modal (Item 13)
        if let Some(pending) = self.pending_import_diff.as_ref() {
            let source_label = pending.source_label.clone();
            let added = pending.diff.added.clone();
            let modified = pending.diff.modified.clone();
            let removed = pending.diff.removed.clone();
            let unchanged_count = pending.diff.unchanged_count;
            let imported_count = pending.diff.imported_count;

            let mut do_confirm = false;
            let mut do_cancel = false;

            let modal_max_w = (ctx.screen_rect().width() - 32.0).clamp(260.0, 620.0);
            let modal_min_w = modal_max_w.min(480.0);
            let modal_max_h = (ctx.screen_rect().height() - 96.0).clamp(120.0, 520.0);
            let inner_diff_h = (modal_max_h * 0.55).clamp(80.0, 260.0);
            egui::Window::new("FastFlags Import Diff Preview")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_min_width(modal_min_w);
                    ui.set_max_width(modal_max_w);
                    egui::ScrollArea::vertical()
                        .id_salt("modal_import_diff_body_scroll")
                        .max_height(modal_max_h)
                        .show(ui, |ui| {
                            ui.set_max_width(modal_max_w);
                            ui.label(
                                egui::RichText::new(format!("Previewing merge from: {}", source_label))
                                    .strong()
                                    .size(13.5)
                                    .color(egui::Color32::from_rgb(0, 215, 255)),
                            );
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(
                                    egui::Color32::from_rgb(80, 235, 145),
                                    format!("+{} Added", added.len()),
                                );
                                ui.label("|");
                                ui.colored_label(
                                    egui::Color32::from_rgb(255, 200, 85),
                                    format!("~{} Modified", modified.len()),
                                );
                                ui.label("|");
                                ui.colored_label(
                                    egui::Color32::from_rgb(255, 115, 115),
                                    format!("-{} Removed", removed.len()),
                                );
                                ui.label("|");
                                ui.weak(format!("={} Unchanged ({} imported key(s))", unchanged_count, imported_count));
                            });
                            ui.add_space(6.0);
                            ui.separator();
                            ui.add_space(6.0);

                            egui::ScrollArea::vertical()
                                .id_salt("import_diff_preview_scroll")
                                .max_height(inner_diff_h)
                                .show(ui, |ui| {
                                    if added.is_empty() && modified.is_empty() && removed.is_empty() {
                                        ui.weak("No flag changes detected (all imported keys already match current values).");
                                    } else {
                                        for (k, val) in &added {
                                            ui.horizontal_wrapped(|ui| {
                                                let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                                                crate::ui::icons::paint_ui_icon(
                                                    ui.painter(),
                                                    r,
                                                    crate::ui::icons::UiIcon::Plus,
                                                    egui::Color32::from_rgb(80, 235, 145),
                                                );
                                                ui.monospace(k);
                                                ui.weak("=");
                                                ui.monospace(
                                                    egui::RichText::new(val.to_string())
                                                        .color(egui::Color32::from_rgb(80, 235, 145)),
                                                );
                                            });
                                        }
                                        for ch in &modified {
                                            ui.horizontal_wrapped(|ui| {
                                                let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                                                crate::ui::icons::paint_ui_icon(
                                                    ui.painter(),
                                                    r,
                                                    crate::ui::icons::UiIcon::Edit,
                                                    egui::Color32::from_rgb(255, 200, 85),
                                                );
                                                ui.monospace(&ch.key);
                                                ui.weak(":");
                                                ui.monospace(
                                                    egui::RichText::new(ch.old_value.to_string())
                                                        .color(egui::Color32::from_rgb(255, 130, 130)),
                                                );
                                                ui.weak("->");
                                                ui.monospace(
                                                    egui::RichText::new(ch.new_value.to_string())
                                                        .color(egui::Color32::from_rgb(80, 235, 145)),
                                                );
                                            });
                                        }
                                        for (k, val) in &removed {
                                            ui.horizontal_wrapped(|ui| {
                                                let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                                                crate::ui::icons::paint_ui_icon(
                                                    ui.painter(),
                                                    r,
                                                    crate::ui::icons::UiIcon::Minus,
                                                    egui::Color32::from_rgb(255, 115, 115),
                                                );
                                                ui.monospace(k);
                                                ui.weak("=");
                                                ui.monospace(val.to_string());
                                            });
                                        }
                                    }
                                });

                            ui.add_space(10.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .button(
                                        egui::RichText::new("Confirm Merge")
                                            .strong()
                                            .color(egui::Color32::from_rgb(80, 235, 145)),
                                    )
                                    .clicked()
                                {
                                    do_confirm = true;
                                }
                                if ui.button("Cancel").clicked() {
                                    do_cancel = true;
                                }
                            });
                        });
                });

            if do_confirm {
                if let Err(e) = self.confirm_pending_import_diff() {
                    self.status_msg = Some((e, true, Instant::now()));
                }
            } else if do_cancel {
                self.cancel_pending_import_diff();
            }
        }

        // Synchronize process and active session state at adaptive intervals (minimized/idle saves CPU)
        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let pending_ping_resolution = self.cached_roblox_running
            && self.cached_active_sessions.iter().any(|s| {
                s.status == crate::config::ServerStatus::Connecting
                    || (s.status == crate::config::ServerStatus::InGame
                        && s.ping_ms.is_none()
                        && now_unix.saturating_sub(s.updated_at) <= 20)
            });
        let refresh_interval = if pending_ping_resolution {
            Duration::from_millis(500)
        } else if self.cached_roblox_running || self.cached_studio_running {
            Duration::from_millis(1200)
        } else if is_minimized {
            Duration::from_millis(8000)
        } else {
            Duration::from_millis(4000)
        };

        if self
            .last_state_refresh
            .map_or(true, |t| t.elapsed() >= refresh_interval)
        {
            self.last_state_refresh = Some(Instant::now());
            let in_test_harness = crate::launcher::gpu_driver::is_test_harness_active();
            let was_running = self.cached_roblox_running;
            let (player_pids, studio_pids, crash_pids) =
                crate::launcher::process::find_player_studio_and_crash_pids_single_snapshot();
            self.cached_roblox_running = !player_pids.is_empty();
            self.cached_studio_running = !studio_pids.is_empty();
            if !in_test_harness
                && (!crash_pids.is_empty()
                    || self
                        .last_orphan_sweep
                        .map_or(true, |t| t.elapsed() >= Duration::from_secs(12)))
            {
                self.last_orphan_sweep = Some(Instant::now());
                let _ = crate::launcher::process::clean_orphan_roblox_zombies();
            }
            self.state
                .refresh_in_place_with_running(&mut self.state_disk_cache, self.cached_roblox_running);
            for entry in &self.state.server_history {
                if let Some(ref g) = entry.game_name {
                    crate::ui::style::StyleManager::ensure_unicode_fonts_if_needed(ctx, g);
                }
                if !entry.location.is_ascii() {
                    crate::ui::style::StyleManager::ensure_unicode_fonts_if_needed(ctx, &entry.location);
                }
            }
            self.push_auto_removed_notice_if_new();
            if was_running && !self.cached_roblox_running && !in_test_harness {
                let _ = crate::launcher::process::enforce_clean_orphan_roblox_on_exit();
                self.cached_roblox_running = crate::launcher::process::is_roblox_running();
                if !self.cached_roblox_running && self.config.auto_clean_on_exit {
                    let cfg_clone = self.config.clone();
                    std::thread::spawn(move || {
                        let _ = crate::launcher::cleaner::RobloxCleaner::run_auto_clean_on_exit(
                            None,
                            &cfg_clone,
                        );
                    });
                }
            }
            if !self.cached_roblox_running
                && crate::profiles::ProfileManager::reconcile_auto_profile_restore_if_idle()
            {
                self.config = AppConfig::load();
                self.refresh_after_config_replace();
            }
            if was_running && !self.cached_roblox_running && !self.cached_studio_running && self.config.high_res_timer_enabled {
                crate::launcher::process::disable_high_resolution_timer();
            }
            if self.config.enable_discord_rpc && !is_minimized && is_focused {
                self.cached_discord_pipe_available =
                    crate::rpc::discord::DiscordRpc::is_discord_pipe_available();
            } else if !self.config.enable_discord_rpc {
                self.cached_discord_pipe_available = false;
            }
            self.cached_active_sessions = if self.cached_roblox_running {
                crate::launcher::server_tracker::ActiveServerState::get_active_sessions()
            } else {
                Vec::new()
            };
        }

        // Compute adaptive idle wake interval instead of spinning continuously when idle
        let any_bg_task_active = self.install_task_active.load(std::sync::atomic::Ordering::Relaxed)
            || self.studio_install_active.load(std::sync::atomic::Ordering::Relaxed)
            || self.update_check_active.load(std::sync::atomic::Ordering::Relaxed)
            || self.studio_update_check_active.load(std::sync::atomic::Ordering::Relaxed)
            || self.launcher_update_active.load(std::sync::atomic::Ordering::Relaxed)
            || self.self_update_active.load(std::sync::atomic::Ordering::Relaxed)
            || self.is_syncing_online_flags.load(std::sync::atomic::Ordering::Relaxed)
            || self.qol.history_join_check_active.load(std::sync::atomic::Ordering::Relaxed)
            || self.qol.crash_submit_active.load(std::sync::atomic::Ordering::Relaxed);

        let next_idle_wake = if any_bg_task_active {
            Duration::from_millis(120)
        } else if !is_minimized
            && (is_focused || has_pointer)
            && self.current_tab == ActiveTab::DeveloperConsole
            && !self.log_mirror.is_paused()
            && (self.cached_roblox_running || self.cached_studio_running)
        {
            Duration::from_millis(200)
        } else if self.status_msg.as_ref().map_or(false, |(_, _, t)| t.elapsed() < Duration::from_secs(6)) {
            Duration::from_millis(500)
        } else if pending_ping_resolution && is_window_visible {
            Duration::from_millis(500)
        } else if self.cached_roblox_running || self.cached_studio_running {
            if !is_window_visible {
                Duration::from_millis(4000)
            } else {
                Duration::from_millis(1000)
            }
        } else if is_minimized {
            Duration::from_millis(5000)
        } else {
            Duration::from_millis(2000)
        };
        ctx.request_repaint_after(next_idle_wake);

        if self.cached_roblox_running {

            // Periodic UI-side active server ping poller:
            // Refreshes active server ping when no watcher is running OR while an active session
            // is still waiting on its initial ping measurement, with an in-flight guard and IP match
            // check so probes never overlap or stamp stale pings after a server hop.
            if !crate::launcher::gpu_driver::is_test_harness_active()
                && self
                    .last_ui_ping_poll
                    .map_or(true, |t| t.elapsed() >= Duration::from_millis(2500))
                && !self.ui_ping_poll_active.swap(true, std::sync::atomic::Ordering::SeqCst)
            {
                self.last_ui_ping_poll = Some(Instant::now());
                let targets: Vec<(u32, String)> = self
                    .cached_active_sessions
                    .iter()
                    .filter(|s| {
                        s.status == crate::config::ServerStatus::InGame
                            && (s.ping_ms.is_none()
                                || !crate::launcher::process::is_watcher_running(s.pid))
                    })
                    .filter_map(|s| s.server_ip.as_ref().map(|ip| (s.pid, ip.clone())))
                    .collect();
                if targets.is_empty() {
                    self.ui_ping_poll_active
                        .store(false, std::sync::atomic::Ordering::SeqCst);
                } else {
                    let poll_flag = std::sync::Arc::clone(&self.ui_ping_poll_active);
                    std::thread::spawn(move || {
                        let _guard = ResetBoolOnDrop(poll_flag);
                        for (target_pid, target_ip) in targets {
                            if let Some(rtt) =
                                crate::launcher::server_tracker::ServerTracker::measure_ping(&target_ip)
                            {
                                let _ = crate::launcher::server_tracker::ActiveServerState::update_ping_for_pid_if_ip(
                                    Some(target_pid),
                                    &target_ip,
                                    rtt,
                                );
                            }
                        }
                    });
                }
            }
        }

        // Background watcher auto-attacher: If Roblox Player or Studio is running without an active watcher,
        // spawn a detached watcher independently for Player (real windowed/minimized instances) and Studio
        // (never attach Player watcher to headless `--launch-to-tray` holdovers so orphan sweep cleans them).
        if Self::should_poll_background_watchers(
            self.cached_roblox_running,
            self.cached_studio_running,
            crate::launcher::gpu_driver::is_test_harness_active(),
            self.last_watcher_check.map_or(Duration::MAX, |t| t.elapsed()),
        ) {
            self.last_watcher_check = Some(Instant::now());
            if self.cached_roblox_running {
                let pids = crate::launcher::process::get_cached_roblox_pids();
                for pid in pids {
                    if !crate::launcher::process::is_watcher_running(pid)
                        && !crate::launcher::process::is_tray_launch_process(pid)
                        && crate::launcher::process::process_has_visible_window(pid)
                    {
                        let _ = crate::rpc::discord::DiscordRpc::spawn_background_watcher(pid);
                    }
                }
            }
            for studio_pid in Self::studio_watcher_pids_to_attach(
                self.cached_studio_running,
                self.config.enable_crash_reports,
                self.config.enable_discord_rpc,
                self.config.discord_enable_studio_rpc,
                crate::launcher::process::get_cached_roblox_studio_pids,
                crate::launcher::process::is_watcher_running,
            ) {
                let _ = crate::rpc::discord::DiscordRpc::spawn_studio_background_watcher(studio_pid);
            }
        }

            // Apply completed background server history ping & closed-server probe results
            let completed_probe = self
                .history_probe_results
                .lock()
                .ok()
                .and_then(|mut guard| guard.take());
            if let Some(results) = completed_probe {
                let removed = AppState::apply_server_history_probe_results(&results);
                // If history probe resolved a live ping for an active session still showing "Measuring...",
                // sync it straight into ActiveServerState AND refresh cached_active_sessions immediately.
                let mut synced_active_ping = false;
                for session in &self.cached_active_sessions {
                    if session.status == crate::config::ServerStatus::InGame
                        && session.ping_ms.is_none()
                    {
                        if let Some(ref ip) = session.server_ip {
                            if let Some(rtt) = self.state.server_history.iter().find_map(|e| {
                                if &e.server_ip == ip {
                                    results
                                        .iter()
                                        .find(|(k, _, _, _)| k == &e.entry_key())
                                        .and_then(|(_, p, _, _)| *p)
                                } else {
                                    None
                                }
                            }) {
                                if crate::launcher::server_tracker::ActiveServerState::update_ping_for_pid_if_ip(
                                    Some(session.pid),
                                    ip,
                                    rtt,
                                ) {
                                    synced_active_ping = true;
                                }
                            }
                        }
                    }
                }
                if synced_active_ping && self.cached_roblox_running {
                    self.cached_active_sessions =
                        crate::launcher::server_tracker::ActiveServerState::get_active_sessions();
                }
                self.state_disk_cache = None;
                self.state.refresh_in_place(&mut self.state_disk_cache);
                self.push_auto_removed_notice_if_new();
                if !removed.is_empty() {
                    let now = Instant::now();
                    for desc in &removed {
                        let msg = format!("Closed server automatically removed: {}", desc);
                        if !self.dismissed_closed_server_notices.contains(&msg)
                            && !self.removed_closed_servers_log.iter().any(|(m, _)| m == &msg)
                        {
                            self.removed_closed_servers_log.push((msg, now));
                        }
                    }
                    self.status_msg = Some((
                        format!(
                            "Auto-removed {} closed game server(s) from history.",
                            removed.len()
                        ),
                        false,
                        now,
                    ));
                }
            }

            // Prune expired closed-server notices after 45 seconds
            self.removed_closed_servers_log
                .retain(|(_, ts)| ts.elapsed() < Duration::from_secs(45));

            // Periodically probe Recent Game Servers only while Dashboard is visible and focused
            if Self::should_spawn_server_history_probe(
                self.current_tab,
                is_minimized,
                is_focused,
                !self.state.server_history.is_empty(),
                self.last_history_ping_poll
                    .map_or(Duration::MAX, |t| t.elapsed()),
                crate::launcher::gpu_driver::is_test_harness_active(),
            ) {
                self.last_history_ping_poll = Some(Instant::now());
                self.spawn_server_history_probe();
            }

        // Sync egui visuals, UI scale, and compact density without serializing CustomTheme JSON every frame
        let theme_sig_poll_id = egui::Id::new("oxidestrap_theme_sig_last_poll");
        let cached_sig_poll =
            ctx.data_mut(|d| d.get_temp::<(Instant, Option<String>)>(theme_sig_poll_id));
        let should_recompute_theme_sig = self.active_ui_theme != self.config.ui_theme
            || self.qol.active_theme_visual_sig.is_empty()
            || cached_sig_poll.as_ref().map_or(true, |(last_t, last_custom_id)| {
                last_custom_id != &self.config.active_custom_theme_id
                    || last_t.elapsed() >= Duration::from_millis(500)
            })
            || self.current_tab == ActiveTab::Themes;
        if should_recompute_theme_sig {
            ctx.data_mut(|d| {
                d.insert_temp(
                    theme_sig_poll_id,
                    (Instant::now(), self.config.active_custom_theme_id.clone()),
                );
            });
            let cur_theme_sig = self.compute_active_theme_signature();
            if self.active_ui_theme != self.config.ui_theme
                || self.qol.active_theme_visual_sig != cur_theme_sig
            {
                self.active_ui_theme = self.config.ui_theme;
                self.qol.active_theme_visual_sig = cur_theme_sig;
                crate::ui::style::StyleManager::apply_theme_for_config(ctx, &self.config);
                if self.current_tab != ActiveTab::Themes {
                    let active_media = self
                        .config
                        .active_custom_theme()
                        .and_then(|ct| ct.background_media.as_deref())
                        .map(std::path::PathBuf::from);
                    crate::ui::theme_media::evict_unused_theme_media(active_media.as_deref());
                }
            }
        }
        let target_scale = crate::config::sanitize_ui_scale(self.config.ui_scale);
        let mut zoom_changed = false;
        if (self.active_ui_scale - target_scale).abs() > 1e-4
            || self.active_compact_density != self.config.compact_density
            || !crate::ui::style::StyleManager::is_ui_scale_and_density_applied(
                ctx,
                target_scale,
                self.config.compact_density,
            )
        {
            zoom_changed = (ctx.zoom_factor() - target_scale).abs() > 1e-4;
            self.active_ui_scale = target_scale;
            self.active_compact_density = self.config.compact_density;
            crate::ui::style::StyleManager::apply_ui_scale_and_density(
                ctx,
                self.active_ui_scale,
                self.active_compact_density,
            );
            if zoom_changed {
                // Re-run this frame immediately at the new zoom_factor so scale changes take effect without a stale-zoom frame.
                ctx.request_discard("ui_scale zoom changed");
            }
            ctx.request_repaint();
        }

        // Persist tab changes immediately and window geometry debounced (750ms after move/resize settles)
        let cur_tab_key = self.current_tab.as_config_key();
        if self.qol.last_persisted_tab.as_deref() != Some(cur_tab_key) {
            self.qol.last_persisted_tab = Some(cur_tab_key.to_string());
            self.persist_window_ergonomics(true);
        }
        let (vp_outer, vp_inner) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().inner_rect));
        let vp_zoom = ctx.zoom_factor();
        if !is_minimized && !self.is_maximized && !zoom_changed {
            if let (Some(outer), Some(inner)) = (vp_outer, vp_inner) {
                if let Some(snap) = Self::capture_window_geometry_for_zoom(
                    outer.min.x,
                    outer.min.y,
                    inner.width(),
                    inner.height(),
                    vp_zoom,
                ) {
                    if self.qol.last_geometry_snapshot != Some(snap) {
                        self.qol.last_geometry_snapshot = Some(snap);
                        self.qol.geometry_dirty_since = Some(Instant::now());
                        ctx.request_repaint_after(Duration::from_millis(800));
                    }
                }
            }
        }
        if let Some(dirty_at) = self.qol.geometry_dirty_since {
            let elapsed = dirty_at.elapsed();
            if elapsed >= Duration::from_millis(750) {
                self.persist_window_ergonomics(true);
            } else {
                let wait = Duration::from_millis(800).saturating_sub(elapsed);
                ctx.request_repaint_after(wait.max(Duration::from_millis(50)));
            }
        }
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);
        let ui_time_secs = ctx.input(|i| i.time);
        if is_window_visible {
            self.last_visible_time_secs = ui_time_secs;
        }
        let frame_anim_time = if is_window_visible {
            ui_time_secs
        } else {
            self.last_visible_time_secs
        };

        // --- Custom Framed Window Rendering ---
        // Paint the outer window background, active theme ambient artwork (or custom GIF/image), and unclipped 1px border across all four edges and corners.
        let needs_theme_repaint =
            crate::ui::style::StyleManager::paint_window_outer_frame_for_config_with_seed(
                ctx,
                self.is_maximized,
                &self.config,
                frame_anim_time,
                self.session_effect_seed,
            );
        let themes_tab_animating = self.current_tab == ActiveTab::Themes
            && (self.config.theme_ambient_effects
                || self
                    .qol
                    .custom_theme_draft
                    .as_ref()
                    .and_then(|d| d.background_media.as_deref())
                    .map_or(false, |p| crate::ui::theme_media::is_media_path_animated(std::path::Path::new(p)))
                || self
                    .config
                    .custom_themes
                    .iter()
                    .filter_map(|t| t.background_media.as_deref())
                    .any(|p| crate::ui::theme_media::is_media_path_animated(std::path::Path::new(p))));
        let active_custom_has_animated_gif = self
            .config
            .active_custom_theme()
            .and_then(|t| t.background_media.as_deref())
            .map_or(false, |p| {
                crate::ui::theme_media::is_media_path_animated(std::path::Path::new(p))
            });
        if Self::should_request_theme_animation_repaint(
            is_minimized,
            is_window_visible,
            in_test_harness,
            needs_theme_repaint,
            themes_tab_animating,
        ) {
            let anim_interval = Self::adaptive_theme_animation_interval(
                self.current_tab,
                self.config.ui_theme,
                active_custom_has_animated_gif,
                is_focused,
                has_pointer,
                self.last_interaction_at.elapsed(),
            );
            ctx.request_repaint_after(anim_interval);
        } else if !is_minimized
            && !is_window_visible
            && !in_test_harness
            && (needs_theme_repaint || themes_tab_animating)
        {
            // 100% occluded behind opaque windows: near-0% CPU/GPU probe so uncovering snaps back <= 300ms
            ctx.request_repaint_after(Duration::from_millis(300));
        }

        let compact = self.config.compact_density;
        let ui_lang = active_ui_lang;

        // Only auto-collapse wide LeftSidebar to TopTabs on narrow viewports (< 540px);
        // keep SlimIconDock intact since its 54px rail works cleanly even on narrow windows.
        let effective_layout = if self.config.window_layout
            == crate::config::WindowLayout::LeftSidebar
            && ctx.screen_rect().width() < 540.0
        {
            crate::config::WindowLayout::TopTabs
        } else {
            self.config.window_layout
        };
        let has_chrome_shell = matches!(
            effective_layout,
            crate::config::WindowLayout::LeftSidebar | crate::config::WindowLayout::SlimIconDock
        );
        let chrome_fill = egui::Color32::from_rgba_unmultiplied(
            theme_palette.card_bg.r(),
            theme_palette.card_bg.g(),
            theme_palette.card_bg.b(),
            188,
        );
        let inset_px = if self.is_maximized { 0.0 } else { 1.0 };
        let inner_corner_r = if self.is_maximized {
            0.0
        } else {
            (crate::ui::style::StyleManager::WINDOW_ROUNDING - 0.5).max(0.0)
        };

        // --- Full-Width Custom Titlebar Top Panel ---
        // Rendered BEFORE SidePanel::left and CentralPanel so the titlebar always spans full width
        // with matching top corner rounding (9.5 inside 1px inset when windowed) and zero corner alpha leaks.
        let titlebar_rounding = if self.is_maximized {
            egui::Rounding::ZERO
        } else {
            egui::Rounding {
                nw: inner_corner_r,
                ne: inner_corner_r,
                sw: 0.0,
                se: 0.0,
            }
        };
        let titlebar_frame = if has_chrome_shell {
            egui::Frame::none()
                .fill(chrome_fill)
                .rounding(titlebar_rounding)
                .outer_margin(egui::Margin {
                    left: inset_px,
                    right: inset_px,
                    top: inset_px,
                    bottom: 0.0,
                })
                .inner_margin(egui::Margin {
                    left: (if compact { 8.0 } else { 12.0 }) - inset_px,
                    right: (if compact { 8.0 } else { 12.0 }) - inset_px,
                    top: (if compact { 8.0 } else { 12.0 }) - inset_px,
                    bottom: if compact { 5.0 } else { 7.0 },
                })
        } else {
            egui::Frame::none()
                .rounding(titlebar_rounding)
                .inner_margin(egui::Margin {
                    left: if compact { 8.0 } else { 12.0 },
                    right: if compact { 8.0 } else { 12.0 },
                    top: if compact { 8.0 } else { 12.0 },
                    bottom: 0.0,
                })
        };
        let mut titlebar_right_reserve_w = 152.0_f32;
        let titlebar_resp = egui::TopBottomPanel::top("main_titlebar")
            .frame(titlebar_frame)
            .show_separator_line(false)
            .show(ctx, |ui| {
                titlebar_right_reserve_w =
                    self.render_custom_titlebar(ui, ctx, &theme_palette);
                if !has_chrome_shell {
                    ui.add_space(if compact { 4.0 } else { 6.0 });
                    ui.separator();
                }
            });
        let titlebar_h = titlebar_resp.response.rect.height().max(32.0);
        if has_chrome_shell {
            let tr = titlebar_resp.response.rect;
            ctx.layer_painter(titlebar_resp.response.layer_id).hline(
                (tr.left() + inset_px)..=(tr.right() - inset_px),
                tr.bottom() - 0.5,
                egui::Stroke::new(1.0_f32, theme_palette.card_border),
            );
        }

        // --- Docked Bottom Status Bar Panel ---
        // Pinned to the bottom of the window using TopBottomPanel::bottom.
        // Matches the left sidebar frosted fill in rail layouts with inner-radius bottom corners
        // so zero pixels poke outside the window's rounded frame.
        let bottom_rounding = if self.is_maximized {
            egui::Rounding::ZERO
        } else {
            egui::Rounding {
                nw: 0.0,
                ne: 0.0,
                sw: inner_corner_r,
                se: inner_corner_r,
            }
        };

        let bottom_frame = if has_chrome_shell {
            egui::Frame::none()
                .fill(chrome_fill)
                .rounding(bottom_rounding)
                .outer_margin(egui::Margin {
                    left: inset_px,
                    right: inset_px,
                    top: 0.0,
                    bottom: inset_px,
                })
                .inner_margin(egui::Margin {
                    left: (if compact { 10.0 } else { 14.0 }) - inset_px,
                    right: (if compact { 10.0 } else { 14.0 }) - inset_px,
                    top: if compact { 4.5 } else { 6.0 },
                    bottom: (if compact { 5.0 } else { 8.0 }) - inset_px,
                })
        } else {
            egui::Frame::none()
                .rounding(bottom_rounding)
                .inner_margin(egui::Margin {
                    left: if compact { 10.0 } else { 14.0 },
                    right: if compact { 10.0 } else { 14.0 },
                    top: if compact { 1.5 } else { 3.0 },
                    bottom: if compact { 5.0 } else { 8.0 },
                })
        };

        let status_bar_resp = egui::TopBottomPanel::bottom("main_status_bar")
            .frame(bottom_frame)
            .show_separator_line(false)
            .show(ctx, |ui| {
                if !has_chrome_shell {
                    ui.separator();
                    ui.add_space(3.0);
                }

                // Tiered right-hand system info so narrow/scaled windows never collide with the
                // left-hand status message; left text strictly truncates inside the remaining width.
                let auto_status = if self.config.autosave_enabled {
                    crate::ui::i18n::tr_str(active_ui_lang, "Auto-Save: ON")
                } else {
                    crate::ui::i18n::tr_str(active_ui_lang, "Auto-Save: OFF")
                };
                let arch_tag = match std::env::consts::ARCH {
                    "x86_64" => "x64",
                    "x86" => "x32",
                    "aarch64" => "ARM64",
                    other => other,
                };
                let avail_w = ui.available_width().max(0.0);
                let body_font = egui::TextStyle::Body.resolve(ui.style());
                let measure_w = |txt: &str| -> f32 {
                    ui.painter()
                        .layout_no_wrap(txt.to_string(), body_font.clone(), egui::Color32::WHITE)
                        .size()
                        .x
                };
                let full_right = format!(
                    "Native Rust ({}) | Win7-Win11 (x32/x64/ARM) | {}",
                    arch_tag, auto_status
                );
                let compact_right = format!("Native Rust ({}) | {}", arch_tag, auto_status);
                let min_right = auto_status.to_string();

                let full_w = measure_w(&full_right);
                let compact_w = measure_w(&compact_right);
                let min_w = measure_w(&min_right);

                let (shown_right, shown_right_w): (Option<String>, f32) =
                    if avail_w >= full_w + 150.0 {
                        (Some(full_right), full_w)
                    } else if avail_w >= compact_w + 120.0 {
                        (Some(compact_right), compact_w)
                    } else if avail_w >= min_w + 90.0 {
                        (Some(min_right), min_w)
                    } else {
                        (None, 0.0)
                    };
                let left_w = if shown_right.is_some() {
                    (avail_w - shown_right_w - 16.0).max(0.0)
                } else {
                    avail_w
                };
                let row_h = ui.text_style_height(&egui::TextStyle::Body).max(20.0);

                let (left_text, left_color) = if let Some((ref msg, is_err, _)) = self.status_msg {
                    crate::ui::style::StyleManager::ensure_unicode_fonts_if_needed(ctx, msg);
                    (
                        msg.clone(),
                        if is_err { egui::Color32::RED } else { egui::Color32::GREEN },
                    )
                } else {
                    let raw_status = if self.is_registered {
                        "Status: Registered as Default Launcher"
                    } else {
                        "Status: Not Registered"
                    };
                    (
                        crate::ui::i18n::tr_owned(active_ui_lang, raw_status),
                        ui.visuals().text_color(),
                    )
                };

                ui.horizontal(|ui| {
                    if left_w > 4.0 {
                        ui.allocate_ui_with_layout(
                            egui::vec2(left_w, row_h),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_min_width(left_w);
                                ui.set_max_width(left_w);
                                ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
                                let status_resp = ui
                                    .add(
                                        egui::Label::new(
                                            egui::RichText::new(&left_text).color(left_color),
                                        )
                                        .truncate()
                                        .sense(egui::Sense::click()),
                                    )
                                    .on_hover_text(format!(
                                        "{}\nClick to copy status message",
                                        left_text
                                    ));
                                if status_resp.clicked() {
                                    ui.output_mut(|o| o.copied_text = left_text.clone());
                                }
                            },
                        );
                    }

                    if let Some(right_text) = shown_right {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.weak(right_text);
                        });
                    }
                });
            });
        if has_chrome_shell {
            let br = status_bar_resp.response.rect;
            ctx.layer_painter(status_bar_resp.response.layer_id).hline(
                (br.left() + inset_px)..=(br.right() - inset_px),
                br.top() + 0.5,
                egui::Stroke::new(1.0_f32, theme_palette.card_border),
            );
        }

        let (dev_err_count, dev_warn_count) = self.log_mirror.error_and_warning_counts();
        let dev_base = crate::ui::i18n::tr(ui_lang, crate::ui::i18n::UiKey::TabDevConsole);
        let dev_tab_label = match (dev_err_count, dev_warn_count) {
            (0, 0) => dev_base.to_string(),
            (e, 0) => format!("{} [{}E]", dev_base, e),
            (0, w) => format!("{} [{}W]", dev_base, w),
            (e, w) => format!("{} [{}E {}W]", dev_base, e, w),
        };
        let dev_alert_color = if dev_err_count > 0 {
            Some(if ctx.style().visuals.dark_mode {
                egui::Color32::from_rgb(255, 130, 130)
            } else {
                egui::Color32::from_rgb(190, 35, 35)
            })
        } else if dev_warn_count > 0 {
            Some(if ctx.style().visuals.dark_mode {
                egui::Color32::from_rgb(255, 210, 105)
            } else {
                egui::Color32::from_rgb(165, 105, 0)
            })
        } else {
            None
        };
        let dev_text_override = if self.current_tab != ActiveTab::DeveloperConsole {
            dev_alert_color
        } else {
            None
        };

        let nav_tabs: [(
            ActiveTab,
            crate::ui::icons::UiIcon,
            &str,
            Option<egui::Color32>,
            Option<egui::Color32>,
        ); 8] = [
            (
                ActiveTab::Dashboard,
                crate::ui::icons::UiIcon::Dashboard,
                crate::ui::i18n::tr(ui_lang, crate::ui::i18n::UiKey::TabDashboard),
                None,
                None,
            ),
            (
                ActiveTab::FastFlags,
                crate::ui::icons::UiIcon::Performance,
                crate::ui::i18n::tr(ui_lang, crate::ui::i18n::UiKey::TabFastFlags),
                None,
                None,
            ),
            (
                ActiveTab::DeveloperConsole,
                crate::ui::icons::UiIcon::Console,
                dev_tab_label.as_str(),
                dev_text_override,
                dev_alert_color,
            ),
            (
                ActiveTab::Mods,
                crate::ui::icons::UiIcon::Mods,
                crate::ui::i18n::tr(ui_lang, crate::ui::i18n::UiKey::TabModsAudio),
                None,
                None,
            ),
            (
                ActiveTab::Themes,
                crate::ui::icons::UiIcon::Themes,
                crate::ui::i18n::tr(ui_lang, crate::ui::i18n::UiKey::TabThemes),
                None,
                None,
            ),
            (
                ActiveTab::Integrations,
                crate::ui::icons::UiIcon::Social,
                crate::ui::i18n::tr(ui_lang, crate::ui::i18n::UiKey::TabSocialProfiles),
                None,
                None,
            ),
            (
                ActiveTab::Installation,
                crate::ui::icons::UiIcon::Setup,
                crate::ui::i18n::tr(ui_lang, crate::ui::i18n::UiKey::TabSetupMaintenance),
                None,
                None,
            ),
            (
                ActiveTab::AboutDonate,
                crate::ui::icons::UiIcon::Settings,
                crate::ui::i18n::tr(ui_lang, crate::ui::i18n::UiKey::TabSettingsAbout),
                None,
                None,
            ),
        ];

        // --- Optional Left Sidebar (Layout 2, default) or Slim Icon Dock (Layout 3) ---
        if effective_layout == crate::config::WindowLayout::LeftSidebar {
            let rail_w = if compact { 186.0 } else { 202.0 };
            let sidebar_frame = egui::Frame::none()
                .fill(chrome_fill)
                .rounding(egui::Rounding::ZERO)
                .outer_margin(egui::Margin {
                    left: inset_px,
                    right: 0.0,
                    top: 0.0,
                    bottom: 0.0,
                })
                .inner_margin(egui::Margin {
                    left: if compact { 6.0 } else { 8.0 },
                    right: if compact { 6.0 } else { 8.0 },
                    top: if compact { 4.0 } else { 6.0 },
                    bottom: if compact { 6.0 } else { 8.0 },
                });
            let mut launch_player = false;
            let mut launch_studio = false;
            let side_resp = egui::SidePanel::left("main_left_sidebar")
                .resizable(false)
                .exact_width(rail_w)
                .frame(sidebar_frame)
                .show_separator_line(false)
                .show(ctx, |ui| {
                    let item_gap_y = if compact { 2.0 } else { 3.0 };
                    ui.spacing_mut().item_spacing.y = item_gap_y;
                    let total_avail_h = ui.available_height();
                    let full_footer_h = if compact { 74.0 } else { 84.0 };
                    let single_footer_h = if compact { 42.0 } else { 48.0 };
                    let (show_footer, show_studio_btn, chosen_footer_h) =
                        if total_avail_h >= full_footer_h + 72.0 {
                            (true, true, full_footer_h)
                        } else if total_avail_h >= single_footer_h + 72.0 {
                            (true, false, single_footer_h)
                        } else {
                            (false, false, 0.0)
                        };
                    let nav_max_h = if show_footer {
                        (total_avail_h - chosen_footer_h - item_gap_y).max(72.0)
                    } else {
                        total_avail_h.max(72.0)
                    };

                    // Dashboard MUST be the very first text rendered inside the sidebar.
                    egui::ScrollArea::vertical()
                        .id_salt("sidebar_nav_scroll")
                        .auto_shrink([false, false])
                        .max_height(nav_max_h)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = item_gap_y;
                            for &(tab, icon, label, text_override, _) in &nav_tabs {
                                if crate::ui::icons::icon_sidebar_tab(
                                    ui,
                                    &theme_palette,
                                    self.current_tab == tab,
                                    icon,
                                    label,
                                    text_override,
                                    compact,
                                )
                                .clicked()
                                {
                                    self.current_tab = tab;
                                }
                            }
                        });

                    if show_footer {
                        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                            let btn_w = ui.available_width();
                            if show_studio_btn {
                                let studio_h = if compact { 25.0 } else { 28.0 };
                                let studio_btn_lbl = if self.is_rustudio_active() {
                                    "Open RuStudio"
                                } else {
                                    "Open Studio"
                                };
                                let studio_btn_tip = if self.is_rustudio_active() {
                                    "Launch RuStudio directly for faster Roblox place editing"
                                } else {
                                    "Launch Roblox Studio with pre-injected FastFlags"
                                };
                                if Self::render_sidebar_action_button(
                                    ui,
                                    &theme_palette,
                                    crate::ui::icons::UiIcon::Code,
                                    crate::ui::i18n::tr_str(ui_lang, studio_btn_lbl),
                                    false,
                                    egui::vec2(btn_w, studio_h),
                                )
                                .on_hover_text(crate::ui::i18n::tr_str(ui_lang, studio_btn_tip))
                                .clicked()
                                {
                                    launch_studio = true;
                                }
                                ui.add_space(4.0);
                            }
                            let play_h = if compact { 26.0 } else { 29.0 };
                            if Self::render_sidebar_action_button(
                                ui,
                                &theme_palette,
                                crate::ui::icons::UiIcon::Play,
                                crate::ui::i18n::tr_str(ui_lang, "Play Roblox"),
                                true,
                                egui::vec2(btn_w, play_h),
                            )
                            .on_hover_text(crate::ui::i18n::tr_str(
                                ui_lang,
                                "Launch Roblox Client with your active FastFlags and mods",
                            ))
                            .clicked()
                            {
                                launch_player = true;
                            }
                            ui.add_space(4.0);
                            ui.separator();
                        });
                    }
                });
            let sr = side_resp.response.rect;
            ctx.layer_painter(side_resp.response.layer_id).vline(
                sr.right() - 0.5,
                sr.y_range(),
                egui::Stroke::new(1.0_f32, theme_palette.card_border),
            );
            if launch_player {
                self.launch_roblox();
            } else if launch_studio {
                self.launch_roblox_studio(None);
            }
        } else if effective_layout == crate::config::WindowLayout::SlimIconDock {
            let dock_frame = egui::Frame::none()
                .fill(chrome_fill)
                .rounding(egui::Rounding::ZERO)
                .outer_margin(egui::Margin {
                    left: inset_px,
                    right: 0.0,
                    top: 0.0,
                    bottom: 0.0,
                })
                .inner_margin(egui::Margin {
                    left: 5.0,
                    right: 5.0,
                    top: if compact { 5.0 } else { 7.0 },
                    bottom: if compact { 6.0 } else { 8.0 },
                });
            let mut launch_player = false;
            let side_resp = egui::SidePanel::left("main_slim_icon_dock")
                .resizable(false)
                .exact_width(54.0)
                .frame(dock_frame)
                .show_separator_line(false)
                .show(ctx, |ui| {
                    let item_gap_y = if compact { 3.0 } else { 5.0 };
                    ui.spacing_mut().item_spacing.y = item_gap_y;
                    let total_avail_h = ui.available_height();
                    let dock_footer_h = if compact { 50.0 } else { 56.0 };
                    let (show_footer, chosen_footer_h) = if total_avail_h >= dock_footer_h + 72.0 {
                        (true, dock_footer_h)
                    } else {
                        (false, 0.0)
                    };
                    let nav_max_h = if show_footer {
                        (total_avail_h - chosen_footer_h - item_gap_y).max(72.0)
                    } else {
                        total_avail_h.max(72.0)
                    };

                    egui::ScrollArea::vertical()
                        .id_salt("sidebar_nav_scroll")
                        .auto_shrink([false, false])
                        .max_height(nav_max_h)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = item_gap_y;
                            ui.vertical_centered(|ui| {
                                for &(tab, icon, label, _, dot_color) in &nav_tabs {
                                    if crate::ui::icons::icon_dock_button(
                                        ui,
                                        &theme_palette,
                                        self.current_tab == tab,
                                        icon,
                                        dot_color,
                                    )
                                    .on_hover_text(label)
                                    .clicked()
                                    {
                                        self.current_tab = tab;
                                    }
                                }
                            });
                        });

                    if show_footer {
                        ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                            let play_btn_size = egui::vec2(36.0, 32.0);
                            let (rect, resp) =
                                ui.allocate_exact_size(play_btn_size, egui::Sense::click());
                            if ui.is_rect_visible(rect) {
                                let base = theme_palette.accent_primary;
                                let alpha = if resp.is_pointer_button_down_on() {
                                    235
                                } else if resp.hovered() {
                                    255
                                } else {
                                    215
                                };
                                let fill = egui::Color32::from_rgba_unmultiplied(
                                    base.r(),
                                    base.g(),
                                    base.b(),
                                    alpha,
                                );
                                let lum = 0.299 * base.r() as f32
                                    + 0.587 * base.g() as f32
                                    + 0.114 * base.b() as f32;
                                let icon_fg = if lum > 135.0 {
                                    egui::Color32::from_rgb(14, 16, 22)
                                } else {
                                    egui::Color32::WHITE
                                };
                                ui.painter().rect(
                                    rect,
                                    egui::Rounding::same(7.0),
                                    fill,
                                    egui::Stroke::new(1.0_f32, base),
                                );
                                let icon_rect = egui::Rect::from_center_size(
                                    rect.center(),
                                    egui::vec2(15.0, 15.0),
                                );
                                crate::ui::icons::paint_ui_icon(
                                    ui.painter(),
                                    icon_rect,
                                    crate::ui::icons::UiIcon::Play,
                                    icon_fg,
                                );
                            }
                            if resp
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(crate::ui::i18n::tr_str(ui_lang, "Play Roblox"))
                                .clicked()
                            {
                                launch_player = true;
                            }
                            ui.add_space(4.0);
                            ui.separator();
                        });
                    }
                });
            let sr = side_resp.response.rect;
            ctx.layer_painter(side_resp.response.layer_id).vline(
                sr.right() - 0.5,
                sr.y_range(),
                egui::Stroke::new(1.0_f32, theme_palette.card_border),
            );
            if launch_player {
                self.launch_roblox();
            }
        }

        // --- Main Central Panel ---
        // Sandwiched between TopBottomPanel::top("main_titlebar") and TopBottomPanel::bottom("main_status_bar").
        // Top margin in sidebar/dock layouts aligns the tab heading cleanly with the first sidebar tab baseline.
        let central_frame = egui::Frame::none()
            .rounding(egui::Rounding::ZERO)
            .inner_margin(egui::Margin {
                left: if compact { 8.0 } else { 12.0 },
                right: if compact { 8.0 } else { 12.0 },
                top: if effective_layout == crate::config::WindowLayout::TopTabs {
                    if compact { 4.0 } else { 6.0 }
                } else if compact {
                    11.0
                } else {
                    15.0
                },
                bottom: if compact { 2.0 } else { 4.0 },
            });

        egui::CentralPanel::default().frame(central_frame).show(ctx, |ui| {
            if effective_layout == crate::config::WindowLayout::TopTabs {
                // Classic Top Tabs bar (Layout 1) + narrow viewport fallback
                ui.horizontal_wrapped(|ui| {
                    use crate::ui::icons::icon_selectable_tab;
                    for &(tab, icon, label, text_override, _) in &nav_tabs {
                        let tab_palette = if let Some(override_col) = text_override {
                            let mut p = theme_palette;
                            p.text_primary = override_col;
                            p.text_muted = override_col;
                            p
                        } else {
                            theme_palette
                        };
                        if icon_selectable_tab(
                            ui,
                            &tab_palette,
                            self.current_tab == tab,
                            icon,
                            label,
                        )
                        .clicked()
                        {
                            self.current_tab = tab;
                        }
                    }
                });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);
            }

            if self.is_closing {
                return;
            }

            // Main scrollable content fills remaining CentralPanel space cleanly
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .drag_to_scroll(false)
                .show(ui, |ui| {
                    let max_w = (ui.available_width() - 8.0).max(160.0);
                    ui.set_max_width(max_w);
                    match self.current_tab {
                        ActiveTab::Dashboard => self.render_dashboard(ui),
                        ActiveTab::FastFlags => self.render_fastflags(ui),
                        ActiveTab::DeveloperConsole => self.render_developer_console(ui),
                        ActiveTab::Mods => self.render_mods(ui),
                        ActiveTab::Themes => self.render_themes(ui),
                        ActiveTab::Integrations => self.render_integrations(ui),
                        ActiveTab::Installation => self.render_installation(ui),
                        ActiveTab::AboutDonate => self.render_about_donate(ui),
                    }
                });
        });

        if self.is_closing {
            return;
        }

        // Kick off automatic update checks after Frame 1 paints so initial render finishes with zero contention
        if self.pending_startup_update_checks
            && !crate::launcher::gpu_driver::is_test_harness_active()
        {
            self.pending_startup_update_checks = false;
            if self.config.auto_alert_roblox_update {
                self.start_update_check();
                self.start_studio_update_check();
            }
            if self.config.auto_check_launcher_updates {
                self.launcher_check_manual = false;
                self.last_auto_launcher_check = Instant::now();
                self.start_launcher_update_check();
            }
        }

        self.render_command_palette_and_shortcuts_modals(ctx);
        if self.show_first_install_modal {
            self.render_first_install_protocol_modal(ctx, &theme_palette);
        } else if self.update_prompt.is_none() && self.post_update_notes_modal.is_some() {
            self.render_post_update_notes_modal(ctx, &theme_palette);
        }

        let modal_blocking = self.qol.command_palette_open
            || self.qol.shortcuts_modal_open
            || self.pending_shortcut_prompt.is_some()
            || self.show_os_warning_modal
            || self.show_vc_runtime_modal
            || self.show_first_install_modal
            || self.post_update_notes_modal.is_some()
            || self.crash_doctor_guard_issues.is_some()
            || self.pending_import_diff.is_some()
            || self.update_prompt.is_some();
        let resize_active = crate::ui::handle_borderless_window_resize(
            ctx,
            self.is_maximized,
            modal_blocking,
            &mut self.qol.window_drag_armed,
        );
        if !resize_active {
            crate::ui::handle_anywhere_window_drag_with_bounds(
                ctx,
                &mut self.qol.window_drag_armed,
                &mut self.is_maximized,
                modal_blocking,
                titlebar_h,
                titlebar_right_reserve_w,
            );
        }

        let fg_painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("oxidestrap_window_resize_grip"),
        ));
        crate::ui::paint_window_resize_grip(
            &fg_painter,
            ctx.screen_rect(),
            theme_palette.text_muted,
            self.is_maximized,
        );

        // Flush debounced text edits once their 350ms quiet window expires (even after tab switch)
        if self
            .qol
            .flags_live_autosave_since
            .map_or(false, |t| t.elapsed() >= Duration::from_millis(350))
        {
            self.qol.flags_live_autosave_since = None;
            self.sync_and_autosave_live_editor();
        }
        if self
            .qol
            .channel_dirty_since
            .map_or(false, |t| t.elapsed() >= Duration::from_millis(350))
        {
            self.qol.channel_dirty_since = None;
            self.save_config_if_autosave();
        }
        if self
            .qol
            .cursor_rename_dirty_since
            .map_or(false, |t| t.elapsed() >= Duration::from_millis(350))
        {
            self.qol.cursor_rename_dirty_since = None;
            self.qol.cursor_config_dirty = true;
        }

        // Trigger autosave if enabled and modifications occurred
        self.check_autosave();
    }
}

impl MainWindow {
    fn render_first_install_protocol_modal(
        &mut self,
        ctx: &egui::Context,
        theme_palette: &crate::ui::themes::ThemePalette,
    ) {
        use crate::installer::ProtocolRegistrationChoice;
        use crate::ui::i18n::{effective_language, tr_str};
        use crate::ui::icons::{icon_button_colored, icon_heading, UiIcon};

        let ui_lang = effective_language(&self.config);
        let mut do_connect = false;
        let mut do_skip = false;

        let modal_max_w = (ctx.screen_rect().width() - 32.0).clamp(260.0, 470.0);
        let modal_min_w = modal_max_w.min(440.0);
        let modal_max_h = (ctx.screen_rect().height() - 96.0).clamp(120.0, 520.0);
        egui::Window::new(tr_str(ui_lang, "Connect OxideStrap to Roblox?"))
            .collapsible(false)
            .resizable(false)
            .frame(crate::ui::style::StyleManager::card_frame(theme_palette))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(modal_min_w);
                ui.set_max_width(modal_max_w);
                egui::ScrollArea::vertical()
                    .id_salt("modal_first_install_scroll")
                    .max_height(modal_max_h)
                    .show(ui, |ui| {
                        ui.set_max_width(modal_max_w);
                        icon_heading(
                            ui,
                            theme_palette,
                            UiIcon::Link,
                            tr_str(ui_lang, "Connect OxideStrap to Roblox?"),
                        );
                        ui.add_space(6.0);
                        ui.label(tr_str(
                            ui_lang,
                            "When you click Play on the Roblox website or open Roblox Studio, OxideStrap can automatically apply your FPS boost, custom mods, and updates. You can also add quick Desktop and Taskbar shortcuts below.",
                        ));
                        ui.add_space(10.0);

                        crate::ui::style::StyleManager::inset_frame(theme_palette).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(
                                egui::RichText::new(tr_str(ui_lang, "Roblox Integration"))
                                    .strong()
                                    .color(theme_palette.accent_primary),
                            );
                            ui.add_space(4.0);
                            ui.checkbox(
                                &mut self.first_install_connect_player,
                                tr_str(ui_lang, "Connect to Roblox Player (Recommended)"),
                            );
                            ui.add_space(4.0);
                            ui.checkbox(
                                &mut self.first_install_connect_studio,
                                tr_str(ui_lang, "Connect to Roblox Studio (Optional)"),
                            );
                        });

                        ui.add_space(8.0);

                        crate::ui::style::StyleManager::inset_frame(theme_palette).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(
                                egui::RichText::new(tr_str(ui_lang, "Shortcuts"))
                                    .strong()
                                    .color(theme_palette.accent_primary),
                            );
                            ui.add_space(4.0);
                            ui.checkbox(
                                &mut self.first_install_desktop_shortcut,
                                tr_str(ui_lang, "Create Desktop Shortcut"),
                            );
                            ui.add_space(4.0);
                            ui.checkbox(
                                &mut self.first_install_taskbar_shortcut,
                                tr_str(ui_lang, "Pin OxideStrap to Taskbar"),
                            );
                        });

                        ui.add_space(12.0);
                        ui.horizontal_wrapped(|ui| {
                            if icon_button_colored(
                                ui,
                                UiIcon::Check,
                                egui::Color32::from_rgb(80, 235, 145),
                                tr_str(ui_lang, "Yes, Connect & Optimize"),
                                theme_palette.text_primary,
                            )
                            .clicked()
                            {
                                do_connect = true;
                            }
                            ui.add_space(6.0);
                            if ui
                                .button(tr_str(ui_lang, "Skip for Now"))
                                .clicked()
                            {
                                do_skip = true;
                            }
                        });
                    });
            });

        if do_connect {
            let choice = ProtocolRegistrationChoice {
                register_player: self.first_install_connect_player,
                register_studio: self.first_install_connect_studio,
            };
            let any_selected = choice.register_player
                || choice.register_studio
                || self.first_install_desktop_shortcut
                || self.first_install_taskbar_shortcut;
            let mut err_msg: Option<String> = None;
            if !crate::launcher::gpu_driver::is_test_harness_active() && any_selected {
                if let Err(e) = Installer::install_with_protocol_choices(
                    self.first_install_desktop_shortcut,
                    self.first_install_taskbar_shortcut,
                    choice,
                ) {
                    err_msg = Some(e);
                }
            }
            self.config.register_player_protocol = choice.register_player;
            self.config.register_studio_protocol = choice.register_studio;
            if crate::launcher::gpu_driver::is_test_harness_active() {
                self.is_registered = choice.register_player;
                self.is_studio_registered = choice.register_studio;
                if self.first_install_desktop_shortcut {
                    self.cached_desktop_shortcut_exists = true;
                }
                if self.first_install_taskbar_shortcut {
                    self.cached_taskbar_shortcut_exists = true;
                }
            } else {
                self.is_registered = Installer::is_installed();
                self.is_studio_registered = Installer::is_studio_registered();
                self.model_assoc_status = Installer::model_file_association_status();
                self.cached_desktop_shortcut_exists = Installer::has_desktop_shortcut();
                self.cached_taskbar_shortcut_exists = Installer::has_taskbar_shortcut();
            }
            let mark_installed = any_selected && err_msg.is_none();
            if mark_installed {
                self.state.is_installed = true;
            }
            self.state.first_install_prompt_completed = true;
            self.user_mutated_state = true;
            self.save_config_checked();
            let _ = AppState::update_atomic(|state| {
                if mark_installed {
                    state.is_installed = true;
                }
                state.first_install_prompt_completed = true;
            });
            self.state_disk_cache = None;
            self.show_first_install_modal = false;
            if let Some(err) = err_msg {
                self.status_msg = Some((err, true, Instant::now()));
            } else {
                self.status_msg = Some((
                    tr_str(ui_lang, "Connected OxideStrap to Roblox!").to_string(),
                    false,
                    Instant::now(),
                ));
            }
        } else if do_skip {
            self.state.first_install_prompt_completed = true;
            self.user_mutated_state = true;
            let _ = AppState::update_atomic(|state| {
                state.first_install_prompt_completed = true;
            });
            self.state_disk_cache = None;
            self.show_first_install_modal = false;
        }
    }

    /// Pure startup trigger decision for post-update plain-English release notes.
    /// Returns `(Some(notes), false)` to pop up What's New now, or `(None, true)` when a fresh
    /// first-time install should quietly stamp `last_seen_oxidestrap_version` without popping up.
    pub(in crate::ui) fn resolve_post_update_notes_on_startup(
        state: &AppState,
        is_registered: bool,
        current_version: &str,
        github_repo: &str,
        is_test_harness: bool,
    ) -> (Option<crate::config::PostUpdateReleaseNotes>, bool) {
        if is_test_harness {
            return (None, false);
        }

        if let Some(ref pending) = state.pending_post_update_notes {
            let cur_t = OxideStrapUpdater::parse_version_tuple(current_version);
            let target_t = OxideStrapUpdater::parse_version_tuple(&pending.to_version);
            let matches_or_older = match (cur_t, target_t) {
                (Some(c), Some(t)) => c >= t,
                _ => pending.to_version.eq_ignore_ascii_case(current_version),
            };
            if matches_or_older {
                let mut notes = pending.clone();
                if notes.items.is_empty() {
                    notes = OxideStrapUpdater::build_post_update_release_notes(
                        notes.from_version.as_deref(),
                        &notes.to_version,
                        &notes.release_url,
                        Some(&notes.raw_body),
                    );
                }
                return (Some(notes), false);
            }
            return (None, false);
        }

        let releases_url = OxideStrapUpdater::releases_url_for_repo(github_repo);
        if let Some(ref prev) = state.last_seen_oxidestrap_version {
            if OxideStrapUpdater::is_newer_version(current_version, prev) {
                let notes = OxideStrapUpdater::build_post_update_release_notes(
                    Some(prev.as_str()),
                    current_version,
                    &releases_url,
                    None,
                );
                return (Some(notes), false);
            }
            return (None, false);
        }

        // Upgrade from a pre-tracking release (e.g. v0.8.0 -> v0.9.0) vs brand-new first install.
        let is_existing_user = is_registered
            || state.first_install_prompt_completed
            || state.is_installed
            || state.cached_version_guid.is_some()
            || !state.server_history.is_empty();
        if is_existing_user {
            let notes = OxideStrapUpdater::build_post_update_release_notes(
                None,
                current_version,
                &releases_url,
                None,
            );
            return (Some(notes), false);
        }

        (None, true)
    }

    fn maybe_check_post_update_notes_after_state_ready(&mut self) {
        if self.post_update_notes_checked {
            return;
        }
        self.post_update_notes_checked = true;
        let current = OxideStrapUpdater::CURRENT_VERSION;
        let (notes_opt, stamp_fresh) = Self::resolve_post_update_notes_on_startup(
            &self.state,
            self.is_registered,
            current,
            &self.config.github_repo,
            crate::launcher::gpu_driver::is_test_harness_active(),
        );
        if let Some(notes) = notes_opt {
            self.post_update_notes_modal = Some(notes);
            self.post_update_notes_show_full = false;
        } else if stamp_fresh {
            self.state.last_seen_oxidestrap_version = Some(current.to_string());
            let ver = current.to_string();
            let _ = AppState::update_atomic(|state| {
                if state.last_seen_oxidestrap_version.is_none() {
                    state.last_seen_oxidestrap_version = Some(ver);
                }
            });
            self.state_disk_cache = None;
        }
    }

    pub(in crate::ui) fn open_current_release_notes_modal(&mut self) {
        let current = OxideStrapUpdater::CURRENT_VERSION;
        let notes = if let Some(ref cached) = self.state.last_release_notes_cache {
            if cached.to_version.eq_ignore_ascii_case(current) && !cached.items.is_empty() {
                cached.clone()
            } else {
                let url = OxideStrapUpdater::releases_url_for_repo(&self.config.github_repo);
                OxideStrapUpdater::build_post_update_release_notes(None, current, &url, None)
            }
        } else {
            let url = OxideStrapUpdater::releases_url_for_repo(&self.config.github_repo);
            OxideStrapUpdater::build_post_update_release_notes(None, current, &url, None)
        };
        self.post_update_notes_modal = Some(notes);
        self.post_update_notes_show_full = false;
    }

    fn dismiss_post_update_notes_modal(&mut self) {
        let current = OxideStrapUpdater::CURRENT_VERSION.to_string();
        let dismissed = self.post_update_notes_modal.take();
        self.post_update_notes_show_full = false;
        self.state.pending_post_update_notes = None;
        self.state.last_seen_oxidestrap_version = Some(current.clone());
        if let Some(ref notes) = dismissed {
            self.state.last_release_notes_cache = Some(notes.clone());
        }
        self.user_mutated_state = true;
        if !crate::launcher::gpu_driver::is_test_harness_active() {
            let _ = AppState::update_atomic(|state| {
                state.pending_post_update_notes = None;
                state.last_seen_oxidestrap_version = Some(current);
                if let Some(notes) = dismissed {
                    state.last_release_notes_cache = Some(notes);
                }
            });
        }
        self.state_disk_cache = None;
    }

    fn render_post_update_notes_modal(
        &mut self,
        ctx: &egui::Context,
        theme_palette: &crate::ui::themes::ThemePalette,
    ) {
        use crate::ui::i18n::{effective_language, tr_str};
        use crate::ui::icons::{icon_heading, UiIcon};

        let Some(notes) = self.post_update_notes_modal.clone() else {
            return;
        };
        let ui_lang = effective_language(&self.config);
        let mut do_dismiss = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut open_github = false;

        let modal_max_w = (ctx.screen_rect().width() - 32.0).clamp(260.0, 480.0);
        let modal_min_w = modal_max_w.min(430.0);
        let modal_max_h = (ctx.screen_rect().height() - 96.0).clamp(120.0, 480.0);

        let mut open_flag = true;
        egui::Window::new(tr_str(ui_lang, "What's New in OxideStrap"))
            .open(&mut open_flag)
            .collapsible(false)
            .resizable(false)
            .frame(crate::ui::style::StyleManager::card_frame(theme_palette))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(modal_min_w);
                ui.set_max_width(modal_max_w);
                egui::ScrollArea::vertical()
                    .id_salt("modal_post_update_notes_scroll")
                    .max_height(modal_max_h)
                    .show(ui, |ui| {
                        ui.set_max_width(modal_max_w);
                        let headline = if let Some(ref prev) = notes.from_version {
                            format!(
                                "{} {} -> {}",
                                tr_str(ui_lang, "OxideStrap Updated:"),
                                prev,
                                notes.to_version
                            )
                        } else {
                            format!(
                                "{} {}",
                                tr_str(ui_lang, "OxideStrap Updated to"),
                                notes.to_version
                            )
                        };
                        icon_heading(ui, theme_palette, UiIcon::Sparkles, &headline);
                        ui.add_space(3.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(tr_str(
                                    ui_lang,
                                    "Quick plain-English summary -- takes 5 seconds to skim.",
                                ))
                                .size(11.5)
                                .color(theme_palette.text_muted),
                            )
                            .wrap(),
                        );
                        ui.add_space(8.0);

                        crate::ui::style::StyleManager::inset_frame(theme_palette).show(ui, |ui| {
                            let inner_w = ui.available_width().max(180.0);
                            let side_by_side = inner_w >= 330.0;
                            for (idx, item) in notes.items.iter().take(5).enumerate() {
                                if idx > 0 {
                                    ui.add_space(7.0);
                                }
                                let (badge_label, badge_color) = match item.tag.as_str() {
                                    "NEW" => (tr_str(ui_lang, "NEW"), theme_palette.accent_primary),
                                    "FASTER" => (
                                        tr_str(ui_lang, "FASTER"),
                                        egui::Color32::from_rgb(70, 215, 255),
                                    ),
                                    "FIXED" => (
                                        tr_str(ui_lang, "FIXED"),
                                        egui::Color32::from_rgb(80, 235, 145),
                                    ),
                                    _ => (tr_str(ui_lang, "CHANGE"), theme_palette.text_muted),
                                };

                                let paint_tag_pill = |ui: &mut egui::Ui| {
                                    egui::Frame::none()
                                        .fill(theme_palette.pill_bg)
                                        .stroke(egui::Stroke::new(1.0_f32, badge_color))
                                        .rounding(4.0)
                                        .inner_margin(egui::Margin::symmetric(5.0, 1.5))
                                        .show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new(badge_label)
                                                    .size(9.8)
                                                    .strong()
                                                    .color(badge_color),
                                            );
                                        });
                                };

                                let paint_item_text = |ui: &mut egui::Ui| {
                                    if !item.title.is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&item.title)
                                                    .size(12.2)
                                                    .strong()
                                                    .color(theme_palette.text_primary),
                                            )
                                            .wrap(),
                                        );
                                    }
                                    if !item.detail.is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&item.detail)
                                                    .size(11.6)
                                                    .color(theme_palette.text_muted),
                                            )
                                            .wrap(),
                                        );
                                    }
                                };

                                if side_by_side {
                                    let badge_col_w = 60.0_f32;
                                    let gap = 8.0_f32;
                                    let text_col_w = (inner_w - badge_col_w - gap).max(140.0);
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = gap;
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(badge_col_w, 0.0),
                                            egui::Layout::top_down(egui::Align::Min),
                                            |ui| {
                                                ui.set_width(badge_col_w);
                                                paint_tag_pill(ui);
                                            },
                                        );
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(text_col_w, 0.0),
                                            egui::Layout::top_down(egui::Align::Min),
                                            |ui| {
                                                ui.set_width(text_col_w);
                                                paint_item_text(ui);
                                            },
                                        );
                                    });
                                } else {
                                    paint_tag_pill(ui);
                                    ui.add_space(2.0);
                                    paint_item_text(ui);
                                }
                            }
                        });

                        if self.post_update_notes_show_full && !notes.raw_body.trim().is_empty() {
                            ui.add_space(8.0);
                            crate::ui::style::StyleManager::inset_frame(theme_palette).show(
                                ui,
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&notes.raw_body)
                                                .size(11.0)
                                                .color(theme_palette.text_muted),
                                        )
                                        .wrap(),
                                    );
                                },
                            );
                        }

                        ui.add_space(10.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(tr_str(ui_lang, "Got it!"))
                                            .strong()
                                            .color(egui::Color32::BLACK),
                                    )
                                    .fill(egui::Color32::from_rgb(75, 238, 155))
                                    .min_size(egui::vec2(104.0, 28.0)),
                                )
                                .clicked()
                            {
                                do_dismiss = true;
                            }

                            if !notes.raw_body.trim().is_empty() {
                                let toggle_lbl = if self.post_update_notes_show_full {
                                    tr_str(ui_lang, "Hide full notes")
                                } else {
                                    tr_str(ui_lang, "Show full notes")
                                };
                                if ui.small_button(toggle_lbl).clicked() {
                                    self.post_update_notes_show_full =
                                        !self.post_update_notes_show_full;
                                }
                            }

                            if Self::is_safe_https_url(&notes.release_url)
                                && ui
                                    .small_button(tr_str(ui_lang, "Open on GitHub"))
                                    .clicked()
                            {
                                open_github = true;
                            }
                        });
                    });
            });

        if open_github {
            let _ = open::that(&notes.release_url);
        }
        if do_dismiss || !open_flag {
            self.dismiss_post_update_notes_modal();
        }
    }

    fn render_custom_titlebar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        theme_palette: &crate::ui::themes::ThemePalette,
    ) -> f32 {
        struct TitlebarTier {
            badge_text: Option<String>,
            badge_pad_x: f32,
            search_label: &'static str,
            save_label: &'static str,
            autosave_label: &'static str,
            item_spacing_x: f32,
            ctrl_gap: f32,
            tray_gap: f32,
            save_gap: f32,
            auto_gap: f32,
            two_row: bool,
        }

        let avail_w = ui.available_width();
        let show_dirty_manual = !self.config.autosave_enabled
            && (self.config != self.last_saved_config
                || self.flags_editor_text != self.flags_editor_last_clean_text);
        let arch_label = match std::env::consts::ARCH {
            "x86_64" => "x86_64",
            "x86" => "x32 (32-bit)",
            "aarch64" => "ARM64",
            "arm" => "ARM32",
            other => other,
        };
        let ver = env!("CARGO_PKG_VERSION");

        let painter = ui.painter();
        let spacing = ui.spacing();
        let base_spacing_x = spacing.item_spacing.x;
        let btn_pad_x = spacing.button_padding.x;
        let interact_min_x = spacing.interact_size.x;
        let icon_w = spacing.icon_width;
        let icon_spacing = spacing.icon_spacing;
        let title_font = crate::ui::style::StyleManager::title_font(14.5);
        let button_font = egui::TextStyle::Button.resolve(ui.style());
        let body_font = egui::TextStyle::Body.resolve(ui.style());
        let badge_font = egui::FontId::proportional(10.5);

        let ui_lang = crate::ui::i18n::effective_language(&self.config);
        let tray_label = crate::ui::i18n::tr_str(ui_lang, "Tray");
        let revert_label = crate::ui::i18n::tr_str(ui_lang, "Revert");
        let title_w = painter
            .layout_no_wrap("OXIDESTRAP".to_string(), title_font, egui::Color32::WHITE)
            .size()
            .x;
        let tray_w = painter
            .layout_no_wrap(tray_label.to_string(), button_font.clone(), egui::Color32::WHITE)
            .size()
            .x
            + 2.0 * btn_pad_x;
        let revert_w = if show_dirty_manual {
            painter
                .layout_no_wrap(revert_label.to_string(), button_font.clone(), egui::Color32::WHITE)
                .size()
                .x
                + 2.0 * btn_pad_x
        } else {
            0.0
        };

        let fits_single_row = |tier: &TitlebarTier| -> bool {
            let badge_w = tier.badge_text.as_ref().map_or(0.0, |txt| {
                let tw = painter
                    .layout_no_wrap(txt.clone(), badge_font.clone(), egui::Color32::WHITE)
                    .size()
                    .x;
                tw + 2.0 * tier.badge_pad_x + 2.0 + tier.item_spacing_x
            });
            // Left: add_space(2) + icon(19) + add_space(3) + item_spacing + title_w + badge_w
            let left_w = 2.0 + 19.0 + 3.0 + tier.item_spacing_x + title_w + badge_w;

            let save_w = (painter
                .layout_no_wrap(
                    tier.save_label.to_string(),
                    button_font.clone(),
                    egui::Color32::WHITE,
                )
                .size()
                .x
                + 2.0 * btn_pad_x)
                .max(interact_min_x);
            let auto_w = icon_w
                + icon_spacing
                + painter
                    .layout_no_wrap(
                        tier.autosave_label.to_string(),
                        body_font.clone(),
                        egui::Color32::WHITE,
                    )
                    .size()
                    .x;
            let search_w = painter
                .layout_no_wrap(
                    tier.search_label.to_string(),
                    button_font.clone(),
                    egui::Color32::WHITE,
                )
                .size()
                .x
                + 2.0 * btn_pad_x;

            let right_gap_count = if show_dirty_manual { 8.0 } else { 7.0 };
            let right_w = 3.0 * 26.0
                + tray_w
                + save_w
                + revert_w
                + auto_w
                + search_w
                + tier.ctrl_gap
                + tier.tray_gap
                + tier.save_gap
                + tier.auto_gap
                + right_gap_count * tier.item_spacing_x;

            left_w + right_w + 8.0 <= avail_w
        };

        let candidates = [
            TitlebarTier {
                badge_text: Some(format!("v{} | {}", ver, arch_label)),
                badge_pad_x: 6.0,
                search_label: crate::ui::i18n::tr_str(ui_lang, "Ctrl+K Search"),
                save_label: if show_dirty_manual {
                    crate::ui::i18n::tr_str(ui_lang, "Save Settings *")
                } else {
                    crate::ui::i18n::tr_str(ui_lang, "Save Settings")
                },
                autosave_label: crate::ui::i18n::tr_str(ui_lang, "Auto-Save"),
                item_spacing_x: base_spacing_x,
                ctrl_gap: 4.0,
                tray_gap: 10.0,
                save_gap: 6.0,
                auto_gap: 6.0,
                two_row: false,
            },
            TitlebarTier {
                badge_text: Some(format!("v{} | {}", ver, arch_label)),
                badge_pad_x: 4.0,
                search_label: "Ctrl+K",
                save_label: if show_dirty_manual {
                    crate::ui::i18n::tr_str(ui_lang, "Save Settings *")
                } else {
                    crate::ui::i18n::tr_str(ui_lang, "Save Settings")
                },
                autosave_label: crate::ui::i18n::tr_str(ui_lang, "Auto-Save"),
                item_spacing_x: base_spacing_x.min(6.0),
                ctrl_gap: 2.0,
                tray_gap: 4.0,
                save_gap: 3.0,
                auto_gap: 3.0,
                two_row: false,
            },
            TitlebarTier {
                badge_text: Some(format!("v{}", ver)),
                badge_pad_x: 4.0,
                search_label: "Ctrl+K",
                save_label: if show_dirty_manual {
                    crate::ui::i18n::tr_str(ui_lang, "Save *")
                } else {
                    crate::ui::i18n::tr_str(ui_lang, "Save")
                },
                autosave_label: crate::ui::i18n::tr_str(ui_lang, "Auto-Save"),
                item_spacing_x: base_spacing_x.min(5.0),
                ctrl_gap: 2.0,
                tray_gap: 3.0,
                save_gap: 2.0,
                auto_gap: 2.0,
                two_row: false,
            },
            TitlebarTier {
                badge_text: None,
                badge_pad_x: 0.0,
                search_label: "Ctrl+K",
                save_label: if show_dirty_manual {
                    crate::ui::i18n::tr_str(ui_lang, "Save *")
                } else {
                    crate::ui::i18n::tr_str(ui_lang, "Save")
                },
                autosave_label: crate::ui::i18n::tr_str(ui_lang, "Auto"),
                item_spacing_x: base_spacing_x.min(4.0),
                ctrl_gap: 1.0,
                tray_gap: 2.0,
                save_gap: 1.0,
                auto_gap: 1.0,
                two_row: false,
            },
        ];

        let mut selected = None;
        let font_epoch = crate::ui::style::StyleManager::current_font_epoch();
        let tb_cache_key = (
            avail_w.to_bits(),
            self.active_ui_scale.to_bits() ^ ((ui_lang.as_index() as u32) << 24),
            font_epoch,
            show_dirty_manual,
            self.active_compact_density,
        );
        if let Some((cw, cs, ce, cd, cc, cached_idx)) = self.cached_titlebar_tier {
            if (cw, cs, ce, cd, cc) == tb_cache_key {
                if cached_idx < candidates.len() {
                    selected = Some(candidates.into_iter().nth(cached_idx).unwrap());
                } else {
                    selected = None;
                }
            } else {
                let mut picked_idx = candidates.len();
                for (idx, cand) in candidates.into_iter().enumerate() {
                    if idx == 0 && avail_w < 690.0 {
                        continue;
                    }
                    if fits_single_row(&cand) {
                        selected = Some(cand);
                        picked_idx = idx;
                        break;
                    }
                }
                self.cached_titlebar_tier = Some((
                    tb_cache_key.0,
                    tb_cache_key.1,
                    tb_cache_key.2,
                    tb_cache_key.3,
                    tb_cache_key.4,
                    picked_idx,
                ));
            }
        } else {
            let mut picked_idx = candidates.len();
            for (idx, cand) in candidates.into_iter().enumerate() {
                if idx == 0 && avail_w < 690.0 {
                    continue;
                }
                if fits_single_row(&cand) {
                    selected = Some(cand);
                    picked_idx = idx;
                    break;
                }
            }
            self.cached_titlebar_tier = Some((
                tb_cache_key.0,
                tb_cache_key.1,
                tb_cache_key.2,
                tb_cache_key.3,
                tb_cache_key.4,
                picked_idx,
            ));
        }

        let tier = selected.unwrap_or_else(|| {
            // Extreme narrow width fallback: split controls onto a second row so left brand
            // and right controls can never collide.
            let short_badge = format!("v{}", ver);
            let badge_w = painter
                .layout_no_wrap(short_badge.clone(), badge_font.clone(), egui::Color32::WHITE)
                .size()
                .x
                + 8.0
                + 2.0
                + 4.0;
            let row1_left = 2.0 + 19.0 + 3.0 + 8.0 + title_w + badge_w;
            let row1_right = 3.0 * 26.0 + tray_w + 2.0 + 4.0 * 4.0;
            TitlebarTier {
                badge_text: if row1_left + row1_right + 14.0 <= avail_w {
                    Some(short_badge)
                } else {
                    None
                },
                badge_pad_x: 4.0,
                search_label: "Ctrl+K",
                save_label: if show_dirty_manual {
                    crate::ui::i18n::tr_str(ui_lang, "Save Settings *")
                } else {
                    crate::ui::i18n::tr_str(ui_lang, "Save Settings")
                },
                autosave_label: crate::ui::i18n::tr_str(ui_lang, "Auto-Save"),
                item_spacing_x: base_spacing_x.min(5.0),
                ctrl_gap: 2.0,
                tray_gap: 4.0,
                save_gap: 3.0,
                auto_gap: 3.0,
                two_row: true,
            }
        });

        let icon_tex_id = self
            .icon_tex
            .get_or_insert_with(|| {
                ctx.load_texture(
                    "main_app_icon",
                    crate::assets::icon_data::get_color_image(),
                    egui::TextureOptions::LINEAR,
                )
            })
            .id();

        let render_action_controls = |this: &mut Self, ui: &mut egui::Ui, min_x_out: &mut f32| {
            let save_label = if show_dirty_manual {
                egui::RichText::new(tier.save_label).color(egui::Color32::from_rgb(255, 195, 75))
            } else {
                egui::RichText::new(tier.save_label)
            };
            let save_resp = ui
                .button(save_label)
                .on_hover_text("Save Settings & Sync FastFlags Now (Ctrl+S)");
            *min_x_out = (*min_x_out).min(save_resp.rect.min.x);
            if save_resp.clicked() {
                this.save_settings();
            }
            if show_dirty_manual {
                let rev_resp = ui
                    .small_button(revert_label)
                    .on_hover_text(crate::ui::i18n::tr_str(
                        ui_lang,
                        "Discard unsaved UI and FastFlag changes back to last saved state",
                    ));
                *min_x_out = (*min_x_out).min(rev_resp.rect.min.x);
                if rev_resp.clicked() {
                    this.revert_unsaved_changes(ctx);
                }
            }

            ui.add_space(tier.save_gap);
            let auto_resp = ui
                .checkbox(&mut this.config.autosave_enabled, tier.autosave_label)
                .on_hover_text("Automatically save settings when modifying options, sliders, or buttons");
            *min_x_out = (*min_x_out).min(auto_resp.rect.min.x);

            ui.add_space(tier.auto_gap);
            let search_resp = ui
                .small_button(tier.search_label)
                .on_hover_text("Open Quick Command & Settings Palette (Ctrl+K) | Shortcuts: F1");
            *min_x_out = (*min_x_out).min(search_resp.rect.min.x);
            if search_resp.clicked() {
                this.qol.command_palette_open = true;
                this.qol.command_palette_query.clear();
                this.qol.command_palette_sel = 0;
                this.qol.command_palette_just_opened = true;
            }
        };

        let titlebar_right_x = ui.max_rect().right();
        let mut right_min_x = titlebar_right_x;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = tier.item_spacing_x;
            ui.add_space(2.0);
            ui.image((icon_tex_id, egui::vec2(19.0, 19.0)));
            ui.add_space(3.0);
            ui.label(
                egui::RichText::new("OXIDESTRAP")
                    .font(crate::ui::style::StyleManager::title_font(14.5))
                    .color(theme_palette.title_color),
            );

            if let Some(ref badge_text) = tier.badge_text {
                let badge_frame = egui::Frame::none()
                    .fill(theme_palette.pill_bg)
                    .stroke(egui::Stroke::new(1.0_f32, theme_palette.pill_border))
                    .rounding(4.0)
                    .inner_margin(egui::Margin::symmetric(tier.badge_pad_x, 2.0));
                badge_frame.show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(badge_text)
                            .size(10.5)
                            .color(theme_palette.pill_text)
                            .strong(),
                    );
                });
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = tier.item_spacing_x;
                let close_resp = Self::render_control_button(ui, WindowControl::Close, self.is_maximized)
                    .on_hover_text(crate::ui::i18n::tr_str(ui_lang, "Close Window"));
                right_min_x = right_min_x.min(close_resp.rect.min.x);
                if close_resp.clicked() {
                    if self.config.close_to_tray && !self.qol.force_quit_requested {
                        let _ = crate::tray::TrayCompanion::spawn_background_tray();
                    }
                    self.begin_fast_close(ctx);
                    return;
                }

                let max_tip = if self.is_maximized {
                    crate::ui::i18n::tr_str(ui_lang, "Restore Window")
                } else {
                    crate::ui::i18n::tr_str(ui_lang, "Maximize Window")
                };
                let max_resp = Self::render_control_button(ui, WindowControl::Maximize, self.is_maximized)
                    .on_hover_text(max_tip);
                right_min_x = right_min_x.min(max_resp.rect.min.x);
                if max_resp.clicked() {
                    self.is_maximized = !self.is_maximized;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(self.is_maximized));
                }

                let min_resp = Self::render_control_button(ui, WindowControl::Minimize, self.is_maximized)
                    .on_hover_text(crate::ui::i18n::tr_str(ui_lang, "Minimize Window"));
                right_min_x = right_min_x.min(min_resp.rect.min.x);
                if min_resp.clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }

                ui.add_space(tier.ctrl_gap);
                let tray_resp = ui
                    .small_button(tray_label)
                    .on_hover_text(crate::ui::i18n::tr_str(
                        ui_lang,
                        "Start System Tray Companion & minimize OxideStrap",
                    ));
                right_min_x = right_min_x.min(tray_resp.rect.min.x);
                if tray_resp.clicked() {
                    let _ = crate::tray::TrayCompanion::spawn_background_tray();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    self.status_msg = Some((
                        "System Tray Companion started in notification area.".to_string(),
                        false,
                        Instant::now(),
                    ));
                }

                if !tier.two_row {
                    ui.add_space(tier.tray_gap);
                    render_action_controls(self, ui, &mut right_min_x);
                }
            });
        });

        if tier.two_row && !self.is_closing {
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = tier.item_spacing_x;
                let mut row2_min_x = titlebar_right_x;
                render_action_controls(self, ui, &mut row2_min_x);
            });
        }

        (titlebar_right_x - right_min_x + 8.0).clamp(112.0, avail_w.max(112.0))
    }

    #[allow(dead_code)]
    pub(in crate::ui) fn session_join_uri(
        session: &crate::launcher::server_tracker::RobloxSession,
    ) -> Option<String> {
        session
            .place_id
            .filter(|&p| p > 0)
            .map(|p| crate::tray::TrayCompanion::format_join_uri(p, session.job_id.as_deref()))
    }

    #[allow(dead_code)]
    pub(in crate::ui) fn perform_session_focus(&mut self, pid: u32) {
        if crate::launcher::process::focus_window_by_pid(pid) {
            self.status_msg = Some((
                format!("Focused Roblox session window (PID {}).", pid),
                false,
                Instant::now(),
            ));
        } else {
            self.status_msg = Some((
                format!("No visible Roblox client window found for PID {}.", pid),
                true,
                Instant::now(),
            ));
        }
    }

    #[allow(dead_code)]
    pub(in crate::ui) fn perform_session_close(&mut self, pid: u32) {
        let had_restore = AppState::load_raw().auto_profile_restore.is_some();
        let killed = crate::launcher::process::close_session_by_pid(pid);
        self.cached_active_sessions.retain(|s| s.pid != pid);
        self.cached_roblox_running = crate::launcher::process::is_roblox_running();
        self.last_state_refresh = None;
        self.state_disk_cache = None;
        self.state
            .refresh_in_place_with_running(&mut self.state_disk_cache, self.cached_roblox_running);
        if had_restore && self.state.auto_profile_restore.is_none() {
            self.config = AppConfig::load();
            self.refresh_after_config_replace();
        }
        if killed {
            self.status_msg = Some((
                format!("Closed Roblox session (PID {}).", pid),
                false,
                Instant::now(),
            ));
        } else {
            self.status_msg = Some((
                format!("Session (PID {}) was already closed or protected.", pid),
                false,
                Instant::now(),
            ));
        }
    }

    fn render_sidebar_action_button(
        ui: &mut egui::Ui,
        palette: &crate::ui::themes::ThemePalette,
        icon: crate::ui::icons::UiIcon,
        label: &str,
        accent: bool,
        size: egui::Vec2,
    ) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        if ui.is_rect_visible(rect) {
            let (fill, stroke, icon_color, text_color) = if accent {
                let base = palette.accent_primary;
                let alpha = if response.is_pointer_button_down_on() {
                    235
                } else if response.hovered() {
                    255
                } else {
                    220
                };
                let lum = 0.299 * base.r() as f32
                    + 0.587 * base.g() as f32
                    + 0.114 * base.b() as f32;
                let fg = if lum > 135.0 {
                    egui::Color32::from_rgb(14, 16, 22)
                } else {
                    egui::Color32::WHITE
                };
                (
                    egui::Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), alpha),
                    egui::Stroke::new(1.0_f32, base),
                    fg,
                    fg,
                )
            } else {
                let (bg, border) = if response.is_pointer_button_down_on() {
                    (palette.button_active_fill, palette.button_active_stroke)
                } else if response.hovered() {
                    (palette.button_hover_fill, palette.button_hover_stroke)
                } else {
                    (palette.button_fill, palette.button_stroke)
                };
                (
                    bg,
                    egui::Stroke::new(1.0_f32, border),
                    palette.accent_secondary,
                    palette.text_primary,
                )
            };

            let painter = ui.painter();
            painter.rect(rect, egui::Rounding::same(6.0), fill, stroke);

            let icon_size = 13.0_f32;
            let gap = 6.0_f32;
            let max_content_w = (rect.width() - 14.0).max(20.0);
            let max_text_w = (max_content_w - icon_size - gap).max(10.0);
            let base_font_size = 12.0_f32;
            let mut galley = painter.layout_no_wrap(
                label.to_string(),
                egui::FontId::proportional(base_font_size),
                text_color,
            );
            if icon_size + gap + galley.size().x > max_content_w && galley.size().x > 1.0 {
                let fitted =
                    (base_font_size * (max_text_w / galley.size().x)).clamp(9.5, base_font_size);
                galley = painter.layout_no_wrap(
                    label.to_string(),
                    egui::FontId::proportional(fitted),
                    text_color,
                );
            }
            let content_w = icon_size + gap + galley.size().x;
            let start_x = (rect.center().x - content_w * 0.5).max(rect.left() + 7.0);
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(start_x + icon_size * 0.5, rect.center().y),
                egui::vec2(icon_size, icon_size),
            );
            let clipped_painter = painter.with_clip_rect(rect.intersect(ui.clip_rect()));
            crate::ui::icons::paint_ui_icon(&clipped_painter, icon_rect, icon, icon_color);
            let text_pos = egui::pos2(
                icon_rect.right() + gap,
                rect.center().y - galley.size().y * 0.5,
            );
            clipped_painter.galley(text_pos, galley, text_color);
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    fn render_dashboard_action_button(
        ui: &mut egui::Ui,
        palette: &crate::ui::themes::ThemePalette,
        icon: crate::ui::icons::UiIcon,
        icon_color: egui::Color32,
        label: &str,
        text_color: egui::Color32,
        min_size: egui::Vec2,
    ) -> egui::Response {
        let avail_cap = ui.available_width().max(100.0);
        let icon_size = 14.5_f32;
        let gap = 7.0_f32;
        let pad_x = 12.0_f32;
        let max_text_w = (avail_cap - pad_x * 2.0 - icon_size - gap).max(40.0);
        let mut galley = ui.painter().layout_no_wrap(
            label.to_string(),
            egui::FontId::proportional(13.5),
            text_color,
        );
        if galley.size().x > max_text_w {
            galley = ui.painter().layout(
                label.to_string(),
                egui::FontId::proportional(12.5),
                text_color,
                max_text_w,
            );
        }
        let desired_w = (pad_x * 2.0 + icon_size + gap + galley.size().x)
            .max(min_size.x.min(avail_cap))
            .min(avail_cap);
        let desired_h = (galley.size().y + 14.0).max(min_size.y);
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(desired_w, desired_h), egui::Sense::click());
        if ui.is_rect_visible(rect) {
            let (fill, stroke) = if response.is_pointer_button_down_on() {
                (palette.button_active_fill, palette.button_active_stroke)
            } else if response.hovered() {
                (palette.button_hover_fill, palette.button_hover_stroke)
            } else {
                (palette.button_fill, palette.button_stroke)
            };
            let painter = ui.painter();
            painter.rect(
                rect,
                egui::Rounding::same(6.0),
                fill,
                egui::Stroke::new(1.0_f32, stroke),
            );
            let content_w = icon_size + gap + galley.size().x;
            let start_x = (rect.center().x - content_w * 0.5).max(rect.left() + pad_x);
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(start_x + icon_size * 0.5, rect.center().y),
                egui::vec2(icon_size, icon_size),
            );
            let clipped_painter = painter.with_clip_rect(rect.intersect(ui.clip_rect()));
            crate::ui::icons::paint_ui_icon(&clipped_painter, icon_rect, icon, icon_color);
            let text_pos = egui::pos2(
                icon_rect.right() + gap,
                rect.center().y - galley.size().y * 0.5,
            );
            clipped_painter.galley(text_pos, galley, text_color);
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    fn render_dashboard_summary_row_value(
        &mut self,
        ui: &mut egui::Ui,
        row_idx: usize,
        ui_lang: crate::ui::i18n::AppLanguage,
        theme_palette: &crate::ui::themes::ThemePalette,
        studio_info_opt: &Option<crate::launcher::updater::RobloxStudioInfo>,
    ) {
        use crate::ui::i18n::{tr_owned, tr_str};

        match row_idx {
            0 => {
                if self.is_registered {
                    ui.colored_label(
                        egui::Color32::GREEN,
                        tr_str(ui_lang, "OxideStrap Active"),
                    );
                } else {
                    ui.colored_label(
                        egui::Color32::YELLOW,
                        tr_str(ui_lang, "Not Registered"),
                    );
                    if ui
                        .small_button(tr_str(ui_lang, "Open Protocols & Shortcuts ->"))
                        .clicked()
                    {
                        self.current_tab = ActiveTab::Installation;
                        self.qol.setup_sub_tab =
                            crate::ui::tabs::SetupSubTab::ProtocolsShortcuts;
                    }
                }
            }
            1 => {
                if let Some(ref ver) = self.installed_version {
                    ui.label(egui::RichText::new(ver).monospace());
                    if ui
                        .small_button(tr_str(ui_lang, "Copy"))
                        .on_hover_text(tr_str(
                            ui_lang,
                            "Copy Roblox Player build version GUID",
                        ))
                        .clicked()
                    {
                        let copied = ver.clone();
                        ui.output_mut(|o| o.copied_text = copied.clone());
                        self.status_msg = Some((
                            format!("Copied Player build ID: {}", copied),
                            false,
                            Instant::now(),
                        ));
                    }
                } else {
                    ui.colored_label(
                        egui::Color32::GRAY,
                        tr_str(ui_lang, "No local version detected"),
                    );
                }
                if let Some(Ok(ref latest_hash)) = self.roblox_update_checked {
                    if self.installed_version.as_deref() != Some(latest_hash.as_str()) {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 200, 80),
                            tr_owned(
                                ui_lang,
                                &format!("Update available ({})", latest_hash),
                            ),
                        );
                        if ui
                            .small_button(tr_str(ui_lang, "Manage Updates ->"))
                            .clicked()
                        {
                            self.current_tab = ActiveTab::Installation;
                            self.qol.setup_sub_tab =
                                crate::ui::tabs::SetupSubTab::UpdatesInstall;
                        }
                    }
                }
                if let Some(ref pinned) = self.config.pinned_player_version {
                    if !pinned.trim().is_empty() {
                        ui.colored_label(
                            theme_palette.accent_primary,
                            tr_owned(ui_lang, &format!("[Pinned: {}]", pinned.trim())),
                        );
                    }
                }
            }
            2 => {
                if self.config.use_rustudio_for_studio {
                    if self.cached_rustudio_exe.is_some() {
                        ui.colored_label(
                            egui::Color32::from_rgb(80, 235, 165),
                            tr_str(ui_lang, "RuStudio Active (Fast Native Editor)"),
                        );
                    } else {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 200, 80),
                            tr_str(ui_lang, "RuStudio Not Found (Official Fallback)"),
                        );
                    }
                    if ui
                        .small_button(tr_str(ui_lang, "Configure ->"))
                        .clicked()
                    {
                        self.current_tab = ActiveTab::Installation;
                        self.qol.setup_sub_tab =
                            crate::ui::tabs::SetupSubTab::UpdatesInstall;
                    }
                    ui.weak("|");
                }
                if let Some(ref studio_info) = studio_info_opt {
                    let studio_state = if self.cached_studio_running {
                        format!(
                            "{} | {} ({})",
                            tr_str(ui_lang, "Running"),
                            tr_str(ui_lang, "Installed"),
                            studio_info.version_name
                        )
                    } else {
                        format!(
                            "{} ({})",
                            tr_str(ui_lang, "Installed"),
                            studio_info.version_name
                        )
                    };
                    ui.colored_label(egui::Color32::from_rgb(80, 220, 120), studio_state);
                    if ui
                        .small_button(tr_str(ui_lang, "Copy"))
                        .on_hover_text(tr_str(
                            ui_lang,
                            "Copy Roblox Studio build version GUID",
                        ))
                        .clicked()
                    {
                        let copied = studio_info.version_name.clone();
                        ui.output_mut(|o| o.copied_text = copied.clone());
                        self.status_msg = Some((
                            format!("Copied Studio build ID: {}", copied),
                            false,
                            Instant::now(),
                        ));
                    }
                } else {
                    ui.colored_label(
                        theme_palette.text_muted,
                        tr_str(ui_lang, "Not installed locally"),
                    );
                }
                if !self.config.use_rustudio_for_studio && self.cached_rustudio_exe.is_some() {
                    if ui
                        .small_button(tr_str(ui_lang, "Use RuStudio"))
                        .on_hover_text(tr_str(
                            ui_lang,
                            "RuStudio was detected on this PC. Click to route Studio launches and website Edit links to RuStudio for faster startup.",
                        ))
                        .clicked()
                    {
                        self.config.use_rustudio_for_studio = true;
                        self.save_config_if_autosave();
                        self.status_msg = Some((
                            "RuStudio enabled for Roblox Studio & website Edit links!".to_string(),
                            false,
                            Instant::now(),
                        ));
                    }
                }
                if let Some(Ok(ref latest_studio)) = self.studio_update_checked {
                    let local_ver =
                        studio_info_opt.as_ref().map(|s| s.version_name.as_str());
                    if local_ver != Some(latest_studio.as_str()) {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 200, 80),
                            tr_owned(
                                ui_lang,
                                &format!("Studio update available ({})", latest_studio),
                            ),
                        );
                        if ui
                            .small_button(tr_str(ui_lang, "Update Studio ->"))
                            .clicked()
                        {
                            self.current_tab = ActiveTab::Installation;
                            self.qol.setup_sub_tab =
                                crate::ui::tabs::SetupSubTab::UpdatesInstall;
                        }
                    }
                }
            }
            3 => {
                let fps_lbl = if self.config.target_fps >= crate::config::UNLIMITED_FPS {
                    format!(
                        "{} ({} FPS)",
                        tr_str(ui_lang, "Uncapped"),
                        self.config.target_fps
                    )
                } else {
                    format!("{} FPS", self.config.target_fps)
                };
                ui.label(fps_lbl);
                ui.weak("|");
                ui.colored_label(
                    theme_palette.accent_secondary,
                    tr_owned(
                        ui_lang,
                        &format!(
                            "Profile: {}",
                            self.config
                                .active_profile_name
                                .as_deref()
                                .unwrap_or("Default")
                        ),
                    ),
                );
                if ui
                    .small_button(tr_str(ui_lang, "Switch Profile ->"))
                    .clicked()
                {
                    self.current_tab = ActiveTab::Integrations;
                    self.qol.social_sub_tab =
                        crate::ui::tabs::SocialProfilesSubTab::ProfilesBackups;
                }
            }
            _ => {
                let arch_detail = match std::env::consts::ARCH {
                    "x86_64" => "x86_64 (64-bit)",
                    "x86" => "x86 (32-bit)",
                    "aarch64" => "ARM64",
                    other => other,
                };
                ui.colored_label(theme_palette.accent_primary, arch_detail);
                ui.weak("|");
                if self.os_info.is_roblox_supported() {
                    ui.colored_label(egui::Color32::GREEN, self.os_info.badge_text());
                } else {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 180, 50),
                        self.os_info.badge_text(),
                    );
                }
            }
        }
    }

    fn render_dashboard(&mut self, ui: &mut egui::Ui) {
        use crate::ui::i18n::{effective_language, tr, tr_str, UiKey};
        use crate::ui::icons::{icon_heading, UiIcon};

        let ui_lang = effective_language(&self.config);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);

        icon_heading(
            ui,
            &theme_palette,
            UiIcon::Dashboard,
            tr_str(ui_lang, "System & Launch Overview"),
        );
        ui.add_space(6.0);

        self.render_dashboard_unread_crash_banner(ui);

        self.render_smart_fps_compact_bar(ui);
        ui.add_space(10.0);

        // Primary Launch & Process Controls right at the top of Dashboard (symmetrical icons + responsive width)
        let avail_w = ui.available_width();
        let btn_min_w = if avail_w >= 460.0 {
            ((avail_w - 8.0) * 0.5).clamp(178.0, 218.0)
        } else {
            avail_w.clamp(165.0, 218.0)
        };
        let action_min_size = egui::vec2(btn_min_w, 35.0);
        ui.horizontal_wrapped(|ui| {
            let play_green = egui::Color32::from_rgb(80, 235, 145);
            if Self::render_dashboard_action_button(
                ui,
                &theme_palette,
                UiIcon::Play,
                play_green,
                tr(ui_lang, UiKey::LaunchRobloxClient),
                theme_palette.text_primary,
                action_min_size,
            )
            .clicked()
            {
                self.launch_roblox();
            }

            let safe_gold = egui::Color32::from_rgb(255, 210, 100);
            if Self::render_dashboard_action_button(
                ui,
                &theme_palette,
                UiIcon::Shield,
                safe_gold,
                tr(ui_lang, UiKey::LaunchSafeMode),
                safe_gold,
                action_min_size,
            )
            .on_hover_text(tr_str(
                ui_lang,
                "Launch Roblox with zero custom FastFlags and no asset mods without overwriting your saved settings or mods",
            ))
            .clicked()
            {
                self.launch_roblox_safe_mode();
            }

            let studio_action_lbl = if self.is_rustudio_active() {
                tr_str(ui_lang, "Launch RuStudio")
            } else {
                tr(ui_lang, UiKey::LaunchRobloxStudio)
            };
            let studio_action_tip = if self.is_rustudio_active() {
                tr_str(
                    ui_lang,
                    "Launch RuStudio directly for faster native Roblox place editing",
                )
            } else {
                tr_str(
                    ui_lang,
                    "Launch Roblox Studio with pre-injected FastFlags",
                )
            };
            if Self::render_dashboard_action_button(
                ui,
                &theme_palette,
                UiIcon::Code,
                theme_palette.accent_secondary,
                studio_action_lbl,
                theme_palette.text_primary,
                action_min_size,
            )
            .on_hover_text(studio_action_tip)
            .clicked()
            {
                self.launch_roblox_studio(None);
            }

            if Self::render_dashboard_action_button(
                ui,
                &theme_palette,
                UiIcon::ExternalLink,
                theme_palette.accent_primary,
                tr_str(ui_lang, "Open Place / Model in Studio..."),
                theme_palette.text_primary,
                action_min_size,
            )
            .on_hover_text(tr_str(
                ui_lang,
                "Select or drag & drop a Roblox Place (.rbxl / .rbxlx) or Model (.rbxm / .rbxmx) file to open directly in Roblox Studio",
            ))
            .clicked()
            {
                if let Some(place_file) = pick_place_file() {
                    self.launch_roblox_studio(Some(&place_file));
                }
            }

            let (kill_label, kill_icon_col, kill_text_col) = if self.cached_roblox_running {
                let red = egui::Color32::from_rgb(255, 95, 95);
                (tr_str(ui_lang, "Force Close Roblox"), red, red)
            } else {
                (
                    tr_str(ui_lang, "Kill Orphan Roblox Processes"),
                    theme_palette.text_muted,
                    theme_palette.text_primary,
                )
            };
            if Self::render_dashboard_action_button(
                ui,
                &theme_palette,
                UiIcon::Close,
                kill_icon_col,
                kill_label,
                kill_text_col,
                action_min_size,
            )
            .on_hover_text(tr_str(
                ui_lang,
                "Safely terminate all lingering, stuck, or orphan RobloxPlayerBeta and RobloxCrashHandler processes",
            ))
            .clicked()
            {
                let killed = crate::launcher::process::kill_roblox_processes();
                if killed > 0 {
                    self.status_msg = Some((
                        format!("Terminated {} lingering Roblox process(es).", killed),
                        false,
                        Instant::now(),
                    ));
                } else {
                    self.status_msg = Some((
                        tr_str(ui_lang, "No active or orphan Roblox processes found.").to_string(),
                        false,
                        Instant::now(),
                    ));
                }
                self.cached_roblox_running = false;
                self.cached_active_sessions.clear();
                self.dashboard_hud_cards.clear();
            }
        });

        // Drag & drop any .rbxm / .rbxmx / .rbxl / .rbxlx onto the Dashboard to open directly in Studio
        let dropped_studio_file = ui.ctx().input(|i| {
            i.raw.dropped_files.iter().find_map(|f| {
                f.path.as_ref().and_then(|p| {
                    if crate::launcher::rbxm_wrapper::is_supported_studio_file_path(p) {
                        Some(p.clone())
                    } else {
                        None
                    }
                })
            })
        });
        if let Some(studio_file) = dropped_studio_file {
            self.launch_roblox_studio(Some(&studio_file));
        }

        ui.add_space(10.0);

        // Compact System & Build Health Summary (all deployment, update, rollback & shortcut controls live in Setup & Maintenance)
        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            let studio_info_opt = self.cached_local_studio_info();
            if let Some(ref info) = studio_info_opt {
                self.installed_studio_version = Some(info.version_name.clone());
            }

            let summary_rows: [(usize, &str); 5] = [
                (0, "Default Protocol Handler:"),
                (1, "Installed Roblox Build:"),
                (2, "Roblox Studio Status:"),
                (3, "Target FPS / Profile:"),
                (4, "System:"),
            ];
            let card_avail = ui.available_width().max(120.0);
            if card_avail < 560.0 {
                for &(row_idx, label_key) in &summary_rows {
                    if row_idx > 0 {
                        ui.add_space(6.0);
                    }
                    ui.add(
                        egui::Label::new(egui::RichText::new(tr_str(ui_lang, label_key)).strong())
                            .wrap(),
                    );
                    ui.horizontal_wrapped(|ui| {
                        self.render_dashboard_summary_row_value(
                            ui,
                            row_idx,
                            ui_lang,
                            &theme_palette,
                            &studio_info_opt,
                        );
                    });
                }
            } else {
                let col_gap = 12.0_f32;
                let col0_w = 155.0_f32.min(card_avail * 0.34);
                let col1_w = (card_avail - col0_w - col_gap).max(160.0);
                for &(row_idx, label_key) in &summary_rows {
                    if row_idx > 0 {
                        ui.add_space(5.0);
                    }
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = col_gap;
                        ui.allocate_ui_with_layout(
                            egui::vec2(col0_w, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(col0_w);
                                ui.add(egui::Label::new(tr_str(ui_lang, label_key)).wrap());
                            },
                        );
                        ui.allocate_ui_with_layout(
                            egui::vec2(col1_w, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(col1_w);
                                ui.horizontal_wrapped(|ui| {
                                    self.render_dashboard_summary_row_value(
                                        ui,
                                        row_idx,
                                        ui_lang,
                                        &theme_palette,
                                        &studio_info_opt,
                                    );
                                });
                            },
                        );
                    });
                }
            }
        });

        // Background installer feedback if active
        let is_installing = self.install_task_active.load(std::sync::atomic::Ordering::SeqCst);
        if is_installing {
            ui.add_space(8.0);
            crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
                let pct = *self.install_progress_pct.lock().unwrap_or_else(|e| e.into_inner());
                let msg = self.install_status_msg.lock().map(|m| m.clone()).unwrap_or_default();
                ui.horizontal_wrapped(|ui| {
                    ui.spinner();
                    ui.label(
                        egui::RichText::new(tr_str(
                            ui_lang,
                            "Downloading & Installing Roblox Client...",
                        ))
                        .strong(),
                    );
                });
                ui.add_space(4.0);
                ui.add(egui::ProgressBar::new(pct).show_percentage().animate(true));
                ui.add_space(2.0);
                ui.weak(msg);
            });
        }

        // Background Roblox Studio installer feedback if active
        let is_installing_studio = self.studio_install_active.load(std::sync::atomic::Ordering::SeqCst);
        if is_installing_studio {
            ui.add_space(8.0);
            crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
                let pct = *self.studio_install_pct.lock().unwrap_or_else(|e| e.into_inner());
                let msg = self.studio_install_msg.lock().map(|m| m.clone()).unwrap_or_default();
                ui.horizontal_wrapped(|ui| {
                    ui.spinner();
                    ui.label(
                        egui::RichText::new(tr_str(
                            ui_lang,
                            "Downloading & Installing Roblox Studio...",
                        ))
                        .strong(),
                    );
                });
                ui.add_space(4.0);
                ui.add(egui::ProgressBar::new(pct).show_percentage().animate(true));
                ui.add_space(2.0);
                ui.weak(msg);
            });
        }

        // Active Game Server Status: pure info-only Live Server HUD card(s) with ZERO buttons
        let roblox_running = self.cached_roblox_running;
        let active_sessions = self.cached_active_sessions.clone();

        ui.add_space(10.0);

        let mut ingame_cards: Vec<(Option<String>, String, String)> = Vec::new();
        if roblox_running {
            for session in &active_sessions {
                if session.status == crate::config::ServerStatus::InGame {
                    let loc = session
                        .server_location
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let ip_opt = session
                        .server_ip
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    if loc.is_some() || ip_opt.is_some() {
                        let loc_text = loc.unwrap_or("Connected to Roblox Game Server");
                        let ip_disp = ip_opt
                            .map(|ip| {
                                crate::launcher::server_tracker::ServerTracker::format_server_ip_display(
                                    ip,
                                    self.config.hide_server_ip,
                                )
                            })
                            .unwrap_or_else(|| "Unavailable".to_string());
                        let ping_str = session
                            .ping_ms
                            .map(|p| format!(" ({} ms)", p))
                            .unwrap_or_default();
                        let user_tag = session.username.as_ref().map(|n| format!("@{}", n));
                        ingame_cards.push((
                            user_tag,
                            "OxideStrap - Connected to Server".to_string(),
                            format!("{}\nServer IP: {}{}", loc_text, ip_disp, ping_str),
                        ));
                    }
                }
            }

            if ingame_cards.is_empty()
                && active_sessions.is_empty()
                && self.state.server_status == crate::config::ServerStatus::InGame
            {
                let loc = self
                    .state
                    .last_server_location
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let ip_opt = self
                    .state
                    .last_server_ip
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if loc.is_some() || ip_opt.is_some() {
                    let loc_text = loc.unwrap_or("Connected to Roblox Game Server");
                    let ip_disp = ip_opt
                        .map(|ip| {
                            crate::launcher::server_tracker::ServerTracker::format_server_ip_display(
                                ip,
                                self.config.hide_server_ip,
                            )
                        })
                        .unwrap_or_else(|| "Unavailable".to_string());
                    let ping_str = self
                        .state
                        .last_server_ping
                        .map(|p| format!(" ({} ms)", p))
                        .unwrap_or_default();
                    ingame_cards.push((
                        None,
                        "OxideStrap - Connected to Server".to_string(),
                        format!("{}\nServer IP: {}{}", loc_text, ip_disp, ping_str),
                    ));
                }
            }
        }

        if !ingame_cards.is_empty() {
            if self.dashboard_hud_cards.len() != ingame_cards.len() {
                self.dashboard_hud_cards.resize_with(
                    ingame_cards.len(),
                    crate::ui::overlay_hud::NativeHudCardCache::default,
                );
            }
            let live_opts = crate::ui::overlay_hud::OverlayOptions::from_config(&self.config)
                .with_session_seed(self.session_effect_seed);
            let anim_secs = self.hud_preview_started_at.elapsed().as_secs_f32();
            let show_multi_user_tag = active_sessions.len() >= 2;

            for (idx, (user_tag_opt, title, msg)) in ingame_cards.iter().enumerate() {
                if idx > 0 {
                    ui.add_space(6.0);
                }
                if show_multi_user_tag {
                    if let Some(ref user_tag) = user_tag_opt {
                        ui.label(
                            egui::RichText::new(user_tag)
                                .size(11.0)
                                .strong()
                                .color(theme_palette.accent_secondary),
                        );
                    }
                }
                self.dashboard_hud_cards[idx].render_dashboard_info_card_native(
                    ui,
                    title,
                    msg,
                    &live_opts,
                    anim_secs,
                );
            }

            let card_anim = self.config.overlay_show_map
                || self.config.theme_ambient_effects
                || self.config.active_custom_theme().is_some();
            if card_anim && !crate::launcher::gpu_driver::is_test_harness_active() {
                if let Some(interval) = self.adaptive_hud_repaint_interval() {
                    ui.ctx().request_repaint_after(interval);
                }
            }
        } else {
            if !self.dashboard_hud_cards.is_empty() {
                self.dashboard_hud_cards.clear();
            }
            let single_session = active_sessions.first();
            let status = if !roblox_running {
                crate::config::ServerStatus::NotRunning
            } else {
                single_session
                    .map(|s| s.status)
                    .unwrap_or(self.state.server_status)
            };
            let username = if roblox_running {
                single_session.and_then(|s| s.username.as_deref())
            } else {
                None
            };
            crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(tr_str(ui_lang, "Game Server:")).strong(),
                    );
                    match status {
                        crate::config::ServerStatus::InMenu => {
                            ui.colored_label(
                                theme_palette.accent_secondary,
                                tr_str(ui_lang, "Roblox Main Menu (In Menu)"),
                            );
                        }
                        crate::config::ServerStatus::Connecting
                        | crate::config::ServerStatus::InGame => {
                            ui.colored_label(
                                egui::Color32::from_rgb(255, 200, 100),
                                tr_str(ui_lang, "Joining Game / Connecting..."),
                            );
                        }
                        crate::config::ServerStatus::NotRunning => {
                            ui.colored_label(
                                theme_palette.text_muted,
                                tr_str(ui_lang, "Not connected (Roblox not running)"),
                            );
                        }
                    }
                    if let Some(name) = username {
                        ui.label("|");
                        ui.colored_label(theme_palette.text_muted, format!("@{}", name));
                    }
                });
            });
        }

        // Recent Game Servers (Favorites, Notes, Live Ping, Search/Sort & Closed-Server Auto-Remove)
        ui.add_space(10.0);
        self.render_quick_join_bar(ui);
        ui.add_space(8.0);
        self.render_recent_servers_panel(ui);
    }

    fn render_studio_player_sync_panel(&mut self, ui: &mut egui::Ui) -> bool {
        use crate::fastflags::manager::FlagSyncDiffStatus;
        use crate::ui::tabs::FlagSyncFilterMode;

        let mut player_mutated = false;
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);
        let ui_lang = crate::ui::i18n::effective_language(&self.config);

        ui.add_space(6.0);
        crate::ui::style::StyleManager::card_frame(&theme_palette)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    crate::ui::icons::icon_heading(
                        ui,
                        &theme_palette,
                        crate::ui::icons::UiIcon::ArrowSwap,
                        crate::ui::i18n::tr_str(ui_lang, "Studio <-> Player FastFlag Sync & Diff"),
                    );
                    ui.weak(crate::ui::i18n::tr_str(
                        ui_lang,
                        "Compare live Player & Studio FastFlags side-by-side and copy compatible flags selectively.",
                    ));
                });

                let diff_report = match self.cached_live_player_studio_diff() {
                    Ok(r) => r,
                    Err(e) => {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 100, 100),
                            format!("Cannot compute diff until both Player and Studio JSON are valid: {}", e),
                        );
                        return;
                    }
                };

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 200, 85),
                        format!("{} Different", diff_report.different_count),
                    );
                    ui.label("|");
                    ui.colored_label(
                        egui::Color32::from_rgb(95, 205, 255),
                        format!("{} Only in Player", diff_report.only_player_count),
                    );
                    ui.label("|");
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 195, 110),
                        format!("{} Only in Studio", diff_report.only_studio_count),
                    );
                    ui.label("|");
                    ui.colored_label(
                        egui::Color32::from_rgb(110, 230, 155),
                        format!("{} Same", diff_report.same_count),
                    );
                    ui.label("|");
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 125, 125),
                        format!(
                            "{} Excluded-Incompatible (Studio: {}, Player: {})",
                            diff_report.excluded_for_studio_count + diff_report.excluded_for_player_count,
                            diff_report.excluded_for_studio_count,
                            diff_report.excluded_for_player_count
                        ),
                    );
                });

                ui.add_space(6.0);
                let sync_search_w = ui.available_width().clamp(110.0, 170.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Filter:");
                    for (mode, lbl) in [
                        (FlagSyncFilterMode::All, "All"),
                        (FlagSyncFilterMode::DiffsOnly, "Changes Only"),
                        (FlagSyncFilterMode::Same, "Same"),
                        (FlagSyncFilterMode::Excluded, "Excluded"),
                    ] {
                        if ui
                            .selectable_label(self.qol.studio_sync_filter_mode == mode, lbl)
                            .clicked()
                        {
                            self.qol.studio_sync_filter_mode = mode;
                        }
                    }

                    ui.separator();
                    ui.add(
                        egui::TextEdit::singleline(&mut self.qol.studio_sync_search)
                            .id(egui::Id::new("studio_sync_search_input"))
                            .hint_text("Filter diff keys...")
                            .desired_width(sync_search_w),
                    );
                    if !self.qol.studio_sync_search.is_empty() && ui.small_button("Clear").clicked() {
                        self.qol.studio_sync_search.clear();
                    }
                });

                let key_q = self.qol.studio_sync_search.trim().to_ascii_lowercase();
                let visible_entries: Vec<&crate::fastflags::manager::FlagSyncDiffEntry> = diff_report
                    .entries
                    .iter()
                    .filter(|entry| {
                        if !key_q.is_empty() && !entry.key.to_ascii_lowercase().contains(&key_q) {
                            return false;
                        }
                        match self.qol.studio_sync_filter_mode {
                            FlagSyncFilterMode::All => true,
                            FlagSyncFilterMode::DiffsOnly => {
                                entry.status != FlagSyncDiffStatus::Same
                            }
                            FlagSyncFilterMode::Same => entry.status == FlagSyncDiffStatus::Same,
                            FlagSyncFilterMode::Excluded => entry.is_incompatible(),
                        }
                    })
                    .collect();

                let selected_vec: Vec<String> = self
                    .qol
                    .studio_sync_selected_keys
                    .iter()
                    .cloned()
                    .collect();
                let selected_p2s_count = diff_report
                    .entries
                    .iter()
                    .filter(|e| {
                        self.qol.studio_sync_selected_keys.contains(&e.key)
                            && e.can_copy_to_studio()
                    })
                    .count();
                let selected_s2p_count = diff_report
                    .entries
                    .iter()
                    .filter(|e| {
                        self.qol.studio_sync_selected_keys.contains(&e.key)
                            && e.can_copy_to_player()
                    })
                    .count();
                let all_p2s_count = diff_report
                    .entries
                    .iter()
                    .filter(|e| e.can_copy_to_studio())
                    .count();
                let all_s2p_count = diff_report
                    .entries
                    .iter()
                    .filter(|e| e.can_copy_to_player())
                    .count();

                ui.add_space(4.0);
                let mut action_p2s: Option<Option<Vec<String>>> = None;
                let mut action_s2p: Option<Option<Vec<String>>> = None;

                ui.horizontal_wrapped(|ui| {
                    if ui.small_button("Select All Copyable").clicked() {
                        for entry in &visible_entries {
                            if entry.can_copy_to_studio() || entry.can_copy_to_player() {
                                self.qol.studio_sync_selected_keys.insert(entry.key.clone());
                            }
                        }
                    }
                    if ui.small_button("Clear Selection").clicked() {
                        self.qol.studio_sync_selected_keys.clear();
                    }
                    ui.separator();
                    if ui
                        .add_enabled(
                            selected_p2s_count > 0,
                            egui::Button::new(format!(
                                "Copy Selected -> Studio ({})",
                                selected_p2s_count
                            )),
                        )
                        .clicked()
                    {
                        action_p2s = Some(Some(selected_vec.clone()));
                    }
                    if ui
                        .add_enabled(
                            all_p2s_count > 0,
                            egui::Button::new(format!(
                                "Copy All Compatible Player -> Studio ({})",
                                all_p2s_count
                            )),
                        )
                        .clicked()
                    {
                        action_p2s = Some(None);
                    }
                    if ui
                        .add_enabled(
                            selected_s2p_count > 0,
                            egui::Button::new(format!(
                                "Copy Selected -> Player ({})",
                                selected_s2p_count
                            )),
                        )
                        .clicked()
                    {
                        action_s2p = Some(Some(selected_vec.clone()));
                    }
                    if ui
                        .add_enabled(
                            all_s2p_count > 0,
                            egui::Button::new(format!(
                                "Copy All Compatible Studio -> Player ({})",
                                all_s2p_count
                            )),
                        )
                        .clicked()
                    {
                        action_s2p = Some(None);
                    }
                });

                ui.add_space(6.0);
                egui::ScrollArea::both()
                    .id_salt("studio_player_sync_diff_scroll")
                    .max_height(220.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if visible_entries.is_empty() {
                            ui.weak("No FastFlag diff entries match the current filter.");
                        } else {
                            egui::Grid::new("studio_player_sync_diff_grid")
                                .num_columns(6)
                                .spacing([10.0, 4.0])
                                .striped(true)
                                .show(ui, |ui| {
                                    ui.strong("Sel");
                                    ui.strong("Flag Key");
                                    ui.strong("Player Value");
                                    ui.strong("Studio Value");
                                    ui.strong("Status / Compatibility");
                                    ui.strong("Copy");
                                    ui.end_row();

                                    for entry in &visible_entries {
                                        let copyable = entry.can_copy_to_studio()
                                            || entry.can_copy_to_player();
                                        let mut is_sel = self
                                            .qol
                                            .studio_sync_selected_keys
                                            .contains(&entry.key);
                                        if ui
                                            .add_enabled(
                                                copyable,
                                                egui::Checkbox::without_text(&mut is_sel),
                                            )
                                            .changed()
                                        {
                                            if is_sel {
                                                self.qol
                                                    .studio_sync_selected_keys
                                                    .insert(entry.key.clone());
                                            } else {
                                                self.qol
                                                    .studio_sync_selected_keys
                                                    .remove(&entry.key);
                                            }
                                        }

                                        ui.monospace(
                                            egui::RichText::new(&entry.key).size(11.0),
                                        );
                                        ui.monospace(
                                            egui::RichText::new(
                                                entry
                                                    .player_value
                                                    .as_ref()
                                                    .map(|v| v.to_string())
                                                    .unwrap_or_else(|| "-".to_string()),
                                            )
                                            .size(11.0),
                                        );
                                        ui.monospace(
                                            egui::RichText::new(
                                                entry
                                                    .studio_value
                                                    .as_ref()
                                                    .map(|v| v.to_string())
                                                    .unwrap_or_else(|| "-".to_string()),
                                            )
                                            .size(11.0),
                                        );

                                        ui.horizontal_wrapped(|ui| {
                                            let (status_txt, status_col) = match entry.status {
                                                FlagSyncDiffStatus::Same => (
                                                    "Same",
                                                    egui::Color32::from_rgb(110, 230, 155),
                                                ),
                                                FlagSyncDiffStatus::OnlyInPlayer => (
                                                    "Only in Player",
                                                    egui::Color32::from_rgb(95, 205, 255),
                                                ),
                                                FlagSyncDiffStatus::OnlyInStudio => (
                                                    "Only in Studio",
                                                    egui::Color32::from_rgb(255, 195, 110),
                                                ),
                                                FlagSyncDiffStatus::Different => (
                                                    "Different",
                                                    egui::Color32::from_rgb(255, 200, 85),
                                                ),
                                            };
                                            ui.colored_label(
                                                status_col,
                                                egui::RichText::new(status_txt).size(11.0),
                                            );
                                            if let Some(reason) = entry.incompatible_for_studio {
                                                ui.colored_label(
                                                    egui::Color32::from_rgb(255, 120, 120),
                                                    egui::RichText::new("[Excluded->Studio]")
                                                        .size(10.5),
                                                )
                                                .on_hover_text(reason);
                                            }
                                            if let Some(reason) = entry.incompatible_for_player {
                                                ui.colored_label(
                                                    egui::Color32::from_rgb(255, 120, 120),
                                                    egui::RichText::new("[Excluded->Player]")
                                                        .size(10.5),
                                                )
                                                .on_hover_text(reason);
                                            }
                                        });

                                        ui.horizontal(|ui| {
                                            if entry.can_copy_to_studio()
                                                && ui
                                                    .small_button("-> Studio")
                                                    .on_hover_text("Copy Player value to Studio")
                                                    .clicked()
                                            {
                                                action_p2s = Some(Some(vec![entry.key.clone()]));
                                            }
                                            if entry.can_copy_to_player()
                                                && ui
                                                    .small_button("<- Player")
                                                    .on_hover_text("Copy Studio value to Player")
                                                    .clicked()
                                            {
                                                action_s2p = Some(Some(vec![entry.key.clone()]));
                                            }
                                        });
                                        ui.end_row();
                                    }
                                });
                        }
                    });

                if let Some(sel_opt) = action_p2s {
                    if let Err(e) = self.apply_player_to_studio_sync(sel_opt.as_deref()) {
                        self.status_msg = Some((e, true, Instant::now()));
                    }
                }
                if let Some(sel_opt) = action_s2p {
                    match self.apply_studio_to_player_sync(sel_opt.as_deref()) {
                        Ok(res) => {
                            if !res.copied_keys.is_empty() {
                                player_mutated = true;
                            }
                        }
                        Err(e) => {
                            self.status_msg = Some((e, true, Instant::now()));
                        }
                    }
                }
            });

        player_mutated
    }

    fn render_fastflags_unified_search_bar(&mut self, ui: &mut egui::Ui) -> (String, bool) {
        use crate::ui::i18n::{effective_language, tr_str};
        use crate::ui::icons::{paint_ui_icon, UiIcon};

        let ui_lang = effective_language(&self.config);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);
        let mut search_summary_rect_slot = false;
        crate::ui::style::StyleManager::inset_frame(&theme_palette).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let (icon_rect, _) =
                    ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                if ui.is_rect_visible(icon_rect) {
                    paint_ui_icon(
                        ui.painter(),
                        icon_rect,
                        UiIcon::Search,
                        theme_palette.accent_primary,
                    );
                }
                ui.label(
                    egui::RichText::new(tr_str(ui_lang, "Unified FastFlags Search:"))
                        .strong()
                        .size(12.5)
                        .color(theme_palette.accent_primary),
                );
                let search_w = ui.available_width().clamp(180.0, 340.0);
                let search_resp = ui.add(
                    egui::TextEdit::singleline(&mut self.flags_unified_search)
                        .id(egui::Id::new("flags_unified_search_input"))
                        .hint_text(tr_str(
                            ui_lang,
                            "Search FastFlags (visual toggles, presets, catalog flags, e.g. Vulkan, FPS, Wireframe)...",
                        ))
                        .desired_width(search_w),
                );
                self.flags_unified_search_id = Some(search_resp.id);
                if self.qol.focus_tab_search_requested {
                    self.qol.focus_tab_search_requested = false;
                    search_resp.request_focus();
                }
                if !self.flags_unified_search.is_empty()
                    && ui.small_button(tr_str(ui_lang, "Clear")).clicked()
                {
                    self.flags_unified_search.clear();
                }
            });
            search_summary_rect_slot = !self.flags_unified_search.trim().is_empty();
        });
        (self.flags_unified_search.trim().to_string(), search_summary_rect_slot)
    }

    fn render_fastflags_profile_switcher(
        &mut self,
        ui: &mut egui::Ui,
        show_section_jumps: bool,
    ) -> bool {
        use crate::ui::i18n::{effective_language, tr_str};
        use crate::ui::icons::{icon_small_button, UiIcon};

        let ui_lang = effective_language(&self.config);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);
        let mut suppress_preset_diff_sync = false;
        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(tr_str(ui_lang, "FastFlags Profile Target:"))
                        .strong()
                        .size(12.5),
                );
                ui.add_space(6.0);

                let player_selected = !self.editing_studio_flags;
                let player_btn = egui::Button::new(
                    egui::RichText::new(tr_str(
                        ui_lang,
                        "Roblox Player FastFlags (RobloxPlayerBeta.exe)",
                    ))
                    .size(12.5)
                    .strong()
                    .color(if player_selected {
                        theme_palette.accent_primary
                    } else {
                        theme_palette.text_muted
                    }),
                )
                .stroke(egui::Stroke::new(
                    if player_selected { 1.5_f32 } else { 1.0_f32 },
                    if player_selected {
                        theme_palette.selection_stroke
                    } else {
                        theme_palette.card_border
                    },
                ));
                if ui.add(player_btn).clicked() {
                    self.switch_fastflags_profile_target(false);
                }

                let studio_selected = self.editing_studio_flags;
                let studio_btn = egui::Button::new(
                    egui::RichText::new(tr_str(
                        ui_lang,
                        "Roblox Studio FastFlags (Independent Profile)",
                    ))
                    .size(12.5)
                    .strong()
                    .color(if studio_selected {
                        egui::Color32::from_rgb(255, 195, 85)
                    } else {
                        theme_palette.text_muted
                    }),
                )
                .stroke(egui::Stroke::new(
                    if studio_selected { 1.5_f32 } else { 1.0_f32 },
                    if studio_selected {
                        egui::Color32::from_rgb(255, 180, 55)
                    } else {
                        theme_palette.card_border
                    },
                ));
                if ui.add(studio_btn).clicked() {
                    self.switch_fastflags_profile_target(true);
                }

                let sync_open = self.qol.studio_sync_open;
                let sync_btn = egui::Button::new(
                    egui::RichText::new(tr_str(ui_lang, "Studio <-> Player Sync & Diff"))
                        .size(12.0)
                        .strong()
                        .color(if sync_open {
                            egui::Color32::from_rgb(80, 235, 165)
                        } else {
                            theme_palette.accent_secondary
                        }),
                )
                .stroke(egui::Stroke::new(
                    1.0_f32,
                    if sync_open {
                        egui::Color32::from_rgb(80, 235, 165)
                    } else {
                        theme_palette.card_border
                    },
                ));
                if ui
                    .add(sync_btn)
                    .on_hover_text(tr_str(
                        ui_lang,
                        "Side-by-side comparison and selective bidirectional copy between Player and Studio FastFlags",
                    ))
                    .clicked()
                {
                    self.qol.studio_sync_open = !self.qol.studio_sync_open;
                }
            });

            ui.add_space(4.0);
            if self.editing_studio_flags {
                ui.colored_label(
                    egui::Color32::from_rgb(255, 205, 110),
                    tr_str(
                        ui_lang,
                        "Editing Independent Roblox Studio FastFlags (studio_flags.json & Roblox Studio ClientAppSettings.json). Changes here apply ONLY to Roblox Studio and never alter your Roblox Player flags.",
                    ),
                );
            } else {
                ui.colored_label(
                    theme_palette.accent_secondary,
                    tr_str(
                        ui_lang,
                        "Editing Roblox Player FastFlags (RobloxPlayerBeta.exe ClientAppSettings.json). Changes here apply ONLY to Roblox Player.",
                    ),
                );
            }

            if self.qol.studio_sync_open {
                if self.render_studio_player_sync_panel(ui) {
                    suppress_preset_diff_sync = true;
                }
            }

            if show_section_jumps {
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);

                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(tr_str(ui_lang, "Quick Jump Sections:"))
                            .strong()
                            .size(11.5)
                            .color(theme_palette.text_muted),
                    );
                    if !self.editing_studio_flags {
                        if icon_small_button(
                            ui,
                            UiIcon::Lightning,
                            theme_palette.accent_primary,
                            tr_str(ui_lang, "FPS & Refresh"),
                        )
                        .clicked()
                        {
                            self.flags_collapse_visual_presets = false;
                            self.flags_pending_section_scroll = Some(1);
                        }
                        if icon_small_button(
                            ui,
                            UiIcon::Eye,
                            theme_palette.accent_primary,
                            tr_str(ui_lang, "Rendering & Lighting"),
                        )
                        .clicked()
                        {
                            self.flags_collapse_visual_presets = false;
                            self.flags_pending_section_scroll = Some(2);
                        }
                        if icon_small_button(
                            ui,
                            UiIcon::Layers,
                            theme_palette.accent_primary,
                            tr_str(ui_lang, "Graphics & Textures"),
                        )
                        .clicked()
                        {
                            self.flags_collapse_visual_presets = false;
                            self.flags_pending_section_scroll = Some(3);
                        }
                        if icon_small_button(
                            ui,
                            UiIcon::Wifi,
                            theme_palette.accent_primary,
                            tr_str(ui_lang, "Network & Hit-Reg"),
                        )
                        .clicked()
                        {
                            self.flags_collapse_visual_presets = false;
                            self.flags_pending_section_scroll = Some(4);
                        }
                        if icon_small_button(
                            ui,
                            UiIcon::Shield,
                            theme_palette.accent_primary,
                            tr_str(ui_lang, "UI & Avatar"),
                        )
                        .clicked()
                        {
                            self.flags_collapse_visual_presets = false;
                            self.flags_pending_section_scroll = Some(5);
                        }
                    }
                    if icon_small_button(
                        ui,
                        UiIcon::CpuGpu,
                        theme_palette.accent_primary,
                        tr_str(ui_lang, "Jump to Live JSON Editor"),
                    )
                    .clicked()
                    {
                        self.qol.perf_sub_tab =
                            crate::ui::tabs::PerformanceSubTab::FastFlagsEditor;
                        self.flags_pending_section_scroll = Some(6);
                    }

                    if !self.editing_studio_flags {
                        ui.separator();
                        let (collapse_icon, collapse_label) =
                            if self.flags_collapse_visual_presets {
                                (
                                    UiIcon::Plus,
                                    tr_str(ui_lang, "Expand Visual Preset Cards"),
                                )
                            } else {
                                (
                                    UiIcon::Minus,
                                    tr_str(ui_lang, "Collapse Visual Preset Cards"),
                                )
                            };
                        if icon_small_button(
                            ui,
                            collapse_icon,
                            theme_palette.accent_secondary,
                            collapse_label,
                        )
                        .clicked()
                        {
                            self.flags_collapse_visual_presets =
                                !self.flags_collapse_visual_presets;
                        }
                    }
                });
            }
        });
        suppress_preset_diff_sync
    }

    fn render_fastflags(&mut self, ui: &mut egui::Ui) {
        use crate::ui::tabs::PerformanceSubTab;

        // Item 13: Handle Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z globally on FastFlags sub-tabs BEFORE TextEdit::show
        // avoiding any RwLock deadlock by checking focus before `input_mut`.
        if self.qol.perf_sub_tab != PerformanceSubTab::OsGpuLatency {
            let has_blocking_modal = self.qol.command_palette_open
                || self.qol.shortcuts_modal_open
                || self.pending_shortcut_prompt.is_some()
                || self.show_os_warning_modal
                || self.show_vc_runtime_modal
                || self.show_first_install_modal
                || self.post_update_notes_modal.is_some()
                || self.crash_doctor_guard_issues.is_some()
                || self.pending_import_diff.is_some()
                || self.update_prompt.is_some();
            let other_singleline_focused = ui.ctx().memory(|m| {
                m.has_focus(egui::Id::new("flags_unified_search_input"))
                    || m.has_focus(egui::Id::new("flags_inspector_filter_input"))
                    || m.has_focus(egui::Id::new("studio_sync_search_input"))
            });

            let mut undo_shortcut_hit = false;
            let mut redo_shortcut_hit = false;
            if !has_blocking_modal && !other_singleline_focused {
                ui.ctx().input_mut(|i| {
                    let cmd_held = (i.modifiers.ctrl || i.modifiers.command) && !i.modifiers.alt;
                    if !cmd_held {
                        return;
                    }
                    let mut retained = Vec::with_capacity(i.events.len());
                    for ev in i.events.drain(..) {
                        match ev {
                            egui::Event::Key {
                                key: egui::Key::Z,
                                pressed: true,
                                modifiers,
                                ..
                            } if modifiers.shift => {
                                redo_shortcut_hit = true;
                            }
                            egui::Event::Key {
                                key: egui::Key::Z,
                                pressed: true,
                                modifiers,
                                ..
                            } if !modifiers.shift => {
                                undo_shortcut_hit = true;
                            }
                            egui::Event::Key {
                                key: egui::Key::Y,
                                pressed: true,
                                modifiers,
                                ..
                            } if !modifiers.shift => {
                                redo_shortcut_hit = true;
                            }
                            other => retained.push(other),
                        }
                    }
                    i.events = retained;
                });
            }
            if undo_shortcut_hit {
                self.perform_flags_undo(ui.ctx());
            } else if redo_shortcut_hit {
                self.perform_flags_redo(ui.ctx());
            }
        }

        // Accept .json drag-and-drop anywhere on Performance & FastFlags (routes cleanly to FastFlags Editor)
        let dropped_files = ui.ctx().input(|i| i.raw.dropped_files.clone());
        for dropped in dropped_files {
            if let Some(path) = dropped.path {
                if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map_or(false, |ext| ext.eq_ignore_ascii_case("json"))
                {
                    self.qol.perf_sub_tab = PerformanceSubTab::FastFlagsEditor;
                    self.begin_import_diff_preview(&path);
                }
            }
        }

        let ui_lang = crate::ui::i18n::effective_language(&self.config);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);

        crate::ui::icons::icon_heading(
            ui,
            &theme_palette,
            crate::ui::icons::UiIcon::Performance,
            crate::ui::i18n::tr(ui_lang, crate::ui::i18n::UiKey::TabFastFlags),
        );
        ui.add_space(4.0);
        ui.label(crate::ui::i18n::tr_str(
            ui_lang,
            "Tune FPS, graphics, Windows/GPU/input latency, and Roblox Player & Studio FastFlags in one organized hub.",
        ));
        ui.add_space(6.0);

        crate::ui::tabs::render_subtab_bar(
            ui,
            &theme_palette,
            &mut self.qol.perf_sub_tab,
            &[
                (
                    PerformanceSubTab::VisualTuning,
                    crate::ui::icons::UiIcon::Sliders,
                    crate::ui::i18n::tr_str(ui_lang, "Visual & FPS Tuning"),
                ),
                (
                    PerformanceSubTab::OsGpuLatency,
                    crate::ui::icons::UiIcon::CpuGpu,
                    crate::ui::i18n::tr_str(ui_lang, "OS, GPU & Latency"),
                ),
                (
                    PerformanceSubTab::FastFlagsEditor,
                    crate::ui::icons::UiIcon::Code,
                    crate::ui::i18n::tr_str(ui_lang, "FastFlags Editor & Sync"),
                ),
            ],
        );
        ui.add_space(10.0);

        match self.qol.perf_sub_tab {
            PerformanceSubTab::VisualTuning => self.render_performance_visual_tuning(ui),
            PerformanceSubTab::OsGpuLatency => self.render_performance_os_gpu_latency(ui),
            PerformanceSubTab::FastFlagsEditor => self.render_fastflags_code_editor(ui),
        }
    }

    fn render_performance_visual_tuning(&mut self, ui: &mut egui::Ui) {
        use crate::fastflags::presets::{
            matches_search_terms, preset_matches_query, ENGINEERING_PRESETS,
        };

        #[derive(PartialEq)]
        struct VisualTuningSnapshot {
            target_fps: u32,
            rendering_api: RenderingApi,
            lighting_technology: LightingTech,
            texture_quality: TextureQuality,
            msaa_antialiasing: MsaaLevel,
            disable_post_fx: bool,
            disable_terrain_grass: bool,
            menu_style: MenuStyle,
            classic_bubble_chat: bool,
            disable_facial_animation: bool,
            physics_send_rate: PhysicsSendRate,
            network_prediction_mode: NetworkPredictionMode,
            high_throughput_packets: bool,
        }
        impl VisualTuningSnapshot {
            fn capture(cfg: &AppConfig) -> Self {
                Self {
                    target_fps: cfg.target_fps,
                    rendering_api: cfg.rendering_api.clone(),
                    lighting_technology: cfg.lighting_technology.clone(),
                    texture_quality: cfg.texture_quality.clone(),
                    msaa_antialiasing: cfg.msaa_antialiasing.clone(),
                    disable_post_fx: cfg.disable_post_fx,
                    disable_terrain_grass: cfg.disable_terrain_grass,
                    menu_style: cfg.menu_style.clone(),
                    classic_bubble_chat: cfg.classic_bubble_chat,
                    disable_facial_animation: cfg.disable_facial_animation,
                    physics_send_rate: cfg.physics_send_rate.clone(),
                    network_prediction_mode: cfg.network_prediction_mode.clone(),
                    high_throughput_packets: cfg.high_throughput_packets,
                }
            }
        }
        let prev_config = VisualTuningSnapshot::capture(&self.config);
        let mut applied_one_click_boost = false;

        let (query_snapshot, search_summary_rect_slot) = self.render_fastflags_unified_search_bar(ui);
        let has_search = !query_snapshot.is_empty();

        // Precompute cross-section match counts for the live match summary
        let quick_presets: &[(&str, &str, &[(&str, serde_json::Value)])] = &[
            ("+ FPS Counter", "Enables built-in debug FPS overlay", &[]),
            ("+ Disable PostFX", "Disables post-processing effects for maximum framerate and faster load", &[]),
            ("+ Fast GPU Light Baking", "Enables GPU acceleration for faster in-game light baking", &[]),
            ("+ Disable Bloom", "Disables bloom shader passes for faster rendering and scene load", &[]),
            ("+ High Quality Textures", "Forces high-resolution texture map scaling", &[]),
            ("+ Disable Shadows", "Completely removes dynamic lighting shadows for performance", &[]),
            ("+ Disable DPI Scale", "Prevents DPI re-scaling overhead on startup", &[]),
            ("+ Alt-Enter Borderless", "Optimizes Alt+Enter fullscreen handling", &[]),
        ];
        let quick_preset_flags: [&[(&str, &str)]; 8] = [
            &[("FFlagDebugDisplayFPS", "True")],
            &[("FFlagDisablePostFx", "True")],
            &[("FFlagFastGPULightBaking", "True")],
            &[("FFlagDisableBloom", "True")],
            &[("DFFlagTextureQualityOverrideEnabled", "True"), ("DFIntTextureQualityOverride", "3")],
            &[("FIntRenderShadowIntensity", "0")],
            &[("DFFlagDisableDPIScale", "True")],
            &[("FFlagHandleAltEnterFullscreenManually", "False")],
        ];
        let mut quick_matches: Vec<usize> = Vec::new();
        for (idx, ((label, tooltip, _), keys)) in quick_presets.iter().zip(quick_preset_flags.iter()).enumerate() {
            let mut fields: Vec<&str> = vec![label, tooltip];
            for (k, _) in *keys {
                fields.push(k);
            }
            if matches_search_terms(&query_snapshot, &fields) {
                quick_matches.push(idx);
            }
        }
        let eng_matches: Vec<&crate::fastflags::presets::EngineeringPreset> = ENGINEERING_PRESETS
            .iter()
            .filter(|p| preset_matches_query(p, &query_snapshot))
            .collect();

        // Update catalog filter state once per frame so match summary + catalog list stay synchronized
        let catalog_matches_count = {
            let flags_guard = self.online_flags.read().ok();
            if let Some(flags) = flags_guard.as_deref() {
                self.flags_filter_state.update_if_needed(
                    flags,
                    &self.flags_unified_search,
                    self.flags_selected_category,
                    self.flags_selected_scope,
                );
            }
            self.flags_filter_state.match_count()
        };

        // Studio Dedicated Presets descriptors (when editing_studio_flags)
        let studio_preset_matches = [
            matches_search_terms(&query_snapshot, &["Uncap Studio FPS (9999)", "DFIntTaskSchedulerTargetFps", "FFlagTaskSchedulerLimitTargetFpsTo2402", "fps"]),
            matches_search_terms(&query_snapshot, &["Studio 240 FPS", "DFIntTaskSchedulerTargetFps", "FFlagTaskSchedulerLimitTargetFpsTo2402"]),
            matches_search_terms(&query_snapshot, &["Studio 165 FPS", "DFIntTaskSchedulerTargetFps", "FFlagTaskSchedulerLimitTargetFpsTo2402"]),
            matches_search_terms(&query_snapshot, &["Studio 144 FPS", "DFIntTaskSchedulerTargetFps", "FFlagTaskSchedulerLimitTargetFpsTo2402"]),
            matches_search_terms(&query_snapshot, &["Studio 60 FPS", "DFIntTaskSchedulerTargetFps"]),
            matches_search_terms(&query_snapshot, &["Direct3D 11 Viewport", "d3d11", "FFlagDebugGraphicsPreferD3D11", "FFlagDebugGraphicsPreferVulkan"]),
            matches_search_terms(&query_snapshot, &["Vulkan Viewport", "FFlagDebugGraphicsPreferVulkan", "FFlagDebugGraphicsPreferD3D11"]),
            matches_search_terms(&query_snapshot, &["+ Fast GPU Light Baking", "FFlagFastGPULightBaking", "lighting"]),
            matches_search_terms(&query_snapshot, &["+ Collision Hulls", "FFlagDebugDisplayUnthemedCollisionGeometry", "FFlagDebugPhysicsShowCollisionGeometry"]),
            matches_search_terms(&query_snapshot, &["+ Wireframe Viewport", "FFlagDebugRenderingSetWireframe"]),
            matches_search_terms(&query_snapshot, &["Sync Player FPS & Renderer -> Studio", "Copy your current Roblox Player FPS limit and graphics engine setting into Studio", "DFIntTaskSchedulerTargetFps", "FFlagDebugGraphicsPreferD3D11", "FFlagDebugGraphicsPreferVulkan"]),
            matches_search_terms(&query_snapshot, &["Clear Studio Overrides", "reset"]),
            matches_search_terms(&query_snapshot, &["Zero-Downgrade Studio Boost", "lossless", "studio boost", "FIntTaskSchedulerThreadMin", "DFIntTelemetryProfilerFrequency"]),
        ];
        let studio_match_count = studio_preset_matches.iter().filter(|&&b| b).count();

        // Visual Sections 1-5 match flags
        let sec1_presets_match = matches_search_terms(&query_snapshot, &[
            "[Section 1] Framerate Limiter & Display Refresh Rate (FPS)",
            "0 FPS", "60 FPS", "144 FPS", "165 FPS", "180 FPS", "240 FPS", "360 FPS", "Uncapped (9999)",
            "DFIntTaskSchedulerTargetFps", "FFlagTaskSchedulerLimitTargetFpsTo240", "FFlagTaskSchedulerLimitTargetFpsTo2402", "FFlagEnableRefreshRateGuard",
        ]);
        let sec1_monitors_match = matches_search_terms(&query_snapshot, &[
            "[Section 1] Framerate Limiter & Display Refresh Rate (FPS)",
            "Auto-Detect Display Refresh Rate", "Primary", "Secondary", "Hz", "2x",
        ]);
        let sec1_slider_match = matches_search_terms(&query_snapshot, &[
            "[Section 1] Framerate Limiter & Display Refresh Rate (FPS)",
            "Target FPS (0-500, rightmost = Uncapped)", "Uncapped", "DFIntTaskSchedulerTargetFps",
        ]);
        let sec1_match = sec1_presets_match || sec1_monitors_match || sec1_slider_match;

        let sec2_render_match = matches_search_terms(&query_snapshot, &[
            "[Section 2] Graphics Rendering API & Lighting Engine",
            "Graphics Rendering Backend", "Automatic (Roblox Default)",
            "Direct3D 11 (Recommended for Stability)", "Direct3D 10 (Legacy Compatibility)", "Vulkan (High Throughput)",
            "FFlagDebugGraphicsPreferD3D11", "FFlagDebugGraphicsPreferD3D11FL10", "FFlagDebugGraphicsPreferVulkan", "FFlagDebugGraphicsDisableVulkan",
        ]);
        let sec2_lighting_match = matches_search_terms(&query_snapshot, &[
            "[Section 2] Graphics Rendering API & Lighting Engine",
            "Lighting Engine Technology", "Default (Experience defined)", "Future is Bright (Phase 3)", "ShadowMap", "Voxel (Legacy / Performance)",
            "FFlagDebugForceFutureIsBrightPhase3", "DFFlagDebugRenderForceTechnologyVoxel",
        ]);
        let sec2_match = sec2_render_match || sec2_lighting_match;

        let sec3_texture_match = matches_search_terms(&query_snapshot, &[
            "[Section 3] Performance, Textures & Anti-Aliasing",
            "Texture Quality Override", "Automatic / In-Game Slider", "Low (Max FPS)", "Medium (Balanced)", "High (Ultra Detail)",
            "DFFlagTextureQualityOverrideEnabled", "DFIntTextureQualityOverride",
        ]);
        let sec3_msaa_match = matches_search_terms(&query_snapshot, &[
            "[Section 3] Performance, Textures & Anti-Aliasing",
            "MSAA Anti-Aliasing Quality", "Off (0x - Maximum FPS)", "2x MSAA", "4x MSAA", "FIntAntialiasingQuality",
        ]);
        let sec3_postfx_match = matches_search_terms(&query_snapshot, &[
            "[Section 3] Performance, Textures & Anti-Aliasing",
            "Disable Post-Processing (Bloom / Blur / SunRays)", "FFlagDisablePostFx",
        ]);
        let sec3_grass_match = matches_search_terms(&query_snapshot, &[
            "[Section 3] Performance, Textures & Anti-Aliasing",
            "Disable 3D Terrain Grass", "FIntFRMMaxGrassDistance", "FIntFRMMinGrassDistance",
        ]);
        let sec3_match = sec3_texture_match || sec3_msaa_match || sec3_postfx_match || sec3_grass_match;

        let sec4_boosters_match = matches_search_terms(&query_snapshot, &[
            "[Section 4] Player-Favored Engine, Replication & Latency Tuning (1-Click)",
            "Player-Favored 1-Click Roblox Engine & Response Boosters",
            "Competitive Hit-Reg & Low Latency", "Max Responsiveness & Zero Delay",
            "Smooth Anti-Jitter & Frame Pacing", "Reset to Vanilla Engine", "RakNet",
            "DFIntS2PhysicsSenderRate", "DFIntConnectionMTUSize", "DFIntWaitOnRecvFromLoopEndedMS",
            "DFIntMaxAcceptableUpdateDelay", "DFIntLargePacketQueueSizeCutoffMB", "FIntTaskSchedulerThreadMin",
        ]);
        let sec4_physics_match = matches_search_terms(&query_snapshot, &[
            "[Section 4] Player-Favored Engine, Replication & Latency Tuning (1-Click)",
            "Physics Send Tick Rate", "30 Hz", "60 Hz", "DFIntS2PhysicsSenderRate",
        ]);
        let sec4_rep_match = matches_search_terms(&query_snapshot, &[
            "[Section 4] Player-Favored Engine, Replication & Latency Tuning (1-Click)",
            "Replication Update Delay & Packet Coalescing", "Ultra-Low Delay", "Anti-Jitter Buffer",
            "DFIntMaxAcceptableUpdateDelay", "DFIntClientPacketMaxDelayMs",
        ]);
        let sec4_buffer_match = matches_search_terms(&query_snapshot, &[
            "[Section 4] Player-Favored Engine, Replication & Latency Tuning (1-Click)",
            "High-Throughput Replication Stream Buffer (1000 MB Queue Cutoff)", "DFIntLargePacketQueueSizeCutoffMB",
        ]);
        let sec4_match = sec4_boosters_match || sec4_physics_match || sec4_rep_match || sec4_buffer_match;

        let sec5_menu_match = matches_search_terms(&query_snapshot, &[
            "[Section 5] Interface & Avatar Tuning",
            "In-Game Menu Style", "Modern Chrome UI", "Classic 2020 Clean Topbar & Menu",
            "FFlagEnableInGameMenuChrome", "FFlagDisableNewIGMinDUA",
        ]);
        let sec5_bubble_match = matches_search_terms(&query_snapshot, &[
            "[Section 5] Interface & Avatar Tuning",
            "Classic 2015-2020 Bubble Chat", "FFlagEnableBubbleChatFromChatService",
        ]);
        let sec5_face_match = matches_search_terms(&query_snapshot, &[
            "[Section 5] Interface & Avatar Tuning",
            "Disable Dynamic Head & Face Animations", "FACS", "LOD",
            "FFlagDisableFaceAnim", "DFFlagEnableDynamicHeadByDefault",
            "DFIntAnimationLodFacsDistanceMin", "DFIntAnimationLodFacsDistanceMax", "DFIntAnimationLodFacsVisibilityDenominator",
        ]);
        let sec5_match = sec5_menu_match || sec5_bubble_match || sec5_face_match;

        let visual_sections_match_count = [sec1_match, sec2_match, sec3_match, sec4_match, sec5_match]
            .iter()
            .filter(|&&b| b)
            .count();

        if has_search || search_summary_rect_slot {
            let visual_summary = if self.editing_studio_flags {
                format!("{} Studio preset(s)", studio_match_count)
            } else {
                format!("{} visual section(s)", visual_sections_match_count)
            };
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    egui::Color32::from_rgb(135, 215, 255),
                    format!(
                        "Matches: {} | {} preset(s) | {} catalog flag(s)",
                        visual_summary,
                        quick_matches.len() + eng_matches.len(),
                        catalog_matches_count
                    ),
                );
                if quick_matches.len() + eng_matches.len() + catalog_matches_count > 0
                    && ui
                        .small_button("Open Matches in Editor & Catalog ->")
                        .clicked()
                {
                    self.qol.perf_sub_tab = crate::ui::tabs::PerformanceSubTab::FastFlagsEditor;
                }
            });
        }
        ui.add_space(10.0);

        self.render_smart_fps_card(ui);
        ui.add_space(10.0);

        // --- Target Application Profile Switcher (Roblox Player vs Roblox Studio) ---
        let suppress_preset_diff_sync = self.render_fastflags_profile_switcher(ui, true);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);

        ui.add_space(10.0);

        if self.editing_studio_flags {
            crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
                ui.label(
                    egui::RichText::new("Roblox Studio Dedicated FastFlag Presets (RobloxStudioBeta.exe)")
                        .strong()
                        .size(13.0)
                        .color(egui::Color32::from_rgb(255, 205, 100)),
                );
                ui.add_space(4.0);
                ui.label("One-click presets tailored for map building, scripting, and viewport rendering in Roblox Studio. Clicking any button below immediately adds the flag and keeps the modified line highlighted in the JSON editor until you focus it.");
                ui.add_space(6.0);
                if has_search && studio_match_count == 0 {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 195, 110),
                        format!("No Studio presets match '{}'.", query_snapshot),
                    );
                } else {
                    ui.horizontal_wrapped(|ui| {
                        if studio_preset_matches[12]
                            && ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("[Zero-Downgrade Studio Boost]")
                                            .strong()
                                            .color(egui::Color32::from_rgb(16, 16, 22)),
                                    )
                                    .fill(egui::Color32::from_rgb(80, 235, 165)),
                                )
                                .on_hover_text(
                                    "Unlocks Studio viewport FPS, keeps scheduler worker pool warm (ThreadMin=4), backs off telemetry overhead, preserves all visual/rendering flags, and strips titlebar-breaking flags.",
                                )
                                .clicked()
                        {
                            match FastFlagManager::apply_studio_lossless_boost_preset(
                                &self.flags_editor_text,
                                &self.config,
                            ) {
                                Ok((boosted_json, count)) => {
                                    self.record_active_flags_mutation(boosted_json);
                                    self.flags_syntax_error = None;
                                    self.trigger_flags_highlight(
                                        vec![
                                            "DFIntTaskSchedulerTargetFps".to_string(),
                                            "FFlagTaskSchedulerLimitTargetFpsTo240".to_string(),
                                            "FFlagTaskSchedulerLimitTargetFpsTo2402".to_string(),
                                            "FFlagEnableRefreshRateGuard".to_string(),
                                            "FIntTaskSchedulerThreadMin".to_string(),
                                            "DFIntRobloxTelemetryBatchedReporterTimerIntervalMs".to_string(),
                                            "DFIntTelemetryProfilerFrequency".to_string(),
                                        ],
                                        false,
                                    );
                                    if let Ok((_, target_path)) = self.save_active_editor_flags() {
                                        self.flags_disk_path = Some(target_path);
                                        self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                                    }
                                    let _ = self.config.save();
                                    self.last_saved_config = self.config.clone();
                                    self.refresh_flags_disk_timestamp();
                                    self.status_msg = Some((
                                        format!(
                                            "Applied Zero-Downgrade Studio Boost ({} lossless flags, titlebar-safe)!",
                                            count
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
                        if studio_preset_matches[0] && ui.button("Uncap Studio FPS (9999)").clicked() {
                            self.insert_flag_presets_batch(
                                &[
                                    ("DFIntTaskSchedulerTargetFps", serde_json::json!(9999)),
                                    ("FFlagTaskSchedulerLimitTargetFpsTo2402", serde_json::json!("False")),
                                ],
                                true,
                            );
                        }
                        if studio_preset_matches[1] && ui.button("Studio 240 FPS").clicked() {
                            self.insert_flag_presets_batch(
                                &[
                                    ("DFIntTaskSchedulerTargetFps", serde_json::json!(240)),
                                    ("FFlagTaskSchedulerLimitTargetFpsTo2402", serde_json::json!("False")),
                                ],
                                true,
                            );
                        }
                        if studio_preset_matches[2] && ui.button("Studio 165 FPS").clicked() {
                            self.insert_flag_presets_batch(
                                &[
                                    ("DFIntTaskSchedulerTargetFps", serde_json::json!(165)),
                                    ("FFlagTaskSchedulerLimitTargetFpsTo2402", serde_json::json!("False")),
                                ],
                                true,
                            );
                        }
                        if studio_preset_matches[3] && ui.button("Studio 144 FPS").clicked() {
                            self.insert_flag_presets_batch(
                                &[
                                    ("DFIntTaskSchedulerTargetFps", serde_json::json!(144)),
                                    ("FFlagTaskSchedulerLimitTargetFpsTo2402", serde_json::json!("False")),
                                ],
                                true,
                            );
                        }
                        if studio_preset_matches[4] && ui.button("Studio 60 FPS").clicked() {
                            self.insert_flag_preset("DFIntTaskSchedulerTargetFps", serde_json::json!(60));
                        }
                        if studio_preset_matches[5] && ui.button("Direct3D 11 Viewport").clicked() {
                            self.insert_flag_presets_batch(
                                &[
                                    ("FFlagDebugGraphicsPreferD3D11", serde_json::json!("True")),
                                    ("FFlagDebugGraphicsPreferVulkan", serde_json::json!("False")),
                                ],
                                true,
                            );
                        }
                        if studio_preset_matches[6] && ui.button("Vulkan Viewport").clicked() {
                            self.insert_flag_presets_batch(
                                &[
                                    ("FFlagDebugGraphicsPreferVulkan", serde_json::json!("True")),
                                    ("FFlagDebugGraphicsPreferD3D11", serde_json::json!("False")),
                                ],
                                true,
                            );
                        }
                        if studio_preset_matches[7] && ui.button("+ Fast GPU Light Baking").clicked() {
                            self.insert_flag_preset("FFlagFastGPULightBaking", serde_json::json!("True"));
                        }
                        if studio_preset_matches[8] && ui.button("+ Collision Hulls").clicked() {
                            self.insert_flag_presets_batch(
                                &[
                                    ("FFlagDebugDisplayUnthemedCollisionGeometry", serde_json::json!("True")),
                                    ("FFlagDebugPhysicsShowCollisionGeometry", serde_json::json!("True")),
                                ],
                                true,
                            );
                        }
                        if studio_preset_matches[9] && ui.button("+ Wireframe Viewport").clicked() {
                            self.insert_flag_preset("FFlagDebugRenderingSetWireframe", serde_json::json!("True"));
                        }
                        if studio_preset_matches[10]
                            && ui
                                .button("Sync Player FPS & Renderer -> Studio")
                                .on_hover_text("Copy your current Roblox Player FPS limit and graphics engine setting into Studio")
                                .clicked()
                        {
                            let mut batch: Vec<(&str, serde_json::Value)> = vec![
                                ("DFIntTaskSchedulerTargetFps", serde_json::json!(self.config.target_fps)),
                            ];
                            if self.config.target_fps > 240 {
                                batch.push(("FFlagTaskSchedulerLimitTargetFpsTo2402", serde_json::json!("False")));
                            }
                            match self.config.rendering_api {
                                crate::config::RenderingApi::Direct3D11 => {
                                    batch.push(("FFlagDebugGraphicsPreferD3D11", serde_json::json!("True")));
                                    batch.push(("FFlagDebugGraphicsPreferVulkan", serde_json::json!("False")));
                                }
                                crate::config::RenderingApi::Vulkan => {
                                    batch.push(("FFlagDebugGraphicsPreferVulkan", serde_json::json!("True")));
                                    batch.push(("FFlagDebugGraphicsPreferD3D11", serde_json::json!("False")));
                                }
                                crate::config::RenderingApi::Direct3D10 => {
                                    batch.push(("FFlagDebugGraphicsPreferD3D11FL10", serde_json::json!("True")));
                                    batch.push(("FFlagDebugGraphicsPreferVulkan", serde_json::json!("False")));
                                }
                                crate::config::RenderingApi::Automatic => {}
                            }
                            self.insert_flag_presets_batch(&batch, true);
                        }
                        if studio_preset_matches[11] && ui.button("Clear Studio Overrides").clicked() {
                            self.reset_to_presets();
                            self.status_msg = Some(("Cleared custom Roblox Studio FastFlag overrides.".to_string(), false, Instant::now()));
                        }
                    });
                }
                ui.add_space(4.0);
                ui.weak("Roblox Player preset cards [Section 1..5] are hidden while editing Studio so Studio flags never modify Roblox Player flags.");
            });
            ui.add_space(10.0);
        }

        let mut fps_slider_drag_stopped = false;
        let show_visual_sections = !self.editing_studio_flags && (has_search || !self.flags_collapse_visual_presets);
        if show_visual_sections {
        if has_search && visual_sections_match_count == 0 {
            crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
                ui.colored_label(
                    egui::Color32::from_rgb(255, 195, 110),
                    format!("No visual toggles or sections match '{}'.", query_snapshot),
                );
            });
            ui.add_space(10.0);
        }

        let ui_lang = crate::ui::i18n::effective_language(&self.config);

        if sec1_match {
        let sec1_resp = crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            crate::ui::icons::icon_heading(
                ui,
                &theme_palette,
                crate::ui::icons::UiIcon::Lightning,
                crate::ui::i18n::tr_str(
                    ui_lang,
                    "Framerate Limiter & Display Refresh Rate (FPS)",
                ),
            );
            if sec1_presets_match {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("0 FPS").clicked() { self.config.target_fps = 0; }
                    if ui.button("60 FPS").clicked() { self.config.target_fps = 60; }
                    if ui.button("144 FPS").clicked() { self.config.target_fps = 144; }
                    if ui.button("165 FPS").clicked() { self.config.target_fps = 165; }
                    if ui.button("180 FPS").clicked() { self.config.target_fps = 180; }
                    if ui.button("240 FPS").clicked() { self.config.target_fps = 240; }
                    if ui.button("360 FPS").clicked() { self.config.target_fps = 360; }
                    if ui.button("Uncapped (9999)").clicked() { self.config.target_fps = crate::config::UNLIMITED_FPS; }
                });
            }

            if sec1_monitors_match {
                ui.add_space(6.0);
                ui.label(egui::RichText::new("Auto-Detect Display Refresh Rate:").strong().size(12.0));
                let mut monitor_click = None;
                ui.horizontal_wrapped(|ui| {
                    for m in &self.cached_monitors {
                        let is_active = self.config.target_fps == m.refresh_rate;
                        let icon = if m.is_primary { "[Primary]" } else { "[Secondary]" };
                        let tag = if m.is_primary { " (Primary)" } else { "" };
                        let label = format!("{} {} Hz | Display {}{}", icon, m.refresh_rate, m.index, tag);
                        let btn = egui::Button::new(
                            egui::RichText::new(label)
                                .color(if is_active { egui::Color32::from_rgb(0, 210, 255) } else { egui::Color32::from_rgb(220, 225, 240) })
                        );
                        if ui.add(btn).clicked() {
                            monitor_click = Some((m.refresh_rate, m.label.clone()));
                        }
                        let doubled = (m.refresh_rate * 2).min(crate::config::UNLIMITED_FPS);
                        if ui
                            .small_button(format!("[2x = {} FPS]", doubled))
                            .on_hover_text(format!("Set Target FPS to 2x monitor refresh ({} FPS)", doubled))
                            .clicked()
                        {
                            monitor_click = Some((doubled, format!("{} (2x)", m.label)));
                        }
                    }
                });
                if let Some((rate, label)) = monitor_click {
                    self.config.target_fps = rate;
                    self.status_msg = Some((
                        format!("Target FPS set to {} Hz ({})", rate, label),
                        false,
                        Instant::now(),
                    ));
                }
            }

            if sec1_slider_match {
                ui.add_space(8.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("Target FPS (0-500, rightmost = Uncapped)")
                            .size(12.0)
                            .strong(),
                    )
                    .wrap(),
                );
                let slider_track_w = (ui.available_width() - 120.0).clamp(110.0, 260.0);
                let target_fps_ref = &mut self.config.target_fps;
                let slider_resp = ui
                    .scope(|ui| {
                        ui.spacing_mut().slider_width = slider_track_w;
                        ui.add(
                            egui::Slider::from_get_set(
                                (Self::FPS_SLIDER_MIN as f64)..=Self::FPS_SLIDER_UNCAPPED_POS,
                                |new_pos| {
                                    if let Some(pos) = new_pos {
                                        *target_fps_ref = Self::slider_pos_to_fps(pos);
                                    }
                                    Self::fps_to_slider_pos(*target_fps_ref)
                                },
                            )
                            .step_by(1.0)
                            .custom_formatter(|pos, _| {
                                if pos >= (Self::FPS_SLIDER_MAX_FINITE as f64) + 0.5 {
                                    "Uncapped (9999)".to_string()
                                } else {
                                    format!("{} FPS", Self::slider_pos_to_fps(pos))
                                }
                            })
                            .custom_parser(Self::parse_fps_slider_text),
                        )
                    })
                    .inner;
                if self.config.target_fps == 0 {
                    ui.colored_label(
                        egui::Color32::from_rgb(245, 180, 60),
                        "Warning: 0 FPS hangs Roblox startup solid white (LuaApp freeze). Native XML cap is clamped to 1 FPS on launch.",
                    );
                }
                let changed_during_drag = slider_resp.changed();
                let is_dragging = slider_resp.dragged();
                if self.fps_slider_dragging && !is_dragging {
                    fps_slider_drag_stopped = true;
                }
                self.fps_slider_dragging = is_dragging;
                if slider_resp.drag_stopped() {
                    fps_slider_drag_stopped = true;
                }
                if slider_resp.lost_focus() && changed_during_drag {
                    fps_slider_drag_stopped = true;
                }
            }
        });
        if self.flags_pending_section_scroll == Some(1) {
            ui.scroll_to_rect(sec1_resp.response.rect, Some(egui::Align::TOP));
            self.flags_pending_section_scroll = None;
        }
        ui.add_space(10.0);
        }

        if sec2_match {
        let sec2_resp = crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            crate::ui::icons::icon_heading(
                ui,
                &theme_palette,
                crate::ui::icons::UiIcon::Eye,
                crate::ui::i18n::tr_str(ui_lang, "Graphics Rendering API & Lighting Engine"),
            );
            if sec2_render_match {
                ui.add_space(4.0);
                self.render_gpu_recommendation_strip(ui, &theme_palette, ui_lang, true);
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(crate::ui::i18n::tr_str(
                        ui_lang,
                        "Graphics Rendering Backend:",
                    ))
                    .size(12.0)
                    .strong(),
                );
                let backend_rows: [(RenderingApi, &str, Option<&str>); 4] = [
                    (RenderingApi::Automatic, "Automatic (Roblox Default)", None),
                    (
                        RenderingApi::Direct3D11,
                        "Direct3D 11 (Recommended for Stability)",
                        None,
                    ),
                    (
                        RenderingApi::Direct3D10,
                        "Direct3D 10 (Legacy Compatibility)",
                        None,
                    ),
                    (
                        RenderingApi::Vulkan,
                        "Vulkan (High Throughput)",
                        Some("High peak throughput, but Roblox's Vulkan backend can stall white after long unfocus/minimize (OxideStrap watcher auto-recovers swapchains). Switch to Direct3D 11 for maximum stability."),
                    ),
                ];
                for (api_val, api_label, hover_opt) in backend_rows {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (icon_rect, _) =
                            ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                        if ui.is_rect_visible(icon_rect) {
                            crate::ui::icons::paint_ui_icon(
                                ui.painter(),
                                icon_rect,
                                crate::ui::icons::icon_for_rendering_api(&api_val),
                                crate::ui::icons::color_for_rendering_api(&api_val, &theme_palette),
                            );
                        }
                        let resp =
                            ui.radio_value(&mut self.config.rendering_api, api_val, api_label);
                        if let Some(hover) = hover_opt {
                            resp.on_hover_text(hover);
                        }
                    });
                }
                if self.config.rendering_api == RenderingApi::Vulkan {
                    ui.colored_label(
                        egui::Color32::from_rgb(245, 180, 60),
                        "Note: Vulkan can turn solid white after minimize/long unfocus; OxideStrap auto-recovers active windows, or switch to Direct3D 11 for best stability.",
                    );
                }
            }

            if sec2_lighting_match {
                if sec2_render_match {
                    ui.add_space(6.0);
                    ui.separator();
                }
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Lighting Engine Technology:").size(12.0).strong());
                ui.radio_value(&mut self.config.lighting_technology, LightingTech::Default, "Default (Experience defined)");
                ui.radio_value(&mut self.config.lighting_technology, LightingTech::FutureIsBright, "Future is Bright (Phase 3)");
                ui.radio_value(&mut self.config.lighting_technology, LightingTech::ShadowMap, "ShadowMap");
                ui.radio_value(&mut self.config.lighting_technology, LightingTech::Voxel, "Voxel (Legacy / Performance)");
            }
        });
        if self.flags_pending_section_scroll == Some(2) {
            ui.scroll_to_rect(sec2_resp.response.rect, Some(egui::Align::TOP));
            self.flags_pending_section_scroll = None;
        }
        ui.add_space(10.0);
        }

        if sec3_match {
        let sec3_resp = crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            crate::ui::icons::icon_heading(
                ui,
                &theme_palette,
                crate::ui::icons::UiIcon::Layers,
                crate::ui::i18n::tr_str(ui_lang, "Performance, Textures & Anti-Aliasing"),
            );
            if sec3_texture_match {
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Texture Quality Override:").size(12.0).strong());
                ui.horizontal_wrapped(|ui| {
                    ui.radio_value(&mut self.config.texture_quality, TextureQuality::Default, "Automatic / In-Game Slider");
                    ui.radio_value(&mut self.config.texture_quality, TextureQuality::Low, "Low (Max FPS)");
                    ui.radio_value(&mut self.config.texture_quality, TextureQuality::Medium, "Medium (Balanced)");
                    ui.radio_value(&mut self.config.texture_quality, TextureQuality::High, "High (Ultra Detail)");
                });
            }

            if sec3_msaa_match {
                ui.add_space(6.0);
                ui.label(egui::RichText::new("MSAA Anti-Aliasing Quality:").size(12.0).strong());
                ui.horizontal_wrapped(|ui| {
                    ui.radio_value(&mut self.config.msaa_antialiasing, MsaaLevel::Default, "Automatic");
                    ui.radio_value(&mut self.config.msaa_antialiasing, MsaaLevel::Off, "Off (0x - Maximum FPS)");
                    ui.radio_value(&mut self.config.msaa_antialiasing, MsaaLevel::X2, "2x MSAA");
                    ui.radio_value(&mut self.config.msaa_antialiasing, MsaaLevel::X4, "4x MSAA");
                });
            }

            if sec3_postfx_match || sec3_grass_match {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if sec3_postfx_match {
                        ui.checkbox(&mut self.config.disable_post_fx, "Disable Post-Processing (Bloom / Blur / SunRays)")
                            .on_hover_text("Bypasses intensive post-processing shader passes for pure visual clarity and higher framerates");
                        if sec3_grass_match {
                            ui.add_space(12.0);
                        }
                    }
                    if sec3_grass_match {
                        ui.checkbox(&mut self.config.disable_terrain_grass, "Disable 3D Terrain Grass")
                            .on_hover_text("Removes procedural 3D grass geometry on terrain surfaces to boost framerate");
                    }
                });
            }
        });
        if self.flags_pending_section_scroll == Some(3) {
            ui.scroll_to_rect(sec3_resp.response.rect, Some(egui::Align::TOP));
            self.flags_pending_section_scroll = None;
        }
        ui.add_space(10.0);
        }

        if sec4_match {
        let sec4_resp = crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            crate::ui::icons::icon_heading(
                ui,
                &theme_palette,
                crate::ui::icons::UiIcon::Wifi,
                crate::ui::i18n::tr_str(
                    ui_lang,
                    "Player-Favored Engine, Replication & Latency Tuning (1-Click)",
                ),
            );
            ui.add_space(4.0);

            // Simple One-Click Player-Favored Engine & Network Boosters (100% Real Roblox C++ Engine Tweaks)
            if sec4_boosters_match {
            crate::ui::style::StyleManager::inset_frame(&theme_palette).show(ui, |ui| {
                    let active_boost = if self.editing_studio_flags {
                        self.player_flags_stash
                            .as_ref()
                            .and_then(|(txt, _, _)| FastFlagManager::detect_active_network_boost(txt))
                    } else {
                        self.ensure_flags_metadata_cache();
                        self.flags_cached_network_boost
                    }
                    .or_else(|| {
                        self.config
                            .active_network_boost
                            .as_deref()
                            .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key)
                    });

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(crate::ui::i18n::tr_str(
                                ui_lang,
                                "Player-Favored 1-Click Roblox Engine & Response Boosters (Zero Fake Flags):",
                            ))
                            .strong()
                            .size(12.0)
                            .color(theme_palette.accent_primary),
                        );
                        if let Some(profile) = active_boost {
                            let badge_label = match profile {
                                crate::fastflags::manager::NetworkBoostProfile::CompetitiveHitReg => {
                                    "Active: Competitive Hit-Reg & Low Latency (18 Tweaks)"
                                }
                                crate::fastflags::manager::NetworkBoostProfile::MaxResponsiveness => {
                                    "Active: Max Responsiveness & Zero Delay (28 Tweaks)"
                                }
                                crate::fastflags::manager::NetworkBoostProfile::SmoothAntiJitter => {
                                    "Active: Smooth Anti-Jitter & Frame Pacing (16 Tweaks)"
                                }
                                crate::fastflags::manager::NetworkBoostProfile::VanillaDefault => {
                                    "Active: Vanilla Default"
                                }
                            };
                            ui.colored_label(
                                egui::Color32::from_rgb(80, 235, 145),
                                egui::RichText::new(badge_label).size(11.0).strong(),
                            );
                        }
                    });
                    ui.label(
                        egui::RichText::new("100% genuine, binary-verified Roblox C++ Engine flags + GlobalBasicSettings_13.xml Performance Mode + DirectX 11 Independent Flip + Windows 11 HighQoS P-core & 1.0ms kernel timer tuning. Saves immediately on click.")
                            .size(11.0)
                            .weak(),
                    );
                    ui.add_space(6.0);

                    let mut chosen_boost: Option<crate::fastflags::manager::NetworkBoostProfile> = None;
                    ui.horizontal_wrapped(|ui| {
                        use crate::ui::icons::{icon_button_colored, UiIcon};
                        let is_comp = active_boost == Some(crate::fastflags::manager::NetworkBoostProfile::CompetitiveHitReg);
                        let comp_col = if is_comp {
                            egui::Color32::from_rgb(90, 240, 160)
                        } else {
                            theme_palette.text_primary
                        };
                        if icon_button_colored(
                            ui,
                            UiIcon::Lightning,
                            if is_comp { comp_col } else { theme_palette.accent_primary },
                            "Competitive Hit-Reg & Low Latency (18 Engine Tweaks)",
                            comp_col,
                        )
                        .on_hover_text("Applies 18 binary-verified Roblox C++ Engine tweaks: 60 Hz physics send, 10x physics & 5x RemoteEvent bandwidth ceiling, 1396 MTU, 10ms RakNet socket poll, fast NAK loss recovery, warm worker pool, and telemetry backoff. Preserves your Rendering API (Vulkan / D3D11) and full in-game Graphics Quality (1-10)!")
                        .clicked()
                        {
                            chosen_boost = Some(crate::fastflags::manager::NetworkBoostProfile::CompetitiveHitReg);
                        }

                        let is_max = active_boost == Some(crate::fastflags::manager::NetworkBoostProfile::MaxResponsiveness);
                        let max_col = if is_max {
                            theme_palette.accent_primary
                        } else {
                            theme_palette.text_primary
                        };
                        if icon_button_colored(
                            ui,
                            UiIcon::Sparkles,
                            theme_palette.accent_primary,
                            "Max Responsiveness & Zero Delay (28 Engine Tweaks)",
                            max_col,
                        )
                        .on_hover_text("Applies 28 maximum-response Roblox C++ Engine tweaks: 60 Hz physics & DataSender tick, 20x sender bandwidth uplift, 1ms RakNet recvfrom & loop poll, 5ms NAK recovery, 512-slot resend ring, 8-thread parallel packet cache, zero packet backlog, warm scheduler threads, telemetry suppression, plus HighQoS P-core & 1.0ms timer. Strictly preserves Vulkan / D3D11 and 100% max in-game Graphics Quality!")
                        .clicked()
                        {
                            chosen_boost = Some(crate::fastflags::manager::NetworkBoostProfile::MaxResponsiveness);
                        }

                        let is_smooth = active_boost == Some(crate::fastflags::manager::NetworkBoostProfile::SmoothAntiJitter);
                        let smooth_col = if is_smooth {
                            egui::Color32::from_rgb(255, 210, 95)
                        } else {
                            theme_palette.text_primary
                        };
                        if icon_button_colored(
                            ui,
                            UiIcon::Wifi,
                            if is_smooth { smooth_col } else { theme_palette.accent_secondary },
                            "Smooth Anti-Jitter & Frame Pacing (16 Engine Tweaks)",
                            smooth_col,
                        )
                        .on_hover_text("Applies 16 anti-stutter & Wi-Fi stabilization Roblox C++ Engine tweaks: 1000 MB replication stream buffer, 15-step packet burst absorption, 50% healthy packet cushion, and RakNet clock-drift lock. Preserves your Rendering API (Vulkan / D3D11) and full in-game Graphics Quality!")
                        .clicked()
                        {
                            chosen_boost = Some(crate::fastflags::manager::NetworkBoostProfile::SmoothAntiJitter);
                        }

                        if icon_button_colored(
                            ui,
                            UiIcon::Refresh,
                            theme_palette.text_muted,
                            "Reset to Vanilla Engine",
                            theme_palette.text_primary,
                        )
                        .on_hover_text("Removes all 1-click engine & network booster flags, scrubs any legacy fake flags, and restores default Roblox replication behavior while keeping your Rendering API and FPS settings.")
                        .clicked()
                        {
                            chosen_boost = Some(crate::fastflags::manager::NetworkBoostProfile::VanillaDefault);
                        }
                    });

                    if let Some(profile) = chosen_boost {
                        if self.editing_studio_flags {
                            self.switch_fastflags_profile_target(false);
                        }
                        match FastFlagManager::apply_network_boost_profile(&self.flags_editor_text, &mut self.config, profile) {
                            Ok((updated_json, count)) => {
                                applied_one_click_boost = true;
                                self.record_active_flags_mutation(updated_json);
                                self.flags_syntax_error = None;
                                if profile != crate::fastflags::manager::NetworkBoostProfile::VanillaDefault {
                                    self.flags_highlighted_keys.clear();
                                    self.trigger_flags_highlight(
                                        vec![
                                            "DFIntS2PhysicsSenderRate".to_string(),
                                            "DFIntPhysicsSenderMaxBandwidthBps".to_string(),
                                            "DFIntDataSenderMaxBandwidthBps".to_string(),
                                            "DFIntConnectionMTUSize".to_string(),
                                            "DFIntWaitOnRecvFromLoopEndedMS".to_string(),
                                            "DFIntMaxAcceptableUpdateDelay".to_string(),
                                            "DFIntLargePacketQueueSizeCutoffMB".to_string(),
                                            "FIntTaskSchedulerThreadMin".to_string(),
                                        ],
                                        true,
                                    );
                                }

                                // Always persist explicit 1-Click Booster selection immediately to ClientAppSettings.json,
                                // GlobalBasicSettings_13.xml (when Roblox is idle), and config.json so closing OxideStrap never loses it.
                                let mut preserved_config = self.config.clone();
                                if let Ok((_, target_path)) = self.save_active_editor_flags() {
                                    preserved_config.custom_flags = self.config.custom_flags.clone();
                                    self.config = preserved_config;
                                    self.flags_disk_path = Some(target_path);
                                    self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                                }
                                let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_fps(self.config.target_fps);
                                if !self.cached_roblox_running {
                                    let active_opt = profile
                                        .as_config_key()
                                        .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key);
                                    let _ = FastFlagManager::apply_engine_xml_boost_profile_for_target_xml_only(
                                        self.config.target_fps,
                                        active_opt,
                                        false,
                                    );
                                }
                                self.save_config_checked();
                                self.refresh_flags_disk_timestamp();

                                let msg = match profile {
                                    crate::fastflags::manager::NetworkBoostProfile::CompetitiveHitReg => {
                                        format!("Saved Competitive Hit-Reg & Low Latency ({} real Roblox Engine tweaks - Rendering API & Graphics preserved)!", count)
                                    }
                                    crate::fastflags::manager::NetworkBoostProfile::MaxResponsiveness => {
                                        format!("Saved Max Responsiveness & Zero Delay ({} real Roblox Engine tweaks - Rendering API & Graphics preserved)!", count)
                                    }
                                    crate::fastflags::manager::NetworkBoostProfile::SmoothAntiJitter => {
                                        format!("Saved Smooth Anti-Jitter & Frame Pacing ({} real Roblox Engine tweaks - Rendering API & Graphics preserved)!", count)
                                    }
                                    crate::fastflags::manager::NetworkBoostProfile::VanillaDefault => {
                                        "Saved & reset engine/network booster tweaks to Vanilla Default.".to_string()
                                    }
                                };
                                self.status_msg = Some((msg, false, Instant::now()));
                            }
                            Err(e) => {
                                self.status_msg = Some((e, true, Instant::now()));
                            }
                        }
                    }
                });
            }

            if sec4_physics_match || sec4_rep_match || sec4_buffer_match {
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Advanced Manual Engine & Replication Overrides:").size(12.0).strong());
            }
            if sec4_physics_match {
                ui.label(egui::RichText::new("Physics Send Tick Rate (DFIntS2PhysicsSenderRate):").size(11.5).strong());
                ui.horizontal_wrapped(|ui| {
                    ui.radio_value(&mut self.config.physics_send_rate, PhysicsSendRate::Default, "Automatic (Dynamic 20-60 Hz)");
                    ui.radio_value(&mut self.config.physics_send_rate, PhysicsSendRate::Hz30, "30 Hz (Conserve Bandwidth)");
                    ui.radio_value(&mut self.config.physics_send_rate, PhysicsSendRate::Hz60, "60 Hz (Ultra-Responsive)");
                });
            }

            if sec4_rep_match {
                ui.add_space(6.0);
                ui.label(egui::RichText::new("Replication Update Delay & Packet Coalescing (DFIntMaxAcceptableUpdateDelay):").size(11.5).strong());
                ui.horizontal_wrapped(|ui| {
                    ui.radio_value(&mut self.config.network_prediction_mode, NetworkPredictionMode::Default, "Default (Engine Adaptive)");
                    ui.radio_value(&mut self.config.network_prediction_mode, NetworkPredictionMode::LowLatency, "Ultra-Low Delay (1-Tick / 1ms Coalesce)");
                    ui.radio_value(&mut self.config.network_prediction_mode, NetworkPredictionMode::HighSmoothing, "Anti-Jitter Buffer (8-Tick / 4ms Coalesce)");
                });
            }

            if sec4_buffer_match {
                ui.add_space(6.0);
                ui.checkbox(&mut self.config.high_throughput_packets, "High-Throughput Replication Stream Buffer (1000 MB Queue Cutoff)")
                    .on_hover_text("Sets DFIntLargePacketQueueSizeCutoffMB=1000 to prevent packet drops or stalls during heavy map/asset replication bursts");
            }
        });
        if self.flags_pending_section_scroll == Some(4) {
            ui.scroll_to_rect(sec4_resp.response.rect, Some(egui::Align::TOP));
            self.flags_pending_section_scroll = None;
        }
        ui.add_space(10.0);
        }

        if sec5_match {
        let sec5_resp = crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            crate::ui::icons::icon_heading(
                ui,
                &theme_palette,
                crate::ui::icons::UiIcon::Shield,
                crate::ui::i18n::tr_str(ui_lang, "Interface & Avatar Tuning"),
            );
            ui.add_space(4.0);

            if sec5_menu_match {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("In-Game Menu Style:").size(12.0).strong());
                    ui.label(egui::RichText::new("(Roblox Enforces Chrome UI)").size(11.0).color(egui::Color32::from_rgb(220, 160, 40)))
                        .on_hover_text("Roblox permanently removed the legacy 2020 menu codebase from the client binary in 2024. This FastFlag writes to ClientAppSettings.json, but modern Roblox ignores it and forces Chrome UI.");
                });
                ui.horizontal_wrapped(|ui| {
                    ui.radio_value(&mut self.config.menu_style, MenuStyle::Default, "Modern Chrome UI (Default)");
                    ui.radio_value(&mut self.config.menu_style, MenuStyle::Classic2020, "Classic 2020 Clean Topbar & Menu");
                });
            }

            if sec5_bubble_match || sec5_face_match {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if sec5_bubble_match {
                        ui.checkbox(&mut self.config.classic_bubble_chat, "Classic 2015-2020 Bubble Chat")
                            .on_hover_text("Writes FFlagEnableBubbleChatFromChatService. Note: Experiences using TextChatService ignore this setting, as modern chat is governed server-side.");
                        if sec5_face_match {
                            ui.add_space(12.0);
                        }
                    }
                    if sec5_face_match {
                        ui.checkbox(&mut self.config.disable_facial_animation, "Disable Dynamic Head & Face Animations")
                            .on_hover_text("Freezes facial animations, clamps FACS LOD distance to 0, and sets DFFlagEnableDynamicHeadByDefault to False. Note: To replace the 3D head mesh with a 2D decal, equip a Classic Head in the Avatar Editor.");
                    }
                });
            }

            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("[Note] FastFlags write to ClientAppSettings.json, but modern Roblox ignores deprecated menu & chat flags; dynamic heads freeze at 0 LOD.")
                    .size(10.5)
                    .color(egui::Color32::from_rgb(140, 150, 165)),
            );
        });
        if self.flags_pending_section_scroll == Some(5) {
            ui.scroll_to_rect(sec5_resp.response.rect, Some(egui::Align::TOP));
            self.flags_pending_section_scroll = None;
        }
        }
        } // end if show_visual_sections

        // Detect live preset modifications and update editor text in real time (for Roblox Player profile)
        let cur_visual_snapshot = VisualTuningSnapshot::capture(&self.config);
        if !applied_one_click_boost && !suppress_preset_diff_sync && !self.editing_studio_flags && (cur_visual_snapshot != prev_config || fps_slider_drag_stopped) {
            if !self.fps_slider_dragging && (self.config.target_fps != prev_config.target_fps || fps_slider_drag_stopped) {
                self.apply_preset_update(crate::fastflags::manager::PresetUpdate::Fps(self.config.target_fps));
            }
            if self.config.rendering_api != prev_config.rendering_api {
                self.apply_preset_update(crate::fastflags::manager::PresetUpdate::Rendering(self.config.rendering_api.clone()));
            }
            if self.config.lighting_technology != prev_config.lighting_technology {
                self.apply_preset_update(crate::fastflags::manager::PresetUpdate::Lighting(self.config.lighting_technology.clone()));
            }
            if self.config.texture_quality != prev_config.texture_quality {
                self.apply_preset_update(crate::fastflags::manager::PresetUpdate::TextureQuality(self.config.texture_quality.clone()));
            }
            if self.config.msaa_antialiasing != prev_config.msaa_antialiasing {
                self.apply_preset_update(crate::fastflags::manager::PresetUpdate::Msaa(self.config.msaa_antialiasing.clone()));
            }
            if self.config.disable_post_fx != prev_config.disable_post_fx {
                self.apply_preset_update(crate::fastflags::manager::PresetUpdate::DisablePostFx(self.config.disable_post_fx));
            }
            if self.config.disable_terrain_grass != prev_config.disable_terrain_grass {
                self.apply_preset_update(crate::fastflags::manager::PresetUpdate::DisableGrass(self.config.disable_terrain_grass));
            }
            if self.config.menu_style != prev_config.menu_style {
                self.apply_preset_update(crate::fastflags::manager::PresetUpdate::MenuStyle(self.config.menu_style.clone()));
            }
            if self.config.classic_bubble_chat != prev_config.classic_bubble_chat {
                self.apply_preset_update(crate::fastflags::manager::PresetUpdate::ClassicBubbleChat(self.config.classic_bubble_chat));
            }
            if self.config.disable_facial_animation != prev_config.disable_facial_animation {
                self.apply_preset_update(crate::fastflags::manager::PresetUpdate::DisableFaceAnim(self.config.disable_facial_animation));
            }
            if self.config.physics_send_rate != prev_config.physics_send_rate {
                self.apply_preset_update(crate::fastflags::manager::PresetUpdate::PhysicsSendRate(self.config.physics_send_rate.clone()));
            }
            if self.config.network_prediction_mode != prev_config.network_prediction_mode {
                self.apply_preset_update(crate::fastflags::manager::PresetUpdate::NetworkPrediction(self.config.network_prediction_mode.clone()));
            }
            if self.config.high_throughput_packets != prev_config.high_throughput_packets {
                self.apply_preset_update(crate::fastflags::manager::PresetUpdate::HighThroughputPackets(self.config.high_throughput_packets));
            }
        }
        if applied_one_click_boost && self.config.auto_scroll_on_engine_boost {
            self.qol.perf_sub_tab = crate::ui::tabs::PerformanceSubTab::FastFlagsEditor;
        }
    }

    fn render_fastflags_code_editor(&mut self, ui: &mut egui::Ui) {
        use crate::fastflags::presets::{
            matches_search_terms, preset_matches_query, ENGINEERING_PRESETS,
        };

        let (query_snapshot, search_summary_rect_slot) = self.render_fastflags_unified_search_bar(ui);
        let has_search = !query_snapshot.is_empty();

        let quick_presets: &[(&str, &str, &[(&str, serde_json::Value)])] = &[
            ("+ FPS Counter", "Enables built-in debug FPS overlay", &[]),
            ("+ Disable PostFX", "Disables post-processing effects for maximum framerate and faster load", &[]),
            ("+ Fast GPU Light Baking", "Enables GPU acceleration for faster in-game light baking", &[]),
            ("+ Disable Bloom", "Disables bloom shader passes for faster rendering and scene load", &[]),
            ("+ High Quality Textures", "Forces high-resolution texture map scaling", &[]),
            ("+ Disable Shadows", "Completely removes dynamic lighting shadows for performance", &[]),
            ("+ Disable DPI Scale", "Prevents DPI re-scaling overhead on startup", &[]),
            ("+ Alt-Enter Borderless", "Optimizes Alt+Enter fullscreen handling", &[]),
        ];
        let quick_preset_flags: [&[(&str, &str)]; 8] = [
            &[("FFlagDebugDisplayFPS", "True")],
            &[("FFlagDisablePostFx", "True")],
            &[("FFlagFastGPULightBaking", "True")],
            &[("FFlagDisableBloom", "True")],
            &[("DFFlagTextureQualityOverrideEnabled", "True"), ("DFIntTextureQualityOverride", "3")],
            &[("FIntRenderShadowIntensity", "0")],
            &[("DFFlagDisableDPIScale", "True")],
            &[("FFlagHandleAltEnterFullscreenManually", "False")],
        ];
        let mut quick_matches: Vec<usize> = Vec::new();
        for (idx, ((label, tooltip, _), keys)) in quick_presets.iter().zip(quick_preset_flags.iter()).enumerate() {
            let mut fields: Vec<&str> = vec![label, tooltip];
            for (k, _) in *keys {
                fields.push(k);
            }
            if matches_search_terms(&query_snapshot, &fields) {
                quick_matches.push(idx);
            }
        }
        let eng_matches: Vec<&crate::fastflags::presets::EngineeringPreset> = ENGINEERING_PRESETS
            .iter()
            .filter(|p| preset_matches_query(p, &query_snapshot))
            .collect();
        let catalog_matches_count = {
            let flags_guard = self.online_flags.read().ok();
            if let Some(flags) = flags_guard.as_deref() {
                self.flags_filter_state.update_if_needed(
                    flags,
                    &self.flags_unified_search,
                    self.flags_selected_category,
                    self.flags_selected_scope,
                );
            }
            self.flags_filter_state.match_count()
        };

        if has_search || search_summary_rect_slot {
            ui.add_space(3.0);
            ui.colored_label(
                egui::Color32::from_rgb(135, 215, 255),
                format!(
                    "Matches: {} preset(s) | {} catalog flag(s)",
                    quick_matches.len() + eng_matches.len(),
                    catalog_matches_count
                ),
            );
        }

        ui.add_space(8.0);
        let _ = self.render_fastflags_profile_switcher(ui, false);
        ui.add_space(10.0);

        let ui_lang = crate::ui::i18n::effective_language(&self.config);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);

        // --- Live FastFlags Code Editor Section ---
        let editor_header_resp = ui.horizontal_wrapped(|ui| {
            crate::ui::icons::icon_heading(
                ui,
                &theme_palette,
                crate::ui::icons::UiIcon::CpuGpu,
                crate::ui::i18n::tr_str(ui_lang, "Live FastFlags Code Editor"),
            );
            let target_badge = if self.editing_studio_flags {
                "(Roblox Studio - studio_flags.json & Studio ClientAppSettings.json)"
            } else {
                "(Roblox Player - ClientAppSettings.json)"
            };
            let target_color = if self.editing_studio_flags {
                egui::Color32::from_rgb(255, 200, 85)
            } else {
                theme_palette.accent_primary
            };
            ui.label(
                egui::RichText::new(target_badge)
                    .color(target_color)
                    .size(13.0)
                    .strong(),
            );
        });
        if self.flags_pending_section_scroll == Some(6) {
            ui.scroll_to_rect(editor_header_resp.response.rect, Some(egui::Align::TOP));
            self.flags_pending_section_scroll = None;
        }
        ui.label(
            egui::RichText::new("Directly inspects and modifies ClientAppSettings.json. Format JSON automatically groups your flags into FPS, Network, Graphics, Lighting, Interface, and Custom sections while keeping 100% valid JSON for Roblox.")
                .weak()
                .size(11.5),
        );
        ui.add_space(8.0);

        // File location badge
        ui.horizontal_wrapped(|ui| {
            let path_display = if let Some(ref p) = self.flags_disk_path {
                p.to_string_lossy().to_string()
            } else {
                Paths::roblox_client_settings_file().to_string_lossy().to_string()
            };
            ui.label(egui::RichText::new("File Path:").strong().size(11.5));
            ui.monospace(
                egui::RichText::new(&path_display)
                    .size(11.0)
                    .color(egui::Color32::from_rgb(170, 195, 230)),
            );
            if ui.button("Open Folder").clicked() {
                if let Some(ref p) = self.flags_disk_path {
                    let folder = p.parent().unwrap_or(p);
                    let _ = open::that(folder);
                } else {
                    let _ = open::that(Paths::roblox_dir());
                }
            }
        });

        ui.add_space(6.0);

        // Validation & Syntax Status Banner (uses cached parsed map updated only when text edits)
        let is_modified = self.flags_editor_text != self.flags_editor_last_clean_text;
        self.ensure_flags_metadata_cache();
        let validation_result = self.flags_cached_parsed_map.clone();

        match &validation_result {
            Ok(map) => {
                self.flags_syntax_error = None;
                let badge_text = if is_modified {
                    format!("* Valid JSON ({} flags active) | Unsaved modifications", map.len())
                } else {
                    format!("Valid JSON ({} flags active) | Synchronized with ClientAppSettings.json", map.len())
                };
                let badge_color = if is_modified {
                    egui::Color32::from_rgb(255, 195, 75)
                } else {
                    egui::Color32::from_rgb(80, 230, 140)
                };
                ui.colored_label(badge_color, badge_text);
            }
            Err(e) => {
                self.flags_syntax_error = Some(e.to_string());
                ui.colored_label(
                    egui::Color32::from_rgb(255, 80, 80),
                    format!("JSON Syntax Error: {}", e),
                );
            }
        }

        ui.add_space(6.0);

        // Crash Doctor Diagnostic Analyzer (cached across frames)
        let diag = self.cached_crash_doctor_report();
        if !diag.is_healthy {
            crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let (warn_rect, _) =
                        ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    if ui.is_rect_visible(warn_rect) {
                        crate::ui::icons::paint_ui_icon(
                            ui.painter(),
                            warn_rect,
                            crate::ui::icons::UiIcon::Warning,
                            egui::Color32::from_rgb(255, 90, 90),
                        );
                    }
                    ui.label(
                        egui::RichText::new(crate::ui::i18n::tr_str(
                            ui_lang,
                            "Crash Doctor Alert:",
                        ))
                        .strong()
                        .color(egui::Color32::from_rgb(255, 90, 90)),
                    );
                    ui.colored_label(egui::Color32::from_rgb(255, 175, 75), format!("{} issue(s) detected that may cause Roblox crashes", diag.issues.len()));
                    if ui.small_button("Copy Diagnostic Report").on_hover_text("Copy sanitized environment & Crash Doctor diagnostics to clipboard").clicked() {
                        let report = self.build_sanitized_diagnostic_report();
                        ui.output_mut(|o| o.copied_text = report);
                        self.status_msg = Some(("Sanitized diagnostic report copied to clipboard!".to_string(), false, Instant::now()));
                    }
                    if ui.small_button("Open Crash Reports").on_hover_text("Open Developer Console -> Crash Reports to inspect saved Roblox/Studio crashes or report on GitHub").clicked() {
                        self.qol.dev_console_show_crash_reports = true;
                        self.current_tab = ActiveTab::DeveloperConsole;
                    }
                });
                for issue in &diag.issues {
                    ui.label(
                        egui::RichText::new(format!("  * {}: {}", issue.title, issue.description))
                            .size(11.0)
                            .color(egui::Color32::from_rgb(255, 185, 120)),
                    );
                }
            });
            ui.add_space(4.0);
        }

        // Action Toolbar
        let can_undo = self.can_undo_flags();
        let can_redo = self.can_redo_flags();
        let mut do_undo_btn = false;
        let mut do_redo_btn = false;
        ui.horizontal_wrapped(|ui| {
            let can_save = validation_result.is_ok();
            let save_target_name = if self.editing_studio_flags {
                "Save Studio FastFlags"
            } else {
                "Save to ClientAppSettings.json"
            };
            let save_btn_text = if is_modified {
                egui::RichText::new(format!("{} *", save_target_name))
                    .color(egui::Color32::from_rgb(255, 215, 0))
                    .strong()
            } else {
                egui::RichText::new(save_target_name).strong()
            };

            if ui.add_enabled(can_save, egui::Button::new(save_btn_text)).clicked() {
                match self.save_active_editor_flags() {
                    Ok((count, target_path)) => {
                        self.flags_disk_path = Some(target_path);
                        self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                        self.last_saved_config = self.config.clone();
                        self.flags_syntax_error = None;
                        self.refresh_flags_disk_timestamp();
                        let label = if self.editing_studio_flags {
                            format!("Saved {} flags to Roblox Studio profile!", count)
                        } else {
                            format!("Saved {} flags directly to Roblox Player ClientAppSettings.json!", count)
                        };
                        self.status_msg = Some((label, false, Instant::now()));
                    }
                    Err(e) => {
                        self.status_msg = Some((e, true, Instant::now()));
                    }
                }
            }

            if ui
                .add_enabled(can_undo, egui::Button::new("Undo (Ctrl+Z)"))
                .on_hover_text("Undo the last FastFlags JSON edit, preset, boost, format, or import")
                .clicked()
            {
                do_undo_btn = true;
            }
            if ui
                .add_enabled(can_redo, egui::Button::new("Redo (Ctrl+Y)"))
                .on_hover_text("Redo the previously undone FastFlags JSON change")
                .clicked()
            {
                do_redo_btn = true;
            }

            if ui.button("Format & Organize JSON").on_hover_text("Organize all flags into clean categorized sections (FPS, Network, Graphics, Lighting, UI, Debug/Custom) while keeping 100% valid JSON").clicked() {
                if let Ok(formatted) = FastFlagManager::format_json(&self.flags_editor_text) {
                    self.record_active_flags_mutation(formatted);
                    self.flags_syntax_error = None;
                    let sections = FastFlagManager::count_flags_by_section(&self.flags_editor_text);
                    let first_keys: Vec<String> = sections.iter().map(|(_, _, k)| k.clone()).collect();
                    self.trigger_flags_highlight(first_keys, false);
                    self.sync_and_autosave_live_editor();
                    self.status_msg = Some((
                        format!("Organized JSON into {} clean FastFlag section(s)!", sections.len()),
                        false,
                        Instant::now(),
                    ));
                }
            }

            if ui.button(egui::RichText::new("Auto-Repair / Safe Mode").strong())
                .on_hover_text("Scans for conflicting graphics flags, deprecated crash-inducing keys, and corrupt FPS targets, automatically resolving them while preserving custom FPS caps")
                .clicked()
            {
                let before_repair = self.flags_editor_text.clone();
                self.active_undo_history_mut().ensure_baseline(&before_repair);
                let (report, preserved_fps) = if self.editing_studio_flags {
                    let mut studio_cfg = self.config.clone();
                    let r = crate::launcher::crash_doctor::CrashDoctor::auto_repair(&mut studio_cfg, &mut self.flags_editor_text);
                    if let Ok(mut parsed) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(
                        &FastFlagManager::strip_json_comments(&self.flags_editor_text),
                    ) {
                        FastFlagManager::sanitize_studio_flags_map(&mut parsed);
                        self.flags_editor_text = FastFlagManager::format_flags_map_categorized(&parsed);
                    }
                    (r, studio_cfg.target_fps)
                } else {
                    let r = crate::launcher::crash_doctor::CrashDoctor::auto_repair(&mut self.config, &mut self.flags_editor_text);
                    let _ = self.config.save();
                    self.last_saved_config = self.config.clone();
                    (r, self.config.target_fps)
                };
                let repaired_text = self.flags_editor_text.clone();
                self.active_undo_history_mut().record(&repaired_text);
                if let Ok((_, target_path)) = self.save_active_editor_flags() {
                    self.flags_disk_path = Some(target_path);
                }
                self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                self.flags_syntax_error = None;
                self.refresh_flags_disk_timestamp();
                self.status_msg = Some((
                    format!("Crash Doctor: {} issue(s) repaired. Preserved FPS: {}", report.repaired_issues, preserved_fps),
                    false,
                    Instant::now(),
                ));
            }

            if ui.button("Import JSON File").on_hover_text("Preview diff and merge flags from an external ClientAppSettings.json file").clicked() {
                if let Some(path) = pick_json_file() {
                    self.begin_import_diff_preview(&path);
                }
            }

            if ui.button("Reload from Disk").clicked() {
                let (loaded_text, loaded_path) = if self.editing_studio_flags {
                    FastFlagManager::get_live_studio_flags_json(&self.config, None)
                } else {
                    FastFlagManager::get_live_flags_json(&self.config, None)
                };
                self.record_active_flags_mutation(loaded_text);
                self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                self.flags_disk_path = loaded_path;
                self.refresh_flags_disk_timestamp();
                self.flags_syntax_error = None;
                if !self.editing_studio_flags {
                    let cleaned = FastFlagManager::strip_json_comments(&self.flags_editor_text);
                    if let Ok(parsed) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&cleaned) {
                        FastFlagManager::sync_config_from_flags_map(&parsed, &mut self.config);
                    }
                }
                self.status_msg = Some(("Reloaded flags from disk.".to_string(), false, Instant::now()));
            }

            if ui.button("Reset to Presets").clicked() {
                self.reset_to_presets();
                self.status_msg = Some(("Reset editor to current UI presets.".to_string(), false, Instant::now()));
            }

            if ui.button("Copy JSON").on_hover_text("Copy stripped clean JSON (no // comments) to clipboard").clicked() {
                let clean = FastFlagManager::strip_json_comments(&self.flags_editor_text);
                ui.output_mut(|o| o.copied_text = clean);
                self.status_msg = Some(("Clean FastFlag JSON copied to clipboard!".to_string(), false, Instant::now()));
            }

            if ui.button("Export JSON...").on_hover_text("Export current FastFlags JSON to an external file").clicked() {
                if let Some(dest) = crate::ui::tabs::pick_file_dialog_with_default(
                    "Export ClientAppSettings.json",
                    "JSON Files (*.json)\0*.json\0All Files (*.*)\0*.*\0\0",
                    true,
                    "ClientAppSettings.json",
                    "json",
                ) {
                    let clean = FastFlagManager::strip_json_comments(&self.flags_editor_text);
                    match std::fs::write(&dest, clean) {
                        Ok(_) => {
                            self.status_msg = Some((format!("Exported FastFlags JSON to {}", dest.display()), false, Instant::now()));
                        }
                        Err(e) => {
                            self.status_msg = Some((format!("Export failed: {}", e), true, Instant::now()));
                        }
                    }
                }
            }
        });
        if do_undo_btn {
            self.perform_flags_undo(ui.ctx());
        } else if do_redo_btn {
            self.perform_flags_redo(ui.ctx());
        }

        ui.add_space(6.0);
        self.render_active_overrides_inspector(ui);
        ui.add_space(6.0);

        // Alt Multi-Line Selection Action Bar
        if let (Some(s), Some(e)) = (self.flags_alt_sel_start, self.flags_alt_sel_end) {
            let sel_min = s.min(e);
            let sel_max = s.max(e);
            let count = sel_max - sel_min + 1;
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    egui::Color32::from_rgb(0, 210, 255),
                    format!("Multi-Line Selection: Lines {}-{} ({} lines)", sel_min, sel_max, count),
                );
                if ui.button("Duplicate").on_hover_text("Duplicate selected lines").clicked() {
                    self.duplicate_lines(sel_min, sel_max);
                }
                if ui.button("Delete").on_hover_text("Delete selected lines").clicked() {
                    self.delete_lines(sel_min, sel_max);
                }
                if ui.button("// Toggle Comment").on_hover_text("Toggle // comment on selected lines").clicked() {
                    self.toggle_comment_lines(sel_min, sel_max);
                }
                if ui.button("Clear Selection").clicked() {
                    self.flags_alt_sel_start = None;
                    self.flags_alt_sel_end = None;
                }
            });
            ui.add_space(4.0);
        }

        // Quick Preset Flag Chips & Engineering Presets (filtered by Unified FastFlags Search)
        if has_search && quick_matches.is_empty() && eng_matches.is_empty() {
            ui.colored_label(
                egui::Color32::from_rgb(255, 195, 110),
                format!("No Quick or Engineering presets match '{}'.", query_snapshot),
            );
        } else {
            if !quick_matches.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Quick Presets:").size(11.0).weak());
                    let mut clicked_quick: Option<usize> = None;
                    for &idx in &quick_matches {
                        let (label, tooltip, _) = quick_presets[idx];
                        if ui.small_button(label).on_hover_text(tooltip).clicked() {
                            clicked_quick = Some(idx);
                        }
                    }
                    if let Some(idx) = clicked_quick {
                        let batch: Vec<(&str, serde_json::Value)> = quick_preset_flags[idx]
                            .iter()
                            .map(|(k, v_str)| {
                                let v = if let Ok(num) = v_str.parse::<i64>() {
                                    serde_json::json!(num)
                                } else {
                                    serde_json::json!(v_str)
                                };
                                (*k, v)
                            })
                            .collect();
                        self.insert_flag_presets_batch(&batch, true);
                    }
                });
                ui.add_space(3.0);
            }

            // Engineering & Scripter Presets (driven by crate::fastflags::presets::ENGINEERING_PRESETS)
            if !eng_matches.is_empty() {
                let parsed_editor_map = validation_result.as_ref().ok().map(|m| m.as_ref());
                let mut clicked_preset: Option<&crate::fastflags::presets::EngineeringPreset> = None;
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("Engineering Presets:")
                            .size(11.0)
                            .color(egui::Color32::from_rgb(0, 210, 255)),
                    );
                    for preset in &eng_matches {
                        let is_active = parsed_editor_map.map_or(false, |m| {
                            crate::fastflags::presets::is_preset_active_in_map(m, preset.id)
                        });
                        let btn_text = if is_active {
                            format!("+ {} [Active]", preset.name)
                        } else {
                            format!("+ {}", preset.name)
                        };
                        let btn = egui::Button::new(
                            egui::RichText::new(btn_text).size(11.0).color(if is_active {
                                egui::Color32::from_rgb(80, 240, 175)
                            } else {
                                egui::Color32::from_rgb(225, 232, 245)
                            }),
                        )
                        .small();
                        let hover = format!("[{}] {}", preset.category, preset.description);
                        if ui.add(btn).on_hover_text(hover).clicked() {
                            clicked_preset = Some(*preset);
                        }
                    }
                });
                if let Some(preset) = clicked_preset {
                    self.apply_engineering_preset(preset);
                }
            }
        }

        ui.add_space(6.0);

        // FastFlag Library & Autocompletion Section (uses Unified FastFlags Search above)
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("FastFlag Library & Autocomplete:").strong().size(11.5));
            let online_count = self.online_flags.read().map(|f| f.len()).unwrap_or(0);
            let toggle_label = if self.show_catalog_library {
                "[^] Hide Library".to_string()
            } else if online_count > 0 {
                format!("[v] Browse All Available Flags ({} Online)", online_count)
            } else {
                "[v] Browse All Available Flags (85+ Curated)".to_string()
            };
            if ui.button(toggle_label).clicked() {
                self.show_catalog_library = !self.show_catalog_library;
            }
        });

        // Category Filters
        ui.horizontal_wrapped(|ui| {
            let online_count = self.online_flags.read().map(|f| f.len()).unwrap_or(0);
            let is_all = self.flags_selected_category.is_none();
            let all_label = if online_count > 0 {
                format!("All Categories ({})", online_count)
            } else {
                "All Categories (85+)".to_string()
            };
            if ui.selectable_label(is_all, all_label).clicked() {
                self.flags_selected_category = None;
            }
            for cat in &[
                crate::fastflags::catalog::FlagCategory::Performance,
                crate::fastflags::catalog::FlagCategory::Graphics,
                crate::fastflags::catalog::FlagCategory::Lighting,
                crate::fastflags::catalog::FlagCategory::Network,
                crate::fastflags::catalog::FlagCategory::Audio,
                crate::fastflags::catalog::FlagCategory::Controls,
                crate::fastflags::catalog::FlagCategory::Debug,
            ] {
                let is_sel = self.flags_selected_category == Some(*cat);
                if ui.selectable_label(is_sel, cat.as_str()).clicked() {
                    self.flags_selected_category = if is_sel { None } else { Some(*cat) };
                }
            }
        });

        // Scope Filters & CDN Sync
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Scope:").strong());
            let is_all_scope = self.flags_selected_scope.is_none();
            if ui.selectable_label(is_all_scope, "All Scope").clicked() {
                self.flags_selected_scope = None;
            }
            for scope in &[
                crate::fastflags::catalog::FlagScope::Player,
                crate::fastflags::catalog::FlagScope::Studio,
                crate::fastflags::catalog::FlagScope::Shared,
            ] {
                let is_sel = self.flags_selected_scope == Some(*scope);
                if ui.selectable_label(is_sel, scope.as_str()).clicked() {
                    self.flags_selected_scope = if is_sel { None } else { Some(*scope) };
                }
            }

            ui.separator();
            let is_syncing = self.is_syncing_online_flags.load(std::sync::atomic::Ordering::SeqCst);
            let sync_text = if is_syncing { "Syncing CDN..." } else { "Refresh CDN Flags" };
            if ui.add_enabled(!is_syncing, egui::Button::new(sync_text))
                .on_hover_text("Fetch all 26,000+ FastFlags live from Roblox client & Studio settings CDN endpoints")
                .clicked()
            {
                self.sync_online_flags();
            }
        });

        let mut flag_to_add: Option<(String, serde_json::Value)> = None;

        // Full Catalog Library list (when toggled or searching)
        if self.show_catalog_library || has_search {
            let flags_guard = self.online_flags.read().ok();
            if let Some(flags) = flags_guard.as_deref() {
                self.flags_filter_state.update_if_needed(
                    flags,
                    &self.flags_unified_search,
                    self.flags_selected_category,
                    self.flags_selected_scope,
                );
                let total_matches = self.flags_filter_state.match_count();
                let header_title = format!(
                    "Catalog of All Available FastFlags (Showing {} of {} Flags)",
                    total_matches,
                    flags.len()
                );

                egui::CollapsingHeader::new(header_title)
                    .default_open(true)
                    .show(ui, |ui| {
                        if total_matches == 0 {
                            ui.colored_label(
                                egui::Color32::from_rgb(255, 195, 110),
                                format!(
                                    "No catalog FastFlags match '{}' (or current Category/Scope filter).",
                                    query_snapshot
                                ),
                            );
                        } else {
                            let row_height = 24.0;
                            egui::ScrollArea::vertical()
                                .max_height(240.0)
                                .auto_shrink([false; 2])
                                .drag_to_scroll(false)
                                .show_rows(ui, row_height, total_matches, |ui, row_range| {
                                    for row_idx in row_range {
                                        if let Some(flag_idx) = self.flags_filter_state.get_flag_index(row_idx) {
                                            if let Some(flag) = flags.get_view(flag_idx) {
                                                let row_avail = ui.available_width();
                                                let add_btn_w = 88.0_f32.min((row_avail * 0.35).max(64.0));
                                                let left_w = (row_avail - add_btn_w - 8.0).max(80.0);
                                                let hover_details = format!(
                                                    "{} [{}] [{}]\nDefault: {}\n{}",
                                                    flag.name,
                                                    flag.flag_type,
                                                    flag.scope.as_str(),
                                                    flag.default_val_str,
                                                    flag.description
                                                );
                                                ui.horizontal(|ui| {
                                                    let left_resp = ui.allocate_ui_with_layout(
                                                        egui::vec2(left_w, 18.0),
                                                        egui::Layout::left_to_right(egui::Align::Center),
                                                        |ui| {
                                                            ui.set_min_width(left_w);
                                                            ui.set_max_width(left_w);
                                                            ui.set_clip_rect(
                                                                ui.clip_rect().intersect(ui.max_rect()),
                                                            );
                                                            ui.add(
                                                                egui::Label::new(
                                                                    egui::RichText::new(flag.name)
                                                                        .color(crate::ui::highlighter::OneDarkPro::KEY)
                                                                        .strong(),
                                                                )
                                                                .truncate(),
                                                            );
                                                            ui.colored_label(
                                                                egui::Color32::from_rgb(86, 182, 194),
                                                                format!("[{}]", flag.flag_type),
                                                            );
                                                            let scope_color = match flag.scope {
                                                                crate::fastflags::catalog::FlagScope::Player => egui::Color32::from_rgb(97, 175, 239),
                                                                crate::fastflags::catalog::FlagScope::Studio => egui::Color32::from_rgb(224, 108, 117),
                                                                crate::fastflags::catalog::FlagScope::Shared => egui::Color32::from_rgb(152, 195, 121),
                                                            };
                                                            ui.colored_label(scope_color, format!("[{}]", flag.scope.as_str()));
                                                            ui.add(
                                                                egui::Label::new(
                                                                    egui::RichText::new(flag.description)
                                                                        .size(11.0)
                                                                        .weak(),
                                                                )
                                                                .truncate(),
                                                            );
                                                        },
                                                    );
                                                    left_resp
                                                        .response
                                                        .interact(egui::Sense::hover())
                                                        .on_hover_text(hover_details);
                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                        let btn_lbl = if add_btn_w < 78.0 {
                                                            "+ Add"
                                                        } else {
                                                            "+ Add Flag"
                                                        };
                                                        if ui
                                                            .add_sized([add_btn_w, 18.0], egui::Button::new(btn_lbl).small())
                                                            .clicked()
                                                        {
                                                            flag_to_add = Some((flag.name.to_string(), flag.parsed_default()));
                                                        }
                                                    });
                                                });
                                                ui.separator();
                                            }
                                        }
                                    }
                                });
                        }
                    });
                ui.add_space(4.0);
            }
        }

        if let Some((name, val)) = flag_to_add {
            self.append_flag_to_editor(&name, val);
        }

        let editor_id = self.flags_editor_id.unwrap_or_else(|| egui::Id::new("flags_main_code_editor"));
        let editor_has_focus = self.flags_editor_id.map_or_else(
            || ui.ctx().memory(|m| m.has_focus(editor_id)),
            |id| ui.ctx().memory(|m| m.has_focus(id)),
        );

        // Active Caret Token Detection for Floating Autocomplete (skipped completely when unfocused)
        let current_primary_cursor = self.flags_last_primary_cursor.unwrap_or(0);
        let autocomplete_context = if editor_has_focus && self.multi_cursors.is_empty() {
            self.get_autocomplete_context(current_primary_cursor)
        } else {
            None
        };

        let active_matches = if let Some(ref ctx) = autocomplete_context {
            match ctx {
                EditorTokenContext::Value { token, is_boolean, inside_quotes, .. } => {
                    if *is_boolean || *inside_quotes || token.is_empty() || token.starts_with('t') || token.starts_with('T') || token.starts_with('f') || token.starts_with('F') {
                        crate::fastflags::catalog::FlagCatalog::autocomplete_booleans(token)
                    } else {
                        Vec::new()
                    }
                }
                EditorTokenContext::Key { token, .. } => {
                    if token.is_empty() {
                        crate::fastflags::catalog::FlagCatalog::ALL_FLAGS.iter().take(10).collect::<Vec<_>>()
                    } else {
                        let prefix_matches = crate::fastflags::catalog::FlagCatalog::autocomplete_prefix(token, 10);
                        if prefix_matches.is_empty() && token.len() >= 2 {
                            crate::fastflags::catalog::FlagCatalog::search(token).into_iter().take(8).collect::<Vec<_>>()
                        } else {
                            prefix_matches
                        }
                    }
                }
            }
        } else {
            Vec::new()
        };

        // Multi-Cursor & Autocomplete input interceptor
        let mut text_inserts = Vec::new();
        let mut backspace_count = 0;
        let mut delete_count = 0;
        let mut move_left_count = 0;
        let mut move_right_count = 0;
        let mut move_up_count = 0;
        let mut move_down_count = 0;
        let mut move_home_count = 0;
        let mut move_end_count = 0;
        let mut cursor_duplicated = false;
        let mut escape_hit = false;
        let mut autocomplete_commit = false;
        let mut enter_pressed = false;
        let mut has_typing_input = false;
        let mut is_autocomplete_active = false;

        ui.ctx().input_mut(|i| {
            // Ctrl+Space explicitly summons autocomplete at the active caret; typing clears click suppression
            if editor_has_focus {
                let ctrl_space_hit = i.modifiers.ctrl
                    && i.events.iter().any(|e| {
                        matches!(e, egui::Event::Key { key: egui::Key::Space, pressed: true, .. })
                    });
                if ctrl_space_hit {
                    self.autocomplete_click_suppressed = false;
                    self.autocomplete_dismissed_token = None;
                    i.events.retain(|e| {
                        !matches!(e, egui::Event::Key { key: egui::Key::Space, pressed: true, .. })
                            && !matches!(e, egui::Event::Text(s) if s == " ")
                    });
                } else if !i.modifiers.ctrl && !i.modifiers.alt {
                    let typed_or_deleted = i.events.iter().any(|e| match e {
                        egui::Event::Text(s) => !s.is_empty(),
                        egui::Event::Paste(s) => !s.is_empty(),
                        egui::Event::Key {
                            key: egui::Key::Backspace | egui::Key::Delete,
                            pressed: true,
                            ..
                        } => true,
                        _ => false,
                    });
                    if typed_or_deleted {
                        self.autocomplete_click_suppressed = false;
                        has_typing_input = true;
                    }
                }
            }

            is_autocomplete_active = editor_has_focus
                && !self.autocomplete_click_suppressed
                && !active_matches.is_empty()
                && autocomplete_context.as_ref().map_or(false, |ctx| {
                    self.autocomplete_dismissed_token.as_deref() != Some(ctx.token())
                });

            // Keyboard shortcut for multi-cursor line duplication (Ctrl+Alt+Down / Shift+Alt+Down, Ctrl+Alt+Up / Shift+Alt+Up)
            if i.modifiers.alt && (i.modifiers.ctrl || i.modifiers.shift) {
                let down_hit = i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::ArrowDown, pressed: true, .. }));
                let up_hit = i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::ArrowUp, pressed: true, .. }));
                if down_hit {
                    if self.multi_cursors.is_empty() {
                        let base = self.flags_last_primary_cursor.unwrap_or(0);
                        self.multi_cursors.push(base);
                    }
                    crate::ui::multi_cursor::MultiCursorEngine::add_cursor_below(&self.flags_editor_text, &mut self.multi_cursors);
                    i.events.retain(|e| !matches!(e, egui::Event::Key { key: egui::Key::ArrowDown, pressed: true, .. }));
                    cursor_duplicated = true;
                    return;
                }
                if up_hit {
                    if self.multi_cursors.is_empty() {
                        let base = self.flags_last_primary_cursor.unwrap_or(0);
                        self.multi_cursors.push(base);
                    }
                    crate::ui::multi_cursor::MultiCursorEngine::add_cursor_above(&self.flags_editor_text, &mut self.multi_cursors);
                    i.events.retain(|e| !matches!(e, egui::Event::Key { key: egui::Key::ArrowUp, pressed: true, .. }));
                    cursor_duplicated = true;
                    return;
                }
            }

            // If autocomplete is active, intercept navigation / commit / dismiss keys
            if is_autocomplete_active {
                let mut retain = Vec::new();
                for ev in i.events.drain(..) {
                    match ev {
                        egui::Event::Key { key: egui::Key::ArrowDown, pressed: true, .. } => {
                            if !active_matches.is_empty() {
                                self.autocomplete_selected_index = (self.autocomplete_selected_index + 1) % active_matches.len();
                            }
                        }
                        egui::Event::Key { key: egui::Key::ArrowUp, pressed: true, .. } => {
                            if !active_matches.is_empty() {
                                self.autocomplete_selected_index = (self.autocomplete_selected_index + active_matches.len() - 1) % active_matches.len();
                            }
                        }
                        egui::Event::Key { key: egui::Key::Tab, pressed: true, .. }
                        | egui::Event::Key { key: egui::Key::Enter, pressed: true, .. } => {
                            autocomplete_commit = true;
                        }
                        egui::Event::Key { key: egui::Key::Escape, pressed: true, .. } => {
                            if let Some(ref ctx) = autocomplete_context {
                                self.autocomplete_dismissed_token = Some(ctx.token().to_string());
                            }
                        }
                        other => retain.push(other),
                    }
                }
                i.events = retain;
                return;
            }

            // If editor has focus and autocomplete is NOT active, cleanly handle Enter key
            if editor_has_focus && self.multi_cursors.is_empty() {
                let had_enter = i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, .. }));
                if had_enter {
                    i.events.retain(|e| !matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, .. }));
                    enter_pressed = true;
                }
            }

            // Multi-cursor input interceptor
            if !self.multi_cursors.is_empty() {
                let mut retain = Vec::new();
                for ev in i.events.drain(..) {
                    match ev {
                        egui::Event::Text(ref s) => {
                            text_inserts.push(s.clone());
                        }
                        egui::Event::Paste(ref s) => {
                            text_inserts.push(s.clone());
                        }
                        egui::Event::Key { key: egui::Key::Backspace, pressed: true, .. } => {
                            backspace_count += 1;
                        }
                        egui::Event::Key { key: egui::Key::Delete, pressed: true, .. } => {
                            delete_count += 1;
                        }
                        egui::Event::Key { key: egui::Key::Enter, pressed: true, .. } => {
                            text_inserts.push("\n  ".to_string());
                        }
                        egui::Event::Key { key: egui::Key::Tab, pressed: true, .. } => {
                            text_inserts.push("  ".to_string());
                        }
                        egui::Event::Key { key: egui::Key::ArrowLeft, pressed: true, .. } => {
                            move_left_count += 1;
                        }
                        egui::Event::Key { key: egui::Key::ArrowRight, pressed: true, .. } => {
                            move_right_count += 1;
                        }
                        egui::Event::Key { key: egui::Key::ArrowUp, pressed: true, .. } => {
                            move_up_count += 1;
                        }
                        egui::Event::Key { key: egui::Key::ArrowDown, pressed: true, .. } => {
                            move_down_count += 1;
                        }
                        egui::Event::Key { key: egui::Key::Home, pressed: true, .. } => {
                            move_home_count += 1;
                        }
                        egui::Event::Key { key: egui::Key::End, pressed: true, .. } => {
                            move_end_count += 1;
                        }
                        egui::Event::Key { key: egui::Key::Escape, pressed: true, .. } => {
                            escape_hit = true;
                        }
                        other => retain.push(other),
                    }
                }
                i.events = retain;
            }
        });

        if cursor_duplicated {
            self.flags_cursor_current_pos = None;
            self.flags_cursor_last_target = None;
            self.flags_cursor_last_move = Instant::now();
        }

        if autocomplete_commit {
            if let Some(ref ctx) = autocomplete_context {
                if !active_matches.is_empty() {
                    let sel_idx = self.autocomplete_selected_index.min(active_matches.len() - 1);
                    let flag = active_matches[sel_idx];
                    self.commit_autocomplete_suggestion(ui.ctx(), flag, ctx);
                }
            }
        }

        if enter_pressed {
            let pos = self.flags_last_primary_cursor.unwrap_or(self.flags_editor_text.chars().count()).min(self.flags_editor_text.chars().count());
            let chars: Vec<char> = self.flags_editor_text.chars().collect();
            let prefix: String = chars[..pos].iter().collect();
            let suffix: String = chars[pos..].iter().collect();
            self.record_active_flags_mutation(format!("{}\n  {}", prefix, suffix));
            let new_pos = pos + 3;
            self.flags_last_primary_cursor = Some(new_pos);
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), editor_id).unwrap_or_default();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(new_pos))));
            state.store(ui.ctx(), editor_id);
            self.autocomplete_dismissed_token = None;
            self.sync_and_autosave_live_editor();
        }

        if escape_hit {
            if let Some(&last_c) = self.multi_cursors.last() {
                self.flags_last_primary_cursor = Some(last_c);
                let mut state = egui::text_edit::TextEditState::load(ui.ctx(), editor_id).unwrap_or_default();
                state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(last_c))));
                state.store(ui.ctx(), editor_id);
            }
            self.multi_cursors.clear();
            self.flags_cursor_current_pos = None;
            self.flags_cursor_last_target = None;
            self.flags_cursor_last_move = Instant::now();
        } else {
            let has_mc_mutations = !text_inserts.is_empty() || backspace_count > 0 || delete_count > 0;
            let before_mc = if has_mc_mutations {
                Some(self.flags_editor_text.clone())
            } else {
                None
            };
            let mut changed = false;
            for text in text_inserts {
                crate::ui::multi_cursor::MultiCursorEngine::insert_text(
                    &mut self.flags_editor_text,
                    &mut self.multi_cursors,
                    &text,
                );
                changed = true;
            }
            for _ in 0..backspace_count {
                crate::ui::multi_cursor::MultiCursorEngine::backspace(
                    &mut self.flags_editor_text,
                    &mut self.multi_cursors,
                );
                changed = true;
            }
            for _ in 0..delete_count {
                crate::ui::multi_cursor::MultiCursorEngine::delete_forward(
                    &mut self.flags_editor_text,
                    &mut self.multi_cursors,
                );
                changed = true;
            }
            for _ in 0..move_left_count {
                crate::ui::multi_cursor::MultiCursorEngine::move_left(
                    self.flags_editor_text.chars().count(),
                    &mut self.multi_cursors,
                );
            }
            for _ in 0..move_right_count {
                crate::ui::multi_cursor::MultiCursorEngine::move_right(
                    self.flags_editor_text.chars().count(),
                    &mut self.multi_cursors,
                );
            }
            for _ in 0..move_up_count {
                crate::ui::multi_cursor::MultiCursorEngine::move_up(
                    &self.flags_editor_text,
                    &mut self.multi_cursors,
                );
            }
            for _ in 0..move_down_count {
                crate::ui::multi_cursor::MultiCursorEngine::move_down(
                    &self.flags_editor_text,
                    &mut self.multi_cursors,
                );
            }
            for _ in 0..move_home_count {
                crate::ui::multi_cursor::MultiCursorEngine::move_home(
                    &self.flags_editor_text,
                    &mut self.multi_cursors,
                );
            }
            for _ in 0..move_end_count {
                crate::ui::multi_cursor::MultiCursorEngine::move_end(
                    &self.flags_editor_text,
                    &mut self.multi_cursors,
                );
            }

            if changed || move_left_count > 0 || move_right_count > 0 || move_up_count > 0 || move_down_count > 0 || move_home_count > 0 || move_end_count > 0 {
                self.flags_cursor_last_move = Instant::now();
            }

            if changed {
                if let Some(ref before_str) = before_mc {
                    if self.flags_editor_text != *before_str {
                        let after_mc = self.flags_editor_text.clone();
                        self.active_undo_history_mut().ensure_baseline(before_str);
                        self.active_undo_history_mut().record(&after_mc);
                    }
                }
                self.sync_and_autosave_live_editor();
            }
        }

        // Organized JSON Section Breakdown Bar (Click any section pill to highlight & jump to those flags)
        self.ensure_flags_metadata_cache();
        let total_organized_flags: usize = self.flags_cached_section_counts.iter().map(|(_, c, _)| *c).sum();
        if total_organized_flags > 0 {
            let mut section_to_focus: Option<crate::fastflags::manager::FlagSection> = None;
            crate::ui::style::StyleManager::inset_frame(&theme_palette).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(format!("Organized JSON Sections ({} flags):", total_organized_flags))
                                .size(11.0)
                                .strong()
                                .color(egui::Color32::from_rgb(155, 195, 245)),
                        );
                        for (sec, count, _first_key) in &self.flags_cached_section_counts {
                            if *count == 0 {
                                continue;
                            }
                            let sec_color = match sec {
                                crate::fastflags::manager::FlagSection::FpsAndRefresh => egui::Color32::from_rgb(80, 225, 150),
                                crate::fastflags::manager::FlagSection::NetworkAndReplication => egui::Color32::from_rgb(70, 195, 255),
                                crate::fastflags::manager::FlagSection::GraphicsAndRendering => egui::Color32::from_rgb(195, 145, 255),
                                crate::fastflags::manager::FlagSection::LightingAndPostFx => egui::Color32::from_rgb(255, 195, 85),
                                crate::fastflags::manager::FlagSection::InterfaceAndAvatar => egui::Color32::from_rgb(255, 130, 175),
                                crate::fastflags::manager::FlagSection::DebugAndCustom => egui::Color32::from_rgb(165, 185, 210),
                            };
                            let btn = egui::Button::new(
                                egui::RichText::new(format!("{}: {}", sec.title(), count))
                                    .size(10.5)
                                    .strong()
                                    .color(sec_color),
                            )
                            .fill(egui::Color32::from_rgb(28, 34, 48))
                            .stroke(egui::Stroke::new(1.0_f32, sec_color.gamma_multiply(0.45)));
                            if ui
                                .add(btn)
                                .on_hover_text(format!(
                                    "Click to highlight and scroll to all {} flags in {}",
                                    count,
                                    sec.title()
                                ))
                                .clicked()
                            {
                                section_to_focus = Some(*sec);
                            }
                        }
                    });
                });
            if let Some(target_sec) = section_to_focus {
                let stripped = FastFlagManager::strip_json_comments(&self.flags_editor_text);
                if let Ok(map) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&stripped) {
                    let matching_keys: Vec<String> = map
                        .keys()
                        .filter(|k| FastFlagManager::classify_flag_section(k) == target_sec)
                        .cloned()
                        .collect();
                    if !matching_keys.is_empty() {
                        self.flags_highlighted_keys.clear();
                        self.trigger_flags_highlight(matching_keys, true);
                    }
                }
            }
            ui.add_space(4.0);

            let audit = Self::cached_allowlist_audit(
                ui.ctx(),
                &self.flags_editor_text,
                self.flags_cached_hash,
                self.flags_cached_len,
                self.editing_studio_flags,
            );
            if audit.total_flags > 0 {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(125, 225, 165),
                        egui::RichText::new(format!(
                            "Allowlist Check: {} XML/GPU-backed | {} local",
                            audit.xml_or_gpu_backed, audit.honored_local
                        ))
                        .size(11.0),
                    );
                    if !audit.may_be_dropped.is_empty() {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 195, 85),
                            egui::RichText::new(format!(
                                "| {} may be ignored by Hyperion Player allowlist",
                                audit.may_be_dropped.len()
                            ))
                            .size(11.0),
                        )
                        .on_hover_text(format!(
                            "Modern Roblox Player builds restrict client overrides for physics/replication flags:\n{}",
                            audit.may_be_dropped.join(", ")
                        ));
                    }
                    if !audit.unknown_custom.is_empty() {
                        ui.weak(format!("| {} unverified custom", audit.unknown_custom.len()))
                            .on_hover_text(audit.unknown_custom.join(", "));
                    }
                });
                ui.add_space(4.0);
            }
        }

        // Persistent Highlight Status & Auto-Scroll Options Bar right above the Live Code Editor
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(
                &mut self.config.auto_scroll_on_engine_boost,
                "Auto-Scroll here on 1-Click Engine Boosts",
            )
            .on_hover_text(
                "When enabled (default), ONLY the Player-Favored 1-Click Roblox Engine Boosters scroll down to this editor. Normal buttons, selections, and flags never force-scroll. Uncheck to disable all auto-scrolling.",
            );
            ui.add_space(6.0);
            if ui
                .checkbox(
                    &mut self.config.highlight_updated_flags,
                    "Keep Updated Flags Highlighted Until Focused",
                )
                .on_hover_text(
                    "Updated/added flags stay highlighted below without disappearing until you click/focus inside the editor or click Got It / Clear Highlight.",
                )
                .changed()
                && !self.config.highlight_updated_flags
            {
                self.clear_flags_highlight();
            }
            if self.config.highlight_updated_flags && !self.flags_highlighted_keys.is_empty() {
                ui.colored_label(
                    egui::Color32::from_rgb(80, 240, 175),
                    format!(
                        "[{} Flag(s) Highlighted - Click Editor or Button to Dismiss]",
                        self.flags_highlighted_keys.len()
                    ),
                );
                if ui.small_button("Got It / Clear Highlight").clicked() {
                    self.clear_flags_highlight();
                }
            }
        });
        ui.add_space(4.0);

        // One Dark Pro Styled Monospace Editor
        let active_range = match (self.flags_alt_sel_start, self.flags_alt_sel_end) {
            (Some(s), Some(e)) => Some((s, e)),
            _ => None,
        };

        let mut layouter = |ui: &egui::Ui, text: &str, wrap_width: f32| {
            crate::ui::highlighter::highlight_json(ui, text, wrap_width, active_range)
        };

        let editor_frame = egui::Frame::none()
            .fill(crate::ui::highlighter::OneDarkPro::BG)
            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(62, 68, 81)))
            .rounding(egui::Rounding::same(6.0))
            .inner_margin(egui::Margin::same(8.0));

        let pre_edit_hash = self.flags_cached_hash;
        let pre_edit_len = self.flags_cached_len;
        let pre_edit_baseline = self.flags_editor_text.len();
        let (editor_response, galley, galley_pos) = editor_frame.show(ui, |ui| {
            ui.visuals_mut().text_cursor.stroke = egui::Stroke::new(0.0_f32, egui::Color32::TRANSPARENT);
            ui.visuals_mut().text_cursor.blink = false;

            let code_editor = egui::TextEdit::multiline(&mut self.flags_editor_text)
                .id(egui::Id::new("flags_main_code_editor"))
                .code_editor()
                .desired_rows(16)
                .desired_width(f32::INFINITY)
                .font(egui::TextStyle::Monospace)
                .lock_focus(true)
                .layouter(&mut layouter);

            let output = code_editor.show(ui);
            (output.response, output.galley, output.galley_pos)
        }).inner;

        self.flags_editor_id = Some(editor_response.id);

        // --- Cached Visual Section Banner Overlay & Smooth-Scroll Line Highlighter ---
        self.ensure_flags_metadata_cache();
        {
            let total_chars = self.flags_editor_text.chars().count();
            let overlay_painter = ui.painter().with_clip_rect(editor_response.rect);

            // 1. Paint subtle inline section headers from cached transition table (zero per-frame string splitting)
            for &(char_pos, sec, is_blank_prev) in &self.flags_cached_section_banners {
                let banner_text = sec.banner_comment();
                let banner_color = match sec {
                    crate::fastflags::manager::FlagSection::FpsAndRefresh => egui::Color32::from_rgba_unmultiplied(90, 225, 155, 195),
                    crate::fastflags::manager::FlagSection::NetworkAndReplication => egui::Color32::from_rgba_unmultiplied(85, 200, 255, 195),
                    crate::fastflags::manager::FlagSection::GraphicsAndRendering => egui::Color32::from_rgba_unmultiplied(195, 150, 255, 195),
                    crate::fastflags::manager::FlagSection::LightingAndPostFx => egui::Color32::from_rgba_unmultiplied(255, 200, 95, 195),
                    crate::fastflags::manager::FlagSection::InterfaceAndAvatar => egui::Color32::from_rgba_unmultiplied(255, 140, 185, 195),
                    crate::fastflags::manager::FlagSection::DebugAndCustom => egui::Color32::from_rgba_unmultiplied(165, 185, 215, 195),
                };
                let c = galley.from_ccursor(egui::text::CCursor::new(char_pos.min(total_chars)));
                let r = galley.pos_from_cursor(&c).translate(galley_pos.to_vec2());
                let x_pos = if is_blank_prev {
                    galley_pos.x + 14.0
                } else {
                    r.max.x + 14.0
                };
                overlay_painter.text(
                    egui::pos2(x_pos, r.min.y + 1.0),
                    egui::Align2::LEFT_TOP,
                    banner_text,
                    egui::FontId::monospace(11.0),
                    banner_color,
                );
            }

            // 2. Persistent Line Highlight (stays visible until the user focuses/clicks the editor)
            //    & Optional Smooth Scroll (ONLY triggered for Player-Favored 1-Click Engine Boosts when enabled)
            let user_focused_editor = editor_response.clicked()
                || editor_response.gained_focus()
                || (editor_response.hovered()
                    && ui.input(|i| i.pointer.button_clicked(egui::PointerButton::Primary)));

            if user_focused_editor
                && self
                    .flags_highlight_start
                    .map_or(true, |t| t.elapsed() > Duration::from_millis(120))
            {
                self.clear_flags_highlight();
            }

            if self.config.highlight_updated_flags && !self.flags_highlighted_keys.is_empty() {
                let elapsed = self
                    .flags_highlight_start
                    .map(|t| t.elapsed().as_secs_f32())
                    .unwrap_or(10.0);

                // Gentle pulse for the first 2 seconds, then steady high-contrast highlight with zero idle repaint overhead
                let (fill_alpha, border_alpha) = if elapsed < 2.0 {
                    ui.ctx().request_repaint_after(Duration::from_millis(24));
                    let pulse = (elapsed * 6.5).sin() * 0.5 + 0.5;
                    (
                        (44.0 + pulse * 46.0) as u8,
                        (165.0 + pulse * 85.0) as u8,
                    )
                } else {
                    (56u8, 215u8)
                };

                let mut union_rect: Option<egui::Rect> = None;
                let mut first_line_rect: Option<egui::Rect> = None;
                let mut matched_count = 0usize;

                for (line_start, _line_end, maybe_key, _) in &self.flags_cached_line_meta {
                    let is_match = if let Some(ref k) = maybe_key {
                        self.flags_highlighted_keys.iter().any(|hk| hk == k)
                    } else {
                        false
                    };
                    if is_match {
                        matched_count += 1;
                        let c = galley.from_ccursor(egui::text::CCursor::new((*line_start).min(total_chars)));
                        let line_cursor_rect = galley.pos_from_cursor(&c).translate(galley_pos.to_vec2());
                        let row_h = line_cursor_rect.height().max(16.5);
                        let full_line_rect = egui::Rect::from_min_max(
                            egui::pos2(editor_response.rect.left() + 3.0, line_cursor_rect.min.y - 1.0),
                            egui::pos2(editor_response.rect.right() - 3.0, line_cursor_rect.min.y + row_h + 1.0),
                        );

                        // Glowing row background
                        overlay_painter.rect_filled(
                            full_line_rect,
                            egui::Rounding::same(3.0),
                            egui::Color32::from_rgba_unmultiplied(0, 215, 255, fill_alpha),
                        );
                        // Left neon accent bar
                        let left_bar = egui::Rect::from_min_max(
                            full_line_rect.min,
                            egui::pos2(full_line_rect.min.x + 4.0, full_line_rect.max.y),
                        );
                        overlay_painter.rect_filled(
                            left_bar,
                            egui::Rounding::same(2.0),
                            egui::Color32::from_rgba_unmultiplied(60, 255, 180, border_alpha),
                        );

                        if first_line_rect.is_none() {
                            first_line_rect = Some(full_line_rect);
                        }
                        union_rect = Some(match union_rect {
                            Some(u) => u.union(full_line_rect),
                            None => full_line_rect,
                        });
                    }
                }

                if let Some(first_r) = first_line_rect {
                    let badge_text = if matched_count <= 1 {
                        " [UPDATED FLAG - CLICK EDITOR TO DISMISS] ".to_string()
                    } else {
                        format!(" [UPDATED {} FLAGS - CLICK EDITOR TO DISMISS] ", matched_count)
                    };
                    let badge_galley = overlay_painter.layout_no_wrap(
                        badge_text,
                        egui::FontId::proportional(10.5),
                        egui::Color32::from_rgba_unmultiplied(15, 25, 35, border_alpha.max(180)),
                    );
                    let badge_w = badge_galley.size().x + 8.0;
                    if first_r.width() >= badge_w + 260.0 {
                        let badge_rect = egui::Rect::from_min_max(
                            egui::pos2(first_r.right() - badge_w - 8.0, first_r.min.y + 1.5),
                            egui::pos2(first_r.right() - 8.0, first_r.max.y - 1.5),
                        );
                        overlay_painter.rect_filled(
                            badge_rect,
                            egui::Rounding::same(4.0),
                            egui::Color32::from_rgba_unmultiplied(70, 240, 185, border_alpha),
                        );
                        overlay_painter.galley(
                            egui::pos2(badge_rect.min.x + 4.0, badge_rect.center().y - badge_galley.size().y * 0.5),
                            badge_galley,
                            egui::Color32::BLACK,
                        );
                    }
                }

                if self.flags_pending_scroll_to_editor {
                    let target_rect = union_rect.unwrap_or(editor_response.rect);
                    ui.scroll_to_rect(
                        target_rect.expand2(egui::vec2(20.0, 95.0)),
                        Some(egui::Align::Center),
                    );
                    self.flags_pending_scroll_to_editor = false;
                }
            } else if self.flags_pending_scroll_to_editor {
                ui.scroll_to_rect(editor_response.rect, Some(egui::Align::Center));
                self.flags_pending_scroll_to_editor = false;
            }
        }

        // --- Multi-Cursor Click Handler & Alt Multi-Line Selection Interceptor ---
        let is_alt_pressed = ui.input(|i| i.modifiers.alt);
        let is_ctrl_pressed = ui.input(|i| i.modifiers.ctrl);
        let is_pointer_down = ui.input(|i| i.pointer.button_down(egui::PointerButton::Primary));
        let is_editor_clicked = editor_response.clicked() || (editor_response.hovered() && ui.input(|i| i.pointer.button_clicked(egui::PointerButton::Primary)));
        let total_lines = self.flags_editor_text.split('\n').count().max(1);

        if is_ctrl_pressed {
            // Guard against accidental multi-cursor activation when holding Ctrl
            self.multi_cursors.clear();
        }

        if is_alt_pressed && !is_ctrl_pressed && is_editor_clicked {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let local_pos = pos - galley_pos;
                let c = galley.cursor_from_pos(local_pos);
                let char_idx = c.ccursor.index;

                // When beginning multi-cursor mode from a single cursor, seed with the existing primary caret
                if self.multi_cursors.is_empty() {
                    let total_chars = self.flags_editor_text.chars().count();
                    let first_caret = self.flags_last_primary_cursor.unwrap_or(0).min(total_chars);
                    if first_caret != char_idx {
                        self.multi_cursors.push(first_caret);
                    }
                }

                if let Some(existing_pos) = self.multi_cursors.iter().position(|&x| x == char_idx) {
                    self.multi_cursors.remove(existing_pos);
                } else {
                    self.multi_cursors.push(char_idx);
                }
                self.multi_cursors.sort_unstable();
                self.multi_cursors.dedup();

                // If only 1 cursor remains, cleanly revert to single cursor mode
                if self.multi_cursors.len() == 1 {
                    let sole = self.multi_cursors.remove(0);
                    self.flags_last_primary_cursor = Some(sole);
                    let mut state = egui::text_edit::TextEditState::load(ui.ctx(), editor_response.id).unwrap_or_default();
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(sole))));
                    state.store(ui.ctx(), editor_response.id);
                }

                // Invalidate single-cursor animation and reset blink timer so carets never glide or collide
                self.flags_cursor_current_pos = None;
                self.flags_cursor_last_target = None;
                self.flags_cursor_last_move = Instant::now();
            }
        } else if is_alt_pressed && is_pointer_down && editor_response.hovered() && editor_response.dragged() {
            // Alt + Drag: Multi-line selection
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let rel_y = (pos.y - galley_pos.y).max(0.0);
                let line_height = 17.5_f32;
                let current_row = (((rel_y / line_height).floor() as usize) + 1).clamp(1, total_lines);

                if self.flags_alt_sel_start.is_none() || is_editor_clicked {
                    self.flags_alt_sel_start = Some(current_row);
                    self.flags_alt_sel_end = Some(current_row);
                } else {
                    self.flags_alt_sel_end = Some(current_row);
                }

                if let (Some(s), Some(e)) = (self.flags_alt_sel_start, self.flags_alt_sel_end) {
                    let sel_min = s.min(e);
                    let sel_max = s.max(e);
                    let mut char_acc = 0;
                    let mut sel_start_char = 0;
                    let mut sel_end_char = 0;
                    for (idx, line) in self.flags_editor_text.split('\n').enumerate() {
                        let line_num = idx + 1;
                        let count = line.chars().count();
                        if line_num == sel_min {
                            sel_start_char = char_acc;
                        }
                        char_acc += count;
                        if line_num == sel_max {
                            sel_end_char = char_acc;
                        }
                        char_acc += 1;
                    }

                    let mut state = egui::text_edit::TextEditState::load(ui.ctx(), editor_response.id).unwrap_or_default();
                    state.cursor.set_char_range(Some(egui::text::CCursorRange {
                        primary: egui::text::CCursor::new(sel_end_char),
                        secondary: egui::text::CCursor::new(sel_start_char),
                    }));
                    state.store(ui.ctx(), editor_response.id);
                }
            }
        } else if !is_alt_pressed && !is_ctrl_pressed && is_editor_clicked {
            // Regular click: clear multi-cursors/selection and keep autocomplete suppressed while reading code
            if !has_typing_input {
                self.autocomplete_click_suppressed = true;
            }
            if !self.multi_cursors.is_empty() {
                self.multi_cursors.clear();
                self.flags_cursor_current_pos = None;
                self.flags_cursor_last_target = None;
                self.flags_cursor_last_move = Instant::now();
            }
            self.flags_alt_sel_start = None;
            self.flags_alt_sel_end = None;
        }

        // Track last known primary cursor when in normal editing mode
        let editor_state = egui::text_edit::TextEditState::load(ui.ctx(), editor_response.id).unwrap_or_default();
        if let Some(r) = editor_state.cursor.char_range() {
            if !is_alt_pressed && !is_ctrl_pressed && self.multi_cursors.is_empty() {
                self.flags_last_primary_cursor = Some(r.primary.index);
            }
        }

        // Keep egui TextEditState synchronized with the active multi-cursor position
        if let Some(&last_c) = self.multi_cursors.last() {
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), editor_response.id).unwrap_or_default();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(last_c))));
            state.store(ui.ctx(), editor_response.id);
        }

        // --- Caret Rendering Engine ---
        if self.multi_cursors.is_empty() {
            // Case A: Single Primary Cursor (VS Code Smooth Animated White Caret)
            if editor_response.has_focus() {
                if let Some(r) = editor_state.cursor.char_range() {
                    let clamped_idx = r.primary.index.min(self.flags_editor_text.chars().count());
                    let c = galley.from_ccursor(egui::text::CCursor::new(clamped_idx));
                    let local_rect = galley.pos_from_cursor(&c);
                    let target_screen_rect = local_rect.translate(galley_pos.to_vec2());
                    let target_pos = target_screen_rect.min;
                    let target_height = target_screen_rect.height().max(16.0);

                    // Detect cursor movement or typing: reset blink phase and maintain solid white while typing
                    if self.flags_cursor_last_target != Some(target_pos) {
                        self.flags_cursor_last_move = Instant::now();
                        self.flags_cursor_last_target = Some(target_pos);
                    }

                    // Smooth position interpolation (VS Code cursorSmoothCaretAnimation)
                    let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.05);
                    let smooth_speed = 32.0; // Decay rate for ~80ms smooth gliding
                    let lerp_t = 1.0 - (-smooth_speed * dt).exp();

                    let cur_pos = self.flags_cursor_current_pos.unwrap_or(target_pos);
                    let dx = target_pos.x - cur_pos.x;
                    let dy = target_pos.y - cur_pos.y;
                    let dist_sq = dx * dx + dy * dy;

                    let next_pos = if dist_sq > 250.0 * 250.0 {
                        target_pos // Instant snap on large jumps/scrolls
                    } else {
                        egui::pos2(cur_pos.x + dx * lerp_t, cur_pos.y + dy * lerp_t)
                    };
                    self.flags_cursor_current_pos = Some(next_pos);
                    self.flags_cursor_current_height = self.flags_cursor_current_height + (target_height - self.flags_cursor_current_height) * lerp_t;

                    let is_animating = dist_sq > 0.15;
                    if is_animating {
                        ui.ctx().request_repaint();
                    }

                    // VS Code Smooth Blinking: Solid while typing/moving, smooth pulse after 450ms idle
                    let idle_time = self.flags_cursor_last_move.elapsed().as_secs_f32();
                    let alpha = if is_animating || idle_time < 0.45 {
                        1.0_f32
                    } else {
                        // Smooth pulsing cosine blink (period 1.0s)
                        let phase = ((idle_time - 0.45) * std::f32::consts::PI * 2.0).cos();
                        if phase > 0.0 {
                            (phase * 4.0).clamp(0.0, 1.0)
                        } else {
                            0.0
                        }
                    };

                    // Smart idle wake at next blink phase edge instead of spinning at 60 FPS continuously
                    if !is_animating {
                        ui.ctx().request_repaint_after(Self::next_caret_blink_delay(idle_time));
                    }

                    // Render skinny white caret line (1.0px width) without chunky glow box
                    if alpha > 0.01 {
                        let painter = ui.painter().with_clip_rect(editor_response.rect);
                        let p = self.flags_cursor_current_pos.unwrap_or(target_pos);
                        let h = self.flags_cursor_current_height;

                        let caret_alpha = (alpha * 255.0) as u8;
                        let caret_color = egui::Color32::from_rgba_premultiplied(255, 255, 255, caret_alpha);
                        let top = egui::pos2(p.x.round(), p.y);
                        let bottom = egui::pos2(p.x.round(), p.y + h);
                        painter.line_segment([top, bottom], egui::Stroke::new(1.0_f32, caret_color));
                    }
                }
            } else {
                self.flags_cursor_current_pos = None;
            }
        } else {
            // Case B: Multi-Cursor Mode (Unified Synchronized Carets, Zero Collision)
            self.flags_cursor_current_pos = None;
            self.flags_cursor_last_target = None;

            if editor_response.has_focus() {
                let idle_time = self.flags_cursor_last_move.elapsed().as_secs_f32();
                let alpha = if idle_time < 0.45 {
                    1.0_f32
                } else {
                    let phase = ((idle_time - 0.45) * std::f32::consts::PI * 2.0).cos();
                    if phase > 0.0 {
                        (phase * 4.0).clamp(0.0, 1.0)
                    } else {
                        0.0
                    }
                };

                ui.ctx().request_repaint_after(Self::next_caret_blink_delay(idle_time));

                if alpha > 0.01 {
                    let painter = ui.painter().with_clip_rect(editor_response.rect);
                    let caret_alpha = (alpha * 255.0) as u8;
                    let caret_color = egui::Color32::from_rgba_premultiplied(255, 255, 255, caret_alpha);

                    for &cursor_idx in &self.multi_cursors {
                        let clamped_idx = cursor_idx.min(self.flags_editor_text.chars().count());
                        let c = galley.from_ccursor(egui::text::CCursor::new(clamped_idx));
                        let local_rect = galley.pos_from_cursor(&c);
                        let screen_rect = local_rect.translate(galley_pos.to_vec2());
                        let top = egui::pos2(screen_rect.min.x.round(), screen_rect.min.y);
                        let bottom = egui::pos2(screen_rect.min.x.round(), screen_rect.max.y);
                        painter.line_segment(
                            [top, bottom],
                            egui::Stroke::new(1.0_f32, caret_color),
                        );
                    }
                }
            }
        }

        // Floating Autocomplete Menu (anchored directly to active caret)
        if is_autocomplete_active && editor_response.has_focus() && self.multi_cursors.is_empty() {
            if let Some(ref ctx) = autocomplete_context {
                let primary_idx = self.flags_last_primary_cursor.unwrap_or(0).min(self.flags_editor_text.chars().count());
                let c = galley.from_ccursor(egui::text::CCursor::new(primary_idx));
                let local_rect = galley.pos_from_cursor(&c);
                let caret_screen_pos = galley_pos + local_rect.min.to_vec2();
                let caret_height = local_rect.height().max(16.0);

                self.render_roblox_studio_autocomplete_popup(
                    ui,
                    caret_screen_pos,
                    caret_height,
                    editor_response.rect,
                    ctx,
                    &active_matches,
                );
            }
        }

        // Real-time live validation & debounced auto-save on modification
        let text_actually_changed = editor_response.changed()
            || self.flags_editor_text.len() != pre_edit_baseline
            || self.flags_cached_hash != pre_edit_hash
            || self.flags_cached_len != pre_edit_len;
        if text_actually_changed {
            self.user_mutated_config_or_flags = true;
            let after_text_edit = self.flags_editor_text.clone();
            self.active_undo_history_mut().record(&after_text_edit);
            self.autocomplete_click_suppressed = false;
            let stripped = FastFlagManager::strip_json_comments(&self.flags_editor_text);
            match serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&stripped) {
                Ok(_) => self.flags_syntax_error = None,
                Err(e) => self.flags_syntax_error = Some(e.to_string()),
            }
            self.qol.flags_live_autosave_since = Some(Instant::now());
            ui.ctx().request_repaint_after(Duration::from_millis(360));
        }
        if self.qol.flags_live_autosave_since.is_some()
            && (editor_response.lost_focus()
                || self
                    .qol
                    .flags_live_autosave_since
                    .map_or(false, |t| t.elapsed() >= Duration::from_millis(350)))
        {
            self.qol.flags_live_autosave_since = None;
            self.sync_and_autosave_live_editor();
        }
    }

    fn refresh_dev_console_cache(&mut self) {
        let current_gen = self.log_mirror.generation();
        if self.dev_console_cached_gen != current_gen
            || self.dev_console_cached_search != self.dev_console_search
            || self.dev_console_cached_level != self.dev_console_level_filter
            || self.dev_console_cached_channel != self.dev_console_channel_filter
            || self.dev_console_cached_case_sensitive != self.dev_console_case_sensitive
            || self.dev_console_cached_use_regex != self.dev_console_use_regex
        {
            let exclude_luau = self.dev_console_level_filter.is_some()
                && self.dev_console_channel_filter.is_none();
            let opts = crate::launcher::log_watcher::LogSearchOptions {
                level_filter: self.dev_console_level_filter,
                channel_filter: self.dev_console_channel_filter.clone(),
                exclude_luau_output: exclude_luau,
                luau_in_game_only: true,
                case_sensitive: self.dev_console_case_sensitive,
                use_regex: self.dev_console_use_regex,
            };
            match self.log_mirror.filter_entries_advanced_arc(&self.dev_console_search, &opts) {
                Ok(entries) => {
                    self.dev_console_cached_entries = entries;
                    self.dev_console_regex_error = None;
                }
                Err(err) => {
                    self.dev_console_regex_error = Some(err);
                }
            }
            self.dev_console_error_indices = self
                .dev_console_cached_entries
                .iter()
                .enumerate()
                .filter(|(_, e)| e.level == crate::launcher::log_watcher::LogLevel::Error)
                .map(|(i, _)| i)
                .collect();
            if self.dev_console_error_indices.is_empty() {
                self.dev_console_error_cursor = None;
            } else if let Some(cur) = self.dev_console_error_cursor {
                if cur >= self.dev_console_error_indices.len() {
                    self.dev_console_error_cursor = Some(self.dev_console_error_indices.len() - 1);
                }
            }
            self.dev_console_cached_gen = current_gen;
            self.dev_console_cached_search = self.dev_console_search.clone();
            self.dev_console_cached_level = self.dev_console_level_filter;
            self.dev_console_cached_channel = self.dev_console_channel_filter.clone();
            self.dev_console_cached_case_sensitive = self.dev_console_case_sensitive;
            self.dev_console_cached_use_regex = self.dev_console_use_regex;
        }
    }

    fn render_developer_console(&mut self, ui: &mut egui::Ui) {
        use crate::ui::i18n::{effective_language, tr, tr_str, UiKey};
        use crate::ui::icons::{icon_button, paint_ui_icon, UiIcon};

        self.refresh_crash_reports_cache(false);
        let crash_count = self.qol.cached_crash_reports.0.len();
        let ui_lang = effective_language(&self.config);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);

        crate::ui::icons::icon_heading(
            ui,
            &theme_palette,
            UiIcon::Console,
            tr(ui_lang, UiKey::TabDevConsole),
        );
        ui.add_space(4.0);
        let crash_label = if crash_count > 0 {
            format!(
                "{} ({})",
                tr_str(ui_lang, "Crash Reports & Settings"),
                crash_count
            )
        } else {
            tr_str(ui_lang, "Crash Reports & Settings").to_string()
        };
        let switched = crate::ui::tabs::render_subtab_bar(
            ui,
            &theme_palette,
            &mut self.qol.dev_console_show_crash_reports,
            &[
                (
                    false,
                    UiIcon::Terminal,
                    tr_str(ui_lang, "Live Log Console"),
                ),
                (true, UiIcon::BugReport, crash_label.as_str()),
            ],
        );
        if switched && self.qol.dev_console_show_crash_reports {
            self.refresh_crash_reports_cache(true);
        }
        ui.add_space(6.0);

        if self.qol.dev_console_show_crash_reports {
            self.render_crash_reports_view(ui);
            return;
        }

        let active_log = self.log_mirror.active_file();
        let source_type = self.log_mirror.active_source_type();
        let current_target_filter = self.log_mirror.get_target_filter();
        let total_buffered = self.log_mirror.len();
        let is_paused = self.log_mirror.is_paused();

        // 1. Target Process Selector Bar (Eliminates any confusion between Roblox Player Beta & Roblox Studio)
        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("Log Stream Target:")
                            .size(12.0)
                            .strong()
                            .color(egui::Color32::from_rgb(185, 205, 240)),
                    );

                    let is_auto = current_target_filter == crate::launcher::log_watcher::LogTargetFilter::Auto;
                    let auto_btn = egui::Button::new(
                        egui::RichText::new("[Auto-Detect Active Process]")
                            .size(11.5)
                            .strong()
                            .color(if is_auto {
                                egui::Color32::from_rgb(255, 255, 255)
                            } else {
                                egui::Color32::from_rgb(165, 175, 195)
                            }),
                    )
                    .wrap()
                    .fill(if is_auto {
                        egui::Color32::from_rgb(45, 85, 145)
                    } else {
                        egui::Color32::from_rgb(28, 33, 46)
                    })
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        if is_auto {
                            egui::Color32::from_rgb(95, 165, 255)
                        } else {
                            egui::Color32::from_rgb(55, 65, 85)
                        },
                    ));
                    if ui
                        .add(auto_btn)
                        .on_hover_text("Automatically follow whichever Roblox process (Player Beta or Studio) was launched or updated most recently")
                        .clicked()
                    {
                        self.log_mirror.set_target_filter(crate::launcher::log_watcher::LogTargetFilter::Auto);
                    }

                    let is_player_only = current_target_filter == crate::launcher::log_watcher::LogTargetFilter::PlayerOnly;
                    let player_state_tag = if self.cached_roblox_running { "RUNNING" } else { "OFFLINE" };
                    let player_btn = egui::Button::new(
                        egui::RichText::new(format!(
                            "[Roblox Player Beta (RobloxPlayerBeta.exe) - {}]",
                            player_state_tag
                        ))
                        .size(11.5)
                        .strong()
                        .color(if is_player_only {
                            egui::Color32::from_rgb(120, 255, 165)
                        } else if self.cached_roblox_running {
                            egui::Color32::from_rgb(90, 220, 135)
                        } else {
                            egui::Color32::from_rgb(155, 165, 185)
                        }),
                    )
                    .wrap()
                    .fill(if is_player_only {
                        egui::Color32::from_rgb(22, 68, 45)
                    } else {
                        egui::Color32::from_rgb(28, 33, 46)
                    })
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        if is_player_only {
                            egui::Color32::from_rgb(80, 235, 140)
                        } else {
                            egui::Color32::from_rgb(55, 65, 85)
                        },
                    ));
                    if ui
                        .add(player_btn)
                        .on_hover_text("Lock the Developer Console strictly to Roblox Player Beta (RobloxPlayerBeta.exe) game client logs")
                        .clicked()
                    {
                        self.log_mirror.set_target_filter(crate::launcher::log_watcher::LogTargetFilter::PlayerOnly);
                    }

                    let is_studio_only = current_target_filter == crate::launcher::log_watcher::LogTargetFilter::StudioOnly;
                    let studio_state_tag = if self.cached_studio_running { "RUNNING" } else { "OFFLINE" };
                    let studio_btn = egui::Button::new(
                        egui::RichText::new(format!(
                            "[Roblox Studio (RobloxStudioBeta.exe) - {}]",
                            studio_state_tag
                        ))
                        .size(11.5)
                        .strong()
                        .color(if is_studio_only {
                            egui::Color32::from_rgb(110, 235, 255)
                        } else if self.cached_studio_running {
                            egui::Color32::from_rgb(75, 205, 250)
                        } else {
                            egui::Color32::from_rgb(155, 165, 185)
                        }),
                    )
                    .wrap()
                    .fill(if is_studio_only {
                        egui::Color32::from_rgb(20, 62, 88)
                    } else {
                        egui::Color32::from_rgb(28, 33, 46)
                    })
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        if is_studio_only {
                            egui::Color32::from_rgb(65, 215, 255)
                        } else {
                            egui::Color32::from_rgb(55, 65, 85)
                        },
                    ));
                    if ui
                        .add(studio_btn)
                        .on_hover_text("Lock the Developer Console strictly to Roblox Studio (RobloxStudioBeta.exe) editing & Luau output logs")
                        .clicked()
                    {
                        self.log_mirror.set_target_filter(crate::launcher::log_watcher::LogTargetFilter::StudioOnly);
                    }
                });
            });

        ui.add_space(5.0);

        // 2. Unmistakable Active Process Identification Banner
        let (banner_bg, banner_border, banner_accent, source_headline, source_subtext) = match source_type {
            crate::launcher::log_watcher::LogSourceType::Studio => (
                egui::Color32::from_rgb(15, 36, 52),
                egui::Color32::from_rgb(0, 195, 245),
                egui::Color32::from_rgb(75, 230, 255),
                "CURRENTLY VIEWING: ROBLOX STUDIO (RobloxStudioBeta.exe)",
                if self.cached_studio_running {
                    "Live Studio Place Editing & Luau Script Output Stream (Process Active)"
                } else {
                    "Showing most recent Roblox Studio log file (RobloxStudioBeta.exe is currently closed)"
                },
            ),
            crate::launcher::log_watcher::LogSourceType::Player => (
                egui::Color32::from_rgb(16, 40, 29),
                egui::Color32::from_rgb(55, 205, 115),
                egui::Color32::from_rgb(95, 245, 150),
                "CURRENTLY VIEWING: ROBLOX PLAYER BETA (RobloxPlayerBeta.exe)",
                if self.cached_roblox_running {
                    "Live Game Client Session, FLog & Replication Output Stream (Process Active)"
                } else {
                    "Showing most recent Roblox Player Beta log file (RobloxPlayerBeta.exe is currently closed)"
                },
            ),
            crate::launcher::log_watcher::LogSourceType::Unknown => (
                egui::Color32::from_rgb(24, 27, 36),
                egui::Color32::from_rgb(70, 80, 100),
                egui::Color32::from_rgb(170, 180, 200),
                "CURRENTLY VIEWING: NO MATCHING ROBLOX LOG DETECTED YET",
                "Launch Roblox Player Beta or Roblox Studio, or switch the Log Stream Target filter above.",
            ),
        };

        egui::Frame::none()
            .fill(banner_bg)
            .stroke(egui::Stroke::new(1.5_f32, banner_border))
            .rounding(egui::Rounding::same(6.0))
            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(source_headline)
                            .size(13.5)
                            .strong()
                            .color(banner_accent),
                    );
                    ui.label(egui::RichText::new("|").color(egui::Color32::from_rgb(95, 110, 135)));
                    ui.label(
                        egui::RichText::new(source_subtext)
                            .size(11.5)
                            .color(egui::Color32::from_rgb(215, 225, 240)),
                    );
                });

                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    if let Some(ref path) = active_log {
                        let fname = path.file_name().and_then(|f| f.to_str()).unwrap_or("active.log");
                        ui.label(
                            egui::RichText::new(format!("Log File: {}", fname))
                                .size(11.0)
                                .monospace()
                                .color(egui::Color32::from_rgb(180, 195, 220)),
                        );
                    } else {
                        ui.colored_label(
                            egui::Color32::from_rgb(150, 160, 180),
                            "Log File: Searching %LocalAppData%\\Roblox\\logs...",
                        );
                    }

                    ui.label("|");
                    ui.label(
                        egui::RichText::new(format!("Buffer: {} / 2,000 lines", total_buffered))
                            .size(11.0)
                            .color(egui::Color32::from_rgb(175, 185, 205)),
                    );

                    ui.label("|");
                    if is_paused {
                        let (p_rect, _) =
                            ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                        if ui.is_rect_visible(p_rect) {
                            paint_ui_icon(
                                ui.painter(),
                                p_rect,
                                UiIcon::Pause,
                                egui::Color32::from_rgb(255, 185, 55),
                            );
                        }
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 185, 55),
                            tr_str(ui_lang, "Stream Paused"),
                        );
                    } else if source_type == crate::launcher::log_watcher::LogSourceType::Studio && self.cached_studio_running {
                        ui.colored_label(
                            egui::Color32::from_rgb(65, 225, 255),
                            egui::RichText::new("[*] LIVE STREAMING: RobloxStudioBeta.exe").size(11.0).strong(),
                        );
                    } else if source_type == crate::launcher::log_watcher::LogSourceType::Player && self.cached_roblox_running {
                        ui.colored_label(
                            egui::Color32::from_rgb(85, 235, 135),
                            egui::RichText::new("[*] LIVE STREAMING: RobloxPlayerBeta.exe").size(11.0).strong(),
                        );
                    } else {
                        ui.colored_label(
                            egui::Color32::from_rgb(150, 160, 180),
                            "[Idle / Static File View - Target Process Not Running]",
                        );
                    }
                });
            });

        ui.add_space(6.0);

        self.refresh_dev_console_cache();

        // Control Toolbar
        let dev_search_w = ui.available_width().clamp(110.0, 170.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Filter:").strong());

            let is_all_level = self.dev_console_level_filter.is_none() && self.dev_console_channel_filter.is_none();
            let all_label = format!("All ({})", self.log_mirror.len());
            if ui.selectable_label(is_all_level, all_label).clicked() {
                self.dev_console_level_filter = None;
                self.dev_console_channel_filter = None;
            }

            let is_luau = self.dev_console_channel_filter.as_deref() == Some("[Output]");
            if ui
                .selectable_label(is_luau, "Luau [Output]")
                .on_hover_text("In-game Luau script console output only (not captured when out of game)")
                .clicked()
            {
                if is_luau {
                    self.dev_console_channel_filter = None;
                } else {
                    self.dev_console_channel_filter = Some("[Output]".to_string());
                    self.dev_console_level_filter = None;
                }
            }

            let is_info = self.dev_console_level_filter == Some(crate::launcher::log_watcher::LogLevel::Info);
            if ui
                .selectable_label(is_info, "Info")
                .on_hover_text("Engine & software info logs (excludes in-game Luau [Output] unless channel selected)")
                .clicked()
            {
                self.dev_console_level_filter = if is_info { None } else { Some(crate::launcher::log_watcher::LogLevel::Info) };
            }

            let is_warn = self.dev_console_level_filter == Some(crate::launcher::log_watcher::LogLevel::Warning);
            if ui
                .selectable_label(is_warn, "Warnings")
                .on_hover_text("Engine & software warning logs (excludes in-game Luau [Output] unless channel selected)")
                .clicked()
            {
                self.dev_console_level_filter = if is_warn { None } else { Some(crate::launcher::log_watcher::LogLevel::Warning) };
            }

            let is_err = self.dev_console_level_filter == Some(crate::launcher::log_watcher::LogLevel::Error);
            if ui
                .selectable_label(is_err, "Errors")
                .on_hover_text("Engine & software error logs (excludes in-game Luau [Output] unless channel selected)")
                .clicked()
            {
                self.dev_console_level_filter = if is_err { None } else { Some(crate::launcher::log_watcher::LogLevel::Error) };
            }

            ui.separator();

            let err_total = self.dev_console_error_indices.len();
            if ui
                .add_enabled(err_total > 0, egui::Button::new("Prev Error").small())
                .on_hover_text("Jump to previous Error entry in current view")
                .clicked()
            {
                let prev_idx = match self.dev_console_error_cursor {
                    Some(c) if c > 0 => c - 1,
                    _ => err_total - 1,
                };
                self.dev_console_error_cursor = Some(prev_idx);
                self.dev_console_auto_scroll = false;
                self.dev_console_scroll_to_row = Some(self.dev_console_error_indices[prev_idx]);
            }
            if ui
                .add_enabled(err_total > 0, egui::Button::new("Next Error").small())
                .on_hover_text("Jump to next Error entry in current view")
                .clicked()
            {
                let next_idx = match self.dev_console_error_cursor {
                    Some(c) => (c + 1) % err_total,
                    None => 0,
                };
                self.dev_console_error_cursor = Some(next_idx);
                self.dev_console_auto_scroll = false;
                self.dev_console_scroll_to_row = Some(self.dev_console_error_indices[next_idx]);
            }
            let err_counter_text = if err_total == 0 {
                "Err 0/0".to_string()
            } else if let Some(c) = self.dev_console_error_cursor {
                format!("Err {}/{}", c + 1, err_total)
            } else {
                format!("Err 0/{}", err_total)
            };
            ui.label(
                egui::RichText::new(err_counter_text)
                    .size(11.0)
                    .color(if err_total > 0 {
                        egui::Color32::from_rgb(255, 120, 120)
                    } else {
                        egui::Color32::from_rgb(135, 145, 165)
                    }),
            );

            ui.separator();

            let dev_search_resp = ui.add(
                egui::TextEdit::singleline(&mut self.dev_console_search)
                    .hint_text("Search / -exclude...")
                    .desired_width(dev_search_w),
            );
            if self.qol.focus_tab_search_requested {
                self.qol.focus_tab_search_requested = false;
                dev_search_resp.request_focus();
            }
            if !self.dev_console_search.is_empty() && ui.small_button("Clear").clicked() {
                self.dev_console_search.clear();
            }
            if ui
                .selectable_label(self.dev_console_case_sensitive, "Aa Case")
                .on_hover_text("Toggle case-sensitive search")
                .clicked()
            {
                self.dev_console_case_sensitive = !self.dev_console_case_sensitive;
            }
            if ui
                .selectable_label(self.dev_console_use_regex, ".* Regex")
                .on_hover_text("Toggle regular expression search mode")
                .clicked()
            {
                self.dev_console_use_regex = !self.dev_console_use_regex;
            }

            ui.separator();

            ui.checkbox(&mut self.qol.wrap_log_lines, "Wrap Lines")
                .on_hover_text("Wrap long log lines onto multiple lines instead of truncating at right edge");
            ui.checkbox(&mut self.dev_console_auto_scroll, "Auto-Scroll");
            if !self.dev_console_auto_scroll
                && ui
                    .small_button("Jump to Latest")
                    .on_hover_text("Re-enable Auto-Scroll and jump to the newest captured log entries")
                    .clicked()
            {
                self.dev_console_auto_scroll = true;
                self.dev_console_error_cursor = None;
            }

            if is_paused {
                if icon_button(
                    ui,
                    &theme_palette,
                    UiIcon::Play,
                    tr_str(ui_lang, "Resume"),
                )
                .on_hover_text(tr_str(ui_lang, "Resume live log stream"))
                .clicked()
                {
                    self.log_mirror.resume();
                }
            } else if icon_button(
                ui,
                &theme_palette,
                UiIcon::Pause,
                tr_str(ui_lang, "Pause"),
            )
            .on_hover_text(tr_str(ui_lang, "Temporarily freeze log stream"))
            .clicked()
            {
                self.log_mirror.pause();
            }

            if ui.button("Clear View").on_hover_text("Empty the current log buffer").clicked() {
                self.log_mirror.clear();
                self.dev_console_error_cursor = None;
            }

            if ui.button("Copy to Clipboard").on_hover_text("Copy currently filtered log lines to clipboard").clicked() {
                let text: String = self.dev_console_cached_entries.iter().map(|e| e.format_display()).collect::<Vec<_>>().join("\n");
                let count = self.dev_console_cached_entries.len();
                ui.output_mut(|o| o.copied_text = text);
                self.status_msg = Some((format!("Copied {} log entries to clipboard!", count), false, Instant::now()));
            }

            if ui.button("Save Log...").on_hover_text("Export currently filtered log lines to a .log or .txt file").clicked() {
                if let Some(save_path) = crate::ui::tabs::pick_log_save_file() {
                    let text: String = self.dev_console_cached_entries.iter().map(|e| e.format_display()).collect::<Vec<_>>().join("\n");
                    let count = self.dev_console_cached_entries.len();
                    match std::fs::write(&save_path, text) {
                        Ok(_) => {
                            self.status_msg = Some((format!("Saved {} log entries to {}", count, save_path.display()), false, Instant::now()));
                        }
                        Err(e) => {
                            self.status_msg = Some((format!("Failed to save log: {}", e), true, Instant::now()));
                        }
                    }
                }
            }

            if ui.button("Open Logs Folder").on_hover_text("Open %LocalAppData%\\Roblox\\logs in File Explorer").clicked() {
                let _ = open::that(crate::config::Paths::roblox_logs_dir());
            }
        });

        // Engine Channel Filter Pills (FLog::* & [Output])
        let active_channels = self.log_mirror.active_channels();
        if !active_channels.is_empty() || self.dev_console_channel_filter.is_some() {
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Channels:").size(11.0).strong());
                if ui
                    .selectable_label(self.dev_console_channel_filter.is_none(), "All")
                    .clicked()
                {
                    self.dev_console_channel_filter = None;
                }
                let mut shown_selected = false;
                for (chan, count) in active_channels.iter().take(24) {
                    let selected = self.dev_console_channel_filter.as_deref() == Some(chan.as_str());
                    if selected {
                        shown_selected = true;
                    }
                    let chip_text = format!("{} ({})", chan, count);
                    if ui.selectable_label(selected, chip_text).clicked() {
                        self.dev_console_channel_filter = if selected {
                            None
                        } else {
                            Some(chan.clone())
                        };
                    }
                }
                if !shown_selected {
                    if let Some(ref selected_chan) = self.dev_console_channel_filter.clone() {
                        if ui.selectable_label(true, selected_chan.as_str()).clicked() {
                            self.dev_console_channel_filter = None;
                        }
                    }
                }
            });
        }

        self.refresh_dev_console_cache();

        if let Some(ref regex_err) = self.dev_console_regex_error {
            ui.add_space(3.0);
            ui.colored_label(
                egui::Color32::from_rgb(255, 110, 110),
                format!("Invalid regex: {}", regex_err),
            );
        }

        ui.add_space(6.0);

        // Virtualized Terminal Log View Box (renders only visible viewport rows instead of 2,000+ rows per frame)
        crate::ui::style::StyleManager::inset_frame(&theme_palette)
            .show(ui, |ui| {
                let viewport_h = ui.available_height().max(200.0);
                let wrap_lines = self.qol.wrap_log_lines;
                let total_rows = self.dev_console_cached_entries.len();
                let active_error_row = self
                    .dev_console_error_cursor
                    .and_then(|c| self.dev_console_error_indices.get(c).copied());
                let pending_scroll_row = self.dev_console_scroll_to_row.take();
                let row_height = 18.0_f32;

                let mut scroll = if wrap_lines {
                    egui::ScrollArea::vertical()
                } else {
                    egui::ScrollArea::both()
                }
                .stick_to_bottom(self.dev_console_auto_scroll)
                .max_height(viewport_h)
                .auto_shrink([false, false])
                .drag_to_scroll(false);
                if !wrap_lines {
                    if let Some(target_row) = pending_scroll_row {
                        let row_step = row_height + ui.spacing().item_spacing.y;
                        let offset_y = (target_row as f32 * row_step - viewport_h * 0.35).max(0.0);
                        scroll = scroll.vertical_scroll_offset(offset_y);
                    }
                }

                let mut copied_row_text: Option<String> = None;

                let render_log_entry_row = |ui: &mut egui::Ui,
                                            entry: &crate::launcher::log_watcher::LogEntry,
                                            fixed_height: Option<f32>,
                                            is_active_error: bool,
                                            scroll_to_row: bool,
                                            copied_out: &mut Option<String>| {
                    let row_bg = if is_active_error {
                        egui::Color32::from_rgba_unmultiplied(255, 75, 75, 42)
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    let render_row_content = |ui: &mut egui::Ui, copied_out: &mut Option<String>| {
                        if let Some(h) = fixed_height {
                            ui.set_height(h);
                        }
                        if !entry.timestamp.is_empty() {
                            let time_display =
                                Self::format_dev_console_timestamp(&entry.timestamp);
                            ui.colored_label(
                                egui::Color32::from_rgb(110, 120, 140),
                                egui::RichText::new(time_display).size(10.5).monospace(),
                            );
                        }

                        let chan_color = if entry.channel == "[Output]" {
                            egui::Color32::from_rgb(0, 210, 255)
                        } else {
                            egui::Color32::from_rgb(160, 175, 195)
                        };
                        let chan_display: std::borrow::Cow<'_, str> =
                            if fixed_height.is_some() && entry.channel.chars().count() > 28 {
                                let trunc: String = entry.channel.chars().take(25).collect();
                                std::borrow::Cow::Owned(format!("{}...", trunc))
                            } else {
                                std::borrow::Cow::Borrowed(entry.channel.as_str())
                            };
                        ui.colored_label(
                            chan_color,
                            egui::RichText::new(chan_display.as_ref()).size(10.5).monospace(),
                        );

                        let (level_tag, level_color) = match entry.level {
                            crate::launcher::log_watcher::LogLevel::Error => ("[ERROR]", egui::Color32::from_rgb(255, 90, 90)),
                            crate::launcher::log_watcher::LogLevel::Warning => ("[WARN]", egui::Color32::from_rgb(255, 205, 75)),
                            crate::launcher::log_watcher::LogLevel::Info => ("[INFO]", egui::Color32::from_rgb(140, 150, 170)),
                        };
                        ui.colored_label(level_color, egui::RichText::new(level_tag).size(10.0).monospace());

                        let msg_color = match entry.level {
                            crate::launcher::log_watcher::LogLevel::Error => egui::Color32::from_rgb(255, 110, 110),
                            crate::launcher::log_watcher::LogLevel::Warning => egui::Color32::from_rgb(255, 215, 100),
                            crate::launcher::log_watcher::LogLevel::Info => {
                                if entry.channel == "[Output]" {
                                    egui::Color32::from_rgb(230, 240, 255)
                                } else {
                                    egui::Color32::from_rgb(195, 202, 215)
                                }
                            }
                        };
                        let msg_lbl = egui::Label::new(egui::RichText::new(&entry.message).color(msg_color).monospace())
                            .sense(egui::Sense::click());
                        let msg_lbl = if fixed_height.is_some() {
                            msg_lbl.extend()
                        } else {
                            msg_lbl.wrap()
                        };
                        let click_resp = ui
                            .add(msg_lbl)
                            .on_hover_text(format!("{}\n\nClick line to copy to clipboard", entry.raw));
                        if click_resp.clicked() {
                            *copied_out = Some(entry.format_display());
                        }
                    };
                    let frame_resp = egui::Frame::none()
                        .fill(row_bg)
                        .rounding(3.0)
                        .show(ui, |ui| {
                            let row_resp = if fixed_height.is_some() {
                                ui.horizontal(|ui| render_row_content(ui, copied_out))
                            } else {
                                ui.horizontal_wrapped(|ui| render_row_content(ui, copied_out))
                            };
                            if row_resp.response.interact(egui::Sense::click()).clicked() && copied_out.is_none() {
                                *copied_out = Some(entry.format_display());
                            }
                        });
                    if scroll_to_row {
                        frame_resp.response.scroll_to_me(Some(egui::Align::Center));
                    }
                };

                if total_rows == 0 {
                    scroll.show(ui, |ui| {
                        ui.add_space(20.0);
                        ui.vertical_centered(|ui| {
                            ui.colored_label(
                                egui::Color32::from_rgb(130, 140, 160),
                                "No log lines captured yet for current filter.",
                            );
                            ui.colored_label(
                                egui::Color32::from_rgb(90, 100, 120),
                                "Start a Roblox Player or Roblox Studio session to stream live engine and Luau console output.",
                            );
                        });
                        ui.add_space(20.0);
                    });
                } else if wrap_lines {
                    const WRAP_LINES_MAX_VISIBLE: usize = 300;
                    let show_all = self.qol.dev_console_wrap_show_all;
                    let mut start_idx = if !show_all && total_rows > WRAP_LINES_MAX_VISIBLE {
                        total_rows - WRAP_LINES_MAX_VISIBLE
                    } else {
                        0
                    };
                    if let Some(target_row) = pending_scroll_row {
                        if target_row < start_idx {
                            start_idx = target_row;
                        }
                    }
                    scroll.show(ui, |ui| {
                        if start_idx > 0 {
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(
                                    egui::Color32::from_rgb(160, 175, 200),
                                    format!(
                                        "Showing latest {} of {} rows in Wrap Lines mode (turn off Wrap Lines for full virtualized history).",
                                        total_rows - start_idx,
                                        total_rows
                                    ),
                                );
                                if ui.small_button("Show all").clicked() {
                                    self.qol.dev_console_wrap_show_all = true;
                                }
                            });
                            ui.add_space(4.0);
                        } else if show_all && total_rows > WRAP_LINES_MAX_VISIBLE {
                            ui.horizontal_wrapped(|ui| {
                                ui.weak(format!("Showing all {} wrapped rows.", total_rows));
                                if ui.small_button("Limit to 300").clicked() {
                                    self.qol.dev_console_wrap_show_all = false;
                                }
                            });
                            ui.add_space(4.0);
                        }
                        for (row_idx, entry) in self
                            .dev_console_cached_entries
                            .iter()
                            .enumerate()
                            .skip(start_idx)
                        {
                            render_log_entry_row(
                                ui,
                                entry,
                                None,
                                active_error_row == Some(row_idx),
                                pending_scroll_row == Some(row_idx),
                                &mut copied_row_text,
                            );
                        }
                    });
                } else {
                    scroll.show_rows(ui, row_height, total_rows, |ui, row_range| {
                        for row_idx in row_range {
                            if let Some(entry) = self.dev_console_cached_entries.get(row_idx) {
                                render_log_entry_row(
                                    ui,
                                    entry,
                                    Some(row_height),
                                    active_error_row == Some(row_idx),
                                    false,
                                    &mut copied_row_text,
                                );
                            }
                        }
                    });
                }

                if let Some(line) = copied_row_text {
                    ui.output_mut(|o| o.copied_text = line);
                    self.status_msg = Some(("Copied log line to clipboard!".to_string(), false, Instant::now()));
                }
            });
    }

    fn render_mods(&mut self, ui: &mut egui::Ui) {
        use crate::ui::i18n::{effective_language, tr, tr_str, UiKey};
        use crate::ui::icons::UiIcon;
        use crate::ui::tabs::ModsSubTab;

        self.handle_mods_tab_dropped_files(ui.ctx());
        let ui_lang = effective_language(&self.config);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);

        crate::ui::icons::icon_heading(
            ui,
            &theme_palette,
            UiIcon::Mods,
            tr(ui_lang, UiKey::TabModsAudio),
        );
        ui.add_space(4.0);
        ui.label(tr_str(
            ui_lang,
            "Customize in-game mouse cursors, fonts, sounds, and priority-ordered .zip mod packs with automatic vanilla restore.",
        ));
        ui.add_space(6.0);

        crate::ui::tabs::render_subtab_bar(
            ui,
            &theme_palette,
            &mut self.qol.mods_sub_tab,
            &[
                (ModsSubTab::Cursors, UiIcon::Cursor, tr_str(ui_lang, "Cursors")),
                (
                    ModsSubTab::FontsSounds,
                    UiIcon::Music,
                    tr_str(ui_lang, "Fonts & Sounds"),
                ),
                (
                    ModsSubTab::ModPacks,
                    UiIcon::Package,
                    tr_str(ui_lang, "Mod Packs"),
                ),
            ],
        );
        ui.add_space(10.0);

        match self.qol.mods_sub_tab {
            ModsSubTab::Cursors => {
                self.render_cursor_theme_section(ui);
            }
            ModsSubTab::FontsSounds => {
                self.render_mods_fonts_and_sounds(ui);
            }
            ModsSubTab::ModPacks => {
                self.render_mod_packs_section(ui);
            }
        }
    }

    fn render_mods_fonts_and_sounds(&mut self, ui: &mut egui::Ui) {
        crate::ui::style::StyleManager::ensure_preview_fonts_loaded(ui.ctx(), &self.config);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);
        let prev_font_theme = self.config.font_theme.clone();
        let prev_custom_path = self.config.custom_font_path.clone();
        let prev_sound_theme = self.config.sound_theme.clone();
        let prev_sound_path = self.config.custom_sound_path.clone();

        // --- Custom In-Game Font Theme Section ---
        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            ui.label(egui::RichText::new("Custom In-Game Font Theme").strong().size(13.5));
            ui.add_space(4.0);
            ui.label("Replace Roblox's default UI fonts (Builder Sans & Source Sans Pro) across the entire client, chat, leaderboards, menus, and experiences.");
            ui.add_space(8.0);

            ui.label(egui::RichText::new("Choose Font Theme Preset:").strong().size(12.0));
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut self.config.font_theme, FontTheme::Default, "Default (Roblox Original)");
                ui.radio_value(&mut self.config.font_theme, FontTheme::ComicSans, "Comic Sans MS");
                ui.radio_value(&mut self.config.font_theme, FontTheme::SegoeUI, "Segoe UI (Fluent)");
                ui.radio_value(&mut self.config.font_theme, FontTheme::Consolas, "Consolas (Code / Monospace)");
                ui.radio_value(&mut self.config.font_theme, FontTheme::Arial, "Arial");
                ui.radio_value(&mut self.config.font_theme, FontTheme::Impact, "Impact");
                ui.radio_value(&mut self.config.font_theme, FontTheme::TrebuchetMS, "Trebuchet MS");
                ui.radio_value(&mut self.config.font_theme, FontTheme::Tahoma, "Tahoma");
                ui.radio_value(&mut self.config.font_theme, FontTheme::Verdana, "Verdana");
                ui.radio_value(&mut self.config.font_theme, FontTheme::Minecraft, "Minecraft (Pixel / Retro)");
                ui.radio_value(&mut self.config.font_theme, FontTheme::Custom, "Custom File (.ttf/.otf)");
            });

            ui.add_space(8.0);

            // Custom font file picker and reset controls
            ui.horizontal_wrapped(|ui| {
                let browse_btn = egui::Button::new("Browse Custom Font File (.ttf / .otf)...");
                if ui.add(browse_btn).clicked() {
                    if let Some(font_path) = pick_font_file() {
                        let path_str = font_path.to_string_lossy().to_string();
                        self.config.custom_font_path = Some(path_str);
                        self.config.font_theme = FontTheme::Custom;
                    }
                }

                if self.config.font_theme != FontTheme::Default {
                    if ui.button("Reset to Default Font").clicked() {
                        self.config.font_theme = FontTheme::Default;
                        self.config.custom_font_path = None;
                    }
                }
            });

            if self.config.font_theme == FontTheme::Custom {
                if let Some(ref path) = self.config.custom_font_path {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("Selected Font Path:").size(11.0).strong());
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(path)
                                    .monospace()
                                    .size(10.5)
                                    .color(egui::Color32::from_rgb(0, 210, 255)),
                            )
                            .wrap(),
                        );
                    });
                } else {
                    ui.horizontal_wrapped(|ui| {
                        let (w_rect, _) =
                            ui.allocate_exact_size(egui::vec2(13.0, 13.0), egui::Sense::hover());
                        if ui.is_rect_visible(w_rect) {
                            crate::ui::icons::paint_ui_icon(
                                ui.painter(),
                                w_rect,
                                crate::ui::icons::UiIcon::Warning,
                                egui::Color32::YELLOW,
                            );
                        }
                        ui.colored_label(
                            egui::Color32::YELLOW,
                            "Please click 'Browse Custom Font File' above to select a .ttf or .otf font.",
                        );
                    });
                }
            }

            ui.add_space(8.0);
            // Status and Font Preview Card
            let (status_label, status_color) = match self.config.font_theme {
                FontTheme::Default => ("Vanilla Roblox Font Active", egui::Color32::from_rgb(80, 230, 140)),
                FontTheme::ComicSans => ("Comic Sans MS Theme Active", egui::Color32::from_rgb(0, 210, 255)),
                FontTheme::SegoeUI => ("Segoe UI Theme Active", egui::Color32::from_rgb(0, 210, 255)),
                FontTheme::Consolas => ("Consolas Monospace Theme Active", egui::Color32::from_rgb(0, 210, 255)),
                FontTheme::Arial => ("Arial Theme Active", egui::Color32::from_rgb(0, 210, 255)),
                FontTheme::Impact => ("Impact Theme Active", egui::Color32::from_rgb(0, 210, 255)),
                FontTheme::TrebuchetMS => ("Trebuchet MS Theme Active", egui::Color32::from_rgb(0, 210, 255)),
                FontTheme::Tahoma => ("Tahoma Theme Active", egui::Color32::from_rgb(0, 210, 255)),
                FontTheme::Verdana => ("Verdana Theme Active", egui::Color32::from_rgb(0, 210, 255)),
                FontTheme::Minecraft => ("Minecraft Pixel Theme Active", egui::Color32::from_rgb(0, 210, 255)),
                FontTheme::Custom => ("Custom Font File Theme Active", egui::Color32::from_rgb(0, 210, 255)),
            };

            ui.horizontal_wrapped(|ui| {
                let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.5, status_color);
                ui.colored_label(
                    status_color,
                    egui::RichText::new(status_label).strong().size(12.5),
                );
            });

            ui.add_space(4.0);
            crate::ui::style::StyleManager::inset_frame(&theme_palette).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Sample Preview:").size(11.5).weak());
                    let font_name = match self.config.font_theme {
                        FontTheme::Default => "Builder Sans (Roblox Default)",
                        FontTheme::ComicSans => "Comic Sans MS",
                        FontTheme::SegoeUI => "Segoe UI",
                        FontTheme::Consolas => "Consolas",
                        FontTheme::Arial => "Arial",
                        FontTheme::Impact => "Impact",
                        FontTheme::TrebuchetMS => "Trebuchet MS",
                        FontTheme::Tahoma => "Tahoma",
                        FontTheme::Verdana => "Verdana",
                        FontTheme::Minecraft => "Minecraft (Pixel / Retro)",
                        FontTheme::Custom => "Custom Font File",
                    };
                    ui.label(egui::RichText::new(format!("[{}]", font_name)).size(11.0).color(egui::Color32::from_rgb(0, 210, 255)));
                });
                ui.add_space(4.0);
                let sample_row_w = ui.available_width();
                let sample_w = (sample_row_w - 90.0).clamp(110.0, 220.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Sample Text:").size(10.5).weak());
                    ui.add(
                        egui::TextEdit::singleline(&mut self.qol.custom_font_sample)
                            .desired_width(sample_w)
                            .hint_text("Type custom preview text..."),
                    );
                    if sample_row_w >= 480.0 {
                        ui.add(
                            egui::Slider::new(&mut self.qol.custom_font_size, 10.0..=24.0)
                                .step_by(1.0)
                                .suffix(" pt")
                                .fixed_decimals(0),
                        );
                    }
                });
                if sample_row_w < 480.0 {
                    ui.add_space(3.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("Size:").size(10.5).weak());
                        ui.add(
                            egui::Slider::new(&mut self.qol.custom_font_size, 10.0..=24.0)
                                .step_by(1.0)
                                .suffix(" pt")
                                .fixed_decimals(0),
                        );
                    });
                }
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&self.qol.custom_font_sample)
                            .font(crate::ui::style::StyleManager::preview_font(self.qol.custom_font_size))
                            .color(egui::Color32::from_rgb(230, 235, 245)),
                    )
                    .wrap(),
                );
            });
        });

        // Detect font theme change and apply immediately to installed client
        if self.config.font_theme != prev_font_theme || self.config.custom_font_path != prev_custom_path {
            self.save_config_if_autosave();

            crate::ui::style::StyleManager::apply_preview_font(ui.ctx(), &self.config);
            self.active_preview_theme = Some(self.config.font_theme.clone());
            self.active_preview_custom_path = self.config.custom_font_path.clone();

            if let Err(e) = AssetModManager::apply_font_theme_to_installed(&self.config) {
                self.status_msg = Some((format!("Font theme saved (will apply on next launch: {})", e), false, Instant::now()));
            } else {
                let theme_name = match self.config.font_theme {
                    FontTheme::Default => "Vanilla Default",
                    FontTheme::ComicSans => "Comic Sans MS",
                    FontTheme::SegoeUI => "Segoe UI",
                    FontTheme::Consolas => "Consolas",
                    FontTheme::Arial => "Arial",
                    FontTheme::Impact => "Impact",
                    FontTheme::TrebuchetMS => "Trebuchet MS",
                    FontTheme::Tahoma => "Tahoma",
                    FontTheme::Verdana => "Verdana",
                    FontTheme::Minecraft => "Minecraft",
                    FontTheme::Custom => "Custom Font",
                };
                self.status_msg = Some((format!("Font theme '{}' applied successfully!", theme_name), false, Instant::now()));
            }
        }

        ui.add_space(14.0);

        // --- Custom In-Game Sound Theme Section ---
        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            ui.label(egui::RichText::new("Custom In-Game Sound Theme").strong().size(13.5));
            ui.add_space(4.0);
            ui.label("Replace the character damage / death sound (ouch.ogg) with classic nostalgia, Minecraft audio, or a custom file.");
            ui.add_space(8.0);

            ui.label(egui::RichText::new("Choose Death Sound Preset:").strong().size(12.0));
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut self.config.sound_theme, SoundTheme::Default, "Default (Roblox Modern Puff)");
                ui.radio_value(&mut self.config.sound_theme, SoundTheme::ClassicOof, "Classic 2006 'OOF' (Authentic)");
                ui.radio_value(&mut self.config.sound_theme, SoundTheme::Minecraft, "Minecraft Damage / Hurt");
                ui.radio_value(&mut self.config.sound_theme, SoundTheme::Custom, "Custom Sound File (.ogg / .mp3 / .wav)");
            });

            ui.add_space(8.0);

            // Custom sound file picker, live preview, and reset controls
            let preview_status = self.audio_preview.status_snapshot();
            ui.horizontal_wrapped(|ui| {
                let browse_btn = egui::Button::new("Browse Custom Sound File (.ogg / .mp3 / .wav)...");
                if ui.add(browse_btn).clicked() {
                    if let Some(sound_path) = pick_sound_file() {
                        let path_str = sound_path.to_string_lossy().to_string();
                        self.config.custom_sound_path = Some(path_str);
                        self.config.sound_theme = SoundTheme::Custom;
                    }
                }

                if preview_status.is_playing {
                    if ui.button("Stop Test Audio").clicked() {
                        self.audio_preview.stop();
                    }
                } else if ui.button("Play Test Audio").clicked() {
                    if let Err(err) = self
                        .audio_preview
                        .play_config(&self.config, Some(ui.ctx().clone()))
                    {
                        self.status_msg = Some((err, true, Instant::now()));
                    }
                }

                if self.config.sound_theme != SoundTheme::Default {
                    if ui.button("Reset to Default Sound").clicked() {
                        self.config.sound_theme = SoundTheme::Default;
                        self.config.custom_sound_path = None;
                    }
                }
            });

            if preview_status.is_playing {
                ui.add_space(4.0);
                let active_name = preview_status
                    .active_label
                    .as_deref()
                    .unwrap_or("Selected Sound");
                ui.colored_label(
                    egui::Color32::from_rgb(0, 215, 255),
                    format!("Playing test audio: {}...", active_name),
                );
            } else if let Some(ref err) = preview_status.last_error {
                ui.add_space(4.0);
                ui.colored_label(
                    egui::Color32::from_rgb(255, 190, 75),
                    format!("Audio preview error: {}", err),
                );
            }

            if self.config.sound_theme == SoundTheme::Custom {
                if let Some(ref path) = self.config.custom_sound_path {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("Selected Audio Path:").size(11.0).strong());
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(path)
                                    .monospace()
                                    .size(10.5)
                                    .color(egui::Color32::from_rgb(0, 210, 255)),
                            )
                            .wrap(),
                        );
                    });
                } else {
                    ui.horizontal_wrapped(|ui| {
                        let (w_rect, _) =
                            ui.allocate_exact_size(egui::vec2(13.0, 13.0), egui::Sense::hover());
                        if ui.is_rect_visible(w_rect) {
                            crate::ui::icons::paint_ui_icon(
                                ui.painter(),
                                w_rect,
                                crate::ui::icons::UiIcon::Warning,
                                egui::Color32::YELLOW,
                            );
                        }
                        ui.colored_label(
                            egui::Color32::YELLOW,
                            "Please click 'Browse Custom Sound File' above to select an audio file.",
                        );
                    });
                }
            }

            ui.add_space(8.0);
            // Status and sound indicator
            let (sound_status_label, sound_status_color) = match self.config.sound_theme {
                SoundTheme::Default => ("Vanilla Modern Puff Active", egui::Color32::from_rgb(80, 230, 140)),
                SoundTheme::ClassicOof => ("Classic 2006 'OOF' Sound Active", egui::Color32::from_rgb(0, 210, 255)),
                SoundTheme::Minecraft => ("Minecraft Damage Sound Active", egui::Color32::from_rgb(0, 210, 255)),
                SoundTheme::Custom => ("Custom Audio File Active", egui::Color32::from_rgb(0, 210, 255)),
            };

            ui.horizontal_wrapped(|ui| {
                let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.5, sound_status_color);
                ui.colored_label(
                    sound_status_color,
                    egui::RichText::new(sound_status_label).strong().size(12.5),
                );
            });
            ui.add_space(4.0);
            ui.colored_label(
                egui::Color32::from_rgb(200, 205, 220),
                "Note: If you select Classic 'OOF', Minecraft, or a custom sound, it may not work in some experiences (for example, The Strongest Battlegrounds) where the game replaces default Roblox sounds with its own game-specific audio.",
            );
        });

        // Detect sound theme change and apply immediately to installed client
        if self.config.sound_theme != prev_sound_theme || self.config.custom_sound_path != prev_sound_path {
            self.audio_preview.stop();
            self.save_config_if_autosave();

            let theme_name = match self.config.sound_theme {
                SoundTheme::Default => "Vanilla Modern Puff",
                SoundTheme::ClassicOof => "Classic 2006 'OOF'",
                SoundTheme::Minecraft => "Minecraft Damage",
                SoundTheme::Custom => "Custom Audio",
            };

            if let Err(e) = AssetModManager::apply_sound_theme_to_installed(&self.config) {
                self.status_msg = Some((
                    format!("Sound theme '{}' saved (will apply on next Roblox launch: {})", theme_name, e),
                    false,
                    Instant::now(),
                ));
            } else {
                self.status_msg = Some((
                    format!("Sound theme '{}' applied successfully! (Restart Roblox if currently in-game to reload audio)", theme_name),
                    false,
                    Instant::now(),
                ));
            }
        }
    }

    fn render_integrations(&mut self, ui: &mut egui::Ui) {
        use crate::ui::i18n::{effective_language, tr, tr_str, UiKey};
        use crate::ui::icons::UiIcon;
        use crate::ui::tabs::SocialProfilesSubTab;

        let ui_lang = effective_language(&self.config);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);

        crate::ui::icons::icon_heading(
            ui,
            &theme_palette,
            UiIcon::Social,
            tr(ui_lang, UiKey::TabSocialProfiles),
        );
        ui.add_space(4.0);
        ui.label(tr_str(
            ui_lang,
            "Manage Discord Rich Presence, live Game Server HUD alerts, and saved configuration profiles & portable backups.",
        ));
        ui.add_space(6.0);

        crate::ui::tabs::render_subtab_bar(
            ui,
            &theme_palette,
            &mut self.qol.social_sub_tab,
            &[
                (
                    SocialProfilesSubTab::DiscordRpc,
                    UiIcon::ChatBubble,
                    tr_str(ui_lang, "Discord Rich Presence"),
                ),
                (
                    SocialProfilesSubTab::ServerHud,
                    UiIcon::Globe,
                    tr_str(ui_lang, "Server HUD & Alerts"),
                ),
                (
                    SocialProfilesSubTab::ProfilesBackups,
                    UiIcon::Users,
                    tr_str(ui_lang, "Profiles & Backups"),
                ),
            ],
        );
        ui.add_space(10.0);

        match self.qol.social_sub_tab {
            SocialProfilesSubTab::DiscordRpc => {
                self.render_social_discord_rpc(ui);
            }
            SocialProfilesSubTab::ServerHud => {
                self.render_social_server_hud(ui);
            }
            SocialProfilesSubTab::ProfilesBackups => {
                self.render_profiles_and_migration_card(ui);
            }
        }
    }

    fn render_social_discord_rpc(&mut self, ui: &mut egui::Ui) {
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);

        ui.checkbox(&mut self.config.enable_discord_rpc, "Enable Discord Rich Presence");
        ui.label(egui::RichText::new("Automatically connects to Discord to display your active experience, Place ID, and playtime with zero setup required.").weak());

        ui.add_space(8.0);
        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            let studio_rpc_active = self.cached_studio_running && self.config.discord_enable_studio_rpc;
            let (status_text, status_color) = if !self.config.enable_discord_rpc {
                ("Disabled", egui::Color32::from_rgb(160, 165, 180))
            } else {
                let pipe_active = self.cached_discord_pipe_available;
                if pipe_active && self.cached_roblox_running && studio_rpc_active {
                    ("Connected to Discord (Active Game + Studio Presence)", egui::Color32::from_rgb(80, 230, 140))
                } else if pipe_active && self.cached_roblox_running {
                    ("Connected to Discord (Active Game Presence)", egui::Color32::from_rgb(80, 230, 140))
                } else if pipe_active && studio_rpc_active {
                    ("Connected to Discord (Active Studio Presence)", egui::Color32::from_rgb(80, 230, 140))
                } else if pipe_active {
                    ("Discord Detected (Standby | Waiting for Roblox launch)", egui::Color32::from_rgb(0, 210, 255))
                } else {
                    ("Discord Not Detected (Waiting for Discord to open...)", egui::Color32::from_rgb(255, 195, 75))
                }
            };

            ui.horizontal_wrapped(|ui| {
                if let Some(ref tex) = self.icon_tex {
                    ui.image((tex.id(), egui::vec2(22.0, 22.0)));
                }
                ui.label(egui::RichText::new("Discord Integration Status:").strong());
                let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.5, status_color);
                ui.colored_label(status_color, egui::RichText::new(status_text).strong());
            });
            ui.label(egui::RichText::new("OxideStrap uses automatic built-in IPC. The OxideStrap icon and live game info are streamed to Discord automatically.").size(11.0).weak());

            ui.add_space(6.0);
            ui.add_enabled_ui(self.config.enable_discord_rpc, |ui| {
                ui.checkbox(
                    &mut self.config.discord_hide_experience_name,
                    "Privacy: Hide Experience Name (Show 'Playing Roblox' only)",
                )
                .on_hover_text("Hides the game title and Place ID from your Discord status details.");
                ui.checkbox(
                    &mut self.config.discord_hide_join_button,
                    "Privacy: Hide Discord 'View Place' / Join Button",
                )
                .on_hover_text("Omits the clickable 'View Place' link button from your Discord Rich Presence.");
                if self.config.discord_hide_experience_name && !self.config.discord_hide_join_button {
                    ui.label(
                        egui::RichText::new("Note: Also enable 'Hide Discord View Place / Join Button' to avoid exposing the Place URL.")
                            .size(10.5)
                            .color(egui::Color32::from_rgb(255, 200, 90)),
                    );
                }
                ui.checkbox(
                    &mut self.config.discord_enable_studio_rpc,
                    "Enable Roblox Studio Rich Presence",
                )
                .on_hover_text("Displays Discord Rich Presence while editing places in Roblox Studio.");
                ui.add_enabled_ui(self.config.discord_enable_studio_rpc, |ui| {
                    let detail_w = ui.available_width().clamp(150.0, 220.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Studio Presence Detail:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.config.discord_studio_detail)
                                .hint_text("Editing in Roblox Studio")
                                .desired_width(detail_w),
                        );
                        if ui.button("Reset").clicked() {
                            self.config.discord_studio_detail.clear();
                        }
                    });
                });
            });

            ui.add_space(6.0);
            ui.collapsing("Advanced Developer Override (Optional)", |ui| {
                ui.label(egui::RichText::new("Only required if you registered your own custom Discord Developer application:").size(10.5).weak());
                let client_id_w = ui.available_width().clamp(140.0, 180.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Client ID:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.config.discord_client_id)
                            .desired_width(client_id_w),
                    );
                    if ui.button("Reset Default").clicked() {
                        self.config.discord_client_id = crate::rpc::discord::DiscordRpc::DEFAULT_CLIENT_ID.to_string();
                    }
                });
            });
        });
    }

    fn render_social_server_hud(&mut self, ui: &mut egui::Ui) {
        use crate::ui::i18n::{effective_language, tr, UiKey};
        let lang = effective_language(&self.config);
        const SAMPLE_SERVERS: &[(&str, &str, &str, u32)] = &[
            (
                "Los Angeles, US",
                "United States, Los Angeles, California (Roblox)",
                "128.116.63.1",
                22,
            ),
            (
                "Ashburn, VA",
                "United States, Ashburn, Virginia (Roblox)",
                "128.116.53.33",
                18,
            ),
            (
                "Manila, PH (High Ping)",
                "Philippines, Manila, National Capital Region (Roblox)",
                "128.116.33.33",
                167,
            ),
            (
                "Tokyo, JP",
                "Server Location: Tokyo, Japan",
                "128.116.120.33",
                38,
            ),
            (
                "Frankfurt, DE",
                "Germany, Frankfurt am Main, Hesse (Roblox)",
                "128.116.5.33",
                44,
            ),
            (
                "London, UK",
                "United Kingdom, London, England (Roblox)",
                "128.116.45.33",
                29,
            ),
            (
                "Zurich, CH",
                "Switzerland, Zurich (Roblox)",
                "128.116.88.12",
                31,
            ),
            (
                "Sao Paulo, BR",
                "Brazil, Sao Paulo, Sao Paulo (Roblox)",
                "128.116.95.20",
                112,
            ),
            (
                "Sydney, AU",
                "Australia, Sydney, New South Wales (Roblox)",
                "128.116.74.18",
                145,
            ),
            (
                "Singapore",
                "Singapore, Singapore (Roblox)",
                "128.116.54.33",
                88,
            ),
        ];

        let sample_idx = self.hud_preview_sample_idx.min(SAMPLE_SERVERS.len() - 1);
        let (_, sample_loc, sample_raw_ip, sample_ping) = SAMPLE_SERVERS[sample_idx];
        let sample_ip = crate::launcher::server_tracker::ServerTracker::format_server_ip_display(
            sample_raw_ip,
            self.config.hide_server_ip,
        );
        let preview_title = "OxideStrap - Connected to Server";
        let preview_message = format!(
            "{}\nServer IP: {} ({} ms)",
            sample_loc, sample_ip, sample_ping
        );

        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);

        // 1. Real-Time Live Server HUD Preview Card (always visible, updates instantly as settings change)
        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                crate::ui::icons::icon_heading(
                    ui,
                    &theme_palette,
                    crate::ui::icons::UiIcon::Globe,
                    tr(lang, UiKey::HudLivePreviewTitle),
                );
                ui.label(
                    egui::RichText::new(tr(lang, UiKey::HudLivePreviewSubtitle))
                        .size(11.0)
                        .weak(),
                );
            });
            ui.add_space(4.0);

            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(tr(lang, UiKey::HudSampleServerLabel))
                        .size(11.0)
                        .weak(),
                );
                for (idx, (chip_label, _, _, _)) in SAMPLE_SERVERS.iter().enumerate() {
                    if ui.selectable_label(sample_idx == idx, *chip_label).clicked() {
                        self.hud_preview_sample_idx = idx;
                    }
                }
            });

            if !self.config.enable_server_notification
                || !self.config.server_notify_top_right_overlay
            {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(tr(lang, UiKey::HudOffPreviewHint))
                        .size(10.8)
                        .color(egui::Color32::from_rgb(240, 195, 90)),
                );
            }

            ui.add_space(6.0);
            let live_opts = crate::ui::overlay_hud::OverlayOptions::from_config(&self.config)
                .with_session_seed(self.session_effect_seed);
            let anim_secs = self.hud_preview_started_at.elapsed().as_secs_f32();
            crate::ui::style::StyleManager::inset_frame(&theme_palette).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    self.hud_live_preview.render_live_preview_native(
                        ui,
                        preview_title,
                        &preview_message,
                        &live_opts,
                        anim_secs,
                    );
                });
            });

            let hud_preview_anim = self.config.overlay_show_map
                || self.config.theme_ambient_effects
                || self.config.active_custom_theme().is_some();
            if hud_preview_anim && !crate::launcher::gpu_driver::is_test_harness_active() {
                if let Some(interval) = self.adaptive_hud_repaint_interval() {
                    ui.ctx().request_repaint_after(interval);
                }
            }
        });

        ui.add_space(8.0);

        // 2. Full Plain-English Server HUD & Alerts Customization Controls
        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            crate::ui::icons::icon_heading(
                ui,
                &theme_palette,
                crate::ui::icons::UiIcon::Sliders,
                tr(lang, UiKey::HudSettingsTitle),
            );
                ui.add_space(4.0);

                let mut notif_changed = false;
                if ui
                    .checkbox(
                        &mut self.config.enable_server_notification,
                        egui::RichText::new(tr(lang, UiKey::HudEnableAlerts)).strong(),
                    )
                    .changed()
                {
                    notif_changed = true;
                }
                ui.label(
                    egui::RichText::new(tr(lang, UiKey::HudEnableAlertsDesc))
                        .size(11.0)
                        .weak(),
                );

                ui.add_space(6.0);
                ui.add_enabled_ui(self.config.enable_server_notification, |ui| {
                    if ui
                        .checkbox(
                            &mut self.config.server_notify_top_right_overlay,
                            tr(lang, UiKey::HudShowOnScreen),
                        )
                        .changed()
                    {
                        notif_changed = true;
                    }
                    ui.label(
                        egui::RichText::new(tr(lang, UiKey::HudShowOnScreenDesc))
                            .size(10.5)
                            .weak(),
                    );

                    ui.add_space(4.0);
                    if ui
                        .checkbox(
                            &mut self.config.server_notify_windows_toast,
                            tr(lang, UiKey::HudAlsoWindowsToast),
                        )
                        .changed()
                    {
                        notif_changed = true;
                    }
                    ui.label(
                        egui::RichText::new(tr(lang, UiKey::HudAlsoWindowsToastDesc))
                            .size(10.5)
                            .weak(),
                    );

                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);

                    // --- Map & Globe Customization ---
                    ui.label(
                        egui::RichText::new(tr(lang, UiKey::HudSectionMap))
                            .size(12.2)
                            .strong()
                            .color(egui::Color32::from_rgb(130, 215, 255)),
                    );
                    ui.add_space(4.0);

                    if ui
                        .checkbox(
                            &mut self.config.overlay_show_map,
                            tr(lang, UiKey::HudShowGlobeCheck),
                        )
                        .changed()
                    {
                        notif_changed = true;
                    }

                    if self.config.overlay_show_map {
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(16.0);
                            ui.label(
                                egui::RichText::new(tr(lang, UiKey::HudMapStyleLabel))
                                    .size(11.0)
                                    .strong(),
                            );
                            for style in crate::config::OverlayGlobeStyle::all() {
                                let style_lbl = match style {
                                    crate::config::OverlayGlobeStyle::WorldGlobe => {
                                        tr(lang, UiKey::MapStyleWorldGlobe)
                                    }
                                    crate::config::OverlayGlobeStyle::GlobeCloseUp => {
                                        tr(lang, UiKey::MapStyleGlobeCloseUp)
                                    }
                                    crate::config::OverlayGlobeStyle::CountryOnly => {
                                        tr(lang, UiKey::MapStyleCountryStates)
                                    }
                                };
                                if ui
                                    .selectable_label(
                                        self.config.overlay_globe_style == *style,
                                        style_lbl,
                                    )
                                    .on_hover_text(style.description())
                                    .clicked()
                                {
                                    self.config.overlay_globe_style = *style;
                                    notif_changed = true;
                                }
                            }
                        });

                        ui.add_space(4.0);
                        let hud_row_w = ui.available_width();
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(16.0);
                            ui.label(
                                egui::RichText::new(tr(lang, UiKey::HudMapZoomLabel))
                                    .size(11.0)
                                    .strong(),
                            );
                            let mut auto_zoom = self.config.overlay_map_custom_zoom.is_none();
                            if ui
                                .checkbox(&mut auto_zoom, tr(lang, UiKey::HudAutoFit))
                                .on_hover_text(
                                    "Automatically chooses the cleanest zoom level for the selected Map Style.",
                                )
                                .changed()
                            {
                                if auto_zoom {
                                    self.config.overlay_map_custom_zoom = None;
                                } else {
                                    let default_z = match self.config.overlay_globe_style {
                                        crate::config::OverlayGlobeStyle::WorldGlobe => 2.0,
                                        crate::config::OverlayGlobeStyle::GlobeCloseUp => 3.0,
                                        crate::config::OverlayGlobeStyle::CountryOnly => 2.5,
                                    };
                                    self.config.overlay_map_custom_zoom = Some(default_z);
                                }
                                notif_changed = true;
                            }

                            if hud_row_w >= 540.0 {
                                if let Some(ref mut zoom_val) = self.config.overlay_map_custom_zoom {
                                    if ui
                                        .add(
                                            egui::Slider::new(zoom_val, 1.0..=12.0)
                                                .step_by(0.1)
                                                .suffix("x")
                                                .fixed_decimals(1),
                                        )
                                        .on_hover_text(
                                            "Set how far zoomed-in the globe is around your game server (1.0x = wide view, 12.0x = very close).",
                                        )
                                        .changed()
                                    {
                                        notif_changed = true;
                                    }
                                }
                            }

                            for (lbl, z_val) in [
                                ("1.5x", 1.5_f32),
                                ("3.0x", 3.0_f32),
                                ("5.0x", 5.0_f32),
                                ("8.0x", 8.0_f32),
                            ] {
                                let selected = self
                                    .config
                                    .overlay_map_custom_zoom
                                    .map_or(false, |v| (v - z_val).abs() < 0.05);
                                if ui.selectable_label(selected, lbl).clicked() {
                                    self.config.overlay_map_custom_zoom = Some(z_val);
                                    notif_changed = true;
                                }
                            }
                        });
                        if hud_row_w < 540.0 {
                            if let Some(ref mut zoom_val) = self.config.overlay_map_custom_zoom {
                                ui.add_space(3.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.add_space(16.0);
                                    if ui
                                        .add(
                                            egui::Slider::new(zoom_val, 1.0..=12.0)
                                                .step_by(0.1)
                                                .suffix("x")
                                                .fixed_decimals(1),
                                        )
                                        .on_hover_text(
                                            "Set how far zoomed-in the globe is around your game server (1.0x = wide view, 12.0x = very close).",
                                        )
                                        .changed()
                                    {
                                        notif_changed = true;
                                    }
                                });
                            }
                        }

                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(16.0);
                            if ui
                                .checkbox(
                                    &mut self.config.overlay_show_state_borders,
                                    tr(lang, UiKey::HudShowStateBorders),
                                )
                                .on_hover_text(
                                    "Draws state, province, and prefecture border lines inside countries.",
                                )
                                .changed()
                            {
                                notif_changed = true;
                            }
                            ui.add_space(8.0);
                            if ui
                                .checkbox(
                                    &mut self.config.overlay_show_grid_lines,
                                    tr(lang, UiKey::HudShowGridLines),
                                )
                                .on_hover_text(
                                    "Draws subtle curved latitude and longitude lines across the globe.",
                                )
                                .changed()
                            {
                                notif_changed = true;
                            }
                        });

                        ui.add_space(4.0);
                        let beacon_row_w = ui.available_width();
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(16.0);
                            ui.label(
                                egui::RichText::new(tr(lang, UiKey::HudGlowPulseSpeed))
                                    .size(11.0)
                                    .weak(),
                            );
                            if ui
                                .add(
                                    egui::Slider::new(
                                        &mut self.config.overlay_beacon_pulse_speed,
                                        0.4..=2.5,
                                    )
                                    .step_by(0.1)
                                    .suffix("x")
                                    .fixed_decimals(1),
                                )
                                .on_hover_text(
                                    "Controls how fast the glowing server dot pulses on the globe.",
                                )
                                .changed()
                            {
                                notif_changed = true;
                            }
                            if beacon_row_w >= 580.0 {
                                ui.add_space(10.0);
                                ui.label(
                                    egui::RichText::new(tr(lang, UiKey::HudGlowingDotSize))
                                        .size(11.0)
                                        .weak(),
                                );
                                if ui
                                    .add(
                                        egui::Slider::new(
                                            &mut self.config.overlay_beacon_scale,
                                            0.7..=1.6,
                                        )
                                        .step_by(0.05)
                                        .suffix("x")
                                        .fixed_decimals(2),
                                    )
                                    .on_hover_text("Adjusts the size of the glowing location beacon.")
                                    .changed()
                                {
                                    notif_changed = true;
                                }
                            }
                        });
                        if beacon_row_w < 580.0 {
                            ui.add_space(3.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.add_space(16.0);
                                ui.label(
                                    egui::RichText::new(tr(lang, UiKey::HudGlowingDotSize))
                                        .size(11.0)
                                        .weak(),
                                );
                                if ui
                                    .add(
                                        egui::Slider::new(
                                            &mut self.config.overlay_beacon_scale,
                                            0.7..=1.6,
                                        )
                                        .step_by(0.05)
                                        .suffix("x")
                                        .fixed_decimals(2),
                                    )
                                    .on_hover_text("Adjusts the size of the glowing location beacon.")
                                    .changed()
                                {
                                    notif_changed = true;
                                }
                            });
                        }
                    }

                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);

                    // --- Flags, Names & Privacy ---
                    ui.label(
                        egui::RichText::new(tr(lang, UiKey::HudSectionFlags))
                            .size(12.2)
                            .strong()
                            .color(egui::Color32::from_rgb(130, 215, 255)),
                    );
                    ui.add_space(4.0);

                    if ui
                        .checkbox(
                            &mut self.config.overlay_show_flags,
                            tr(lang, UiKey::HudShowFlagsCheck),
                        )
                        .on_hover_text(
                            "Shows the country flag and state/province flag (when available) at their true official aspect ratios without stretching.",
                        )
                        .changed()
                    {
                        notif_changed = true;
                    }
                    if ui
                        .checkbox(
                            &mut self.config.overlay_show_formal_country_name,
                            tr(lang, UiKey::HudUseOfficialCountryNames),
                        )
                        .on_hover_text(
                            "Displays the formal national name next to the country flag instead of the shortened name.",
                        )
                        .changed()
                    {
                        notif_changed = true;
                    }
                    if ui
                        .checkbox(
                            &mut self.config.overlay_show_formal_state_name,
                            tr(lang, UiKey::HudUseOfficialStateNames),
                        )
                        .on_hover_text(
                            "Displays the official state or province title (e.g. State of California, Commonwealth of Virginia, State of Hesse) instead of the short name.",
                        )
                        .changed()
                    {
                        notif_changed = true;
                    }
                    if ui
                        .checkbox(
                            &mut self.config.overlay_show_coordinates,
                            tr(lang, UiKey::HudShowCoordinatesCheck),
                        )
                        .changed()
                    {
                        notif_changed = true;
                    }
                    if ui
                        .checkbox(
                            &mut self.config.hide_server_ip,
                            tr(lang, UiKey::HudHideServerIpCheck),
                        )
                        .on_hover_text(
                            "Replaces the server IPv4 address with [Hidden by Privacy Mode] in HUD popups, Windows notifications, Dashboard, and Server History.",
                        )
                        .changed()
                    {
                        notif_changed = true;
                    }

                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);

                    // --- Screen Position, Duration & High-Ping Alert ---
                    ui.label(
                        egui::RichText::new(tr(lang, UiKey::HudSectionTiming))
                            .size(12.2)
                            .strong()
                            .color(egui::Color32::from_rgb(130, 215, 255)),
                    );
                    ui.add_space(4.0);

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(tr(lang, UiKey::HudScreenCornerLabel))
                                .size(11.0)
                                .strong(),
                        );
                        for pos in crate::config::OverlayPosition::all() {
                            let pos_lbl = match pos {
                                crate::config::OverlayPosition::TopRight => {
                                    tr(lang, UiKey::CornerTopRight)
                                }
                                crate::config::OverlayPosition::TopLeft => {
                                    tr(lang, UiKey::CornerTopLeft)
                                }
                                crate::config::OverlayPosition::BottomRight => {
                                    tr(lang, UiKey::CornerBottomRight)
                                }
                                crate::config::OverlayPosition::BottomLeft => {
                                    tr(lang, UiKey::CornerBottomLeft)
                                }
                            };
                            if ui
                                .selectable_label(self.config.overlay_position == *pos, pos_lbl)
                                .clicked()
                            {
                                self.config.overlay_position = *pos;
                                notif_changed = true;
                            }
                        }
                    });

                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(tr(lang, UiKey::HudStayOnScreenLabel))
                                .size(11.0)
                                .strong(),
                        );
                        if ui
                            .add(
                                egui::Slider::new(&mut self.config.overlay_duration_secs, 2.0..=12.0)
                                    .step_by(0.5)
                                    .suffix(" s")
                                    .fixed_decimals(1),
                            )
                            .on_hover_text(
                                "How many seconds the HUD stays on screen before fading out (hovering pauses the timer).",
                            )
                            .changed()
                        {
                            notif_changed = true;
                        }
                    });

                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(tr(lang, UiKey::HudHighPingLabel))
                                .size(11.0)
                                .strong(),
                        );
                        if ui
                            .add(
                                egui::DragValue::new(&mut self.config.high_ping_alert_threshold_ms)
                                    .range(0..=2000)
                                    .speed(5.0)
                                    .suffix(" ms"),
                            )
                            .on_hover_text(
                                "Turns the HUD border, globe glow, and ping badge crimson red when ping goes above this number (0 = off).",
                            )
                            .changed()
                        {
                            notif_changed = true;
                        }
                        for (preset_lbl, preset_val) in [
                            (tr(lang, UiKey::HudOffLabel), 0u32),
                            ("100 ms", 100u32),
                            ("150 ms", 150u32),
                            ("200 ms", 200u32),
                        ] {
                            if ui
                                .selectable_label(
                                    self.config.high_ping_alert_threshold_ms == preset_val,
                                    preset_lbl,
                                )
                                .clicked()
                            {
                                self.config.high_ping_alert_threshold_ms = preset_val;
                                notif_changed = true;
                            }
                        }
                    });
                });

                if notif_changed {
                    self.save_config_if_autosave();
                }

                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(tr(lang, UiKey::HudPopOutBtn))
                        .on_hover_text(
                            "Briefly shows this sample HUD in your chosen screen corner on your real monitor.",
                        )
                        .clicked()
                    {
                        crate::launcher::notification::OsNotifier::send_notification_with_options(
                            preview_title,
                            &preview_message,
                            false,
                            true,
                        );
                    }

                    if ui
                        .button(tr(lang, UiKey::HudTestWindowsBtn))
                        .on_hover_text("Sends a sample standard Windows desktop notification.")
                        .clicked()
                    {
                        crate::launcher::notification::OsNotifier::send_notification_with_options(
                            preview_title,
                            &preview_message,
                            true,
                            false,
                        );
                    }

                    if ui
                        .button(tr(lang, UiKey::HudShowActiveNowBtn))
                        .on_hover_text(
                            "Shows the HUD for your currently running Roblox game server.",
                        )
                        .clicked()
                    {
                        self.show_active_server_hud();
                    }

                    if ui
                        .button(tr(lang, UiKey::HudResetDefaultsBtn))
                        .on_hover_text("Restores all Server HUD layout, zoom, flag, and timing settings to defaults.")
                        .clicked()
                    {
                        self.config.enable_server_notification = true;
                        self.config.server_notify_windows_toast = false;
                        self.config.server_notify_top_right_overlay = true;
                        self.config.overlay_duration_secs = 4.35;
                        self.config.overlay_position = crate::config::OverlayPosition::TopRight;
                        self.config.overlay_globe_style =
                            crate::config::OverlayGlobeStyle::WorldGlobe;
                        self.config.overlay_show_map = true;
                        self.config.overlay_map_custom_zoom = None;
                        self.config.overlay_show_state_borders = true;
                        self.config.overlay_show_grid_lines = true;
                        self.config.overlay_show_flags = true;
                        self.config.overlay_show_formal_country_name = true;
                        self.config.overlay_show_formal_state_name = true;
                        self.config.overlay_show_coordinates = true;
                        self.config.overlay_beacon_pulse_speed = 1.0;
                        self.config.overlay_beacon_scale = 1.0;
                        self.config.high_ping_alert_threshold_ms = 150;
                        self.save_config_if_autosave();
                        self.status_msg = Some((
                            "Reset Server HUD settings to defaults.".to_string(),
                            false,
                            Instant::now(),
                        ));
                    }
                });
            });
    }

    fn render_performance_os_gpu_latency(&mut self, ui: &mut egui::Ui) {
        use crate::ui::i18n::{effective_language, tr_str};
        use crate::ui::icons::{icon_heading, UiIcon};

        let ui_lang = effective_language(&self.config);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);

        ui.label(
            egui::RichText::new(tr_str(
                ui_lang,
                "Zero-downgrade Windows OS, CPU, memory, timer, GPU driver, and input-pipeline optimizations applied strictly while Roblox Player or Studio runs.",
            ))
            .weak()
            .size(11.5),
        );
        ui.add_space(8.0);

        // Card 1: CPU, Process & Memory Pacing
        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            icon_heading(
                ui,
                &theme_palette,
                UiIcon::CpuGpu,
                tr_str(ui_lang, "CPU, Process & Memory Pacing"),
            );
            ui.add_space(4.0);

            ui.checkbox(&mut self.config.high_priority_process, "Boost Roblox Process Priority (Above Normal)");
            ui.label(egui::RichText::new("Elevates Roblox threads to ABOVE_NORMAL_PRIORITY_CLASS to prevent CPU thread preemption and micro-stuttering from background applications.").size(11.0).weak());

            ui.add_space(6.0);
            ui.checkbox(&mut self.config.pin_p_cores_enabled, "Smart Hybrid P-Core / AMD X3D V-Cache Pinning (Soft CPU Sets)");
            ui.label(egui::RichText::new("Softly guides Player and Studio onto Intel/AMD Performance cores or the larger-L3 X3D V-Cache CCD. Automatically no-ops on uniform non-hybrid CPUs.").size(11.0).weak());

            ui.add_space(6.0);
            ui.checkbox(&mut self.config.protect_memory_priority, "Protect Working-Set Memory Priority (Prevent Paging Stutters)");
            ui.label(egui::RichText::new("Keeps Roblox Player and Studio at Normal memory priority so Windows does not trim scene assets to standby memory during background switches.").size(11.0).weak());

            ui.add_space(6.0);
            ui.checkbox(&mut self.config.fast_launch_cache_enabled, "Pre-cache FastFlags & Mods (Reduces Load Time)");
            ui.label(egui::RichText::new("Fingerprints mods and caches preflight launch state so repeated Roblox launches skip unchanged file copies.").size(11.0).weak());

            ui.add_space(6.0);
            if ui.checkbox(&mut self.config.disable_crash_handler, "Disable Roblox Crash Handler (RobloxCrashHandler.exe)").changed() {
                let _ = crate::launcher::process::configure_crash_handler_for_installed(self.config.disable_crash_handler);
                self.save_config_if_autosave();
            }
            ui.label(egui::RichText::new("Neutralizes RobloxCrashHandler.exe on launch to prevent lingering headless zombie processes in Task Manager, suppress crash dialogs, and block telemetry.").size(11.0).weak());
        });

        ui.add_space(10.0);

        // Card 2: Timers, Power & Input Linearity
        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            icon_heading(
                ui,
                &theme_palette,
                UiIcon::Lightning,
                tr_str(ui_lang, "Timers, Power & Input Linearity"),
            );
            ui.add_space(4.0);

            ui.checkbox(&mut self.config.high_res_timer_enabled, "Windows High-Resolution Multimedia Timer (1.0ms / 0.5ms Period)");
            ui.label(egui::RichText::new("Engages high-resolution OS timer during Roblox Player and Studio sessions (with Win11 watcher throttling opt-out) for tighter frame pacing.").size(11.0).weak());

            ui.add_space(6.0);
            ui.checkbox(&mut self.config.sub_ms_timer_enabled, "0.5ms Sub-Millisecond Scheduler Timer (NtSetTimerResolution)");
            ui.label(egui::RichText::new("Requests the platform's finest supported clock period (~0.5ms on modern Windows) whenever the high-resolution timer is active.").size(11.0).weak());

            ui.add_space(6.0);
            ui.checkbox(&mut self.config.auto_best_performance_power, "Auto Best-Performance Power Mode During Sessions (AC Power Only)");
            ui.label(egui::RichText::new("Switches Windows to Best Performance while Player or Studio runs on wall power and automatically restores your exact prior power mode when closed (crash-safe).").size(11.0).weak());

            ui.add_space(6.0);
            if ui
                .checkbox(
                    &mut self.config.auto_windows_game_mode,
                    "Auto Windows Game Mode During Sessions (Crash-Safe Auto-Restore)",
                )
                .changed()
            {
                self.save_config_if_autosave();
            }
            ui.label(egui::RichText::new("Ensures Windows Game Mode (AutoGameModeEnabled=1) is active during Roblox Player and Studio sessions to suppress background Windows preemptions for tighter 1% low frametimes, restoring your prior setting on exit.").size(11.0).weak());

            ui.add_space(6.0);
            if ui
                .checkbox(
                    &mut self.config.disable_mouse_accel_while_playing,
                    "Disable Windows Mouse Acceleration While Playing (1:1 Raw Pointer, Auto-Restore)",
                )
                .changed()
            {
                self.save_config_if_autosave();
            }
            ui.label(egui::RichText::new("Temporarily turns off Windows Enhance Pointer Precision (SPI_SETMOUSE) strictly while Roblox Player or Studio runs, restoring your exact prior mouse settings on exit (crash-safe).").size(11.0).weak());
        });

        ui.add_space(10.0);

        // Card 3: GPU & Display Pipeline
        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            icon_heading(
                ui,
                &theme_palette,
                UiIcon::Eye,
                tr_str(ui_lang, "GPU & Display Pipeline"),
            );
            ui.add_space(4.0);
            self.render_gpu_recommendation_strip(ui, &theme_palette, ui_lang, true);
            ui.add_space(4.0);

            let mut gpu_policy_changed = false;
            if ui.checkbox(&mut self.config.gpu_driver_max_perf_enabled, "GPU Driver Max Performance & Shader Cache (NVIDIA / AMD / Intel)").changed() {
                gpu_policy_changed = true;
            }
            ui.label(egui::RichText::new("Applies lossless per-app/session GPU clock boost & shader cache tuning (NVIDIA NVAPI Max Perf + Shader Cache, AMD ADLX Chill-Off, Intel IGCL Endurance Gaming Off on AC).").size(11.0).weak());

            ui.add_space(6.0);
            let mut ll_mode = self.config.effective_gpu_low_latency_mode();
            ui.horizontal_wrapped(|ui| {
                ui.label("GPU Driver Low-Latency Mode (NVIDIA / AMD / Intel):");
                if ui
                    .selectable_value(
                        &mut ll_mode,
                        crate::config::GpuLowLatencyMode::Off,
                        "Off",
                    )
                    .changed()
                    || ui
                        .selectable_value(
                            &mut ll_mode,
                            crate::config::GpuLowLatencyMode::On,
                            "On",
                        )
                        .changed()
                    || ui
                        .selectable_value(
                            &mut ll_mode,
                            crate::config::GpuLowLatencyMode::Ultra,
                            "Ultra (Lowest Lag)",
                        )
                        .changed()
                {
                    self.config.set_gpu_low_latency_mode(ll_mode);
                    gpu_policy_changed = true;
                }
            });
            ui.label(egui::RichText::new("Ultra enables NVIDIA NVAPI Ultra Low Latency (Just-In-Time submission), Intel Xe Boost Mode (with automatic fallback), and AMD Anti-Lag + Radeon Enhanced Sync Off without altering graphics quality.").size(11.0).weak());

            ui.add_space(6.0);
            if ui.checkbox(&mut self.config.enforce_dedicated_gpu, "Enforce Dedicated GPU Preference for Player & Studio (Titlebar-Safe)").changed() {
                gpu_policy_changed = true;
            }
            ui.label(egui::RichText::new("Registers High Performance GPU (GpuPreference=2) for RobloxPlayerBeta.exe and RobloxStudioBeta.exe while keeping Studio's Qt6 native titlebar untouched.").size(11.0).weak());

            ui.add_space(6.0);
            if ui
                .checkbox(
                    &mut self.config.vulkan_dxgi_layered_present,
                    "NVIDIA Vulkan DXGI Layered Swapchain (Low-Latency Independent Flip / VRR)",
                )
                .changed()
            {
                gpu_policy_changed = true;
            }
            ui.label(egui::RichText::new("When Vulkan is active on NVIDIA GPUs, configures NVAPI OGL_CPL_PREFER_DXPRESENT=Prefer Layered on DXGI Swapchain so borderless/windowed Vulkan gets Independent Flip & VRR presentation.").size(11.0).weak());

            ui.add_space(6.0);
            if ui
                .checkbox(
                    &mut self.config.clean_conflicting_fullscreen_compat,
                    "Auto-Clean Conflicting Fullscreen-Opt Compat Layers (Win11 Flip Model)",
                )
                .changed()
            {
                gpu_policy_changed = true;
            }
            ui.label(egui::RichText::new("Strips ONLY DISABLEDXMAXIMIZEDWINDOWEDMODE from HKCU AppCompatFlags\\Layers for RobloxPlayerBeta.exe so Windows 11 Independent Flip stays active (preserves unrelated flags and never touches Studio).").size(11.0).weak());

            if gpu_policy_changed {
                self.save_config_if_autosave();
                self.cached_perf_diag = None;
                if !crate::launcher::gpu_driver::is_test_harness_active() {
                    let policy = crate::launcher::gpu_driver::GpuTuningPolicy::from_config(&self.config);
                    let _ = crate::launcher::gpu_driver::sync_gpu_presentation_force_with_policy(
                        self.config.target_fps,
                        policy,
                    );
                }
            }
        });

        // Poll background on-demand micro-benchmark if running
        if let Some(ref rx) = self.latency_bench_rx {
            match rx.try_recv() {
                Ok(res) => {
                    self.latency_bench_result = Some(res);
                    self.latency_bench_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.latency_bench_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ui.ctx().request_repaint_after(Duration::from_millis(120));
                }
            }
        }

        // Compact Live Zero-Downgrade Runtime & Input Latency Diagnostics Card (cached, refreshed every 15s or on manual Refresh)
        ui.add_space(10.0);
        let refresh_diag = self
            .cached_perf_diag
            .as_ref()
            .map_or(true, |(_, _, _, _, ts)| ts.elapsed() >= Duration::from_secs(15));
        if refresh_diag {
            let topo = crate::launcher::perf_runtime::detect_cpu_topology().clone();
            let timer = crate::launcher::perf_runtime::query_timer_diagnostics();
            let apis = crate::launcher::gpu_driver::probe_vendor_driver_apis();
            let audit = crate::launcher::perf_runtime::probe_input_latency_audit();
            self.cached_perf_diag = Some((topo, timer, apis, audit, Instant::now()));
        }
        let mut clean_fso_now = false;
        let mut start_latency_bench = false;
        let mut refresh_diag_manual = false;
        if let Some((ref topo, ref timer, ref apis, ref audit, _)) = self.cached_perf_diag {
            crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(tr_str(
                            ui_lang,
                            "Live Zero-Downgrade Runtime Diagnostics (Read-Only)",
                        ))
                        .strong()
                        .size(12.0)
                        .color(theme_palette.accent_primary),
                    );
                    if ui
                        .small_button(tr_str(ui_lang, "Refresh Diagnostics"))
                        .clicked()
                    {
                        refresh_diag_manual = true;
                    }
                });
                    ui.add_space(4.0);
                    ui.monospace(
                        egui::RichText::new(format!(
                            "CPU Pinning Strategy : {}",
                            topo.strategy.summary_label()
                        ))
                        .size(10.5),
                    );
                    let timer_line = if timer.supported {
                        format!(
                            "OS Timer Resolution  : {:.3} ms active (range {:.3} ms - {:.3} ms)",
                            timer.current_ms, timer.min_ms, timer.max_ms
                        )
                    } else {
                        "OS Timer Resolution  : Unavailable on this platform".to_string()
                    };
                    ui.monospace(egui::RichText::new(timer_line).size(10.5));
                    ui.monospace(
                        egui::RichText::new(format!(
                            "Vendor Driver SDKs   : NVIDIA NVAPI [{}] | AMD ADLX [{}] | Intel IGCL [{}] | Mode: {}",
                            if apis.nvapi_dll_present { "Ready" } else { "Not Found" },
                            if apis.amd_adlx_dll_present { "Ready" } else { "Not Found" },
                            if apis.intel_igcl_dll_present { "Ready" } else { "Not Found" },
                            self.config.effective_gpu_low_latency_mode().label(),
                        ))
                        .size(10.5),
                    );
                    let gm_label = match timer.windows_game_mode_enabled {
                        Some(true) => "Enabled",
                        Some(false) => "Disabled (recommended: enable in Windows Settings -> Gaming -> Game Mode)",
                        None => "Default (Windows Managed)",
                    };
                    ui.monospace(
                        egui::RichText::new(format!("Windows Game Mode    : {}", gm_label))
                            .size(10.5),
                    );
                    let global_tr_label = match timer.global_timer_requests_enabled {
                        Some(true) => "Enabled (Win11 propagates 0.5ms timer globally across Player & Studio)",
                        Some(false) | None => "Per-Process Only (Win11 22H2+ isolates external timer requests)",
                    };
                    ui.monospace(
                        egui::RichText::new(format!(
                            "Win11 Global Timer   : {}",
                            global_tr_label
                        ))
                        .size(10.5),
                    );
                    let ptr_label = match audit.pointer_precision_enabled {
                        Some(false) => "OFF (1:1 Raw Linear)",
                        Some(true) if self.config.disable_mouse_accel_while_playing => {
                            "ON on Desktop (Auto-Disabled During Roblox/Studio Sessions)"
                        }
                        Some(true) => "ON (Enhance Pointer Precision active)",
                        None => "Unknown",
                    };
                    let fk_label = match audit.filter_keys_enabled {
                        Some(true) => "ON (WARNING: adds 300-1000ms key delay!)",
                        Some(false) => "OFF",
                        None => "Unknown",
                    };
                    let mpo_label = if audit.mpo_disabled_in_registry {
                        "Disabled (OverlayTestMode=5)"
                    } else {
                        "Enabled (Default)"
                    };
                    let hags_label = match audit.hags_enabled {
                        Some(true) => "On",
                        Some(false) => "Off",
                        None => "Default",
                    };
                    let vbs_label = match audit.vbs_hvci_enabled {
                        Some(true) => "On",
                        Some(false) => "Off",
                        None => "Unknown",
                    };
                    ui.monospace(
                        egui::RichText::new(format!(
                            "Mouse & Key Pipeline : Pointer Accel [{}] | FilterKeys [{}]",
                            ptr_label, fk_label
                        ))
                        .size(10.5),
                    );
                    ui.monospace(
                        egui::RichText::new(format!(
                            "DXGI & OS Pipeline   : MPO [{}] | HAGS [{}] | VBS/HVCI [{}] | FSO Conflicts [{}]",
                            mpo_label,
                            hags_label,
                            vbs_label,
                            audit.conflicting_fso_layers.len()
                        ))
                        .size(10.5),
                    );
                    if let Some((dvr_line, is_warn)) =
                        Self::format_game_dvr_status_line(audit.game_dvr_capture_enabled)
                    {
                        let dvr_color = if is_warn {
                            egui::Color32::from_rgb(255, 195, 95)
                        } else {
                            egui::Color32::from_rgb(130, 240, 175)
                        };
                        ui.monospace(egui::RichText::new(dvr_line).size(10.5).color(dvr_color));
                    }
                    if !audit.conflicting_fso_layers.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(
                                egui::Color32::from_rgb(255, 195, 95),
                                egui::RichText::new(format!(
                                    "Found {} conflicting DISABLEDXMAXIMIZEDWINDOWEDMODE entry for RobloxPlayerBeta.exe.",
                                    audit.conflicting_fso_layers.len()
                                ))
                                .size(10.5),
                            );
                            if ui.small_button("Clean FSO Compat Now").clicked() {
                                clean_fso_now = true;
                            }
                        });
                    }
                    let bottlenecks = crate::launcher::perf_runtime::summarize_latency_bottlenecks(
                        audit,
                        timer,
                        &self.config,
                    );
                    ui.add_space(4.0);
                    if bottlenecks.is_empty() {
                        ui.colored_label(
                            egui::Color32::from_rgb(130, 240, 175),
                            egui::RichText::new(
                                "Input Latency Audit: All deterministic checks look clean!",
                            )
                            .size(10.5)
                            .strong(),
                        );
                    } else {
                        for item in &bottlenecks {
                            ui.colored_label(
                                egui::Color32::from_rgb(255, 210, 120),
                                egui::RichText::new(format!("* {}", item)).size(10.5),
                            );
                        }
                    }

                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        let bench_running = self.latency_bench_rx.is_some();
                        let btn_text = if bench_running {
                            "Measuring Timer & Mouse Hz (move mouse)..."
                        } else {
                            "[Measure Timer Jitter & Mouse Hz (3s)]"
                        };
                        if ui
                            .add_enabled(!bench_running, egui::Button::new(btn_text))
                            .on_hover_text(
                                "On-demand 3-second local verifier (0% CPU during gameplay): measures real OS sleep(1ms) wakeup jitter and live WM_INPUT mouse polling rate in Hz.",
                            )
                            .clicked()
                        {
                            start_latency_bench = true;
                        }
                        if bench_running {
                            ui.colored_label(
                                egui::Color32::from_rgb(120, 215, 255),
                                egui::RichText::new("Move your mouse in steady circles for 2 seconds...")
                                    .size(10.5),
                            );
                        }
                    });
                    if let Some((ref jitter, ref mouse)) = self.latency_bench_result {
                        ui.add_space(3.0);
                        ui.monospace(
                            egui::RichText::new(format!(
                                "Measured Timer Jitter: p50 = {:.2} ms | p99 = {:.2} ms | max = {:.2} ms ({} samples)",
                                jitter.p50_ms, jitter.p99_ms, jitter.max_ms, jitter.samples
                            ))
                            .size(10.5)
                            .color(egui::Color32::from_rgb(150, 240, 200)),
                        );
                        let mouse_line = if mouse.samples > 0 {
                            format!(
                                "Measured Mouse Poll  : ~{} Hz (avg {:.2} ms, p99 {:.2} ms, {} HID packets)",
                                mouse.estimated_hz,
                                mouse.avg_interval_ms,
                                mouse.p99_interval_ms,
                                mouse.samples
                            )
                        } else {
                            "Measured Mouse Poll  : No mouse motion detected during 2s capture -- click again and wiggle mouse!".to_string()
                        };
                        ui.monospace(
                            egui::RichText::new(mouse_line)
                                .size(10.5)
                                .color(egui::Color32::from_rgb(150, 240, 200)),
                        );
                    }

                    if timer.global_timer_requests_enabled != Some(true) {
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(
                                    "Optional Win11 tip: enable GlobalTimerResolutionRequests (one-time elevated cmd, reboot once) so Roblox inherits OxideStrap's 0.5ms timer:",
                                )
                                .size(10.5)
                                .weak(),
                            );
                            if ui
                                .small_button("Copy Admin Command")
                                .on_hover_text("Copies the reg add command to your clipboard (OxideStrap never requests UAC elevation)")
                                .clicked()
                            {
                                let cmd = r#"reg add "HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\kernel" /v GlobalTimerResolutionRequests /t REG_DWORD /d 1 /f"#;
                                ui.output_mut(|o| o.copied_text = cmd.to_string());
                                self.status_msg = Some((
                                    "Copied Win11 GlobalTimerResolutionRequests reg command to clipboard!".to_string(),
                                    false,
                                    Instant::now(),
                                ));
                            }
                        });
                    }
                });
        }
        if refresh_diag_manual {
            self.cached_perf_diag = None;
        }
        if clean_fso_now {
            let cleaned = crate::launcher::gpu_driver::clean_conflicting_fso_compat_layers_for_player();
            self.cached_perf_diag = None;
            self.status_msg = Some((
                format!(
                    "Cleaned {} conflicting DISABLEDXMAXIMIZEDWINDOWEDMODE compat entry(s) for RobloxPlayerBeta.exe.",
                    cleaned
                ),
                false,
                Instant::now(),
            ));
        }
        if start_latency_bench && self.latency_bench_rx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            self.latency_bench_rx = Some(rx);
            std::thread::spawn(move || {
                let jitter = crate::launcher::perf_runtime::measure_timer_wakeup_jitter_ms(60);
                let mouse = crate::launcher::perf_runtime::measure_mouse_polling_rate_hz(2000);
                let _ = tx.send((jitter, mouse));
            });
        }
    }

    fn render_plain_auto_update_toggles(
        &mut self,
        ui: &mut egui::Ui,
        ui_lang: crate::ui::i18n::AppLanguage,
    ) {
        use crate::ui::i18n::tr_str;

        let mut changed = false;
        if ui
            .checkbox(
                &mut self.config.auto_update_oxidestrap,
                tr_str(ui_lang, "Automatically update OxideStrap"),
            )
            .on_hover_text(tr_str(
                ui_lang,
                "Automatically checks GitHub Releases for newer verified OxideStrap updates.",
            ))
            .changed()
        {
            self.config.auto_check_launcher_updates = self.config.auto_update_oxidestrap;
            changed = true;
        }
        if ui
            .checkbox(
                &mut self.config.auto_update_roblox_player,
                tr_str(ui_lang, "Automatically update Roblox Player"),
            )
            .on_hover_text(tr_str(
                ui_lang,
                "Checks for and downloads newer official Roblox Player builds automatically on launch.",
            ))
            .changed()
        {
            changed = true;
        }
        if ui
            .checkbox(
                &mut self.config.auto_update_roblox_studio,
                tr_str(ui_lang, "Automatically update Roblox Studio"),
            )
            .on_hover_text(tr_str(
                ui_lang,
                "Checks for and downloads newer official Roblox Studio builds automatically on launch.",
            ))
            .changed()
        {
            changed = true;
        }
        if ui
            .checkbox(
                &mut self.config.splash_auto_launch_after_update,
                tr_str(ui_lang, "Launch automatically after it's done"),
            )
            .on_hover_text(tr_str(
                ui_lang,
                "Automatically opens Roblox after the Splash Window finishes downloading an update.",
            ))
            .changed()
        {
            changed = true;
        }

        if changed {
            self.save_config_if_autosave();
        }
    }

    fn render_installation(&mut self, ui: &mut egui::Ui) {
        use crate::ui::i18n::{effective_language, tr, tr_str, UiKey};
        use crate::ui::icons::UiIcon;
        use crate::ui::tabs::SetupSubTab;

        let ui_lang = effective_language(&self.config);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);

        crate::ui::icons::icon_heading(
            ui,
            &theme_palette,
            UiIcon::Setup,
            tr(ui_lang, UiKey::TabSetupMaintenance),
        );
        ui.add_space(4.0);
        ui.label(tr_str(
            ui_lang,
            "Manage Roblox Player & Studio installations, updates, version rollbacks, Windows protocols, shortcuts, and storage cleanup.",
        ));
        ui.add_space(6.0);

        crate::ui::tabs::render_subtab_bar(
            ui,
            &theme_palette,
            &mut self.qol.setup_sub_tab,
            &[
                (
                    SetupSubTab::UpdatesInstall,
                    UiIcon::Download,
                    tr_str(ui_lang, "Updates & Install"),
                ),
                (
                    SetupSubTab::VersionsRollback,
                    UiIcon::History,
                    tr_str(ui_lang, "Versions & Rollback"),
                ),
                (
                    SetupSubTab::ProtocolsShortcuts,
                    UiIcon::Link,
                    tr_str(ui_lang, "Protocols & Shortcuts"),
                ),
                (
                    SetupSubTab::CacheStorage,
                    UiIcon::FolderClean,
                    tr_str(ui_lang, "Cache & Storage"),
                ),
            ],
        );
        ui.add_space(10.0);

        match self.qol.setup_sub_tab {
            SetupSubTab::UpdatesInstall => self.render_setup_updates_and_install(ui),
            SetupSubTab::VersionsRollback => self.render_setup_versions_and_rollback(ui),
            SetupSubTab::ProtocolsShortcuts => self.render_setup_protocols_and_shortcuts(ui),
            SetupSubTab::CacheStorage => self.render_setup_cache_and_storage(ui),
        }
    }

    fn render_setup_protocols_and_shortcuts(&mut self, ui: &mut egui::Ui) {
        use crate::ui::icons::{icon_heading, UiIcon};
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);

        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            icon_heading(
                ui,
                &theme_palette,
                UiIcon::Link,
                "Installation & Protocol Registration",
            );
            ui.add_space(6.0);

            if self.is_registered {
                if self.is_studio_registered {
                    ui.colored_label(
                        egui::Color32::GREEN,
                        "OxideStrap is registered for roblox-player:// (Play) and roblox-studio:// (Website Edit).",
                    );
                } else {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 205, 80),
                        "OxideStrap handles roblox-player://, while roblox-studio:// (Website Edit) is pointing elsewhere.",
                    );
                }
                ui.add_space(4.0);
                match &self.model_assoc_status {
                    crate::installer::registry::ModelAssociationStatus::Registered => {
                        ui.colored_label(
                            egui::Color32::GREEN,
                            "Model files (.rbxm / .rbxmx) open directly in Roblox Studio via OxideStrap.",
                        );
                    }
                    crate::installer::registry::ModelAssociationStatus::OverriddenByUserChoice(prog_id) => {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 205, 80),
                            format!(
                                "Model files (.rbxm) are currently overridden by Windows Default Apps ({}). Right-click a .rbxm file -> Open with -> Choose another app -> OxideStrap -> Always.",
                                prog_id
                            ),
                        );
                    }
                    crate::installer::registry::ModelAssociationStatus::NotRegistered => {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 205, 80),
                            "Model files (.rbxm / .rbxmx) are not bound to OxideStrap yet.",
                        );
                    }
                }
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if !self.is_studio_registered
                        && ui.button("Bind Website Edit (roblox-studio://) to OxideStrap").clicked()
                    {
                        let target_exe = Installer::get_target_exe_path();
                        match crate::installer::registry::RegistryManager::register_studio_protocols(&target_exe) {
                            Ok(_) => {
                                self.is_studio_registered = Installer::is_studio_registered();
                                self.model_assoc_status = Installer::model_file_association_status();
                                self.status_msg = Some((
                                    "Registered roblox-studio:// Website Edit and .rbxm / .rbxmx handlers to OxideStrap!".to_string(),
                                    false,
                                    Instant::now(),
                                ));
                            }
                            Err(e) => self.status_msg = Some((e, true, Instant::now())),
                        }
                    }
                    if !matches!(
                        self.model_assoc_status,
                        crate::installer::registry::ModelAssociationStatus::Registered
                    ) && ui.button("Bind .rbxm / .rbxmx Model Files to OxideStrap").clicked()
                    {
                        let target_exe = Installer::get_target_exe_path();
                        match crate::installer::registry::RegistryManager::register_model_file_associations(&target_exe) {
                            Ok(_) => {
                                self.model_assoc_status = Installer::model_file_association_status();
                                self.status_msg = Some((
                                    "Registered .rbxm and .rbxmx model files to open in Roblox Studio via OxideStrap!".to_string(),
                                    false,
                                    Instant::now(),
                                ));
                            }
                            Err(e) => self.status_msg = Some((e, true, Instant::now())),
                        }
                    }
                    if ui.button("Re-Register Player & Studio Protocols").clicked() {
                        match Installer::install() {
                            Ok(_) => {
                                self.is_registered = Installer::is_installed();
                                self.is_studio_registered = Installer::is_studio_registered();
                                self.model_assoc_status = Installer::model_file_association_status();
                                self.status_msg = Some((
                                    "Re-registered roblox-player://, roblox-studio://, and .rbxm / .rbxmx handlers!".to_string(),
                                    false,
                                    Instant::now(),
                                ));
                            }
                            Err(e) => self.status_msg = Some((e, true, Instant::now())),
                        }
                    }
                    if ui.button("Unregister Protocol Handlers").clicked() {
                        match Installer::uninstall() {
                            Ok(_) => {
                                self.is_registered = false;
                                self.is_studio_registered = false;
                                self.model_assoc_status = crate::installer::registry::ModelAssociationStatus::NotRegistered;
                                self.status_msg = Some(("Unregistered successfully.".to_string(), false, Instant::now()));
                            }
                            Err(e) => self.status_msg = Some((e, true, Instant::now())),
                        }
                    }
                });
            } else {
                ui.colored_label(egui::Color32::YELLOW, "OxideStrap is not registered as the default launcher.");
                ui.add_space(8.0);
                if ui.button("Register OxideStrap as Default Launcher").clicked() {
                    match Installer::install() {
                        Ok(_) => {
                            self.is_registered = true;
                            self.is_studio_registered = Installer::is_studio_registered();
                            self.model_assoc_status = Installer::model_file_association_status();
                            self.status_msg = Some(("Installed and registered successfully!".to_string(), false, Instant::now()));
                        }
                        Err(e) => self.status_msg = Some((e, true, Instant::now())),
                    }
                }
            }
        });

        ui.add_space(10.0);

        if self.last_shortcut_poll.elapsed() >= Duration::from_secs(2) {
            self.last_shortcut_poll = Instant::now();
            self.spawn_shortcut_probe();
        }

        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            icon_heading(
                ui,
                &theme_palette,
                UiIcon::ExternalLink,
                "Desktop & Taskbar Shortcuts",
            );
            ui.add_space(4.0);
            ui.label(
                "Missed the shortcut option during installation? Send OxideStrap to your Desktop, pin it to your Taskbar, or both. \
                If a shortcut is already there, OxideStrap will let you know and ask before replacing it.",
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Current Shortcut Status:").strong());
                if self.cached_desktop_shortcut_exists {
                    ui.colored_label(egui::Color32::from_rgb(80, 225, 130), "[Desktop: Present]");
                } else {
                    ui.colored_label(egui::Color32::from_rgb(150, 160, 175), "[Desktop: Not Added]");
                }
                if self.cached_taskbar_shortcut_exists {
                    ui.colored_label(egui::Color32::from_rgb(80, 225, 130), "[Taskbar: Pinned]");
                } else {
                    ui.colored_label(egui::Color32::from_rgb(150, 160, 175), "[Taskbar: Not Pinned]");
                }
            });
            if !self.cached_taskbar_shortcut_exists {
                ui.add_space(2.0);
                ui.weak("Windows 11 24H2+ blocks silent programmatic taskbar pinning; right-click the Desktop/Start shortcut and pick 'Pin to taskbar' if Windows blocks automatic pinning.");
            }
            ui.add_space(6.0);
            self.render_shortcut_buttons_inline(ui);
        });
    }

    fn render_setup_updates_and_install(&mut self, ui: &mut egui::Ui) {
        use crate::ui::i18n::{effective_language, tr_str};
        use crate::ui::icons::{icon_heading, UiIcon};
        let ui_lang = effective_language(&self.config);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);

        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            icon_heading(
                ui,
                &theme_palette,
                UiIcon::Refresh,
                tr_str(ui_lang, "Auto-Update Roblox Player & Roblox Studio"),
            );
            ui.add_space(4.0);
            ui.label(tr_str(
                ui_lang,
                "When enabled, launching a Roblox game or Roblox Studio automatically checks for newer versions in the Splash Window and lets you choose Install & Play (live Splash install -> opens new version) or Skip.",
            ));
            ui.add_space(6.0);
            self.render_auto_update_controls_row(ui);
            ui.add_space(6.0);
            self.render_plain_auto_update_toggles(ui, ui_lang);
            ui.add_space(4.0);
            if ui
                .checkbox(
                    &mut self.config.auto_alert_roblox_update,
                    tr_str(ui_lang, "Auto-Alert on New Roblox Updates (Windows Notification)"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Sends a native Windows OS notification whenever Roblox publishes a new client build to setup.rbxcdn.com.",
                ))
                .changed()
            {
                self.save_config_if_autosave();
            }
        });

        ui.add_space(10.0);

        let is_installing = self.install_task_active.load(std::sync::atomic::Ordering::SeqCst);
        let is_checking_roblox = self.update_check_active.load(std::sync::atomic::Ordering::SeqCst);
        let mut spawn_inst_player_splash = false;

        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            icon_heading(
                ui,
                &theme_palette,
                UiIcon::Download,
                "Vanilla Roblox Client Deployment",
            );
            ui.add_space(4.0);
            ui.label("Download, install, and check for updates to the official 64-bit Roblox player directly from setup.rbxcdn.com.");
            ui.add_space(8.0);

            if is_installing {
                crate::ui::style::StyleManager::inset_frame(&theme_palette).show(ui, |ui| {
                    let pct = *self.install_progress_pct.lock().unwrap_or_else(|e| e.into_inner());
                    let msg = self.install_status_msg.lock().map(|m| m.clone()).unwrap_or_default();
                    ui.horizontal_wrapped(|ui| {
                        ui.spinner();
                        ui.label(egui::RichText::new("Downloading & Extracting Roblox Packages...").strong());
                    });
                    ui.add_space(4.0);
                    ui.add(egui::ProgressBar::new(pct).show_percentage().animate(true));
                    ui.add_space(2.0);
                    ui.weak(msg);
                });
                ui.add_space(8.0);
            }

            if let Some(ref client_res) = self.roblox_update_checked {
                match client_res {
                    Ok(latest_hash) => {
                        if self.installed_version.as_deref() == Some(latest_hash.as_str()) {
                            ui.colored_label(
                                egui::Color32::from_rgb(80, 225, 130),
                                format!("Roblox Client is up to date ({})", latest_hash),
                            );
                            ui.add_space(6.0);
                        } else {
                            crate::ui::style::StyleManager::inset_frame(&theme_palette).show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    let notice = if self.installed_version.is_some() {
                                        format!("Notice: A new Roblox client build ({}) is available!", latest_hash)
                                    } else {
                                        format!("Latest Roblox client build ({}) is ready to download!", latest_hash)
                                    };
                                    ui.colored_label(
                                        egui::Color32::from_rgb(255, 200, 80),
                                        egui::RichText::new(notice).strong(),
                                    );
                                    let btn_lbl = if self.installed_version.is_some() {
                                        "Download & Update Now"
                                    } else {
                                        "Download & Install Now"
                                    };
                                    let upd_btn = egui::Button::new(egui::RichText::new(btn_lbl).strong());
                                    if ui.add_enabled(!is_installing, upd_btn).clicked() {
                                        self.start_install_task();
                                    }
                                    let splash_btn = egui::Button::new(
                                        egui::RichText::new("Install & Play (Splash)")
                                            .strong()
                                            .color(egui::Color32::from_rgb(16, 18, 26)),
                                    )
                                    .fill(egui::Color32::from_rgb(75, 238, 155));
                                    if ui.add_enabled(!is_installing, splash_btn).clicked() {
                                        spawn_inst_player_splash = true;
                                    }
                                });
                            });
                            ui.add_space(8.0);
                        }
                    }
                    Err(err) => {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 100, 100),
                            format!("Roblox update check failed: {}", err),
                        );
                        ui.add_space(6.0);
                    }
                }
            }

            ui.horizontal_wrapped(|ui| {
                let dl_label = if self.installed_version.is_some() {
                    "Reinstall / Update Roblox"
                } else {
                    "Download & Install Roblox"
                };
                let dl_btn = egui::Button::new(egui::RichText::new(dl_label).size(15.0));
                if ui.add_enabled(!is_installing, dl_btn).clicked() {
                    self.start_install_task();
                }

                let chk_btn = egui::Button::new(egui::RichText::new("Check for Roblox Updates").size(14.0));
                if ui.add_enabled(!is_checking_roblox && !is_installing, chk_btn).clicked() {
                    self.start_update_check();
                }

                if is_checking_roblox {
                    ui.spinner();
                    ui.weak("Checking Roblox CDN...");
                }
            });

            if let Some(ref ver) = self.installed_version {
                ui.add_space(6.0);
                ui.label(format!("Currently Installed Build: {}", ver));
            }
        });
        if spawn_inst_player_splash {
            self.spawn_install_and_play_splash(false);
        }

        ui.add_space(10.0);

        let is_installing_studio = self.studio_install_active.load(std::sync::atomic::Ordering::SeqCst);
        let is_checking_studio = self.studio_update_check_active.load(std::sync::atomic::Ordering::SeqCst);
        let local_studio_opt = self.cached_local_studio_info();
        if let Some(ref s_info) = local_studio_opt {
            self.installed_studio_version = Some(s_info.version_name.clone());
        }
        let mut spawn_inst_studio_splash = false;

        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            icon_heading(
                ui,
                &theme_palette,
                UiIcon::Code,
                "Roblox Studio Deployment & Updates",
            );
            ui.add_space(4.0);
            ui.label("Download, install, and check for official 64-bit Roblox Studio (RobloxStudioBeta.exe) updates directly from setup.rbxcdn.com, just like Roblox Player Beta.");
            ui.add_space(8.0);

            if is_installing_studio {
                crate::ui::style::StyleManager::inset_frame(&theme_palette).show(ui, |ui| {
                    let pct = *self.studio_install_pct.lock().unwrap_or_else(|e| e.into_inner());
                    let msg = self.studio_install_msg.lock().map(|m| m.clone()).unwrap_or_default();
                    ui.horizontal_wrapped(|ui| {
                        ui.spinner();
                        ui.label(egui::RichText::new("Downloading & Extracting Roblox Studio Packages...").strong());
                    });
                    ui.add_space(4.0);
                    ui.add(egui::ProgressBar::new(pct).show_percentage().animate(true));
                    ui.add_space(2.0);
                    ui.weak(msg);
                });
                ui.add_space(8.0);
            }

            if let Some(ref studio_res) = self.studio_update_checked {
                match studio_res {
                    Ok(latest_studio_hash) => {
                        let cur_studio_ver = local_studio_opt.as_ref().map(|s| s.version_name.as_str());
                        if cur_studio_ver == Some(latest_studio_hash.as_str()) {
                            ui.colored_label(
                                egui::Color32::from_rgb(80, 225, 130),
                                format!("Roblox Studio is up to date ({})", latest_studio_hash),
                            );
                            ui.add_space(6.0);
                        } else {
                            crate::ui::style::StyleManager::inset_frame(&theme_palette).show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    let notice = if cur_studio_ver.is_some() {
                                        format!("Notice: A new Roblox Studio build ({}) is available!", latest_studio_hash)
                                    } else {
                                        format!("Latest Roblox Studio build ({}) is ready to download!", latest_studio_hash)
                                    };
                                    ui.colored_label(
                                        egui::Color32::from_rgb(255, 200, 80),
                                        egui::RichText::new(notice).strong(),
                                    );
                                    let btn_lbl = if cur_studio_ver.is_some() {
                                        "Download & Update Studio Now"
                                    } else {
                                        "Download & Install Studio Now"
                                    };
                                    let upd_s_btn = egui::Button::new(egui::RichText::new(btn_lbl).strong());
                                    if ui.add_enabled(!is_installing_studio, upd_s_btn).clicked() {
                                        self.start_studio_install_task();
                                    }
                                    let splash_s_btn = egui::Button::new(
                                        egui::RichText::new("Install & Open (Splash)")
                                            .strong()
                                            .color(egui::Color32::from_rgb(16, 18, 26)),
                                    )
                                    .fill(egui::Color32::from_rgb(75, 238, 155));
                                    if ui.add_enabled(!is_installing_studio, splash_s_btn).clicked() {
                                        spawn_inst_studio_splash = true;
                                    }
                                });
                            });
                            ui.add_space(8.0);
                        }
                    }
                    Err(err) => {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 100, 100),
                            format!("Roblox Studio update check failed: {}", err),
                        );
                        ui.add_space(6.0);
                    }
                }
            }

            ui.horizontal_wrapped(|ui| {
                let dl_studio_label = if local_studio_opt.is_some() {
                    "Reinstall / Update Roblox Studio"
                } else {
                    "Download & Install Roblox Studio"
                };
                let dl_studio_btn = egui::Button::new(egui::RichText::new(dl_studio_label).size(15.0));
                if ui.add_enabled(!is_installing_studio, dl_studio_btn).clicked() {
                    self.start_studio_install_task();
                }

                let chk_studio_btn = egui::Button::new(egui::RichText::new("Check for Studio Updates").size(14.0));
                if ui.add_enabled(!is_checking_studio && !is_installing_studio, chk_studio_btn).clicked() {
                    self.start_studio_update_check();
                }

                if is_checking_studio {
                    ui.spinner();
                    ui.weak("Checking Studio CDN...");
                }
            });

            if let Some(ref s_info) = local_studio_opt {
                ui.add_space(6.0);
                ui.label(format!(
                    "Currently Installed Studio Build: {} ({})",
                    s_info.version_name,
                    s_info.version_dir.display()
                ));
            }
        });
        if spawn_inst_studio_splash {
            self.spawn_install_and_play_splash(true);
        }

        ui.add_space(10.0);

        let ui_lang = crate::ui::i18n::effective_language(&self.config);
        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            icon_heading(
                ui,
                &theme_palette,
                UiIcon::Lightning,
                crate::ui::i18n::tr_str(ui_lang, "RuStudio Fast Editor Mode (Optional)"),
            );
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(crate::ui::i18n::tr_str(
                    ui_lang,
                    "Use RuStudio (native Rust editor) instead of official Roblox Studio for much faster launches. When enabled, clicking Edit on any Roblox game on the website automatically opens that game in RuStudio (including Team Create), and local .rbxl/.rbxm files open directly.",
                ))
                .wrap(),
            );
            ui.add_space(6.0);

            let prev_use_rustudio = self.config.use_rustudio_for_studio;
            ui.checkbox(
                &mut self.config.use_rustudio_for_studio,
                crate::ui::i18n::tr_str(
                    ui_lang,
                    "Launch Roblox Studio & Website Edit Links with RuStudio (Faster)",
                ),
            );
            if self.config.use_rustudio_for_studio != prev_use_rustudio {
                self.refresh_rustudio_detection();
                self.save_config_if_autosave();
                self.status_msg = Some((
                    if self.config.use_rustudio_for_studio {
                        if self.cached_rustudio_exe.is_some() {
                            "Enabled RuStudio for Roblox Studio & website Edit links!".to_string()
                        } else {
                            "Enabled RuStudio mode (browse for rustudio.exe or OxideStrap will fall back to official Studio).".to_string()
                        }
                    } else {
                        "Switched back to official Roblox Studio.".to_string()
                    },
                    false,
                    Instant::now(),
                ));
            }

            ui.add_space(4.0);
            if let Some(ref exe_path) = self.cached_rustudio_exe {
                let path_text = format!(
                    "{}: {}",
                    crate::ui::i18n::tr_str(ui_lang, "Detected RuStudio"),
                    exe_path.display()
                );
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(path_text)
                            .color(egui::Color32::from_rgb(80, 230, 145))
                            .size(11.5),
                    )
                    .wrap(),
                );
            } else {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(crate::ui::i18n::tr_str(
                            ui_lang,
                            "RuStudio (rustudio.exe) not found automatically. Install RuStudio or click Browse to pick rustudio.exe (OxideStrap safely falls back to official Roblox Studio if missing).",
                        ))
                        .color(egui::Color32::from_rgb(255, 200, 80))
                        .size(11.5),
                    )
                    .wrap(),
                );
            }

            ui.add_space(6.0);
            let mut launch_rustudio_now = false;
            let mut launch_official_now = false;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(crate::ui::i18n::tr_str(ui_lang, "Browse rustudio.exe..."))
                    .clicked()
                {
                    if let Some(picked) = pick_rustudio_exe() {
                        self.config.rustudio_exe_path = Some(picked.clone());
                        self.refresh_rustudio_detection();
                        self.save_config_if_autosave();
                        self.status_msg = Some((
                            format!("Set RuStudio executable: {}", picked.display()),
                            false,
                            Instant::now(),
                        ));
                    }
                }
                if ui
                    .button(crate::ui::i18n::tr_str(ui_lang, "Auto-Detect"))
                    .clicked()
                {
                    self.refresh_rustudio_detection();
                    self.status_msg = Some((
                        if let Some(ref p) = self.cached_rustudio_exe {
                            format!("Found RuStudio at {}", p.display())
                        } else {
                            "Could not find rustudio.exe in default folders or PATH.".to_string()
                        },
                        self.cached_rustudio_exe.is_none(),
                        Instant::now(),
                    ));
                }
                if self.config.rustudio_exe_path.is_some()
                    && ui
                        .button(crate::ui::i18n::tr_str(ui_lang, "Clear Custom Path"))
                        .clicked()
                {
                    self.config.rustudio_exe_path = None;
                    self.refresh_rustudio_detection();
                    self.save_config_if_autosave();
                }
                if ui
                    .add_enabled(
                        self.cached_rustudio_exe.is_some(),
                        egui::Button::new(crate::ui::i18n::tr_str(ui_lang, "Launch RuStudio")),
                    )
                    .clicked()
                {
                    launch_rustudio_now = true;
                }
                if ui
                    .button(crate::ui::i18n::tr_str(ui_lang, "Launch Official Studio"))
                    .on_hover_text(crate::ui::i18n::tr_str(
                        ui_lang,
                        "Open official RobloxStudioBeta.exe once without turning off RuStudio mode",
                    ))
                    .clicked()
                {
                    launch_official_now = true;
                }
            });

            if launch_rustudio_now {
                self.launch_roblox_studio_with_mode(None, &["--rustudio"]);
            } else if launch_official_now {
                self.launch_roblox_studio_with_mode(None, &["--official-studio"]);
            }

            if self.config.use_rustudio_for_studio && !self.is_studio_registered {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 200, 80),
                        crate::ui::i18n::tr_str(
                            ui_lang,
                            "Website Edit links need OxideStrap's roblox-studio:// protocol registered:",
                        ),
                    );
                    if ui
                        .button(crate::ui::i18n::tr_str(
                            ui_lang,
                            "Register Website Edit Protocol",
                        ))
                        .clicked()
                    {
                        let target_exe = Installer::get_target_exe_path();
                        if crate::installer::registry::RegistryManager::register_studio_protocols(
                            &target_exe,
                        )
                        .is_ok()
                        {
                            self.is_studio_registered = Installer::is_studio_registered();
                            self.model_assoc_status = Installer::model_file_association_status();
                            self.status_msg = Some((
                                "Registered roblox-studio:// website Edit links to OxideStrap -> RuStudio!".to_string(),
                                false,
                                Instant::now(),
                            ));
                        }
                    }
                });
            }

            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(crate::ui::i18n::tr_str(
                        ui_lang,
                        "Tip: Sign in once inside RuStudio so website Edit links load your published games directly. Official Studio OAuth login links (roblox-studio-auth://) and Safe Mode always route to official Roblox Studio.",
                    ))
                    .size(10.5)
                    .color(theme_palette.text_muted),
                )
                .wrap(),
            );
        });
    }

    fn render_setup_versions_and_rollback(&mut self, ui: &mut egui::Ui) {
        use crate::ui::icons::{icon_heading, UiIcon};
        let is_installing = self.install_task_active.load(std::sync::atomic::Ordering::SeqCst);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);
        // --- Older Roblox Player Version Selector & Pinning (Strictly Excluded for Roblox Studio) ---
        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            icon_heading(
                ui,
                &theme_palette,
                UiIcon::History,
                "Roblox Player Version Selector & Older Builds (Player Only)",
            );
            ui.add_space(4.0);
            ui.label(
                "Select or download an older version of Roblox Player (RobloxPlayerBeta.exe) and lock it from auto-updating. \
                Roblox Studio is strictly excluded from version pinning and always runs its standard installation.",
            );
            ui.add_space(8.0);
            let installed_versions = self.cached_installed_player_versions();
            let is_latest_mode = self.config.pinned_player_version.as_ref().map_or(true, |v| v.trim().is_empty());
            let current_pinned = self.config.pinned_player_version.clone();

            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Active Player Version Policy:").strong());
                if is_latest_mode {
                    ui.colored_label(
                        egui::Color32::from_rgb(80, 230, 140),
                        "Latest Official Build (Auto-Update Enabled)",
                    );
                } else if let Some(pinned) = current_pinned {
                    ui.colored_label(
                        egui::Color32::from_rgb(0, 210, 255),
                        format!("Pinned to Player Build: {}", pinned),
                    );
                    if ui.small_button("Unpin & Use Latest Build").clicked() {
                        self.config.pinned_player_version = None;
                        self.save_config_checked();
                        self.installed_version = RobloxUpdater::get_installed_version_fast().map(|(v, _)| v);
                        if !self.editing_studio_flags {
                            self.flags_disk_path = FastFlagManager::resolve_client_app_settings_path_for_config(Some(&self.config), None);
                            self.refresh_flags_disk_timestamp();
                        }
                        self.status_msg = Some(("Unpinned Roblox Player version; using Latest Official Build.".to_string(), false, Instant::now()));
                    }
                }
            });

            if let Some(prev_guid) = self
                .state
                .previous_player_version
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
            {
                let prev_on_disk = installed_versions
                    .iter()
                    .any(|v| v.version_guid.eq_ignore_ascii_case(&prev_guid));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Previous Working Build:").strong().size(11.5));
                    ui.monospace(&prev_guid);
                    let rb_label = if prev_on_disk {
                        "Rollback to Previous Build"
                    } else {
                        "Re-download & Rollback"
                    };
                    if ui
                        .add_enabled(!is_installing, egui::Button::new(rb_label).small())
                        .on_hover_text(
                            "1-click rollback to the prior working Roblox Player build (never affects Roblox Studio)",
                        )
                        .clicked()
                    {
                        self.trigger_rollback_to_previous_player_build();
                    }
                });
            }

            ui.add_space(8.0);
            ui.label(egui::RichText::new("Locally Installed Roblox Player Builds:").strong().size(12.0));
            ui.add_space(4.0);

            if installed_versions.is_empty() {
                ui.weak("No local Roblox Player installations detected yet.");
            } else {
                for ver in &installed_versions {
                    let is_pinned_this = self
                        .config
                        .pinned_player_version
                        .as_deref()
                        .map_or(false, |p| p.trim().eq_ignore_ascii_case(&ver.version_guid));

                    ui.horizontal_wrapped(|ui| {
                        let btn_text = if is_pinned_this {
                            egui::RichText::new("[Pinned Active]")
                                .color(egui::Color32::from_rgb(0, 220, 255))
                                .strong()
                        } else {
                            egui::RichText::new("Pin & Use This Version")
                        };
                        if ui.button(btn_text).clicked() {
                            self.config.pinned_player_version = Some(ver.version_guid.clone());
                            self.custom_version_hash_input = ver.version_guid.clone();
                            self.installed_version = Some(ver.version_guid.clone());
                            let _ = FastFlagManager::apply_to_version(&ver.path, &self.config);
                            self.save_config_checked();
                            if !self.editing_studio_flags {
                                self.flags_disk_path = Some(ver.path.join("ClientSettings").join("ClientAppSettings.json"));
                                self.refresh_flags_disk_timestamp();
                            }
                            self.status_msg = Some((
                                format!("Pinned Roblox Player to {} (Roblox Studio unaffected).", ver.version_guid),
                                false,
                                Instant::now(),
                            ));
                        }

                        ui.monospace(egui::RichText::new(&ver.version_guid).strong());
                        ui.colored_label(
                            egui::Color32::from_rgb(155, 200, 240),
                            format!("[Installed: {}]", ver.formatted_install_date()),
                        );
                        if ver.is_latest_cached {
                            ui.colored_label(egui::Color32::from_rgb(80, 220, 120), "[Latest Cached]");
                        }
                        if self
                            .state
                            .previous_player_version
                            .as_deref()
                            .map_or(false, |p| p.trim().eq_ignore_ascii_case(&ver.version_guid))
                        {
                            ui.colored_label(egui::Color32::from_rgb(255, 200, 90), "[Rollback Target]");
                        }
                        ui.weak(format!("({})", ver.path.display()));
                    });
                }
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Download & Pin Specific Older Roblox Player Version Hash:").strong().size(12.0));
            let hash_input_w = ui.available_width().clamp(140.0, 230.0);
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.custom_version_hash_input)
                        .hint_text("e.g. version-xxxxxxxxxxxxxxxx")
                        .desired_width(hash_input_w),
                );
                let dl_old_btn = egui::Button::new(
                    egui::RichText::new("Download & Pin Older Player Build")
                        .strong()
                        .color(egui::Color32::from_rgb(90, 215, 255)),
                );
                if ui.add_enabled(!is_installing, dl_old_btn)
                    .on_hover_text("Downloads this specific Roblox Player version from setup.rbxcdn.com and pins it for launching (Roblox Player only)")
                    .clicked()
                {
                    let target_hash = self.custom_version_hash_input.clone();
                    self.start_install_specific_version_task(target_hash);
                }
            });

            self.render_channel_and_pruner_controls(ui);
        });
    }

    fn render_setup_cache_and_storage(&mut self, ui: &mut egui::Ui) {
        use crate::ui::icons::{icon_heading, UiIcon};
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);

        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            icon_heading(
                ui,
                &theme_palette,
                UiIcon::FolderClean,
                "Storage Maintenance & Cache Cleaner",
            );
            ui.add_space(4.0);
            ui.label("Configure selective cache/log cleanup categories, log retention age, and optional automatic maintenance on Roblox launch or exit while strictly preserving ClientAppSettings.json and credentials.");
            ui.add_space(6.0);

            let mut cleaner_cfg_changed = false;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .checkbox(&mut self.config.clean_logs, "Logs")
                    .on_hover_text("Clean stale Roblox & Bloxstrap log files older than retention age")
                    .changed()
                {
                    cleaner_cfg_changed = true;
                }
                if ui
                    .checkbox(&mut self.config.clean_http_cache, "HTTP / Texture Cache")
                    .on_hover_text("Clean Roblox http, rbx-storage, Downloads, and LocalStorage caches")
                    .changed()
                {
                    cleaner_cfg_changed = true;
                }
                if ui
                    .checkbox(&mut self.config.clean_crash_dumps, "Crash Dumps (.dmp/.mdmp)")
                    .on_hover_text("Clean Roblox crash dump files outside Versions/")
                    .changed()
                {
                    cleaner_cfg_changed = true;
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Log Retention Age:").size(12.0));
                if ui
                    .add(
                        egui::DragValue::new(&mut self.config.log_retention_days)
                            .range(0..=365)
                            .speed(0.5)
                            .suffix(" days"),
                    )
                    .on_hover_text("Logs older than this many days are eligible for cleanup (0 = all unlocked logs)")
                    .changed()
                {
                    cleaner_cfg_changed = true;
                }
                for (lbl, days) in [
                    ("0d", 0u32),
                    ("1d", 1u32),
                    ("7d", 7u32),
                    ("14d", 14u32),
                    ("30d", 30u32),
                ] {
                    if ui
                        .selectable_label(self.config.log_retention_days == days, lbl)
                        .clicked()
                    {
                        self.config.log_retention_days = days;
                        cleaner_cfg_changed = true;
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .checkbox(&mut self.config.auto_clean_on_launch, "Auto-clean before Roblox launch")
                    .on_hover_text("Automatically run selective cleanup before launching Roblox (skipped in Safe Mode)")
                    .changed()
                {
                    cleaner_cfg_changed = true;
                }
                if ui
                    .checkbox(&mut self.config.auto_clean_on_exit, "Auto-clean after Roblox exit")
                    .on_hover_text("Automatically run selective cleanup after the last Roblox instance exits")
                    .changed()
                {
                    cleaner_cfg_changed = true;
                }
            });
            if cleaner_cfg_changed {
                self.save_config_if_autosave();
                self.qol.cached_cleaner_report = Some(
                    crate::launcher::cleaner::RobloxCleaner::analyze_cache_with_config(None, &self.config),
                );
            }

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let clean_inst_btn = egui::Button::new(egui::RichText::new("Clean Roblox Cache & Logs").size(13.5));
                if ui.add(clean_inst_btn).clicked() {
                    if !self.config.clean_logs && !self.config.clean_http_cache && !self.config.clean_crash_dumps {
                        self.status_msg = Some((
                            "Select at least one cleaner category (Logs, HTTP Cache, or Crash Dumps).".to_string(),
                            true,
                            Instant::now(),
                        ));
                    } else {
                        let res = crate::launcher::cleaner::RobloxCleaner::clean_with_config(None, &self.config);
                        self.qol.cached_cleaner_report = Some(crate::launcher::cleaner::RobloxCleaner::analyze_cache_with_config(None, &self.config));
                        self.status_msg = Some((
                            format!("Cleaned {} across {} temporary cache and log files.", crate::launcher::cleaner::RobloxCleaner::format_bytes(res.bytes_freed), res.files_deleted),
                            false,
                            Instant::now(),
                        ));
                    }
                }
                let analyze_inst_btn = egui::Button::new(egui::RichText::new("Analyze Reclaimable Space").size(13.0));
                if ui.add(analyze_inst_btn).on_hover_text("Scan enabled Roblox logs, HTTP texture cache, and crash dumps without deleting any files").clicked() {
                    let report = crate::launcher::cleaner::RobloxCleaner::analyze_cache_with_config(None, &self.config);
                    let total_str = crate::launcher::cleaner::RobloxCleaner::format_bytes(report.total_bytes);
                    let total_files = report.total_files;
                    self.qol.cached_cleaner_report = Some(report);
                    self.status_msg = Some((
                        format!("Reclaimable space: {} across {} files", total_str, total_files),
                        false,
                        Instant::now(),
                    ));
                }
            });
            if let Some(ref rep) = self.qol.cached_cleaner_report {
                ui.add_space(6.0);
                crate::ui::style::StyleManager::inset_frame(&theme_palette).show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "Reclaimable Total: {} ({} files)",
                            crate::launcher::cleaner::RobloxCleaner::format_bytes(rep.total_bytes),
                            rep.total_files,
                        ))
                        .strong()
                        .color(egui::Color32::from_rgb(0, 210, 255)),
                    );
                    ui.weak(format!(
                        "Stale Logs (>={}d): {} ({} files) | HTTP Texture Cache: {} ({} files) | Crash Dumps: {} ({} files)",
                        self.config.log_retention_days,
                        crate::launcher::cleaner::RobloxCleaner::format_bytes(rep.stale_log_bytes),
                        rep.stale_log_count,
                        crate::launcher::cleaner::RobloxCleaner::format_bytes(rep.http_cache_bytes),
                        rep.http_cache_count,
                        crate::launcher::cleaner::RobloxCleaner::format_bytes(rep.crash_dump_bytes),
                        rep.crash_dump_count,
                    ));
                });
            }
        });

        ui.add_space(10.0);

        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::Label::new(format!(
                        "Application Data Location: {:?}",
                        Paths::oxidestrap_dir()
                    ))
                    .wrap(),
                );
                if ui.button("Open AppData Folder").clicked() {
                    let _ = open::that(Paths::oxidestrap_dir());
                }
            });
        });
    }

    fn render_about_donate(&mut self, ui: &mut egui::Ui) {
        use crate::ui::i18n::{effective_language, tr, tr_str, UiKey};
        use crate::ui::icons::{icon_heading, UiIcon};
        use crate::ui::tabs::SettingsSubTab;

        let ui_lang = effective_language(&self.config);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);

        icon_heading(
            ui,
            &theme_palette,
            UiIcon::Settings,
            tr(ui_lang, UiKey::TabSettingsAbout),
        );
        ui.add_space(4.0);
        ui.label(tr_str(
            ui_lang,
            "Configure OxideStrap window layout, System Tray, Multi-Instance, self-updates, and diagnostics.",
        ));
        ui.add_space(6.0);

        crate::ui::tabs::render_subtab_bar(
            ui,
            &theme_palette,
            &mut self.qol.settings_sub_tab,
            &[
                (
                    SettingsSubTab::AppSettingsTray,
                    UiIcon::Settings,
                    tr_str(ui_lang, "App Settings & Tray"),
                ),
                (
                    SettingsSubTab::UpdatesAbout,
                    UiIcon::Info,
                    tr_str(ui_lang, "OxideStrap Updates & About"),
                ),
            ],
        );
        ui.add_space(10.0);

        match self.qol.settings_sub_tab {
            SettingsSubTab::AppSettingsTray => {
                self.render_language_settings_card(ui);
                ui.add_space(10.0);
                self.render_window_ergonomics_card(ui);
                ui.add_space(10.0);
                crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
                    icon_heading(
                        ui,
                        &theme_palette,
                        UiIcon::Layers,
                        tr_str(ui_lang, "Multi-Instance Roblox"),
                    );
                    ui.add_space(4.0);
                    if ui
                        .checkbox(
                            &mut self.config.multi_instance_enabled,
                            tr_str(ui_lang, "Enable Multi-Instance Roblox"),
                        )
                        .changed()
                    {
                        crate::launcher::process::set_multi_instance_enabled(
                            self.config.multi_instance_enabled,
                        );
                    }
                    ui.label(
                        egui::RichText::new(tr_str(
                            ui_lang,
                            "Allows running multiple Roblox accounts simultaneously.",
                        ))
                        .size(11.0)
                        .weak(),
                    );
                });
                self.render_tray_companion_card(ui);
            }
            SettingsSubTab::UpdatesAbout => {
                self.render_settings_updates_and_about(ui);
            }
        }
    }

    fn render_language_settings_card(&mut self, ui: &mut egui::Ui) {
        use crate::ui::i18n::{
            detect_windows_language, effective_language, tr, AppLanguage, UiKey,
        };
        let lang = effective_language(&self.config);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);
        let (win_tag, win_lang) = detect_windows_language();

        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            crate::ui::icons::icon_heading(
                ui,
                &theme_palette,
                crate::ui::icons::UiIcon::Globe,
                tr(lang, UiKey::LangSectionTitle),
            );
            ui.add_space(3.0);
            ui.label(
                egui::RichText::new(tr(lang, UiKey::LangSectionDesc))
                    .size(11.0)
                    .weak(),
            );
            ui.add_space(6.0);

            let mut lang_changed = false;
            if ui
                .checkbox(
                    &mut self.config.auto_sync_windows_language,
                    egui::RichText::new(tr(lang, UiKey::LangAutoSyncCheck)).strong(),
                )
                .on_hover_text(tr(lang, UiKey::LangAutoSyncDesc))
                .changed()
            {
                lang_changed = true;
            }
            ui.label(
                egui::RichText::new(format!(
                    "{} {} ({})",
                    tr(lang, UiKey::LangDetectedPrefix),
                    win_tag,
                    win_lang.display_label()
                ))
                .size(11.0)
                .weak(),
            );

            ui.add_space(6.0);
            let combo_w = ui.available_width().clamp(140.0, 295.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(tr(lang, UiKey::LangChooseLabel))
                        .size(11.5)
                        .strong(),
                );
                let shown_lang = effective_language(&self.config);
                egui::ComboBox::from_id_salt("oxidestrap_ui_language_picker")
                    .selected_text(shown_lang.display_label())
                    .width(combo_w)
                    .show_ui(ui, |ui| {
                        crate::ui::style::StyleManager::ensure_all_unicode_fonts_loaded(
                            ui.ctx(),
                            shown_lang,
                        );
                        for &opt in AppLanguage::all() {
                            let selected = !self.config.auto_sync_windows_language
                                && self.config.ui_language == opt;
                            if ui.selectable_label(selected, opt.display_label()).clicked() {
                                self.config.auto_sync_windows_language = false;
                                self.config.ui_language = opt;
                                lang_changed = true;
                            }
                        }
                    });
            });

            if lang_changed {
                let next_lang = effective_language(&self.config);
                crate::ui::style::StyleManager::ensure_fonts_for_language(ui.ctx(), next_lang);
                self.save_config_if_autosave();
            }
        });
    }

    fn render_settings_updates_and_about(&mut self, ui: &mut egui::Ui) {
        use crate::ui::i18n::{effective_language, tr_str};
        use crate::ui::icons::{icon_button_colored, icon_heading, UiIcon};

        let ui_lang = effective_language(&self.config);
        let theme_palette = crate::ui::themes::ThemePalette::for_config(&self.config);

        ui.label(
            egui::RichText::new(format!(
                "OxideStrap (v{}) is an open-source bootstrapper, FastFlag tuner, and Studio companion for Roblox, built natively in Rust.",
                env!("CARGO_PKG_VERSION")
            ))
            .color(theme_palette.text_muted),
        );
        ui.add_space(8.0);

        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            icon_heading(
                ui,
                &theme_palette,
                UiIcon::Download,
                tr_str(ui_lang, "OxideStrap Self-Updater & GitHub Releases"),
            );
            ui.add_space(4.0);
            ui.label(format!(
                "{}: {}",
                tr_str(ui_lang, "OxideStrap Launcher Version"),
                OxideStrapUpdater::CURRENT_VERSION
            ));
            ui.add_space(6.0);

            self.render_plain_auto_update_toggles(ui, ui_lang);
            ui.add_space(6.0);

            let repo_w = ui.available_width().clamp(160.0, 230.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(tr_str(ui_lang, "GitHub Repository (owner/repo):"));
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.config.github_repo)
                        .desired_width(repo_w)
                        .hint_text("AndrewPoke1232/oxidestrap"),
                );
                if resp.lost_focus() {
                    self.config.github_repo = OxideStrapUpdater::normalize_repo_slug(&self.config.github_repo);
                    self.save_config_if_autosave();
                }
                if ui.button(tr_str(ui_lang, "Save Repo")).clicked() {
                    self.config.github_repo = OxideStrapUpdater::normalize_repo_slug(&self.config.github_repo);
                    if self.save_config_checked() {
                        self.status_msg = Some((
                            format!("Saved GitHub updater target: {}", self.config.github_repo),
                            false,
                            Instant::now(),
                        ));
                    }
                }
            });
            ui.add_space(8.0);

            let is_checking_launcher = self.launcher_update_active.load(std::sync::atomic::Ordering::SeqCst);
            let is_self_updating = self.self_update_active.load(std::sync::atomic::Ordering::SeqCst);
            ui.horizontal_wrapped(|ui| {
                let check_btn = egui::Button::new(
                    egui::RichText::new(tr_str(ui_lang, "Check for OxideStrap Updates")).size(14.0),
                );
                if ui.add_enabled(!is_checking_launcher && !is_self_updating, check_btn).clicked() {
                    self.config.github_repo = OxideStrapUpdater::normalize_repo_slug(&self.config.github_repo);
                    self.save_config_if_autosave();
                    self.launcher_check_manual = true;
                    self.start_launcher_update_check();
                }

                if ui.button(tr_str(ui_lang, "What's New")).clicked() {
                    self.open_current_release_notes_modal();
                }

                if ui.button(tr_str(ui_lang, "Open GitHub Releases")).clicked() {
                    let url = OxideStrapUpdater::releases_url_for_repo(&self.config.github_repo);
                    if Self::is_safe_https_url(&url) {
                        let _ = open::that(&url);
                    }
                }
            });

            if let Some(ref skipped) = self.config.skipped_launcher_version.clone() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.weak(format!("Skipped: {}", skipped));
                    if ui.small_button(tr_str(ui_lang, "Un-skip")).clicked() {
                        self.config.skipped_launcher_version = None;
                        self.save_config_checked();
                    }
                });
            }

            if is_checking_launcher {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spinner();
                    ui.weak(format!("Checking github.com/{} for releases...", self.config.github_repo));
                });
            }

            if is_self_updating {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spinner();
                    ui.colored_label(
                        theme_palette.accent_primary,
                        tr_str(
                            ui_lang,
                            "Downloading, verifying (size + SHA-256) & applying GitHub Release executable...",
                        ),
                    );
                });
            }

            let mut start_update_now = false;
            if let Some(ref status) = self.launcher_update_status {
                ui.add_space(6.0);
                match status {
                    Ok(info) => {
                        if info.is_newer {
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(
                                    theme_palette.accent_primary,
                                    format!("New OxideStrap release available: {}!", info.tag_name),
                                );
                                if info.download_url.is_some() {
                                    let asset_label = info.asset_name.as_deref().unwrap_or("OxideStrap.exe");
                                    let upd_label = format!("Download & Self-Update ({})", asset_label);
                                    let upd_resp = ui.add_enabled_ui(!is_self_updating, |ui| {
                                        icon_button_colored(
                                            ui,
                                            UiIcon::Download,
                                            egui::Color32::from_rgb(90, 245, 160),
                                            &upd_label,
                                            egui::Color32::from_rgb(90, 245, 160),
                                        )
                                    });
                                    if upd_resp.inner.clicked() {
                                        start_update_now = true;
                                    }
                                }
                                if ui
                                    .button(
                                        egui::RichText::new(tr_str(ui_lang, "View Release Notes"))
                                            .size(12.0),
                                    )
                                    .clicked()
                                {
                                    if Self::is_safe_https_url(&info.html_url) {
                                        let _ = open::that(&info.html_url);
                                    }
                                }
                            });
                        } else if let Some(ref pending_tag) = info.pending_publish_tag {
                            ui.colored_label(
                                egui::Color32::from_rgb(255, 200, 80),
                                format!(
                                    "OxideStrap {} is still being published (files uploading). It will be offered automatically once every file is verified.",
                                    pending_tag
                                ),
                            );
                        } else {
                            ui.colored_label(
                                egui::Color32::from_rgb(80, 220, 120),
                                format!("OxideStrap {} is up to date.", OxideStrapUpdater::CURRENT_VERSION),
                            );
                        }
                    }
                    Err(err) => {
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(
                                egui::Color32::from_rgb(255, 100, 100),
                                format!("Update check notice: {}", err),
                            );
                        });
                    }
                }
            }
            if start_update_now {
                self.start_self_update_task();
            }
        });

        ui.add_space(8.0);
        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            icon_heading(
                ui,
                &theme_palette,
                UiIcon::BugReport,
                tr_str(ui_lang, "Crash Reporting Preferences"),
            );
            ui.add_space(4.0);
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
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(tr_str(
                    ui_lang,
                    "Automatic crash capture covers Roblox Player, Roblox Studio, and OxideStrap panics (even if RobloxCrashHandler.exe is disabled). All usernames, cookies, and auth tickets are redacted before saving or submitting.",
                ))
                .size(10.5)
                .color(theme_palette.text_muted),
            );
        });

        ui.add_space(8.0);
        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            icon_heading(
                ui,
                &theme_palette,
                UiIcon::StarFilled,
                "Voluntary Donations",
            );
            ui.add_space(4.0);
            ui.label("If OxideStrap improves your gameplay, consider supporting ongoing development!");
            ui.add_space(8.0);

            let donate_w = ui.available_width().clamp(160.0, 280.0);
            ui.horizontal_wrapped(|ui| {
                ui.label("Donation Link:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.config.donation_url)
                        .desired_width(donate_w),
                );
            });

            ui.add_space(8.0);

            if ui.button(egui::RichText::new("Open Donation Page in Browser").size(15.0).color(egui::Color32::GOLD)).clicked() {
                let trimmed_url = self.config.donation_url.trim();
                if !Self::is_safe_https_url(trimmed_url) {
                    self.status_msg = Some((
                        "Donation link must start with https://.".to_string(),
                        true,
                        Instant::now(),
                    ));
                } else if let Err(e) = open::that(trimmed_url) {
                    self.status_msg = Some((format!("Failed to open browser: {}", e), true, Instant::now()));
                }
            }
        });

        ui.add_space(8.0);
        crate::ui::style::StyleManager::card_frame(&theme_palette).show(ui, |ui| {
            icon_heading(
                ui,
                &theme_palette,
                UiIcon::CpuGpu,
                "Hardware & CPU Portability",
            );
            ui.add_space(4.0);
            let cpu_features = crate::launcher::cpu_features::CpuFeatures::detect();
            ui.label(format!("Architecture: {} ({}-bit)", std::env::consts::ARCH, std::mem::size_of::<usize>() * 8));
            ui.label(format!("Baseline Profile: {}", if cfg!(target_arch = "x86_64") { "Universal x86-64 (SSE2)" } else { "Universal i686 (SSE2 Pentium 4)" }));
            ui.label(format!("Hardware Extensions: {}", cpu_features.summary()));
            ui.add_space(2.0);
            ui.label(egui::RichText::new("OxideStrap is compiled against universal baselines to guarantee 100% stability without 0xC000001D illegal instruction crashes.").weak());
            ui.add_space(8.0);
            if ui
                .button("Copy Diagnostic Report")
                .on_hover_text("Copies a sanitized Markdown summary (build IDs, OS, CPU, FPS cap, Crash Doctor, FastFlag count; never copies usernames or private paths)")
                .clicked()
            {
                let report = self.build_sanitized_diagnostic_report();
                ui.output_mut(|o| o.copied_text = report);
                self.status_msg = Some(("Sanitized diagnostic report copied to clipboard!".to_string(), false, Instant::now()));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::MainWindow;

    #[test]
    fn test_fps_slider_mapping_bounds_and_uncapped() {
        assert_eq!(MainWindow::fps_to_slider_pos(0), 0.0);
        assert_eq!(MainWindow::fps_to_slider_pos(10), 10.0);
        assert_eq!(MainWindow::fps_to_slider_pos(30), 30.0);
        assert_eq!(MainWindow::fps_to_slider_pos(240), 240.0);
        assert_eq!(MainWindow::fps_to_slider_pos(500), 500.0);
        assert_eq!(MainWindow::fps_to_slider_pos(700), 501.0);
        assert_eq!(MainWindow::fps_to_slider_pos(crate::config::UNLIMITED_FPS), 501.0);

        assert_eq!(MainWindow::slider_pos_to_fps(0.0), 0);
        assert_eq!(MainWindow::slider_pos_to_fps(20.0), 20);
        assert_eq!(MainWindow::slider_pos_to_fps(30.0), 30);
        assert_eq!(MainWindow::slider_pos_to_fps(144.0), 144);
        assert_eq!(MainWindow::slider_pos_to_fps(500.0), 500);
        assert_eq!(MainWindow::slider_pos_to_fps(501.0), crate::config::UNLIMITED_FPS);
    }

    #[test]
    fn test_fps_slider_text_parser() {
        assert_eq!(MainWindow::parse_fps_slider_text("0"), Some(0.0));
        assert_eq!(MainWindow::parse_fps_slider_text("240"), Some(240.0));
        assert_eq!(MainWindow::parse_fps_slider_text("144 FPS"), Some(144.0));
        assert_eq!(MainWindow::parse_fps_slider_text("uncapped"), Some(501.0));
        assert_eq!(MainWindow::parse_fps_slider_text("9999"), Some(501.0));
        assert_eq!(MainWindow::parse_fps_slider_text("700"), Some(500.0));
        assert_eq!(MainWindow::parse_fps_slider_text("10"), Some(10.0));
    }

    #[test]
    fn test_autocomplete_layout_clears_caret_line_and_places_doc_beside() {
        let caret = egui::pos2(220.0, 260.0);
        let caret_h = 18.0;
        let editor = egui::Rect::from_min_max(egui::pos2(40.0, 120.0), egui::pos2(860.0, 620.0));
        let screen = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1280.0, 800.0));

        let (list_pos, doc_pos, list_w, _list_h, doc_w) =
            MainWindow::compute_autocomplete_popup_layout(caret, caret_h, editor, screen, 5);

        assert!(list_pos.x >= caret.x + 10.0);
        assert!(list_pos.y >= caret.y + caret_h + 6.0);
        assert!(doc_pos.x >= list_pos.x + list_w);
        assert!(doc_pos.x + doc_w <= screen.max.x);
    }

    #[test]
    fn test_autocomplete_layout_flips_above_near_bottom_edge() {
        let caret = egui::pos2(200.0, 740.0);
        let caret_h = 18.0;
        let editor = egui::Rect::from_min_max(egui::pos2(40.0, 100.0), egui::pos2(860.0, 780.0));
        let screen = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1280.0, 800.0));

        let (list_pos, _doc_pos, _lw, list_h, _dw) =
            MainWindow::compute_autocomplete_popup_layout(caret, caret_h, editor, screen, 4);

        let popup_bottom = list_pos.y + 28.0 + list_h + 10.0;
        assert!(popup_bottom <= caret.y);
    }

    struct UiAppTestSandbox {
        _proc: crate::launcher::process::ProcessTestGuard,
        root: std::path::PathBuf,
    }

    impl UiAppTestSandbox {
        fn new(label: &str) -> Self {
            static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            let _proc = crate::launcher::process::ProcessTestGuard::acquire();
            let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let root = std::env::temp_dir().join(format!(
                "oxidestrap_ui_app_test_{}_{}_{}",
                label,
                std::process::id(),
                seq
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            crate::config::Paths::set_test_config_path(None);
            crate::config::Paths::set_test_oxidestrap_dir(Some(root.clone()));
            crate::config::Paths::set_test_roblox_versions_dir(Some(root.join("Versions")));
            crate::config::Paths::set_test_roblox_studio_dir(Some(root.join("Studio")));
            Self { _proc, root }
        }
    }

    impl Drop for UiAppTestSandbox {
        fn drop(&mut self) {
            crate::config::Paths::set_test_server_state_path(None);
            crate::config::Paths::set_test_roblox_studio_dir(None);
            crate::config::Paths::set_test_roblox_versions_dir(None);
            crate::config::Paths::set_test_oxidestrap_dir(None);
            crate::config::Paths::set_test_config_path(None);
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn test_fast_close_and_non_blocking_startup_warm_path() {
        let _sb = UiAppTestSandbox::new("fast_close");
        let titlebar = egui::Rect::from_min_size(egui::pos2(12.0, 12.0), egui::vec2(756.0, 28.0));
        let drag_rect = crate::ui::titlebar_drag_rect(titlebar, 28.0, 285.0);
        // Close button rect sits at right edge of titlebar (around x=742..768) and must not overlap drag rect
        let close_btn_x = 755.0;
        assert!(drag_rect.max.x < close_btn_x);

        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut window = MainWindow::new_fast_with_config(crate::config::AppConfig::default(), warm_slot);
        assert!(!window.is_closing);
        assert!(window.active_preview_theme.is_some());

        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts_for_config(&ctx, &window.config);
        window.begin_fast_close(&ctx);
        assert!(window.is_closing);

        // Subsequent update_ui returns immediately while closing
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            window.update_ui(ctx);
        });
        assert!(output.shapes.is_empty());
    }

    #[test]
    fn test_mainwindow_prelaunch_crash_doctor_guard_modal() {
        let _sb = UiAppTestSandbox::new("crash_doctor_modal");
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut cfg = crate::config::AppConfig::default();
        cfg.target_fps = 165;
        let mut window = MainWindow::new_fast_with_config(cfg, warm_slot);
        window.editing_studio_flags = false;
        window.flags_editor_text = r#"{
            "DFIntTaskSchedulerTargetFps": 165,
            "FFlagDebugGraphicsPreferVulkan": "True",
            "FFlagDebugGraphicsPreferD3D11": "True",
            "FFlagDebugGraphicsPreferOpenGL": "True"
        }"#
        .to_string();

        window.launch_roblox();
        assert!(
            window.crash_doctor_guard_issues.is_some(),
            "Conflicting flags must trigger pre-launch Crash Doctor guard modal"
        );
        assert!(!window.cached_roblox_running);

        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts_for_config(&ctx, &window.config);
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            window.update_ui(ctx);
        });
        assert!(!out.shapes.is_empty());

        // Pressing Esc dismisses the modal cleanly
        let mut esc_input = egui::RawInput::default();
        esc_input.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = ctx.run(esc_input, |ctx| {
            window.update_ui(ctx);
        });
        assert!(window.crash_doctor_guard_issues.is_none());
    }

    #[test]
    fn test_window_geometry_sanitization_and_startup_tab_persistence() {
        let _sb = UiAppTestSandbox::new("window_geom");
        use crate::config::StartupTab;
        use super::ActiveTab;

        assert_eq!(
            MainWindow::sanitize_captured_window_geometry(-32000.0, -32000.0, 780.0, 580.0),
            None
        );
        assert_eq!(
            MainWindow::sanitize_captured_window_geometry(f32::NAN, 100.0, 780.0, 580.0),
            None
        );
        assert_eq!(
            MainWindow::sanitize_captured_window_geometry(100.0, 100.0, 0.0, 580.0),
            None
        );
        // Valid negative coordinates on a secondary monitor to the left of primary must be preserved
        assert_eq!(
            MainWindow::sanitize_captured_window_geometry(-1400.0, 120.0, 820.0, 620.0),
            Some((-1400.0, 120.0, 820.0, 620.0))
        );

        let mut cfg = crate::config::AppConfig::default();
        cfg.window_x = Some(-1400.0);
        cfg.window_y = Some(120.0);
        cfg.window_width = Some(820.0);
        cfg.window_height = Some(620.0);

        let dual_monitors = [(-1920.0, 0.0, 0.0, 1080.0), (0.0, 0.0, 1920.0, 1080.0)];
        assert_eq!(
            MainWindow::resolve_restored_window_geometry_in_bounds(&cfg, 1920.0, 1080.0, &dual_monitors),
            (-1400.0, 120.0, 820.0, 620.0)
        );

        // If left monitor is disconnected, re-center cleanly on primary display
        let primary_only = [(0.0, 0.0, 1920.0, 1080.0)];
        let (rx, ry, rw, rh) =
            MainWindow::resolve_restored_window_geometry_in_bounds(&cfg, 1920.0, 1080.0, &primary_only);
        assert_eq!((rw, rh), (820.0, 620.0));
        assert!(rx >= 0.0 && ry >= 0.0);

        // StartupTab resolution
        cfg.startup_tab = StartupTab::RememberLast;
        cfg.last_active_tab = Some("Mods".to_string());
        assert_eq!(ActiveTab::resolve_startup_tab(&cfg), ActiveTab::Mods);
        cfg.startup_tab = StartupTab::Installation;
        assert_eq!(ActiveTab::resolve_startup_tab(&cfg), ActiveTab::Installation);

        // Moving/resizing or switching tabs with autosave_enabled == false must NOT create false "Save Settings *"
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut cfg2 = crate::config::AppConfig::default();
        cfg2.autosave_enabled = false;
        cfg2.startup_tab = StartupTab::RememberLast;
        cfg2.last_active_tab = Some("FastFlags".to_string());
        let mut win = MainWindow::new_fast_with_config(cfg2, warm_slot);
        assert_eq!(win.current_tab, ActiveTab::FastFlags);
        win.current_tab = ActiveTab::Themes;
        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            win.update_ui(ctx);
        });
        assert_eq!(win.config.last_active_tab.as_deref(), Some("Themes"));
        assert_eq!(win.config, win.last_saved_config);
    }

    #[test]
    fn test_mainwindow_multi_instance_session_controls_and_copy_close() {
        let sb = UiAppTestSandbox::new("multi_instance_sessions");
        let sb_file = sb.root.join("active_server.json");
        crate::config::Paths::set_test_server_state_path(Some(sb_file.clone()));
        crate::launcher::process::set_test_safety_guard(true);
        crate::launcher::process::set_mock_roblox_pids(Some(vec![77001, 77002]));

        let s1 = crate::launcher::server_tracker::RobloxSession {
            pid: 77001,
            username: Some("MainAcc".to_string()),
            server_ip: Some("203.0.113.10".to_string()),
            server_location: Some("Tokyo, Japan".to_string()),
            ping_ms: Some(32),
            job_id: Some("job-abc".to_string()),
            place_id: Some(1818),
            status: crate::config::ServerStatus::InGame,
            updated_at: 2000,
            ..Default::default()
        };
        let s2 = crate::launcher::server_tracker::RobloxSession {
            pid: 77002,
            username: Some("AltAcc".to_string()),
            server_ip: None,
            server_location: None,
            ping_ms: None,
            job_id: None,
            place_id: None,
            status: crate::config::ServerStatus::InMenu,
            updated_at: 2001,
            ..Default::default()
        };
        let mut sessions_map = std::collections::HashMap::new();
        sessions_map.insert(77001, s1.clone());
        sessions_map.insert(77002, s2.clone());
        let active_state = crate::launcher::server_tracker::ActiveServerState {
            pid: Some(77001),
            status: crate::config::ServerStatus::InGame,
            updated_at: 2001,
            sessions: sessions_map,
            ..Default::default()
        };
        std::fs::write(&sb_file, serde_json::to_string(&active_state).unwrap()).unwrap();

        assert_eq!(
            MainWindow::session_join_uri(&s1).as_deref(),
            Some("roblox://experiences/start?placeId=1818&gameInstanceId=job-abc")
        );
        assert_eq!(MainWindow::session_join_uri(&s2), None);

        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut win = MainWindow::new_fast_with_config(crate::config::AppConfig::default(), warm_slot);
        win.cached_roblox_running = true;
        win.cached_active_sessions = vec![s1, s2];

        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts(&ctx);
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(780.0, 580.0),
                )),
                ..Default::default()
            },
            |ctx| {
                win.update_ui(ctx);
            },
        );
        assert!(!out.shapes.is_empty());

        win.perform_session_close(77001);
        assert_eq!(win.cached_active_sessions.len(), 1);
        assert_eq!(win.cached_active_sessions[0].pid, 77002);
        assert_eq!(crate::launcher::process::find_roblox_pids(), vec![77002]);
    }

    fn collect_titlebar_shapes(
        shape: &egui::epaint::Shape,
        clip_rect: egui::Rect,
        out_texts: &mut Vec<(String, egui::Rect, egui::Rect)>,
        out_icon_rects: &mut Vec<egui::Rect>,
        out_widget_rects: &mut Vec<egui::Rect>,
    ) {
        match shape {
            egui::epaint::Shape::Vec(children) => {
                for child in children {
                    collect_titlebar_shapes(
                        child,
                        clip_rect,
                        out_texts,
                        out_icon_rects,
                        out_widget_rects,
                    );
                }
            }
            egui::epaint::Shape::Text(text_shape) => {
                let text = text_shape.galley.text().to_string();
                let rect = text_shape.visual_bounding_rect();
                out_texts.push((text, rect, clip_rect));
            }
            egui::epaint::Shape::Rect(rect_shape) => {
                if rect_shape.rect.width() < 260.0 && rect_shape.rect.height() < 34.0 {
                    out_widget_rects.push(rect_shape.rect);
                }
            }
            egui::epaint::Shape::Mesh(mesh) => {
                if !mesh.indices.is_empty() {
                    let mut rect = egui::Rect::NOTHING;
                    for v in &mesh.vertices {
                        rect.extend_with(v.pos);
                    }
                    if rect.width() <= 24.0 && rect.height() <= 24.0 {
                        out_icon_rects.push(rect);
                    }
                }
            }
            _ => {}
        }
    }

    #[test]
    fn test_titlebar_no_overlap_or_clipping_across_scales_and_min_size() {
        let _sb = UiAppTestSandbox::new("titlebar_scales");
        use crate::config::{AppConfig, UI_SCALE_PRESETS};
        use crate::ui::overlay_hud::EguiSoftwareRenderer;

        let sizes = [(780usize, 580usize), (640usize, 440usize)];
        for &(phys_w, phys_h) in &sizes {
            for &scale in &UI_SCALE_PRESETS {
                for compact in [false, true] {
                    for dirty_manual in [false, true] {
                        let ctx = egui::Context::default();
                        crate::ui::style::StyleManager::setup_fonts(&ctx);
                        crate::ui::style::StyleManager::apply_theme_variant(
                            &ctx,
                            crate::config::UiTheme::OxideMidnight,
                        );

                        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
                        let mut cfg = AppConfig::default();
                        cfg.ui_scale = scale;
                        cfg.compact_density = compact;
                        cfg.autosave_enabled = !dirty_manual;
                        let mut win = MainWindow::new_fast_with_config(cfg, warm_slot);
                        if dirty_manual {
                            win.config.target_fps = 120;
                            assert_ne!(win.config, win.last_saved_config);
                        }

                        let logical_w = phys_w as f32 / scale;
                        let logical_h = phys_h as f32 / scale;

                        // Frame 1 runs at zoom_factor=1.0 with unscaled OS points (phys_w x phys_h) and calls
                        // ctx.set_zoom_factor(scale); egui scales screen_rect by 1/scale into logical_w x logical_h on Frame 2.
                        let _ = ctx.run(
                            egui::RawInput {
                                screen_rect: Some(egui::Rect::from_min_size(
                                    egui::Pos2::ZERO,
                                    egui::vec2(phys_w as f32, phys_h as f32),
                                )),
                                time: Some(0.5),
                                ..Default::default()
                            },
                            |ctx| win.update_ui(ctx),
                        );

                        // Frame 2 renders with the active zoom_factor == scale at exact logical_w x logical_h
                        let out = ctx.run(
                            egui::RawInput {
                                screen_rect: Some(egui::Rect::from_min_size(
                                    egui::Pos2::ZERO,
                                    egui::vec2(logical_w, logical_h),
                                )),
                                time: Some(0.6),
                                ..Default::default()
                            },
                            |ctx| win.update_ui(ctx),
                        );
                        assert!((ctx.zoom_factor() - scale).abs() < 1e-4);
                        assert!((ctx.screen_rect().width() - logical_w).abs() < 1.0);

                        let mut all_texts = Vec::new();
                        let mut icon_rects = Vec::new();
                        let mut widget_rects = Vec::new();
                        for clipped in &out.shapes {
                            collect_titlebar_shapes(
                                &clipped.shape,
                                clipped.clip_rect,
                                &mut all_texts,
                                &mut icon_rects,
                                &mut widget_rects,
                            );
                        }

                        let dash_y = all_texts
                            .iter()
                            .find(|(t, _, _)| t == "Dashboard")
                            .map(|(_, r, _)| r.min.y)
                            .expect("Dashboard tab must be rendered");

                        let titlebar_texts: Vec<_> = all_texts
                            .into_iter()
                            .filter(|(_, r, _)| r.min.y < dash_y - 2.0)
                            .collect();
                        assert!(
                            titlebar_texts.iter().any(|(t, _, _)| t == "OXIDESTRAP"),
                            "OXIDESTRAP title missing at {}x{} scale={}",
                            phys_w,
                            phys_h,
                            scale
                        );
                        if phys_w == 780 && (scale - 1.0).abs() < 1e-4 && !dirty_manual {
                            assert!(
                                titlebar_texts.iter().any(|(t, _, _)| t == "Ctrl+K Search"),
                                "Full titlebar should preserve 'Ctrl+K Search' at 780x580 @ 100% when clean"
                            );
                        }

                        // Zero text clipping inside clip_rect or screen bounds
                        for (txt, rect, clip) in &titlebar_texts {
                            assert!(
                                rect.min.x >= clip.min.x - 0.5
                                    && rect.max.x <= clip.max.x + 0.5
                                    && rect.min.y >= clip.min.y - 0.5
                                    && rect.max.y <= clip.max.y + 0.5,
                                "Titlebar text '{}' clipped by clip_rect at {}x{} scale={} compact={} dirty={}: rect={:?} clip={:?}",
                                txt, phys_w, phys_h, scale, compact, dirty_manual, rect, clip
                            );
                            assert!(
                                rect.min.x >= 0.0 && rect.max.x <= logical_w,
                                "Titlebar text '{}' outside logical width {} at {}x{} scale={}: rect={:?}",
                                txt, logical_w, phys_w, phys_h, scale, rect
                            );
                        }

                        // Zero pairwise horizontal/2D overlap between titlebar text galleys
                        for i in 0..titlebar_texts.len() {
                            for j in (i + 1)..titlebar_texts.len() {
                                let (ref ta, ra, _) = titlebar_texts[i];
                                let (ref tb, rb, _) = titlebar_texts[j];
                                assert!(
                                    !ra.intersects(rb),
                                    "Titlebar overlap at {}x{} scale={} compact={} dirty={}: '{}' {:?} vs '{}' {:?}",
                                    phys_w, phys_h, scale, compact, dirty_manual, ta, ra, tb, rb
                                );
                            }
                        }

                        // Zero widget box (checkbox square, button bg, badge pill) overlap with unrelated titlebar texts
                        for wrect in widget_rects.iter().filter(|r| r.min.y < dash_y - 2.0) {
                            assert!(
                                wrect.min.x >= 0.0 && wrect.max.x <= logical_w,
                                "Titlebar widget rect {:?} outside logical width {} at {}x{} scale={}",
                                wrect, logical_w, phys_w, phys_h, scale
                            );
                            let contained_texts: Vec<_> = titlebar_texts
                                .iter()
                                .filter(|(_, tr, _)| wrect.intersects(*tr))
                                .collect();
                            assert!(
                                contained_texts.len() <= 1,
                                "Titlebar widget rect {:?} intersects multiple texts {:?} at {}x{} scale={} compact={} dirty={}",
                                wrect,
                                contained_texts.iter().map(|(t, r, _)| (t, r)).collect::<Vec<_>>(),
                                phys_w, phys_h, scale, compact, dirty_manual
                            );
                        }

                        // Titlebar text must not overlap the app icon or the rightmost window control buttons (Min/Max/Close)
                        let window_controls_min_x = logical_w - (if compact { 8.0 } else { 12.0 }) - (3.0 * 26.0 + 8.0);
                        for (txt, rect, _) in &titlebar_texts {
                            for icon_rect in &icon_rects {
                                if icon_rect.min.y < dash_y - 2.0 {
                                    assert!(
                                        !rect.intersects(*icon_rect),
                                        "Titlebar text '{}' {:?} overlaps icon {:?} at {}x{} scale={}",
                                        txt, rect, icon_rect, phys_w, phys_h, scale
                                    );
                                }
                            }
                            if rect.min.y < 36.0 {
                                assert!(
                                    rect.max.x <= window_controls_min_x,
                                    "Titlebar text '{}' {:?} intrudes into window controls x>={:.1} at {}x{} scale={}",
                                    txt, rect, window_controls_min_x, phys_w, phys_h, scale
                                );
                            }
                        }

                        // Verify zero corner alpha leaks at both 780x580 and 640x440
                        let mut soft = EguiSoftwareRenderer::new();
                        let mut bgra = Vec::with_capacity(phys_w * phys_h * 4);
                        soft.render_output_to_bgra(&ctx, out, phys_w, phys_h, &mut bgra);
                        for &(x, y) in &[
                            (0usize, 0usize),
                            (phys_w - 1, 0),
                            (0, phys_h - 1),
                            (phys_w - 1, phys_h - 1),
                        ] {
                            let alpha = bgra[(y * phys_w + x) * 4 + 3];
                            assert_eq!(
                                alpha, 0,
                                "Corner ({}, {}) leaked alpha={} at {}x{} scale={} compact={}",
                                x, y, alpha, phys_w, phys_h, scale, compact
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn test_m3_mainwindow_undo_redo_and_profile_isolation() {
        let _sb = UiAppTestSandbox::new("m3_undo_redo");
        let mut cfg = crate::config::AppConfig::default();
        cfg.autosave_enabled = false;
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut win = MainWindow::new_fast_with_config(cfg, warm_slot);
        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts(&ctx);

        let initial_player = win.flags_editor_text.clone();
        assert!(!win.can_undo_flags());
        assert!(!win.can_redo_flags());

        // Step 1: FPS preset update
        win.apply_preset_update(crate::fastflags::manager::PresetUpdate::Fps(165));
        let after_fps = win.flags_editor_text.clone();
        assert_ne!(after_fps, initial_player);
        assert!(win.can_undo_flags());

        // Step 2: Engineering Preset
        let wireframe = crate::fastflags::presets::get_preset(
            crate::fastflags::presets::PRESET_WIREFRAME,
        )
        .unwrap();
        win.apply_engineering_preset(wireframe);
        let after_wireframe = win.flags_editor_text.clone();
        assert!(after_wireframe.contains("FFlagDebugRenderingSetWireframe"));

        // Step 3: Import Diff Preview Cancel -> no change; Confirm -> merges + pushes undo
        win.begin_import_diff_preview_from_str(
            "test.json",
            r#"{"FFlagDebugSkyGray": "True"}"#,
        )
        .unwrap();
        assert!(win.pending_import_diff.is_some());
        win.cancel_pending_import_diff();
        assert!(win.pending_import_diff.is_none());
        assert_eq!(win.flags_editor_text, after_wireframe);

        win.begin_import_diff_preview_from_str(
            "test.json",
            r#"{"FFlagDebugSkyGray": "True"}"#,
        )
        .unwrap();
        win.confirm_pending_import_diff().unwrap();
        let after_import = win.flags_editor_text.clone();
        assert!(after_import.contains("FFlagDebugSkyGray"));

        // Switch to Studio: Studio has an independent undo stack
        win.switch_fastflags_profile_target(true);
        assert!(!win.can_undo_flags());
        win.insert_flag_preset("FFlagDebugSkyGray", serde_json::json!("True"));
        assert!(win.can_undo_flags());
        assert!(win.perform_flags_undo(&ctx));
        assert!(!win.can_undo_flags());

        // Switch back to Player: Player undo stack is untouched and steps backward cleanly
        win.switch_fastflags_profile_target(false);
        assert_eq!(win.flags_editor_text, after_import);
        assert!(win.perform_flags_undo(&ctx));
        assert_eq!(win.flags_editor_text, after_wireframe);
        assert!(win.perform_flags_undo(&ctx));
        assert_eq!(win.flags_editor_text, after_fps);
        assert!(win.perform_flags_undo(&ctx));
        assert_eq!(win.flags_editor_text, initial_player);
        assert!(!win.can_undo_flags());
        assert!(win.can_redo_flags());

        assert!(win.perform_flags_redo(&ctx));
        assert_eq!(win.flags_editor_text, after_fps);
        assert!(win.perform_flags_redo(&ctx));
        assert_eq!(win.flags_editor_text, after_wireframe);
        assert!(win.perform_flags_redo(&ctx));
        assert_eq!(win.flags_editor_text, after_import);
        assert!(!win.can_redo_flags());
    }

    #[test]
    fn test_m3_mainwindow_bidirectional_studio_player_sync_and_undo() {
        let _sb = UiAppTestSandbox::new("m3_studio_sync");
        let mut cfg = crate::config::AppConfig::default();
        cfg.autosave_enabled = false;
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut win = MainWindow::new_fast_with_config(cfg, warm_slot);
        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts(&ctx);

        win.flags_editor_text = serde_json::to_string_pretty(&serde_json::json!({
            "DFIntTaskSchedulerTargetFps": 240,
            "FFlagDisablePostFx": "True",
            "FFlagDebugGraphicsDisableDirect3D11": "True",
            "FFlagHandleAltEnterFullscreenManually": "False"
        }))
        .unwrap();
        win.player_undo_history.reset(win.flags_editor_text.clone());

        let studio_init = serde_json::to_string_pretty(&serde_json::json!({
            "DFIntTaskSchedulerTargetFps": 120,
            "FFlagDebugSkyGray": "True",
            "FFlagStudioRibbonBarV2": "True"
        }))
        .unwrap();
        win.studio_flags_stash = Some((studio_init.clone(), studio_init.clone(), None));
        win.studio_undo_history.reset(studio_init);

        let diff = win.compute_live_player_studio_diff().unwrap();
        assert_eq!(diff.different_count, 1);
        assert!(diff.excluded_for_studio_count >= 2);
        assert!(diff.excluded_for_player_count >= 1);

        // Selective Player -> Studio
        let p2s = win
            .apply_player_to_studio_sync(Some(&[
                "FFlagDisablePostFx".to_string(),
                "FFlagDebugGraphicsDisableDirect3D11".to_string(),
            ]))
            .unwrap();
        assert_eq!(p2s.copied_keys, vec!["FFlagDisablePostFx".to_string()]);
        assert_eq!(p2s.skipped_incompatible.len(), 1);
        assert_eq!(
            win.config.studio_custom_flags.get("FFlagDisablePostFx"),
            Some(&serde_json::json!("True"))
        );
        assert!(!win
            .config
            .studio_custom_flags
            .contains_key("FFlagDebugGraphicsDisableDirect3D11"));

        // Bulk Studio -> Player (active target is Player)
        let pre_sync_player = win.flags_editor_text.clone();
        let s2p = win.apply_studio_to_player_sync(None).unwrap();
        assert!(s2p.copied_keys.contains(&"FFlagDebugSkyGray".to_string()));
        assert!(s2p
            .skipped_incompatible
            .iter()
            .any(|(k, _)| k == "FFlagStudioRibbonBarV2"));
        assert!(win.flags_editor_text.contains("FFlagDebugSkyGray"));
        assert!(!win.flags_editor_text.contains("FFlagStudioRibbonBarV2"));
        assert_eq!(win.config.target_fps, 120);

        // Undo restores pre-sync Player JSON
        assert!(win.perform_flags_undo(&ctx));
        assert_eq!(win.flags_editor_text, pre_sync_player);
        assert_eq!(win.config.target_fps, 240);
    }

    #[test]
    fn test_m3_drag_drop_json_opens_import_diff_modal() {
        let _sb = UiAppTestSandbox::new("m3_drag_drop");
        let mut cfg = crate::config::AppConfig::default();
        cfg.startup_tab = crate::config::StartupTab::FastFlags;
        cfg.autosave_enabled = false;
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut win = MainWindow::new_fast_with_config(cfg, warm_slot);
        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts(&ctx);
        let size = egui::vec2(1000.0, 2600.0);

        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| win.update_ui(ctx),
        );

        let tmp = std::env::temp_dir().join(format!("oxidestrap_drop_diag_{}.json", std::process::id()));
        std::fs::write(&tmp, r#"{"FFlagDebugSkyGray": "True"}"#).unwrap();

        let _drop_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                dropped_files: vec![egui::DroppedFile {
                    path: Some(tmp.clone()),
                    ..Default::default()
                }],
                ..Default::default()
            },
            |ctx| win.update_ui(ctx),
        );
        let _ = std::fs::remove_file(&tmp);
        assert!(
            win.pending_import_diff.is_some(),
            "pending_import_diff must be Some after drop! status={:?}",
            win.status_msg
        );
        let _sizing_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| win.update_ui(ctx),
        );
        let modal_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| win.update_ui(ctx),
        );
        fn has_text(s: &egui::epaint::Shape, needle: &str) -> bool {
            match s {
                egui::epaint::Shape::Vec(v) => v.iter().any(|c| has_text(c, needle)),
                egui::epaint::Shape::Text(t) => t.galley.text().contains(needle),
                _ => false,
            }
        }
        assert!(
            modal_out.shapes.iter().any(|cs| has_text(&cs.shape, "FastFlags Import Diff Preview")),
            "modal_out must render FastFlags Import Diff Preview! after_modal_pending={} shape_count={}",
            win.pending_import_diff.is_some(),
            modal_out.shapes.len()
        );
    }

    #[test]
    fn test_pinned_player_version_honored_by_live_flags_mainwindow_and_replace_config() {
        use crate::fastflags::manager::FastFlagManager;
        use crate::launcher::updater::RobloxUpdater;

        let sb = UiAppTestSandbox::new("pinned_player_flags");
        let versions_dir = sb.root.join("Versions");
        let v_old = versions_dir.join("version-pinned-old");
        let v_new = versions_dir.join("version-latest-new");
        std::fs::create_dir_all(v_old.join("ClientSettings")).unwrap();
        std::fs::create_dir_all(v_new.join("ClientSettings")).unwrap();

        // Small non-PE marker files (matching updater.rs dummy-marker unit tests) with distinct mtimes
        std::fs::write(v_old.join("RobloxPlayerBeta.exe"), vec![1u8; 64]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(v_new.join("RobloxPlayerBeta.exe"), vec![2u8; 64]).unwrap();

        // Stale unpinned latest version carries Profile A (120 FPS, FFlagStaleUnpinnedFlag)
        let mut cfg_a = crate::config::AppConfig::default();
        cfg_a.target_fps = 120;
        cfg_a.rendering_api = crate::config::RenderingApi::Direct3D11;
        cfg_a.custom_flags.insert(
            "FFlagStaleUnpinnedFlag".to_string(),
            serde_json::json!("True"),
        );
        FastFlagManager::apply_profile_to_version(&v_new, &cfg_a).unwrap();

        // Active config pins version-pinned-old and uses Profile B (240 FPS, FFlagPinnedProfileFlag)
        let mut cfg_b = crate::config::AppConfig::default();
        cfg_b.pinned_player_version = Some("version-pinned-old".to_string());
        cfg_b.target_fps = 240;
        cfg_b.rendering_api = crate::config::RenderingApi::Vulkan;
        cfg_b.custom_flags.insert(
            "FFlagPinnedProfileFlag".to_string(),
            serde_json::json!("True"),
        );
        cfg_b.save().unwrap();
        FastFlagManager::apply_profile_to_installed_player(&cfg_b);

        // Sanity: unpinned fast lookup sees version-latest-new, launch resolver sees version-pinned-old
        assert_eq!(
            RobloxUpdater::get_installed_version_fast().map(|(v, _)| v),
            Some("version-latest-new".to_string())
        );
        assert_eq!(
            RobloxUpdater::resolve_player_version_for_launch(&cfg_b).map(|(v, _)| v),
            Some("version-pinned-old".to_string())
        );

        // (a) get_live_flags_json honors pinned_player_version
        let (live_json, live_path) = FastFlagManager::get_live_flags_json(&cfg_b, None);
        assert_eq!(
            live_path,
            Some(v_old.join("ClientSettings").join("ClientAppSettings.json"))
        );
        assert!(live_json.contains("FFlagPinnedProfileFlag"));
        assert!(!live_json.contains("FFlagStaleUnpinnedFlag"));
        assert!(live_json.contains("\"DFIntTaskSchedulerTargetFps\": 240"));

        // (b) MainWindow::new() and new_fast_with_config load pinned build and never revert to stale build
        let mut win = MainWindow::new();
        assert_eq!(win.installed_version.as_deref(), Some("version-pinned-old"));
        assert!(win.flags_editor_text().contains("FFlagPinnedProfileFlag"));
        assert!(!win.flags_editor_text().contains("FFlagStaleUnpinnedFlag"));
        assert_eq!(win.config.target_fps, 240);
        assert_eq!(
            win.config.custom_flags.get("FFlagPinnedProfileFlag"),
            Some(&serde_json::json!("True"))
        );
        assert!(!win.config.custom_flags.contains_key("FFlagStaleUnpinnedFlag"));

        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let fast_win = MainWindow::new_fast_with_config(cfg_b.clone(), warm_slot);
        assert_eq!(fast_win.installed_version.as_deref(), Some("version-pinned-old"));
        assert!(fast_win.flags_editor_text().contains("FFlagPinnedProfileFlag"));
        assert!(!fast_win.flags_editor_text().contains("FFlagStaleUnpinnedFlag"));
        assert_eq!(fast_win.config.target_fps, 240);

        // (c) replace_config_and_refresh updates pinned build and reloads its fresh flags into editor
        let mut cfg_c = crate::config::AppConfig::default();
        cfg_c.pinned_player_version = Some("version-pinned-old".to_string());
        cfg_c.target_fps = 360;
        cfg_c.rendering_api = crate::config::RenderingApi::Vulkan;
        cfg_c.custom_flags.insert(
            "FFlagFreshProfileC".to_string(),
            serde_json::json!("True"),
        );
        win.replace_config_and_refresh(cfg_c);
        assert!(win.flags_editor_text().contains("FFlagFreshProfileC"));
        assert!(!win.flags_editor_text().contains("FFlagPinnedProfileFlag"));
        assert!(!win.flags_editor_text().contains("FFlagStaleUnpinnedFlag"));
        assert_eq!(win.config.target_fps, 360);

        let v_old_disk =
            std::fs::read_to_string(v_old.join("ClientSettings").join("ClientAppSettings.json"))
                .unwrap();
        assert!(v_old_disk.contains("FFlagFreshProfileC"));
        assert!(v_old_disk.contains("\"DFIntTaskSchedulerTargetFps\": 360"));

        // (d) save_settings updates pinned version without reading or overwriting from stale version
        win.config.target_fps = 144;
        win.save_settings();
        let v_old_after_save =
            std::fs::read_to_string(v_old.join("ClientSettings").join("ClientAppSettings.json"))
                .unwrap();
        assert!(v_old_after_save.contains("\"DFIntTaskSchedulerTargetFps\": 144"));
        let v_new_after_save =
            std::fs::read_to_string(v_new.join("ClientSettings").join("ClientAppSettings.json"))
                .unwrap();
        assert!(v_new_after_save.contains("FFlagStaleUnpinnedFlag"));
    }

    #[test]
    fn test_studio_watcher_auto_attach_independent_of_player_running() {
        // Outer polling gate must fire when Studio is running even if Roblox Player is closed.
        assert!(MainWindow::should_poll_background_watchers(
            false,
            true,
            false,
            std::time::Duration::from_millis(2500),
        ));
        assert!(!MainWindow::should_poll_background_watchers(
            false,
            false,
            false,
            std::time::Duration::from_millis(2500),
        ));
        assert!(!MainWindow::should_poll_background_watchers(
            false,
            true,
            true,
            std::time::Duration::from_millis(2500),
        ));
        assert!(!MainWindow::should_poll_background_watchers(
            false,
            true,
            false,
            std::time::Duration::from_millis(1500),
        ));

        // Unwatched Studio PID 4242 attaches when Discord RPC + Studio RPC are enabled OR when
        // automatic crash reports are enabled, independent of Player running state; already-watched PIDs are filtered out.
        assert_eq!(
            MainWindow::studio_watcher_pids_to_attach(
                true,
                false,
                true,
                true,
                || vec![4242],
                |_| false,
            ),
            vec![4242]
        );
        assert_eq!(
            MainWindow::studio_watcher_pids_to_attach(
                true,
                true,
                false,
                false,
                || vec![4242],
                |_| false,
            ),
            vec![4242]
        );
        assert_eq!(
            MainWindow::studio_watcher_pids_to_attach(
                true,
                true,
                true,
                false,
                || vec![4242, 4343],
                |pid| pid == 4242,
            ),
            vec![4343]
        );
        assert!(MainWindow::studio_watcher_pids_to_attach(
            true,
            true,
            true,
            true,
            || vec![4242],
            |_| true,
        )
        .is_empty());

        // Disabled crash reports + disabled Studio RPC, or Studio not running, must return empty without polling Studio PIDs.
        assert!(MainWindow::studio_watcher_pids_to_attach(
            true,
            false,
            true,
            false,
            || panic!("must not query Studio PIDs when crash reports and Studio RPC are both disabled"),
            |_| false,
        )
        .is_empty());
        assert!(MainWindow::studio_watcher_pids_to_attach(
            true,
            false,
            false,
            true,
            || panic!("must not query Studio PIDs when crash reports and Discord RPC are both disabled"),
            |_| false,
        )
        .is_empty());
        assert!(MainWindow::studio_watcher_pids_to_attach(
            false,
            true,
            true,
            true,
            || panic!("must not query Studio PIDs when cached_studio_running is false"),
            |_| false,
        )
        .is_empty());
    }

    #[test]
    fn test_idle_gui_polling_and_repaint_gates() {
        use std::time::Duration;
        use crate::ui::app::ActiveTab;
        // 30 FPS theme animation repaints stay active whenever visible (including unfocused or half-covered),
        // and pause ONLY when 100% occluded behind opaque windows, minimized, or inside the test harness.
        // Unfocused + visible -> true
        assert!(MainWindow::should_request_theme_animation_repaint(
            false, true, false, true, false
        ));
        // Half-covered + visible (Themes tab animating) -> true
        assert!(MainWindow::should_request_theme_animation_repaint(
            false, true, false, false, true
        ));
        // 100% occluded behind opaque windows -> false
        assert!(!MainWindow::should_request_theme_animation_repaint(
            false, false, false, true, true
        ));
        // Minimized -> false
        assert!(!MainWindow::should_request_theme_animation_repaint(
            true, false, false, true, true
        ));
        assert!(!MainWindow::should_request_theme_animation_repaint(
            true, true, false, true, true
        ));
        // Inside test harness -> false
        assert!(!MainWindow::should_request_theme_animation_repaint(
            false, true, true, true, true
        ));

        // LogMirror stays active ONLY on visible + focused/hovered DeveloperConsole tab
        assert!(MainWindow::should_keep_log_mirror_active(
            ActiveTab::DeveloperConsole,
            false,
            true,
            false
        ));
        assert!(MainWindow::should_keep_log_mirror_active(
            ActiveTab::DeveloperConsole,
            false,
            false,
            true
        ));
        assert!(!MainWindow::should_keep_log_mirror_active(
            ActiveTab::DeveloperConsole,
            false,
            false,
            false
        ));
        assert!(!MainWindow::should_keep_log_mirror_active(
            ActiveTab::Dashboard,
            false,
            true,
            true
        ));
        assert!(!MainWindow::should_keep_log_mirror_active(
            ActiveTab::DeveloperConsole,
            true,
            true,
            true
        ));

        // Server-history ICMP prober runs ONLY on focused, non-minimized Dashboard tab
        assert!(MainWindow::should_spawn_server_history_probe(
            ActiveTab::Dashboard,
            false,
            true,
            true,
            Duration::from_secs(5),
            false
        ));
        assert!(!MainWindow::should_spawn_server_history_probe(
            ActiveTab::Dashboard,
            false,
            false,
            true,
            Duration::from_secs(30),
            false
        ));
        assert!(!MainWindow::should_spawn_server_history_probe(
            ActiveTab::FastFlags,
            false,
            true,
            true,
            Duration::from_secs(30),
            false
        ));
        assert!(!MainWindow::should_spawn_server_history_probe(
            ActiveTab::Dashboard,
            true,
            true,
            true,
            Duration::from_secs(30),
            false
        ));
        assert!(!MainWindow::should_spawn_server_history_probe(
            ActiveTab::Dashboard,
            false,
            true,
            false,
            Duration::from_secs(30),
            false
        ));
    }

    #[test]
    fn test_cached_allowlist_audit_reuses_arc_and_invalidates_on_edit_or_mode_switch() {
        use std::hash::{Hash, Hasher};

        let ctx = egui::Context::default();
        let hash_of = |s: &str| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            s.hash(&mut h);
            (h.finish(), s.len())
        };

        let json_a = "{\"DFIntTaskSchedulerTargetFps\": 240}";
        let (ha, la) = hash_of(json_a);
        let r1 = MainWindow::cached_allowlist_audit(&ctx, json_a, ha, la, false);
        let r2 = MainWindow::cached_allowlist_audit(&ctx, json_a, ha, la, false);
        assert!(std::sync::Arc::ptr_eq(&r1, &r2));
        assert_eq!(r1.total_flags, 1);

        // Toggling Studio vs Player mode must invalidate cache
        let r_studio = MainWindow::cached_allowlist_audit(&ctx, json_a, ha, la, true);
        assert!(!std::sync::Arc::ptr_eq(&r1, &r_studio));
        assert_eq!(r_studio.honored_local, 1);

        // Editing JSON text must invalidate cache
        let json_b = "{\"DFIntTaskSchedulerTargetFps\": 240, \"FFlagCustomFlag\": \"True\"}";
        let (hb, lb) = hash_of(json_b);
        let r3 = MainWindow::cached_allowlist_audit(&ctx, json_b, hb, lb, false);
        assert!(!std::sync::Arc::ptr_eq(&r1, &r3));
        assert_eq!(r3.total_flags, 2);
    }

    #[test]
    fn test_game_dvr_status_line_pure_ascii_and_semantics() {
        assert_eq!(MainWindow::format_game_dvr_status_line(None), None);

        let (off_line, off_warn) =
            MainWindow::format_game_dvr_status_line(Some(false)).expect("Some(false) must format");
        assert!(!off_warn);
        assert!(off_line.is_ascii());
        assert_eq!(off_line, "Windows GameDVR Capture: Off (Optimal)");

        let (on_line, on_warn) =
            MainWindow::format_game_dvr_status_line(Some(true)).expect("Some(true) must format");
        assert!(on_warn);
        assert!(on_line.is_ascii());
        assert!(on_line.contains("Windows GameDVR Capture: Active"));
        assert!(on_line.contains("Windows Settings > Gaming > Captures"));
    }

    #[test]
    fn test_all_organized_tabs_and_subtabs_render_cleanly_with_zero_feature_loss() {
        use crate::ui::app::ActiveTab;
        use crate::ui::tabs::{
            ModsSubTab, PerformanceSubTab, SettingsSubTab, SetupSubTab, SocialProfilesSubTab,
        };
        let _guard = crate::launcher::process::ProcessTestGuard::acquire_with_safety_guard();
        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts(&ctx);
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut win = MainWindow::new_fast_with_config(crate::config::AppConfig::default(), warm_slot);

        let collect = |out: &egui::FullOutput| -> String {
            fn walk(s: &egui::epaint::Shape, acc: &mut Vec<String>) {
                match s {
                    egui::epaint::Shape::Vec(v) => v.iter().for_each(|c| walk(c, acc)),
                    egui::epaint::Shape::Text(t) => acc.push(t.galley.text().to_string()),
                    _ => {}
                }
            }
            let mut acc = Vec::new();
            for c in &out.shapes {
                walk(&c.shape, &mut acc);
            }
            acc.join("\n")
        };

        let render = |win: &mut MainWindow| -> String {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1100.0, 2600.0),
                    )),
                    ..Default::default()
                },
                |c| win.update_ui(c),
            );
            collect(&out)
        };

        // 1. Dashboard
        win.current_tab = ActiveTab::Dashboard;
        let dash = render(&mut win);
        assert!(dash.contains("Launch Roblox Client"));
        assert!(dash.contains("1-Click Smart FPS Maximizer"));

        // 2. Performance & FastFlags (all 3 sub-tabs)
        win.current_tab = ActiveTab::FastFlags;
        win.qol.perf_sub_tab = PerformanceSubTab::VisualTuning;
        assert!(render(&mut win).contains("Framerate Limiter"));
        win.qol.perf_sub_tab = PerformanceSubTab::OsGpuLatency;
        let os_txt = render(&mut win);
        assert!(os_txt.contains("CPU, Process & Memory Pacing"));
        assert!(os_txt.contains("GPU & Display Pipeline"));
        assert!(os_txt.contains("Live Zero-Downgrade Runtime Diagnostics"));
        win.qol.perf_sub_tab = PerformanceSubTab::FastFlagsEditor;
        let ed_txt = render(&mut win);
        assert!(ed_txt.contains("Live FastFlags Code Editor"));
        assert!(ed_txt.contains("Studio <-> Player Sync & Diff"));

        // 3. Console & Crashes (both sub-tabs)
        win.current_tab = ActiveTab::DeveloperConsole;
        win.qol.dev_console_show_crash_reports = false;
        assert!(render(&mut win).contains("Log Stream Target:"));
        win.qol.dev_console_show_crash_reports = true;
        let cr_txt = render(&mut win);
        assert!(cr_txt.contains("Crash Reporting Preferences"));
        assert!(cr_txt.contains("Automatic Crash Reports"));
        assert!(cr_txt.contains("Auto-Send Crash Reports"));

        // 4. Mods & Assets (all 3 sub-tabs)
        win.current_tab = ActiveTab::Mods;
        win.qol.mods_sub_tab = ModsSubTab::Cursors;
        assert!(render(&mut win).contains("In-Game Mouse Cursor Theme"));
        win.qol.mods_sub_tab = ModsSubTab::FontsSounds;
        assert!(render(&mut win).contains("Play Test Audio"));
        win.qol.mods_sub_tab = ModsSubTab::ModPacks;
        assert!(render(&mut win).contains("Toggleable Mod Packs & Conflict Checker"));

        // 5. Themes
        win.current_tab = ActiveTab::Themes;
        assert!(render(&mut win).contains("Active Theme:"));

        // 6. Social & Profiles (all 3 sub-tabs)
        win.current_tab = ActiveTab::Integrations;
        win.qol.social_sub_tab = SocialProfilesSubTab::DiscordRpc;
        assert!(render(&mut win).contains("Enable Discord Rich Presence"));
        win.qol.social_sub_tab = SocialProfilesSubTab::ServerHud;
        let hud_txt = render(&mut win);
        assert!(hud_txt.contains("Live Server HUD Preview"));
        assert!(hud_txt.contains("Server HUD & Alert Settings"));
        assert!(hud_txt.contains("Map Zoom:"));
        assert!(hud_txt.contains("Show Country & State/Province Flags"));
        win.qol.social_sub_tab = SocialProfilesSubTab::ProfilesBackups;
        assert!(render(&mut win).contains("Export Full Backup (.zip)..."));

        // 7. Setup & Maintenance (all 4 sub-tabs)
        win.current_tab = ActiveTab::Installation;
        win.qol.setup_sub_tab = SetupSubTab::UpdatesInstall;
        assert!(render(&mut win).contains("Auto-Update Roblox Player & Roblox Studio"));
        win.qol.setup_sub_tab = SetupSubTab::VersionsRollback;
        assert!(render(&mut win).contains("Roblox Player Version Selector"));
        win.qol.setup_sub_tab = SetupSubTab::ProtocolsShortcuts;
        assert!(render(&mut win).contains("Desktop & Taskbar Shortcuts"));
        win.qol.setup_sub_tab = SetupSubTab::CacheStorage;
        assert!(render(&mut win).contains("Storage Maintenance & Cache Cleaner"));

        // 8. Settings & About (both sub-tabs)
        win.current_tab = ActiveTab::AboutDonate;
        win.qol.settings_sub_tab = SettingsSubTab::AppSettingsTray;
        let set_txt = render(&mut win);
        assert!(set_txt.contains("Window Layout, UI Scale & Startup"));
        assert!(set_txt.contains("Enable Multi-Instance Roblox"));
        assert!(set_txt.contains("Start Tray Companion automatically with Windows"));
        win.qol.settings_sub_tab = SettingsSubTab::UpdatesAbout;
        let about_txt = render(&mut win);
        assert!(about_txt.contains("OxideStrap Self-Updater & GitHub Releases"));
        assert!(about_txt.contains("Automatically update OxideStrap"));
        assert!(about_txt.contains("Automatically update Roblox Player"));
        assert!(about_txt.contains("Auto-Send Crash Reports"));
        assert!(about_txt.contains("Automatically update Roblox Studio"));
        assert!(about_txt.contains("Launch automatically after it's done"));
        assert!(!about_txt.contains("Early Testing"));
        assert!(!about_txt.contains("EARLY TESTING"));
    }

    #[test]
    fn test_wave2_mainwindow_seed_first_install_modal_and_info_only_dashboard_card() {
        let _sb = UiAppTestSandbox::new("wave2_mainwindow_integration");
        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts(&ctx);
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut win =
            MainWindow::new_fast_with_config(crate::config::AppConfig::default(), warm_slot);

        assert_ne!(win.session_effect_seed, 0);
        assert!(!win.show_first_install_modal);
        assert!(win.first_install_desktop_shortcut);
        assert!(win.first_install_taskbar_shortcut);

        // Verify Dashboard Active Server HUD card renders pure info-only image with ZERO action buttons
        win.cached_roblox_running = true;
        win.cached_active_sessions = vec![crate::launcher::server_tracker::RobloxSession {
            pid: 91001,
            username: Some("Tester".to_string()),
            server_ip: Some("128.116.63.1".to_string()),
            server_location: Some("United States, Los Angeles, California (Roblox)".to_string()),
            ping_ms: Some(24),
            job_id: Some("job-xyz".to_string()),
            place_id: Some(1818),
            status: crate::config::ServerStatus::InGame,
            updated_at: 2000,
            ..Default::default()
        }];

        let collect = |out: &egui::FullOutput| -> String {
            fn walk(s: &egui::epaint::Shape, acc: &mut Vec<String>) {
                match s {
                    egui::epaint::Shape::Vec(v) => v.iter().for_each(|c| walk(c, acc)),
                    egui::epaint::Shape::Text(t) => acc.push(t.galley.text().to_string()),
                    _ => {}
                }
            }
            let mut acc = Vec::new();
            for c in &out.shapes {
                walk(&c.shape, &mut acc);
            }
            acc.join("\n")
        };

        let out_dash = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 900.0),
                )),
                ..Default::default()
            },
            |c| win.update_ui(c),
        );
        let dash_txt = collect(&out_dash);
        assert_eq!(win.dashboard_hud_cards.len(), 1);
        assert!(!dash_txt.contains("Rejoin Last Server"));
        assert!(!dash_txt.contains("Copy Direct Server Link"));
        assert!(!dash_txt.contains("Focus Window"));
        assert!(!dash_txt.contains("Close This Session"));
        assert!(!dash_txt.contains("EARLY TESTING"));

        // Verify First-Install Protocol Modal renders plain-English copy when triggered
        // (egui::Window with Align2::CENTER_CENTER runs a 1-frame sizing pass before painting)
        win.show_first_install_modal = true;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 900.0),
                )),
                ..Default::default()
            },
            |c| win.update_ui(c),
        );
        let out_modal = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 900.0),
                )),
                ..Default::default()
            },
            |c| win.update_ui(c),
        );
        let modal_txt = collect(&out_modal);
        assert!(modal_txt.contains("Connect OxideStrap to Roblox?"));
        assert!(modal_txt.contains("Roblox Integration"));
        assert!(modal_txt.contains("Connect to Roblox Player (Recommended)"));
        assert!(modal_txt.contains("Connect to Roblox Studio (Optional)"));
        assert!(modal_txt.contains("Shortcuts"));
        assert!(modal_txt.contains("Create Desktop Shortcut"));
        assert!(modal_txt.contains("Pin OxideStrap to Taskbar"));
        assert!(modal_txt.contains("Yes, Connect & Optimize"));
        assert!(modal_txt.contains("Skip for Now"));
    }

    #[test]
    fn test_adaptive_animation_interval_and_three_window_layouts() {
        use std::time::Duration;
        use crate::config::{AppConfig, UiTheme, WindowLayout};
        use crate::ui::app::ActiveTab;

        // 1. Adaptive animation pacing: 33ms active/Themes, 50ms calm idle w/o GIF, 42ms active-motion idle
        assert_eq!(
            MainWindow::adaptive_theme_animation_interval(
                ActiveTab::Dashboard,
                UiTheme::OxideMidnight,
                false,
                true,
                true,
                Duration::from_secs(10),
            ),
            Duration::from_millis(33)
        );
        assert_eq!(
            MainWindow::adaptive_theme_animation_interval(
                ActiveTab::Themes,
                UiTheme::OxideMidnight,
                false,
                false,
                false,
                Duration::from_secs(10),
            ),
            Duration::from_millis(33)
        );
        let calm_idle = MainWindow::adaptive_theme_animation_interval(
            ActiveTab::Dashboard,
            UiTheme::OxideMidnight,
            false,
            false,
            false,
            Duration::from_secs(10),
        );
        if crate::ui::themes::ThemePalette::prefers_calm_fps(UiTheme::OxideMidnight) {
            assert_eq!(calm_idle, Duration::from_millis(50));
        } else {
            assert_eq!(calm_idle, Duration::from_millis(42));
        }
        assert_eq!(
            MainWindow::adaptive_theme_animation_interval(
                ActiveTab::Dashboard,
                UiTheme::OxideMidnight,
                true,
                false,
                false,
                Duration::from_secs(10),
            ),
            Duration::from_millis(42)
        );
        // NordicAurora uses calm 20 FPS idle cadence (50ms) and 30 FPS active cadence (33ms)
        assert_eq!(
            MainWindow::adaptive_theme_animation_interval(
                ActiveTab::Dashboard,
                UiTheme::NordicAurora,
                false,
                false,
                false,
                Duration::from_secs(10),
            ),
            Duration::from_millis(50)
        );
        assert_eq!(
            MainWindow::adaptive_theme_animation_interval(
                ActiveTab::Dashboard,
                UiTheme::NordicAurora,
                false,
                true,
                true,
                Duration::from_millis(200),
            ),
            Duration::from_millis(33)
        );
        // Post-warmup working-set trim & Themes-exit working-set trim gating
        assert!(!MainWindow::should_run_startup_ws_trim(true, false, Duration::from_secs(10)));
        assert!(!MainWindow::should_run_startup_ws_trim(false, true, Duration::from_secs(10)));
        assert!(!MainWindow::should_run_startup_ws_trim(false, false, Duration::from_secs(3)));
        assert!(MainWindow::should_run_startup_ws_trim(false, false, Duration::from_secs(4)));
        assert!(!MainWindow::should_trim_ws_on_themes_exit(true, None));
        assert!(MainWindow::should_trim_ws_on_themes_exit(false, None));
        assert!(!MainWindow::should_trim_ws_on_themes_exit(false, Some(Duration::from_secs(14))));
        assert!(MainWindow::should_trim_ws_on_themes_exit(false, Some(Duration::from_secs(15))));

        // 2. All 3 WindowLayout variants + micro <460px fallback render cleanly without panic
        let _sb = UiAppTestSandbox::new("three_layouts");
        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts(&ctx);

        for &layout in WindowLayout::all() {
            let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
            let mut cfg = AppConfig::default();
            cfg.window_layout = layout;
            let mut win = MainWindow::new_fast_with_config(cfg, warm_slot);

            for &(w, h) in &[(780.0_f32, 580.0_f32), (320.0, 480.0)] {
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(w, h),
                        )),
                        time: Some(1.0),
                        ..Default::default()
                    },
                    |c| win.update_ui(c),
                );
                assert!(!out.shapes.is_empty());
            }
        }
    }

    #[test]
    fn test_launch_roblox_and_studio_dirty_gated_saves() {
        let _sb = UiAppTestSandbox::new("dirty_gated_launch");
        let cfg_path = crate::config::Paths::config_file();
        assert!(!cfg_path.exists());

        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut cfg = crate::config::AppConfig::default();
        cfg.autosave_enabled = true;
        let mut win = MainWindow::new_fast_with_config(cfg, warm_slot);

        // 1. Clean config + clean Player flags: launch_roblox must skip redundant config.json & flags disk writes
        win.editing_studio_flags = false;
        win.flags_editor_text = "{\"DFIntTaskSchedulerTargetFps\": 60}".to_string();
        win.flags_editor_last_clean_text = win.flags_editor_text.clone();
        win.last_saved_config = win.config.clone();

        win.launch_roblox();
        assert!(win.cached_roblox_running);
        assert!(
            !cfg_path.exists(),
            "Clean config should not write config.json on launch_roblox"
        );

        // 2. Dirty Player flags on Player tab: launch_roblox_studio must NOT save Player flags or clean config
        win.flags_editor_text = "{\"DFIntTaskSchedulerTargetFps\": 144}".to_string();
        assert_ne!(win.flags_editor_text, win.flags_editor_last_clean_text);
        win.launch_roblox_studio(None);
        assert!(win.cached_studio_running);
        assert!(
            !cfg_path.exists(),
            "Clean config should not write config.json on launch_roblox_studio"
        );
        assert_ne!(
            win.flags_editor_text, win.flags_editor_last_clean_text,
            "Studio launch must not flush dirty Player flags while on Player tab"
        );

        // 3. Dirty Player flags + dirty config on Player tab: launch_roblox flushes both and clears dirty markers
        win.config.skip_splash_when_up_to_date = true;
        assert_ne!(win.config, win.last_saved_config);
        win.launch_roblox();
        assert!(cfg_path.exists(), "Dirty config must be saved on launch_roblox");
        assert_eq!(win.config, win.last_saved_config);
        assert_eq!(win.flags_editor_text, win.flags_editor_last_clean_text);

        // 4. Dirty Studio flags on Studio tab: launch_roblox must NOT flush Studio flags, launch_roblox_studio MUST
        win.editing_studio_flags = true;
        win.flags_editor_last_clean_text = "{}".to_string();
        win.flags_editor_text = "{\"DFIntStudioTestFlag\": 1}".to_string();
        win.launch_roblox();
        assert_ne!(
            win.flags_editor_text, win.flags_editor_last_clean_text,
            "Player launch must not flush dirty Studio flags"
        );

        win.config.skip_splash_when_up_to_date = false;
        win.launch_roblox_studio(None);
        assert_eq!(win.config, win.last_saved_config);
        assert_eq!(win.flags_editor_text, win.flags_editor_last_clean_text);
    }

    #[test]
    fn test_non_ascii_dev_console_timestamp_and_autocomplete_default_never_panic() {
        // ASCII ISO-8601 timestamp slices cleanly to HH:MM:SS
        assert_eq!(
            MainWindow::format_dev_console_timestamp("2026-12-29T14:25:36.123Z"),
            "14:25:36"
        );
        // Non-ASCII timestamps with 'T' and >= 19 bytes must NOT panic on byte indexing
        let non_ascii_ts = "\u{65E5}\u{672C}\u{8A9E}T\u{30C6}\u{30B9}\u{30C8}1234567890";
        assert_eq!(MainWindow::format_dev_console_timestamp(non_ascii_ts), non_ascii_ts);

        // Autocomplete default hint must truncate by Unicode scalar count, never mid-char
        assert_eq!(MainWindow::format_autocomplete_default_hint("True"), "True");
        assert_eq!(
            MainWindow::format_autocomplete_default_hint("123456789"),
            "12345..."
        );
        let non_ascii_default = "\u{3042}\u{3044}\u{3046}\u{3048}\u{304A}\u{304B}\u{304D}\u{304F}\u{3051}";
        assert_eq!(
            MainWindow::format_autocomplete_default_hint(non_ascii_default),
            "\u{3042}\u{3044}\u{3046}\u{3048}\u{304A}..."
        );
        // Short multibyte string (<= 8 chars, > 8 bytes) stays untruncated without panicking
        let short_multibyte = "\u{65E5}\u{672C}\u{8A9E}\u{30C6}";
        assert_eq!(
            MainWindow::format_autocomplete_default_hint(short_multibyte),
            short_multibyte
        );
    }

    #[test]
    fn test_reset_to_presets_keeps_dirty_flag_when_autosave_disabled() {
        let _sb = UiAppTestSandbox::new("reset_to_presets_dirty");
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut cfg = crate::config::AppConfig::default();
        cfg.autosave_enabled = false;
        let mut win = MainWindow::new_fast_with_config(cfg, warm_slot);

        let custom_clean = "{\n  \"DFIntCustomManualTestFlag\": 777\n}".to_string();
        win.editing_studio_flags = false;
        win.flags_editor_text = custom_clean.clone();
        win.flags_editor_last_clean_text = custom_clean.clone();

        win.reset_to_presets();
        assert_ne!(
            win.flags_editor_text, custom_clean,
            "reset_to_presets must replace custom JSON with preset JSON"
        );
        assert_ne!(
            win.flags_editor_text, win.flags_editor_last_clean_text,
            "When autosave_enabled == false, reset_to_presets must preserve the dirty marker so manual Save works"
        );
    }

    #[test]
    fn test_reset_bool_on_drop_and_https_url_guard() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        let flag = Arc::new(AtomicBool::new(true));
        {
            let _guard = super::ResetBoolOnDrop(Arc::clone(&flag));
            assert!(flag.load(Ordering::SeqCst));
        }
        assert!(
            !flag.load(Ordering::SeqCst),
            "ResetBoolOnDrop must reset AtomicBool to false on drop"
        );

        // Verify unwind safety too
        let flag_panic = Arc::new(AtomicBool::new(true));
        let flag_clone = Arc::clone(&flag_panic);
        let res = std::panic::catch_unwind(move || {
            let _guard = super::ResetBoolOnDrop(flag_clone);
            panic!("simulated worker panic");
        });
        assert!(res.is_err());
        assert!(
            !flag_panic.load(Ordering::SeqCst),
            "ResetBoolOnDrop must reset AtomicBool even when worker panics"
        );

        // HTTPS guard blocks file://, http://, UNC, and control-char URLs
        assert!(MainWindow::is_safe_https_url("https://github.com/AndrewPoke1232/oxidestrap"));
        assert!(MainWindow::is_safe_https_url("HTTPS://example.com/donate"));
        assert!(!MainWindow::is_safe_https_url("http://example.com"));
        assert!(!MainWindow::is_safe_https_url("file:///C:/Windows/System32/cmd.exe"));
        assert!(!MainWindow::is_safe_https_url("\\\\evil-server\\share\\payload.exe"));
        assert!(!MainWindow::is_safe_https_url("https://"));
    }

    #[test]
    fn test_ui_scale_window_geometry_capture_restore_zero_drift() {
        let work_rects = [(0.0_f32, 0.0_f32, 1920.0_f32, 1080.0_f32)];
        let scales = [0.90_f32, 1.0, 1.10, 1.25, 1.50];
        let initial_geoms = [
            (240.0_f32, 120.0_f32, 920.0_f32, 640.0_f32),
            (100.0_f32, 80.0_f32, 640.0_f32, 440.0_f32),
        ];

        for &(x0, y0, w0, h0) in &initial_geoms {
            for &scale in &scales {
                let mut cfg = crate::config::AppConfig::default();
                cfg.ui_scale = scale;
                cfg.window_x = Some(x0);
                cfg.window_y = Some(y0);
                cfg.window_width = Some(w0);
                cfg.window_height = Some(h0);

                for cycle in 0..5 {
                    let (rx, ry, rw, rh) = MainWindow::resolve_restored_window_geometry_in_bounds(
                        &cfg,
                        1920.0,
                        1080.0,
                        &work_rects,
                    );
                    assert_eq!(
                        (rx, ry, rw, rh),
                        (x0, y0, w0, h0),
                        "Restore drift at cycle={} scale={} start=({}, {}, {}, {})",
                        cycle,
                        scale,
                        x0,
                        y0,
                        w0,
                        h0
                    );

                    // Simulate egui-winit dividing outer/inner viewport rects by ctx.zoom_factor()
                    let captured = MainWindow::capture_window_geometry_for_zoom(
                        rx / scale,
                        ry / scale,
                        rw / scale,
                        rh / scale,
                        scale,
                    )
                    .expect("valid scaled viewport geometry must capture cleanly");
                    assert_eq!(
                        captured,
                        (x0, y0, w0, h0),
                        "Capture drift at cycle={} scale={} start=({}, {}, {}, {})",
                        cycle,
                        scale,
                        x0,
                        y0,
                        w0,
                        h0
                    );

                    cfg.window_x = Some(captured.0);
                    cfg.window_y = Some(captured.1);
                    cfg.window_width = Some(captured.2);
                    cfg.window_height = Some(captured.3);
                }
            }
        }

        // Minimized off-screen coords remain rejected even when scaled
        assert_eq!(
            MainWindow::capture_window_geometry_for_zoom(-32000.0, -32000.0, 624.0, 464.0, 1.25),
            None
        );
        // Non-finite zoom falls back cleanly to 1.0
        assert_eq!(
            MainWindow::capture_window_geometry_for_zoom(100.0, 80.0, 780.0, 580.0, f32::NAN),
            Some((100.0, 80.0, 780.0, 580.0))
        );
    }

    #[test]
    fn test_all_layouts_tabs_and_bars_zero_collision_across_resize_matrix() {
        use std::time::Instant;
        use crate::config::{AppConfig, WindowLayout};
        use crate::ui::app::ActiveTab;

        fn walk_shapes(
            shape: &egui::epaint::Shape,
            clip: egui::Rect,
            texts: &mut Vec<(String, egui::Rect, egui::Rect)>,
            rects: &mut Vec<(egui::Rect, egui::Rect)>,
        ) {
            assert!(
                !clip.min.x.is_nan()
                    && !clip.min.y.is_nan()
                    && !clip.max.x.is_nan()
                    && !clip.max.y.is_nan(),
                "NaN clip_rect: {:?}",
                clip
            );
            match shape {
                egui::epaint::Shape::Vec(children) => {
                    for child in children {
                        walk_shapes(child, clip, texts, rects);
                    }
                }
                egui::epaint::Shape::Text(t) => {
                    let r = t.visual_bounding_rect();
                    if r.is_positive() {
                        assert!(
                            r.min.x.is_finite()
                                && r.min.y.is_finite()
                                && r.max.x.is_finite()
                                && r.max.y.is_finite(),
                            "Non-finite text bounds for '{}': {:?}",
                            t.galley.text(),
                            r
                        );
                    }
                    texts.push((t.galley.text().to_string(), r, clip));
                }
                egui::epaint::Shape::Rect(rs) => {
                    let r = rs.rect;
                    assert!(
                        r.min.x.is_finite()
                            && r.min.y.is_finite()
                            && r.max.x.is_finite()
                            && r.max.y.is_finite(),
                        "Non-finite rect shape: {:?}",
                        r
                    );
                    rects.push((r, clip));
                }
                egui::epaint::Shape::Mesh(m) => {
                    for v in &m.vertices {
                        assert!(
                            v.pos.x.is_finite() && v.pos.y.is_finite(),
                            "Non-finite mesh vertex: {:?}",
                            v.pos
                        );
                    }
                }
                egui::epaint::Shape::Path(p) => {
                    for pt in &p.points {
                        assert!(
                            pt.x.is_finite() && pt.y.is_finite(),
                            "Non-finite path point: {:?}",
                            pt
                        );
                    }
                }
                egui::epaint::Shape::LineSegment { points, .. } => {
                    for pt in points {
                        assert!(
                            pt.x.is_finite() && pt.y.is_finite(),
                            "Non-finite line segment point: {:?}",
                            pt
                        );
                    }
                }
                egui::epaint::Shape::Circle(c) => {
                    assert!(
                        c.center.x.is_finite() && c.center.y.is_finite() && c.radius.is_finite(),
                        "Non-finite circle: {:?} r={}",
                        c.center,
                        c.radius
                    );
                }
                _ => {}
            }
        }

        let _sb = UiAppTestSandbox::new("resize_collision_matrix");
        let matrix: [(f32, f32, f32); 6] = [
            (640.0, 440.0, 1.0),
            (720.0, 520.0, 1.0),
            (780.0, 580.0, 1.0),
            (1280.0, 800.0, 1.0),
            (1920.0, 1080.0, 1.0),
            (640.0, 440.0, 1.25),
        ];
        let all_tabs = [
            ActiveTab::Dashboard,
            ActiveTab::FastFlags,
            ActiveTab::DeveloperConsole,
            ActiveTab::Mods,
            ActiveTab::Themes,
            ActiveTab::Integrations,
            ActiveTab::Installation,
            ActiveTab::AboutDonate,
        ];
        let nav_labels = [
            "Dashboard",
            "Performance & FastFlags",
            "Console & Crashes",
            "Mods & Assets",
            "Themes",
            "Social & Profiles",
            "Setup & Maintenance",
            "Settings & About",
        ];

        for &(phys_w, phys_h, scale) in &matrix {
            let logical_w = phys_w / scale;
            let logical_h = phys_h / scale;

            for &layout in WindowLayout::all() {
                let ctx = egui::Context::default();
                crate::ui::style::StyleManager::setup_fonts(&ctx);
                crate::ui::style::StyleManager::apply_theme_variant(
                    &ctx,
                    crate::config::UiTheme::OxideMidnight,
                );

                let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
                let mut cfg = AppConfig::default();
                cfg.window_layout = layout;
                cfg.ui_scale = scale;
                let mut win = MainWindow::new_fast_with_config(cfg, warm_slot);
                win.status_msg = Some((
                    "ResizeStatusSentinel: Long live status notification verifying clean truncation with zero overlap against right footer text"
                        .to_string(),
                    false,
                    Instant::now(),
                ));

                // Frame 1 calls ctx.set_zoom_factor(scale); Frame 2 applies it at begin_pass
                for frame_t in [0.4_f64, 0.5_f64] {
                    let _ = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(logical_w, logical_h),
                            )),
                            time: Some(frame_t),
                            ..Default::default()
                        },
                        |c| win.update_ui(c),
                    );
                }
                assert!((ctx.zoom_factor() - scale).abs() < 1e-4);

                for (tab_idx, &tab) in all_tabs.iter().enumerate() {
                    win.current_tab = tab;
                    let out = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(logical_w, logical_h),
                            )),
                            time: Some(1.0 + tab_idx as f64 * 0.1),
                            ..Default::default()
                        },
                        |c| win.update_ui(c),
                    );
                    assert!(
                        !out.shapes.is_empty(),
                        "Empty paint output at {}x{} scale={} layout={:?} tab={:?}",
                        phys_w,
                        phys_h,
                        scale,
                        layout,
                        tab
                    );

                    let mut texts = Vec::new();
                    let mut rects = Vec::new();
                    for clipped in &out.shapes {
                        walk_shapes(&clipped.shape, clipped.clip_rect, &mut texts, &mut rects);
                    }

                    // 1. Bottom status bar: left text and right text must have ZERO horizontal overlap
                    let bottom_y_cutoff = logical_h - 36.0;
                    let mut left_status_rects = Vec::new();
                    let mut right_status_rects = Vec::new();
                    for (txt, r, clip) in &texts {
                        let painted = r.intersect(*clip);
                        if !painted.is_positive() || painted.min.y < bottom_y_cutoff {
                            continue;
                        }
                        if txt.starts_with("ResizeStatusSentinel:") {
                            left_status_rects.push((txt.as_str(), painted));
                        } else if txt.contains("Auto-Save:") {
                            right_status_rects.push((txt.as_str(), painted));
                        }
                    }
                    assert!(
                        !left_status_rects.is_empty(),
                        "Status bar left text missing at {}x{} scale={} layout={:?} tab={:?}",
                        phys_w,
                        phys_h,
                        scale,
                        layout,
                        tab
                    );
                    for &(lt, lr) in &left_status_rects {
                        for &(rt, rr) in &right_status_rects {
                            assert!(
                                !lr.intersects(rr) && lr.max.x <= rr.min.x + 0.5,
                                "Status bar overlap at {}x{} scale={} layout={:?} tab={:?}: left '{}' {:?} vs right '{}' {:?}",
                                phys_w,
                                phys_h,
                                scale,
                                layout,
                                tab,
                                lt,
                                lr,
                                rt,
                                rr
                            );
                        }
                    }

                    // 2. Sidebar nav tabs and bottom Play/Studio footer buttons must have ZERO vertical overlap
                    if layout == WindowLayout::LeftSidebar && logical_w >= 540.0 {
                        let mut nav_painted = Vec::new();
                        let mut footer_painted = Vec::new();
                        for (txt, r, clip) in &texts {
                            let painted = r.intersect(*clip);
                            if !painted.is_positive()
                                || painted.max.x > 205.0
                                || painted.min.y < 30.0
                                || painted.max.y > logical_h - 20.0
                            {
                                continue;
                            }
                            if txt == "Play Roblox" || txt == "Open Studio" {
                                footer_painted.push((txt.as_str(), painted));
                            } else if nav_labels.iter().any(|lbl| txt.starts_with(lbl)) {
                                nav_painted.push((txt.as_str(), painted));
                            }
                        }
                        assert!(
                            !nav_painted.is_empty(),
                            "Sidebar nav tabs missing at {}x{} scale={} tab={:?}",
                            phys_w,
                            phys_h,
                            scale,
                            tab
                        );
                        for &(nt, nr) in &nav_painted {
                            for &(ft, fr) in &footer_painted {
                                assert!(
                                    !nr.intersects(fr) && nr.max.y <= fr.min.y + 0.5,
                                    "Sidebar nav/footer vertical overlap at {}x{} scale={} tab={:?}: nav '{}' {:?} vs footer '{}' {:?}",
                                    phys_w,
                                    phys_h,
                                    scale,
                                    tab,
                                    nt,
                                    nr,
                                    ft,
                                    fr
                                );
                            }
                        }
                    } else if layout == WindowLayout::SlimIconDock {
                        let dock_btns: Vec<egui::Rect> = rects
                            .iter()
                            .filter_map(|(r, clip)| {
                                if r.min.x >= 0.0
                                    && r.max.x <= 56.0
                                    && r.min.y >= 30.0
                                    && r.max.y <= logical_h - 20.0
                                    && r.width() >= 28.0
                                    && r.width() <= 44.0
                                    && r.height() >= 26.0
                                    && r.height() <= 40.0
                                {
                                    let p = r.intersect(*clip);
                                    if p.is_positive() {
                                        return Some(p);
                                    }
                                }
                                None
                            })
                            .collect();
                        for i in 0..dock_btns.len() {
                            for j in (i + 1)..dock_btns.len() {
                                assert!(
                                    !dock_btns[i].intersects(dock_btns[j]),
                                    "SlimIconDock button overlap at {}x{} scale={} tab={:?}: {:?} vs {:?}",
                                    phys_w,
                                    phys_h,
                                    scale,
                                    tab,
                                    dock_btns[i],
                                    dock_btns[j]
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn test_all_tabs_and_subtabs_zero_right_clip_or_text_overlap_when_resized() {
        use super::{ActiveTab, AppConfig, PathBuf, RenderingApi};
        use crate::config::{ServerHistoryEntry, SmartFpsBackup, WindowLayout};
        use crate::ui::tabs::{
            ModsSubTab, PerformanceSubTab, SettingsSubTab, SetupSubTab, SocialProfilesSubTab,
        };

        fn collect_row_texts_and_rects(
            shape: &egui::Shape,
            clip: egui::Rect,
            out_texts: &mut Vec<(String, egui::Rect, egui::Rect)>,
            out_rects: &mut Vec<(egui::Rect, egui::Rect)>,
        ) {
            match shape {
                egui::Shape::Text(t) => {
                    let origin = t.pos.to_vec2();
                    for row in &t.galley.rows {
                        let raw_row = row.text();
                        let rtxt = raw_row.trim();
                        if rtxt.is_empty() {
                            continue;
                        }
                        let rr = row.rect.translate(origin);
                        if rr.is_positive() {
                            out_texts.push((rtxt.to_string(), rr, clip));
                        }
                    }
                }
                egui::Shape::Rect(rs) => {
                    if rs.rect.is_positive() {
                        out_rects.push((rs.rect, clip));
                    }
                }
                egui::Shape::Vec(children) => {
                    for c in children {
                        collect_row_texts_and_rects(c, clip, out_texts, out_rects);
                    }
                }
                _ => {}
            }
        }

        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut cfg = AppConfig::default();
        cfg.window_layout = WindowLayout::LeftSidebar;
        cfg.smart_fps_backup = Some(SmartFpsBackup::default());
        let mut win = MainWindow::new_fast_with_config(cfg, warm_slot);
        win.cached_hw_specs.gpu_name = "NVIDIA GeForce RTX 5060 Ti".to_string();
        win.cached_hw_specs.gpu_vram_mb = 8192;
        win.cached_hw_specs.vulkan_hw_verified = true;
        win.cached_hw_specs.vulkan_api_major = 1;
        win.cached_hw_specs.vulkan_api_minor = 4;
        win.cached_hw_specs.recommended_api = RenderingApi::Vulkan;
        win.cached_studio_running = true;
        win.installed_version = Some("version-dad5a61e875c45b3".to_string());
        win.installed_studio_version = Some("version-0f7d2691d8c34f57".to_string());
        win.cached_rustudio_exe = Some(PathBuf::from(r"C:\Users\Admin\AppData\Local\Programs\rustudio\rustudio.exe"));
        win.config.overlay_map_custom_zoom = Some(3.0);
        win.available_profiles = vec!["Competitive".to_string(), "Balanced".to_string()];
        win.state.server_history = vec![
            ServerHistoryEntry {
                place_id: Some(101225787418195),
                job_id: Some("580235a4-ec1d-4f66-b3ab-33a29f021f22".to_string()),
                game_name: Some("World Mandate [GAME]".to_string()),
                username: Some("@AndrewPoke1232lol".to_string()),
                server_ip: "128.116.33.33".to_string(),
                location: "San Mateo, California, United States".to_string(),
                ping_ms: Some(28),
                best_ping_ms: Some(24),
                visit_count: 4,
                timestamp: 1_798_750_000,
            },
            ServerHistoryEntry {
                place_id: Some(118452137375795),
                job_id: Some("94febb3a-3a62-41fb-93e2-ea16094f3e9a".to_string()),
                game_name: Some("Sleep Paralysis [HORROR]".to_string()),
                username: Some("@AndrewPoke1232lol".to_string()),
                server_ip: "35.156.247.212".to_string(),
                location: "Frankfurt, Hesse, Germany".to_string(),
                ping_ms: Some(92),
                best_ping_ms: Some(88),
                visit_count: 2,
                timestamp: 1_798_740_000,
            },
        ];

        // All 19 distinct tab / sub-tab views
        let views: Vec<(&str, fn(&mut MainWindow))> = vec![
            ("Dashboard", |w| {
                w.current_tab = ActiveTab::Dashboard;
                w.config.use_rustudio_for_studio = false;
            }),
            ("Dashboard::RuStudioActive", |w| {
                w.current_tab = ActiveTab::Dashboard;
                w.config.use_rustudio_for_studio = true;
            }),
            ("Perf::VisualTuning", |w| {
                w.current_tab = ActiveTab::FastFlags;
                w.qol.perf_sub_tab = PerformanceSubTab::VisualTuning;
            }),
            ("Perf::OsGpuLatency", |w| {
                w.current_tab = ActiveTab::FastFlags;
                w.qol.perf_sub_tab = PerformanceSubTab::OsGpuLatency;
            }),
            ("Perf::FastFlagsEditor", |w| {
                w.current_tab = ActiveTab::FastFlags;
                w.qol.perf_sub_tab = PerformanceSubTab::FastFlagsEditor;
            }),
            ("Console::LiveLogs", |w| {
                w.current_tab = ActiveTab::DeveloperConsole;
                w.qol.dev_console_show_crash_reports = false;
            }),
            ("Console::CrashReports", |w| {
                w.current_tab = ActiveTab::DeveloperConsole;
                w.qol.dev_console_show_crash_reports = true;
            }),
            ("Mods::Cursors", |w| {
                w.current_tab = ActiveTab::Mods;
                w.qol.mods_sub_tab = ModsSubTab::Cursors;
            }),
            ("Mods::FontsSounds", |w| {
                w.current_tab = ActiveTab::Mods;
                w.qol.mods_sub_tab = ModsSubTab::FontsSounds;
            }),
            ("Mods::ModPacks", |w| {
                w.current_tab = ActiveTab::Mods;
                w.qol.mods_sub_tab = ModsSubTab::ModPacks;
            }),
            ("Themes", |w| {
                w.current_tab = ActiveTab::Themes;
            }),
            ("Social::DiscordRpc", |w| {
                w.current_tab = ActiveTab::Integrations;
                w.qol.social_sub_tab = SocialProfilesSubTab::DiscordRpc;
            }),
            ("Social::ServerHud", |w| {
                w.current_tab = ActiveTab::Integrations;
                w.qol.social_sub_tab = SocialProfilesSubTab::ServerHud;
            }),
            ("Social::ProfilesBackups", |w| {
                w.current_tab = ActiveTab::Integrations;
                w.qol.social_sub_tab = SocialProfilesSubTab::ProfilesBackups;
            }),
            ("Setup::UpdatesInstall", |w| {
                w.current_tab = ActiveTab::Installation;
                w.qol.setup_sub_tab = SetupSubTab::UpdatesInstall;
            }),
            ("Setup::VersionsRollback", |w| {
                w.current_tab = ActiveTab::Installation;
                w.qol.setup_sub_tab = SetupSubTab::VersionsRollback;
            }),
            ("Setup::ProtocolsShortcuts", |w| {
                w.current_tab = ActiveTab::Installation;
                w.qol.setup_sub_tab = SetupSubTab::ProtocolsShortcuts;
            }),
            ("Setup::CacheStorage", |w| {
                w.current_tab = ActiveTab::Installation;
                w.qol.setup_sub_tab = SetupSubTab::CacheStorage;
            }),
            ("Settings::AppSettingsTray", |w| {
                w.current_tab = ActiveTab::AboutDonate;
                w.qol.settings_sub_tab = SettingsSubTab::AppSettingsTray;
            }),
            ("Settings::UpdatesAbout", |w| {
                w.current_tab = ActiveTab::AboutDonate;
                w.qol.settings_sub_tab = SettingsSubTab::UpdatesAbout;
            }),
        ];

        let mut failures: Vec<String> = Vec::new();
        // Test narrow resized widths (680 like user screenshot, 640 min width, 512 = 640@125%)
        // using tall viewport (2400) so EVERY card below the fold on all 19 views is audited too,
        // plus short 640x440 for minimum-height behavior.
        for &(vw, vh) in &[
            (680.0_f32, 2400.0_f32),
            (640.0, 2400.0),
            (512.0, 2400.0),
            (640.0, 440.0),
        ] {
            let ctx = egui::Context::default();
            crate::ui::style::StyleManager::setup_fonts(&ctx);
            let sidebar_cutoff = if vw >= 540.0 { 198.0 } else { 0.0 };

            for &(view_name, switch_fn) in &views {
                switch_fn(&mut win);
                // Render 2 frames so layout settles after shrinking/switching
                let mut out = egui::FullOutput::default();
                for pass in 0..2 {
                    out = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(vw, vh),
                            )),
                            time: Some(1.0 + pass as f64 * 0.1),
                            ..Default::default()
                        },
                        |c| win.update_ui(c),
                    );
                }

                let mut texts = Vec::new();
                let mut rects = Vec::new();
                for cs in &out.shapes {
                    collect_row_texts_and_rects(&cs.shape, cs.clip_rect, &mut texts, &mut rects);
                }

                let mut central_texts: Vec<(&str, egui::Rect)> = Vec::new();
                for (txt, r, clip) in &texts {
                    // Only inspect CentralPanel body (below titlebar, above bottom status bar, right of sidebar)
                    if r.min.x < sidebar_cutoff || r.min.y < 42.0 || r.max.y > vh - 26.0 {
                        continue;
                    }
                    let vis = r.intersect(*clip);
                    if !vis.is_positive() {
                        continue;
                    }
                    // 1. Right-edge clipping check: text extending past the window right edge (excluding TextEdit inner clips)
                    if r.max.x > vw - 1.0 && clip.max.x >= vw - 22.0 && (r.max.x - (vw - 2.0)) > 2.0
                    {
                        failures.push(format!(
                            "[TEXT_RIGHT_OVERFLOW] {} @ {}x{}: text={:?} max_x={:.1} vw={:.0}",
                            view_name, vw, vh, txt, r.max.x, vw
                        ));
                    }
                    central_texts.push((txt.as_str(), vis));
                }

                // 2. Card / widget rect right-edge overflow check inside CentralPanel
                for (r, clip) in &rects {
                    if r.min.x < sidebar_cutoff + 2.0
                        || r.min.y < 42.0
                        || r.max.y > vh - 26.0
                        || r.width() < 12.0
                        || r.height() < 10.0
                    {
                        continue;
                    }
                    // Skip full-window background rects and horizontal-scroll code/diff containers
                    if r.min.x <= sidebar_cutoff + 4.0 && r.max.x >= vw - 2.0 {
                        continue;
                    }
                    if r.max.x > vw + 1.5 && clip.max.x >= vw - 22.0 {
                        failures.push(format!(
                            "[RECT_RIGHT_OVERFLOW] {} @ {}x{}: rect=[{:.1},{:.1}..{:.1},{:.1}] vw={:.0}",
                            view_name, vw, vh, r.min.x, r.min.y, r.max.x, r.max.y, vw
                        ));
                    }
                }

                // 3. Pairwise per-row text overlap check inside CentralPanel
                for i in 0..central_texts.len() {
                    let (t1, r1) = central_texts[i];
                    for &(t2, r2) in &central_texts[(i + 1)..] {
                        let inter = r1.intersect(r2);
                        if inter.width() > 4.0 && inter.height() > 4.0 {
                            failures.push(format!(
                                "[TEXT_OVERLAP] {} @ {}x{}: {:?} {:?} vs {:?} {:?} (inter {:.1}x{:.1})",
                                view_name, vw, vh, t1, r1, t2, r2, inter.width(), inter.height()
                            ));
                        }
                    }
                }
            }
        }

        assert!(
            failures.is_empty(),
            "Found {} narrow-resize clip/overlap defect(s):\n{}",
            failures.len(),
            failures.iter().take(40).cloned().collect::<Vec<_>>().join("\n")
        );
    }

    #[test]
    fn test_post_update_notes_startup_trigger_matrix_and_narrow_modal_zero_clip() {
        use super::{AppConfig, AppState, OxideStrapUpdater};
        use crate::config::PostUpdateReleaseNotes;

        let repo = "AndrewPoke1232/oxidestrap";

        // 1. Test harness always suppresses automatic popup
        let mut st = AppState::default();
        st.is_installed = true;
        assert_eq!(
            MainWindow::resolve_post_update_notes_on_startup(&st, true, "v0.9.0", repo, true),
            (None, false)
        );

        // 2. Brand-new install: no popup, quietly stamps last_seen_oxidestrap_version
        let fresh_st = AppState::default();
        assert_eq!(
            MainWindow::resolve_post_update_notes_on_startup(
                &fresh_st,
                false,
                "v0.9.0",
                repo,
                false
            ),
            (None, true)
        );

        // 3. Existing v0.8.0 user (pre-tracking state) upgrading to v0.9.0 pops up builtin plain-English notes
        let mut legacy_st = AppState::default();
        legacy_st.first_install_prompt_completed = true;
        let (legacy_notes, stamp) = MainWindow::resolve_post_update_notes_on_startup(
            &legacy_st,
            true,
            "v0.9.0",
            repo,
            false,
        );
        assert!(!stamp);
        let legacy_notes = legacy_notes.expect("Pre-tracking upgrade must show What's New");
        assert_eq!(legacy_notes.to_version, "v0.9.0");
        assert!(!legacy_notes.items.is_empty());

        // 4. In-app / Splash self-update payload pops up exact distilled live GitHub notes
        let mut pending_st = AppState::default();
        pending_st.last_seen_oxidestrap_version = Some("v0.9.0".to_string());
        pending_st.pending_post_update_notes = Some(OxideStrapUpdater::build_post_update_release_notes(
            Some("v0.9.0"),
            "v0.10.0",
            "https://github.com/AndrewPoke1232/oxidestrap/releases/tag/v0.10.0",
            Some("## Quick Summary\n- [NEW] Instant Themes: Switch themes even faster.\n- [FIXED] Audio glitch: Fixed a brief sound pop on launch."),
        ));
        let (pending_notes, _) = MainWindow::resolve_post_update_notes_on_startup(
            &pending_st,
            true,
            "v0.10.0",
            repo,
            false,
        );
        let pending_notes = pending_notes.expect("Pending post-update notes must open");
        assert_eq!(pending_notes.from_version.as_deref(), Some("v0.9.0"));
        assert_eq!(pending_notes.items.len(), 2);
        assert_eq!(pending_notes.items[0].title, "Instant Themes");

        // 5. Manual / Installer upgrade (last_seen < current) pops up with from_version
        let mut manual_st = AppState::default();
        manual_st.last_seen_oxidestrap_version = Some("v0.8.0".to_string());
        let (manual_notes, _) = MainWindow::resolve_post_update_notes_on_startup(
            &manual_st,
            true,
            "v0.9.0",
            repo,
            false,
        );
        let manual_notes = manual_notes.expect("Manual upgrade must show What's New");
        assert_eq!(manual_notes.from_version.as_deref(), Some("v0.8.0"));
        assert_eq!(manual_notes.to_version, "v0.9.0");

        // 6. Already seen or manual downgrade never triggers
        let mut seen_st = AppState::default();
        seen_st.last_seen_oxidestrap_version = Some("v0.9.0".to_string());
        assert_eq!(
            MainWindow::resolve_post_update_notes_on_startup(&seen_st, true, "v0.9.0", repo, false),
            (None, false)
        );
        assert_eq!(
            MainWindow::resolve_post_update_notes_on_startup(&seen_st, true, "v0.8.0", repo, false),
            (None, false)
        );

        // 7. Render the modal headlessly across narrow widths (collapsed + expanded) with zero clipping/overlap
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut win = MainWindow::new_fast_with_config(AppConfig::default(), warm_slot);
        let sample_notes: PostUpdateReleaseNotes = OxideStrapUpdater::build_post_update_release_notes(
            Some("v0.8.0"),
            "v0.9.0",
            "https://github.com/AndrewPoke1232/oxidestrap/releases/tag/v0.9.0",
            Some("## Quick Summary\n- [NEW] Resizable Window: Drag any edge or corner cleanly.\n- [NEW] Optional RuStudio Mode: Faster editor when enabled.\n- [FIXED] Smarter Crash Reports: Stops false alerts automatically."),
        );
        win.post_update_notes_modal = Some(sample_notes);

        for &(vw, vh) in &[(680.0_f32, 580.0_f32), (640.0, 440.0), (512.0, 440.0)] {
            for show_full in [false, true] {
                win.post_update_notes_show_full = show_full;
                let ctx = egui::Context::default();
                crate::ui::style::StyleManager::setup_fonts(&ctx);
                let mut out = egui::FullOutput::default();
                for pass in 0..2 {
                    out = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(vw, vh),
                            )),
                            time: Some(1.0 + pass as f64 * 0.1),
                            ..Default::default()
                        },
                        |c| win.update_ui(c),
                    );
                }

                let mut got_it_found = false;
                let mut resize_item_found = false;
                let mut modal_rows: Vec<(String, egui::Rect)> = Vec::new();
                fn scan(
                    shape: &egui::Shape,
                    clip: egui::Rect,
                    got_it: &mut bool,
                    resize_item: &mut bool,
                    rows: &mut Vec<(String, egui::Rect)>,
                ) {
                    match shape {
                        egui::Shape::Text(t) => {
                            let origin = t.pos.to_vec2();
                            for row in &t.galley.rows {
                                let raw_txt = row.text();
                                let txt = raw_txt.trim();
                                if txt.is_empty() {
                                    continue;
                                }
                                if txt == "Got it!" {
                                    *got_it = true;
                                }
                                if txt.contains("Resizable Window") {
                                    *resize_item = true;
                                }
                                let r = row.rect.translate(origin).intersect(clip);
                                if r.is_positive() {
                                    rows.push((txt.to_string(), r));
                                }
                            }
                        }
                        egui::Shape::Vec(v) => {
                            for c in v {
                                scan(c, clip, got_it, resize_item, rows);
                            }
                        }
                        _ => {}
                    }
                }
                for cs in &out.shapes {
                    scan(
                        &cs.shape,
                        cs.clip_rect,
                        &mut got_it_found,
                        &mut resize_item_found,
                        &mut modal_rows,
                    );
                }
                assert!(resize_item_found, "Modal item missing at {}x{} full={}", vw, vh, show_full);
                if vh >= 500.0 && !show_full {
                    assert!(got_it_found, "'Got it!' button must be visible without scrolling at {}x{}", vw, vh);
                }
                for (txt, r) in &modal_rows {
                    assert!(
                        r.max.x <= vw + 1.0,
                        "Modal text {:?} overflowed width {} at {}x{} (max_x={:.1})",
                        txt, vw, vw, vh, r.max.x
                    );
                }
            }
        }

        // 8. Dismissing persists cache + last_seen and clears pending; reopen restores cached notes
        win.dismiss_post_update_notes_modal();
        assert!(win.post_update_notes_modal.is_none());
        assert!(win.state.pending_post_update_notes.is_none());
        assert_eq!(
            win.state.last_seen_oxidestrap_version.as_deref(),
            Some(OxideStrapUpdater::CURRENT_VERSION)
        );
        assert!(win.state.last_release_notes_cache.is_some());
        win.open_current_release_notes_modal();
        assert!(win.post_update_notes_modal.is_some());
    }
}
