use std::path::Path;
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

/// Result of pre-launch local asset/flag/GPU preparation executed in parallel with a live CDN update check.
#[derive(Debug, Clone)]
pub struct PreflightPrepOutcome {
    pub version_dir: std::path::PathBuf,
    pub stage1_warn: bool,
    pub stage2_warn: bool,
}

/// Returns `true` when `state` confirms `local_version` was already verified up-to-date
/// within the 10-minute launch update TTL window.
pub fn is_player_update_check_fresh(
    state: &AppState,
    local_version: &str,
    now_secs: u64,
) -> bool {
    state.last_version_check > 0
        && now_secs >= state.last_version_check
        && (now_secs - state.last_version_check) < LAUNCH_UPDATE_TTL_SECS
        && state
            .cached_version_guid
            .as_deref()
            .map_or(false, |cached| cached.eq_ignore_ascii_case(local_version))
}

const NORMAL_PRIORITY_CLASS_FLAG: u32 = 0x0000_0020;
const ABOVE_NORMAL_PRIORITY_CLASS_FLAG: u32 = 0x0000_8000;

/// Computes the explicit Win32 `CreateProcess` priority creation flag so Roblox Player/Studio
/// never inherits `BELOW_NORMAL_PRIORITY_CLASS` or EcoQoS from a background/tray launcher.
pub(crate) fn compute_spawn_priority_creation_flags(config: &AppConfig, safe_mode: bool) -> u32 {
    if config.high_priority_process && !safe_mode {
        ABOVE_NORMAL_PRIORITY_CLASS_FLAG
    } else {
        NORMAL_PRIORITY_CLASS_FLAG
    }
}

#[cfg(windows)]
fn apply_spawn_priority_flags(cmd: &mut Command, config: &AppConfig, safe_mode: bool) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(compute_spawn_priority_creation_flags(config, safe_mode));
}

#[cfg(not(windows))]
fn apply_spawn_priority_flags(_cmd: &mut Command, _config: &AppConfig, _safe_mode: bool) {}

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
                let _ = crate::launcher::cleaner::RobloxCleaner::run_auto_clean_on_launch(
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
    /// Applies or strips version-directory FastFlags, mods, crash handler, GPU overrides, and XML settings
    /// for optimistic launch, honoring `params.safe_mode` without mutating user config or `mods/`.
    pub fn prepare_optimistic_launch_version_dir(
        version_path: &Path,
        params: &LaunchParams,
        config: &AppConfig,
    ) {
        spawn_auto_clean_on_launch_if_enabled(params, config);
        crate::launcher::process::set_multi_instance_enabled(config.multi_instance_enabled);
        if params.safe_mode {
            let _ = FastFlagManager::clear_version_flags_for_safe_mode(version_path, false, config);
            let _ = RobloxUpdater::ensure_app_settings_xml(version_path);
            let _ = AssetModManager::strip_mods_for_safe_mode(version_path);
        } else {
            let _ = crate::launcher::process::configure_crash_handler(version_path, config.disable_crash_handler);
            let _ = FastFlagManager::apply_to_version(version_path, config);
            let _ = RobloxUpdater::ensure_app_settings_xml(version_path);

            // Apply asset mods (sound and font themes, or restore defaults) BEFORE spawning Roblox so they take effect on launch
            let _ = AssetModManager::apply_mods(version_path, config);

            // Synchronize native XML FramerateCap & per-app GPU VSync/DirectX flip-model BEFORE spawning Roblox
            // so swapchain initialization and engine startup observe the exact target FPS without any race condition
            let gpu_policy = crate::launcher::gpu_driver::GpuTuningPolicy::from_config(config);
            let _ = crate::launcher::gpu_driver::sync_gpu_presentation_force_with_policy(
                config.target_fps,
                gpu_policy,
            );
            if let Some(profile) = config
                .active_network_boost
                .as_deref()
                .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key)
            {
                let _ = FastFlagManager::apply_engine_xml_boost_profile_xml_only(
                    config.target_fps,
                    Some(profile),
                );
            } else {
                let _ = FastFlagManager::update_global_basic_settings_xml_only(config.target_fps);
            }
        }
    }

    /// Ultra-fast sub-5ms optimistic launch.
    /// Directly executes Roblox without opening splash window or running filesystem scans.
    #[allow(dead_code)]
    pub fn try_optimistic_launch(
        params: &LaunchParams,
        config: &AppConfig,
    ) -> Result<LaunchResult, String> {
        // 1. Instant cached or pinned Player path resolution
        let (version_name, version_path) = RobloxUpdater::resolve_player_version_for_launch(config)
            .ok_or_else(|| "No cached or pinned local Roblox Player version found".to_string())?;

        let player_exe = version_path.join("RobloxPlayerBeta.exe");
        if !player_exe.is_file() {
            return Err(format!("Roblox executable not found at {:?}", player_exe));
        }

        // 2. Pre-inject FastFlags (or strip in Safe Mode), guarantee AppSettings.xml, and configure mods/GPU/XML
        Self::prepare_optimistic_launch_version_dir(&version_path, params, config);

        // 3. Spawn process cleanly with Instruction-0 priority class when enabled
        let exec_args = params.to_exec_args();
        let mut cmd = Command::new(&player_exe);
        cmd.args(&exec_args);
        cmd.current_dir(&version_path);
        cmd.stdin(std::process::Stdio::null());
        cmd.stdout(std::process::Stdio::null());
        cmd.stderr(std::process::Stdio::null());
        apply_spawn_priority_flags(&mut cmd, config, params.safe_mode);

        let child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn Roblox process: {}", e))?;

        crate::launcher::process::invalidate_process_cache();

        let pid = child.id();
        if params.safe_mode {
            crate::launcher::process::apply_process_qos(pid, config.high_priority_process);
        } else {
            crate::launcher::process::apply_lossless_process_qos(pid, config);
        }
        if config.high_res_timer_enabled {
            crate::launcher::process::enable_high_resolution_timer_with_mode(
                !params.safe_mode && config.sub_ms_timer_enabled,
            );
        }
        let _ = crate::rpc::discord::DiscordRpc::spawn_background_watcher_with_mode(pid, params.safe_mode);

        // 4. Detached background worker for non-latency-critical background synchronization
        if !cfg!(test) && !crate::launcher::gpu_driver::is_test_harness_active() {
            let config_clone = config.clone();
            let version_path_clone = version_path.clone();
            let version_name_clone = version_name.clone();
            let place_id_opt = params.place_id;
            let job_id_opt = params.job_id.clone();

            thread::spawn(move || {
                // Update app state
                let mut state = AppState::load();
                if let Some(pid) = place_id_opt {
                    state.last_place_id = Some(pid);
                }
                if let Some(ref jid) = job_id_opt {
                    state.last_job_id = Some(jid.clone());
                }
                state.cached_version_dir = Some(version_path_clone);
                state.cached_version_guid = Some(version_name_clone.clone());
                state.last_server_ip = None;
                state.last_server_location = None;
                state.last_server_ping = None;
                state.server_status = crate::config::ServerStatus::Connecting;
                crate::launcher::server_tracker::ActiveServerState::set_connecting(Some(pid));
                let _ = state.save();

                // Background update verifier
                if config_clone.fast_launch_cache_enabled {
                    Self::background_version_verifier(version_name_clone, &config_clone);
                }
            });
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
    /// (OAuth callback, auto-update disabled, pinned build, or fresh 10-minute `UpToDate` TTL).
    /// Returns `None` when a live CDN check is required.
    pub fn try_resolve_launch_update_locally(
        params: &LaunchParams,
        config: &AppConfig,
        resolved_local_version: Option<&str>,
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
        let is_pinned = !params.is_studio
            && config
                .pinned_player_version
                .as_deref()
                .map_or(false, |v| !v.trim().is_empty());

        let local_ver = resolved_local_version
            .map(str::trim)
            .filter(|s| !s.is_empty());

        // Fast-path skip when a local build exists and auto-update is off or Player is explicitly pinned
        // (unless the user explicitly requested `--install-and-play`).
        if local_ver.is_some()
            && !params.install_and_play_update
            && (!auto_update_enabled || is_pinned)
        {
            return Some(LaunchUpdateCheckOutcome::Skipped);
        }

        // 10-minute UpToDate TTL for Roblox Player so repeat launches skip blocking HTTPS wait
        if !params.is_studio && !params.install_and_play_update {
            if let Some(ver) = local_ver {
                let now_secs = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                let state = AppState::load_raw();
                if is_player_update_check_fresh(&state, ver, now_secs) {
                    return Some(LaunchUpdateCheckOutcome::UpToDate);
                }
            }
        }

        None
    }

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
        let is_studio_auth = params
            .raw
            .trim()
            .to_ascii_lowercase()
            .starts_with("roblox-studio-auth:");
        if is_studio_auth {
            return LaunchUpdateCheckOutcome::Skipped;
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
        let is_pinned = !params.is_studio
            && config
                .pinned_player_version
                .as_deref()
                .map_or(false, |v| !v.trim().is_empty());

        let local_version = resolved_local_version
            .map(str::trim)
            .filter(|s| !s.is_empty());

        // Fast-path skip when a local build exists and auto-update is off or Player is explicitly pinned
        // (unless the user explicitly requested `--install-and-play`).
        if local_version.is_some()
            && !params.install_and_play_update
            && (!auto_update_enabled || is_pinned)
        {
            return LaunchUpdateCheckOutcome::Skipped;
        }

        // 10-minute UpToDate TTL for Roblox Player so repeat launches avoid blocking HTTPS waits
        if !params.is_studio && !params.install_and_play_update {
            if let Some(local_ver) = local_version {
                let state = AppState::load_raw();
                if is_player_update_check_fresh(&state, local_ver, now_secs) {
                    return LaunchUpdateCheckOutcome::UpToDate;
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
        if !params.is_studio && outcome == LaunchUpdateCheckOutcome::UpToDate {
            if let (Some(local_ver), Some(_remote_ver)) = (local_version, remote_version.as_deref())
            {
                let _lock = crate::config::ConfigFileLock::acquire();
                let mut state = AppState::load_raw();
                state.cached_version_guid = Some(local_ver.to_string());
                state.last_version_check = now_secs;
                let _ = state.save();
            }
        }

        outcome
    }

    /// Performs a bounded pre-launch check against Roblox CDN using an already-resolved local
    /// Player or Studio version string (avoids duplicate local version scans in Splash).
    pub fn check_launch_update_status_with_local(
        params: &LaunchParams,
        config: &AppConfig,
        timeout: std::time::Duration,
        resolved_local_version: Option<&str>,
    ) -> LaunchUpdateCheckOutcome {
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Self::check_launch_update_status_with_fetcher(
            params,
            config,
            resolved_local_version,
            now_secs,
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
    ) -> bool {
        let mut warn = false;
        crate::launcher::process::set_multi_instance_enabled(config.multi_instance_enabled);
        if params.safe_mode {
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
            if let Err(e) = FastFlagManager::apply_to_version(version_path, config) {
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
    ) -> bool {
        if params.safe_mode {
            return false;
        }
        let gpu_policy = crate::launcher::gpu_driver::GpuTuningPolicy::from_config(config);
        let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_target_with_policy(
            config.target_fps,
            player_exe,
            false,
            gpu_policy,
        );
        let xml_res = if let Some(profile) = config
            .active_network_boost
            .as_deref()
            .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key)
        {
            FastFlagManager::apply_engine_xml_boost_profile_xml_only(
                config.target_fps,
                Some(profile),
            )
        } else {
            FastFlagManager::update_global_basic_settings_xml_only(config.target_fps)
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
    /// preparation in parallel so Splash can overlap local prep with live CDN update checks.
    pub fn prepare_player_launch_stages(
        version_path: &Path,
        player_exe: &Path,
        params: &LaunchParams,
        config: &AppConfig,
    ) -> PreflightPrepOutcome {
        spawn_auto_clean_on_launch_if_enabled(params, config);
        let (stage1_warn, mod_res) = std::thread::scope(|s| {
            let h_flags = s.spawn(|| Self::run_player_stage1_flags(version_path, params, config));
            let h_gpu_xml = s.spawn(|| Self::run_player_stage1_gpu_xml(player_exe, params, config));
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
        }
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
    pub fn launch_with_telemetry_prepared(
        params: &LaunchParams,
        config: &AppConfig,
        explicit_version: Option<(String, std::path::PathBuf)>,
        preflight_prep: Option<PreflightPrepOutcome>,
        suppress_update_toast: bool,
        mut telemetry_cb: impl FnMut(f32, &str, [StageState; 4]),
    ) -> Result<LaunchResult, String> {
        let mut stages = [
            StageState::Active,
            StageState::Pending,
            StageState::Pending,
            StageState::Pending,
        ];

        let active_sessions = crate::launcher::server_tracker::ActiveServerState::get_active_sessions();
        if active_sessions.is_empty() {
            crate::launcher::server_tracker::ActiveServerState::set_connecting(None);
        }

        let handshake_label = params.handshake_summary();
        telemetry_cb(
            0.12,
            &format!("{} | Resolving client build...", handshake_label),
            stages,
        );

        // Stage 0: Locate or download local Player installation and verify executable
        let local_version = explicit_version.or_else(|| RobloxUpdater::resolve_player_version_for_launch(config));

        let (version_name, version_path) = match local_version {
            Some((name, path)) => (name, path),
            None => {
                if let Some(ref pinned_guid) = config.pinned_player_version {
                    let pinned_trimmed = pinned_guid.trim().to_string();
                    if !pinned_trimmed.is_empty() {
                        telemetry_cb(
                            0.15,
                            &format!("Downloading pinned Roblox Player build ({})...", pinned_trimmed),
                            stages,
                        );
                        match RobloxUpdater::download_and_install(&pinned_trimmed, |p, msg| {
                            telemetry_cb(0.15 + p * 0.15, msg, stages);
                        }) {
                            Ok(dir) => (pinned_trimmed, dir),
                            Err(e) => {
                                stages[0] = StageState::Failed;
                                telemetry_cb(0.15, &e, stages);
                                return Err(e);
                            }
                        }
                    } else {
                        telemetry_cb(0.15, "No local Roblox found. Fetching latest build...", stages);
                        let remote = match RobloxUpdater::fetch_latest_version() {
                            Ok(r) => r,
                            Err(e) => {
                                let msg = format!("Failed to fetch Roblox version: {}", e);
                                stages[0] = StageState::Failed;
                                telemetry_cb(0.15, &msg, stages);
                                return Err(msg);
                            }
                        };
                        let dir = match RobloxUpdater::download_and_install(&remote.client_version_upload, |p, msg| {
                            telemetry_cb(0.15 + p * 0.15, msg, stages);
                        }) {
                            Ok(d) => d,
                            Err(e) => {
                                stages[0] = StageState::Failed;
                                telemetry_cb(0.15, &e, stages);
                                return Err(e);
                            }
                        };
                        (remote.client_version_upload, dir)
                    }
                } else {
                    // No local installation detected. Perform synchronous download
                    telemetry_cb(0.15, "No local Roblox found. Fetching latest build...", stages);
                    let remote = match RobloxUpdater::fetch_latest_version() {
                        Ok(r) => r,
                        Err(e) => {
                            let msg = format!("Failed to fetch Roblox version: {}", e);
                            stages[0] = StageState::Failed;
                            telemetry_cb(0.15, &msg, stages);
                            return Err(msg);
                        }
                    };

                    let target_dir = match RobloxUpdater::download_and_install(&remote.client_version_upload, |p, msg| {
                        telemetry_cb(0.15 + p * 0.15, msg, stages);
                    }) {
                        Ok(d) => d,
                        Err(e) => {
                            stages[0] = StageState::Failed;
                            telemetry_cb(0.15, &e, stages);
                            return Err(e);
                        }
                    };

                    let mut state = AppState::load();
                    state.cached_version_guid = Some(remote.client_version_upload.clone());
                    state.cached_version_dir = Some(target_dir.clone());
                    state.last_version_check = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    let _ = state.save();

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

        // Stage 0 verified -> transition cleanly to Stage 1
        stages[0] = StageState::Done;
        if let Some(prep) = preflight_prep.filter(|p| p.version_dir == version_path) {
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
            spawn_auto_clean_on_launch_if_enabled(params, config);
            let (stage1_warn, mod_res) = std::thread::scope(|s| {
                let h_flags = s.spawn(|| Self::run_player_stage1_flags(&version_path, params, config));
                let h_gpu_xml = s.spawn(|| Self::run_player_stage1_gpu_xml(&player_exe, params, config));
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
        apply_spawn_priority_flags(&mut cmd, config, params.safe_mode);

        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let msg = format!("Failed to spawn Roblox process: {}", e);
                stages[3] = StageState::Failed;
                telemetry_cb(0.90, &msg, stages);
                return Err(msg);
            }
        };

        crate::launcher::process::invalidate_process_cache();
        let pid = child.id();
        if params.safe_mode {
            crate::launcher::process::apply_process_qos(pid, config.high_priority_process);
        } else {
            crate::launcher::process::apply_lossless_process_qos(pid, config);
        }
        if config.high_res_timer_enabled {
            crate::launcher::process::enable_high_resolution_timer_with_mode(
                !params.safe_mode && config.sub_ms_timer_enabled,
            );
        }
        let _ = crate::rpc::discord::DiscordRpc::spawn_background_watcher_with_mode(pid, params.safe_mode);
        crate::launcher::server_tracker::ActiveServerState::set_connecting(Some(pid));

        stages[3] = StageState::Done;
        telemetry_cb(1.0, &format!("Roblox client active (PID {})!", pid), stages);

        // 5. Update state and spawn background verifier asynchronously
        if !cfg!(test) && !crate::launcher::gpu_driver::is_test_harness_active() {
            let config_clone = config.clone();
            let version_path_clone = version_path.clone();
            let version_name_clone = version_name.clone();
            let place_id_opt = params.place_id;
            let job_id_opt = params.job_id.clone();

            thread::spawn(move || {
                let mut s = AppState::load_raw();
                let mut dirty = false;
                if place_id_opt.is_some() && s.last_place_id != place_id_opt {
                    s.last_place_id = place_id_opt;
                    dirty = true;
                }
                if job_id_opt.is_some() && s.last_job_id != job_id_opt {
                    s.last_job_id = job_id_opt;
                    dirty = true;
                }
                if s.cached_version_dir.as_ref() != Some(&version_path_clone) {
                    s.cached_version_dir = Some(version_path_clone);
                    dirty = true;
                }
                if s.cached_version_guid.as_ref() != Some(&version_name_clone) {
                    s.cached_version_guid = Some(version_name_clone.clone());
                    dirty = true;
                }
                if dirty {
                    let _ = s.save();
                }

                if config_clone.fast_launch_cache_enabled && !suppress_update_toast {
                    Self::background_version_verifier(version_name_clone, &config_clone);
                }
            });
        }

        Ok(LaunchResult {
            success: true,
            version_hash: version_name,
            message: "Roblox started instantly.".to_string(),
            child_pid: Some(pid),
        })
    }

    /// Background thread to verify version without delaying the player's launch
    pub fn background_version_verifier(current_version: String, config: &AppConfig) {
        // Do not overwrite cached_version_guid if the user has explicitly pinned an older Roblox Player version
        if config
            .pinned_player_version
            .as_ref()
            .map_or(false, |v| !v.trim().is_empty())
        {
            return;
        }
        if let Ok(remote) = RobloxUpdater::fetch_latest_version() {
            if remote.client_version_upload != current_version {
                println!(
                    "[OxideStrap Background] Newer version available: {} (currently running: {})",
                    remote.client_version_upload, current_version
                );
                let mut state = AppState::load();
                state.cached_version_guid = Some(remote.client_version_upload.clone());
                state.last_version_check = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();

                if config.auto_alert_roblox_update
                    && state.last_notified_roblox_version.as_deref() != Some(&remote.client_version_upload)
                {
                    state.last_notified_roblox_version = Some(remote.client_version_upload.clone());
                    let title = "Roblox Update Available";
                    let msg = format!(
                        "A new Roblox client update ({}) has been released! Open OxideStrap to update.",
                        remote.client_version_upload
                    );
                    crate::launcher::notification::OsNotifier::send_notification(title, &msg);
                }

                let _ = state.save();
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
        let flags_res: std::io::Result<()> = if params.safe_mode {
            let r = FastFlagManager::clear_version_flags_for_safe_mode(&studio.version_dir, true, config);
            let _ = AssetModManager::strip_mods_for_safe_mode(&studio.version_dir);
            r
        } else {
            let r = FastFlagManager::apply_to_studio_version(&studio.version_dir, config).map(|_| ());
            if let Err(ref e) = r {
                eprintln!("[OxideStrap] Warning: Failed to apply FastFlags to Roblox Studio: {}", e);
            }
            if config.apply_mods_to_studio {
                let _ = AssetModManager::apply_mods(&studio.version_dir, config);
            } else {
                let _ = AssetModManager::sync_studio_cursor_overlay(&studio.version_dir, config);
            }
            r
        };

        let mut warn = flags_res.is_err();
        if !crate::launcher::gpu_driver::is_test_harness_active() {
            let oxidestrap_exe = crate::installer::Installer::get_target_exe_path();
            if crate::installer::registry::RegistryManager::is_registered(&oxidestrap_exe)
                && !crate::installer::registry::RegistryManager::is_studio_registered(&oxidestrap_exe)
                && crate::installer::registry::RegistryManager::register_studio_protocols(&oxidestrap_exe).is_err()
            {
                warn = true;
            }
        }
        warn
    }

    fn run_studio_stage2(
        studio: &crate::launcher::updater::RobloxStudioInfo,
        params: &LaunchParams,
        config: &AppConfig,
    ) -> (std::io::Result<()>, std::io::Result<()>) {
        let app_res = RobloxUpdater::ensure_app_settings_xml(&studio.version_dir);
        if params.safe_mode {
            return (app_res, Ok(()));
        }
        let gpu_policy = crate::launcher::gpu_driver::GpuTuningPolicy::from_config(config);
        let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_target_with_policy(
            config.target_fps,
            &studio.exe_path,
            true,
            gpu_policy,
        );
        let eng_res = if let Some(profile) = config
            .active_network_boost
            .as_deref()
            .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key)
        {
            FastFlagManager::apply_engine_xml_boost_profile_xml_only(
                config.target_fps,
                Some(profile),
            )
        } else {
            FastFlagManager::update_global_basic_settings_xml_only(config.target_fps)
        };
        (app_res, eng_res)
    }

    /// Runs idempotent Studio Stage 1 (isolated Studio FastFlags + mods/cursor + protocol check)
    /// and Stage 2 (AppSettings + GPU/XML) in parallel so Splash can overlap local prep with live CDN checks.
    pub fn prepare_studio_launch_stages(
        studio: &crate::launcher::updater::RobloxStudioInfo,
        params: &LaunchParams,
        config: &AppConfig,
    ) -> PreflightPrepOutcome {
        let (stage1_warn, app_xml_res, engine_xml_res) = std::thread::scope(|s| {
            let h_stage1 = s.spawn(|| Self::run_studio_stage1(studio, params, config));
            let h_stage2 = s.spawn(|| Self::run_studio_stage2(studio, params, config));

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
            (s1_warn, app_res, eng_res)
        });
        PreflightPrepOutcome {
            version_dir: studio.version_dir.clone(),
            stage1_warn,
            stage2_warn: app_xml_res.is_err() || engine_xml_res.is_err(),
        }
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
    pub fn launch_studio_with_telemetry_prepared(
        params: &LaunchParams,
        config: &AppConfig,
        explicit_studio: Option<crate::launcher::updater::RobloxStudioInfo>,
        preflight_prep: Option<PreflightPrepOutcome>,
        suppress_update_toast: bool,
        mut telemetry_cb: impl FnMut(f32, &str, [StageState; 4]),
    ) -> Result<LaunchResult, String> {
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
        let studio = match explicit_studio.or_else(RobloxUpdater::find_local_studio) {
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

        // Verify local Studio file (.rbxl / .rbxlx / .rbxm / .rbxmx) and wrap models into a preview place
        let mut effective_params = params.clone();
        if let Some(ref place) = params.local_place_file {
            let prepared = match crate::launcher::rbxm_wrapper::prepare_studio_file_for_launch(
                Path::new(place),
            ) {
                Ok(p) => p,
                Err(msg) => {
                    stages[0] = StageState::Failed;
                    telemetry_cb(0.24, &msg, stages);
                    return Err(msg);
                }
            };
            if prepared.was_wrapped {
                let model_name = prepared
                    .original_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("model");
                telemetry_cb(
                    0.26,
                    &format!(
                        "Wrapped {} ({} root instance(s)) into preview Studio place...",
                        model_name, prepared.root_instance_count
                    ),
                    stages,
                );
                effective_params.local_place_file =
                    Some(prepared.launch_path.to_string_lossy().into_owned());
            }
        }

        // Stage 0 passed -> transition to Stage 1
        stages[0] = StageState::Done;
        if let Some(prep) = preflight_prep.filter(|p| p.version_dir == studio.version_dir) {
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

            // Run Stage 1 (isolated Studio FastFlags + protocol check) and Stage 2 (AppSettings, XML, GPU/Qt frame) in parallel
            let (stage1_warn, app_xml_res, engine_xml_res) = std::thread::scope(|s| {
                let h_stage1 = s.spawn(|| Self::run_studio_stage1(&studio, params, config));
                let h_stage2 = s.spawn(|| Self::run_studio_stage2(&studio, params, config));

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
                (s1_warn, app_res, eng_res)
            });
            let _ = stage1_warn;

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
        apply_spawn_priority_flags(&mut cmd, config, params.safe_mode);

        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let msg = format!("Failed to spawn Roblox Studio: {}", e);
                stages[3] = StageState::Failed;
                telemetry_cb(0.88, &msg, stages);
                return Err(msg);
            }
        };

        crate::launcher::process::invalidate_process_cache();
        let pid = child.id();

        if params.safe_mode {
            crate::launcher::process::apply_process_qos(pid, config.high_priority_process);
        } else {
            crate::launcher::process::apply_lossless_process_qos(pid, config);
        }
        if config.high_res_timer_enabled {
            crate::launcher::process::enable_high_resolution_timer_with_mode(
                !params.safe_mode && config.sub_ms_timer_enabled,
            );
        }
        if !params.safe_mode && !crate::launcher::process::is_watcher_running(pid) {
            let _ = crate::rpc::discord::DiscordRpc::spawn_studio_background_watcher(pid);
        }

        stages[3] = StageState::Done;
        telemetry_cb(1.0, &format!("Roblox Studio active (PID {})!", pid), stages);

        // 4. Update cached state and check for Studio updates asynchronously
        if !cfg!(test) && !crate::launcher::gpu_driver::is_test_harness_active() {
            let version_dir_clone = studio.version_dir.clone();
            let exe_path_clone = studio.exe_path.clone();
            let version_name_clone = studio.version_name.clone();
            let config_clone = config.clone();
            thread::spawn(move || {
                if !crate::config::Paths::has_test_roblox_studio_dir() {
                    let mut state = AppState::load_raw();
                    if state.cached_studio_dir.as_ref() != Some(&version_dir_clone)
                        || state.cached_studio_exe.as_ref() != Some(&exe_path_clone)
                        || state.cached_studio_version.as_ref() != Some(&version_name_clone)
                    {
                        state.cached_studio_dir = Some(version_dir_clone);
                        state.cached_studio_exe = Some(exe_path_clone);
                        state.cached_studio_version = Some(version_name_clone.clone());
                        let _ = state.save();
                    }
                }

                if config_clone.fast_launch_cache_enabled
                    && !suppress_update_toast
                    && !crate::launcher::gpu_driver::is_test_harness_active()
                {
                    Self::background_studio_version_verifier(version_name_clone, &config_clone);
                }
            });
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
                let mut state = AppState::load();
                if config.auto_alert_roblox_update
                    && state.last_notified_studio_version.as_deref()
                        != Some(&remote.client_version_upload)
                {
                    state.last_notified_studio_version =
                        Some(remote.client_version_upload.clone());
                    let _ = state.save();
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
    use std::path::PathBuf;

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

        // 2. Within 10-minute TTL (+120s): TTL hit -> skips live fetcher completely
        let out_hit = FastLaunchEngine::check_launch_update_status_with_fetcher(
            &params,
            &cfg,
            Some(local_ver),
            t0 + 120,
            |_| {
                fetch_calls += 1;
                Some("version-newer-should-not-be-fetched".to_string())
            },
        );
        assert_eq!(out_hit, LaunchUpdateCheckOutcome::UpToDate);
        assert_eq!(fetch_calls, 1, "TTL hit must skip blocking HTTPS fetch");

        // 3. Explicit --install-and-play bypasses TTL even inside 10-minute window
        let mut install_params = LaunchParams::default();
        install_params.install_and_play_update = true;
        let out_force = FastLaunchEngine::check_launch_update_status_with_fetcher(
            &install_params,
            &cfg,
            Some(local_ver),
            t0 + 125,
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

        // 4. After 10-minute TTL expires (+600s): TTL miss -> invokes live fetcher again
        let out_expired = FastLaunchEngine::check_launch_update_status_with_fetcher(
            &params,
            &cfg,
            Some(local_ver),
            t0 + LAUNCH_UPDATE_TTL_SECS,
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

        // 6. Helper check for try_resolve_launch_update_locally with fresh wall-clock stamp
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
        // Different local version than cached_version_guid must miss local TTL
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
}
