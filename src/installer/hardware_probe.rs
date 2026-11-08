//! Windows-Only Hardware & OS Architecture Diagnostic Probe for the OxideStrap Installer
//!
//! Detects the true underlying Windows Operating System architecture (`x64`, `x32 / x86`, `ARM64`)
//! even when running inside a 32-bit WoW64 installer process, queries the CPU model, vendor,
//! logical core count, and hardware instruction sets (`SSE2`, `SSE4.1`, `SSE4.2`, `AVX`, `AVX2`,
//! `FMA`, `BMI1`, `BMI2`), and determines the exact OxideStrap executable (`x64` vs `x32`) built
//! for the current Windows device.

#[cfg(not(target_os = "windows"))]
compile_error!("OxideStrap Installer is strictly compatible with Windows ONLY (macOS is not supported).");

use crate::launcher::cpu_features::CpuFeatures;
use crate::launcher::os_compat::{OsInfo, WindowsOsVersion};

/// True native Windows Operating System architecture
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeOsArch {
    /// 64-Bit Windows Operating System (x64 / AMD64 / Intel 64)
    X64,
    /// 32-Bit Windows Operating System (x32 / x86 / IA-32)
    X32,
    /// 64-Bit Windows on ARM (ARM64 with Prism/WoW64 x64 & x32 emulation)
    Arm64,
}

#[allow(dead_code)]
impl NativeOsArch {
    pub fn short_code(&self) -> &'static str {
        match self {
            NativeOsArch::X64 => "x64 (64-Bit)",
            NativeOsArch::X32 => "x32 / x86 (32-Bit)",
            NativeOsArch::Arm64 => "ARM64 (64-Bit ARM)",
        }
    }

    pub fn display_title(&self) -> &'static str {
        match self {
            NativeOsArch::X64 => "64-Bit Windows Operating System (x64 / AMD64)",
            NativeOsArch::X32 => "32-Bit Windows Operating System (x32 / x86)",
            NativeOsArch::Arm64 => "64-Bit Windows on ARM (ARM64 + x64/x32 Emulation)",
        }
    }

    pub fn is_64bit_capable(&self) -> bool {
        matches!(self, NativeOsArch::X64 | NativeOsArch::Arm64)
    }
}

/// Which OxideStrap executable variant is recommended for the current Windows PC
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecommendedBinary {
    /// `dist\x64\OxideStrap.exe` (64-Bit Native PE32+)
    X64,
    /// `dist\x32\OxideStrap.exe` (32-Bit Native PE32)
    X32,
}

impl RecommendedBinary {
    pub fn label(&self) -> &'static str {
        match self {
            RecommendedBinary::X64 => "OxideStrap.exe (x64 - 64-Bit Native Windows Executable)",
            RecommendedBinary::X32 => "OxideStrap.exe (x32 - 32-Bit Native Windows Executable)",
        }
    }

    pub fn relative_dist_path(&self) -> &'static str {
        match self {
            RecommendedBinary::X64 => r"dist\x64\OxideStrap.exe",
            RecommendedBinary::X32 => r"dist\x32\OxideStrap.exe",
        }
    }

    pub fn standalone_filename(&self) -> &'static str {
        match self {
            RecommendedBinary::X64 => "OxideStrap-x64.exe",
            RecommendedBinary::X32 => "OxideStrap-x32.exe",
        }
    }
}

/// CPU instruction set compatibility tier for OxideStrap
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuCompatTier {
    /// CPU supports SSE2 + AVX2 (Full SIMD Hardware Acceleration + Universal Baseline)
    FullAvx2Accelerated,
    /// CPU supports SSE2 baseline without AVX2 (100% Compatible via Universal Portable Baseline)
    UniversalSse2Baseline,
    /// Non-x86 or ARM64 CPU running via Windows Prism/WoW64 translation
    Arm64Translated,
}

impl CpuCompatTier {
    pub fn badge_text(&self) -> &'static str {
        match self {
            CpuCompatTier::FullAvx2Accelerated => {
                "PASS - 100% Compatible (SSE2 Baseline + AVX2 Hardware Acceleration)"
            }
            CpuCompatTier::UniversalSse2Baseline => {
                "PASS - 100% Compatible (Universal SSE2 Portable Mode - Legacy CPU Safe)"
            }
            CpuCompatTier::Arm64Translated => {
                "PASS - Compatible via Windows ARM64 Prism / WoW64 Emulation"
            }
        }
    }
}

/// Comprehensive hardware & OS diagnostic report gathered by the OxideStrap Windows Installer
#[derive(Debug, Clone)]
pub struct HardwareDiagnosticReport {
    pub os_info: OsInfo,
    pub os_product_name: String,
    pub native_os_arch: NativeOsArch,
    pub installer_process_arch: &'static str,
    pub cpu_brand: String,
    pub cpu_vendor: String,
    pub cpu_logical_cores: u32,
    pub cpu_base_mhz: Option<u32>,
    pub cpu_features: CpuFeatures,
    pub cpu_compat_tier: CpuCompatTier,
    pub recommended_binary: RecommendedBinary,
    pub recommendation_reason: String,
    pub x64_binary_compatible: bool,
    pub x32_binary_compatible: bool,
}

#[allow(dead_code)]
impl HardwareDiagnosticReport {
    /// Probes the current Windows machine's OS architecture, Windows build, CPU model,
    /// logical cores, and hardware instruction sets to determine the right executable.
    pub fn gather() -> Self {
        let os_info = OsInfo::detect();
        let (native_os_arch, cpu_logical_cores) = detect_native_os_arch_and_cores();
        let (cpu_brand, cpu_vendor, cpu_base_mhz, os_product_name) = query_registry_cpu_and_os_strings(&os_info);
        let cpu_features = CpuFeatures::detect();

        let cpu_compat_tier = if native_os_arch == NativeOsArch::Arm64 {
            CpuCompatTier::Arm64Translated
        } else if cpu_features.avx2 {
            CpuCompatTier::FullAvx2Accelerated
        } else {
            CpuCompatTier::UniversalSse2Baseline
        };

        let (recommended_binary, x64_binary_compatible, x32_binary_compatible, recommendation_reason) =
            evaluate_executable_recommendation(native_os_arch, &cpu_brand, cpu_compat_tier);

        Self {
            os_info,
            os_product_name,
            native_os_arch,
            installer_process_arch: std::env::consts::ARCH,
            cpu_brand,
            cpu_vendor,
            cpu_logical_cores,
            cpu_base_mhz,
            cpu_features,
            cpu_compat_tier,
            recommended_binary,
            recommendation_reason,
            x64_binary_compatible,
            x32_binary_compatible,
        }
    }

    /// Formats a human-readable list of supported SIMD/CPU instruction sets on this machine
    pub fn supported_instruction_sets_summary(&self) -> String {
        let mut sets = Vec::new();
        if self.cpu_features.sse2 {
            sets.push("SSE2");
        }
        if self.cpu_features.sse41 {
            sets.push("SSE4.1");
        }
        if self.cpu_features.sse42 {
            sets.push("SSE4.2");
        }
        if self.cpu_features.avx {
            sets.push("AVX");
        }
        if self.cpu_features.avx2 {
            sets.push("AVX2");
        }
        if self.cpu_features.fma {
            sets.push("FMA");
        }
        if self.cpu_features.bmi1 {
            sets.push("BMI1");
        }
        if self.cpu_features.bmi2 {
            sets.push("BMI2");
        }
        if sets.is_empty() {
            if self.native_os_arch == NativeOsArch::Arm64 {
                "ARM64 NEON + Windows x86/x64 Emulation".to_string()
            } else {
                "Standard x86 Baseline".to_string()
            }
        } else {
            sets.join("  |  ")
        }
    }
}

/// Pure decision function so both unit tests and live hardware probes share identical logic
pub fn evaluate_executable_recommendation(
    native_os_arch: NativeOsArch,
    cpu_brand: &str,
    cpu_compat_tier: CpuCompatTier,
) -> (RecommendedBinary, bool, bool, String) {
    match native_os_arch {
        NativeOsArch::X64 => {
            let accel_note = match cpu_compat_tier {
                CpuCompatTier::FullAvx2Accelerated => {
                    "with full SSE2 + AVX2 hardware acceleration"
                }
                _ => "using OxideStrap's universal SSE2 portable baseline (safe for all CPUs)",
            };
            let reason = format!(
                "Detected a 64-Bit Windows Operating System (x64) running on '{}'. \
                 The 64-Bit Native executable (dist\\x64\\OxideStrap.exe) is the right executable for this device, \
                 delivering full 64-bit address space and direct compatibility with 64-bit Roblox Player & Studio {}.",
                cpu_brand, accel_note
            );
            (RecommendedBinary::X64, true, true, reason)
        }
        NativeOsArch::Arm64 => {
            let reason = format!(
                "Detected 64-Bit Windows on ARM (ARM64) running on '{}'. \
                 The 64-Bit executable (dist\\x64\\OxideStrap.exe) is the recommended executable for this device \
                 via Windows 11 Prism x64 translation, and the 32-Bit executable (dist\\x32\\OxideStrap.exe) is also supported via WoW64.",
                cpu_brand
            );
            (RecommendedBinary::X64, true, true, reason)
        }
        NativeOsArch::X32 => {
            let reason = format!(
                "Detected a 32-Bit Windows Operating System (x32 / x86) running on '{}'. \
                 64-bit executables (x64) cannot run on a 32-bit Windows installation. \
                 The 32-Bit Native executable (dist\\x32\\OxideStrap.exe) is the exact right executable required for this device.",
                cpu_brand
            );
            (RecommendedBinary::X32, false, true, reason)
        }
    }
}

fn detect_native_os_arch_and_cores() -> (NativeOsArch, u32) {
    use windows_sys::Win32::System::SystemInformation::{GetNativeSystemInfo, SYSTEM_INFO};

    let mut sys_info: SYSTEM_INFO = unsafe { std::mem::zeroed() };
    unsafe {
        GetNativeSystemInfo(&mut sys_info);
    }

    let arch_code = unsafe { sys_info.Anonymous.Anonymous.wProcessorArchitecture };
    let cores = sys_info.dwNumberOfProcessors.max(1);

    // PROCESSOR_ARCHITECTURE_AMD64 = 9
    // PROCESSOR_ARCHITECTURE_ARM64 = 12
    // PROCESSOR_ARCHITECTURE_IA64 = 6
    // PROCESSOR_ARCHITECTURE_INTEL = 0
    let arch = match arch_code {
        9 | 6 => NativeOsArch::X64,
        12 => NativeOsArch::Arm64,
        0 => {
            // Secondary check via environment variables in case of unusual compatibility shims
            if let Ok(w6432) = std::env::var("PROCESSOR_ARCHITEW6432") {
                let upper = w6432.to_ascii_uppercase();
                if upper.contains("AMD64") || upper.contains("X64") {
                    return (NativeOsArch::X64, cores);
                }
                if upper.contains("ARM64") {
                    return (NativeOsArch::Arm64, cores);
                }
            }
            if cfg!(target_pointer_width = "64") {
                NativeOsArch::X64
            } else {
                NativeOsArch::X32
            }
        }
        _ => {
            if cfg!(target_pointer_width = "64") {
                NativeOsArch::X64
            } else {
                NativeOsArch::X32
            }
        }
    };

    (arch, cores)
}

fn query_registry_cpu_and_os_strings(os_info: &OsInfo) -> (String, String, Option<u32>, String) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
        REG_DWORD, REG_EXPAND_SZ, REG_SZ,
    };

    let mut cpu_brand = String::new();
    let mut cpu_vendor = String::new();
    let mut cpu_mhz: Option<u32> = None;
    let mut os_product_name = String::new();

    unsafe {
        // 1. Read CPU details from HKLM\HARDWARE\Description\System\CentralProcessor\0
        let cpu_subkey: Vec<u16> = OsStr::new("HARDWARE\\Description\\System\\CentralProcessor\\0\0")
            .encode_wide()
            .collect();
        let mut hkey_cpu: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, cpu_subkey.as_ptr(), 0, KEY_READ, &mut hkey_cpu) == 0 {
            if let Some(brand) = read_reg_string(hkey_cpu, "ProcessorNameString") {
                cpu_brand = brand;
            }
            if let Some(vendor) = read_reg_string(hkey_cpu, "VendorIdentifier") {
                cpu_vendor = vendor;
            }
            cpu_mhz = read_reg_dword(hkey_cpu, "~MHz");
            RegCloseKey(hkey_cpu);
        }

        // 2. Read OS ProductName from HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion
        let os_subkey: Vec<u16> = OsStr::new("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\0")
            .encode_wide()
            .collect();
        let mut hkey_os: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, os_subkey.as_ptr(), 0, KEY_READ, &mut hkey_os) == 0 {
            if let Some(prod) = read_reg_string(hkey_os, "ProductName") {
                os_product_name = prod;
            }
            RegCloseKey(hkey_os);
        }

        unsafe fn read_reg_string(hkey: HKEY, val_name: &str) -> Option<String> {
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
                let clean = s.trim_matches('\0').trim().to_string();
                if !clean.is_empty() {
                    return Some(clean);
                }
            }
            None
        }

        unsafe fn read_reg_dword(hkey: HKEY, val_name: &str) -> Option<u32> {
            let name_w: Vec<u16> = OsStr::new(val_name)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let mut val: u32 = 0;
            let mut size = std::mem::size_of::<u32>() as u32;
            let mut val_type = 0u32;
            let status = RegQueryValueExW(
                hkey,
                name_w.as_ptr(),
                std::ptr::null_mut(),
                &mut val_type,
                &mut val as *mut u32 as *mut u8,
                &mut size,
            );
            if status == 0 && val_type == REG_DWORD {
                Some(val)
            } else {
                None
            }
        }
    }

    if cpu_brand.is_empty() {
        cpu_brand = format!("Windows {} Processor", std::env::consts::ARCH);
    }
    if cpu_vendor.is_empty() {
        cpu_vendor = "Standard x86/x64 Vendor".to_string();
    }

    // Normalize Windows 11 ProductName if registry still says "Windows 10" on build >= 22000
    let version_title = match os_info.version {
        WindowsOsVersion::Windows11 => {
            if os_product_name.to_ascii_lowercase().contains("windows 10") {
                os_product_name.replace("Windows 10", "Windows 11")
            } else if os_product_name.is_empty() {
                "Windows 11".to_string()
            } else {
                os_product_name
            }
        }
        WindowsOsVersion::Windows10 => {
            if os_product_name.is_empty() {
                "Windows 10".to_string()
            } else {
                os_product_name
            }
        }
        WindowsOsVersion::Windows8_1 => "Windows 8.1".to_string(),
        WindowsOsVersion::Windows8 => "Windows 8".to_string(),
        WindowsOsVersion::Windows7 => "Windows 7".to_string(),
        _ => {
            if os_product_name.is_empty() {
                format!("Windows NT {}.{}", os_info.major, os_info.minor)
            } else {
                os_product_name
            }
        }
    };

    let formatted_os_name = format!("{} (OS Build {})", version_title, os_info.build);
    (cpu_brand, cpu_vendor, cpu_mhz, formatted_os_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hardware_diagnostic_report_gather_on_host() {
        let report = HardwareDiagnosticReport::gather();
        assert!(report.cpu_logical_cores >= 1);
        assert!(!report.cpu_brand.is_empty());
        assert!(!report.os_product_name.is_empty());
        assert!(report.x32_binary_compatible, "x32 binary is compatible on both x32 and x64 Windows");
        if report.native_os_arch == NativeOsArch::X64 {
            assert_eq!(report.recommended_binary, RecommendedBinary::X64);
            assert!(report.x64_binary_compatible);
        }
    }

    #[test]
    fn test_evaluate_executable_recommendation_x64_vs_x32() {
        let (rec_64, x64_ok_64, x32_ok_64, reason_64) = evaluate_executable_recommendation(
            NativeOsArch::X64,
            "AMD Ryzen 7 7800X3D",
            CpuCompatTier::FullAvx2Accelerated,
        );
        assert_eq!(rec_64, RecommendedBinary::X64);
        assert!(x64_ok_64);
        assert!(x32_ok_64);
        assert!(reason_64.contains("dist\\x64\\OxideStrap.exe"));

        let (rec_32, x64_ok_32, x32_ok_32, reason_32) = evaluate_executable_recommendation(
            NativeOsArch::X32,
            "Intel Core 2 Duo E8400",
            CpuCompatTier::UniversalSse2Baseline,
        );
        assert_eq!(rec_32, RecommendedBinary::X32);
        assert!(!x64_ok_32, "64-bit executable must be marked incompatible on 32-bit OS");
        assert!(x32_ok_32);
        assert!(reason_32.contains("dist\\x32\\OxideStrap.exe"));
    }
}
