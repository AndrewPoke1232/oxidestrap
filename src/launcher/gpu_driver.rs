use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::config::UNLIMITED_FPS;
use crate::launcher::display::DisplayManager;
use crate::launcher::updater::RobloxUpdater;

/// 0 = Auto (isolated mock under `cfg!(test)` or `target/.../deps/` test binaries; live otherwise)
/// 1 = Force isolated mock mode
/// 2 = Force live driver/registry mode
static GPU_DRIVER_TEST_MODE: AtomicU8 = AtomicU8::new(0);

fn is_gpu_driver_mock_active() -> bool {
    match GPU_DRIVER_TEST_MODE.load(Ordering::SeqCst) {
        1 => true,
        2 => false,
        _ => {
            if cfg!(test) {
                return true;
            }
            std::env::current_exe()
                .ok()
                .and_then(|p| {
                    p.parent()
                        .and_then(|d| d.file_name())
                        .map(|n| n.eq_ignore_ascii_case("deps"))
                })
                .unwrap_or(false)
        }
    }
}

/// Returns `true` when running inside unit/integration test harnesses (`cfg!(test)` or `target/.../deps/`).
pub fn is_test_harness_active() -> bool {
    is_gpu_driver_mock_active()
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GpuPresentationSyncReport {
    pub target_fps: u32,
    pub max_monitor_hz: u32,
    pub bypass_monitor_vsync: bool,
    pub nvapi_available: bool,
    pub nvapi_profiles_updated: usize,
    pub directx_entries_updated: usize,
    pub isolated_mock: bool,
}

static LAST_SYNCED_STATE: OnceLock<Mutex<Option<(u32, u32)>>> = OnceLock::new();
static MOCK_LAST_REPORT: OnceLock<Mutex<Option<GpuPresentationSyncReport>>> = OnceLock::new();

fn last_synced_cache() -> &'static Mutex<Option<(u32, u32)>> {
    LAST_SYNCED_STATE.get_or_init(|| Mutex::new(None))
}

fn mock_report_store() -> &'static Mutex<Option<GpuPresentationSyncReport>> {
    MOCK_LAST_REPORT.get_or_init(|| Mutex::new(None))
}

/// Enables or disables isolated test mode for GPU driver & DirectX presentation overrides.
#[allow(dead_code)]
pub fn set_gpu_driver_test_mode(enabled: bool) {
    GPU_DRIVER_TEST_MODE.store(if enabled { 1 } else { 2 }, Ordering::SeqCst);
    invalidate_gpu_sync_cache();
}

/// Returns the most recent sync report recorded while in isolated test mode.
#[allow(dead_code)]
pub fn get_last_mock_sync_report() -> Option<GpuPresentationSyncReport> {
    mock_report_store().lock().ok().and_then(|g| g.clone())
}

/// Clears the in-process `(target_fps, max_monitor_hz)` memoization cache.
pub fn invalidate_gpu_sync_cache() {
    if let Ok(mut guard) = last_synced_cache().lock() {
        *guard = None;
    }
}

/// Determines whether OxideStrap must bypass OS/driver monitor-refresh VSync clamping.
///
/// Rules:
/// - `target_fps == 0` -> `false` (`0` is strictly a 0 FPS clamp, never uncapped).
/// - `target_fps >= UNLIMITED_FPS` (`9999`) -> `true` (Uncapped).
/// - `target_fps > max_monitor_hz` (e.g., `240` or `360` on a `180 Hz` display) -> `true`.
/// - `1 <= target_fps <= max_monitor_hz` -> `false` (allow passive app-controlled pacing).
pub fn should_bypass_monitor_vsync(target_fps: u32, max_monitor_hz: u32) -> bool {
    if target_fps == 0 {
        return false;
    }
    let effective_hz = max_monitor_hz.max(60);
    target_fps >= UNLIMITED_FPS || target_fps > effective_hz
}

/// Builds or updates a Windows 10/11 `HKCU\Software\Microsoft\DirectX\UserGpuPreferences` value string.
/// Preserves existing non-conflicting user tokens (such as `GpuPreference=...` or `AutoHDREnable=...`)
/// while enforcing `SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;` for independent flip-model tearing
/// in borderless/windowed Direct3D 11 even when global `DirectXUserGlobalSettings` disables windowed optimizations.
pub fn build_directx_flip_pref_value(existing: Option<&str>) -> String {
    let mut gpu_pref: Option<String> = None;
    let mut extras: Vec<String> = Vec::new();

    if let Some(raw) = existing {
        for part in raw.split(';') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            if lower.starts_with("swapeffectupgradeenable=") || lower.starts_with("vrroptimizeenable=") {
                continue;
            } else if lower.starts_with("gpupreference=") {
                gpu_pref = Some(trimmed.to_string());
            } else {
                extras.push(trimmed.to_string());
            }
        }
    }

    let mut tokens = Vec::with_capacity(3 + extras.len());
    tokens.push("SwapEffectUpgradeEnable=1".to_string());
    tokens.push("VRROptimizeEnable=1".to_string());
    tokens.push(gpu_pref.unwrap_or_else(|| "GpuPreference=2".to_string()));
    for extra in extras {
        tokens.push(extra);
    }

    let mut out = tokens.join(";");
    out.push(';');
    out
}

/// Collects all local `RobloxPlayerBeta.exe` binary paths for DirectX flip-model registration.
/// Note: `RobloxStudioBeta.exe` is intentionally excluded because forcing `SwapEffectUpgradeEnable=1`
/// on Studio's Qt6 top-level window causes DWM to suppress Studio's native Win32 top title bar (`WS_CAPTION`).
pub fn collect_roblox_executable_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();

    for dir in RobloxUpdater::get_all_installed_version_dirs() {
        let exe = dir.join("RobloxPlayerBeta.exe");
        if exe.is_file() && !paths.contains(&exe) {
            paths.push(exe);
        }
    }

    if let Some((_, dir)) = RobloxUpdater::get_installed_version_fast() {
        let exe = dir.join("RobloxPlayerBeta.exe");
        if exe.is_file() && !paths.contains(&exe) {
            paths.push(exe);
        }
    }

    paths
}

/// Collects all local `RobloxStudioBeta.exe` binary paths so any stale DirectX `SwapEffectUpgradeEnable=1`
/// entries can be cleaned out of `HKCU\Software\Microsoft\DirectX\UserGpuPreferences`.
pub fn collect_studio_executable_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for studio_dir in RobloxUpdater::get_all_installed_studio_dirs() {
        let exe = studio_dir.join("RobloxStudioBeta.exe");
        if exe.is_file() && !paths.contains(&exe) {
            paths.push(exe);
        }
    }
    paths
}

/// Synchronizes per-application GPU presentation overrides for the requested `target_fps`
/// using an in-process cache to avoid redundant driver/registry queries during periodic checks.
pub fn sync_gpu_presentation_for_fps(target_fps: u32) -> GpuPresentationSyncReport {
    let max_hz = DisplayManager::get_max_refresh_rate();
    if let Ok(guard) = last_synced_cache().lock() {
        if *guard == Some((target_fps, max_hz)) {
            let bypass = should_bypass_monitor_vsync(target_fps, max_hz);
            return GpuPresentationSyncReport {
                target_fps,
                max_monitor_hz: max_hz,
                bypass_monitor_vsync: bypass,
                nvapi_available: false,
                nvapi_profiles_updated: 0,
                directx_entries_updated: 0,
                isolated_mock: is_gpu_driver_mock_active(),
            };
        }
    }
    sync_gpu_presentation_with_hz(target_fps, max_hz)
}

/// Unconditionally synchronizes per-application GPU VSync & DirectX flip-model overrides before game/Studio spawn.
pub fn sync_gpu_presentation_force(target_fps: u32) -> GpuPresentationSyncReport {
    invalidate_gpu_sync_cache();
    let max_hz = DisplayManager::get_max_refresh_rate();
    let report = sync_gpu_presentation_with_hz(target_fps, max_hz);
    if !report.isolated_mock {
        let mut state = crate::config::AppState::load_raw();
        if state.cached_gpu_sync_sig.is_some() || state.cached_gpu_sync_at != 0 {
            state.cached_gpu_sync_sig = None;
            state.cached_gpu_sync_at = 0;
            let _ = state.save();
        }
    }
    report
}

/// Fast target-scoped GPU presentation synchronization for launch hot paths.
/// When `(target_fps, max_hz, is_studio, target_exe)` matches the persistent `AppState` signature
/// within the last 12 hours, skips full NVAPI DRS reload + multi-directory enumeration and verifies
/// only the target executable's DirectX / Studio frame state in <0.2ms.
/// On mismatch or cold cache, performs a full GPU/DirectX sync and records the new signature.
pub fn sync_gpu_presentation_for_target(
    target_fps: u32,
    target_exe: &std::path::Path,
    is_studio: bool,
) -> GpuPresentationSyncReport {
    let max_hz = DisplayManager::get_max_refresh_rate().max(60);
    let bypass_vsync = should_bypass_monitor_vsync(target_fps, max_hz);

    if is_gpu_driver_mock_active() {
        return sync_gpu_presentation_with_hz(target_fps, max_hz);
    }

    let sig = format!("nvapi|{}|{}", target_fps, max_hz);
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let state = crate::config::AppState::load_raw();
    if state.cached_gpu_sync_sig.as_deref() == Some(sig.as_str())
        && now_secs.saturating_sub(state.cached_gpu_sync_at) < 43_200
    {
        #[cfg(windows)]
        let dx_updated = {
            let one_exe = vec![target_exe.to_path_buf()];
            if is_studio {
                let removed = directx_prefs::remove_directx_flip_model_prefs(&one_exe);
                directx_prefs::repair_studio_window_frame_geometry();
                removed
            } else if bypass_vsync {
                directx_prefs::apply_directx_flip_model_prefs(&one_exe)
            } else {
                0
            }
        };
        #[cfg(not(windows))]
        let dx_updated = 0;

        if let Ok(mut c) = last_synced_cache().lock() {
            *c = Some((target_fps, max_hz));
        }

        return GpuPresentationSyncReport {
            target_fps,
            max_monitor_hz: max_hz,
            bypass_monitor_vsync: bypass_vsync,
            nvapi_available: false,
            nvapi_profiles_updated: 0,
            directx_entries_updated: dx_updated,
            isolated_mock: false,
        };
    }

    let report = sync_gpu_presentation_with_hz(target_fps, max_hz);
    let mut updated_state = state;
    updated_state.cached_gpu_sync_sig = Some(sig);
    updated_state.cached_gpu_sync_at = now_secs;
    let _ = updated_state.save();
    report
}

pub fn sync_gpu_presentation_with_hz(target_fps: u32, max_monitor_hz: u32) -> GpuPresentationSyncReport {
    let effective_hz = max_monitor_hz.max(60);
    let bypass_vsync = should_bypass_monitor_vsync(target_fps, effective_hz);
    let is_mock = is_gpu_driver_mock_active();

    if is_mock {
        let report = GpuPresentationSyncReport {
            target_fps,
            max_monitor_hz: effective_hz,
            bypass_monitor_vsync: bypass_vsync,
            nvapi_available: false,
            nvapi_profiles_updated: 0,
            directx_entries_updated: 0,
            isolated_mock: true,
        };
        if let Ok(mut m) = mock_report_store().lock() {
            *m = Some(report.clone());
        }
        if let Ok(mut c) = last_synced_cache().lock() {
            *c = Some((target_fps, effective_hz));
        }
        return report;
    }

    #[cfg(windows)]
    let (nvapi_available, nvapi_profiles_updated) =
        nvapi_drs::sync_roblox_nvapi_profiles(target_fps, bypass_vsync);
    #[cfg(not(windows))]
    let (nvapi_available, nvapi_profiles_updated) = (false, 0);

    #[cfg(windows)]
    let directx_entries_updated = {
        let _ = directx_prefs::remove_directx_flip_model_prefs(&collect_studio_executable_paths());
        directx_prefs::repair_studio_window_frame_geometry();
        if bypass_vsync {
            directx_prefs::apply_directx_flip_model_prefs(&collect_roblox_executable_paths())
        } else {
            0
        }
    };
    #[cfg(not(windows))]
    let directx_entries_updated = 0;

    if let Ok(mut c) = last_synced_cache().lock() {
        *c = Some((target_fps, effective_hz));
    }

    GpuPresentationSyncReport {
        target_fps,
        max_monitor_hz: effective_hz,
        bypass_monitor_vsync: bypass_vsync,
        nvapi_available,
        nvapi_profiles_updated,
        directx_entries_updated,
        isolated_mock: false,
    }
}

/// Restores per-application GPU driver VSync settings to application-controlled (`VSYNCMODE_PASSIVE`)
/// and removes OxideStrap's per-executable DirectX `UserGpuPreferences` entries (invoked on uninstall).
pub fn restore_default_gpu_presentation() {
    invalidate_gpu_sync_cache();
    if is_gpu_driver_mock_active() {
        if let Ok(mut m) = mock_report_store().lock() {
            *m = None;
        }
        return;
    }

    #[cfg(windows)]
    {
        let _ = nvapi_drs::sync_roblox_nvapi_profiles(60, false);
        let _ = directx_prefs::remove_directx_flip_model_prefs(&collect_roblox_executable_paths());
        let _ = directx_prefs::remove_directx_flip_model_prefs(&collect_studio_executable_paths());
    }
}

#[cfg(windows)]
mod directx_prefs {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE,
        REG_SZ,
    };

    use super::build_directx_flip_pref_value;

    const DX_GPU_PREFS_SUBKEY: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn apply_directx_flip_model_prefs(exe_paths: &[PathBuf]) -> usize {
        if exe_paths.is_empty() {
            return 0;
        }

        let subkey_w = to_wide_null(DX_GPU_PREFS_SUBKEY);
        let mut hkey: HKEY = std::ptr::null_mut();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_READ | KEY_SET_VALUE,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            )
        };
        if status != 0 || hkey.is_null() {
            return 0;
        }

        let mut updated = 0usize;
        for path in exe_paths {
            let path_str = path.to_string_lossy();
            let val_name_w = to_wide_null(&path_str);

            // Read existing REG_SZ if present
            let existing = unsafe {
                let mut buf = [0u16; 512];
                let mut byte_len = (buf.len() * 2) as u32;
                let mut val_type = 0u32;
                let q = RegQueryValueExW(
                    hkey,
                    val_name_w.as_ptr(),
                    std::ptr::null_mut(),
                    &mut val_type,
                    buf.as_mut_ptr() as *mut u8,
                    &mut byte_len,
                );
                if q == 0 && val_type == REG_SZ && byte_len >= 2 {
                    let u16_len = (byte_len as usize / 2).min(buf.len());
                    let s = String::from_utf16_lossy(&buf[..u16_len]);
                    Some(s.trim_matches('\0').to_string())
                } else {
                    None
                }
            };

            let desired = build_directx_flip_pref_value(existing.as_deref());
            if existing.as_deref() == Some(desired.as_str()) {
                continue;
            }

            let desired_w = to_wide_null(&desired);
            let set_status = unsafe {
                RegSetValueExW(
                    hkey,
                    val_name_w.as_ptr(),
                    0,
                    REG_SZ,
                    desired_w.as_ptr() as *const u8,
                    (desired_w.len() * 2) as u32,
                )
            };
            if set_status == 0 {
                updated += 1;
            }
        }

        unsafe {
            RegCloseKey(hkey);
        }
        updated
    }

    pub fn remove_directx_flip_model_prefs(exe_paths: &[PathBuf]) -> usize {
        let subkey_w = to_wide_null(DX_GPU_PREFS_SUBKEY);
        let mut hkey: HKEY = std::ptr::null_mut();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if status != 0 || hkey.is_null() {
            return 0;
        }

        let mut removed = 0usize;
        for path in exe_paths {
            let val_name_w = to_wide_null(&path.to_string_lossy());
            let del = unsafe { RegDeleteValueW(hkey, val_name_w.as_ptr()) };
            if del == 0 {
                removed += 1;
            }
        }

        unsafe {
            RegCloseKey(hkey);
        }
        removed
    }

    /// Checks `HKCU\Software\Roblox\RobloxStudio\LayoutSettings\window_geometry_ribbon`
    /// and removes it if Qt saved a frameless 0-pixel caption geometry (`FrameGeometry == NormalGeometry`),
    /// ensuring Roblox Studio always opens with its native Win32 top title bar (`Minimize`, `Maximize`, `Close`).
    pub fn repair_studio_window_frame_geometry() {
        const STUDIO_LAYOUT_SUBKEY: &str = r"Software\Roblox\RobloxStudio\LayoutSettings";
        let subkey_w = to_wide_null(STUDIO_LAYOUT_SUBKEY);
        let mut hkey: HKEY = std::ptr::null_mut();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                KEY_READ | KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if status != 0 || hkey.is_null() {
            return;
        }

        let val_name_w = to_wide_null("window_geometry_ribbon");
        let mut buf = [0u8; 512];
        let mut byte_len = buf.len() as u32;
        let mut val_type = 0u32;
        let q = unsafe {
            RegQueryValueExW(
                hkey,
                val_name_w.as_ptr(),
                std::ptr::null_mut(),
                &mut val_type,
                buf.as_mut_ptr(),
                &mut byte_len,
            )
        };

        // In Qt's UTF-16 @ByteArray(...) serialized geometry (156 bytes),
        // FrameGeometry top is at bytes 50..58 and NormalGeometry top is at bytes 82..90.
        // If FrameGeometry == NormalGeometry (0-pixel non-client caption frame), delete it so Qt recreates a standard framed window.
        if q == 0 && byte_len >= 104 {
            let slice = &buf[..byte_len as usize];
            if slice.len() >= 104 && slice[42..74] == slice[74..106] {
                unsafe {
                    let _ = RegDeleteValueW(hkey, val_name_w.as_ptr());
                }
            }
        }

        unsafe {
            RegCloseKey(hkey);
        }
    }
}

#[cfg(windows)]
pub(crate) mod nvapi_drs {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    use crate::config::UNLIMITED_FPS;

    #[cfg(target_pointer_width = "64")]
    const NVAPI_DLL_NAME: &str = "nvapi64.dll";
    #[cfg(target_pointer_width = "32")]
    const NVAPI_DLL_NAME: &str = "nvapi.dll";

    // NVAPI QueryInterface function IDs
    const ID_NVAPI_INITIALIZE: u32 = 0x0150E828;
    const ID_DRS_CREATE_SESSION: u32 = 0x0694D52E;
    const ID_DRS_DESTROY_SESSION: u32 = 0xDAD9CFF8;
    const ID_DRS_LOAD_SETTINGS: u32 = 0x375DBD6B;
    const ID_DRS_SAVE_SETTINGS: u32 = 0xFCBC7E14;
    const ID_DRS_FIND_APP_BY_NAME: u32 = 0xEEE566B2;
    const ID_DRS_FIND_PROFILE_BY_NAME: u32 = 0x7E4A9A0B;
    const ID_DRS_CREATE_APPLICATION: u32 = 0x4347A9DE;
    const ID_DRS_GET_SETTING: u32 = 0x73BF8338;
    const ID_DRS_SET_SETTING: u32 = 0x577DD202;

    // NVIDIA DRS Setting IDs & Values
    pub const VSYNCMODE_ID: u32 = 0x00A879CF;
    pub const VSYNCMODE_PASSIVE: u32 = 0x60925292; // "Use the 3D application setting"
    pub const VSYNCMODE_FORCEOFF: u32 = 0x08416747; // "Force off"
    pub const FRL_FPS_ID: u32 = 0x10835002; // NVIDIA per-profile Frame Rate Limiter v3 (0 = Off)
    const NVDRS_DWORD_TYPE: u32 = 0;
    const NVDRS_CURRENT_PROFILE_LOCATION: u32 = 0;

    pub const NVAPI_UNICODE_MAX: usize = 2048;
    pub const NVAPI_BINARY_MAX: usize = 4096;

    #[repr(C)]
    #[derive(Copy, Clone)]
    pub struct NvDrsBinarySetting {
        pub value_length: u32,
        pub value_data: [u8; NVAPI_BINARY_MAX],
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    pub union NvDrsSettingUnion {
        pub u32_value: u32,
        pub binary_value: NvDrsBinarySetting,
        pub wsz_value: [u16; NVAPI_UNICODE_MAX],
    }

    #[repr(C)]
    pub struct NvDrsSetting {
        pub version: u32,
        pub setting_name: [u16; NVAPI_UNICODE_MAX],
        pub setting_id: u32,
        pub setting_type: u32,
        pub setting_location: u32,
        pub is_current_predefined: u32,
        pub is_predefined_valid: u32,
        pub predefined_value: NvDrsSettingUnion,
        pub current_value: NvDrsSettingUnion,
    }

    #[repr(C)]
    pub struct NvDrsApplicationV1 {
        pub version: u32,
        pub is_predefined: u32,
        pub app_name: [u16; NVAPI_UNICODE_MAX],
        pub user_friendly_name: [u16; NVAPI_UNICODE_MAX],
        pub launcher: [u16; NVAPI_UNICODE_MAX],
    }

    type FnQueryInterface = unsafe extern "C" fn(u32) -> *const c_void;
    type FnInitialize = unsafe extern "C" fn() -> i32;
    type FnCreateSession = unsafe extern "C" fn(*mut *mut c_void) -> i32;
    type FnDestroySession = unsafe extern "C" fn(*mut c_void) -> i32;
    type FnLoadSettings = unsafe extern "C" fn(*mut c_void) -> i32;
    type FnSaveSettings = unsafe extern "C" fn(*mut c_void) -> i32;
    type FnFindAppByName =
        unsafe extern "C" fn(*mut c_void, *const u16, *mut *mut c_void, *mut NvDrsApplicationV1) -> i32;
    type FnFindProfileByName =
        unsafe extern "C" fn(*mut c_void, *const u16, *mut *mut c_void) -> i32;
    type FnCreateApplication =
        unsafe extern "C" fn(*mut c_void, *mut c_void, *mut NvDrsApplicationV1) -> i32;
    type FnGetSetting =
        unsafe extern "C" fn(*mut c_void, *mut c_void, u32, *mut NvDrsSetting) -> i32;
    type FnSetSetting =
        unsafe extern "C" fn(*mut c_void, *mut c_void, *mut NvDrsSetting) -> i32;

    fn write_nv_unicode(dst: &mut [u16; NVAPI_UNICODE_MAX], s: &str) {
        dst.fill(0);
        for (idx, code_unit) in OsStr::new(s).encode_wide().take(NVAPI_UNICODE_MAX - 1).enumerate() {
            dst[idx] = code_unit;
        }
    }

    /// Synchronizes NVIDIA DRS per-application profiles for Roblox executables (`RobloxPlayerBeta.exe`,
    /// `RobloxStudioBeta.exe`, and `Windows10Universal.exe`).
    /// Never modifies the NVIDIA Global Base Profile so all other games retain the user's global GPU settings.
    ///
    /// Returns `(nvapi_available, profiles_updated_count)`.
    pub fn sync_roblox_nvapi_profiles(target_fps: u32, bypass_vsync: bool) -> (bool, usize) {
        let dll_w: Vec<u16> = OsStr::new(NVAPI_DLL_NAME)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            let h_mod = LoadLibraryW(dll_w.as_ptr());
            if h_mod.is_null() {
                return (false, 0);
            }

            let result = (|| -> (bool, usize) {
                let qi_addr = GetProcAddress(h_mod, b"nvapi_QueryInterface\0".as_ptr());
                let Some(qi_raw) = qi_addr else {
                    return (false, 0);
                };
                let query_interface: FnQueryInterface = std::mem::transmute(qi_raw);

                let init_ptr = query_interface(ID_NVAPI_INITIALIZE);
                let create_sess_ptr = query_interface(ID_DRS_CREATE_SESSION);
                let destroy_sess_ptr = query_interface(ID_DRS_DESTROY_SESSION);
                let load_ptr = query_interface(ID_DRS_LOAD_SETTINGS);
                let save_ptr = query_interface(ID_DRS_SAVE_SETTINGS);
                let find_app_ptr = query_interface(ID_DRS_FIND_APP_BY_NAME);
                let find_prof_ptr = query_interface(ID_DRS_FIND_PROFILE_BY_NAME);
                let create_app_ptr = query_interface(ID_DRS_CREATE_APPLICATION);
                let get_setting_ptr = query_interface(ID_DRS_GET_SETTING);
                let set_setting_ptr = query_interface(ID_DRS_SET_SETTING);

                if init_ptr.is_null()
                    || create_sess_ptr.is_null()
                    || destroy_sess_ptr.is_null()
                    || load_ptr.is_null()
                    || save_ptr.is_null()
                    || find_app_ptr.is_null()
                    || get_setting_ptr.is_null()
                    || set_setting_ptr.is_null()
                {
                    return (false, 0);
                }

                let nv_init: FnInitialize = std::mem::transmute(init_ptr);
                if nv_init() != 0 {
                    return (false, 0);
                }

                let create_session: FnCreateSession = std::mem::transmute(create_sess_ptr);
                let destroy_session: FnDestroySession = std::mem::transmute(destroy_sess_ptr);
                let load_settings: FnLoadSettings = std::mem::transmute(load_ptr);
                let save_settings: FnSaveSettings = std::mem::transmute(save_ptr);
                let find_app: FnFindAppByName = std::mem::transmute(find_app_ptr);
                let get_setting: FnGetSetting = std::mem::transmute(get_setting_ptr);
                let set_setting: FnSetSetting = std::mem::transmute(set_setting_ptr);

                let mut h_session: *mut c_void = std::ptr::null_mut();
                if create_session(&mut h_session) != 0 || h_session.is_null() {
                    return (true, 0);
                }

                let mut updated_profiles = 0usize;

                if load_settings(h_session) == 0 {
                    let desired_vsync = if bypass_vsync {
                        VSYNCMODE_FORCEOFF
                    } else {
                        VSYNCMODE_PASSIVE
                    };

                    // Heap-allocate the 12 KB NVAPI structs to keep stack usage tiny
                    let mut app_info: Box<NvDrsApplicationV1> = Box::new(std::mem::zeroed());
                    let app_ver = (1u32 << 16) | (std::mem::size_of::<NvDrsApplicationV1>() as u32);
                    let mut setting: Box<NvDrsSetting> = Box::new(std::mem::zeroed());
                    let setting_ver = (1u32 << 16) | (std::mem::size_of::<NvDrsSetting>() as u32);

                    let target_exes = [
                        "RobloxPlayerBeta.exe",
                        "RobloxStudioBeta.exe",
                        "Windows10Universal.exe",
                    ];

                    let mut visited_profiles: Vec<*mut c_void> = Vec::with_capacity(3);

                    for exe_name in target_exes {
                        let mut app_name_buf = [0u16; NVAPI_UNICODE_MAX];
                        write_nv_unicode(&mut app_name_buf, exe_name);

                        *app_info = std::mem::zeroed();
                        app_info.version = app_ver;

                        let mut h_profile: *mut c_void = std::ptr::null_mut();
                        let mut rc = find_app(
                            h_session,
                            app_name_buf.as_ptr(),
                            &mut h_profile,
                            &mut *app_info,
                        );

                        // Fallback: if RobloxPlayerBeta.exe is not mapped in a stripped DRS DB and we need VSync bypass,
                        // attach it to the 'Roblox' profile if available.
                        if (rc != 0 || h_profile.is_null())
                            && bypass_vsync
                            && exe_name.eq_ignore_ascii_case("RobloxPlayerBeta.exe")
                            && !find_prof_ptr.is_null()
                            && !create_app_ptr.is_null()
                        {
                            let find_profile: FnFindProfileByName = std::mem::transmute(find_prof_ptr);
                            let create_app: FnCreateApplication = std::mem::transmute(create_app_ptr);
                            let mut prof_name_buf = [0u16; NVAPI_UNICODE_MAX];
                            write_nv_unicode(&mut prof_name_buf, "Roblox");
                            let mut fallback_prof: *mut c_void = std::ptr::null_mut();
                            if find_profile(h_session, prof_name_buf.as_ptr(), &mut fallback_prof) == 0
                                && !fallback_prof.is_null()
                            {
                                *app_info = std::mem::zeroed();
                                app_info.version = app_ver;
                                write_nv_unicode(&mut app_info.app_name, exe_name);
                                write_nv_unicode(&mut app_info.user_friendly_name, "Roblox Player");
                                if create_app(h_session, fallback_prof, &mut *app_info) == 0 {
                                    h_profile = fallback_prof;
                                    rc = 0;
                                }
                            }
                        }

                        if rc != 0 || h_profile.is_null() || visited_profiles.contains(&h_profile) {
                            continue;
                        }
                        visited_profiles.push(h_profile);

                        let mut profile_dirty = false;

                        // 1. Check & update VSYNCMODE_ID (0x00A879CF) on this Roblox profile
                        *setting = std::mem::zeroed();
                        setting.version = setting_ver;
                        let get_rc = get_setting(h_session, h_profile, VSYNCMODE_ID, &mut *setting);
                        let current_vsync_matches = get_rc == 0
                            && setting.setting_location == NVDRS_CURRENT_PROFILE_LOCATION
                            && setting.current_value.u32_value == desired_vsync;

                        if !current_vsync_matches {
                            *setting = std::mem::zeroed();
                            setting.version = setting_ver;
                            setting.setting_id = VSYNCMODE_ID;
                            setting.setting_type = NVDRS_DWORD_TYPE;
                            setting.current_value.u32_value = desired_vsync;
                            if set_setting(h_session, h_profile, &mut *setting) == 0 {
                                profile_dirty = true;
                            }
                        }

                        // 2. Check & clear per-profile NVIDIA Frame Rate Limiter if it clamps below target_fps
                        if bypass_vsync {
                            *setting = std::mem::zeroed();
                            setting.version = setting_ver;
                            if get_setting(h_session, h_profile, FRL_FPS_ID, &mut *setting) == 0
                                && setting.setting_location == NVDRS_CURRENT_PROFILE_LOCATION
                            {
                                let frl_val = setting.current_value.u32_value & 0x0000_FFFF;
                                let effective_target = if target_fps >= UNLIMITED_FPS {
                                    u32::MAX
                                } else {
                                    target_fps
                                };
                                if frl_val > 0 && frl_val < effective_target {
                                    *setting = std::mem::zeroed();
                                    setting.version = setting_ver;
                                    setting.setting_id = FRL_FPS_ID;
                                    setting.setting_type = NVDRS_DWORD_TYPE;
                                    setting.current_value.u32_value = 0;
                                    if set_setting(h_session, h_profile, &mut *setting) == 0 {
                                        profile_dirty = true;
                                    }
                                }
                            }
                        }

                        if profile_dirty {
                            updated_profiles += 1;
                        }
                    }

                    if updated_profiles > 0 {
                        let _ = save_settings(h_session);
                    }
                }

                let _ = destroy_session(h_session);
                (true, updated_profiles)
            })();

            FreeLibrary(h_mod);
            result
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_bypass_monitor_vsync_matrix() {
        // 0 FPS must NEVER be treated as uncapped or bypass VSync
        assert!(!should_bypass_monitor_vsync(0, 60));
        assert!(!should_bypass_monitor_vsync(0, 180));
        assert!(!should_bypass_monitor_vsync(0, 240));

        // Caps at or below monitor refresh rate should use passive app-controlled mode
        assert!(!should_bypass_monitor_vsync(60, 180));
        assert!(!should_bypass_monitor_vsync(144, 180));
        assert!(!should_bypass_monitor_vsync(180, 180));

        // Caps strictly above monitor refresh rate MUST bypass driver/DWM monitor-Hz VSync
        assert!(should_bypass_monitor_vsync(181, 180));
        assert!(should_bypass_monitor_vsync(240, 180));
        assert!(should_bypass_monitor_vsync(360, 180));
        assert!(should_bypass_monitor_vsync(500, 180));

        // Uncapped (>= 9999) MUST always bypass driver/DWM monitor-Hz VSync regardless of monitor Hz
        assert!(should_bypass_monitor_vsync(9999, 60));
        assert!(should_bypass_monitor_vsync(9999, 180));
        assert!(should_bypass_monitor_vsync(9999, 540));
        assert!(should_bypass_monitor_vsync(10000, 14400));
    }

    #[test]
    fn test_build_directx_flip_pref_value_preserves_user_tokens() {
        assert_eq!(
            build_directx_flip_pref_value(None),
            "SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;GpuPreference=2;"
        );

        assert_eq!(
            build_directx_flip_pref_value(Some("SwapEffectUpgradeEnable=0;")),
            "SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;GpuPreference=2;"
        );

        assert_eq!(
            build_directx_flip_pref_value(Some("GpuPreference=1;AutoHDREnable=1;SwapEffectUpgradeEnable=0;")),
            "SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;GpuPreference=1;AutoHDREnable=1;"
        );
    }

    #[cfg(windows)]
    #[test]
    fn test_nvapi_struct_abi_sizes_match_official_sdk() {
        assert_eq!(
            std::mem::size_of::<nvapi_drs::NvDrsSetting>(),
            12320,
            "NVDRS_SETTING_V1 must be 12320 bytes (version 0x00013020)"
        );
        assert_eq!(
            std::mem::size_of::<nvapi_drs::NvDrsApplicationV1>(),
            12296,
            "NVDRS_APPLICATION_V1 must be 12296 bytes (version 0x00013008)"
        );
    }

    #[test]
    fn test_isolated_mock_sync_never_touches_host() {
        let _proc = crate::launcher::process::ProcessTestGuard::acquire();
        set_gpu_driver_test_mode(true);
        let rep_uncapped = sync_gpu_presentation_with_hz(9999, 180);
        assert!(rep_uncapped.isolated_mock);
        assert!(rep_uncapped.bypass_monitor_vsync);
        assert_eq!(rep_uncapped.nvapi_profiles_updated, 0);
        assert_eq!(rep_uncapped.directx_entries_updated, 0);

        let rep_above = sync_gpu_presentation_with_hz(240, 180);
        assert!(rep_above.isolated_mock);
        assert!(rep_above.bypass_monitor_vsync);

        let rep_at_hz = sync_gpu_presentation_with_hz(180, 180);
        assert!(rep_at_hz.isolated_mock);
        assert!(!rep_at_hz.bypass_monitor_vsync);

        let rep_zero = sync_gpu_presentation_with_hz(0, 180);
        assert!(rep_zero.isolated_mock);
        assert!(!rep_zero.bypass_monitor_vsync);
    }
}
