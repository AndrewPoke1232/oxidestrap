use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};
use eframe::egui;

use crate::config::{AppConfig, AppState};
use crate::launcher::fast_launch::{
    FastLaunchEngine, LaunchUpdateCheckOutcome, PreflightPrepOutcome, StageState,
};
use crate::launcher::protocol::LaunchParams;
use crate::launcher::updater::OxideStrapUpdater;
use crate::ui::i18n::{effective_language, tr, tr_str, AppLanguage, UiKey};

/// Minimum cooldown between OxideStrap self-update checks performed inside the Splash preflight (15 minutes).
pub const OXIDESTRAP_SPLASH_CHECK_INTERVAL_SECS: u64 = 15 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplashPhase {
    CheckingUpdate,
    OxideUpdatePrompt {
        latest_tag: String,
        html_url: String,
    },
    UpdatingOxideStrap {
        target_tag: String,
    },
    OxideUpdateFailed {
        error: String,
        target_tag: String,
    },
    UpdatePrompt {
        current_version: String,
        latest_version: String,
        channel: String,
    },
    InstallingUpdate {
        target_version: Option<String>,
        channel: String,
        can_fallback_previous: bool,
    },
    ReadyToLaunch {
        installed_version: String,
        installed_dir: std::path::PathBuf,
    },
    InstallFailed {
        error: String,
        target_version: Option<String>,
        channel: String,
        can_fallback_previous: bool,
    },
    Launching,
}

impl SplashPhase {
    pub fn is_interactive_wait(&self) -> bool {
        matches!(
            self,
            SplashPhase::OxideUpdatePrompt { .. }
                | SplashPhase::OxideUpdateFailed { .. }
                | SplashPhase::UpdatePrompt { .. }
                | SplashPhase::ReadyToLaunch { .. }
                | SplashPhase::InstallFailed { .. }
        )
    }

    pub fn is_installing(&self) -> bool {
        matches!(self, SplashPhase::InstallingUpdate { .. })
    }

    pub fn is_updating_oxide(&self) -> bool {
        matches!(self, SplashPhase::UpdatingOxideStrap { .. })
    }

    pub fn is_oxide_phase(&self) -> bool {
        matches!(
            self,
            SplashPhase::OxideUpdatePrompt { .. }
                | SplashPhase::UpdatingOxideStrap { .. }
                | SplashPhase::OxideUpdateFailed { .. }
        )
    }
}

pub struct SplashState {
    pub phase: SplashPhase,
    pub progress: f32,
    pub status: String,
    pub handshake_info: String,
    pub stages: [StageState; 4],
    pub elapsed_ms: Option<u64>,
    pub finished: bool,
    pub error: Option<String>,
    pub child_pid: Option<u32>,
    pub relaunched_after_self_update: bool,
}

pub(crate) struct SplashCrashGuard {
    pub issues: Vec<crate::launcher::crash_doctor::DiagnosticIssue>,
    pub flags_text: String,
    pub params: LaunchParams,
    pub auto_profile_applied: bool,
}

pub struct SplashApp {
    state: Arc<Mutex<SplashState>>,
    config: AppConfig,
    ui_language: AppLanguage,
    launch_params: LaunchParams,
    raw_cli_args: Vec<String>,
    auto_launch_after_done: bool,
    auto_launch_flag: Arc<AtomicBool>,
    worker_busy: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    is_studio: bool,
    safe_mode: bool,
    preview_mode: bool,
    auto_profile_applied: bool,
    #[allow(dead_code)]
    start_time: std::time::Instant,
    first_painted_at: Option<std::time::Instant>,
    rendered_frames: u32,
    icon_tex: Option<egui::TextureHandle>,
    is_closing: bool,
    viewport_size_tier: u8,
    pending_crash_guard: Option<SplashCrashGuard>,
    egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
}

/// Drop guard that automatically releases a temporary per-game auto-profile if `run_internal`
/// returns early (for example, if `eframe::run_native` fails before constructing `SplashApp`).
struct AutoProfileDropGuard {
    armed: Arc<AtomicBool>,
}

impl AutoProfileDropGuard {
    fn new(active: bool) -> Self {
        Self {
            armed: Arc::new(AtomicBool::new(active)),
        }
    }

    fn handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.armed)
    }

    fn disarm(&self) {
        self.armed.store(false, Ordering::SeqCst);
    }
}

impl Drop for AutoProfileDropGuard {
    fn drop(&mut self) {
        if self.armed.swap(false, Ordering::SeqCst) {
            let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
        }
    }
}

/// Returns `true` when Splash preflight should perform a bounded OxideStrap self-update check.
pub(crate) fn should_check_oxidestrap_update_in_splash(
    preview_mode: bool,
    is_studio_auth: bool,
    auto_check_launcher_updates: bool,
    last_check_secs: u64,
    now_secs: u64,
) -> bool {
    if preview_mode || is_studio_auth || !auto_check_launcher_updates {
        return false;
    }
    if last_check_secs == 0 || now_secs < last_check_secs {
        return true;
    }
    now_secs.saturating_sub(last_check_secs) >= OXIDESTRAP_SPLASH_CHECK_INTERVAL_SECS
}

/// Builds the CLI argument vector forwarded when relaunching OxideStrap after an in-Splash self-update.
pub(crate) fn build_relaunch_args(raw_cli_args: &[String], params: &LaunchParams) -> Vec<String> {
    let clean = OxideStrapUpdater::sanitize_relaunch_forward_args(raw_cli_args);
    if !clean.is_empty() {
        return clean;
    }
    let mut args = Vec::new();
    let trimmed_raw = params.raw.trim();
    if !trimmed_raw.is_empty() {
        args.push(trimmed_raw.to_string());
    } else if params.is_studio {
        args.push("--splash-studio".to_string());
        if let Some(ref place) = params.local_place_file {
            if !place.trim().is_empty() {
                args.push(place.clone());
            }
        }
    } else {
        args.push("--splash".to_string());
    }
    if params.safe_mode {
        args.push("--safe-mode".to_string());
    }
    if params.skip_crash_guard {
        args.push("--skip-crash-guard".to_string());
    }
    if params.install_and_play_update {
        args.push("--install-and-play".to_string());
    }
    args
}

/// Lightweight ASCII font setup for the short-lived Splash HUD.
/// Delegates to `StyleManager::setup_splash_fonts` so preview fonts and Windows emoji/symbol
/// system fonts (`seguiemj.ttf` + `seguisym.ttf`) are skipped during boot.
pub(crate) fn setup_splash_ascii_fonts(ctx: &egui::Context) {
    crate::ui::style::StyleManager::setup_splash_fonts(ctx);
}

/// Resolves the live FastFlags directly into a `serde_json::Map` for zero-double-parse
/// Crash Doctor pre-launch diagnostics, preserving concurrent unbound-launch isolation.
pub(crate) fn resolve_splash_crash_guard_flags_map(
    config: &AppConfig,
    is_studio: bool,
    auto_profile_applied: bool,
    preloaded_state: Option<&AppState>,
) -> serde_json::Map<String, serde_json::Value> {
    if is_studio {
        crate::fastflags::manager::FastFlagManager::get_live_flags_map_with_state(
            config,
            true,
            preloaded_state,
        )
    } else {
        let has_auto_restore = match preloaded_state {
            Some(st) => st.auto_profile_restore.is_some(),
            None => {
                AppState::state_file_may_have_auto_profile_restore()
                    && AppState::load_raw().auto_profile_restore.is_some()
            }
        };
        if auto_profile_applied || has_auto_restore {
            crate::fastflags::manager::FastFlagManager::generate_flags(config)
                .into_iter()
                .collect()
        } else {
            crate::fastflags::manager::FastFlagManager::get_live_flags_map_with_state(
                config,
                false,
                preloaded_state,
            )
        }
    }
}

#[allow(dead_code)]
pub(crate) fn resolve_splash_crash_guard_flags(
    config: &AppConfig,
    is_studio: bool,
    auto_profile_applied: bool,
) -> String {
    let map = resolve_splash_crash_guard_flags_map(config, is_studio, auto_profile_applied, None);
    crate::fastflags::manager::FastFlagManager::format_flags_map_categorized(&map)
}

/// Returns `true` when pre-launch Crash Doctor should inspect FastFlags before spawning.
/// Skips preview mode, Safe Mode, explicit `--skip-crash-guard`, and `roblox-studio-auth:` callbacks.
pub(crate) fn should_run_splash_crash_guard(preview_mode: bool, params: &LaunchParams) -> bool {
    if preview_mode || params.safe_mode || params.skip_crash_guard {
        return false;
    }
    !params
        .raw
        .trim()
        .to_ascii_lowercase()
        .starts_with("roblox-studio-auth:")
}

/// Returns `true` when OxideStrap can bypass opening the `eframe`/OpenGL Splash window entirely
/// and launch the already-verified local Roblox Player or Studio build directly.
pub(crate) fn can_instant_launch_without_splash(
    preview_mode: bool,
    config: &AppConfig,
    has_crash_guard: bool,
    params: &LaunchParams,
    local_outcome: Option<&LaunchUpdateCheckOutcome>,
    has_local_exe: bool,
) -> bool {
    !preview_mode
        && config.skip_splash_when_up_to_date
        && !has_crash_guard
        && !params.install_and_play_update
        && has_local_exe
        && matches!(
            local_outcome,
            Some(LaunchUpdateCheckOutcome::UpToDate | LaunchUpdateCheckOutcome::Skipped)
        )
}

/// Computes the next egui repaint schedule for Splash HUD:
/// - Smooth 25ms progress-bar ticks while launching or before 2 frames have painted
/// - ONE single exact wakeup for the remaining dwell time after launch finishes (zero 40 FPS spam)
pub(crate) fn compute_splash_repaint_delay(
    preview_mode: bool,
    has_crash_guard: bool,
    phase_is_interactive_wait: bool,
    finished: bool,
    rendered_frames: u32,
    visible_elapsed_secs: f32,
    min_visible_secs: f32,
) -> Option<std::time::Duration> {
    if preview_mode {
        return Some(std::time::Duration::from_millis(33));
    }
    if has_crash_guard || phase_is_interactive_wait {
        return None;
    }
    if !finished || rendered_frames < 2 {
        Some(std::time::Duration::from_millis(25))
    } else if visible_elapsed_secs < min_visible_secs {
        Some(std::time::Duration::from_secs_f32(
            (min_visible_secs - visible_elapsed_secs).max(0.01_f32),
        ))
    } else {
        None
    }
}

fn persist_deferred_splash_state_async(
    deferred_roblox_ttl: Option<(bool, String, u64)>,
    deferred_oxide_check_ts: Option<u64>,
) {
    if deferred_roblox_ttl.is_none() && deferred_oxide_check_ts.is_none() {
        return;
    }
    if cfg!(test) || crate::launcher::gpu_driver::is_test_harness_active() {
        return;
    }
    thread::spawn(move || {
        let _lock = crate::config::ConfigFileLock::acquire();
        let mut st = AppState::load_raw_unlocked();
        if let Some(ts) = deferred_oxide_check_ts {
            st.last_oxidestrap_update_check = ts;
        }
        if let Some((is_studio, local_ver, now_secs)) = deferred_roblox_ttl {
            if is_studio {
                st.cached_studio_version = Some(local_ver);
                st.last_studio_version_check = now_secs;
            } else {
                st.cached_version_guid = Some(local_ver);
                st.last_version_check = now_secs;
            }
        }
        let _ = st.save_unlocked();
    });
}

pub(crate) fn splash_ready_to_auto_close(
    preview_mode: bool,
    rendered_frames: u32,
    finished: bool,
    has_error: bool,
    visible_elapsed_secs: f32,
    min_visible_secs: f32,
) -> bool {
    !preview_mode
        && rendered_frames >= 2
        && finished
        && !has_error
        && visible_elapsed_secs >= min_visible_secs
}

impl SplashApp {
    /// Spawns the Player loader HUD as a dedicated child process with --splash
    pub fn spawn_loader_process() -> std::io::Result<std::process::Child> {
        Self::spawn_loader_process_with_args(&["--splash"])
    }

    /// Spawns the Player loader HUD in Safe Mode (--splash --safe-mode)
    pub fn spawn_safe_mode_loader_process() -> std::io::Result<std::process::Child> {
        Self::spawn_loader_process_with_args(&["--splash", "--safe-mode"])
    }

    /// Spawns the loader HUD with explicit CLI flags
    pub fn spawn_loader_process_with_args(args: &[&str]) -> std::io::Result<std::process::Child> {
        let current_exe = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("OxideStrap.exe"));
        let mut cmd = std::process::Command::new(current_exe);
        cmd.args(args);
        cmd.spawn()
    }

    /// Spawns the Studio loader HUD as a dedicated child process with --splash-studio
    #[allow(dead_code)]
    pub fn spawn_studio_loader_process(place_path: Option<&std::path::Path>) -> std::io::Result<std::process::Child> {
        Self::spawn_studio_loader_process_with_flags(place_path, &[])
    }

    /// Spawns the Studio loader with optional extra modifier flags (e.g. `--official-studio` or `--rustudio`).
    pub fn spawn_studio_loader_process_with_flags(
        place_path: Option<&std::path::Path>,
        extra_flags: &[&str],
    ) -> std::io::Result<std::process::Child> {
        let current_exe = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("OxideStrap.exe"));
        let mut cmd = std::process::Command::new(current_exe);
        cmd.args(extra_flags);
        cmd.arg("--splash-studio");
        if let Some(p) = place_path {
            cmd.arg(p);
        }
        cmd.spawn()
    }

    /// Spawns OxideStrap's Studio launcher targeting a published Roblox Place ID directly in RuStudio.
    pub fn spawn_rustudio_place_loader(place_id: u64) -> std::io::Result<std::process::Child> {
        let uri = format!(
            "roblox-studio:1+launchmode:edit+task:EditPlace+placeId:{}",
            place_id
        );
        Self::spawn_loader_process_with_args(&["--rustudio", "--studio", &uri])
    }

    /// Spawns the Splash Window directly in Install & Play mode (downloads latest Roblox Player
    /// or Roblox Studio inside the Splash Window and immediately launches the new version).
    pub fn spawn_install_and_play_loader(is_studio: bool) -> std::io::Result<std::process::Child> {
        if is_studio {
            Self::spawn_loader_process_with_args(&["--splash-studio", "--install-and-play"])
        } else {
            Self::spawn_loader_process_with_args(&["--splash", "--install-and-play"])
        }
    }

    /// Opens a safe visual preview of the Player or Studio Splash HUD without launching Roblox.
    pub fn run_preview(is_studio: bool, config: AppConfig) -> Result<(), eframe::Error> {
        let params = if is_studio {
            LaunchParams::parse("roblox-studio:1+launchmode:edit+task:EditPlace+placeId:1818")
        } else {
            LaunchParams::parse("roblox-player:1+launchmode:play+placeId:1818")
        };
        Self::run_internal(params, config, Vec::new(), true)
    }

    #[allow(dead_code)]
    pub fn run(params: LaunchParams, config: AppConfig) -> Result<(), eframe::Error> {
        Self::run_with_cli_args(params, config, Vec::new())
    }

    /// Launches the Splash HUD preserving the original CLI arguments (excluding argv[0]) so
    /// an in-Splash OxideStrap self-update can seamlessly relaunch with the exact `roblox-player:` /
    /// `roblox-studio:` URI or local place file.
    pub fn run_with_cli_args(
        params: LaunchParams,
        config: AppConfig,
        raw_cli_args: Vec<String>,
    ) -> Result<(), eframe::Error> {
        Self::run_internal(params, config, raw_cli_args, false)
    }

    fn wake_ui(slot: &Arc<Mutex<Option<egui::Context>>>) {
        if let Ok(guard) = slot.lock() {
            if let Some(ref c) = *guard {
                c.request_repaint();
            }
        }
    }

    pub(crate) fn try_acquire_worker_slot(
        worker_busy: &Arc<AtomicBool>,
    ) -> Option<crate::ui::app::ResetBoolOnDrop> {
        if worker_busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            Some(crate::ui::app::ResetBoolOnDrop(Arc::clone(worker_busy)))
        } else {
            None
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run_launch_on_current_thread(
        state: &Arc<Mutex<SplashState>>,
        egui_ctx_slot: &Arc<Mutex<Option<egui::Context>>>,
        cancelled: &Arc<AtomicBool>,
        params: &LaunchParams,
        config: &AppConfig,
        start_time: std::time::Instant,
        auto_profile_applied: bool,
        explicit_player_ver: Option<(String, std::path::PathBuf)>,
        explicit_studio_ver: Option<crate::launcher::updater::RobloxStudioInfo>,
        preflight_prep: Option<PreflightPrepOutcome>,
        preloaded_state: Option<&AppState>,
        warm_handle: Option<crate::launcher::load_accelerator::WarmHandle>,
        suppress_update_toast: bool,
    ) {
        let is_studio = params.is_studio;
        if cancelled.load(Ordering::Relaxed) {
            if let Some(ref h) = warm_handle {
                h.cancel();
            }
            if !is_studio && auto_profile_applied {
                let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
            }
            return;
        }
        {
            let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
            s.phase = SplashPhase::Launching;
            s.finished = false;
            s.error = None;
            s.stages = [
                StageState::Active,
                StageState::Pending,
                StageState::Pending,
                StageState::Pending,
            ];
        }
        Self::wake_ui(egui_ctx_slot);

        if cancelled.load(Ordering::Relaxed) {
            if let Some(ref h) = warm_handle {
                h.cancel();
            }
            if !is_studio && auto_profile_applied {
                let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
            }
            return;
        }

        let res = if is_studio {
            FastLaunchEngine::launch_studio_with_telemetry_prepared_with_state(
                params,
                config,
                explicit_studio_ver,
                preflight_prep,
                preloaded_state,
                warm_handle,
                suppress_update_toast,
                |pct, msg, stage_states| {
                    if let Ok(mut s) = state.lock() {
                        s.phase = SplashPhase::Launching;
                        s.progress = pct;
                        s.status = msg.to_string();
                        s.stages = stage_states;
                    }
                    Self::wake_ui(egui_ctx_slot);
                },
            )
        } else {
            FastLaunchEngine::launch_with_telemetry_prepared_with_state(
                params,
                config,
                explicit_player_ver,
                preflight_prep,
                preloaded_state,
                warm_handle,
                suppress_update_toast,
                |pct, msg, stage_states| {
                    if let Ok(mut s) = state.lock() {
                        s.phase = SplashPhase::Launching;
                        s.progress = pct;
                        s.status = msg.to_string();
                        s.stages = stage_states;
                    }
                    Self::wake_ui(egui_ctx_slot);
                },
            )
        };

        let elapsed = start_time.elapsed().as_millis() as u64;
        match res {
            Ok(result) => {
                if !is_studio && auto_profile_applied {
                    if let Some(pid) = result.child_pid {
                        crate::profiles::ProfileManager::register_auto_profile_pid(pid);
                    } else {
                        let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
                    }
                }
                if let Ok(mut s) = state.lock() {
                    s.phase = SplashPhase::Launching;
                    s.progress = 1.0;
                    for st in &mut s.stages {
                        if *st == StageState::Active || *st == StageState::Pending {
                            *st = StageState::Done;
                        }
                    }
                    s.elapsed_ms = Some(elapsed);
                    s.status = if is_studio {
                        match result.child_pid {
                            Some(pid) => format!("Roblox Studio spawned (PID {}) in {}ms", pid, elapsed),
                            None => format!("Roblox Studio launched in {}ms!", elapsed),
                        }
                    } else {
                        match result.child_pid {
                            Some(pid) => format!("Roblox client spawned (PID {}) in {}ms", pid, elapsed),
                            None => format!("Roblox launched in {}ms!", elapsed),
                        }
                    };
                    s.finished = true;
                    s.child_pid = result.child_pid;
                }
                Self::wake_ui(egui_ctx_slot);
            }
            Err(err) => {
                if !is_studio && auto_profile_applied {
                    let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
                }
                if let Ok(mut s) = state.lock() {
                    s.phase = SplashPhase::Launching;
                    for st in &mut s.stages {
                        if *st == StageState::Active {
                            *st = StageState::Failed;
                        }
                    }
                    s.elapsed_ms = Some(elapsed);
                    s.error = Some(err);
                    s.finished = true;
                }
                Self::wake_ui(egui_ctx_slot);
            }
        }
    }

    /// Updates `SplashState` once a Roblox Player or Studio download finishes.
    /// Returns `true` when `auto_launch_after_done` is `true` (caller should launch right away),
    /// or `false` when Splash transitioned to `SplashPhase::ReadyToLaunch` waiting for the user.
    pub(crate) fn finalize_post_install_transition(
        state: &Arc<Mutex<SplashState>>,
        egui_ctx_slot: &Arc<Mutex<Option<egui::Context>>>,
        auto_launch_after_done: bool,
        is_studio: bool,
        installed_version: String,
        installed_dir: std::path::PathBuf,
    ) -> bool {
        if auto_launch_after_done {
            if let Ok(mut s) = state.lock() {
                s.progress = 0.12;
                s.status = if is_studio {
                    format!("Installed Roblox Studio ({})! Launching new build...", installed_version)
                } else {
                    format!("Installed Roblox ({})! Launching new version...", installed_version)
                };
                s.stages = [
                    StageState::Done,
                    StageState::Done,
                    StageState::Active,
                    StageState::Pending,
                ];
            }
            Self::wake_ui(egui_ctx_slot);
            true
        } else {
            if let Ok(mut s) = state.lock() {
                s.phase = SplashPhase::ReadyToLaunch {
                    installed_version: installed_version.clone(),
                    installed_dir,
                };
                s.progress = 1.0;
                s.finished = false;
                s.error = None;
                s.status = if is_studio {
                    format!("Roblox Studio ({}) is ready to launch.", installed_version)
                } else {
                    format!("Roblox ({}) is ready to launch.", installed_version)
                };
                s.stages = [
                    StageState::Done,
                    StageState::Done,
                    StageState::Done,
                    StageState::Pending,
                ];
            }
            Self::wake_ui(egui_ctx_slot);
            false
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run_install_then_launch_on_current_thread(
        state: &Arc<Mutex<SplashState>>,
        egui_ctx_slot: &Arc<Mutex<Option<egui::Context>>>,
        auto_launch_flag: &Arc<AtomicBool>,
        cancelled: &Arc<AtomicBool>,
        params: &LaunchParams,
        config: &AppConfig,
        auto_profile_applied: bool,
        target_version: Option<String>,
        channel: String,
        can_fallback_previous: bool,
    ) {
        let is_studio = params.is_studio;
        if cancelled.load(Ordering::Relaxed) {
            if !is_studio && auto_profile_applied {
                let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
            }
            return;
        }
        {
            let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
            s.phase = SplashPhase::InstallingUpdate {
                target_version: target_version.clone(),
                channel: channel.clone(),
                can_fallback_previous,
            };
            s.progress = 0.05;
            s.error = None;
            s.finished = false;
            s.elapsed_ms = None;
            s.stages = [
                StageState::Done,
                StageState::Active,
                StageState::Pending,
                StageState::Pending,
            ];
            s.status = match &target_version {
                Some(ver) if is_studio => format!("Downloading Roblox Studio ({})...", ver),
                Some(ver) => format!("Downloading Roblox ({})...", ver),
                None if is_studio => "Downloading latest Roblox Studio...".to_string(),
                None => "Downloading latest Roblox...".to_string(),
            };
        }
        Self::wake_ui(egui_ctx_slot);

        let on_progress = |pct: f32, msg: &str| {
            if let Ok(mut s) = state.lock() {
                s.progress = pct.clamp(0.05, 0.99);
                s.status = msg.to_string();
                s.stages = [
                    StageState::Done,
                    StageState::Active,
                    StageState::Pending,
                    StageState::Pending,
                ];
            }
            Self::wake_ui(egui_ctx_slot);
        };

        if is_studio {
            let install_res = match target_version.as_deref() {
                Some(ver) => {
                    crate::launcher::updater::RobloxStudioUpdater::download_and_install_studio(
                        ver,
                        on_progress,
                    )
                    .map(|dir| (ver.to_string(), dir))
                }
                None => {
                    crate::launcher::updater::RobloxStudioUpdater::install_latest_studio(on_progress)
                }
            };
            if cancelled.load(Ordering::Relaxed) {
                return;
            }
            match install_res {
                Ok((ver, dir)) => {
                    let should_auto_launch = auto_launch_flag.load(Ordering::Relaxed);
                    if Self::finalize_post_install_transition(
                        state,
                        egui_ctx_slot,
                        should_auto_launch,
                        true,
                        ver.clone(),
                        dir.clone(),
                    ) {
                        let exe_path = dir.join("RobloxStudioBeta.exe");
                        let info = crate::launcher::updater::RobloxStudioInfo {
                            version_dir: dir,
                            exe_path,
                            version_name: ver,
                        };
                        Self::run_launch_on_current_thread(
                            state,
                            egui_ctx_slot,
                            cancelled,
                            params,
                            config,
                            std::time::Instant::now(),
                            auto_profile_applied,
                            None,
                            Some(info),
                            None,
                            None,
                            None,
                            true,
                        );
                    }
                }
                Err(err) => {
                    if let Ok(mut s) = state.lock() {
                        s.phase = SplashPhase::InstallFailed {
                            error: err,
                            target_version,
                            channel,
                            can_fallback_previous,
                        };
                        s.stages[1] = StageState::Failed;
                        s.status = "Roblox Studio update installation failed.".to_string();
                    }
                    Self::wake_ui(egui_ctx_slot);
                }
            }
        } else {
            let install_res = match target_version.as_deref() {
                Some(ver) => {
                    crate::launcher::updater::RobloxUpdater::download_and_install_for_channel(
                        ver,
                        &channel,
                        on_progress,
                    )
                    .map(|dir| (ver.to_string(), dir))
                }
                None => crate::launcher::updater::RobloxUpdater::install_latest_for_channel(
                    &channel,
                    on_progress,
                ),
            };
            if cancelled.load(Ordering::Relaxed) {
                if auto_profile_applied {
                    let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
                }
                return;
            }
            match install_res {
                Ok((ver, dir)) => {
                    let should_auto_launch = auto_launch_flag.load(Ordering::Relaxed);
                    if Self::finalize_post_install_transition(
                        state,
                        egui_ctx_slot,
                        should_auto_launch,
                        false,
                        ver.clone(),
                        dir.clone(),
                    ) {
                        Self::run_launch_on_current_thread(
                            state,
                            egui_ctx_slot,
                            cancelled,
                            params,
                            config,
                            std::time::Instant::now(),
                            auto_profile_applied,
                            Some((ver, dir)),
                            None,
                            None,
                            None,
                            None,
                            true,
                        );
                    }
                }
                Err(err) => {
                    if let Ok(mut s) = state.lock() {
                        s.phase = SplashPhase::InstallFailed {
                            error: err,
                            target_version,
                            channel,
                            can_fallback_previous,
                        };
                        s.stages[1] = StageState::Failed;
                        s.status = "Roblox update installation failed.".to_string();
                    }
                    Self::wake_ui(egui_ctx_slot);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_preflight_worker(
        state: Arc<Mutex<SplashState>>,
        egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
        auto_launch_flag: Arc<AtomicBool>,
        worker_busy: Arc<AtomicBool>,
        cancelled: Arc<AtomicBool>,
        params: LaunchParams,
        config: AppConfig,
        start_time: std::time::Instant,
        auto_profile_applied: bool,
        check_oxidestrap_update: bool,
        initial_state: Option<AppState>,
    ) -> bool {
        if cancelled.load(Ordering::Relaxed) {
            return false;
        }
        let Some(busy_guard) = Self::try_acquire_worker_slot(&worker_busy) else {
            return false;
        };
        {
            let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
            s.phase = SplashPhase::CheckingUpdate;
            s.error = None;
            s.finished = false;
        }
        Self::wake_ui(&egui_ctx_slot);

        thread::spawn(move || {
            let _busy_guard = busy_guard;
            let is_studio = params.is_studio;
            if cancelled.load(Ordering::Relaxed) {
                if !is_studio && auto_profile_applied {
                    let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
                }
                return;
            }
            // Immediately fire non-blocking OS DNS pre-warm for Roblox endpoints
            crate::launcher::load_accelerator::spawn_dns_prewarm(is_studio);

            // Reuse preloaded AppState and resolve local Player/Studio build ONCE
            let state_snap = initial_state.unwrap_or_else(AppState::load_raw);
            let resolved_studio = if is_studio {
                crate::launcher::updater::RobloxUpdater::find_local_studio_with_state(&state_snap)
            } else {
                None
            };
            let resolved_player = if is_studio {
                None
            } else {
                crate::launcher::updater::RobloxUpdater::resolve_player_version_for_launch_with_state(
                    &config,
                    &state_snap,
                )
            };
            let local_version_str = if is_studio {
                resolved_studio.as_ref().map(|s| s.version_name.as_str())
            } else {
                resolved_player.as_ref().map(|(name, _)| name.as_str())
            };

            // Immediately fire non-blocking target binary/shader/Qt DLL standby page-cache warm
            let warm_handle = if let Some(ref studio_info) = resolved_studio {
                if studio_info.exe_path.is_file() {
                    Some(
                        crate::launcher::load_accelerator::spawn_target_binary_prefetch(
                            crate::launcher::load_accelerator::studio_warm_paths(
                                &studio_info.version_dir,
                                &studio_info.exe_path,
                            ),
                        ),
                    )
                } else {
                    None
                }
            } else if let Some((_, ref ver_dir)) = resolved_player {
                if ver_dir.join("RobloxPlayerBeta.exe").is_file() {
                    Some(
                        crate::launcher::load_accelerator::spawn_target_binary_prefetch(
                            crate::launcher::load_accelerator::player_warm_paths(
                                ver_dir,
                                config.rendering_api.clone(),
                            ),
                        ),
                    )
                } else {
                    None
                }
            } else {
                None
            };

            let is_studio_auth = params
                .raw
                .trim()
                .to_ascii_lowercase()
                .starts_with("roblox-studio-auth:");
            let now_secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let need_oxide_check = check_oxidestrap_update
                && !cfg!(test)
                && !crate::launcher::gpu_driver::is_test_harness_active()
                && should_check_oxidestrap_update_in_splash(
                    false,
                    is_studio_auth,
                    config.auto_check_launcher_updates,
                    state_snap.last_oxidestrap_update_check,
                    now_secs,
                );

            let local_outcome = FastLaunchEngine::try_resolve_launch_update_locally_with_state(
                &params,
                &config,
                local_version_str,
                Some(&state_snap),
            );
            let need_roblox_cdn_check = local_outcome.is_none();

            let has_local_exe = if is_studio {
                resolved_studio
                    .as_ref()
                    .map_or(false, |s| s.exe_path.is_file())
            } else {
                resolved_player
                    .as_ref()
                    .map_or(false, |(_, dir)| dir.join("RobloxPlayerBeta.exe").is_file())
            };
            let can_parallel_prep = !params.install_and_play_update
                && has_local_exe
                && !need_oxide_check
                && !params.safe_mode;

            let (
                oxide_update_prompt,
                outcome,
                preflight_prep,
                deferred_roblox_ttl,
                deferred_oxide_ts,
            ) = if !need_oxide_check && !need_roblox_cdn_check {
                (None, local_outcome.unwrap(), None, None, None)
            } else {
                if let Ok(mut s) = state.lock() {
                    s.phase = SplashPhase::CheckingUpdate;
                    s.progress = 0.08;
                    s.status = if need_roblox_cdn_check {
                        if is_studio {
                            "Checking Roblox Studio CDN for updates...".to_string()
                        } else {
                            "Checking Roblox CDN for updates...".to_string()
                        }
                    } else {
                        "Checking for OxideStrap updates...".to_string()
                    };
                    s.stages = [
                        StageState::Active,
                        StageState::Pending,
                        StageState::Pending,
                        StageState::Pending,
                    ];
                }
                Self::wake_ui(&egui_ctx_slot);

                // Overlap OxideStrap GitHub self-update check, local prep (only when no Oxide/SafeMode prompts), and Roblox CDN check
                std::thread::scope(|s| {
                    let h_oxide = if need_oxide_check {
                        Some(s.spawn(|| {
                            OxideStrapUpdater::check_for_update_with_timeout(
                                &config.github_repo,
                                config.skipped_launcher_version.as_deref(),
                                std::time::Duration::from_millis(2000),
                            )
                        }))
                    } else {
                        None
                    };

                    let h_prep = if can_parallel_prep {
                        Some(s.spawn(|| {
                            if cancelled.load(Ordering::Relaxed) {
                                return None;
                            }
                            if let Some(ref studio_info) = resolved_studio {
                                Some(FastLaunchEngine::prepare_studio_launch_stages_with_state(
                                    studio_info,
                                    &params,
                                    &config,
                                    Some(&state_snap),
                                    false,
                                ))
                            } else if let Some((_, ref ver_dir)) = resolved_player {
                                let player_exe = ver_dir.join("RobloxPlayerBeta.exe");
                                Some(FastLaunchEngine::prepare_player_launch_stages_with_state(
                                    ver_dir,
                                    &player_exe,
                                    &params,
                                    &config,
                                    Some(&state_snap),
                                    false,
                                ))
                            } else {
                                None
                            }
                        }))
                    } else {
                        None
                    };

                    let (check_outcome, roblox_ttl_stamp) = if let Some(local_out) = local_outcome {
                        (local_out, None)
                    } else {
                        FastLaunchEngine::check_launch_update_status_with_local_and_state(
                            &params,
                            &config,
                            std::time::Duration::from_millis(2500),
                            local_version_str,
                            Some(&state_snap),
                        )
                    };

                    let prep = h_prep.and_then(|h| h.join().ok().flatten());
                    let oxide_prompt = h_oxide.and_then(|h| {
                        h.join().ok().and_then(|res| {
                            res.ok()
                                .filter(|info| info.is_newer && info.download_url.is_some())
                        })
                    });
                    let oxide_ts = if need_oxide_check {
                        Some(now_secs)
                    } else {
                        None
                    };

                    (oxide_prompt, check_outcome, prep, roblox_ttl_stamp, oxide_ts)
                })
            };

            if cancelled.load(Ordering::Relaxed) {
                if let Some(ref h) = warm_handle {
                    h.cancel();
                }
                if !is_studio && auto_profile_applied {
                    let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
                }
                return;
            }

            if let Some(info) = oxide_update_prompt {
                if let Some(ref h) = warm_handle {
                    h.cancel();
                }
                persist_deferred_splash_state_async(deferred_roblox_ttl, deferred_oxide_ts);
                if let Ok(mut s) = state.lock() {
                    s.phase = SplashPhase::OxideUpdatePrompt {
                        latest_tag: info.tag_name.clone(),
                        html_url: info.html_url.clone(),
                    };
                    s.progress = 0.20;
                    s.status = format!("OxideStrap {} is available.", info.tag_name);
                    s.stages = [
                        StageState::Done,
                        StageState::Pending,
                        StageState::Pending,
                        StageState::Pending,
                    ];
                }
                Self::wake_ui(&egui_ctx_slot);
                return;
            }

            let auto_update_enabled = if is_studio {
                config.auto_update_roblox_studio
            } else {
                config.auto_update_roblox_player
            };

            match outcome {
                LaunchUpdateCheckOutcome::UpdateAvailable {
                    current_version,
                    latest_version,
                    channel,
                } => {
                    if let Some(ref h) = warm_handle {
                        h.cancel();
                    }
                    persist_deferred_splash_state_async(None, deferred_oxide_ts);
                    if params.install_and_play_update || auto_update_enabled {
                        Self::run_install_then_launch_on_current_thread(
                            &state,
                            &egui_ctx_slot,
                            &auto_launch_flag,
                            &cancelled,
                            &params,
                            &config,
                            auto_profile_applied,
                            Some(latest_version),
                            channel,
                            true,
                        );
                    } else {
                        if let Ok(mut s) = state.lock() {
                            s.phase = SplashPhase::UpdatePrompt {
                                current_version,
                                latest_version,
                                channel,
                            };
                            s.progress = 0.25;
                            s.status = if is_studio {
                                "A new Roblox Studio update is available.".to_string()
                            } else {
                                "A new Roblox update is available.".to_string()
                            };
                        }
                        Self::wake_ui(&egui_ctx_slot);
                    }
                }
                LaunchUpdateCheckOutcome::MissingLocal {
                    latest_version,
                    channel,
                } => {
                    if let Some(ref h) = warm_handle {
                        h.cancel();
                    }
                    persist_deferred_splash_state_async(None, deferred_oxide_ts);
                    Self::run_install_then_launch_on_current_thread(
                        &state,
                        &egui_ctx_slot,
                        &auto_launch_flag,
                        &cancelled,
                        &params,
                        &config,
                        auto_profile_applied,
                        latest_version,
                        channel,
                        false,
                    );
                }
                LaunchUpdateCheckOutcome::UpToDate | LaunchUpdateCheckOutcome::Skipped => {
                    let suppress_update_toast =
                        matches!(outcome, LaunchUpdateCheckOutcome::UpToDate);
                    Self::run_launch_on_current_thread(
                        &state,
                        &egui_ctx_slot,
                        &cancelled,
                        &params,
                        &config,
                        start_time,
                        auto_profile_applied,
                        resolved_player,
                        resolved_studio,
                        preflight_prep,
                        Some(&state_snap),
                        warm_handle,
                        suppress_update_toast,
                    );
                    persist_deferred_splash_state_async(deferred_roblox_ttl, deferred_oxide_ts);
                }
            }
        });
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_oxide_self_update_worker(
        state: Arc<Mutex<SplashState>>,
        egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
        worker_busy: Arc<AtomicBool>,
        cancelled: Arc<AtomicBool>,
        params: LaunchParams,
        raw_cli_args: Vec<String>,
        config: AppConfig,
        auto_profile_applied: bool,
        target_tag: String,
    ) -> bool {
        if cancelled.load(Ordering::Relaxed) {
            return false;
        }
        let Some(busy_guard) = Self::try_acquire_worker_slot(&worker_busy) else {
            return false;
        };
        {
            let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
            s.phase = SplashPhase::UpdatingOxideStrap {
                target_tag: target_tag.clone(),
            };
            s.progress = 0.05;
            s.error = None;
            s.finished = false;
            s.status = format!("Downloading OxideStrap {}...", target_tag);
            s.stages = [
                StageState::Done,
                StageState::Active,
                StageState::Pending,
                StageState::Pending,
            ];
        }
        Self::wake_ui(&egui_ctx_slot);

        thread::spawn(move || {
            let _busy_guard = busy_guard;
            if cancelled.load(Ordering::Relaxed) {
                if auto_profile_applied {
                    let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
                }
                return;
            }

            let res = OxideStrapUpdater::download_and_apply_verified_update_with_progress(
                &config.github_repo,
                |pct, msg| {
                    if let Ok(mut s) = state.lock() {
                        s.progress = pct.clamp(0.05, 0.99);
                        s.status = msg.to_string();
                        s.stages = if pct >= 0.88 {
                            [
                                StageState::Done,
                                StageState::Done,
                                StageState::Active,
                                StageState::Pending,
                            ]
                        } else {
                            [
                                StageState::Done,
                                StageState::Active,
                                StageState::Pending,
                                StageState::Pending,
                            ]
                        };
                    }
                    Self::wake_ui(&egui_ctx_slot);
                },
            );

            if cancelled.load(Ordering::Relaxed) {
                if auto_profile_applied {
                    let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
                }
                return;
            }

            match res {
                Ok(updated_exe) => {
                    if let Ok(mut s) = state.lock() {
                        s.progress = 1.0;
                        s.status = "OxideStrap updated! Relaunching...".to_string();
                        s.stages = [
                            StageState::Done,
                            StageState::Done,
                            StageState::Done,
                            StageState::Active,
                        ];
                    }
                    Self::wake_ui(&egui_ctx_slot);

                    if auto_profile_applied {
                        let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
                    }
                    if cancelled.load(Ordering::Relaxed) {
                        return;
                    }
                    let forward_args = build_relaunch_args(&raw_cli_args, &params);
                    match OxideStrapUpdater::relaunch_updated_exe_with_args(
                        &updated_exe,
                        &forward_args,
                    ) {
                        Ok(()) => {
                            if let Ok(mut s) = state.lock() {
                                s.stages = [StageState::Done; 4];
                                s.relaunched_after_self_update = true;
                            }
                            Self::wake_ui(&egui_ctx_slot);
                        }
                        Err(err) => {
                            if let Ok(mut s) = state.lock() {
                                s.phase = SplashPhase::OxideUpdateFailed {
                                    error: err,
                                    target_tag,
                                };
                                s.stages[3] = StageState::Failed;
                                s.status = "Failed to relaunch updated OxideStrap.".to_string();
                            }
                            Self::wake_ui(&egui_ctx_slot);
                        }
                    }
                }
                Err(err) => {
                    if let Ok(mut s) = state.lock() {
                        s.phase = SplashPhase::OxideUpdateFailed {
                            error: err,
                            target_tag,
                        };
                        s.stages[1] = StageState::Failed;
                        s.status = "OxideStrap update failed.".to_string();
                    }
                    Self::wake_ui(&egui_ctx_slot);
                }
            }
        });
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_launch_worker(
        state: Arc<Mutex<SplashState>>,
        egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
        worker_busy: Arc<AtomicBool>,
        cancelled: Arc<AtomicBool>,
        params: LaunchParams,
        config: AppConfig,
        start_time: std::time::Instant,
        auto_profile_applied: bool,
        suppress_update_toast: bool,
    ) -> bool {
        if cancelled.load(Ordering::Relaxed) {
            return false;
        }
        let Some(busy_guard) = Self::try_acquire_worker_slot(&worker_busy) else {
            return false;
        };
        {
            let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
            s.phase = SplashPhase::Launching;
            s.finished = false;
            s.error = None;
        }
        Self::wake_ui(&egui_ctx_slot);

        thread::spawn(move || {
            let _busy_guard = busy_guard;
            Self::run_launch_on_current_thread(
                &state,
                &egui_ctx_slot,
                &cancelled,
                &params,
                &config,
                start_time,
                auto_profile_applied,
                None,
                None,
                None,
                None,
                None,
                suppress_update_toast,
            );
        });
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_launch_worker_for_installed(
        state: Arc<Mutex<SplashState>>,
        egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
        worker_busy: Arc<AtomicBool>,
        cancelled: Arc<AtomicBool>,
        params: LaunchParams,
        config: AppConfig,
        start_time: std::time::Instant,
        auto_profile_applied: bool,
        installed_version: String,
        installed_dir: std::path::PathBuf,
    ) -> bool {
        if cancelled.load(Ordering::Relaxed) {
            return false;
        }
        let Some(busy_guard) = Self::try_acquire_worker_slot(&worker_busy) else {
            return false;
        };
        {
            let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
            s.phase = SplashPhase::Launching;
            s.finished = false;
            s.error = None;
        }
        Self::wake_ui(&egui_ctx_slot);

        thread::spawn(move || {
            let _busy_guard = busy_guard;
            let (explicit_player, explicit_studio) = if params.is_studio {
                let exe_path = installed_dir.join("RobloxStudioBeta.exe");
                (
                    None,
                    Some(crate::launcher::updater::RobloxStudioInfo {
                        version_dir: installed_dir,
                        exe_path,
                        version_name: installed_version,
                    }),
                )
            } else {
                (Some((installed_version, installed_dir)), None)
            };
            Self::run_launch_on_current_thread(
                &state,
                &egui_ctx_slot,
                &cancelled,
                &params,
                &config,
                start_time,
                auto_profile_applied,
                explicit_player,
                explicit_studio,
                None,
                None,
                None,
                true,
            );
        });
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_install_and_launch_worker(
        state: Arc<Mutex<SplashState>>,
        egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
        auto_launch_flag: Arc<AtomicBool>,
        worker_busy: Arc<AtomicBool>,
        cancelled: Arc<AtomicBool>,
        params: LaunchParams,
        config: AppConfig,
        auto_profile_applied: bool,
        target_version: Option<String>,
        channel: String,
        can_fallback_previous: bool,
    ) -> bool {
        if cancelled.load(Ordering::Relaxed) {
            return false;
        }
        let Some(busy_guard) = Self::try_acquire_worker_slot(&worker_busy) else {
            return false;
        };
        {
            let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
            s.phase = SplashPhase::InstallingUpdate {
                target_version: target_version.clone(),
                channel: channel.clone(),
                can_fallback_previous,
            };
            s.progress = 0.05;
            s.error = None;
            s.finished = false;
        }
        Self::wake_ui(&egui_ctx_slot);

        thread::spawn(move || {
            let _busy_guard = busy_guard;
            Self::run_install_then_launch_on_current_thread(
                &state,
                &egui_ctx_slot,
                &auto_launch_flag,
                &cancelled,
                &params,
                &config,
                auto_profile_applied,
                target_version,
                channel,
                can_fallback_previous,
            );
        });
        true
    }

    fn run_internal(
        params: LaunchParams,
        mut config: AppConfig,
        raw_cli_args: Vec<String>,
        preview_mode: bool,
    ) -> Result<(), eframe::Error> {
        let is_studio = params.is_studio;
        let safe_mode = params.safe_mode;
        // Windows OS Compatibility Advisory Check
        if !preview_mode {
            let os_info = crate::launcher::os_compat::OsInfo::detect();
            if !os_info.is_roblox_supported() {
                if !crate::launcher::os_compat::OsInfo::show_native_advisory_dialog() {
                    return Ok(());
                }
            }
        }

        let mut auto_profile_applied = if !preview_mode
            && !is_studio
            && !safe_mode
            && (!config.place_profile_rules.is_empty()
                || AppState::state_file_may_have_auto_profile_restore())
        {
            crate::profiles::ProfileManager::apply_place_profile_for_launch(
                &mut config,
                params.place_id,
                is_studio,
                safe_mode,
            )
        } else {
            false
        };
        let auto_profile_guard = AutoProfileDropGuard::new(auto_profile_applied && !is_studio);

        // Ultra-fast RuStudio handoff: skip AppState disk load, Official Studio FastFlags/Crash Doctor,
        // update checks, and OpenGL Splash window startup entirely for sub-5ms launch directly into RuStudio.
        let mut instant_launch_error: Option<String> = None;
        if !preview_mode && is_studio {
            let rustudio_target = if params.force_rustudio {
                Some(FastLaunchEngine::resolve_rustudio_exe(&config))
            } else {
                FastLaunchEngine::should_route_studio_to_rustudio(&params, &config).map(Some)
            };
            if let Some(resolved_opt) = rustudio_target {
                match FastLaunchEngine::launch_rustudio_with_telemetry(
                    &params,
                    &config,
                    resolved_opt,
                    None,
                    |_pct, _msg, _stages| {},
                ) {
                    Ok(_) => return Ok(()),
                    Err(err) => {
                        instant_launch_error = Some(err);
                    }
                }
            }
        }

        // Load AppState ONCE in run_internal (skipped in preview mode) and share across Crash Doctor,
        // Instant Launch version/TTL checks, and the preflight worker.
        let initial_state = if !preview_mode && instant_launch_error.is_none() {
            Some(AppState::load_raw())
        } else {
            None
        };

        let pending_crash_guard = if instant_launch_error.is_none()
            && should_run_splash_crash_guard(preview_mode, &params)
        {
            let flags_map = resolve_splash_crash_guard_flags_map(
                &config,
                is_studio,
                auto_profile_applied,
                initial_state.as_ref(),
            );
            let critical =
                crate::launcher::crash_doctor::CrashDoctor::diagnose_prelaunch_critical_flags_from_map(
                    &config,
                    &flags_map,
                );
            if critical.is_empty() {
                None
            } else {
                let flags_text =
                    crate::fastflags::manager::FastFlagManager::format_flags_map_categorized(
                        &flags_map,
                    );
                Some(SplashCrashGuard {
                    issues: critical,
                    flags_text,
                    params: params.clone(),
                    auto_profile_applied,
                })
            }
        } else {
            None
        };

        // Instant Launch when Up-to-Date: bypass eframe/OpenGL completely when local build is verified
        // up-to-date or update checks are skipped; on launch error open Splash directly in error display mode.
        if !preview_mode
            && instant_launch_error.is_none()
            && config.skip_splash_when_up_to_date
            && pending_crash_guard.is_none()
            && !params.install_and_play_update
        {
            if let Some(ref st) = initial_state {
                let resolved_studio = if is_studio {
                    crate::launcher::updater::RobloxUpdater::find_local_studio_with_state(st)
                } else {
                    None
                };
                let resolved_player = if is_studio {
                    None
                } else {
                    crate::launcher::updater::RobloxUpdater::resolve_player_version_for_launch_with_state(
                        &config,
                        st,
                    )
                };
                let local_ver = if is_studio {
                    resolved_studio.as_ref().map(|s| s.version_name.as_str())
                } else {
                    resolved_player.as_ref().map(|(name, _)| name.as_str())
                };
                let has_local_exe = if is_studio {
                    resolved_studio
                        .as_ref()
                        .map_or(false, |s| s.exe_path.is_file())
                } else {
                    resolved_player
                        .as_ref()
                        .map_or(false, |(_, dir)| dir.join("RobloxPlayerBeta.exe").is_file())
                };
                let local_outcome = FastLaunchEngine::try_resolve_launch_update_locally_with_state(
                    &params,
                    &config,
                    local_ver,
                    Some(st),
                );
                if can_instant_launch_without_splash(
                    preview_mode,
                    &config,
                    pending_crash_guard.is_some(),
                    &params,
                    local_outcome.as_ref(),
                    has_local_exe,
                ) {
                    let suppress_update_toast = matches!(
                        local_outcome,
                        Some(LaunchUpdateCheckOutcome::UpToDate)
                    );
                    crate::launcher::load_accelerator::spawn_dns_prewarm(is_studio);
                    let warm_handle = if let Some(ref studio_info) = resolved_studio {
                        Some(
                            crate::launcher::load_accelerator::spawn_target_binary_prefetch(
                                crate::launcher::load_accelerator::studio_warm_paths(
                                    &studio_info.version_dir,
                                    &studio_info.exe_path,
                                ),
                            ),
                        )
                    } else if let Some((_, ref ver_dir)) = resolved_player {
                        Some(
                            crate::launcher::load_accelerator::spawn_target_binary_prefetch(
                                crate::launcher::load_accelerator::player_warm_paths(
                                    ver_dir,
                                    config.rendering_api.clone(),
                                ),
                            ),
                        )
                    } else {
                        None
                    };
                    let instant_res = if is_studio {
                        FastLaunchEngine::launch_studio_with_telemetry_prepared_with_state(
                            &params,
                            &config,
                            resolved_studio,
                            None,
                            Some(st),
                            warm_handle,
                            suppress_update_toast,
                            |_pct, _msg, _stages| {},
                        )
                    } else {
                        FastLaunchEngine::launch_with_telemetry_prepared_with_state(
                            &params,
                            &config,
                            resolved_player,
                            None,
                            Some(st),
                            warm_handle,
                            suppress_update_toast,
                            |_pct, _msg, _stages| {},
                        )
                    };
                    match instant_res {
                        Ok(result) => {
                            if !is_studio && auto_profile_applied {
                                if let Some(pid) = result.child_pid {
                                    crate::profiles::ProfileManager::register_auto_profile_pid(pid);
                                    auto_profile_guard.disarm();
                                } else {
                                    auto_profile_guard.disarm();
                                    let _ =
                                        crate::profiles::ProfileManager::release_auto_profile_pid(
                                            None,
                                        );
                                }
                            }
                            return Ok(());
                        }
                        Err(err) => {
                            if !is_studio && auto_profile_applied {
                                auto_profile_guard.disarm();
                                auto_profile_applied = false;
                                let _ =
                                    crate::profiles::ProfileManager::release_auto_profile_pid(None);
                            }
                            if !crate::launcher::gpu_driver::is_test_harness_active() {
                                crate::launcher::perf_runtime::recover_stale_power_mode_if_idle();
                                crate::launcher::perf_runtime::recover_stale_game_mode_if_idle();
                            }
                            instant_launch_error = Some(err);
                        }
                    }
                }
            }
        }

        let handshake_summary = params.handshake_summary();
        let has_instant_err = instant_launch_error.is_some();
        let initial_status = if has_instant_err {
            if is_studio {
                "Roblox Studio launch failed.".to_string()
            } else {
                "Roblox launch failed.".to_string()
            }
        } else if pending_crash_guard.is_some() {
            "Pre-launch Crash Doctor detected critical FastFlag risks.".to_string()
        } else if safe_mode {
            format!("SAFE MODE | {}...", handshake_summary)
        } else {
            format!("{}...", handshake_summary)
        };
        let state = Arc::new(Mutex::new(SplashState {
            phase: if preview_mode || has_instant_err {
                SplashPhase::Launching
            } else {
                SplashPhase::CheckingUpdate
            },
            progress: if has_instant_err { 1.0 } else { 0.08 },
            status: initial_status,
            handshake_info: handshake_summary,
            stages: if has_instant_err {
                [
                    StageState::Done,
                    StageState::Done,
                    StageState::Done,
                    StageState::Failed,
                ]
            } else {
                [
                    StageState::Active,
                    StageState::Pending,
                    StageState::Pending,
                    StageState::Pending,
                ]
            },
            elapsed_ms: None,
            finished: has_instant_err,
            error: instant_launch_error,
            child_pid: None,
            relaunched_after_self_update: false,
        }));

        let egui_ctx_slot: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
        let start_time = std::time::Instant::now();
        let ui_language = effective_language(&config);
        let auto_launch_after_done = config.splash_auto_launch_after_update;
        let auto_launch_flag = Arc::new(AtomicBool::new(auto_launch_after_done));
        let worker_busy = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::new(AtomicBool::new(false));

        if !preview_mode && pending_crash_guard.is_none() && !has_instant_err {
            Self::spawn_preflight_worker(
                Arc::clone(&state),
                Arc::clone(&egui_ctx_slot),
                Arc::clone(&auto_launch_flag),
                Arc::clone(&worker_busy),
                Arc::clone(&cancelled),
                params.clone(),
                config.clone(),
                start_time,
                auto_profile_applied,
                true,
                initial_state,
            );
        }

        // Slight size distinction while staying in the exact OxideStrap design system
        let (win_w, win_h) = if pending_crash_guard.is_some() {
            (540.0_f32, 380.0_f32)
        } else if is_studio {
            (526.0_f32, 290.0_f32)
        } else {
            (510.0_f32, 278.0_f32)
        };
        let (screen_w, screen_h) = unsafe {
            let w = windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSCREEN,
            );
            let h = windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows_sys::Win32::UI::WindowsAndMessaging::SM_CYSCREEN,
            );
            (w as f32, h as f32)
        };

        let pos_x = ((screen_w - win_w) / 2.0).max(0.0);
        let pos_y = ((screen_h - win_h) / 2.0).max(0.0);
        let title = if is_studio {
            if preview_mode {
                "OxideStrap Studio (Preview)"
            } else {
                "OxideStrap Studio"
            }
        } else if preview_mode {
            "OxideStrap (Preview)"
        } else {
            "OxideStrap"
        };

        let mut viewport = egui::ViewportBuilder::default()
            .with_inner_size([win_w, win_h])
            .with_position([pos_x, pos_y])
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_icon(crate::assets::icon_data::get_icon_data())
            .with_title(title)
            .with_active(true);
        if !preview_mode {
            viewport = viewport.with_always_on_top();
        }

        let options = eframe::NativeOptions {
            viewport,
            vsync: true,
            ..Default::default()
        };

        let state_for_app = Arc::clone(&state);
        let ctx_slot_for_app = Arc::clone(&egui_ctx_slot);
        let params_for_app = params.clone();
        let worker_busy_for_app = Arc::clone(&worker_busy);
        let cancelled_for_app = Arc::clone(&cancelled);
        let guard_handle = auto_profile_guard.handle();
        let initial_tier: u8 = if pending_crash_guard.is_some() { 2 } else { 0 };
        let run_res = eframe::run_native(
            title,
            options,
            Box::new(move |cc| {
                setup_splash_ascii_fonts(&cc.egui_ctx);
                crate::ui::style::StyleManager::ensure_fonts_for_language(&cc.egui_ctx, ui_language);
                crate::ui::style::StyleManager::apply_theme_for_config(&cc.egui_ctx, &config);
                if let Ok(mut guard) = ctx_slot_for_app.lock() {
                    *guard = Some(cc.egui_ctx.clone());
                }
                // SplashApp now owns the auto-profile lifecycle; disarm the run_internal Drop guard.
                guard_handle.store(false, Ordering::SeqCst);
                Ok(Box::new(SplashApp {
                    state: state_for_app,
                    config,
                    ui_language,
                    launch_params: params_for_app,
                    raw_cli_args,
                    auto_launch_after_done,
                    auto_launch_flag,
                    worker_busy: worker_busy_for_app,
                    cancelled: cancelled_for_app,
                    is_studio,
                    safe_mode,
                    preview_mode,
                    auto_profile_applied,
                    start_time,
                    first_painted_at: None,
                    rendered_frames: 0,
                    icon_tex: None,
                    is_closing: false,
                    viewport_size_tier: initial_tier,
                    pending_crash_guard,
                    egui_ctx_slot: ctx_slot_for_app,
                }))
            }),
        );
        if run_res.is_err() {
            cancelled.store(true, Ordering::SeqCst);
        }
        run_res
    }

    fn cancel_launch(&mut self, ctx: &egui::Context) {
        self.cancelled.store(true, Ordering::SeqCst);
        let mut should_release = self.auto_profile_applied;
        if let Some(guard) = self.pending_crash_guard.take() {
            should_release = guard.auto_profile_applied;
        }
        if should_release {
            self.auto_profile_applied = false;
            let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
        }
        if !self.preview_mode && !crate::launcher::gpu_driver::is_test_harness_active() {
            crate::launcher::perf_runtime::recover_stale_power_mode_if_idle();
            crate::launcher::perf_runtime::recover_stale_game_mode_if_idle();
        }
        self.begin_fast_close(ctx);
    }

    fn begin_fast_close(&mut self, ctx: &egui::Context) {
        if self.is_closing {
            return;
        }
        self.is_closing = true;
        crate::ui::drive_fast_close_frame(ctx);
    }

    fn render_btn(ui: &mut egui::Ui, is_minimize: bool) -> egui::Response {
        let size = egui::vec2(26.0, 22.0);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        let painter = ui.painter();
        let is_hovered = response.hovered();

        if is_hovered {
            let bg = if is_minimize {
                ui.visuals().widgets.hovered.bg_fill
            } else {
                egui::Color32::from_rgb(220, 50, 50)
            };
            painter.rect_filled(rect, 4.0, bg);
        }

        let stroke_color = if is_hovered && !is_minimize {
            egui::Color32::WHITE
        } else {
            ui.visuals().text_color()
        };
        let stroke = egui::Stroke::new(1.3_f32, stroke_color);
        let center = rect.center();

        if is_minimize {
            let p1 = egui::pos2(center.x - 4.5, center.y);
            let p2 = egui::pos2(center.x + 4.5, center.y);
            painter.line_segment([p1, p2], stroke);
        } else {
            let r = 4.0;
            painter.line_segment(
                [egui::pos2(center.x - r, center.y - r), egui::pos2(center.x + r, center.y + r)],
                stroke,
            );
            painter.line_segment(
                [egui::pos2(center.x - r, center.y + r), egui::pos2(center.x + r, center.y - r)],
                stroke,
            );
        }

        response
    }
}

impl eframe::App for SplashApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0] // Transparent background for rounded frame
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.update_ui(ctx);
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(gl) = gl {
            crate::ui::aurora_volumetric::destroy_gl_aurora(gl);
        }
    }
}

impl SplashApp {
    pub fn update_ui(&mut self, ctx: &egui::Context) {
        if self.is_closing {
            crate::ui::handle_closing_repaint(ctx);
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested()) {
            self.cancel_launch(ctx);
            return;
        }

        let elapsed = self.start_time.elapsed().as_secs_f32();
        let min_visible_time = 0.35_f32;
        let visible_elapsed = self
            .first_painted_at
            .map(|t| t.elapsed().as_secs_f32())
            .unwrap_or(0.0);

        let (
            phase,
            progress,
            status,
            handshake_info,
            stages,
            elapsed_ms,
            finished,
            error,
            relaunched_after_self_update,
        ) = if self.preview_mode {
            let cycle = elapsed % 5.4;
            let base_handshake = self.state.lock().map(|s| s.handshake_info.clone()).unwrap_or_default();
            let (p, msg, stage_arr, done) = if cycle < 0.85 {
                let m = if self.is_studio {
                    "Preview: Locating Roblox Studio build & validating URI..."
                } else {
                    "Preview: Validating Roblox Player Handshake & build..."
                };
                (
                    0.12 + (cycle / 0.85) * 0.18,
                    m,
                    [StageState::Active, StageState::Pending, StageState::Pending, StageState::Pending],
                    false,
                )
            } else if cycle < 1.80 {
                let m = if self.is_studio {
                    "Preview: Injecting isolated Studio ClientAppSettings.json FastFlags..."
                } else {
                    "Preview: Applying ClientAppSettings.json FastFlags & GPU flip-model..."
                };
                (
                    0.34 + ((cycle - 0.85) / 0.95) * 0.28,
                    m,
                    [StageState::Done, StageState::Active, StageState::Pending, StageState::Pending],
                    false,
                )
            } else if cycle < 2.65 {
                let m = if self.is_studio {
                    "Preview: Syncing Studio Engine XML FPS & GPU presentation..."
                } else {
                    "Preview: Syncing Engine XML, sound themes & asset mods..."
                };
                (
                    0.66 + ((cycle - 1.80) / 0.85) * 0.22,
                    m,
                    [StageState::Done, StageState::Done, StageState::Active, StageState::Pending],
                    false,
                )
            } else if cycle < 3.40 {
                let m = if self.is_studio {
                    "Preview: Spawning RobloxStudioBeta.exe (Press Esc or Cancel to close)"
                } else {
                    "Preview: Spawning RobloxPlayerBeta.exe (Press Esc or Cancel to close)"
                };
                (
                    0.90 + ((cycle - 2.65) / 0.75) * 0.08,
                    m,
                    [StageState::Done, StageState::Done, StageState::Done, StageState::Active],
                    false,
                )
            } else {
                let m = if self.is_studio {
                    "Preview Ready: Roblox Studio splash (Press Esc or Cancel to close)"
                } else {
                    "Preview Ready: Player Beta splash (Press Esc or Cancel to close)"
                };
                (1.0, m, [StageState::Done; 4], true)
            };
            let ms = if done { Some(148) } else { None };
            (
                SplashPhase::Launching,
                p,
                msg.to_string(),
                base_handshake,
                stage_arr,
                ms,
                done,
                None,
                false,
            )
        } else {
            let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (
                s.phase.clone(),
                s.progress,
                s.status.clone(),
                s.handshake_info.clone(),
                s.stages,
                s.elapsed_ms,
                s.finished,
                s.error.clone(),
                s.relaunched_after_self_update,
            )
        };

        if relaunched_after_self_update {
            self.begin_fast_close(ctx);
            return;
        }

        // Smoothly expand/compact splash height when entering or exiting downloads / interactive prompts
        let desired_tier: u8 = if self.pending_crash_guard.is_some() || phase.is_interactive_wait() {
            2
        } else if phase.is_installing() || phase.is_updating_oxide() {
            1
        } else {
            0
        };
        if desired_tier != self.viewport_size_tier {
            self.viewport_size_tier = desired_tier;
            let next_size = match desired_tier {
                2 => egui::vec2(540.0, 360.0),
                1 => egui::vec2(526.0, 322.0),
                _ if self.is_studio => egui::vec2(526.0, 290.0),
                _ => egui::vec2(510.0, 278.0),
            };
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(next_size));
        }

        let visual_progress = if finished && phase == SplashPhase::Launching {
            1.0_f32
        } else {
            progress.clamp(0.0, 0.99)
        };

        // Auto-close promptly only in Launching phase once splash has rendered visibly for min_visible_time
        if self.pending_crash_guard.is_none()
            && phase == SplashPhase::Launching
            && splash_ready_to_auto_close(
                self.preview_mode,
                self.rendered_frames,
                finished,
                error.is_some(),
                visible_elapsed,
                min_visible_time,
            )
        {
            self.begin_fast_close(ctx);
            return;
        }

        // Worker wakes UI immediately via request_repaint(); pump 25ms while animating and schedule
        // ONE exact wake timer once finished + 2 frames painted so OpenGL stops repainting during boot.
        if let Some(repaint_delay) = compute_splash_repaint_delay(
            self.preview_mode,
            self.pending_crash_guard.is_some(),
            phase.is_interactive_wait(),
            finished,
            self.rendered_frames,
            visible_elapsed,
            min_visible_time,
        ) {
            ctx.request_repaint_after(repaint_delay);
        }

        self.paint_outer_frame(ctx);
        self.render_bottom_bar(ctx);
        self.render_splash_body(
            ctx,
            phase,
            visual_progress,
            &status,
            &handshake_info,
            stages,
            elapsed_ms,
            finished,
            error,
        );
        self.first_painted_at.get_or_insert_with(std::time::Instant::now);
        self.rendered_frames = self.rendered_frames.saturating_add(1);
    }

    /// Unified OxideStrap outer frame matching both the main menu and HUD notification overlay.
    fn paint_outer_frame(&self, ctx: &egui::Context) {
        let _ = crate::ui::style::StyleManager::paint_window_outer_frame_for_config(
            ctx,
            false,
            &self.config,
            self.start_time.elapsed().as_secs_f64(),
        );
    }

    /// Unified bottom status bar shared between Player Beta and Roblox Studio splash modes.
    fn render_bottom_bar(&mut self, ctx: &egui::Context) {
        let bottom_frame = egui::Frame::none()
            .rounding(egui::Rounding {
                nw: 0.0,
                ne: 0.0,
                sw: 10.0,
                se: 10.0,
            })
            .inner_margin(egui::Margin {
                left: 14.0,
                right: 14.0,
                top: 3.0,
                bottom: 8.0,
            });

        egui::TopBottomPanel::bottom("splash_status_bar")
            .frame(bottom_frame)
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.separator();
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    let fps_text = if self.config.target_fps >= crate::config::UNLIMITED_FPS {
                        "Uncapped (9999 FPS)".to_string()
                    } else {
                        format!("{} FPS", self.config.target_fps)
                    };
                    let api_str = match self.config.rendering_api {
                        crate::config::RenderingApi::Direct3D11 => "Direct3D 11",
                        crate::config::RenderingApi::Vulkan => "Vulkan",
                        crate::config::RenderingApi::Direct3D10 => "Direct3D 10",
                        crate::config::RenderingApi::Automatic => "Automatic",
                    };
                    let lang = self.ui_language;
                    let palette = crate::ui::themes::ThemePalette::for_config(&self.config);
                    if self.safe_mode {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 200, 80),
                            egui::RichText::new(tr_str(
                                lang,
                                "Safe Mode: Zero Custom FastFlags | Mods Disabled",
                            ))
                            .size(11.5),
                        );
                    } else {
                        let profile_prefix = if self.is_studio {
                            tr_str(lang, "Studio Profile")
                        } else {
                            tr_str(lang, "Profile")
                        };
                        ui.colored_label(
                            palette.accent_primary,
                            egui::RichText::new(format!("{}: {} | {}", profile_prefix, fps_text, api_str)).size(11.5),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(
                                egui::RichText::new(tr_str(lang, "Cancel"))
                                    .size(11.5)
                                    .color(palette.text_primary),
                            )
                            .clicked()
                        {
                            self.cancel_launch(ctx);
                            return;
                        }
                        ui.add_space(6.0);
                        let arch_tag = match std::env::consts::ARCH {
                            "x86_64" => "x64",
                            "x86" => "x32",
                            "aarch64" => "ARM64",
                            other => other,
                        };
                        ui.weak(format!("Native Rust ({})", arch_tag));
                    });
                });
            });
    }

    /// Unified themed pill badge ("v0.7.0 | <arch>" or mode tag).
    fn render_menu_blue_pill(
        ui: &mut egui::Ui,
        label: &str,
        palette: &crate::ui::themes::ThemePalette,
    ) {
        let badge_frame = egui::Frame::none()
            .fill(palette.pill_bg)
            .stroke(egui::Stroke::new(1.0_f32, palette.pill_border))
            .rounding(4.0)
            .inner_margin(egui::Margin::symmetric(6.0, 2.0));
        badge_frame.show(ui, |ui| {
            ui.label(
                egui::RichText::new(label)
                    .size(10.5)
                    .color(palette.pill_text)
                    .strong(),
            );
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_splash_body(
        &mut self,
        ctx: &egui::Context,
        phase: SplashPhase,
        visual_progress: f32,
        status: &str,
        handshake_info: &str,
        stages: [StageState; 4],
        elapsed_ms: Option<u64>,
        finished: bool,
        error: Option<String>,
    ) {
        let central_frame = egui::Frame::none()
            .rounding(egui::Rounding {
                nw: 10.0,
                ne: 10.0,
                sw: 0.0,
                se: 0.0,
            })
            .inner_margin(egui::Margin {
                left: 12.0,
                right: 12.0,
                top: 12.0,
                bottom: 4.0,
            });

        egui::CentralPanel::default().frame(central_frame).show(ctx, |ui| {
            // Draggable custom title bar matching Main Menu and Player Beta Splash (trimmed right so drag never steals X/Min clicks)
            let titlebar_id = ui.id().with("custom_titlebar");
            let titlebar_rect = ui.available_rect_before_wrap();
            let bar_rect = crate::ui::titlebar_drag_rect(titlebar_rect, 28.0, 68.0);
            let response = ui.interact(bar_rect, titlebar_id, egui::Sense::click_and_drag());
            if response.drag_started_by(egui::PointerButton::Primary) || response.dragged_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }

            let icon_id = self
                .icon_tex
                .get_or_insert_with(|| {
                    ctx.load_texture(
                        "splash_app_icon",
                        crate::assets::icon_data::get_color_image(),
                        egui::TextureOptions::LINEAR,
                    )
                })
                .id();

            let lang = self.ui_language;
            let palette = crate::ui::themes::ThemePalette::for_config(&self.config);

            ui.horizontal(|ui| {
                ui.add_space(2.0);
                ui.image((icon_id, egui::vec2(19.0, 19.0)));
                ui.add_space(3.0);
                ui.label(
                    egui::RichText::new("OXIDESTRAP")
                        .font(crate::ui::style::StyleManager::title_font(14.5))
                        .color(palette.title_color),
                );

                let arch_label = match std::env::consts::ARCH {
                    "x86_64" => "x86_64",
                    "x86" => "x32 (32-bit)",
                    "aarch64" => "ARM64",
                    "arm" => "ARM32",
                    other => other,
                };
                Self::render_menu_blue_pill(
                    ui,
                    &format!("v{} | {}", env!("CARGO_PKG_VERSION"), arch_label),
                    &palette,
                );
                if self.safe_mode {
                    Self::render_menu_blue_pill(ui, tr_str(lang, "SAFE MODE"), &palette);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if Self::render_btn(ui, false).clicked() {
                        self.cancel_launch(ctx);
                        return;
                    }
                    if Self::render_btn(ui, true).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                });
            });

            if self.is_closing {
                return;
            }

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(8.0);

            if let Some(mut guard) = self.pending_crash_guard.take() {
                let mut action_taken = false;
                crate::ui::style::StyleManager::card_frame(&palette).show(ui, |ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 110, 110),
                        egui::RichText::new(tr_str(
                            lang,
                            "Pre-Launch Crash Doctor Guard: Critical Flag Risk Detected",
                        ))
                        .size(13.5)
                        .strong(),
                    );
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .max_height(135.0)
                        .show(ui, |ui| {
                            for issue in &guard.issues {
                                ui.label(
                                    egui::RichText::new(format!("- {}", issue.title))
                                        .strong()
                                        .size(11.5)
                                        .color(egui::Color32::from_rgb(255, 200, 90)),
                                );
                                ui.label(egui::RichText::new(&issue.description).size(11.0).color(palette.text_muted));
                                if !issue.affected_keys.is_empty() {
                                    ui.weak(format!("Keys: {}", issue.affected_keys.join(", ")));
                                }
                                ui.add_space(4.0);
                            }
                        });
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(
                                egui::RichText::new(tr_str(lang, "Auto-Repair & Launch"))
                                    .strong()
                                    .color(egui::Color32::from_rgb(80, 235, 145)),
                            )
                            .clicked()
                        {
                            let _ = crate::launcher::crash_doctor::CrashDoctor::auto_repair(
                                &mut self.config,
                                &mut guard.flags_text,
                            );
                            if self.is_studio {
                                if let Ok(mut parsed) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(
                                    &crate::fastflags::manager::FastFlagManager::strip_json_comments(&guard.flags_text),
                                ) {
                                    crate::fastflags::manager::FastFlagManager::sanitize_studio_flags_map(&mut parsed);
                                    guard.flags_text = crate::fastflags::manager::FastFlagManager::format_flags_map_categorized(&parsed);
                                }
                                if !guard.auto_profile_applied {
                                    let _ = crate::fastflags::manager::FastFlagManager::save_studio_from_json(
                                        &guard.flags_text,
                                        &mut self.config,
                                        None,
                                    );
                                }
                            } else if !guard.auto_profile_applied {
                                let _ = crate::fastflags::manager::FastFlagManager::save_from_json(
                                    &guard.flags_text,
                                    &mut self.config,
                                    None,
                                );
                                let _ = self.config.save();
                            } else {
                                if let Ok(map) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(
                                    &crate::fastflags::manager::FastFlagManager::strip_json_comments(&guard.flags_text),
                                ) {
                                    crate::fastflags::manager::FastFlagManager::sync_config_from_flags_map(
                                        &map,
                                        &mut self.config,
                                    );
                                }
                                let _ = self.config.save();
                            }
                            if let Ok(mut s) = self.state.lock() {
                                s.status = "Crash Doctor repaired flags; checking updates & launching...".to_string();
                            }
                            Self::spawn_preflight_worker(
                                Arc::clone(&self.state),
                                Arc::clone(&self.egui_ctx_slot),
                                Arc::clone(&self.auto_launch_flag),
                                Arc::clone(&self.worker_busy),
                                Arc::clone(&self.cancelled),
                                guard.params.clone(),
                                self.config.clone(),
                                self.start_time,
                                guard.auto_profile_applied,
                                true,
                                None,
                            );
                            action_taken = true;
                        }
                        if ui
                            .button(
                                egui::RichText::new(tr_str(lang, "Launch Anyway"))
                                    .color(egui::Color32::from_rgb(255, 200, 100)),
                            )
                            .clicked()
                        {
                            if let Ok(mut s) = self.state.lock() {
                                s.status = "Launching despite Crash Doctor warning...".to_string();
                            }
                            Self::spawn_preflight_worker(
                                Arc::clone(&self.state),
                                Arc::clone(&self.egui_ctx_slot),
                                Arc::clone(&self.auto_launch_flag),
                                Arc::clone(&self.worker_busy),
                                Arc::clone(&self.cancelled),
                                guard.params.clone(),
                                self.config.clone(),
                                self.start_time,
                                guard.auto_profile_applied,
                                true,
                                None,
                            );
                            action_taken = true;
                        }
                        if ui.button(tr_str(lang, "Cancel")).clicked() {
                            self.auto_profile_applied =
                                self.auto_profile_applied || guard.auto_profile_applied;
                            self.cancel_launch(ctx);
                            action_taken = true;
                        }
                    });
                });
                if !action_taken {
                    self.pending_crash_guard = Some(guard);
                }
            } else if let SplashPhase::OxideUpdatePrompt {
                ref latest_tag,
                ref html_url,
            } = phase
            {
                let new_tag = latest_tag.clone();
                let notes_url = html_url.clone();
                crate::ui::style::StyleManager::card_frame(&palette).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(
                            palette.accent_primary,
                            egui::RichText::new(format!(
                                "{} ({})",
                                tr_str(lang, "OxideStrap Update Available"),
                                new_tag
                            ))
                            .size(14.5)
                            .strong(),
                        );
                        Self::render_menu_blue_pill(ui, tr_str(lang, "UPDATE READY"), &palette);
                    });
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "{}: {}   ->   {}: {}",
                            tr_str(lang, "Current"),
                            OxideStrapUpdater::CURRENT_VERSION,
                            tr_str(lang, "Latest"),
                            new_tag
                        ))
                        .size(11.5)
                        .monospace()
                        .color(egui::Color32::from_rgb(80, 235, 145)),
                    );
                    ui.add_space(5.0);
                    ui.label(
                        egui::RichText::new(if self.is_studio {
                            tr_str(
                                lang,
                                "Update OxideStrap now and automatically continue opening Roblox Studio, or skip and open Studio right away.",
                            )
                        } else {
                            tr_str(
                                lang,
                                "Update OxideStrap now and automatically continue launching Roblox, or skip and play right away.",
                            )
                        })
                        .size(11.5)
                        .color(palette.text_muted),
                    );
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        let update_btn = egui::Button::new(
                            egui::RichText::new(tr_str(lang, "Update OxideStrap Now"))
                                .size(12.5)
                                .strong()
                                .color(egui::Color32::from_rgb(16, 18, 26)),
                        )
                        .fill(egui::Color32::from_rgb(75, 238, 155))
                        .min_size(egui::vec2(185.0, 30.0));
                        if ui.add(update_btn).clicked() {
                            Self::spawn_oxide_self_update_worker(
                                Arc::clone(&self.state),
                                Arc::clone(&self.egui_ctx_slot),
                                Arc::clone(&self.worker_busy),
                                Arc::clone(&self.cancelled),
                                self.launch_params.clone(),
                                self.raw_cli_args.clone(),
                                self.config.clone(),
                                self.auto_profile_applied,
                                new_tag.clone(),
                            );
                        }

                        let skip_label = if self.is_studio {
                            tr_str(lang, "Skip & Open Studio")
                        } else {
                            tr_str(lang, "Skip & Play")
                        };
                        let skip_btn = egui::Button::new(
                            egui::RichText::new(skip_label).size(12.0),
                        )
                        .min_size(egui::vec2(140.0, 30.0));
                        if ui.add(skip_btn).clicked() {
                            Self::spawn_preflight_worker(
                                Arc::clone(&self.state),
                                Arc::clone(&self.egui_ctx_slot),
                                Arc::clone(&self.auto_launch_flag),
                                Arc::clone(&self.worker_busy),
                                Arc::clone(&self.cancelled),
                                self.launch_params.clone(),
                                self.config.clone(),
                                std::time::Instant::now(),
                                self.auto_profile_applied,
                                false,
                                None,
                            );
                        }

                        if ui
                            .add_sized([92.0, 30.0], egui::Button::new(tr_str(lang, "Release Notes")))
                            .clicked()
                        {
                            if crate::ui::app::MainWindow::is_safe_https_url(&notes_url) {
                                let _ = open::that(&notes_url);
                            }
                        }

                        if ui
                            .add_sized([70.0, 30.0], egui::Button::new(tr_str(lang, "Cancel")))
                            .clicked()
                        {
                            self.cancel_launch(ctx);
                        }
                    });
                });
            } else if let SplashPhase::OxideUpdateFailed {
                error: ref oxide_err,
                ref target_tag,
            } = phase
            {
                let err_copy = oxide_err.clone();
                let tag_copy = target_tag.clone();
                crate::ui::style::StyleManager::card_frame(&palette).show(ui, |ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 95, 95),
                        egui::RichText::new(tr_str(lang, "OxideStrap Update Failed"))
                            .size(14.0)
                            .strong(),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(err_copy)
                            .size(11.5)
                            .color(palette.text_muted),
                    );
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        let retry_btn = egui::Button::new(
                            egui::RichText::new(tr_str(lang, "Retry Update"))
                                .strong()
                                .color(egui::Color32::from_rgb(16, 18, 26)),
                        )
                        .fill(palette.accent_primary)
                        .min_size(egui::vec2(125.0, 28.0));
                        if ui.add(retry_btn).clicked() {
                            Self::spawn_oxide_self_update_worker(
                                Arc::clone(&self.state),
                                Arc::clone(&self.egui_ctx_slot),
                                Arc::clone(&self.worker_busy),
                                Arc::clone(&self.cancelled),
                                self.launch_params.clone(),
                                self.raw_cli_args.clone(),
                                self.config.clone(),
                                self.auto_profile_applied,
                                tag_copy.clone(),
                            );
                        }
                        let skip_label = if self.is_studio {
                            tr_str(lang, "Skip & Open Studio")
                        } else {
                            tr_str(lang, "Skip & Play")
                        };
                        if ui
                            .add_sized([155.0, 28.0], egui::Button::new(skip_label))
                            .clicked()
                        {
                            Self::spawn_preflight_worker(
                                Arc::clone(&self.state),
                                Arc::clone(&self.egui_ctx_slot),
                                Arc::clone(&self.auto_launch_flag),
                                Arc::clone(&self.worker_busy),
                                Arc::clone(&self.cancelled),
                                self.launch_params.clone(),
                                self.config.clone(),
                                std::time::Instant::now(),
                                self.auto_profile_applied,
                                false,
                                None,
                            );
                        }
                        if ui
                            .add_sized([74.0, 28.0], egui::Button::new(tr_str(lang, "Cancel")))
                            .clicked()
                        {
                            self.cancel_launch(ctx);
                        }
                    });
                });
            } else if let SplashPhase::ReadyToLaunch {
                ref installed_version,
                ref installed_dir,
            } = phase
            {
                let ver_copy = installed_version.clone();
                let dir_copy = installed_dir.clone();
                crate::ui::style::StyleManager::card_frame(&palette).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let done_title = if self.is_studio {
                            tr_str(lang, "Roblox Studio Update Complete!")
                        } else {
                            tr_str(lang, "Roblox Update Complete!")
                        };
                        ui.colored_label(
                            egui::Color32::from_rgb(80, 235, 145),
                            egui::RichText::new(done_title).size(15.0).strong(),
                        );
                        Self::render_menu_blue_pill(ui, tr_str(lang, "READY"), &palette);
                    });
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!("{}: {}", tr_str(lang, "Installed Version"), ver_copy))
                            .size(11.5)
                            .monospace()
                            .color(palette.text_muted),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(if self.is_studio {
                            tr_str(
                                lang,
                                "Roblox Studio has finished updating. Click below whenever you are ready to open it.",
                            )
                        } else {
                            tr_str(
                                lang,
                                "Roblox has finished updating. Click below whenever you are ready to jump in.",
                            )
                        })
                        .size(11.5)
                        .color(palette.text_muted),
                    );
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        let launch_label = if self.is_studio {
                            tr_str(lang, "Launch Roblox Studio")
                        } else {
                            tr_str(lang, "Launch Roblox")
                        };
                        let launch_btn = egui::Button::new(
                            egui::RichText::new(launch_label)
                                .size(12.5)
                                .strong()
                                .color(egui::Color32::from_rgb(16, 18, 26)),
                        )
                        .fill(egui::Color32::from_rgb(75, 238, 155))
                        .min_size(egui::vec2(190.0, 32.0));
                        if ui.add(launch_btn).clicked() {
                            Self::spawn_launch_worker_for_installed(
                                Arc::clone(&self.state),
                                Arc::clone(&self.egui_ctx_slot),
                                Arc::clone(&self.worker_busy),
                                Arc::clone(&self.cancelled),
                                self.launch_params.clone(),
                                self.config.clone(),
                                std::time::Instant::now(),
                                self.auto_profile_applied,
                                ver_copy.clone(),
                                dir_copy.clone(),
                            );
                        }
                        if ui
                            .add_sized([92.0, 32.0], egui::Button::new(tr_str(lang, "Close")))
                            .clicked()
                        {
                            self.cancel_launch(ctx);
                        }
                    });
                });
            } else if let SplashPhase::UpdatePrompt {
                ref current_version,
                ref latest_version,
                ref channel,
            } = phase
            {
                let cur_ver = current_version.clone();
                let new_ver = latest_version.clone();
                let chan = channel.clone();
                crate::ui::style::StyleManager::card_frame(&palette).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let title = if self.is_studio {
                            tr_str(lang, "New Roblox Studio Update Available")
                        } else {
                            tr_str(lang, "New Roblox Update Available")
                        };
                        ui.colored_label(
                            palette.accent_primary,
                            egui::RichText::new(title).size(14.5).strong(),
                        );
                        Self::render_menu_blue_pill(ui, tr_str(lang, "UPDATE READY"), &palette);
                    });
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!("{}:  {}", tr_str(lang, "Installed"), cur_ver))
                            .size(11.5)
                            .monospace()
                            .color(palette.text_muted),
                    );
                    ui.label(
                        egui::RichText::new(format!("{}:     {}", tr_str(lang, "Latest"), new_ver))
                            .size(11.5)
                            .monospace()
                            .strong()
                            .color(egui::Color32::from_rgb(80, 235, 145)),
                    );
                    if !self.is_studio && !chan.eq_ignore_ascii_case("LIVE") {
                        ui.label(
                            egui::RichText::new(format!("{}: {}", tr_str(lang, "Channel"), chan))
                                .size(11.0)
                                .color(palette.accent_secondary),
                        );
                    }
                    ui.add_space(5.0);
                    ui.label(
                        egui::RichText::new(if self.is_studio {
                            tr_str(
                                lang,
                                "Install the new Roblox Studio build inside this splash window and open it automatically, or skip to open your current build now.",
                            )
                        } else {
                            tr_str(
                                lang,
                                "Install the new Roblox build inside this splash window and launch straight into it, or skip to play your current version right now.",
                            )
                        })
                        .size(11.5)
                        .color(palette.text_muted),
                    );
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        let install_label = if self.is_studio {
                            tr_str(lang, "Install & Open New Studio")
                        } else {
                            tr_str(lang, "Install & Play New Version")
                        };
                        let install_btn = egui::Button::new(
                            egui::RichText::new(install_label)
                                .size(12.5)
                                .strong()
                                .color(egui::Color32::from_rgb(16, 18, 26)),
                        )
                        .fill(egui::Color32::from_rgb(75, 238, 155))
                        .min_size(egui::vec2(205.0, 30.0));
                        if ui.add(install_btn).clicked() {
                            Self::spawn_install_and_launch_worker(
                                Arc::clone(&self.state),
                                Arc::clone(&self.egui_ctx_slot),
                                Arc::clone(&self.auto_launch_flag),
                                Arc::clone(&self.worker_busy),
                                Arc::clone(&self.cancelled),
                                self.launch_params.clone(),
                                self.config.clone(),
                                self.auto_profile_applied,
                                Some(new_ver.clone()),
                                chan.clone(),
                                true,
                            );
                        }

                        let skip_label = if self.is_studio {
                            tr_str(lang, "Skip (Open Current Studio)")
                        } else {
                            tr_str(lang, "Skip (Play Current Version)")
                        };
                        let skip_btn = egui::Button::new(
                            egui::RichText::new(skip_label).size(12.0),
                        )
                        .min_size(egui::vec2(185.0, 30.0));
                        if ui.add(skip_btn).clicked() {
                            Self::spawn_launch_worker(
                                Arc::clone(&self.state),
                                Arc::clone(&self.egui_ctx_slot),
                                Arc::clone(&self.worker_busy),
                                Arc::clone(&self.cancelled),
                                self.launch_params.clone(),
                                self.config.clone(),
                                std::time::Instant::now(),
                                self.auto_profile_applied,
                                true,
                            );
                        }

                        if ui
                            .add_sized([74.0, 30.0], egui::Button::new(tr_str(lang, "Cancel")))
                            .clicked()
                        {
                            self.cancel_launch(ctx);
                        }
                    });
                });
            } else if let SplashPhase::InstallFailed {
                error: ref install_err,
                ref target_version,
                ref channel,
                can_fallback_previous,
            } = phase
            {
                let err_copy = install_err.clone();
                let target_copy = target_version.clone();
                let chan_copy = channel.clone();
                crate::ui::style::StyleManager::card_frame(&palette).show(ui, |ui| {
                    let heading = if self.is_studio {
                        tr_str(lang, "Roblox Studio Update Failed")
                    } else {
                        tr_str(lang, "Roblox Update Failed")
                    };
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 95, 95),
                        egui::RichText::new(heading).size(14.0).strong(),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(err_copy)
                            .size(11.5)
                            .color(palette.text_muted),
                    );
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        let retry_btn = egui::Button::new(
                            egui::RichText::new(tr_str(lang, "Retry Install"))
                                .strong()
                                .color(egui::Color32::from_rgb(16, 18, 26)),
                        )
                        .fill(palette.accent_primary)
                        .min_size(egui::vec2(120.0, 28.0));
                        if ui.add(retry_btn).clicked() {
                            Self::spawn_install_and_launch_worker(
                                Arc::clone(&self.state),
                                Arc::clone(&self.egui_ctx_slot),
                                Arc::clone(&self.auto_launch_flag),
                                Arc::clone(&self.worker_busy),
                                Arc::clone(&self.cancelled),
                                self.launch_params.clone(),
                                self.config.clone(),
                                self.auto_profile_applied,
                                target_copy.clone(),
                                chan_copy.clone(),
                                can_fallback_previous,
                            );
                        }
                        if can_fallback_previous {
                            let fallback_label = if self.is_studio {
                                tr_str(lang, "Open Previous Studio Anyway")
                            } else {
                                tr_str(lang, "Play Previous Version Anyway")
                            };
                            if ui
                                .add_sized([200.0, 28.0], egui::Button::new(fallback_label))
                                .clicked()
                            {
                                Self::spawn_launch_worker(
                                    Arc::clone(&self.state),
                                    Arc::clone(&self.egui_ctx_slot),
                                    Arc::clone(&self.worker_busy),
                                    Arc::clone(&self.cancelled),
                                    self.launch_params.clone(),
                                    self.config.clone(),
                                    std::time::Instant::now(),
                                    self.auto_profile_applied,
                                    true,
                                );
                            }
                        }
                        if ui
                            .add_sized([74.0, 28.0], egui::Button::new(tr_str(lang, "Cancel")))
                            .clicked()
                        {
                            self.cancel_launch(ctx);
                        }
                    });
                });
            } else if let Some(err) = error {
                crate::ui::style::StyleManager::card_frame(&palette).show(ui, |ui| {
                    let prefix = if self.is_studio {
                        tr_str(lang, "Studio Launch Error")
                    } else {
                        tr_str(lang, "Launch Error")
                    };
                    ui.colored_label(egui::Color32::from_rgb(255, 90, 90), format!("{}: {}", prefix, err));
                    ui.add_space(10.0);
                    if ui.button(tr_str(lang, "Dismiss")).clicked() {
                        self.begin_fast_close(ctx);
                    }
                });
            } else {
                let heading = if phase.is_updating_oxide() {
                    tr_str(lang, "Updating OxideStrap...")
                } else if phase.is_installing() {
                    if self.is_studio {
                        tr_str(lang, "Downloading Roblox Studio...")
                    } else {
                        tr_str(lang, "Downloading Roblox...")
                    }
                } else if phase == SplashPhase::CheckingUpdate {
                    if self.is_studio {
                        tr_str(lang, "Checking Roblox Studio Updates...")
                    } else {
                        tr_str(lang, "Checking Roblox Updates...")
                    }
                } else if self.is_studio {
                    tr(lang, UiKey::SplashLaunchingStudio)
                } else {
                    tr(lang, UiKey::SplashLaunchingRoblox)
                };

                crate::ui::style::StyleManager::card_frame(&palette).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.image((icon_id, egui::vec2(38.0, 38.0)));
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(heading)
                                        .size(15.0)
                                        .strong()
                                        .color(palette.title_color),
                                );
                                if let SplashPhase::UpdatingOxideStrap { ref target_tag } = phase {
                                    Self::render_menu_blue_pill(ui, target_tag, &palette);
                                } else if phase.is_installing() {
                                    Self::render_menu_blue_pill(
                                        ui,
                                        tr_str(lang, "DOWNLOADING UPDATE"),
                                        &palette,
                                    );
                                } else if self.is_studio {
                                    Self::render_menu_blue_pill(ui, "ROBLOX STUDIO", &palette);
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let status_color = if finished && phase == SplashPhase::Launching {
                                        egui::Color32::from_rgb(80, 220, 120)
                                    } else {
                                        palette.accent_primary
                                    };
                                    let badge_text = if phase.is_installing() || phase.is_updating_oxide() {
                                        tr_str(lang, "Updating").to_string()
                                    } else if phase == SplashPhase::CheckingUpdate {
                                        tr_str(lang, "Checking").to_string()
                                    } else if finished {
                                        match elapsed_ms {
                                            Some(ms) => format!("{} ({}ms)", tr_str(lang, "Ready"), ms),
                                            None => tr_str(lang, "Ready").to_string(),
                                        }
                                    } else {
                                        tr_str(lang, "Active").to_string()
                                    };
                                    ui.colored_label(
                                        status_color,
                                        egui::RichText::new(badge_text).size(11.5).strong(),
                                    );
                                    let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                                    ui.painter().circle_filled(dot_rect.center(), 3.5, status_color);
                                });
                            });
                            ui.add_space(2.0);
                            ui.label(
                                egui::RichText::new(status)
                                    .size(12.0)
                                    .color(palette.text_muted),
                            );
                            ui.add_space(1.0);
                            ui.label(
                                egui::RichText::new(handshake_info)
                                    .size(11.0)
                                    .color(palette.accent_secondary),
                            );
                            if self.is_studio {
                                ui.add_space(1.0);
                                ui.label(
                                    egui::RichText::new(tr_str(
                                        lang,
                                        "Environment: Roblox Studio | Isolated Studio FastFlags",
                                    ))
                                    .size(10.5)
                                    .color(palette.pill_text),
                                );
                            }
                        });
                    });

                    ui.add_space(10.0);

                    // Identical loading bar across Player Beta and Roblox Studio splash modes
                    let progress_bar = egui::ProgressBar::new(visual_progress)
                        .show_percentage()
                        .animate(true);
                    ui.add(progress_bar);

                    if phase.is_installing() {
                        ui.add_space(6.0);
                        if ui
                            .checkbox(
                                &mut self.auto_launch_after_done,
                                tr_str(lang, "Launch automatically after it's done"),
                            )
                            .changed()
                        {
                            let next_auto_launch = self.auto_launch_after_done;
                            self.auto_launch_flag
                                .store(next_auto_launch, Ordering::SeqCst);
                            self.config.splash_auto_launch_after_update = next_auto_launch;
                            {
                                let _lock = crate::config::ConfigFileLock::acquire();
                                if let Ok(mut disk_cfg) = AppConfig::try_load_unlocked() {
                                    disk_cfg.splash_auto_launch_after_update = next_auto_launch;
                                    let _ = disk_cfg.save_unlocked();
                                }
                                let mut disk_state = AppState::load_raw_unlocked();
                                if let Some(ref mut restore) = disk_state.auto_profile_restore {
                                    restore.original_config.splash_auto_launch_after_update =
                                        next_auto_launch;
                                    let _ = disk_state.save_unlocked();
                                }
                            }
                        }
                    }
                });
            }

            ui.add_space(8.0);

            crate::ui::style::StyleManager::card_frame(&palette).show(ui, |ui| {
                let labels: [&str; 4] = if phase.is_oxide_phase() {
                    [
                        tr_str(lang, "Check Update"),
                        tr_str(lang, "Download OxideStrap"),
                        tr_str(lang, "Verify & Replace"),
                        tr_str(lang, "Relaunch"),
                    ]
                } else if phase.is_installing() || phase.is_interactive_wait() {
                    [
                        tr_str(lang, "Check Update"),
                        tr_str(lang, "Download & Install"),
                        tr_str(lang, "Apply Flags & Mods"),
                        tr_str(lang, "Launch New Build"),
                    ]
                } else if self.is_studio {
                    [
                        tr_str(lang, "Studio URI"),
                        tr_str(lang, "Studio Flags"),
                        tr_str(lang, "Engine XML"),
                        tr_str(lang, "Studio Spawn"),
                    ]
                } else {
                    [
                        tr_str(lang, "URI Handshake"),
                        tr_str(lang, "FastFlags & GPU"),
                        tr_str(lang, "Asset Mods"),
                        tr_str(lang, "Client Spawn"),
                    ]
                };
                ui.horizontal_wrapped(|ui| {
                    for idx in 0..4 {
                        if idx > 0 {
                            ui.weak("|");
                        }
                        let state = stages[idx];
                        let (dot_color, text_color, tip) = match state {
                            StageState::Done => (
                                egui::Color32::from_rgb(80, 220, 120),
                                egui::Color32::from_rgb(80, 220, 120),
                                "Completed",
                            ),
                            StageState::Active => (
                                palette.accent_primary,
                                palette.text_primary,
                                "Running...",
                            ),
                            StageState::Warned => (
                                egui::Color32::from_rgb(255, 195, 70),
                                egui::Color32::from_rgb(255, 195, 70),
                                "Completed with non-fatal warning",
                            ),
                            StageState::Failed => (
                                egui::Color32::from_rgb(255, 90, 90),
                                egui::Color32::from_rgb(255, 90, 90),
                                "Stage failed",
                            ),
                            StageState::Pending => (
                                egui::Color32::from_rgb(100, 108, 125),
                                egui::Color32::from_rgb(140, 145, 160),
                                "Pending",
                            ),
                        };
                        let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                        ui.painter().circle_filled(dot_rect.center(), 3.5, dot_color);
                        ui.colored_label(
                            text_color,
                            egui::RichText::new(labels[idx]).size(11.0).strong(),
                        )
                        .on_hover_text(format!("{}: {}", labels[idx], tip));
                    }
                });
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instant_secs_ago(secs: u64) -> std::time::Instant {
        std::time::Instant::now()
            .checked_sub(std::time::Duration::from_secs(secs))
            .unwrap_or_else(|| {
                let t = std::time::Instant::now();
                std::thread::sleep(std::time::Duration::from_millis(360));
                t
            })
    }

    #[test]
    fn test_splash_renders_before_auto_closing_for_player_and_studio() {
        assert!(!splash_ready_to_auto_close(false, 0, true, false, 1.5, 0.85));
        assert!(!splash_ready_to_auto_close(false, 1, true, false, 1.5, 0.85));
        assert!(!splash_ready_to_auto_close(false, 2, true, false, 0.40, 0.85));
        assert!(!splash_ready_to_auto_close(false, 2, false, false, 1.5, 0.85));
        assert!(!splash_ready_to_auto_close(false, 2, true, true, 1.5, 0.85));
        assert!(!splash_ready_to_auto_close(true, 10, true, false, 5.0, 0.85));
        assert!(splash_ready_to_auto_close(false, 2, true, false, 0.85, 0.85));

        for is_studio in [false, true] {
            let state = Arc::new(Mutex::new(SplashState {
                phase: SplashPhase::Launching,
                progress: 1.0,
                status: "Spawned".to_string(),
                handshake_info: "Ready".to_string(),
                stages: [StageState::Done; 4],
                elapsed_ms: Some(18),
                finished: true,
                error: None,
                child_pid: Some(1234),
                relaunched_after_self_update: false,
            }));
            let mut splash = SplashApp {
                state,
                config: AppConfig::default(),
                ui_language: AppLanguage::English,
                launch_params: LaunchParams::default(),
                raw_cli_args: Vec::new(),
                auto_launch_after_done: true,
                auto_launch_flag: Arc::new(AtomicBool::new(true)),
                worker_busy: Arc::new(AtomicBool::new(false)),
                cancelled: Arc::new(AtomicBool::new(false)),
                is_studio,
                safe_mode: false,
                preview_mode: false,
                auto_profile_applied: false,
                start_time: instant_secs_ago(2),
                first_painted_at: None,
                rendered_frames: 0,
                icon_tex: None,
                is_closing: false,
                viewport_size_tier: 0,
                pending_crash_guard: None,
                egui_ctx_slot: Arc::new(Mutex::new(None)),
            };
            let ctx = egui::Context::default();
            setup_splash_ascii_fonts(&ctx);

            // Frames 1 and 2 must paint shapes instead of closing immediately even when worker already finished
            let out1 = ctx.run(egui::RawInput::default(), |ctx| {
                splash.update_ui(ctx);
            });
            assert!(!splash.is_closing);
            assert_eq!(splash.rendered_frames, 1);
            assert!(splash.first_painted_at.is_some());
            assert!(!out1.shapes.is_empty());

            let out2 = ctx.run(egui::RawInput::default(), |ctx| {
                splash.update_ui(ctx);
            });
            assert!(!splash.is_closing);
            assert_eq!(splash.rendered_frames, 2);
            assert!(!out2.shapes.is_empty());

            // Once rendered >= 2 frames and visible duration has elapsed, next update_ui enters closing state
            splash.first_painted_at = Some(instant_secs_ago(1));
            let out3 = ctx.run(egui::RawInput::default(), |ctx| {
                splash.update_ui(ctx);
            });
            assert!(splash.is_closing);
            assert!(out3.shapes.is_empty());
        }
    }

    #[test]
    fn test_splash_crash_guard_renders_and_cancel_restores_auto_profile() {
        struct GuardDir(std::path::PathBuf);
        impl Drop for GuardDir {
            fn drop(&mut self) {
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_splash_guard_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();
        let _g = GuardDir(temp_dir.clone());
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));

        let mut pvp = AppConfig::default();
        pvp.target_fps = 9999;
        crate::profiles::ProfileManager::save_profile("PvP", &pvp).unwrap();

        let mut def = AppConfig::default();
        def.target_fps = 240;
        def.place_profile_rules.insert(1818, "PvP".to_string());
        def.save().unwrap();

        let mut active_cfg = AppConfig::load();
        assert!(crate::profiles::ProfileManager::apply_place_profile_for_launch(
            &mut active_cfg,
            Some(1818),
            false,
            false
        ));
        assert_eq!(AppConfig::load().target_fps, 9999);

        let flags_text = r#"{"FFlagDebugGraphicsPreferVulkan":"True","FFlagDebugGraphicsPreferD3D11":"True"}"#.to_string();
        let issues = crate::launcher::crash_doctor::CrashDoctor::diagnose_prelaunch_critical_flags(
            &active_cfg,
            Some(&flags_text),
        );
        assert!(!issues.is_empty());

        let state = Arc::new(Mutex::new(SplashState {
            phase: SplashPhase::Launching,
            progress: 0.08,
            status: "Pre-launch Crash Doctor detected critical FastFlag risks.".to_string(),
            handshake_info: "Place #1818".to_string(),
            stages: [
                StageState::Active,
                StageState::Pending,
                StageState::Pending,
                StageState::Pending,
            ],
            elapsed_ms: None,
            finished: false,
            error: None,
            child_pid: None,
            relaunched_after_self_update: false,
        }));
        let mut splash = SplashApp {
            state,
            config: active_cfg,
            ui_language: AppLanguage::English,
            launch_params: LaunchParams::parse("roblox://experiences/start?placeId=1818"),
            raw_cli_args: Vec::new(),
            auto_launch_after_done: true,
            auto_launch_flag: Arc::new(AtomicBool::new(true)),
            worker_busy: Arc::new(AtomicBool::new(false)),
            cancelled: Arc::new(AtomicBool::new(false)),
            is_studio: false,
            safe_mode: false,
            preview_mode: false,
            auto_profile_applied: true,
            start_time: instant_secs_ago(2),
            first_painted_at: Some(instant_secs_ago(2)),
            rendered_frames: 3,
            icon_tex: None,
            is_closing: false,
            viewport_size_tier: 2,
            pending_crash_guard: Some(SplashCrashGuard {
                issues,
                flags_text,
                params: LaunchParams::parse("roblox://experiences/start?placeId=1818"),
                auto_profile_applied: true,
            }),
            egui_ctx_slot: Arc::new(Mutex::new(None)),
        };

        let ctx = egui::Context::default();
        setup_splash_ascii_fonts(&ctx);
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            splash.update_ui(ctx);
        });
        assert!(!out.shapes.is_empty());
        assert!(!splash.is_closing, "Splash with pending crash guard must NOT auto-close");
        assert!(splash.pending_crash_guard.is_some());

        splash.cancel_launch(&ctx);
        assert!(splash.is_closing);
        assert_eq!(AppConfig::load().target_fps, 240);
        assert!(crate::config::AppState::load_raw().auto_profile_restore.is_none());
    }

    #[test]
    fn test_concurrent_unbound_launch_crash_guard_uses_config_not_disk_bound_flags() {
        struct GuardDir(std::path::PathBuf);
        impl Drop for GuardDir {
            fn drop(&mut self) {
                crate::config::Paths::set_test_roblox_versions_dir(None);
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_splash_unbound_guard_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let versions_dir = temp_dir.join("Versions");
        let v_dir = versions_dir.join("version-abc");
        std::fs::create_dir_all(v_dir.join("ClientSettings")).unwrap();
        std::fs::write(v_dir.join("RobloxPlayerBeta.exe"), b"MZ").unwrap();
        // Disk ClientAppSettings.json holds another session's bound profile with conflicting flags
        std::fs::write(
            v_dir.join("ClientSettings").join("ClientAppSettings.json"),
            r#"{"FFlagDebugGraphicsPreferVulkan":"True","FFlagDebugGraphicsPreferD3D11":"True"}"#,
        )
        .unwrap();

        let _g = GuardDir(temp_dir.clone());
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        crate::config::Paths::set_test_roblox_versions_dir(Some(versions_dir));

        let mut bound = AppConfig::default();
        bound.rendering_api = crate::config::RenderingApi::Vulkan;
        bound.custom_flags.insert(
            "FFlagDebugGraphicsPreferD3D11".to_string(),
            serde_json::json!("True"),
        );
        crate::profiles::ProfileManager::save_profile("ConflictBound", &bound).unwrap();

        let mut def = AppConfig::default();
        def.rendering_api = crate::config::RenderingApi::Direct3D11;
        def.target_fps = 144;
        def.place_profile_rules.insert(1818, "ConflictBound".to_string());
        def.save().unwrap();

        // Instance 1 is running bound Place 1818
        let mut cfg1 = AppConfig::load();
        assert!(crate::profiles::ProfileManager::apply_place_profile_for_launch(
            &mut cfg1,
            Some(1818),
            false,
            false
        ));

        // Instance 2 launches an unbound Place 9999 -> auto_profile_applied = false, cfg2 = original_config (clean D3D11)
        let mut cfg2 = AppConfig::load();
        let applied2 = crate::profiles::ProfileManager::apply_place_profile_for_launch(
            &mut cfg2,
            Some(9999),
            false,
            false
        );
        assert!(!applied2);
        assert_eq!(cfg2.rendering_api, crate::config::RenderingApi::Direct3D11);

        let flags_text = resolve_splash_crash_guard_flags(&cfg2, false, applied2);
        let issues = crate::launcher::crash_doctor::CrashDoctor::diagnose_prelaunch_critical_flags(
            &cfg2,
            Some(&flags_text),
        );
        assert!(
            issues.is_empty(),
            "Concurrent unbound launch must inspect original_config rather than active bound profile's ClientAppSettings.json on disk, got: {:?}",
            issues
        );
    }

    #[test]
    fn test_splash_update_prompt_and_installing_phases_block_auto_close() {
        for (phase, is_studio) in [
            (
                SplashPhase::UpdatePrompt {
                    current_version: "version-old001".to_string(),
                    latest_version: "version-new002".to_string(),
                    channel: "LIVE".to_string(),
                },
                false,
            ),
            (
                SplashPhase::UpdatePrompt {
                    current_version: "version-studio-old".to_string(),
                    latest_version: "version-studio-new".to_string(),
                    channel: "LIVE".to_string(),
                },
                true,
            ),
            (
                SplashPhase::InstallingUpdate {
                    target_version: Some("version-new002".to_string()),
                    channel: "LIVE".to_string(),
                    can_fallback_previous: true,
                },
                false,
            ),
            (
                SplashPhase::InstallFailed {
                    error: "Connection reset".to_string(),
                    target_version: Some("version-new002".to_string()),
                    channel: "LIVE".to_string(),
                    can_fallback_previous: true,
                },
                false,
            ),
        ] {
            let state = Arc::new(Mutex::new(SplashState {
                phase,
                progress: 0.45,
                status: "Updating...".to_string(),
                handshake_info: "Place #1818".to_string(),
                stages: [
                    StageState::Done,
                    StageState::Active,
                    StageState::Pending,
                    StageState::Pending,
                ],
                elapsed_ms: None,
                finished: true, // even if finished were true, non-Launching phase MUST NOT auto-close
                error: None,
                child_pid: None,
                relaunched_after_self_update: false,
            }));
            let mut splash = SplashApp {
                state,
                config: AppConfig::default(),
                ui_language: AppLanguage::English,
                launch_params: LaunchParams::parse("roblox://experiences/start?placeId=1818"),
                raw_cli_args: Vec::new(),
                auto_launch_after_done: true,
                auto_launch_flag: Arc::new(AtomicBool::new(true)),
                worker_busy: Arc::new(AtomicBool::new(false)),
                cancelled: Arc::new(AtomicBool::new(false)),
                is_studio,
                safe_mode: false,
                preview_mode: false,
                auto_profile_applied: false,
                start_time: instant_secs_ago(3),
                first_painted_at: Some(instant_secs_ago(3)),
                rendered_frames: 5,
                icon_tex: None,
                is_closing: false,
                viewport_size_tier: 0,
                pending_crash_guard: None,
                egui_ctx_slot: Arc::new(Mutex::new(None)),
            };
            let ctx = egui::Context::default();
            setup_splash_ascii_fonts(&ctx);
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                splash.update_ui(ctx);
            });
            assert!(!out.shapes.is_empty());
            assert!(!splash.is_closing, "Interactive/installing splash phases must never auto-close");
        }
    }

    #[test]
    fn test_state_file_auto_profile_restore_fast_check_preserves_restore_semantics() {
        struct GuardDir(std::path::PathBuf);
        impl Drop for GuardDir {
            fn drop(&mut self) {
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_splash_restore_fast_check_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();
        let _g = GuardDir(temp_dir.clone());
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir));

        // 1. Missing state.json -> false
        assert!(!AppState::state_file_may_have_auto_profile_restore());

        // 2. Default state.json with auto_profile_restore: null -> false
        let mut st = crate::config::AppState::default();
        st.save().unwrap();
        assert!(!AppState::state_file_may_have_auto_profile_restore());

        // 3. Active auto_profile_restore snapshot -> true (so restore still runs even if rules are empty)
        st.auto_profile_restore = Some(crate::config::AutoProfileRestoreState {
            original_config: AppConfig::default(),
            active_pids: vec![],
            pending_launcher_pids: vec![],
            last_applied_profile: Some("PvP".to_string()),
        });
        st.save().unwrap();
        assert!(AppState::state_file_may_have_auto_profile_restore());
    }

    #[test]
    fn test_splash_ready_to_launch_transition_when_auto_launch_disabled() {
        for is_studio in [false, true] {
            let state = Arc::new(Mutex::new(SplashState {
                phase: SplashPhase::InstallingUpdate {
                    target_version: Some("version-new999".to_string()),
                    channel: "LIVE".to_string(),
                    can_fallback_previous: true,
                },
                progress: 0.95,
                status: "Downloading...".to_string(),
                handshake_info: "Place #1818".to_string(),
                stages: [
                    StageState::Done,
                    StageState::Active,
                    StageState::Pending,
                    StageState::Pending,
                ],
                elapsed_ms: None,
                finished: false,
                error: None,
                child_pid: None,
                relaunched_after_self_update: false,
            }));
            let ctx_slot: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
            let installed_dir = std::path::PathBuf::from(r"C:\Mock\Versions\version-new999");

            // When auto_launch_after_done == false, transition to ReadyToLaunch and do NOT auto-launch
            let should_launch = SplashApp::finalize_post_install_transition(
                &state,
                &ctx_slot,
                false,
                is_studio,
                "version-new999".to_string(),
                installed_dir.clone(),
            );
            assert!(!should_launch);
            {
                let s = state.lock().unwrap();
                assert_eq!(
                    s.phase,
                    SplashPhase::ReadyToLaunch {
                        installed_version: "version-new999".to_string(),
                        installed_dir: installed_dir.clone(),
                    }
                );
                assert!(s.phase.is_interactive_wait());
                assert!(!s.finished);
            }

            // Rendering ReadyToLaunch paints cleanly and never auto-closes
            let mut splash = SplashApp {
                state: Arc::clone(&state),
                config: AppConfig::default(),
                ui_language: AppLanguage::English,
                launch_params: LaunchParams::parse("roblox-player:1+launchmode:play+placeId:1818"),
                raw_cli_args: Vec::new(),
                auto_launch_after_done: false,
                auto_launch_flag: Arc::new(AtomicBool::new(false)),
                worker_busy: Arc::new(AtomicBool::new(false)),
                cancelled: Arc::new(AtomicBool::new(false)),
                is_studio,
                safe_mode: false,
                preview_mode: false,
                auto_profile_applied: false,
                start_time: instant_secs_ago(3),
                first_painted_at: Some(instant_secs_ago(3)),
                rendered_frames: 5,
                icon_tex: None,
                is_closing: false,
                viewport_size_tier: 1,
                pending_crash_guard: None,
                egui_ctx_slot: ctx_slot.clone(),
            };
            let ctx = egui::Context::default();
            setup_splash_ascii_fonts(&ctx);
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                splash.update_ui(ctx);
            });
            assert!(!out.shapes.is_empty());
            assert!(!splash.is_closing);
            assert_eq!(splash.viewport_size_tier, 2);

            // When auto_launch_after_done == true, helper returns true to launch immediately
            let should_launch_now = SplashApp::finalize_post_install_transition(
                &state,
                &ctx_slot,
                true,
                is_studio,
                "version-new999".to_string(),
                installed_dir,
            );
            assert!(should_launch_now);
        }
    }

    #[test]
    fn test_splash_oxide_update_check_interval_relaunch_args_and_phases() {
        let t0: u64 = 1_750_000_000;
        assert!(!should_check_oxidestrap_update_in_splash(true, false, true, 0, t0));
        assert!(!should_check_oxidestrap_update_in_splash(false, true, true, 0, t0));
        assert!(!should_check_oxidestrap_update_in_splash(false, false, false, 0, t0));
        assert!(should_check_oxidestrap_update_in_splash(false, false, true, 0, t0));
        assert!(!should_check_oxidestrap_update_in_splash(
            false,
            false,
            true,
            t0,
            t0 + OXIDESTRAP_SPLASH_CHECK_INTERVAL_SECS - 1
        ));
        assert!(should_check_oxidestrap_update_in_splash(
            false,
            false,
            true,
            t0,
            t0 + OXIDESTRAP_SPLASH_CHECK_INTERVAL_SECS
        ));

        // Raw CLI args take priority and preserve exact roblox-player URI
        let raw_args = vec![
            "roblox-player:1+launchmode:play+placeId:1818".to_string(),
            "--safe-mode".to_string(),
        ];
        let params = LaunchParams::parse("roblox-player:1+launchmode:play+placeId:1818");
        assert_eq!(build_relaunch_args(&raw_args, &params), raw_args);

        // Fallback reconstruction from LaunchParams when raw_cli_args is empty
        let mut fallback_params = LaunchParams::parse("roblox-player:1+launchmode:play+placeId:1818");
        fallback_params.safe_mode = true;
        assert_eq!(
            build_relaunch_args(&[], &fallback_params),
            vec![
                "roblox-player:1+launchmode:play+placeId:1818".to_string(),
                "--safe-mode".to_string(),
            ]
        );

        // OxideUpdatePrompt, UpdatingOxideStrap, OxideUpdateFailed render cleanly without auto-closing
        for phase in [
            SplashPhase::OxideUpdatePrompt {
                latest_tag: "v0.8.0".to_string(),
                html_url: "https://github.com/AndrewPoke1232/oxidestrap/releases/tag/v0.8.0".to_string(),
            },
            SplashPhase::UpdatingOxideStrap {
                target_tag: "v0.8.0".to_string(),
            },
            SplashPhase::OxideUpdateFailed {
                error: "Network timeout".to_string(),
                target_tag: "v0.8.0".to_string(),
            },
        ] {
            let state = Arc::new(Mutex::new(SplashState {
                phase,
                progress: 0.42,
                status: "Updating OxideStrap...".to_string(),
                handshake_info: "Place #1818".to_string(),
                stages: [
                    StageState::Done,
                    StageState::Active,
                    StageState::Pending,
                    StageState::Pending,
                ],
                elapsed_ms: None,
                finished: true,
                error: None,
                child_pid: None,
                relaunched_after_self_update: false,
            }));
            let mut splash = SplashApp {
                state,
                config: AppConfig::default(),
                ui_language: AppLanguage::English,
                launch_params: params.clone(),
                raw_cli_args: raw_args.clone(),
                auto_launch_after_done: true,
                auto_launch_flag: Arc::new(AtomicBool::new(true)),
                worker_busy: Arc::new(AtomicBool::new(false)),
                cancelled: Arc::new(AtomicBool::new(false)),
                is_studio: false,
                safe_mode: false,
                preview_mode: false,
                auto_profile_applied: false,
                start_time: instant_secs_ago(3),
                first_painted_at: Some(instant_secs_ago(3)),
                rendered_frames: 5,
                icon_tex: None,
                is_closing: false,
                viewport_size_tier: 0,
                pending_crash_guard: None,
                egui_ctx_slot: Arc::new(Mutex::new(None)),
            };
            let ctx = egui::Context::default();
            setup_splash_ascii_fonts(&ctx);
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                splash.update_ui(ctx);
            });
            assert!(!out.shapes.is_empty());
            assert!(!splash.is_closing);
        }
    }

    #[test]
    fn test_zero_double_parse_crash_doctor_and_studio_auth_exemption() {
        // OAuth callbacks, Safe Mode, --skip-crash-guard, and preview mode all skip Crash Doctor
        let auth_params = LaunchParams::parse("roblox-studio-auth:1+code:abc123");
        assert!(!should_run_splash_crash_guard(false, &auth_params));
        let auth_upper = LaunchParams::parse("  ROBLOX-STUDIO-AUTH:1+code:xyz  ");
        assert!(!should_run_splash_crash_guard(false, &auth_upper));

        let normal_params = LaunchParams::parse("roblox-player:1+launchmode:play+placeId=1818");
        assert!(should_run_splash_crash_guard(false, &normal_params));
        assert!(!should_run_splash_crash_guard(true, &normal_params));

        let mut safe_params = normal_params.clone();
        safe_params.safe_mode = true;
        assert!(!should_run_splash_crash_guard(false, &safe_params));

        let mut skip_params = normal_params.clone();
        skip_params.skip_crash_guard = true;
        assert!(!should_run_splash_crash_guard(false, &skip_params));

        // Zero-double-parse map diagnosis matches text diagnosis identically
        // (Use Automatic rendering_api so both conflicting flags survive generate_flags)
        let mut cfg = AppConfig::default();
        cfg.rendering_api = crate::config::RenderingApi::Automatic;
        cfg.custom_flags.insert(
            "FFlagDebugGraphicsPreferVulkan".to_string(),
            serde_json::json!("True"),
        );
        cfg.custom_flags.insert(
            "FFlagDebugGraphicsPreferD3D11".to_string(),
            serde_json::json!("True"),
        );
        let preloaded = AppState::default();
        let flags_map =
            resolve_splash_crash_guard_flags_map(&cfg, false, true, Some(&preloaded));
        let from_map =
            crate::launcher::crash_doctor::CrashDoctor::diagnose_prelaunch_critical_flags_from_map(
                &cfg,
                &flags_map,
            );
        assert!(
            !from_map.is_empty(),
            "Conflicting Vulkan + D3D11 flags must trigger pre-launch Crash Doctor from map"
        );
        let formatted =
            crate::fastflags::manager::FastFlagManager::format_flags_map_categorized(&flags_map);
        let from_text =
            crate::launcher::crash_doctor::CrashDoctor::diagnose_prelaunch_critical_flags(
                &cfg,
                Some(&formatted),
            );
        assert_eq!(from_map.len(), from_text.len());
    }

    #[test]
    fn test_can_instant_launch_without_splash_gate() {
        let mut cfg = AppConfig::default();
        let params = LaunchParams::default();

        // Default config has skip_splash_when_up_to_date = false
        assert!(!can_instant_launch_without_splash(
            false,
            &cfg,
            false,
            &params,
            Some(&LaunchUpdateCheckOutcome::UpToDate),
            true,
        ));

        cfg.skip_splash_when_up_to_date = true;
        assert!(can_instant_launch_without_splash(
            false,
            &cfg,
            false,
            &params,
            Some(&LaunchUpdateCheckOutcome::UpToDate),
            true,
        ));
        assert!(can_instant_launch_without_splash(
            false,
            &cfg,
            false,
            &params,
            Some(&LaunchUpdateCheckOutcome::Skipped),
            true,
        ));

        // Blocked when live CDN check needed, update available, missing local, crash guard, preview, or --install-and-play
        assert!(!can_instant_launch_without_splash(
            false, &cfg, false, &params, None, true
        ));
        assert!(!can_instant_launch_without_splash(
            false,
            &cfg,
            false,
            &params,
            Some(&LaunchUpdateCheckOutcome::UpdateAvailable {
                current_version: "v1".to_string(),
                latest_version: "v2".to_string(),
                channel: "LIVE".to_string(),
            }),
            true,
        ));
        assert!(!can_instant_launch_without_splash(
            false,
            &cfg,
            false,
            &params,
            Some(&LaunchUpdateCheckOutcome::MissingLocal {
                latest_version: None,
                channel: "LIVE".to_string(),
            }),
            false,
        ));
        assert!(!can_instant_launch_without_splash(
            false,
            &cfg,
            true,
            &params,
            Some(&LaunchUpdateCheckOutcome::UpToDate),
            true,
        ));
        assert!(!can_instant_launch_without_splash(
            true,
            &cfg,
            false,
            &params,
            Some(&LaunchUpdateCheckOutcome::UpToDate),
            true,
        ));
        assert!(!can_instant_launch_without_splash(
            false,
            &cfg,
            false,
            &params,
            Some(&LaunchUpdateCheckOutcome::UpToDate),
            false,
        ));
        let mut install_params = params.clone();
        install_params.install_and_play_update = true;
        assert!(!can_instant_launch_without_splash(
            false,
            &cfg,
            false,
            &install_params,
            Some(&LaunchUpdateCheckOutcome::UpToDate),
            true,
        ));
    }

    #[test]
    fn test_compute_splash_repaint_delay_single_wake_after_spawn() {
        let min_vis = 0.35_f32;
        // Preview mode pumps at 33ms
        assert_eq!(
            compute_splash_repaint_delay(true, false, false, false, 0, 0.0, min_vis),
            Some(std::time::Duration::from_millis(33))
        );
        // Crash guard or interactive wait stops polling
        assert_eq!(
            compute_splash_repaint_delay(false, true, false, false, 2, 0.0, min_vis),
            None
        );
        assert_eq!(
            compute_splash_repaint_delay(false, false, true, false, 2, 0.0, min_vis),
            None
        );
        // Active progress animation or < 2 rendered frames stays at 25ms
        assert_eq!(
            compute_splash_repaint_delay(false, false, false, false, 2, 0.10, min_vis),
            Some(std::time::Duration::from_millis(25))
        );
        assert_eq!(
            compute_splash_repaint_delay(false, false, false, true, 1, 0.05, min_vis),
            Some(std::time::Duration::from_millis(25))
        );
        // Once finished and >= 2 frames rendered, schedules ONE single exact wakeup for remaining dwell
        let single_wake = compute_splash_repaint_delay(false, false, false, true, 2, 0.05, min_vis)
            .expect("Expected single dwell wakeup");
        assert!(
            (single_wake.as_secs_f32() - 0.30_f32).abs() < 0.002_f32,
            "Expected ~0.30s single wake, got {:?}",
            single_wake
        );
        // Near-boundary remaining time clamps cleanly to 0.01s floor
        let clamped_wake = compute_splash_repaint_delay(false, false, false, true, 2, 0.349, min_vis)
            .expect("Expected clamped single wakeup");
        assert!(
            (clamped_wake.as_secs_f32() - 0.01_f32).abs() < 0.001_f32,
            "Expected 0.01s clamped wake, got {:?}",
            clamped_wake
        );
        // Past min_visible_secs -> no further polling needed
        assert_eq!(
            compute_splash_repaint_delay(false, false, false, true, 2, 0.35, min_vis),
            None
        );
    }

    #[test]
    fn test_splash_worker_busy_prevents_duplicate_spawn() {
        let worker_busy = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(SplashState {
            phase: SplashPhase::UpdatePrompt {
                current_version: "version-a".to_string(),
                latest_version: "version-b".to_string(),
                channel: "LIVE".to_string(),
            },
            progress: 0.25,
            status: "Update available".to_string(),
            handshake_info: "Place #1818".to_string(),
            stages: [StageState::Done, StageState::Pending, StageState::Pending, StageState::Pending],
            elapsed_ms: None,
            finished: false,
            error: None,
            child_pid: None,
            relaunched_after_self_update: false,
        }));
        let ctx_slot: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));

        // Acquire the busy guard (simulating an active worker in flight)
        let guard = SplashApp::try_acquire_worker_slot(&worker_busy)
            .expect("First acquisition must succeed");
        assert!(worker_busy.load(Ordering::SeqCst));
        assert!(
            SplashApp::try_acquire_worker_slot(&worker_busy).is_none(),
            "Concurrent second acquisition must be rejected"
        );

        // Attempting to spawn any worker while busy must return false and leave phase untouched
        let spawned = SplashApp::spawn_launch_worker(
            Arc::clone(&state),
            Arc::clone(&ctx_slot),
            Arc::clone(&worker_busy),
            Arc::clone(&cancelled),
            LaunchParams::default(),
            AppConfig::default(),
            std::time::Instant::now(),
            false,
            true,
        );
        assert!(!spawned, "Duplicate worker spawn must be blocked while worker_busy is true");
        assert!(matches!(
            state.lock().unwrap_or_else(|e| e.into_inner()).phase,
            SplashPhase::UpdatePrompt { .. }
        ));

        // Dropping the RAII guard resets worker_busy so subsequent work can proceed
        drop(guard);
        assert!(!worker_busy.load(Ordering::SeqCst));
        assert!(SplashApp::try_acquire_worker_slot(&worker_busy).is_some());
    }

    #[test]
    fn test_splash_cancelled_flag_stops_launch_and_workers() {
        let worker_busy = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::new(AtomicBool::new(true));
        let state = Arc::new(Mutex::new(SplashState {
            phase: SplashPhase::CheckingUpdate,
            progress: 0.1,
            status: "Checking...".to_string(),
            handshake_info: "Place #1818".to_string(),
            stages: [StageState::Active, StageState::Pending, StageState::Pending, StageState::Pending],
            elapsed_ms: None,
            finished: false,
            error: None,
            child_pid: None,
            relaunched_after_self_update: false,
        }));
        let ctx_slot: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));

        // spawn_launch_worker must refuse to spawn when cancelled == true
        let spawned = SplashApp::spawn_launch_worker(
            Arc::clone(&state),
            Arc::clone(&ctx_slot),
            Arc::clone(&worker_busy),
            Arc::clone(&cancelled),
            LaunchParams::default(),
            AppConfig::default(),
            std::time::Instant::now(),
            false,
            true,
        );
        assert!(!spawned);
        assert!(!worker_busy.load(Ordering::SeqCst));

        // Direct run_launch_on_current_thread must return immediately without mutating state or launching
        SplashApp::run_launch_on_current_thread(
            &state,
            &ctx_slot,
            &cancelled,
            &LaunchParams::default(),
            &AppConfig::default(),
            std::time::Instant::now(),
            false,
            None,
            None,
            None,
            None,
            None,
            true,
        );
        let st = state.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(st.phase, SplashPhase::CheckingUpdate);
        assert!(!st.finished);
        assert!(st.child_pid.is_none());
    }
}
