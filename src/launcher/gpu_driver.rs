use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::config::{GpuLowLatencyMode, UNLIMITED_FPS};
use crate::launcher::display::DisplayManager;
use crate::launcher::updater::RobloxUpdater;

/// Loads a Windows system/driver DLL strictly from `%SystemRoot%\System32` via
/// `LoadLibraryExW(..., LOAD_LIBRARY_SEARCH_SYSTEM32)` with an absolute
/// `%SystemRoot%\System32\<name>` fallback for older hosts lacking KB2533623,
/// eliminating CWD/PATH DLL search-order hijacking.
#[cfg(windows)]
pub(crate) unsafe fn load_system_dll(name: &str) -> windows_sys::Win32::Foundation::HMODULE {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{
        LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };

    let name_w: Vec<u16> = OsStr::new(name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let h = LoadLibraryExW(
        name_w.as_ptr(),
        std::ptr::null_mut(),
        LOAD_LIBRARY_SEARCH_SYSTEM32,
    );
    if !h.is_null() {
        return h;
    }

    let sys_root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let full_path = sys_root.join("System32").join(name);
    let full_w: Vec<u16> = full_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    LoadLibraryExW(full_w.as_ptr(), std::ptr::null_mut(), 0)
}

#[cfg(all(windows, target_pointer_width = "64"))]
const INTEL_IGCL_DLL_NAME: &str = "ControlLib.dll";
#[cfg(all(windows, target_pointer_width = "32"))]
const INTEL_IGCL_DLL_NAME: &str = "ControlLib32.dll";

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuTuningPolicy {
    pub max_perf: bool,
    pub low_latency_mode: GpuLowLatencyMode,
    pub enforce_dgpu: bool,
    pub clean_fso_compat: bool,
    pub vulkan_dxgi_layered_present: bool,
}

impl Default for GpuTuningPolicy {
    fn default() -> Self {
        Self {
            max_perf: true,
            low_latency_mode: GpuLowLatencyMode::Ultra,
            enforce_dgpu: true,
            clean_fso_compat: true,
            vulkan_dxgi_layered_present: false,
        }
    }
}

impl GpuTuningPolicy {
    pub fn from_config(cfg: &crate::config::AppConfig) -> Self {
        let ll = cfg.effective_gpu_low_latency_mode();
        Self {
            max_perf: cfg.gpu_driver_max_perf_enabled,
            low_latency_mode: ll,
            enforce_dgpu: cfg.enforce_dedicated_gpu,
            clean_fso_compat: cfg.clean_conflicting_fullscreen_compat,
            vulkan_dxgi_layered_present: cfg.rendering_api == crate::config::RenderingApi::Vulkan
                && cfg.vulkan_dxgi_layered_present
                && ll != GpuLowLatencyMode::Off,
        }
    }

    pub fn restore_defaults() -> Self {
        Self {
            max_perf: false,
            low_latency_mode: GpuLowLatencyMode::Off,
            enforce_dgpu: false,
            clean_fso_compat: false,
            vulkan_dxgi_layered_present: false,
        }
    }

    pub fn sig_tag(&self) -> String {
        let ll_digit = match self.low_latency_mode {
            GpuLowLatencyMode::Off => '0',
            GpuLowLatencyMode::On => '1',
            GpuLowLatencyMode::Ultra => '2',
        };
        format!(
            "{}{}{}{}{}",
            if self.max_perf { '1' } else { '0' },
            ll_digit,
            if self.enforce_dgpu { '1' } else { '0' },
            if self.clean_fso_compat { '1' } else { '0' },
            if self.vulkan_dxgi_layered_present { '1' } else { '0' },
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VendorGpuApiStatus {
    pub nvapi_dll_present: bool,
    pub amd_adlx_dll_present: bool,
    pub intel_igcl_dll_present: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GpuPresentationSyncReport {
    pub target_fps: u32,
    pub max_monitor_hz: u32,
    pub bypass_monitor_vsync: bool,
    pub nvapi_available: bool,
    pub nvapi_profiles_updated: usize,
    pub amd_adlx_available: bool,
    pub intel_igcl_available: bool,
    pub intel_igcl_profiles_updated: usize,
    pub directx_entries_updated: usize,
    pub isolated_mock: bool,
}

static LAST_SYNCED_STATE: OnceLock<Mutex<Option<(u32, u32, GpuTuningPolicy)>>> = OnceLock::new();
static MOCK_LAST_REPORT: OnceLock<Mutex<Option<GpuPresentationSyncReport>>> = OnceLock::new();

fn last_synced_cache() -> &'static Mutex<Option<(u32, u32, GpuTuningPolicy)>> {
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

/// Pure policy guard: Windows DirectX Flip-Model + VRR (`SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;`)
/// is enabled unconditionally for `RobloxPlayerBeta.exe` (including VRR caps at or below monitor Hz)
/// and strictly stripped on `RobloxStudioBeta.exe` to protect Qt6 `WS_CAPTION` titlebars.
pub fn should_enable_directx_flip_vrr(is_studio: bool) -> bool {
    !is_studio
}

/// Pure policy guard: NVIDIA DRS per-application VSync Force-Off (`VSYNCMODE_ID`), Vulkan-DXGI
/// layered present (`OGL_CPL_PREFER_DXPRESENT_ID`), and 1-frame/Ultra Low Latency overrides apply
/// ONLY to Roblox Player profiles (`RobloxPlayerBeta.exe` / `Windows10Universal.exe`) and are
/// actively scrubbed from `RobloxStudioBeta.exe` to prevent Qt/Vulkan popover swapchain deadlocks.
pub fn nvapi_allows_vsync_and_dxpresent_for_exe(exe_name: &str) -> bool {
    exe_name.eq_ignore_ascii_case("RobloxPlayerBeta.exe")
        || exe_name.eq_ignore_ascii_case("Windows10Universal.exe")
}

const GPU_SYNC_CACHE_TTL_SECS: u64 = 43_200;

fn current_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(crate) fn compute_gpu_sync_sig(
    target_fps: u32,
    max_hz: u32,
    policy: GpuTuningPolicy,
) -> String {
    format!("gpu_v6|{}|{}|{}", target_fps, max_hz.max(60), policy.sig_tag())
}

fn canonical_target_exe_sig_key(target_exe: &std::path::Path) -> String {
    target_exe
        .to_string_lossy()
        .trim()
        .replace('/', "\\")
        .to_ascii_lowercase()
}

pub(crate) fn compute_gpu_sync_sig_for_target(
    target_fps: u32,
    max_hz: u32,
    policy: GpuTuningPolicy,
    target_exe: &std::path::Path,
) -> String {
    format!(
        "gpu_v6|{}|{}|{}|{}",
        target_fps,
        max_hz.max(60),
        policy.sig_tag(),
        canonical_target_exe_sig_key(target_exe)
    )
}

fn is_gpu_sync_cache_fresh(
    state: &crate::config::AppState,
    target_fps: u32,
    max_hz: u32,
    policy: GpuTuningPolicy,
    now_secs: u64,
) -> bool {
    if now_secs.saturating_sub(state.cached_gpu_sync_at) >= GPU_SYNC_CACHE_TTL_SECS {
        return false;
    }
    let sig = compute_gpu_sync_sig(target_fps, max_hz, policy);
    // Require exact global signature match so a target-scoped cache entry for an older version
    // never falsely satisfies a global sync after a new Roblox version directory is installed.
    state.cached_gpu_sync_sig.as_deref() == Some(sig.as_str())
}

fn is_gpu_sync_cache_fresh_for_target(
    state: &crate::config::AppState,
    target_fps: u32,
    max_hz: u32,
    policy: GpuTuningPolicy,
    target_exe: &std::path::Path,
    now_secs: u64,
) -> bool {
    let sig = compute_gpu_sync_sig_for_target(target_fps, max_hz, policy, target_exe);
    state.cached_gpu_sync_sig.as_deref() == Some(sig.as_str())
        && now_secs.saturating_sub(state.cached_gpu_sync_at) < GPU_SYNC_CACHE_TTL_SECS
}

fn record_gpu_sync_cache(
    state: &mut crate::config::AppState,
    target_fps: u32,
    max_hz: u32,
    policy: GpuTuningPolicy,
    now_secs: u64,
) -> bool {
    let sig = compute_gpu_sync_sig(target_fps, max_hz, policy);
    if state.cached_gpu_sync_sig.as_deref() == Some(sig.as_str())
        && state.cached_gpu_sync_at == now_secs
    {
        return false;
    }
    state.cached_gpu_sync_sig = Some(sig);
    state.cached_gpu_sync_at = now_secs;
    true
}

fn record_gpu_sync_cache_for_target(
    state: &mut crate::config::AppState,
    target_fps: u32,
    max_hz: u32,
    policy: GpuTuningPolicy,
    target_exe: &std::path::Path,
    now_secs: u64,
) -> bool {
    let sig = compute_gpu_sync_sig_for_target(target_fps, max_hz, policy, target_exe);
    if state.cached_gpu_sync_sig.as_deref() == Some(sig.as_str())
        && state.cached_gpu_sync_at == now_secs
    {
        return false;
    }
    state.cached_gpu_sync_sig = Some(sig);
    state.cached_gpu_sync_at = now_secs;
    true
}

/// Builds or updates a Windows 10/11 `HKCU\Software\Microsoft\DirectX\UserGpuPreferences` value string.
/// Preserves existing non-conflicting user tokens (such as `GpuPreference=...` or `AutoHDREnable=...`)
/// while enforcing `SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;` for independent flip-model tearing
/// in borderless/windowed Direct3D 11. Never injects `GpuPreference=2` unless the user already had a
/// `GpuPreference` token (use `build_player_directx_gpu_pref_value(..., enforce_dgpu = true)` to enforce dGPU).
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
    if let Some(gp) = gpu_pref {
        tokens.push(gp);
    }
    for extra in extras {
        tokens.push(extra);
    }

    let mut out = tokens.join(";");
    out.push(';');
    out
}

/// Strips ONLY OxideStrap's DirectX Flip-Model/VRR tokens (`SwapEffectUpgradeEnable`, `VRROptimizeEnable`)
/// from an `HKCU\Software\Microsoft\DirectX\UserGpuPreferences` value string while preserving unrelated
/// user tokens (`AutoHDREnable`, `GpuPreference`, etc.).
/// Returns `None` if neither token was present, `Some("")` if no tokens remain (safe to delete value),
/// or `Some(cleaned)` with remaining tokens preserved.
pub fn strip_directx_flip_model_tokens(existing: &str) -> Option<String> {
    let mut stripped_any = false;
    let mut kept: Vec<String> = Vec::new();

    for part in existing.split(';') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("swapeffectupgradeenable=") || lower.starts_with("vrroptimizeenable=") {
            stripped_any = true;
            continue;
        }
        kept.push(trimmed.to_string());
    }

    if !stripped_any {
        return None;
    }
    if kept.is_empty() {
        Some(String::new())
    } else {
        let mut out = kept.join(";");
        out.push(';');
        Some(out)
    }
}

/// Pure bounds-safe check for Qt's serialized `window_geometry_ribbon` bytes: returns `true` iff
/// the buffer is at least 106 bytes and `FrameGeometry` (`42..74`) equals `NormalGeometry` (`74..106`).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn is_frameless_qt_window_geometry(buf: &[u8]) -> bool {
    buf.len() >= 106 && buf[42..74] == buf[74..106]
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

/// Builds or updates a Windows 10/11 `HKCU\Software\Microsoft\DirectX\UserGpuPreferences` value string
/// for `RobloxPlayerBeta.exe`, enforcing `GpuPreference=2` (Dedicated GPU) whenever `enforce_dgpu` is true
/// and adding `SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;` whenever `enable_flip_vrr` is active.
pub fn build_player_directx_gpu_pref_value(
    existing: Option<&str>,
    enable_flip_vrr: bool,
    enforce_dgpu: bool,
) -> String {
    if enable_flip_vrr {
        if enforce_dgpu {
            // Ensure GpuPreference=2 even if a stale/auto preference was present
            let mut extras: Vec<String> = Vec::new();
            if let Some(raw) = existing {
                for part in raw.split(';') {
                    let trimmed = part.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let lower = trimmed.to_ascii_lowercase();
                    if lower.starts_with("swapeffectupgradeenable=")
                        || lower.starts_with("vrroptimizeenable=")
                        || lower.starts_with("gpupreference=")
                    {
                        continue;
                    }
                    extras.push(trimmed.to_string());
                }
            }
            let mut tokens = Vec::with_capacity(3 + extras.len());
            tokens.push("SwapEffectUpgradeEnable=1".to_string());
            tokens.push("VRROptimizeEnable=1".to_string());
            tokens.push("GpuPreference=2".to_string());
            tokens.extend(extras);
            let mut out = tokens.join(";");
            out.push(';');
            return out;
        }
        return build_directx_flip_pref_value(existing);
    }

    let mut extras: Vec<String> = Vec::new();
    let mut existing_gpu_pref: Option<String> = None;
    if let Some(raw) = existing {
        for part in raw.split(';') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            if lower.starts_with("gpupreference=") {
                existing_gpu_pref = Some(trimmed.to_string());
            } else {
                extras.push(trimmed.to_string());
            }
        }
    }

    let mut tokens = Vec::with_capacity(1 + extras.len());
    if enforce_dgpu {
        tokens.push("GpuPreference=2".to_string());
    } else if let Some(gp) = existing_gpu_pref {
        tokens.push(gp);
    }
    tokens.extend(extras);
    if tokens.is_empty() {
        return String::new();
    }
    let mut out = tokens.join(";");
    out.push(';');
    out
}

/// Builds a titlebar-safe `HKCU\Software\Microsoft\DirectX\UserGpuPreferences` value for `RobloxStudioBeta.exe`.
/// Strictly strips `SwapEffectUpgradeEnable` and `VRROptimizeEnable` so Studio's Qt6 native Win32 caption bar
/// (`WS_CAPTION`) is never suppressed by DWM, while enforcing `GpuPreference=2;` (Dedicated GPU).
pub fn build_studio_directx_gpu_pref_value(existing: Option<&str>) -> String {
    let mut extras: Vec<String> = Vec::new();
    if let Some(raw) = existing {
        for part in raw.split(';') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            if lower.starts_with("swapeffectupgradeenable=")
                || lower.starts_with("vrroptimizeenable=")
                || lower.starts_with("gpupreference=")
            {
                continue;
            }
            extras.push(trimmed.to_string());
        }
    }
    let mut tokens = Vec::with_capacity(1 + extras.len());
    tokens.push("GpuPreference=2".to_string());
    tokens.extend(extras);
    let mut out = tokens.join(";");
    out.push(';');
    out
}

/// Lightweight read-only probe reporting which vendor GPU driver SDK DLLs exist on this Windows PC
/// (NVIDIA `nvapi64/nvapi`, AMD `amdadlx64/32`, Intel `ControlLib.dll`).
pub fn probe_vendor_driver_apis() -> VendorGpuApiStatus {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::SearchPathW;

        let dll_exists = |name: &str| -> bool {
            let name_w: Vec<u16> = OsStr::new(name)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let mut buf = [0u16; 260];
            unsafe {
                SearchPathW(
                    std::ptr::null(),
                    name_w.as_ptr(),
                    std::ptr::null(),
                    buf.len() as u32,
                    buf.as_mut_ptr(),
                    std::ptr::null_mut(),
                ) != 0
            }
        };

        #[cfg(target_pointer_width = "64")]
        let (nv_dll, amd_dll) = ("nvapi64.dll", "amdadlx64.dll");
        #[cfg(target_pointer_width = "32")]
        let (nv_dll, amd_dll) = ("nvapi.dll", "amdadlx32.dll");

        VendorGpuApiStatus {
            nvapi_dll_present: dll_exists(nv_dll),
            amd_adlx_dll_present: dll_exists(amd_dll),
            intel_igcl_dll_present: dll_exists(INTEL_IGCL_DLL_NAME),
        }
    }
    #[cfg(not(windows))]
    {
        VendorGpuApiStatus::default()
    }
}

fn sync_gpu_presentation_for_fps_with_policy(
    target_fps: u32,
    policy: GpuTuningPolicy,
) -> GpuPresentationSyncReport {
    let max_hz = DisplayManager::get_max_refresh_rate().max(60);
    let is_mock = is_gpu_driver_mock_active();

    if let Ok(guard) = last_synced_cache().lock() {
        if *guard == Some((target_fps, max_hz, policy)) {
            let bypass = should_bypass_monitor_vsync(target_fps, max_hz);
            return GpuPresentationSyncReport {
                target_fps,
                max_monitor_hz: max_hz,
                bypass_monitor_vsync: bypass,
                isolated_mock: is_mock,
                ..Default::default()
            };
        }
    }

    if !is_mock {
        let now_secs = current_unix_secs();
        let state = crate::config::AppState::load_raw();
        if is_gpu_sync_cache_fresh(&state, target_fps, max_hz, policy, now_secs) {
            if let Ok(mut guard) = last_synced_cache().lock() {
                *guard = Some((target_fps, max_hz, policy));
            }
            let bypass = should_bypass_monitor_vsync(target_fps, max_hz);
            return GpuPresentationSyncReport {
                target_fps,
                max_monitor_hz: max_hz,
                bypass_monitor_vsync: bypass,
                isolated_mock: false,
                ..Default::default()
            };
        }
    }

    let report = sync_gpu_presentation_with_policy(target_fps, max_hz, policy);
    if !report.isolated_mock {
        let now_secs = current_unix_secs();
        let _lock = crate::config::ConfigFileLock::acquire();
        let mut state = crate::config::AppState::load_raw();
        if record_gpu_sync_cache(&mut state, target_fps, max_hz, policy, now_secs) {
            let _ = state.save();
        }
    }
    report
}

/// Synchronizes per-application GPU presentation overrides for the requested `target_fps`
/// and caller-supplied `AppConfig`, consulting both the in-process cache and persistent
/// 12-hour `AppState.cached_gpu_sync_sig` before running any NVAPI/IGCL/registry scan.
pub fn sync_gpu_presentation_for_fps_with_config(
    target_fps: u32,
    config: &crate::config::AppConfig,
) -> GpuPresentationSyncReport {
    let policy = GpuTuningPolicy::from_config(config);
    sync_gpu_presentation_for_fps_with_policy(target_fps, policy)
}

/// Synchronizes per-application GPU presentation overrides for the requested `target_fps`
/// using in-process + persistent 12-hour caching to avoid redundant driver/registry queries.
pub fn sync_gpu_presentation_for_fps(target_fps: u32) -> GpuPresentationSyncReport {
    let policy = if is_gpu_driver_mock_active() {
        GpuTuningPolicy::default()
    } else {
        GpuTuningPolicy::from_config(&crate::config::AppConfig::load())
    };
    sync_gpu_presentation_for_fps_with_policy(target_fps, policy)
}

/// Unconditionally synchronizes per-application GPU VSync, lossless driver tuning (NVIDIA/Intel),
/// and titlebar-safe DirectX dGPU/flip-model overrides before game/Studio spawn.
pub fn sync_gpu_presentation_force(target_fps: u32) -> GpuPresentationSyncReport {
    let policy = if is_gpu_driver_mock_active() {
        GpuTuningPolicy::default()
    } else {
        GpuTuningPolicy::from_config(&crate::config::AppConfig::load())
    };
    sync_gpu_presentation_force_with_policy(target_fps, policy)
}

pub fn sync_gpu_presentation_force_with_policy(
    target_fps: u32,
    policy: GpuTuningPolicy,
) -> GpuPresentationSyncReport {
    invalidate_gpu_sync_cache();
    let max_hz = DisplayManager::get_max_refresh_rate().max(60);
    let report = sync_gpu_presentation_with_policy(target_fps, max_hz, policy);
    if !report.isolated_mock {
        let now_secs = current_unix_secs();
        let _lock = crate::config::ConfigFileLock::acquire();
        let mut state = crate::config::AppState::load_raw();
        if record_gpu_sync_cache(&mut state, target_fps, max_hz, policy, now_secs) {
            let _ = state.save();
        }
    }
    report
}

/// Fast target-scoped GPU presentation synchronization for launch hot paths.
#[allow(dead_code)]
pub fn sync_gpu_presentation_for_target(
    target_fps: u32,
    target_exe: &std::path::Path,
    is_studio: bool,
) -> GpuPresentationSyncReport {
    let policy = if is_gpu_driver_mock_active() {
        GpuTuningPolicy::default()
    } else {
        GpuTuningPolicy::from_config(&crate::config::AppConfig::load())
    };
    sync_gpu_presentation_for_target_with_policy(target_fps, target_exe, is_studio, policy)
}

/// Dirty-gated target-scoped GPU presentation synchronization for launch hot paths.
/// When `state` (or on-disk `AppState` when `None`) has an exact fresh cache hit matching
/// `(target_fps, max_hz, policy, target_exe)` within the 12-hour TTL, returns immediately
/// with 0 HKCU `DirectX\UserGpuPreferences` queries/writes and 0 `AppCompatFlags\Layers` /
/// `LayoutSettings` enumerations.
#[allow(dead_code)]
pub fn sync_gpu_presentation_for_target_with_policy_and_state(
    target_fps: u32,
    target_exe: &std::path::Path,
    is_studio: bool,
    policy: GpuTuningPolicy,
    state: Option<&crate::config::AppState>,
) -> GpuPresentationSyncReport {
    let max_hz = DisplayManager::get_max_refresh_rate().max(60);
    let bypass_vsync = should_bypass_monitor_vsync(target_fps, max_hz);
    let is_mock = is_gpu_driver_mock_active();
    let now_secs = current_unix_secs();

    let loaded_state = if state.is_none() && !is_mock {
        Some(crate::config::AppState::load_raw())
    } else {
        None
    };
    let effective_state = state.or(loaded_state.as_ref());

    if let Some(st) = effective_state {
        if is_gpu_sync_cache_fresh_for_target(
            st,
            target_fps,
            max_hz,
            policy,
            target_exe,
            now_secs,
        ) {
            if let Ok(mut c) = last_synced_cache().lock() {
                *c = Some((target_fps, max_hz, policy));
            }
            return GpuPresentationSyncReport {
                target_fps,
                max_monitor_hz: max_hz,
                bypass_monitor_vsync: bypass_vsync,
                directx_entries_updated: 0,
                isolated_mock: is_mock,
                ..Default::default()
            };
        }
    }

    if is_mock {
        return sync_gpu_presentation_with_policy(target_fps, max_hz, policy);
    }

    let mut report = sync_gpu_presentation_with_policy(target_fps, max_hz, policy);

    #[cfg(windows)]
    if target_exe.is_file() {
        let one_exe = vec![target_exe.to_path_buf()];
        report.directx_entries_updated += if is_studio {
            if policy.enforce_dgpu {
                directx_prefs::apply_studio_directx_dgpu_prefs(&one_exe)
            } else {
                directx_prefs::remove_directx_flip_model_prefs(&one_exe)
            }
        } else {
            directx_prefs::apply_player_directx_prefs(
                &one_exe,
                should_enable_directx_flip_vrr(false),
                policy.enforce_dgpu,
            )
        };
    }
    #[cfg(not(windows))]
    let _ = is_studio;

    {
        let _lock = crate::config::ConfigFileLock::acquire();
        let mut updated_state = crate::config::AppState::load_raw();
        if record_gpu_sync_cache_for_target(
            &mut updated_state,
            target_fps,
            max_hz,
            policy,
            target_exe,
            now_secs,
        ) {
            let _ = updated_state.save_cache_fast();
        }
    }

    report
}

pub fn sync_gpu_presentation_for_target_with_policy(
    target_fps: u32,
    target_exe: &std::path::Path,
    is_studio: bool,
    policy: GpuTuningPolicy,
) -> GpuPresentationSyncReport {
    sync_gpu_presentation_for_target_with_policy_and_state(
        target_fps,
        target_exe,
        is_studio,
        policy,
        None,
    )
}

#[allow(dead_code)]
pub fn sync_gpu_presentation_with_hz(target_fps: u32, max_monitor_hz: u32) -> GpuPresentationSyncReport {
    let policy = if is_gpu_driver_mock_active() {
        GpuTuningPolicy::default()
    } else {
        GpuTuningPolicy::from_config(&crate::config::AppConfig::load())
    };
    sync_gpu_presentation_with_policy(target_fps, max_monitor_hz, policy)
}

pub fn sync_gpu_presentation_with_policy(
    target_fps: u32,
    max_monitor_hz: u32,
    policy: GpuTuningPolicy,
) -> GpuPresentationSyncReport {
    let effective_hz = max_monitor_hz.max(60);
    let bypass_vsync = should_bypass_monitor_vsync(target_fps, effective_hz);
    let is_mock = is_gpu_driver_mock_active();

    if is_mock {
        let report = GpuPresentationSyncReport {
            target_fps,
            max_monitor_hz: effective_hz,
            bypass_monitor_vsync: bypass_vsync,
            isolated_mock: true,
            ..Default::default()
        };
        if let Ok(mut m) = mock_report_store().lock() {
            *m = Some(report.clone());
        }
        if let Ok(mut c) = last_synced_cache().lock() {
            *c = Some((target_fps, effective_hz, policy));
        }
        return report;
    }

    #[cfg(windows)]
    let (nvapi_available, nvapi_profiles_updated) =
        nvapi_drs::sync_roblox_nvapi_profiles(target_fps, bypass_vsync, policy);
    #[cfg(not(windows))]
    let (nvapi_available, nvapi_profiles_updated) = (false, 0);

    #[cfg(windows)]
    let (intel_igcl_available, intel_igcl_profiles_updated) =
        intel_igcl::sync_roblox_intel_igcl_profiles(target_fps, bypass_vsync, policy);
    #[cfg(not(windows))]
    let (intel_igcl_available, intel_igcl_profiles_updated) = (false, 0);

    let amd_adlx_available = probe_vendor_driver_apis().amd_adlx_dll_present;

    #[cfg(windows)]
    let directx_entries_updated = {
        let studio_exes = collect_studio_executable_paths();
        let mut count = if policy.enforce_dgpu {
            directx_prefs::apply_studio_directx_dgpu_prefs(&studio_exes)
        } else {
            directx_prefs::remove_directx_flip_model_prefs(&studio_exes)
        };
        directx_prefs::repair_studio_window_frame_geometry();
        count += directx_prefs::apply_player_directx_prefs(
            &collect_roblox_executable_paths(),
            should_enable_directx_flip_vrr(false),
            policy.enforce_dgpu,
        );
        if policy.clean_fso_compat {
            count += clean_conflicting_fso_compat_layers_for_player();
        }
        count
    };
    #[cfg(not(windows))]
    let directx_entries_updated = 0;

    if let Ok(mut c) = last_synced_cache().lock() {
        *c = Some((target_fps, effective_hz, policy));
    }

    GpuPresentationSyncReport {
        target_fps,
        max_monitor_hz: effective_hz,
        bypass_monitor_vsync: bypass_vsync,
        nvapi_available,
        nvapi_profiles_updated,
        amd_adlx_available,
        intel_igcl_available,
        intel_igcl_profiles_updated,
        directx_entries_updated,
        isolated_mock: false,
    }
}

/// Restores per-application GPU driver overrides (NVIDIA NVAPI, Intel IGCL, AMD ADLX snapshot)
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
        let _ = nvapi_drs::restore_roblox_nvapi_profiles();
        let _ = intel_igcl::restore_roblox_intel_igcl_profiles();
        amd_adlx::recover_stale_amd_adlx_if_idle();
        let _ = directx_prefs::remove_directx_flip_model_prefs(&collect_roblox_executable_paths());
        let _ = directx_prefs::remove_directx_flip_model_prefs(&collect_studio_executable_paths());
    }
}

/// Strips ONLY the `DISABLEDXMAXIMIZEDWINDOWEDMODE` compatibility layer token from an
/// `AppCompatFlags\Layers` string while preserving all unrelated user tokens (e.g. `HIGHDPIAWARE`).
/// Returns `None` if the token is absent, `Some("")` if the value should be deleted cleanly,
/// or `Some(cleaned)` with remaining tokens preserved.
pub fn strip_disable_fso_layer_token(raw: &str) -> Option<String> {
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    if !tokens
        .iter()
        .any(|t| t.eq_ignore_ascii_case("DISABLEDXMAXIMIZEDWINDOWEDMODE"))
    {
        return None;
    }
    let remaining: Vec<&str> = tokens
        .into_iter()
        .filter(|t| !t.eq_ignore_ascii_case("DISABLEDXMAXIMIZEDWINDOWEDMODE"))
        .collect();
    if remaining.is_empty() || (remaining.len() == 1 && remaining[0] == "~") {
        Some(String::new())
    } else {
        Some(remaining.join(" "))
    }
}

/// Read-only probe returning any `HKCU\...\AppCompatFlags\Layers` `RobloxPlayerBeta.exe` paths
/// carrying `DISABLEDXMAXIMIZEDWINDOWEDMODE` (which blocks Win11 Flip-Model Independent Flip).
pub fn detect_conflicting_fso_compat_layers() -> Vec<String> {
    #[cfg(windows)]
    {
        directx_prefs::detect_conflicting_fso_compat_layers()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Removes ONLY `DISABLEDXMAXIMIZEDWINDOWEDMODE` from `HKCU\...\AppCompatFlags\Layers` entries
/// belonging strictly to `RobloxPlayerBeta.exe` (never touches `RobloxStudioBeta.exe` or HKLM).
pub fn clean_conflicting_fso_compat_layers_for_player() -> usize {
    if is_gpu_driver_mock_active() || crate::launcher::process::is_test_safety_guard_active() {
        return 0;
    }
    #[cfg(windows)]
    {
        directx_prefs::clean_conflicting_fso_compat_layers_for_player()
    }
    #[cfg(not(windows))]
    {
        0
    }
}

#[cfg(windows)]
mod directx_prefs {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumValueW, RegOpenKeyExW,
        RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE,
        REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    use super::{
        build_player_directx_gpu_pref_value, build_studio_directx_gpu_pref_value,
        is_frameless_qt_window_geometry, strip_directx_flip_model_tokens,
        strip_disable_fso_layer_token,
    };

    const DX_GPU_PREFS_SUBKEY: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
    const APP_COMPAT_LAYERS_SUBKEY: &str =
        r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn apply_directx_prefs_with(
        exe_paths: &[PathBuf],
        builder: impl Fn(Option<&str>) -> String,
    ) -> usize {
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
                    let nul_len = buf[..u16_len]
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(u16_len);
                    Some(String::from_utf16_lossy(&buf[..nul_len]))
                } else {
                    None
                }
            };

            let desired = builder(existing.as_deref());
            if desired.is_empty() || existing.as_deref() == Some(desired.as_str()) {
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

    pub fn apply_player_directx_prefs(
        exe_paths: &[PathBuf],
        enable_flip_vrr: bool,
        enforce_dgpu: bool,
    ) -> usize {
        apply_directx_prefs_with(exe_paths, |existing| {
            build_player_directx_gpu_pref_value(existing, enable_flip_vrr, enforce_dgpu)
        })
    }

    pub fn apply_studio_directx_dgpu_prefs(exe_paths: &[PathBuf]) -> usize {
        apply_directx_prefs_with(exe_paths, build_studio_directx_gpu_pref_value)
    }

    pub fn remove_directx_flip_model_prefs(exe_paths: &[PathBuf]) -> usize {
        if exe_paths.is_empty() {
            return 0;
        }
        let subkey_w = to_wide_null(DX_GPU_PREFS_SUBKEY);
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
            return 0;
        }

        let mut updated_or_removed = 0usize;
        for path in exe_paths {
            let val_name_w = to_wide_null(&path.to_string_lossy());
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
                    let nul_len = buf[..u16_len]
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(u16_len);
                    Some(String::from_utf16_lossy(&buf[..nul_len]))
                } else {
                    None
                }
            };

            let Some(raw) = existing else {
                continue;
            };
            let Some(cleaned) = strip_directx_flip_model_tokens(&raw) else {
                continue;
            };

            let rc = if cleaned.is_empty() {
                unsafe { RegDeleteValueW(hkey, val_name_w.as_ptr()) }
            } else {
                let val_w = to_wide_null(&cleaned);
                unsafe {
                    RegSetValueExW(
                        hkey,
                        val_name_w.as_ptr(),
                        0,
                        REG_SZ,
                        val_w.as_ptr() as *const u8,
                        (val_w.len() * 2) as u32,
                    )
                }
            };
            if rc == 0 {
                updated_or_removed += 1;
            }
        }

        unsafe {
            RegCloseKey(hkey);
        }
        updated_or_removed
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
        // FrameGeometry is at bytes 42..74 and NormalGeometry is at bytes 74..106.
        // If FrameGeometry == NormalGeometry (0-pixel non-client caption frame), delete it so Qt recreates a standard framed window.
        if q == 0 && byte_len >= 106 {
            let slice = &buf[..(byte_len as usize).min(buf.len())];
            if is_frameless_qt_window_geometry(slice) {
                unsafe {
                    let _ = RegDeleteValueW(hkey, val_name_w.as_ptr());
                }
            }
        }

        unsafe {
            RegCloseKey(hkey);
        }
    }

    fn is_roblox_player_exe_path(value_name: &str) -> bool {
        let lower = value_name.trim().to_ascii_lowercase();
        lower == "robloxplayerbeta.exe"
            || lower.ends_with("\\robloxplayerbeta.exe")
            || lower.ends_with("/robloxplayerbeta.exe")
    }

    pub fn detect_conflicting_fso_compat_layers() -> Vec<String> {
        let subkey_w = to_wide_null(APP_COMPAT_LAYERS_SUBKEY);
        let mut hkey: HKEY = std::ptr::null_mut();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                KEY_READ,
                &mut hkey,
            )
        };
        if status != 0 || hkey.is_null() {
            return Vec::new();
        }

        let mut conflicts = Vec::new();
        let mut idx = 0u32;
        while idx < 4096 {
            let mut name_buf = [0u16; 1024];
            let mut name_len = name_buf.len() as u32;
            let mut data_buf = [0u16; 512];
            let mut data_bytes = (data_buf.len() * 2) as u32;
            let mut val_type = 0u32;
            let rc = unsafe {
                RegEnumValueW(
                    hkey,
                    idx,
                    name_buf.as_mut_ptr(),
                    &mut name_len,
                    std::ptr::null_mut(),
                    &mut val_type,
                    data_buf.as_mut_ptr() as *mut u8,
                    &mut data_bytes,
                )
            };
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            idx += 1;
            if rc == ERROR_MORE_DATA || rc != 0 {
                continue;
            }
            if val_type != REG_SZ || name_len == 0 || data_bytes < 2 {
                continue;
            }
            let name = String::from_utf16_lossy(&name_buf[..(name_len as usize).min(name_buf.len())]);
            if !is_roblox_player_exe_path(&name) {
                continue;
            }
            let u16_len = (data_bytes as usize / 2).min(data_buf.len());
            let nul_len = data_buf[..u16_len]
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(u16_len);
            let data = String::from_utf16_lossy(&data_buf[..nul_len]);
            if strip_disable_fso_layer_token(&data).is_some() {
                conflicts.push(name);
            }
        }

        unsafe {
            RegCloseKey(hkey);
        }
        conflicts
    }

    pub fn clean_conflicting_fso_compat_layers_for_player() -> usize {
        let subkey_w = to_wide_null(APP_COMPAT_LAYERS_SUBKEY);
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
            return 0;
        }

        let mut planned_edits: Vec<(String, String)> = Vec::new();
        let mut idx = 0u32;
        while idx < 4096 {
            let mut name_buf = [0u16; 1024];
            let mut name_len = name_buf.len() as u32;
            let mut data_buf = [0u16; 512];
            let mut data_bytes = (data_buf.len() * 2) as u32;
            let mut val_type = 0u32;
            let rc = unsafe {
                RegEnumValueW(
                    hkey,
                    idx,
                    name_buf.as_mut_ptr(),
                    &mut name_len,
                    std::ptr::null_mut(),
                    &mut val_type,
                    data_buf.as_mut_ptr() as *mut u8,
                    &mut data_bytes,
                )
            };
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            idx += 1;
            if rc == ERROR_MORE_DATA || rc != 0 {
                continue;
            }
            if val_type != REG_SZ || name_len == 0 || data_bytes < 2 {
                continue;
            }
            let name = String::from_utf16_lossy(&name_buf[..(name_len as usize).min(name_buf.len())]);
            if !is_roblox_player_exe_path(&name) {
                continue;
            }
            let u16_len = (data_bytes as usize / 2).min(data_buf.len());
            let nul_len = data_buf[..u16_len]
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(u16_len);
            let data = String::from_utf16_lossy(&data_buf[..nul_len]);
            if let Some(cleaned) = strip_disable_fso_layer_token(&data) {
                planned_edits.push((name, cleaned));
            }
        }

        let mut cleaned_count = 0usize;
        for (name, cleaned) in planned_edits {
            let val_name_w = to_wide_null(&name);
            let rc = if cleaned.is_empty() {
                unsafe { RegDeleteValueW(hkey, val_name_w.as_ptr()) }
            } else {
                let val_w = to_wide_null(&cleaned);
                unsafe {
                    RegSetValueExW(
                        hkey,
                        val_name_w.as_ptr(),
                        0,
                        REG_SZ,
                        val_w.as_ptr() as *const u8,
                        (val_w.len() * 2) as u32,
                    )
                }
            };
            if rc == 0 {
                cleaned_count += 1;
            }
        }

        unsafe {
            RegCloseKey(hkey);
        }
        cleaned_count
    }
}

#[cfg(windows)]
pub(crate) mod nvapi_drs {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

    use crate::config::UNLIMITED_FPS;

    #[cfg(target_pointer_width = "64")]
    const NVAPI_DLL_NAME: &str = "nvapi64.dll";
    #[cfg(target_pointer_width = "32")]
    const NVAPI_DLL_NAME: &str = "nvapi.dll";

    // NVAPI QueryInterface function IDs
    const ID_NVAPI_INITIALIZE: u32 = 0x0150E828;
    const ID_NVAPI_UNLOAD: u32 = 0xD22BDD7E;
    const ID_DRS_CREATE_SESSION: u32 = 0x0694D52E;
    const ID_DRS_DESTROY_SESSION: u32 = 0xDAD9CFF8;
    const ID_DRS_LOAD_SETTINGS: u32 = 0x375DBD6B;
    const ID_DRS_SAVE_SETTINGS: u32 = 0xFCBC7E14;
    const ID_DRS_FIND_APP_BY_NAME: u32 = 0xEEE566B2;
    const ID_DRS_FIND_PROFILE_BY_NAME: u32 = 0x7E4A9A0B;
    const ID_DRS_CREATE_APPLICATION: u32 = 0x4347A9DE;
    const ID_DRS_GET_SETTING: u32 = 0x73BF8338;
    pub const ID_DRS_GET_SETTING_EX: u32 = 0xEA99498D;
    const ID_DRS_SET_SETTING: u32 = 0x577DD202;
    pub const ID_DRS_SET_SETTING_EX: u32 = 0x8A2CF5F5;
    const ID_DRS_DELETE_PROFILE_SETTING: u32 = 0xE4A26362;
    pub const ID_DRS_DELETE_PROFILE_SETTING_EX: u32 = 0xD20D29DF;

    // NVIDIA DRS Setting IDs & Values (verified against NvApiDriverSettings.h)
    pub const VSYNCMODE_ID: u32 = 0x00A879CF;
    pub const VSYNCMODE_PASSIVE: u32 = 0x60925292; // "Use the 3D application setting"
    pub const VSYNCMODE_FORCEOFF: u32 = 0x08416747; // "Force off"
    pub const FRL_FPS_ID: u32 = 0x10835002; // NVIDIA per-profile Frame Rate Limiter v3 (0 = Off)
    pub const PREFERRED_PSTATE_ID: u32 = 0x1057EB71; // Power Management Mode
    pub const PREFERRED_PSTATE_PREFER_MAX: u32 = 0x00000001; // "Prefer maximum performance"
    pub const PS_SHADERDISKCACHE_ID: u32 = 0x00198FFF; // Shader Disk Cache
    pub const PS_SHADERDISKCACHE_ON: u32 = 0x00000001; // On
    pub const PRERENDERLIMIT_ID: u32 = 0x007BA09E; // Max Pre-Rendered Frames (1 = Low Latency)
    pub const ULTRA_LOW_LATENCY_ENABLED_ID: u32 = 0x10835000; // Ultra Low Latency Enabled (0=Off, 1=On)
    pub const ULTRA_LOW_LATENCY_CPL_STATE_ID: u32 = 0x0005F543; // Low Latency Mode CPL State (0=Off, 1=On, 2=Ultra)
    pub const OGL_CPL_PREFER_DXPRESENT_ID: u32 = 0x20D690F8; // Vulkan/OpenGL Present Method
    pub const OGL_CPL_PREFER_DXPRESENT_PREFER_ENABLED: u32 = 0x00000001; // "Prefer layered on DXGI Swapchain"
    pub const ULTRA_LOW_LATENCY_CPL_OFF: u32 = 0;
    pub const ULTRA_LOW_LATENCY_CPL_ON: u32 = 1;
    pub const ULTRA_LOW_LATENCY_CPL_ULTRA: u32 = 2;
    const NVDRS_DWORD_TYPE: u32 = 0;
    const NVDRS_CURRENT_PROFILE_LOCATION: u32 = 0;

    /// Pure deterministic mapping from OxideStrap `GpuLowLatencyMode` to NVAPI DRS per-app overrides:
    /// returns `(enable_override, ull_enabled_dword, ull_cpl_state_dword)`.
    pub fn nvapi_low_latency_dword_plan(mode: crate::config::GpuLowLatencyMode) -> (bool, u32, u32) {
        match mode {
            crate::config::GpuLowLatencyMode::Off => (false, 0, ULTRA_LOW_LATENCY_CPL_OFF),
            crate::config::GpuLowLatencyMode::On => (true, 1, ULTRA_LOW_LATENCY_CPL_ON),
            crate::config::GpuLowLatencyMode::Ultra => (true, 1, ULTRA_LOW_LATENCY_CPL_ULTRA),
        }
    }

    /// Pure deterministic NVAPI DRS DWORD override plan for a target executable.
    /// Player profiles keep full Low Latency + Vulkan-DXGI layered present overrides;
    /// Studio keeps only safe Max Performance P-State + Shader Disk Cache and explicitly
    /// scrubs (`enable = false`) Pre-Render Limit, Ultra Low Latency, and Vulkan-DXPresent.
    pub fn nvapi_dword_overrides_for_exe(
        exe_name: &str,
        policy: super::GpuTuningPolicy,
    ) -> [(u32, bool, u32); 6] {
        let allow_player = super::nvapi_allows_vsync_and_dxpresent_for_exe(exe_name);
        let (ll_enable, ull_enabled_val, ull_cpl_val) =
            nvapi_low_latency_dword_plan(policy.low_latency_mode);
        let player_ll = allow_player && ll_enable;
        [
            (PREFERRED_PSTATE_ID, policy.max_perf, PREFERRED_PSTATE_PREFER_MAX),
            (PS_SHADERDISKCACHE_ID, policy.max_perf, PS_SHADERDISKCACHE_ON),
            (PRERENDERLIMIT_ID, player_ll, 1),
            (ULTRA_LOW_LATENCY_ENABLED_ID, player_ll, ull_enabled_val),
            (ULTRA_LOW_LATENCY_CPL_STATE_ID, player_ll, ull_cpl_val),
            (
                OGL_CPL_PREFER_DXPRESENT_ID,
                allow_player && policy.vulkan_dxgi_layered_present,
                OGL_CPL_PREFER_DXPRESENT_PREFER_ENABLED,
            ),
        ]
    }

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
    type FnUnload = unsafe extern "C" fn() -> i32;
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
    type FnGetSettingEx =
        unsafe extern "C" fn(*mut c_void, *mut c_void, u32, *mut NvDrsSetting, *mut u32) -> i32;
    type FnSetSetting =
        unsafe extern "C" fn(*mut c_void, *mut c_void, *mut NvDrsSetting) -> i32;
    type FnSetSettingEx =
        unsafe extern "C" fn(*mut c_void, *mut c_void, *mut NvDrsSetting, u32, u32) -> i32;
    type FnDeleteProfileSetting =
        unsafe extern "C" fn(*mut c_void, *mut c_void, u32) -> i32;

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
    pub fn sync_roblox_nvapi_profiles(
        target_fps: u32,
        bypass_vsync: bool,
        policy: super::GpuTuningPolicy,
    ) -> (bool, usize) {
        sync_roblox_nvapi_profiles_inner(target_fps, bypass_vsync, policy, false)
    }

    /// True uninstall/restore path: deletes OxideStrap's per-application DRS overrides (`VSYNCMODE_ID`,
    /// `FRL_FPS_ID`, P-State, Shader Disk Cache, Low Latency, Vulkan-DXPresent) instead of writing
    /// `VSYNCMODE_PASSIVE`.
    pub fn restore_roblox_nvapi_profiles() -> (bool, usize) {
        sync_roblox_nvapi_profiles_inner(60, false, super::GpuTuningPolicy::restore_defaults(), true)
    }

    fn sync_roblox_nvapi_profiles_inner(
        target_fps: u32,
        bypass_vsync: bool,
        policy: super::GpuTuningPolicy,
        delete_all_overrides: bool,
    ) -> (bool, usize) {
        struct NvApiUnloadGuard(Option<FnUnload>);
        impl Drop for NvApiUnloadGuard {
            fn drop(&mut self) {
                if let Some(unload_fn) = self.0 {
                    unsafe {
                        let _ = unload_fn();
                    }
                }
            }
        }

        unsafe {
            let h_mod = super::load_system_dll(NVAPI_DLL_NAME);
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
                let unload_ptr = query_interface(ID_NVAPI_UNLOAD);
                let create_sess_ptr = query_interface(ID_DRS_CREATE_SESSION);
                let destroy_sess_ptr = query_interface(ID_DRS_DESTROY_SESSION);
                let load_ptr = query_interface(ID_DRS_LOAD_SETTINGS);
                let save_ptr = query_interface(ID_DRS_SAVE_SETTINGS);
                let find_app_ptr = query_interface(ID_DRS_FIND_APP_BY_NAME);
                let find_prof_ptr = query_interface(ID_DRS_FIND_PROFILE_BY_NAME);
                let create_app_ptr = query_interface(ID_DRS_CREATE_APPLICATION);
                // Prefer full NVIDIA Control Panel DRS entrypoints (needed for ULL 0x10835000 / 0x0005F543
                // on R570+ drivers where public 0x577DD202 returns NVAPI_SETTING_NOT_FOUND), with clean
                // fallback to public SDK entrypoints.
                let get_setting_ex_ptr = query_interface(ID_DRS_GET_SETTING_EX);
                let get_setting_pub_ptr = query_interface(ID_DRS_GET_SETTING);
                let set_setting_ex_ptr = query_interface(ID_DRS_SET_SETTING_EX);
                let set_setting_pub_ptr = query_interface(ID_DRS_SET_SETTING);
                let del_setting_ex_ptr = query_interface(ID_DRS_DELETE_PROFILE_SETTING_EX);
                let del_setting_pub_ptr = query_interface(ID_DRS_DELETE_PROFILE_SETTING);
                let del_setting_ptr = if !del_setting_ex_ptr.is_null() {
                    del_setting_ex_ptr
                } else {
                    del_setting_pub_ptr
                };

                if init_ptr.is_null()
                    || create_sess_ptr.is_null()
                    || destroy_sess_ptr.is_null()
                    || load_ptr.is_null()
                    || save_ptr.is_null()
                    || find_app_ptr.is_null()
                    || (get_setting_ex_ptr.is_null() && get_setting_pub_ptr.is_null())
                    || (set_setting_ex_ptr.is_null() && set_setting_pub_ptr.is_null())
                {
                    return (false, 0);
                }

                let nv_init: FnInitialize = std::mem::transmute(init_ptr);
                if nv_init() != 0 {
                    return (false, 0);
                }
                let _unload_guard = NvApiUnloadGuard(if unload_ptr.is_null() {
                    None
                } else {
                    Some(std::mem::transmute::<*const c_void, FnUnload>(unload_ptr))
                });

                let create_session: FnCreateSession = std::mem::transmute(create_sess_ptr);
                let destroy_session: FnDestroySession = std::mem::transmute(destroy_sess_ptr);
                let load_settings: FnLoadSettings = std::mem::transmute(load_ptr);
                let save_settings: FnSaveSettings = std::mem::transmute(save_ptr);
                let find_app: FnFindAppByName = std::mem::transmute(find_app_ptr);
                let get_setting_ex: Option<FnGetSettingEx> = if get_setting_ex_ptr.is_null() {
                    None
                } else {
                    Some(std::mem::transmute(get_setting_ex_ptr))
                };
                let get_setting_pub: Option<FnGetSetting> = if get_setting_pub_ptr.is_null() {
                    None
                } else {
                    Some(std::mem::transmute(get_setting_pub_ptr))
                };
                let set_setting_ex: Option<FnSetSettingEx> = if set_setting_ex_ptr.is_null() {
                    None
                } else {
                    Some(std::mem::transmute(set_setting_ex_ptr))
                };
                let set_setting_pub: Option<FnSetSetting> = if set_setting_pub_ptr.is_null() {
                    None
                } else {
                    Some(std::mem::transmute(set_setting_pub_ptr))
                };
                let get_setting = |hs: *mut c_void, hp: *mut c_void, id: u32, s: *mut NvDrsSetting| -> i32 {
                    if let Some(f) = get_setting_ex {
                        let mut x = 0u32;
                        f(hs, hp, id, s, &mut x)
                    } else if let Some(f) = get_setting_pub {
                        f(hs, hp, id, s)
                    } else {
                        -1
                    }
                };
                let set_setting = |hs: *mut c_void, hp: *mut c_void, s: *mut NvDrsSetting| -> i32 {
                    if let Some(f) = set_setting_ex {
                        f(hs, hp, s, 0, 0)
                    } else if let Some(f) = set_setting_pub {
                        f(hs, hp, s)
                    } else {
                        -1
                    }
                };
                let del_setting: Option<FnDeleteProfileSetting> = if del_setting_ptr.is_null() {
                    None
                } else {
                    Some(std::mem::transmute(del_setting_ptr))
                };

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
                            && !delete_all_overrides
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
                        let allow_player_present =
                            super::nvapi_allows_vsync_and_dxpresent_for_exe(exe_name);

                        // 1. Check & clear per-profile NVIDIA Frame Rate Limiter if it clamps below target_fps
                        if !delete_all_overrides && bypass_vsync {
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

                        let mut sync_dword_override = |setting_id: u32, enable: bool, desired_val: u32| {
                            *setting = std::mem::zeroed();
                            setting.version = setting_ver;
                            let rc_get = get_setting(h_session, h_profile, setting_id, &mut *setting);
                            let in_cur_prof = rc_get == 0
                                && setting.setting_location == NVDRS_CURRENT_PROFILE_LOCATION;
                            if enable {
                                if !in_cur_prof || setting.current_value.u32_value != desired_val {
                                    *setting = std::mem::zeroed();
                                    setting.version = setting_ver;
                                    setting.setting_id = setting_id;
                                    setting.setting_type = NVDRS_DWORD_TYPE;
                                    setting.current_value.u32_value = desired_val;
                                    if set_setting(h_session, h_profile, &mut *setting) == 0 {
                                        profile_dirty = true;
                                    }
                                }
                            } else if in_cur_prof && setting.is_current_predefined == 0 {
                                if let Some(del_fn) = del_setting {
                                    if del_fn(h_session, h_profile, setting_id) == 0 {
                                        profile_dirty = true;
                                    }
                                }
                            }
                        };

                        // 2. On full restore, delete VSYNCMODE_ID and FRL_FPS_ID user overrides instead of writing PASSIVE.
                        // Otherwise enforce VSYNCMODE_ID on Player profiles only and scrub Studio.
                        if delete_all_overrides {
                            sync_dword_override(VSYNCMODE_ID, false, 0);
                            sync_dword_override(FRL_FPS_ID, false, 0);
                        } else if allow_player_present {
                            sync_dword_override(VSYNCMODE_ID, true, desired_vsync);
                        } else {
                            sync_dword_override(VSYNCMODE_ID, false, 0);
                        }

                        // 3. Per-app P-State, Shader Disk Cache, and Player-only Low Latency / Vulkan-DXPresent
                        // (on Studio, enable=false actively deletes any stale swapchain/ULL overrides).
                        for (setting_id, enable, desired_val) in
                            nvapi_dword_overrides_for_exe(exe_name, policy)
                        {
                            sync_dword_override(setting_id, enable, desired_val);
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

/// Pure policy guard: Intel IGCL gaming async-flip overrides are allowed ONLY for `RobloxPlayerBeta.exe`,
/// NEVER for `RobloxStudioBeta.exe` (protecting Studio's Qt6 native window frame & multi-viewport swaps).
pub fn intel_igcl_allows_flip_override_for_exe(exe_name: &str) -> bool {
    exe_name.eq_ignore_ascii_case("RobloxPlayerBeta.exe")
}

/// Intel Arc & Iris Xe IGCL (`ControlLib.dll`) per-application 3D profile synchronizer.
/// Verified verbatim against `intel/drivers.gpu.control-library/include/igcl_api.h`.
/// Loaded strictly inside OxideStrap's own process and freed immediately (never injected into Roblox).
#[cfg(windows)]
pub(crate) mod intel_igcl {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

    use crate::config::UNLIMITED_FPS;

    pub const CTL_IMPL_VERSION: u32 = (1 << 16) | 1;
    pub const CTL_3D_FEATURE_ENDURANCE_GAMING: i32 = 1;
    pub const CTL_3D_FEATURE_FRAME_LIMIT: i32 = 2;
    pub const CTL_3D_FEATURE_GAMING_FLIP_MODES: i32 = 9;
    pub const CTL_3D_FEATURE_LOW_LATENCY: i32 = 16;

    pub const CTL_PROPERTY_VALUE_TYPE_INT32: i32 = 2;
    pub const CTL_PROPERTY_VALUE_TYPE_UINT32: i32 = 3;
    pub const CTL_PROPERTY_VALUE_TYPE_ENUM: i32 = 4;
    pub const CTL_PROPERTY_VALUE_TYPE_CUSTOM: i32 = 5;

    pub const CTL_GAMING_FLIP_MODE_FLAG_APPLICATION_DEFAULT: u32 = 1 << 0;
    pub const CTL_GAMING_FLIP_MODE_FLAG_VSYNC_OFF: u32 = 1 << 1;
    pub const CTL_GAMING_FLIP_MODE_FLAG_VSYNC_OFF_IGNORE_ALLOW_LIST: u32 = 1 << 6;

    pub const CTL_3D_ENDURANCE_GAMING_CONTROL_TURN_OFF: i32 = 0;
    pub const CTL_3D_ENDURANCE_GAMING_CONTROL_AUTO: i32 = 2;
    pub const CTL_3D_ENDURANCE_GAMING_MODE_BETTER_PERFORMANCE: i32 = 0;

    pub const CTL_3D_LOW_LATENCY_TYPES_TURN_OFF: u32 = 0;
    pub const CTL_3D_LOW_LATENCY_TYPES_TURN_ON: u32 = 1;
    pub const CTL_3D_LOW_LATENCY_TYPES_TURN_ON_BOOST_MODE_ON: u32 = 2;

    /// Pure deterministic selector for Intel IGCL Low-Latency enum value against the adapter's
    /// supported feature bitmask (`Ultra` prefers Boost Mode `2`, falling back cleanly to `On` `1`).
    pub fn select_intel_igcl_low_latency_value(
        mode: crate::config::GpuLowLatencyMode,
        supported_mask: u64,
    ) -> Option<u32> {
        let desired = match mode {
            crate::config::GpuLowLatencyMode::Off => CTL_3D_LOW_LATENCY_TYPES_TURN_OFF,
            crate::config::GpuLowLatencyMode::On => CTL_3D_LOW_LATENCY_TYPES_TURN_ON,
            crate::config::GpuLowLatencyMode::Ultra => {
                if (supported_mask & (1u64 << CTL_3D_LOW_LATENCY_TYPES_TURN_ON_BOOST_MODE_ON)) != 0 {
                    CTL_3D_LOW_LATENCY_TYPES_TURN_ON_BOOST_MODE_ON
                } else {
                    CTL_3D_LOW_LATENCY_TYPES_TURN_ON
                }
            }
        };
        if (supported_mask & (1u64 << desired)) != 0 {
            Some(desired)
        } else {
            None
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct CtlApplicationId {
        pub data1: u32,
        pub data2: u16,
        pub data3: u16,
        pub data4: [u8; 8],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CtlInitArgs {
        pub size: u32,
        pub version: u8,
        pub app_version: u32,
        pub flags: u32,
        pub supported_version: u32,
        pub application_uid: CtlApplicationId,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CtlPropertyRangeInfoFloat {
        pub min_possible_value: f32,
        pub max_possible_value: f32,
        pub step_size: f32,
        pub default_value: f32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CtlPropertyRangeInfoInt {
        pub min_possible_value: i32,
        pub max_possible_value: i32,
        pub step_size: i32,
        pub default_value: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CtlPropertyRangeInfoUInt {
        pub min_possible_value: u32,
        pub max_possible_value: u32,
        pub step_size: u32,
        pub default_value: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CtlPropertyInfoFloat {
        pub default_enable: u8,
        pub range_info: CtlPropertyRangeInfoFloat,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CtlPropertyInfoInt {
        pub default_enable: u8,
        pub range_info: CtlPropertyRangeInfoInt,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CtlPropertyInfoUInt {
        pub default_enable: u8,
        pub range_info: CtlPropertyRangeInfoUInt,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CtlPropertyInfoEnum {
        pub supported_types: u64,
        pub default_type: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub union CtlPropertyInfo {
        pub bool_type: u8,
        pub float_type: CtlPropertyInfoFloat,
        pub int_type: CtlPropertyInfoInt,
        pub enum_type: CtlPropertyInfoEnum,
        pub uint_type: CtlPropertyInfoUInt,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CtlPropertyInt {
        pub enable: u8,
        pub value: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CtlPropertyUInt {
        pub enable: u8,
        pub value: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CtlPropertyFloat {
        pub enable: u8,
        pub value: f32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub union CtlProperty {
        pub bool_enable: u8,
        pub float_type: CtlPropertyFloat,
        pub int_type: CtlPropertyInt,
        pub enum_enable_type: u32,
        pub uint_type: CtlPropertyUInt,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CtlEnduranceGaming {
        pub eg_control: i32,
        pub eg_mode: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Ctl3dFeatureDetails {
        pub feature_type: i32,
        pub value_type: i32,
        pub value: CtlPropertyInfo,
        pub custom_value_size: i32,
        pub p_custom_value: *mut c_void,
        pub per_app_support: u8,
        pub conflicting_features: i64,
        pub feature_misc_support: i16,
        pub reserved: i16,
        pub reserved1: i16,
        pub reserved2: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Ctl3dFeatureCaps {
        pub size: u32,
        pub version: u8,
        pub num_supported_features: u32,
        pub p_feature_details: *mut Ctl3dFeatureDetails,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Ctl3dFeatureGetSet {
        pub size: u32,
        pub version: u8,
        pub feature_type: i32,
        pub application_name: *const i8,
        pub application_name_length: i8,
        pub b_set: u8,
        pub value_type: i32,
        pub value: CtlProperty,
        pub custom_value_size: i32,
        pub p_custom_value: *mut c_void,
    }

    type FnCtlInit = unsafe extern "C" fn(*mut CtlInitArgs, *mut *mut c_void) -> i32;
    type FnCtlClose = unsafe extern "C" fn(*mut c_void) -> i32;
    type FnCtlEnumerateDevices =
        unsafe extern "C" fn(*mut c_void, *mut u32, *mut *mut c_void) -> i32;
    type FnCtlGetSupported3DCaps =
        unsafe extern "C" fn(*mut c_void, *mut Ctl3dFeatureCaps) -> i32;
    type FnCtlGetSet3DFeature =
        unsafe extern "C" fn(*mut c_void, *mut Ctl3dFeatureGetSet) -> i32;

    /// Synchronizes Intel IGCL per-application 3D overrides for `RobloxPlayerBeta.exe` and `RobloxStudioBeta.exe`.
    /// Never modifies Intel global 3D settings. Returns `(igcl_available, per_app_settings_updated)`.
    pub fn sync_roblox_intel_igcl_profiles(
        target_fps: u32,
        bypass_vsync: bool,
        policy: super::GpuTuningPolicy,
    ) -> (bool, usize) {
        sync_roblox_intel_igcl_profiles_inner(target_fps, bypass_vsync, policy, false)
    }

    /// Resets Intel IGCL per-application overrides for BOTH Player and Studio back to application defaults.
    pub fn restore_roblox_intel_igcl_profiles() -> (bool, usize) {
        sync_roblox_intel_igcl_profiles_inner(
            60,
            false,
            super::GpuTuningPolicy::restore_defaults(),
            true,
        )
    }

    fn sync_roblox_intel_igcl_profiles_inner(
        target_fps: u32,
        bypass_vsync: bool,
        policy: super::GpuTuningPolicy,
        restore_mode: bool,
    ) -> (bool, usize) {
        unsafe {
            let h_mod = super::load_system_dll(super::INTEL_IGCL_DLL_NAME);
            if h_mod.is_null() {
                return (false, 0);
            }

            let res = (|| -> (bool, usize) {
                let Some(init_p) = GetProcAddress(h_mod, b"ctlInit\0".as_ptr()) else {
                    return (false, 0);
                };
                let Some(close_p) = GetProcAddress(h_mod, b"ctlClose\0".as_ptr()) else {
                    return (false, 0);
                };
                let Some(enum_p) = GetProcAddress(h_mod, b"ctlEnumerateDevices\0".as_ptr()) else {
                    return (false, 0);
                };
                let Some(caps_p) = GetProcAddress(h_mod, b"ctlGetSupported3DCapabilities\0".as_ptr())
                else {
                    return (false, 0);
                };
                let Some(getset_p) = GetProcAddress(h_mod, b"ctlGetSet3DFeature\0".as_ptr()) else {
                    return (false, 0);
                };

                let ctl_init: FnCtlInit = std::mem::transmute(init_p);
                let ctl_close: FnCtlClose = std::mem::transmute(close_p);
                let ctl_enum: FnCtlEnumerateDevices = std::mem::transmute(enum_p);
                let ctl_caps: FnCtlGetSupported3DCaps = std::mem::transmute(caps_p);
                let ctl_getset: FnCtlGetSet3DFeature = std::mem::transmute(getset_p);

                let mut init_args = CtlInitArgs {
                    size: std::mem::size_of::<CtlInitArgs>() as u32,
                    version: 0,
                    app_version: CTL_IMPL_VERSION,
                    flags: 0,
                    supported_version: 0,
                    application_uid: CtlApplicationId::default(),
                };
                let mut h_api: *mut c_void = std::ptr::null_mut();
                if ctl_init(&mut init_args, &mut h_api) != 0 || h_api.is_null() {
                    return (false, 0);
                }

                let mut updated = 0usize;
                let mut dev_count: u32 = 0;
                if ctl_enum(h_api, &mut dev_count, std::ptr::null_mut()) == 0
                    && dev_count > 0
                    && dev_count <= 16
                {
                    let mut devices = vec![std::ptr::null_mut::<c_void>(); dev_count as usize];
                    if ctl_enum(h_api, &mut dev_count, devices.as_mut_ptr()) == 0 {
                        let on_ac = crate::launcher::perf_runtime::is_on_ac_power() != Some(false);
                        let target_exes: [&[u8]; 2] = [
                            b"RobloxPlayerBeta.exe\0",
                            b"RobloxStudioBeta.exe\0",
                        ];

                        for &dev in devices.iter().take(dev_count as usize) {
                            if dev.is_null() {
                                continue;
                            }
                            let mut caps = Ctl3dFeatureCaps {
                                size: std::mem::size_of::<Ctl3dFeatureCaps>() as u32,
                                version: 0,
                                num_supported_features: 0,
                                p_feature_details: std::ptr::null_mut(),
                            };
                            if ctl_caps(dev, &mut caps) != 0
                                || caps.num_supported_features == 0
                                || caps.num_supported_features > 128
                            {
                                continue;
                            }
                            let mut details: Vec<Ctl3dFeatureDetails> =
                                vec![std::mem::zeroed(); caps.num_supported_features as usize];
                            caps.p_feature_details = details.as_mut_ptr();
                            if ctl_caps(dev, &mut caps) != 0 {
                                continue;
                            }
                            let supported_slice =
                                &details[..(caps.num_supported_features as usize).min(details.len())];

                            for exe_c in target_exes {
                                let exe_len = (exe_c.len() - 1) as i8;
                                let exe_str = std::str::from_utf8(&exe_c[..exe_c.len() - 1]).unwrap_or("");
                                let allow_flip = super::intel_igcl_allows_flip_override_for_exe(exe_str);

                                for feat in supported_slice {
                                    if feat.per_app_support == 0 {
                                        continue;
                                    }
                                    match feat.feature_type {
                                        CTL_3D_FEATURE_LOW_LATENCY
                                            if feat.value_type == CTL_PROPERTY_VALUE_TYPE_ENUM =>
                                        {
                                            // Player-only Low Latency (matching NVAPI Studio exclusion);
                                            // Studio always targets Off so stale overrides are scrubbed/reset.
                                            let effective_ll_mode = if allow_flip && !restore_mode {
                                                policy.low_latency_mode
                                            } else {
                                                crate::config::GpuLowLatencyMode::Off
                                            };
                                            let mask = feat.value.enum_type.supported_types;
                                            if let Some(desired) = select_intel_igcl_low_latency_value(
                                                effective_ll_mode,
                                                mask,
                                            ) {
                                                let mut gs: Ctl3dFeatureGetSet = std::mem::zeroed();
                                                gs.size = std::mem::size_of::<Ctl3dFeatureGetSet>() as u32;
                                                gs.feature_type = CTL_3D_FEATURE_LOW_LATENCY;
                                                gs.application_name = exe_c.as_ptr() as *const i8;
                                                gs.application_name_length = exe_len;
                                                gs.b_set = 0;
                                                gs.value_type = CTL_PROPERTY_VALUE_TYPE_ENUM;
                                                let already_matches = ctl_getset(dev, &mut gs) == 0
                                                    && gs.value.enum_enable_type == desired;
                                                if !already_matches {
                                                    gs.b_set = 1;
                                                    gs.value_type = CTL_PROPERTY_VALUE_TYPE_ENUM;
                                                    gs.value.enum_enable_type = desired;
                                                    if ctl_getset(dev, &mut gs) == 0 {
                                                        updated += 1;
                                                    }
                                                }
                                            }
                                        }
                                        CTL_3D_FEATURE_GAMING_FLIP_MODES
                                            if (allow_flip || restore_mode)
                                                && feat.value_type == CTL_PROPERTY_VALUE_TYPE_ENUM =>
                                        {
                                            let mask = feat.value.enum_type.supported_types;
                                            let desired = if allow_flip && !restore_mode && bypass_vsync {
                                                if (mask
                                                    & (CTL_GAMING_FLIP_MODE_FLAG_VSYNC_OFF_IGNORE_ALLOW_LIST
                                                        as u64))
                                                    != 0
                                                {
                                                    CTL_GAMING_FLIP_MODE_FLAG_VSYNC_OFF_IGNORE_ALLOW_LIST
                                                } else if (mask
                                                    & (CTL_GAMING_FLIP_MODE_FLAG_VSYNC_OFF as u64))
                                                    != 0
                                                {
                                                    CTL_GAMING_FLIP_MODE_FLAG_VSYNC_OFF
                                                } else {
                                                    CTL_GAMING_FLIP_MODE_FLAG_APPLICATION_DEFAULT
                                                }
                                            } else {
                                                CTL_GAMING_FLIP_MODE_FLAG_APPLICATION_DEFAULT
                                            };
                                            if (mask & (desired as u64)) != 0 {
                                                let mut gs: Ctl3dFeatureGetSet = std::mem::zeroed();
                                                gs.size = std::mem::size_of::<Ctl3dFeatureGetSet>() as u32;
                                                gs.feature_type = CTL_3D_FEATURE_GAMING_FLIP_MODES;
                                                gs.application_name = exe_c.as_ptr() as *const i8;
                                                gs.application_name_length = exe_len;
                                                gs.b_set = 0;
                                                gs.value_type = CTL_PROPERTY_VALUE_TYPE_ENUM;
                                                let already_matches = ctl_getset(dev, &mut gs) == 0
                                                    && gs.value.enum_enable_type == desired;
                                                if !already_matches {
                                                    gs.b_set = 1;
                                                    gs.value_type = CTL_PROPERTY_VALUE_TYPE_ENUM;
                                                    gs.value.enum_enable_type = desired;
                                                    if ctl_getset(dev, &mut gs) == 0 {
                                                        updated += 1;
                                                    }
                                                }
                                            }
                                        }
                                        CTL_3D_FEATURE_ENDURANCE_GAMING if on_ac || restore_mode => {
                                            let disable_eg = !restore_mode && policy.max_perf;
                                            if feat.value_type == CTL_PROPERTY_VALUE_TYPE_CUSTOM {
                                                let desired_control = if disable_eg {
                                                    CTL_3D_ENDURANCE_GAMING_CONTROL_TURN_OFF
                                                } else {
                                                    CTL_3D_ENDURANCE_GAMING_CONTROL_AUTO
                                                };
                                                let mut eg = CtlEnduranceGaming {
                                                    eg_control: 0,
                                                    eg_mode: 0,
                                                };
                                                let mut gs: Ctl3dFeatureGetSet = std::mem::zeroed();
                                                gs.size = std::mem::size_of::<Ctl3dFeatureGetSet>() as u32;
                                                gs.feature_type = CTL_3D_FEATURE_ENDURANCE_GAMING;
                                                gs.application_name = exe_c.as_ptr() as *const i8;
                                                gs.application_name_length = exe_len;
                                                gs.b_set = 0;
                                                gs.value_type = CTL_PROPERTY_VALUE_TYPE_CUSTOM;
                                                gs.custom_value_size =
                                                    std::mem::size_of::<CtlEnduranceGaming>() as i32;
                                                gs.p_custom_value =
                                                    &mut eg as *mut CtlEnduranceGaming as *mut c_void;
                                                let already_matches = ctl_getset(dev, &mut gs) == 0
                                                    && eg.eg_control == desired_control
                                                    && (disable_eg
                                                        || eg.eg_mode
                                                            == CTL_3D_ENDURANCE_GAMING_MODE_BETTER_PERFORMANCE);
                                                if !already_matches {
                                                    eg.eg_control = desired_control;
                                                    eg.eg_mode =
                                                        CTL_3D_ENDURANCE_GAMING_MODE_BETTER_PERFORMANCE;
                                                    gs.b_set = 1;
                                                    gs.value_type = CTL_PROPERTY_VALUE_TYPE_CUSTOM;
                                                    gs.custom_value_size =
                                                        std::mem::size_of::<CtlEnduranceGaming>() as i32;
                                                    gs.p_custom_value =
                                                        &mut eg as *mut CtlEnduranceGaming as *mut c_void;
                                                    if ctl_getset(dev, &mut gs) == 0 {
                                                        updated += 1;
                                                    }
                                                }
                                            } else if feat.value_type == CTL_PROPERTY_VALUE_TYPE_INT32
                                                && disable_eg
                                            {
                                                let mut gs: Ctl3dFeatureGetSet = std::mem::zeroed();
                                                gs.size = std::mem::size_of::<Ctl3dFeatureGetSet>() as u32;
                                                gs.feature_type = CTL_3D_FEATURE_ENDURANCE_GAMING;
                                                gs.application_name = exe_c.as_ptr() as *const i8;
                                                gs.application_name_length = exe_len;
                                                gs.b_set = 0;
                                                gs.value_type = CTL_PROPERTY_VALUE_TYPE_INT32;
                                                let already_matches = ctl_getset(dev, &mut gs) == 0
                                                    && gs.value.int_type.enable == 0;
                                                if !already_matches {
                                                    gs.b_set = 1;
                                                    gs.value_type = CTL_PROPERTY_VALUE_TYPE_INT32;
                                                    gs.value.int_type = CtlPropertyInt {
                                                        enable: 0,
                                                        value: 0,
                                                    };
                                                    if ctl_getset(dev, &mut gs) == 0 {
                                                        updated += 1;
                                                    }
                                                }
                                            }
                                        }
                                        CTL_3D_FEATURE_FRAME_LIMIT
                                            if !restore_mode
                                                && bypass_vsync
                                                && (feat.value_type == CTL_PROPERTY_VALUE_TYPE_INT32
                                                    || feat.value_type == CTL_PROPERTY_VALUE_TYPE_UINT32) =>
                                        {
                                            let mut gs: Ctl3dFeatureGetSet = std::mem::zeroed();
                                            gs.size = std::mem::size_of::<Ctl3dFeatureGetSet>() as u32;
                                            gs.feature_type = CTL_3D_FEATURE_FRAME_LIMIT;
                                            gs.application_name = exe_c.as_ptr() as *const i8;
                                            gs.application_name_length = exe_len;
                                            gs.b_set = 0;
                                            gs.value_type = feat.value_type;
                                            if ctl_getset(dev, &mut gs) == 0 {
                                                let effective_target = if target_fps >= UNLIMITED_FPS {
                                                    u32::MAX
                                                } else {
                                                    target_fps
                                                };
                                                let clamped = if feat.value_type == CTL_PROPERTY_VALUE_TYPE_INT32 {
                                                    gs.value.int_type.enable != 0
                                                        && gs.value.int_type.value > 0
                                                        && (gs.value.int_type.value as u32) < effective_target
                                                } else {
                                                    gs.value.uint_type.enable != 0
                                                        && gs.value.uint_type.value > 0
                                                        && gs.value.uint_type.value < effective_target
                                                };
                                                if clamped {
                                                    gs.b_set = 1;
                                                    if feat.value_type == CTL_PROPERTY_VALUE_TYPE_INT32 {
                                                        gs.value.int_type.enable = 0;
                                                    } else {
                                                        gs.value.uint_type.enable = 0;
                                                    }
                                                    if ctl_getset(dev, &mut gs) == 0 {
                                                        updated += 1;
                                                    }
                                                }
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                }

                let _ = ctl_close(h_api);
                (true, updated)
            })();

            FreeLibrary(h_mod);
            res
        }
    }
}

/// AMD Radeon ADLX (`amdadlx64.dll` / `amdadlx32.dll`) session-scoped lossless 3D tuning guard.
/// Verified verbatim against `GPUOpen-LibrariesAndSDKs/ADLX` (`ADLX.h`, `ISystem.h`, `I3DSettings.h`).
/// Because `IADLX3DSettingsServices` modifies Global Radeon 3D settings, OxideStrap snapshots the user's
/// exact pre-session values into `AppState` and restores them automatically as soon as the last
/// Roblox Player & Studio instance exits (plus crash-recovery on next startup). Never touches Radeon Boost.
pub mod amd_adlx {
    use crate::config::{AmdAdlxSessionSnapshot, AppConfig, AppState};

    pub const WFVR_ALWAYS_OFF: i32 = 0;

    /// Pure deterministic crash-recovery state transition helper (unit-testable with zero OS side effects).
    pub fn clear_amd_adlx_recovery_state_if_idle(
        state: &mut AppState,
        any_roblox_or_studio_alive: bool,
    ) -> Option<AmdAdlxSessionSnapshot> {
        if any_roblox_or_studio_alive {
            return None;
        }
        state.saved_amd_adlx_snapshot.take()
    }

    #[cfg(windows)]
    mod ffi {
        use std::ffi::c_void;
        use windows_sys::Win32::Foundation::FreeLibrary;
        use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

        use super::WFVR_ALWAYS_OFF;
        use crate::config::{AmdAdlxGpuSnapshot, AmdAdlxSessionSnapshot, UNLIMITED_FPS};

        #[cfg(target_pointer_width = "64")]
        const ADLX_DLL_NAME: &str = "amdadlx64.dll";
        #[cfg(target_pointer_width = "32")]
        const ADLX_DLL_NAME: &str = "amdadlx32.dll";

        #[repr(C)]
        pub struct AdlxIntRange {
            pub min_value: i32,
            pub max_value: i32,
            pub step: i32,
        }

        #[repr(C)]
        pub struct IAdlxInterfaceVtbl {
            pub acquire: unsafe extern "system" fn(*mut c_void) -> i32,
            pub release: unsafe extern "system" fn(*mut c_void) -> i32,
            pub query_interface:
                unsafe extern "system" fn(*mut c_void, *const u16, *mut *mut c_void) -> i32,
        }

        #[repr(C)]
        pub struct IAdlxInterface {
            pub vtbl: *const IAdlxInterfaceVtbl,
        }

        #[repr(C)]
        pub struct IAdlxGpuListVtbl {
            pub acquire: unsafe extern "system" fn(*mut IAdlxGpuList) -> i32,
            pub release: unsafe extern "system" fn(*mut IAdlxGpuList) -> i32,
            pub query_interface:
                unsafe extern "system" fn(*mut IAdlxGpuList, *const u16, *mut *mut c_void) -> i32,
            pub size: unsafe extern "system" fn(*mut IAdlxGpuList) -> u32,
            pub empty: unsafe extern "system" fn(*mut IAdlxGpuList) -> u8,
            pub begin: unsafe extern "system" fn(*mut IAdlxGpuList) -> u32,
            pub end: unsafe extern "system" fn(*mut IAdlxGpuList) -> u32,
            pub at: unsafe extern "system" fn(*mut IAdlxGpuList, u32, *mut *mut c_void) -> i32,
        }

        #[repr(C)]
        pub struct IAdlxGpuList {
            pub vtbl: *const IAdlxGpuListVtbl,
        }

        #[repr(C)]
        pub struct IAdlxSystemVtbl {
            pub get_hybrid_graphics_type: unsafe extern "system" fn(*mut IAdlxSystem, *mut i32) -> i32,
            pub get_gpus: unsafe extern "system" fn(*mut IAdlxSystem, *mut *mut IAdlxGpuList) -> i32,
            pub query_interface:
                unsafe extern "system" fn(*mut IAdlxSystem, *const u16, *mut *mut c_void) -> i32,
            pub get_displays_services:
                unsafe extern "system" fn(*mut IAdlxSystem, *mut *mut c_void) -> i32,
            pub get_desktops_services:
                unsafe extern "system" fn(*mut IAdlxSystem, *mut *mut c_void) -> i32,
            pub get_gpus_changed_handling:
                unsafe extern "system" fn(*mut IAdlxSystem, *mut *mut c_void) -> i32,
            pub enable_log: unsafe extern "system" fn(
                *mut IAdlxSystem,
                i32,
                i32,
                *mut c_void,
                *const u16,
            ) -> i32,
            pub get_3d_settings_services:
                unsafe extern "system" fn(*mut IAdlxSystem, *mut *mut IAdlx3dSettingsServices) -> i32,
        }

        #[repr(C)]
        pub struct IAdlxSystem {
            pub vtbl: *const IAdlxSystemVtbl,
        }

        #[repr(C)]
        pub struct IAdlx3dSettingsServicesVtbl {
            pub acquire: unsafe extern "system" fn(*mut IAdlx3dSettingsServices) -> i32,
            pub release: unsafe extern "system" fn(*mut IAdlx3dSettingsServices) -> i32,
            pub query_interface: unsafe extern "system" fn(
                *mut IAdlx3dSettingsServices,
                *const u16,
                *mut *mut c_void,
            ) -> i32,
            pub get_anti_lag: unsafe extern "system" fn(
                *mut IAdlx3dSettingsServices,
                *mut c_void,
                *mut *mut IAdlx3dAntiLag,
            ) -> i32,
            pub get_chill: unsafe extern "system" fn(
                *mut IAdlx3dSettingsServices,
                *mut c_void,
                *mut *mut IAdlx3dChill,
            ) -> i32,
            pub get_boost: unsafe extern "system" fn(
                *mut IAdlx3dSettingsServices,
                *mut c_void,
                *mut *mut c_void,
            ) -> i32,
            pub get_image_sharpening: unsafe extern "system" fn(
                *mut IAdlx3dSettingsServices,
                *mut c_void,
                *mut *mut c_void,
            ) -> i32,
            pub get_enhanced_sync: unsafe extern "system" fn(
                *mut IAdlx3dSettingsServices,
                *mut c_void,
                *mut *mut IAdlx3dEnhancedSync,
            ) -> i32,
            pub get_wait_for_vertical_refresh: unsafe extern "system" fn(
                *mut IAdlx3dSettingsServices,
                *mut c_void,
                *mut *mut IAdlx3dWaitForVerticalRefresh,
            ) -> i32,
            pub get_frame_rate_target_control: unsafe extern "system" fn(
                *mut IAdlx3dSettingsServices,
                *mut c_void,
                *mut *mut IAdlx3dFrtc,
            ) -> i32,
        }

        #[repr(C)]
        pub struct IAdlx3dSettingsServices {
            pub vtbl: *const IAdlx3dSettingsServicesVtbl,
        }

        #[repr(C)]
        pub struct IAdlx3dAntiLagVtbl {
            pub acquire: unsafe extern "system" fn(*mut IAdlx3dAntiLag) -> i32,
            pub release: unsafe extern "system" fn(*mut IAdlx3dAntiLag) -> i32,
            pub query_interface:
                unsafe extern "system" fn(*mut IAdlx3dAntiLag, *const u16, *mut *mut c_void) -> i32,
            pub is_supported: unsafe extern "system" fn(*mut IAdlx3dAntiLag, *mut u8) -> i32,
            pub is_enabled: unsafe extern "system" fn(*mut IAdlx3dAntiLag, *mut u8) -> i32,
            pub set_enabled: unsafe extern "system" fn(*mut IAdlx3dAntiLag, u8) -> i32,
        }

        #[repr(C)]
        pub struct IAdlx3dAntiLag {
            pub vtbl: *const IAdlx3dAntiLagVtbl,
        }

        #[repr(C)]
        pub struct IAdlx3dEnhancedSyncVtbl {
            pub acquire: unsafe extern "system" fn(*mut IAdlx3dEnhancedSync) -> i32,
            pub release: unsafe extern "system" fn(*mut IAdlx3dEnhancedSync) -> i32,
            pub query_interface: unsafe extern "system" fn(
                *mut IAdlx3dEnhancedSync,
                *const u16,
                *mut *mut c_void,
            ) -> i32,
            pub is_supported: unsafe extern "system" fn(*mut IAdlx3dEnhancedSync, *mut u8) -> i32,
            pub is_enabled: unsafe extern "system" fn(*mut IAdlx3dEnhancedSync, *mut u8) -> i32,
            pub set_enabled: unsafe extern "system" fn(*mut IAdlx3dEnhancedSync, u8) -> i32,
        }

        #[repr(C)]
        pub struct IAdlx3dEnhancedSync {
            pub vtbl: *const IAdlx3dEnhancedSyncVtbl,
        }

        #[repr(C)]
        pub struct IAdlx3dChillVtbl {
            pub acquire: unsafe extern "system" fn(*mut IAdlx3dChill) -> i32,
            pub release: unsafe extern "system" fn(*mut IAdlx3dChill) -> i32,
            pub query_interface:
                unsafe extern "system" fn(*mut IAdlx3dChill, *const u16, *mut *mut c_void) -> i32,
            pub is_supported: unsafe extern "system" fn(*mut IAdlx3dChill, *mut u8) -> i32,
            pub is_enabled: unsafe extern "system" fn(*mut IAdlx3dChill, *mut u8) -> i32,
            pub get_fps_range: unsafe extern "system" fn(*mut IAdlx3dChill, *mut AdlxIntRange) -> i32,
            pub get_min_fps: unsafe extern "system" fn(*mut IAdlx3dChill, *mut i32) -> i32,
            pub get_max_fps: unsafe extern "system" fn(*mut IAdlx3dChill, *mut i32) -> i32,
            pub set_enabled: unsafe extern "system" fn(*mut IAdlx3dChill, u8) -> i32,
        }

        #[repr(C)]
        pub struct IAdlx3dChill {
            pub vtbl: *const IAdlx3dChillVtbl,
        }

        #[repr(C)]
        pub struct IAdlx3dWaitForVerticalRefreshVtbl {
            pub acquire: unsafe extern "system" fn(*mut IAdlx3dWaitForVerticalRefresh) -> i32,
            pub release: unsafe extern "system" fn(*mut IAdlx3dWaitForVerticalRefresh) -> i32,
            pub query_interface: unsafe extern "system" fn(
                *mut IAdlx3dWaitForVerticalRefresh,
                *const u16,
                *mut *mut c_void,
            ) -> i32,
            pub is_supported:
                unsafe extern "system" fn(*mut IAdlx3dWaitForVerticalRefresh, *mut u8) -> i32,
            pub is_enabled:
                unsafe extern "system" fn(*mut IAdlx3dWaitForVerticalRefresh, *mut u8) -> i32,
            pub get_mode:
                unsafe extern "system" fn(*mut IAdlx3dWaitForVerticalRefresh, *mut i32) -> i32,
            pub set_mode: unsafe extern "system" fn(*mut IAdlx3dWaitForVerticalRefresh, i32) -> i32,
        }

        #[repr(C)]
        pub struct IAdlx3dWaitForVerticalRefresh {
            pub vtbl: *const IAdlx3dWaitForVerticalRefreshVtbl,
        }

        #[repr(C)]
        pub struct IAdlx3dFrtcVtbl {
            pub acquire: unsafe extern "system" fn(*mut IAdlx3dFrtc) -> i32,
            pub release: unsafe extern "system" fn(*mut IAdlx3dFrtc) -> i32,
            pub query_interface:
                unsafe extern "system" fn(*mut IAdlx3dFrtc, *const u16, *mut *mut c_void) -> i32,
            pub is_supported: unsafe extern "system" fn(*mut IAdlx3dFrtc, *mut u8) -> i32,
            pub is_enabled: unsafe extern "system" fn(*mut IAdlx3dFrtc, *mut u8) -> i32,
            pub get_fps_range: unsafe extern "system" fn(*mut IAdlx3dFrtc, *mut AdlxIntRange) -> i32,
            pub get_fps: unsafe extern "system" fn(*mut IAdlx3dFrtc, *mut i32) -> i32,
            pub set_enabled: unsafe extern "system" fn(*mut IAdlx3dFrtc, u8) -> i32,
            pub set_fps: unsafe extern "system" fn(*mut IAdlx3dFrtc, i32) -> i32,
        }

        #[repr(C)]
        pub struct IAdlx3dFrtc {
            pub vtbl: *const IAdlx3dFrtcVtbl,
        }

        type FnAdlxQueryFullVersion = unsafe extern "C" fn(*mut u64) -> i32;
        type FnAdlxInitialize = unsafe extern "C" fn(u64, *mut *mut IAdlxSystem) -> i32;
        type FnAdlxTerminate = unsafe extern "C" fn() -> i32;

        unsafe fn release_iface(ptr: *mut c_void) {
            if !ptr.is_null() {
                let iface = ptr as *mut IAdlxInterface;
                if !(*iface).vtbl.is_null() {
                    ((*(*iface).vtbl).release)(ptr);
                }
            }
        }

        unsafe fn with_adlx_session<T>(
            f: impl FnOnce(*mut IAdlxGpuList, *mut IAdlx3dSettingsServices) -> T,
        ) -> Option<T> {
            let h_mod = crate::launcher::gpu_driver::load_system_dll(ADLX_DLL_NAME);
            if h_mod.is_null() {
                return None;
            }

            let out = (|| -> Option<T> {
                let qv_p = GetProcAddress(h_mod, b"ADLXQueryFullVersion\0".as_ptr())?;
                let init_p = GetProcAddress(h_mod, b"ADLXInitialize\0".as_ptr())?;
                let term_p = GetProcAddress(h_mod, b"ADLXTerminate\0".as_ptr())?;

                let query_ver: FnAdlxQueryFullVersion = std::mem::transmute(qv_p);
                let init_fn: FnAdlxInitialize = std::mem::transmute(init_p);
                let term_fn: FnAdlxTerminate = std::mem::transmute(term_p);

                let mut ver: u64 = 0;
                if query_ver(&mut ver) != 0 || ver == 0 {
                    return None;
                }
                let mut sys: *mut IAdlxSystem = std::ptr::null_mut();
                if init_fn(ver, &mut sys) != 0 || sys.is_null() {
                    return None;
                }

                let mut gpu_list: *mut IAdlxGpuList = std::ptr::null_mut();
                let mut svc: *mut IAdlx3dSettingsServices = std::ptr::null_mut();
                let ok_gpus = ((*(*sys).vtbl).get_gpus)(sys, &mut gpu_list) == 0 && !gpu_list.is_null();
                let ok_svc =
                    ((*(*sys).vtbl).get_3d_settings_services)(sys, &mut svc) == 0 && !svc.is_null();

                let res = if ok_gpus && ok_svc {
                    Some(f(gpu_list, svc))
                } else {
                    None
                };

                if !svc.is_null() {
                    ((*(*svc).vtbl).release)(svc);
                }
                if !gpu_list.is_null() {
                    ((*(*gpu_list).vtbl).release)(gpu_list);
                }
                let _ = term_fn();
                res
            })();

            FreeLibrary(h_mod);
            out
        }

        /// Snapshots ALL 5 Radeon 3D settings (`AntiLag`, `Chill`, `WaitForVerticalRefresh`, `FRTC`,
        /// `EnhancedSync`) BEFORE invoking any setter (preventing interdependent drivers from zeroing
        /// `EnhancedSync` when `WaitForVerticalRefresh` changes), invokes `pre_commit` so callers can
        /// persist the snapshot to `state.json` BEFORE mutating, and returns the actually mutated snapshot.
        pub fn snapshot_and_apply_with_precommit(
            target_fps: u32,
            bypass_vsync: bool,
            max_perf: bool,
            low_latency_mode: crate::config::GpuLowLatencyMode,
            pre_commit: impl FnOnce(&AmdAdlxSessionSnapshot),
        ) -> Option<AmdAdlxSessionSnapshot> {
            unsafe {
                with_adlx_session(|gpu_list, svc| {
                    let count = ((*(*gpu_list).vtbl).size)(gpu_list).min(8);
                    let effective_target = if target_fps >= UNLIMITED_FPS {
                        i32::MAX
                    } else {
                        target_fps.min(i32::MAX as u32) as i32
                    };
                    let low_latency = low_latency_mode != crate::config::GpuLowLatencyMode::Off;
                    let disable_enhanced_sync =
                        bypass_vsync || low_latency_mode == crate::config::GpuLowLatencyMode::Ultra;

                    // Phase 1: READ-ONLY snapshot of ALL 5 settings across all GPUs BEFORE calling any setter.
                    let mut planned_snap = AmdAdlxSessionSnapshot::default();
                    for idx in 0..count {
                        let mut gpu: *mut c_void = std::ptr::null_mut();
                        if ((*(*gpu_list).vtbl).at)(gpu_list, idx, &mut gpu) != 0 || gpu.is_null() {
                            continue;
                        }
                        let mut gsnap = AmdAdlxGpuSnapshot {
                            gpu_index: idx,
                            ..Default::default()
                        };
                        let mut needs_change = false;

                        if low_latency {
                            let mut al: *mut IAdlx3dAntiLag = std::ptr::null_mut();
                            if ((*(*svc).vtbl).get_anti_lag)(svc, gpu, &mut al) == 0 && !al.is_null() {
                                let mut sup = 0u8;
                                let mut en = 0u8;
                                if ((*(*al).vtbl).is_supported)(al, &mut sup) == 0
                                    && sup != 0
                                    && ((*(*al).vtbl).is_enabled)(al, &mut en) == 0
                                    && en == 0
                                {
                                    gsnap.anti_lag_enabled = Some(false);
                                    needs_change = true;
                                }
                                ((*(*al).vtbl).release)(al);
                            }
                        }

                        if max_perf {
                            let mut ch: *mut IAdlx3dChill = std::ptr::null_mut();
                            if ((*(*svc).vtbl).get_chill)(svc, gpu, &mut ch) == 0 && !ch.is_null() {
                                let mut sup = 0u8;
                                let mut en = 0u8;
                                if ((*(*ch).vtbl).is_supported)(ch, &mut sup) == 0
                                    && sup != 0
                                    && ((*(*ch).vtbl).is_enabled)(ch, &mut en) == 0
                                    && en != 0
                                {
                                    gsnap.chill_enabled = Some(true);
                                    needs_change = true;
                                }
                                ((*(*ch).vtbl).release)(ch);
                            }
                        }

                        if bypass_vsync {
                            let mut vs: *mut IAdlx3dWaitForVerticalRefresh = std::ptr::null_mut();
                            if ((*(*svc).vtbl).get_wait_for_vertical_refresh)(svc, gpu, &mut vs) == 0
                                && !vs.is_null()
                            {
                                let mut sup = 0u8;
                                let mut mode = -1i32;
                                if ((*(*vs).vtbl).is_supported)(vs, &mut sup) == 0
                                    && sup != 0
                                    && ((*(*vs).vtbl).get_mode)(vs, &mut mode) == 0
                                    && mode != WFVR_ALWAYS_OFF
                                {
                                    gsnap.vsync_mode = Some(mode);
                                    needs_change = true;
                                }
                                ((*(*vs).vtbl).release)(vs);
                            }
                        }

                        if bypass_vsync {
                            let mut frtc: *mut IAdlx3dFrtc = std::ptr::null_mut();
                            if ((*(*svc).vtbl).get_frame_rate_target_control)(svc, gpu, &mut frtc) == 0
                                && !frtc.is_null()
                            {
                                let mut sup = 0u8;
                                let mut en = 0u8;
                                let mut cur_fps = 0i32;
                                if ((*(*frtc).vtbl).is_supported)(frtc, &mut sup) == 0
                                    && sup != 0
                                    && ((*(*frtc).vtbl).is_enabled)(frtc, &mut en) == 0
                                    && en != 0
                                    && ((*(*frtc).vtbl).get_fps)(frtc, &mut cur_fps) == 0
                                    && cur_fps > 0
                                    && cur_fps < effective_target
                                {
                                    gsnap.frtc_enabled = Some(true);
                                    gsnap.frtc_fps = Some(cur_fps);
                                    needs_change = true;
                                }
                                ((*(*frtc).vtbl).release)(frtc);
                            }
                        }

                        if disable_enhanced_sync {
                            let mut es: *mut IAdlx3dEnhancedSync = std::ptr::null_mut();
                            if ((*(*svc).vtbl).get_enhanced_sync)(svc, gpu, &mut es) == 0
                                && !es.is_null()
                            {
                                let mut sup = 0u8;
                                let mut en = 0u8;
                                if ((*(*es).vtbl).is_supported)(es, &mut sup) == 0
                                    && sup != 0
                                    && ((*(*es).vtbl).is_enabled)(es, &mut en) == 0
                                    && en != 0
                                {
                                    gsnap.enhanced_sync_enabled = Some(true);
                                    needs_change = true;
                                }
                                ((*(*es).vtbl).release)(es);
                            }
                        }

                        if needs_change {
                            planned_snap.gpus.push(gsnap);
                        }
                        release_iface(gpu);
                    }

                    if planned_snap.gpus.is_empty() {
                        return AmdAdlxSessionSnapshot::default();
                    }

                    // Phase 2: Crash-safe pre-commit of the full read snapshot BEFORE calling any setter.
                    pre_commit(&planned_snap);

                    // Phase 3: Apply planned mutations and record actually changed fields.
                    let mut applied_snap = AmdAdlxSessionSnapshot::default();
                    for planned in &planned_snap.gpus {
                        let mut gpu: *mut c_void = std::ptr::null_mut();
                        if ((*(*gpu_list).vtbl).at)(gpu_list, planned.gpu_index, &mut gpu) != 0
                            || gpu.is_null()
                        {
                            continue;
                        }
                        let mut actual = AmdAdlxGpuSnapshot {
                            gpu_index: planned.gpu_index,
                            ..Default::default()
                        };
                        let mut changed_any = false;

                        if let Some(orig_al) = planned.anti_lag_enabled {
                            let mut al: *mut IAdlx3dAntiLag = std::ptr::null_mut();
                            if ((*(*svc).vtbl).get_anti_lag)(svc, gpu, &mut al) == 0 && !al.is_null() {
                                if ((*(*al).vtbl).set_enabled)(al, 1) == 0 {
                                    actual.anti_lag_enabled = Some(orig_al);
                                    changed_any = true;
                                }
                                ((*(*al).vtbl).release)(al);
                            }
                        }

                        if let Some(orig_chill) = planned.chill_enabled {
                            let mut ch: *mut IAdlx3dChill = std::ptr::null_mut();
                            if ((*(*svc).vtbl).get_chill)(svc, gpu, &mut ch) == 0 && !ch.is_null() {
                                if ((*(*ch).vtbl).set_enabled)(ch, 0) == 0 {
                                    actual.chill_enabled = Some(orig_chill);
                                    changed_any = true;
                                }
                                ((*(*ch).vtbl).release)(ch);
                            }
                        }

                        if let Some(orig_vsync) = planned.vsync_mode {
                            let mut vs: *mut IAdlx3dWaitForVerticalRefresh = std::ptr::null_mut();
                            if ((*(*svc).vtbl).get_wait_for_vertical_refresh)(svc, gpu, &mut vs) == 0
                                && !vs.is_null()
                            {
                                if ((*(*vs).vtbl).set_mode)(vs, WFVR_ALWAYS_OFF) == 0 {
                                    actual.vsync_mode = Some(orig_vsync);
                                    changed_any = true;
                                }
                                ((*(*vs).vtbl).release)(vs);
                            }
                        }

                        if let Some(orig_frtc) = planned.frtc_enabled {
                            let mut frtc: *mut IAdlx3dFrtc = std::ptr::null_mut();
                            if ((*(*svc).vtbl).get_frame_rate_target_control)(svc, gpu, &mut frtc) == 0
                                && !frtc.is_null()
                            {
                                if ((*(*frtc).vtbl).set_enabled)(frtc, 0) == 0 {
                                    actual.frtc_enabled = Some(orig_frtc);
                                    actual.frtc_fps = planned.frtc_fps;
                                    changed_any = true;
                                }
                                ((*(*frtc).vtbl).release)(frtc);
                            }
                        }

                        if let Some(orig_es) = planned.enhanced_sync_enabled {
                            let mut es: *mut IAdlx3dEnhancedSync = std::ptr::null_mut();
                            if ((*(*svc).vtbl).get_enhanced_sync)(svc, gpu, &mut es) == 0
                                && !es.is_null()
                            {
                                if ((*(*es).vtbl).set_enabled)(es, 0) == 0 {
                                    actual.enhanced_sync_enabled = Some(orig_es);
                                    changed_any = true;
                                }
                                ((*(*es).vtbl).release)(es);
                            }
                        }

                        if changed_any {
                            applied_snap.gpus.push(actual);
                        }
                        release_iface(gpu);
                    }
                    applied_snap
                })
                .filter(|s| !s.gpus.is_empty())
            }
        }

        pub fn restore_snapshot(snap: &AmdAdlxSessionSnapshot) {
            if snap.gpus.is_empty() {
                return;
            }
            unsafe {
                let _ = with_adlx_session(|gpu_list, svc| {
                    let count = ((*(*gpu_list).vtbl).size)(gpu_list);
                    for gsnap in &snap.gpus {
                        if gsnap.gpu_index >= count {
                            continue;
                        }
                        let mut gpu: *mut c_void = std::ptr::null_mut();
                        if ((*(*gpu_list).vtbl).at)(gpu_list, gsnap.gpu_index, &mut gpu) != 0
                            || gpu.is_null()
                        {
                            continue;
                        }
                        if let Some(prev_al) = gsnap.anti_lag_enabled {
                            let mut al: *mut IAdlx3dAntiLag = std::ptr::null_mut();
                            if ((*(*svc).vtbl).get_anti_lag)(svc, gpu, &mut al) == 0 && !al.is_null() {
                                let _ = ((*(*al).vtbl).set_enabled)(al, if prev_al { 1 } else { 0 });
                                ((*(*al).vtbl).release)(al);
                            }
                        }
                        if let Some(prev_chill) = gsnap.chill_enabled {
                            let mut ch: *mut IAdlx3dChill = std::ptr::null_mut();
                            if ((*(*svc).vtbl).get_chill)(svc, gpu, &mut ch) == 0 && !ch.is_null() {
                                let _ = ((*(*ch).vtbl).set_enabled)(ch, if prev_chill { 1 } else { 0 });
                                ((*(*ch).vtbl).release)(ch);
                            }
                        }
                        if let Some(prev_vsync) = gsnap.vsync_mode {
                            let mut vs: *mut IAdlx3dWaitForVerticalRefresh = std::ptr::null_mut();
                            if ((*(*svc).vtbl).get_wait_for_vertical_refresh)(svc, gpu, &mut vs) == 0
                                && !vs.is_null()
                            {
                                let _ = ((*(*vs).vtbl).set_mode)(vs, prev_vsync);
                                ((*(*vs).vtbl).release)(vs);
                            }
                        }
                        if let Some(prev_frtc) = gsnap.frtc_enabled {
                            let mut frtc: *mut IAdlx3dFrtc = std::ptr::null_mut();
                            if ((*(*svc).vtbl).get_frame_rate_target_control)(svc, gpu, &mut frtc) == 0
                                && !frtc.is_null()
                            {
                                if let Some(prev_fps) = gsnap.frtc_fps {
                                    let _ = ((*(*frtc).vtbl).set_fps)(frtc, prev_fps);
                                }
                                let _ = ((*(*frtc).vtbl).set_enabled)(frtc, if prev_frtc { 1 } else { 0 });
                                ((*(*frtc).vtbl).release)(frtc);
                            }
                        }
                        if let Some(prev_es) = gsnap.enhanced_sync_enabled {
                            let mut es: *mut IAdlx3dEnhancedSync = std::ptr::null_mut();
                            if ((*(*svc).vtbl).get_enhanced_sync)(svc, gpu, &mut es) == 0
                                && !es.is_null()
                            {
                                let _ = ((*(*es).vtbl).set_enabled)(es, if prev_es { 1 } else { 0 });
                                ((*(*es).vtbl).release)(es);
                            }
                        }
                        release_iface(gpu);
                    }
                });
            }
        }
    }

    /// RAII session guard for AMD ADLX global 3D tuning (auto-restores when last Roblox/Studio exits).
    pub struct AmdAdlxSessionGuard {
        active: bool,
    }

    impl AmdAdlxSessionGuard {
        pub fn enter(config: &AppConfig, max_monitor_hz: u32) -> Self {
            if super::is_gpu_driver_mock_active()
                || crate::launcher::process::is_test_safety_guard_active()
            {
                return Self { active: false };
            }
            let bypass_vsync = super::should_bypass_monitor_vsync(config.target_fps, max_monitor_hz);
            let low_latency_mode = config.effective_gpu_low_latency_mode();
            if !config.gpu_driver_max_perf_enabled
                && low_latency_mode == crate::config::GpuLowLatencyMode::Off
                && !bypass_vsync
            {
                return Self { active: false };
            }

            #[cfg(windows)]
            {
                let _lock = crate::config::ConfigFileLock::acquire();
                let mut state = AppState::load_raw();
                if state.saved_amd_adlx_snapshot.is_some() {
                    return Self { active: true };
                }
                let mut pre_committed = false;
                let applied = ffi::snapshot_and_apply_with_precommit(
                    config.target_fps,
                    bypass_vsync,
                    config.gpu_driver_max_perf_enabled,
                    low_latency_mode,
                    |planned| {
                        state.saved_amd_adlx_snapshot = Some(planned.clone());
                        let _ = state.save();
                        pre_committed = true;
                    },
                );
                if let Some(actual_snap) = applied {
                    if state.saved_amd_adlx_snapshot.as_ref() != Some(&actual_snap) {
                        state.saved_amd_adlx_snapshot = Some(actual_snap);
                        let _ = state.save();
                    }
                    return Self { active: true };
                } else if pre_committed {
                    // Roll back pre-committed snapshot when all ADLX setters failed
                    state.saved_amd_adlx_snapshot = None;
                    let _ = state.save();
                }
            }
            Self { active: false }
        }
    }

    impl Drop for AmdAdlxSessionGuard {
        fn drop(&mut self) {
            if self.active {
                recover_stale_amd_adlx_if_idle();
            }
        }
    }

    /// Restores the saved pre-session AMD Radeon global 3D snapshot once zero Roblox Player
    /// and zero Roblox Studio processes remain running (also heals stale snapshots after a crash).
    pub fn recover_stale_amd_adlx_if_idle() {
        if super::is_gpu_driver_mock_active()
            || crate::launcher::process::is_test_safety_guard_active()
        {
            return;
        }
        crate::launcher::process::invalidate_process_cache();
        let (player_pids, studio_pids) =
            crate::launcher::process::find_player_and_studio_pids_single_snapshot();
        let any_alive = !player_pids.is_empty() || !studio_pids.is_empty();
        if any_alive {
            return;
        }
        let _lock = crate::config::ConfigFileLock::acquire();
        let mut state = AppState::load_raw();
        if let Some(snap) = clear_amd_adlx_recovery_state_if_idle(&mut state, false) {
            #[cfg(windows)]
            ffi::restore_snapshot(&snap);
            let _ = state.save();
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
        // Without enforce_dgpu, must NOT invent GpuPreference=2 when user had no existing GpuPreference
        assert_eq!(
            build_directx_flip_pref_value(None),
            "SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;"
        );
        assert_eq!(
            build_directx_flip_pref_value(Some("SwapEffectUpgradeEnable=0;")),
            "SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;"
        );
        assert_eq!(
            build_directx_flip_pref_value(Some("AutoHDREnable=1;")),
            "SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;AutoHDREnable=1;"
        );
        assert_eq!(
            build_directx_flip_pref_value(Some(
                "GpuPreference=1;AutoHDREnable=1;SwapEffectUpgradeEnable=0;"
            )),
            "SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;GpuPreference=1;AutoHDREnable=1;"
        );

        // build_player_directx_gpu_pref_value with enforce_dgpu = false must NOT inject GpuPreference=2
        assert_eq!(
            build_player_directx_gpu_pref_value(None, true, false),
            "SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;"
        );
        assert_eq!(
            build_player_directx_gpu_pref_value(Some("AutoHDREnable=1;"), true, false),
            "SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;AutoHDREnable=1;"
        );
        // When enforce_dgpu = true, GpuPreference=2 IS injected
        assert_eq!(
            build_player_directx_gpu_pref_value(None, true, true),
            "SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;GpuPreference=2;"
        );
    }

    #[test]
    fn test_strip_directx_flip_model_tokens_preserves_autohdr_and_gpu_pref() {
        // Preserves user AutoHDREnable & GpuPreference while stripping only OxideStrap tokens
        assert_eq!(
            strip_directx_flip_model_tokens(
                "SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;GpuPreference=1;AutoHDREnable=1;"
            ),
            Some("GpuPreference=1;AutoHDREnable=1;".to_string())
        );
        assert_eq!(
            strip_directx_flip_model_tokens("SwapEffectUpgradeEnable=1;AutoHDREnable=1;"),
            Some("AutoHDREnable=1;".to_string())
        );
        // Deletes value cleanly (returns Some("")) only when no user tokens remain
        assert_eq!(
            strip_directx_flip_model_tokens("SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;"),
            Some(String::new())
        );
        // Untouched entries return None so registry is never unnecessarily rewritten
        assert_eq!(
            strip_directx_flip_model_tokens("GpuPreference=2;AutoHDREnable=1;"),
            None
        );
    }

    #[test]
    fn test_window_geometry_ribbon_short_buffers_never_panic() {
        // 104-byte and 105-byte buffers previously caused slice[74..106] OOB panic under `>= 104`
        assert!(!is_frameless_qt_window_geometry(&[0u8; 0]));
        assert!(!is_frameless_qt_window_geometry(&[0u8; 104]));
        assert!(!is_frameless_qt_window_geometry(&[0u8; 105]));

        // 106-byte buffer with equal 42..74 and 74..106 detects frameless Qt geometry cleanly
        let mut frameless = [0u8; 106];
        for i in 0..32 {
            frameless[42 + i] = (i as u8).wrapping_add(7);
            frameless[74 + i] = (i as u8).wrapping_add(7);
        }
        assert!(is_frameless_qt_window_geometry(&frameless));

        // Differing NormalGeometry vs FrameGeometry returns false (healthy framed window)
        frameless[82] ^= 0xFF;
        assert!(!is_frameless_qt_window_geometry(&frameless));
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

    #[test]
    fn test_build_studio_directx_gpu_pref_enforces_dgpu_without_swap_effect_upgrade() {
        assert_eq!(build_studio_directx_gpu_pref_value(None), "GpuPreference=2;");
        assert_eq!(
            build_studio_directx_gpu_pref_value(Some(
                "SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;GpuPreference=1;AutoHDREnable=1;"
            )),
            "GpuPreference=2;AutoHDREnable=1;"
        );
        let studio_pref = build_studio_directx_gpu_pref_value(Some("SwapEffectUpgradeEnable=1;"));
        assert!(!studio_pref.to_ascii_lowercase().contains("swapeffectupgradeenable"));
        assert!(!studio_pref.to_ascii_lowercase().contains("vrroptimizeenable"));
        assert!(studio_pref.contains("GpuPreference=2;"));
    }

    #[test]
    fn test_build_player_directx_gpu_pref_enforces_dgpu_at_all_fps_targets() {
        // Below monitor Hz (enable_flip_vrr = false) MUST still enforce GpuPreference=2 when enforce_dgpu=true
        assert_eq!(
            build_player_directx_gpu_pref_value(None, false, true),
            "GpuPreference=2;"
        );
        assert_eq!(
            build_player_directx_gpu_pref_value(Some("GpuPreference=1;AutoHDREnable=1;"), false, true),
            "GpuPreference=2;AutoHDREnable=1;"
        );
        // Above monitor Hz (enable_flip_vrr = true) enforces Flip + VRR + GpuPreference=2
        assert_eq!(
            build_player_directx_gpu_pref_value(Some("GpuPreference=0;AutoHDREnable=1;"), true, true),
            "SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;GpuPreference=2;AutoHDREnable=1;"
        );
    }

    #[test]
    fn test_intel_igcl_per_app_studio_flip_exclusion_and_abi() {
        assert!(intel_igcl_allows_flip_override_for_exe("RobloxPlayerBeta.exe"));
        assert!(intel_igcl_allows_flip_override_for_exe("robloxplayerbeta.exe"));
        assert!(!intel_igcl_allows_flip_override_for_exe("RobloxStudioBeta.exe"));
        assert!(!intel_igcl_allows_flip_override_for_exe("robloxstudiobeta.exe"));

        #[cfg(windows)]
        {
            assert_eq!(std::mem::size_of::<intel_igcl::CtlApplicationId>(), 16);
            assert_eq!(std::mem::size_of::<intel_igcl::CtlInitArgs>(), 36);
            assert_eq!(std::mem::size_of::<intel_igcl::CtlEnduranceGaming>(), 8);
            assert_eq!(std::mem::size_of::<intel_igcl::CtlProperty>(), 8);
            assert_eq!(nvapi_drs::PREFERRED_PSTATE_ID, 0x1057EB71);
            assert_eq!(nvapi_drs::PS_SHADERDISKCACHE_ID, 0x00198FFF);
            assert_eq!(nvapi_drs::PRERENDERLIMIT_ID, 0x007BA09E);
        }
    }

    #[test]
    fn test_amd_adlx_session_snapshot_roundtrip_and_crash_recovery() {
        let mut st = crate::config::AppState::default();
        let snap = crate::config::AmdAdlxSessionSnapshot {
            gpus: vec![crate::config::AmdAdlxGpuSnapshot {
                gpu_index: 0,
                anti_lag_enabled: Some(false),
                chill_enabled: Some(true),
                vsync_mode: Some(1),
                frtc_enabled: Some(true),
                frtc_fps: Some(144),
                enhanced_sync_enabled: Some(true),
            }],
        };
        st.saved_amd_adlx_snapshot = Some(snap.clone());

        // Must retain snapshot while any Roblox Player or Studio process is still alive
        assert!(amd_adlx::clear_amd_adlx_recovery_state_if_idle(&mut st, true).is_none());
        assert!(st.saved_amd_adlx_snapshot.is_some());

        // Once idle, pops exact snapshot for deterministic restoration
        let popped = amd_adlx::clear_amd_adlx_recovery_state_if_idle(&mut st, false).unwrap();
        assert_eq!(popped, snap);
        assert!(st.saved_amd_adlx_snapshot.is_none());
    }

    #[test]
    fn test_v040_nvapi_ultra_low_latency_and_intel_boost_fallback() {
        #[cfg(windows)]
        {
            assert_eq!(nvapi_drs::ULTRA_LOW_LATENCY_ENABLED_ID, 0x10835000);
            assert_eq!(nvapi_drs::ULTRA_LOW_LATENCY_CPL_STATE_ID, 0x0005F543);
            assert_eq!(nvapi_drs::OGL_CPL_PREFER_DXPRESENT_ID, 0x20D690F8);
            assert_eq!(nvapi_drs::OGL_CPL_PREFER_DXPRESENT_PREFER_ENABLED, 0x00000001);
            assert_eq!(nvapi_drs::ID_DRS_GET_SETTING_EX, 0xEA99498D);

            let mut vk_cfg = crate::config::AppConfig::default();
            vk_cfg.rendering_api = crate::config::RenderingApi::Vulkan;
            vk_cfg.vulkan_dxgi_layered_present = true;
            vk_cfg.set_gpu_low_latency_mode(GpuLowLatencyMode::Ultra);
            let p_vk = GpuTuningPolicy::from_config(&vk_cfg);
            assert!(p_vk.vulkan_dxgi_layered_present);

            vk_cfg.rendering_api = crate::config::RenderingApi::Direct3D11;
            let p_dx = GpuTuningPolicy::from_config(&vk_cfg);
            assert!(!p_dx.vulkan_dxgi_layered_present);
            assert_ne!(p_vk.sig_tag(), p_dx.sig_tag());
            assert_eq!(nvapi_drs::ID_DRS_SET_SETTING_EX, 0x8A2CF5F5);
            assert_eq!(nvapi_drs::ID_DRS_DELETE_PROFILE_SETTING_EX, 0xD20D29DF);
            assert_eq!(
                nvapi_drs::nvapi_low_latency_dword_plan(GpuLowLatencyMode::Off),
                (false, 0, 0)
            );
            assert_eq!(
                nvapi_drs::nvapi_low_latency_dword_plan(GpuLowLatencyMode::On),
                (true, 1, 1)
            );
            assert_eq!(
                nvapi_drs::nvapi_low_latency_dword_plan(GpuLowLatencyMode::Ultra),
                (true, 1, 2)
            );

            // Intel IGCL: Ultra prefers Boost (2) when bit 2 is supported, falls back to On (1) otherwise
            let mask_all = (1u64 << 0) | (1u64 << 1) | (1u64 << 2);
            let mask_no_boost = (1u64 << 0) | (1u64 << 1);
            assert_eq!(
                intel_igcl::select_intel_igcl_low_latency_value(GpuLowLatencyMode::Ultra, mask_all),
                Some(2)
            );
            assert_eq!(
                intel_igcl::select_intel_igcl_low_latency_value(GpuLowLatencyMode::Ultra, mask_no_boost),
                Some(1)
            );
            assert_eq!(
                intel_igcl::select_intel_igcl_low_latency_value(GpuLowLatencyMode::On, mask_all),
                Some(1)
            );
            assert_eq!(
                intel_igcl::select_intel_igcl_low_latency_value(GpuLowLatencyMode::Off, mask_all),
                Some(0)
            );
        }
    }

    #[test]
    fn test_strip_disable_fso_layer_token_preserves_unrelated_flags() {
        assert_eq!(
            strip_disable_fso_layer_token("~ DISABLEDXMAXIMIZEDWINDOWEDMODE"),
            Some(String::new())
        );
        assert_eq!(
            strip_disable_fso_layer_token("DISABLEDXMAXIMIZEDWINDOWEDMODE"),
            Some(String::new())
        );
        assert_eq!(
            strip_disable_fso_layer_token("~ HIGHDPIAWARE DISABLEDXMAXIMIZEDWINDOWEDMODE"),
            Some("~ HIGHDPIAWARE".to_string())
        );
        assert_eq!(
            strip_disable_fso_layer_token("~ disableDXmaximizedWindowedMode RUNASADMIN"),
            Some("~ RUNASADMIN".to_string())
        );
        assert_eq!(strip_disable_fso_layer_token("~ HIGHDPIAWARE"), None);
        assert_eq!(strip_disable_fso_layer_token(""), None);
    }

    #[test]
    fn test_unconditional_player_vrr_flip_model_and_studio_isolation() {
        // Player gets Flip-Model + VRR unconditionally even for VRR -3.5% caps below monitor Hz (e.g. 173 FPS on 180 Hz)
        assert!(!should_bypass_monitor_vsync(173, 180));
        assert!(should_enable_directx_flip_vrr(false));
        let player_vrr = build_player_directx_gpu_pref_value(
            Some("AutoHDREnable=1;"),
            should_enable_directx_flip_vrr(false),
            true,
        );
        assert_eq!(
            player_vrr,
            "SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;GpuPreference=2;AutoHDREnable=1;"
        );

        // Studio strictly disables Flip-Model + VRR and strips stale tokens to protect Qt6 WS_CAPTION titlebars
        assert!(!should_enable_directx_flip_vrr(true));
        let studio_val = build_studio_directx_gpu_pref_value(Some(
            "SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;GpuPreference=1;",
        ));
        assert_eq!(studio_val, "GpuPreference=2;");
        assert!(!studio_val.to_ascii_lowercase().contains("swapeffectupgradeenable"));
        assert!(!studio_val.to_ascii_lowercase().contains("vrroptimizeenable"));

        // NVAPI VSync Force-Off, Low Latency & Vulkan-DXPresent are strictly Player/UWP only (actively scrubbed on Studio)
        assert!(nvapi_allows_vsync_and_dxpresent_for_exe("RobloxPlayerBeta.exe"));
        assert!(nvapi_allows_vsync_and_dxpresent_for_exe("Windows10Universal.exe"));
        assert!(!nvapi_allows_vsync_and_dxpresent_for_exe("RobloxStudioBeta.exe"));
        assert!(!nvapi_allows_vsync_and_dxpresent_for_exe("robloxstudiobeta.exe"));

        #[cfg(windows)]
        {
            let full_policy = GpuTuningPolicy {
                max_perf: true,
                low_latency_mode: crate::config::GpuLowLatencyMode::Ultra,
                enforce_dgpu: true,
                clean_fso_compat: true,
                vulkan_dxgi_layered_present: true,
            };
            let player_plan = nvapi_drs::nvapi_dword_overrides_for_exe("RobloxPlayerBeta.exe", full_policy);
            assert!(player_plan.iter().all(|&(_, enable, _)| enable));

            let studio_plan = nvapi_drs::nvapi_dword_overrides_for_exe("RobloxStudioBeta.exe", full_policy);
            let enabled_for = |id: u32| {
                studio_plan
                    .iter()
                    .find(|&&(sid, _, _)| sid == id)
                    .map(|&(_, en, _)| en)
                    .unwrap()
            };
            assert!(enabled_for(nvapi_drs::PREFERRED_PSTATE_ID));
            assert!(enabled_for(nvapi_drs::PS_SHADERDISKCACHE_ID));
            assert!(!enabled_for(nvapi_drs::PRERENDERLIMIT_ID));
            assert!(!enabled_for(nvapi_drs::ULTRA_LOW_LATENCY_ENABLED_ID));
            assert!(!enabled_for(nvapi_drs::ULTRA_LOW_LATENCY_CPL_STATE_ID));
            assert!(!enabled_for(nvapi_drs::OGL_CPL_PREFER_DXPRESENT_ID));
        }
    }

    #[test]
    fn test_gpu_sync_cache_signature_persistence_and_force_population() {
        let _proc = crate::launcher::process::ProcessTestGuard::acquire();
        set_gpu_driver_test_mode(true);
        let cfg = crate::config::AppConfig::default();
        let policy = GpuTuningPolicy::from_config(&cfg);
        let now = 1_700_000_000u64;

        // Recording cache populates cached_gpu_sync_sig + cached_gpu_sync_at (never wipes them)
        let mut st = crate::config::AppState::default();
        assert!(record_gpu_sync_cache(&mut st, 240, 180, policy, now));
        assert_eq!(
            st.cached_gpu_sync_sig.as_deref(),
            Some(compute_gpu_sync_sig(240, 180, policy).as_str())
        );
        assert!(st.cached_gpu_sync_sig.as_deref().unwrap().starts_with("gpu_v6|240|180|"));
        assert_eq!(st.cached_gpu_sync_at, now);

        // Fresh within 12h TTL; misses on changed FPS, changed policy, or expired TTL
        assert!(is_gpu_sync_cache_fresh(&st, 240, 180, policy, now + 60));
        assert!(!is_gpu_sync_cache_fresh(&st, 144, 180, policy, now + 60));
        assert!(!is_gpu_sync_cache_fresh(
            &st,
            240,
            180,
            policy,
            now + GPU_SYNC_CACHE_TTL_SECS
        ));

        // Force sync repopulates the in-process cache so follow-up config-scoped sync hits immediately
        let rep_force = sync_gpu_presentation_force_with_policy(240, policy);
        assert!(rep_force.isolated_mock);
        let rep_cached = sync_gpu_presentation_for_fps_with_config(240, &cfg);
        assert_eq!(rep_cached.target_fps, 240);
        assert_eq!(rep_cached.max_monitor_hz, rep_force.max_monitor_hz);
        assert_eq!(rep_cached.bypass_monitor_vsync, rep_force.bypass_monitor_vsync);
    }

    #[test]
    fn test_target_scoped_gpu_sync_sig_and_dirty_gated_short_circuit() {
        let _proc = crate::launcher::process::ProcessTestGuard::acquire();
        set_gpu_driver_test_mode(true);
        let cfg = crate::config::AppConfig::default();
        let policy = GpuTuningPolicy::from_config(&cfg);
        let max_hz = DisplayManager::get_max_refresh_rate().max(60);
        let now = current_unix_secs();

        let exe_v1 = std::path::Path::new(r"C:\Users\Test\AppData\Local\Roblox\Versions\version-111\RobloxPlayerBeta.exe");
        let exe_v1_mixed = std::path::Path::new("c:/users/test/appdata/local/roblox/versions/version-111/robloxplayerbeta.exe");
        let exe_v2 = std::path::Path::new(r"C:\Users\Test\AppData\Local\Roblox\Versions\version-222\RobloxPlayerBeta.exe");
        let exe_studio = std::path::Path::new(r"C:\Users\Test\AppData\Local\Roblox\Versions\version-333\RobloxStudioBeta.exe");

        // Canonicalization: slashes and ASCII casing normalize identically
        assert_eq!(
            compute_gpu_sync_sig_for_target(240, max_hz, policy, exe_v1),
            compute_gpu_sync_sig_for_target(240, max_hz, policy, exe_v1_mixed)
        );
        assert_ne!(
            compute_gpu_sync_sig_for_target(240, max_hz, policy, exe_v1),
            compute_gpu_sync_sig_for_target(240, max_hz, policy, exe_v2)
        );
        assert_ne!(
            compute_gpu_sync_sig_for_target(240, max_hz, policy, exe_v1),
            compute_gpu_sync_sig_for_target(240, max_hz, policy, exe_studio)
        );

        let mut st = crate::config::AppState::default();
        assert!(record_gpu_sync_cache_for_target(&mut st, 240, max_hz, policy, exe_v1, now));
        assert!(is_gpu_sync_cache_fresh_for_target(&st, 240, max_hz, policy, exe_v1_mixed, now + 60));
        assert!(
            !is_gpu_sync_cache_fresh(&st, 240, max_hz, policy, now + 60),
            "Target-scoped cache signature must not falsely satisfy global sync"
        );
        assert!(!is_gpu_sync_cache_fresh_for_target(&st, 240, max_hz, policy, exe_v2, now + 60));
        assert!(!is_gpu_sync_cache_fresh_for_target(&st, 240, max_hz, policy, exe_studio, now + 60));
        assert!(!is_gpu_sync_cache_fresh_for_target(
            &st,
            240,
            max_hz,
            policy,
            exe_v1,
            now + GPU_SYNC_CACHE_TTL_SECS
        ));

        // Clear mock report store; a fresh exact state hit MUST short-circuit without running full sync!
        if let Ok(mut m) = mock_report_store().lock() {
            *m = None;
        }
        let hit = sync_gpu_presentation_for_target_with_policy_and_state(
            240,
            exe_v1_mixed,
            false,
            policy,
            Some(&st),
        );
        assert_eq!(hit.target_fps, 240);
        assert_eq!(hit.directx_entries_updated, 0);
        assert!(
            get_last_mock_sync_report().is_none(),
            "Fresh target-scoped cache hit must short-circuit before full sync / registry work"
        );

        // Switching to a new Roblox version exe_v2 MUST miss and run full sync!
        let miss_v2 = sync_gpu_presentation_for_target_with_policy_and_state(
            240,
            exe_v2,
            false,
            policy,
            Some(&st),
        );
        assert_eq!(miss_v2.target_fps, 240);
        assert!(
            get_last_mock_sync_report().is_some(),
            "New target_exe must miss cache and invoke full sync"
        );

        // Legacy wrapper delegates cleanly to _and_state(..., None)
        if let Ok(mut m) = mock_report_store().lock() {
            *m = None;
        }
        let delegated = sync_gpu_presentation_for_target_with_policy(360, exe_studio, true, policy);
        assert_eq!(delegated.target_fps, 360);
        assert!(get_last_mock_sync_report().is_some());
    }
}
