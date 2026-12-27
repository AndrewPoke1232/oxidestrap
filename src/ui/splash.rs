use std::sync::{Arc, Mutex};
use std::thread;
use eframe::egui;

use crate::config::AppConfig;
use crate::launcher::fast_launch::{
    FastLaunchEngine, LaunchUpdateCheckOutcome, PreflightPrepOutcome, StageState,
};
use crate::launcher::protocol::LaunchParams;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplashPhase {
    CheckingUpdate,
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
            SplashPhase::UpdatePrompt { .. } | SplashPhase::InstallFailed { .. }
        )
    }

    pub fn is_installing(&self) -> bool {
        matches!(self, SplashPhase::InstallingUpdate { .. })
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
    launch_params: LaunchParams,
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
    viewport_expanded_for_prompt: bool,
    pending_crash_guard: Option<SplashCrashGuard>,
    egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
}

/// Lightweight ASCII font setup for the short-lived Splash HUD.
/// Delegates to `StyleManager::setup_splash_fonts` so preview fonts and Windows emoji/symbol
/// system fonts (`seguiemj.ttf` + `seguisym.ttf`) are skipped during boot.
pub(crate) fn setup_splash_ascii_fonts(ctx: &egui::Context) {
    crate::ui::style::StyleManager::setup_splash_fonts(ctx);
}

/// Fast lock-free pre-check for whether `state.json` may contain a non-null `auto_profile_restore`
/// snapshot so launches with empty `place_profile_rules` skip `ConfigFileLock` + full JSON parse
/// while preserving 100% restore semantics when a snapshot exists.
pub(crate) fn state_file_may_have_auto_profile_restore() -> bool {
    let state_path = crate::config::Paths::state_file();
    match std::fs::read_to_string(&state_path) {
        Ok(raw) => {
            let Some(idx) = raw.find("\"auto_profile_restore\"") else {
                return false;
            };
            let after_key = &raw[idx + "\"auto_profile_restore\"".len()..];
            let Some(colon) = after_key.find(':') else {
                return true;
            };
            let after_colon = after_key[colon + 1..].trim_start();
            !after_colon.starts_with("null")
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => true,
    }
}

pub(crate) fn resolve_splash_crash_guard_flags(
    config: &AppConfig,
    is_studio: bool,
    auto_profile_applied: bool,
) -> String {
    if is_studio {
        crate::fastflags::manager::FastFlagManager::get_live_studio_flags_json(config, None).0
    } else if auto_profile_applied
        || (state_file_may_have_auto_profile_restore()
            && crate::config::AppState::load_raw().auto_profile_restore.is_some())
    {
        crate::fastflags::manager::FastFlagManager::generate_flags_pretty_json(config)
    } else {
        crate::fastflags::manager::FastFlagManager::get_live_flags_json(config, None).0
    }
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
    pub fn spawn_studio_loader_process(place_path: Option<&std::path::Path>) -> std::io::Result<std::process::Child> {
        let current_exe = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("OxideStrap.exe"));
        let mut cmd = std::process::Command::new(current_exe);
        cmd.arg("--splash-studio");
        if let Some(p) = place_path {
            cmd.arg(p);
        }
        cmd.spawn()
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
        Self::run_internal(params, config, true)
    }

    pub fn run(params: LaunchParams, config: AppConfig) -> Result<(), eframe::Error> {
        Self::run_internal(params, config, false)
    }

    fn wake_ui(slot: &Arc<Mutex<Option<egui::Context>>>) {
        if let Ok(guard) = slot.lock() {
            if let Some(ref c) = *guard {
                c.request_repaint();
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run_launch_on_current_thread(
        state: &Arc<Mutex<SplashState>>,
        egui_ctx_slot: &Arc<Mutex<Option<egui::Context>>>,
        params: &LaunchParams,
        config: &AppConfig,
        start_time: std::time::Instant,
        auto_profile_applied: bool,
        explicit_player_ver: Option<(String, std::path::PathBuf)>,
        explicit_studio_ver: Option<crate::launcher::updater::RobloxStudioInfo>,
        preflight_prep: Option<PreflightPrepOutcome>,
        suppress_update_toast: bool,
    ) {
        let is_studio = params.is_studio;
        if let Ok(mut s) = state.lock() {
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

        let res = if is_studio {
            FastLaunchEngine::launch_studio_with_telemetry_prepared(
                params,
                config,
                explicit_studio_ver,
                preflight_prep,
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
            FastLaunchEngine::launch_with_telemetry_prepared(
                params,
                config,
                explicit_player_ver,
                preflight_prep,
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

    fn run_install_then_launch_on_current_thread(
        state: &Arc<Mutex<SplashState>>,
        egui_ctx_slot: &Arc<Mutex<Option<egui::Context>>>,
        params: &LaunchParams,
        config: &AppConfig,
        auto_profile_applied: bool,
        target_version: Option<String>,
        channel: String,
        can_fallback_previous: bool,
    ) {
        let is_studio = params.is_studio;
        if let Ok(mut s) = state.lock() {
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
                Some(ver) if is_studio => format!("Installing Roblox Studio ({})...", ver),
                Some(ver) => format!("Installing Roblox Player ({})...", ver),
                None if is_studio => "Fetching & installing latest Roblox Studio...".to_string(),
                None => "Fetching & installing latest Roblox Player...".to_string(),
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
            match install_res {
                Ok((ver, dir)) => {
                    let exe_path = dir.join("RobloxStudioBeta.exe");
                    let info = crate::launcher::updater::RobloxStudioInfo {
                        version_dir: dir,
                        exe_path,
                        version_name: ver.clone(),
                    };
                    if let Ok(mut s) = state.lock() {
                        s.progress = 0.12;
                        s.status = format!("Installed Roblox Studio ({})! Launching new build...", ver);
                        s.stages = [
                            StageState::Done,
                            StageState::Done,
                            StageState::Active,
                            StageState::Pending,
                        ];
                    }
                    Self::wake_ui(egui_ctx_slot);
                    Self::run_launch_on_current_thread(
                        state,
                        egui_ctx_slot,
                        params,
                        config,
                        std::time::Instant::now(),
                        auto_profile_applied,
                        None,
                        Some(info),
                        None,
                        true,
                    );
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
            match install_res {
                Ok((ver, dir)) => {
                    if let Ok(mut s) = state.lock() {
                        s.progress = 0.12;
                        s.status = format!("Installed Roblox ({})! Launching new version...", ver);
                        s.stages = [
                            StageState::Done,
                            StageState::Done,
                            StageState::Active,
                            StageState::Pending,
                        ];
                    }
                    Self::wake_ui(egui_ctx_slot);
                    Self::run_launch_on_current_thread(
                        state,
                        egui_ctx_slot,
                        params,
                        config,
                        std::time::Instant::now(),
                        auto_profile_applied,
                        Some((ver, dir)),
                        None,
                        None,
                        true,
                    );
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

    fn spawn_preflight_worker(
        state: Arc<Mutex<SplashState>>,
        egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
        params: LaunchParams,
        config: AppConfig,
        start_time: std::time::Instant,
        auto_profile_applied: bool,
    ) {
        thread::spawn(move || {
            let is_studio = params.is_studio;
            // Resolve local installation once and reuse across CDN check, parallel prep, and launch
            let resolved_studio = if is_studio {
                crate::launcher::updater::RobloxUpdater::find_local_studio()
            } else {
                None
            };
            let resolved_player = if is_studio {
                None
            } else {
                crate::launcher::updater::RobloxUpdater::resolve_player_version_for_launch(&config)
            };
            let local_version_str = if is_studio {
                resolved_studio.as_ref().map(|s| s.version_name.as_str())
            } else {
                resolved_player.as_ref().map(|(name, _)| name.as_str())
            };

            let (outcome, preflight_prep) = if let Some(local_outcome) =
                FastLaunchEngine::try_resolve_launch_update_locally(
                    &params,
                    &config,
                    local_version_str,
                )
            {
                (local_outcome, None)
            } else {
                if let Ok(mut s) = state.lock() {
                    s.phase = SplashPhase::CheckingUpdate;
                    s.progress = 0.08;
                    s.status = if is_studio {
                        "Checking Roblox Studio CDN for updates...".to_string()
                    } else {
                        "Checking Roblox CDN for updates...".to_string()
                    };
                    s.stages = [
                        StageState::Active,
                        StageState::Pending,
                        StageState::Pending,
                        StageState::Pending,
                    ];
                }
                Self::wake_ui(&egui_ctx_slot);

                let can_parallel_prep = !params.safe_mode
                    && !params.install_and_play_update
                    && if is_studio {
                        resolved_studio
                            .as_ref()
                            .map_or(false, |s| s.exe_path.is_file())
                    } else {
                        resolved_player
                            .as_ref()
                            .map_or(false, |(_, dir)| dir.join("RobloxPlayerBeta.exe").is_file())
                    };

                if can_parallel_prep {
                    std::thread::scope(|s| {
                        let h_prep = s.spawn(|| {
                            if let Some(ref studio_info) = resolved_studio {
                                Some(FastLaunchEngine::prepare_studio_launch_stages(
                                    studio_info,
                                    &params,
                                    &config,
                                ))
                            } else if let Some((_, ref ver_dir)) = resolved_player {
                                let player_exe = ver_dir.join("RobloxPlayerBeta.exe");
                                Some(FastLaunchEngine::prepare_player_launch_stages(
                                    ver_dir,
                                    &player_exe,
                                    &params,
                                    &config,
                                ))
                            } else {
                                None
                            }
                        });
                        let check_outcome =
                            FastLaunchEngine::check_launch_update_status_with_local(
                                &params,
                                &config,
                                std::time::Duration::from_millis(2500),
                                local_version_str,
                            );
                        let prep = h_prep.join().ok().flatten();
                        (check_outcome, prep)
                    })
                } else {
                    let check_outcome = FastLaunchEngine::check_launch_update_status_with_local(
                        &params,
                        &config,
                        std::time::Duration::from_millis(2500),
                        local_version_str,
                    );
                    (check_outcome, None)
                }
            };

            match outcome {
                LaunchUpdateCheckOutcome::UpdateAvailable {
                    current_version,
                    latest_version,
                    channel,
                } => {
                    if params.install_and_play_update {
                        Self::run_install_then_launch_on_current_thread(
                            &state,
                            &egui_ctx_slot,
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
                    Self::run_install_then_launch_on_current_thread(
                        &state,
                        &egui_ctx_slot,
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
                        &params,
                        &config,
                        start_time,
                        auto_profile_applied,
                        resolved_player,
                        resolved_studio,
                        preflight_prep,
                        suppress_update_toast,
                    );
                }
            }
        });
    }

    fn spawn_launch_worker(
        state: Arc<Mutex<SplashState>>,
        egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
        params: LaunchParams,
        config: AppConfig,
        start_time: std::time::Instant,
        auto_profile_applied: bool,
        suppress_update_toast: bool,
    ) {
        thread::spawn(move || {
            Self::run_launch_on_current_thread(
                &state,
                &egui_ctx_slot,
                &params,
                &config,
                start_time,
                auto_profile_applied,
                None,
                None,
                None,
                suppress_update_toast,
            );
        });
    }

    fn spawn_install_and_launch_worker(
        state: Arc<Mutex<SplashState>>,
        egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
        params: LaunchParams,
        config: AppConfig,
        auto_profile_applied: bool,
        target_version: Option<String>,
        channel: String,
        can_fallback_previous: bool,
    ) {
        thread::spawn(move || {
            Self::run_install_then_launch_on_current_thread(
                &state,
                &egui_ctx_slot,
                &params,
                &config,
                auto_profile_applied,
                target_version,
                channel,
                can_fallback_previous,
            );
        });
    }

    fn run_internal(params: LaunchParams, mut config: AppConfig, preview_mode: bool) -> Result<(), eframe::Error> {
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

        let auto_profile_applied = if !preview_mode
            && !is_studio
            && !safe_mode
            && (!config.place_profile_rules.is_empty()
                || state_file_may_have_auto_profile_restore())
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

        let pending_crash_guard = if !preview_mode && !safe_mode && !params.skip_crash_guard {
            let flags_text = resolve_splash_crash_guard_flags(&config, is_studio, auto_profile_applied);
            let critical = crate::launcher::crash_doctor::CrashDoctor::diagnose_prelaunch_critical_flags(
                &config,
                Some(&flags_text),
            );
            if critical.is_empty() {
                None
            } else {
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

        let handshake_summary = params.handshake_summary();
        let initial_status = if pending_crash_guard.is_some() {
            "Pre-launch Crash Doctor detected critical FastFlag risks.".to_string()
        } else if safe_mode {
            format!("SAFE MODE | {}...", handshake_summary)
        } else {
            format!("{}...", handshake_summary)
        };
        let state = Arc::new(Mutex::new(SplashState {
            phase: if preview_mode {
                SplashPhase::Launching
            } else {
                SplashPhase::CheckingUpdate
            },
            progress: 0.08,
            status: initial_status,
            handshake_info: handshake_summary,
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
        }));

        let egui_ctx_slot: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
        let start_time = std::time::Instant::now();

        if !preview_mode && pending_crash_guard.is_none() {
            Self::spawn_preflight_worker(
                Arc::clone(&state),
                Arc::clone(&egui_ctx_slot),
                params.clone(),
                config.clone(),
                start_time,
                auto_profile_applied,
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
        let expanded_initial = pending_crash_guard.is_some();
        eframe::run_native(
            title,
            options,
            Box::new(move |cc| {
                setup_splash_ascii_fonts(&cc.egui_ctx);
                crate::ui::style::StyleManager::apply_theme_for_config(&cc.egui_ctx, &config);
                if let Ok(mut guard) = ctx_slot_for_app.lock() {
                    *guard = Some(cc.egui_ctx.clone());
                }
                Ok(Box::new(SplashApp {
                    state: state_for_app,
                    config,
                    launch_params: params_for_app,
                    is_studio,
                    safe_mode,
                    preview_mode,
                    auto_profile_applied,
                    start_time,
                    first_painted_at: None,
                    rendered_frames: 0,
                    icon_tex: None,
                    is_closing: false,
                    viewport_expanded_for_prompt: expanded_initial,
                    pending_crash_guard,
                    egui_ctx_slot: ctx_slot_for_app,
                }))
            }),
        )
    }

    fn cancel_launch(&mut self, ctx: &egui::Context) {
        let mut should_release = self.auto_profile_applied;
        if let Some(guard) = self.pending_crash_guard.take() {
            should_release = guard.auto_profile_applied;
        }
        if should_release {
            let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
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
        let min_visible_time = 0.85_f32;
        let visible_elapsed = self
            .first_painted_at
            .map(|t| t.elapsed().as_secs_f32())
            .unwrap_or(0.0);

        let (phase, progress, status, handshake_info, stages, elapsed_ms, finished, error) = if self.preview_mode {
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
            (SplashPhase::Launching, p, msg.to_string(), base_handshake, stage_arr, ms, done, None)
        } else {
            let s = self.state.lock().unwrap();
            (
                s.phase.clone(),
                s.progress,
                s.status.clone(),
                s.handshake_info.clone(),
                s.stages,
                s.elapsed_ms,
                s.finished,
                s.error.clone(),
            )
        };

        // Smoothly expand/compact splash height when entering or exiting inline interactive prompts
        let want_expanded = self.pending_crash_guard.is_some() || phase.is_interactive_wait();
        if want_expanded != self.viewport_expanded_for_prompt {
            self.viewport_expanded_for_prompt = want_expanded;
            let next_size = if want_expanded {
                egui::vec2(540.0, 360.0)
            } else if self.is_studio {
                egui::vec2(526.0, 290.0)
            } else {
                egui::vec2(510.0, 278.0)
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

        // Worker wakes UI immediately via request_repaint(); keep pumping frames while active/animating
        if self.preview_mode {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        } else if self.pending_crash_guard.is_none()
            && !phase.is_interactive_wait()
            && (!finished || self.rendered_frames < 2 || visible_elapsed < min_visible_time)
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(25));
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
                    let palette = crate::ui::themes::ThemePalette::for_config(&self.config);
                    if self.safe_mode {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 200, 80),
                            egui::RichText::new("Safe Mode: Zero Custom FastFlags | Mods Disabled").size(11.5),
                        );
                    } else {
                        let profile_prefix = if self.is_studio { "Studio Profile" } else { "Profile" };
                        ui.colored_label(
                            palette.accent_primary,
                            egui::RichText::new(format!("{}: {} | {}", profile_prefix, fps_text, api_str)).size(11.5),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(
                                egui::RichText::new("Cancel")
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

    /// Unified themed pill badge ("EARLY TESTING v0.3.0 | <arch>" or mode tag).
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
                    &format!("EARLY TESTING v{} | {}", env!("CARGO_PKG_VERSION"), arch_label),
                    &palette,
                );
                if self.safe_mode {
                    Self::render_menu_blue_pill(ui, "SAFE MODE", &palette);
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
                ui.group(|ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 110, 110),
                        egui::RichText::new("Pre-Launch Crash Doctor Guard: Critical Flag Risk Detected")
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
                                egui::RichText::new("Auto-Repair & Launch")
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
                                guard.params.clone(),
                                self.config.clone(),
                                self.start_time,
                                guard.auto_profile_applied,
                            );
                            action_taken = true;
                        }
                        if ui
                            .button(
                                egui::RichText::new("Launch Anyway")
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
                                guard.params.clone(),
                                self.config.clone(),
                                self.start_time,
                                guard.auto_profile_applied,
                            );
                            action_taken = true;
                        }
                        if ui.button("Cancel").clicked() {
                            if guard.auto_profile_applied {
                                let _ = crate::profiles::ProfileManager::release_auto_profile_pid(None);
                            }
                            self.begin_fast_close(ctx);
                            action_taken = true;
                        }
                    });
                });
                if !action_taken {
                    self.pending_crash_guard = Some(guard);
                }
            } else if let SplashPhase::UpdatePrompt {
                ref current_version,
                ref latest_version,
                ref channel,
            } = phase
            {
                let cur_ver = current_version.clone();
                let new_ver = latest_version.clone();
                let chan = channel.clone();
                ui.group(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        let title = if self.is_studio {
                            "New Roblox Studio Update Available"
                        } else {
                            "New Roblox Update Available"
                        };
                        ui.colored_label(
                            palette.accent_primary,
                            egui::RichText::new(title).size(14.5).strong(),
                        );
                        Self::render_menu_blue_pill(ui, "UPDATE READY", &palette);
                    });
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!("Installed:  {}", cur_ver))
                            .size(11.5)
                            .monospace()
                            .color(palette.text_muted),
                    );
                    ui.label(
                        egui::RichText::new(format!("Latest:     {}", new_ver))
                            .size(11.5)
                            .monospace()
                            .strong()
                            .color(egui::Color32::from_rgb(80, 235, 145)),
                    );
                    if !self.is_studio && !chan.eq_ignore_ascii_case("LIVE") {
                        ui.label(
                            egui::RichText::new(format!("Channel: {}", chan))
                                .size(11.0)
                                .color(palette.accent_secondary),
                        );
                    }
                    ui.add_space(5.0);
                    ui.label(
                        egui::RichText::new(if self.is_studio {
                            "Install the new Roblox Studio build inside this splash window and open it automatically, or skip to open your current build now."
                        } else {
                            "Install the new Roblox build inside this splash window and launch straight into it, or skip to play your current version right now."
                        })
                        .size(11.5)
                        .color(palette.text_muted),
                    );
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        let install_label = if self.is_studio {
                            "Install & Open New Studio"
                        } else {
                            "Install & Play New Version"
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
                                self.launch_params.clone(),
                                self.config.clone(),
                                self.auto_profile_applied,
                                Some(new_ver.clone()),
                                chan.clone(),
                                true,
                            );
                        }

                        let skip_label = if self.is_studio {
                            "Skip (Open Current Studio)"
                        } else {
                            "Skip (Play Current Version)"
                        };
                        let skip_btn = egui::Button::new(
                            egui::RichText::new(skip_label).size(12.0),
                        )
                        .min_size(egui::vec2(185.0, 30.0));
                        if ui.add(skip_btn).clicked() {
                            Self::spawn_launch_worker(
                                Arc::clone(&self.state),
                                Arc::clone(&self.egui_ctx_slot),
                                self.launch_params.clone(),
                                self.config.clone(),
                                std::time::Instant::now(),
                                self.auto_profile_applied,
                                true,
                            );
                        }

                        if ui
                            .add_sized([74.0, 30.0], egui::Button::new("Cancel"))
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
                ui.group(|ui| {
                    let heading = if self.is_studio {
                        "Roblox Studio Update Failed"
                    } else {
                        "Roblox Update Failed"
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
                            egui::RichText::new("Retry Install")
                                .strong()
                                .color(egui::Color32::from_rgb(16, 18, 26)),
                        )
                        .fill(palette.accent_primary)
                        .min_size(egui::vec2(120.0, 28.0));
                        if ui.add(retry_btn).clicked() {
                            Self::spawn_install_and_launch_worker(
                                Arc::clone(&self.state),
                                Arc::clone(&self.egui_ctx_slot),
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
                                "Open Previous Studio Anyway"
                            } else {
                                "Play Previous Version Anyway"
                            };
                            if ui
                                .add_sized([200.0, 28.0], egui::Button::new(fallback_label))
                                .clicked()
                            {
                                Self::spawn_launch_worker(
                                    Arc::clone(&self.state),
                                    Arc::clone(&self.egui_ctx_slot),
                                    self.launch_params.clone(),
                                    self.config.clone(),
                                    std::time::Instant::now(),
                                    self.auto_profile_applied,
                                    true,
                                );
                            }
                        }
                        if ui
                            .add_sized([74.0, 28.0], egui::Button::new("Cancel"))
                            .clicked()
                        {
                            self.cancel_launch(ctx);
                        }
                    });
                });
            } else if let Some(err) = error {
                ui.group(|ui| {
                    let prefix = if self.is_studio { "Studio Launch Error" } else { "Launch Error" };
                    ui.colored_label(egui::Color32::from_rgb(255, 90, 90), format!("{}: {}", prefix, err));
                    ui.add_space(10.0);
                    if ui.button("Dismiss").clicked() {
                        self.begin_fast_close(ctx);
                    }
                });
            } else {
                let heading = if phase.is_installing() {
                    if self.is_studio {
                        "Installing New Roblox Studio Version..."
                    } else {
                        "Installing New Roblox Version..."
                    }
                } else if phase == SplashPhase::CheckingUpdate {
                    if self.is_studio {
                        "Checking Roblox Studio Updates..."
                    } else {
                        "Checking Roblox Updates..."
                    }
                } else if self.is_studio {
                    let lang = crate::ui::i18n::effective_language(&crate::config::AppConfig::load());
                    crate::ui::style::StyleManager::ensure_fonts_for_language(ctx, lang);
                    crate::ui::i18n::tr(lang, crate::ui::i18n::UiKey::SplashLaunchingStudio)
                } else {
                    let lang = crate::ui::i18n::effective_language(&crate::config::AppConfig::load());
                    crate::ui::style::StyleManager::ensure_fonts_for_language(ctx, lang);
                    crate::ui::i18n::tr(lang, crate::ui::i18n::UiKey::SplashLaunchingRoblox)
                };

                ui.group(|ui| {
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
                                if phase.is_installing() {
                                    Self::render_menu_blue_pill(ui, "INSTALLING UPDATE", &palette);
                                } else if self.is_studio {
                                    Self::render_menu_blue_pill(ui, "ROBLOX STUDIO", &palette);
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let status_color = if finished && phase == SplashPhase::Launching {
                                        egui::Color32::from_rgb(80, 220, 120)
                                    } else {
                                        palette.accent_primary
                                    };
                                    let badge_text = if phase.is_installing() {
                                        "Updating".to_string()
                                    } else if phase == SplashPhase::CheckingUpdate {
                                        "Checking".to_string()
                                    } else if finished {
                                        match elapsed_ms {
                                            Some(ms) => format!("Ready ({}ms)", ms),
                                            None => "Ready".to_string(),
                                        }
                                    } else {
                                        "Active".to_string()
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
                                    egui::RichText::new("Environment: Roblox Studio | Isolated Studio FastFlags")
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
                });
            }

            ui.add_space(8.0);

            ui.group(|ui| {
                let labels: [&str; 4] = if phase.is_installing() || phase.is_interactive_wait() {
                    ["Check Update", "Download & Install", "Apply Flags & Mods", "Launch New Build"]
                } else if self.is_studio {
                    ["Studio URI", "Studio Flags", "Engine XML", "Studio Spawn"]
                } else {
                    ["URI Handshake", "FastFlags & GPU", "Asset Mods", "Client Spawn"]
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
            }));
            let mut splash = SplashApp {
                state,
                config: AppConfig::default(),
                launch_params: LaunchParams::default(),
                is_studio,
                safe_mode: false,
                preview_mode: false,
                auto_profile_applied: false,
                start_time: std::time::Instant::now() - std::time::Duration::from_secs(2),
                first_painted_at: None,
                rendered_frames: 0,
                icon_tex: None,
                is_closing: false,
                viewport_expanded_for_prompt: false,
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
            splash.first_painted_at = Some(std::time::Instant::now() - std::time::Duration::from_secs(1));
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
        }));
        let mut splash = SplashApp {
            state,
            config: active_cfg,
            launch_params: LaunchParams::parse("roblox://experiences/start?placeId=1818"),
            is_studio: false,
            safe_mode: false,
            preview_mode: false,
            auto_profile_applied: true,
            start_time: std::time::Instant::now() - std::time::Duration::from_secs(2),
            first_painted_at: Some(std::time::Instant::now() - std::time::Duration::from_secs(2)),
            rendered_frames: 3,
            icon_tex: None,
            is_closing: false,
            viewport_expanded_for_prompt: true,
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
            }));
            let mut splash = SplashApp {
                state,
                config: AppConfig::default(),
                launch_params: LaunchParams::parse("roblox://experiences/start?placeId=1818"),
                is_studio,
                safe_mode: false,
                preview_mode: false,
                auto_profile_applied: false,
                start_time: std::time::Instant::now() - std::time::Duration::from_secs(3),
                first_painted_at: Some(std::time::Instant::now() - std::time::Duration::from_secs(3)),
                rendered_frames: 5,
                icon_tex: None,
                is_closing: false,
                viewport_expanded_for_prompt: false,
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
        assert!(!state_file_may_have_auto_profile_restore());

        // 2. Default state.json with auto_profile_restore: null -> false
        let mut st = crate::config::AppState::default();
        st.save().unwrap();
        assert!(!state_file_may_have_auto_profile_restore());

        // 3. Active auto_profile_restore snapshot -> true (so restore still runs even if rules are empty)
        st.auto_profile_restore = Some(crate::config::AutoProfileRestoreState {
            original_config: AppConfig::default(),
            active_pids: vec![],
            pending_launcher_pids: vec![],
            last_applied_profile: Some("PvP".to_string()),
        });
        st.save().unwrap();
        assert!(state_file_may_have_auto_profile_restore());
    }
}
