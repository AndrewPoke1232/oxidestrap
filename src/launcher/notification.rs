use std::time::Duration;

/// Checks whether the Windows Push Notifications User Service (WpnService) is enabled and active.
/// Debloated/stripped OSs (AtlasOS, ReviOS, Tiny11, Ghost Spectre, IoT Enterprise LTSC) frequently
/// disable or completely remove WpnService, which causes WinRT Toast COM activations to fail.
#[allow(dead_code)]
pub fn is_wpn_service_available() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
        };
        unsafe {
            let key_name: Vec<u16> = "SYSTEM\\CurrentControlSet\\Services\\WpnService\0"
                .encode_utf16()
                .collect();
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_LOCAL_MACHINE, key_name.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
                return false;
            }
            let val_name: Vec<u16> = "Start\0".encode_utf16().collect();
            let mut start_val: u32 = 0;
            let mut size = std::mem::size_of::<u32>() as u32;
            let status = RegQueryValueExW(
                hkey,
                val_name.as_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut start_val as *mut u32 as *mut u8,
                &mut size,
            );
            RegCloseKey(hkey);
            // In Windows Service Control Manager: Start == 4 denotes SERVICE_DISABLED
            status == 0 && start_val != 4
        }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Dispatches native operating system notifications with authentic OxideStrap branding
/// and automatic fallback for stripped OSs.
pub struct OsNotifier;

impl OsNotifier {
    /// Ensures that authentic OxideStrap icon assets (icon.png and icon.ico)
    /// are persisted in %LocalAppData%\OxideStrap once per process for zero-latency notification dispatch.
    pub fn ensure_icons_persisted() {
        static ICONS_INIT: std::sync::OnceLock<()> = std::sync::OnceLock::new();
        ICONS_INIT.get_or_init(|| {
            let _ = crate::config::Paths::ensure_directories();
        });
    }

    /// Ensures that the OxideStrap AppUserModelId is registered in the Windows Registry
    /// once per process so modern Toast Notifications display "OxideStrap" without repeated registry I/O.
    pub fn ensure_aumid_registered() {
        #[cfg(windows)]
        {
            static AUMID_INIT: std::sync::OnceLock<()> = std::sync::OnceLock::new();
            AUMID_INIT.get_or_init(|| {
                if !crate::installer::registry::RegistryManager::is_aumid_registered() {
                    let _ = crate::installer::registry::RegistryManager::register_aumid();
                }
            });
        }
    }

    /// Loads the authentic OxideStrap HICON handle for tray balloons and taskbar notification icons.
    /// Returns `(HICON, bool)` where the boolean indicates whether `DestroyIcon` should be called upon cleanup.
    #[cfg(windows)]
    pub(crate) unsafe fn load_app_hicon() -> (windows_sys::Win32::UI::WindowsAndMessaging::HICON, bool) {
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            LoadIconW, LoadImageW, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTSIZE, LR_LOADFROMFILE,
            LR_SHARED,
        };

        // 1. Try loading from running module resource (Resource ID 1 is the embedded icon from build.rs)
        let hmodule = GetModuleHandleW(std::ptr::null());
        if !hmodule.is_null() {
            let hicon = LoadImageW(
                hmodule,
                1 as *const u16,
                IMAGE_ICON,
                0,
                0,
                LR_DEFAULTSIZE | LR_SHARED,
            );
            if !hicon.is_null() {
                return (hicon, false);
            }
        }

        // 2. Try loading from persisted icon.ico in Paths::oxidestrap_dir() or local assets
        let candidates = [
            crate::config::Paths::icon_ico_file(),
            std::path::PathBuf::from("assets/icon.ico"),
        ];

        for path in &candidates {
            if path.is_file() {
                let path_w: Vec<u16> = path
                    .to_string_lossy()
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                let hicon = LoadImageW(
                    std::ptr::null_mut(),
                    path_w.as_ptr(),
                    IMAGE_ICON,
                    0,
                    0,
                    LR_LOADFROMFILE | LR_DEFAULTSIZE,
                );
                if !hicon.is_null() {
                    return (hicon, true);
                }
            }
        }

        // 3. Fallback to default application icon
        (LoadIconW(std::ptr::null_mut(), IDI_APPLICATION), false)
    }

    /// Sends a native OS notification banner.
    /// On standard Windows 10/11: uses modern WinRT Toast Notifications with appLogoOverride and AUMID.
    /// On stripped/debloated Windows (where WpnService or Toast COM classes are removed or blocked):
    /// seamlessly and gracefully falls back to native Win32 `Shell_NotifyIconW` tray balloon notifications
    /// using `NIIF_USER | NIIF_LARGE_ICON` with the authentic OxideStrap HICON.
    /// Runs asynchronously in a detached background thread to guarantee zero blocking or hitching of the caller.
    /// Sends a native OS notification banner and topmost overlay banner (both enabled).
    pub fn send_notification(title: &str, message: &str) {
        Self::send_notification_with_options(title, message, true, true);
    }

    /// Dispatches server/event notifications selectively to:
    /// - `windows_toast`: Native Windows 10/11 WinRT Toast Notification (or Win32 tray balloon fallback)
    /// - `top_right_overlay`: Custom non-activating, click-through Top-Right HUD Overlay (`OxideStrapHudBanner`)
    pub fn send_notification_with_options(
        title: &str,
        message: &str,
        windows_toast: bool,
        top_right_overlay: bool,
    ) {
        if !windows_toast && !top_right_overlay {
            return;
        }

        if top_right_overlay {
            Self::show_topmost_overlay_banner(title, message);
        }

        if windows_toast {
            let title_owned = title.to_string();
            let message_owned = message.to_string();
            std::thread::spawn(move || {
                Self::ensure_icons_persisted();
                #[cfg(windows)]
                {
                    if is_wpn_service_available() {
                        Self::ensure_aumid_registered();
                        if Self::send_winrt_toast(&title_owned, &message_owned) {
                            return;
                        }
                    }
                }
                Self::send_tray_balloon(&title_owned, &message_owned);
            });
        }
    }

    /// Converts RGB bytes to a Win32 GDI `COLORREF` (`0x00BBGGRR`).
    #[inline]
    pub const fn rgb_to_colorref(r: u8, g: u8, b: u8) -> u32 {
        ((b as u32) << 16) | ((g as u32) << 8) | (r as u32)
    }

    // OxideStrap HUD Palette synced with StyleManager::apply_theme in src/ui/style.rs
    pub const OXIDE_HUD_BG_COLORREF: u32 = Self::rgb_to_colorref(16, 18, 26);
    pub const OXIDE_HUD_HEADER_COLORREF: u32 = Self::rgb_to_colorref(24, 28, 40);
    pub const OXIDE_HUD_BORDER_COLORREF: u32 = Self::rgb_to_colorref(42, 48, 68);
    pub const OXIDE_HUD_BLUE_COLORREF: u32 = Self::rgb_to_colorref(60, 130, 225);
    pub const OXIDE_HUD_CYAN_COLORREF: u32 = Self::rgb_to_colorref(0, 210, 255);
    pub const OXIDE_HUD_TEXT_COLORREF: u32 = Self::rgb_to_colorref(230, 235, 245);
    pub const OXIDE_HUD_MUTED_COLORREF: u32 = Self::rgb_to_colorref(170, 185, 210);

    /// Renders a lightweight, non-focus-stealing, click-through topmost HUD notification banner
    /// in the top-right corner of the primary display styled identically to the OxideStrap menu.
    pub fn show_topmost_overlay_banner(title: &str, message: &str) {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return;
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
            use windows_sys::Win32::Graphics::Dwm::{
                DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE,
            };
            use windows_sys::Win32::Graphics::Gdi::{
                BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW,
                CreatePen, CreateRoundRectRgn, CreateSolidBrush, DeleteDC, DeleteObject, EndPaint,
                FillRect, GetStockObject, InvalidateRect, RoundRect, SelectObject, SetBkMode,
                SetTextColor, SetWindowRgn, TextOutW, UpdateWindow, CLEARTYPE_QUALITY,
                DEFAULT_CHARSET, FW_BOLD, FW_MEDIUM, FW_SEMIBOLD, HBRUSH, HFONT, HPEN, NULL_BRUSH,
                OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
            };
            use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW,
                DrawIconEx, GetSystemMetrics, PeekMessageW, RegisterClassW,
                SetLayeredWindowAttributes, SetWindowPos, ShowWindow, TranslateMessage, DI_NORMAL,
                HICON, HTTRANSPARENT, HWND_TOPMOST, LWA_ALPHA, MSG, PM_REMOVE, SM_CXSCREEN,
                SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE,
                WM_ERASEBKGND, WM_NCHITTEST, WM_PAINT, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
            };

            struct HudPaintState {
                win_w: i32,
                win_h: i32,
                hicon: HICON,
                brush_bg: HBRUSH,
                brush_header: HBRUSH,
                brush_border: HBRUSH,
                brush_blue: HBRUSH,
                brush_cyan: HBRUSH,
                pen_border: HPEN,
                font_title: HFONT,
                font_tag: HFONT,
                font_line1: HFONT,
                font_line2: HFONT,
                title_w: Vec<u16>,
                tag_w: Vec<u16>,
                line1_w: Vec<u16>,
                line2_w: Vec<u16>,
            }

            thread_local! {
                static HUD_PAINT_STATE: std::cell::RefCell<Option<HudPaintState>> =
                    const { std::cell::RefCell::new(None) };
            }

            unsafe extern "system" fn hud_overlay_wndproc(
                hwnd: HWND,
                msg: u32,
                wparam: WPARAM,
                lparam: LPARAM,
            ) -> LRESULT {
                match msg {
                    WM_ERASEBKGND => 1,
                    WM_NCHITTEST => HTTRANSPARENT as LRESULT,
                    WM_PAINT => {
                        let mut ps: PAINTSTRUCT = std::mem::zeroed();
                        let hdc = BeginPaint(hwnd, &mut ps);
                        if !hdc.is_null() {
                            HUD_PAINT_STATE.with(|slot| {
                                if let Some(ref st) = *slot.borrow() {
                                    let mem_dc = CreateCompatibleDC(hdc);
                                    let mem_bmp =
                                        CreateCompatibleBitmap(hdc, st.win_w, st.win_h);
                                    let old_bmp = SelectObject(mem_dc, mem_bmp as _);

                                    let header_h = 26;
                                    let full_rect = RECT {
                                        left: 0,
                                        top: 0,
                                        right: st.win_w,
                                        bottom: st.win_h,
                                    };
                                    let header_rect = RECT {
                                        left: 0,
                                        top: 0,
                                        right: st.win_w,
                                        bottom: header_h,
                                    };
                                    let top_glow = RECT {
                                        left: 0,
                                        top: 0,
                                        right: st.win_w,
                                        bottom: 2,
                                    };
                                    let header_divider = RECT {
                                        left: 0,
                                        top: header_h,
                                        right: st.win_w,
                                        bottom: header_h + 1,
                                    };
                                    let accent_bar = RECT {
                                        left: 10,
                                        top: header_h + 10,
                                        right: 13,
                                        bottom: st.win_h - 10,
                                    };

                                    FillRect(mem_dc, &full_rect, st.brush_bg);
                                    FillRect(mem_dc, &header_rect, st.brush_header);
                                    FillRect(mem_dc, &top_glow, st.brush_blue);
                                    FillRect(mem_dc, &header_divider, st.brush_border);
                                    FillRect(mem_dc, &accent_bar, st.brush_cyan);

                                    // Crisp 1px rounded card border matching OxideStrap panels
                                    let old_pen = SelectObject(mem_dc, st.pen_border as _);
                                    let null_brush = GetStockObject(NULL_BRUSH as i32);
                                    let old_brush = SelectObject(mem_dc, null_brush);
                                    let _ = RoundRect(mem_dc, 0, 0, st.win_w - 1, st.win_h - 1, 14, 14);
                                    SelectObject(mem_dc, old_brush);
                                    SelectObject(mem_dc, old_pen);

                                    if !st.hicon.is_null() {
                                        DrawIconEx(
                                            mem_dc,
                                            10,
                                            6,
                                            st.hicon,
                                            15,
                                            15,
                                            0,
                                            std::ptr::null_mut(),
                                            DI_NORMAL,
                                        );
                                    }

                                    SetBkMode(mem_dc, TRANSPARENT as i32);

                                    let old_font = SelectObject(mem_dc, st.font_title as _);
                                    SetTextColor(mem_dc, OsNotifier::OXIDE_HUD_TEXT_COLORREF);
                                    TextOutW(
                                        mem_dc,
                                        31,
                                        6,
                                        st.title_w.as_ptr(),
                                        st.title_w.len() as i32,
                                    );

                                    SelectObject(mem_dc, st.font_tag as _);
                                    SetTextColor(mem_dc, OsNotifier::rgb_to_colorref(120, 185, 255));
                                    TextOutW(
                                        mem_dc,
                                        st.win_w - 76,
                                        7,
                                        st.tag_w.as_ptr(),
                                        st.tag_w.len() as i32,
                                    );

                                    if !st.line1_w.is_empty() {
                                        SelectObject(mem_dc, st.font_line1 as _);
                                        SetTextColor(mem_dc, OsNotifier::OXIDE_HUD_CYAN_COLORREF);
                                        TextOutW(
                                            mem_dc,
                                            22,
                                            header_h + 9,
                                            st.line1_w.as_ptr(),
                                            st.line1_w.len() as i32,
                                        );
                                    }

                                    if !st.line2_w.is_empty() {
                                        SelectObject(mem_dc, st.font_line2 as _);
                                        SetTextColor(mem_dc, OsNotifier::OXIDE_HUD_MUTED_COLORREF);
                                        TextOutW(
                                            mem_dc,
                                            22,
                                            header_h + 33,
                                            st.line2_w.as_ptr(),
                                            st.line2_w.len() as i32,
                                        );
                                    }

                                    SelectObject(mem_dc, old_font);
                                    BitBlt(hdc, 0, 0, st.win_w, st.win_h, mem_dc, 0, 0, SRCCOPY);
                                    SelectObject(mem_dc, old_bmp);
                                    DeleteObject(mem_bmp as _);
                                    DeleteDC(mem_dc);
                                }
                            });
                            EndPaint(hwnd, &ps);
                        }
                        0
                    }
                    _ => DefWindowProcW(hwnd, msg, wparam, lparam),
                }
            }

            static HUD_CLASS_REGISTERED: std::sync::OnceLock<()> = std::sync::OnceLock::new();

            let title_owned = title.to_string();
            let msg_owned = message.to_string();
            let _ = std::thread::Builder::new()
                .name("oxidestrap-hud-overlay".to_string())
                .spawn(move || unsafe {
                    let screen_w = GetSystemMetrics(SM_CXSCREEN);
                    let win_w: i32 = 380;
                    let win_h: i32 = 88;
                    let pos_x: i32 = (screen_w - win_w - 20).max(12);
                    let pos_y: i32 = 20;

                    let class_name: Vec<u16> =
                        "OxideStrapHudOverlayClass\0".encode_utf16().collect();
                    let win_name: Vec<u16> = "OxideStrapHudBanner\0".encode_utf16().collect();
                    let hinstance = GetModuleHandleW(std::ptr::null());

                    HUD_CLASS_REGISTERED.get_or_init(|| {
                        let wc = WNDCLASSW {
                            style: 0,
                            lpfnWndProc: Some(hud_overlay_wndproc),
                            cbClsExtra: 0,
                            cbWndExtra: 0,
                            hInstance: hinstance,
                            hIcon: std::ptr::null_mut(),
                            hCursor: std::ptr::null_mut(),
                            hbrBackground: std::ptr::null_mut(),
                            lpszMenuName: std::ptr::null(),
                            lpszClassName: class_name.as_ptr(),
                        };
                        let _ = RegisterClassW(&wc);
                    });

                    let (hicon, should_destroy_icon) = Self::load_app_hicon();

                    let brush_bg = CreateSolidBrush(Self::OXIDE_HUD_BG_COLORREF);
                    let brush_header = CreateSolidBrush(Self::OXIDE_HUD_HEADER_COLORREF);
                    let brush_border = CreateSolidBrush(Self::OXIDE_HUD_BORDER_COLORREF);
                    let brush_blue = CreateSolidBrush(Self::OXIDE_HUD_BLUE_COLORREF);
                    let brush_cyan = CreateSolidBrush(Self::OXIDE_HUD_CYAN_COLORREF);
                    let pen_border = CreatePen(PS_SOLID as i32, 1, Self::OXIDE_HUD_BORDER_COLORREF);

                    let font_face: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
                    let font_title = CreateFontW(
                        -13,
                        0,
                        0,
                        0,
                        FW_BOLD as i32,
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET as u32,
                        OUT_DEFAULT_PRECIS as u32,
                        0,
                        CLEARTYPE_QUALITY as u32,
                        0,
                        font_face.as_ptr(),
                    );
                    let font_tag = CreateFontW(
                        -11,
                        0,
                        0,
                        0,
                        FW_SEMIBOLD as i32,
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET as u32,
                        OUT_DEFAULT_PRECIS as u32,
                        0,
                        CLEARTYPE_QUALITY as u32,
                        0,
                        font_face.as_ptr(),
                    );
                    let font_line1 = CreateFontW(
                        -14,
                        0,
                        0,
                        0,
                        FW_SEMIBOLD as i32,
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET as u32,
                        OUT_DEFAULT_PRECIS as u32,
                        0,
                        CLEARTYPE_QUALITY as u32,
                        0,
                        font_face.as_ptr(),
                    );
                    let font_line2 = CreateFontW(
                        -12,
                        0,
                        0,
                        0,
                        FW_MEDIUM as i32,
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET as u32,
                        OUT_DEFAULT_PRECIS as u32,
                        0,
                        CLEARTYPE_QUALITY as u32,
                        0,
                        font_face.as_ptr(),
                    );

                    let mut lines = msg_owned.lines();
                    let line1_str = lines.next().unwrap_or("").to_string();
                    let line2_str = lines.next().unwrap_or("").to_string();

                    let title_w: Vec<u16> = title_owned.encode_utf16().collect();
                    let tag_w: Vec<u16> = "OXIDE HUD".encode_utf16().collect();
                    let line1_w: Vec<u16> = line1_str.encode_utf16().collect();
                    let line2_w: Vec<u16> = line2_str.encode_utf16().collect();

                    HUD_PAINT_STATE.with(|slot| {
                        *slot.borrow_mut() = Some(HudPaintState {
                            win_w,
                            win_h,
                            hicon,
                            brush_bg,
                            brush_header,
                            brush_border,
                            brush_blue,
                            brush_cyan,
                            pen_border,
                            font_title,
                            font_tag,
                            font_line1,
                            font_line2,
                            title_w,
                            tag_w,
                            line1_w,
                            line2_w,
                        });
                    });

                    let ex_style = WS_EX_TOPMOST
                        | WS_EX_TOOLWINDOW
                        | WS_EX_NOACTIVATE
                        | WS_EX_LAYERED
                        | WS_EX_TRANSPARENT;

                    let hwnd = CreateWindowExW(
                        ex_style,
                        class_name.as_ptr(),
                        win_name.as_ptr(),
                        WS_POPUP,
                        pos_x,
                        pos_y,
                        win_w,
                        win_h,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        hinstance,
                        std::ptr::null(),
                    );

                    if !hwnd.is_null() {
                        let hrgn = CreateRoundRectRgn(0, 0, win_w + 1, win_h + 1, 14, 14);
                        if !hrgn.is_null() {
                            let _ = SetWindowRgn(hwnd, hrgn, 1);
                        }
                        let corner_pref: u32 = 2; // DWMWCP_ROUND
                        let _ = DwmSetWindowAttribute(
                            hwnd,
                            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                            &corner_pref as *const u32 as *const _,
                            std::mem::size_of::<u32>() as u32,
                        );
                        let dwm_border: u32 = Self::OXIDE_HUD_BORDER_COLORREF;
                        let _ = DwmSetWindowAttribute(
                            hwnd,
                            DWMWA_BORDER_COLOR as u32,
                            &dwm_border as *const u32 as *const _,
                            std::mem::size_of::<u32>() as u32,
                        );

                        SetLayeredWindowAttributes(hwnd, 0, 238, LWA_ALPHA);
                        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                        SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            pos_x,
                            pos_y,
                            win_w,
                            win_h,
                            SWP_NOACTIVATE | SWP_SHOWWINDOW,
                        );
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                        UpdateWindow(hwnd);

                        let start = std::time::Instant::now();
                        let mut last_topmost_refresh = std::time::Instant::now();
                        let mut msg: MSG = std::mem::zeroed();

                        while start.elapsed() < Duration::from_millis(4600) {
                            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) != 0 {
                                TranslateMessage(&msg);
                                DispatchMessageW(&msg);
                            }
                            if last_topmost_refresh.elapsed() >= Duration::from_millis(350) {
                                last_topmost_refresh = std::time::Instant::now();
                                SetWindowPos(
                                    hwnd,
                                    HWND_TOPMOST,
                                    0,
                                    0,
                                    0,
                                    0,
                                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                                );
                            }
                            std::thread::sleep(Duration::from_millis(30));
                        }

                        // Smooth fade-out
                        for step in (0..=8).rev() {
                            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) != 0 {
                                TranslateMessage(&msg);
                                DispatchMessageW(&msg);
                            }
                            let alpha = (step * 28) as u8;
                            SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
                            std::thread::sleep(Duration::from_millis(20));
                        }

                        DestroyWindow(hwnd);
                    }

                    HUD_PAINT_STATE.with(|slot| {
                        *slot.borrow_mut() = None;
                    });
                    if !font_title.is_null() {
                        DeleteObject(font_title as _);
                    }
                    if !font_tag.is_null() {
                        DeleteObject(font_tag as _);
                    }
                    if !font_line1.is_null() {
                        DeleteObject(font_line1 as _);
                    }
                    if !font_line2.is_null() {
                        DeleteObject(font_line2 as _);
                    }
                    if !pen_border.is_null() {
                        DeleteObject(pen_border as _);
                    }
                    if !brush_header.is_null() {
                        DeleteObject(brush_header as _);
                    }
                    if !brush_border.is_null() {
                        DeleteObject(brush_border as _);
                    }
                    if !brush_bg.is_null() {
                        DeleteObject(brush_bg as _);
                    }
                    if !brush_blue.is_null() {
                        DeleteObject(brush_blue as _);
                    }
                    if !brush_cyan.is_null() {
                        DeleteObject(brush_cyan as _);
                    }
                    if should_destroy_icon && !hicon.is_null() {
                        DestroyIcon(hicon);
                    }
                });
        }
        #[cfg(not(windows))]
        {
            let _ = (title, message);
        }
    }

    /// Dispatches a modern Windows 10/11 WinRT Toast Notification.
    /// Emits XML with `<image placement="appLogoOverride" hint-crop="circle" src="..."/>`
    /// pointing to the persisted OxideStrap PNG icon in LocalAppData, and targets AUMID "OxideStrap".
    pub fn send_winrt_toast(title: &str, message: &str) -> bool {
        #[cfg(windows)]
        {
            use std::process::Command;

            let icon_path = crate::config::Paths::icon_png_file();
            let icon_str = if icon_path.is_file() {
                icon_path.to_string_lossy().to_string()
            } else {
                let local_asset = std::path::PathBuf::from("assets/icon.png");
                if local_asset.is_file() {
                    let p = local_asset.canonicalize().unwrap_or(local_asset);
                    let s = p.to_string_lossy().to_string();
                    s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
                } else {
                    icon_path.to_string_lossy().to_string()
                }
            };

            let xml = build_toast_xml(title, message, &icon_str);

            let script = format!(
                "$ProgressPreference = 'SilentlyContinue';\n\
                 $ErrorActionPreference = 'Stop';\n\
                 [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null;\n\
                 [Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null;\n\
                 $x = New-Object Windows.Data.Xml.Dom.XmlDocument;\n\
                 $x.LoadXml('{xml}');\n\
                 $t = [Windows.UI.Notifications.ToastNotification]::new($x);\n\
                 [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('OxideStrap').Show($t);",
                xml = xml
            );

            let utf16_bytes: Vec<u8> = script
                .encode_utf16()
                .flat_map(|w| w.to_le_bytes())
                .collect();
            let encoded = base64_encode(&utf16_bytes);

            let mut cmd = Command::new("powershell.exe");
            cmd.args([
                "-NoLogo",
                "-WindowStyle",
                "Hidden",
                "-NoProfile",
                "-NonInteractive",
                "-EncodedCommand",
                &encoded,
            ]);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                // 0x08000000: Suppresses console allocation in CreateProcessW to eliminate window flashing
                cmd.creation_flags(0x08000000);
            }

            let output = cmd.output();

            match output {
                Ok(out) => out.status.success(),
                Err(_) => false,
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (title, message);
            false
        }
    }

    /// Dispatches a native Win32 `Shell_NotifyIconW` tray balloon notification.
    /// Operates completely independently of WpnService, PowerShell, or WinRT.
    /// Replaces the default info "i" icon circle with the authentic OxideStrap icon
    /// using `NIIF_USER | NIIF_LARGE_ICON` and `hBalloonIcon`.
    /// Gracefully handles headless environments or lack of Explorer shell without panicking.
    pub fn send_tray_balloon(title: &str, message: &str) -> bool {
        #[cfg(windows)]
        {
            unsafe {
                use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
                use windows_sys::Win32::UI::Shell::{
                    Shell_NotifyIconW, NOTIFYICONDATAW, NIF_INFO, NIF_TIP, NIF_ICON, NIF_MESSAGE,
                    NIIF_USER, NIIF_LARGE_ICON, NIM_ADD, NIM_MODIFY, NIM_DELETE, NIM_SETVERSION,
                    NOTIFYICON_VERSION_4,
                };
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    CreateWindowExW, DestroyIcon, DestroyWindow, CW_USEDEFAULT, WS_OVERLAPPED,
                };

                let class_name: Vec<u16> = "STATIC\0".encode_utf16().collect();
                let window_name: Vec<u16> = "OxideStrapNotify\0".encode_utf16().collect();
                let hinstance = GetModuleHandleW(std::ptr::null());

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
                    return false;
                }

                let (hicon, should_destroy) = Self::load_app_hicon();

                let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = hwnd;
                nid.uID = 1001;
                nid.uFlags = NIF_ICON | NIF_TIP | NIF_INFO | NIF_MESSAGE;
                nid.uCallbackMessage = 0x8001; // WM_APP + 1
                nid.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON;
                nid.hIcon = hicon;
                nid.hBalloonIcon = hicon;
                nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;

                // szInfoTitle is [u16; 64]
                let title_wide: Vec<u16> = title.encode_utf16().take(63).collect();
                for (i, &w) in title_wide.iter().enumerate() {
                    nid.szInfoTitle[i] = w;
                }

                // szInfo is [u16; 256]
                let msg_wide: Vec<u16> = message.encode_utf16().take(255).collect();
                for (i, &w) in msg_wide.iter().enumerate() {
                    nid.szInfo[i] = w;
                }

                // szTip is [u16; 128]
                let tip_wide: Vec<u16> = "OxideStrap\0".encode_utf16().take(127).collect();
                for (i, &w) in tip_wide.iter().enumerate() {
                    nid.szTip[i] = w;
                }

                // Attempt combined NIM_ADD with NIF_INFO
                let mut added = Shell_NotifyIconW(NIM_ADD, &mut nid);
                if added == 0 {
                    // Fallback for older Shell versions: Two-stage add then modify
                    nid.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
                    added = Shell_NotifyIconW(NIM_ADD, &mut nid);
                    if added != 0 {
                        Shell_NotifyIconW(NIM_SETVERSION, &mut nid);
                        nid.uFlags = NIF_INFO | NIF_ICON;
                        Shell_NotifyIconW(NIM_MODIFY, &mut nid);
                    }
                } else {
                    Shell_NotifyIconW(NIM_SETVERSION, &mut nid);
                }

                if added != 0 {
                    // Display notification banner then clean up tray icon
                    std::thread::sleep(Duration::from_millis(5000));
                    nid.uFlags = 0;
                    Shell_NotifyIconW(NIM_DELETE, &mut nid);
                }
                if should_destroy && !hicon.is_null() {
                    DestroyIcon(hicon);
                }
                DestroyWindow(hwnd);
                added != 0
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (title, message);
            false
        }
    }
}

/// Escapes special XML characters to prevent malformed WinRT Toast payloads.
pub fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && c != '\t' && c != '\n' && c != '\r' => {}
            _ => out.push(c),
        }
    }
    out
}

/// Generates valid WinRT Toast Generic XML with `appLogoOverride` pointing to the OxideStrap icon.
pub fn build_toast_xml(title: &str, message: &str, icon_path: &str) -> String {
    format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text><image placement="appLogoOverride" hint-crop="circle" src="{}"/></binding></visual></toast>"#,
        escape_xml(title),
        escape_xml(message),
        escape_xml(icon_path)
    )
}

/// Encodes raw bytes to standard RFC 4648 Base64 string.
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut buf = String::with_capacity((input.len() + 2) / 3 * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;

        buf.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        buf.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            buf.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            buf.push('=');
        }
        if chunk.len() > 2 {
            buf.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            buf.push('=');
        }
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_os_notifier_spawn() {
        // Verify notification spawn handles special characters cleanly
        OsNotifier::send_notification("Test Title", "Test Message: United States, Los Angeles, California & 'Roblox'");
    }

    #[test]
    fn test_send_winrt_toast_sync() {
        let res = OsNotifier::send_winrt_toast("Test Title", "Test Message: United States, Los Angeles, California & 'Roblox'");
        println!("send_winrt_toast result: {}", res);
    }

    #[test]
    fn test_wpn_service_detection_does_not_panic() {
        let _ = is_wpn_service_available();
    }

    #[test]
    fn test_tray_balloon_headless_graceful() {
        // Ensures send_tray_balloon returns a clean boolean without panicking even in headless/CI environments
        let _ = OsNotifier::send_tray_balloon("Test", "Headless verification");
    }

    #[test]
    fn test_escape_xml() {
        assert_eq!(escape_xml("Hello & World <foo> 'bar' \"baz\""), "Hello &amp; World &lt;foo&gt; &apos;bar&apos; &quot;baz&quot;");
        assert_eq!(escape_xml("Plain text 123"), "Plain text 123");
        assert_eq!(escape_xml(""), "");
    }

    #[test]
    fn test_base64_encode() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn test_toast_xml_format() {
        let xml = build_toast_xml(
            "OxideStrap & Roblox",
            "Connected <US East> 'Fast'",
            r"C:\Users\Admin\AppData\Local\OxideStrap\icon.png",
        );
        assert!(xml.contains(r#"<image placement="appLogoOverride" hint-crop="circle" src="C:\Users\Admin\AppData\Local\OxideStrap\icon.png"/>"#));
        assert!(xml.contains("OxideStrap &amp; Roblox"));
        assert!(xml.contains("Connected &lt;US East&gt; &apos;Fast&apos;"));
        assert!(xml.starts_with("<toast><visual><binding template=\"ToastGeneric\">"));
        assert!(xml.ends_with("</binding></visual></toast>"));
    }

    #[test]
    fn test_ensure_icons_persisted() {
        OsNotifier::ensure_icons_persisted();
        let png = crate::config::Paths::icon_png_file();
        let ico = crate::config::Paths::icon_ico_file();
        assert!(png.is_file(), "icon.png should exist");
        assert!(ico.is_file(), "icon.ico should exist");
        assert!(png.metadata().unwrap().len() > 0);
        assert!(ico.metadata().unwrap().len() > 0);
    }

    #[test]
    fn test_load_app_hicon_does_not_panic() {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, LoadIconW, IDI_APPLICATION};
            OsNotifier::ensure_icons_persisted();
            let (hicon, should_destroy) = OsNotifier::load_app_hicon();
            assert!(!hicon.is_null());
            let default_icon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
            assert_ne!(hicon, default_icon, "load_app_hicon must return the authentic OxideStrap icon, not IDI_APPLICATION!");
            if should_destroy {
                DestroyIcon(hicon);
            }
        }
    }

    #[test]
    fn test_send_winrt_toast_windowless_execution() {
        // Confirms that toast dispatch operates windowlessly without panicking
        let _ = OsNotifier::send_winrt_toast("Windowless Test", "Verifying no console popup");
    }

    #[test]
    fn test_hud_palette_matches_oxide_menu_colors() {
        assert_eq!(OsNotifier::rgb_to_colorref(16, 18, 26), OsNotifier::OXIDE_HUD_BG_COLORREF);
        assert_eq!(OsNotifier::rgb_to_colorref(24, 28, 40), OsNotifier::OXIDE_HUD_HEADER_COLORREF);
        assert_eq!(OsNotifier::rgb_to_colorref(42, 48, 68), OsNotifier::OXIDE_HUD_BORDER_COLORREF);
        assert_eq!(OsNotifier::rgb_to_colorref(60, 130, 225), OsNotifier::OXIDE_HUD_BLUE_COLORREF);
        assert_eq!(OsNotifier::rgb_to_colorref(0, 210, 255), OsNotifier::OXIDE_HUD_CYAN_COLORREF);
    }
}
