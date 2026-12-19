pub mod hardware_probe;
pub mod registry;

use std::fs;
use std::path::{Path, PathBuf};
use crate::config::{AppState, Paths};
use crate::installer::registry::RegistryManager;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutOptions {
    pub create_desktop: bool,
    pub pin_taskbar: bool,
    pub overwrite_existing_desktop: bool,
    pub overwrite_existing_taskbar: bool,
}

impl Default for ShortcutOptions {
    fn default() -> Self {
        Self {
            create_desktop: true,
            pin_taskbar: false,
            overwrite_existing_desktop: true,
            overwrite_existing_taskbar: true,
        }
    }
}

#[cfg(test)]
thread_local! {
    static TEST_DESKTOP_DIR: std::cell::RefCell<Option<PathBuf>> = std::cell::RefCell::new(None);
    static TEST_TASKBAR_DIR: std::cell::RefCell<Option<PathBuf>> = std::cell::RefCell::new(None);
}

pub struct Installer;

impl Installer {
    pub fn get_target_exe_path() -> PathBuf {
        Paths::oxidestrap_dir().join("OxideStrap.exe")
    }

    /// Evaluates whether two file paths refer to the same underlying file,
    /// resolving NT verbatim prefixes (\\?\), symlinks, and Windows case-insensitivity.
    pub fn is_same_file(p1: &Path, p2: &Path) -> bool {
        if p1 == p2 {
            return true;
        }
        if let (Ok(c1), Ok(c2)) = (fs::canonicalize(p1), fs::canonicalize(p2)) {
            if c1 == c2 {
                return true;
            }
        }
        let s1 = p1.to_string_lossy();
        let s2 = p2.to_string_lossy();
        let clean1 = s1.trim_start_matches(r"\\?\").to_lowercase();
        let clean2 = s2.trim_start_matches(r"\\?\").to_lowercase();
        clean1 == clean2
    }

    /// Safely writes an embedded executable payload (`x64` or `x32`) to `target_exe`,
    /// handling active file locks via NTFS rename fallback.
    pub fn ensure_bytes_installed(payload_bytes: &[u8], target_exe: &Path) -> Result<(), String> {
        if payload_bytes.is_empty() {
            return Err("Embedded executable payload is empty.".to_string());
        }

        if let Some(parent) = target_exe.parent() {
            let _ = fs::create_dir_all(parent);
        }

        if target_exe.is_file() {
            if let Ok(dst_meta) = fs::metadata(target_exe) {
                if dst_meta.len() == payload_bytes.len() as u64 {
                    if let Ok(dst_bytes) = fs::read(target_exe) {
                        if dst_bytes == payload_bytes {
                            return Ok(());
                        }
                    }
                }
            }
        }

        match fs::write(target_exe, payload_bytes) {
            Ok(_) => Ok(()),
            Err(err) => {
                let raw_code = err.raw_os_error();
                let is_locked = raw_code == Some(32)
                    || raw_code == Some(5)
                    || err.kind() == std::io::ErrorKind::PermissionDenied;

                if is_locked {
                    let temp_old = target_exe.with_file_name(format!("OxideStrap.old_{}.tmp", std::process::id()));
                    let _ = fs::remove_file(&temp_old);

                    if fs::rename(target_exe, &temp_old).is_ok() {
                        let write_res = fs::write(target_exe, payload_bytes);
                        let _ = fs::remove_file(&temp_old);
                        if let Err(e) = write_res {
                            let _ = fs::rename(&temp_old, target_exe);
                            return Err(format!("Failed to write executable payload: {}", e));
                        }
                        return Ok(());
                    }

                    if target_exe.exists() {
                        return Ok(());
                    }
                }

                Err(format!("Failed to write executable payload: {}", err))
            }
        }
    }

    /// Installs a specific architecture executable payload (`x64` or `x32`) into `%LocalAppData%\OxideStrap\OxideStrap.exe`,
    /// writes embedded icon assets, registers `roblox-player:` protocols, and creates Desktop & Start Menu shortcuts.
    #[allow(dead_code)]
    pub fn install_payload_bytes(payload_bytes: &[u8]) -> Result<PathBuf, String> {
        Self::install_payload_bytes_with_options(payload_bytes, ShortcutOptions::default())
    }

    /// Installs an embedded executable payload with explicit Desktop & Taskbar shortcut options.
    pub fn install_payload_bytes_with_options(
        payload_bytes: &[u8],
        options: ShortcutOptions,
    ) -> Result<PathBuf, String> {
        let _ = Paths::ensure_directories();
        let target_exe = Self::get_target_exe_path();

        // Deploy embedded icon assets
        let _ = fs::write(Paths::icon_png_file(), crate::assets::ICON_PNG);
        let _ = fs::write(Paths::icon_ico_file(), crate::assets::ICON_ICO);

        Self::ensure_bytes_installed(payload_bytes, &target_exe)?;

        RegistryManager::register_protocols(&target_exe)?;
        let _ = RegistryManager::register_aumid();
        let _ = Self::create_start_menu_shortcut(&target_exe);

        if options.create_desktop && (options.overwrite_existing_desktop || !Self::has_desktop_shortcut()) {
            let _ = Self::send_shortcut_to_desktop(&target_exe);
        }
        if options.pin_taskbar && (options.overwrite_existing_taskbar || !Self::has_taskbar_shortcut()) {
            let _ = Self::pin_shortcut_to_taskbar(&target_exe);
        }

        let mut state = AppState::load();
        state.is_installed = true;
        let _ = state.save();

        Ok(target_exe)
    }

    /// Safely copies or updates the executable into %localappdata%\OxideStrap,
    /// defensively handling active background processes, Windows file locks (ERROR_SHARING_VIOLATION),
    /// and pre-existing identical binaries.
    pub fn ensure_binary_installed(current_exe: &Path, target_exe: &Path) -> Result<(), String> {
        if Self::is_same_file(current_exe, target_exe) {
            return Ok(());
        }

        // If target already exists, check if it is already an identical binary
        if target_exe.is_file() {
            if let (Ok(src_meta), Ok(dst_meta)) = (fs::metadata(current_exe), fs::metadata(target_exe)) {
                if src_meta.len() == dst_meta.len() {
                    if let (Ok(src_bytes), Ok(dst_bytes)) = (fs::read(current_exe), fs::read(target_exe)) {
                        if src_bytes == dst_bytes {
                            // Target binary is already identical. No write needed.
                            return Ok(());
                        }
                    }
                }
            }
        }

        // Attempt direct copy
        match fs::copy(current_exe, target_exe) {
            Ok(_) => Ok(()),
            Err(err) => {
                let raw_code = err.raw_os_error();
                let is_locked = raw_code == Some(32) // ERROR_SHARING_VIOLATION
                    || raw_code == Some(5) // ERROR_ACCESS_DENIED
                    || err.kind() == std::io::ErrorKind::PermissionDenied;

                if is_locked {
                    // Windows NTFS allows renaming an executing binary within the same directory volume.
                    let temp_old = target_exe.with_file_name(format!("OxideStrap.old_{}.tmp", std::process::id()));
                    let _ = fs::remove_file(&temp_old);

                    if fs::rename(target_exe, &temp_old).is_ok() {
                        let copy_res = fs::copy(current_exe, target_exe);
                        let _ = fs::remove_file(&temp_old);
                        if let Err(e) = copy_res {
                            let _ = fs::rename(&temp_old, target_exe);
                            return Err(format!("Failed to copy executable: {}", e));
                        }
                        return Ok(());
                    }

                    // If rename also failed because of an active file lock, but the target executable
                    // already exists on disk, allow proceeding with protocol and shortcut registration
                    // rather than failing the entire operation.
                    if target_exe.exists() {
                        eprintln!(
                            "[OxideStrap Installer] Target binary is locked by an active process; using existing installed executable for protocol registration."
                        );
                        return Ok(());
                    }
                }

                Err(format!("Failed to copy executable: {}", err))
            }
        }
    }

    /// Performs self-installation into %localappdata%\OxideStrap
    pub fn install() -> Result<PathBuf, String> {
        Self::install_with_options(ShortcutOptions::default())
    }

    /// Performs self-installation into %localappdata%\OxideStrap with explicit Desktop & Taskbar shortcut options.
    pub fn install_with_options(options: ShortcutOptions) -> Result<PathBuf, String> {
        let _ = Paths::ensure_directories();
        let current_exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let target_exe = Self::get_target_exe_path();

        // Safely deploy or verify binary in target directory
        Self::ensure_binary_installed(&current_exe, &target_exe)?;

        // Register Windows Registry protocol handlers for roblox-player:
        RegistryManager::register_protocols(&target_exe)?;

        // Register AppUserModelId for Windows notifications
        let _ = RegistryManager::register_aumid();

        // Always maintain Start Menu shortcut for Windows Toast AUMID resolution
        let _ = Self::create_start_menu_shortcut(&target_exe);

        if options.create_desktop && (options.overwrite_existing_desktop || !Self::has_desktop_shortcut()) {
            let _ = Self::send_shortcut_to_desktop(&target_exe);
        }
        if options.pin_taskbar && (options.overwrite_existing_taskbar || !Self::has_taskbar_shortcut()) {
            let _ = Self::pin_shortcut_to_taskbar(&target_exe);
        }

        // Update state
        let mut state = AppState::load();
        state.is_installed = true;
        let _ = state.save();

        Ok(target_exe)
    }

    /// Clean uninstallation
    pub fn uninstall() -> Result<(), String> {
        crate::launcher::gpu_driver::restore_default_gpu_presentation();
        let _ = RegistryManager::unregister_protocols();
        let _ = RegistryManager::remove_tray_startup();
        let _ = Self::remove_desktop_shortcut();
        let _ = Self::remove_taskbar_shortcut();
        let _ = Self::remove_start_menu_shortcut();

        let mut state = AppState::load();
        state.is_installed = false;
        let _ = state.save();

        Ok(())
    }

    pub fn is_installed() -> bool {
        let target_exe = Self::get_target_exe_path();
        target_exe.exists() && RegistryManager::is_registered(&target_exe)
    }

    pub fn is_studio_registered() -> bool {
        let target_exe = Self::get_target_exe_path();
        target_exe.exists() && RegistryManager::is_studio_registered(&target_exe)
    }

    pub fn model_file_association_status() -> crate::installer::registry::ModelAssociationStatus {
        let target_exe = Self::get_target_exe_path();
        if !target_exe.exists() {
            return crate::installer::registry::ModelAssociationStatus::NotRegistered;
        }
        RegistryManager::model_file_association_status(&target_exe)
    }

    #[cfg(test)]
    pub fn set_test_shortcut_dirs(desktop: Option<PathBuf>, taskbar: Option<PathBuf>) {
        TEST_DESKTOP_DIR.with(|d| *d.borrow_mut() = desktop);
        TEST_TASKBAR_DIR.with(|t| *t.borrow_mut() = taskbar);
    }

    pub fn get_desktop_dir() -> Option<PathBuf> {
        #[cfg(test)]
        {
            if let Some(dir) = TEST_DESKTOP_DIR.with(|d| d.borrow().clone()) {
                return Some(dir);
            }
        }
        if let Some(raw) = crate::launcher::updater::query_hkcu_string(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders",
            Some("Desktop"),
        ) {
            let expanded = if raw.to_ascii_lowercase().contains("%userprofile%") {
                if let Ok(up) = std::env::var("USERPROFILE") {
                    let idx_opt = raw.to_ascii_lowercase().find("%userprofile%");
                    if let Some(idx) = idx_opt {
                        format!(
                            "{}{}{}",
                            &raw[..idx],
                            up,
                            &raw[idx + "%userprofile%".len()..]
                        )
                    } else {
                        raw
                    }
                } else {
                    raw
                }
            } else {
                raw
            };
            let p = PathBuf::from(expanded);
            if p.exists() {
                return Some(p);
            }
        }
        std::env::var("USERPROFILE")
            .ok()
            .map(|p| PathBuf::from(p).join("Desktop"))
    }

    pub fn get_taskbar_pinned_dir() -> Option<PathBuf> {
        #[cfg(test)]
        {
            if let Some(dir) = TEST_TASKBAR_DIR.with(|t| t.borrow().clone()) {
                return Some(dir);
            }
        }
        std::env::var("APPDATA").ok().map(|p| {
            PathBuf::from(p)
                .join("Microsoft")
                .join("Internet Explorer")
                .join("Quick Launch")
                .join("User Pinned")
                .join("TaskBar")
        })
    }

    /// Returns `true` if an OxideStrap shortcut (`OxideStrap.lnk` or `OxideStrap.url`) already exists on the user's Desktop.
    pub fn has_desktop_shortcut() -> bool {
        if let Some(desktop) = Self::get_desktop_dir() {
            desktop.join("OxideStrap.lnk").exists() || desktop.join("OxideStrap.url").exists()
        } else {
            false
        }
    }

    /// Inspects raw Windows Taskband `Favorites` registry binary bytes to check whether
    /// an entry mentioning `shortcut_name` (e.g. `OxideStrap.lnk`) is actually pinned in Explorer.
    pub fn favorites_bytes_contain_shortcut(raw: &[u8], shortcut_name: &str) -> bool {
        if raw.is_empty() || shortcut_name.is_empty() {
            return false;
        }
        let target_lower = shortcut_name.to_ascii_lowercase();
        let ascii_text: String = raw
            .iter()
            .map(|&b| if b.is_ascii_graphic() || b == b' ' { (b as char).to_ascii_lowercase() } else { ' ' })
            .collect();
        if ascii_text.contains(&target_lower) {
            return true;
        }
        for start in 0..=1 {
            if raw.len().saturating_sub(start) >= 2 {
                let slice = &raw[start..];
                let mut units = Vec::with_capacity(slice.len() / 2);
                for chunk in slice.chunks_exact(2) {
                    units.push(u16::from_le_bytes([chunk[0], chunk[1]]));
                }
                let u16_text = String::from_utf16_lossy(&units).to_ascii_lowercase();
                if u16_text.contains(&target_lower) {
                    return true;
                }
            }
        }
        false
    }

    #[cfg(windows)]
    fn is_taskbar_test_sandbox() -> bool {
        #[cfg(test)]
        {
            TEST_TASKBAR_DIR.with(|t| t.borrow().is_some())
        }
        #[cfg(not(test))]
        {
            false
        }
    }

    #[cfg(windows)]
    fn query_taskband_favorites_contains_oxidestrap() -> Option<bool> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::ERROR_SUCCESS;
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        };

        let subkey: Vec<u16> = OsStr::new(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let val_name: Vec<u16> = OsStr::new("Favorites")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != ERROR_SUCCESS {
                return None;
            }
            let mut size: u32 = 0;
            let status = RegQueryValueExW(
                hkey,
                val_name.as_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            );
            if status != ERROR_SUCCESS || size == 0 || size > 4 * 1024 * 1024 {
                RegCloseKey(hkey);
                return Some(false);
            }
            let mut buf = vec![0u8; size as usize];
            let status2 = RegQueryValueExW(
                hkey,
                val_name.as_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                buf.as_mut_ptr(),
                &mut size,
            );
            RegCloseKey(hkey);
            if status2 != ERROR_SUCCESS {
                return None;
            }
            buf.truncate(size as usize);
            Some(Self::favorites_bytes_contain_shortcut(&buf, "OxideStrap.lnk"))
        }
    }

    #[cfg(windows)]
    fn run_on_sta_com<F, R>(f: F) -> R
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
        const RPC_E_CHANGED_MODE: i32 = -2147417850_i32;

        let hr_init = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
        if hr_init == RPC_E_CHANGED_MODE {
            match std::thread::spawn(move || {
                let hr_bg = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
                let out = f();
                if hr_bg >= 0 {
                    unsafe { CoUninitialize() };
                }
                out
            })
            .join()
            {
                Ok(res) => return res,
                Err(panic_payload) => std::panic::resume_unwind(panic_payload),
            }
        }
        let out = f();
        if hr_init >= 0 {
            unsafe { CoUninitialize() };
        }
        out
    }

    #[cfg(windows)]
    fn com_is_oxidestrap_taskbar_pinned() -> Option<bool> {
        use std::ffi::{c_void, OsStr};
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::core::{GUID, HRESULT};
        use windows_sys::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
        #[link(name = "shell32")]
        extern "system" {
            fn ILCreateFromPathW(pszPath: *const u16) -> *mut c_void;
            fn ILFree(pidl: *mut c_void);
            fn SHGetPathFromIDListW(pidl: *const c_void, pszPath: *mut u16) -> i32;
        }

        #[repr(C)]
        struct IEnumFullIDListVtbl {
            query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
            add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
            release: unsafe extern "system" fn(*mut c_void) -> u32,
            next: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void, *mut u32) -> HRESULT,
        }

        #[repr(C)]
        struct IPinnedList3Vtbl {
            query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
            add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
            release: unsafe extern "system" fn(*mut c_void) -> u32,
            enum_objects: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
            get_pinnable_info: usize,
            is_pinnable: usize,
            resolve: usize,
            legacy_modify: usize,
            get_change_count: usize,
            is_pinned: unsafe extern "system" fn(*mut c_void, *const c_void) -> HRESULT,
            get_pinned_item: usize,
            get_appid_for_pinned_item: usize,
            item_change_notify: usize,
            update_for_removed: usize,
            pin_shell_link: usize,
            get_pinned_item_for_appid: usize,
            modify: unsafe extern "system" fn(*mut c_void, *const c_void, *const c_void, i32) -> HRESULT,
        }

        #[repr(C)]
        struct ComObj {
            vtbl: *const IPinnedList3Vtbl,
        }

        #[repr(C)]
        struct EnumObj {
            vtbl: *const IEnumFullIDListVtbl,
        }

        const CLSID_TASKBAND_PIN: GUID = GUID {
            data1: 0x90AA3A4E,
            data2: 0x1CBA,
            data3: 0x4233,
            data4: [0xB8, 0xBB, 0x53, 0x57, 0x73, 0xD4, 0x84, 0x49],
        };
        const IID_IPINNED_LIST3: GUID = GUID {
            data1: 0x0DD79AE2,
            data2: 0xD156,
            data3: 0x45D4,
            data4: [0x9E, 0xEB, 0x3B, 0x54, 0x97, 0x69, 0xE9, 0x40],
        };

        let tb_lnk = Self::get_taskbar_pinned_dir().map(|d| d.join("OxideStrap.lnk"));
        let sm_lnk = Self::get_start_menu_programs_dir().map(|d| d.join("OxideStrap.lnk"));
        let target_exe = Self::resolve_shortcut_target_exe();

        Self::run_on_sta_com(move || unsafe {
            let mut list_ptr: *mut c_void = std::ptr::null_mut();
            let hr = CoCreateInstance(
                &CLSID_TASKBAND_PIN,
                std::ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_IPINNED_LIST3,
                &mut list_ptr,
            );
            if hr < 0 || list_ptr.is_null() {
                return None;
            }

            let obj = list_ptr as *mut ComObj;
            let vtbl = &*(*obj).vtbl;
            let mut pinned = false;

            let candidates: Vec<PathBuf> = [tb_lnk, sm_lnk, Some(target_exe)]
                .into_iter()
                .flatten()
                .collect();

            for cand in &candidates {
                if !cand.exists() {
                    continue;
                }
                let wide: Vec<u16> = OsStr::new(cand).encode_wide().chain(std::iter::once(0)).collect();
                let pidl = ILCreateFromPathW(wide.as_ptr());
                if !pidl.is_null() {
                    let hr_pin = (vtbl.is_pinned)(list_ptr, pidl as *const c_void);
                    ILFree(pidl);
                    if hr_pin == 0 {
                        pinned = true;
                        break;
                    }
                }
            }

            if !pinned {
                let mut enum_ptr: *mut c_void = std::ptr::null_mut();
                if (vtbl.enum_objects)(list_ptr, &mut enum_ptr) >= 0 && !enum_ptr.is_null() {
                    let en = enum_ptr as *mut EnumObj;
                    let en_vtbl = &*(*en).vtbl;
                    loop {
                        let mut item_pidl: *mut c_void = std::ptr::null_mut();
                        let mut fetched: u32 = 0;
                        let hr_next = (en_vtbl.next)(enum_ptr, 1, &mut item_pidl, &mut fetched);
                        if hr_next != 0 || fetched == 0 || item_pidl.is_null() {
                            break;
                        }
                        let mut path_buf = vec![0u16; 512];
                        let ok = SHGetPathFromIDListW(item_pidl as *const _, path_buf.as_mut_ptr());
                        ILFree(item_pidl);
                        if ok != 0 {
                            let len = path_buf.iter().position(|&c| c == 0).unwrap_or(path_buf.len());
                            let s = String::from_utf16_lossy(&path_buf[..len]).to_ascii_lowercase();
                            if s.ends_with("oxidestrap.lnk") || s.ends_with("oxidestrap.exe") {
                                pinned = true;
                                break;
                            }
                        }
                    }
                    (en_vtbl.release)(enum_ptr);
                }
            }

            (vtbl.release)(list_ptr);
            Some(pinned)
        })
    }

    #[cfg(windows)]
    fn com_try_pin_path_to_taskbar(lnk_path: &Path) -> bool {
        use std::ffi::{c_void, OsStr};
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::core::{GUID, HRESULT};
        use windows_sys::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
        #[link(name = "shell32")]
        extern "system" {
            fn ILCreateFromPathW(pszPath: *const u16) -> *mut c_void;
            fn ILFree(pidl: *mut c_void);
        }

        #[repr(C)]
        struct IPinnedList3Vtbl {
            query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
            add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
            release: unsafe extern "system" fn(*mut c_void) -> u32,
            enum_objects: usize,
            get_pinnable_info: usize,
            is_pinnable: usize,
            resolve: usize,
            legacy_modify: usize,
            get_change_count: usize,
            is_pinned: unsafe extern "system" fn(*mut c_void, *const c_void) -> HRESULT,
            get_pinned_item: usize,
            get_appid_for_pinned_item: usize,
            item_change_notify: usize,
            update_for_removed: usize,
            pin_shell_link: usize,
            get_pinned_item_for_appid: usize,
            modify: unsafe extern "system" fn(*mut c_void, *const c_void, *const c_void, i32) -> HRESULT,
        }

        #[repr(C)]
        struct ComObj {
            vtbl: *const IPinnedList3Vtbl,
        }

        const CLSID_TASKBAND_PIN: GUID = GUID {
            data1: 0x90AA3A4E,
            data2: 0x1CBA,
            data3: 0x4233,
            data4: [0xB8, 0xBB, 0x53, 0x57, 0x73, 0xD4, 0x84, 0x49],
        };
        const IID_IPINNED_LIST3: GUID = GUID {
            data1: 0x0DD79AE2,
            data2: 0xD156,
            data3: 0x45D4,
            data4: [0x9E, 0xEB, 0x3B, 0x54, 0x97, 0x69, 0xE9, 0x40],
        };
        const PLMC_EXPLORER: i32 = 4;

        let path_owned = lnk_path.to_path_buf();
        Self::run_on_sta_com(move || unsafe {
            let mut list_ptr: *mut c_void = std::ptr::null_mut();
            let hr = CoCreateInstance(
                &CLSID_TASKBAND_PIN,
                std::ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_IPINNED_LIST3,
                &mut list_ptr,
            );
            if hr < 0 || list_ptr.is_null() {
                return false;
            }
            let wide: Vec<u16> = OsStr::new(&path_owned).encode_wide().chain(std::iter::once(0)).collect();
            let pidl = ILCreateFromPathW(wide.as_ptr());
            let mut ok = false;
            if !pidl.is_null() {
                let obj = list_ptr as *mut ComObj;
                let vtbl = &*(*obj).vtbl;
                let hr_mod = (vtbl.modify)(list_ptr, std::ptr::null(), pidl as *const c_void, PLMC_EXPLORER);
                ILFree(pidl);
                ok = hr_mod >= 0;
            }
            let obj = list_ptr as *mut ComObj;
            let vtbl = &*(*obj).vtbl;
            (vtbl.release)(list_ptr);
            ok
        })
    }

    /// Returns `true` if OxideStrap is genuinely pinned to the live Windows Taskbar.
    /// On Windows, verifies via COM `IPinnedList3` (and `HKCU\...\Explorer\Taskband` `Favorites`)
    /// rather than trusting an orphaned `.lnk` file on disk inside `User Pinned\TaskBar`.
    pub fn has_taskbar_shortcut() -> bool {
        #[cfg(windows)]
        {
            if !Self::is_taskbar_test_sandbox() {
                if let Some(com_pinned) = Self::com_is_oxidestrap_taskbar_pinned() {
                    return com_pinned;
                }
                if let Some(reg_pinned) = Self::query_taskband_favorites_contains_oxidestrap() {
                    if !reg_pinned {
                        return false;
                    }
                }
            }
        }
        if let Some(taskbar) = Self::get_taskbar_pinned_dir() {
            taskbar.join("OxideStrap.lnk").exists()
        } else {
            false
        }
    }

    /// Resolves the best OxideStrap executable path to point Desktop/Taskbar shortcuts at.
    pub fn resolve_shortcut_target_exe() -> PathBuf {
        let installed = Self::get_target_exe_path();
        if installed.is_file() {
            return installed;
        }
        std::env::current_exe().unwrap_or(installed)
    }

    #[cfg(windows)]
    fn com_write_lnk_file(
        shortcut_path: &Path,
        target_exe: &Path,
        ico_path: &Path,
        work_dir: &Path,
        description: &str,
    ) -> bool {
        use std::ffi::{c_void, OsStr};
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::core::{GUID, HRESULT};
        use windows_sys::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

        // Official Microsoft SDK IShellLinkW (ShObjIdl_core.h) and IPersistFile (ObjIdl.h) vtables
        #[repr(C)]
        struct IShellLinkWVtbl {
            query_interface:
                unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
            add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
            release: unsafe extern "system" fn(*mut c_void) -> u32,
            get_path: usize,
            get_id_list: usize,
            set_id_list: usize,
            get_description: usize,
            set_description: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
            get_working_directory: usize,
            set_working_directory: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
            get_arguments: usize,
            set_arguments: usize,
            get_hotkey: usize,
            set_hotkey: usize,
            get_show_cmd: usize,
            set_show_cmd: usize,
            get_icon_location: usize,
            set_icon_location: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT,
            set_relative_path: usize,
            resolve: usize,
            set_path: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
        }

        #[repr(C)]
        struct IPersistFileVtbl {
            query_interface:
                unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
            add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
            release: unsafe extern "system" fn(*mut c_void) -> u32,
            get_class_id: usize,
            is_dirty: usize,
            load: usize,
            save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT,
        }

        #[repr(C)]
        struct ShellLinkObj {
            vtbl: *const IShellLinkWVtbl,
        }
        #[repr(C)]
        struct PersistFileObj {
            vtbl: *const IPersistFileVtbl,
        }

        const CLSID_SHELL_LINK: GUID = GUID {
            data1: 0x00021401,
            data2: 0x0000,
            data3: 0x0000,
            data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
        };
        const IID_ISHELL_LINK_W: GUID = GUID {
            data1: 0x000214F9,
            data2: 0x0000,
            data3: 0x0000,
            data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
        };
        const IID_IPERSIST_FILE: GUID = GUID {
            data1: 0x0000010B,
            data2: 0x0000,
            data3: 0x0000,
            data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
        };

        let lnk_w: Vec<u16> = OsStr::new(shortcut_path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let exe_w: Vec<u16> = OsStr::new(target_exe)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let ico_w: Vec<u16> = OsStr::new(ico_path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let dir_w: Vec<u16> = OsStr::new(work_dir)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let desc_w: Vec<u16> = description
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        Self::run_on_sta_com(move || unsafe {
            let mut sl_ptr: *mut c_void = std::ptr::null_mut();
            let hr = CoCreateInstance(
                &CLSID_SHELL_LINK,
                std::ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_ISHELL_LINK_W,
                &mut sl_ptr,
            );
            if hr < 0 || sl_ptr.is_null() {
                return false;
            }
            let vtbl = &*(*(sl_ptr as *mut ShellLinkObj)).vtbl;
            let _ = (vtbl.set_path)(sl_ptr, exe_w.as_ptr());
            let _ = (vtbl.set_working_directory)(sl_ptr, dir_w.as_ptr());
            let _ = (vtbl.set_description)(sl_ptr, desc_w.as_ptr());
            let _ = (vtbl.set_icon_location)(sl_ptr, ico_w.as_ptr(), 0);

            let mut pf_ptr: *mut c_void = std::ptr::null_mut();
            let mut saved = false;
            if (vtbl.query_interface)(sl_ptr, &IID_IPERSIST_FILE, &mut pf_ptr) >= 0
                && !pf_ptr.is_null()
            {
                let pf_vtbl = &*(*(pf_ptr as *mut PersistFileObj)).vtbl;
                saved = (pf_vtbl.save)(pf_ptr, lnk_w.as_ptr(), 1) >= 0;
                (pf_vtbl.release)(pf_ptr);
            }
            (vtbl.release)(sl_ptr);
            saved
        })
    }

    fn write_windows_lnk_file(shortcut_path: &Path, target_exe: &Path) -> bool {
        #[cfg(test)]
        {
            let is_sandbox = TEST_DESKTOP_DIR.with(|d| d.borrow().is_some())
                || TEST_TASKBAR_DIR.with(|t| t.borrow().is_some());
            if is_sandbox {
                if let Some(parent) = shortcut_path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let content = format!("LNK_TARGET={}", target_exe.display());
                return fs::write(shortcut_path, content).is_ok();
            }
        }

        if let Some(parent) = shortcut_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = Paths::ensure_directories();
        let ico_path = Paths::icon_ico_file();
        let work_dir = target_exe
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(Paths::oxidestrap_dir);

        #[cfg(windows)]
        {
            Self::com_write_lnk_file(
                shortcut_path,
                target_exe,
                &ico_path,
                &work_dir,
                "OxideStrap Roblox Bootstrapper & Launcher",
            ) && shortcut_path.is_file()
        }
        #[cfg(not(windows))]
        {
            let _ = (ico_path, work_dir);
            false
        }
    }

    /// Creates or refreshes the OxideStrap shortcut on the user's Desktop (`OxideStrap.lnk`, with `.url` fallback).
    pub fn send_shortcut_to_desktop(target_exe: &Path) -> Result<PathBuf, String> {
        let desktop = Self::get_desktop_dir()
            .ok_or_else(|| "Could not locate Windows Desktop directory.".to_string())?;
        if !desktop.exists() {
            fs::create_dir_all(&desktop)
                .map_err(|e| format!("Failed to access Desktop directory: {}", e))?;
        }

        let lnk_path = desktop.join("OxideStrap.lnk");
        let url_path = desktop.join("OxideStrap.url");

        if Self::write_windows_lnk_file(&lnk_path, target_exe) {
            if url_path.exists() {
                let _ = fs::remove_file(&url_path);
            }
            return Ok(lnk_path);
        }

        // Fallback to InternetShortcut (.url) if COM IShellLinkW is restricted
        let exe_str = target_exe.to_string_lossy();
        let content = format!(
            "[InternetShortcut]\nURL=file:///{}\nIconIndex=0\nIconFile={}\n",
            exe_str.replace('\\', "/"),
            exe_str
        );
        fs::write(&url_path, content)
            .map_err(|e| format!("Failed to create Desktop shortcut: {}", e))?;
        Ok(url_path)
    }

    /// Pins or refreshes the OxideStrap shortcut in the Windows Taskbar using COM `IPinnedList3`
    /// and Shell pin verb fallback, then verifies actual Windows Taskbar registration.
    pub fn pin_shortcut_to_taskbar(target_exe: &Path) -> Result<PathBuf, String> {
        let taskbar_dir = Self::get_taskbar_pinned_dir()
            .ok_or_else(|| "Could not locate Windows Taskbar pinned directory.".to_string())?;
        let taskbar_lnk = taskbar_dir.join("OxideStrap.lnk");

        #[cfg(test)]
        if Self::is_taskbar_test_sandbox() {
            fs::create_dir_all(&taskbar_dir)
                .map_err(|e| format!("Failed to access Taskbar pinned directory: {}", e))?;
            if !Self::write_windows_lnk_file(&taskbar_lnk, target_exe) {
                return Err("Failed to create Taskbar shortcut (.lnk).".to_string());
            }
            return Ok(taskbar_lnk);
        }

        let _ = Self::create_start_menu_shortcut(target_exe);

        if Self::has_taskbar_shortcut() {
            let _ = Self::write_windows_lnk_file(&taskbar_lnk, target_exe);
            #[cfg(windows)]
            unsafe {
                windows_sys::Win32::UI::Shell::SHChangeNotify(0x08000000, 0, std::ptr::null(), std::ptr::null());
            }
            return Ok(taskbar_lnk);
        }

        // Remove any stale unpinned orphan .lnk sitting in User Pinned\TaskBar before trying COM pin
        let _ = Self::remove_taskbar_shortcut();

        // Native Windows COM IPinnedList3::Modify(PLMC_EXPLORER=4) on Start Menu shortcut
        #[cfg(windows)]
        {
            if let Some(programs_dir) = Self::get_start_menu_programs_dir() {
                let start_lnk = programs_dir.join("OxideStrap.lnk");
                if start_lnk.is_file() {
                    let _ = Self::com_try_pin_path_to_taskbar(&start_lnk);
                }
            }
            if !Self::has_taskbar_shortcut() {
                let _ = Self::com_try_pin_path_to_taskbar(target_exe);
            }
        }

        // Verify live registration rather than blindly reporting success
        if Self::has_taskbar_shortcut() {
            let _ = fs::create_dir_all(&taskbar_dir);
            if !taskbar_lnk.exists() {
                let _ = Self::write_windows_lnk_file(&taskbar_lnk, target_exe);
            }
            #[cfg(windows)]
            unsafe {
                windows_sys::Win32::UI::Shell::SHChangeNotify(0x08000000, 0, std::ptr::null(), std::ptr::null());
            }
            return Ok(taskbar_lnk);
        }

        let _ = Self::remove_taskbar_shortcut();
        Err("Windows 11 (24H2+) blocks apps from silently pinning themselves to the Taskbar. Right-click OxideStrap on your taskbar (while open) or Start Menu -> 'Pin to taskbar'.".to_string())
    }

    fn remove_desktop_shortcut() -> std::io::Result<()> {
        if let Some(desktop) = Self::get_desktop_dir() {
            let url_path = desktop.join("OxideStrap.url");
            if url_path.exists() {
                let _ = fs::remove_file(url_path);
            }
            let lnk_path = desktop.join("OxideStrap.lnk");
            if lnk_path.exists() {
                let _ = fs::remove_file(lnk_path);
            }
        }
        Ok(())
    }

    fn remove_taskbar_shortcut() -> std::io::Result<()> {
        if let Some(taskbar) = Self::get_taskbar_pinned_dir() {
            let lnk_path = taskbar.join("OxideStrap.lnk");
            if lnk_path.exists() {
                let _ = fs::remove_file(lnk_path);
            }
        }
        Ok(())
    }

    fn get_start_menu_programs_dir() -> Option<PathBuf> {
        std::env::var("APPDATA")
            .ok()
            .map(|p| PathBuf::from(p).join("Microsoft").join("Windows").join("Start Menu").join("Programs"))
    }

    fn create_start_menu_shortcut(target_exe: &Path) -> std::io::Result<()> {
        if let Some(programs_dir) = Self::get_start_menu_programs_dir() {
            if programs_dir.is_dir() {
                let shortcut_path = programs_dir.join("OxideStrap.lnk");
                let _ = Self::write_windows_lnk_file(&shortcut_path, target_exe);
            }
        }
        Ok(())
    }

    fn remove_start_menu_shortcut() -> std::io::Result<()> {
        if let Some(programs_dir) = Self::get_start_menu_programs_dir() {
            let shortcut_path = programs_dir.join("OxideStrap.lnk");
            if shortcut_path.exists() {
                let _ = fs::remove_file(shortcut_path);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_same_file_exact_and_case() {
        let p1 = Path::new(r"C:\Test\OxideStrap.exe");
        let p2 = Path::new(r"c:\test\oxidestrap.exe");
        assert!(Installer::is_same_file(p1, p2));

        let p_verbatim = Path::new(r"\\?\C:\Test\OxideStrap.exe");
        assert!(Installer::is_same_file(p1, p_verbatim));
    }

    #[test]
    fn test_ensure_binary_installed_same_file_noop() {
        let temp = std::env::temp_dir().join(format!("oxidestrap_same_test_{}.tmp", std::process::id()));
        let _ = fs::write(&temp, b"dummy binary data");
        let res = Installer::ensure_binary_installed(&temp, &temp);
        assert!(res.is_ok());
        let _ = fs::remove_file(&temp);
    }

    #[test]
    fn test_ensure_binary_installed_identical_bytes_noop() {
        let dir = std::env::temp_dir().join(format!("oxidestrap_ident_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let src = dir.join("src.exe");
        let dst = dir.join("dst.exe");
        let payload = b"OxideStrap PE binary payload mock 12345";
        fs::write(&src, payload).unwrap();
        fs::write(&dst, payload).unwrap();

        let res = Installer::ensure_binary_installed(&src, &dst);
        assert!(res.is_ok());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_ensure_binary_installed_copy_fresh() {
        let dir = std::env::temp_dir().join(format!("oxidestrap_copy_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let src = dir.join("src.exe");
        let dst = dir.join("dst.exe");
        fs::write(&src, b"new binary version 2.0").unwrap();

        let res = Installer::ensure_binary_installed(&src, &dst);
        assert!(res.is_ok());
        assert_eq!(fs::read(&dst).unwrap(), b"new binary version 2.0");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_desktop_and_taskbar_shortcut_detection_and_creation() {
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                Installer::set_test_shortcut_dirs(None, None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let sandbox = std::env::temp_dir().join(format!("oxidestrap_shortcut_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&sandbox);
        let _guard = Guard(sandbox.clone());
        let desktop_dir = sandbox.join("Desktop");
        let taskbar_dir = sandbox.join("TaskBar");
        let _ = fs::create_dir_all(&desktop_dir);
        let _ = fs::create_dir_all(&taskbar_dir);
        let dummy_exe = sandbox.join("OxideStrap.exe");
        fs::write(&dummy_exe, b"MZdummy").unwrap();

        Installer::set_test_shortcut_dirs(Some(desktop_dir.clone()), Some(taskbar_dir.clone()));

        assert!(!Installer::has_desktop_shortcut());
        assert!(!Installer::has_taskbar_shortcut());

        // 1. Create Desktop shortcut only
        let desk_lnk = Installer::send_shortcut_to_desktop(&dummy_exe).expect("desktop shortcut");
        assert!(desk_lnk.is_file());
        assert!(Installer::has_desktop_shortcut());
        assert!(!Installer::has_taskbar_shortcut());

        // 2. Pin Taskbar shortcut
        let task_lnk = Installer::pin_shortcut_to_taskbar(&dummy_exe).expect("taskbar shortcut");
        assert!(task_lnk.is_file());
        assert!(Installer::has_desktop_shortcut());
        assert!(Installer::has_taskbar_shortcut());

        // 3. Removal cleans both
        let _ = Installer::remove_desktop_shortcut();
        let _ = Installer::remove_taskbar_shortcut();
        assert!(!Installer::has_desktop_shortcut());
        assert!(!Installer::has_taskbar_shortcut());
    }

    #[test]
    fn test_favorites_bytes_contain_shortcut_ascii_and_utf16() {
        let empty: &[u8] = &[];
        assert!(!Installer::favorites_bytes_contain_shortcut(empty, "OxideStrap.lnk"));

        let ascii_blob = b"\x00\x01TaskBar\\Google Chrome.lnk\x00OxideStrap.lnk\x00";
        assert!(Installer::favorites_bytes_contain_shortcut(ascii_blob, "OxideStrap.lnk"));
        assert!(!Installer::favorites_bytes_contain_shortcut(ascii_blob, "Discord.lnk"));

        let mut u16_blob: Vec<u8> = Vec::new();
        u16_blob.push(0xFF); // unaligned prefix byte covered via ASCII or aligned
        u16_blob.clear();
        for u in "TaskBar\\OxideStrap.lnk\0".encode_utf16() {
            u16_blob.extend_from_slice(&u.to_le_bytes());
        }
        assert!(Installer::favorites_bytes_contain_shortcut(&u16_blob, "oxidestrap.lnk"));
        assert!(!Installer::favorites_bytes_contain_shortcut(&u16_blob, "notepad.lnk"));
    }

    #[cfg(windows)]
    #[test]
    fn test_native_com_lnk_creation_writes_valid_shell_link_header() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_com_lnk_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let lnk = dir.join("OxideStrap.lnk");
        let exe = std::env::current_exe().unwrap();
        let ok = Installer::com_write_lnk_file(
            &lnk,
            &exe,
            &exe,
            &dir,
            "OxideStrap Native COM Shortcut Test",
        );
        assert!(ok, "IShellLinkW/IPersistFile should create a .lnk file cleanly");
        let bytes = fs::read(&lnk).expect("read .lnk");
        assert!(
            bytes.len() >= 76 && bytes[0..4] == [0x4C, 0x00, 0x00, 0x00],
            "native COM .lnk must start with MS-SHLLINK 0x4C header"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
