use std::sync::OnceLock;

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsOsVersion {
    Windows11,
    Windows10,
    Windows8_1,
    Windows8,
    Windows7,
    Older { major: u32, minor: u32 },
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsInfo {
    pub version: WindowsOsVersion,
    pub major: u32,
    pub minor: u32,
    pub build: u32,
}

/// Safely decodes a Win32 `REG_SZ` / `REG_EXPAND_SZ` UTF-16 buffer returned by `RegQueryValueExW`,
/// clamping `byte_size / 2` to `buf.len()` and stopping at the first embedded NUL without
/// truncating the last character when a registry value is stored without a trailing NUL.
fn decode_reg_wide_str(buf: &[u16], byte_size: u32) -> String {
    let raw_len = (byte_size as usize / 2).min(buf.len());
    let nul_len = buf[..raw_len]
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(raw_len);
    String::from_utf16_lossy(&buf[..nul_len]).trim().to_string()
}

/// Safely extracts and parses an integer build number from arbitrary registry strings.
/// Resilient against dots (e.g. "22631.3880"), suffixes ("22000-rev2"), or non-numeric prefixes ("Atlas-22621").
/// Never panics on invalid or empty input.
pub fn parse_build_number(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(first_digit_idx) = trimmed.find(|c: char| c.is_ascii_digit()) {
        let digits: String = trimmed[first_digit_idx..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        digits.parse::<u32>().ok()
    } else {
        None
    }
}

/// Classifies Windows OS version according to major/minor/build and registry `ProductName`.
/// Properly identifies customized/debloated Windows 11 and 10 builds (AtlasOS, ReviOS, Tiny11,
/// Ghost Spectre, Windows 11 IoT Enterprise LTSC) without misclassifying them as unsupported or unknown.
pub fn classify_windows_version(
    major: u32,
    minor: u32,
    build: u32,
    product_name: &str,
) -> WindowsOsVersion {
    let product_lower = product_name.to_lowercase();

    // Windows 11 indicators:
    // 1. NT kernel build >= 22000
    // 2. ProductName references Windows 11, AtlasOS 11, ReviOS 11, Ghost Spectre 11, etc.
    let is_win11 = build >= 22000
        || product_lower.contains("windows 11")
        || product_lower.contains("atlasos 11")
        || product_lower.contains("revios 11")
        || product_lower.contains("ghost spectre 11")
        || product_lower.contains("superlite 11")
        || product_lower.contains("iot enterprise ltsc 2024");

    if is_win11 {
        return WindowsOsVersion::Windows11;
    }

    // Windows 10 indicators:
    // 1. NT kernel major == 10 and build >= 10240
    // 2. ProductName references Windows 10, AtlasOS 10, ReviOS 10, etc.
    let is_win10 = (major == 10 && build >= 10240)
        || product_lower.contains("windows 10")
        || product_lower.contains("atlasos 10")
        || product_lower.contains("revios 10")
        || product_lower.contains("ghost spectre 10")
        || product_lower.contains("superlite 10")
        || product_lower.contains("iot enterprise ltsc 2021");

    if is_win10 {
        return WindowsOsVersion::Windows10;
    }

    match (major, minor) {
        (6, 3) => WindowsOsVersion::Windows8_1,
        (6, 2) => WindowsOsVersion::Windows8,
        (6, 1) => WindowsOsVersion::Windows7,
        _ => {
            if major > 10 {
                WindowsOsVersion::Windows11
            } else if major == 10 {
                WindowsOsVersion::Windows10
            } else {
                WindowsOsVersion::Older { major, minor }
            }
        }
    }
}

static CACHED_OS_INFO: OnceLock<OsInfo> = OnceLock::new();

impl OsInfo {
    /// Detects and caches the Windows OS version once per process using Win32 `RtlGetVersion`
    /// and registry inspection of `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion`.
    /// Handles custom/modified OS build strings and product names without panics or misclassification.
    pub fn detect() -> Self {
        CACHED_OS_INFO.get_or_init(Self::detect_uncached).clone()
    }

    fn detect_uncached() -> Self {
        let mut major = 10;
        let mut minor = 0;
        let mut build = 19045;
        let mut product_name = String::new();

        #[cfg(windows)]
        {
            #[repr(C)]
            #[allow(non_snake_case)]
            struct OsVersionInfoExW {
                dwOSVersionInfoSize: u32,
                dwMajorVersion: u32,
                dwMinorVersion: u32,
                dwBuildNumber: u32,
                dwPlatformId: u32,
                szCSDVersion: [u16; 128],
                wServicePackMajor: u16,
                wServicePackMinor: u16,
                wSuiteMask: u16,
                wProductType: u8,
                wReserved: u8,
            }

            #[link(name = "ntdll")]
            extern "system" {
                fn RtlGetVersion(lpVersionInformation: *mut OsVersionInfoExW) -> i32;
            }

            let mut info: OsVersionInfoExW = unsafe { std::mem::zeroed() };
            info.dwOSVersionInfoSize = std::mem::size_of::<OsVersionInfoExW>() as u32;

            if unsafe { RtlGetVersion(&mut info) } == 0 {
                major = info.dwMajorVersion;
                minor = info.dwMinorVersion;
                build = info.dwBuildNumber;
            }

            // Inspect registry for custom build strings and product name overrides
            use std::ffi::OsStr;
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::System::Registry::{
                RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
                REG_EXPAND_SZ, REG_SZ,
            };

            unsafe {
                let sub_key: Vec<u16> =
                    OsStr::new("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\0")
                        .encode_wide()
                        .collect();
                let mut hkey: HKEY = std::ptr::null_mut();

                if RegOpenKeyExW(HKEY_LOCAL_MACHINE, sub_key.as_ptr(), 0, KEY_READ, &mut hkey) == 0 {
                    let read_reg_str = |val_name: &str| -> Option<String> {
                        let name_w: Vec<u16> = OsStr::new(val_name)
                            .encode_wide()
                            .chain(std::iter::once(0))
                            .collect();
                        let mut buf = [0u16; 512];
                        let mut size = (buf.len() * 2) as u32;
                        let mut val_type = 0u32;

                        let status = RegQueryValueExW(
                            hkey,
                            name_w.as_ptr(),
                            std::ptr::null_mut(),
                            &mut val_type,
                            buf.as_mut_ptr() as *mut u8,
                            &mut size,
                        );

                        if status == 0 && (val_type == REG_SZ || val_type == REG_EXPAND_SZ) {
                            Some(decode_reg_wide_str(&buf, size))
                        } else {
                            None
                        }
                    };

                    // Check CurrentBuild or CurrentBuildNumber
                    if let Some(build_str) = read_reg_str("CurrentBuild").or_else(|| read_reg_str("CurrentBuildNumber")) {
                        if let Some(parsed) = parse_build_number(&build_str) {
                            if parsed > 0 && (build == 0 || parsed > build) {
                                build = parsed;
                            }
                        }
                    }

                    if let Some(prod) = read_reg_str("ProductName") {
                        product_name = prod;
                    }

                    RegCloseKey(hkey);
                }
            }
        }

        let version = classify_windows_version(major, minor, build, &product_name);

        OsInfo {
            version,
            major,
            minor,
            build,
        }
    }

    /// Evaluates version numbers against Roblox Corporation OS support policy
    pub fn is_roblox_supported(&self) -> bool {
        matches!(self.version, WindowsOsVersion::Windows10 | WindowsOsVersion::Windows11)
    }

    /// Status badge string formatted for the Dashboard overview
    pub fn badge_text(&self) -> &'static str {
        match self.version {
            WindowsOsVersion::Windows11 => "✔ Windows 11 (Supported)",
            WindowsOsVersion::Windows10 => "✔ Windows 10 (Supported)",
            WindowsOsVersion::Windows8_1
            | WindowsOsVersion::Windows8
            | WindowsOsVersion::Windows7
            | WindowsOsVersion::Older { .. } => "⚠ Windows 7/8 (Unsupported by Roblox)",
            WindowsOsVersion::Unknown => "Windows (Unknown Version)",
        }
    }

    #[allow(dead_code)]
    pub fn advisory_message(&self) -> &'static str {
        "Roblox Corporation officially deprecated and dropped support for Windows 7, Windows 8, and Windows 8.1 in 2024.\n\nRoblox and its 64-bit Hyperion (Byfron) Anti-Cheat mandate 64-bit Windows 10 or Windows 11.\n\nRunning on Windows 7/8 will likely cause Roblox to immediately crash or fail to launch.\n\nPlease upgrade to Windows 10 or 11 to play Roblox."
    }

    /// Displays an explicit, friendly native advisory dialog informing the user of
    /// Roblox Corporation's 64-bit Windows 10 mandate rather than a silent Hyperion crash.
    /// Returns true if user chose to proceed (OK), false if cancelled.
    pub fn show_native_advisory_dialog() -> bool {
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                MessageBoxW, IDCANCEL, MB_ICONWARNING, MB_OKCANCEL,
            };
            let title: Vec<u16> =
                "OxideStrap - Windows Compatibility Advisory\0".encode_utf16().collect();
            let text: Vec<u16> = format!(
                "Roblox Corporation officially dropped support for Windows 7, Windows 8, and Windows 8.1.\n\n\
                Roblox and its 64-bit Hyperion (Byfron) Anti-Cheat strictly mandate 64-bit Windows 10 or Windows 11.\n\n\
                Attempting to launch on this OS may result in an immediate crash or launch failure.\n\n\
                Do you want to proceed anyway?"
            ).encode_utf16().chain(std::iter::once(0)).collect();

            unsafe {
                let res = MessageBoxW(0 as _, text.as_ptr(), title.as_ptr(), MB_ICONWARNING | MB_OKCANCEL);
                res != IDCANCEL
            }
        }
        #[cfg(not(windows))]
        {
            true
        }
    }
}

/// Pure helper checking whether the required Visual C++ 2015-2022 Runtime DLLs exist inside `system_dir`.
/// Always verifies `vcruntime140.dll` and `msvcp140.dll`; when `require_64bit_eh` is true (64-bit OS
/// or WOW64 `Sysnative`), also requires `vcruntime140_1.dll` (needed by 64-bit MSVC FH4 binaries).
pub fn is_vc_runtime_present_in_dir_with_arch(
    system_dir: &std::path::Path,
    require_64bit_eh: bool,
) -> bool {
    let core_ok = system_dir.join("vcruntime140.dll").is_file()
        && system_dir.join("msvcp140.dll").is_file();
    if !core_ok {
        return false;
    }
    if require_64bit_eh {
        system_dir.join("vcruntime140_1.dll").is_file()
    } else {
        true
    }
}

/// Pure helper checking whether the required Visual C++ 2015-2022 Runtime DLLs exist inside a Windows system directory.
#[allow(dead_code)]
pub fn is_vc_runtime_present_in_dir(system_dir: &std::path::Path) -> bool {
    is_vc_runtime_present_in_dir_with_arch(system_dir, cfg!(target_pointer_width = "64"))
}

/// Checks whether Microsoft Visual C++ 2015-2022 Runtime (`vcruntime140.dll`, `msvcp140.dll`, and
/// `vcruntime140_1.dll` on 64-bit Windows / `Sysnative`) is installed on this PC.
pub fn is_vc_runtime_installed() -> bool {
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
        let sysnative = root.join("Sysnative");
        if sysnative.is_dir() {
            return is_vc_runtime_present_in_dir_with_arch(&sysnative, true);
        }
        let is_64bit_os = cfg!(target_pointer_width = "64")
            || std::env::var_os("PROCESSOR_ARCHITEW6432").is_some();
        is_vc_runtime_present_in_dir_with_arch(&root.join("System32"), is_64bit_os)
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// Returns the official Microsoft Visual C++ 2015-2022 Redistributable download URL for this OS.
pub fn vc_redist_download_url() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "https://aka.ms/vs/17/release/vc_redist.arm64.exe"
    } else if cfg!(target_arch = "x86_64") || std::env::var_os("PROCESSOR_ARCHITEW6432").is_some() {
        "https://aka.ms/vs/17/release/vc_redist.x64.exe"
    } else {
        "https://aka.ms/vs/17/release/vc_redist.x86.exe"
    }
}

/// Validates that a downloaded VC++ Redistributable payload is a real Windows PE executable.
#[allow(dead_code)]
pub fn is_valid_pe_download(bytes: &[u8]) -> bool {
    bytes.len() >= 1_000_000 && bytes.starts_with(b"MZ")
}

/// Returns `true` for Microsoft VC++ Redistributable exit codes indicating clean completion:
/// `0` (success), `3010` (success, reboot recommended), or `1638` (newer version already installed).
pub fn is_vc_redist_success_exit_code(code: u32) -> bool {
    matches!(code, 0 | 3010 | 1638)
}

/// Streams a VC++ Redistributable download directly to `dest` using a 64 KB buffer while
/// validating the Windows PE `MZ` header, minimum size (`>= 1 MB`), and maximum size (`max_bytes`).
/// Automatically deletes `dest` on any I/O or validation error.
fn stream_vc_redist_to_file<R: std::io::Read>(
    mut reader: R,
    dest: &std::path::Path,
    max_bytes: u64,
) -> Result<u64, String> {
    use std::io::{BufWriter, Write};

    struct CleanupGuard<'a> {
        path: &'a std::path::Path,
        active: bool,
    }
    impl Drop for CleanupGuard<'_> {
        fn drop(&mut self) {
            if self.active {
                let _ = std::fs::remove_file(self.path);
            }
        }
    }

    let mut guard = CleanupGuard {
        path: dest,
        active: true,
    };

    let mut total_bytes: u64 = 0;
    let mut mz_magic = [0u8; 2];
    let mut mz_len = 0usize;

    {
        let file = std::fs::File::create(dest)
            .map_err(|e| format!("Failed to stage VC++ Runtime installer: {}", e))?;
        let mut writer = BufWriter::with_capacity(64 * 1024, file);
        let mut buf = vec![0u8; 64 * 1024];

        loop {
            let n = match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("Failed reading VC++ Runtime download: {}", e)),
            };
            if mz_len < 2 {
                let take = (2 - mz_len).min(n);
                mz_magic[mz_len..mz_len + take].copy_from_slice(&buf[..take]);
                mz_len += take;
            }
            total_bytes = total_bytes.saturating_add(n as u64);
            if total_bytes > max_bytes {
                return Err("Downloaded VC++ Runtime file was invalid or incomplete.".to_string());
            }
            writer
                .write_all(&buf[..n])
                .map_err(|e| format!("Failed to stage VC++ Runtime installer: {}", e))?;
        }
        writer
            .flush()
            .map_err(|e| format!("Failed to stage VC++ Runtime installer: {}", e))?;
    }

    if total_bytes < 1_000_000 || mz_len < 2 || &mz_magic != b"MZ" {
        return Err("Downloaded VC++ Runtime file was invalid or incomplete.".to_string());
    }

    guard.active = false;
    Ok(total_bytes)
}

/// Verifies that an Authenticode certificate simple display name belongs to Microsoft.
fn is_trusted_microsoft_signer(signer_name: &str) -> bool {
    let lower = signer_name.trim().to_ascii_lowercase();
    lower.contains("microsoft corporation") || lower == "microsoft"
}

/// Verifies a staged PE executable's Authenticode digital signature using Windows `wintrust.dll!WinVerifyTrust`
/// (`WINTRUST_ACTION_GENERIC_VERIFY_V2`) and confirms the leaf signer certificate belongs to Microsoft.
#[cfg(windows)]
fn verify_microsoft_authenticode_signature(path: &std::path::Path) -> Result<(), String> {
    use core::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::core::GUID;
    use windows_sys::Win32::Foundation::{FreeLibrary, HANDLE, HMODULE, HWND, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

    const WTD_UI_NONE: u32 = 2;
    const WTD_REVOKE_NONE: u32 = 0;
    const WTD_CHOICE_FILE: u32 = 1;
    const WTD_STATEACTION_VERIFY: u32 = 1;
    const WTD_STATEACTION_CLOSE: u32 = 2;
    const CERT_NAME_SIMPLE_DISPLAY_TYPE: u32 = 4;

    const WINTRUST_ACTION_GENERIC_VERIFY_V2: GUID = GUID {
        data1: 0x00aa_c56b,
        data2: 0xcd44,
        data3: 0x11d0,
        data4: [0x8c, 0xc2, 0x00, 0xc0, 0x4f, 0xc2, 0x95, 0xee],
    };

    #[repr(C)]
    #[allow(dead_code)]
    struct WinTrustFileInfo {
        cb_struct: u32,
        pcwsz_file_path: *const u16,
        h_file: HANDLE,
        pg_known_subject: *mut GUID,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct WinTrustData {
        cb_struct: u32,
        p_policy_callback_data: *mut c_void,
        p_sip_client_data: *mut c_void,
        dw_ui_choice: u32,
        fdw_revocation_checks: u32,
        dw_union_choice: u32,
        p_file: *mut WinTrustFileInfo,
        dw_state_action: u32,
        h_wvt_state_data: HANDLE,
        pwsz_url_reference: *mut u16,
        dw_prov_flags: u32,
        dw_ui_context: u32,
        p_signature_settings: *mut c_void,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct CryptProviderCertHeader {
        cb_struct: u32,
        p_cert: *const c_void,
    }

    type WinVerifyTrustFn = unsafe extern "system" fn(HWND, *mut GUID, *mut c_void) -> i32;
    type WTHelperProvDataFromStateDataFn = unsafe extern "system" fn(HANDLE) -> *mut c_void;
    type WTHelperGetProvSignerFromChainFn =
        unsafe extern "system" fn(*mut c_void, u32, i32, u32) -> *mut c_void;
    type WTHelperGetProvCertFromChainFn =
        unsafe extern "system" fn(*mut c_void, u32) -> *mut CryptProviderCertHeader;
    type CertGetNameStringWFn =
        unsafe extern "system" fn(*const c_void, u32, u32, *const c_void, *mut u16, u32) -> u32;

    struct DllGuard(HMODULE);
    impl Drop for DllGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = FreeLibrary(self.0);
                }
            }
        }
    }

    let file_w: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let h_wintrust = crate::launcher::gpu_driver::load_system_dll("wintrust.dll");
        if h_wintrust.is_null() {
            return Err("Failed to load wintrust.dll to verify Microsoft signature.".to_string());
        }
        let _wt_guard = DllGuard(h_wintrust);

        let h_crypt32 = crate::launcher::gpu_driver::load_system_dll("crypt32.dll");
        if h_crypt32.is_null() {
            return Err("Failed to load crypt32.dll to verify Microsoft signer.".to_string());
        }
        let _cr_guard = DllGuard(h_crypt32);

        let Some(p_verify) = GetProcAddress(h_wintrust, b"WinVerifyTrust\0".as_ptr()) else {
            return Err("WinVerifyTrust export unavailable.".to_string());
        };
        let Some(p_prov_data) =
            GetProcAddress(h_wintrust, b"WTHelperProvDataFromStateData\0".as_ptr())
        else {
            return Err("WTHelperProvDataFromStateData export unavailable.".to_string());
        };
        let Some(p_get_signer) =
            GetProcAddress(h_wintrust, b"WTHelperGetProvSignerFromChain\0".as_ptr())
        else {
            return Err("WTHelperGetProvSignerFromChain export unavailable.".to_string());
        };
        let Some(p_get_cert) =
            GetProcAddress(h_wintrust, b"WTHelperGetProvCertFromChain\0".as_ptr())
        else {
            return Err("WTHelperGetProvCertFromChain export unavailable.".to_string());
        };
        let Some(p_cert_name) = GetProcAddress(h_crypt32, b"CertGetNameStringW\0".as_ptr()) else {
            return Err("CertGetNameStringW export unavailable.".to_string());
        };

        let win_verify_trust: WinVerifyTrustFn = std::mem::transmute(p_verify);
        let prov_data_fn: WTHelperProvDataFromStateDataFn = std::mem::transmute(p_prov_data);
        let get_signer_fn: WTHelperGetProvSignerFromChainFn = std::mem::transmute(p_get_signer);
        let get_cert_fn: WTHelperGetProvCertFromChainFn = std::mem::transmute(p_get_cert);
        let cert_name_fn: CertGetNameStringWFn = std::mem::transmute(p_cert_name);

        let mut file_info = WinTrustFileInfo {
            cb_struct: std::mem::size_of::<WinTrustFileInfo>() as u32,
            pcwsz_file_path: file_w.as_ptr(),
            h_file: std::ptr::null_mut(),
            pg_known_subject: std::ptr::null_mut(),
        };
        let mut wt_data = WinTrustData {
            cb_struct: std::mem::size_of::<WinTrustData>() as u32,
            p_policy_callback_data: std::ptr::null_mut(),
            p_sip_client_data: std::ptr::null_mut(),
            dw_ui_choice: WTD_UI_NONE,
            fdw_revocation_checks: WTD_REVOKE_NONE,
            dw_union_choice: WTD_CHOICE_FILE,
            p_file: &mut file_info,
            dw_state_action: WTD_STATEACTION_VERIFY,
            h_wvt_state_data: std::ptr::null_mut(),
            pwsz_url_reference: std::ptr::null_mut(),
            dw_prov_flags: 0,
            dw_ui_context: 0,
            p_signature_settings: std::ptr::null_mut(),
        };

        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let status = win_verify_trust(
            INVALID_HANDLE_VALUE,
            &mut action,
            &mut wt_data as *mut WinTrustData as *mut c_void,
        );

        let outcome = if status != 0 {
            Err(format!(
                "Authenticode signature verification failed for VC++ Runtime installer (0x{:08X}).",
                status as u32
            ))
        } else {
            let prov_data = prov_data_fn(wt_data.h_wvt_state_data);
            let signer = if !prov_data.is_null() {
                get_signer_fn(prov_data, 0, 0, 0)
            } else {
                std::ptr::null_mut()
            };
            let cert_hdr = if !signer.is_null() {
                get_cert_fn(signer, 0)
            } else {
                std::ptr::null_mut()
            };
            let p_cert = if !cert_hdr.is_null() {
                (*cert_hdr).p_cert
            } else {
                std::ptr::null()
            };

            if p_cert.is_null() {
                Err("Unable to read Authenticode signer certificate for VC++ Runtime installer."
                    .to_string())
            } else {
                let mut name_buf = [0u16; 256];
                let chars = cert_name_fn(
                    p_cert,
                    CERT_NAME_SIMPLE_DISPLAY_TYPE,
                    0,
                    std::ptr::null(),
                    name_buf.as_mut_ptr(),
                    name_buf.len() as u32,
                );
                let len = (chars as usize).saturating_sub(1).min(name_buf.len());
                let signer_name = String::from_utf16_lossy(&name_buf[..len]);
                if is_trusted_microsoft_signer(&signer_name) {
                    Ok(())
                } else {
                    Err(format!(
                        "VC++ Runtime installer signer '{}' is not Microsoft.",
                        signer_name
                    ))
                }
            }
        };

        // Always release WinTrust provider state data before returning
        wt_data.dw_state_action = WTD_STATEACTION_CLOSE;
        let _ = win_verify_trust(
            INVALID_HANDLE_VALUE,
            &mut action,
            &mut wt_data as *mut WinTrustData as *mut c_void,
        );

        outcome
    }
}

/// Downloads Microsoft's official Visual C++ 2015-2022 Redistributable over HTTPS into
/// `%LOCALAPPDATA%\OxideStrap\cache\`, verifies its Microsoft Authenticode signature via
/// `wintrust.dll!WinVerifyTrust`, and runs it via Win32 `ShellExecuteExW` (`runas` + `/install /passive /norestart`).
pub fn install_vc_redist_headlessly() -> Result<String, String> {
    if cfg!(test) || crate::launcher::gpu_driver::is_test_harness_active() {
        return Err("Skipped VC++ Redistributable download during test harness.".to_string());
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use std::time::Duration;
        use windows_sys::Win32::Foundation::{
            CloseHandle, GetLastError, WAIT_OBJECT_0, WAIT_TIMEOUT,
        };
        use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
        use windows_sys::Win32::UI::Shell::{
            ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        const MAX_VC_REDIST_BYTES: u64 = 64 * 1024 * 1024;
        const VC_REDIST_WAIT_TIMEOUT_MS: u32 = 300_000;

        let url = vc_redist_download_url();
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .map_err(|e| format!("Failed to initialize HTTPS client for VC++ Runtime: {}", e))?;
        let resp = agent
            .get(url)
            .set("User-Agent", concat!("OxideStrap/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(90))
            .call()
            .map_err(|e| format!("Failed to download Microsoft VC++ Runtime: {}", e))?;

        let cache_dir = crate::config::Paths::oxidestrap_dir().join("cache");
        std::fs::create_dir_all(&cache_dir)
            .map_err(|e| format!("Failed to create OxideStrap cache directory: {}", e))?;
        let staged_path = cache_dir.join(format!(
            "OxideStrap_vc_redist_{}.exe",
            std::process::id()
        ));

        struct StagedFileGuard(std::path::PathBuf);
        impl Drop for StagedFileGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let _cleanup = StagedFileGuard(staged_path.clone());

        stream_vc_redist_to_file(resp.into_reader(), &staged_path, MAX_VC_REDIST_BYTES)?;
        verify_microsoft_authenticode_signature(&staged_path)?;

        let verb_w: Vec<u16> = "runas\0".encode_utf16().collect();
        let file_w: Vec<u16> = staged_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let params_w: Vec<u16> = "/install /passive /norestart\0".encode_utf16().collect();

        unsafe {
            let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
            sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
            sei.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
            sei.lpVerb = verb_w.as_ptr();
            sei.lpFile = file_w.as_ptr();
            sei.lpParameters = params_w.as_ptr();
            sei.nShow = SW_SHOWNORMAL;

            if ShellExecuteExW(&mut sei) == 0 {
                let err = GetLastError();
                if err == 1223 {
                    Err("Administrator permission (UAC) was cancelled.".to_string())
                } else {
                    Err(format!(
                        "Failed to launch VC++ Runtime installer (Win32 error {}).",
                        err
                    ))
                }
            } else if !sei.hProcess.is_null() {
                let wait_rc = WaitForSingleObject(sei.hProcess, VC_REDIST_WAIT_TIMEOUT_MS);
                if wait_rc == WAIT_TIMEOUT {
                    CloseHandle(sei.hProcess);
                    return Err(
                        "Microsoft VC++ Runtime installer timed out after 5 minutes.".to_string(),
                    );
                }
                if wait_rc != WAIT_OBJECT_0 {
                    CloseHandle(sei.hProcess);
                    return Err(format!(
                        "Failed waiting for Microsoft VC++ Runtime installer (wait status {}).",
                        wait_rc
                    ));
                }
                let mut exit_code: u32 = 1;
                let got_code = GetExitCodeProcess(sei.hProcess, &mut exit_code) != 0;
                CloseHandle(sei.hProcess);
                if got_code && is_vc_redist_success_exit_code(exit_code) {
                    if exit_code == 3010 {
                        Ok("Microsoft Visual C++ Runtime installed (restart Windows to finish registration).".to_string())
                    } else {
                        Ok("Microsoft Visual C++ Runtime installed.".to_string())
                    }
                } else {
                    Err(format!(
                        "Microsoft VC++ Runtime installer exited with code {}.",
                        exit_code
                    ))
                }
            } else {
                Ok("Microsoft Visual C++ Runtime installer finished.".to_string())
            }
        }
    }
    #[cfg(not(windows))]
    {
        Err("Visual C++ Runtime installation is only available on Windows.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_os_detection_does_not_panic() {
        let os = OsInfo::detect();
        let os_cached = OsInfo::detect();
        assert_eq!(os, os_cached);
        println!(
            "Detected OS: {:?}, Major: {}, Minor: {}, Build: {}",
            os.version, os.major, os.minor, os.build
        );
        assert!(os.major >= 5);
        let badge = os.badge_text();
        assert!(badge.contains("Windows"));
    }

    #[test]
    fn test_parse_build_number_edge_cases() {
        assert_eq!(parse_build_number("22631"), Some(22631));
        assert_eq!(parse_build_number("22631.3880"), Some(22631));
        assert_eq!(parse_build_number("26100.1"), Some(26100));
        assert_eq!(parse_build_number("AtlasOS-22621"), Some(22621));
        assert_eq!(parse_build_number("Ghost Spectre 22000-v2"), Some(22000));
        assert_eq!(parse_build_number(""), None);
        assert_eq!(parse_build_number("   "), None);
        assert_eq!(parse_build_number("NoDigitsHere"), None);
    }

    #[test]
    fn test_customized_os_classification() {
        // AtlasOS Windows 11
        let atlas = classify_windows_version(10, 0, 22631, "AtlasOS 11 23H2");
        assert_eq!(atlas, WindowsOsVersion::Windows11);

        // Windows 11 IoT Enterprise LTSC
        let iot = classify_windows_version(10, 0, 26100, "Windows 11 IoT Enterprise LTSC");
        assert_eq!(iot, WindowsOsVersion::Windows11);

        // ReviOS 11
        let revi = classify_windows_version(10, 0, 22621, "ReviOS 11");
        assert_eq!(revi, WindowsOsVersion::Windows11);

        // Ghost Spectre Windows 11 Superlite
        let ghost = classify_windows_version(10, 0, 22000, "Ghost Spectre Windows 11 Superlite");
        assert_eq!(ghost, WindowsOsVersion::Windows11);

        // Microsoft bug where ProductName is "Windows 10 Pro" but build is 22631 (Win 11)
        let ms_bug = classify_windows_version(10, 0, 22631, "Windows 10 Pro");
        assert_eq!(ms_bug, WindowsOsVersion::Windows11);

        // Standard Windows 10
        let win10 = classify_windows_version(10, 0, 19045, "Windows 10 Pro");
        assert_eq!(win10, WindowsOsVersion::Windows10);
    }

    #[test]
    fn test_compatibility_classification() {
        let win10 = OsInfo {
            version: WindowsOsVersion::Windows10,
            major: 10,
            minor: 0,
            build: 19045,
        };
        assert!(win10.is_roblox_supported());
        assert_eq!(win10.badge_text(), "✔ Windows 10 (Supported)");

        let win11 = OsInfo {
            version: WindowsOsVersion::Windows11,
            major: 10,
            minor: 0,
            build: 22631,
        };
        assert!(win11.is_roblox_supported());
        assert_eq!(win11.badge_text(), "✔ Windows 11 (Supported)");

        let win7 = OsInfo {
            version: WindowsOsVersion::Windows7,
            major: 6,
            minor: 1,
            build: 7601,
        };
        assert!(!win7.is_roblox_supported());
        assert_eq!(win7.badge_text(), "⚠ Windows 7/8 (Unsupported by Roblox)");

        let win8 = OsInfo {
            version: WindowsOsVersion::Windows8_1,
            major: 6,
            minor: 3,
            build: 9600,
        };
        assert!(!win8.is_roblox_supported());
        assert_eq!(win8.badge_text(), "⚠ Windows 7/8 (Unsupported by Roblox)");
        assert!(win7.advisory_message().contains("Roblox Corporation"));
        assert!(win8.advisory_message().contains("Windows 10 or Windows 11"));
    }

    #[test]
    fn test_vc_runtime_detection_and_installer_validation() {
        let dir = std::env::temp_dir().join(format!("oxidestrap_vcrt_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!is_vc_runtime_present_in_dir_with_arch(&dir, false));
        assert!(!is_vc_runtime_present_in_dir_with_arch(&dir, true));
        std::fs::write(dir.join("vcruntime140.dll"), b"MZ").unwrap();
        // Missing msvcp140.dll must still return false
        assert!(!is_vc_runtime_present_in_dir_with_arch(&dir, false));
        assert!(!is_vc_runtime_present_in_dir_with_arch(&dir, true));
        std::fs::write(dir.join("msvcp140.dll"), b"MZ").unwrap();
        // 32-bit check succeeds with vcruntime140 + msvcp140; 64-bit still requires vcruntime140_1.dll
        assert!(is_vc_runtime_present_in_dir_with_arch(&dir, false));
        assert!(!is_vc_runtime_present_in_dir_with_arch(&dir, true));
        std::fs::write(dir.join("vcruntime140_1.dll"), b"MZ").unwrap();
        assert!(is_vc_runtime_present_in_dir_with_arch(&dir, true));
        assert!(is_vc_runtime_present_in_dir(&dir));
        let _ = std::fs::remove_dir_all(&dir);

        // Verify REG_SZ decoding never truncates unterminated strings or panics on oversized byte counts
        let unterminated: Vec<u16> = "22631".encode_utf16().collect();
        assert_eq!(decode_reg_wide_str(&unterminated, (unterminated.len() * 2) as u32), "22631");
        let nul_terminated: Vec<u16> = "26100\0garbage".encode_utf16().collect();
        assert_eq!(decode_reg_wide_str(&nul_terminated, 9999), "26100");

        // Verify Microsoft Authenticode signer predicate and WinVerifyTrust rejection on unsigned payload
        assert!(is_trusted_microsoft_signer("Microsoft Corporation"));
        assert!(!is_trusted_microsoft_signer("Untrusted Publisher LLC"));
        assert!(!is_trusted_microsoft_signer(""));

        #[cfg(windows)]
        {
            let unsigned_pe = std::env::temp_dir().join(format!(
                "oxidestrap_unsigned_vc_test_{}.exe",
                std::process::id()
            ));
            std::fs::write(&unsigned_pe, b"MZnot_signed_binary").unwrap();
            assert!(
                verify_microsoft_authenticode_signature(&unsigned_pe).is_err(),
                "Unsigned binary must fail WinVerifyTrust Authenticode verification"
            );
            let _ = std::fs::remove_file(&unsigned_pe);
        }

        assert!(vc_redist_download_url().starts_with("https://aka.ms/vs/17/release/vc_redist."));
        assert!(!is_valid_pe_download(b"<html>error</html>"));
        assert!(!is_valid_pe_download(b"MZtiny"));
        let mut big_pe = vec![0u8; 1_000_000];
        big_pe[0] = b'M';
        big_pe[1] = b'Z';
        assert!(is_valid_pe_download(&big_pe));

        assert!(is_vc_redist_success_exit_code(0));
        assert!(is_vc_redist_success_exit_code(3010));
        assert!(is_vc_redist_success_exit_code(1638));
        assert!(!is_vc_redist_success_exit_code(1602));
        assert!(install_vc_redist_headlessly().is_err());

        // Verify streaming VC++ redist helper validates PE & cleans temp file on failure
        let tmp_ok = std::env::temp_dir().join(format!("oxidestrap_vc_stream_ok_{}.exe", std::process::id()));
        let tmp_bad = std::env::temp_dir().join(format!("oxidestrap_vc_stream_bad_{}.exe", std::process::id()));
        let _ = std::fs::remove_file(&tmp_ok);
        let _ = std::fs::remove_file(&tmp_bad);

        assert!(stream_vc_redist_to_file(std::io::Cursor::new(b"<html>404</html>"), &tmp_bad, 2_000_000).is_err());
        assert!(!tmp_bad.exists(), "invalid download temp file must be deleted");

        assert!(stream_vc_redist_to_file(std::io::Cursor::new(&big_pe), &tmp_bad, 500_000).is_err());
        assert!(!tmp_bad.exists(), "oversized download temp file must be deleted");

        let written = stream_vc_redist_to_file(std::io::Cursor::new(&big_pe), &tmp_ok, 2_000_000).unwrap();
        assert_eq!(written, 1_000_000);
        assert!(tmp_ok.is_file());
        let _ = std::fs::remove_file(&tmp_ok);
    }
}
