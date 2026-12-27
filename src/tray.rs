use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayProfileAction {
    BuiltIn(crate::profiles::BuiltInPreset),
    SavedProfile(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayProfileMenuItem {
    pub cmd_id: usize,
    pub label: String,
    pub checked: bool,
    pub action: TrayProfileAction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayFavoriteServerItem {
    pub cmd_id: usize,
    pub label: String,
    pub uri: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrayDynamicMenuModel {
    pub profiles: Vec<TrayProfileMenuItem>,
    pub favorites: Vec<TrayFavoriteServerItem>,
}

pub struct TrayCompanion;

impl TrayCompanion {
    pub const CMD_OPEN_DASHBOARD: usize = 1001;
    pub const CMD_LAUNCH_PLAYER: usize = 1002;
    pub const CMD_LAUNCH_STUDIO: usize = 1003;
    pub const CMD_REJOIN_LAST: usize = 1004;
    pub const CMD_COPY_LINK: usize = 1005;
    pub const CMD_KILL_ROBLOX: usize = 1006;
    pub const CMD_QUIT_TRAY: usize = 1007;
    pub const CMD_FPS_60: usize = 1008;
    pub const CMD_FPS_144: usize = 1009;
    pub const CMD_FPS_240: usize = 1010;
    pub const CMD_FPS_UNCAPPED: usize = 1011;
    pub const CMD_TOGGLE_PRIVACY: usize = 1012;
    pub const CMD_CLEAN_CACHE: usize = 1013;
    pub const CMD_SHOW_SERVER_HUD: usize = 1014;

    pub const CMD_PROFILE_BASE: usize = 2000;
    pub const CMD_PROFILE_MAX: usize = 2999;
    pub const CMD_FAV_SERVER_BASE: usize = 3000;
    pub const CMD_FAV_SERVER_MAX: usize = 3999;

    pub fn stop_background_tray() -> bool {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::Foundation::WPARAM;
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                FindWindowW, PostMessageW, WM_CLOSE,
            };
            let class_w: Vec<u16> = "OxideStrapTrayClass\0".encode_utf16().collect();
            let title_w: Vec<u16> = "OxideStrap Tray\0".encode_utf16().collect();
            let hwnd = FindWindowW(class_w.as_ptr(), title_w.as_ptr());
            if !hwnd.is_null() {
                let _ = PostMessageW(hwnd, WM_CLOSE, 0 as WPARAM, 0);
                return true;
            }
        }
        false
    }

    #[cfg(windows)]
    fn active_sessions_from_state(
        active_server: Option<&crate::launcher::server_tracker::ActiveServerState>,
    ) -> Vec<crate::launcher::server_tracker::RobloxSession> {
        let Some(state) = active_server else {
            return Vec::new();
        };
        if !state.sessions.is_empty() {
            let mut list: Vec<crate::launcher::server_tracker::RobloxSession> =
                state.sessions.values().cloned().collect();
            list.sort_by_key(|s| s.pid);
            return list;
        }
        if state.status != crate::config::ServerStatus::NotRunning {
            return vec![crate::launcher::server_tracker::RobloxSession {
                pid: state.pid.unwrap_or(0),
                username: state.username.clone(),
                server_ip: state.ip.clone(),
                server_location: state.location.clone(),
                ping_ms: state.ping_ms,
                job_id: state.job_id.clone(),
                place_id: state.place_id,
                status: state.status,
                updated_at: state.updated_at,
                ..Default::default()
            }];
        }
        Vec::new()
    }

    fn rejoin_uri_from(
        sessions: &[crate::launcher::server_tracker::RobloxSession],
        state: &crate::config::AppState,
    ) -> Option<String> {
        if let Some((place, job)) = sessions.iter().find_map(|s| {
            s.place_id.map(|p| (p, s.job_id.as_deref()))
        }) {
            return Some(Self::format_join_uri(place, job));
        }

        if let Some(place) = state.last_place_id {
            return Some(Self::format_join_uri(place, state.last_job_id.as_deref()));
        }
        state
            .server_history
            .first()
            .and_then(|e| e.place_id.map(|p| Self::format_join_uri(p, e.job_id.as_deref())))
    }

    /// Builds a direct `roblox://` rejoin link from active sessions or persisted server history.
    pub fn latest_rejoin_uri() -> Option<String> {
        let sessions = crate::launcher::server_tracker::ActiveServerState::get_active_sessions();
        if let Some((place, job)) = sessions.into_iter().find_map(|s| {
            s.place_id.map(|p| (p, s.job_id))
        }) {
            return Some(Self::format_join_uri(place, job.as_deref()));
        }

        let state = crate::config::AppState::load_raw();
        Self::rejoin_uri_from(&[], &state)
    }

    pub fn format_join_uri(place_id: u64, job_id: Option<&str>) -> String {
        match job_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(jid) => format!(
                "roblox://experiences/start?placeId={}&gameInstanceId={}",
                place_id, jid
            ),
            None => format!("roblox://experiences/start?placeId={}", place_id),
        }
    }

    pub fn escape_win32_menu_label(raw: &str) -> String {
        raw.replace('&', "&&")
    }

    pub fn build_dynamic_menu_model(
        cfg: &crate::config::AppConfig,
        state: &crate::config::AppState,
        saved_profiles: &[String],
    ) -> TrayDynamicMenuModel {
        let mut model = TrayDynamicMenuModel::default();
        let active_name = cfg.active_profile_name.as_deref();

        let presets = [
            crate::profiles::BuiltInPreset::BalancedDefault,
            crate::profiles::BuiltInPreset::CompetitiveFps,
            crate::profiles::BuiltInPreset::MaxGraphics,
            crate::profiles::BuiltInPreset::AfkLowPower,
        ];
        let max_profiles = Self::CMD_PROFILE_MAX - Self::CMD_PROFILE_BASE + 1;
        for (idx, preset) in presets.into_iter().enumerate() {
            if idx >= max_profiles {
                break;
            }
            let disp = preset.display_name();
            model.profiles.push(TrayProfileMenuItem {
                cmd_id: Self::CMD_PROFILE_BASE + idx,
                label: format!("Preset: {}", disp),
                checked: active_name == Some(disp),
                action: TrayProfileAction::BuiltIn(preset),
            });
        }

        for name in saved_profiles {
            let idx = model.profiles.len();
            if idx >= max_profiles {
                break;
            }
            model.profiles.push(TrayProfileMenuItem {
                cmd_id: Self::CMD_PROFILE_BASE + idx,
                label: name.clone(),
                checked: active_name == Some(name.as_str()),
                action: TrayProfileAction::SavedProfile(name.clone()),
            });
        }

        let max_favs = Self::CMD_FAV_SERVER_MAX - Self::CMD_FAV_SERVER_BASE + 1;
        for entry in &state.server_history {
            if model.favorites.len() >= max_favs {
                break;
            }
            if !state.is_server_favorite(entry) {
                continue;
            }
            let Some(place_id) = entry.place_id.filter(|&p| p > 0) else {
                continue;
            };
            let uri = Self::format_join_uri(place_id, entry.job_id.as_deref());
            let mut label = entry.display_game_name();
            if !entry.location.trim().is_empty() {
                label.push_str(&format!(" — {}", entry.location.trim()));
            }
            if let Some(ping) = entry.ping_ms {
                label.push_str(&format!(" ({} ms)", ping));
            }
            let cmd_id = Self::CMD_FAV_SERVER_BASE + model.favorites.len();
            model.favorites.push(TrayFavoriteServerItem { cmd_id, label, uri });
        }

        model
    }

    pub fn apply_profile_action(action: &TrayProfileAction) -> Result<String, String> {
        crate::profiles::ProfileManager::reconcile_auto_profile_restore_if_idle();
        let mut cfg = crate::config::AppConfig::load();
        let msg = match action {
            TrayProfileAction::BuiltIn(preset) => preset.apply_to_config(&mut cfg).to_string(),
            TrayProfileAction::SavedProfile(name) => {
                cfg = crate::profiles::ProfileManager::load_profile(name, &cfg)?;
                format!("Loaded profile '{}'.", name)
            }
        };
        cfg.save()
            .map_err(|e| format!("Failed to save profile configuration: {}", e))?;
        crate::fastflags::manager::FastFlagManager::apply_profile_to_installed_player(&cfg);
        Ok(msg)
    }

    pub fn latest_hud_reshow_payload(cfg: &crate::config::AppConfig) -> Option<(String, String)> {
        crate::launcher::server_tracker::ActiveServerState::load_hud_reshow_payload(cfg)
    }

    pub fn clean_cache_with_summary(
        base_dir: Option<&std::path::Path>,
    ) -> (crate::launcher::cleaner::CleanerResult, String) {
        let cfg = crate::config::AppConfig::load();
        Self::clean_cache_with_config_and_summary(base_dir, &cfg)
    }

    pub fn clean_cache_with_config_and_summary(
        base_dir: Option<&std::path::Path>,
        cfg: &crate::config::AppConfig,
    ) -> (crate::launcher::cleaner::CleanerResult, String) {
        let res = crate::launcher::cleaner::RobloxCleaner::clean_with_config(base_dir, cfg);
        let summary = if res.files_deleted == 0 {
            if res.skipped_files > 0 {
                format!(
                    "Cache is already clean ({} active/protected file(s) preserved).",
                    res.skipped_files
                )
            } else {
                "Cache is already clean.".to_string()
            }
        } else {
            let freed = crate::launcher::cleaner::RobloxCleaner::format_bytes(res.bytes_freed);
            if res.skipped_files > 0 {
                format!(
                    "Freed {} across {} file(s) ({} protected file(s) skipped).",
                    freed, res.files_deleted, res.skipped_files
                )
            } else {
                format!("Freed {} across {} file(s).", freed, res.files_deleted)
            }
        };
        (res, summary)
    }

    pub fn is_tray_running() -> bool {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Threading::OpenMutexW;
            const SYNCHRONIZE: u32 = 0x0010_0000;
            let name: Vec<u16> = "Local\\OxideStrapTrayMutex\0".encode_utf16().collect();
            unsafe {
                let h = OpenMutexW(SYNCHRONIZE, 0, name.as_ptr());
                if !h.is_null() {
                    CloseHandle(h);
                    true
                } else {
                    false
                }
            }
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    pub fn spawn_background_tray() -> Result<(), String> {
        if Self::is_tray_running() {
            return Ok(());
        }
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("OxideStrap.exe"));
        std::process::Command::new(exe)
            .arg("--tray")
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to start system tray companion: {}", e))
    }

    #[cfg(windows)]
    fn copy_text_to_clipboard(text: &str) -> bool {
        use windows_sys::Win32::Foundation::GlobalFree;
        use windows_sys::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
        };
        use windows_sys::Win32::System::Memory::{
            GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
        };
        const CF_UNICODETEXT: u32 = 13;

        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes_len = wide.len() * std::mem::size_of::<u16>();

        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return false;
            }
            if EmptyClipboard() == 0 {
                CloseClipboard();
                return false;
            }
            let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes_len);
            if hmem.is_null() {
                CloseClipboard();
                return false;
            }
            let ptr = GlobalLock(hmem) as *mut u16;
            if ptr.is_null() {
                GlobalFree(hmem);
                CloseClipboard();
                return false;
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            GlobalUnlock(hmem);
            let res = SetClipboardData(CF_UNICODETEXT, hmem);
            CloseClipboard();
            if res.is_null() {
                GlobalFree(hmem);
                false
            } else {
                true
            }
        }
    }

    #[cfg(windows)]
    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        use std::cell::RefCell;
        use windows_sys::Win32::Foundation::{
            CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM,
        };
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::System::Threading::CreateMutexW;
        use windows_sys::Win32::UI::Shell::{
            Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION,
            NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
            DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, PostMessageW,
            PostQuitMessage, RegisterClassW, SetForegroundWindow, TrackPopupMenu, TranslateMessage,
            CW_USEDEFAULT, HICON, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
            MF_UNCHECKED, MSG, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, WM_APP, WM_COMMAND,
            WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
            WNDCLASSW, WS_OVERLAPPED,
        };

        const WM_TRAY_CALLBACK: u32 = WM_APP + 42;
        const TRAY_UID: u32 = 4242;

        let mutex_name: Vec<u16> = "Local\\OxideStrapTrayMutex\0".encode_utf16().collect();
        let mutex_handle = unsafe { CreateMutexW(std::ptr::null(), 1, mutex_name.as_ptr()) };
        if mutex_handle.is_null() {
            return Ok(());
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe {
                CloseHandle(mutex_handle);
            }
            return Ok(());
        }

        thread_local! {
            static TRAY_HICON: RefCell<Option<(HICON, bool)>> = const { RefCell::new(None) };
            static LAST_TRAY_MENU_MODEL: RefCell<Option<crate::tray::TrayDynamicMenuModel>> = const { RefCell::new(None) };
        }

        unsafe fn spawn_self_with_args(args: &[&str]) {
            use std::os::windows::process::CommandExt;
            const NORMAL_PRIORITY_CLASS: u32 = 0x0000_0020;
            let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("OxideStrap.exe"));
            let _ = std::process::Command::new(exe)
                .args(args)
                .creation_flags(NORMAL_PRIORITY_CLASS)
                .spawn();
        }

        unsafe fn handle_menu_command(hwnd: HWND, cmd: usize) {
            match cmd {
                TrayCompanion::CMD_OPEN_DASHBOARD => {
                    spawn_self_with_args(&[]);
                }
                TrayCompanion::CMD_LAUNCH_PLAYER => {
                    spawn_self_with_args(&["--splash"]);
                }
                TrayCompanion::CMD_LAUNCH_STUDIO => {
                    spawn_self_with_args(&["--splash-studio"]);
                }
                TrayCompanion::CMD_FPS_60
                | TrayCompanion::CMD_FPS_144
                | TrayCompanion::CMD_FPS_240
                | TrayCompanion::CMD_FPS_UNCAPPED => {
                    let new_fps = match cmd {
                        TrayCompanion::CMD_FPS_60 => 60,
                        TrayCompanion::CMD_FPS_144 => 144,
                        TrayCompanion::CMD_FPS_240 => 240,
                        _ => crate::config::UNLIMITED_FPS,
                    };
                    let mut cfg = crate::config::AppConfig::load();
                    cfg.target_fps = new_fps;
                    let _ = cfg.save();
                    spawn_self_with_args(&["--sync-settings"]);
                }
                TrayCompanion::CMD_TOGGLE_PRIVACY => {
                    let mut cfg = crate::config::AppConfig::load();
                    cfg.hide_server_ip = !cfg.hide_server_ip;
                    let _ = cfg.save();
                }
                TrayCompanion::CMD_REJOIN_LAST => {
                    if let Some(uri) = TrayCompanion::latest_rejoin_uri() {
                        spawn_self_with_args(&[&uri]);
                    }
                }
                TrayCompanion::CMD_COPY_LINK => {
                    if let Some(uri) = TrayCompanion::latest_rejoin_uri() {
                        let _ = TrayCompanion::copy_text_to_clipboard(&uri);
                    }
                }
                TrayCompanion::CMD_SHOW_SERVER_HUD => {
                    let cfg = crate::config::AppConfig::load();
                    if let Some((title, message)) = TrayCompanion::latest_hud_reshow_payload(&cfg) {
                        if !crate::launcher::gpu_driver::is_test_harness_active() {
                            let duration_arg =
                                format!("{:.2}", cfg.overlay_duration_secs.clamp(1.5, 15.0));
                            spawn_self_with_args(&[
                                "--notify-overlay",
                                &title,
                                &message,
                                &duration_arg,
                                cfg.overlay_position.as_cli_arg(),
                            ]);
                        }
                    }
                }
                TrayCompanion::CMD_KILL_ROBLOX => {
                    let _ = crate::launcher::process::kill_roblox_processes();
                }
                TrayCompanion::CMD_CLEAN_CACHE => {
                    std::thread::spawn(|| {
                        let (_res, summary) = TrayCompanion::clean_cache_with_summary(None);
                        if !crate::launcher::gpu_driver::is_test_harness_active() {
                            crate::launcher::notification::OsNotifier::send_notification(
                                "OxideStrap Cache Cleaned",
                                &summary,
                            );
                        }
                    });
                }
                cmd if (TrayCompanion::CMD_PROFILE_BASE..=TrayCompanion::CMD_PROFILE_MAX).contains(&cmd) => {
                    let action_opt = LAST_TRAY_MENU_MODEL.with(|cell| {
                        cell.borrow().as_ref().and_then(|m| {
                            m.profiles.iter().find(|p| p.cmd_id == cmd).map(|p| p.action.clone())
                        })
                    });
                    if let Some(action) = action_opt {
                        if TrayCompanion::apply_profile_action(&action).is_ok() {
                            spawn_self_with_args(&["--sync-settings"]);
                        }
                    }
                }
                cmd if (TrayCompanion::CMD_FAV_SERVER_BASE..=TrayCompanion::CMD_FAV_SERVER_MAX).contains(&cmd) => {
                    let uri_opt = LAST_TRAY_MENU_MODEL.with(|cell| {
                        cell.borrow().as_ref().and_then(|m| {
                            m.favorites.iter().find(|f| f.cmd_id == cmd).map(|f| f.uri.clone())
                        })
                    });
                    if let Some(uri) = uri_opt {
                        spawn_self_with_args(&[&uri]);
                    }
                }
                TrayCompanion::CMD_QUIT_TRAY => {
                    DestroyWindow(hwnd);
                }
                _ => {}
            }
        }

        unsafe extern "system" fn wnd_proc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            const TPM_RETURNCMD_FLAG: u32 = 0x0100;
            match msg {
                WM_TRAY_CALLBACK => {
                    let event = (lparam as u32) & 0xFFFF;
                    if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
                        spawn_self_with_args(&[]);
                    } else if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                        let mut pt: POINT = std::mem::zeroed();
                        GetCursorPos(&mut pt);
                        let hmenu = CreatePopupMenu();
                        if !hmenu.is_null() {
                            let is_running = crate::launcher::process::is_roblox_running();
                            let active_server = crate::launcher::server_tracker::ActiveServerState::load();
                            let all_active_sessions =
                                TrayCompanion::active_sessions_from_state(active_server.as_ref());
                            let state_raw = crate::config::AppState::load_raw();
                            let cfg = crate::config::AppConfig::load();
                            let rejoin_opt =
                                TrayCompanion::rejoin_uri_from(&all_active_sessions, &state_raw);
                            let active_sessions = if is_running {
                                &all_active_sessions[..]
                            } else {
                                &[]
                            };

                            let status_line = if let Some(s) = active_sessions.iter().find(|s| s.status == crate::config::ServerStatus::InGame) {
                                let loc = s.server_location.as_deref().unwrap_or("In Game");
                                match s.ping_ms {
                                    Some(ms) => format!("OxideStrap | {} ({} ms)", loc, ms),
                                    None => format!("OxideStrap | {}", loc),
                                }
                            } else if is_running {
                                "OxideStrap | Roblox Active".to_string()
                            } else {
                                "OxideStrap | Ready".to_string()
                            };
                            let status_lbl: Vec<u16> = format!("{}\0", status_line).encode_utf16().collect();
                            AppendMenuW(hmenu, MF_STRING | MF_GRAYED, 0, status_lbl.as_ptr());
                            AppendMenuW(hmenu, MF_SEPARATOR, 0, std::ptr::null());

                            let ui_lang = crate::ui::i18n::effective_language(&cfg);
                            let open_lbl: Vec<u16> = format!(
                                "{}\0",
                                crate::ui::i18n::tr(ui_lang, crate::ui::i18n::UiKey::TrayOpenOxideStrap)
                            )
                            .encode_utf16()
                            .collect();
                            AppendMenuW(hmenu, MF_STRING, TrayCompanion::CMD_OPEN_DASHBOARD, open_lbl.as_ptr());

                            let play_lbl: Vec<u16> = format!(
                                "{}\0",
                                crate::ui::i18n::tr(ui_lang, crate::ui::i18n::UiKey::TrayLaunchRoblox)
                            )
                            .encode_utf16()
                            .collect();
                            AppendMenuW(hmenu, MF_STRING, TrayCompanion::CMD_LAUNCH_PLAYER, play_lbl.as_ptr());

                            let studio_lbl: Vec<u16> = format!(
                                "{}\0",
                                crate::ui::i18n::tr(ui_lang, crate::ui::i18n::UiKey::TrayLaunchStudio)
                            )
                            .encode_utf16()
                            .collect();
                            AppendMenuW(hmenu, MF_STRING, TrayCompanion::CMD_LAUNCH_STUDIO, studio_lbl.as_ptr());

                            AppendMenuW(hmenu, MF_SEPARATOR, 0, std::ptr::null());

                            for (cmd_id, fps_val, lbl) in [
                                (TrayCompanion::CMD_FPS_60, 60u32, "Target FPS: 60\0"),
                                (TrayCompanion::CMD_FPS_144, 144u32, "Target FPS: 144\0"),
                                (TrayCompanion::CMD_FPS_240, 240u32, "Target FPS: 240\0"),
                                (TrayCompanion::CMD_FPS_UNCAPPED, crate::config::UNLIMITED_FPS, "Target FPS: Uncapped\0"),
                            ] {
                                let checked = if cfg.target_fps == fps_val { MF_CHECKED } else { MF_UNCHECKED };
                                let w: Vec<u16> = lbl.encode_utf16().collect();
                                AppendMenuW(hmenu, MF_STRING | checked, cmd_id, w.as_ptr());
                            }

                            let priv_checked = if cfg.hide_server_ip { MF_CHECKED } else { MF_UNCHECKED };
                            let priv_lbl: Vec<u16> = "Streamer Privacy Mode (Hide Server IP)\0".encode_utf16().collect();
                            AppendMenuW(hmenu, MF_STRING | priv_checked, TrayCompanion::CMD_TOGGLE_PRIVACY, priv_lbl.as_ptr());

                            let saved_profiles = crate::profiles::ProfileManager::list_profiles();
                            let dyn_model = TrayCompanion::build_dynamic_menu_model(&cfg, &state_raw, &saved_profiles);
                            LAST_TRAY_MENU_MODEL.with(|cell| {
                                *cell.borrow_mut() = Some(dyn_model.clone());
                            });

                            let hsub_profiles = CreatePopupMenu();
                            if !hsub_profiles.is_null() {
                                let mut added_saved_sep = false;
                                for item in &dyn_model.profiles {
                                    if !added_saved_sep
                                        && matches!(item.action, crate::tray::TrayProfileAction::SavedProfile(_))
                                    {
                                        AppendMenuW(hsub_profiles, MF_SEPARATOR, 0, std::ptr::null());
                                        added_saved_sep = true;
                                    }
                                    let chk = if item.checked { MF_CHECKED } else { MF_UNCHECKED };
                                    let lbl_w: Vec<u16> = format!(
                                        "{}\0",
                                        TrayCompanion::escape_win32_menu_label(&item.label)
                                    )
                                    .encode_utf16()
                                    .collect();
                                    AppendMenuW(hsub_profiles, MF_STRING | chk, item.cmd_id, lbl_w.as_ptr());
                                }
                                let sub_lbl: Vec<u16> = "Switch Profile / Preset\0".encode_utf16().collect();
                                if AppendMenuW(hmenu, MF_POPUP, hsub_profiles as usize, sub_lbl.as_ptr()) == 0 {
                                    DestroyMenu(hsub_profiles);
                                }
                            }

                            let hsub_favs = CreatePopupMenu();
                            if !hsub_favs.is_null() {
                                if dyn_model.favorites.is_empty() {
                                    let empty_lbl: Vec<u16> = "No Favorite Servers Yet\0".encode_utf16().collect();
                                    AppendMenuW(hsub_favs, MF_STRING | MF_GRAYED, 0, empty_lbl.as_ptr());
                                } else {
                                    for fav in &dyn_model.favorites {
                                        let lbl_w: Vec<u16> = format!(
                                            "{}\0",
                                            TrayCompanion::escape_win32_menu_label(&fav.label)
                                        )
                                        .encode_utf16()
                                        .collect();
                                        AppendMenuW(hsub_favs, MF_STRING, fav.cmd_id, lbl_w.as_ptr());
                                    }
                                }
                                let fav_sub_lbl: Vec<u16> = "Favorite Servers (1-Click Join)\0".encode_utf16().collect();
                                if AppendMenuW(hmenu, MF_POPUP, hsub_favs as usize, fav_sub_lbl.as_ptr()) == 0 {
                                    DestroyMenu(hsub_favs);
                                }
                            }

                            AppendMenuW(hmenu, MF_SEPARATOR, 0, std::ptr::null());

                            let rejoin_flags = if rejoin_opt.is_some() {
                                MF_STRING
                            } else {
                                MF_STRING | MF_GRAYED
                            };
                            let rejoin_lbl: Vec<u16> = "Rejoin Last Server\0".encode_utf16().collect();
                            AppendMenuW(hmenu, rejoin_flags, TrayCompanion::CMD_REJOIN_LAST, rejoin_lbl.as_ptr());

                            let copy_lbl: Vec<u16> = "Copy Current / Last Server Link\0".encode_utf16().collect();
                            AppendMenuW(hmenu, rejoin_flags, TrayCompanion::CMD_COPY_LINK, copy_lbl.as_ptr());

                            let hud_payload_opt = active_server
                                .as_ref()
                                .and_then(|s| s.format_hud_reshow_payload(&cfg))
                                .or_else(|| {
                                    crate::launcher::server_tracker::ActiveServerState::load_hud_reshow_payload(&cfg)
                                });
                            let hud_flags = if hud_payload_opt.is_some() {
                                MF_STRING
                            } else {
                                MF_STRING | MF_GRAYED
                            };
                            let hud_lbl: Vec<u16> = format!(
                                "{}\0",
                                crate::ui::i18n::tr(ui_lang, crate::ui::i18n::UiKey::TrayShowActiveServerHud)
                            )
                            .encode_utf16()
                            .collect();
                            AppendMenuW(hmenu, hud_flags, TrayCompanion::CMD_SHOW_SERVER_HUD, hud_lbl.as_ptr());

                            let clean_lbl: Vec<u16> = "Clean Cache & Logs\0".encode_utf16().collect();
                            AppendMenuW(hmenu, MF_STRING, TrayCompanion::CMD_CLEAN_CACHE, clean_lbl.as_ptr());

                            let kill_lbl: Vec<u16> = "Kill All Roblox Processes\0".encode_utf16().collect();
                            AppendMenuW(hmenu, MF_STRING, TrayCompanion::CMD_KILL_ROBLOX, kill_lbl.as_ptr());

                            AppendMenuW(hmenu, MF_SEPARATOR, 0, std::ptr::null());
                            let quit_lbl: Vec<u16> = format!(
                                "{}\0",
                                crate::ui::i18n::tr(ui_lang, crate::ui::i18n::UiKey::TrayQuit)
                            )
                            .encode_utf16()
                            .collect();
                            AppendMenuW(hmenu, MF_STRING, TrayCompanion::CMD_QUIT_TRAY, quit_lbl.as_ptr());

                            SetForegroundWindow(hwnd);
                            let selected = TrackPopupMenu(
                                hmenu,
                                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD_FLAG,
                                pt.x,
                                pt.y,
                                0,
                                hwnd,
                                std::ptr::null(),
                            );
                            PostMessageW(hwnd, WM_NULL, 0, 0);
                            DestroyMenu(hmenu);
                            if selected != 0 {
                                handle_menu_command(hwnd, selected as usize);
                            }
                            LAST_TRAY_MENU_MODEL.with(|cell| {
                                *cell.borrow_mut() = None;
                            });
                            if selected as usize != TrayCompanion::CMD_QUIT_TRAY {
                                crate::launcher::process::trim_current_process_working_set();
                            }
                        }
                    }
                    0
                }
                WM_COMMAND => {
                    let cmd = (wparam as usize) & 0xFFFF;
                    handle_menu_command(hwnd, cmd);
                    0
                }
                WM_DESTROY => {
                    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                    nid.hWnd = hwnd;
                    nid.uID = TRAY_UID;
                    Shell_NotifyIconW(NIM_DELETE, &mut nid);

                    TRAY_HICON.with(|cell| {
                        if let Some((icon, should_destroy)) = cell.borrow_mut().take() {
                            if should_destroy && !icon.is_null() {
                                DestroyIcon(icon);
                            }
                        }
                    });
                    PostQuitMessage(0);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }

        let class_name: Vec<u16> = "OxideStrapTrayClass\0".encode_utf16().collect();
        let window_name: Vec<u16> = "OxideStrap Tray\0".encode_utf16().collect();
        let hinstance = unsafe { GetModuleHandleW(std::ptr::null()) };

        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };

        unsafe {
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                window_name.as_ptr(),
                WS_OVERLAPPED,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinstance,
                std::ptr::null(),
            );

            if hwnd.is_null() {
                CloseHandle(mutex_handle);
                return Ok(());
            }

            let (hicon, should_destroy) = crate::launcher::notification::OsNotifier::load_app_hicon();
            TRAY_HICON.with(|cell| {
                *cell.borrow_mut() = Some((hicon, should_destroy));
            });

            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = TRAY_UID;
            nid.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
            nid.uCallbackMessage = WM_TRAY_CALLBACK;
            nid.hIcon = hicon;
            nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let tip: Vec<u16> = "OxideStrap - Tray Companion\0".encode_utf16().collect();
            for (i, &w) in tip.iter().take(127).enumerate() {
                nid.szTip[i] = w;
            }

            if Shell_NotifyIconW(NIM_ADD, &mut nid) != 0 {
                Shell_NotifyIconW(NIM_SETVERSION, &mut nid);
            }

            // Trim startup working-set pages once tray registration is complete before sleeping on GetMessageW
            crate::launcher::process::trim_current_process_working_set();

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            CloseHandle(mutex_handle);
        }

        Ok(())
    }

    #[cfg(not(windows))]
    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{TrayCompanion, TrayProfileAction};
    use crate::config::{AppConfig, AppState, Paths, ServerHistoryEntry};
    use crate::profiles::{BuiltInPreset, ProfileManager};

    #[test]
    fn test_tray_format_join_uri_and_distinct_cmd_ids() {
        assert_eq!(
            TrayCompanion::format_join_uri(123456, Some("job-guid-1")),
            "roblox://experiences/start?placeId=123456&gameInstanceId=job-guid-1"
        );
        assert_eq!(
            TrayCompanion::format_join_uri(123456, None),
            "roblox://experiences/start?placeId=123456"
        );
        let ids = [
            TrayCompanion::CMD_OPEN_DASHBOARD,
            TrayCompanion::CMD_LAUNCH_PLAYER,
            TrayCompanion::CMD_LAUNCH_STUDIO,
            TrayCompanion::CMD_REJOIN_LAST,
            TrayCompanion::CMD_COPY_LINK,
            TrayCompanion::CMD_KILL_ROBLOX,
            TrayCompanion::CMD_QUIT_TRAY,
            TrayCompanion::CMD_FPS_60,
            TrayCompanion::CMD_FPS_144,
            TrayCompanion::CMD_FPS_240,
            TrayCompanion::CMD_FPS_UNCAPPED,
            TrayCompanion::CMD_TOGGLE_PRIVACY,
            TrayCompanion::CMD_CLEAN_CACHE,
            TrayCompanion::CMD_SHOW_SERVER_HUD,
        ];
        let unique: std::collections::HashSet<usize> = ids.iter().copied().collect();
        assert_eq!(unique.len(), ids.len());
        assert!(ids.iter().all(|&id| id < TrayCompanion::CMD_PROFILE_BASE));
        assert!(TrayCompanion::CMD_PROFILE_MAX < TrayCompanion::CMD_FAV_SERVER_BASE);
    }

    #[test]
    fn test_tray_dynamic_menu_model_presets_profiles_and_favorites() {
        let mut cfg = AppConfig::default();
        cfg.active_profile_name = Some("ArenaPvP".to_string());
        cfg.hide_server_ip = true;

        let fav_with_job = ServerHistoryEntry {
            place_id: Some(1818),
            job_id: Some("job-fav-1".to_string()),
            game_name: Some("Doors & Rooms".to_string()),
            server_ip: "203.0.113.55".to_string(),
            location: "Tokyo, Japan".to_string(),
            ping_ms: Some(28),
            username: Some("Player1".to_string()),
            timestamp: 1000,
            ..Default::default()
        };
        let fav_place_only = ServerHistoryEntry {
            place_id: Some(920587237),
            job_id: None,
            game_name: Some("Adopt Me!".to_string()),
            server_ip: "198.51.100.44".to_string(),
            location: "Ashburn, US".to_string(),
            ping_ms: None,
            username: None,
            timestamp: 900,
            ..Default::default()
        };
        let fav_no_place = ServerHistoryEntry {
            place_id: None,
            job_id: None,
            game_name: Some("Unknown".to_string()),
            server_ip: "192.0.2.10".to_string(),
            location: "Unknown".to_string(),
            ping_ms: None,
            username: None,
            timestamp: 800,
            ..Default::default()
        };
        let non_fav = ServerHistoryEntry {
            place_id: Some(777),
            job_id: Some("job-nonfav".to_string()),
            game_name: Some("Not Fav".to_string()),
            server_ip: "192.0.2.20".to_string(),
            location: "London, UK".to_string(),
            ping_ms: Some(50),
            username: None,
            timestamp: 700,
            ..Default::default()
        };

        let mut state = AppState::default();
        state.favorite_servers.insert(fav_with_job.stable_id());
        state.favorite_servers.insert(fav_place_only.stable_id());
        state.favorite_servers.insert(fav_no_place.stable_id());
        state.server_history = vec![fav_with_job, fav_place_only, fav_no_place, non_fav];

        let saved = vec!["ArenaPvP".to_string(), "StudioChill".to_string()];
        let model = TrayCompanion::build_dynamic_menu_model(&cfg, &state, &saved);

        assert_eq!(model.profiles.len(), 6);
        assert_eq!(
            model.profiles[0].action,
            TrayProfileAction::BuiltIn(BuiltInPreset::BalancedDefault)
        );
        assert_eq!(model.profiles[0].cmd_id, TrayCompanion::CMD_PROFILE_BASE);
        assert!(!model.profiles[0].checked);
        assert_eq!(
            model.profiles[4].action,
            TrayProfileAction::SavedProfile("ArenaPvP".to_string())
        );
        assert!(model.profiles[4].checked);
        assert_eq!(model.profiles[4].cmd_id, TrayCompanion::CMD_PROFILE_BASE + 4);

        assert_eq!(model.favorites.len(), 2);
        assert_eq!(model.favorites[0].cmd_id, TrayCompanion::CMD_FAV_SERVER_BASE);
        assert_eq!(
            model.favorites[0].uri,
            "roblox://experiences/start?placeId=1818&gameInstanceId=job-fav-1"
        );
        assert!(!model.favorites[0].label.contains("203.0.113.55"));
        assert!(model.favorites[0].label.contains("Doors & Rooms"));
        assert_eq!(
            TrayCompanion::escape_win32_menu_label(&model.favorites[0].label),
            model.favorites[0].label.replace('&', "&&")
        );
        assert_eq!(
            model.favorites[1].uri,
            "roblox://experiences/start?placeId=920587237"
        );
    }

    #[test]
    fn test_tray_apply_profile_action_and_clean_cache_sandbox() {
        struct Guard(std::path::PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                Paths::set_test_roblox_versions_dir(None);
                Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let sandbox = std::env::temp_dir().join(format!("oxidestrap_tray_sb_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&sandbox);
        std::fs::create_dir_all(sandbox.join("profiles")).unwrap();
        let _guard = Guard(sandbox.clone());
        Paths::set_test_oxidestrap_dir(Some(sandbox.clone()));
        Paths::set_test_roblox_versions_dir(Some(sandbox.join("_test_roblox").join("Versions")));

        let mut base = AppConfig::default();
        base.place_profile_rules.insert(1818, "CustomPvP".to_string());
        base.pinned_player_version = Some("version-pin-1".to_string());
        base.save().unwrap();

        let mut custom = AppConfig::default();
        custom.target_fps = 144;
        ProfileManager::save_profile("CustomPvP", &custom).unwrap();

        let msg = TrayCompanion::apply_profile_action(&TrayProfileAction::BuiltIn(
            BuiltInPreset::CompetitiveFps,
        ))
        .unwrap();
        assert!(msg.contains("Competitive FPS"));
        let after_preset = AppConfig::load();
        assert_eq!(after_preset.target_fps, crate::config::UNLIMITED_FPS);
        assert_eq!(
            after_preset.place_profile_rules.get(&1818).map(String::as_str),
            Some("CustomPvP")
        );

        TrayCompanion::apply_profile_action(&TrayProfileAction::SavedProfile(
            "CustomPvP".to_string(),
        ))
        .unwrap();
        let after_saved = AppConfig::load();
        assert_eq!(after_saved.target_fps, 144);
        assert_eq!(
            after_saved.pinned_player_version.as_deref(),
            Some("version-pin-1")
        );

        let cache_base = sandbox.join("roblox_cache_base");
        std::fs::create_dir_all(cache_base.join("logs")).unwrap();
        std::fs::create_dir_all(cache_base.join("ClientSettings")).unwrap();
        std::fs::write(cache_base.join("logs").join("crash.dmp"), b"dumpdata").unwrap();
        std::fs::write(
            cache_base.join("ClientSettings").join("ClientAppSettings.json"),
            b"{}",
        )
        .unwrap();

        let (res, summary) = TrayCompanion::clean_cache_with_summary(Some(&cache_base));
        assert_eq!(res.files_deleted, 1);
        assert!(summary.contains("Freed"));
        assert!(cache_base
            .join("ClientSettings")
            .join("ClientAppSettings.json")
            .is_file());
    }

    #[test]
    fn test_tray_selective_clean_and_hud_reshow_payload() {
        let sandbox = std::env::temp_dir().join(format!(
            "oxidestrap_tray_m5_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&sandbox);
        let http_dir = sandbox.join("http");
        std::fs::create_dir_all(&http_dir).unwrap();
        std::fs::write(http_dir.join("cached.bin"), b"12345").unwrap();
        std::fs::write(sandbox.join("crash.dmp"), b"dump").unwrap();

        let mut cfg = AppConfig::default();
        cfg.clean_logs = false;
        cfg.clean_http_cache = false;
        cfg.clean_crash_dumps = true;
        let (res, summary) = TrayCompanion::clean_cache_with_config_and_summary(Some(&sandbox), &cfg);
        assert_eq!(res.files_deleted, 1);
        assert!(summary.contains("Freed"));
        assert!(http_dir.join("cached.bin").exists());

        let state_file = sandbox.join("active_server.json");
        struct Guard(std::path::PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                Paths::set_test_server_state_path(None);
                Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _g = Guard(sandbox.clone());
        Paths::set_test_oxidestrap_dir(Some(sandbox.clone()));
        Paths::set_test_server_state_path(Some(state_file));

        assert!(TrayCompanion::latest_hud_reshow_payload(&cfg).is_none());

        crate::launcher::server_tracker::ActiveServerState::set_in_game(
            "203.0.113.10",
            "Tokyo, Japan",
            Some(165),
            Some(std::process::id()),
        );
        cfg.hide_server_ip = true;
        let (title, msg) = TrayCompanion::latest_hud_reshow_payload(&cfg).unwrap();
        assert_eq!(title, "OxideStrap - Connected to Server");
        assert!(msg.contains("Tokyo, Japan"));
        assert!(msg.contains("[Hidden by Privacy Mode]"));
        assert!(msg.contains("(165 ms)"));
        assert!(!msg.contains("203.0.113.10"));

        drop(_g);
        let _ = std::fs::remove_dir_all(&sandbox);
    }
}
