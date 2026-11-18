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
    let filter: Vec<u16> = "Roblox Place Files (*.rbxl;*.rbxlx)\0*.rbxl;*.rbxlx\0Roblox Binary Place (*.rbxl)\0*.rbxl\0Roblox XML Place (*.rbxlx)\0*.rbxlx\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "Select Roblox Place File (.rbxl / .rbxlx)\0".encode_utf16().collect();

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

#[derive(Debug, PartialEq, Eq)]
enum ActiveTab {
    Dashboard,
    FastFlags,
    DeveloperConsole,
    Mods,
    Integrations,
    Installation,
    AboutDonate,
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
    installed_version: Option<String>,
    installed_studio_version: Option<String>,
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

pub struct MainWindow {
    pub(in crate::ui) config: AppConfig,
    pub(in crate::ui) last_saved_config: AppConfig,
    state: AppState,
    state_disk_cache: Option<(SystemTime, u64, AppState)>,
    current_tab: ActiveTab,
    installed_version: Option<String>,
    installed_studio_version: Option<String>,
    is_registered: bool,
    is_studio_registered: bool,
    pub(in crate::ui) status_msg: Option<(String, bool, Instant)>, // (message, is_error, timestamp)
    is_maximized: bool,
    // FastFlags live code editor state
    editing_studio_flags: bool,
    player_flags_stash: Option<(String, String, Option<PathBuf>)>,
    studio_flags_stash: Option<(String, String, Option<PathBuf>)>,
    flags_editor_text: String,
    flags_editor_last_clean_text: String,
    flags_disk_path: Option<PathBuf>,
    flags_syntax_error: Option<String>,
    flags_editor_search: String,
    flags_selected_category: Option<crate::fastflags::catalog::FlagCategory>,
    flags_selected_scope: Option<crate::fastflags::catalog::FlagScope>,
    flags_filter_state: crate::fastflags::catalog::FastFlagFilterState,
    flags_alt_sel_start: Option<usize>,
    flags_alt_sel_end: Option<usize>,
    show_catalog_library: bool,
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
    last_watcher_check: Instant,
    last_state_refresh: Instant,
    last_ui_ping_poll: Instant,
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
    pending_shortcut_prompt: Option<PendingShortcutPrompt>,
    // Detected PC components for 1-Click Smart Maximize FPS
    cached_hw_specs: HardwareFpsSpecs,
    launcher_update_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    launcher_update_result: std::sync::Arc<std::sync::Mutex<Option<Result<OxideStrapReleaseInfo, String>>>>,
    launcher_update_status: Option<Result<OxideStrapReleaseInfo, String>>,
    launcher_update_status_time: Option<Instant>,
    self_update_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    self_update_result: std::sync::Arc<std::sync::Mutex<Option<Result<std::path::PathBuf, String>>>>,
    launcher_check_manual: bool,
    update_prompt: Option<OxideStrapReleaseInfo>,
    update_prompt_seen_tag: Option<String>,
    last_auto_launcher_check: Instant,
    pub(in crate::ui) cached_roblox_running: bool,
    cached_studio_running: bool,
    cached_discord_pipe_available: bool,
    cached_active_sessions: Vec<crate::launcher::server_tracker::RobloxSession>,
    custom_version_hash_input: String,
    // Compatibility advisory dialog
    show_os_warning_modal: bool,
    icon_tex: Option<egui::TextureHandle>,
    cached_monitors: Vec<crate::launcher::display::MonitorInfo>,
    last_monitor_scan: Instant,
    os_info: crate::launcher::os_compat::OsInfo,
    active_preview_theme: Option<crate::config::FontTheme>,
    active_preview_custom_path: Option<String>,
    flags_editor_id: Option<egui::Id>,
    online_flags: std::sync::Arc<std::sync::RwLock<Vec<crate::fastflags::catalog::OnlineFlagItem>>>,
    is_syncing_online_flags: std::sync::Arc<std::sync::atomic::AtomicBool>,
    // Developer console state
    log_mirror: crate::launcher::log_watcher::LogMirror,
    dev_console_search: String,
    dev_console_level_filter: Option<crate::launcher::log_watcher::LogLevel>,
    dev_console_channel_filter: Option<String>,
    dev_console_auto_scroll: bool,
    dev_console_cached_gen: u64,
    dev_console_cached_search: String,
    dev_console_cached_level: Option<crate::launcher::log_watcher::LogLevel>,
    dev_console_cached_channel: Option<String>,
    dev_console_cached_entries: Vec<crate::launcher::log_watcher::LogEntry>,
    // Recent Game Servers selection, live ping probe & closed-server auto-removal state
    selected_server_history: std::collections::HashSet<String>,
    last_history_ping_poll: Instant,
    history_probe_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    history_probe_results: std::sync::Arc<std::sync::Mutex<Option<Vec<(String, Option<u32>, Option<String>, bool)>>>>,
    removed_closed_servers_log: Vec<(String, Instant)>,
    dismissed_closed_server_notices: std::collections::HashSet<String>,
    // FastFlags smooth scroll, visual line highlight & section navigation state
    flags_highlighted_keys: Vec<String>,
    flags_highlight_start: Option<Instant>,
    flags_pending_scroll_to_editor: bool,
    flags_pending_section_scroll: Option<u8>,
    flags_collapse_visual_presets: bool,
    flags_cached_hash: u64,
    flags_cached_len: usize,
    flags_cached_section_counts: Vec<(crate::fastflags::manager::FlagSection, usize, String)>,
    flags_cached_line_meta: Vec<(usize, usize, Option<String>, bool)>,
    flags_cached_section_banners: Vec<(usize, crate::fastflags::manager::FlagSection, bool)>,
    // Fast-close & non-blocking startup/shortcut background channels
    is_closing: bool,
    pending_startup_update_checks: bool,
    startup_warm_slot: Option<std::sync::Arc<std::sync::Mutex<Option<StartupWarmData>>>>,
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
        Instant,
    ),
    pub(in crate::ui) cursor_preview_cache: Option<(
        String,
        Result<(u32, u32, String, [f32; 2], egui::TextureHandle), String>,
    )>,
}

impl MainWindow {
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
        if flags_disk_path.as_ref().map_or(false, |p| p.exists()) {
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
        online_flags: &std::sync::Arc<std::sync::RwLock<Vec<crate::fastflags::catalog::OnlineFlagItem>>>,
        is_syncing: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return;
        }
        let flags_clone = std::sync::Arc::clone(online_flags);
        let syncing_clone = std::sync::Arc::clone(is_syncing);
        std::thread::spawn(move || {
            syncing_clone.store(true, std::sync::atomic::Ordering::SeqCst);
            let mut need_fetch = true;
            if let Some(cached) = crate::fastflags::catalog::OnlineFlagCatalog::load_cached() {
                if cached.len() > 100 {
                    need_fetch = false;
                }
                if let Ok(mut lock) = flags_clone.write() {
                    *lock = cached;
                }
            }
            if need_fetch {
                if let Ok(fetched) = crate::fastflags::catalog::OnlineFlagCatalog::fetch_and_cache() {
                    if let Ok(mut lock) = flags_clone.write() {
                        *lock = fetched;
                    }
                }
            }
            syncing_clone.store(false, std::sync::atomic::Ordering::SeqCst);
        });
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
        if !crate::launcher::gpu_driver::is_test_harness_active() && is_registered && !is_studio_registered {
            let target_exe = Installer::get_target_exe_path();
            if crate::installer::registry::RegistryManager::register_studio_protocols(&target_exe).is_ok() {
                is_studio_registered = Installer::is_studio_registered();
            }
        }
        let installed_version = RobloxUpdater::get_installed_version_fast().map(|(v, _)| v);
        let installed_studio_version = RobloxUpdater::find_local_studio().map(|s| s.version_name);
        let cached_desktop_shortcut_exists = Installer::has_desktop_shortcut();
        let cached_taskbar_shortcut_exists = Installer::has_taskbar_shortcut();
        let cached_hw_specs = SmartFpsOptimizer::detect_hardware_specs();
        let (mut flags_editor_text, flags_disk_path) = FastFlagManager::get_live_flags_json(&config, None);
        Self::apply_startup_config_reconcile(&mut config, &mut flags_editor_text, &flags_disk_path);
        let flags_disk_last_modified = flags_disk_path.as_ref().and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
        let last_saved_config = config.clone();
        let flags_editor_last_clean_text = flags_editor_text.clone();
        // Start instantly with lightweight curated list; load 25,000+ cache & CDN flags asynchronously off the UI thread
        let online_flags = std::sync::Arc::new(std::sync::RwLock::new(
            crate::fastflags::catalog::OnlineFlagCatalog::fallback_curated(),
        ));
        let is_syncing_online_flags = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        Self::spawn_online_flag_catalog_sync(&online_flags, &is_syncing_online_flags);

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
        if !crate::launcher::gpu_driver::is_test_harness_active() {
            let _ = crate::launcher::process::configure_crash_handler_for_installed(win.config.disable_crash_handler);
            let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_fps(win.config.target_fps);
            if !win.cached_roblox_running {
                let active_profile = win
                    .config
                    .active_network_boost
                    .as_deref()
                    .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key);
                let _ = FastFlagManager::apply_engine_xml_boost_profile(win.config.target_fps, active_profile);
                FastFlagManager::sync_to_installed_studio(&win.config);
            }
            let _ = AssetModManager::apply_font_theme_to_installed(&win.config);
            let _ = AssetModManager::apply_sound_theme_to_installed(&win.config);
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
        let warm_ready = warm_slot.try_lock().ok().and_then(|mut g| g.take());

        let (
            state,
            cached_roblox_running,
            cached_studio_running,
            is_registered,
            is_studio_registered,
            installed_version,
            installed_studio_version,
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
                w.installed_version,
                w.installed_studio_version,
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
            let installed_version = state.cached_version_guid.clone();
            let installed_studio_version = state.cached_studio_version.clone();
            let flags_pair = FastFlagManager::get_live_flags_json(&config, None);
            let studio_pair = FastFlagManager::get_live_studio_flags_json(&config, None);
            (
                state,
                false,
                false,
                true,
                true,
                installed_version,
                installed_studio_version,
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
        let flags_disk_last_modified = flags_disk_path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
        let last_saved_config = config.clone();
        let flags_editor_last_clean_text = flags_editor_text.clone();
        let (studio_init_text, studio_init_path) = studio_pair;

        let online_flags = std::sync::Arc::new(std::sync::RwLock::new(
            crate::fastflags::catalog::OnlineFlagCatalog::fallback_curated(),
        ));
        let is_syncing_online_flags = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        Self::spawn_online_flag_catalog_sync(&online_flags, &is_syncing_online_flags);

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
        win.startup_warm_slot = still_warming;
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
        online_flags: std::sync::Arc<std::sync::RwLock<Vec<crate::fastflags::catalog::OnlineFlagItem>>>,
        is_syncing_online_flags: std::sync::Arc<std::sync::atomic::AtomicBool>,
        active_preview_theme: Option<crate::config::FontTheme>,
        active_preview_custom_path: Option<String>,
        pending_startup_update_checks: bool,
    ) -> Self {
        let custom_version_hash_input = config.pinned_player_version.clone().unwrap_or_default();
        Self {
            config,
            last_saved_config,
            state,
            state_disk_cache: None,
            current_tab: ActiveTab::Dashboard,
            installed_version,
            installed_studio_version,
            is_registered,
            is_studio_registered,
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
            flags_editor_search: String::new(),
            flags_selected_category: None,
            flags_selected_scope: None,
            flags_filter_state: crate::fastflags::catalog::FastFlagFilterState::default(),
            flags_alt_sel_start: None,
            flags_alt_sel_end: None,
            show_catalog_library: false,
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
            last_watcher_check: Instant::now() - Duration::from_secs(5),
            last_state_refresh: Instant::now(),
            last_ui_ping_poll: Instant::now() - Duration::from_secs(5),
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
            cached_discord_pipe_available,
            cached_active_sessions,
            custom_version_hash_input,
            show_os_warning_modal: false,
            icon_tex: None,
            cached_monitors,
            last_monitor_scan: Instant::now(),
            os_info,
            active_preview_theme,
            active_preview_custom_path,
            flags_editor_id: None,
            online_flags,
            is_syncing_online_flags,
            log_mirror: {
                let mut mirror = crate::launcher::log_watcher::LogMirror::new();
                if !crate::launcher::gpu_driver::is_test_harness_active() {
                    mirror.start();
                }
                mirror
            },
            dev_console_search: String::new(),
            dev_console_level_filter: None,
            dev_console_channel_filter: None,
            dev_console_auto_scroll: true,
            dev_console_cached_gen: u64::MAX,
            dev_console_cached_search: String::new(),
            dev_console_cached_level: None,
            dev_console_cached_channel: None,
            dev_console_cached_entries: Vec::new(),
            selected_server_history: std::collections::HashSet::new(),
            last_history_ping_poll: Instant::now() - Duration::from_secs(60),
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
            is_closing: false,
            pending_startup_update_checks,
            startup_warm_slot: None,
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
            mod_packs_cache: (
                Vec::new(),
                Vec::new(),
                Instant::now() - Duration::from_secs(60),
            ),
            cursor_preview_cache: None,
        }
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
                crate::ui::style::StyleManager::prewarm_system_fonts();
                let cached_roblox_running = crate::launcher::process::is_roblox_running();
                let cached_studio_running = crate::launcher::process::is_roblox_studio_running();
                let state = Self::clean_transient_state_if_idle(cached_roblox_running);
                let is_registered = Installer::is_installed();
                let mut is_studio_registered = Installer::is_studio_registered();
                if is_registered && !is_studio_registered {
                    let target_exe = Installer::get_target_exe_path();
                    if crate::installer::registry::RegistryManager::register_studio_protocols(&target_exe).is_ok() {
                        is_studio_registered = Installer::is_studio_registered();
                    }
                }
                let installed_version = RobloxUpdater::get_installed_version_fast().map(|(v, _)| v);
                let installed_studio_version = RobloxUpdater::find_local_studio().map(|s| s.version_name);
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
                        installed_version,
                        installed_studio_version,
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

                // Heavy system/driver/mod maintenance runs off the UI startup critical path
                crate::launcher::process::clean_orphan_roblox_zombies();
                let _ = crate::launcher::process::configure_crash_handler_for_installed(cfg_bg.disable_crash_handler);
                let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_fps(cfg_bg.target_fps);
                if !cached_roblox_running {
                    let active_profile = cfg_bg
                        .active_network_boost
                        .as_deref()
                        .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key);
                    let _ = FastFlagManager::apply_engine_xml_boost_profile(cfg_bg.target_fps, active_profile);
                    FastFlagManager::sync_to_installed_studio(&cfg_bg);
                }
                let _ = AssetModManager::apply_font_theme_to_installed(&cfg_bg);
                let _ = AssetModManager::apply_sound_theme_to_installed(&cfg_bg);
            });
        }

        let win_w = 780.0;
        let win_h = 580.0;
        let (screen_w, screen_h) = unsafe {
            let w = windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSCREEN,
            );
            let h = windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows_sys::Win32::UI::WindowsAndMessaging::SM_CYSCREEN,
            );
            (w as f32, h as f32)
        };

        let pos_x = ((screen_w - win_w) / 2.0).max(0.0);
        let pos_y = ((screen_h - win_h) / 2.0).max(0.0);

        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([win_w, win_h])
                .with_min_inner_size([640.0, 440.0])
                .with_position([pos_x, pos_y])
                .with_decorations(false)
                .with_transparent(true)
                .with_icon(crate::assets::icon_data::get_icon_data())
                .with_title(format!("OxideStrap - Early Testing & Early Access (v{})", env!("CARGO_PKG_VERSION")))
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
                crate::ui::style::StyleManager::setup_fonts_for_config(&cc.egui_ctx, &config_for_creator);
                crate::ui::style::StyleManager::apply_theme(&cc.egui_ctx);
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

    fn refresh_flags_disk_timestamp(&mut self) {
        let target_path = if self.editing_studio_flags {
            self.flags_disk_path
                .clone()
                .or_else(|| FastFlagManager::resolve_studio_client_app_settings_path(None))
        } else {
            self.flags_disk_path
                .clone()
                .or_else(|| FastFlagManager::resolve_client_app_settings_path(None))
        };

        if let Some(path) = target_path {
            if let Ok(meta) = std::fs::metadata(&path) {
                if let Ok(modified) = meta.modified() {
                    self.flags_disk_last_modified = Some(modified);
                }
            }
        }
        self.flags_disk_last_poll = Instant::now();
    }

    fn switch_fastflags_profile_target(&mut self, to_studio: bool) {
        if self.editing_studio_flags == to_studio {
            return;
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

    fn save_active_editor_flags(&mut self) -> Result<(usize, PathBuf), String> {
        if self.editing_studio_flags {
            let res = FastFlagManager::save_studio_from_json(&self.flags_editor_text, &mut self.config, None)?;
            self.studio_flags_stash = Some((
                self.flags_editor_text.clone(),
                self.flags_editor_text.clone(),
                Some(res.1.clone()),
            ));
            Ok(res)
        } else {
            let res = FastFlagManager::save_from_json(&self.flags_editor_text, &mut self.config, None)?;
            self.player_flags_stash = Some((
                self.flags_editor_text.clone(),
                self.flags_editor_text.clone(),
                Some(res.1.clone()),
            ));
            Ok(res)
        }
    }

    fn save_settings(&mut self) {
        let prev_saved = self.last_saved_config.clone();
        crate::launcher::process::set_multi_instance_enabled(self.config.multi_instance_enabled);
        let _ = crate::launcher::process::configure_crash_handler_for_installed(self.config.disable_crash_handler);

        if let Err(e) = self.config.save() {
            self.status_msg = Some((format!("Failed to save config: {}", e), true, Instant::now()));
        } else {
            self.last_saved_config = self.config.clone();
            self.status_msg = Some(("Settings successfully saved!".to_string(), false, Instant::now()));

            if self.flags_editor_text != self.flags_editor_last_clean_text {
                // The user explicitly edited the raw FastFlags JSON editor: save to the active profile (Player or Studio)
                if let Ok((_, target_path)) = self.save_active_editor_flags() {
                    self.flags_disk_path = Some(target_path);
                    self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                    self.last_saved_config = self.config.clone();
                    self.refresh_flags_disk_timestamp();
                }
            } else if !self.editing_studio_flags && Self::has_fastflag_config_changed(&self.config, &prev_saved) {
                // FastFlag presets were changed for Player: update live Player flags editor and apply to Roblox version
                if let Some((_, ref path)) = RobloxUpdater::get_installed_version_fast() {
                    let _ = FastFlagManager::apply_to_version(path, &self.config);
                }
                let (pretty, path_opt) = FastFlagManager::get_live_flags_json(&self.config, None);
                self.flags_editor_text = pretty;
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
            let active_profile = self
                .config
                .active_network_boost
                .as_deref()
                .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key);
            let _ = FastFlagManager::apply_engine_xml_boost_profile(self.config.target_fps, active_profile);
            let _ = AssetModManager::apply_font_theme_to_installed(&self.config);
            let _ = AssetModManager::apply_sound_theme_to_installed(&self.config);
            let _ = AssetModManager::apply_cursor_theme_to_installed(&self.config);
        }
    }

    pub(in crate::ui) fn refresh_after_config_replace(&mut self) {
        self.config.roblox_channel = RobloxUpdater::normalize_channel_name(&self.config.roblox_channel);
        crate::launcher::process::set_multi_instance_enabled(self.config.multi_instance_enabled);
        let _ = crate::launcher::process::configure_crash_handler_for_installed(
            self.config.disable_crash_handler,
        );
        let _ = self.config.save();
        self.last_saved_config = self.config.clone();

        if let Some((_, ref path)) = RobloxUpdater::resolve_player_version_for_launch(&self.config) {
            let _ = FastFlagManager::apply_to_version(path, &self.config);
        }
        let (pretty, path_opt) = FastFlagManager::get_live_flags_json(&self.config, None);
        self.player_flags_stash = Some((pretty.clone(), pretty.clone(), path_opt.clone()));
        if !self.editing_studio_flags {
            self.flags_editor_text = pretty;
            self.flags_editor_last_clean_text = self.flags_editor_text.clone();
            if path_opt.is_some() {
                self.flags_disk_path = path_opt;
            }
            self.flags_syntax_error = None;
            self.refresh_flags_disk_timestamp();
        }
        let active_profile = self
            .config
            .active_network_boost
            .as_deref()
            .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key);
        let _ = FastFlagManager::apply_engine_xml_boost_profile(self.config.target_fps, active_profile);
        let _ = AssetModManager::apply_font_theme_to_installed(&self.config);
        let _ = AssetModManager::apply_sound_theme_to_installed(&self.config);
        let _ = AssetModManager::apply_cursor_theme_to_installed(&self.config);
        self.mod_packs_cache.2 = Instant::now() - Duration::from_secs(60);
    }

    fn flush_pending_autosave_on_exit(&mut self) {
        if !self.config.autosave_enabled {
            return;
        }
        let editor_dirty = self.flags_editor_text != self.flags_editor_last_clean_text;
        let config_dirty = self.config != self.last_saved_config;
        if !editor_dirty && !config_dirty {
            return;
        }
        if editor_dirty {
            if let Ok((_, target_path)) = self.save_active_editor_flags() {
                self.flags_disk_path = Some(target_path);
                self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                self.last_saved_config = self.config.clone();
            }
        }
        if self.config != self.last_saved_config {
            let _ = self.config.save();
            self.last_saved_config = self.config.clone();
        }
    }

    fn begin_fast_close(&mut self, ctx: &egui::Context) {
        if self.is_closing {
            return;
        }
        self.is_closing = true;
        self.flush_pending_autosave_on_exit();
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
            self.state = warm.state;
            self.state_disk_cache = None;
            self.cached_roblox_running = warm.cached_roblox_running;
            self.cached_studio_running = warm.cached_studio_running;
            self.is_registered = warm.is_registered;
            self.is_studio_registered = warm.is_studio_registered;
            if warm.installed_version.is_some() {
                self.installed_version = warm.installed_version;
            }
            if warm.installed_studio_version.is_some() {
                self.installed_studio_version = warm.installed_studio_version;
            }
            self.cached_desktop_shortcut_exists = warm.desktop_shortcut_exists;
            self.cached_taskbar_shortcut_exists = warm.taskbar_shortcut_exists;
            self.cached_hw_specs = warm.hw_specs;
            if !warm.monitors.is_empty() {
                self.cached_monitors = warm.monitors;
            }
            self.os_info = warm.os_info;
            self.cached_discord_pipe_available = warm.discord_pipe_available;
            self.cached_active_sessions = warm.active_sessions;
            if !self.editing_studio_flags && self.flags_editor_text == self.flags_editor_last_clean_text {
                let (mut text, path) = warm.flags_editor;
                Self::apply_startup_config_reconcile(&mut self.config, &mut text, &path);
                self.flags_editor_text = text.clone();
                self.flags_editor_last_clean_text = text;
                self.flags_disk_path = path.clone();
                self.player_flags_stash = Some((
                    self.flags_editor_text.clone(),
                    self.flags_editor_last_clean_text.clone(),
                    path,
                ));
            }
            let (studio_text, studio_path) = warm.studio_flags;
            if self.editing_studio_flags && self.flags_editor_text == self.flags_editor_last_clean_text {
                self.flags_editor_text = studio_text.clone();
                self.flags_editor_last_clean_text = studio_text.clone();
                self.flags_disk_path = studio_path.clone();
            }
            self.studio_flags_stash = Some((studio_text.clone(), studio_text, studio_path));
            self.refresh_flags_disk_timestamp();
        }

        if let Ok(mut guard) = self.shortcut_probe_results.try_lock() {
            if let Some((desk, task)) = guard.take() {
                self.cached_desktop_shortcut_exists = desk;
                self.cached_taskbar_shortcut_exists = task;
            }
        }
    }

    fn spawn_shortcut_probe(&mut self) {
        if self.shortcut_probe_active.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let active_flag = std::sync::Arc::clone(&self.shortcut_probe_active);
        let result_slot = std::sync::Arc::clone(&self.shortcut_probe_results);
        std::thread::spawn(move || {
            let desk = Installer::has_desktop_shortcut();
            let task = Installer::has_taskbar_shortcut();
            if let Ok(mut guard) = result_slot.lock() {
                *guard = Some((desk, task));
            }
            active_flag.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }

    fn check_autosave(&mut self) {
        if self.is_closing {
            return;
        }
        if self.config.autosave_enabled && !self.fps_slider_dragging && self.config != self.last_saved_config {
            let prev_saved = self.last_saved_config.clone();
            crate::launcher::process::set_multi_instance_enabled(self.config.multi_instance_enabled);
            if self.config.disable_crash_handler != prev_saved.disable_crash_handler {
                let _ = crate::launcher::process::configure_crash_handler_for_installed(self.config.disable_crash_handler);
            }
            if let Ok(()) = self.config.save() {
                self.last_saved_config = self.config.clone();

                if self.flags_editor_text != self.flags_editor_last_clean_text {
                    if let Ok((_, target_path)) = self.save_active_editor_flags() {
                        self.flags_disk_path = Some(target_path);
                        self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                        self.last_saved_config = self.config.clone();
                        self.refresh_flags_disk_timestamp();
                    }
                } else if !self.editing_studio_flags && Self::has_fastflag_config_changed(&self.config, &prev_saved) {
                    if let Some((_, ref path)) = RobloxUpdater::get_installed_version_fast() {
                        let _ = FastFlagManager::apply_to_version(path, &self.config);
                    }
                    let (pretty, path_opt) = FastFlagManager::get_live_flags_json(&self.config, None);
                    self.flags_editor_text = pretty;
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

                if self.config.target_fps != prev_saved.target_fps
                    || self.config.active_network_boost != prev_saved.active_network_boost
                {
                    let active_profile = self
                        .config
                        .active_network_boost
                        .as_deref()
                        .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key);
                    let _ = FastFlagManager::apply_engine_xml_boost_profile(self.config.target_fps, active_profile);
                }
                if self.config.font_theme != prev_saved.font_theme || self.config.custom_font_path != prev_saved.custom_font_path {
                    let _ = AssetModManager::apply_font_theme_to_installed(&self.config);
                }
                if self.config.sound_theme != prev_saved.sound_theme || self.config.custom_sound_path != prev_saved.custom_sound_path {
                    let _ = AssetModManager::apply_sound_theme_to_installed(&self.config);
                }
            }
        }
    }

    fn sync_online_flags(&mut self) {
        if self.is_syncing_online_flags.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let flags_clone = std::sync::Arc::clone(&self.online_flags);
        let syncing_clone = std::sync::Arc::clone(&self.is_syncing_online_flags);
        self.status_msg = Some(("Fetching all available FastFlags from Roblox CDN...".to_string(), false, Instant::now()));
        std::thread::spawn(move || {
            syncing_clone.store(true, std::sync::atomic::Ordering::SeqCst);
            if let Ok(fetched) = crate::fastflags::catalog::OnlineFlagCatalog::fetch_and_cache() {
                if let Ok(mut lock) = flags_clone.write() {
                    *lock = fetched;
                }
            }
            syncing_clone.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }

    fn trigger_flags_highlight(&mut self, keys: Vec<String>, scroll_for_engine_boost: bool) {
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

    fn sync_and_autosave_live_editor(&mut self) {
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
            self.flags_editor_text = updated_json;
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
                let preserved_config = self.config.clone();
                if let Ok((_, target_path)) = FastFlagManager::save_from_json(&self.flags_editor_text, &mut self.config, None) {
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
        if self.editing_studio_flags || self.fps_slider_dragging {
            return;
        }
        let Some(path) = self
            .flags_disk_path
            .clone()
            .or_else(|| FastFlagManager::resolve_client_app_settings_path(None))
        else {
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
                            self.flags_editor_text = content.clone();
                            self.flags_editor_last_clean_text = content;
                            self.flags_disk_last_modified = Some(modified);
                            self.flags_disk_path = Some(path.clone());
                            if let Ok(parsed) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&self.flags_editor_text) {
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
        self.flags_editor_text = pretty;
        self.flags_editor_last_clean_text = self.flags_editor_text.clone();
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

    fn insert_flag_preset(&mut self, key: &str, val: serde_json::Value) {
        let cleaned = FastFlagManager::strip_json_comments(&self.flags_editor_text);
        let mut map: serde_json::Map<String, serde_json::Value> = match serde_json::from_str(&cleaned) {
            Ok(m) => m,
            Err(_) => serde_json::Map::new(),
        };
        map.insert(key.to_string(), val);
        let formatted = FastFlagManager::format_flags_map_categorized(&map);
        self.flags_editor_text = formatted;
        self.flags_syntax_error = None;
        self.trigger_flags_highlight(vec![key.to_string()], false);
        if self.config.autosave_enabled {
            if let Ok((_, target_path)) = self.save_active_editor_flags() {
                self.flags_disk_path = Some(target_path);
                self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                self.last_saved_config = self.config.clone();
                self.refresh_flags_disk_timestamp();
            }
        }
        self.status_msg = Some((
            format!("Applied preset flag '{}' (highlighted in Live Code Editor).", key),
            false,
            Instant::now(),
        ));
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
            self.flags_editor_text = new_lines.join("\n");
            self.flags_alt_sel_start = None;
            self.flags_alt_sel_end = None;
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
            self.flags_editor_text = new_lines.join("\n");
            self.flags_alt_sel_start = None;
            self.flags_alt_sel_end = None;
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
            self.flags_editor_text = new_lines.join("\n");
            self.status_msg = Some((format!("Toggled comments on lines {}-{}", sel_min, sel_max), false, Instant::now()));
        }
    }

    fn append_flag_to_editor(&mut self, flag_name: &str, default_val: serde_json::Value) {
        let cleaned = FastFlagManager::strip_json_comments(&self.flags_editor_text);
        let mut map: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&cleaned)
            .unwrap_or_default();
        map.insert(flag_name.to_string(), default_val);
        let formatted = FastFlagManager::format_flags_map_categorized(&map);
        self.flags_editor_text = formatted;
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

    fn import_and_append_file(&mut self, path: &std::path::Path) {
        match FastFlagManager::append_flags_from_file(&self.flags_editor_text, path) {
            Ok((merged, count)) => {
                self.flags_editor_text = merged;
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
                self.flags_editor_text = format!("{}{}{}", prefix, replacement, suffix);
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
                self.flags_editor_text = format!("{}{}{}", prefix, replacement, suffix);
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
        let list_width = 288.0_f32;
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

        let list_y = if space_below >= total_list_height || space_below >= space_above {
            below_y
                .min(screen_rect.max.y - total_list_height - edge_pad)
                .max(below_y)
        } else {
            (caret_screen_pos.y - total_list_height - caret_clearance)
                .max(screen_rect.min.y + edge_pad)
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

        // OxideStrap menu palette from StyleManager::apply_theme
        let menu_bg = egui::Color32::from_rgba_unmultiplied(16, 18, 26, 246);
        let container_bg = egui::Color32::from_rgb(24, 28, 40);
        let border_subtle = egui::Color32::from_rgb(42, 48, 68);
        let accent_blue = egui::Color32::from_rgb(60, 130, 225);
        let accent_cyan = egui::Color32::from_rgb(0, 210, 255);
        let hover_fill = egui::Color32::from_rgb(42, 52, 76);
        let select_fill = egui::Color32::from_rgb(30, 85, 165);
        let select_stroke = egui::Color32::from_rgb(80, 150, 240);
        let text_primary = egui::Color32::from_rgb(230, 235, 245);
        let text_muted = egui::Color32::from_rgb(155, 165, 185);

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

                                    let val_hint = if flag.default_val_str.len() > 8 {
                                        format!("{}...", &flag.default_val_str[..5])
                                    } else {
                                        flag.default_val_str.to_string()
                                    };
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

        // Side-by-Side Documentation Card (never bloats vertical popup over code lines)
        let selected_flag = matches[selected_idx];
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
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(selected_flag.category.as_str())
                                            .size(10.0)
                                            .color(accent_cyan)
                                            .strong(),
                                    );
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.label(
                                            egui::RichText::new(format!("Default: {}", selected_flag.default_val_str))
                                                .size(9.5)
                                                .color(egui::Color32::from_rgb(135, 200, 255)),
                                        );
                                    });
                                });
                            });

                        egui::Frame::none()
                            .inner_margin(egui::Margin::symmetric(9.0, 7.0))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(selected_flag.name)
                                        .font(egui::FontId::monospace(10.5))
                                        .color(egui::Color32::WHITE)
                                        .strong(),
                                );
                                ui.add_space(3.0);
                                ui.label(
                                    egui::RichText::new(selected_flag.description)
                                        .size(10.5)
                                        .color(text_primary),
                                );
                                ui.add_space(5.0);
                                ui.label(
                                    egui::RichText::new("Tab/Enter Insert | Esc Close | Ctrl+Space")
                                        .size(9.0)
                                        .color(text_muted),
                                );
                            });
                    });
            });

        if close_clicked {
            self.autocomplete_dismissed_token = Some(context.token().to_string());
            self.autocomplete_click_suppressed = true;
        } else if let Some(flag) = clicked_flag {
            self.commit_autocomplete_suggestion(ui.ctx(), flag, context);
        }
    }

    fn start_install_task(&self) {
        if self.install_task_active.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        self.install_task_active.store(true, std::sync::atomic::Ordering::SeqCst);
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
            active_flag.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }

    pub(in crate::ui) fn start_update_check(&self) {
        if self.update_check_active.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        self.update_check_active.store(true, std::sync::atomic::Ordering::SeqCst);
        let active_flag = self.update_check_active.clone();
        let res_arc = self.update_check_result.clone();
        let auto_alert = self.config.auto_alert_roblox_update;
        let installed = self.installed_version.clone();
        let channel = RobloxUpdater::normalize_channel_name(&self.config.roblox_channel);
        std::thread::spawn(move || {
            let res = RobloxUpdater::fetch_latest_version_for_channel(&channel);
            if let Ok(ref remote) = res {
                let latest_guid = &remote.client_version_upload;
                let is_newer = match installed {
                    Some(ref inst) => inst != latest_guid,
                    None => true,
                };
                if is_newer && auto_alert {
                    let mut state = AppState::load();
                    if state.last_notified_roblox_version.as_deref() != Some(latest_guid) {
                        state.last_notified_roblox_version = Some(latest_guid.clone());
                        let _ = state.save();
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
            active_flag.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }

    fn start_studio_install_task(&self) {
        if self
            .studio_install_active
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        self.studio_install_active
            .store(true, std::sync::atomic::Ordering::SeqCst);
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
            active_flag.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }

    fn start_studio_update_check(&self) {
        if self
            .studio_update_check_active
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        self.studio_update_check_active
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let active_flag = self.studio_update_check_active.clone();
        let res_arc = self.studio_update_check_result.clone();
        let auto_alert = self.config.auto_alert_roblox_update;
        let installed = self.installed_studio_version.clone();

        std::thread::spawn(move || {
            let res = RobloxStudioUpdater::fetch_latest_studio_version();
            if let Ok(ref remote) = res {
                let latest_guid = &remote.client_version_upload;
                let is_newer = match installed {
                    Some(ref inst) => inst != latest_guid,
                    None => false,
                };
                if is_newer && auto_alert {
                    let mut state = AppState::load();
                    if state.last_notified_studio_version.as_deref() != Some(latest_guid) {
                        state.last_notified_studio_version = Some(latest_guid.clone());
                        let _ = state.save();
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
            active_flag.store(false, std::sync::atomic::Ordering::SeqCst);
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

    fn trigger_smart_maximize_fps(&mut self) {
        if self.editing_studio_flags {
            self.switch_fastflags_profile_target(false);
        }
        self.cached_hw_specs = SmartFpsOptimizer::detect_hardware_specs();
        match SmartFpsOptimizer::apply_smart_maximize_fps(&self.flags_editor_text, &mut self.config) {
            Ok((plan, updated_json)) => {
                self.flags_editor_text = updated_json;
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

                let preserved_config = self.config.clone();
                if let Ok((_, target_path)) = self.save_active_editor_flags() {
                    self.config = preserved_config;
                    self.flags_disk_path = Some(target_path);
                    self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                }
                if let Some((_, ref path)) = RobloxUpdater::get_installed_version_fast() {
                    let _ = FastFlagManager::apply_to_version(path, &self.config);
                }
                let _ = self.config.save();
                self.last_saved_config = self.config.clone();
                self.refresh_flags_disk_timestamp();

                let fps_str = if plan.target_fps >= crate::config::UNLIMITED_FPS {
                    "Uncapped (Max Throughput)".to_string()
                } else {
                    format!("{} FPS", plan.target_fps)
                };
                self.status_msg = Some((
                    format!(
                        "Maximized FPS for your PC ({} -> {})!",
                        plan.tier.display_name(),
                        fps_str
                    ),
                    false,
                    Instant::now(),
                ));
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
                self.flags_editor_text = restored_json;
                self.flags_syntax_error = None;
                let preserved_config = self.config.clone();
                if let Ok((_, target_path)) = self.save_active_editor_flags() {
                    self.config = preserved_config;
                    self.flags_disk_path = Some(target_path);
                    self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                }
                if let Some((_, ref path)) = RobloxUpdater::get_installed_version_fast() {
                    let _ = FastFlagManager::apply_to_version(path, &self.config);
                }
                let _ = self.config.save();
                self.last_saved_config = self.config.clone();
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

    fn render_smart_fps_card(&mut self, ui: &mut egui::Ui) {
        let mut do_maximize = false;
        let mut do_restore = false;

        egui::Frame::none()
            .fill(egui::Color32::from_rgb(15, 28, 36))
            .stroke(egui::Stroke::new(1.2_f32, egui::Color32::from_rgb(0, 200, 175)))
            .rounding(7.0)
            .inner_margin(egui::Margin::symmetric(12.0, 9.0))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("1-Click Smart FPS Maximizer & Unlocker (Easy Auto-Tune for Your PC)")
                            .strong()
                            .size(13.0)
                            .color(egui::Color32::from_rgb(80, 245, 190)),
                    );
                    if self.config.smart_fps_backup.is_some() {
                        ui.colored_label(
                            egui::Color32::from_rgb(0, 220, 255),
                            egui::RichText::new("[ACTIVE - TUNED FOR YOUR HARDWARE]")
                                .size(11.0)
                                .strong(),
                        );
                    }
                });

                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(
                        "Not sure how to unlock or boost FPS? Click Maximize FPS below -- OxideStrap reads your CPU, RAM, Graphics Card, and Monitor Hz to unlock FPS safely without overheating weak laptops or locking your in-game Roblox Graphics slider.",
                    )
                    .size(11.0)
                    .color(egui::Color32::from_rgb(190, 205, 220)),
                );

                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!(
                        "Detected PC Components: {}",
                        self.cached_hw_specs.hardware_summary_line()
                    ))
                    .size(10.5)
                    .monospace()
                    .color(egui::Color32::from_rgb(135, 210, 250)),
                );

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let max_btn = egui::Button::new(
                        egui::RichText::new("[Maximize FPS] Smart Unlock & Optimize for My PC")
                            .size(12.5)
                            .strong()
                            .color(egui::Color32::BLACK),
                    )
                    .fill(egui::Color32::from_rgb(75, 238, 155))
                    .min_size(egui::vec2(310.0, 30.0));

                    if ui
                        .add(max_btn)
                        .on_hover_text(
                            "Automatically detects your CPU, RAM, GPU VRAM, and Monitor Hz, unlocks FPS to the best target for your hardware, enables Fast Flip-Model & low-latency engine tuning, and keeps your 1-10 in-game Roblox Graphics slider unlocked",
                        )
                        .clicked()
                    {
                        do_maximize = true;
                    }

                    if self.config.smart_fps_backup.is_some() {
                        if ui
                            .add_sized(
                                [195.0, 30.0],
                                egui::Button::new("Undo / Restore Previous Settings"),
                            )
                            .on_hover_text("Revert back to the exact FPS and Graphics settings you had before clicking Maximize FPS")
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
                        egui::RichText::new(format!("Applied Smart Tuning: {}", summary)).size(10.5),
                    );
                }
            });

        if do_maximize {
            self.trigger_smart_maximize_fps();
        } else if do_restore {
            self.trigger_restore_smart_fps();
        }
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

            if ui
                .button(
                    egui::RichText::new("Send to Both (Desktop & Taskbar)")
                        .size(11.5)
                        .strong()
                        .color(egui::Color32::from_rgb(95, 215, 255)),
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

    fn start_launcher_update_check(&self) {
        if self.launcher_update_active.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        self.launcher_update_active.store(true, std::sync::atomic::Ordering::SeqCst);
        let active_flag = self.launcher_update_active.clone();
        let res_arc = self.launcher_update_result.clone();
        let repo = self.config.github_repo.clone();
        std::thread::spawn(move || {
            let res = OxideStrapUpdater::check_for_updates_for_repo(&repo);
            if let Ok(mut r) = res_arc.lock() {
                *r = Some(res);
            }
            active_flag.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }

    fn start_self_update_task(&mut self) {
        if self.self_update_active.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        self.self_update_active.store(true, std::sync::atomic::Ordering::SeqCst);
        let active_flag = self.self_update_active.clone();
        let res_arc = self.self_update_result.clone();
        let repo = self.config.github_repo.clone();
        std::thread::spawn(move || {
            // Re-queries GitHub right before downloading and verifies size + SHA-256 before installing anything
            let res = OxideStrapUpdater::download_and_apply_verified_update(&repo);
            if let Ok(mut guard) = res_arc.lock() {
                *guard = Some(res);
            }
            active_flag.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }

    fn start_install_specific_version_task(&mut self, version_guid: String) {
        let trimmed = version_guid.trim().to_string();
        if trimmed.is_empty() {
            self.status_msg = Some(("Please enter a valid Roblox Player version hash (e.g. version-xxxxxxxxxxxxxxxx).".to_string(), true, Instant::now()));
            return;
        }
        if self.install_task_active.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        self.config.pinned_player_version = Some(trimmed.clone());
        let _ = self.config.save();
        self.last_saved_config = self.config.clone();

        self.install_task_active.store(true, std::sync::atomic::Ordering::SeqCst);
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
            active_flag.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }

    fn spawn_server_history_probe(&self) {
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
            self.state.server_history.iter().take(25).cloned().collect();
        entries_snapshot.sort_by_key(|e| (e.game_name.is_some(), e.timestamp));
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
            active_flag.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }

    fn launch_roblox(&mut self) {
        let os_info = crate::launcher::os_compat::OsInfo::detect();
        if !os_info.is_roblox_supported() {
            self.show_os_warning_modal = true;
            return;
        }
        let _ = self.config.save();
        if self.config.autosave_enabled {
            let _ = self.save_active_editor_flags();
        }
        self.spawn_loader();
        self.cached_roblox_running = true;
        self.last_state_refresh = Instant::now() - Duration::from_secs(10);
    }

    fn launch_roblox_studio(&mut self, place: Option<&std::path::Path>) {
        let _ = self.config.save();
        if self.config.autosave_enabled {
            let _ = self.save_active_editor_flags();
        }
        if crate::launcher::updater::RobloxUpdater::find_local_studio().is_none() {
            self.start_studio_install_task();
            self.status_msg = Some((
                "Roblox Studio is not installed yet -- downloading & installing Roblox Studio from setup.rbxcdn.com now...".to_string(),
                false,
                Instant::now(),
            ));
            return;
        }
        match crate::ui::splash::SplashApp::spawn_studio_loader_process(place) {
            Ok(_) => {
                self.cached_studio_running = true;
                self.status_msg = Some((
                    "Roblox Studio splash launcher started with Studio FastFlags!".to_string(),
                    false,
                    Instant::now(),
                ));
            }
            Err(err) => {
                self.status_msg = Some((format!("Failed to start Roblox Studio launcher: {}", err), true, Instant::now()));
            }
        }
    }

    fn ensure_flags_metadata_cache(&mut self) {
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
        match crate::ui::splash::SplashApp::spawn_loader_process() {
            Ok(_) => {
                self.status_msg = Some(("Roblox loader started!".to_string(), false, Instant::now()));
            }
            Err(e) => {
                self.status_msg = Some((format!("Failed to spawn loader: {}", e), true, Instant::now()));
            }
        }
    }

    fn render_control_button(ui: &mut egui::Ui, control: WindowControl) -> egui::Response {
        let size = egui::vec2(26.0, 22.0);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        let painter = ui.painter();
        let is_hovered = response.hovered();

        if is_hovered {
            let bg = match control {
                WindowControl::Close => egui::Color32::from_rgb(220, 50, 50),
                _ => egui::Color32::from_rgb(45, 50, 68),
            };
            painter.rect_filled(rect, 4.0, bg);
        }

        let stroke_color = if is_hovered && matches!(control, WindowControl::Close) {
            egui::Color32::WHITE
        } else {
            egui::Color32::from_rgb(200, 205, 220)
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
                let box_rect = egui::Rect::from_center_size(center, egui::vec2(8.5, 8.5));
                painter.rect_stroke(box_rect, 0.0, stroke);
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

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        crate::ui::hide_current_process_windows();
        self.flush_pending_autosave_on_exit();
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
            self.begin_fast_close(ctx);
            return;
        }
        self.poll_startup_warm_and_shortcuts();

        // Keep dynamic font preview in sync with active theme configuration
        if self.active_preview_theme.as_ref() != Some(&self.config.font_theme)
            || self.active_preview_custom_path != self.config.custom_font_path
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
        {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if let Ok(mut res_guard) = self.studio_install_result.lock() {
            if let Some(res) = res_guard.take() {
                match res {
                    Ok(guid) => {
                        self.installed_studio_version = Some(guid.clone());
                        let mut state = AppState::load();
                        state.last_notified_studio_version = None;
                        let _ = state.save();
                        self.state = state;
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
        if let Ok(mut res_guard) = self.install_result.lock() {
            if let Some(res) = res_guard.take() {
                match res {
                    Ok(guid) => {
                        self.installed_version = Some(guid.clone());
                        let mut state = AppState::load();
                        state.last_notified_roblox_version = None;
                        let _ = state.save();
                        self.state = state;
                        if let Some((_, ref path)) = RobloxUpdater::get_installed_version_fast() {
                            let _ = FastFlagManager::apply_to_version(path, &self.config);
                        }
                        self.status_msg = Some((format!("Roblox {} installed successfully!", guid), false, Instant::now()));
                    }
                    Err(e) => {
                        self.status_msg = Some((format!("Installation failed: {}", e), true, Instant::now()));
                    }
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
                        if info.download_url.is_none() && was_manual {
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
                    self.flush_pending_autosave_on_exit();
                    if std::process::Command::new(&updated_path).spawn().is_ok() {
                        self.begin_fast_close(ctx);
                        return;
                    } else {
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

        let is_minimized = ctx.input(|i| i.viewport().minimized == Some(true));
        self.log_mirror.set_ui_active(
            !is_minimized
                && (self.current_tab == ActiveTab::DeveloperConsole
                    || self.cached_roblox_running
                    || self.cached_studio_running),
        );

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

        // Periodic monitor scan: refresh list every 5 seconds when active (skip while minimized)
        if !is_minimized && self.last_monitor_scan.elapsed() >= Duration::from_secs(5) {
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

            egui::Window::new("OxideStrap Update Available")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(470.0);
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
                        ui.horizontal(|ui| {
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

            if auto_check_pref != self.config.auto_check_launcher_updates {
                self.config.auto_check_launcher_updates = auto_check_pref;
                let _ = self.config.save();
                self.last_saved_config = self.config.clone();
            }
            if do_notes {
                let _ = open::that(&info.html_url);
            }
            if do_update {
                self.start_self_update_task();
            } else if do_later {
                self.update_prompt = None;
            } else if do_skip {
                self.config.skipped_launcher_version = Some(info.tag_name.clone());
                let _ = self.config.save();
                self.last_saved_config = self.config.clone();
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

            egui::Window::new("Shortcut Already Exists")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(450.0);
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

            if let Some((do_d, do_t)) = exec_pair {
                self.pending_shortcut_prompt = None;
                self.execute_shortcut_action(do_d, do_t);
            } else if close_prompt {
                self.pending_shortcut_prompt = None;
            }
        }

        // Render OS Compatibility Warning modal if triggered on Windows 7/8
        if self.show_os_warning_modal {
            egui::Window::new("Windows OS Compatibility Advisory")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(440.0);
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
                    ui.horizontal(|ui| {
                        if ui.button(egui::RichText::new("Launch Anyway").color(egui::Color32::from_rgb(255, 200, 100))).clicked() {
                            self.show_os_warning_modal = false;
                            self.spawn_loader();
                        }
                        ui.add_space(8.0);
                        if ui.button("Dismiss").clicked() {
                            self.show_os_warning_modal = false;
                        }
                    });
                });
        }

        // Synchronize process and active session state at adaptive intervals (minimized/idle saves CPU)
        let refresh_interval = if self.cached_roblox_running || self.cached_studio_running {
            Duration::from_millis(1200)
        } else if is_minimized {
            Duration::from_millis(8000)
        } else {
            Duration::from_millis(4000)
        };

        if self.last_state_refresh.elapsed() >= refresh_interval {
            self.last_state_refresh = Instant::now();
            let _ = crate::launcher::process::clean_orphan_roblox_zombies();
            self.state = AppState::load_if_changed(&mut self.state_disk_cache);
            self.push_auto_removed_notice_if_new();
            let was_running = self.cached_roblox_running;
            self.cached_roblox_running = crate::launcher::process::is_roblox_running();
            self.cached_studio_running = crate::launcher::process::is_roblox_studio_running();
            if was_running && !self.cached_roblox_running {
                let _ = crate::launcher::process::enforce_clean_orphan_roblox_on_exit();
                self.cached_roblox_running = crate::launcher::process::is_roblox_running();
            }
            if was_running && !self.cached_roblox_running && !self.cached_studio_running && self.config.high_res_timer_enabled {
                crate::launcher::process::disable_high_resolution_timer();
            }
            self.cached_discord_pipe_available = crate::rpc::discord::DiscordRpc::is_discord_pipe_available();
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
            || self.is_syncing_online_flags.load(std::sync::atomic::Ordering::Relaxed);

        let next_idle_wake = if any_bg_task_active {
            Duration::from_millis(120)
        } else if !is_minimized
            && self.current_tab == ActiveTab::DeveloperConsole
            && !self.log_mirror.is_paused()
            && (self.cached_roblox_running || self.cached_studio_running)
        {
            Duration::from_millis(200)
        } else if self.status_msg.as_ref().map_or(false, |(_, _, t)| t.elapsed() < Duration::from_secs(6)) {
            Duration::from_millis(500)
        } else if self.cached_roblox_running || self.cached_studio_running {
            Duration::from_millis(1000)
        } else if is_minimized {
            Duration::from_millis(5000)
        } else {
            Duration::from_millis(2000)
        };
        ctx.request_repaint_after(next_idle_wake);

        if self.cached_roblox_running {

            // Periodic UI-side active server ping poller:
            // Refreshes the server ping dynamically every 3 seconds for all active in-game sessions
            // that do not already have an active background watcher monitoring them.
            if self.last_ui_ping_poll.elapsed() >= Duration::from_millis(3000) {
                self.last_ui_ping_poll = Instant::now();
                for session in &self.cached_active_sessions {
                    if session.status == crate::config::ServerStatus::InGame {
                        if !crate::launcher::process::is_watcher_running(session.pid) {
                            if let Some(ref ip) = session.server_ip {
                                let target_ip = ip.clone();
                                let target_pid = session.pid;
                                std::thread::spawn(move || {
                                    if let Some(rtt) = crate::launcher::server_tracker::ServerTracker::measure_ping(&target_ip) {
                                        crate::launcher::server_tracker::ActiveServerState::update_ping_for_pid(Some(target_pid), rtt);
                                    }
                                });
                            }
                        }
                    }
                }
            }

                // Background watcher auto-attacher: If Roblox is running without an active watcher,
                // spawn a detached watcher only for real windowed/minimized client instances
                // (never attach to headless `--launch-to-tray` holdovers so orphan sweep cleans them).
                if self.last_watcher_check.elapsed() >= Duration::from_millis(2000) {
                    self.last_watcher_check = Instant::now();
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
            }

            // Apply completed background server history ping & closed-server probe results
            let completed_probe = self
                .history_probe_results
                .lock()
                .ok()
                .and_then(|mut guard| guard.take());
            if let Some(results) = completed_probe {
                let removed = AppState::apply_server_history_probe_results(&results);
                self.state_disk_cache = None;
                self.state = AppState::load_if_changed(&mut self.state_disk_cache);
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

            // Periodically probe Recent Game Servers for live ping (ms), experience name resolution, and closed-server status
            let history_probe_interval = if self.current_tab == ActiveTab::Dashboard {
                Duration::from_millis(5000)
            } else {
                Duration::from_millis(12000)
            };
            if !is_minimized
                && !self.state.server_history.is_empty()
                && self.last_history_ping_poll.elapsed() >= history_probe_interval
                && !crate::launcher::gpu_driver::is_test_harness_active()
            {
                self.last_history_ping_poll = Instant::now();
                self.spawn_server_history_probe();
            }

        // --- Custom Framed Window Rendering ---
        // Paint the outer window background and border with matching smooth rounding across all corners.
        let window_rect = ctx.screen_rect();
        let win_rounding = if self.is_maximized {
            egui::Rounding::ZERO
        } else {
            egui::Rounding::same(10.0)
        };

        if window_rect.width() > 0.0 && window_rect.height() > 0.0 {
            let outer_frame = egui::Frame::none()
                .fill(egui::Color32::from_rgba_premultiplied(16, 18, 26, 230))
                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(38, 42, 54)))
                .rounding(win_rounding);
            let outer_shape = outer_frame.paint(window_rect);
            ctx.layer_painter(egui::LayerId::background()).add(outer_shape);
        }

        // --- Docked Bottom Status Bar Panel ---
        // Pinned to the bottom of the window using TopBottomPanel::bottom.
        // It has matching bottom corner rounding (sw: 10.0, se: 10.0) and a transparent background
        // so no sharp square background can clip or poke outside the window's rounded corners.
        let bottom_rounding = if self.is_maximized {
            egui::Rounding::ZERO
        } else {
            egui::Rounding {
                nw: 0.0,
                ne: 0.0,
                sw: 10.0,
                se: 10.0,
            }
        };

        let bottom_frame = egui::Frame::none()
            .rounding(bottom_rounding)
            .inner_margin(egui::Margin {
                left: 14.0,
                right: 14.0,
                top: 3.0,
                bottom: 8.0,
            });

        egui::TopBottomPanel::bottom("main_status_bar")
            .frame(bottom_frame)
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.separator();
                ui.add_space(3.0);

                // Reserve the exact width of the right-hand system info first, then give the status message only
                // the space that is left. Long messages/errors truncate with "..." (full text on hover) instead of
                // ever overlapping the "Native Rust (...)" info on the right.
                let auto_status = if self.config.autosave_enabled { "Auto-Save: ON" } else { "Auto-Save: OFF" };
                let arch_tag = match std::env::consts::ARCH {
                    "x86_64" => "x64",
                    "x86" => "x32",
                    "aarch64" => "ARM64",
                    other => other,
                };
                let right_text = format!("Native Rust ({}) | Win7-Win11 (x32/x64/ARM) | {}", arch_tag, auto_status);
                let right_w = ui
                    .painter()
                    .layout_no_wrap(
                        right_text.clone(),
                        egui::TextStyle::Body.resolve(ui.style()),
                        egui::Color32::WHITE,
                    )
                    .size()
                    .x;
                let left_w = (ui.available_width() - right_w - 18.0).max(60.0);

                let (left_text, left_color) = if let Some((ref msg, is_err, _)) = self.status_msg {
                    (
                        msg.clone(),
                        if is_err { egui::Color32::RED } else { egui::Color32::GREEN },
                    )
                } else {
                    let reg_text = if self.is_registered { "Registered as Default Launcher" } else { "Not Registered" };
                    (format!("Status: {}", reg_text), ui.visuals().text_color())
                };

                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(left_w, 18.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_width(left_w);
                            ui.add(
                                egui::Label::new(egui::RichText::new(&left_text).color(left_color)).truncate(),
                            )
                            .on_hover_text(&left_text);
                        },
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.weak(right_text);
                    });
                });
            });

        // --- Main Central Panel ---
        // Consumes the remaining height above the status bar cleanly without overflow or clipping.
        let central_rounding = if self.is_maximized {
            egui::Rounding::ZERO
        } else {
            egui::Rounding {
                nw: 10.0,
                ne: 10.0,
                sw: 0.0,
                se: 0.0,
            }
        };

        let central_frame = egui::Frame::none()
            .rounding(central_rounding)
            .inner_margin(egui::Margin {
                left: 12.0,
                right: 12.0,
                top: 12.0,
                bottom: 4.0,
            });

        egui::CentralPanel::default().frame(central_frame).show(ctx, |ui| {
            // --- Custom Title Bar (Draggable + Vector Controls; trimmed right so dragging never steals X/Min/Max clicks) ---
            let titlebar_id = ui.id().with("main_titlebar");
            let titlebar_rect = ui.available_rect_before_wrap();
            let titlebar_height = 28.0;
            let bar_rect = crate::ui::titlebar_drag_rect(titlebar_rect, titlebar_height, 345.0);

            // Drag handling for entire titlebar with OS-native window move
            let response = ui.interact(bar_rect, titlebar_id, egui::Sense::click_and_drag());
            if response.drag_started_by(egui::PointerButton::Primary) || response.dragged_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if response.double_clicked() {
                self.is_maximized = !self.is_maximized;
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(self.is_maximized));
            }

            ui.horizontal(|ui| {
                ui.add_space(2.0);
                let icon_tex = self.icon_tex.get_or_insert_with(|| {
                    ctx.load_texture(
                        "main_app_icon",
                        crate::assets::icon_data::get_color_image(),
                        egui::TextureOptions::LINEAR,
                    )
                });
                ui.image((icon_tex.id(), egui::vec2(19.0, 19.0)));
                ui.add_space(3.0);
                ui.label(
                    egui::RichText::new("OXIDESTRAP")
                        .font(crate::ui::style::StyleManager::title_font(14.5))
                        .color(egui::Color32::from_rgb(240, 245, 255)),
                );

                // Dynamic CPU Architecture & Version badge
                let badge_frame = egui::Frame::none()
                    .fill(egui::Color32::from_rgba_premultiplied(30, 36, 52, 220))
                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(52, 64, 96)))
                    .rounding(4.0)
                    .inner_margin(egui::Margin::symmetric(6.0, 2.0));
                let arch_label = match std::env::consts::ARCH {
                    "x86_64" => "x86_64",
                    "x86" => "x32 (32-bit)",
                    "aarch64" => "ARM64",
                    "arm" => "ARM32",
                    other => other,
                };
                badge_frame.show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(format!("EARLY TESTING v{} | {}", env!("CARGO_PKG_VERSION"), arch_label))
                            .size(10.5)
                            .color(egui::Color32::from_rgb(120, 185, 255))
                            .strong(),
                    );
                });

                // Right-aligned custom window controls + Save / Auto-Save buttons
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if Self::render_control_button(ui, WindowControl::Close).clicked() {
                        self.begin_fast_close(ctx);
                        return;
                    }

                    if Self::render_control_button(ui, WindowControl::Maximize).clicked() {
                        self.is_maximized = !self.is_maximized;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(self.is_maximized));
                    }

                    if Self::render_control_button(ui, WindowControl::Minimize).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }

                    ui.add_space(4.0);
                    if ui
                        .small_button("Tray")
                        .on_hover_text("Start System Tray Companion & minimize OxideStrap")
                        .clicked()
                    {
                        let _ = crate::tray::TrayCompanion::spawn_background_tray();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        self.status_msg = Some((
                            "System Tray Companion started in notification area.".to_string(),
                            false,
                            Instant::now(),
                        ));
                    }

                    ui.add_space(10.0);
                    let has_unsaved = self.config != self.last_saved_config;
                    let save_label = if has_unsaved && !self.config.autosave_enabled {
                        egui::RichText::new("Save Settings *").color(egui::Color32::from_rgb(255, 195, 75))
                    } else {
                        egui::RichText::new("Save Settings")
                    };
                    if ui.button(save_label).clicked() {
                        self.save_settings();
                    }

                    ui.add_space(6.0);
                    ui.checkbox(&mut self.config.autosave_enabled, "Auto-Save")
                        .on_hover_text("Automatically save settings when modifying options, sliders, or buttons");
                });
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            // Tab bar
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.current_tab, ActiveTab::Dashboard, "Dashboard");
                ui.selectable_value(&mut self.current_tab, ActiveTab::FastFlags, "FastFlags & FPS");
                ui.selectable_value(&mut self.current_tab, ActiveTab::DeveloperConsole, "Developer Console");
                ui.selectable_value(&mut self.current_tab, ActiveTab::Mods, "Mods");
                ui.selectable_value(&mut self.current_tab, ActiveTab::Integrations, "Integrations");
                ui.selectable_value(&mut self.current_tab, ActiveTab::Installation, "Installation");
                ui.selectable_value(&mut self.current_tab, ActiveTab::AboutDonate, "Support & Donate / About");
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            if self.is_closing {
                return;
            }

            // Main scrollable content fills remaining CentralPanel space cleanly
            egui::ScrollArea::vertical().show(ui, |ui| {
                match self.current_tab {
                    ActiveTab::Dashboard => self.render_dashboard(ui),
                    ActiveTab::FastFlags => self.render_fastflags(ui),
                    ActiveTab::DeveloperConsole => self.render_developer_console(ui),
                    ActiveTab::Mods => self.render_mods(ui),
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
        if self.pending_startup_update_checks {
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

        // Trigger autosave if enabled and modifications occurred
        self.check_autosave();
    }
}

impl MainWindow {
    fn render_dashboard(&mut self, ui: &mut egui::Ui) {
        ui.heading("System & Launch Overview");
        ui.add_space(8.0);

        self.render_smart_fps_card(ui);
        ui.add_space(10.0);

        egui::Grid::new("dash_grid").num_columns(2).spacing([20.0, 10.0]).show(ui, |ui| {
            ui.label("Default Protocol Handler:");
            if self.is_registered {
                ui.colored_label(egui::Color32::GREEN, "OxideStrap Active");
            } else {
                ui.colored_label(egui::Color32::YELLOW, "Not Registered (Click Installation tab)");
            }
            ui.end_row();

            ui.label("Installed Roblox Build:");
            ui.vertical(|ui| {
                let is_installing = self.install_task_active.load(std::sync::atomic::Ordering::SeqCst);
                let is_checking_roblox = self.update_check_active.load(std::sync::atomic::Ordering::SeqCst);

                ui.horizontal_wrapped(|ui| {
                    if let Some(ref ver) = self.installed_version {
                        ui.label(egui::RichText::new(ver).monospace());
                    } else {
                        ui.colored_label(egui::Color32::GRAY, "No local version detected");
                        let btn = egui::Button::new(egui::RichText::new("Install Roblox").size(11.5));
                        if ui.add_enabled(!is_installing, btn).clicked() {
                            self.start_install_task();
                        }
                    }

                    let check_btn = egui::Button::new(egui::RichText::new("Check for Roblox Updates").size(11.5));
                    if ui.add_enabled(!is_checking_roblox && !is_installing, check_btn).clicked() {
                        self.start_update_check();
                    }

                    if is_checking_roblox {
                        ui.spinner();
                        ui.weak("Checking Roblox CDN...");
                    }
                });

                if let Some(ref res) = self.roblox_update_checked {
                    ui.add_space(2.0);
                    match res {
                        Ok(latest_hash) => {
                            if self.installed_version.as_deref() == Some(latest_hash.as_str()) {
                                ui.colored_label(
                                    egui::Color32::from_rgb(80, 220, 120),
                                    format!("Roblox Client is up to date ({})", latest_hash),
                                );
                            } else {
                                ui.horizontal_wrapped(|ui| {
                                    ui.colored_label(
                                        egui::Color32::from_rgb(255, 200, 80),
                                        format!("New Roblox build available ({})!", latest_hash),
                                    );
                                    let update_btn = egui::Button::new(
                                        egui::RichText::new("Download & Update Now").size(11.5).strong()
                                    );
                                    if ui.add_enabled(!is_installing, update_btn).clicked() {
                                        self.start_install_task();
                                    }
                                });
                            }
                        }
                        Err(err) => {
                            ui.colored_label(
                                egui::Color32::from_rgb(255, 100, 100),
                                format!("Roblox update check failed: {}", err),
                            );
                        }
                    }
                }
            });
            ui.end_row();

            ui.label("Target Framerate:");
            ui.label(if self.config.target_fps >= crate::config::UNLIMITED_FPS { format!("Uncapped ({} FPS)", self.config.target_fps) } else { format!("{} FPS", self.config.target_fps) });
            ui.end_row();

            ui.label("CPU Architecture:");
            let arch_detail = match std::env::consts::ARCH {
                "x86_64" => "x86_64 (64-bit Native)",
                "x86" => "x86 (32-bit Universal / WoW64)",
                "aarch64" => "ARM64 (Snapdragon / Surface ARM)",
                other => other,
            };
            ui.colored_label(egui::Color32::from_rgb(0, 210, 255), format!("{}", arch_detail));
            ui.end_row();

            ui.label("Operating System:");
            if self.os_info.is_roblox_supported() {
                ui.colored_label(egui::Color32::GREEN, self.os_info.badge_text());
            } else {
                ui.colored_label(egui::Color32::from_rgb(255, 180, 50), self.os_info.badge_text());
            }
            ui.end_row();

            ui.label("Roblox Studio Status:");
            ui.vertical(|ui| {
                let is_installing_studio = self.studio_install_active.load(std::sync::atomic::Ordering::SeqCst);
                let is_checking_studio = self.studio_update_check_active.load(std::sync::atomic::Ordering::SeqCst);
                let studio_info_opt = crate::launcher::updater::RobloxUpdater::find_local_studio();
                if let Some(ref info) = studio_info_opt {
                    self.installed_studio_version = Some(info.version_name.clone());
                }

                ui.horizontal_wrapped(|ui| {
                    if let Some(ref studio_info) = studio_info_opt {
                        let studio_state = if self.cached_studio_running {
                            format!("Running | Installed ({})", studio_info.version_name)
                        } else {
                            format!("Installed ({})", studio_info.version_name)
                        };
                        ui.colored_label(
                            egui::Color32::from_rgb(80, 220, 120),
                            studio_state,
                        );
                    } else {
                        ui.colored_label(
                            egui::Color32::from_rgb(140, 145, 160),
                            "No local Studio build detected",
                        );
                        let inst_studio_btn = egui::Button::new(egui::RichText::new("Install Roblox Studio").size(11.5));
                        if ui.add_enabled(!is_installing_studio, inst_studio_btn).clicked() {
                            self.start_studio_install_task();
                        }
                    }

                    let check_studio_btn = egui::Button::new(egui::RichText::new("Check for Studio Updates").size(11.5));
                    if ui.add_enabled(!is_checking_studio && !is_installing_studio, check_studio_btn).clicked() {
                        self.start_studio_update_check();
                    }

                    if is_checking_studio {
                        ui.spinner();
                        ui.weak("Checking Studio CDN...");
                    }
                });

                if let Some(ref res) = self.studio_update_checked {
                    ui.add_space(2.0);
                    match res {
                        Ok(latest_studio_hash) => {
                            let local_ver = studio_info_opt.as_ref().map(|s| s.version_name.as_str());
                            if local_ver == Some(latest_studio_hash.as_str()) {
                                ui.colored_label(
                                    egui::Color32::from_rgb(80, 220, 120),
                                    format!("Roblox Studio is up to date ({})", latest_studio_hash),
                                );
                            } else {
                                ui.horizontal_wrapped(|ui| {
                                    let prompt_txt = if local_ver.is_some() {
                                        format!("New Roblox Studio build available ({})!", latest_studio_hash)
                                    } else {
                                        format!("Latest Roblox Studio ready to install ({})", latest_studio_hash)
                                    };
                                    ui.colored_label(
                                        egui::Color32::from_rgb(255, 200, 80),
                                        prompt_txt,
                                    );
                                    let btn_lbl = if local_ver.is_some() {
                                        "Download & Update Studio Now"
                                    } else {
                                        "Download & Install Studio Now"
                                    };
                                    let upd_studio_btn = egui::Button::new(
                                        egui::RichText::new(btn_lbl).size(11.5).strong(),
                                    );
                                    if ui.add_enabled(!is_installing_studio, upd_studio_btn).clicked() {
                                        self.start_studio_install_task();
                                    }
                                });
                            }
                        }
                        Err(err) => {
                            ui.colored_label(
                                egui::Color32::from_rgb(255, 100, 100),
                                format!("Studio update check failed: {}", err),
                            );
                        }
                    }
                }
            });
            ui.end_row();

            ui.label("Shortcuts (Desktop / Taskbar):");
            self.render_shortcut_buttons_inline(ui);
            ui.end_row();

            ui.label("Roblox Player Version Mode:");
            let pinned_opt = self.config.pinned_player_version.clone();
            if let Some(pinned) = pinned_opt {
                if !pinned.trim().is_empty() {
                    ui.horizontal(|ui| {
                        ui.colored_label(
                            egui::Color32::from_rgb(0, 210, 255),
                            format!("Pinned Older Build ({})", pinned.trim()),
                        );
                        if ui.small_button("Unpin (Use Latest)").clicked() {
                            self.config.pinned_player_version = None;
                            let _ = self.config.save();
                            self.last_saved_config = self.config.clone();
                            self.status_msg = Some(("Switched Roblox Player back to Latest Official Build.".to_string(), false, Instant::now()));
                        }
                    });
                } else {
                    ui.colored_label(egui::Color32::from_rgb(180, 195, 215), "Latest Official Build (Auto-Update)");
                }
            } else {
                ui.colored_label(egui::Color32::from_rgb(180, 195, 215), "Latest Official Build (Auto-Update)");
            }
            ui.end_row();

            ui.label("Launch Optimization:");
            ui.checkbox(&mut self.config.fast_launch_cache_enabled, "Pre-cache FastFlags & Mods (Reduces Load Time)");
            ui.end_row();
        });

        // Background installer feedback if active
        let is_installing = self.install_task_active.load(std::sync::atomic::Ordering::SeqCst);
        if is_installing {
            ui.add_space(8.0);
            ui.group(|ui| {
                let pct = *self.install_progress_pct.lock().unwrap_or_else(|e| e.into_inner());
                let msg = self.install_status_msg.lock().map(|m| m.clone()).unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(egui::RichText::new("Downloading & Installing Roblox Client...").strong());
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
            ui.group(|ui| {
                let pct = *self.studio_install_pct.lock().unwrap_or_else(|e| e.into_inner());
                let msg = self.studio_install_msg.lock().map(|m| m.clone()).unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(egui::RichText::new("Downloading & Installing Roblox Studio...").strong());
                });
                ui.add_space(4.0);
                ui.add(egui::ProgressBar::new(pct).show_percentage().animate(true));
                ui.add_space(2.0);
                ui.weak(msg);
            });
        }

        // Show Active / Last Detected Game Server Information
        let roblox_running = self.cached_roblox_running;
        let active_sessions = &self.cached_active_sessions;

        ui.add_space(10.0);
        if !roblox_running || (active_sessions.is_empty() && self.state.server_status == crate::config::ServerStatus::NotRunning) {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Game Server:").strong());
                    ui.colored_label(egui::Color32::from_rgb(140, 145, 160), "Not connected (Roblox not running)");
                });
            });
        } else if active_sessions.len() >= 2 {
            // Multi-account / Multi-instance session deck
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("Active Game Sessions ({})", active_sessions.len())).strong());
                    ui.colored_label(egui::Color32::from_rgb(0, 210, 255), "| Multi-Instance Active");
                });
                ui.add_space(6.0);

                for (idx, session) in active_sessions.iter().enumerate() {
                    if idx > 0 {
                        ui.separator();
                    }
                    ui.horizontal(|ui| {
                        let user_tag = if let Some(ref name) = session.username {
                            format!("@{} (PID {})", name, session.pid)
                        } else {
                            format!("Account (PID {})", session.pid)
                        };
                        ui.label(egui::RichText::new(user_tag).strong());

                        ui.label("|");

                        match session.status {
                            crate::config::ServerStatus::InGame => {
                                ui.colored_label(egui::Color32::from_rgb(80, 220, 120), "In Game");
                            }
                            crate::config::ServerStatus::Connecting => {
                                ui.colored_label(egui::Color32::from_rgb(255, 200, 100), "Connecting...");
                            }
                            crate::config::ServerStatus::InMenu => {
                                ui.colored_label(egui::Color32::from_rgb(100, 180, 255), "In Menu");
                            }
                            crate::config::ServerStatus::NotRunning => {
                                ui.colored_label(egui::Color32::GRAY, "Not Running");
                            }
                        }

                        if session.status == crate::config::ServerStatus::InGame {
                            if let Some(ref loc) = session.server_location {
                                ui.label("|");
                                ui.colored_label(egui::Color32::from_rgb(0, 210, 255), loc);
                            }

                            if let Some(ping_ms) = session.ping_ms {
                                ui.label("|");
                                let ping_color = if ping_ms < 60 {
                                    egui::Color32::from_rgb(80, 220, 120)
                                } else if ping_ms < 120 {
                                    egui::Color32::from_rgb(255, 215, 0)
                                } else {
                                    egui::Color32::from_rgb(255, 100, 100)
                                };
                                let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                                ui.painter().circle_filled(dot_rect.center(), 3.5, ping_color);
                                ui.colored_label(ping_color, egui::RichText::new(format!("{} ms", ping_ms)).size(11.0).strong());
                            } else {
                                ui.label("|");
                                let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                                ui.painter().circle_filled(dot_rect.center(), 3.5, egui::Color32::from_rgb(140, 145, 160));
                                ui.colored_label(egui::Color32::from_rgb(140, 145, 160), egui::RichText::new("Measuring...").size(11.0));
                            }
                        }
                    });

                    if session.status == crate::config::ServerStatus::InGame {
                        ui.horizontal(|ui| {
                            ui.add_space(14.0);
                            if let Some(ref ip) = session.server_ip {
                                let ip_disp = crate::launcher::server_tracker::ServerTracker::format_server_ip_display(
                                    ip,
                                    self.config.hide_server_ip,
                                );
                                ui.label(egui::RichText::new(format!("Server IP: {}", ip_disp)).size(10.5).weak());
                            }
                            if let Some(ref jid) = session.job_id {
                                ui.label("|");
                                ui.label(egui::RichText::new(format!("Job ID: {}", jid)).size(10.5).weak());
                            }
                        });
                    }
                }
            });
        } else {
            // Exactly 1 active session or fallback to AppState
            let single_session = active_sessions.first();
            let status = single_session.map(|s| s.status).unwrap_or(self.state.server_status);
            let username = single_session.and_then(|s| s.username.clone());
            let (location, server_ip, ping_ms) = if self.cached_roblox_running && status == crate::config::ServerStatus::InGame {
                let loc = single_session.and_then(|s| s.server_location.clone()).or_else(|| self.state.last_server_location.clone());
                let ip = single_session.and_then(|s| s.server_ip.clone()).or_else(|| self.state.last_server_ip.clone());
                let ping = single_session.and_then(|s| s.ping_ms).or(self.state.last_server_ping);
                (loc, ip, ping)
            } else {
                (None, None, None)
            };

            match status {
                crate::config::ServerStatus::InMenu => {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Game Server:").strong());
                            ui.colored_label(egui::Color32::from_rgb(100, 180, 255), "Roblox Main Menu (In Menu)");
                            if let Some(ref name) = username {
                                ui.label("|");
                                ui.colored_label(egui::Color32::from_rgb(180, 190, 210), format!("@{}", name));
                            }
                        });
                    });
                }
                crate::config::ServerStatus::Connecting => {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Game Server:").strong());
                            ui.colored_label(egui::Color32::from_rgb(255, 200, 100), "Joining Game / Connecting...");
                            if let Some(ref name) = username {
                                ui.label("|");
                                ui.colored_label(egui::Color32::from_rgb(180, 190, 210), format!("@{}", name));
                            }
                        });
                    });
                }
                crate::config::ServerStatus::InGame => {
                    if let Some(ref loc) = location {
                        ui.group(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("Game Server:").strong());
                                ui.colored_label(egui::Color32::from_rgb(0, 210, 255), loc);
                                if let Some(ref name) = username {
                                    ui.label("|");
                                    ui.colored_label(egui::Color32::from_rgb(180, 190, 210), format!("@{}", name));
                                }
                            });
                            ui.horizontal(|ui| {
                                if let Some(ref ip) = server_ip {
                                    let ip_disp = crate::launcher::server_tracker::ServerTracker::format_server_ip_display(
                                        ip,
                                        self.config.hide_server_ip,
                                    );
                                    ui.label(egui::RichText::new(format!("Public Server IPv4: {}", ip_disp)).size(11.0).weak());
                                    ui.add_space(8.0);
                                }
                                if let Some(ref jid) = single_session.and_then(|s| s.job_id.clone()).or_else(|| self.state.last_job_id.clone()) {
                                    ui.label(egui::RichText::new(format!("Job ID: {}", jid)).size(10.5).weak());
                                    ui.add_space(8.0);
                                }
                                if let Some(ping) = ping_ms {
                                    let ping_color = if ping < 60 {
                                        egui::Color32::from_rgb(80, 220, 120)
                                    } else if ping < 120 {
                                        egui::Color32::from_rgb(255, 215, 0)
                                    } else {
                                        egui::Color32::from_rgb(255, 100, 100)
                                    };
                                    let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                                    ui.painter().circle_filled(dot_rect.center(), 3.5, ping_color);
                                    ui.colored_label(ping_color, egui::RichText::new(format!("Server Ping: {} ms", ping)).size(11.0).strong());
                                } else {
                                    let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                                    ui.painter().circle_filled(dot_rect.center(), 3.5, egui::Color32::from_rgb(140, 145, 160));
                                    ui.colored_label(egui::Color32::from_rgb(140, 145, 160), egui::RichText::new("Server Ping: Measuring...").size(11.0));
                                }
                            });
                        });
                    } else {
                        ui.group(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("Game Server:").strong());
                                ui.colored_label(egui::Color32::from_rgb(255, 200, 100), "Joining Game / Connecting...");
                                if let Some(ref name) = username {
                                    ui.label("|");
                                    ui.colored_label(egui::Color32::from_rgb(180, 190, 210), format!("@{}", name));
                                }
                            });
                        });
                    }
                }
                crate::config::ServerStatus::NotRunning => {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Game Server:").strong());
                            ui.colored_label(egui::Color32::from_rgb(140, 145, 160), "Not connected (Roblox not running)");
                        });
                    });
                }
            }
        }

        // 1-Click Instant Rejoin & Direct Server Share Link (Job ID Reconnect)
        let active_server_job = self.cached_active_sessions.iter().find_map(|s| {
            if let (Some(place), Some(ref job)) = (s.place_id, &s.job_id) {
                Some((place, job.clone()))
            } else {
                None
            }
        }).or_else(|| {
            if let (Some(place), Some(ref job)) = (self.state.last_place_id, &self.state.last_job_id) {
                Some((place, job.clone()))
            } else {
                None
            }
        });

        if let Some((place_id, ref job_id)) = active_server_job {
            let direct_link = format!("roblox://experiences/start?placeId={}&gameInstanceId={}", place_id, job_id);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button(egui::RichText::new("Rejoin Last Server").size(12.5).strong())
                    .on_hover_text(format!("Directly reconnect to server instance:\nPlace ID: {}\nJob ID: {}", place_id, job_id))
                    .clicked()
                {
                    let current_exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("OxideStrap.exe"));
                    if std::process::Command::new(current_exe).arg(&direct_link).spawn().is_err() {
                        let _ = open::that(&direct_link);
                    }
                    self.status_msg = Some(("Reconnecting to server...".to_string(), false, Instant::now()));
                }

                if ui.button(egui::RichText::new("Copy Direct Server Link").size(12.5))
                    .on_hover_text("Copy direct roblox:// join link to clipboard to share the exact server with friends")
                    .clicked()
                {
                    ui.output_mut(|o| o.copied_text = direct_link);
                    self.status_msg = Some(("Direct server link copied to clipboard!".to_string(), false, Instant::now()));
                }
            });
        }

        // Recent Game Servers (Persistent Server History with Game Name, Live Ping, Checkboxes & Auto-Prune)
        ui.add_space(10.0);
        self.render_quick_join_bar(ui);
        ui.add_space(8.0);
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
                    egui::RichText::new("| Live Ping & Closed-Server Auto-Remove Active").size(11.0),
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
                            self.status_msg = Some(("Game server history cleared.".to_string(), false, Instant::now()));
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
                                let removed_n = self.state.remove_selected_server_history(&keys_to_remove);
                                self.selected_server_history.clear();
                                self.status_msg = Some((
                                    format!("Deleted {} selected game server(s) from history.", removed_n),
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

                        let probing = self.history_probe_active.load(std::sync::atomic::Ordering::SeqCst);
                        let probe_label = if probing { "Probing..." } else { "Refresh Ping" };
                        if ui
                            .add_enabled(!probing, egui::Button::new(egui::RichText::new(probe_label).size(11.0)))
                            .on_hover_text("Probe all recent servers now for live ping (ms) and remove any closed servers")
                            .clicked()
                        {
                            self.spawn_server_history_probe();
                        }
                    }
                });
            });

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
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Dismiss").clicked() {
                                    clear_notices = true;
                                }
                            });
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
                let mut join_action: Option<(Option<u64>, Option<String>, String, String, u64)> = None;
                let mut copy_link_action: Option<String> = None;
                let mut remove_single_key: Option<String> = None;

                egui::ScrollArea::vertical()
                    .id_salt("server_history_scroll")
                    .max_height(215.0)
                    .show(ui, |ui| {
                        for (idx, entry) in self.state.server_history.iter().take(15).enumerate() {
                            if idx > 0 {
                                ui.add_space(4.0);
                            }
                            let key = entry.entry_key();
                            let mut is_checked = self.selected_server_history.contains(&key);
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
                            } else {
                                egui::Color32::from_rgb(18, 21, 30)
                            };
                            let card_stroke = if is_checked {
                                egui::Color32::from_rgb(0, 185, 245)
                            } else {
                                egui::Color32::from_rgb(38, 44, 58)
                            };

                            egui::Frame::none()
                                .fill(card_bg)
                                .stroke(egui::Stroke::new(1.0_f32, card_stroke))
                                .rounding(6.0)
                                .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                                .show(ui, |ui| {
                                    // Row 1: Checkbox + Experience Name + Region Location + Live Ping (ms) + Age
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
                                            let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(7.0, 7.0), egui::Sense::hover());
                                            ui.painter().circle_filled(dot_rect.center(), 3.2, ping_color);
                                            ui.colored_label(
                                                ping_color,
                                                egui::RichText::new(format!("{} ms", ping)).size(11.5).strong(),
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
                                    });

                                    ui.add_space(3.0);

                                    // Row 2: Left Server IP / Place Metadata + Right Action Buttons (Zero Collision)
                                    ui.horizontal(|ui| {
                                        ui.add_space(22.0);
                                        let entry_ip_disp = crate::launcher::server_tracker::ServerTracker::format_server_ip_display(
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

                                        // Right-aligned buttons with explicit spacing so they never collide
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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

                                            ui.add_space(6.0);

                                            if let Some(pid) = entry.place_id.or(self.state.last_place_id) {
                                                let link = if let Some(ref jid) = entry.job_id {
                                                    format!(
                                                        "roblox://experiences/start?placeId={}&gameInstanceId={}",
                                                        pid, jid
                                                    )
                                                } else {
                                                    format!("roblox://experiences/start?placeId={}", pid)
                                                };
                                                if ui
                                                    .button(egui::RichText::new("Copy Link").size(11.0))
                                                    .on_hover_text("Copy direct roblox:// server join link to clipboard")
                                                    .clicked()
                                                {
                                                    copy_link_action = Some(link);
                                                }
                                                ui.add_space(6.0);
                                            }

                                            let play_btn = egui::Button::new(
                                                egui::RichText::new("[>] Play / Join Server")
                                                    .size(11.5)
                                                    .strong()
                                                    .color(egui::Color32::from_rgb(90, 235, 155)),
                                            );
                                            let hover_info = match (entry.place_id, &entry.job_id) {
                                                (Some(pid), Some(jid)) => format!(
                                                    "Click to launch Roblox directly into this server:\nExperience: {}\nPlace ID: {}\nJob ID: {}\nIP: {}",
                                                    game_title, pid, jid, entry_ip_disp
                                                ),
                                                (Some(pid), None) => format!(
                                                    "Click to launch Roblox into {} (Place ID: {}, Server IP: {})",
                                                    game_title, pid, entry_ip_disp
                                                ),
                                                _ => format!(
                                                    "Click to launch Roblox (LastPlaceId fallback for Server IP: {})",
                                                    entry_ip_disp
                                                ),
                                            };
                                            if ui.add(play_btn).on_hover_text(hover_info).clicked() {
                                                join_action = Some((
                                                    entry.place_id.or(self.state.last_place_id),
                                                    entry.job_id.clone().or_else(|| self.state.last_job_id.clone()),
                                                    entry.location.clone(),
                                                    key.clone(),
                                                    entry.timestamp,
                                                ));
                                            }
                                        });
                                    });
                                });
                        }
                    });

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

                if let Some(link) = copy_link_action {
                    ui.output_mut(|o| o.copied_text = link);
                    self.status_msg = Some(("Server join link copied to clipboard!".to_string(), false, Instant::now()));
                }

                if let Some((place_opt, job_opt, loc, entry_key, entry_ts)) = join_action {
                    let mut server_is_closed = false;
                    if let (Some(pid), Some(ref jid)) = (place_opt, &job_opt) {
                        if pid > 0 && !jid.is_empty() {
                            let api_closed = crate::launcher::server_tracker::ServerTracker::is_job_closed_on_roblox_api(
                                pid,
                                jid,
                                entry_ts,
                            );
                            if api_closed == Some(true)
                                || (now_secs.saturating_sub(entry_ts) >= 12 * 3600 && api_closed != Some(false))
                            {
                                server_is_closed = true;
                            }
                        }
                    }

                    if server_is_closed {
                        self.selected_server_history.remove(&entry_key);
                        if let Some(removed_entry) = self.state.remove_server_history_by_key(&entry_key) {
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
                                format!("Server in {} has ended and was automatically removed.", loc),
                                true,
                                now,
                            ));
                        }
                    } else if let Some(pid) = place_opt {
                        let direct_link = if let Some(jid) = job_opt {
                            format!("roblox://experiences/start?placeId={}&gameInstanceId={}", pid, jid)
                        } else {
                            format!("roblox://experiences/start?placeId={}", pid)
                        };
                        let current_exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("OxideStrap.exe"));
                        if std::process::Command::new(current_exe).arg(&direct_link).spawn().is_err() {
                            let _ = open::that(&direct_link);
                        }
                        self.cached_roblox_running = true;
                        self.status_msg = Some((format!("Joining server in {}...", loc), false, Instant::now()));
                    } else {
                        self.launch_roblox();
                        self.status_msg = Some((format!("Launching Roblox Client (Server {})...", loc), false, Instant::now()));
                    }
                }
            }
        });

        ui.add_space(16.0);
        ui.separator();
        ui.add_space(12.0);

        // Every action button shares one identical size (width, height and font) so the rows line up cleanly
        let action_btn_size = egui::vec2(236.0, 36.0);
        let action_font = 14.5_f32;
        ui.horizontal_wrapped(|ui| {
            let launch_btn = egui::Button::new(egui::RichText::new("Launch Roblox Client").size(action_font));
            if ui.add_sized(action_btn_size, launch_btn).clicked() {
                self.launch_roblox();
            }

            let studio_btn = egui::Button::new(egui::RichText::new("Launch Roblox Studio").size(action_font));
            if ui.add_sized(action_btn_size, studio_btn).on_hover_text("Launch Roblox Studio with pre-injected FastFlags").clicked() {
                self.launch_roblox_studio(None);
            }

            let open_place_btn = egui::Button::new(egui::RichText::new("Open Place in Studio...").size(action_font));
            if ui.add_sized(action_btn_size, open_place_btn).on_hover_text("Select a local Roblox place file (.rbxl / .rbxlx) to edit in Roblox Studio with FastFlags").clicked() {
                if let Some(place_file) = pick_place_file() {
                    self.launch_roblox_studio(Some(&place_file));
                }
            }

            let clean_btn = egui::Button::new(egui::RichText::new("Clean Roblox Cache & Logs").size(action_font));
            if ui.add_sized(action_btn_size, clean_btn).on_hover_text("Safely purge stale logs (>24h), texture/HTTP cache, and crash dumps without affecting settings or credentials").clicked() {
                let res = crate::launcher::cleaner::RobloxCleaner::clean(None);
                self.status_msg = Some((
                    format!("Cleaned {} across {} temporary cache and log files.", crate::launcher::cleaner::RobloxCleaner::format_bytes(res.bytes_freed), res.files_deleted),
                    false,
                    Instant::now(),
                ));
            }

            let kill_text = if self.cached_roblox_running {
                egui::RichText::new("Force Close Roblox").color(egui::Color32::from_rgb(255, 90, 90)).size(action_font)
            } else {
                egui::RichText::new("Kill Orphan Roblox Processes").size(action_font)
            };
            let kill_btn = egui::Button::new(kill_text);
            if ui.add_sized(action_btn_size, kill_btn).on_hover_text("Safely terminate all lingering, stuck, or orphan RobloxPlayerBeta and RobloxCrashHandler processes").clicked() {
                let killed = crate::launcher::process::kill_roblox_processes();
                if killed > 0 {
                    self.status_msg = Some((
                        format!("Terminated {} lingering Roblox process(es).", killed),
                        false,
                        Instant::now(),
                    ));
                } else {
                    self.status_msg = Some((
                        "No active or orphan Roblox processes found.".to_string(),
                        false,
                        Instant::now(),
                    ));
                }
                self.cached_roblox_running = false;
                self.cached_active_sessions.clear();
            }
        });

        self.render_profiles_and_migration_card(ui);
    }

    fn render_fastflags(&mut self, ui: &mut egui::Ui) {
        let prev_config = self.config.clone();
        let mut applied_one_click_boost = false;

        ui.heading("FastFlags & Graphics Tuning");
        ui.add_space(4.0);
        ui.label("Configure engine parameters for Roblox Player and Roblox Studio independently without memory injection.");
        ui.add_space(8.0);

        self.render_smart_fps_card(ui);
        ui.add_space(10.0);

        // --- Target Application Profile Switcher (Roblox Player vs Roblox Studio) ---
        egui::Frame::none()
            .fill(egui::Color32::from_rgb(18, 22, 34))
            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(44, 56, 82)))
            .rounding(7.0)
            .inner_margin(egui::Margin::symmetric(10.0, 8.0))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("FastFlags Profile Target:").strong().size(12.5));
                    ui.add_space(6.0);

                    let player_selected = !self.editing_studio_flags;
                    let player_btn = egui::Button::new(
                        egui::RichText::new("[Player] Roblox Player FastFlags (RobloxPlayerBeta.exe)")
                            .size(12.5)
                            .strong()
                            .color(if player_selected {
                                egui::Color32::from_rgb(0, 220, 255)
                            } else {
                                egui::Color32::from_rgb(175, 185, 205)
                            }),
                    )
                    .stroke(egui::Stroke::new(
                        if player_selected { 1.5_f32 } else { 1.0_f32 },
                        if player_selected {
                            egui::Color32::from_rgb(0, 200, 255)
                        } else {
                            egui::Color32::from_rgb(45, 52, 68)
                        },
                    ));
                    if ui.add(player_btn).clicked() {
                        self.switch_fastflags_profile_target(false);
                    }

                    let studio_selected = self.editing_studio_flags;
                    let studio_btn = egui::Button::new(
                        egui::RichText::new("[Studio] Roblox Studio FastFlags (Independent Profile)")
                            .size(12.5)
                            .strong()
                            .color(if studio_selected {
                                egui::Color32::from_rgb(255, 195, 85)
                            } else {
                                egui::Color32::from_rgb(175, 185, 205)
                            }),
                    )
                    .stroke(egui::Stroke::new(
                        if studio_selected { 1.5_f32 } else { 1.0_f32 },
                        if studio_selected {
                            egui::Color32::from_rgb(255, 180, 55)
                        } else {
                            egui::Color32::from_rgb(45, 52, 68)
                        },
                    ));
                    if ui.add(studio_btn).clicked() {
                        self.switch_fastflags_profile_target(true);
                    }
                });

                ui.add_space(4.0);
                if self.editing_studio_flags {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 205, 110),
                        "Editing Independent Roblox Studio FastFlags (studio_flags.json & Roblox Studio ClientAppSettings.json). Changes here apply ONLY to Roblox Studio and never alter your Roblox Player flags.",
                    );
                } else {
                    ui.colored_label(
                        egui::Color32::from_rgb(130, 205, 255),
                        "Editing Roblox Player FastFlags (RobloxPlayerBeta.exe ClientAppSettings.json). Changes here apply ONLY to Roblox Player.",
                    );
                }

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);

                // Quick Organization & Section Jump Bar
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("Quick Jump Sections:")
                            .strong()
                            .size(11.5)
                            .color(egui::Color32::from_rgb(175, 190, 215)),
                    );
                    if !self.editing_studio_flags {
                        if ui.small_button("[1. FPS & Refresh]").clicked() {
                            self.flags_collapse_visual_presets = false;
                            self.flags_pending_section_scroll = Some(1);
                        }
                        if ui.small_button("[2. Rendering & Lighting]").clicked() {
                            self.flags_collapse_visual_presets = false;
                            self.flags_pending_section_scroll = Some(2);
                        }
                        if ui.small_button("[3. Graphics & Textures]").clicked() {
                            self.flags_collapse_visual_presets = false;
                            self.flags_pending_section_scroll = Some(3);
                        }
                        if ui.small_button("[4. Network & Hit-Reg]").clicked() {
                            self.flags_collapse_visual_presets = false;
                            self.flags_pending_section_scroll = Some(4);
                        }
                        if ui.small_button("[5. UI & Avatar]").clicked() {
                            self.flags_collapse_visual_presets = false;
                            self.flags_pending_section_scroll = Some(5);
                        }
                    }
                    if ui
                        .button(
                            egui::RichText::new("[6. Jump to Live JSON Editor]")
                                .size(11.0)
                                .strong()
                                .color(egui::Color32::from_rgb(0, 215, 255)),
                        )
                        .clicked()
                    {
                        self.flags_pending_section_scroll = Some(6);
                    }

                    if !self.editing_studio_flags {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let collapse_label = if self.flags_collapse_visual_presets {
                                "[+] Expand Visual Preset Cards"
                            } else {
                                "[-] Collapse Visual Preset Cards"
                            };
                            if ui.small_button(collapse_label).clicked() {
                                self.flags_collapse_visual_presets = !self.flags_collapse_visual_presets;
                            }
                        });
                    }
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(
                        &mut self.config.auto_scroll_on_engine_boost,
                        "Auto-Scroll to Live Code Editor (1-Click Engine Boosts Only)",
                    )
                    .on_hover_text(
                        "When enabled (default), ONLY the Player-Favored 1-Click Roblox Engine Boosters scroll down to the Live Code Editor. Normal buttons, radio selections, and flags never force-scroll. Uncheck to disable auto-scrolling completely.",
                    );
                    ui.add_space(8.0);
                    if ui
                        .checkbox(
                            &mut self.config.highlight_updated_flags,
                            "Keep Updated Flags Highlighted Until Editor Focused",
                        )
                        .on_hover_text(
                            "Keeps newly clicked or modified FastFlags highlighted in the Live Code Editor without disappearing until you click/focus inside the editor or click Got It / Clear Highlight.",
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
                                "[{} Flag(s) Highlighted in Editor]",
                                self.flags_highlighted_keys.len()
                            ),
                        );
                        if ui
                            .small_button("Got It / Clear Highlight")
                            .on_hover_text("Dismiss the active flag highlights in the Live Code Editor")
                            .clicked()
                        {
                            self.clear_flags_highlight();
                        }
                    }
                });
            });

        ui.add_space(10.0);

        if self.editing_studio_flags {
            ui.group(|ui| {
                ui.label(
                    egui::RichText::new("Roblox Studio Dedicated FastFlag Presets (RobloxStudioBeta.exe)")
                        .strong()
                        .size(13.0)
                        .color(egui::Color32::from_rgb(255, 205, 100)),
                );
                ui.add_space(4.0);
                ui.label("One-click presets tailored for map building, scripting, and viewport rendering in Roblox Studio. Clicking any button below immediately adds the flag and keeps the modified line highlighted in the JSON editor until you focus it.");
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Uncap Studio FPS (9999)").clicked() {
                        self.insert_flag_preset("DFIntTaskSchedulerTargetFps", serde_json::json!(9999));
                        self.insert_flag_preset("FFlagTaskSchedulerLimitTargetFpsTo2402", serde_json::json!("False"));
                        self.insert_flag_preset("FFlagDebugGraphicsDisableDirect3D11", serde_json::json!("False"));
                    }
                    if ui.button("Studio 240 FPS").clicked() {
                        self.insert_flag_preset("DFIntTaskSchedulerTargetFps", serde_json::json!(240));
                        self.insert_flag_preset("FFlagTaskSchedulerLimitTargetFpsTo2402", serde_json::json!("False"));
                    }
                    if ui.button("Studio 165 FPS").clicked() {
                        self.insert_flag_preset("DFIntTaskSchedulerTargetFps", serde_json::json!(165));
                        self.insert_flag_preset("FFlagTaskSchedulerLimitTargetFpsTo2402", serde_json::json!("False"));
                    }
                    if ui.button("Studio 144 FPS").clicked() {
                        self.insert_flag_preset("DFIntTaskSchedulerTargetFps", serde_json::json!(144));
                        self.insert_flag_preset("FFlagTaskSchedulerLimitTargetFpsTo2402", serde_json::json!("False"));
                    }
                    if ui.button("Studio 60 FPS").clicked() {
                        self.insert_flag_preset("DFIntTaskSchedulerTargetFps", serde_json::json!(60));
                    }
                    if ui.button("Direct3D 11 Viewport").clicked() {
                        self.insert_flag_preset("FFlagDebugGraphicsPreferD3D11", serde_json::json!("True"));
                        self.insert_flag_preset("FFlagDebugGraphicsPreferVulkan", serde_json::json!("False"));
                    }
                    if ui.button("Vulkan Viewport").clicked() {
                        self.insert_flag_preset("FFlagDebugGraphicsPreferVulkan", serde_json::json!("True"));
                        self.insert_flag_preset("FFlagDebugGraphicsPreferD3D11", serde_json::json!("False"));
                    }
                    if ui.button("+ Fast GPU Light Baking").clicked() {
                        self.insert_flag_preset("FFlagFastGPULightBaking", serde_json::json!("True"));
                    }
                    if ui.button("+ Collision Hulls").clicked() {
                        self.insert_flag_preset("FFlagDebugDisplayUnthemedCollisionGeometry", serde_json::json!("True"));
                        self.insert_flag_preset("FFlagDebugPhysicsShowCollisionGeometry", serde_json::json!("True"));
                    }
                    if ui.button("+ Wireframe Viewport").clicked() {
                        self.insert_flag_preset("FFlagDebugRenderingSetWireframe", serde_json::json!("True"));
                    }
                    if ui.button("Clear Studio Overrides").clicked() {
                        self.reset_to_presets();
                        self.status_msg = Some(("Cleared custom Roblox Studio FastFlag overrides.".to_string(), false, Instant::now()));
                    }
                });
                ui.add_space(4.0);
                ui.weak("Roblox Player preset cards [Section 1..5] are hidden while editing Studio so Studio flags never modify Roblox Player flags.");
            });
            ui.add_space(10.0);
        }

        let mut fps_slider_drag_stopped = false;
        if !self.editing_studio_flags && !self.flags_collapse_visual_presets {
        let sec1_resp = ui.group(|ui| {
            ui.label(
                egui::RichText::new("[Section 1] Framerate Limiter & Display Refresh Rate (FPS)")
                    .strong()
                    .color(egui::Color32::from_rgb(0, 215, 255)),
            );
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

            ui.add_space(8.0);
            let target_fps_ref = &mut self.config.target_fps;
            let slider_resp = ui.add(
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
                .custom_parser(Self::parse_fps_slider_text)
                .text("Target FPS (0-500, rightmost = Uncapped)"),
            );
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
        });
        if self.flags_pending_section_scroll == Some(1) {
            ui.scroll_to_rect(sec1_resp.response.rect, Some(egui::Align::TOP));
            self.flags_pending_section_scroll = None;
        }

        ui.add_space(10.0);

        let sec2_resp = ui.group(|ui| {
            ui.label(
                egui::RichText::new("[Section 2] Graphics Rendering API & Lighting Engine")
                    .strong()
                    .color(egui::Color32::from_rgb(0, 215, 255)),
            );
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Graphics Rendering Backend:").size(12.0).strong());
            ui.radio_value(&mut self.config.rendering_api, RenderingApi::Automatic, "Automatic (Roblox Default)");
            ui.radio_value(&mut self.config.rendering_api, RenderingApi::Direct3D11, "Direct3D 11 (Recommended for Stability)");
            ui.radio_value(&mut self.config.rendering_api, RenderingApi::Direct3D10, "Direct3D 10 (Legacy Compatibility)");
            ui.radio_value(&mut self.config.rendering_api, RenderingApi::Vulkan, "Vulkan (High Throughput)")
                .on_hover_text("High peak throughput, but Roblox's Vulkan backend can stall white after long unfocus/minimize (OxideStrap watcher auto-recovers swapchains). Switch to Direct3D 11 for maximum stability.");
            if self.config.rendering_api == RenderingApi::Vulkan {
                ui.colored_label(
                    egui::Color32::from_rgb(245, 180, 60),
                    "Note: Vulkan can turn solid white after minimize/long unfocus; OxideStrap auto-recovers active windows, or switch to Direct3D 11 for best stability.",
                );
            }

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Lighting Engine Technology:").size(12.0).strong());
            ui.radio_value(&mut self.config.lighting_technology, LightingTech::Default, "Default (Experience defined)");
            ui.radio_value(&mut self.config.lighting_technology, LightingTech::FutureIsBright, "Future is Bright (Phase 3)");
            ui.radio_value(&mut self.config.lighting_technology, LightingTech::ShadowMap, "ShadowMap");
            ui.radio_value(&mut self.config.lighting_technology, LightingTech::Voxel, "Voxel (Legacy / Performance)");
        });
        if self.flags_pending_section_scroll == Some(2) {
            ui.scroll_to_rect(sec2_resp.response.rect, Some(egui::Align::TOP));
            self.flags_pending_section_scroll = None;
        }

        ui.add_space(10.0);

        let sec3_resp = ui.group(|ui| {
            ui.label(
                egui::RichText::new("[Section 3] Performance, Textures & Anti-Aliasing")
                    .strong()
                    .color(egui::Color32::from_rgb(0, 215, 255)),
            );
            ui.add_space(4.0);

            ui.label(egui::RichText::new("Texture Quality Override:").size(12.0).strong());
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut self.config.texture_quality, TextureQuality::Default, "Automatic / In-Game Slider");
                ui.radio_value(&mut self.config.texture_quality, TextureQuality::Low, "Low (Max FPS)");
                ui.radio_value(&mut self.config.texture_quality, TextureQuality::Medium, "Medium (Balanced)");
                ui.radio_value(&mut self.config.texture_quality, TextureQuality::High, "High (Ultra Detail)");
            });

            ui.add_space(6.0);
            ui.label(egui::RichText::new("MSAA Anti-Aliasing Quality:").size(12.0).strong());
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut self.config.msaa_antialiasing, MsaaLevel::Default, "Automatic");
                ui.radio_value(&mut self.config.msaa_antialiasing, MsaaLevel::Off, "Off (0x - Maximum FPS)");
                ui.radio_value(&mut self.config.msaa_antialiasing, MsaaLevel::X2, "2x MSAA");
                ui.radio_value(&mut self.config.msaa_antialiasing, MsaaLevel::X4, "4x MSAA");
            });

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.config.disable_post_fx, "Disable Post-Processing (Bloom / Blur / SunRays)")
                    .on_hover_text("Bypasses intensive post-processing shader passes for pure visual clarity and higher framerates");
                ui.add_space(12.0);
                ui.checkbox(&mut self.config.disable_terrain_grass, "Disable 3D Terrain Grass")
                    .on_hover_text("Removes procedural 3D grass geometry on terrain surfaces to boost framerate");
            });
        });
        if self.flags_pending_section_scroll == Some(3) {
            ui.scroll_to_rect(sec3_resp.response.rect, Some(egui::Align::TOP));
            self.flags_pending_section_scroll = None;
        }

        ui.add_space(10.0);

        let sec4_resp = ui.group(|ui| {
            ui.label(
                egui::RichText::new("[Section 4] Player-Favored Engine, Replication & Latency Tuning (1-Click)")
                    .strong()
                    .color(egui::Color32::from_rgb(0, 215, 255)),
            );
            ui.add_space(4.0);

            // Simple One-Click Player-Favored Engine & Network Boosters (100% Real Roblox C++ Engine Tweaks)
            egui::Frame::none()
                .fill(egui::Color32::from_rgb(16, 24, 38))
                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(38, 68, 105)))
                .rounding(6.0)
                .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                .show(ui, |ui| {
                    let active_boost = if self.editing_studio_flags {
                        self.player_flags_stash
                            .as_ref()
                            .and_then(|(txt, _, _)| FastFlagManager::detect_active_network_boost(txt))
                    } else {
                        FastFlagManager::detect_active_network_boost(&self.flags_editor_text)
                    }
                    .or_else(|| {
                        self.config
                            .active_network_boost
                            .as_deref()
                            .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key)
                    });

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new("Player-Favored 1-Click Roblox Engine & Response Boosters (Zero Fake Flags):")
                                .strong()
                                .size(12.0)
                                .color(egui::Color32::from_rgb(95, 215, 255)),
                        );
                        if let Some(profile) = active_boost {
                            let badge_label = match profile {
                                crate::fastflags::manager::NetworkBoostProfile::CompetitiveHitReg => {
                                    "Active: [Fast] Competitive Hit-Reg & Low Latency (18 Tweaks)"
                                }
                                crate::fastflags::manager::NetworkBoostProfile::MaxResponsiveness => {
                                    "Active: [Max] Max Responsiveness & Zero Delay (28 Tweaks)"
                                }
                                crate::fastflags::manager::NetworkBoostProfile::SmoothAntiJitter => {
                                    "Active: [Smooth] Smooth Anti-Jitter & Frame Pacing (16 Tweaks)"
                                }
                                crate::fastflags::manager::NetworkBoostProfile::VanillaDefault => {
                                    "Active: Vanilla Default"
                                }
                            };
                            ui.colored_label(
                                egui::Color32::from_rgb(80, 235, 145),
                                egui::RichText::new(format!("[{}]", badge_label)).size(11.0).strong(),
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
                        let is_comp = active_boost == Some(crate::fastflags::manager::NetworkBoostProfile::CompetitiveHitReg);
                        let comp_btn = egui::Button::new(
                            egui::RichText::new("[Fast] Competitive Hit-Reg & Low Latency (18 Engine Tweaks)")
                                .strong()
                                .color(if is_comp { egui::Color32::from_rgb(90, 240, 160) } else { egui::Color32::from_rgb(230, 240, 255) }),
                        );
                        if ui.add(comp_btn)
                            .on_hover_text("Applies 18 binary-verified Roblox C++ Engine tweaks: 60 Hz physics send, 10x physics & 5x RemoteEvent bandwidth ceiling, 1396 MTU, 10ms RakNet socket poll, fast NAK loss recovery, warm worker pool, and telemetry backoff. Preserves your Rendering API (Vulkan / D3D11) and full in-game Graphics Quality (1-10)!")
                            .clicked()
                        {
                            chosen_boost = Some(crate::fastflags::manager::NetworkBoostProfile::CompetitiveHitReg);
                        }

                        let is_max = active_boost == Some(crate::fastflags::manager::NetworkBoostProfile::MaxResponsiveness);
                        let max_btn = egui::Button::new(
                            egui::RichText::new("[Max] Max Responsiveness & Zero Delay (28 Engine Tweaks)")
                                .strong()
                                .color(if is_max { egui::Color32::from_rgb(0, 220, 255) } else { egui::Color32::from_rgb(230, 240, 255) }),
                        );
                        if ui.add(max_btn)
                            .on_hover_text("Applies 28 maximum-response Roblox C++ Engine tweaks: 60 Hz physics & DataSender tick, 20x sender bandwidth uplift, 1ms RakNet recvfrom & loop poll, 5ms NAK recovery, 512-slot resend ring, 8-thread parallel packet cache, zero packet backlog, warm scheduler threads, telemetry suppression, plus HighQoS P-core & 1.0ms timer. Strictly preserves Vulkan / D3D11 and 100% max in-game Graphics Quality!")
                            .clicked()
                        {
                            chosen_boost = Some(crate::fastflags::manager::NetworkBoostProfile::MaxResponsiveness);
                        }

                        let is_smooth = active_boost == Some(crate::fastflags::manager::NetworkBoostProfile::SmoothAntiJitter);
                        let smooth_btn = egui::Button::new(
                            egui::RichText::new("[Smooth] Smooth Anti-Jitter & Frame Pacing (16 Engine Tweaks)")
                                .strong()
                                .color(if is_smooth { egui::Color32::from_rgb(255, 210, 95) } else { egui::Color32::from_rgb(230, 240, 255) }),
                        );
                        if ui.add(smooth_btn)
                            .on_hover_text("Applies 16 anti-stutter & Wi-Fi stabilization Roblox C++ Engine tweaks: 1000 MB replication stream buffer, 15-step packet burst absorption, 50% healthy packet cushion, and RakNet clock-drift lock. Preserves your Rendering API (Vulkan / D3D11) and full in-game Graphics Quality!")
                            .clicked()
                        {
                            chosen_boost = Some(crate::fastflags::manager::NetworkBoostProfile::SmoothAntiJitter);
                        }

                        if ui.button("[Reset] Reset to Vanilla Engine")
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
                                self.flags_editor_text = updated_json;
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
                                // GlobalBasicSettings_13.xml, and config.json so closing OxideStrap never loses it.
                                let preserved_config = self.config.clone();
                                if let Ok((_, target_path)) = self.save_active_editor_flags() {
                                    self.config = preserved_config;
                                    self.flags_disk_path = Some(target_path);
                                    self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                                }
                                let active_opt = profile
                                    .as_config_key()
                                    .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key);
                                let _ = FastFlagManager::apply_engine_xml_boost_profile(self.config.target_fps, active_opt);
                                let _ = self.config.save();
                                self.last_saved_config = self.config.clone();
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

            ui.add_space(8.0);
            ui.label(egui::RichText::new("Advanced Manual Engine & Replication Overrides:").size(12.0).strong());
            ui.label(egui::RichText::new("Physics Send Tick Rate (DFIntS2PhysicsSenderRate):").size(11.5).strong());
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut self.config.physics_send_rate, PhysicsSendRate::Default, "Automatic (Dynamic 20-60 Hz)");
                ui.radio_value(&mut self.config.physics_send_rate, PhysicsSendRate::Hz30, "30 Hz (Conserve Bandwidth)");
                ui.radio_value(&mut self.config.physics_send_rate, PhysicsSendRate::Hz60, "60 Hz (Ultra-Responsive)");
            });

            ui.add_space(6.0);
            ui.label(egui::RichText::new("Replication Update Delay & Packet Coalescing (DFIntMaxAcceptableUpdateDelay):").size(11.5).strong());
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut self.config.network_prediction_mode, NetworkPredictionMode::Default, "Default (Engine Adaptive)");
                ui.radio_value(&mut self.config.network_prediction_mode, NetworkPredictionMode::LowLatency, "Ultra-Low Delay (1-Tick / 1ms Coalesce)");
                ui.radio_value(&mut self.config.network_prediction_mode, NetworkPredictionMode::HighSmoothing, "Anti-Jitter Buffer (8-Tick / 4ms Coalesce)");
            });

            ui.add_space(6.0);
            ui.checkbox(&mut self.config.high_throughput_packets, "High-Throughput Replication Stream Buffer (1000 MB Queue Cutoff)")
                .on_hover_text("Sets DFIntLargePacketQueueSizeCutoffMB=1000 to prevent packet drops or stalls during heavy map/asset replication bursts");
        });
        if self.flags_pending_section_scroll == Some(4) {
            ui.scroll_to_rect(sec4_resp.response.rect, Some(egui::Align::TOP));
            self.flags_pending_section_scroll = None;
        }

        ui.add_space(10.0);

        let sec5_resp = ui.group(|ui| {
            ui.label(
                egui::RichText::new("[Section 5] Interface & Avatar Tuning")
                    .strong()
                    .color(egui::Color32::from_rgb(0, 215, 255)),
            );
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("In-Game Menu Style:").size(12.0).strong());
                ui.label(egui::RichText::new("(Roblox Enforces Chrome UI)").size(11.0).color(egui::Color32::from_rgb(220, 160, 40)))
                    .on_hover_text("Roblox permanently removed the legacy 2020 menu codebase from the client binary in 2024. This FastFlag writes to ClientAppSettings.json, but modern Roblox ignores it and forces Chrome UI.");
            });
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut self.config.menu_style, MenuStyle::Default, "Modern Chrome UI (Default)");
                ui.radio_value(&mut self.config.menu_style, MenuStyle::Classic2020, "Classic 2020 Clean Topbar & Menu");
            });

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.config.classic_bubble_chat, "Classic 2015-2020 Bubble Chat")
                    .on_hover_text("Writes FFlagEnableBubbleChatFromChatService. Note: Experiences using TextChatService ignore this setting, as modern chat is governed server-side.");
                ui.add_space(12.0);
                ui.checkbox(&mut self.config.disable_facial_animation, "Disable Dynamic Head & Face Animations")
                    .on_hover_text("Freezes facial animations, clamps FACS LOD distance to 0, and sets DFFlagEnableDynamicHeadByDefault to False. Note: To replace the 3D head mesh with a 2D decal, equip a Classic Head in the Avatar Editor.");
            });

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
        } // end if !self.flags_collapse_visual_presets

        // Detect live preset modifications and update editor text in real time (for Roblox Player profile)
        if !applied_one_click_boost && !self.editing_studio_flags && (self.config != prev_config || fps_slider_drag_stopped) {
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

        ui.add_space(16.0);
        ui.separator();
        ui.add_space(10.0);

        // --- Live FastFlags Code Editor Section ---
        let editor_header_resp = ui.horizontal(|ui| {
            ui.heading("[Section 6] Live FastFlags Code Editor");
            let target_badge = if self.editing_studio_flags {
                "(Roblox Studio - studio_flags.json & Studio ClientAppSettings.json)"
            } else {
                "(Roblox Player - ClientAppSettings.json)"
            };
            let target_color = if self.editing_studio_flags {
                egui::Color32::from_rgb(255, 200, 85)
            } else {
                egui::Color32::from_rgb(0, 210, 255)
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
            egui::RichText::new("Directly inspects and modifies ClientAppSettings.json.Format JSON automatically groups your flags into FPS, Network, Graphics, Lighting, Interface, and Custom sections while keeping 100% valid JSON for Roblox.")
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

        // Validation & Syntax Status Banner
        let is_modified = self.flags_editor_text != self.flags_editor_last_clean_text;
        let validation_result = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&self.flags_editor_text);

        match &validation_result {
            Ok(map) => {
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
                ui.colored_label(
                    egui::Color32::from_rgb(255, 80, 80),
                    format!("JSON Syntax Error: {}", e),
                );
            }
        }

        ui.add_space(6.0);

        // Crash Doctor Diagnostic Analyzer
        let diag = crate::launcher::crash_doctor::CrashDoctor::diagnose(&self.config, Some(&self.flags_editor_text));
        if !diag.is_healthy {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("[!] Crash Doctor Alert:").strong().color(egui::Color32::from_rgb(255, 90, 90)));
                    ui.colored_label(egui::Color32::from_rgb(255, 175, 75), format!("{} issue(s) detected that may cause Roblox crashes", diag.issues.len()));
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

            if ui.button("Format & Organize JSON").on_hover_text("Organize all flags into clean categorized sections (FPS, Network, Graphics, Lighting, UI, Debug/Custom) while keeping 100% valid JSON").clicked() {
                if let Ok(formatted) = FastFlagManager::format_json(&self.flags_editor_text) {
                    self.flags_editor_text = formatted;
                    self.flags_syntax_error = None;
                    let sections = FastFlagManager::count_flags_by_section(&self.flags_editor_text);
                    let first_keys: Vec<String> = sections.iter().map(|(_, _, k)| k.clone()).collect();
                    self.trigger_flags_highlight(first_keys, false);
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

            if ui.button("Import JSON File").on_hover_text("Append flags from an external ClientAppSettings.json file").clicked() {
                if let Some(path) = pick_json_file() {
                    self.import_and_append_file(&path);
                }
            }

            if ui.button("Reload from Disk").clicked() {
                let (loaded_text, loaded_path) = if self.editing_studio_flags {
                    FastFlagManager::get_live_studio_flags_json(&self.config, None)
                } else {
                    FastFlagManager::get_live_flags_json(&self.config, None)
                };
                self.flags_editor_text = loaded_text;
                self.flags_editor_last_clean_text = self.flags_editor_text.clone();
                self.flags_disk_last_modified = loaded_path.as_ref().and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
                self.flags_disk_path = loaded_path;
                self.flags_syntax_error = None;
                if !self.editing_studio_flags {
                    if let Ok(parsed) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&self.flags_editor_text) {
                        FastFlagManager::sync_config_from_flags_map(&parsed, &mut self.config);
                    }
                }
                self.status_msg = Some(("Reloaded flags from disk.".to_string(), false, Instant::now()));
            }

            if ui.button("Reset to Presets").clicked() {
                self.reset_to_presets();
                self.status_msg = Some(("Reset editor to current UI presets.".to_string(), false, Instant::now()));
            }
        });

        ui.add_space(6.0);

        // Alt Multi-Line Selection Action Bar
        if let (Some(s), Some(e)) = (self.flags_alt_sel_start, self.flags_alt_sel_end) {
            let sel_min = s.min(e);
            let sel_max = s.max(e);
            let count = sel_max - sel_min + 1;
            ui.horizontal(|ui| {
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

        // Quick Preset Flag Chips (Performance & Faster Loading)
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Quick Presets:").size(11.0).weak());

            if ui.small_button("+ FPS Counter").on_hover_text("Enables built-in debug FPS overlay").clicked() {
                self.insert_flag_preset("FFlagDebugDisplayFPS", serde_json::json!("True"));
            }
            if ui.small_button("+ Disable PostFX").on_hover_text("Disables post-processing effects for maximum framerate and faster load").clicked() {
                self.insert_flag_preset("FFlagDisablePostFx", serde_json::json!("True"));
            }
            if ui.small_button("+ Fast GPU Light Baking").on_hover_text("Enables GPU acceleration for faster in-game light baking").clicked() {
                self.insert_flag_preset("FFlagFastGPULightBaking", serde_json::json!("True"));
            }
            if ui.small_button("+ Disable Bloom").on_hover_text("Disables bloom shader passes for faster rendering and scene load").clicked() {
                self.insert_flag_preset("FFlagDisableBloom", serde_json::json!("True"));
            }
            if ui.small_button("+ High Quality Textures").on_hover_text("Forces high-resolution texture map scaling").clicked() {
                self.insert_flag_preset("DFFlagTextureQualityOverrideEnabled", serde_json::json!("True"));
                self.insert_flag_preset("DFIntTextureQualityOverride", serde_json::json!(3));
            }
            if ui.small_button("+ Disable Shadows").on_hover_text("Completely removes dynamic lighting shadows for performance").clicked() {
                self.insert_flag_preset("FIntRenderShadowIntensity", serde_json::json!(0));
            }
            if ui.small_button("+ Disable DPI Scale").on_hover_text("Prevents DPI re-scaling overhead on startup").clicked() {
                self.insert_flag_preset("DFFlagDisableDPIScale", serde_json::json!("True"));
            }
            if ui.small_button("+ Alt-Enter Borderless").on_hover_text("Optimizes Alt+Enter fullscreen handling").clicked() {
                self.insert_flag_preset("FFlagHandleAltEnterFullscreenManually", serde_json::json!("False"));
            }
        });

        ui.add_space(3.0);

        // Engineering & Scripter Presets (Collision Geometry, Wireframe, Microprofiler 1338, Mesh LOD, Gray Sky)
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Engineering Presets:").size(11.0).color(egui::Color32::from_rgb(0, 210, 255)));

            if ui.small_button("+ Collision Geometry").on_hover_text("Visualizes collision hulls, physical collision geometry, and contact manifold points").clicked() {
                self.insert_flag_preset("FFlagDebugDisplayUnthemedCollisionGeometry", serde_json::json!("True"));
                self.insert_flag_preset("FFlagDebugPhysicsShowCollisionGeometry", serde_json::json!("True"));
                self.insert_flag_preset("FFlagDebugPhysicsShowContactPoints", serde_json::json!("True"));
            }
            if ui.small_button("+ Wireframe Mode").on_hover_text("Forces rasterizer into wireframe fill mode to inspect polygon density").clicked() {
                self.insert_flag_preset("FFlagDebugRenderingSetWireframe", serde_json::json!("True"));
            }
            if ui.small_button("+ Microprofiler (1338)").on_hover_text("Enables internal microprofiler web server at http://localhost:1338").clicked() {
                self.insert_flag_preset("FIntMicroprofilerWebServerPort", serde_json::json!("1338"));
                self.insert_flag_preset("DFFlagDebugEnableMicroProfilerWebServer", serde_json::json!("True"));
                self.insert_flag_preset("FFlagDebugEnableMicroProfilerWebServer", serde_json::json!("True"));
            }
            if ui.small_button("+ Mesh LOD").on_hover_text("Colorizes mesh parts according to their current Level-Of-Detail tier").clicked() {
                self.insert_flag_preset("FFlagDebugShowMeshLod", serde_json::json!("True"));
            }
            if ui.small_button("+ Gray Studio Sky").on_hover_text("Replaces skybox with neutral 50% gray field for PBR and lighting calibration").clicked() {
                self.insert_flag_preset("FFlagDebugSkyGray", serde_json::json!("True"));
            }
        });

        ui.add_space(6.0);

        // FastFlag Library & Autocompletion Section
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("FastFlag Library & Autocomplete:").strong().size(11.5));
            ui.add(
                egui::TextEdit::singleline(&mut self.flags_editor_search)
                    .hint_text("Search all available flags (e.g. Vulkan, FPS, Texture, Bloom)...")
                    .desired_width(260.0),
            );
            if !self.flags_editor_search.is_empty() && ui.small_button("Clear").clicked() {
                self.flags_editor_search.clear();
            }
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
        if self.show_catalog_library || !self.flags_editor_search.trim().is_empty() {
            let flags_guard = self.online_flags.read().ok();
            let flags = flags_guard.as_deref().map(|v| v.as_slice()).unwrap_or(&[]);

            self.flags_filter_state.update_if_needed(
                flags,
                &self.flags_editor_search,
                self.flags_selected_category,
                self.flags_selected_scope,
            );

            let total_matches = self.flags_filter_state.matching_indices.len();
            let header_title = format!("Catalog of All Available FastFlags (Showing {} of {} Flags)", total_matches, flags.len());

            egui::CollapsingHeader::new(header_title)
                .default_open(true)
                .show(ui, |ui| {
                    let row_height = 24.0;
                    egui::ScrollArea::vertical()
                        .max_height(240.0)
                        .auto_shrink([false; 2])
                        .show_rows(ui, row_height, total_matches, |ui, row_range| {
                            for row_idx in row_range {
                                if let Some(&flag_idx) = self.flags_filter_state.matching_indices.get(row_idx) {
                                    if let Some(flag) = flags.get(flag_idx) {
                                        ui.horizontal(|ui| {
                                            ui.label(egui::RichText::new(&flag.name).color(crate::ui::highlighter::OneDarkPro::KEY).strong());
                                            ui.colored_label(egui::Color32::from_rgb(86, 182, 194), format!("[{}]", flag.flag_type));
                                            let scope_color = match flag.scope {
                                                crate::fastflags::catalog::FlagScope::Player => egui::Color32::from_rgb(97, 175, 239),
                                                crate::fastflags::catalog::FlagScope::Studio => egui::Color32::from_rgb(224, 108, 117),
                                                crate::fastflags::catalog::FlagScope::Shared => egui::Color32::from_rgb(152, 195, 121),
                                            };
                                            ui.colored_label(scope_color, format!("[{}]", flag.scope.as_str()));
                                            ui.label(egui::RichText::new(&flag.description).size(11.0).weak());
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if ui.small_button("+ Add Flag").clicked() {
                                                    flag_to_add = Some((flag.name.clone(), flag.parsed_default()));
                                                }
                                            });
                                        });
                                        ui.separator();
                                    }
                                }
                            }
                        });
                });
            ui.add_space(4.0);
        }

        if let Some((name, val)) = flag_to_add {
            self.append_flag_to_editor(&name, val);
        }

        // Active Caret Token Detection for Floating Autocomplete
        let current_primary_cursor = self.flags_last_primary_cursor.unwrap_or(0);
        let autocomplete_context = if self.multi_cursors.is_empty() {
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

        let editor_id = self.flags_editor_id.unwrap_or_else(|| egui::Id::new("flags_main_code_editor"));
        let editor_has_focus = self.flags_editor_id.map_or_else(
            || ui.ctx().memory(|m| m.has_focus(editor_id)),
            |id| ui.ctx().memory(|m| m.has_focus(id)),
        );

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
            self.flags_editor_text = format!("{}\n  {}", prefix, suffix);
            let new_pos = pos + 3;
            self.flags_last_primary_cursor = Some(new_pos);
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), editor_id).unwrap_or_default();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(new_pos))));
            state.store(ui.ctx(), editor_id);
            self.autocomplete_dismissed_token = None;

            let stripped_enter = FastFlagManager::strip_json_comments(&self.flags_editor_text);
            if let Ok(map) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&stripped_enter) {
                self.flags_syntax_error = None;
                FastFlagManager::sync_config_from_flags_map(&map, &mut self.config);
            } else if let Err(e) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&stripped_enter) {
                self.flags_syntax_error = Some(e.to_string());
            }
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
                self.sync_and_autosave_live_editor();
            }
        }

        // Organized JSON Section Breakdown Bar (Click any section pill to highlight & jump to those flags)
        self.ensure_flags_metadata_cache();
        let total_organized_flags: usize = self.flags_cached_section_counts.iter().map(|(_, c, _)| *c).sum();
        if total_organized_flags > 0 {
            let mut section_to_focus: Option<crate::fastflags::manager::FlagSection> = None;
            egui::Frame::none()
                .fill(egui::Color32::from_rgb(20, 24, 34))
                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(45, 56, 78)))
                .rounding(egui::Rounding::same(5.0))
                .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                .show(ui, |ui| {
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

            let audit = FastFlagManager::audit_flags_allowlist(&self.flags_editor_text, self.editing_studio_flags);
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

        // Dropped files handling (Drag & Drop .json files)
        let dropped_files = ui.ctx().input(|i| i.raw.dropped_files.clone());
        for dropped in dropped_files {
            if let Some(path) = dropped.path {
                if path.extension().map_or(false, |ext| ext == "json") {
                    self.import_and_append_file(&path);
                }
            }
        }

        // Real-time live validation & auto-save on modification
        if editor_response.changed() {
            self.autocomplete_click_suppressed = false;
            self.sync_and_autosave_live_editor();
        }
    }

    fn render_developer_console(&mut self, ui: &mut egui::Ui) {
        ui.heading("Developer Console (Live Output & Logs)");
        ui.add_space(4.0);

        let active_log = self.log_mirror.active_file();
        let source_type = self.log_mirror.active_source_type();
        let current_target_filter = self.log_mirror.get_target_filter();
        let total_buffered = self.log_mirror.len();
        let is_paused = self.log_mirror.is_paused();

        // 1. Target Process Selector Bar (Eliminates any confusion between Roblox Player Beta & Roblox Studio)
        egui::Frame::none()
            .fill(egui::Color32::from_rgb(19, 23, 33))
            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(45, 55, 78)))
            .rounding(egui::Rounding::same(6.0))
            .inner_margin(egui::Margin::symmetric(10.0, 7.0))
            .show(ui, |ui| {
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
                        ui.colored_label(egui::Color32::from_rgb(255, 185, 55), "[||] Stream Paused");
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

        // Control Toolbar
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Filter:").strong());

            let is_all_level = self.dev_console_level_filter.is_none() && self.dev_console_channel_filter.is_none();
            if ui.selectable_label(is_all_level, "All").clicked() {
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

            let is_info = self.dev_console_level_filter == Some(crate::launcher::log_watcher::LogLevel::Info)
                && self.dev_console_channel_filter.is_none();
            if ui
                .selectable_label(is_info, "Info")
                .on_hover_text("Engine & software info logs (excludes in-game Luau [Output])")
                .clicked()
            {
                self.dev_console_channel_filter = None;
                self.dev_console_level_filter = if is_info { None } else { Some(crate::launcher::log_watcher::LogLevel::Info) };
            }

            let is_warn = self.dev_console_level_filter == Some(crate::launcher::log_watcher::LogLevel::Warning)
                && self.dev_console_channel_filter.is_none();
            if ui
                .selectable_label(is_warn, "Warnings")
                .on_hover_text("Engine & software warning logs (excludes in-game Luau [Output])")
                .clicked()
            {
                self.dev_console_channel_filter = None;
                self.dev_console_level_filter = if is_warn { None } else { Some(crate::launcher::log_watcher::LogLevel::Warning) };
            }

            let is_err = self.dev_console_level_filter == Some(crate::launcher::log_watcher::LogLevel::Error)
                && self.dev_console_channel_filter.is_none();
            if ui
                .selectable_label(is_err, "Errors")
                .on_hover_text("Engine & software error logs (excludes in-game Luau [Output])")
                .clicked()
            {
                self.dev_console_channel_filter = None;
                self.dev_console_level_filter = if is_err { None } else { Some(crate::launcher::log_watcher::LogLevel::Error) };
            }

            ui.separator();

            ui.add(
                egui::TextEdit::singleline(&mut self.dev_console_search)
                    .hint_text("Search messages or channels...")
                    .desired_width(170.0),
            );
            if !self.dev_console_search.is_empty() && ui.small_button("Clear").clicked() {
                self.dev_console_search.clear();
            }

            ui.separator();

            ui.checkbox(&mut self.dev_console_auto_scroll, "Auto-Scroll");

            if is_paused {
                if ui.button("[>] Resume").on_hover_text("Resume live log stream").clicked() {
                    self.log_mirror.resume();
                }
            } else if ui.button("[||] Pause").on_hover_text("Temporarily freeze log stream").clicked() {
                self.log_mirror.pause();
            }

            if ui.button("Clear View").on_hover_text("Empty the current log buffer").clicked() {
                self.log_mirror.clear();
            }

            let current_gen = self.log_mirror.generation();
            if self.dev_console_cached_gen != current_gen
                || self.dev_console_cached_search != self.dev_console_search
                || self.dev_console_cached_level != self.dev_console_level_filter
                || self.dev_console_cached_channel != self.dev_console_channel_filter
            {
                let exclude_luau = self.dev_console_level_filter.is_some()
                    && self.dev_console_channel_filter.is_none();
                self.dev_console_cached_entries = self.log_mirror.filter_entries_with_options(
                    &self.dev_console_search,
                    self.dev_console_level_filter,
                    self.dev_console_channel_filter.as_deref(),
                    exclude_luau,
                    true,
                );
                self.dev_console_cached_gen = current_gen;
                self.dev_console_cached_search = self.dev_console_search.clone();
                self.dev_console_cached_level = self.dev_console_level_filter;
                self.dev_console_cached_channel = self.dev_console_channel_filter.clone();
            }

            if ui.button("Copy to Clipboard").on_hover_text("Copy currently filtered log lines to clipboard").clicked() {
                let text: String = self.dev_console_cached_entries.iter().map(|e| e.format_display()).collect::<Vec<_>>().join("\n");
                let count = self.dev_console_cached_entries.len();
                ui.output_mut(|o| o.copied_text = text);
                self.status_msg = Some((format!("Copied {} log entries to clipboard!", count), false, Instant::now()));
            }

            if ui.button("Open Logs Folder").on_hover_text("Open %LocalAppData%\\Roblox\\logs in File Explorer").clicked() {
                let _ = open::that(crate::config::Paths::roblox_logs_dir());
            }
        });

        ui.add_space(6.0);

        // Virtualized Terminal Log View Box (renders only visible viewport rows instead of 2,000+ rows per frame)
        egui::Frame::none()
            .fill(egui::Color32::from_rgb(12, 14, 20))
            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(34, 38, 50)))
            .rounding(6.0)
            .inner_margin(8.0)
            .show(ui, |ui| {
                let scroll = egui::ScrollArea::vertical()
                    .stick_to_bottom(self.dev_console_auto_scroll)
                    .max_height(ui.available_height().max(200.0))
                    .auto_shrink([false, false]);

                let total_rows = self.dev_console_cached_entries.len();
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
                } else {
                    let row_height = 18.0_f32;
                    scroll.show_rows(ui, row_height, total_rows, |ui, row_range| {
                        for row_idx in row_range {
                            if let Some(entry) = self.dev_console_cached_entries.get(row_idx) {
                                ui.horizontal(|ui| {
                                    ui.set_height(row_height);
                                    if !entry.timestamp.is_empty() {
                                        let time_display = if entry.timestamp.len() >= 19 && entry.timestamp.contains('T') {
                                            &entry.timestamp[11..19]
                                        } else {
                                            &entry.timestamp
                                        };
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
                                    ui.colored_label(chan_color, egui::RichText::new(&entry.channel).size(10.5).monospace());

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
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(&entry.message).color(msg_color).monospace())
                                            .truncate(),
                                    )
                                    .on_hover_text(&entry.raw);
                                });
                            }
                        }
                    });
                }
            });
    }

    fn render_mods(&mut self, ui: &mut egui::Ui) {
        let prev_font_theme = self.config.font_theme.clone();
        let prev_custom_path = self.config.custom_font_path.clone();
        let prev_sound_theme = self.config.sound_theme.clone();
        let prev_sound_path = self.config.custom_sound_path.clone();

        ui.heading("Mods & Asset Customization");
        ui.add_space(6.0);
        ui.label("Safely override local client audio, fonts, and graphics before launch.");
        ui.add_space(12.0);

        // --- Custom In-Game Font Theme Section ---
        ui.group(|ui| {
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
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Selected Font Path:").size(11.0).strong());
                        ui.monospace(egui::RichText::new(path).size(10.5).color(egui::Color32::from_rgb(0, 210, 255)));
                    });
                } else {
                    ui.colored_label(egui::Color32::YELLOW, "[!] Please click 'Browse Custom Font File' above to select a .ttf or .otf font.");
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

            ui.horizontal(|ui| {
                let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.5, status_color);
                ui.colored_label(
                    status_color,
                    egui::RichText::new(status_label).strong().size(12.5),
                );
            });

            ui.add_space(4.0);
            ui.group(|ui| {
                ui.horizontal(|ui| {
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
                ui.add_space(3.0);
                ui.label(
                    egui::RichText::new("The quick brown fox jumps over the lazy dog (1234567890)")
                        .font(crate::ui::style::StyleManager::preview_font(13.5))
                        .color(egui::Color32::from_rgb(230, 235, 245)),
                );
            });
        });

        // Detect font theme change and apply immediately to installed client
        if self.config.font_theme != prev_font_theme || self.config.custom_font_path != prev_custom_path {
            let _ = self.config.save();
            self.last_saved_config = self.config.clone();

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
        ui.group(|ui| {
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

            // Custom sound file picker and reset controls
            ui.horizontal_wrapped(|ui| {
                let browse_btn = egui::Button::new("Browse Custom Sound File (.ogg / .mp3 / .wav)...");
                if ui.add(browse_btn).clicked() {
                    if let Some(sound_path) = pick_sound_file() {
                        let path_str = sound_path.to_string_lossy().to_string();
                        self.config.custom_sound_path = Some(path_str);
                        self.config.sound_theme = SoundTheme::Custom;
                    }
                }

                if self.config.sound_theme != SoundTheme::Default {
                    if ui.button("Reset to Default Sound").clicked() {
                        self.config.sound_theme = SoundTheme::Default;
                        self.config.custom_sound_path = None;
                    }
                }
            });

            if self.config.sound_theme == SoundTheme::Custom {
                if let Some(ref path) = self.config.custom_sound_path {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Selected Audio Path:").size(11.0).strong());
                        ui.monospace(egui::RichText::new(path).size(10.5).color(egui::Color32::from_rgb(0, 210, 255)));
                    });
                } else {
                    ui.colored_label(egui::Color32::YELLOW, "[!] Please click 'Browse Custom Sound File' above to select an audio file.");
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

            ui.horizontal(|ui| {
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
            let _ = self.config.save();
            self.last_saved_config = self.config.clone();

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

        ui.add_space(14.0);

        // --- Custom Mod Directory Section ---
        ui.group(|ui| {
            ui.label(egui::RichText::new("Custom Mod Directory").strong().size(13.0));
            ui.add_space(4.0);
            ui.label("Drop custom textures, fonts, sounds, or cursors into the OxideStrap mods folder to have them automatically mirrored into Roblox on launch.");
            ui.add_space(8.0);

            if ui.button("Open Mods Folder").clicked() {
                if let Err(e) = AssetModManager::open_mods_folder() {
                    self.status_msg = Some((e, true, Instant::now()));
                }
            }
            ui.add_space(8.0);
            ui.label(egui::RichText::new("Note: Custom fonts selected above are automatically managed and restored without manual file copying.").size(11.0).weak());
        });

        self.render_mods_extra_panels(ui);
    }

    fn render_integrations(&mut self, ui: &mut egui::Ui) {
        ui.heading("Integrations & System Tweaks");
        ui.add_space(12.0);

        ui.checkbox(&mut self.config.enable_discord_rpc, "Enable Discord Rich Presence");
        ui.label(egui::RichText::new("Automatically connects to Discord to display your active experience, Place ID, and playtime with zero setup required.").weak());

        ui.add_space(8.0);
        ui.group(|ui| {
            let (status_text, status_color) = if !self.config.enable_discord_rpc {
                ("Disabled", egui::Color32::from_rgb(160, 165, 180))
            } else {
                let pipe_active = self.cached_discord_pipe_available;
                if pipe_active && self.cached_roblox_running {
                    ("Connected to Discord (Active Game Presence)", egui::Color32::from_rgb(80, 230, 140))
                } else if pipe_active {
                    ("Discord Detected (Standby | Waiting for Roblox launch)", egui::Color32::from_rgb(0, 210, 255))
                } else {
                    ("Discord Not Detected (Waiting for Discord to open...)", egui::Color32::from_rgb(255, 195, 75))
                }
            };

            ui.horizontal(|ui| {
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
            ui.collapsing("Advanced Developer Override (Optional)", |ui| {
                ui.label(egui::RichText::new("Only required if you registered your own custom Discord Developer application:").size(10.5).weak());
                ui.horizontal(|ui| {
                    ui.label("Client ID:");
                    ui.add(egui::TextEdit::singleline(&mut self.config.discord_client_id).desired_width(180.0));
                    if ui.button("Reset Default").clicked() {
                        self.config.discord_client_id = crate::rpc::discord::DiscordRpc::DEFAULT_CLIENT_ID.to_string();
                    }
                });
            });
        });

        ui.add_space(14.0);
        egui::Frame::group(ui.style())
            .fill(egui::Color32::from_rgb(16, 22, 34))
            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(42, 74, 110)))
            .rounding(egui::Rounding::same(6.0))
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new("Game Server Join Notifications")
                        .size(13.5)
                        .strong()
                        .color(egui::Color32::from_rgb(0, 215, 255)),
                );
                ui.add_space(4.0);

                let mut notif_changed = false;
                if ui
                    .checkbox(
                        &mut self.config.enable_server_notification,
                        egui::RichText::new("Enable Game Server Location & Ping Notifications").strong(),
                    )
                    .changed()
                {
                    notif_changed = true;
                }
                ui.label(
                    egui::RichText::new(
                        "Alerts you with Server Country, Region/City, IP, and live Ping (ms) whenever you join a game server.",
                    )
                    .size(11.0)
                    .weak(),
                );

                ui.add_space(6.0);
                ui.add_enabled_ui(self.config.enable_server_notification, |ui| {
                    if ui
                        .checkbox(
                            &mut self.config.server_notify_windows_toast,
                            "Show Windows System Notification (Native OS Toast / Action Center)",
                        )
                        .changed()
                    {
                        notif_changed = true;
                    }
                    ui.label(
                        egui::RichText::new(
                            "Sends a standard Windows 10/11 desktop notification with the OxideStrap icon.",
                        )
                        .size(10.5)
                        .weak(),
                    );

                    ui.add_space(4.0);
                    if ui
                        .checkbox(
                            &mut self.config.server_notify_top_right_overlay,
                            "Show Custom Top-Right Screen Notification (Fullscreen HUD Overlay)",
                        )
                        .changed()
                    {
                        notif_changed = true;
                    }
                    ui.label(
                        egui::RichText::new(
                            "Renders OxideStrap's click-through, non-focus-stealing banner in the top-right corner of your screen (works over Fullscreen Roblox & Focus Assist).",
                        )
                        .size(10.5)
                        .weak(),
                    );
                    ui.add_space(4.0);
                    if ui
                        .checkbox(
                            &mut self.config.hide_server_ip,
                            "Streamer / Privacy Mode: Mask Public Server IP Address",
                        )
                        .on_hover_text(
                            "Hides the public server IPv4 in Windows Toast alerts, Fullscreen HUD Overlays, Dashboard, and Recent Game Servers while keeping region and live ping visible.",
                        )
                        .changed()
                    {
                        notif_changed = true;
                    }
                });

                if notif_changed {
                    let _ = self.config.save();
                    self.last_saved_config = self.config.clone();
                }

                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    let sample_ip = crate::launcher::server_tracker::ServerTracker::format_server_ip_display(
                        "128.116.63.1",
                        self.config.hide_server_ip,
                    );
                    let preview_message = format!(
                        "United States, Los Angeles, California\nServer IP: {} (22 ms)",
                        sample_ip
                    );

                    if ui
                        .button("[Preview] Test Selected Notification(s)")
                        .on_hover_text("Fires a sample server notification using whichever option(s) are checked above")
                        .clicked()
                    {
                        if !self.config.enable_server_notification
                            || (!self.config.server_notify_windows_toast
                                && !self.config.server_notify_top_right_overlay)
                        {
                            self.status_msg = Some((
                                "Enable at least one server notification style above to preview.".to_string(),
                                true,
                                Instant::now(),
                            ));
                        } else {
                            crate::launcher::notification::OsNotifier::send_notification_with_options(
                                "OxideStrap - Connected to Server",
                                &preview_message,
                                self.config.server_notify_windows_toast,
                                self.config.server_notify_top_right_overlay,
                            );
                            self.status_msg = Some((
                                "Dispatched server notification preview!".to_string(),
                                false,
                                Instant::now(),
                            ));
                        }
                    }

                    if ui.button("Test Windows Toast Only").clicked() {
                        crate::launcher::notification::OsNotifier::send_notification_with_options(
                            "OxideStrap - Connected to Server",
                            &preview_message,
                            true,
                            false,
                        );
                    }

                    if ui.button("Test Top-Right Overlay Only").clicked() {
                        crate::launcher::notification::OsNotifier::send_notification_with_options(
                            "OxideStrap - Connected to Server",
                            &preview_message,
                            false,
                            true,
                        );
                    }
                });
            });

        ui.add_space(14.0);
        ui.checkbox(&mut self.config.auto_alert_roblox_update, "Auto-Alert on New Roblox Updates");
        ui.label(egui::RichText::new("Sends a native Windows OS notification whenever Roblox publishes a new client build to setup.rbxcdn.com.").weak());

        ui.add_space(14.0);
        if ui.checkbox(&mut self.config.multi_instance_enabled, "Enable Multi-Instance Roblox").changed() {
            crate::launcher::process::set_multi_instance_enabled(self.config.multi_instance_enabled);
        }
        ui.label(egui::RichText::new("Allows running multiple Roblox accounts simultaneously.").weak());

        ui.add_space(14.0);
        ui.heading("Process Priority & System Pacing");
        ui.add_space(6.0);

        ui.checkbox(&mut self.config.high_priority_process, "Boost Roblox Process Priority (Above Normal)");
        ui.label(egui::RichText::new("Elevates Roblox threads to ABOVE_NORMAL_PRIORITY_CLASS to prevent CPU thread preemption and micro-stuttering from background applications.").weak());

        ui.add_space(8.0);
        ui.checkbox(&mut self.config.high_res_timer_enabled, "Windows High-Resolution Multimedia Timer (1.0ms Period)");
        ui.label(egui::RichText::new("Engages timeBeginPeriod(1) during client execution to enforce consistent sub-millisecond Windows timer resolution for smooth frame pacing.").weak());

        ui.add_space(8.0);
        if ui.checkbox(&mut self.config.disable_crash_handler, "Disable Roblox Crash Handler (RobloxCrashHandler.exe)").changed() {
            let _ = crate::launcher::process::configure_crash_handler_for_installed(self.config.disable_crash_handler);
            let _ = self.config.save();
            self.last_saved_config = self.config.clone();
        }
        ui.label(egui::RichText::new("Neutralizes RobloxCrashHandler.exe on launch to prevent lingering headless zombie processes in Task Manager, suppress crash dialogs, and block telemetry.").weak());

        self.render_tray_companion_card(ui);
    }

    fn render_installation(&mut self, ui: &mut egui::Ui) {
        ui.heading("Installation & Protocol Registration");
        ui.add_space(12.0);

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
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if !self.is_studio_registered
                    && ui.button("Bind Website Edit (roblox-studio://) to OxideStrap").clicked()
                {
                    let target_exe = Installer::get_target_exe_path();
                    match crate::installer::registry::RegistryManager::register_studio_protocols(&target_exe) {
                        Ok(_) => {
                            self.is_studio_registered = Installer::is_studio_registered();
                            self.status_msg = Some((
                                "Registered roblox-studio:// Website Edit handler to OxideStrap!".to_string(),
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
                            self.status_msg = Some((
                                "Re-registered roblox-player:// and roblox-studio:// protocols!".to_string(),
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
                        self.status_msg = Some(("Installed and registered successfully!".to_string(), false, Instant::now()));
                    }
                    Err(e) => self.status_msg = Some((e, true, Instant::now())),
                }
            }
        }

        ui.add_space(16.0);
        ui.separator();
        ui.add_space(12.0);

        if self.last_shortcut_poll.elapsed() >= Duration::from_secs(2) {
            self.last_shortcut_poll = Instant::now();
            self.spawn_shortcut_probe();
        }

        ui.heading("Desktop & Taskbar Shortcuts");
        ui.add_space(4.0);
        ui.label(
            "Missed the shortcut option during installation? Send OxideStrap to your Desktop, pin it to your Taskbar, or both. \
            If a shortcut is already there, OxideStrap will let you know and ask before replacing it.",
        );
        ui.add_space(6.0);
        ui.group(|ui| {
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

        ui.add_space(16.0);
        ui.separator();
        ui.add_space(12.0);

        ui.heading("Vanilla Roblox Client Deployment");
        ui.add_space(4.0);
        ui.label("Download, install, and check for updates to the official 64-bit Roblox player directly from setup.rbxcdn.com.");
        ui.add_space(8.0);

        let is_installing = self.install_task_active.load(std::sync::atomic::Ordering::SeqCst);
        let is_checking_roblox = self.update_check_active.load(std::sync::atomic::Ordering::SeqCst);
        if is_installing {
            ui.group(|ui| {
                let pct = *self.install_progress_pct.lock().unwrap_or_else(|e| e.into_inner());
                let msg = self.install_status_msg.lock().map(|m| m.clone()).unwrap_or_default();
                ui.horizontal(|ui| {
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
                        ui.group(|ui| {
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

        ui.add_space(16.0);
        ui.separator();
        ui.add_space(12.0);

        ui.heading("Roblox Studio Deployment & Updates");
        ui.add_space(4.0);
        ui.label("Download, install, and check for official 64-bit Roblox Studio (RobloxStudioBeta.exe) updates directly from setup.rbxcdn.com, just like Roblox Player Beta.");
        ui.add_space(8.0);

        let is_installing_studio = self.studio_install_active.load(std::sync::atomic::Ordering::SeqCst);
        let is_checking_studio = self.studio_update_check_active.load(std::sync::atomic::Ordering::SeqCst);
        let local_studio_opt = crate::launcher::updater::RobloxUpdater::find_local_studio();
        if let Some(ref s_info) = local_studio_opt {
            self.installed_studio_version = Some(s_info.version_name.clone());
        }

        if is_installing_studio {
            ui.group(|ui| {
                let pct = *self.studio_install_pct.lock().unwrap_or_else(|e| e.into_inner());
                let msg = self.studio_install_msg.lock().map(|m| m.clone()).unwrap_or_default();
                ui.horizontal(|ui| {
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
                        ui.group(|ui| {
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

        ui.add_space(16.0);
        ui.separator();
        ui.add_space(12.0);

        // --- Older Roblox Player Version Selector & Pinning (Strictly Excluded for Roblox Studio) ---
        ui.heading("Roblox Player Version Selector & Older Builds (Player Only)");
        ui.add_space(4.0);
        ui.label(
            "Select or download an older version of Roblox Player (RobloxPlayerBeta.exe) and lock it from auto-updating. \
            Roblox Studio is strictly excluded from version pinning and always runs its standard installation.",
        );
        ui.add_space(8.0);

        ui.group(|ui| {
            let installed_versions = RobloxUpdater::list_installed_player_versions();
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
                        let _ = self.config.save();
                        self.last_saved_config = self.config.clone();
                        self.status_msg = Some(("Unpinned Roblox Player version; using Latest Official Build.".to_string(), false, Instant::now()));
                    }
                }
            });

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
                            let _ = self.config.save();
                            self.last_saved_config = self.config.clone();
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
                        ui.weak(format!("({})", ver.path.display()));
                    });
                }
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Download & Pin Specific Older Roblox Player Version Hash:").strong().size(12.0));
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.custom_version_hash_input)
                        .hint_text("e.g. version-xxxxxxxxxxxxxxxx")
                        .desired_width(230.0),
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

        ui.add_space(16.0);
        ui.separator();
        ui.add_space(12.0);

        ui.heading("Storage Maintenance & Cache Cleaner");
        ui.add_space(4.0);
        ui.label("Purge stale Roblox logs (>24h), HTTP texture caches, and crash dumps while strictly preserving ClientAppSettings.json and credentials.");
        ui.add_space(8.0);
        let clean_inst_btn = egui::Button::new(egui::RichText::new("Clean Roblox Cache & Logs").size(13.5));
        if ui.add(clean_inst_btn).clicked() {
            let res = crate::launcher::cleaner::RobloxCleaner::clean(None);
            self.status_msg = Some((
                format!("Cleaned {} across {} temporary cache and log files.", crate::launcher::cleaner::RobloxCleaner::format_bytes(res.bytes_freed), res.files_deleted),
                false,
                Instant::now(),
            ));
        }

        ui.add_space(16.0);
        ui.separator();
        ui.add_space(12.0);

        ui.label(format!("Application Data Location: {:?}", Paths::oxidestrap_dir()));
        if ui.button("Open AppData Folder").clicked() {
            let _ = open::that(Paths::oxidestrap_dir());
        }
    }

    fn render_about_donate(&mut self, ui: &mut egui::Ui) {
        ui.heading("Support & Donate / About");
        ui.add_space(8.0);
        ui.label(format!("OxideStrap (v{} - Early Testing & Early Access) is an open-source bootstrapper, FastFlag tuner, and Studio companion for Roblox, built natively in Rust. Currently in early testing and early access.", env!("CARGO_PKG_VERSION")));
        ui.add_space(16.0);

        ui.group(|ui| {
            ui.label(egui::RichText::new("OxideStrap Self-Updater & GitHub Releases").size(16.0));
            ui.add_space(4.0);
            ui.label(format!(
                "OxideStrap Launcher Version: {} (Early Testing & Early Access)",
                OxideStrapUpdater::CURRENT_VERSION
            ));
            ui.add_space(6.0);

            ui.horizontal_wrapped(|ui| {
                ui.label("GitHub Repository (owner/repo):");
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.config.github_repo)
                        .desired_width(230.0)
                        .hint_text("AndrewPoke1232/oxidestrap"),
                );
                if resp.lost_focus() {
                    self.config.github_repo = OxideStrapUpdater::normalize_repo_slug(&self.config.github_repo);
                    let _ = self.config.save();
                    self.last_saved_config = self.config.clone();
                }
                if ui.button("Save Repo").clicked() {
                    self.config.github_repo = OxideStrapUpdater::normalize_repo_slug(&self.config.github_repo);
                    let _ = self.config.save();
                    self.last_saved_config = self.config.clone();
                    self.status_msg = Some((
                        format!("Saved GitHub updater target: {}", self.config.github_repo),
                        false,
                        Instant::now(),
                    ));
                }
            });
            ui.add_space(8.0);

            let is_checking_launcher = self.launcher_update_active.load(std::sync::atomic::Ordering::SeqCst);
            let is_self_updating = self.self_update_active.load(std::sync::atomic::Ordering::SeqCst);
            ui.horizontal_wrapped(|ui| {
                let check_btn = egui::Button::new(egui::RichText::new("Check for OxideStrap Updates").size(14.0));
                if ui.add_enabled(!is_checking_launcher && !is_self_updating, check_btn).clicked() {
                    self.config.github_repo = OxideStrapUpdater::normalize_repo_slug(&self.config.github_repo);
                    let _ = self.config.save();
                    self.launcher_check_manual = true;
                    self.start_launcher_update_check();
                }

                if ui.button("Open GitHub Releases").clicked() {
                    let url = OxideStrapUpdater::releases_url_for_repo(&self.config.github_repo);
                    let _ = open::that(&url);
                }
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(
                    &mut self.config.auto_check_launcher_updates,
                    "Check for OxideStrap updates automatically (always asks before installing)",
                )
                .on_hover_text("OxideStrap checks GitHub at startup and every 30 minutes. If a fully published update exists, it asks you whether to Update Now, Remind Me Later, or Skip This Version. It never installs anything without your approval.");
                if let Some(ref skipped) = self.config.skipped_launcher_version.clone() {
                    ui.weak(format!("Skipped: {}", skipped));
                    if ui.small_button("Un-skip").clicked() {
                        self.config.skipped_launcher_version = None;
                        let _ = self.config.save();
                        self.last_saved_config = self.config.clone();
                    }
                }
            });

            if is_checking_launcher {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak(format!("Checking github.com/{} for releases...", self.config.github_repo));
                });
            }

            if is_self_updating {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.colored_label(
                        egui::Color32::from_rgb(0, 215, 255),
                        "Downloading, verifying (size + SHA-256) & applying GitHub Release executable...",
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
                                    egui::Color32::from_rgb(0, 210, 255),
                                    format!("New OxideStrap release available: {}!", info.tag_name),
                                );
                                if info.download_url.is_some() {
                                    let asset_label = info.asset_name.as_deref().unwrap_or("OxideStrap.exe");
                                    let upd_btn = egui::Button::new(
                                        egui::RichText::new(format!("[Update] Download & Self-Update ({})", asset_label))
                                            .strong()
                                            .color(egui::Color32::from_rgb(90, 245, 160)),
                                    );
                                    if ui.add_enabled(!is_self_updating, upd_btn).clicked() {
                                        start_update_now = true;
                                    }
                                }
                                if ui.button(egui::RichText::new("View Release Notes").size(12.0)).clicked() {
                                    let _ = open::that(&info.html_url);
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

        ui.add_space(16.0);
        ui.group(|ui| {
            ui.label(egui::RichText::new("Voluntary Donations").size(16.0));
            ui.add_space(4.0);
            ui.label("If OxideStrap improves your gameplay, consider supporting ongoing development!");
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label("Donation Link:");
                ui.text_edit_singleline(&mut self.config.donation_url);
            });

            ui.add_space(10.0);

            if ui.button(egui::RichText::new("Open Donation Page in Browser").size(16.0).color(egui::Color32::GOLD)).clicked() {
                if let Err(e) = open::that(&self.config.donation_url) {
                    self.status_msg = Some((format!("Failed to open browser: {}", e), true, Instant::now()));
                }
            }
        });

        ui.add_space(16.0);
        ui.group(|ui| {
            ui.label(egui::RichText::new("Hardware & CPU Portability").size(16.0));
            ui.add_space(4.0);
            let cpu_features = crate::launcher::cpu_features::CpuFeatures::detect();
            ui.label(format!("Architecture: {} ({}-bit)", std::env::consts::ARCH, std::mem::size_of::<usize>() * 8));
            ui.label(format!("Baseline Profile: {}", if cfg!(target_arch = "x86_64") { "Universal x86-64 (SSE2)" } else { "Universal i686 (SSE2 Pentium 4)" }));
            ui.label(format!("Hardware Extensions: {}", cpu_features.summary()));
            ui.add_space(2.0);
            ui.label(egui::RichText::new("OxideStrap is compiled against universal baselines to guarantee 100% stability without 0xC000001D illegal instruction crashes.").weak());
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

    #[test]
    fn test_fast_close_and_non_blocking_startup_warm_path() {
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
}
