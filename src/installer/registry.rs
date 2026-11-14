use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_SZ,
};

pub struct RegistryManager;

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

        Ok(())
    }

    /// Registers or repairs only the Roblox Studio website/OAuth URI handlers (`roblox-studio:`, `roblox-studio-auth:`).
    pub fn register_studio_protocols(exe_path: &Path) -> Result<(), String> {
        let exe_str = exe_path.to_str().ok_or("Invalid exe path string")?;
        let cmd_val = format!("\"{}\" \"%1\"", exe_str);
        let icon_val = format!("\"{}\",0", exe_str);

        Self::register_single_protocol("roblox-studio", "URL: Roblox Studio Protocol", &cmd_val, Some(&icon_val))?;
        Self::register_single_protocol("roblox-studio-auth", "URL: Roblox Studio Auth Protocol", &cmd_val, Some(&icon_val))?;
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

        if let Some(key) = access_denied_key {
            Err(format!(
                "Registry policy restriction: Access denied while deleting HKCU\\{} (Win32 Error 5)",
                key
            ))
        } else {
            Ok(())
        }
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

    #[test]
    fn test_is_registered_does_not_panic() {
        let path = Path::new(r"C:\NonExistent\OxideStrap.exe");
        assert!(!RegistryManager::is_registered(path));
    }
}
