pub mod command_palette;
pub mod fastflags_inspector;
pub mod installation_panel;
pub mod mods_panel;
pub mod profiles_panel;
pub mod server_history_panel;
pub mod themes_panel;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::config::ServerHistorySort;
use crate::launcher::cleaner::CleanerReport;
use crate::launcher::crash_doctor::DiagnosticReport;
use crate::launcher::updater::{InstalledPlayerVersion, RobloxStudioInfo};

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
    pub editing_note_key: Option<String>,
    pub editing_note_buf: String,
    // Active Session Uptime Cache (PID -> unix start seconds)
    pub pid_start_secs: HashMap<u32, Option<u64>>,
    // FastFlags Inspector & Cached Diagnostics
    pub inspector_filter: String,
    pub inspector_open: bool,
    pub cached_log_crash: (Option<String>, Instant),
    pub cached_diag_hash: u64,
    pub cached_diag_report: DiagnosticReport,
    // Mods Custom Font Live Preview Controls
    pub custom_font_sample: String,
    pub custom_font_size: f32,
    // Developer Console QoL
    pub wrap_log_lines: bool,
    // Cleaner & Version TTL Caches (avoid blocking disk scans per frame)
    pub cached_cleaner_report: Option<CleanerReport>,
    pub cached_studio_info: (Option<RobloxStudioInfo>, Instant),
    pub cached_player_versions: (Vec<InstalledPlayerVersion>, Instant),
    // Window-wide non-interactive drag tracking
    pub window_drag_armed: bool,
}

impl Default for QolUiState {
    fn default() -> Self {
        let expired = Instant::now() - Duration::from_secs(60);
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
            editing_note_key: None,
            editing_note_buf: String::new(),
            pid_start_secs: HashMap::new(),
            inspector_filter: String::new(),
            inspector_open: false,
            cached_log_crash: (None, expired),
            cached_diag_hash: u64::MAX,
            cached_diag_report: DiagnosticReport::default(),
            custom_font_sample: "The quick brown fox jumps over the lazy dog (1234567890)"
                .to_string(),
            custom_font_size: 14.0,
            wrap_log_lines: false,
            cached_cleaner_report: None,
            cached_studio_info: (None, expired),
            cached_player_versions: (Vec::new(), expired),
            window_drag_armed: false,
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

pub fn pick_png_file() -> Option<PathBuf> {
    pick_file_dialog(
        "Select Custom Mouse Cursor PNG (.png)",
        "PNG Images (*.png)\0*.png\0All Files (*.*)\0*.*\0\0",
        false,
    )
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
