use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use serde_json::json;
use windows_sys::Win32::System::Pipes::PeekNamedPipe;

use crate::config::{AppConfig, Paths};

static DISCORD_PIPE_CACHED: AtomicBool = AtomicBool::new(false);
static DISCORD_PROBE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static LAST_DISCORD_PROBE: Mutex<Option<Instant>> = Mutex::new(None);

/// Tracks Vulkan swapchain health and minimize/restore transitions for a Roblox client PID so
/// post-unfocus `VK_ERROR_OUT_OF_DATE_KHR` white-window stalls self-heal without stealing focus.
#[derive(Debug, Default)]
struct SwapchainRecoveryTracker {
    vulkan_active: bool,
    was_minimized: bool,
    pending_immediate: bool,
    restore_settle_at: Option<Instant>,
    last_recover: Option<Instant>,
}

impl SwapchainRecoveryTracker {
    fn observe_log_line(&mut self, line: &str) {
        if line.contains("Vulkan: swapchain") {
            self.vulkan_active = true;
        }
        if line.contains("VK_ERROR_OUT_OF_DATE_KHR") || line.contains("VK_ERROR_SURFACE_LOST_KHR") {
            self.vulkan_active = true;
            self.pending_immediate = true;
            self.restore_settle_at = None;
        }
    }

    fn evaluate_tick(&mut self, window_minimized: Option<bool>, configured_vulkan: bool, now: Instant) -> bool {
        let is_vulkan = self.vulkan_active || configured_vulkan;
        match window_minimized {
            Some(true) => {
                self.was_minimized = true;
                self.restore_settle_at = None;
                return false;
            }
            Some(false) => {
                if self.was_minimized {
                    self.was_minimized = false;
                    if is_vulkan && !self.pending_immediate {
                        self.restore_settle_at = Some(now + Duration::from_millis(300));
                    }
                }
            }
            None => {
                self.was_minimized = false;
                return false;
            }
        }

        let cooled = self
            .last_recover
            .map(|t| now.duration_since(t) >= Duration::from_secs(2))
            .unwrap_or(true);
        if !cooled {
            return false;
        }

        if self.pending_immediate {
            self.pending_immediate = false;
            self.restore_settle_at = None;
            self.last_recover = Some(now);
            return true;
        }

        if let Some(ready_at) = self.restore_settle_at {
            if now >= ready_at {
                self.restore_settle_at = None;
                self.last_recover = Some(now);
                return true;
            }
        }

        false
    }

    fn tick_for_pid(&mut self, pid: u32, configured_vulkan: bool) {
        let win_min = crate::launcher::process::is_window_minimized_for_pid(pid);
        if self.evaluate_tick(win_min, configured_vulkan, Instant::now()) {
            let _ = crate::launcher::process::recover_window_swapchain_resize_nudge(pid);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClientExitAction {
    None,
    CleanSystraySiblingsOnly,
    ForceTerminateClosedClient,
}

/// Tracks visible window lifetime and shutdown/systray logs for a monitored `RobloxPlayerBeta.exe`
/// PID so closing Roblox's top-right `X` button never leaves a windowless or tray holdover orphan alive.
#[derive(Debug, Default)]
struct ClientExitTracker {
    had_visible_window: bool,
    window_lost_at: Option<Instant>,
    saw_systray_launch: bool,
    saw_app_shutdown: bool,
    last_systray_sweep: Option<Instant>,
}

impl ClientExitTracker {
    fn observe_log_line(&mut self, line: &str) {
        if line.contains("[FLog::Systray] Successfully launched new process in systray mode") {
            self.saw_systray_launch = true;
        }
        if line.contains("[FLog::SingleSurfaceApp] shutDown:")
            || line.contains("Vulkan: destroying window frame buffer")
            || line.contains("Platform handler was destroyed")
        {
            self.saw_app_shutdown = true;
        }
    }

    fn should_suppress_handoff(&self) -> bool {
        self.saw_systray_launch || self.saw_app_shutdown
    }

    fn should_sweep_systray_now(&mut self, now: Instant) -> bool {
        if !self.saw_systray_launch {
            return false;
        }
        let cooled = self
            .last_systray_sweep
            .map(|t| now.duration_since(t) >= Duration::from_millis(250))
            .unwrap_or(true);
        if cooled {
            self.last_systray_sweep = Some(now);
            true
        } else {
            false
        }
    }

    fn tick(&mut self, has_visible_window: bool, now: Instant) -> ClientExitAction {
        if has_visible_window {
            self.had_visible_window = true;
            self.window_lost_at = None;
            if self.should_sweep_systray_now(now) {
                return ClientExitAction::CleanSystraySiblingsOnly;
            }
            return ClientExitAction::None;
        }

        let lost_at = *self.window_lost_at.get_or_insert(now);
        let lost_for = now.duration_since(lost_at);

        if self.had_visible_window {
            if (self.saw_app_shutdown || self.saw_systray_launch)
                && lost_for >= Duration::from_millis(900)
            {
                return ClientExitAction::ForceTerminateClosedClient;
            }
            if lost_for >= Duration::from_millis(2500) {
                return ClientExitAction::ForceTerminateClosedClient;
            }
        } else if (self.saw_app_shutdown || self.saw_systray_launch)
            && lost_for >= Duration::from_millis(1200)
        {
            return ClientExitAction::ForceTerminateClosedClient;
        }

        if self.should_sweep_systray_now(now) {
            return ClientExitAction::CleanSystraySiblingsOnly;
        }

        ClientExitAction::None
    }
}

pub struct DiscordRpc;

impl DiscordRpc {
    pub const DEFAULT_CLIENT_ID: &'static str = "1005469189907173486";

    fn guard_fps_and_power_qos(
        fps_cfg_cache: &mut Option<(SystemTime, u64, AppConfig)>,
        primary_pid: Option<u32>,
        configured_vulkan: &mut bool,
        allow_full_discovery: bool,
    ) -> AppConfig {
        let live_cfg = AppConfig::load_if_changed(fps_cfg_cache);
        *configured_vulkan = live_cfg.rendering_api == crate::config::RenderingApi::Vulkan;
        let _ = crate::fastflags::manager::FastFlagManager::update_global_basic_settings(live_cfg.target_fps);
        crate::launcher::process::maintain_lossless_qos_fast(
            primary_pid,
            false,
            allow_full_discovery,
            &live_cfg,
        );
        live_cfg
    }

    /// Spawns a background worker process to monitor Roblox,
    /// manage Discord RPC, and continuously lock FPS without keeping any GUI window alive.
    pub fn spawn_background_watcher(child_pid: u32) -> std::io::Result<()> {
        Self::spawn_background_watcher_with_mode(child_pid, false)
    }

    pub fn spawn_background_watcher_with_mode(child_pid: u32, safe_mode: bool) -> std::io::Result<()> {
        if cfg!(test) || crate::launcher::gpu_driver::is_test_harness_active() {
            return Ok(());
        }
        let current_exe = std::env::current_exe()?;
        let start_time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        let mut cmd = std::process::Command::new(current_exe);
        cmd.arg("--watch")
            .arg(child_pid.to_string())
            .arg(start_time.to_string());
        if safe_mode {
            cmd.arg("--safe-mode");
        }
        cmd.spawn()?;
        Ok(())
    }

    /// Spawns a read-only background worker process to provide Discord Rich Presence for Roblox Studio.
    /// Never terminates Studio or touches Player session/orphan state.
    pub fn spawn_studio_background_watcher(studio_pid: u32) -> std::io::Result<()> {
        if cfg!(test) || crate::launcher::gpu_driver::is_test_harness_active() {
            return Ok(());
        }
        let current_exe = std::env::current_exe()?;
        let start_time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        let mut cmd = std::process::Command::new(current_exe);
        cmd.arg("--watch")
            .arg(studio_pid.to_string())
            .arg(start_time.to_string())
            .arg("--studio");
        cmd.spawn()?;
        Ok(())
    }

    /// Returns the Discord-safe Studio activity `details` string, defaulting to
    /// `"Editing in Roblox Studio"` when `config.discord_studio_detail` is empty or whitespace.
    pub fn effective_studio_detail(config: &AppConfig) -> String {
        let trimmed = config.discord_studio_detail.trim();
        if trimmed.is_empty() {
            "Editing in Roblox Studio".to_string()
        } else {
            trimmed.chars().take(128).collect()
        }
    }

    /// Builds the Discord `SET_ACTIVITY` JSON payload for a Roblox Player session,
    /// enforcing `discord_hide_experience_name` and `discord_hide_join_button`.
    pub fn build_player_activity_payload(
        pid: u32,
        place_id: Option<u64>,
        experience_name: Option<&str>,
        start_time: u64,
        config: &AppConfig,
    ) -> serde_json::Value {
        let (details, state, buttons) = match place_id {
            None => ("Playing Roblox".to_string(), "Launched via OxideStrap", None),
            Some(id) => {
                let details = if config.discord_hide_experience_name {
                    "Playing Roblox".to_string()
                } else if let Some(name) = experience_name.map(str::trim).filter(|s| !s.is_empty())
                {
                    format!("Playing {}", name).chars().take(128).collect()
                } else {
                    format!("Playing Roblox (Place {})", id)
                };
                let buttons = if config.discord_hide_join_button {
                    None
                } else {
                    Some(json!([
                        {
                            "label": "View Place",
                            "url": format!("https://www.roblox.com/games/{}", id)
                        }
                    ]))
                };
                (details, "In Experience", buttons)
            }
        };

        let mut activity = json!({
            "details": details,
            "state": state,
            "timestamps": {
                "start": start_time
            },
            "assets": {
                "large_image": "https://raw.githubusercontent.com/AndrewPoke1232/oxidestrap/main/assets/icon.png",
                "large_text": "OxideStrap - Next-Gen Roblox Bootstrapper",
                "small_image": "roblox_logo",
                "small_text": "Roblox Client"
            }
        });

        if let Some(btns) = buttons {
            if let Some(obj) = activity.as_object_mut() {
                obj.insert("buttons".to_string(), btns);
            }
        }

        json!({
            "cmd": "SET_ACTIVITY",
            "args": {
                "pid": pid,
                "activity": activity
            },
            "nonce": if place_id.is_some() { "2" } else { "1" }
        })
    }

    /// Builds the Discord `SET_ACTIVITY` JSON payload for a Roblox Studio session.
    pub fn build_studio_activity_payload(
        pid: u32,
        start_time: u64,
        config: &AppConfig,
    ) -> serde_json::Value {
        let details = Self::effective_studio_detail(config);
        json!({
            "cmd": "SET_ACTIVITY",
            "args": {
                "pid": pid,
                "activity": {
                    "details": details,
                    "state": "Roblox Studio",
                    "timestamps": {
                        "start": start_time
                    },
                    "assets": {
                        "large_image": "https://raw.githubusercontent.com/AndrewPoke1232/oxidestrap/main/assets/icon.png",
                        "large_text": "OxideStrap - Next-Gen Roblox Bootstrapper",
                        "small_image": "roblox_logo",
                        "small_text": "Roblox Studio"
                    }
                }
            },
            "nonce": "4"
        })
    }

    fn resolve_experience_name_cached_or_async(
        place_id: Option<u64>,
        hide_experience_name: bool,
        async_slot: &Arc<Mutex<Option<(u64, String)>>>,
        async_requested_for: &mut Option<u64>,
    ) -> Option<String> {
        if hide_experience_name {
            return None;
        }
        let pid = place_id?;
        if let Some(cached) = crate::launcher::server_tracker::ServerTracker::get_cached_game_name(Some(pid)) {
            return Some(cached);
        }
        if let Ok(guard) = async_slot.lock() {
            if let Some((resolved_id, ref name)) = *guard {
                if resolved_id == pid && !name.trim().is_empty() {
                    return Some(name.clone());
                }
            }
        }
        if *async_requested_for != Some(pid) && !crate::launcher::gpu_driver::is_test_harness_active() {
            *async_requested_for = Some(pid);
            let slot = Arc::clone(async_slot);
            thread::spawn(move || {
                if let Some(name) = crate::launcher::server_tracker::ServerTracker::resolve_game_name(pid) {
                    if let Ok(mut guard) = slot.lock() {
                        *guard = Some((pid, name));
                    }
                }
            });
        }
        None
    }

    /// Queries Windows kernel for the exact process creation time of the target process
    pub fn get_process_creation_time(pid: u32) -> Option<SystemTime> {
        if pid == 0 {
            return None;
        }
        unsafe {
            use windows_sys::Win32::System::Threading::{
                OpenProcess, GetProcessTimes, PROCESS_QUERY_LIMITED_INFORMATION,
            };
            use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};

            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }

            let mut creation_time = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
            let mut exit_time = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
            let mut kernel_time = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
            let mut user_time = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };

            let ok = GetProcessTimes(
                handle,
                &mut creation_time,
                &mut exit_time,
                &mut kernel_time,
                &mut user_time,
            );
            CloseHandle(handle);

            if ok != 0 {
                let intervals = ((creation_time.dwHighDateTime as u64) << 32)
                    | (creation_time.dwLowDateTime as u64);
                // 116,444,736,000,000,000 100-nanosecond intervals between Jan 1, 1601 and Jan 1, 1970
                let unix_100ns = intervals.saturating_sub(116_444_736_000_000_000);
                let unix_secs = unix_100ns / 10_000_000;
                Some(SystemTime::UNIX_EPOCH + Duration::from_secs(unix_secs))
            } else {
                None
            }
        }
    }

    fn observe_account_log_line(
        line: &str,
        pid: Option<u32>,
        last_user_id: &mut Option<u64>,
        last_username: &mut Option<String>,
    ) {
        let extracted_uid = crate::launcher::server_tracker::ServerTracker::extract_user_id(line);
        let extracted_user = crate::launcher::server_tracker::ServerTracker::extract_username(line);

        if let (Some(uid), Some(ref user)) = (extracted_uid, &extracted_user) {
            crate::launcher::server_tracker::ServerTracker::cache_user_id_username(uid, user);
        }

        if let Some(uid) = extracted_uid {
            if Some(uid) != *last_user_id {
                *last_user_id = Some(uid);
                if let Some(resolved) = crate::launcher::server_tracker::ActiveServerState::set_session_user_id_pending(pid, uid) {
                    *last_username = Some(resolved);
                } else {
                    *last_username = None;
                    thread::spawn(move || {
                        if let Some(resolved_name) = crate::launcher::server_tracker::ServerTracker::resolve_username_by_user_id(uid) {
                            crate::launcher::server_tracker::ActiveServerState::update_session_verified_account(
                                pid,
                                Some(uid),
                                &resolved_name,
                            );
                        }
                    });
                }
            }
        }

        if let Some(user) = extracted_user {
            if last_username.as_deref() != Some(user.as_str()) {
                *last_username = Some(user.clone());
                crate::launcher::server_tracker::ActiveServerState::update_session_verified_account(
                    pid,
                    *last_user_id,
                    &user,
                );
            }
        }
    }

    /// Checks if a process with the specified PID is currently running using Win32 API.
    pub fn is_process_running(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        unsafe {
            use windows_sys::Win32::System::Threading::{
                OpenProcess, GetExitCodeProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            };
            use windows_sys::Win32::Foundation::CloseHandle;

            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let mut exit_code: u32 = 0;
            let success = GetExitCodeProcess(handle, &mut exit_code);
            CloseHandle(handle);
            // STILL_ACTIVE = 259
            success != 0 && exit_code == 259
        }
    }

    /// Collects all thread IDs belonging to the target process ID via a single ToolHelp32 snapshot
    pub fn get_process_threads(pid: u32) -> std::collections::HashSet<u32> {
        let mut threads = std::collections::HashSet::new();
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
            };
            use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};

            if pid == 0 {
                return threads;
            }

            unsafe {
                let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
                if snapshot == INVALID_HANDLE_VALUE {
                    return threads;
                }

                let mut entry: THREADENTRY32 = std::mem::zeroed();
                entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;

                if Thread32First(snapshot, &mut entry) != 0 {
                    loop {
                        if entry.th32OwnerProcessID == pid {
                            threads.insert(entry.th32ThreadID);
                        }
                        if Thread32Next(snapshot, &mut entry) == 0 {
                            break;
                        }
                    }
                }
                CloseHandle(snapshot);
            }
        }
        #[cfg(not(windows))]
        {
            let _ = pid;
        }
        threads
    }

    /// Checks whether a specific thread ID belongs to the target process ID
    #[allow(dead_code)]
    pub fn process_has_thread(pid: u32, tid: u32) -> bool {
        Self::get_process_threads(pid).contains(&tid)
    }

    /// Spawns an in-process background thread to monitor Roblox (used when GUI stays open).
    #[allow(dead_code)]
    pub fn start_monitor(running: Arc<AtomicBool>, child_pid: Option<u32>, config: AppConfig) {
        thread::spawn(move || {
            let start_time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();

            // Initialize session in transient runtime for this process
            if let Some(pid) = child_pid {
                crate::launcher::server_tracker::ActiveServerState::set_in_menu(Some(pid));
            } else {
                crate::launcher::server_tracker::ActiveServerState::clear();
            }
            let mut state = crate::config::AppState::load_raw();
            state.last_server_ip = None;
            state.last_server_location = None;
            state.last_server_ping = None;
            state.server_status = crate::config::ServerStatus::NotRunning;
            let _ = state.save();

            let session_start = if let Some(pid) = child_pid {
                Self::get_process_creation_time(pid).unwrap_or_else(SystemTime::now)
            } else {
                SystemTime::now()
            };
            let min_log_time = session_start
                .checked_sub(Duration::from_secs(30))
                .unwrap_or(session_start);

            let client_id = if config.discord_client_id.trim().is_empty() {
                Self::DEFAULT_CLIENT_ID
            } else {
                config.discord_client_id.trim()
            };

            if let Some(pid) = child_pid {
                crate::launcher::process::apply_lossless_process_qos(pid, &config);
            }
            if config.high_res_timer_enabled {
                crate::launcher::process::enable_high_resolution_timer_with_mode(
                    config.sub_ms_timer_enabled,
                );
            }

            let mut rpc_cfg = config.clone();
            let mut rpc_cfg_cache: Option<(SystemTime, u64, AppConfig)> = None;
            let mut last_rpc_cfg_poll = Instant::now();
            let resolved_game_name: Arc<Mutex<Option<(u64, String)>>> = Arc::new(Mutex::new(None));
            let mut game_name_requested_for: Option<u64> = None;

            let mut pipe = if rpc_cfg.enable_discord_rpc {
                Self::connect_and_handshake(client_id)
            } else {
                None
            };

            if let Some(ref mut p) = pipe {
                let _ = Self::send_player_activity(
                    p,
                    child_pid.unwrap_or(0),
                    None,
                    None,
                    start_time,
                    &rpc_cfg,
                );
            }

            let mut last_detected_place_id: Option<u64> = None;
            let mut last_join_job_id: Option<String> = None;
            let mut last_notified_server_ip: Option<String> = None;
            let mut last_ping_poll = Instant::now();
            let mut log_reader = LogTailer::new_for_session(min_log_time, session_start, child_pid);
            let mut last_fps_guard = Instant::now();
            let mut last_full_qos_discovery = Instant::now();
            let mut fps_cfg_cache: Option<(SystemTime, u64, AppConfig)> = None;
            let mut configured_vulkan = config.rendering_api == crate::config::RenderingApi::Vulkan;
            let mut swapchain_tracker = SwapchainRecoveryTracker::default();
            let mut last_user_id: Option<u64> = None;
            let mut last_username: Option<String> = None;
            let mut last_sent_rpc_state: (Option<u64>, Option<String>, bool, bool) = (
                None,
                None,
                rpc_cfg.discord_hide_experience_name,
                rpc_cfg.discord_hide_join_button,
            );

            while running.load(Ordering::Relaxed) {
                if let Some(pid) = child_pid {
                    if !Self::is_process_running(pid) {
                        // Roblox process has actually closed/exited: enforce orphan headless Player & CrashHandler cleanup.
                        let _ = crate::launcher::process::enforce_clean_orphan_roblox_on_exit();
                        if config.disable_crash_handler {
                            let _ = crate::launcher::process::kill_orphan_crash_handler_processes();
                        }
                        break;
                    }
                }

                // Guard target FPS and keep HighQoS active so unfocused windows stay responsive
                if last_fps_guard.elapsed() >= Duration::from_secs(15) {
                    last_fps_guard = Instant::now();
                    let allow_full = crate::launcher::process::should_run_full_qos_discovery(
                        child_pid,
                        last_full_qos_discovery.elapsed().as_secs(),
                    );
                    if allow_full {
                        last_full_qos_discovery = Instant::now();
                    }
                    let _ = Self::guard_fps_and_power_qos(
                        &mut fps_cfg_cache,
                        child_pid,
                        &mut configured_vulkan,
                        allow_full,
                    );
                }

                // Check logs for place ID, server IP, ping, and menu transitions
                if let Some(lines) = log_reader.read_new_lines() {
                    let mut latest_ping_in_batch = None;
                    let mut current_batch_ip = None;
                    let mut has_join_in_batch = false;
                    let mut has_leave_in_batch = false;
                    let mut has_failed_join_in_batch = false;

                    for line in &lines {
                        Self::observe_account_log_line(line, child_pid, &mut last_user_id, &mut last_username);
                        if crate::launcher::server_tracker::ServerTracker::is_join_attempt_event(line) {
                            current_batch_ip = None;
                            last_join_job_id = None;
                            has_leave_in_batch = false;
                            has_join_in_batch = true;
                        }
                        if let Some(jid) = crate::launcher::server_tracker::ServerTracker::extract_job_id(line) {
                            last_join_job_id = Some(jid.clone());
                            if let Some(pid) = child_pid {
                                crate::launcher::server_tracker::ActiveServerState::update_session_game_info(pid, Some(&jid), None);
                            }
                        }
                        if let Some(plid) = crate::launcher::server_tracker::ServerTracker::extract_place_id(line) {
                            last_detected_place_id = Some(plid);
                            if let Some(pid) = child_pid {
                                crate::launcher::server_tracker::ActiveServerState::update_session_game_info(pid, None, Some(plid));
                            }
                        }
                        if let Some(ping) = crate::launcher::server_tracker::ServerTracker::extract_ping(line) {
                            latest_ping_in_batch = Some(ping);
                        }
                        if let Some(server_ip) = crate::launcher::server_tracker::ServerTracker::extract_server_ip(line) {
                            current_batch_ip = Some(server_ip);
                            has_leave_in_batch = false;
                        }
                        if crate::launcher::server_tracker::ServerTracker::is_leave_event(line) {
                            current_batch_ip = None;
                            has_join_in_batch = false;
                            has_leave_in_batch = true;
                        }
                        swapchain_tracker.observe_log_line(line);
                        if crate::launcher::server_tracker::ServerTracker::is_failed_join_or_ended_server_line(line) {
                            has_failed_join_in_batch = true;
                        }
                    }

                    if has_failed_join_in_batch && current_batch_ip.is_none() && last_notified_server_ip.is_none() {
                        let _ = crate::launcher::server_tracker::ServerTracker::prune_ended_server_on_join_failure(
                            last_detected_place_id,
                            last_join_job_id.as_deref(),
                        );
                    }

                    let current_batch_status = if current_batch_ip.is_some() {
                        Some(crate::config::ServerStatus::InGame)
                    } else if has_join_in_batch {
                        Some(crate::config::ServerStatus::Connecting)
                    } else if has_leave_in_batch {
                        Some(crate::config::ServerStatus::InMenu)
                    } else {
                        None
                    };

                    match current_batch_status {
                        Some(crate::config::ServerStatus::InGame) => {
                            if let Some(server_ip) = current_batch_ip {
                                if Some(&server_ip) != last_notified_server_ip.as_ref() {
                                    last_notified_server_ip = Some(server_ip.clone());
                                    last_ping_poll = Instant::now();
                                    let live_cfg = crate::config::AppConfig::load();
                                    let enable_notif = live_cfg.enable_server_notification
                                        && (live_cfg.server_notify_windows_toast
                                            || live_cfg.server_notify_top_right_overlay);
                                    let ping = latest_ping_in_batch;
                                    let pid = child_pid;
                                    thread::spawn(move || {
                                        crate::launcher::server_tracker::ServerTracker::on_server_detected(&server_ip, enable_notif, ping, pid);
                                    });
                                } else if let Some(ping) = latest_ping_in_batch {
                                    last_ping_poll = Instant::now();
                                    crate::launcher::server_tracker::ActiveServerState::update_ping_for_pid(child_pid, ping);
                                }
                            }
                        }
                        Some(crate::config::ServerStatus::Connecting) => {
                            last_notified_server_ip = None;
                            crate::launcher::server_tracker::ActiveServerState::set_connecting(child_pid);
                        }
                        Some(crate::config::ServerStatus::InMenu) => {
                            last_notified_server_ip = None;
                            last_detected_place_id = None;
                            last_join_job_id = None;
                            crate::launcher::server_tracker::ActiveServerState::set_in_menu(child_pid);
                        }
                        _ => {
                            if let Some(ping) = latest_ping_in_batch {
                                last_ping_poll = Instant::now();
                                crate::launcher::server_tracker::ActiveServerState::update_ping_for_pid(child_pid, ping);
                            }
                        }
                    }

                    for line in lines {
                        // 2. Detect place ID
                        if let Some(place_id) = Self::extract_place_id(&line) {
                            if Some(place_id) != last_detected_place_id {
                                last_detected_place_id = Some(place_id);
                            }
                        }
                    }
                }

                if last_rpc_cfg_poll.elapsed() >= Duration::from_secs(2) {
                    last_rpc_cfg_poll = Instant::now();
                    if Paths::config_file().exists() {
                        rpc_cfg = AppConfig::load_if_changed(&mut rpc_cfg_cache);
                    }
                }

                // Periodic live ping probe: Re-probe latency every 3.5s while connected in-game
                if let Some(ref server_ip) = last_notified_server_ip {
                    if last_ping_poll.elapsed() >= Duration::from_millis(3500) {
                        last_ping_poll = Instant::now();
                        let target_ip = server_ip.clone();
                        thread::spawn(move || {
                            if let Some(rtt) = crate::launcher::server_tracker::ServerTracker::measure_ping(&target_ip) {
                                crate::launcher::server_tracker::ActiveServerState::update_ping_for_pid(child_pid, rtt);
                            }
                        });
                    }
                }

                if !rpc_cfg.enable_discord_rpc {
                    if let Some(ref mut p) = pipe {
                        Self::clear_activity(p, child_pid.unwrap_or(0));
                    }
                    pipe = None;
                } else {
                    let exp_name = Self::resolve_experience_name_cached_or_async(
                        last_detected_place_id,
                        rpc_cfg.discord_hide_experience_name,
                        &resolved_game_name,
                        &mut game_name_requested_for,
                    );
                    let desired_state = (
                        last_detected_place_id,
                        exp_name.clone(),
                        rpc_cfg.discord_hide_experience_name,
                        rpc_cfg.discord_hide_join_button,
                    );
                    if pipe.is_none() {
                        let active_client_id = if rpc_cfg.discord_client_id.trim().is_empty() {
                            Self::DEFAULT_CLIENT_ID
                        } else {
                            rpc_cfg.discord_client_id.trim()
                        };
                        pipe = Self::connect_and_handshake(active_client_id);
                        if let Some(ref mut p) = pipe {
                            if Self::send_player_activity(
                                p,
                                child_pid.unwrap_or(0),
                                last_detected_place_id,
                                exp_name.as_deref(),
                                start_time,
                                &rpc_cfg,
                            )
                            .is_err()
                            {
                                pipe = None;
                            } else {
                                last_sent_rpc_state = desired_state;
                            }
                        }
                    } else if desired_state != last_sent_rpc_state {
                        if let Some(ref mut p) = pipe {
                            if Self::send_player_activity(
                                p,
                                child_pid.unwrap_or(0),
                                last_detected_place_id,
                                exp_name.as_deref(),
                                start_time,
                                &rpc_cfg,
                            )
                            .is_err()
                            {
                                pipe = None;
                            } else {
                                last_sent_rpc_state = desired_state;
                            }
                        }
                    }
                }

                if let Some(pid) = child_pid {
                    swapchain_tracker.tick_for_pid(pid, configured_vulkan);
                }

                for _ in 0..2 {
                    if let Some(pid) = child_pid {
                        if !Self::is_process_running(pid) {
                            break;
                        }
                    } else if !crate::launcher::process::is_roblox_running() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(75));
                }
            }

            // Real-time Lifecycle Updates: Remove this session from ActiveServerState
            if let Some(pid) = child_pid {
                crate::launcher::server_tracker::ActiveServerState::remove_session(pid);
            } else {
                crate::launcher::server_tracker::ActiveServerState::clear();
            }
            if config.high_res_timer_enabled {
                crate::launcher::process::disable_high_resolution_timer();
            }
            let active_sessions = crate::launcher::server_tracker::ActiveServerState::get_active_sessions();
            let mut state = crate::config::AppState::load_raw();
            if let Some(next_active) = active_sessions.first() {
                state.last_server_ip = next_active.server_ip.clone();
                state.last_server_location = next_active.server_location.clone();
                state.last_server_ping = next_active.ping_ms;
                state.server_status = next_active.status;
            } else {
                state.last_server_ip = None;
                state.last_server_location = None;
                state.last_server_ping = None;
                state.server_status = crate::config::ServerStatus::NotRunning;
            }
            let _ = state.save();
            crate::launcher::process::invalidate_process_cache();

            let current_fps = crate::config::AppConfig::load().target_fps;
            let _ = crate::fastflags::manager::FastFlagManager::update_global_basic_settings(current_fps);
            if !crate::launcher::process::is_roblox_running() {
                crate::launcher::process::set_multi_instance_enabled(false);
                let cfg = crate::config::AppConfig::load();
                if cfg.multi_instance_enabled {
                    crate::launcher::process::set_multi_instance_enabled(true);
                }
            }
            if let Some(ref mut p) = pipe {
                Self::clear_activity(p, child_pid.unwrap_or(0));
            }
        });
    }

    /// Synchronously monitors the Roblox process in the detached background worker until Roblox exits.
    #[allow(dead_code)]
    pub fn run_process_monitor(child_pid: u32, start_time_secs: Option<u64>, config: &AppConfig) {
        Self::run_process_monitor_with_mode(child_pid, start_time_secs, config, false);
    }

    pub fn run_process_monitor_with_mode(
        child_pid: u32,
        start_time_secs: Option<u64>,
        config: &AppConfig,
        safe_mode: bool,
    ) {
        let lock_handle = crate::launcher::process::acquire_watcher_lock(child_pid);
        if lock_handle.is_none() {
            return;
        }

        if !crate::launcher::process::process_has_visible_window(child_pid)
            && crate::launcher::process::is_tray_launch_process(child_pid)
        {
            let _ = crate::launcher::process::terminate_process_by_pid(child_pid, 0);
            let _ = crate::launcher::process::enforce_clean_orphan_roblox_on_exit();
            if let Some(h) = lock_handle {
                unsafe {
                    windows_sys::Win32::Foundation::CloseHandle(h);
                }
            }
            return;
        }

        let start_time = start_time_secs.unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
        });

        let proc_time_opt = Self::get_process_creation_time(child_pid);
        let session_start = if let Some(proc_time) = proc_time_opt {
            proc_time
        } else if let Some(secs) = start_time_secs {
            SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
        } else {
            SystemTime::now()
        };

        let min_log_time = session_start
            .checked_sub(Duration::from_secs(30))
            .unwrap_or(session_start);

        let client_id = if config.discord_client_id.trim().is_empty() {
            Self::DEFAULT_CLIENT_ID
        } else {
            config.discord_client_id.trim()
        };

        let _power_guard = if !safe_mode {
            Some(crate::launcher::perf_runtime::SessionPowerGuard::enter(
                config.auto_best_performance_power,
            ))
        } else {
            None
        };
        let _adlx_guard = if !safe_mode {
            Some(
                crate::launcher::gpu_driver::amd_adlx::AmdAdlxSessionGuard::enter(
                    config,
                    crate::launcher::display::DisplayManager::get_max_refresh_rate(),
                ),
            )
        } else {
            None
        };
        let mut mouse_guard = if !safe_mode {
            Some(crate::launcher::perf_runtime::SessionMouseAccelGuard::enter(
                config.disable_mouse_accel_while_playing,
            ))
        } else {
            None
        };
        let mut game_mode_guard = if !safe_mode {
            Some(crate::launcher::perf_runtime::SessionGameModeGuard::enter(
                config.auto_windows_game_mode,
            ))
        } else {
            None
        };
        let mut live_disable_crash_handler = !safe_mode && config.disable_crash_handler;
        let mut crash_handler_handshake_seen = false;
        let mut crash_handler_neutralized = false;
        let mut crash_handler_attempts: u8 = 0;
        let mut last_crash_handler_attempt: Option<Instant> = None;

        if safe_mode {
            crate::launcher::process::apply_process_qos(child_pid, config.high_priority_process);
        } else {
            crate::launcher::process::apply_lossless_process_qos(child_pid, config);
        }
        if config.high_res_timer_enabled {
            crate::launcher::process::enable_high_resolution_timer_with_mode(
                !safe_mode && config.sub_ms_timer_enabled,
            );
        }

        let monitor_start = Instant::now();
        let mut last_detected_place_id: Option<u64> = None;
        let mut last_join_job_id: Option<String> = None;
        let mut last_notified_server_ip: Option<String> = None;
        let mut last_ping_poll = Instant::now();
        let mut log_reader = LogTailer::new_for_session(min_log_time, session_start, Some(child_pid));
        let mut swapchain_tracker = SwapchainRecoveryTracker::default();
        let mut exit_tracker = ClientExitTracker::default();
        let mut last_user_id: Option<u64> = None;
        let mut last_username: Option<String> = None;
        let mut was_intentional_cleanup = false;
        let existing_pid_server_ip = crate::launcher::server_tracker::ActiveServerState::get_active_sessions()
            .into_iter()
            .find(|s| s.pid == child_pid)
            .and_then(|s| s.server_ip);

        // Initial scan: Check IMMEDIATELY before Discord IPC pipe handshake so fast ~1s joins
        // never get missed or lose their server join notification.
        if let Some(lines) = log_reader.read_new_lines() {
            let mut latest_ip = None;
            let mut latest_ping = None;
            let mut has_join_attempt = false;
            let mut has_leave_event = false;
            let mut has_failed_join = false;

            for line in &lines {
                if line.contains("CrashReportLog") && line.contains("added file") {
                    crash_handler_handshake_seen = true;
                }
                swapchain_tracker.observe_log_line(line);
                if log_reader.is_verified_for_pid() || exit_tracker.had_visible_window {
                    exit_tracker.observe_log_line(line);
                }
                Self::observe_account_log_line(line, Some(child_pid), &mut last_user_id, &mut last_username);
                if crate::launcher::server_tracker::ServerTracker::is_join_attempt_event(line) {
                    latest_ip = None;
                    last_join_job_id = None;
                    has_leave_event = false;
                    has_join_attempt = true;
                }
                if let Some(jid) = crate::launcher::server_tracker::ServerTracker::extract_job_id(line) {
                    last_join_job_id = Some(jid.clone());
                    crate::launcher::server_tracker::ActiveServerState::update_session_game_info(child_pid, Some(&jid), None);
                }
                if let Some(plid) = crate::launcher::server_tracker::ServerTracker::extract_place_id(line) {
                    last_detected_place_id = Some(plid);
                    crate::launcher::server_tracker::ActiveServerState::update_session_game_info(child_pid, None, Some(plid));
                }
                if let Some(ping) = crate::launcher::server_tracker::ServerTracker::extract_ping(line) {
                    latest_ping = Some(ping);
                }
                if let Some(server_ip) = crate::launcher::server_tracker::ServerTracker::extract_server_ip(line) {
                    latest_ip = Some(server_ip);
                    has_leave_event = false;
                }
                if crate::launcher::server_tracker::ServerTracker::is_leave_event(line) {
                    latest_ip = None;
                    last_join_job_id = None;
                    has_join_attempt = false;
                    has_leave_event = true;
                }
                if crate::launcher::server_tracker::ServerTracker::is_failed_join_or_ended_server_line(line) {
                    has_failed_join = true;
                }
                if let Some(place_id) = Self::extract_place_id(line) {
                    last_detected_place_id = Some(place_id);
                }
            }

            if has_failed_join && latest_ip.is_none() {
                let _ = crate::launcher::server_tracker::ServerTracker::prune_ended_server_on_join_failure(
                    last_detected_place_id,
                    last_join_job_id.as_deref(),
                );
            }

            let final_status = if latest_ip.is_some() {
                crate::config::ServerStatus::InGame
            } else if has_join_attempt {
                crate::config::ServerStatus::Connecting
            } else if has_leave_event {
                crate::config::ServerStatus::InMenu
            } else {
                crate::config::ServerStatus::InMenu
            };

            match final_status {
                crate::config::ServerStatus::InGame => {
                    if let Some(server_ip) = latest_ip {
                        let is_fresh_session = session_start
                            .elapsed()
                            .map(|d| d < Duration::from_secs(120))
                            .unwrap_or(false);
                        let already_recorded = existing_pid_server_ip.as_deref() == Some(server_ip.as_str());
                        let live_cfg = crate::config::AppConfig::load();
                        let enable_notif = is_fresh_session
                            && !already_recorded
                            && live_cfg.enable_server_notification
                            && (live_cfg.server_notify_windows_toast
                                || live_cfg.server_notify_top_right_overlay);

                        last_notified_server_ip = Some(server_ip.clone());
                        last_ping_poll = Instant::now();
                        thread::spawn(move || {
                            crate::launcher::server_tracker::ServerTracker::on_server_detected(
                                &server_ip,
                                enable_notif,
                                latest_ping,
                                Some(child_pid),
                            );
                        });
                    }
                }
                crate::config::ServerStatus::Connecting => {
                    crate::launcher::server_tracker::ActiveServerState::set_connecting(Some(child_pid));
                }
                crate::config::ServerStatus::InMenu => {
                    crate::launcher::server_tracker::ActiveServerState::set_in_menu(Some(child_pid));
                }
                crate::config::ServerStatus::NotRunning => {}
            }
        } else {
            // Fresh launch or no log yet: clean any stale server data from prior sessions
            crate::launcher::server_tracker::ActiveServerState::set_in_menu(Some(child_pid));
        }

        let mut rpc_cfg = config.clone();
        let mut rpc_cfg_cache: Option<(SystemTime, u64, AppConfig)> = None;
        let mut last_rpc_cfg_poll = Instant::now();
        let resolved_game_name: Arc<Mutex<Option<(u64, String)>>> = Arc::new(Mutex::new(None));
        let mut game_name_requested_for: Option<u64> = None;

        let initial_exp_name = Self::resolve_experience_name_cached_or_async(
            last_detected_place_id,
            rpc_cfg.discord_hide_experience_name,
            &resolved_game_name,
            &mut game_name_requested_for,
        );
        let mut last_sent_rpc_state: (Option<u64>, Option<String>, bool, bool) = (
            last_detected_place_id,
            initial_exp_name.clone(),
            rpc_cfg.discord_hide_experience_name,
            rpc_cfg.discord_hide_join_button,
        );

        let mut pipe = if rpc_cfg.enable_discord_rpc {
            let p = Self::connect_and_handshake(client_id);
            if let Some(mut connected) = p {
                let _ = Self::send_player_activity(
                    &mut connected,
                    child_pid,
                    last_detected_place_id,
                    initial_exp_name.as_deref(),
                    start_time,
                    &rpc_cfg,
                );
                Some(connected)
            } else {
                None
            }
        } else {
            None
        };
        let mut last_discord_reconnect = Instant::now();
        let mut player_cursor_overlay_sig =
            crate::ui::cursor_overlay::cursor_overlay_config_signature(&rpc_cfg);
        let mut player_cursor_overlay = if !safe_mode
            && crate::mods::asset_manager::AssetModManager::should_use_cursor_overlay(
                &rpc_cfg, false,
            ) {
            crate::ui::cursor_overlay::CursorOverlayHandle::start_for_target(
                child_pid,
                crate::ui::cursor_overlay::CursorOverlayTarget::Player,
                &rpc_cfg,
            )
        } else {
            None
        };

        let mut last_fps_guard = Instant::now();
        let mut last_full_qos_discovery = Instant::now();
        let mut fps_cfg_cache: Option<(SystemTime, u64, AppConfig)> = None;
        let mut configured_vulkan = config.rendering_api == crate::config::RenderingApi::Vulkan;
        let mut last_roblox_version_check = Instant::now();
        if config.auto_alert_roblox_update {
            let cfg_clone = config.clone();
            thread::spawn(move || {
                if let Some((current_ver, _)) = crate::launcher::updater::RobloxUpdater::get_installed_version_fast() {
                    crate::launcher::fast_launch::FastLaunchEngine::background_version_verifier(current_ver, &cfg_clone);
                }
            });
        }

        #[cfg(windows)]
        let proc_wait_handle = {
            use windows_sys::Win32::System::Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            };
            const SYNCHRONIZE: u32 = 0x0010_0000;
            unsafe { OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, child_pid) }
        };

        let cleanup_zombies_on_exit = || {
            // Enforce cleanup of headless TrayMode orphans & non-Studio crash handlers when Roblox closes.
            let _ = crate::launcher::process::enforce_clean_orphan_roblox_on_exit();
            if config.disable_crash_handler {
                let _ = crate::launcher::process::kill_orphan_crash_handler_processes();
            }
        };

        let _ = exit_tracker.tick(
            crate::launcher::process::process_has_visible_window(child_pid),
            Instant::now(),
        );

        let handoff_pid: Option<u32>;
        let find_handoff_pid = |dead_pid: u32,
                                elapsed: Duration,
                                already_notified: &Option<String>,
                                suppress_handoff: bool|
         -> Option<u32> {
            // Never transfer the watcher after an explicit app shutdown or systray exit.
            if suppress_handoff {
                return None;
            }
            // Roblox WebPlay NoReload stub exits in <1s after forwarding join to an active host.
            // Ignore any `--launch-to-tray` holdover processes when looking for a real handoff target.
            if already_notified.is_none() && elapsed < Duration::from_secs(20) {
                crate::launcher::process::invalidate_process_cache();
                for p in crate::launcher::process::find_roblox_pids() {
                    if p != dead_pid
                        && !crate::launcher::process::is_watcher_running(p)
                        && !crate::launcher::process::is_tray_launch_process(p)
                    {
                        return Some(p);
                    }
                }
            }
            None
        };

        loop {
            let exited_top = {
                #[cfg(windows)]
                {
                    if !proc_wait_handle.is_null() {
                        use windows_sys::Win32::System::Threading::WaitForSingleObject;
                        unsafe { WaitForSingleObject(proc_wait_handle, 0) == 0 }
                    } else {
                        !Self::is_process_running(child_pid)
                    }
                }
                #[cfg(not(windows))]
                {
                    !Self::is_process_running(child_pid)
                }
            };
            if exited_top {
                handoff_pid = find_handoff_pid(
                    child_pid,
                    monitor_start.elapsed(),
                    &last_notified_server_ip,
                    exit_tracker.should_suppress_handoff(),
                );
                if handoff_pid.is_none() {
                    cleanup_zombies_on_exit();
                }
                break;
            }

            // Periodically check for Roblox updates (every 30 minutes) while the watcher is running
            if config.auto_alert_roblox_update && last_roblox_version_check.elapsed() >= Duration::from_secs(1800) {
                last_roblox_version_check = Instant::now();
                if let Some((current_ver, _)) = crate::launcher::updater::RobloxUpdater::get_installed_version_fast() {
                    crate::launcher::fast_launch::FastLaunchEngine::background_version_verifier(current_ver, config);
                }
            }

            // Guard target FPS and keep HighQoS active so unfocused windows stay responsive
            if !safe_mode && last_fps_guard.elapsed() >= Duration::from_secs(15) {
                last_fps_guard = Instant::now();
                let allow_full = crate::launcher::process::should_run_full_qos_discovery(
                    Some(child_pid),
                    last_full_qos_discovery.elapsed().as_secs(),
                );
                if allow_full {
                    last_full_qos_discovery = Instant::now();
                }
                let live_cfg = Self::guard_fps_and_power_qos(
                    &mut fps_cfg_cache,
                    Some(child_pid),
                    &mut configured_vulkan,
                    allow_full,
                );
                if live_cfg.disable_mouse_accel_while_playing {
                    if mouse_guard.as_ref().map_or(true, |g| !g.is_active()) {
                        mouse_guard = Some(
                            crate::launcher::perf_runtime::SessionMouseAccelGuard::enter(true),
                        );
                    }
                } else if let Some(ref mut g) = mouse_guard {
                    g.release_now();
                }
                if live_cfg.auto_windows_game_mode {
                    if game_mode_guard.as_ref().map_or(true, |g| !g.is_active()) {
                        game_mode_guard = Some(
                            crate::launcher::perf_runtime::SessionGameModeGuard::enter(true),
                        );
                    }
                } else if let Some(ref mut g) = game_mode_guard {
                    g.release_now();
                }
                if live_cfg.disable_crash_handler && !live_disable_crash_handler {
                    live_disable_crash_handler = true;
                    crash_handler_neutralized = false;
                    crash_handler_attempts = 0;
                    last_crash_handler_attempt = None;
                } else if !live_cfg.disable_crash_handler {
                    live_disable_crash_handler = false;
                }
            }

            // Live post-boot RobloxCrashHandler.exe neutralization (only after Crashpad startup handshake finishes)
            if live_disable_crash_handler
                && !crash_handler_neutralized
                && crash_handler_attempts < 3
            {
                let boot_ready = (crash_handler_handshake_seen
                    && monitor_start.elapsed() >= Duration::from_millis(750))
                    || exit_tracker.had_visible_window
                    || monitor_start.elapsed() >= Duration::from_secs(3);
                let cooldown_ok = last_crash_handler_attempt
                    .map_or(true, |t| t.elapsed() >= Duration::from_secs(2));
                if boot_ready && cooldown_ok {
                    crash_handler_attempts = crash_handler_attempts.saturating_add(1);
                    last_crash_handler_attempt = Some(Instant::now());
                    if crate::launcher::process::terminate_child_crash_handler_for_player(child_pid) > 0 {
                        crash_handler_neutralized = true;
                    }
                }
            }

            // Check logs for place ID, server IP changes, and leave-to-menu events
            if let Some(lines) = log_reader.read_new_lines() {
                let mut latest_ping_in_batch = None;
                let mut current_batch_ip = None;
                let mut has_join_in_batch = false;
                let mut has_leave_in_batch = false;
                let mut has_failed_join_in_batch = false;

                for line in &lines {
                    Self::observe_account_log_line(line, Some(child_pid), &mut last_user_id, &mut last_username);
                    if crate::launcher::server_tracker::ServerTracker::is_join_attempt_event(line) {
                        current_batch_ip = None;
                        last_join_job_id = None;
                        has_leave_in_batch = false;
                        has_join_in_batch = true;
                    }
                    if let Some(jid) = crate::launcher::server_tracker::ServerTracker::extract_job_id(line) {
                        last_join_job_id = Some(jid.clone());
                        crate::launcher::server_tracker::ActiveServerState::update_session_game_info(child_pid, Some(&jid), None);
                    }
                    if let Some(plid) = crate::launcher::server_tracker::ServerTracker::extract_place_id(line) {
                        last_detected_place_id = Some(plid);
                        crate::launcher::server_tracker::ActiveServerState::update_session_game_info(child_pid, None, Some(plid));
                    }
                    if let Some(ping) = crate::launcher::server_tracker::ServerTracker::extract_ping(line) {
                        latest_ping_in_batch = Some(ping);
                    }
                    if let Some(server_ip) = crate::launcher::server_tracker::ServerTracker::extract_server_ip(line) {
                        current_batch_ip = Some(server_ip);
                        has_leave_in_batch = false;
                    }
                    if crate::launcher::server_tracker::ServerTracker::is_leave_event(line) {
                        current_batch_ip = None;
                        last_join_job_id = None;
                        has_join_in_batch = false;
                        has_leave_in_batch = true;
                    }
                    if line.contains("CrashReportLog") && line.contains("added file") {
                        crash_handler_handshake_seen = true;
                    }
                    swapchain_tracker.observe_log_line(line);
                    if log_reader.is_verified_for_pid() || exit_tracker.had_visible_window {
                        exit_tracker.observe_log_line(line);
                    }
                    if crate::launcher::server_tracker::ServerTracker::is_failed_join_or_ended_server_line(line) {
                        has_failed_join_in_batch = true;
                    }
                }

                if has_failed_join_in_batch && current_batch_ip.is_none() && last_notified_server_ip.is_none() {
                    let _ = crate::launcher::server_tracker::ServerTracker::prune_ended_server_on_join_failure(
                        last_detected_place_id,
                        last_join_job_id.as_deref(),
                    );
                }

                let current_batch_status = if current_batch_ip.is_some() {
                    Some(crate::config::ServerStatus::InGame)
                } else if has_join_in_batch {
                    Some(crate::config::ServerStatus::Connecting)
                } else if has_leave_in_batch {
                    Some(crate::config::ServerStatus::InMenu)
                } else {
                    None
                };

                match current_batch_status {
                    Some(crate::config::ServerStatus::InGame) => {
                        if let Some(server_ip) = current_batch_ip {
                            if Some(&server_ip) != last_notified_server_ip.as_ref() {
                                last_notified_server_ip = Some(server_ip.clone());
                                last_ping_poll = Instant::now();
                                let live_cfg = crate::config::AppConfig::load();
                                let enable_notif = live_cfg.enable_server_notification
                                    && (live_cfg.server_notify_windows_toast
                                        || live_cfg.server_notify_top_right_overlay);
                                let ping = latest_ping_in_batch;
                                thread::spawn(move || {
                                    crate::launcher::server_tracker::ServerTracker::on_server_detected(&server_ip, enable_notif, ping, Some(child_pid));
                                });
                            } else if let Some(ping) = latest_ping_in_batch {
                                last_ping_poll = Instant::now();
                                crate::launcher::server_tracker::ActiveServerState::update_ping_for_pid(Some(child_pid), ping);
                            }
                        }
                    }
                    Some(crate::config::ServerStatus::Connecting) => {
                        last_notified_server_ip = None;
                        crate::launcher::server_tracker::ActiveServerState::set_connecting(Some(child_pid));
                    }
                    Some(crate::config::ServerStatus::InMenu) => {
                        // Player left game back to Roblox menu
                        last_notified_server_ip = None;
                        last_detected_place_id = None;
                        last_join_job_id = None;
                        crate::launcher::server_tracker::ActiveServerState::set_in_menu(Some(child_pid));
                    }
                    _ => {
                        if let Some(ping) = latest_ping_in_batch {
                            last_ping_poll = Instant::now();
                            crate::launcher::server_tracker::ActiveServerState::update_ping_for_pid(Some(child_pid), ping);
                        }
                    }
                }

                for line in lines {
                    // Detect place ID
                    if let Some(place_id) = Self::extract_place_id(&line) {
                        if Some(place_id) != last_detected_place_id {
                            last_detected_place_id = Some(place_id);
                        }
                    }
                }
            }

            if last_rpc_cfg_poll.elapsed() >= Duration::from_secs(2) {
                last_rpc_cfg_poll = Instant::now();
                if Paths::config_file().exists() {
                    rpc_cfg = AppConfig::load_if_changed(&mut rpc_cfg_cache);
                }
                if !safe_mode {
                    let next_sig =
                        crate::ui::cursor_overlay::cursor_overlay_config_signature(&rpc_cfg);
                    if next_sig != player_cursor_overlay_sig {
                        player_cursor_overlay_sig = next_sig;
                        player_cursor_overlay = None;
                        if crate::mods::asset_manager::AssetModManager::should_use_cursor_overlay(
                            &rpc_cfg, false,
                        ) {
                            player_cursor_overlay =
                                crate::ui::cursor_overlay::CursorOverlayHandle::start_for_target(
                                    child_pid,
                                    crate::ui::cursor_overlay::CursorOverlayTarget::Player,
                                    &rpc_cfg,
                                );
                        }
                    }
                }
            }

            // Periodic live ping probe: Re-probe latency every 3.5s while connected in-game
            if let Some(ref server_ip) = last_notified_server_ip {
                if last_ping_poll.elapsed() >= Duration::from_millis(3500) {
                    last_ping_poll = Instant::now();
                    let target_ip = server_ip.clone();
                    thread::spawn(move || {
                        if let Some(rtt) = crate::launcher::server_tracker::ServerTracker::measure_ping(&target_ip) {
                            crate::launcher::server_tracker::ActiveServerState::update_ping_for_pid(Some(child_pid), rtt);
                        }
                    });
                }
            }

            if !rpc_cfg.enable_discord_rpc {
                if let Some(ref mut p) = pipe {
                    Self::clear_activity(p, child_pid);
                }
                pipe = None;
            } else {
                let exp_name = Self::resolve_experience_name_cached_or_async(
                    last_detected_place_id,
                    rpc_cfg.discord_hide_experience_name,
                    &resolved_game_name,
                    &mut game_name_requested_for,
                );
                let desired_state = (
                    last_detected_place_id,
                    exp_name.clone(),
                    rpc_cfg.discord_hide_experience_name,
                    rpc_cfg.discord_hide_join_button,
                );
                if pipe.is_none() && last_discord_reconnect.elapsed() >= Duration::from_secs(10) {
                    last_discord_reconnect = Instant::now();
                    let active_client_id = if rpc_cfg.discord_client_id.trim().is_empty() {
                        Self::DEFAULT_CLIENT_ID
                    } else {
                        rpc_cfg.discord_client_id.trim()
                    };
                    pipe = Self::connect_and_handshake(active_client_id);
                    if let Some(ref mut p) = pipe {
                        if Self::send_player_activity(
                            p,
                            child_pid,
                            last_detected_place_id,
                            exp_name.as_deref(),
                            start_time,
                            &rpc_cfg,
                        )
                        .is_err()
                        {
                            pipe = None;
                        } else {
                            last_sent_rpc_state = desired_state;
                        }
                    }
                } else if desired_state != last_sent_rpc_state {
                    if let Some(ref mut p) = pipe {
                        if Self::send_player_activity(
                            p,
                            child_pid,
                            last_detected_place_id,
                            exp_name.as_deref(),
                            start_time,
                            &rpc_cfg,
                        )
                        .is_err()
                        {
                            pipe = None;
                        } else {
                            last_sent_rpc_state = desired_state;
                        }
                    }
                }
            }

            swapchain_tracker.tick_for_pid(child_pid, configured_vulkan);

            let has_visible = crate::launcher::process::process_has_visible_window(child_pid);
            match exit_tracker.tick(has_visible, Instant::now()) {
                ClientExitAction::None => {}
                ClientExitAction::CleanSystraySiblingsOnly => {
                    let _ = crate::launcher::process::enforce_clean_orphan_roblox_on_exit();
                }
                ClientExitAction::ForceTerminateClosedClient => {
                    eprintln!(
                        "[OxideStrap] Roblox Player window closed (PID {}); terminating lingering headless holdover and systray orphans.",
                        child_pid
                    );
                    let _ = crate::launcher::process::terminate_process_by_pid(child_pid, 0);
                    was_intentional_cleanup = true;
                    handoff_pid = None;
                    cleanup_zombies_on_exit();
                    break;
                }
            }

            #[cfg(windows)]
            {
                if !proc_wait_handle.is_null() {
                    use windows_sys::Win32::System::Threading::WaitForSingleObject;
                    if unsafe { WaitForSingleObject(proc_wait_handle, 150) == 0 } {
                        handoff_pid = find_handoff_pid(
                            child_pid,
                            monitor_start.elapsed(),
                            &last_notified_server_ip,
                            exit_tracker.should_suppress_handoff(),
                        );
                        if handoff_pid.is_none() {
                            cleanup_zombies_on_exit();
                        }
                        break;
                    }
                } else {
                    if !Self::is_process_running(child_pid) {
                        handoff_pid = find_handoff_pid(
                            child_pid,
                            monitor_start.elapsed(),
                            &last_notified_server_ip,
                            exit_tracker.should_suppress_handoff(),
                        );
                        if handoff_pid.is_none() {
                            cleanup_zombies_on_exit();
                        }
                        break;
                    }
                    thread::sleep(Duration::from_millis(150));
                }
            }
            #[cfg(not(windows))]
            {
                if !Self::is_process_running(child_pid) {
                    handoff_pid = find_handoff_pid(
                        child_pid,
                        monitor_start.elapsed(),
                        &last_notified_server_ip,
                        exit_tracker.should_suppress_handoff(),
                    );
                    if handoff_pid.is_none() {
                        cleanup_zombies_on_exit();
                    }
                    break;
                }
                thread::sleep(Duration::from_millis(150));
            }
        }

        drop(player_cursor_overlay);
        #[cfg(windows)]
        let exited_code = crate::launcher::crash_reports::CrashReportManager::query_exit_code_from_handle(
            proc_wait_handle,
        );
        #[cfg(not(windows))]
        let exited_code: Option<u32> = None;

        #[cfg(windows)]
        if !proc_wait_handle.is_null() {
            unsafe { windows_sys::Win32::Foundation::CloseHandle(proc_wait_handle) };
        }

        // Real-time Lifecycle Updates: Remove this session from ActiveServerState
        crate::launcher::server_tracker::ActiveServerState::remove_session(child_pid);

        if let Some(next_pid) = handoff_pid {
            if !safe_mode {
                crate::profiles::ProfileManager::transfer_auto_profile_pid(child_pid, next_pid);
            }
            if config.high_res_timer_enabled {
                crate::launcher::process::disable_high_resolution_timer();
            }
            if let Some(ref mut p) = pipe {
                Self::clear_activity(p, child_pid);
            }
            drop(pipe);
            if let Some(h) = lock_handle {
                unsafe {
                    windows_sys::Win32::Foundation::CloseHandle(h);
                }
            }
            crate::launcher::process::invalidate_process_cache();
            Self::run_process_monitor_with_mode(next_pid, None, config, safe_mode);
            return;
        }
        if config.high_res_timer_enabled {
            crate::launcher::process::disable_high_resolution_timer();
        }
        // Automatic crash report capture for Roblox Player (runs even if RobloxCrashHandler is disabled)
        if !crate::launcher::gpu_driver::is_test_harness_active() {
            let live_cfg = crate::config::AppConfig::load();
            if live_cfg.enable_crash_reports {
                thread::sleep(Duration::from_millis(250));
                let ctx = crate::launcher::crash_reports::CrashCaptureContext {
                    target: crate::launcher::crash_reports::CrashTarget::RobloxPlayer,
                    pid: child_pid,
                    exit_code: exited_code,
                    session_start,
                    was_intentional_cleanup: was_intentional_cleanup
                        || exit_tracker.should_suppress_handoff(),
                    safe_mode,
                    place_id: last_detected_place_id,
                    job_id: last_join_job_id.clone(),
                };
                if let Some(mut report) =
                    crate::launcher::crash_reports::CrashReportManager::capture_if_crashed(
                        &ctx,
                        &live_cfg,
                    )
                {
                    let auto_sent_suffix = if live_cfg.auto_send_crash_reports {
                        match crate::launcher::crash_reports::CrashReportManager::submit_report_to_developers(&mut report) {
                            Ok(receipt) => format!(" (Auto-sent to developers: {})", receipt.report_id),
                            Err(_) => " (Open OxideStrap to click Send Report to Developers)".to_string(),
                        }
                    } else {
                        " - Open OxideStrap and click 'Send Report to Developers' to help us fix it.".to_string()
                    };
                    let msg = format!(
                        "{} ({}){}",
                        report.crash_reason, report.exit_code_hex, auto_sent_suffix
                    );
                    crate::launcher::notification::OsNotifier::send_notification(
                        "Roblox Player Crash Report Saved",
                        &msg,
                    );
                }
            }
        }
        let active_sessions = crate::launcher::server_tracker::ActiveServerState::get_active_sessions();
        let mut state = crate::config::AppState::load_raw();
        if let Some(next_active) = active_sessions.first() {
            state.last_server_ip = next_active.server_ip.clone();
            state.last_server_location = next_active.server_location.clone();
            state.last_server_ping = next_active.ping_ms;
            state.server_status = next_active.status;
        } else {
            state.last_server_ip = None;
            state.last_server_location = None;
            state.last_server_ping = None;
            state.server_status = crate::config::ServerStatus::NotRunning;
        }
        let _ = state.save();
        crate::launcher::process::invalidate_process_cache();

        if !safe_mode {
            if let Some(restored_cfg) = crate::profiles::ProfileManager::release_auto_profile_pid(Some(child_pid)) {
                if !crate::launcher::process::is_roblox_running() {
                    if let Some((_, ref version_dir)) =
                        crate::launcher::updater::RobloxUpdater::resolve_player_version_for_launch(&restored_cfg)
                    {
                        let _ = crate::fastflags::manager::FastFlagManager::apply_to_version(version_dir, &restored_cfg);
                        let _ = crate::mods::asset_manager::AssetModManager::apply_mods(version_dir, &restored_cfg);
                    }
                    if let Some(profile) = restored_cfg
                        .active_network_boost
                        .as_deref()
                        .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key)
                    {
                        let _ = crate::fastflags::manager::FastFlagManager::apply_engine_xml_boost_profile(
                            restored_cfg.target_fps,
                            Some(profile),
                        );
                    }
                }
            }

            let current_fps = crate::config::AppConfig::load().target_fps;
            let _ = crate::fastflags::manager::FastFlagManager::update_global_basic_settings(current_fps);
        }
        if !crate::launcher::process::is_roblox_running() {
            crate::launcher::process::set_multi_instance_enabled(false);
            if config.multi_instance_enabled {
                crate::launcher::process::set_multi_instance_enabled(true);
            }
        }
        if let Some(ref mut p) = pipe {
            Self::clear_activity(p, child_pid);
        }

        // Roblox often spawns `RobloxPlayerBeta.exe --launch-to-tray` asynchronously ~0.5-1.5s
        // after the main game process exits. Sweep briefly before ending --watch so late
        // systray orphans and non-Studio crash handlers are killed even if the GUI is closed.
        let saw_shutdown_or_systray = exit_tracker.should_suppress_handoff();
        let sweep_delays_ms: &[u64] = if saw_shutdown_or_systray {
            &[200, 350, 500, 700, 800]
        } else {
            &[250, 500]
        };
        let mut killed_delayed_tray = false;
        for &ms in sweep_delays_ms {
            thread::sleep(Duration::from_millis(ms));
            crate::launcher::process::invalidate_process_cache();
            if crate::launcher::process::enforce_clean_orphan_roblox_on_exit() > 0 {
                killed_delayed_tray = true;
            }
            if config.disable_crash_handler {
                let _ = crate::launcher::process::kill_orphan_crash_handler_processes();
            }
            let remaining = crate::launcher::process::find_roblox_pids();
            let any_active_non_tray = remaining.iter().any(|&pid| {
                !crate::launcher::process::is_tray_launch_process(pid)
                    && (crate::launcher::process::process_has_visible_window(pid)
                        || crate::launcher::process::is_watcher_running(pid))
            });
            let any_tray = remaining
                .iter()
                .any(|&pid| crate::launcher::process::is_tray_launch_process(pid));
            if any_active_non_tray && !any_tray {
                break;
            }
            if killed_delayed_tray && remaining.is_empty() {
                break;
            }
        }
        if !crate::launcher::process::is_roblox_running() {
            crate::launcher::process::set_multi_instance_enabled(false);
            if config.multi_instance_enabled {
                crate::launcher::process::set_multi_instance_enabled(true);
            }
            if !safe_mode {
                let live_cfg = crate::config::AppConfig::load();
                let _ = crate::launcher::cleaner::RobloxCleaner::run_auto_clean_on_exit(None, &live_cfg);
            }
        }

        crate::launcher::process::invalidate_process_cache();
        drop(_adlx_guard);
        drop(_power_guard);

        if let Some(h) = lock_handle {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(h);
            }
        }
    }

    /// Read-only Discord Rich Presence + zero-downgrade runtime monitor for `RobloxStudioBeta.exe`.
    /// Strictly isolated from Player `ClientExitTracker`, `enforce_clean_orphan_roblox_on_exit`,
    /// `ActiveServerState`, and any process termination.
    pub fn run_studio_process_monitor(
        studio_pid: u32,
        start_time_secs: Option<u64>,
        config: &AppConfig,
    ) {
        if studio_pid == 0 || !Self::is_process_running(studio_pid) {
            return;
        }
        let lock_handle = crate::launcher::process::acquire_watcher_lock(studio_pid);
        if lock_handle.is_none() {
            return;
        }

        let start_time = start_time_secs.unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
        });
        let studio_session_start =
            Self::get_process_creation_time(studio_pid).unwrap_or_else(SystemTime::now);

        let mut live_cfg = config.clone();
        let mut cfg_cache: Option<(SystemTime, u64, AppConfig)> = None;
        let mut last_cfg_poll = Instant::now();
        let mut last_qos_guard = Instant::now();
        let mut last_full_qos_discovery = Instant::now();
        let mut last_reconnect = Instant::now() - Duration::from_secs(15);

        // Engage session-scoped zero-downgrade runtime pacing for Studio & Play-Solo child processes
        crate::launcher::process::apply_lossless_process_qos(studio_pid, &live_cfg);
        let _power_guard = crate::launcher::perf_runtime::SessionPowerGuard::enter(
            live_cfg.auto_best_performance_power,
        );
        let _adlx_guard = crate::launcher::gpu_driver::amd_adlx::AmdAdlxSessionGuard::enter(
            &live_cfg,
            crate::launcher::display::DisplayManager::get_max_refresh_rate(),
        );
        let mut mouse_guard = crate::launcher::perf_runtime::SessionMouseAccelGuard::enter(
            live_cfg.disable_mouse_accel_while_playing,
        );
        let mut game_mode_guard = crate::launcher::perf_runtime::SessionGameModeGuard::enter(
            live_cfg.auto_windows_game_mode,
        );
        let mut timer_active = false;
        let mut timer_sub_ms = live_cfg.sub_ms_timer_enabled;
        if live_cfg.high_res_timer_enabled {
            crate::launcher::process::enable_high_resolution_timer_with_mode(timer_sub_ms);
            timer_active = true;
        }
        let mut cursor_overlay_sig =
            crate::ui::cursor_overlay::cursor_overlay_config_signature(&live_cfg);
        let mut cursor_overlay =
            if crate::mods::asset_manager::AssetModManager::should_use_cursor_overlay(
                &live_cfg, true,
            ) {
                crate::ui::cursor_overlay::CursorOverlayHandle::start_for_target(
                    studio_pid,
                    crate::ui::cursor_overlay::CursorOverlayTarget::Studio,
                    &live_cfg,
                )
            } else {
                None
            };

        let mut pipe: Option<File> = None;
        let mut last_sent_detail = Self::effective_studio_detail(&live_cfg);
        if live_cfg.enable_discord_rpc && live_cfg.discord_enable_studio_rpc {
            let client_id = if live_cfg.discord_client_id.trim().is_empty() {
                Self::DEFAULT_CLIENT_ID
            } else {
                live_cfg.discord_client_id.trim()
            };
            pipe = Self::connect_and_handshake(client_id);
            if let Some(ref mut p) = pipe {
                if Self::send_studio_activity(p, studio_pid, start_time, &live_cfg).is_err() {
                    pipe = None;
                }
            }
            last_reconnect = Instant::now();
        }

        #[cfg(windows)]
        let proc_wait_handle = {
            use windows_sys::Win32::System::Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            };
            const SYNCHRONIZE: u32 = 0x0010_0000;
            unsafe { OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, studio_pid) }
        };

        loop {
            let exited = {
                #[cfg(windows)]
                {
                    if !proc_wait_handle.is_null() {
                        use windows_sys::Win32::System::Threading::WaitForSingleObject;
                        unsafe { WaitForSingleObject(proc_wait_handle, 250) == 0 }
                    } else {
                        if !Self::is_process_running(studio_pid) {
                            true
                        } else {
                            thread::sleep(Duration::from_millis(250));
                            false
                        }
                    }
                }
                #[cfg(not(windows))]
                {
                    if !Self::is_process_running(studio_pid) {
                        true
                    } else {
                        thread::sleep(Duration::from_millis(250));
                        false
                    }
                }
            };
            if exited {
                break;
            }

            if last_cfg_poll.elapsed() >= Duration::from_secs(2) {
                last_cfg_poll = Instant::now();
                if Paths::config_file().exists() {
                    live_cfg = AppConfig::load_if_changed(&mut cfg_cache);
                }
                let next_sig =
                    crate::ui::cursor_overlay::cursor_overlay_config_signature(&live_cfg);
                if next_sig != cursor_overlay_sig {
                    cursor_overlay_sig = next_sig;
                    cursor_overlay = None;
                    if crate::mods::asset_manager::AssetModManager::should_use_cursor_overlay(
                        &live_cfg, true,
                    ) {
                        cursor_overlay =
                            crate::ui::cursor_overlay::CursorOverlayHandle::start_for_target(
                                studio_pid,
                                crate::ui::cursor_overlay::CursorOverlayTarget::Studio,
                                &live_cfg,
                            );
                    }
                }
            }

            // Re-assert Studio & Play-Solo HighQoS, memory priority, P-core pinning, and timer pacing
            // regardless of whether Discord Studio RPC is enabled (O(1) fast-path every 4s; full discovery every 30s).
            if last_qos_guard.elapsed() >= Duration::from_secs(4) {
                last_qos_guard = Instant::now();
                let allow_full = crate::launcher::process::should_run_full_qos_discovery(
                    Some(studio_pid),
                    last_full_qos_discovery.elapsed().as_secs(),
                );
                if allow_full {
                    last_full_qos_discovery = Instant::now();
                }
                crate::launcher::process::maintain_lossless_qos_fast(
                    Some(studio_pid),
                    true,
                    allow_full,
                    &live_cfg,
                );
                if live_cfg.disable_mouse_accel_while_playing {
                    if !mouse_guard.is_active() {
                        mouse_guard =
                            crate::launcher::perf_runtime::SessionMouseAccelGuard::enter(true);
                    }
                } else {
                    mouse_guard.release_now();
                }
                if live_cfg.auto_windows_game_mode {
                    if !game_mode_guard.is_active() {
                        game_mode_guard =
                            crate::launcher::perf_runtime::SessionGameModeGuard::enter(true);
                    }
                } else {
                    game_mode_guard.release_now();
                }
                if live_cfg.high_res_timer_enabled {
                    if !timer_active || timer_sub_ms != live_cfg.sub_ms_timer_enabled {
                        if timer_active {
                            crate::launcher::process::disable_high_resolution_timer();
                        }
                        timer_sub_ms = live_cfg.sub_ms_timer_enabled;
                        crate::launcher::process::enable_high_resolution_timer_with_mode(
                            timer_sub_ms,
                        );
                        timer_active = true;
                    }
                } else if timer_active {
                    crate::launcher::process::disable_high_resolution_timer();
                    timer_active = false;
                }
            }

            if !live_cfg.enable_discord_rpc || !live_cfg.discord_enable_studio_rpc {
                if let Some(ref mut p) = pipe {
                    Self::clear_activity(p, studio_pid);
                }
                pipe = None;
                continue;
            }

            let desired_detail = Self::effective_studio_detail(&live_cfg);
            if pipe.is_none() && last_reconnect.elapsed() >= Duration::from_secs(10) {
                last_reconnect = Instant::now();
                let client_id = if live_cfg.discord_client_id.trim().is_empty() {
                    Self::DEFAULT_CLIENT_ID
                } else {
                    live_cfg.discord_client_id.trim()
                };
                pipe = Self::connect_and_handshake(client_id);
                if let Some(ref mut p) = pipe {
                    if Self::send_studio_activity(p, studio_pid, start_time, &live_cfg).is_err() {
                        pipe = None;
                    } else {
                        last_sent_detail = desired_detail;
                    }
                }
            } else if desired_detail != last_sent_detail {
                if let Some(ref mut p) = pipe {
                    if Self::send_studio_activity(p, studio_pid, start_time, &live_cfg).is_err() {
                        pipe = None;
                    } else {
                        last_sent_detail = desired_detail;
                    }
                }
            }
        }

        drop(cursor_overlay);
        #[cfg(windows)]
        let studio_exit_code =
            crate::launcher::crash_reports::CrashReportManager::query_exit_code_from_handle(
                proc_wait_handle,
            );
        #[cfg(not(windows))]
        let studio_exit_code: Option<u32> = None;
        #[cfg(windows)]
        if !proc_wait_handle.is_null() {
            unsafe { windows_sys::Win32::Foundation::CloseHandle(proc_wait_handle) };
        }
        if timer_active {
            crate::launcher::process::disable_high_resolution_timer();
        }
        if !crate::launcher::gpu_driver::is_test_harness_active() && live_cfg.enable_crash_reports {
            thread::sleep(Duration::from_millis(250));
            let ctx = crate::launcher::crash_reports::CrashCaptureContext {
                target: crate::launcher::crash_reports::CrashTarget::RobloxStudio,
                pid: studio_pid,
                exit_code: studio_exit_code,
                session_start: studio_session_start,
                was_intentional_cleanup: false,
                safe_mode: false,
                place_id: None,
                job_id: None,
            };
            if let Some(mut report) =
                crate::launcher::crash_reports::CrashReportManager::capture_if_crashed(
                    &ctx,
                    &live_cfg,
                )
            {
                let auto_sent_suffix = if live_cfg.auto_send_crash_reports {
                    match crate::launcher::crash_reports::CrashReportManager::submit_report_to_developers(&mut report) {
                        Ok(receipt) => format!(" (Auto-sent to developers: {})", receipt.report_id),
                        Err(_) => " (Open OxideStrap to click Send Report to Developers)".to_string(),
                    }
                } else {
                    " - Open OxideStrap and click 'Send Report to Developers' to help us fix it.".to_string()
                };
                let msg = format!(
                    "{} ({}){}",
                    report.crash_reason, report.exit_code_hex, auto_sent_suffix
                );
                crate::launcher::notification::OsNotifier::send_notification(
                    "Roblox Studio Crash Report Saved",
                    &msg,
                );
            }
        }
        if let Some(ref mut p) = pipe {
            Self::clear_activity(p, studio_pid);
        }
        crate::launcher::process::invalidate_process_cache();
        drop(_adlx_guard);
        drop(_power_guard);
        if let Some(h) = lock_handle {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(h);
            }
        }
    }

    /// Non-blocking async check for Discord IPC pipe availability.
    /// Returns the cached status immediately with zero syscall overhead on the calling thread,
    /// eliminating UI stutter and frame drops during egui rendering loops.
    /// Automatically triggers an asynchronous background probe when the cache is stale (>3000ms).
    pub fn is_discord_pipe_available() -> bool {
        let should_probe = if let Ok(guard) = LAST_DISCORD_PROBE.lock() {
            match *guard {
                Some(last) => last.elapsed() >= Duration::from_millis(3000),
                None => true,
            }
        } else {
            false
        };

        if should_probe {
            if DISCORD_PROBE_IN_FLIGHT
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
            {
                if let Ok(mut guard) = LAST_DISCORD_PROBE.lock() {
                    *guard = Some(Instant::now());
                }
                thread::spawn(|| {
                    let available = Self::probe_discord_pipe_sync();
                    DISCORD_PIPE_CACHED.store(available, Ordering::Release);
                    DISCORD_PROBE_IN_FLIGHT.store(false, Ordering::Release);
                });
            }
        }

        DISCORD_PIPE_CACHED.load(Ordering::Acquire)
    }

    /// Synchronous probe for Discord IPC pipe availability.
    /// Safe against custom firewall rules, locked-down named pipes (`\\.\pipe\discord-ipc-*`),
    /// and restricted OS security tokens.
    pub fn probe_discord_pipe_sync() -> bool {
        #[cfg(windows)]
        {
            if Self::is_discord_process_running() {
                return true;
            }

            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Foundation::GetLastError;
            use windows_sys::Win32::System::Pipes::WaitNamedPipeW;

            for i in 0..10 {
                let pipe_name = format!(r"\\.\pipe\discord-ipc-{}", i);
                let wide: Vec<u16> = std::ffi::OsStr::new(&pipe_name)
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                unsafe {
                    if WaitNamedPipeW(wide.as_ptr(), 0) != 0 {
                        return true;
                    }
                    let err = GetLastError();
                    // 231 = ERROR_PIPE_BUSY
                    // 121 = ERROR_SEM_TIMEOUT
                    // 5   = ERROR_ACCESS_DENIED (indicates locked-down named pipe / custom firewall / restricted token)
                    // 32  = ERROR_SHARING_VIOLATION
                    // 0   = ERROR_SUCCESS
                    if err == 231 || err == 121 || err == 5 || err == 32 || err == 0 {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Checks whether Discord is actively running, handling restricted tokens without panics.
    pub fn is_discord_process_running() -> bool {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
            use windows_sys::Win32::System::Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32First, Process32Next, PROCESSENTRY32,
                TH32CS_SNAPPROCESS,
            };

            unsafe {
                let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
                if snapshot == INVALID_HANDLE_VALUE {
                    return false;
                }
                let mut pe: PROCESSENTRY32 = std::mem::zeroed();
                pe.dwSize = std::mem::size_of::<PROCESSENTRY32>() as u32;

                if Process32First(snapshot, &mut pe) != 0 {
                    loop {
                        let name_len = pe
                            .szExeFile
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(pe.szExeFile.len());
                        let name_u8: &[u8] = std::slice::from_raw_parts(
                            pe.szExeFile.as_ptr() as *const u8,
                            name_len,
                        );
                        if name_u8.eq_ignore_ascii_case(b"Discord.exe")
                            || name_u8.eq_ignore_ascii_case(b"DiscordCanary.exe")
                            || name_u8.eq_ignore_ascii_case(b"DiscordPTB.exe")
                        {
                            CloseHandle(snapshot);
                            return true;
                        }
                        if Process32Next(snapshot, &mut pe) == 0 {
                            break;
                        }
                    }
                }
                CloseHandle(snapshot);
            }
        }
        false
    }

    /// Connects to Discord IPC named pipes across candidate pipe indices 0..10.
    /// Resilient against permission errors or locked-down pipes without panicking.
    fn connect_named_pipe() -> Option<File> {
        for i in 0..10 {
            let pipe_name = format!(r"\\.\pipe\discord-ipc-{}", i);
            match OpenOptions::new().read(true).write(true).open(&pipe_name) {
                Ok(file) => return Some(file),
                Err(ref e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                    // Pipe exists but access is restricted by policy; continue probing other instances
                    continue;
                }
                Err(_) => continue,
            }
        }
        None
    }

    fn connect_and_handshake(client_id: &str) -> Option<File> {
        let mut pipe = Self::connect_named_pipe()?;
        if Self::send_handshake(&mut pipe, client_id) {
            Some(pipe)
        } else {
            None
        }
    }

    fn peek_bytes_available(pipe: &File) -> u32 {
        let handle = pipe.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE;
        let mut bytes_avail: u32 = 0;
        unsafe {
            if PeekNamedPipe(
                handle,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut bytes_avail,
                std::ptr::null_mut(),
            ) != 0
            {
                bytes_avail
            } else {
                0
            }
        }
    }

    fn read_frame_timeout(pipe: &mut File, timeout: Duration) -> std::io::Result<(u32, String)> {
        let start = Instant::now();
        while Self::peek_bytes_available(pipe) < 8 {
            if start.elapsed() > timeout {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "Pipe read timed out waiting for header",
                ));
            }
            thread::sleep(Duration::from_millis(10));
        }

        let mut header = [0u8; 8];
        pipe.read_exact(&mut header)?;
        let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;

        let payload_start = Instant::now();
        while (Self::peek_bytes_available(pipe) as usize) < len {
            if payload_start.elapsed() > timeout {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "Pipe read timed out waiting for payload",
                ));
            }
            thread::sleep(Duration::from_millis(10));
        }

        let mut buffer = vec![0u8; len];
        pipe.read_exact(&mut buffer)?;
        let text = String::from_utf8_lossy(&buffer).to_string();
        Ok((opcode, text))
    }

    fn send_handshake(pipe: &mut File, client_id: &str) -> bool {
        let payload = json!({
            "v": 1,
            "client_id": client_id
        });
        if Self::write_frame(pipe, 0, &payload.to_string()).is_err() {
            return false;
        }

        // Wait up to 500ms for READY frame - never hangs
        if let Ok((_opcode, body)) = Self::read_frame_timeout(pipe, Duration::from_millis(500)) {
            !body.contains("\"code\"")
        } else {
            false
        }
    }

    fn send_player_activity(
        pipe: &mut File,
        pid: u32,
        place_id: Option<u64>,
        experience_name: Option<&str>,
        start_time: u64,
        config: &AppConfig,
    ) -> std::io::Result<()> {
        let payload =
            Self::build_player_activity_payload(pid, place_id, experience_name, start_time, config);
        Self::write_frame(pipe, 1, &payload.to_string())
    }

    fn send_studio_activity(
        pipe: &mut File,
        pid: u32,
        start_time: u64,
        config: &AppConfig,
    ) -> std::io::Result<()> {
        let payload = Self::build_studio_activity_payload(pid, start_time, config);
        Self::write_frame(pipe, 1, &payload.to_string())
    }

    fn clear_activity(pipe: &mut File, pid: u32) {
        let payload = json!({
            "cmd": "SET_ACTIVITY",
            "args": {
                "pid": pid,
                "activity": null
            },
            "nonce": "3"
        });
        let _ = Self::write_frame(pipe, 1, &payload.to_string());
    }

    fn write_frame(pipe: &mut File, opcode: u32, json_str: &str) -> std::io::Result<()> {
        let len = json_str.len() as u32;
        let mut header = [0u8; 8];
        header[0..4].copy_from_slice(&opcode.to_le_bytes());
        header[4..8].copy_from_slice(&len.to_le_bytes());

        pipe.write_all(&header)?;
        pipe.write_all(json_str.as_bytes())?;
        pipe.flush()?;
        Ok(())
    }

    fn extract_place_id(line: &str) -> Option<u64> {
        let lower = line.to_lowercase();
        let patterns = ["placeid:", "placeid=", "placeid\":", "\"place_id\":", "place id:", "place id "];
        for pat in patterns {
            if let Some(idx) = lower.find(pat) {
                let slice = &line[idx + pat.len()..];
                let digits: String = slice
                    .trim_start_matches(|c: char| c.is_whitespace() || c == '\"' || c == ':')
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(id) = digits.parse::<u64>() {
                    if id > 0 {
                        return Some(id);
                    }
                }
            }
        }
        None
    }
}

struct LogTailer {
    current_file_path: Option<PathBuf>,
    file_offset: u64,
    min_log_time: SystemTime,
    target_pid: Option<u32>,
    session_start: SystemTime,
    verified_for_pid: bool,
    read_buffer: Vec<u8>,
}

impl LogTailer {
    #[allow(dead_code)]
    fn new(min_log_time: SystemTime) -> Self {
        Self {
            current_file_path: None,
            file_offset: 0,
            min_log_time,
            target_pid: None,
            session_start: min_log_time,
            verified_for_pid: false,
            read_buffer: Vec::with_capacity(4096),
        }
    }

    fn new_for_session(min_log_time: SystemTime, session_start: SystemTime, target_pid: Option<u32>) -> Self {
        Self {
            current_file_path: None,
            file_offset: 0,
            min_log_time,
            target_pid,
            session_start,
            verified_for_pid: false,
            read_buffer: Vec::with_capacity(4096),
        }
    }

    /// Parses UTC creation time from standard Roblox log filename:
    /// e.g. "0.741.0.7411058_20261006T034100Z_Player_86AA1_last.log"
    fn parse_roblox_log_filename_time(path: &Path) -> Option<SystemTime> {
        let name = path.file_name()?.to_str()?;
        let idx = name.find('_')?;
        let rem = &name[idx + 1..];
        let end_idx = rem.find('_')?;
        let ts_str = &rem[..end_idx];
        if ts_str.len() == 16 && ts_str.ends_with('Z') {
            let year: i32 = ts_str[0..4].parse().ok()?;
            let month: u32 = ts_str[4..6].parse().ok()?;
            let day: u32 = ts_str[6..8].parse().ok()?;
            let hour: u32 = ts_str[9..11].parse().ok()?;
            let min: u32 = ts_str[11..13].parse().ok()?;
            let sec: u32 = ts_str[13..15].parse().ok()?;

            chrono::NaiveDate::from_ymd_opt(year, month, day)?
                .and_hms_opt(hour, min, sec)?
                .and_utc()
                .try_into()
                .ok()
        } else {
            None
        }
    }

    /// Helper to extract hexadecimal thread ID from early Roblox log header lines (e.g. line 2: <ts>,<uptime>,<hex_tid>,...)
    fn extract_log_thread_id(path: &Path) -> Option<u32> {
        let file = File::open(path).ok()?;
        let mut buf = [0u8; 512];
        let mut file = file;
        let n = file.read(&mut buf).ok()?;
        let text = std::str::from_utf8(&buf[..n]).ok()?;
        for line in text.lines().take(4) {
            let parts: Vec<&str> = line.split(',').collect();
            if parts.len() >= 4 {
                let hex_tid = parts[2].trim();
                if let Ok(tid) = u32::from_str_radix(hex_tid, 16) {
                    if tid > 0 {
                        return Some(tid);
                    }
                }
            }
        }
        None
    }

    fn is_verified_for_pid(&self) -> bool {
        self.target_pid.is_none() || self.verified_for_pid
    }

    fn log_contains_exit_marker(path: &Path) -> bool {
        let Ok(mut file) = File::open(path) else {
            return false;
        };
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        const TAIL_WINDOW: u64 = 16 * 1024;
        if len > TAIL_WINDOW {
            let _ = file.seek(SeekFrom::Start(len - TAIL_WINDOW));
        }
        let mut buf = Vec::new();
        if file.read_to_end(&mut buf).is_err() {
            return false;
        }
        let text = String::from_utf8_lossy(&buf);
        text.contains("[FLog::SingleSurfaceApp] shutDown:")
            || text.contains("[FLog::Systray] Successfully launched new process in systray mode")
            || text.contains("Vulkan: destroying window frame buffer")
            || text.contains("Platform handler was destroyed")
    }

    fn find_latest_log(&mut self) -> Option<PathBuf> {
        let logs_dir = Paths::roblox_logs_dir();
        let target_threads = if let Some(target_pid) = self.target_pid {
            DiscordRpc::get_process_threads(target_pid)
        } else {
            std::collections::HashSet::new()
        };
        self.find_latest_log_in_dir(&logs_dir, &target_threads, SystemTime::now(), true)
    }

    fn find_latest_log_in_dir(
        &mut self,
        logs_dir: &Path,
        target_threads: &std::collections::HashSet<u32>,
        now: SystemTime,
        check_claims: bool,
    ) -> Option<PathBuf> {
        // Fast path: Keep tailing once the PID's own log is verified and present.
        // An unverified fallback must never lock out a later exact TID match.
        if self.is_verified_for_pid() {
            if let Some(ref path) = self.current_file_path {
                if path.exists() {
                    return Some(path.clone());
                }
            }
        }

        if !logs_dir.exists() {
            return None;
        }

        let mut exact_match = None;
        let mut best_candidate = None;
        let mut min_diff = Duration::MAX;
        let mut latest = None;
        let mut latest_time = SystemTime::UNIX_EPOCH;

        // While booting (first 4s), require an exact TID match when tracking a specific PID
        // so logs from an earlier closed session never hijack the startup monitor.
        let process_age = now.duration_since(self.session_start).unwrap_or_default();
        let allow_unverified_fallback =
            self.target_pid.is_none() || process_age >= Duration::from_secs(4);
        let fallback_min_time = self
            .session_start
            .checked_sub(Duration::from_secs(2))
            .unwrap_or(self.session_start);

        if let Ok(entries) = fs::read_dir(logs_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");

                // 1. Must be a player log file, ignoring crash handlers
                if !file_name.ends_with(".log")
                    || file_name.contains("CrashHandler")
                    || !file_name.contains("Player")
                {
                    continue;
                }

                // Quick metadata/filename check first: skip files older than session window!
                let created = entry.metadata().and_then(|m| m.created()).unwrap_or(SystemTime::UNIX_EPOCH);
                let parsed_time = Self::parse_roblox_log_filename_time(&path);
                let log_origin_time = parsed_time.unwrap_or(created);

                if log_origin_time < self.min_log_time {
                    continue;
                }

                // Exclude any log file already claimed by another active PID
                if check_claims {
                    if let Some(target_pid) = self.target_pid {
                        if crate::launcher::server_tracker::ActiveServerState::is_log_file_claimed(
                            file_name,
                            target_pid,
                        ) {
                            continue;
                        }
                    }
                }

                // Check exact thread ID match against target PID using pre-collected threads
                if !target_threads.is_empty() {
                    if let Some(tid) = Self::extract_log_thread_id(&path) {
                        if target_threads.contains(&tid) {
                            exact_match = Some((path.clone(), file_name.to_string()));
                            break;
                        }
                    }
                }

                if self.target_pid.is_some() {
                    if allow_unverified_fallback
                        && log_origin_time >= fallback_min_time
                        && (created == SystemTime::UNIX_EPOCH || created >= fallback_min_time)
                    {
                        let already_attached = self.current_file_path.as_ref() == Some(&path);
                        if already_attached || !Self::log_contains_exit_marker(&path) {
                            let diff = if log_origin_time >= self.session_start {
                                log_origin_time
                                    .duration_since(self.session_start)
                                    .unwrap_or_default()
                            } else {
                                self.session_start
                                    .duration_since(log_origin_time)
                                    .unwrap_or_default()
                            };
                            if diff < min_diff {
                                min_diff = diff;
                                best_candidate = Some((path.clone(), file_name.to_string()));
                            }
                        }
                    }
                } else if log_origin_time > latest_time {
                    latest_time = log_origin_time;
                    latest = Some((path.clone(), file_name.to_string()));
                }
            }
        }

        if let Some((exact_path, exact_name)) = exact_match {
            self.verified_for_pid = true;
            if self.current_file_path.as_ref() != Some(&exact_path) {
                self.current_file_path = Some(exact_path.clone());
                self.file_offset = 0;
            }
            if check_claims {
                if let Some(target_pid) = self.target_pid {
                    crate::launcher::server_tracker::ActiveServerState::claim_log_file(
                        target_pid,
                        &exact_name,
                    );
                }
            }
            return Some(exact_path);
        }

        let selected = if self.target_pid.is_some() {
            best_candidate
        } else {
            latest
        };

        if let Some((ref sel_path, _)) = selected {
            self.verified_for_pid = self.target_pid.is_none();
            if self.current_file_path.as_ref() != Some(sel_path) {
                self.current_file_path = Some(sel_path.clone());
                self.file_offset = 0;
            }
            Some(sel_path.clone())
        } else if self.is_verified_for_pid() {
            if let Some(ref path) = self.current_file_path {
                if path.exists() {
                    Some(path.clone())
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    }

    fn read_new_lines(&mut self) -> Option<Vec<String>> {
        let latest = self.find_latest_log()?;

        if self.current_file_path.as_ref() != Some(&latest) {
            self.current_file_path = Some(latest.clone());
            self.file_offset = 0;
        }

        let mut file = File::open(&latest).ok()?;
        if let Ok(meta) = file.metadata() {
            if meta.len() <= self.file_offset {
                return None;
            }
        }
        file.seek(SeekFrom::Start(self.file_offset)).ok()?;

        self.read_buffer.clear();
        file.read_to_end(&mut self.read_buffer).ok()?;

        if self.read_buffer.is_empty() {
            return None;
        }

        // Only advance file_offset up to the last newline to prevent splitting incomplete lines
        let valid_len = if let Some(last_nl) = self.read_buffer.iter().rposition(|&b| b == b'\n') {
            last_nl + 1
        } else {
            return None;
        };

        self.file_offset += valid_len as u64;

        let content = String::from_utf8_lossy(&self.read_buffer[..valid_len]);
        let lines: Vec<String> = content.lines().map(|s| s.to_string()).collect();
        if lines.is_empty() {
            None
        } else {
            Some(lines)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_non_blocking_discord_pipe_check() {
        let start = Instant::now();
        let _ = DiscordRpc::is_discord_pipe_available();
        let elapsed = start.elapsed();
        // Zero UI stutter: must complete in under 50ms on calling thread
        assert!(elapsed < Duration::from_millis(50), "Async pipe check should not block");
    }

    #[test]
    fn test_probe_discord_pipe_sync_does_not_panic() {
        let _ = DiscordRpc::probe_discord_pipe_sync();
    }

    #[test]
    fn test_is_discord_process_running_does_not_panic() {
        let _ = DiscordRpc::is_discord_process_running();
    }

    #[test]
    fn test_swapchain_recovery_tracker_handles_out_of_date_and_restore() {
        let t0 = Instant::now();
        let mut tracker = SwapchainRecoveryTracker::default();

        // 1. Vulkan swapchain detected + minimize -> restore transitions trigger settle then recovery
        tracker.observe_log_line("[FLog::Graphics] Vulkan: swapchain images 2 present mode 0 size 800x599");
        assert!(!tracker.evaluate_tick(Some(true), false, t0));
        assert!(!tracker.evaluate_tick(Some(false), false, t0 + Duration::from_millis(50)));
        assert!(tracker.evaluate_tick(Some(false), false, t0 + Duration::from_millis(400)));

        // 2. Cooldown blocks immediate re-trigger on VK_ERROR_OUT_OF_DATE_KHR until 2s elapse
        tracker.observe_log_line("[FLog::Error] vkAcquireNextImageKHR returned -1000001004 (VK_ERROR_OUT_OF_DATE_KHR)");
        assert!(!tracker.evaluate_tick(Some(false), true, t0 + Duration::from_millis(1000)));
        assert!(tracker.evaluate_tick(Some(false), true, t0 + Duration::from_millis(2500)));

        // 3. Never recover while window remains minimized or absent
        tracker.observe_log_line("[FLog::Error] VK_ERROR_SURFACE_LOST_KHR");
        assert!(!tracker.evaluate_tick(Some(true), true, t0 + Duration::from_secs(6)));
        assert!(!tracker.evaluate_tick(None, true, t0 + Duration::from_secs(6)));
    }

    #[test]
    fn test_client_exit_tracker_detects_closed_window_and_systray_exit() {
        let t0 = Instant::now();
        let mut tracker = ClientExitTracker::default();

        // While Roblox window is visible (or minimized), never force terminate
        assert_eq!(tracker.tick(true, t0), ClientExitAction::None);
        assert!(!tracker.should_suppress_handoff());

        // Leaving a game back to Universal App menu must NOT suppress handoff or terminate
        tracker.observe_log_line("[FLog::SingleSurfaceApp] leaveUGCGameInternal");
        assert!(!tracker.should_suppress_handoff());
        assert_eq!(
            tracker.tick(true, t0 + Duration::from_secs(5)),
            ClientExitAction::None
        );

        // User clicks top-right X -> Roblox spawns systray process and begins shutdown
        tracker.observe_log_line(
            "2026-11-15T00:42:40.940Z,89.940437,6b8c,6,Info [FLog::Systray] Successfully launched new process in systray mode",
        );
        tracker.observe_log_line(
            "2026-11-15T00:42:41.003Z,90.003105,6b8c,6 [FLog::SingleSurfaceApp] shutDown: (stage:UGCGame).",
        );
        assert!(tracker.should_suppress_handoff());

        // First moment window closes: immediately sweep systray siblings, hold brief grace on main PID
        assert_eq!(
            tracker.tick(false, t0 + Duration::from_secs(6)),
            ClientExitAction::CleanSystraySiblingsOnly
        );
        // After >= 900ms windowless post-shutdown: terminate lingering holdover process
        assert_eq!(
            tracker.tick(false, t0 + Duration::from_secs(7)),
            ClientExitAction::ForceTerminateClosedClient
        );

        // Fallback without shutdown log lines: window vanished continuously >= 2500ms after being visible
        let mut no_log_tracker = ClientExitTracker::default();
        assert_eq!(no_log_tracker.tick(true, t0), ClientExitAction::None);
        assert_eq!(
            no_log_tracker.tick(false, t0 + Duration::from_millis(500)),
            ClientExitAction::None
        );
        assert_eq!(
            no_log_tracker.tick(false, t0 + Duration::from_millis(3100)),
            ClientExitAction::ForceTerminateClosedClient
        );

        // Pre-window without verified shutdown markers must never force-terminate a booting client
        let mut pre_window_tracker = ClientExitTracker::default();
        assert_eq!(pre_window_tracker.tick(false, t0), ClientExitAction::None);
        assert_eq!(
            pre_window_tracker.tick(false, t0 + Duration::from_secs(5)),
            ClientExitAction::None
        );
    }

    #[test]
    fn test_log_tailer_skips_previous_closed_session_log_until_exact_tid_appears() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_log_tailer_race_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let session_start = chrono::NaiveDate::from_ymd_opt(2026, 11, 15)
            .unwrap()
            .and_hms_opt(18, 34, 28)
            .unwrap()
            .and_utc()
            .into();
        let min_log_time = session_start - Duration::from_secs(30);

        // Previous session closed 10s before this session started and wrote shutDown/systray lines
        let old_log = temp_dir.join("0.745.0.7450000_20261115T183418Z_Player_OLD01_last.log");
        fs::write(
            &old_log,
            "2026-11-15T18:34:18.100Z,0.100,1111,6 [FLog::Output] old session\n\
             2026-11-15T18:34:25.200Z,7.200,1111,6 [FLog::Systray] Successfully launched new process in systray mode\n\
             2026-11-15T18:34:25.250Z,7.250,1111,6 [FLog::SingleSurfaceApp] shutDown: (stage:UGCGame).\n",
        )
        .unwrap();

        let mut tailer = LogTailer::new_for_session(min_log_time, session_start, Some(99999));
        let mut new_threads = std::collections::HashSet::new();
        new_threads.insert(0x6b8c);

        // During the initial 0..2s boot window (before new PID writes its log), old closed log MUST NOT match
        assert_eq!(
            tailer.find_latest_log_in_dir(
                &temp_dir,
                &new_threads,
                session_start + Duration::from_millis(500),
                false,
            ),
            None
        );
        assert!(!tailer.is_verified_for_pid());

        // Even past 4s fallback threshold, an exited log older than session_start - 2s must be skipped
        assert_eq!(
            tailer.find_latest_log_in_dir(
                &temp_dir,
                &new_threads,
                session_start + Duration::from_secs(5),
                false,
            ),
            None
        );

        // Once the newly spawned Roblox process creates its own log at +2s with matching TID, attach & verify immediately
        let new_log = temp_dir.join("0.745.0.7450000_20261115T183430Z_Player_NEW01_last.log");
        fs::write(
            &new_log,
            "2026-11-15T18:34:30.106Z,0.010,6b8c,6,Info [FLog::RobloxStarter] Starting module: Logging\n",
        )
        .unwrap();

        let matched = tailer.find_latest_log_in_dir(
            &temp_dir,
            &new_threads,
            session_start + Duration::from_secs(2),
            false,
        );
        assert_eq!(matched.as_ref(), Some(&new_log));
        assert!(tailer.is_verified_for_pid());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_m6_discord_privacy_and_studio_payload_builders() {
        let mut cfg = AppConfig::default();

        // 1. Default Player payload shows Place / Experience name and View Place button
        let p_default = DiscordRpc::build_player_activity_payload(1234, Some(1818), Some("Natural Disaster"), 1000, &cfg);
        let act_default = &p_default["args"]["activity"];
        assert_eq!(act_default["details"], "Playing Natural Disaster");
        assert_eq!(act_default["state"], "In Experience");
        assert_eq!(act_default["buttons"][0]["label"], "View Place");
        assert_eq!(act_default["buttons"][0]["url"], "https://www.roblox.com/games/1818");

        // Fallback when experience name is unresolved
        let p_place = DiscordRpc::build_player_activity_payload(1234, Some(1818), None, 1000, &cfg);
        assert_eq!(p_place["args"]["activity"]["details"], "Playing Roblox (Place 1818)");

        // 2. Hide experience name only -> "Playing Roblox", keeps View Place button
        cfg.discord_hide_experience_name = true;
        cfg.discord_hide_join_button = false;
        let p_hide_name = DiscordRpc::build_player_activity_payload(1234, Some(1818), Some("Secret Game"), 1000, &cfg);
        assert_eq!(p_hide_name["args"]["activity"]["details"], "Playing Roblox");
        assert_eq!(p_hide_name["args"]["activity"]["state"], "In Experience");
        assert!(p_hide_name["args"]["activity"].get("buttons").is_some());

        // 3. Hide join button only -> keeps game name, omits buttons completely
        cfg.discord_hide_experience_name = false;
        cfg.discord_hide_join_button = true;
        let p_hide_btn = DiscordRpc::build_player_activity_payload(1234, Some(1818), Some("Public Game"), 1000, &cfg);
        assert_eq!(p_hide_btn["args"]["activity"]["details"], "Playing Public Game");
        assert!(p_hide_btn["args"]["activity"].get("buttons").is_none());

        // 4. Both privacy toggles on -> "Playing Roblox" + no buttons
        cfg.discord_hide_experience_name = true;
        cfg.discord_hide_join_button = true;
        let p_both = DiscordRpc::build_player_activity_payload(1234, Some(1818), Some("Secret"), 1000, &cfg);
        assert_eq!(p_both["args"]["activity"]["details"], "Playing Roblox");
        assert!(p_both["args"]["activity"].get("buttons").is_none());

        // 5. Studio detail fallback, custom detail, and 128-char UTF-8 safe capping
        cfg.discord_studio_detail = "   ".to_string();
        assert_eq!(DiscordRpc::effective_studio_detail(&cfg), "Editing in Roblox Studio");
        cfg.discord_studio_detail = "Building Arena v2".to_string();
        let studio_payload = DiscordRpc::build_studio_activity_payload(5678, 2000, &cfg);
        assert_eq!(studio_payload["args"]["activity"]["details"], "Building Arena v2");
        assert_eq!(studio_payload["args"]["activity"]["state"], "Roblox Studio");
        assert!(studio_payload["args"]["activity"].get("buttons").is_none());

        cfg.discord_studio_detail = "Editing \u{1F680} ".repeat(50);
        let capped = DiscordRpc::effective_studio_detail(&cfg);
        assert!(capped.chars().count() <= 128);

        // 6. Read-only Studio monitor exits cleanly on invalid/non-running PID 0
        DiscordRpc::run_studio_process_monitor(0, None, &cfg);
    }
}
