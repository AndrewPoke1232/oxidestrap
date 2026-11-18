use std::path::PathBuf;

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

    /// Builds a direct `roblox://` rejoin link from active sessions or persisted server history.
    pub fn latest_rejoin_uri() -> Option<String> {
        let sessions = crate::launcher::server_tracker::ActiveServerState::get_active_sessions();
        if let Some((place, job)) = sessions.into_iter().find_map(|s| {
            s.place_id.map(|p| (p, s.job_id))
        }) {
            return Some(Self::format_join_uri(place, job.as_deref()));
        }

        let state = crate::config::AppState::load_raw();
        if let Some(place) = state.last_place_id {
            return Some(Self::format_join_uri(place, state.last_job_id.as_deref()));
        }
        state
            .server_history
            .first()
            .and_then(|e| e.place_id.map(|p| Self::format_join_uri(p, e.job_id.as_deref())))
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
            CW_USEDEFAULT, HICON, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED,
            MSG, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, WM_APP, WM_COMMAND,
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

        let _ = crate::config::Paths::ensure_directories();

        thread_local! {
            static TRAY_HICON: RefCell<Option<(HICON, bool)>> = const { RefCell::new(None) };
        }

        unsafe fn spawn_self_with_args(args: &[&str]) {
            let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("OxideStrap.exe"));
            let _ = std::process::Command::new(exe).args(args).spawn();
        }

        unsafe extern "system" fn wnd_proc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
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
                            let rejoin_opt = TrayCompanion::latest_rejoin_uri();
                            let cfg = crate::config::AppConfig::load();
                            let active_sessions = if is_running {
                                crate::launcher::server_tracker::ActiveServerState::get_active_sessions()
                            } else {
                                Vec::new()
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

                            let open_lbl: Vec<u16> = "Open OxideStrap Dashboard\0".encode_utf16().collect();
                            AppendMenuW(hmenu, MF_STRING, TrayCompanion::CMD_OPEN_DASHBOARD, open_lbl.as_ptr());

                            let play_lbl: Vec<u16> = "Launch Roblox Player\0".encode_utf16().collect();
                            AppendMenuW(hmenu, MF_STRING, TrayCompanion::CMD_LAUNCH_PLAYER, play_lbl.as_ptr());

                            let studio_lbl: Vec<u16> = "Launch Roblox Studio\0".encode_utf16().collect();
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

                            let kill_lbl: Vec<u16> = "Kill All Roblox Processes\0".encode_utf16().collect();
                            AppendMenuW(hmenu, MF_STRING, TrayCompanion::CMD_KILL_ROBLOX, kill_lbl.as_ptr());

                            AppendMenuW(hmenu, MF_SEPARATOR, 0, std::ptr::null());
                            let quit_lbl: Vec<u16> = "Quit OxideStrap Tray\0".encode_utf16().collect();
                            AppendMenuW(hmenu, MF_STRING, TrayCompanion::CMD_QUIT_TRAY, quit_lbl.as_ptr());

                            SetForegroundWindow(hwnd);
                            TrackPopupMenu(
                                hmenu,
                                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
                                pt.x,
                                pt.y,
                                0,
                                hwnd,
                                std::ptr::null(),
                            );
                            PostMessageW(hwnd, WM_NULL, 0, 0);
                            DestroyMenu(hmenu);
                        }
                    }
                    0
                }
                WM_COMMAND => {
                    let cmd = (wparam as usize) & 0xFFFF;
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
                        TrayCompanion::CMD_KILL_ROBLOX => {
                            let _ = crate::launcher::process::kill_roblox_processes();
                        }
                        TrayCompanion::CMD_QUIT_TRAY => {
                            DestroyWindow(hwnd);
                        }
                        _ => {}
                    }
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
    use super::TrayCompanion;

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
        ];
        let unique: std::collections::HashSet<usize> = ids.iter().copied().collect();
        assert_eq!(unique.len(), ids.len());
    }
}
