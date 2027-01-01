use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::{AppConfig, AppState};
use crate::fastflags::manager::FastFlagManager;
use crate::launcher::protocol::LaunchParams;
use crate::launcher::updater::RobloxUpdater;
use crate::mods::asset_manager::AssetModManager;

pub struct FastLaunchEngine;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageState {
    Pending,
    Active,
    Done,
    Warned,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchUpdateCheckOutcome {
    /// Local installation is already at the latest version, or remote check timed out while local exists.
    UpToDate,
    /// A newer Roblox Player or Studio version is available on Roblox CDN.
    UpdateAvailable {
        current_version: String,
        latest_version: String,
        channel: String,
    },
    /// No local installation exists yet; Splash should install directly and then launch.
    MissingLocal {
        latest_version: Option<String>,
        channel: String,
    },
    /// Pre-launch update prompt intentionally skipped (auto-update off, pinned build, or OAuth callback).
    Skipped,
}

/// Pure deterministic launch-time update decision helper (unit-testable with zero network I/O).
pub fn evaluate_launch_update_decision(
    is_studio_auth: bool,
    auto_update_enabled: bool,
    is_pinned: bool,
    local_version: Option<&str>,
    remote_version: Option<&str>,
    channel: &str,
) -> LaunchUpdateCheckOutcome {
    if is_studio_auth {
        return LaunchUpdateCheckOutcome::Skipped;
    }
    let local = local_version.map(str::trim).filter(|s| !s.is_empty());
    let remote = remote_version.map(str::trim).filter(|s| !s.is_empty());

    if local.is_none() {
        return LaunchUpdateCheckOutcome::MissingLocal {
            latest_version: remote.map(str::to_string),
            channel: channel.to_string(),
        };
    }

    if !auto_update_enabled || is_pinned {
        return LaunchUpdateCheckOutcome::Skipped;
    }

    let local_ver = local.unwrap();
    match remote {
        Some(latest_ver) if !latest_ver.eq_ignore_ascii_case(local_ver) => {
            LaunchUpdateCheckOutcome::UpdateAvailable {
                current_version: local_ver.to_string(),
                latest_version: latest_ver.to_string(),
                channel: channel.to_string(),
            }
        }
        _ => LaunchUpdateCheckOutcome::UpToDate,
    }
}

pub const LAUNCH_UPDATE_TTL_SECS: u64 = 600;
/// Short 90-second fresh-check TTL when Player auto-update is enabled so freshly released Roblox
/// updates are caught promptly on website Play without adding latency to back-to-back rejoins.
pub const LAUNCH_AUTO_UPDATE_TTL_SECS: u64 = 90;

/// Result of pre-launch local asset/flag/GPU preparation executed in parallel with a live CDN update check.
#[derive(Debug, Clone)]
pub struct PreflightPrepOutcome {
    pub version_dir: std::path::PathBuf,
    pub stage1_warn: bool,
    pub stage2_warn: bool,
    /// Pre-wrapped local Studio file result `(launch_path, was_wrapped, model_name, root_instance_count)`
    /// computed in parallel with Studio Stage 1 & Stage 2 during preflight.
    pub wrapped_local_place_file: Option<Result<(String, bool, String, usize), String>>,
    /// Active non-blocking page-cache warmer started as soon as `version_dir` was resolved.
    pub warm_handle: Option<crate::launcher::load_accelerator::WarmHandle>,
}

/// Returns `true` when `state` confirms `local_version` on `channel` was already verified
/// up-to-date within `ttl_secs`.
pub fn is_player_update_check_fresh_within(
    state: &AppState,
    local_version: &str,
    channel: &str,
    now_secs: u64,
    ttl_secs: u64,
) -> bool {
    let target_channel = RobloxUpdater::normalize_channel_name(channel);
    let cached_channel = state
        .cached_version_channel
        .as_deref()
        .map(RobloxUpdater::normalize_channel_name)
        .unwrap_or_else(|| "LIVE".to_string());
    state.last_version_check > 0
        && now_secs >= state.last_version_check
        && (now_secs - state.last_version_check) < ttl_secs
        && cached_channel.eq_ignore_ascii_case(&target_channel)
        && state
            .cached_version_guid
            .as_deref()
            .map_or(false, |cached| cached.eq_ignore_ascii_case(local_version))
}

/// Returns `true` when `state` confirms Studio `local_version` was already verified up-to-date
/// within `ttl_secs`.
pub fn is_studio_update_check_fresh_within(
    state: &AppState,
    local_version: &str,
    now_secs: u64,
    ttl_secs: u64,
) -> bool {
    state.last_studio_version_check > 0
        && now_secs >= state.last_studio_version_check
        && (now_secs - state.last_studio_version_check) < ttl_secs
        && state
            .cached_studio_version
            .as_deref()
            .map_or(false, |cached| cached.eq_ignore_ascii_case(local_version))
}

/// Persists a verified `UpToDate` CDN check timestamp for Player (with deployment channel)
/// or Studio using fast atomic non-fsync cache persistence (`save_cache_fast`).
pub fn record_deferred_update_check_timestamp_for_channel(
    is_studio: bool,
    local_ver: &str,
    channel: &str,
    now_secs: u64,
) {
    let _lock = crate::config::ConfigFileLock::acquire();
    let mut state = AppState::load_raw();
    if is_studio {
        state.cached_studio_version = Some(local_ver.to_string());
        state.last_studio_version_check = now_secs;
    } else {
        state.cached_version_guid = Some(local_ver.to_string());
        state.cached_version_channel = Some(RobloxUpdater::normalize_channel_name(channel));
        state.last_version_check = now_secs;
    }
    let _ = state.save_cache_fast();
}

/// Persists a verified `UpToDate` CDN check timestamp for Player or Studio using fast atomic
/// non-fsync cache persistence (`save_cache_fast`).
#[allow(dead_code)]
pub fn record_deferred_update_check_timestamp(is_studio: bool, local_ver: &str, now_secs: u64) {
    record_deferred_update_check_timestamp_for_channel(is_studio, local_ver, "LIVE", now_secs);
}

/// Returns `true` when `state` confirms `local_version` was already verified up-to-date
/// within the 10-minute launch update TTL window.
#[allow(dead_code)]
pub fn is_player_update_check_fresh(
    state: &AppState,
    local_version: &str,
    now_secs: u64,
) -> bool {
    is_player_update_check_fresh_within(state, local_version, "LIVE", now_secs, LAUNCH_UPDATE_TTL_SECS)
}

/// Cross-process RAII mutex serializing Stage 1 + Stage 2 launch preparation mutations
/// (`FastFlags`, `AssetModManager`, `.oxidestrap_vanilla_backup`, and `GlobalBasicSettings_13*.xml`)
/// so simultaneous double-clicks on Play/Edit never corrupt shared version directories.
struct LaunchPrepLock {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
    #[cfg(not(windows))]
    _guard: std::sync::MutexGuard<'static, ()>,
}

#[cfg(not(windows))]
static LAUNCH_PREP_LOCAL_PLAYER_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[cfg(not(windows))]
static LAUNCH_PREP_LOCAL_STUDIO_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn acquire_launch_prep_lock(is_studio: bool) -> Option<LaunchPrepLock> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};

        let name = if is_studio {
            "Local\\OxideStrap_LaunchPrep_Studio\0"
        } else {
            "Local\\OxideStrap_LaunchPrep_Player\0"
        };
        let wide: Vec<u16> = name.encode_utf16().collect();
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, wide.as_ptr());
            if handle.is_null() {
                return None;
            }
            let res = WaitForSingleObject(handle, 5_000);
            // 0 = WAIT_OBJECT_0, 0x80 = WAIT_ABANDONED
            if res == 0 || res == 0x80 {
                Some(LaunchPrepLock { handle })
            } else {
                CloseHandle(handle);
                None
            }
        }
    }
    #[cfg(not(windows))]
    {
        let m = if is_studio {
            &LAUNCH_PREP_LOCAL_STUDIO_LOCK
        } else {
            &LAUNCH_PREP_LOCAL_PLAYER_LOCK
        };
        Some(LaunchPrepLock {
            _guard: m.lock().unwrap_or_else(|e| e.into_inner()),
        })
    }
}

impl Drop for LaunchPrepLock {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Threading::ReleaseMutex;
            unsafe {
                if !self.handle.is_null() {
                    let _ = ReleaseMutex(self.handle);
                    CloseHandle(self.handle);
                }
            }
        }
    }
}

const NORMAL_PRIORITY_CLASS_FLAG: u32 = 0x0000_0020;
const ABOVE_NORMAL_PRIORITY_CLASS_FLAG: u32 = 0x0000_8000;
const HIGH_PRIORITY_CLASS_FLAG: u32 = 0x0000_0080;
const CREATE_NEW_PROCESS_GROUP_FLAG: u32 = 0x0000_0200;
const CREATE_DEFAULT_ERROR_MODE_FLAG: u32 = 0x0400_0000;
pub const STARTUP_PRIORITY_BURST_MIN_THREADS: usize = 6;

/// Computes the explicit Win32 `CreateProcess` priority creation flag so Roblox Player/Studio
/// never inherits `BELOW_NORMAL_PRIORITY_CLASS` or EcoQoS from a background/tray launcher.
#[allow(dead_code)]
pub(crate) fn compute_spawn_priority_creation_flags(config: &AppConfig, safe_mode: bool) -> u32 {
    if config.high_priority_process && !safe_mode {
        ABOVE_NORMAL_PRIORITY_CLASS_FLAG
    } else {
        NORMAL_PRIORITY_CLASS_FLAG
    }
}

/// Computes explicit Win32 `CreateProcess` creation flags plus whether a bounded startup
/// `HIGH_PRIORITY_CLASS` burst was armed (requires `>= 6` logical threads and non-Safe-Mode).
pub(crate) fn compute_spawn_creation_flags_with_threads(
    config: &AppConfig,
    safe_mode: bool,
    logical_threads: usize,
) -> (u32, bool) {
    let base = CREATE_NEW_PROCESS_GROUP_FLAG | CREATE_DEFAULT_ERROR_MODE_FLAG;
    if config.high_priority_process && !safe_mode {
        if logical_threads >= STARTUP_PRIORITY_BURST_MIN_THREADS {
            (base | HIGH_PRIORITY_CLASS_FLAG, true)
        } else {
            (base | ABOVE_NORMAL_PRIORITY_CLASS_FLAG, false)
        }
    } else {
        (base | NORMAL_PRIORITY_CLASS_FLAG, false)
    }
}

#[cfg(windows)]
fn apply_spawn_priority_flags(cmd: &mut Command, config: &AppConfig, safe_mode: bool) -> bool {
    use std::os::windows::process::CommandExt;
    let (flags, startup_burst_active) = compute_spawn_creation_flags_with_threads(
        config,
        safe_mode,
        crate::launcher::perf_runtime::logical_processor_count(),
    );
    cmd.creation_flags(flags);
    startup_burst_active
}

#[cfg(not(windows))]
fn apply_spawn_priority_flags(_cmd: &mut Command, _config: &AppConfig, _safe_mode: bool) -> bool {
    false
}

/// Cancels an active non-blocking standby page-cache warmer immediately on drop or explicit stop
/// so Roblox/Studio never competes with our warmer once spawned or on early error return.
struct CancelWarmOnDrop(Option<crate::launcher::load_accelerator::WarmHandle>);

impl CancelWarmOnDrop {
    fn cancel_now(&mut self) {
        if let Some(h) = self.0.take() {
            h.cancel();
        }
    }
}

impl Drop for CancelWarmOnDrop {
    fn drop(&mut self) {
        self.cancel_now();
    }
}

fn spawn_auto_clean_on_launch_if_enabled(params: &LaunchParams, config: &AppConfig) {
    if params.safe_mode || !config.auto_clean_on_launch {
        return;
    }
    if cfg!(test) || crate::launcher::gpu_driver::is_test_harness_active() {
        let _ = crate::launcher::cleaner::RobloxCleaner::run_auto_clean_on_launch(None, config);
    } else {
        let cfg_clone = config.clone();
        let _ = thread::Builder::new()
            .name("oxidestrap-auto-clean".to_string())
            .spawn(move || {
                let _ = crate::launcher::cleaner::RobloxCleaner::run_auto_clean_on_launch_preserve_asset_cache(
                    None,
                    &cfg_clone,
                );
            });
    }
}

#[allow(dead_code)]
pub struct LaunchResult {
    pub success: bool,
    pub version_hash: String,
    pub message: String,
    pub child_pid: Option<u32>,
}

impl FastLaunchEngine {
    fn prepare_optimistic_launch_version_dir_with_state(
        version_path: &Path,
        params: &LaunchParams,
        config: &AppConfig,
        preloaded_state: Option<&AppState>,
    ) {
        let _prep_lock = acquire_launch_prep_lock(false);
        spawn_auto_clean_on_launch_if_enabled(params, config);
        if !params.safe_mode {
            crate::launcher::process::set_multi_instance_enabled(config.multi_instance_enabled);
        }
        let _ = crate::launcher::perf_runtime::detect_cpu_topology();
        if params.safe_mode {
            let _ = crate::launcher::process::configure_crash_handler(version_path, false);
            let _ = FastFlagManager::clear_version_flags_for_safe_mode(version_path, false, config);
            let _ = RobloxUpdater::ensure_app_settings_xml(version_path);
            let _ = AssetModManager::strip_mods_for_safe_mode(version_path);
        } else {
            let _ = crate::launcher::process::configure_crash_handler(
                version_path,
                config.disable_crash_handler,
            );
            let _ = FastFlagManager::apply_to_version_with_state(
                version_path,
                config,
                preloaded_state,
                true,
            );
            let _ = RobloxUpdater::ensure_app_settings_xml(version_path);

            // Apply asset mods (sound and font themes, or restore defaults) BEFORE spawning Roblox so they take effect on launch
            let _ = AssetModManager::apply_mods(version_path, config);

            // Synchronize native Player XML FramerateCap & dirty-gated per-app GPU VSync/DirectX flip-model BEFORE spawning Roblox
            let player_exe = version_path.join("RobloxPlayerBeta.exe");
            let gpu_policy = crate::launcher::gpu_driver::GpuTuningPolicy::from_config(config);
            let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_target_with_policy_and_state(
                config.target_fps,
                &player_exe,
                false,
                gpu_policy,
                preloaded_state,
            );
            if !cfg!(test) && !crate::launcher::gpu_driver::is_test_harness_active() {
                crate::launcher::perf_runtime::engage_prelaunch_power_and_game_mode(config);
            }
            if let Some(profile) = config
                .active_network_boost
                .as_deref()
                .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key)
            {
                let _ = FastFlagManager::apply_engine_xml_boost_profile_for_target_xml_only(
                    config.target_fps,
                    Some(profile),
                    false,
                );
            } else {
                let _ = FastFlagManager::update_global_basic_settings_for_target_xml_only(
                    config.target_fps,
                    false,
                );
            }
        }
    }

    /// Applies or strips version-directory FastFlags, mods, crash handler, GPU overrides, and XML settings
    /// for optimistic launch, honoring `params.safe_mode` without mutating user config or `mods/`.
    #[allow(dead_code)]
    pub fn prepare_optimistic_launch_version_dir(
        version_path: &Path,
        params: &LaunchParams,
        config: &AppConfig,
    ) {
        Self::prepare_optimistic_launch_version_dir_with_state(version_path, params, config, None);
    }

    /// Ultra-fast sub-5ms optimistic launch.
    /// Directly executes Roblox without opening splash window or running filesystem scans.
    #[allow(dead_code)]
    pub fn try_optimistic_launch(
        params: &LaunchParams,
        config: &AppConfig,
    ) -> Result<LaunchResult, String> {
        crate::launcher::load_accelerator::spawn_dns_prewarm(false);
        let preloaded_state = AppState::load_raw();

        // 1. Instant cached or pinned Player path resolution
        let (version_name, version_path) =
            RobloxUpdater::resolve_player_version_for_launch_with_state(config, &preloaded_state)
                .ok_or_else(|| {
                    "No cached or pinned local Roblox Player version found".to_string()
                })?;

        let player_exe = version_path.join("RobloxPlayerBeta.exe");
        if !player_exe.is_file() {
            return Err(format!("Roblox executable not found at {:?}", player_exe));
        }

        let mut warm_guard = CancelWarmOnDrop(Some(
            crate::launcher::load_accelerator::spawn_target_binary_prefetch(
                crate::launcher::load_accelerator::player_warm_paths(
                    &version_path,
                    config.rendering_api.clone(),
                ),
            ),
        ));

        // 2. Pre-inject FastFlags (or strip in Safe Mode), guarantee AppSettings.xml, and configure mods/GPU/XML
        Self::prepare_optimistic_launch_version_dir_with_state(
            &version_path,
            params,
            config,
            Some(&preloaded_state),
        );

        // 3. Spawn process cleanly with Instruction-0 priority class when enabled
        let exec_args = params.to_exec_args();
        let mut cmd = Command::new(&player_exe);
        cmd.args(&exec_args);
        cmd.current_dir(&version_path);
        cmd.stdin(std::process::Stdio::null());
        cmd.stdout(std::process::Stdio::null());
        cmd.stderr(std::process::Stdio::null());
        let startup_burst_active = apply_spawn_priority_flags(&mut cmd, config, params.safe_mode);

        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                if !params.safe_mode {
                    crate::launcher::perf_runtime::recover_stale_power_mode_if_idle();
                    crate::launcher::perf_runtime::recover_stale_game_mode_if_idle();
                }
                return Err(format!("Failed to spawn Roblox process: {}", e));
            }
        };
        warm_guard.cancel_now();

        crate::launcher::process::invalidate_process_cache();

        let pid = child.id();
        if params.safe_mode {
            crate::launcher::process::apply_process_qos(pid, false);
        } else {
            crate::launcher::process::apply_lossless_process_qos_with_burst(
                pid,
                config,
                startup_burst_active,
            );
        }
        if crate::rpc::discord::DiscordRpc::spawn_background_watcher_with_mode(pid, params.safe_mode).is_err() {
            if startup_burst_active {
                let _ = crate::launcher::process::step_down_startup_priority_burst(
                    pid,
                    config.high_priority_process,
                );
            }
            crate::launcher::perf_runtime::recover_stale_power_mode_if_idle();
            crate::launcher::perf_runtime::recover_stale_game_mode_if_idle();
        }

        // 4. Stamp fast local state synchronously (never lost on instant-launch process exit)
        // and only offload network version verification to a background thread.
        if !cfg!(test) && !crate::launcher::gpu_driver::is_test_harness_active() {
            let norm_channel = RobloxUpdater::normalize_channel_name(&config.roblox_channel);
            {
                let _lock = crate::config::ConfigFileLock::acquire();
                let mut state = AppState::load_raw();
                if let Some(place_id) = params.place_id {
                    state.last_place_id = Some(place_id);
                }
                if let Some(ref jid) = params.job_id {
                    state.last_job_id = Some(jid.clone());
                }
                state.cached_version_dir = Some(version_path.clone());
                state.cached_version_guid = Some(version_name.clone());
                state.cached_version_channel = Some(norm_channel);
                state.last_server_ip = None;
                state.last_server_location = None;
                state.last_server_ping = None;
                state.server_status = crate::config::ServerStatus::Connecting;
                let _ = state.save_cache_fast();
            }
            crate::launcher::server_tracker::ActiveServerState::set_connecting(Some(pid));

            if config.fast_launch_cache_enabled {
                let config_clone = config.clone();
                let version_name_clone = version_name.clone();
                thread::spawn(move || {
                    Self::background_version_verifier(version_name_clone, &config_clone);
                });
            }
        }

        Ok(LaunchResult {
            success: true,
            version_hash: version_name,
            message: "Roblox launched successfully with pre-cached configurations.".to_string(),
            child_pid: Some(pid),
        })
    }

    /// Launches Roblox with progress reporting for splash screen or fallback pipeline.
    #[allow(dead_code)]
    pub fn launch(
        params: &LaunchParams,
        config: &AppConfig,
        mut progress_cb: impl FnMut(f32, &str),
    ) -> Result<LaunchResult, String> {
        Self::launch_with_telemetry(params, config, |pct, msg, _stages| {
            progress_cb(pct, msg);
        })
    }

    /// Pre-evaluates whether the pre-launch update check can be answered locally without network I/O
    /// (OAuth callback, auto-update disabled, pinned build, or fresh Player/Studio `UpToDate` TTL)
    /// using an optional caller-preloaded `AppState` (eliminating redundant `state.json` parses).
    /// Returns `None` when a live CDN check is required.
    pub fn try_resolve_launch_update_locally_with_state(
        params: &LaunchParams,
        config: &AppConfig,
        resolved_local_version: Option<&str>,
        preloaded_state: Option<&AppState>,
    ) -> Option<LaunchUpdateCheckOutcome> {
        let is_studio_auth = params
            .raw
            .trim()
            .to_ascii_lowercase()
            .starts_with("roblox-studio-auth:");
        if is_studio_auth {
            return Some(LaunchUpdateCheckOutcome::Skipped);
        }

        let auto_update_enabled = if params.is_studio {
            config.auto_update_roblox_studio
        } else {
            config.auto_update_roblox_player
        };
        let channel = if params.is_studio {
            "LIVE".to_string()
        } else {
            RobloxUpdater::normalize_channel_name(&config.roblox_channel)
        };
        let valid_pinned = if !params.is_studio {
            config
                .pinned_player_version
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty() && RobloxUpdater::validate_version_hash(v).is_ok())
        } else {
            None
        };
        let is_pinned = !params.is_studio
            && config
                .pinned_player_version
                .as_deref()
                .map_or(false, |v| !v.trim().is_empty());

        let local_ver = resolved_local_version
            .map(str::trim)
            .filter(|s| !s.is_empty());

        // When no local build exists and a valid pinned Player build is configured, download the pinned build.
        if local_ver.is_none() {
            if let Some(pinned) = valid_pinned {
                return Some(LaunchUpdateCheckOutcome::MissingLocal {
                    latest_version: Some(pinned.to_string()),
                    channel,
                });
            }
        }

        // Fast-path skip when a local build exists and auto-update is off or Player is explicitly pinned
        // (unless the user explicitly requested `--install-and-play`).
        if local_ver.is_some()
            && !params.install_and_play_update
            && (!auto_update_enabled || is_pinned)
        {
            return Some(LaunchUpdateCheckOutcome::Skipped);
        }

        // UpToDate TTL for BOTH Roblox Player and Roblox Studio: 90s when auto-update is enabled
        // (catches fresh releases promptly while keeping back-to-back launches instant), 10 minutes otherwise.
        if !params.install_and_play_update {
            if let Some(ver) = local_ver {
                let now_secs = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                let loaded_state;
                let state = match preloaded_state {
                    Some(s) => s,
                    None => {
                        loaded_state = AppState::load_raw();
                        &loaded_state
                    }
                };
                let ttl_secs = if auto_update_enabled {
                    LAUNCH_AUTO_UPDATE_TTL_SECS
                } else {
                    LAUNCH_UPDATE_TTL_SECS
                };
                let is_fresh = if params.is_studio {
                    is_studio_update_check_fresh_within(state, ver, now_secs, ttl_secs)
                } else {
                    is_player_update_check_fresh_within(state, ver, &channel, now_secs, ttl_secs)
                };
                if is_fresh {
                    return Some(LaunchUpdateCheckOutcome::UpToDate);
                }
            }
        }

        None
    }

    /// Pre-evaluates whether the pre-launch update check can be answered locally without network I/O
    /// (OAuth callback, auto-update disabled, pinned build, or fresh `UpToDate` TTL).
    /// Returns `None` when a live CDN check is required.
    #[allow(dead_code)]
    pub fn try_resolve_launch_update_locally(
        params: &LaunchParams,
        config: &AppConfig,
        resolved_local_version: Option<&str>,
    ) -> Option<LaunchUpdateCheckOutcome> {
        Self::try_resolve_launch_update_locally_with_state(
            params,
            config,
            resolved_local_version,
            None,
        )
    }

    fn check_launch_update_status_with_fetcher_and_state<F>(
        params: &LaunchParams,
        config: &AppConfig,
        resolved_local_version: Option<&str>,
        preloaded_state: Option<&AppState>,
        now_secs: u64,
        persist_ttl_immediately: bool,
        fetch_remote: F,
    ) -> (LaunchUpdateCheckOutcome, Option<(bool, String, u64)>)
    where
        F: FnOnce(&str) -> Option<String>,
    {
        let is_studio_auth = params
            .raw
            .trim()
            .to_ascii_lowercase()
            .starts_with("roblox-studio-auth:");
        if is_studio_auth {
            return (LaunchUpdateCheckOutcome::Skipped, None);
        }

        let channel = if params.is_studio {
            "LIVE".to_string()
        } else {
            RobloxUpdater::normalize_channel_name(&config.roblox_channel)
        };
        let auto_update_enabled = if params.is_studio {
            config.auto_update_roblox_studio
        } else {
            config.auto_update_roblox_player
        };
        let valid_pinned = if !params.is_studio {
            config
                .pinned_player_version
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty() && RobloxUpdater::validate_version_hash(v).is_ok())
        } else {
            None
        };
        let is_pinned = !params.is_studio
            && config
                .pinned_player_version
                .as_deref()
                .map_or(false, |v| !v.trim().is_empty());

        let local_version = resolved_local_version
            .map(str::trim)
            .filter(|s| !s.is_empty());

        // When no local Player installation exists and a valid pinned version is set, instruct Splash
        // to download the pinned build directly instead of resolving latest.
        if local_version.is_none() {
            if let Some(pinned) = valid_pinned {
                return (
                    LaunchUpdateCheckOutcome::MissingLocal {
                        latest_version: Some(pinned.to_string()),
                        channel,
                    },
                    None,
                );
            }
        }

        // Fast-path skip when a local build exists and auto-update is off or Player is explicitly pinned
        // (unless the user explicitly requested `--install-and-play`).
        if local_version.is_some()
            && !params.install_and_play_update
            && (!auto_update_enabled || is_pinned)
        {
            return (LaunchUpdateCheckOutcome::Skipped, None);
        }

        // UpToDate TTL for BOTH Roblox Player and Roblox Studio: 90s when auto-update is enabled,
        // 10 minutes otherwise.
        if !params.install_and_play_update {
            if let Some(local_ver) = local_version {
                let loaded_state;
                let state = match preloaded_state {
                    Some(s) => s,
                    None => {
                        loaded_state = AppState::load_raw();
                        &loaded_state
                    }
                };
                let ttl_secs = if auto_update_enabled {
                    LAUNCH_AUTO_UPDATE_TTL_SECS
                } else {
                    LAUNCH_UPDATE_TTL_SECS
                };
                let is_fresh = if params.is_studio {
                    is_studio_update_check_fresh_within(state, local_ver, now_secs, ttl_secs)
                } else {
                    is_player_update_check_fresh_within(state, local_ver, &channel, now_secs, ttl_secs)
                };
                if is_fresh {
                    return (LaunchUpdateCheckOutcome::UpToDate, None);
                }
            }
        }

        let remote_version = fetch_remote(&channel);
        let outcome = evaluate_launch_update_decision(
            is_studio_auth,
            auto_update_enabled || params.install_and_play_update,
            is_pinned && !params.install_and_play_update,
            local_version,
            remote_version.as_deref(),
            &channel,
        );

        // Stamp UpToDate TTL only after a real live HTTPS response confirmed local == remote
        let mut deferred_stamp = None;
        if outcome == LaunchUpdateCheckOutcome::UpToDate {
            if let (Some(local_ver), Some(_remote_ver)) = (local_version, remote_version.as_deref())
            {
                if persist_ttl_immediately {
                    record_deferred_update_check_timestamp_for_channel(
                        params.is_studio,
                        local_ver,
                        &channel,
                        now_secs,
                    );
                } else {
                    deferred_stamp = Some((params.is_studio, local_ver.to_string(), now_secs));
                }
            }
        }

        (outcome, deferred_stamp)
    }

    #[allow(dead_code)]
    fn check_launch_update_status_with_fetcher<F>(
        params: &LaunchParams,
        config: &AppConfig,
        resolved_local_version: Option<&str>,
        now_secs: u64,
        fetch_remote: F,
    ) -> LaunchUpdateCheckOutcome
    where
        F: FnOnce(&str) -> Option<String>,
    {
        Self::check_launch_update_status_with_fetcher_and_state(
            params,
            config,
            resolved_local_version,
            None,
            now_secs,
            true,
            fetch_remote,
        )
        .0
    }

    /// Performs a bounded pre-launch check against Roblox CDN using an already-resolved local
    /// Player or Studio version and optional preloaded `AppState`, deferring `UpToDate` TTL
    /// persistence so callers can flush it off-thread post-spawn without blocking `CreateProcessW`.
    pub fn check_launch_update_status_with_local_and_state(
        params: &LaunchParams,
        config: &AppConfig,
        timeout: std::time::Duration,
        resolved_local_version: Option<&str>,
        preloaded_state: Option<&AppState>,
    ) -> (LaunchUpdateCheckOutcome, Option<(bool, String, u64)>) {
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Self::check_launch_update_status_with_fetcher_and_state(
            params,
            config,
            resolved_local_version,
            preloaded_state,
            now_secs,
            false,
            |channel| {
                if cfg!(test) || crate::launcher::gpu_driver::is_test_harness_active() {
                    return None;
                }
                let remote_res = if params.is_studio {
                    crate::launcher::updater::RobloxStudioUpdater::fetch_latest_studio_version_with_timeout(
                        timeout,
                    )
                } else {
                    RobloxUpdater::fetch_latest_version_for_channel_with_timeout(channel, timeout)
                };
                remote_res.ok().map(|r| r.client_version_upload)
            },
        )
    }

    /// Performs a bounded pre-launch check against Roblox CDN using an already-resolved local
    /// Player or Studio version string (avoids duplicate local version scans in Splash).
    #[allow(dead_code)]
    pub fn check_launch_update_status_with_local(
        params: &LaunchParams,
        config: &AppConfig,
        timeout: std::time::Duration,
        resolved_local_version: Option<&str>,
    ) -> LaunchUpdateCheckOutcome {
        let (outcome, deferred_stamp) = Self::check_launch_update_status_with_local_and_state(
            params,
            config,
            timeout,
            resolved_local_version,
            None,
        );
        if let Some((is_studio, local_ver, now_secs)) = deferred_stamp {
            record_deferred_update_check_timestamp_for_channel(
                is_studio,
                &local_ver,
                &config.roblox_channel,
                now_secs,
            );
        }
        outcome
    }

    /// Performs a bounded pre-launch check against Roblox CDN to determine whether the Splash Window
    /// should prompt `Install & Play` vs `Skip`, auto-install a missing client/Studio, or proceed directly.
    #[allow(dead_code)]
    pub fn check_launch_update_status(
        params: &LaunchParams,
        config: &AppConfig,
        timeout: std::time::Duration,
    ) -> LaunchUpdateCheckOutcome {
        let local_version = if params.is_studio {
            RobloxUpdater::find_local_studio().map(|s| s.version_name)
        } else {
            RobloxUpdater::resolve_player_version_for_launch(config).map(|(name, _)| name)
        };
        Self::check_launch_update_status_with_local(
            params,
            config,
            timeout,
            local_version.as_deref(),
        )
    }

    fn run_player_stage1_flags(
        version_path: &Path,
        params: &LaunchParams,
        config: &AppConfig,
        preloaded_state: Option<&AppState>,
    ) -> bool {
        let mut warn = false;
        if !params.safe_mode {
            crate::launcher::process::set_multi_instance_enabled(config.multi_instance_enabled);
        }
        if params.safe_mode {
            if crate::launcher::process::configure_crash_handler(version_path, false).is_err() {
                warn = true;
            }
            if let Err(e) =
                FastFlagManager::clear_version_flags_for_safe_mode(version_path, false, config)
            {
                eprintln!(
                    "[OxideStrap] Warning: Failed to clear FastFlags for Safe Mode: {}",
                    e
                );
                warn = true;
            }
        } else {
            if crate::launcher::process::configure_crash_handler(
                version_path,
                config.disable_crash_handler,
            )
            .is_err()
            {
                warn = true;
            }
            if let Err(e) = FastFlagManager::apply_to_version_with_state(
                version_path,
                config,
                preloaded_state,
                true,
            ) {
                eprintln!("[OxideStrap] Warning: Failed to apply FastFlags: {}", e);
                warn = true;
            }
        }
        if RobloxUpdater::ensure_app_settings_xml(version_path).is_err() {
            warn = true;
        }
        warn
    }

    fn run_player_stage1_gpu_xml(
        player_exe: &Path,
        params: &LaunchParams,
        config: &AppConfig,
        preloaded_state: Option<&AppState>,
    ) -> bool {
        let _ = crate::launcher::perf_runtime::detect_cpu_topology();
        if params.safe_mode {
            return false;
        }
        let gpu_policy = crate::launcher::gpu_driver::GpuTuningPolicy::from_config(config);
        let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_target_with_policy_and_state(
            config.target_fps,
            player_exe,
            false,
            gpu_policy,
            preloaded_state,
        );
        if !cfg!(test) && !crate::launcher::gpu_driver::is_test_harness_active() {
            crate::launcher::perf_runtime::engage_prelaunch_power_and_game_mode(config);
        }
        let xml_res = if let Some(profile) = config
            .active_network_boost
            .as_deref()
            .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key)
        {
            FastFlagManager::apply_engine_xml_boost_profile_for_target_xml_only(
                config.target_fps,
                Some(profile),
                false,
            )
        } else {
            FastFlagManager::update_global_basic_settings_for_target_xml_only(
                config.target_fps,
                false,
            )
        };
        xml_res.is_err()
    }

    fn run_player_stage2_mods(
        version_path: &Path,
        params: &LaunchParams,
        config: &AppConfig,
    ) -> std::io::Result<()> {
        if params.safe_mode {
            AssetModManager::strip_mods_for_safe_mode(version_path)
        } else {
            AssetModManager::apply_mods(version_path, config)
        }
    }

    /// Runs idempotent Player Stage 1 (FastFlags, CrashHandler, AppSettings, GPU/XML) and Stage 2 (Mods)
    /// preparation in parallel using an optional caller-preloaded `AppState` so Splash can overlap local
    /// prep with live CDN update checks without redundant `state.json` reads or duplicate binary prefetches.
    pub fn prepare_player_launch_stages_with_state(
        version_path: &Path,
        player_exe: &Path,
        params: &LaunchParams,
        config: &AppConfig,
        preloaded_state: Option<&AppState>,
        start_prefetch: bool,
    ) -> PreflightPrepOutcome {
        let warm_handle = if start_prefetch {
            Some(
                crate::launcher::load_accelerator::spawn_target_binary_prefetch(
                    crate::launcher::load_accelerator::player_warm_paths(
                        version_path,
                        config.rendering_api.clone(),
                    ),
                ),
            )
        } else {
            None
        };
        let _prep_lock = acquire_launch_prep_lock(false);
        spawn_auto_clean_on_launch_if_enabled(params, config);
        let (stage1_warn, mod_res) = std::thread::scope(|s| {
            let h_flags = s.spawn(|| {
                Self::run_player_stage1_flags(version_path, params, config, preloaded_state)
            });
            let h_gpu_xml = s.spawn(|| {
                Self::run_player_stage1_gpu_xml(player_exe, params, config, preloaded_state)
            });
            let h_mods = s.spawn(|| Self::run_player_stage2_mods(version_path, params, config));

            let flags_warn = h_flags.join().unwrap_or(true);
            let xml_warn = h_gpu_xml.join().unwrap_or(true);
            let mods_res = h_mods.join().unwrap_or_else(|_| {
                Err(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "Mod worker panicked",
                ))
            });
            (flags_warn || xml_warn, mods_res)
        });
        let stage2_warn = if let Err(e) = mod_res {
            eprintln!("[OxideStrap] Warning: Failed to apply mods: {}", e);
            true
        } else {
            false
        };
        PreflightPrepOutcome {
            version_dir: version_path.to_path_buf(),
            stage1_warn,
            stage2_warn,
            wrapped_local_place_file: None,
            warm_handle,
        }
    }

    /// Runs idempotent Player Stage 1 (FastFlags, CrashHandler, AppSettings, GPU/XML) and Stage 2 (Mods)
    /// preparation in parallel so Splash can overlap local prep with live CDN update checks.
    #[allow(dead_code)]
    pub fn prepare_player_launch_stages(
        version_path: &Path,
        player_exe: &Path,
        params: &LaunchParams,
        config: &AppConfig,
    ) -> PreflightPrepOutcome {
        Self::prepare_player_launch_stages_with_state(
            version_path,
            player_exe,
            params,
            config,
            None,
            true,
        )
    }

    /// Launches Roblox Player Beta while reporting real per-stage completion and failure state.
    pub fn launch_with_telemetry(
        params: &LaunchParams,
        config: &AppConfig,
        telemetry_cb: impl FnMut(f32, &str, [StageState; 4]),
    ) -> Result<LaunchResult, String> {
        Self::launch_with_telemetry_for_version(params, config, None, false, telemetry_cb)
    }

    /// Launches Roblox Player Beta targeting an optional explicit `(version_hash, version_dir)`
    /// (used right after an inline Splash update install so the brand-new build is guaranteed to spawn).
    pub fn launch_with_telemetry_for_version(
        params: &LaunchParams,
        config: &AppConfig,
        explicit_version: Option<(String, std::path::PathBuf)>,
        suppress_update_toast: bool,
        telemetry_cb: impl FnMut(f32, &str, [StageState; 4]),
    ) -> Result<LaunchResult, String> {
        Self::launch_with_telemetry_prepared(
            params,
            config,
            explicit_version,
            None,
            suppress_update_toast,
            telemetry_cb,
        )
    }

    /// Launches Roblox Player Beta targeting an optional explicit version and optional already-completed
    /// parallel preflight preparation result (eliminates duplicate prep when Splash ran prep alongside CDN check).
    #[allow(dead_code)]
    pub fn launch_with_telemetry_prepared(
        params: &LaunchParams,
        config: &AppConfig,
        explicit_version: Option<(String, std::path::PathBuf)>,
        preflight_prep: Option<PreflightPrepOutcome>,
        suppress_update_toast: bool,
        telemetry_cb: impl FnMut(f32, &str, [StageState; 4]),
    ) -> Result<LaunchResult, String> {
        Self::launch_with_telemetry_prepared_with_state(
            params,
            config,
            explicit_version,
            preflight_prep,
            None,
            None,
            suppress_update_toast,
            telemetry_cb,
        )
    }

    /// Launches Roblox Player Beta reusing an optional caller-preloaded `AppState` and optional
    /// already-started page-cache `WarmHandle`.
    #[allow(clippy::too_many_arguments)]
    pub fn launch_with_telemetry_prepared_with_state(
        params: &LaunchParams,
        config: &AppConfig,
        explicit_version: Option<(String, std::path::PathBuf)>,
        preflight_prep: Option<PreflightPrepOutcome>,
        preloaded_state: Option<&AppState>,
        warm_handle: Option<crate::launcher::load_accelerator::WarmHandle>,
        suppress_update_toast: bool,
        mut telemetry_cb: impl FnMut(f32, &str, [StageState; 4]),
    ) -> Result<LaunchResult, String> {
        if preflight_prep.is_none() && warm_handle.is_none() {
            crate::launcher::load_accelerator::spawn_dns_prewarm(false);
        }
        let mut warm_guard = CancelWarmOnDrop(warm_handle);

        // Optional RuStudio fast-editor routing (skips heavy Official Studio FastFlags/XML/CDN prep)
        if params.force_rustudio {
            warm_guard.cancel_now();
            return Self::launch_rustudio_with_telemetry(
                params,
                config,
                None,
                preloaded_state,
                telemetry_cb,
            );
        }
        if let Some(rustudio_exe) = Self::should_route_studio_to_rustudio(params, config) {
            warm_guard.cancel_now();
            return Self::launch_rustudio_with_telemetry(
                params,
                config,
                Some(rustudio_exe),
                preloaded_state,
                telemetry_cb,
            );
        }

        let mut stages = [
            StageState::Active,
            StageState::Pending,
            StageState::Pending,
            StageState::Pending,
        ];

        let handshake_label = params.handshake_summary();
        telemetry_cb(
            0.12,
            &format!("{} | Resolving client build...", handshake_label),
            stages,
        );

        // Stage 0: Locate or download local Player installation and verify executable
        let local_version = explicit_version.or_else(|| match preloaded_state {
            Some(st) => RobloxUpdater::resolve_player_version_for_launch_with_state(config, st),
            None => RobloxUpdater::resolve_player_version_for_launch(config),
        });

        let (version_name, version_path) = match local_version {
            Some((name, path)) => (name, path),
            None => {
                let pinned_trimmed = config
                    .pinned_player_version
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());

                if let Some(pinned) = pinned_trimmed {
                    if let Err(err_msg) = RobloxUpdater::validate_version_hash(pinned) {
                        let msg = format!(
                            "Invalid pinned Roblox Player version '{}': {}",
                            pinned, err_msg
                        );
                        stages[0] = StageState::Failed;
                        telemetry_cb(0.15, &msg, stages);
                        return Err(msg);
                    }
                    telemetry_cb(
                        0.15,
                        &format!("Downloading pinned Roblox Player build ({})...", pinned),
                        stages,
                    );
                    match RobloxUpdater::download_and_install_for_channel(
                        pinned,
                        &config.roblox_channel,
                        |p, msg| {
                            telemetry_cb(0.15 + p * 0.15, msg, stages);
                        },
                    ) {
                        Ok(dir) => (pinned.to_string(), dir),
                        Err(e) => {
                            stages[0] = StageState::Failed;
                            telemetry_cb(0.15, &e, stages);
                            return Err(e);
                        }
                    }
                } else {
                    // No local installation detected. Perform synchronous download for configured channel
                    telemetry_cb(0.15, "No local Roblox found. Fetching latest build...", stages);
                    let remote = match RobloxUpdater::fetch_latest_version_for_channel(&config.roblox_channel) {
                        Ok(r) => r,
                        Err(e) => {
                            let msg = format!("Failed to fetch Roblox version: {}", e);
                            stages[0] = StageState::Failed;
                            telemetry_cb(0.15, &msg, stages);
                            return Err(msg);
                        }
                    };

                    let target_dir = match RobloxUpdater::download_and_install_for_channel(
                        &remote.client_version_upload,
                        &config.roblox_channel,
                        |p, msg| {
                            telemetry_cb(0.15 + p * 0.15, msg, stages);
                        },
                    ) {
                        Ok(d) => d,
                        Err(e) => {
                            stages[0] = StageState::Failed;
                            telemetry_cb(0.15, &e, stages);
                            return Err(e);
                        }
                    };

                    {
                        let _lock = crate::config::ConfigFileLock::acquire();
                        let mut state = AppState::load_raw();
                        state.cached_version_guid = Some(remote.client_version_upload.clone());
                        state.cached_version_dir = Some(target_dir.clone());
                        state.cached_version_channel =
                            Some(RobloxUpdater::normalize_channel_name(&config.roblox_channel));
                        state.last_version_check = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_secs();
                        let _ = state.save();
                    }

                    (remote.client_version_upload, target_dir)
                }
            }
        };

        let player_exe = version_path.join("RobloxPlayerBeta.exe");
        if !player_exe.is_file() {
            let msg = format!("Roblox executable not found at {:?}", player_exe);
            stages[0] = StageState::Failed;
            telemetry_cb(0.28, &msg, stages);
            return Err(msg);
        }

        let mut matching_prep = match preflight_prep {
            Some(p) if p.version_dir == version_path => Some(p),
            Some(mut p) => {
                if let Some(h) = p.warm_handle.take() {
                    h.cancel();
                }
                None
            }
            None => None,
        };
        if warm_guard.0.is_none() {
            if let Some(h) = matching_prep.as_mut().and_then(|p| p.warm_handle.take()) {
                warm_guard.0 = Some(h);
            } else {
                warm_guard.0 = Some(
                    crate::launcher::load_accelerator::spawn_target_binary_prefetch(
                        crate::launcher::load_accelerator::player_warm_paths(
                            &version_path,
                            config.rendering_api.clone(),
                        ),
                    ),
                );
            }
        }

        // Stage 0 verified -> transition cleanly to Stage 1
        stages[0] = StageState::Done;
        if let Some(prep) = matching_prep {
            stages[1] = if prep.stage1_warn {
                StageState::Warned
            } else {
                StageState::Done
            };
            stages[2] = if prep.stage2_warn {
                StageState::Warned
            } else {
                StageState::Done
            };
        } else {
            stages[1] = StageState::Active;
            if params.safe_mode {
                telemetry_cb(
                    0.32,
                    &format!(
                        "Safe Mode -> build {}; clearing FastFlags & restoring vanilla assets...",
                        version_name
                    ),
                    stages,
                );
            } else {
                telemetry_cb(
                    0.32,
                    &format!("Handshake ready -> build {}; injecting FastFlags & GPU...", version_name),
                    stages,
                );
            }

            // Run Stage 1 (FastFlags, CrashHandler, AppSettings, GPU/XML) and Stage 2 (Mods) in parallel
            // serialized across processes via LaunchPrepLock so simultaneous launches never collide.
            let _prep_lock = acquire_launch_prep_lock(false);
            spawn_auto_clean_on_launch_if_enabled(params, config);
            let (stage1_warn, mod_res) = std::thread::scope(|s| {
                let h_flags = s.spawn(|| {
                    Self::run_player_stage1_flags(&version_path, params, config, preloaded_state)
                });
                let h_gpu_xml = s.spawn(|| {
                    Self::run_player_stage1_gpu_xml(&player_exe, params, config, preloaded_state)
                });
                let h_mods = s.spawn(|| Self::run_player_stage2_mods(&version_path, params, config));

                let flags_warn = h_flags.join().unwrap_or(true);
                let xml_warn = h_gpu_xml.join().unwrap_or(true);
                let s1_warn = flags_warn || xml_warn;

                stages[1] = if s1_warn {
                    StageState::Warned
                } else {
                    StageState::Done
                };
                stages[2] = StageState::Active;
                if params.safe_mode {
                    telemetry_cb(0.68, "Safe Mode: Restoring vanilla fonts, sounds, cursors & assets...", stages);
                } else {
                    telemetry_cb(0.68, "Applying sound, font & asset mods...", stages);
                }

                let mods_res = h_mods
                    .join()
                    .unwrap_or_else(|_| Err(std::io::Error::new(std::io::ErrorKind::Other, "Mod worker panicked")));
                (s1_warn, mods_res)
            });
            let _ = stage1_warn;

            stages[2] = if let Err(e) = mod_res {
                eprintln!("[OxideStrap] Warning: Failed to apply mods: {}", e);
                StageState::Warned
            } else {
                StageState::Done
            };
        }
        stages[3] = StageState::Active;
        telemetry_cb(
            0.90,
            &format!("Spawning RobloxPlayerBeta.exe ({})...", version_name),
            stages,
        );

        // Stage 3: Instant Process Spawn with Instruction-0 priority class when enabled
        let exec_args = params.to_exec_args();
        let mut cmd = Command::new(&player_exe);
        cmd.args(&exec_args);
        cmd.current_dir(&version_path);
        cmd.stdin(std::process::Stdio::null());
        cmd.stdout(std::process::Stdio::null());
        cmd.stderr(std::process::Stdio::null());
        let startup_burst_active = apply_spawn_priority_flags(&mut cmd, config, params.safe_mode);

        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                if !params.safe_mode {
                    crate::launcher::perf_runtime::recover_stale_power_mode_if_idle();
                    crate::launcher::perf_runtime::recover_stale_game_mode_if_idle();
                }
                let msg = format!("Failed to spawn Roblox process: {}", e);
                stages[3] = StageState::Failed;
                telemetry_cb(0.90, &msg, stages);
                return Err(msg);
            }
        };
        warm_guard.cancel_now();

        crate::launcher::process::invalidate_process_cache();
        let pid = child.id();
        if params.safe_mode {
            crate::launcher::process::apply_process_qos(pid, false);
        } else {
            crate::launcher::process::apply_lossless_process_qos_with_burst(
                pid,
                config,
                startup_burst_active,
            );
        }
        if crate::rpc::discord::DiscordRpc::spawn_background_watcher_with_mode(pid, params.safe_mode).is_err() {
            if startup_burst_active {
                let _ = crate::launcher::process::step_down_startup_priority_burst(
                    pid,
                    config.high_priority_process,
                );
            }
            crate::launcher::perf_runtime::recover_stale_power_mode_if_idle();
            crate::launcher::perf_runtime::recover_stale_game_mode_if_idle();
        }
        crate::launcher::server_tracker::ActiveServerState::set_connecting(Some(pid));

        stages[3] = StageState::Done;
        telemetry_cb(1.0, &format!("Roblox client active (PID {})!", pid), stages);

        // 5. Stamp fast local state synchronously and spawn network version verifier asynchronously
        if !cfg!(test) && !crate::launcher::gpu_driver::is_test_harness_active() {
            let norm_channel = RobloxUpdater::normalize_channel_name(&config.roblox_channel);
            {
                let _lock = crate::config::ConfigFileLock::acquire();
                let mut s = AppState::load_raw();
                let mut dirty = false;
                if params.place_id.is_some() && s.last_place_id != params.place_id {
                    s.last_place_id = params.place_id;
                    dirty = true;
                }
                if params.job_id.is_some() && s.last_job_id != params.job_id {
                    s.last_job_id = params.job_id.clone();
                    dirty = true;
                }
                if s.cached_version_dir.as_ref() != Some(&version_path) {
                    s.cached_version_dir = Some(version_path.clone());
                    dirty = true;
                }
                if s.cached_version_guid.as_ref() != Some(&version_name) {
                    s.cached_version_guid = Some(version_name.clone());
                    dirty = true;
                }
                if s.cached_version_channel.as_deref() != Some(norm_channel.as_str()) {
                    s.cached_version_channel = Some(norm_channel);
                    dirty = true;
                }
                if dirty {
                    let _ = s.save_cache_fast();
                }
            }

            if config.fast_launch_cache_enabled && !suppress_update_toast {
                let config_clone = config.clone();
                let version_name_clone = version_name.clone();
                thread::spawn(move || {
                    Self::background_version_verifier(version_name_clone, &config_clone);
                });
            }
        }

        Ok(LaunchResult {
            success: true,
            version_hash: version_name,
            message: "Roblox started instantly.".to_string(),
            child_pid: Some(pid),
        })
    }

    /// Background thread to verify version without delaying the player's launch.
    /// Never overwrites `cached_version_guid` with an uninstalled remote version.
    pub fn background_version_verifier(current_version: String, config: &AppConfig) {
        if config
            .pinned_player_version
            .as_ref()
            .map_or(false, |v| !v.trim().is_empty())
        {
            return;
        }
        if let Ok(remote) = RobloxUpdater::fetch_latest_version_for_channel(&config.roblox_channel) {
            if remote.client_version_upload != current_version {
                println!(
                    "[OxideStrap Background] Newer version available: {} (currently running: {})",
                    remote.client_version_upload, current_version
                );
                let should_notify = {
                    let _lock = crate::config::ConfigFileLock::acquire();
                    let mut state = AppState::load_raw();
                    state.last_version_check = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    let notify = config.auto_alert_roblox_update
                        && state.last_notified_roblox_version.as_deref()
                            != Some(&remote.client_version_upload);
                    if notify {
                        state.last_notified_roblox_version =
                            Some(remote.client_version_upload.clone());
                    }
                    let _ = state.save();
                    notify
                };
                if should_notify {
                    let title = "Roblox Update Available";
                    let msg = format!(
                        "A new Roblox client update ({}) has been released! Open OxideStrap to update.",
                        remote.client_version_upload
                    );
                    crate::launcher::notification::OsNotifier::send_notification(title, &msg);
                }
            }
        }
    }

    /// Builds the execution argument list for launching Roblox Studio
    #[allow(dead_code)]
    pub fn build_studio_args(place_path: Option<&Path>) -> Vec<std::ffi::OsString> {
        let mut args = Vec::new();
        if let Some(place) = place_path {
            args.push(std::ffi::OsString::from("-task"));
            args.push(std::ffi::OsString::from("EditFile"));
            args.push(std::ffi::OsString::from("-localPlaceFile"));
            args.push(place.as_os_str().to_os_string());
        }
        args
    }

    /// Launches Roblox Studio with pre-injected Studio FastFlags, Splash HUD telemetry,
    /// and support for website `roblox-studio:` Edit URIs or local `.rbxl` / `.rbxlx` files.
    pub fn launch_studio_with_params(
        params: &LaunchParams,
        config: &AppConfig,
        mut progress_cb: impl FnMut(f32, &str),
    ) -> Result<LaunchResult, String> {
        Self::launch_studio_with_telemetry(params, config, |pct, msg, _stages| {
            progress_cb(pct, msg);
        })
    }

    /// Launches Roblox Studio while reporting real per-stage completion and failure state.
    pub fn launch_studio_with_telemetry(
        params: &LaunchParams,
        config: &AppConfig,
        telemetry_cb: impl FnMut(f32, &str, [StageState; 4]),
    ) -> Result<LaunchResult, String> {
        Self::launch_studio_with_telemetry_for_version(params, config, None, false, telemetry_cb)
    }

    fn run_studio_stage1(
        studio: &crate::launcher::updater::RobloxStudioInfo,
        params: &LaunchParams,
        config: &AppConfig,
    ) -> bool {
        let mut warn = false;
        if params.safe_mode {
            if let Err(e) =
                FastFlagManager::clear_version_flags_for_safe_mode(&studio.version_dir, true, config)
            {
                eprintln!(
                    "[OxideStrap] Warning: Failed to clear Studio FastFlags for Safe Mode: {}",
                    e
                );
                warn = true;
            }
            if let Err(e) = AssetModManager::strip_mods_for_safe_mode(&studio.version_dir) {
                eprintln!(
                    "[OxideStrap] Warning: Failed to strip Studio mods for Safe Mode: {}",
                    e
                );
                warn = true;
            }
        } else {
            if let Err(e) = FastFlagManager::apply_to_studio_version(&studio.version_dir, config) {
                eprintln!(
                    "[OxideStrap] Warning: Failed to apply FastFlags to Roblox Studio: {}",
                    e
                );
                warn = true;
            }
            let mod_res = if config.apply_mods_to_studio {
                AssetModManager::apply_mods(&studio.version_dir, config)
            } else {
                AssetModManager::sync_studio_cursor_overlay(&studio.version_dir, config)
            };
            if let Err(e) = mod_res {
                eprintln!(
                    "[OxideStrap] Warning: Failed to sync Studio asset mods/cursor: {}",
                    e
                );
                warn = true;
            }
        }

        warn
    }

    fn run_studio_stage2(
        studio: &crate::launcher::updater::RobloxStudioInfo,
        params: &LaunchParams,
        config: &AppConfig,
        preloaded_state: Option<&AppState>,
    ) -> (std::io::Result<()>, std::io::Result<()>) {
        let _ = crate::launcher::perf_runtime::detect_cpu_topology();
        let app_res = RobloxUpdater::ensure_app_settings_xml(&studio.version_dir);
        if params.safe_mode {
            return (app_res, Ok(()));
        }
        let gpu_policy = crate::launcher::gpu_driver::GpuTuningPolicy::from_config(config);
        let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_target_with_policy_and_state(
            config.target_fps,
            &studio.exe_path,
            true,
            gpu_policy,
            preloaded_state,
        );
        if !cfg!(test) && !crate::launcher::gpu_driver::is_test_harness_active() {
            crate::launcher::perf_runtime::engage_prelaunch_power_and_game_mode(config);
        }
        let eng_res = if let Some(profile) = config
            .active_network_boost
            .as_deref()
            .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key)
        {
            FastFlagManager::apply_engine_xml_boost_profile_for_target_xml_only(
                config.target_fps,
                Some(profile),
                true,
            )
        } else {
            FastFlagManager::update_global_basic_settings_for_target_xml_only(
                config.target_fps,
                true,
            )
        };
        (app_res, eng_res)
    }

    fn wrap_studio_local_place_file(
        place: &str,
    ) -> Result<(String, bool, String, usize), String> {
        crate::launcher::rbxm_wrapper::prepare_studio_file_for_launch(Path::new(place)).map(
            |prepared| {
                let model_name = prepared
                    .original_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("model")
                    .to_string();
                (
                    prepared.launch_path.to_string_lossy().into_owned(),
                    prepared.was_wrapped,
                    model_name,
                    prepared.root_instance_count,
                )
            },
        )
    }

    /// Runs idempotent Studio Stage 1 (isolated Studio FastFlags + mods/cursor), Stage 2
    /// (AppSettings + Studio-only GPU/XML), and optional `.rbxm`/`.rbxmx` wrapping in parallel
    /// using an optional preloaded `AppState`.
    pub fn prepare_studio_launch_stages_with_state(
        studio: &crate::launcher::updater::RobloxStudioInfo,
        params: &LaunchParams,
        config: &AppConfig,
        preloaded_state: Option<&AppState>,
        start_prefetch: bool,
    ) -> PreflightPrepOutcome {
        let warm_handle = if start_prefetch {
            Some(
                crate::launcher::load_accelerator::spawn_target_binary_prefetch(
                    crate::launcher::load_accelerator::studio_warm_paths(
                        &studio.version_dir,
                        &studio.exe_path,
                    ),
                ),
            )
        } else {
            None
        };
        let _prep_lock = acquire_launch_prep_lock(true);
        let (stage1_warn, app_xml_res, engine_xml_res, wrapped_local_place_file) =
            std::thread::scope(|s| {
                let h_stage1 = s.spawn(|| Self::run_studio_stage1(studio, params, config));
                let h_stage2 =
                    s.spawn(|| Self::run_studio_stage2(studio, params, config, preloaded_state));
                let h_wrap = params
                    .local_place_file
                    .as_deref()
                    .map(|place| s.spawn(move || Self::wrap_studio_local_place_file(place)));

                let s1_warn = h_stage1.join().unwrap_or(true);
                let (app_res, eng_res) = h_stage2.join().unwrap_or_else(|_| {
                    (
                        Err(std::io::Error::new(
                            std::io::ErrorKind::Other,
                            "AppSettings worker panicked",
                        )),
                        Err(std::io::Error::new(
                            std::io::ErrorKind::Other,
                            "XML worker panicked",
                        )),
                    )
                });
                let wrapped = h_wrap.map(|h| {
                    h.join().unwrap_or_else(|_| {
                        Err("Studio file preparation worker panicked".to_string())
                    })
                });
                (s1_warn, app_res, eng_res, wrapped)
            });
        PreflightPrepOutcome {
            version_dir: studio.version_dir.clone(),
            stage1_warn,
            stage2_warn: app_xml_res.is_err() || engine_xml_res.is_err(),
            wrapped_local_place_file,
            warm_handle,
        }
    }

    /// Runs idempotent Studio Stage 1 (isolated Studio FastFlags + mods/cursor)
    /// and Stage 2 (AppSettings + GPU/XML) plus `.rbxm`/`.rbxmx` wrapping in parallel
    /// so Splash can overlap local prep with live CDN checks.
    #[allow(dead_code)]
    pub fn prepare_studio_launch_stages(
        studio: &crate::launcher::updater::RobloxStudioInfo,
        params: &LaunchParams,
        config: &AppConfig,
    ) -> PreflightPrepOutcome {
        Self::prepare_studio_launch_stages_with_state(studio, params, config, None, true)
    }

    /// Launches Roblox Studio targeting an optional explicit `RobloxStudioInfo` (used right after
    /// an inline Splash Studio update install so the brand-new Studio build is guaranteed to spawn).
    pub fn launch_studio_with_telemetry_for_version(
        params: &LaunchParams,
        config: &AppConfig,
        explicit_studio: Option<crate::launcher::updater::RobloxStudioInfo>,
        suppress_update_toast: bool,
        telemetry_cb: impl FnMut(f32, &str, [StageState; 4]),
    ) -> Result<LaunchResult, String> {
        Self::launch_studio_with_telemetry_prepared(
            params,
            config,
            explicit_studio,
            None,
            suppress_update_toast,
            telemetry_cb,
        )
    }

    /// Launches Roblox Studio targeting an optional explicit `RobloxStudioInfo` and optional already-completed
    /// parallel preflight preparation outcome.
    #[allow(dead_code)]
    pub fn launch_studio_with_telemetry_prepared(
        params: &LaunchParams,
        config: &AppConfig,
        explicit_studio: Option<crate::launcher::updater::RobloxStudioInfo>,
        preflight_prep: Option<PreflightPrepOutcome>,
        suppress_update_toast: bool,
        telemetry_cb: impl FnMut(f32, &str, [StageState; 4]),
    ) -> Result<LaunchResult, String> {
        Self::launch_studio_with_telemetry_prepared_with_state(
            params,
            config,
            explicit_studio,
            preflight_prep,
            None,
            None,
            suppress_update_toast,
            telemetry_cb,
        )
    }

    /// Launches Roblox Studio reusing an optional caller-preloaded `AppState` and optional
    /// already-started page-cache `WarmHandle`.
    #[allow(clippy::too_many_arguments)]
    pub fn launch_studio_with_telemetry_prepared_with_state(
        params: &LaunchParams,
        config: &AppConfig,
        explicit_studio: Option<crate::launcher::updater::RobloxStudioInfo>,
        preflight_prep: Option<PreflightPrepOutcome>,
        preloaded_state: Option<&AppState>,
        warm_handle: Option<crate::launcher::load_accelerator::WarmHandle>,
        suppress_update_toast: bool,
        mut telemetry_cb: impl FnMut(f32, &str, [StageState; 4]),
    ) -> Result<LaunchResult, String> {
        if preflight_prep.is_none() && warm_handle.is_none() {
            crate::launcher::load_accelerator::spawn_dns_prewarm(true);
        }
        let mut warm_guard = CancelWarmOnDrop(warm_handle);

        // Optional RuStudio fast-editor routing (skips heavy Official Studio FastFlags/XML/CDN prep)
        if params.force_rustudio {
            warm_guard.cancel_now();
            return Self::launch_rustudio_with_telemetry(
                params,
                config,
                None,
                preloaded_state,
                telemetry_cb,
            );
        }
        if let Some(rustudio_exe) = Self::should_route_studio_to_rustudio(params, config) {
            warm_guard.cancel_now();
            return Self::launch_rustudio_with_telemetry(
                params,
                config,
                Some(rustudio_exe),
                preloaded_state,
                telemetry_cb,
            );
        }

        let mut stages = [
            StageState::Active,
            StageState::Pending,
            StageState::Pending,
            StageState::Pending,
        ];
        let handshake_label = params.handshake_summary();
        telemetry_cb(
            0.12,
            &format!("{} | Locating Roblox Studio build...", handshake_label),
            stages,
        );

        // Stage 0: Verify local Studio build and executable
        let studio = match explicit_studio.or_else(|| match preloaded_state {
            Some(st) => RobloxUpdater::find_local_studio_with_state(st),
            None => RobloxUpdater::find_local_studio(),
        }) {
            Some(s) => s,
            None => {
                let msg = "Roblox Studio installation not found on this system. Open OxideStrap -> Installation to download & install Studio.".to_string();
                stages[0] = StageState::Failed;
                telemetry_cb(0.12, &msg, stages);
                return Err(msg);
            }
        };

        if !studio.exe_path.is_file() {
            let msg = format!("Roblox Studio executable not found at {:?}", studio.exe_path);
            stages[0] = StageState::Failed;
            telemetry_cb(0.20, &msg, stages);
            return Err(msg);
        }

        let mut matching_prep = match preflight_prep {
            Some(p) if p.version_dir == studio.version_dir => Some(p),
            Some(mut p) => {
                if let Some(h) = p.warm_handle.take() {
                    h.cancel();
                }
                None
            }
            None => None,
        };
        if warm_guard.0.is_none() {
            if let Some(h) = matching_prep.as_mut().and_then(|p| p.warm_handle.take()) {
                warm_guard.0 = Some(h);
            } else {
                warm_guard.0 = Some(
                    crate::launcher::load_accelerator::spawn_target_binary_prefetch(
                        crate::launcher::load_accelerator::studio_warm_paths(
                            &studio.version_dir,
                            &studio.exe_path,
                        ),
                    ),
                );
            }
        }

        // Verify local Studio file (.rbxl / .rbxlx / .rbxm / .rbxmx) and reuse parallel preflight wrap when available
        let mut effective_params = params.clone();
        let mut deferred_model_place: Option<&str> = None;
        if let Some(wrap_res) = matching_prep
            .as_mut()
            .and_then(|p| p.wrapped_local_place_file.take())
        {
            match wrap_res {
                Ok((launch_path, was_wrapped, model_name, root_count)) => {
                    if was_wrapped {
                        telemetry_cb(
                            0.26,
                            &format!(
                                "Wrapped {} ({} root instance(s)) into preview Studio place...",
                                model_name, root_count
                            ),
                            stages,
                        );
                        effective_params.local_place_file = Some(launch_path);
                    }
                }
                Err(msg) => {
                    stages[0] = StageState::Failed;
                    telemetry_cb(0.24, &msg, stages);
                    return Err(msg);
                }
            }
        } else if let Some(ref place) = params.local_place_file {
            let place_path = Path::new(place);
            if matching_prep.is_none()
                && crate::launcher::rbxm_wrapper::is_model_file_path(place_path)
                && place_path.is_file()
            {
                // Overlap model unwrapping with Stage 1 & Stage 2 inside the parallel scope below
                deferred_model_place = Some(place.as_str());
            } else {
                match Self::wrap_studio_local_place_file(place) {
                    Ok((launch_path, was_wrapped, model_name, root_count)) => {
                        if was_wrapped {
                            telemetry_cb(
                                0.26,
                                &format!(
                                    "Wrapped {} ({} root instance(s)) into preview Studio place...",
                                    model_name, root_count
                                ),
                                stages,
                            );
                            effective_params.local_place_file = Some(launch_path);
                        }
                    }
                    Err(msg) => {
                        stages[0] = StageState::Failed;
                        telemetry_cb(0.24, &msg, stages);
                        return Err(msg);
                    }
                }
            }
        }

        // Stage 0 passed -> transition to Stage 1
        stages[0] = StageState::Done;
        if let Some(prep) = matching_prep {
            stages[1] = if prep.stage1_warn {
                StageState::Warned
            } else {
                StageState::Done
            };
            stages[2] = if prep.stage2_warn {
                StageState::Warned
            } else {
                StageState::Done
            };
        } else {
            stages[1] = StageState::Active;
            if params.safe_mode {
                telemetry_cb(
                    0.34,
                    &format!("Safe Mode: Clearing Studio FastFlags & mods ({})...", studio.version_name),
                    stages,
                );
            } else {
                telemetry_cb(
                    0.34,
                    &format!("Injecting Studio FastFlags ({})...", studio.version_name),
                    stages,
                );
            }

            // Run Stage 1 (isolated Studio FastFlags), Stage 2 (AppSettings, Studio XML, GPU),
            // and optional `.rbxm`/`.rbxmx` wrapping in parallel under LaunchPrepLock
            let _prep_lock = acquire_launch_prep_lock(true);
            let (stage1_warn, app_xml_res, engine_xml_res, deferred_wrap_res) =
                std::thread::scope(|s| {
                    let h_stage1 = s.spawn(|| Self::run_studio_stage1(&studio, params, config));
                    let h_stage2 = s.spawn(|| {
                        Self::run_studio_stage2(&studio, params, config, preloaded_state)
                    });
                    let h_wrap = deferred_model_place
                        .map(|place| s.spawn(move || Self::wrap_studio_local_place_file(place)));

                    let s1_warn = h_stage1.join().unwrap_or(true);
                    stages[1] = if s1_warn {
                        StageState::Warned
                    } else {
                        StageState::Done
                    };
                    stages[2] = StageState::Active;
                    telemetry_cb(
                        0.66,
                        "Synchronizing Studio engine XML & GPU presentation...",
                        stages,
                    );

                    let (app_res, eng_res) = h_stage2.join().unwrap_or_else(|_| {
                        (
                            Err(std::io::Error::new(std::io::ErrorKind::Other, "AppSettings worker panicked")),
                            Err(std::io::Error::new(std::io::ErrorKind::Other, "XML worker panicked")),
                        )
                    });
                    let wrap_res = h_wrap.map(|h| {
                        h.join().unwrap_or_else(|_| {
                            Err("Studio file preparation worker panicked".to_string())
                        })
                    });
                    (s1_warn, app_res, eng_res, wrap_res)
                });
            let _ = stage1_warn;

            if let Some(wrap_res) = deferred_wrap_res {
                match wrap_res {
                    Ok((launch_path, was_wrapped, model_name, root_count)) => {
                        if was_wrapped {
                            telemetry_cb(
                                0.78,
                                &format!(
                                    "Wrapped {} ({} root instance(s)) into preview Studio place...",
                                    model_name, root_count
                                ),
                                stages,
                            );
                            effective_params.local_place_file = Some(launch_path);
                        }
                    }
                    Err(msg) => {
                        stages[0] = StageState::Failed;
                        stages[1] = StageState::Pending;
                        stages[2] = StageState::Pending;
                        telemetry_cb(0.24, &msg, stages);
                        return Err(msg);
                    }
                }
            }

            stages[2] = if app_xml_res.is_err() || engine_xml_res.is_err() {
                StageState::Warned
            } else {
                StageState::Done
            };
        }
        stages[3] = StageState::Active;
        telemetry_cb(0.88, "Spawning RobloxStudioBeta.exe...", stages);

        // Stage 3: Build Studio launch command (website Edit URI or `-task EditFile -localPlaceFile` or blank start)
        let args = effective_params.to_studio_exec_args();
        let mut cmd = Command::new(&studio.exe_path);
        cmd.args(&args);
        cmd.current_dir(&studio.version_dir);
        cmd.stdin(std::process::Stdio::null());
        cmd.stdout(std::process::Stdio::null());
        cmd.stderr(std::process::Stdio::null());
        let startup_burst_active = apply_spawn_priority_flags(&mut cmd, config, params.safe_mode);

        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                if !params.safe_mode {
                    crate::launcher::perf_runtime::recover_stale_power_mode_if_idle();
                    crate::launcher::perf_runtime::recover_stale_game_mode_if_idle();
                }
                let msg = format!("Failed to spawn Roblox Studio: {}", e);
                stages[3] = StageState::Failed;
                telemetry_cb(0.88, &msg, stages);
                return Err(msg);
            }
        };
        warm_guard.cancel_now();

        crate::launcher::process::invalidate_process_cache();
        let pid = child.id();

        if params.safe_mode {
            crate::launcher::process::apply_process_qos(pid, false);
        } else {
            crate::launcher::process::apply_lossless_process_qos_with_burst(
                pid,
                config,
                startup_burst_active,
            );
        }
        if !crate::launcher::process::is_watcher_running(pid) {
            if crate::rpc::discord::DiscordRpc::spawn_studio_background_watcher_with_mode(
                pid,
                params.safe_mode,
            )
            .is_err()
            {
                if startup_burst_active {
                    let _ = crate::launcher::process::step_down_startup_priority_burst(
                        pid,
                        config.high_priority_process,
                    );
                }
                if !params.safe_mode {
                    crate::launcher::perf_runtime::recover_stale_power_mode_if_idle();
                    crate::launcher::perf_runtime::recover_stale_game_mode_if_idle();
                }
            }
        }

        stages[3] = StageState::Done;
        telemetry_cb(1.0, &format!("Roblox Studio active (PID {})!", pid), stages);

        // 4. Stamp fast local state & protocol registration synchronously; run network update check off-thread
        if !cfg!(test) && !crate::launcher::gpu_driver::is_test_harness_active() {
            if config.register_studio_protocol {
                let oxidestrap_exe = crate::installer::Installer::get_target_exe_path();
                if crate::installer::registry::RegistryManager::is_registered(&oxidestrap_exe)
                    && !crate::installer::registry::RegistryManager::is_studio_registered(
                        &oxidestrap_exe,
                    )
                {
                    let _ =
                        crate::installer::registry::RegistryManager::register_studio_protocols(
                            &oxidestrap_exe,
                        );
                }
            }

            if !crate::config::Paths::has_test_roblox_studio_dir() {
                let _lock = crate::config::ConfigFileLock::acquire();
                let mut state = AppState::load_raw();
                if state.cached_studio_dir.as_ref() != Some(&studio.version_dir)
                    || state.cached_studio_exe.as_ref() != Some(&studio.exe_path)
                    || state.cached_studio_version.as_ref() != Some(&studio.version_name)
                {
                    state.cached_studio_dir = Some(studio.version_dir.clone());
                    state.cached_studio_exe = Some(studio.exe_path.clone());
                    state.cached_studio_version = Some(studio.version_name.clone());
                    let _ = state.save_cache_fast();
                }
            }

            if config.fast_launch_cache_enabled && !suppress_update_toast {
                let version_name_clone = studio.version_name.clone();
                let config_clone = config.clone();
                thread::spawn(move || {
                    Self::background_studio_version_verifier(version_name_clone, &config_clone);
                });
            }
        }

        Ok(LaunchResult {
            success: true,
            version_hash: studio.version_name,
            message: "Roblox Studio launched successfully with pre-configured FastFlags.".to_string(),
            child_pid: Some(pid),
        })
    }

    /// Launches Roblox Studio with pre-injected FastFlags and optional local place file (.rbxl / .rbxlx)
    #[allow(dead_code)]
    pub fn launch_studio(
        place_path: Option<&Path>,
        config: &AppConfig,
    ) -> Result<LaunchResult, String> {
        let params = LaunchParams::from_studio_place(place_path);
        Self::launch_studio_with_params(&params, config, |_, _| {})
    }

    /// Resolves `rustudio.exe` from an explicit custom path first, then candidate install paths.
    pub fn resolve_rustudio_exe_in_candidates(
        custom: Option<&Path>,
        candidates: &[PathBuf],
    ) -> Option<PathBuf> {
        if let Some(p) = custom {
            if !p.as_os_str().is_empty() && p.is_file() {
                return Some(p.to_path_buf());
            }
        }
        candidates.iter().find(|p| p.is_file()).cloned()
    }

    /// Auto-detects `rustudio.exe` from user config, official Windows install locations, and `PATH`.
    pub fn resolve_rustudio_exe(config: &AppConfig) -> Option<PathBuf> {
        let custom = config
            .rustudio_exe_path
            .as_deref()
            .filter(|p| !p.as_os_str().is_empty());
        let mut candidates: Vec<PathBuf> = Vec::with_capacity(8);
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let local_p = PathBuf::from(local);
            candidates.push(local_p.join("Programs").join("rustudio").join("rustudio.exe"));
            candidates.push(local_p.join("rustudio").join("rustudio.exe"));
        }
        if let Ok(pf) = std::env::var("ProgramFiles") {
            candidates.push(PathBuf::from(pf).join("rustudio").join("rustudio.exe"));
        }
        if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
            candidates.push(PathBuf::from(pf86).join("rustudio").join("rustudio.exe"));
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            candidates.push(
                PathBuf::from(profile)
                    .join(".cargo")
                    .join("bin")
                    .join("rustudio.exe"),
            );
        }
        if let Some(path_env) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_env) {
                if !dir.as_os_str().is_empty() {
                    candidates.push(dir.join("rustudio.exe"));
                }
            }
        }
        Self::resolve_rustudio_exe_in_candidates(custom, &candidates)
    }

    /// Determines whether a Studio launch should route to RuStudio instead of official `RobloxStudioBeta.exe`.
    /// OAuth callbacks (`roblox-studio-auth:`), `--safe-mode`, `--official-studio`, and official Studio
    /// update installs always stay on official Roblox Studio.
    pub fn should_route_studio_to_rustudio(
        params: &LaunchParams,
        config: &AppConfig,
    ) -> Option<PathBuf> {
        if !params.is_studio
            || params.force_official_studio
            || params.is_studio_auth()
            || params.safe_mode
            || params.install_and_play_update
        {
            return None;
        }
        if !params.force_rustudio && !config.use_rustudio_for_studio {
            return None;
        }
        Self::resolve_rustudio_exe(config)
    }

    fn rustudio_has_own_studio_content() -> bool {
        std::env::var("LOCALAPPDATA")
            .ok()
            .map(|local| {
                PathBuf::from(local)
                    .join("rustudio")
                    .join("studio")
                    .join(".rustudio-studio-version")
                    .is_file()
            })
            .unwrap_or(false)
    }

    /// Launches RuStudio directly for a blank start, local `.rbxl`/`.rbxlx`/`.rbxm`/`.rbxmx` file,
    /// or Roblox website Edit place (`--open-roblox <place_id>` with automatic Team Create support).
    pub fn launch_rustudio_with_telemetry(
        params: &LaunchParams,
        config: &AppConfig,
        explicit_exe: Option<PathBuf>,
        preloaded_state: Option<&AppState>,
        mut telemetry_cb: impl FnMut(f32, &str, [StageState; 4]),
    ) -> Result<LaunchResult, String> {
        let mut stages = [
            StageState::Active,
            StageState::Pending,
            StageState::Pending,
            StageState::Pending,
        ];
        telemetry_cb(0.15, "Locating RuStudio executable...", stages);

        let exe_path = match explicit_exe.or_else(|| Self::resolve_rustudio_exe(config)) {
            Some(p) if p.is_file() => p,
            _ => {
                let msg = "RuStudio (rustudio.exe) was not found. Install RuStudio or select its path in Setup & Maintenance -> Updates & Install.".to_string();
                stages[0] = StageState::Failed;
                telemetry_cb(0.15, &msg, stages);
                return Err(msg);
            }
        };

        if let Some(ref place_str) = params.local_place_file {
            let p = Path::new(place_str);
            if !p.is_file() {
                let msg = format!("Roblox Studio file does not exist: {}", p.display());
                stages[0] = StageState::Failed;
                telemetry_cb(0.20, &msg, stages);
                return Err(msg);
            }
        }

        stages[0] = StageState::Done;
        stages[1] = StageState::Done;
        stages[2] = StageState::Done;
        stages[3] = StageState::Active;

        let args = params.to_rustudio_exec_args();
        let launch_desc = if let Some(ref place) = params.local_place_file {
            let fname = Path::new(place)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file");
            format!("Opening {} in RuStudio...", fname)
        } else if let Some(pid) = params.place_id {
            format!("Opening Place #{} in RuStudio...", pid)
        } else {
            "Launching RuStudio...".to_string()
        };
        telemetry_cb(0.85, &launch_desc, stages);

        let mut cmd = Command::new(&exe_path);
        cmd.args(&args);
        if let Some(parent_dir) = exe_path.parent() {
            if parent_dir.is_dir() {
                cmd.current_dir(parent_dir);
            }
        }
        // If RuStudio hasn't downloaded its own 60 MB Studio content yet, reuse local official Studio content.
        if !cfg!(test)
            && !crate::launcher::gpu_driver::is_test_harness_active()
            && std::env::var_os("RUSTUDIO_STUDIO_DIR").is_none()
            && !Self::rustudio_has_own_studio_content()
        {
            let official_studio = match preloaded_state {
                Some(st) => RobloxUpdater::find_local_studio_with_state(st),
                None => RobloxUpdater::find_local_studio(),
            };
            if let Some(s) = official_studio {
                if s.version_dir.is_dir() {
                    cmd.env("RUSTUDIO_STUDIO_DIR", &s.version_dir);
                }
            }
        }
        cmd.stdin(std::process::Stdio::null());
        cmd.stdout(std::process::Stdio::null());
        cmd.stderr(std::process::Stdio::null());

        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let msg = format!("Failed to spawn RuStudio ({}): {}", exe_path.display(), e);
                stages[3] = StageState::Failed;
                telemetry_cb(0.85, &msg, stages);
                return Err(msg);
            }
        };

        let pid = child.id();
        crate::launcher::process::apply_process_qos(pid, config.high_priority_process);

        // Keep roblox-studio:// protocol bound to OxideStrap so website Edit links stay routed to RuStudio
        if !cfg!(test)
            && !crate::launcher::gpu_driver::is_test_harness_active()
            && config.register_studio_protocol
        {
            let oxidestrap_exe = crate::installer::Installer::get_target_exe_path();
            if crate::installer::registry::RegistryManager::is_registered(&oxidestrap_exe)
                && !crate::installer::registry::RegistryManager::is_studio_registered(
                    &oxidestrap_exe,
                )
            {
                let _ = crate::installer::registry::RegistryManager::register_studio_protocols(
                    &oxidestrap_exe,
                );
            }
        }

        stages[3] = StageState::Done;
        let done_msg = if let Some(pid_num) = params.place_id {
            format!("RuStudio opened Place #{} (PID {})!", pid_num, pid)
        } else {
            format!("RuStudio launched (PID {})!", pid)
        };
        telemetry_cb(1.0, &done_msg, stages);

        Ok(LaunchResult {
            success: true,
            version_hash: "RuStudio".to_string(),
            message: done_msg,
            child_pid: Some(pid),
        })
    }

    /// Background thread to verify Roblox Studio version without delaying launch
    pub fn background_studio_version_verifier(current_studio_version: String, config: &AppConfig) {
        if let Ok(remote) =
            crate::launcher::updater::RobloxStudioUpdater::fetch_latest_studio_version()
        {
            if remote.client_version_upload != current_studio_version {
                println!(
                    "[OxideStrap Background] Newer Roblox Studio build available: {} (currently running: {})",
                    remote.client_version_upload, current_studio_version
                );
                let should_notify = {
                    let _lock = crate::config::ConfigFileLock::acquire();
                    let mut state = AppState::load_raw();
                    state.last_studio_version_check = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    let notify = config.auto_alert_roblox_update
                        && state.last_notified_studio_version.as_deref()
                            != Some(&remote.client_version_upload);
                    if notify {
                        state.last_notified_studio_version =
                            Some(remote.client_version_upload.clone());
                    }
                    let _ = state.save();
                    notify
                };
                if should_notify {
                    let title = "Roblox Studio Update Available";
                    let msg = format!(
                        "A new Roblox Studio build ({}) has been released! Open OxideStrap to update.",
                        remote.client_version_upload
                    );
                    crate::launcher::notification::OsNotifier::send_notification(title, &msg);
                }
            }
        }
    }
}

#[allow(dead_code)]
pub struct StudioLaunchEngine;

impl StudioLaunchEngine {
    #[allow(dead_code)]
    pub fn launch(
        place_path: Option<&Path>,
        config: &AppConfig,
    ) -> Result<LaunchResult, String> {
        FastLaunchEngine::launch_studio(place_path, config)
    }

    #[allow(dead_code)]
    pub fn build_args(place_path: Option<&Path>) -> Vec<std::ffi::OsString> {
        FastLaunchEngine::build_studio_args(place_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_build_studio_args_empty_and_with_place() {
        // Without place file -> empty args (opens start page)
        let empty_args = FastLaunchEngine::build_studio_args(None);
        assert!(empty_args.is_empty());

        // With place file -> -task EditFile -localPlaceFile <path>
        let place = Path::new(r"C:\Projects\Roblox\Game.rbxl");
        let args = FastLaunchEngine::build_studio_args(Some(place));
        assert_eq!(args.len(), 4);
        assert_eq!(args[0], "-task");
        assert_eq!(args[1], "EditFile");
        assert_eq!(args[2], "-localPlaceFile");
        assert_eq!(args[3], place.as_os_str());

        // Via StudioLaunchEngine
        let alias_args = StudioLaunchEngine::build_args(Some(place));
        assert_eq!(alias_args, args);
    }

    fn wait_for_child_exit(pid: Option<u32>) {
        #[cfg(windows)]
        if let Some(pid) = pid {
            unsafe {
                const SYNCHRONIZE: u32 = 0x00100000;
                let h = windows_sys::Win32::System::Threading::OpenProcess(SYNCHRONIZE, 0, pid);
                if !h.is_null() {
                    windows_sys::Win32::System::Threading::WaitForSingleObject(h, 2000);
                    windows_sys::Win32::Foundation::CloseHandle(h);
                }
            }
        }
    }

    struct StudioSandboxGuard {
        _proc: crate::launcher::process::ProcessTestGuard,
        temp_dir: PathBuf,
        ox_dir: PathBuf,
    }

    impl StudioSandboxGuard {
        fn new(tag: &str) -> Self {
            let _proc = crate::launcher::process::ProcessTestGuard::acquire();
            let temp_dir = std::env::temp_dir().join(format!("{}_{}", tag, std::process::id()));
            let ox_dir = std::env::temp_dir().join(format!("{}_ox_{}", tag, std::process::id()));
            let _ = fs::remove_dir_all(&temp_dir);
            let _ = fs::remove_dir_all(&ox_dir);
            fs::create_dir_all(&temp_dir).unwrap();
            fs::create_dir_all(&ox_dir).unwrap();
            crate::config::Paths::set_test_oxidestrap_dir(Some(ox_dir.clone()));
            crate::config::Paths::set_test_roblox_studio_dir(Some(temp_dir.clone()));
            Self { _proc, temp_dir, ox_dir }
        }
    }

    impl Drop for StudioSandboxGuard {
        fn drop(&mut self) {
            crate::config::Paths::set_test_roblox_studio_dir(None);
            crate::config::Paths::set_test_oxidestrap_dir(None);
            let _ = fs::remove_dir_all(&self.temp_dir);
            let _ = fs::remove_dir_all(&self.ox_dir);
        }
    }

    #[test]
    fn test_studio_launch_mock_execution() {
        let sb = StudioSandboxGuard::new("test_studio_launch");
        let temp_dir = &sb.temp_dir;

        // Copy a harmless Windows system binary that exits immediately to act as RobloxStudioBeta.exe
        let studio_fake_exe = temp_dir.join("RobloxStudioBeta.exe");
        let sys_exe = Path::new(r"C:\Windows\System32\where.exe");
        if sys_exe.is_file() {
            fs::copy(sys_exe, &studio_fake_exe).expect("Must copy test binary");
        } else {
            let cmd_exe = Path::new(r"C:\Windows\System32\cmd.exe");
            fs::copy(cmd_exe, &studio_fake_exe).expect("Must copy test binary");
        }

        let mut config = AppConfig::default();
        config.target_fps = 165;
        config.custom_flags.insert("FFlagStudioIntegrationTest".to_string(), serde_json::json!("Active"));

        let result = FastLaunchEngine::launch_studio(None, &config)
            .expect("Studio launch must succeed with valid binary");
        wait_for_child_exit(result.child_pid);

        assert!(result.success);
        assert!(result.child_pid.is_some());
        assert!(result.child_pid.unwrap() > 0);

        // FastFlags must be injected into Studio's ClientAppSettings.json
        let settings_file = temp_dir.join("ClientSettings").join("ClientAppSettings.json");
        assert!(settings_file.is_file(), "ClientAppSettings.json must be injected");
        let content = fs::read_to_string(&settings_file).unwrap();
        assert!(content.contains("\"DFIntTaskSchedulerTargetFps\": 165"));

        // AppSettings.xml must be generated
        assert!(temp_dir.join("AppSettings.xml").is_file(), "AppSettings.xml must exist");

        // Verify StudioLaunchEngine alias works
        let alias_res = StudioLaunchEngine::launch(None, &config)
            .expect("StudioLaunchEngine alias must succeed");
        wait_for_child_exit(alias_res.child_pid);
        assert!(alias_res.success);
    }

    #[test]
    fn test_studio_real_stage_telemetry_and_failure_attribution() {
        let sb = StudioSandboxGuard::new("test_studio_telemetry");
        let temp_dir = &sb.temp_dir;

        let studio_fake_exe = temp_dir.join("RobloxStudioBeta.exe");
        let sys_exe = Path::new(r"C:\Windows\System32\where.exe");
        if sys_exe.is_file() {
            fs::copy(sys_exe, &studio_fake_exe).unwrap();
        } else {
            fs::copy(r"C:\Windows\System32\cmd.exe", &studio_fake_exe).unwrap();
        }

        let config = AppConfig::default();
        let params = LaunchParams::from_studio_place(None);
        let mut transitions: Vec<[StageState; 4]> = Vec::new();
        let launch_res = FastLaunchEngine::launch_studio_with_telemetry(&params, &config, |_pct, _msg, stages| {
            if transitions.last() != Some(&stages) {
                transitions.push(stages);
            }
        })
        .expect("Studio launch telemetry test should succeed");
        wait_for_child_exit(launch_res.child_pid);

        assert!(transitions.contains(&[
            StageState::Active,
            StageState::Pending,
            StageState::Pending,
            StageState::Pending,
        ]));
        assert!(transitions.contains(&[
            StageState::Done,
            StageState::Active,
            StageState::Pending,
            StageState::Pending,
        ]));
        assert!(transitions.contains(&[
            StageState::Done,
            StageState::Done,
            StageState::Active,
            StageState::Pending,
        ]));
        assert!(transitions.contains(&[
            StageState::Done,
            StageState::Done,
            StageState::Done,
            StageState::Active,
        ]));
        assert_eq!(
            transitions.last().copied(),
            Some([
                StageState::Done,
                StageState::Done,
                StageState::Done,
                StageState::Done,
            ])
        );

        // Missing .rbxlx place file must fail stage 0 cleanly without lighting stage 1..3
        let bad_place = temp_dir.join("missing_place.rbxl");
        let bad_params = LaunchParams::from_studio_place(Some(&bad_place));
        let mut bad_transitions: Vec<[StageState; 4]> = Vec::new();
        let err = FastLaunchEngine::launch_studio_with_telemetry(&bad_params, &config, |_pct, _msg, stages| {
            bad_transitions.push(stages);
        });
        assert!(err.is_err());
        assert_eq!(
            bad_transitions.last().copied(),
            Some([
                StageState::Failed,
                StageState::Pending,
                StageState::Pending,
                StageState::Pending,
            ])
        );
    }

    #[test]
    fn test_studio_parallel_pre_spawn_stages_complete_cleanly() {
        let sb = StudioSandboxGuard::new("test_studio_parallel");
        let temp_dir = &sb.temp_dir;

        let studio_fake_exe = temp_dir.join("RobloxStudioBeta.exe");
        let sys_exe = Path::new(r"C:\Windows\System32\where.exe");
        if sys_exe.is_file() {
            fs::copy(sys_exe, &studio_fake_exe).unwrap();
        } else {
            fs::copy(r"C:\Windows\System32\cmd.exe", &studio_fake_exe).unwrap();
        }

        let mut config = AppConfig::default();
        config.target_fps = 240;
        let params = LaunchParams::from_studio_place(None);

        let t0 = std::time::Instant::now();
        let res = FastLaunchEngine::launch_studio_with_telemetry(&params, &config, |_pct, _msg, _stages| {})
            .expect("Parallel Studio launch must succeed");
        wait_for_child_exit(res.child_pid);
        let elapsed = t0.elapsed();

        assert!(res.success);
        assert!(temp_dir.join("AppSettings.xml").is_file());
        assert!(temp_dir.join("ClientSettings").join("ClientAppSettings.json").is_file());
        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "Isolated parallel Studio launch unexpectedly slow: {:?}",
            elapsed
        );
    }

    #[test]
    fn test_safe_mode_launch_strips_flags_and_mods_without_mutating_user_config() {
        let _proc = crate::launcher::process::ProcessTestGuard::acquire();
        struct SafeModeSandbox {
            root: PathBuf,
        }
        impl Drop for SafeModeSandbox {
            fn drop(&mut self) {
                crate::config::Paths::set_test_oxidestrap_dir(None);
                crate::config::Paths::set_test_roblox_versions_dir(None);
                let _ = fs::remove_dir_all(&self.root);
            }
        }

        let root = std::env::temp_dir().join(format!(
            "oxidestrap_safe_mode_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let ox_dir = root.join("OxideStrap");
        let versions_dir = root.join("Versions");
        let version_dir = versions_dir.join("version-safemode-001");
        fs::create_dir_all(version_dir.join("content").join("fonts").join("families")).unwrap();
        fs::create_dir_all(version_dir.join("content").join("sounds")).unwrap();
        fs::create_dir_all(
            version_dir
                .join("content")
                .join("textures")
                .join("Cursors")
                .join("KeyboardMouse"),
        )
        .unwrap();
        let _guard = SafeModeSandbox { root: root.clone() };

        crate::config::Paths::set_test_oxidestrap_dir(Some(ox_dir.clone()));
        crate::config::Paths::set_test_roblox_versions_dir(Some(versions_dir.clone()));

        let fake_exe = version_dir.join("RobloxPlayerBeta.exe");
        let sys_exe = Path::new(r"C:\Windows\System32\where.exe");
        if sys_exe.is_file() {
            fs::copy(sys_exe, &fake_exe).unwrap();
        } else {
            fs::copy(r"C:\Windows\System32\cmd.exe", &fake_exe).unwrap();
        }
        let exe_bytes_before = fs::read(&fake_exe).unwrap();

        // Seed vanilla files inside version_dir
        let vanilla_font_file = version_dir.join("content").join("fonts").join("BuilderSans-Regular.otf");
        let vanilla_ouch = version_dir.join("content").join("sounds").join("ouch.ogg");
        let vanilla_cursor = version_dir
            .join("content")
            .join("textures")
            .join("Cursors")
            .join("KeyboardMouse")
            .join("ArrowCursor.png");
        let vanilla_terrain = version_dir.join("content").join("textures").join("terrain.png");

        let mut vanilla_sound_bytes = b"OggS_VANILLA_PUFF_".to_vec();
        vanilla_sound_bytes.resize(1200, b'V');

        fs::write(&vanilla_font_file, b"VANILLA_FONT_BYTES").unwrap();
        fs::write(&vanilla_ouch, &vanilla_sound_bytes).unwrap();
        fs::write(&vanilla_cursor, b"\x89PNG\r\n\x1a\nVANILLA_CURSOR").unwrap();
        fs::write(&vanilla_terrain, b"VANILLA_TERRAIN_PNG").unwrap();

        // Seed user mods & config
        let pack_dir = ox_dir.join("mods").join("packs").join("SkyPack").join("content").join("textures");
        fs::create_dir_all(&pack_dir).unwrap();
        fs::write(pack_dir.join("sky.png"), b"PACK_SKY_MOD").unwrap();
        fs::write(pack_dir.join("terrain.png"), b"PACK_TERRAIN_OVERRIDE").unwrap();

        let loose_dir = ox_dir.join("mods").join("content").join("textures");
        fs::create_dir_all(&loose_dir).unwrap();
        fs::write(loose_dir.join("loose.png"), b"LOOSE_MOD_PNG").unwrap();

        let custom_font_src = root.join("UserFont.ttf");
        fs::write(&custom_font_src, b"USER_CUSTOM_FONT").unwrap();

        let mut cfg = AppConfig::default();
        cfg.target_fps = 360;
        cfg.font_theme = crate::config::FontTheme::Custom;
        cfg.custom_font_path = Some(custom_font_src.to_string_lossy().into_owned());
        cfg.sound_theme = crate::config::SoundTheme::ClassicOof;
        cfg.cursor_theme = crate::config::CursorTheme::Crosshair;
        cfg.custom_flags.insert("FFlagUserCustomTest".to_string(), serde_json::json!("True"));
        cfg.save().unwrap();
        fs::write(crate::config::Paths::studio_flags_file(), r#"{"FFlagStudioKeep":"True"}"#).unwrap();

        // Deploy normal FastFlags & Mods first
        FastFlagManager::apply_to_version(&version_dir, &cfg).unwrap();
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert!(version_dir.join("ClientSettings").join("ClientAppSettings.json").is_file());
        assert_eq!(fs::read(&vanilla_font_file).unwrap(), b"USER_CUSTOM_FONT");
        assert_eq!(fs::read(&vanilla_terrain).unwrap(), b"PACK_TERRAIN_OVERRIDE");
        assert!(version_dir.join("content").join("textures").join("sky.png").is_file());
        assert!(version_dir.join("content").join("textures").join("loose.png").is_file());

        let cfg_bytes_before = fs::read(crate::config::Paths::config_file()).unwrap();
        let studio_bytes_before = fs::read(crate::config::Paths::studio_flags_file()).unwrap();

        // Launch in Safe Mode!
        let mut safe_params = LaunchParams::default();
        safe_params.safe_mode = true;
        let res = FastLaunchEngine::launch_with_telemetry(&safe_params, &cfg, |_p, _m, _s| {})
            .expect("Safe mode launch must succeed");
        wait_for_child_exit(res.child_pid);
        assert!(res.success);

        // ClientAppSettings.json must be removed (NOT `{}`)
        assert!(
            !version_dir
                .join("ClientSettings")
                .join("ClientAppSettings.json")
                .exists()
        );
        // Vanilla assets & overwritten texture restored; added mod files removed
        assert_eq!(fs::read(&vanilla_font_file).unwrap(), b"VANILLA_FONT_BYTES");
        assert_eq!(fs::read(&vanilla_ouch).unwrap(), vanilla_sound_bytes);
        assert_eq!(fs::read(&vanilla_cursor).unwrap(), b"\x89PNG\r\n\x1a\nVANILLA_CURSOR");
        assert_eq!(fs::read(&vanilla_terrain).unwrap(), b"VANILLA_TERRAIN_PNG");
        assert!(!version_dir.join("content").join("textures").join("sky.png").exists());
        assert!(!version_dir.join("content").join("textures").join("loose.png").exists());

        // Executable and saved user configuration/mods untouched
        assert_eq!(fs::read(&fake_exe).unwrap(), exe_bytes_before);
        assert_eq!(fs::read(crate::config::Paths::config_file()).unwrap(), cfg_bytes_before);
        assert_eq!(fs::read(crate::config::Paths::studio_flags_file()).unwrap(), studio_bytes_before);
        assert_eq!(fs::read(pack_dir.join("sky.png")).unwrap(), b"PACK_SKY_MOD");
        assert_eq!(fs::read(loose_dir.join("loose.png")).unwrap(), b"LOOSE_MOD_PNG");

        // Live flags helper still reconstructs user's saved custom flags from config.json
        let (reconstructed, _) = FastFlagManager::get_live_flags_json(&cfg, Some(&version_dir));
        assert!(reconstructed.contains("FFlagUserCustomTest"));
    }

    #[test]
    fn test_evaluate_launch_update_decision_all_branches() {
        // 1. Newer remote version with auto-update ON -> prompt UpdateAvailable
        assert_eq!(
            evaluate_launch_update_decision(
                false,
                true,
                false,
                Some("version-old001"),
                Some("version-new002"),
                "LIVE",
            ),
            LaunchUpdateCheckOutcome::UpdateAvailable {
                current_version: "version-old001".to_string(),
                latest_version: "version-new002".to_string(),
                channel: "LIVE".to_string(),
            }
        );

        // 2. Already up-to-date (case-insensitive) -> UpToDate
        assert_eq!(
            evaluate_launch_update_decision(
                false,
                true,
                false,
                Some("version-abc123"),
                Some("VERSION-ABC123"),
                "LIVE",
            ),
            LaunchUpdateCheckOutcome::UpToDate
        );

        // 3. Offline / CDN timeout while local exists -> graceful UpToDate fallback
        assert_eq!(
            evaluate_launch_update_decision(
                false,
                true,
                false,
                Some("version-abc123"),
                None,
                "LIVE",
            ),
            LaunchUpdateCheckOutcome::UpToDate
        );

        // 4. Auto-update disabled -> Skipped
        assert_eq!(
            evaluate_launch_update_decision(
                false,
                false,
                false,
                Some("version-old001"),
                Some("version-new002"),
                "LIVE",
            ),
            LaunchUpdateCheckOutcome::Skipped
        );

        // 5. Player version explicitly pinned -> Skipped (respects rollback pin)
        assert_eq!(
            evaluate_launch_update_decision(
                false,
                true,
                true,
                Some("version-pinned"),
                Some("version-new002"),
                "LIVE",
            ),
            LaunchUpdateCheckOutcome::Skipped
        );

        // 6. Studio OAuth callback -> always Skipped immediately
        assert_eq!(
            evaluate_launch_update_decision(
                true,
                true,
                false,
                Some("version-old001"),
                Some("version-new002"),
                "LIVE",
            ),
            LaunchUpdateCheckOutcome::Skipped
        );

        // 7. No local installation -> MissingLocal (installs directly inside Splash)
        assert_eq!(
            evaluate_launch_update_decision(
                false,
                false,
                false,
                None,
                Some("version-latest"),
                "LIVE",
            ),
            LaunchUpdateCheckOutcome::MissingLocal {
                latest_version: Some("version-latest".to_string()),
                channel: "LIVE".to_string(),
            }
        );
    }

    #[test]
    fn test_launch_update_check_10min_ttl_hit_miss_and_stamp() {
        struct TtlSandboxGuard(PathBuf);
        impl Drop for TtlSandboxGuard {
            fn drop(&mut self) {
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let ox_dir = std::env::temp_dir().join(format!(
            "oxidestrap_update_ttl_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&ox_dir);
        fs::create_dir_all(&ox_dir).unwrap();
        let _guard = TtlSandboxGuard(ox_dir.clone());
        crate::config::Paths::set_test_oxidestrap_dir(Some(ox_dir));

        let mut cfg = AppConfig::default();
        cfg.auto_update_roblox_player = true;
        cfg.pinned_player_version = None;
        let params = LaunchParams::default();
        let local_ver = "version-ttl-001";
        let t0: u64 = 1_750_000_000;

        // 1. Fresh sandbox (last_version_check == 0): TTL miss -> invokes live fetcher and stamps TTL
        let mut fetch_calls = 0usize;
        let out_cold = FastLaunchEngine::check_launch_update_status_with_fetcher(
            &params,
            &cfg,
            Some(local_ver),
            t0,
            |_| {
                fetch_calls += 1;
                Some(local_ver.to_string())
            },
        );
        assert_eq!(out_cold, LaunchUpdateCheckOutcome::UpToDate);
        assert_eq!(fetch_calls, 1);
        let stamped = AppState::load_raw();
        assert_eq!(stamped.cached_version_guid.as_deref(), Some(local_ver));
        assert_eq!(stamped.last_version_check, t0);

        // 2. Within 90-second auto-update TTL (+45s): TTL hit -> skips live fetcher completely
        let out_hit = FastLaunchEngine::check_launch_update_status_with_fetcher(
            &params,
            &cfg,
            Some(local_ver),
            t0 + 45,
            |_| {
                fetch_calls += 1;
                Some("version-newer-should-not-be-fetched".to_string())
            },
        );
        assert_eq!(out_hit, LaunchUpdateCheckOutcome::UpToDate);
        assert_eq!(fetch_calls, 1, "TTL hit must skip blocking HTTPS fetch");

        // 3. Explicit --install-and-play bypasses TTL even inside 90-second window
        let mut install_params = LaunchParams::default();
        install_params.install_and_play_update = true;
        let out_force = FastLaunchEngine::check_launch_update_status_with_fetcher(
            &install_params,
            &cfg,
            Some(local_ver),
            t0 + 50,
            |_| {
                fetch_calls += 1;
                Some("version-ttl-002".to_string())
            },
        );
        assert_eq!(
            out_force,
            LaunchUpdateCheckOutcome::UpdateAvailable {
                current_version: local_ver.to_string(),
                latest_version: "version-ttl-002".to_string(),
                channel: "LIVE".to_string(),
            }
        );
        assert_eq!(fetch_calls, 2);

        // 4. After 90-second auto-update TTL expires (+90s): TTL miss -> invokes live fetcher again
        let out_expired = FastLaunchEngine::check_launch_update_status_with_fetcher(
            &params,
            &cfg,
            Some(local_ver),
            t0 + LAUNCH_AUTO_UPDATE_TTL_SECS,
            |_| {
                fetch_calls += 1;
                Some("version-ttl-002".to_string())
            },
        );
        assert_eq!(
            out_expired,
            LaunchUpdateCheckOutcome::UpdateAvailable {
                current_version: local_ver.to_string(),
                latest_version: "version-ttl-002".to_string(),
                channel: "LIVE".to_string(),
            }
        );
        assert_eq!(fetch_calls, 3);

        // 5. Offline / timeout live fetch (None) must NOT stamp last_version_check
        let mut state_reset = AppState::load_raw();
        state_reset.cached_version_guid = None;
        state_reset.last_version_check = 0;
        state_reset.save().unwrap();

        let out_offline = FastLaunchEngine::check_launch_update_status_with_fetcher(
            &params,
            &cfg,
            Some(local_ver),
            t0 + 700,
            |_| {
                fetch_calls += 1;
                None
            },
        );
        assert_eq!(out_offline, LaunchUpdateCheckOutcome::UpToDate);
        assert_eq!(fetch_calls, 4);
        assert_eq!(AppState::load_raw().last_version_check, 0);

        // 6. Helper check for try_resolve_launch_update_locally with fresh vs >90s stale stamp
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let mut fresh_state = AppState::load_raw();
        fresh_state.cached_version_guid = Some(local_ver.to_string());
        fresh_state.last_version_check = now_secs;
        fresh_state.save().unwrap();
        assert_eq!(
            FastLaunchEngine::try_resolve_launch_update_locally(&params, &cfg, Some(local_ver)),
            Some(LaunchUpdateCheckOutcome::UpToDate)
        );
        // 95 seconds old exceeds 90s auto-update TTL -> must trigger live check (None)
        fresh_state.last_version_check = now_secs.saturating_sub(LAUNCH_AUTO_UPDATE_TTL_SECS + 5);
        fresh_state.save().unwrap();
        assert_eq!(
            FastLaunchEngine::try_resolve_launch_update_locally(&params, &cfg, Some(local_ver)),
            None
        );
        // Different local version than cached_version_guid must miss local TTL
        fresh_state.last_version_check = now_secs;
        fresh_state.save().unwrap();
        assert_eq!(
            FastLaunchEngine::try_resolve_launch_update_locally(
                &params,
                &cfg,
                Some("version-other-999"),
            ),
            None
        );
    }

    #[test]
    fn test_spawn_priority_flags_explicit_normal_and_above_normal() {
        let mut cfg = AppConfig::default();
        cfg.high_priority_process = true;
        assert_eq!(
            compute_spawn_priority_creation_flags(&cfg, false),
            ABOVE_NORMAL_PRIORITY_CLASS_FLAG
        );
        // Safe mode must explicitly pass NORMAL_PRIORITY_CLASS (never 0 / inherited BELOW_NORMAL)
        assert_eq!(
            compute_spawn_priority_creation_flags(&cfg, true),
            NORMAL_PRIORITY_CLASS_FLAG
        );

        cfg.high_priority_process = false;
        assert_eq!(
            compute_spawn_priority_creation_flags(&cfg, false),
            NORMAL_PRIORITY_CLASS_FLAG
        );
        assert_eq!(
            compute_spawn_priority_creation_flags(&cfg, true),
            NORMAL_PRIORITY_CLASS_FLAG
        );
    }

    #[test]
    fn test_spawn_creation_flags_with_threads_startup_burst_and_safe_mode() {
        let base = CREATE_NEW_PROCESS_GROUP_FLAG | CREATE_DEFAULT_ERROR_MODE_FLAG;
        let mut cfg = AppConfig::default();
        cfg.high_priority_process = true;

        // >= 6 logical threads (non-Safe-Mode) -> HIGH_PRIORITY_CLASS + burst armed
        assert_eq!(
            compute_spawn_creation_flags_with_threads(&cfg, false, STARTUP_PRIORITY_BURST_MIN_THREADS),
            (base | HIGH_PRIORITY_CLASS_FLAG, true)
        );
        assert_eq!(
            compute_spawn_creation_flags_with_threads(&cfg, false, 16),
            (base | HIGH_PRIORITY_CLASS_FLAG, true)
        );

        // <= 4 logical threads (or 5) -> ABOVE_NORMAL_PRIORITY_CLASS + burst NOT armed
        assert_eq!(
            compute_spawn_creation_flags_with_threads(&cfg, false, 4),
            (base | ABOVE_NORMAL_PRIORITY_CLASS_FLAG, false)
        );
        assert_eq!(
            compute_spawn_creation_flags_with_threads(&cfg, false, 5),
            (base | ABOVE_NORMAL_PRIORITY_CLASS_FLAG, false)
        );

        // Safe Mode -> NORMAL_PRIORITY_CLASS even on 16-thread CPUs, burst NOT armed
        assert_eq!(
            compute_spawn_creation_flags_with_threads(&cfg, true, 16),
            (base | NORMAL_PRIORITY_CLASS_FLAG, false)
        );

        // high_priority_process disabled -> NORMAL_PRIORITY_CLASS regardless of thread count
        cfg.high_priority_process = false;
        assert_eq!(
            compute_spawn_creation_flags_with_threads(&cfg, false, 16),
            (base | NORMAL_PRIORITY_CLASS_FLAG, false)
        );
        assert_eq!(
            compute_spawn_creation_flags_with_threads(&cfg, false, 4),
            (base | NORMAL_PRIORITY_CLASS_FLAG, false)
        );
    }

    #[test]
    fn test_studio_90s_and_600s_update_check_ttl_and_deferred_stamp() {
        struct StudioTtlSandbox(PathBuf);
        impl Drop for StudioTtlSandbox {
            fn drop(&mut self) {
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let ox_dir = std::env::temp_dir().join(format!(
            "oxidestrap_studio_ttl_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&ox_dir);
        fs::create_dir_all(&ox_dir).unwrap();
        let _guard = StudioTtlSandbox(ox_dir.clone());
        crate::config::Paths::set_test_oxidestrap_dir(Some(ox_dir));

        let mut cfg = AppConfig::default();
        cfg.auto_update_roblox_studio = true;
        let studio_params = LaunchParams::from_studio_place(None);
        let local_ver = "version-studio-ttl-001";
        let t0: u64 = 1_760_000_000;

        // 1. Freshness helper respects 90s and 600s windows and case-insensitive GUID match
        let mut st = AppState::default();
        assert!(!is_studio_update_check_fresh_within(
            &st,
            local_ver,
            t0,
            LAUNCH_AUTO_UPDATE_TTL_SECS
        ));
        st.cached_studio_version = Some("VERSION-STUDIO-TTL-001".to_string());
        st.last_studio_version_check = t0;
        assert!(is_studio_update_check_fresh_within(
            &st,
            local_ver,
            t0 + 45,
            LAUNCH_AUTO_UPDATE_TTL_SECS
        ));
        assert!(!is_studio_update_check_fresh_within(
            &st,
            local_ver,
            t0 + LAUNCH_AUTO_UPDATE_TTL_SECS,
            LAUNCH_AUTO_UPDATE_TTL_SECS
        ));
        assert!(is_studio_update_check_fresh_within(
            &st,
            local_ver,
            t0 + 300,
            LAUNCH_UPDATE_TTL_SECS
        ));
        assert!(!is_studio_update_check_fresh_within(
            &st,
            "version-studio-other",
            t0 + 10,
            LAUNCH_AUTO_UPDATE_TTL_SECS
        ));

        // 2. Deferred stamp path returns stamp without touching disk until record_deferred_update_check_timestamp runs
        let mut fetches = 0usize;
        let (out_deferred, deferred_stamp) =
            FastLaunchEngine::check_launch_update_status_with_fetcher_and_state(
                &studio_params,
                &cfg,
                Some(local_ver),
                Some(&AppState::default()),
                t0,
                false,
                |_| {
                    fetches += 1;
                    Some(local_ver.to_string())
                },
            );
        assert_eq!(out_deferred, LaunchUpdateCheckOutcome::UpToDate);
        assert_eq!(fetches, 1);
        assert_eq!(
            deferred_stamp,
            Some((true, local_ver.to_string(), t0))
        );
        assert_eq!(
            AppState::load_raw().last_studio_version_check,
            0,
            "Deferred mode must not block pre-spawn writing state.json"
        );

        // 3. Flushing deferred stamp writes Studio TTL via save_cache_fast
        let (is_s, ver, ts) = deferred_stamp.unwrap();
        record_deferred_update_check_timestamp(is_s, &ver, ts);
        let persisted = AppState::load_raw();
        assert_eq!(persisted.cached_studio_version.as_deref(), Some(local_ver));
        assert_eq!(persisted.last_studio_version_check, t0);

        // 4. Within 90s TTL using preloaded state skips live fetcher completely
        let (out_hit, hit_stamp) =
            FastLaunchEngine::check_launch_update_status_with_fetcher_and_state(
                &studio_params,
                &cfg,
                Some(local_ver),
                Some(&persisted),
                t0 + 60,
                false,
                |_| {
                    fetches += 1;
                    Some("version-studio-newer".to_string())
                },
            );
        assert_eq!(out_hit, LaunchUpdateCheckOutcome::UpToDate);
        assert_eq!(hit_stamp, None);
        assert_eq!(fetches, 1);

        // 5. try_resolve_launch_update_locally_with_state resolves Studio locally with preloaded state
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let mut live_studio_state = AppState::default();
        live_studio_state.cached_studio_version = Some(local_ver.to_string());
        live_studio_state.last_studio_version_check = now_secs;
        assert_eq!(
            FastLaunchEngine::try_resolve_launch_update_locally_with_state(
                &studio_params,
                &cfg,
                Some(local_ver),
                Some(&live_studio_state),
            ),
            Some(LaunchUpdateCheckOutcome::UpToDate)
        );
        live_studio_state.last_studio_version_check =
            now_secs.saturating_sub(LAUNCH_AUTO_UPDATE_TTL_SECS + 5);
        assert_eq!(
            FastLaunchEngine::try_resolve_launch_update_locally_with_state(
                &studio_params,
                &cfg,
                Some(local_ver),
                Some(&live_studio_state),
            ),
            None
        );
    }

    #[test]
    fn test_studio_prepare_launch_stages_wraps_rbxmx_in_parallel() {
        let sb = StudioSandboxGuard::new("test_studio_parallel_wrap");
        let temp_dir = &sb.temp_dir;
        let studio_fake_exe = temp_dir.join("RobloxStudioBeta.exe");
        let sys_exe = Path::new(r"C:\Windows\System32\where.exe");
        if sys_exe.is_file() {
            fs::copy(sys_exe, &studio_fake_exe).unwrap();
        } else {
            fs::copy(r"C:\Windows\System32\cmd.exe", &studio_fake_exe).unwrap();
        }

        let model_path = temp_dir.join("SamplePart.rbxmx");
        fs::write(
            &model_path,
            "<roblox version=\"4\"><Item class=\"Part\" referent=\"RBX0\"><Properties><string name=\"Name\">Box</string></Properties></Item></roblox>",
        )
        .unwrap();

        let studio_info = crate::launcher::updater::RobloxStudioInfo {
            version_dir: temp_dir.clone(),
            exe_path: studio_fake_exe,
            version_name: "version-studio-wrap".to_string(),
        };
        let params = LaunchParams::from_studio_place(Some(&model_path));
        let cfg = AppConfig::default();
        let prep = FastLaunchEngine::prepare_studio_launch_stages(&studio_info, &params, &cfg);
        assert!(!prep.stage1_warn);
        assert!(!prep.stage2_warn);
        match prep.wrapped_local_place_file {
            Some(Ok((ref wrapped_path, was_wrapped, ref model_name, root_count))) => {
                assert!(was_wrapped);
                assert_eq!(model_name, "SamplePart.rbxmx");
                assert_eq!(root_count, 1);
                assert!(Path::new(wrapped_path).is_file());
            }
            other => panic!("Expected parallel wrapped .rbxmx outcome, got {:?}", other),
        }

        let launch_res = FastLaunchEngine::launch_studio_with_telemetry_prepared(
            &params,
            &cfg,
            Some(studio_info),
            Some(prep),
            true,
            |_pct, _msg, _stages| {},
        )
        .expect("Launch with pre-wrapped studio prep must succeed");
        wait_for_child_exit(launch_res.child_pid);
        assert!(launch_res.success);
    }

    #[test]
    fn test_player_channel_ttl_and_pinned_missing_local_resolution() {
        let now_secs: u64 = 1_760_000_000;
        let mut st = AppState::default();
        st.cached_version_guid = Some("version-ch-001".to_string());
        st.cached_version_channel = Some("LIVE".to_string());
        st.last_version_check = now_secs;

        // Matching channel hits TTL; switched channel misses TTL
        assert!(is_player_update_check_fresh_within(
            &st,
            "version-ch-001",
            "LIVE",
            now_secs + 30,
            LAUNCH_AUTO_UPDATE_TTL_SECS
        ));
        assert!(!is_player_update_check_fresh_within(
            &st,
            "version-ch-001",
            "zcanary",
            now_secs + 30,
            LAUNCH_AUTO_UPDATE_TTL_SECS
        ));

        // Missing local + valid pinned_player_version returns MissingLocal with pinned version (never latest)
        let mut cfg = AppConfig::default();
        cfg.roblox_channel = "zcanary".to_string();
        cfg.pinned_player_version = Some("version-pinned-123".to_string());
        let params = LaunchParams::default();
        assert_eq!(
            FastLaunchEngine::try_resolve_launch_update_locally_with_state(
                &params,
                &cfg,
                None,
                Some(&st),
            ),
            Some(LaunchUpdateCheckOutcome::MissingLocal {
                latest_version: Some("version-pinned-123".to_string()),
                channel: "zcanary".to_string(),
            })
        );

        let mut fetched = false;
        let (out, stamp) = FastLaunchEngine::check_launch_update_status_with_fetcher_and_state(
            &params,
            &cfg,
            None,
            Some(&st),
            now_secs,
            false,
            |_| {
                fetched = true;
                Some("version-latest-should-not-win".to_string())
            },
        );
        assert!(!fetched, "Valid pinned missing-local must not fetch latest version");
        assert_eq!(stamp, None);
        assert_eq!(
            out,
            LaunchUpdateCheckOutcome::MissingLocal {
                latest_version: Some("version-pinned-123".to_string()),
                channel: "zcanary".to_string(),
            }
        );

        // Invalid pinned version hash is rejected cleanly before download (isolated sandbox)
        let _proc = crate::launcher::process::ProcessTestGuard::acquire();
        struct PinSandbox(PathBuf);
        impl Drop for PinSandbox {
            fn drop(&mut self) {
                crate::config::Paths::set_test_roblox_versions_dir(None);
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_bad_pin_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let vers = root.join("Versions");
        let ox = root.join("OxideStrap");
        fs::create_dir_all(&vers).unwrap();
        fs::create_dir_all(&ox).unwrap();
        let _sb = PinSandbox(root);
        crate::config::Paths::set_test_roblox_versions_dir(Some(vers));
        crate::config::Paths::set_test_oxidestrap_dir(Some(ox));

        let mut bad_cfg = AppConfig::default();
        bad_cfg.pinned_player_version = Some("..\\LocalStorage".to_string());
        let err = FastLaunchEngine::launch_with_telemetry_prepared_with_state(
            &params,
            &bad_cfg,
            None,
            None,
            Some(&AppState::default()),
            None,
            true,
            |_, _, _| {},
        );
        match err {
            Err(msg) => assert!(msg.contains("Invalid pinned Roblox Player version"), "unexpected err: {}", msg),
            Ok(_) => panic!("Expected invalid pinned version hash to fail"),
        }
    }

    #[test]
    fn test_rustudio_resolution_routing_and_spawn() {
        let _proc = crate::launcher::process::ProcessTestGuard::acquire();
        struct RuStudioSandbox(PathBuf);
        impl Drop for RuStudioSandbox {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_rustudio_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let _sb = RuStudioSandbox(root.clone());

        let fake_custom = root.join("custom_rustudio.exe");
        let fake_cand = root.join("cand_rustudio.exe");
        let sys_bin = Path::new(r"C:\Windows\System32\where.exe");
        if sys_bin.is_file() {
            fs::copy(sys_bin, &fake_custom).unwrap();
        } else {
            fs::write(&fake_custom, b"stub").unwrap();
        }
        fs::write(&fake_cand, b"stub2").unwrap();

        // 1. Resolution priority: custom > candidate > none
        assert_eq!(
            FastLaunchEngine::resolve_rustudio_exe_in_candidates(
                Some(&fake_custom),
                &[fake_cand.clone()]
            ),
            Some(fake_custom.clone())
        );
        let missing = root.join("does_not_exist.exe");
        assert_eq!(
            FastLaunchEngine::resolve_rustudio_exe_in_candidates(
                Some(&missing),
                &[fake_cand.clone()]
            ),
            Some(fake_cand.clone())
        );
        assert_eq!(
            FastLaunchEngine::resolve_rustudio_exe_in_candidates(
                Some(&missing),
                &[root.join("also_missing.exe")]
            ),
            None
        );

        // 2. Routing safety gates
        let mut cfg = AppConfig::default();
        cfg.rustudio_exe_path = Some(fake_custom.clone());
        let edit_params = LaunchParams::parse(
            "roblox-studio:1+launchmode:edit+task:EditPlace+placeId:101225787418195",
        );

        // Disabled by default (opt-in)
        assert!(!cfg.use_rustudio_for_studio);
        assert!(FastLaunchEngine::should_route_studio_to_rustudio(&edit_params, &cfg).is_none());

        // Forced --rustudio routes even when opt-in toggle is off
        let mut forced_ru = edit_params.clone();
        forced_ru.force_rustudio = true;
        assert_eq!(
            FastLaunchEngine::should_route_studio_to_rustudio(&forced_ru, &cfg),
            Some(fake_custom.clone())
        );

        // Enabled routes website Edit URI to RuStudio
        cfg.use_rustudio_for_studio = true;
        assert_eq!(
            FastLaunchEngine::should_route_studio_to_rustudio(&edit_params, &cfg),
            Some(fake_custom.clone())
        );

        // OAuth callbacks ALWAYS stay on official Roblox Studio
        let auth_params = LaunchParams::parse("roblox-studio-auth:1+code:abc");
        assert!(FastLaunchEngine::should_route_studio_to_rustudio(&auth_params, &cfg).is_none());

        // Safe Mode, --official-studio, --install-and-play, and Player launches NEVER route to RuStudio
        let mut safe_edit = edit_params.clone();
        safe_edit.safe_mode = true;
        assert!(FastLaunchEngine::should_route_studio_to_rustudio(&safe_edit, &cfg).is_none());

        let mut official_edit = edit_params.clone();
        official_edit.force_official_studio = true;
        assert!(FastLaunchEngine::should_route_studio_to_rustudio(&official_edit, &cfg).is_none());

        let mut update_edit = edit_params.clone();
        update_edit.install_and_play_update = true;
        assert!(FastLaunchEngine::should_route_studio_to_rustudio(&update_edit, &cfg).is_none());

        let player_params = LaunchParams::parse("roblox://experiences/start?placeId=1818");
        assert!(FastLaunchEngine::should_route_studio_to_rustudio(&player_params, &cfg).is_none());

        // 3. End-to-end spawn via launch_studio_with_telemetry_prepared_with_state routes directly to RuStudio
        if sys_bin.is_file() {
            let res = FastLaunchEngine::launch_studio_with_telemetry_prepared_with_state(
                &edit_params,
                &cfg,
                None,
                None,
                None,
                None,
                true,
                |_, _, _| {},
            )
            .expect("RuStudio launch must succeed even without an explicit official Studio build");
            assert!(res.success);
            assert_eq!(res.version_hash, "RuStudio");
            assert!(res.child_pid.is_some());
            assert!(res.message.contains("101225787418195"));

            // Missing local file still fails cleanly with a clear error
            let missing_file = root.join("missing_place.rbxl");
            let bad_local = LaunchParams::from_studio_place(Some(&missing_file));
            match FastLaunchEngine::launch_rustudio_with_telemetry(
                &bad_local,
                &cfg,
                Some(fake_custom.clone()),
                None,
                |_, _, _| {},
            ) {
                Err(local_err) => assert!(local_err.contains("does not exist")),
                Ok(_) => panic!("Expected missing local file to fail RuStudio launch"),
            }
        }
    }
}
