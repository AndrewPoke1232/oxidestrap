use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_EXPAND_SZ,
    REG_SZ,
};
use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

pub struct RegistryManager;

pub const WINDOWS_RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const TRAY_STARTUP_VALUE_NAME: &str = "OxideStrapTray";
pub const OXIDESTRAP_MODEL_PROGID: &str = "OxideStrap.RobloxModel";
pub const MODEL_FILE_EXTENSIONS: &[&str] = &[".rbxm", ".rbxmx"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelAssociationStatus {
    Registered,
    OverriddenByUserChoice(String),
    NotRegistered,
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

impl RegistryManager {
    /// Registers the executable as the handler for Player (`roblox-player:`, `roblox:`)
    /// and Studio (`roblox-studio:`, `roblox-studio-auth:`) URI protocols.
    /// Defensively handles restricted or read-only registry policies on `HKCU\Software\Classes`.
    pub fn register_protocols(exe_path: &Path) -> Result<(), String> {
        let exe_str = exe_path.to_str().ok_or("Invalid exe path string")?;
        let cmd_val = format!("\"{}\" \"%1\"", exe_str);
        let icon_val = format!("\"{}\",0", exe_str);

        Self::register_single_protocol("roblox-player", "URL:Roblox Protocol", &cmd_val, Some(&icon_val))?;
        Self::register_single_protocol("roblox", "URL:Roblox Protocol", &cmd_val, Some(&icon_val))?;
        Self::register_single_protocol("roblox-studio", "URL: Roblox Studio Protocol", &cmd_val, Some(&icon_val))?;
        Self::register_single_protocol("roblox-studio-auth", "URL: Roblox Studio Auth Protocol", &cmd_val, Some(&icon_val))?;
        let _ = Self::register_model_file_associations(exe_path);

        Ok(())
    }

    /// Registers or repairs only the Roblox Studio website/OAuth URI handlers (`roblox-studio:`, `roblox-studio-auth:`)
    /// plus `.rbxm` / `.rbxmx` model file associations.
    pub fn register_studio_protocols(exe_path: &Path) -> Result<(), String> {
        let exe_str = exe_path.to_str().ok_or("Invalid exe path string")?;
        let cmd_val = format!("\"{}\" \"%1\"", exe_str);
        let icon_val = format!("\"{}\",0", exe_str);

        Self::register_single_protocol("roblox-studio", "URL: Roblox Studio Protocol", &cmd_val, Some(&icon_val))?;
        Self::register_single_protocol("roblox-studio-auth", "URL: Roblox Studio Auth Protocol", &cmd_val, Some(&icon_val))?;
        let _ = Self::register_model_file_associations(exe_path);
        Ok(())
    }

    /// Registers the AppUserModelId in HKCU\Software\Classes\AppUserModelId\OxideStrap
    /// so that modern Windows Toast Notifications display "OxideStrap" and the custom Oxide icon
    /// in the toast header.
    pub fn register_aumid() -> Result<(), String> {
        let icon_path = crate::config::Paths::icon_png_file();
        let icon_str = icon_path.to_str().unwrap_or_default();
        Self::register_aumid_internal("OxideStrap", "OxideStrap", icon_str)
    }

    pub fn register_aumid_internal(
        aumid: &str,
        display_name: &str,
        icon_path: &str,
    ) -> Result<(), String> {
        let sub_key = format!(r"Software\Classes\AppUserModelId\{}", aumid);

        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            let sub_key_w = to_wide_null(&sub_key);
            let mut disposition = 0u32;

            let mut status = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sub_key_w.as_ptr(),
                0,
                std::ptr::null_mut(),
                0,
                KEY_WRITE | KEY_READ,
                std::ptr::null(),
                &mut hkey,
                &mut disposition,
            );

            if status != ERROR_SUCCESS {
                const KEY_SET_VALUE: u32 = 0x0002;
                status = RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    sub_key_w.as_ptr(),
                    0,
                    KEY_SET_VALUE,
                    &mut hkey,
                );
            }

            if status != ERROR_SUCCESS {
                return Err(format!(
                    "Failed to create or open registry key HKCU\\{}: Win32 Error {}",
                    sub_key, status
                ));
            }

            // Set DisplayName (REG_SZ)
            let dn_name = to_wide_null("DisplayName");
            let dn_val = to_wide_null(display_name);
            RegSetValueExW(
                hkey,
                dn_name.as_ptr(),
                0,
                REG_SZ,
                dn_val.as_ptr() as *const u8,
                (dn_val.len() * 2) as u32,
            );

            // Set IconUri (REG_SZ)
            let icon_name = to_wide_null("IconUri");
            let icon_val = to_wide_null(icon_path);
            RegSetValueExW(
                hkey,
                icon_name.as_ptr(),
                0,
                REG_SZ,
                icon_val.as_ptr() as *const u8,
                (icon_val.len() * 2) as u32,
            );

            // Set IconPath (REG_SZ) for legacy shell and taskbar compatibility
            let icon_path_name = to_wide_null("IconPath");
            RegSetValueExW(
                hkey,
                icon_path_name.as_ptr(),
                0,
                REG_SZ,
                icon_val.as_ptr() as *const u8,
                (icon_val.len() * 2) as u32,
            );

            // Set IconBackgroundColor (REG_SZ) for clean transparent icon rendering
            let bg_name = to_wide_null("IconBackgroundColor");
            let bg_val = to_wide_null("0");
            RegSetValueExW(
                hkey,
                bg_name.as_ptr(),
                0,
                REG_SZ,
                bg_val.as_ptr() as *const u8,
                (bg_val.len() * 2) as u32,
            );

            // Set ShowInSettings (REG_DWORD = 1)
            let show_name = to_wide_null("ShowInSettings");
            let show_val: u32 = 1;
            RegSetValueExW(
                hkey,
                show_name.as_ptr(),
                0,
                REG_DWORD,
                &show_val as *const u32 as *const u8,
                std::mem::size_of::<u32>() as u32,
            );

            RegCloseKey(hkey);
        }

        Ok(())
    }

    pub fn is_aumid_registered() -> bool {
        let sub_key_w = to_wide_null(r"Software\Classes\AppUserModelId\OxideStrap");
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, sub_key_w.as_ptr(), 0, KEY_READ, &mut hkey) == ERROR_SUCCESS {
                RegCloseKey(hkey);
                true
            } else {
                false
            }
        }
    }

    fn register_single_protocol(
        scheme: &str,
        description: &str,
        command: &str,
        default_icon: Option<&str>,
    ) -> Result<(), String> {
        let base_sub_key = format!(r"Software\Classes\{}", scheme);
        let cmd_sub_key = format!(r"Software\Classes\{}\shell\open\command", scheme);
        let icon_sub_key = format!(r"Software\Classes\{}\DefaultIcon", scheme);

        unsafe {
            // 1. Create or open base key with defensive access rights
            let mut hkey: HKEY = std::ptr::null_mut();
            let sub_key_w = to_wide_null(&base_sub_key);
            let mut disposition = 0u32;

            // First attempt: Standard KEY_WRITE | KEY_READ
            let mut status = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sub_key_w.as_ptr(),
                0,
                std::ptr::null_mut(),
                0,
                KEY_WRITE | KEY_READ,
                std::ptr::null(),
                &mut hkey,
                &mut disposition,
            );

            // Fallback for restricted user policies: Request minimal set-value/sub-key rights
            if status != ERROR_SUCCESS {
                const KEY_SET_VALUE: u32 = 0x0002;
                const KEY_CREATE_SUB_KEY: u32 = 0x0004;
                status = RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    sub_key_w.as_ptr(),
                    0,
                    std::ptr::null_mut(),
                    0,
                    KEY_SET_VALUE | KEY_CREATE_SUB_KEY,
                    std::ptr::null(),
                    &mut hkey,
                    &mut disposition,
                );
            }

            // Fallback: If key already exists but creation is disallowed, open directly
            if status != ERROR_SUCCESS {
                const KEY_SET_VALUE: u32 = 0x0002;
                status = RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    sub_key_w.as_ptr(),
                    0,
                    KEY_SET_VALUE,
                    &mut hkey,
                );
            }

            if status != ERROR_SUCCESS {
                let err_detail = if status == 5 {
                    format!(
                        "Registry access denied: HKCU\\{} is write-protected or restricted by security policy (Win32 Error 5).",
                        base_sub_key
                    )
                } else {
                    format!(
                        "Failed to create or open registry key for HKCU\\{}: Win32 Error {}",
                        base_sub_key, status
                    )
                };
                return Err(err_detail);
            }

            // Set default value (description)
            let desc_w = to_wide_null(description);
            let desc_status = RegSetValueExW(
                hkey,
                std::ptr::null(),
                0,
                REG_SZ,
                desc_w.as_ptr() as *const u8,
                (desc_w.len() * 2) as u32,
            );
            if desc_status != ERROR_SUCCESS {
                RegCloseKey(hkey);
                return Err(format!(
                    "Failed to set description in HKCU\\{}: Win32 Error {}",
                    base_sub_key, desc_status
                ));
            }

            // Set "URL Protocol" value
            let url_proto_name = to_wide_null("URL Protocol");
            let empty_val = to_wide_null("");
            let url_status = RegSetValueExW(
                hkey,
                url_proto_name.as_ptr(),
                0,
                REG_SZ,
                empty_val.as_ptr() as *const u8,
                (empty_val.len() * 2) as u32,
            );
            RegCloseKey(hkey);

            if url_status != ERROR_SUCCESS {
                return Err(format!(
                    "Failed to set URL Protocol value in HKCU\\{}: Win32 Error {}",
                    base_sub_key, url_status
                ));
            }

            // 2. Create or open command subkey
            let mut cmd_hkey: HKEY = std::ptr::null_mut();
            let cmd_sub_key_w = to_wide_null(&cmd_sub_key);
            let mut cmd_disposition = 0u32;

            let mut cmd_status = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                cmd_sub_key_w.as_ptr(),
                0,
                std::ptr::null_mut(),
                0,
                KEY_WRITE | KEY_READ,
                std::ptr::null(),
                &mut cmd_hkey,
                &mut cmd_disposition,
            );

            if cmd_status != ERROR_SUCCESS {
                const KEY_SET_VALUE: u32 = 0x0002;
                cmd_status = RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    cmd_sub_key_w.as_ptr(),
                    0,
                    std::ptr::null_mut(),
                    0,
                    KEY_SET_VALUE,
                    std::ptr::null(),
                    &mut cmd_hkey,
                    &mut cmd_disposition,
                );
            }

            if cmd_status != ERROR_SUCCESS {
                const KEY_SET_VALUE: u32 = 0x0002;
                cmd_status = RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    cmd_sub_key_w.as_ptr(),
                    0,
                    KEY_SET_VALUE,
                    &mut cmd_hkey,
                );
            }

            if cmd_status != ERROR_SUCCESS {
                let err_detail = if cmd_status == 5 {
                    format!(
                        "Registry access denied: HKCU\\{} is write-protected or restricted by security policy (Win32 Error 5).",
                        cmd_sub_key
                    )
                } else {
                    format!(
                        "Failed to create or open command key HKCU\\{}: Win32 Error {}",
                        cmd_sub_key, cmd_status
                    )
                };
                return Err(err_detail);
            }

            let cmd_w = to_wide_null(command);
            let set_cmd_status = RegSetValueExW(
                cmd_hkey,
                std::ptr::null(),
                0,
                REG_SZ,
                cmd_w.as_ptr() as *const u8,
                (cmd_w.len() * 2) as u32,
            );
            RegCloseKey(cmd_hkey);

            if set_cmd_status != ERROR_SUCCESS {
                return Err(format!(
                    "Failed to set command value in HKCU\\{}: Win32 Error {}",
                    cmd_sub_key, set_cmd_status
                ));
            }

            // 3. Optional DefaultIcon subkey (non-fatal if restricted)
            if let Some(icon_str) = default_icon {
                let mut icon_hkey: HKEY = std::ptr::null_mut();
                let icon_sub_key_w = to_wide_null(&icon_sub_key);
                let mut icon_disp = 0u32;
                if RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    icon_sub_key_w.as_ptr(),
                    0,
                    std::ptr::null_mut(),
                    0,
                    KEY_WRITE | KEY_READ,
                    std::ptr::null(),
                    &mut icon_hkey,
                    &mut icon_disp,
                ) == ERROR_SUCCESS
                {
                    let icon_w = to_wide_null(icon_str);
                    RegSetValueExW(
                        icon_hkey,
                        std::ptr::null(),
                        0,
                        REG_SZ,
                        icon_w.as_ptr() as *const u8,
                        (icon_w.len() * 2) as u32,
                    );
                    RegCloseKey(icon_hkey);
                }
            }
        }

        Ok(())
    }

    fn is_scheme_registered(scheme_cmd_sub_key: &str, exe_path: &Path) -> bool {
        let exe_str = match exe_path.to_str() {
            Some(s) => s,
            None => return false,
        };

        let cmd_sub_key_w = to_wide_null(scheme_cmd_sub_key);
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, cmd_sub_key_w.as_ptr(), 0, KEY_READ, &mut hkey)
                != ERROR_SUCCESS
            {
                return false;
            }

            let mut buffer = [0u16; 1024];
            let mut buf_size = (buffer.len() * 2) as u32;
            let query_status = RegQueryValueExW(
                hkey,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                buffer.as_mut_ptr() as *mut u8,
                &mut buf_size,
            );
            RegCloseKey(hkey);

            if query_status == ERROR_SUCCESS {
                let u16_len = ((buf_size as usize) / 2).min(buffer.len());
                let trimmed_len = buffer[..u16_len].iter().position(|&c| c == 0).unwrap_or(u16_len);
                let val_str = String::from_utf16_lossy(&buffer[..trimmed_len]);
                return contains_ignore_ascii_case(&val_str, exe_str);
            }
        }
        false
    }

    /// Checks if OxideStrap is registered as the `roblox-player:` protocol handler using read-only access.
    pub fn is_registered(exe_path: &Path) -> bool {
        Self::is_scheme_registered(r"Software\Classes\roblox-player\shell\open\command", exe_path)
    }

    /// Checks if OxideStrap is registered as the website Edit (`roblox-studio:`) protocol handler.
    pub fn is_studio_registered(exe_path: &Path) -> bool {
        Self::is_scheme_registered(r"Software\Classes\roblox-studio\shell\open\command", exe_path)
    }

    /// Unregisters protocol handlers with clear error reporting on restricted registry keys.
    pub fn unregister_protocols() -> Result<(), String> {
        let keys_to_delete = [
            r"Software\Classes\roblox-player\DefaultIcon",
            r"Software\Classes\roblox-player\shell\open\command",
            r"Software\Classes\roblox-player\shell\open",
            r"Software\Classes\roblox-player\shell",
            r"Software\Classes\roblox-player",
            r"Software\Classes\roblox\DefaultIcon",
            r"Software\Classes\roblox\shell\open\command",
            r"Software\Classes\roblox\shell\open",
            r"Software\Classes\roblox\shell",
            r"Software\Classes\roblox",
            r"Software\Classes\roblox-studio\DefaultIcon",
            r"Software\Classes\roblox-studio\shell\open\command",
            r"Software\Classes\roblox-studio\shell\open",
            r"Software\Classes\roblox-studio\shell",
            r"Software\Classes\roblox-studio",
            r"Software\Classes\roblox-studio-auth\DefaultIcon",
            r"Software\Classes\roblox-studio-auth\shell\open\command",
            r"Software\Classes\roblox-studio-auth\shell\open",
            r"Software\Classes\roblox-studio-auth\shell",
            r"Software\Classes\roblox-studio-auth",
            r"Software\Classes\AppUserModelId\OxideStrap",
        ];

        let mut access_denied_key = None;
        unsafe {
            for sub_key in keys_to_delete {
                let sub_key_w = to_wide_null(sub_key);
                let status = RegDeleteKeyW(HKEY_CURRENT_USER, sub_key_w.as_ptr());
                // 5 = ERROR_ACCESS_DENIED
                if status == 5 {
                    access_denied_key = Some(sub_key);
                }
            }
        }

        let _ = Self::unregister_model_file_associations();

        if let Some(key) = access_denied_key {
            Err(format!(
                "Registry policy restriction: Access denied while deleting HKCU\\{} (Win32 Error 5)",
                key
            ))
        } else {
            Ok(())
        }
    }

    pub fn format_tray_startup_command(exe_path: &Path) -> Result<String, String> {
        let exe_str = exe_path
            .to_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Invalid executable path for Windows startup entry".to_string())?;
        Ok(format!("\"{}\" --tray", exe_str))
    }

    pub fn set_tray_startup_in_subkey(sub_key: &str, exe_path: &Path) -> Result<(), String> {
        let cmd = Self::format_tray_startup_command(exe_path)?;
        let sub_key_w = to_wide_null(sub_key);
        let val_name_w = to_wide_null(TRAY_STARTUP_VALUE_NAME);
        let cmd_w = to_wide_null(&cmd);

        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            let mut disposition = 0u32;
            let mut status = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sub_key_w.as_ptr(),
                0,
                std::ptr::null_mut(),
                0,
                KEY_WRITE | KEY_READ,
                std::ptr::null(),
                &mut hkey,
                &mut disposition,
            );
            if status != ERROR_SUCCESS {
                const KEY_SET_VALUE: u32 = 0x0002;
                status = RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    sub_key_w.as_ptr(),
                    0,
                    KEY_SET_VALUE,
                    &mut hkey,
                );
            }
            if status != ERROR_SUCCESS {
                return Err(format!(
                    "Failed to open HKCU\\{} for Windows startup: Win32 Error {}",
                    sub_key, status
                ));
            }
            let set_status = RegSetValueExW(
                hkey,
                val_name_w.as_ptr(),
                0,
                REG_SZ,
                cmd_w.as_ptr() as *const u8,
                (cmd_w.len() * 2) as u32,
            );
            RegCloseKey(hkey);
            if set_status != ERROR_SUCCESS {
                return Err(format!(
                    "Failed to write startup value HKCU\\{}\\{}: Win32 Error {}",
                    sub_key, TRAY_STARTUP_VALUE_NAME, set_status
                ));
            }
        }
        Ok(())
    }

    pub fn remove_tray_startup_in_subkey(sub_key: &str) -> Result<(), String> {
        let sub_key_w = to_wide_null(sub_key);
        let val_name_w = to_wide_null(TRAY_STARTUP_VALUE_NAME);
        const KEY_SET_VALUE: u32 = 0x0002;
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            let open_status = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                sub_key_w.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut hkey,
            );
            if open_status == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            if open_status != ERROR_SUCCESS {
                return Err(format!(
                    "Failed to open HKCU\\{} while removing startup entry: Win32 Error {}",
                    sub_key, open_status
                ));
            }
            let del_status = RegDeleteValueW(hkey, val_name_w.as_ptr());
            RegCloseKey(hkey);
            if del_status == ERROR_SUCCESS || del_status == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(format!(
                    "Failed to remove startup value HKCU\\{}\\{}: Win32 Error {}",
                    sub_key, TRAY_STARTUP_VALUE_NAME, del_status
                ))
            }
        }
    }

    pub fn query_tray_startup_command_in_subkey(sub_key: &str) -> Option<String> {
        let sub_key_w = to_wide_null(sub_key);
        let val_name_w = to_wide_null(TRAY_STARTUP_VALUE_NAME);
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                sub_key_w.as_ptr(),
                0,
                KEY_READ,
                &mut hkey,
            ) != ERROR_SUCCESS
            {
                return None;
            }
            let mut value_type = 0u32;
            let mut buffer = [0u16; 1024];
            let mut buf_size = (buffer.len() * std::mem::size_of::<u16>()) as u32;
            let status = RegQueryValueExW(
                hkey,
                val_name_w.as_ptr(),
                std::ptr::null_mut(),
                &mut value_type,
                buffer.as_mut_ptr() as *mut u8,
                &mut buf_size,
            );
            RegCloseKey(hkey);
            if status == ERROR_SUCCESS && (value_type == REG_SZ || value_type == REG_EXPAND_SZ) {
                let u16_len = ((buf_size as usize) / 2).min(buffer.len());
                let trimmed_len = buffer[..u16_len].iter().position(|&c| c == 0).unwrap_or(u16_len);
                let val_str = String::from_utf16_lossy(&buffer[..trimmed_len]);
                let trimmed = val_str.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
        None
    }

    pub fn is_tray_startup_enabled_in_subkey(sub_key: &str) -> bool {
        Self::query_tray_startup_command_in_subkey(sub_key)
            .map_or(false, |cmd| contains_ignore_ascii_case(&cmd, "--tray"))
    }

    pub fn is_tray_startup_enabled() -> bool {
        Self::is_tray_startup_enabled_in_subkey(WINDOWS_RUN_SUBKEY)
    }

    pub fn set_tray_startup_enabled(enabled: bool, exe_path: &Path) -> Result<(), String> {
        if enabled {
            Self::set_tray_startup_in_subkey(WINDOWS_RUN_SUBKEY, exe_path)
        } else {
            Self::remove_tray_startup_in_subkey(WINDOWS_RUN_SUBKEY)
        }
    }

    pub fn remove_tray_startup() -> Result<(), String> {
        Self::remove_tray_startup_in_subkey(WINDOWS_RUN_SUBKEY)
    }

    fn set_hkcu_sz_value(sub_key: &str, value_name: Option<&str>, data: &str) -> Result<(), String> {
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            let sub_key_w = to_wide_null(sub_key);
            let mut disposition = 0u32;
            let mut status = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sub_key_w.as_ptr(),
                0,
                std::ptr::null_mut(),
                0,
                KEY_WRITE | KEY_READ,
                std::ptr::null(),
                &mut hkey,
                &mut disposition,
            );
            if status != ERROR_SUCCESS {
                const KEY_SET_VALUE: u32 = 0x0002;
                status = RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    sub_key_w.as_ptr(),
                    0,
                    KEY_SET_VALUE,
                    &mut hkey,
                );
            }
            if status != ERROR_SUCCESS {
                return Err(format!(
                    "Failed to open/create HKCU\\{}: Win32 Error {}",
                    sub_key, status
                ));
            }
            let val_name_w = value_name.map(to_wide_null);
            let val_name_ptr = val_name_w
                .as_ref()
                .map_or(std::ptr::null(), |v| v.as_ptr());
            let data_w = to_wide_null(data);
            let set_status = RegSetValueExW(
                hkey,
                val_name_ptr,
                0,
                REG_SZ,
                data_w.as_ptr() as *const u8,
                (data_w.len() * 2) as u32,
            );
            RegCloseKey(hkey);
            if set_status != ERROR_SUCCESS {
                return Err(format!(
                    "Failed to set value in HKCU\\{}: Win32 Error {}",
                    sub_key, set_status
                ));
            }
        }
        Ok(())
    }

    fn query_hkcu_sz_value(sub_key: &str, value_name: Option<&str>) -> Option<String> {
        let sub_key_w = to_wide_null(sub_key);
        let val_name_w = value_name.map(to_wide_null);
        let val_name_ptr = val_name_w
            .as_ref()
            .map_or(std::ptr::null(), |v| v.as_ptr());
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, sub_key_w.as_ptr(), 0, KEY_READ, &mut hkey)
                != ERROR_SUCCESS
            {
                return None;
            }
            let mut value_type = 0u32;
            let mut buffer = [0u16; 1024];
            let mut buf_size = (buffer.len() * std::mem::size_of::<u16>()) as u32;
            let status = RegQueryValueExW(
                hkey,
                val_name_ptr,
                std::ptr::null_mut(),
                &mut value_type,
                buffer.as_mut_ptr() as *mut u8,
                &mut buf_size,
            );
            RegCloseKey(hkey);
            if status == ERROR_SUCCESS && (value_type == REG_SZ || value_type == REG_EXPAND_SZ) {
                let u16_len = ((buf_size as usize) / 2).min(buffer.len());
                let trimmed_len = buffer[..u16_len].iter().position(|&c| c == 0).unwrap_or(u16_len);
                let val_str = String::from_utf16_lossy(&buffer[..trimmed_len]);
                let trimmed = val_str.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
        None
    }

    fn notify_shell_associations_changed() {
        unsafe {
            SHChangeNotify(
                SHCNE_ASSOCCHANGED as i32,
                SHCNF_IDLIST,
                std::ptr::null(),
                std::ptr::null(),
            );
        }
    }

    /// Registers `HKCU\Software\Classes\.rbxm` & `.rbxmx` (`OxideStrap.RobloxModel`) plus an
    /// "Open with..." entry (`Applications\OxideStrap.exe`) without touching `.rbxl` / `.rbxlx`.
    pub fn register_model_file_associations(exe_path: &Path) -> Result<(), String> {
        Self::register_model_file_associations_under(r"Software\Classes", exe_path)?;
        Self::notify_shell_associations_changed();
        Ok(())
    }

    pub fn register_model_file_associations_under(
        classes_root: &str,
        exe_path: &Path,
    ) -> Result<(), String> {
        let exe_str = exe_path.to_str().ok_or("Invalid exe path string")?;
        let cmd_val = format!("\"{}\" \"%1\"", exe_str);
        let icon_val = format!("\"{}\",0", exe_str);

        // 1. Register OxideStrap.RobloxModel ProgID
        let prog_base = format!(r"{}\{}", classes_root, OXIDESTRAP_MODEL_PROGID);
        Self::set_hkcu_sz_value(&prog_base, None, "Roblox Studio Model File (OxideStrap)")?;
        Self::set_hkcu_sz_value(
            &format!(r"{}\DefaultIcon", prog_base),
            None,
            &icon_val,
        )?;
        Self::set_hkcu_sz_value(
            &format!(r"{}\shell\open\command", prog_base),
            None,
            &cmd_val,
        )?;

        // 2. Bind .rbxm and .rbxmx to OxideStrap.RobloxModel (leaves .rbxl / .rbxlx untouched)
        for ext in MODEL_FILE_EXTENSIONS {
            let ext_key = format!(r"{}\{}", classes_root, ext);
            Self::set_hkcu_sz_value(&ext_key, None, OXIDESTRAP_MODEL_PROGID)?;
            let _ = Self::set_hkcu_sz_value(
                &format!(r"{}\OpenWithProgids", ext_key),
                Some(OXIDESTRAP_MODEL_PROGID),
                "",
            );
        }

        // 3. Register Applications\OxideStrap.exe so OxideStrap always appears in Windows "Open with..."
        let app_base = format!(r"{}\Applications\OxideStrap.exe", classes_root);
        let _ = Self::set_hkcu_sz_value(&app_base, Some("FriendlyAppName"), "OxideStrap");
        let _ = Self::set_hkcu_sz_value(
            &format!(r"{}\DefaultIcon", app_base),
            None,
            &icon_val,
        );
        let _ = Self::set_hkcu_sz_value(
            &format!(r"{}\shell\open\command", app_base),
            None,
            &cmd_val,
        );
        for ext in [".rbxm", ".rbxmx", ".rbxl", ".rbxlx"] {
            let _ = Self::set_hkcu_sz_value(
                &format!(r"{}\SupportedTypes", app_base),
                Some(ext),
                "",
            );
        }

        Ok(())
    }

    /// Checks whether `.rbxm` / `.rbxmx` model files are registered to OxideStrap and detects
    /// Windows Explorer `UserChoice` overrides without attempting to bypass system hashes.
    pub fn model_file_association_status(exe_path: &Path) -> ModelAssociationStatus {
        Self::model_file_association_status_under(
            r"Software\Classes",
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts",
            exe_path,
        )
    }

    pub fn model_file_association_status_under(
        classes_root: &str,
        file_exts_root: &str,
        exe_path: &Path,
    ) -> ModelAssociationStatus {
        let user_choice = Self::query_hkcu_sz_value(
            &format!(r"{}\.rbxm\UserChoice", file_exts_root),
            Some("ProgId"),
        );
        if let Some(ref prog_id) = user_choice {
            let is_ours = prog_id.eq_ignore_ascii_case(OXIDESTRAP_MODEL_PROGID)
                || prog_id.eq_ignore_ascii_case(r"Applications\OxideStrap.exe");
            if !is_ours {
                return ModelAssociationStatus::OverriddenByUserChoice(prog_id.clone());
            }
        }

        let cmd_key = format!(
            r"{}\{}\shell\open\command",
            classes_root, OXIDESTRAP_MODEL_PROGID
        );
        let cmd_matches = Self::is_scheme_registered(&cmd_key, exe_path);
        let rbxm_points_to_us = Self::query_hkcu_sz_value(&format!(r"{}\.rbxm", classes_root), None)
            .map_or(false, |v| v.eq_ignore_ascii_case(OXIDESTRAP_MODEL_PROGID));

        if cmd_matches && (rbxm_points_to_us || user_choice.is_some()) {
            ModelAssociationStatus::Registered
        } else {
            ModelAssociationStatus::NotRegistered
        }
    }

    /// Returns `true` if another non-OxideStrap ProgID already owns `.rbxm` in `HKCU\Software\Classes\.rbxm`.
    pub fn has_foreign_model_association() -> bool {
        if let Some(existing) = Self::query_hkcu_sz_value(r"Software\Classes\.rbxm", None) {
            return !existing.eq_ignore_ascii_case(OXIDESTRAP_MODEL_PROGID);
        }
        false
    }

    /// Cleanly removes OxideStrap's `.rbxm` / `.rbxmx` ProgID and extension bindings (only when
    /// still owned by `OxideStrap.RobloxModel`), without disturbing third-party handlers.
    pub fn unregister_model_file_associations() -> Result<(), String> {
        Self::unregister_model_file_associations_under(r"Software\Classes")?;
        Self::notify_shell_associations_changed();
        Ok(())
    }

    pub fn unregister_model_file_associations_under(classes_root: &str) -> Result<(), String> {
        unsafe {
            for ext in MODEL_FILE_EXTENSIONS {
                let ext_key = format!(r"{}\{}", classes_root, ext);
                let owp_key = format!(r"{}\OpenWithProgids", ext_key);
                // Remove our OpenWithProgids value
                let owp_w = to_wide_null(&owp_key);
                let mut hkey: HKEY = std::ptr::null_mut();
                const KEY_SET_VALUE: u32 = 0x0002;
                if RegOpenKeyExW(HKEY_CURRENT_USER, owp_w.as_ptr(), 0, KEY_SET_VALUE, &mut hkey)
                    == ERROR_SUCCESS
                {
                    let val_w = to_wide_null(OXIDESTRAP_MODEL_PROGID);
                    let _ = RegDeleteValueW(hkey, val_w.as_ptr());
                    RegCloseKey(hkey);
                }
                let _ = RegDeleteKeyW(HKEY_CURRENT_USER, owp_w.as_ptr());

                // Only delete the extension key / default if it still points to OxideStrap.RobloxModel
                let owned_by_us = Self::query_hkcu_sz_value(&ext_key, None)
                    .map_or(false, |v| v.eq_ignore_ascii_case(OXIDESTRAP_MODEL_PROGID));
                if owned_by_us {
                    let ext_w = to_wide_null(&ext_key);
                    if RegOpenKeyExW(HKEY_CURRENT_USER, ext_w.as_ptr(), 0, KEY_SET_VALUE, &mut hkey)
                        == ERROR_SUCCESS
                    {
                        let _ = RegDeleteValueW(hkey, std::ptr::null());
                        RegCloseKey(hkey);
                    }
                    let _ = RegDeleteKeyW(HKEY_CURRENT_USER, ext_w.as_ptr());
                }
            }

            let keys = [
                format!(r"{}\{}\DefaultIcon", classes_root, OXIDESTRAP_MODEL_PROGID),
                format!(r"{}\{}\shell\open\command", classes_root, OXIDESTRAP_MODEL_PROGID),
                format!(r"{}\{}\shell\open", classes_root, OXIDESTRAP_MODEL_PROGID),
                format!(r"{}\{}\shell", classes_root, OXIDESTRAP_MODEL_PROGID),
                format!(r"{}\{}", classes_root, OXIDESTRAP_MODEL_PROGID),
                format!(r"{}\Applications\OxideStrap.exe\SupportedTypes", classes_root),
                format!(r"{}\Applications\OxideStrap.exe\DefaultIcon", classes_root),
                format!(r"{}\Applications\OxideStrap.exe\shell\open\command", classes_root),
                format!(r"{}\Applications\OxideStrap.exe\shell\open", classes_root),
                format!(r"{}\Applications\OxideStrap.exe\shell", classes_root),
                format!(r"{}\Applications\OxideStrap.exe", classes_root),
                format!(r"{}\Applications", classes_root),
            ];
            for k in &keys {
                let kw = to_wide_null(k);
                let _ = RegDeleteKeyW(HKEY_CURRENT_USER, kw.as_ptr());
            }
        }
        Ok(())
    }
}

fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.len() > h.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static REG_TEST_SEQ: AtomicUsize = AtomicUsize::new(1);

    struct TestSubkeyGuard {
        subkey: String,
    }

    impl TestSubkeyGuard {
        fn new(tag: &str) -> Self {
            let seq = REG_TEST_SEQ.fetch_add(1, Ordering::SeqCst);
            Self {
                subkey: format!(
                    r"Software\OxideStrapTest\{}_{}_{}",
                    tag,
                    std::process::id(),
                    seq
                ),
            }
        }
    }

    impl Drop for TestSubkeyGuard {
        fn drop(&mut self) {
            let _ = RegistryManager::remove_tray_startup_in_subkey(&self.subkey);
            unsafe {
                let sub_w = to_wide_null(&self.subkey);
                let _ = RegDeleteKeyW(HKEY_CURRENT_USER, sub_w.as_ptr());
                let parent_w = to_wide_null(r"Software\OxideStrapTest");
                let _ = RegDeleteKeyW(HKEY_CURRENT_USER, parent_w.as_ptr());
            }
        }
    }

    #[test]
    fn test_is_registered_does_not_panic() {
        let path = Path::new(r"C:\NonExistent\OxideStrap.exe");
        assert!(!RegistryManager::is_registered(path));
    }

    #[test]
    fn test_tray_startup_registry_isolated_subkey_roundtrip() {
        let guard = TestSubkeyGuard::new("RunUnit");
        let exe = Path::new(r"C:\Program Files\OxideStrap\OxideStrap.exe");
        assert_eq!(
            RegistryManager::format_tray_startup_command(exe).unwrap(),
            r#""C:\Program Files\OxideStrap\OxideStrap.exe" --tray"#
        );

        assert!(!RegistryManager::is_tray_startup_enabled_in_subkey(&guard.subkey));
        assert_eq!(
            RegistryManager::query_tray_startup_command_in_subkey(&guard.subkey),
            None
        );

        RegistryManager::set_tray_startup_in_subkey(&guard.subkey, exe).unwrap();
        assert!(RegistryManager::is_tray_startup_enabled_in_subkey(&guard.subkey));
        assert_eq!(
            RegistryManager::query_tray_startup_command_in_subkey(&guard.subkey).as_deref(),
            Some(r#""C:\Program Files\OxideStrap\OxideStrap.exe" --tray"#)
        );

        RegistryManager::remove_tray_startup_in_subkey(&guard.subkey).unwrap();
        assert!(!RegistryManager::is_tray_startup_enabled_in_subkey(&guard.subkey));
        assert_eq!(
            RegistryManager::query_tray_startup_command_in_subkey(&guard.subkey),
            None
        );

        // Idempotent when already removed (ERROR_FILE_NOT_FOUND)
        RegistryManager::remove_tray_startup_in_subkey(&guard.subkey).unwrap();
    }

    #[test]
    fn test_model_file_association_isolated_roundtrip_and_user_choice_detection() {
        let guard = TestSubkeyGuard::new("ModelAssoc");
        let classes_root = format!(r"{}\Classes", guard.subkey);
        let file_exts_root = format!(r"{}\FileExts", guard.subkey);
        let exe = Path::new(r"C:\Users\Admin\AppData\Local\OxideStrap\OxideStrap.exe");

        assert_eq!(
            RegistryManager::model_file_association_status_under(&classes_root, &file_exts_root, exe),
            ModelAssociationStatus::NotRegistered
        );

        RegistryManager::register_model_file_associations_under(&classes_root, exe).unwrap();
        assert_eq!(
            RegistryManager::model_file_association_status_under(&classes_root, &file_exts_root, exe),
            ModelAssociationStatus::Registered
        );

        // Simulate Windows UserChoice override pointing to Notepad
        let uc_key = format!(r"{}\.rbxm\UserChoice", file_exts_root);
        RegistryManager::set_hkcu_sz_value(&uc_key, Some("ProgId"), "Applications\\notepad.exe")
            .unwrap();
        assert_eq!(
            RegistryManager::model_file_association_status_under(&classes_root, &file_exts_root, exe),
            ModelAssociationStatus::OverriddenByUserChoice("Applications\\notepad.exe".to_string())
        );

        // Clean up isolated UserChoice & model keys
        RegistryManager::unregister_model_file_associations_under(&classes_root).unwrap();
        unsafe {
            for k in [
                uc_key.clone(),
                format!(r"{}\.rbxm", file_exts_root),
                file_exts_root.clone(),
                classes_root.clone(),
            ] {
                let kw = to_wide_null(&k);
                let _ = RegDeleteKeyW(HKEY_CURRENT_USER, kw.as_ptr());
            }
        }
        assert_eq!(
            RegistryManager::model_file_association_status_under(&classes_root, &file_exts_root, exe),
            ModelAssociationStatus::NotRegistered
        );
    }
}
