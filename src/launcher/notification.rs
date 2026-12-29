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

    fn dispatch_windows_toast_sync(title: &str, message: &str) {
        let cfg = crate::config::AppConfig::load();
        let ui_lang = crate::ui::i18n::effective_language(&cfg);
        let title_owned = localize_desktop_notification_title(title, ui_lang);
        let formal_msg = format_alert_message_with_formal_options(
            title,
            message,
            cfg.overlay_show_formal_country_name,
            cfg.overlay_show_formal_state_name,
        );
        let message_owned = localize_desktop_notification_message(&formal_msg, ui_lang);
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
                Self::dispatch_windows_toast_sync(&title_owned, &message_owned);
            });
        }
    }

    /// Synchronous/blocking notification dispatch for pre-exit alerts (e.g., `--watch` crash notices)
    /// so process exit never kills a notification mid-flight or leaks a ghost tray icon.
    pub fn send_notification_sync(
        title: &str,
        message: &str,
        windows_toast: bool,
        top_right_overlay: bool,
    ) {
        if !windows_toast && !top_right_overlay {
            return;
        }
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return;
        }
        if top_right_overlay {
            Self::show_topmost_overlay_banner(title, message);
        }
        if windows_toast {
            Self::dispatch_windows_toast_sync(title, message);
        }
    }

    /// Converts RGB bytes to a Win32 GDI `COLORREF` (`0x00BBGGRR`).
    #[inline]
    pub const fn rgb_to_colorref(r: u8, g: u8, b: u8) -> u32 {
        ((b as u32) << 16) | ((g as u32) << 8) | (r as u32)
    }

    // OxideStrap HUD Palette synced with StyleManager::apply_theme in src/ui/style.rs
    #[allow(dead_code)]
    pub const OXIDE_HUD_BG_COLORREF: u32 = Self::rgb_to_colorref(16, 18, 26);
    #[allow(dead_code)]
    pub const OXIDE_HUD_HEADER_COLORREF: u32 = Self::rgb_to_colorref(24, 28, 40);
    #[allow(dead_code)]
    pub const OXIDE_HUD_BORDER_COLORREF: u32 = Self::rgb_to_colorref(42, 48, 68);
    #[allow(dead_code)]
    pub const OXIDE_HUD_BLUE_COLORREF: u32 = Self::rgb_to_colorref(60, 130, 225);
    #[allow(dead_code)]
    pub const OXIDE_HUD_CYAN_COLORREF: u32 = Self::rgb_to_colorref(0, 210, 255);
    #[allow(dead_code)]
    pub const OXIDE_HUD_TEXT_COLORREF: u32 = Self::rgb_to_colorref(230, 235, 245);
    #[allow(dead_code)]
    pub const OXIDE_HUD_MUTED_COLORREF: u32 = Self::rgb_to_colorref(170, 185, 210);

    /// Resolves the best OxideStrap executable path for spawning the native GPU HUD overlay,
    /// preferring the installed `OxideStrap.exe` whenever the current binary was renamed `.old.*`
    /// during an in-place update or is the installer wizard binary.
    fn resolve_overlay_exe_path() -> Option<std::path::PathBuf> {
        let installed = crate::installer::Installer::get_target_exe_path();
        if let Ok(cur) = std::env::current_exe() {
            let name_lower = cur
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let is_old_backup = name_lower.contains(".exe.old");
            let is_installer = name_lower.contains("installer");
            if !is_old_backup && !is_installer && cur.is_file() {
                return Some(cur);
            }
        }
        if installed.is_file() {
            return Some(installed);
        }
        std::env::current_exe().ok().filter(|p| p.is_file())
    }

    /// Renders a hardware-accelerated, Per-Monitor v2 DPI-aware, non-focus-stealing, click-to-dismiss
    /// topmost HUD notification banner styled 1:1 to OxideStrap's main window (`OxideStrap.exe --notify-overlay`).
    pub fn show_topmost_overlay_banner(title: &str, message: &str) {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return;
        }
        #[cfg(windows)]
        {
            use std::process::{Command, Stdio};

            let cfg = crate::config::AppConfig::load();
            let duration_arg = format!("{:.2}", cfg.overlay_duration_secs.clamp(1.5, 15.0));
            let pos_arg = cfg.overlay_position.as_cli_arg();
            let globe_style_arg = cfg.overlay_globe_style.as_cli_arg();

            if let Some(exe_path) = Self::resolve_overlay_exe_path() {
                let _ = Command::new(exe_path)
                    .arg("--notify-overlay")
                    .arg(title)
                    .arg(message)
                    .arg(duration_arg)
                    .arg(pos_arg)
                    .arg(globe_style_arg)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (title, message);
        }
    }

    /// Dispatches a modern Windows 10/11 WinRT Toast Notification directly via native Windows
    /// WinRT COM (`runtimeobject` / `combase`), with zero external PowerShell process spawns.
    /// Emits XML with `<image placement="appLogoOverride" hint-crop="circle" src="..."/>`
    /// pointing to the persisted OxideStrap PNG icon in LocalAppData, and targets AUMID "OxideStrap".
    pub fn send_winrt_toast(title: &str, message: &str) -> bool {
        #[cfg(windows)]
        {
            use std::ffi::c_void;
            use windows_sys::core::{GUID, HRESULT};

            type Hstring = *mut c_void;

            #[link(name = "runtimeobject")]
            extern "system" {
                fn RoInitialize(init_type: i32) -> HRESULT;
                fn RoUninitialize();
                fn WindowsCreateString(
                    source_string: *const u16,
                    length: u32,
                    string: *mut Hstring,
                ) -> HRESULT;
                fn WindowsDeleteString(string: Hstring) -> HRESULT;
                fn RoActivateInstance(
                    activatable_class_id: Hstring,
                    instance: *mut *mut c_void,
                ) -> HRESULT;
                fn RoGetActivationFactory(
                    activatable_class_id: Hstring,
                    iid: *const GUID,
                    factory: *mut *mut c_void,
                ) -> HRESULT;
            }

            #[repr(C)]
            struct IUnknownVtbl {
                query_interface: unsafe extern "system" fn(
                    *mut c_void,
                    *const GUID,
                    *mut *mut c_void,
                ) -> HRESULT,
                add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
                release: unsafe extern "system" fn(*mut c_void) -> u32,
            }

            #[repr(C)]
            struct IXmlDocumentIOVtbl {
                unk: IUnknownVtbl,
                get_iids: usize,
                get_runtime_class_name: usize,
                get_trust_level: usize,
                load_xml: unsafe extern "system" fn(*mut c_void, Hstring) -> HRESULT,
            }

            #[repr(C)]
            struct IToastNotificationFactoryVtbl {
                unk: IUnknownVtbl,
                get_iids: usize,
                get_runtime_class_name: usize,
                get_trust_level: usize,
                create_toast_notification: unsafe extern "system" fn(
                    *mut c_void,
                    *mut c_void,
                    *mut *mut c_void,
                ) -> HRESULT,
            }

            #[repr(C)]
            struct IToastNotificationManagerStaticsVtbl {
                unk: IUnknownVtbl,
                get_iids: usize,
                get_runtime_class_name: usize,
                get_trust_level: usize,
                create_toast_notifier: usize,
                create_toast_notifier_with_id: unsafe extern "system" fn(
                    *mut c_void,
                    Hstring,
                    *mut *mut c_void,
                ) -> HRESULT,
            }

            #[repr(C)]
            struct IToastNotifierVtbl {
                unk: IUnknownVtbl,
                get_iids: usize,
                get_runtime_class_name: usize,
                get_trust_level: usize,
                show: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
            }

            struct HStrGuard(Hstring);
            impl HStrGuard {
                unsafe fn new(s: &str) -> Option<Self> {
                    let wide: Vec<u16> = s.encode_utf16().collect();
                    let mut h: Hstring = std::ptr::null_mut();
                    let hr = WindowsCreateString(wide.as_ptr(), wide.len() as u32, &mut h);
                    if hr >= 0 && !h.is_null() {
                        Some(Self(h))
                    } else {
                        None
                    }
                }
            }
            impl Drop for HStrGuard {
                fn drop(&mut self) {
                    if !self.0.is_null() {
                        unsafe {
                            WindowsDeleteString(self.0);
                        }
                    }
                }
            }

            struct ComPtr(*mut c_void);
            impl Drop for ComPtr {
                fn drop(&mut self) {
                    if !self.0.is_null() {
                        unsafe {
                            let vtbl = *(self.0 as *mut *const IUnknownVtbl);
                            ((*vtbl).release)(self.0);
                        }
                    }
                }
            }

            // Official Windows SDK WinRT IIDs (windows.data.xml.dom.h & windows.ui.notifications.h)
            const IID_IXML_DOCUMENT: GUID = GUID {
                data1: 0xF7F3A506,
                data2: 0x1E87,
                data3: 0x42D6,
                data4: [0xBC, 0xFB, 0xB8, 0xC8, 0x09, 0xFA, 0x54, 0x94],
            };
            const IID_IXML_DOCUMENT_IO: GUID = GUID {
                data1: 0x6CD0E74E,
                data2: 0xEE65,
                data3: 0x4489,
                data4: [0x9E, 0xBF, 0xCA, 0x43, 0xE8, 0x7B, 0xA6, 0x37],
            };
            const IID_ITOAST_NOTIFICATION_FACTORY: GUID = GUID {
                data1: 0x04124B20,
                data2: 0x82C6,
                data3: 0x4229,
                data4: [0xB1, 0x09, 0xFD, 0x9E, 0xD4, 0x66, 0x2B, 0x53],
            };
            const IID_ITOAST_NOTIFICATION_MANAGER_STATICS: GUID = GUID {
                data1: 0x50AC103F,
                data2: 0xD235,
                data3: 0x4598,
                data4: [0xBB, 0xEF, 0x98, 0xFE, 0x4D, 0x1A, 0x3A, 0xD4],
            };
            const RO_INIT_MULTITHREADED: i32 = 1;
            const RPC_E_CHANGED_MODE: HRESULT = 0x80010106u32 as HRESULT;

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

            unsafe {
                let hr_init = RoInitialize(RO_INIT_MULTITHREADED);
                let should_uninit = hr_init == 0 || hr_init == 1;
                if !should_uninit && hr_init != RPC_E_CHANGED_MODE {
                    return false;
                }

                let ok = (|| -> bool {
                    let Some(xml_class) = HStrGuard::new("Windows.Data.Xml.Dom.XmlDocument") else {
                        return false;
                    };
                    let mut raw_insp: *mut c_void = std::ptr::null_mut();
                    if RoActivateInstance(xml_class.0, &mut raw_insp) < 0 || raw_insp.is_null() {
                        return false;
                    }
                    let insp = ComPtr(raw_insp);
                    let insp_vtbl = *(insp.0 as *mut *const IUnknownVtbl);

                    let mut raw_io: *mut c_void = std::ptr::null_mut();
                    if ((*insp_vtbl).query_interface)(insp.0, &IID_IXML_DOCUMENT_IO, &mut raw_io) < 0
                        || raw_io.is_null()
                    {
                        return false;
                    }
                    let xml_io = ComPtr(raw_io);

                    let Some(xml_hstr) = HStrGuard::new(&xml) else {
                        return false;
                    };
                    let io_vtbl = *(xml_io.0 as *mut *const IXmlDocumentIOVtbl);
                    if ((*io_vtbl).load_xml)(xml_io.0, xml_hstr.0) < 0 {
                        return false;
                    }

                    let mut raw_doc: *mut c_void = std::ptr::null_mut();
                    if ((*insp_vtbl).query_interface)(insp.0, &IID_IXML_DOCUMENT, &mut raw_doc) < 0
                        || raw_doc.is_null()
                    {
                        return false;
                    }
                    let xml_doc = ComPtr(raw_doc);

                    let Some(toast_class) =
                        HStrGuard::new("Windows.UI.Notifications.ToastNotification")
                    else {
                        return false;
                    };
                    let mut raw_factory: *mut c_void = std::ptr::null_mut();
                    if RoGetActivationFactory(
                        toast_class.0,
                        &IID_ITOAST_NOTIFICATION_FACTORY,
                        &mut raw_factory,
                    ) < 0
                        || raw_factory.is_null()
                    {
                        return false;
                    }
                    let factory = ComPtr(raw_factory);
                    let fac_vtbl = *(factory.0 as *mut *const IToastNotificationFactoryVtbl);

                    let mut raw_toast: *mut c_void = std::ptr::null_mut();
                    if ((*fac_vtbl).create_toast_notification)(factory.0, xml_doc.0, &mut raw_toast)
                        < 0
                        || raw_toast.is_null()
                    {
                        return false;
                    }
                    let toast = ComPtr(raw_toast);

                    let Some(mgr_class) =
                        HStrGuard::new("Windows.UI.Notifications.ToastNotificationManager")
                    else {
                        return false;
                    };
                    let mut raw_mgr: *mut c_void = std::ptr::null_mut();
                    if RoGetActivationFactory(
                        mgr_class.0,
                        &IID_ITOAST_NOTIFICATION_MANAGER_STATICS,
                        &mut raw_mgr,
                    ) < 0
                        || raw_mgr.is_null()
                    {
                        return false;
                    }
                    let mgr = ComPtr(raw_mgr);
                    let mgr_vtbl = *(mgr.0 as *mut *const IToastNotificationManagerStaticsVtbl);

                    let Some(aumid) = HStrGuard::new("OxideStrap") else {
                        return false;
                    };
                    let mut raw_notifier: *mut c_void = std::ptr::null_mut();
                    if ((*mgr_vtbl).create_toast_notifier_with_id)(
                        mgr.0,
                        aumid.0,
                        &mut raw_notifier,
                    ) < 0
                        || raw_notifier.is_null()
                    {
                        return false;
                    }
                    let notifier = ComPtr(raw_notifier);
                    let not_vtbl = *(notifier.0 as *mut *const IToastNotifierVtbl);

                    ((*not_vtbl).show)(notifier.0, toast.0) >= 0
                })();

                if should_uninit {
                    RoUninitialize();
                }
                ok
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
                use windows_sys::Win32::Foundation::HWND;
                use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
                use windows_sys::Win32::UI::Shell::{
                    Shell_NotifyIconW, NOTIFYICONDATAW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP,
                    NIIF_LARGE_ICON, NIIF_USER, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
                    NOTIFYICON_VERSION_4,
                };
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    CreateWindowExW, DestroyIcon, DestroyWindow, DispatchMessageW,
                    MsgWaitForMultipleObjects, PeekMessageW, TranslateMessage, HICON, HWND_MESSAGE,
                    MSG, PM_REMOVE, QS_ALLINPUT, WM_QUIT,
                };

                struct TrayBalloonGuard {
                    hwnd: HWND,
                    hicon: HICON,
                    should_destroy_icon: bool,
                    nid: NOTIFYICONDATAW,
                    added: bool,
                }

                impl Drop for TrayBalloonGuard {
                    fn drop(&mut self) {
                        unsafe {
                            if self.added {
                                self.nid.uFlags = 0;
                                Shell_NotifyIconW(NIM_DELETE, &mut self.nid);
                            }
                            if self.should_destroy_icon && !self.hicon.is_null() {
                                DestroyIcon(self.hicon);
                            }
                            if !self.hwnd.is_null() {
                                DestroyWindow(self.hwnd);
                            }
                        }
                    }
                }

                let class_name: Vec<u16> = "STATIC\0".encode_utf16().collect();
                let window_name: Vec<u16> = "OxideStrapNotify\0".encode_utf16().collect();
                let hinstance = GetModuleHandleW(std::ptr::null());

                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    window_name.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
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

                // Truncate by whole Unicode scalar values tracking UTF-16 code units (never split surrogate pairs).
                // Use aligned stack buffers before assigning into NOTIFYICONDATAW (packed on 32-bit i686).
                let mut title_buf = [0u16; 64];
                let mut info_buf = [0u16; 256];
                let mut tip_buf = [0u16; 128];
                copy_str_to_utf16_buf(title, &mut title_buf);
                copy_str_to_utf16_buf(message, &mut info_buf);
                copy_str_to_utf16_buf("OxideStrap", &mut tip_buf);
                nid.szInfoTitle = title_buf;
                nid.szInfo = info_buf;
                nid.szTip = tip_buf;

                let mut guard = TrayBalloonGuard {
                    hwnd,
                    hicon,
                    should_destroy_icon: should_destroy,
                    nid,
                    added: false,
                };

                // Attempt combined NIM_ADD with NIF_INFO
                let mut added = Shell_NotifyIconW(NIM_ADD, &mut guard.nid);
                if added == 0 {
                    // Fallback for older Shell versions: Two-stage add then modify
                    guard.nid.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
                    added = Shell_NotifyIconW(NIM_ADD, &mut guard.nid);
                    if added != 0 {
                        guard.added = true;
                        Shell_NotifyIconW(NIM_SETVERSION, &mut guard.nid);
                        guard.nid.uFlags = NIF_INFO | NIF_ICON;
                        Shell_NotifyIconW(NIM_MODIFY, &mut guard.nid);
                    }
                } else {
                    guard.added = true;
                    Shell_NotifyIconW(NIM_SETVERSION, &mut guard.nid);
                }

                if guard.added {
                    // Pump Win32 messages during balloon display so Shell callbacks are processed cleanly
                    // and TrayBalloonGuard::drop guarantees NIM_DELETE + DestroyIcon + DestroyWindow.
                    let wait_ms = if crate::launcher::gpu_driver::is_test_harness_active() {
                        50
                    } else {
                        5000
                    };
                    let deadline = std::time::Instant::now() + Duration::from_millis(wait_ms);
                    let mut msg: MSG = std::mem::zeroed();
                    loop {
                        while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) != 0 {
                            if msg.message == WM_QUIT {
                                return true;
                            }
                            TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                        let Some(rem) = deadline.checked_duration_since(std::time::Instant::now()) else {
                            break;
                        };
                        let slice_ms = (rem.as_millis() as u32).clamp(1, 250);
                        MsgWaitForMultipleObjects(0, std::ptr::null(), 0, slice_ms, QS_ALLINPUT);
                    }
                }
                guard.added
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (title, message);
            false
        }
    }
}

/// Formats a Windows system notification message with the official formal national name
/// and (optionally) official formal state/province name on Server Connected alerts.
pub fn format_alert_message_with_formal_options(
    title: &str,
    message: &str,
    show_formal_country_name: bool,
    show_formal_state_name: bool,
) -> String {
    if !show_formal_country_name && !show_formal_state_name {
        return message.to_string();
    }
    let parsed = crate::ui::overlay_hud::ParsedOverlayBanner::parse(title, message);
    if parsed.kind != crate::ui::overlay_hud::OverlayBannerKind::ServerConnected {
        return message.to_string();
    }
    let loc = &parsed.location_info;
    let country_opt = if show_formal_country_name {
        loc.country_formal_name
            .as_deref()
            .or(loc.country_short_name.as_deref())
    } else {
        loc.country_short_name
            .as_deref()
            .or(loc.country_formal_name.as_deref())
    };
    let Some(country_str) = country_opt else {
        return message.to_string();
    };
    let sub_opt = if show_formal_state_name {
        loc.subdivision_formal_name
            .as_deref()
            .or(loc.subdivision_name.as_deref())
    } else {
        loc.subdivision_name
            .as_deref()
            .or(loc.subdivision_formal_name.as_deref())
    };
    let mut loc_line = country_str.to_string();
    match (sub_opt, loc.city_name.as_deref()) {
        (Some(sub), Some(city)) => {
            loc_line.push_str(" - ");
            loc_line.push_str(sub);
            loc_line.push_str(", ");
            loc_line.push_str(city);
        }
        (Some(sub), None) => {
            loc_line.push_str(" - ");
            loc_line.push_str(sub);
        }
        (None, Some(city)) => {
            loc_line.push_str(" - ");
            loc_line.push_str(city);
        }
        (None, None) => {}
    }

    if let Some((_first, rest)) = message.split_once('\n') {
        format!("{}\n{}", loc_line, rest)
    } else if let Some((_first, rest)) = message.split_once(" | Server IP:") {
        format!("{} | Server IP:{}", loc_line, rest)
    } else {
        loc_line
    }
}

/// Convenience wrapper preserving official country-name formatting with short state names.
#[allow(dead_code)]
pub fn format_alert_message_with_formal_location(
    title: &str,
    message: &str,
    show_formal_country_name: bool,
) -> String {
    format_alert_message_with_formal_options(title, message, show_formal_country_name, false)
}

/// Localizes a Windows Toast / Win32 tray balloon notification title for `lang`,
/// preserving the exact input string unchanged when `lang` is English.
pub fn localize_desktop_notification_title(
    title: &str,
    lang: crate::ui::i18n::AppLanguage,
) -> String {
    if lang == crate::ui::i18n::AppLanguage::English || title.is_empty() {
        return title.to_string();
    }
    if title.eq_ignore_ascii_case("OxideStrap - Connected to Server") {
        return format!(
            "OxideStrap - {}",
            crate::ui::i18n::tr(lang, crate::ui::i18n::UiKey::HudBadgeServerConnected)
        );
    }
    if let Some(suffix) = title.strip_prefix("OxideStrap - ") {
        let tr_suffix = crate::ui::i18n::tr_owned(lang, suffix);
        return format!("OxideStrap - {}", tr_suffix);
    }
    crate::ui::i18n::tr_owned(lang, title)
}

/// Localizes a Windows Toast / Win32 tray balloon notification body line-by-line for `lang`
/// (including dynamic `"Server IP: ..."` prefixes), preserving English output verbatim.
pub fn localize_desktop_notification_message(
    message: &str,
    lang: crate::ui::i18n::AppLanguage,
) -> String {
    if lang == crate::ui::i18n::AppLanguage::English || message.is_empty() {
        return message.to_string();
    }
    message
        .split('\n')
        .map(|line| crate::ui::i18n::tr_owned(lang, line))
        .collect::<Vec<String>>()
        .join("\n")
}

/// Copies `s` into a fixed-size NUL-terminated UTF-16 Win32 buffer (`szInfoTitle`/`szInfo`/`szTip`)
/// strictly by whole Unicode scalar values so surrogate pairs are never split across the boundary.
#[allow(dead_code)]
pub(crate) fn copy_str_to_utf16_buf(s: &str, dst: &mut [u16]) -> usize {
    if dst.is_empty() {
        return 0;
    }
    let max_units = dst.len() - 1;
    let mut pos = 0usize;
    let mut tmp = [0u16; 2];
    for c in s.chars() {
        let units = c.len_utf16();
        if pos + units > max_units {
            break;
        }
        let encoded = c.encode_utf16(&mut tmp);
        dst[pos..pos + encoded.len()].copy_from_slice(encoded);
        pos += encoded.len();
    }
    dst[pos] = 0;
    pos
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
            '\u{FFFE}' | '\u{FFFF}' => {}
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
#[allow(dead_code)]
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

    struct NotifDirGuard(std::path::PathBuf);
    impl NotifDirGuard {
        fn new(label: &str) -> Self {
            static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let dir = std::env::temp_dir().join(format!(
                "oxidestrap_notif_{}_{}_{}",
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
    impl Drop for NotifDirGuard {
        fn drop(&mut self) {
            crate::config::Paths::set_test_oxidestrap_dir(None);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn test_ensure_icons_persisted() {
        let _dir_guard = NotifDirGuard::new("ensure_icons");
        OsNotifier::ensure_icons_persisted();
        let _ = crate::config::Paths::ensure_directories();
        let png = crate::config::Paths::icon_png_file();
        let ico = crate::config::Paths::icon_ico_file();
        assert!(png.is_file(), "icon.png should exist");
        assert!(ico.is_file(), "icon.ico should exist");
        assert!(png.metadata().unwrap().len() > 0);
        assert!(ico.metadata().unwrap().len() > 0);
    }

    #[test]
    fn test_load_app_hicon_does_not_panic() {
        let _dir_guard = NotifDirGuard::new("load_hicon");
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, LoadIconW, IDI_APPLICATION};
            OsNotifier::ensure_icons_persisted();
            let _ = crate::config::Paths::ensure_directories();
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

    #[test]
    fn test_resolve_overlay_exe_path_finds_valid_binary() {
        let resolved = OsNotifier::resolve_overlay_exe_path();
        assert!(resolved.is_some());
        assert!(resolved.unwrap().is_file());
    }

    #[test]
    fn test_format_alert_message_with_formal_location() {
        let raw = "United States, Los Angeles, California (Roblox)\nServer IP: 128.116.63.1 (22 ms)";
        let formal = format_alert_message_with_formal_location(
            "OxideStrap - Connected to Server",
            raw,
            true,
        );
        assert_eq!(
            formal,
            "United States of America - California, Los Angeles\nServer IP: 128.116.63.1 (22 ms)"
        );
        assert_eq!(
            format_alert_message_with_formal_location(
                "OxideStrap - Connected to Server",
                raw,
                false
            ),
            raw
        );
    }

    #[test]
    fn test_localize_desktop_notification_preserves_english_and_localizes_non_english() {
        use crate::ui::i18n::AppLanguage;

        let title = "OxideStrap - Connected to Server";
        let msg = "United States of America - California, Los Angeles\nServer IP: 128.116.63.1 (22 ms)";

        assert_eq!(
            localize_desktop_notification_title(title, AppLanguage::English),
            title
        );
        assert_eq!(
            localize_desktop_notification_message(msg, AppLanguage::English),
            msg
        );

        let es_title = localize_desktop_notification_title(title, AppLanguage::Spanish);
        assert!(es_title.starts_with("OxideStrap - "));
        assert_ne!(es_title, title);

        let de_msg = localize_desktop_notification_message(msg, AppLanguage::German);
        assert!(de_msg.contains("128.116.63.1 (22 ms)"));
        assert!(!de_msg.contains("Server IP:"));
    }

    #[test]
    fn test_utf16_truncation_never_splits_surrogate_pairs_and_escape_xml_strips_nonchars() {
        // 62 ASCII chars + 4-byte emoji (2 UTF-16 units) into [u16; 64] (63 usable units + NUL):
        // 62 + 2 = 64 > 63 -> emoji must be omitted rather than leaving a lone high surrogate!
        let s = format!("{}\u{1F680}", "A".repeat(62));
        let mut buf = [0u16; 64];
        let written = copy_str_to_utf16_buf(&s, &mut buf);
        assert_eq!(written, 62);
        assert_eq!(buf[62], 0);
        assert!(String::from_utf16(&buf[..written]).is_ok());

        // 61 ASCII chars + emoji -> 61 + 2 = 63 <= 63 -> full surrogate pair fits cleanly
        let s_fit = format!("{}\u{1F680}", "A".repeat(61));
        let mut buf_fit = [0u16; 64];
        let written_fit = copy_str_to_utf16_buf(&s_fit, &mut buf_fit);
        assert_eq!(written_fit, 63);
        assert_eq!(buf_fit[63], 0);
        assert_eq!(String::from_utf16(&buf_fit[..written_fit]).unwrap(), s_fit);

        // XML 1.0 illegal non-characters U+FFFE and U+FFFF must be stripped
        assert_eq!(
            escape_xml("Ok\u{FFFE}Mid\u{FFFF}End"),
            "OkMidEnd"
        );
    }
}
