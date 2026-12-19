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

impl OsInfo {
    /// Detects Windows OS version using Win32 `RtlGetVersion` and registry inspection
    /// of `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion`.
    /// Handles custom/modified OS build strings and product names without panics or misclassification.
    pub fn detect() -> Self {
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
                            let len = (size as usize / 2).saturating_sub(1);
                            let s = String::from_utf16_lossy(&buf[..len]);
                            Some(s.trim_matches('\0').trim().to_string())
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

/// Pure helper checking whether `vcruntime140.dll` exists inside a Windows system directory.
pub fn is_vc_runtime_present_in_dir(system_dir: &std::path::Path) -> bool {
    system_dir.join("vcruntime140.dll").is_file()
}

/// Checks whether Microsoft Visual C++ 2015-2022 Runtime (`vcruntime140.dll`) is installed on this PC.
pub fn is_vc_runtime_installed() -> bool {
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
        let sysnative = root.join("Sysnative");
        if sysnative.is_dir() && is_vc_runtime_present_in_dir(&sysnative) {
            return true;
        }
        is_vc_runtime_present_in_dir(&root.join("System32"))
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
pub fn is_valid_pe_download(bytes: &[u8]) -> bool {
    bytes.len() >= 1_000_000 && bytes.starts_with(b"MZ")
}

/// Returns `true` for Microsoft VC++ Redistributable exit codes indicating clean completion:
/// `0` (success), `3010` (success, reboot recommended), or `1638` (newer version already installed).
pub fn is_vc_redist_success_exit_code(code: u32) -> bool {
    matches!(code, 0 | 3010 | 1638)
}

/// Downloads Microsoft's official Visual C++ 2015-2022 Redistributable over HTTPS and runs it
/// headlessly via Win32 `ShellExecuteExW` (`runas` + `/install /quiet /norestart`).
pub fn install_vc_redist_headlessly() -> Result<String, String> {
    if cfg!(test) || crate::launcher::gpu_driver::is_test_harness_active() {
        return Err("Skipped VC++ Redistributable download during test harness.".to_string());
    }
    #[cfg(windows)]
    {
        use std::io::Read;
        use std::os::windows::ffi::OsStrExt;
        use std::time::Duration;
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, WaitForSingleObject, INFINITE,
        };
        use windows_sys::Win32::UI::Shell::{
            ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

        const MAX_VC_REDIST_BYTES: u64 = 64 * 1024 * 1024;
        let url = vc_redist_download_url();
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(90))
            .build();
        let resp = agent
            .get(url)
            .set("User-Agent", "OxideStrap/0.5.1")
            .call()
            .map_err(|e| format!("Failed to download Microsoft VC++ Runtime: {}", e))?;

        let mut bytes: Vec<u8> = Vec::new();
        resp.into_reader()
            .take(MAX_VC_REDIST_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Failed reading VC++ Runtime download: {}", e))?;

        if bytes.len() as u64 > MAX_VC_REDIST_BYTES || !is_valid_pe_download(&bytes) {
            return Err("Downloaded VC++ Runtime file was invalid or incomplete.".to_string());
        }

        let temp_path = std::env::temp_dir().join(format!(
            "OxideStrap_vc_redist_{}.exe",
            std::process::id()
        ));
        std::fs::write(&temp_path, &bytes)
            .map_err(|e| format!("Failed to stage VC++ Runtime installer: {}", e))?;

        let verb_w: Vec<u16> = "runas\0".encode_utf16().collect();
        let file_w: Vec<u16> = temp_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let params_w: Vec<u16> = "/install /quiet /norestart\0".encode_utf16().collect();

        let result = unsafe {
            let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
            sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
            sei.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
            sei.lpVerb = verb_w.as_ptr();
            sei.lpFile = file_w.as_ptr();
            sei.lpParameters = params_w.as_ptr();
            sei.nShow = SW_HIDE;

            if ShellExecuteExW(&mut sei) == 0 {
                let err = GetLastError();
                if err == 1223 {
                    Err("Administrator permission (UAC) was cancelled.".to_string())
                } else {
                    Err(format!("Failed to launch VC++ Runtime installer (Win32 error {}).", err))
                }
            } else if !sei.hProcess.is_null() {
                WaitForSingleObject(sei.hProcess, INFINITE);
                let mut exit_code: u32 = 1;
                let got_code = GetExitCodeProcess(sei.hProcess, &mut exit_code) != 0;
                CloseHandle(sei.hProcess);
                if got_code && is_vc_redist_success_exit_code(exit_code) {
                    if exit_code == 3010 {
                        Ok("Microsoft Visual C++ Runtime installed silently (restart Windows to finish registration).".to_string())
                    } else {
                        Ok("Microsoft Visual C++ Runtime installed silently.".to_string())
                    }
                } else {
                    Err(format!("Microsoft VC++ Runtime installer exited with code {}.", exit_code))
                }
            } else {
                Ok("Microsoft Visual C++ Runtime installer finished.".to_string())
            }
        };

        let _ = std::fs::remove_file(&temp_path);
        result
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
        assert!(!is_vc_runtime_present_in_dir(&dir));
        std::fs::write(dir.join("vcruntime140.dll"), b"MZ").unwrap();
        assert!(is_vc_runtime_present_in_dir(&dir));
        let _ = std::fs::remove_dir_all(&dir);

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
    }
}
