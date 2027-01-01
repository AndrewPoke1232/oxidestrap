pub mod command_palette;
pub mod crash_reports_panel;
pub mod fastflags_inspector;
pub mod installation_panel;
pub mod mods_panel;
pub mod profiles_panel;
pub mod server_history_panel;
pub mod themes_panel;

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::Instant;

use crate::config::ServerHistorySort;
use crate::launcher::cleaner::CleanerReport;
use crate::launcher::crash_doctor::DiagnosticReport;
use crate::launcher::updater::{InstalledPlayerVersion, RobloxStudioInfo};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::ui) enum FlagSyncFilterMode {
    #[default]
    All,
    DiffsOnly,
    Same,
    Excluded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::ui) enum PerformanceSubTab {
    #[default]
    VisualTuning,
    OsGpuLatency,
    FastFlagsEditor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::ui) enum ModsSubTab {
    #[default]
    Cursors,
    FontsSounds,
    ModPacks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::ui) enum SocialProfilesSubTab {
    #[default]
    DiscordRpc,
    ServerHud,
    ProfilesBackups,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::ui) enum SetupSubTab {
    #[default]
    UpdatesInstall,
    VersionsRollback,
    ProtocolsShortcuts,
    CacheStorage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::ui) enum SettingsSubTab {
    #[default]
    AppSettingsTray,
    UpdatesAbout,
}

/// Shared theme-consistent segmented pill bar for sub-sections inside top-level tabs.
pub(in crate::ui) fn render_subtab_bar<T: Copy + PartialEq>(
    ui: &mut eframe::egui::Ui,
    palette: &crate::ui::themes::ThemePalette,
    current: &mut T,
    items: &[(T, crate::ui::icons::UiIcon, &str)],
) -> bool {
    let mut changed = false;
    crate::ui::style::StyleManager::subtab_bar_frame(palette).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for &(val, icon, label) in items {
                let selected = *current == val;
                if crate::ui::icons::icon_subtab_button(ui, palette, selected, icon, label)
                    .clicked()
                    && !selected
                {
                    *current = val;
                    changed = true;
                }
            }
        });
    });
    changed
}

/// Consolidated UI state for Quality-of-Life features and TTL disk caches
/// so scrolling and tab switching stay non-blocking at 60 FPS.
pub(in crate::ui) struct QolUiState {
    pub command_palette_open: bool,
    pub command_palette_query: String,
    pub command_palette_sel: usize,
    pub command_palette_just_opened: bool,
    pub shortcuts_modal_open: bool,
    pub focus_tab_search_requested: bool,
    pub force_quit_requested: bool,
    // Recent Game Servers QoL
    pub history_search: String,
    pub history_sort: ServerHistorySort,
    pub history_favorites_only: bool,
    pub history_max_ping_ms: String,
    pub history_show_all: bool,
    pub history_page: usize,
    pub history_export_favorites_only: bool,
    pub editing_note_key: Option<String>,
    pub editing_note_buf: String,
    // Active Session Uptime Cache (PID -> unix start seconds)
    #[allow(dead_code)]
    pub pid_start_secs: HashMap<u32, Option<u64>>,
    // FastFlags Inspector & Cached Diagnostics
    pub inspector_filter: String,
    pub inspector_open: bool,
    pub cached_log_crash: (Option<String>, Option<Instant>),
    pub cached_log_crash_fp: Option<u64>,
    pub cached_diag_hash: u64,
    pub cached_diag_report: DiagnosticReport,
    // Mods Custom Font Live Preview Controls
    pub custom_font_sample: String,
    pub custom_font_size: f32,
    // Developer Console QoL
    pub wrap_log_lines: bool,
    pub dev_console_wrap_show_all: bool,
    // Cleaner & Version TTL Caches (avoid blocking disk scans per frame)
    pub cached_cleaner_report: Option<CleanerReport>,
    pub cached_studio_info: (Option<RobloxStudioInfo>, Option<Instant>),
    pub cached_player_versions: (Vec<InstalledPlayerVersion>, Option<Instant>),
    // Per-Game Auto-Profiles (PlaceId rules)
    pub selected_rule_profile: Option<String>,
    pub place_rule_input: String,
    // Window-wide non-interactive drag tracking
    pub window_drag_armed: bool,
    // M2: Cached Tray Windows Startup toggle & Window Ergonomics debouncing
    pub cached_tray_startup_enabled: Option<bool>,
    pub last_geometry_snapshot: Option<(f32, f32, f32, f32)>,
    pub geometry_dirty_since: Option<Instant>,
    pub last_persisted_tab: Option<String>,
    // M3: Bidirectional Studio <-> Player FastFlag Sync & Diff UI state
    pub studio_sync_open: bool,
    pub studio_sync_filter_mode: FlagSyncFilterMode,
    pub studio_sync_search: String,
    pub studio_sync_selected_keys: BTreeSet<String>,
    // Custom Theme & GIF Studio state
    pub custom_theme_draft: Option<crate::config::CustomTheme>,
    pub custom_theme_draft_is_new: bool,
    pub custom_theme_seed_input: String,
    pub active_theme_visual_sig: String,
    // Crash Reports viewer & TTL cache
    pub dev_console_show_crash_reports: bool,
    pub cached_crash_reports: (Vec<crate::launcher::crash_reports::CrashReport>, Option<Instant>),
    pub selected_crash_report_id: Option<String>,
    pub crash_submit_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub crash_submit_target_id: Option<String>,
    pub crash_submit_result: std::sync::Arc<
        std::sync::Mutex<
            Option<(
                String,
                Result<crate::launcher::crash_reports::CrashSubmitReceipt, String>,
            )>,
        >,
    >,
    // Background server history Join closed-check (never blocks UI thread)
    pub history_join_check_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub history_join_check_result: std::sync::Arc<
        std::sync::Mutex<Option<(Option<u64>, Option<String>, String, String, bool)>>,
    >,
    // Debounced text-input disk save timestamps
    pub channel_dirty_since: Option<Instant>,
    pub cursor_rename_dirty_since: Option<Instant>,
    pub flags_live_autosave_since: Option<Instant>,
    // Custom Cursor Hotspot / Size editor pending disk apply (debounced while dragging)
    pub cursor_config_dirty: bool,
    pub selected_cursor_role: crate::config::CursorRole,
    // Deterministic Built-In Cursor & Crosshair Maker UI state
    pub cursor_maker_open: bool,
    pub cursor_maker_bg: u8,
    pub cursor_maker_show_hotspot: bool,
    pub cursor_maker_tool: u8,
    pub cursor_maker_brush_size: u8,
    pub cursor_maker_symmetry: u8,
    pub cursor_maker_draw_prev_px: Option<(i32, i32)>,
    pub cursor_maker_line_start: Option<(i32, i32)>,
    pub cursor_maker_undo_stack: Vec<String>,
    pub cursor_maker_save_name: String,
    pub cursor_maker_saved_designs: Option<Vec<crate::mods::cursor_studio::SavedCursorDesign>>,
    // Organized tab sub-sections
    pub perf_sub_tab: PerformanceSubTab,
    pub mods_sub_tab: ModsSubTab,
    pub social_sub_tab: SocialProfilesSubTab,
    pub setup_sub_tab: SetupSubTab,
    pub settings_sub_tab: SettingsSubTab,
}

impl Default for QolUiState {
    fn default() -> Self {
        Self {
            command_palette_open: false,
            command_palette_query: String::new(),
            command_palette_sel: 0,
            command_palette_just_opened: false,
            shortcuts_modal_open: false,
            focus_tab_search_requested: false,
            force_quit_requested: false,
            history_search: String::new(),
            history_sort: ServerHistorySort::FavoritesFirst,
            history_favorites_only: false,
            history_max_ping_ms: String::new(),
            history_show_all: false,
            history_page: 0,
            history_export_favorites_only: false,
            editing_note_key: None,
            editing_note_buf: String::new(),
            pid_start_secs: HashMap::new(),
            inspector_filter: String::new(),
            inspector_open: false,
            cached_log_crash: (None, None),
            cached_log_crash_fp: None,
            cached_diag_hash: u64::MAX,
            cached_diag_report: DiagnosticReport::default(),
            custom_font_sample: "The quick brown fox jumps over the lazy dog (1234567890)"
                .to_string(),
            custom_font_size: 14.0,
            wrap_log_lines: false,
            dev_console_wrap_show_all: false,
            cached_cleaner_report: None,
            cached_studio_info: (None, None),
            cached_player_versions: (Vec::new(), None),
            selected_rule_profile: None,
            place_rule_input: String::new(),
            window_drag_armed: false,
            cached_tray_startup_enabled: None,
            last_geometry_snapshot: None,
            geometry_dirty_since: None,
            last_persisted_tab: None,
            studio_sync_open: false,
            studio_sync_filter_mode: FlagSyncFilterMode::All,
            studio_sync_search: String::new(),
            studio_sync_selected_keys: BTreeSet::new(),
            custom_theme_draft: None,
            custom_theme_draft_is_new: false,
            custom_theme_seed_input: String::new(),
            active_theme_visual_sig: String::new(),
            dev_console_show_crash_reports: false,
            cached_crash_reports: (Vec::new(), None),
            selected_crash_report_id: None,
            crash_submit_active: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            crash_submit_target_id: None,
            crash_submit_result: std::sync::Arc::new(std::sync::Mutex::new(None)),
            history_join_check_active: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
                false,
            )),
            history_join_check_result: std::sync::Arc::new(std::sync::Mutex::new(None)),
            channel_dirty_since: None,
            cursor_rename_dirty_since: None,
            flags_live_autosave_since: None,
            cursor_config_dirty: false,
            selected_cursor_role: crate::config::CursorRole::Normal,
            cursor_maker_open: false,
            cursor_maker_bg: 0,
            cursor_maker_show_hotspot: true,
            cursor_maker_tool: 0,
            cursor_maker_brush_size: 1,
            cursor_maker_symmetry: 0,
            cursor_maker_draw_prev_px: None,
            cursor_maker_line_start: None,
            cursor_maker_undo_stack: Vec::new(),
            cursor_maker_save_name: String::new(),
            cursor_maker_saved_designs: None,
            perf_sub_tab: PerformanceSubTab::VisualTuning,
            mods_sub_tab: ModsSubTab::Cursors,
            social_sub_tab: SocialProfilesSubTab::DiscordRpc,
            setup_sub_tab: SetupSubTab::UpdatesInstall,
            settings_sub_tab: SettingsSubTab::AppSettingsTray,
        }
    }
}

#[cfg(windows)]
pub fn pick_file_dialog(title_text: &str, filter_pairs: &str, save_mode: bool) -> Option<PathBuf> {
    pick_file_dialog_with_default(title_text, filter_pairs, save_mode, "oxidestrap-config.json", "json")
}

#[cfg(windows)]
pub fn pick_file_dialog_with_default(
    title_text: &str,
    filter_pairs: &str,
    save_mode: bool,
    default_filename: &str,
    default_ext: &str,
) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, GetSaveFileNameW, OPENFILENAMEW, OFN_FILEMUSTEXIST, OFN_OVERWRITEPROMPT,
        OFN_PATHMUSTEXIST,
    };

    let mut file_buf = [0u16; 1024];
    if save_mode {
        let default_name: Vec<u16> = format!("{}\0", default_filename).encode_utf16().collect();
        let copy_len = default_name.len().min(file_buf.len());
        file_buf[..copy_len].copy_from_slice(&default_name[..copy_len]);
    }
    let filter: Vec<u16> = filter_pairs.encode_utf16().collect();
    let title: Vec<u16> = format!("{}\0", title_text).encode_utf16().collect();
    let def_ext: Vec<u16> = format!("{}\0", default_ext).encode_utf16().collect();

    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = if save_mode {
        OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT
    } else {
        OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST
    };
    if save_mode {
        ofn.lpstrDefExt = def_ext.as_ptr();
    }

    let success = unsafe {
        if save_mode {
            GetSaveFileNameW(&mut ofn)
        } else {
            GetOpenFileNameW(&mut ofn)
        }
    };
    if success != 0 {
        let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
        let os_str = OsString::from_wide(&file_buf[..len]);
        Some(PathBuf::from(os_str))
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn pick_file_dialog(_title_text: &str, _filter_pairs: &str, _save_mode: bool) -> Option<PathBuf> {
    None
}

#[allow(dead_code)]
pub fn pick_png_file() -> Option<PathBuf> {
    pick_cursor_file()
}

pub fn pick_cursor_file() -> Option<PathBuf> {
    pick_file_dialog(
        "Select Custom Mouse Cursor (.cur, .ani, .gif, .png, .ico, .webp, .jpg)",
        "All Cursor Files (*.cur;*.ani;*.gif;*.png;*.ico;*.webp;*.jpg;*.jpeg)\0*.cur;*.ani;*.gif;*.png;*.ico;*.webp;*.jpg;*.jpeg\0Windows Cursors (*.cur;*.ani;*.ico)\0*.cur;*.ani;*.ico\0Animated GIF (*.gif)\0*.gif\0Images (*.png;*.webp;*.jpg;*.jpeg)\0*.png;*.webp;*.jpg;*.jpeg\0All Files (*.*)\0*.*\0\0",
        false,
    )
}

pub fn pick_theme_media_file() -> Option<PathBuf> {
    pick_file_dialog(
        "Select Theme Background Image or Animated GIF",
        "Images & Animated GIFs (*.gif;*.png;*.jpg;*.jpeg;*.webp)\0*.gif;*.png;*.jpg;*.jpeg;*.webp\0Animated GIF (*.gif)\0*.gif\0All Files (*.*)\0*.*\0\0",
        false,
    )
}

pub fn pick_theme_json_open_file() -> Option<PathBuf> {
    pick_file_dialog(
        "Import Custom Theme (.json)",
        "OxideStrap Theme JSON (*.json)\0*.json\0All Files (*.*)\0*.*\0\0",
        false,
    )
}

pub fn pick_theme_json_save_file(default_name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        pick_file_dialog_with_default(
            "Export Custom Theme (.json)",
            "OxideStrap Theme JSON (*.json)\0*.json\0All Files (*.*)\0*.*\0\0",
            true,
            default_name,
            "json",
        )
    }
    #[cfg(not(windows))]
    {
        let _ = default_name;
        None
    }
}

pub fn pick_config_open_file() -> Option<PathBuf> {
    pick_file_dialog(
        "Import OxideStrap Settings Profile (.json)",
        "JSON Config Files (*.json)\0*.json\0All Files (*.*)\0*.*\0\0",
        false,
    )
}

pub fn pick_config_save_file() -> Option<PathBuf> {
    pick_file_dialog(
        "Export OxideStrap Settings Profile (.json)",
        "JSON Config Files (*.json)\0*.json\0All Files (*.*)\0*.*\0\0",
        true,
    )
}

pub fn pick_backup_zip_open_file() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        pick_file_dialog_with_default(
            "Import Full Portable Backup (.zip)",
            "OxideStrap Backup Archive (*.zip)\0*.zip\0All Files (*.*)\0*.*\0\0",
            false,
            "oxidestrap-backup.zip",
            "zip",
        )
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn pick_mod_pack_zip_file() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        pick_file_dialog_with_default(
            "Import Mod Pack Archive (.zip)",
            "Mod Pack Archives (*.zip)\0*.zip\0All Files (*.*)\0*.*\0\0",
            false,
            "modpack.zip",
            "zip",
        )
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn pick_backup_zip_save_file() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        pick_file_dialog_with_default(
            "Export Full Portable Backup (.zip)",
            "OxideStrap Backup Archive (*.zip)\0*.zip\0All Files (*.*)\0*.*\0\0",
            true,
            "oxidestrap-backup.zip",
            "zip",
        )
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn pick_log_save_file() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        pick_file_dialog_with_default(
            "Save Developer Console Output (.log)",
            "Log Files (*.log;*.txt)\0*.log;*.txt\0All Files (*.*)\0*.*\0\0",
            true,
            "oxidestrap-console.log",
            "log",
        )
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn pick_server_history_json_save_file(favorites_only: bool) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let default_name = if favorites_only {
            "oxidestrap-favorite-servers.json"
        } else {
            "oxidestrap-server-history.json"
        };
        pick_file_dialog_with_default(
            "Export Server History (.json)",
            "JSON Files (*.json)\0*.json\0All Files (*.*)\0*.*\0\0",
            true,
            default_name,
            "json",
        )
    }
    #[cfg(not(windows))]
    {
        let _ = favorites_only;
        None
    }
}

pub fn pick_server_history_csv_save_file(favorites_only: bool) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let default_name = if favorites_only {
            "oxidestrap-favorite-servers.csv"
        } else {
            "oxidestrap-server-history.csv"
        };
        pick_file_dialog_with_default(
            "Export Server History (.csv)",
            "CSV Files (*.csv)\0*.csv\0All Files (*.*)\0*.*\0\0",
            true,
            default_name,
            "csv",
        )
    }
    #[cfg(not(windows))]
    {
        let _ = favorites_only;
        None
    }
}

pub fn read_clipboard_text() -> Option<String> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::DataExchange::{
            CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
        };
        use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
        const CF_UNICODETEXT: u32 = 13;

        if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
            return None;
        }
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        let result = if !handle.is_null() {
            let ptr = GlobalLock(handle) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 65536 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let text = String::from_utf16_lossy(slice);
                GlobalUnlock(handle);
                Some(text)
            } else {
                None
            }
        } else {
            None
        };
        CloseClipboard();
        result
    }
    #[cfg(not(windows))]
    {
        None
    }
}
