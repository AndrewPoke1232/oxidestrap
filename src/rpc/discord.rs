use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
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

    fn tick_with_window_state(
        &mut self,
        pid: u32,
        configured_vulkan: bool,
        window_minimized: Option<bool>,
    ) {
        if !configured_vulkan && !self.vulkan_active {
            return;
        }
        if self.evaluate_tick(window_minimized, configured_vulkan, Instant::now()) {
            let _ = crate::launcher::process::recover_window_swapchain_resize_nudge(pid);
        }
    }

    fn has_pending_recovery(&self) -> bool {
        self.pending_immediate || self.restore_settle_at.is_some()
    }

    fn tick_for_pid(&mut self, pid: u32, configured_vulkan: bool) {
        if !configured_vulkan && !self.vulkan_active {
            return;
        }
        let win_min = crate::launcher::process::is_window_minimized_for_pid(pid);
        self.tick_with_window_state(pid, configured_vulkan, win_min);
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

const PING_UNSET: u32 = u32::MAX;

struct PingRequest {
    pid: Option<u32>,
    server_ip: String,
    session_gen: u64,
}

/// Single persistent parked ICMP ping worker thread for a `--watch` monitor loop,
/// replacing per-3.5s `thread::spawn` churn (~1,028 threads/hr) and maximizing
/// thread-local `IcmpCreateFile` handle reuse while skipping unchanged `active_server.json` I/O.
struct PersistentPingWorker {
    tx: Option<mpsc::SyncSender<PingRequest>>,
    handle: Option<thread::JoinHandle<()>>,
    session_gen: Arc<AtomicU64>,
    last_published_ping: Arc<AtomicU32>,
}

impl PersistentPingWorker {
    fn new() -> Self {
        Self {
            tx: None,
            handle: None,
            session_gen: Arc::new(AtomicU64::new(0)),
            last_published_ping: Arc::new(AtomicU32::new(PING_UNSET)),
        }
    }

    fn reset_session(&self) {
        self.session_gen.fetch_add(1, Ordering::AcqRel);
        self.last_published_ping.store(PING_UNSET, Ordering::Release);
    }

    fn has_published_ping(&self) -> bool {
        self.last_published_ping.load(Ordering::Acquire) != PING_UNSET
    }

    fn record_external_publish_handle(&self) -> (Arc<AtomicU64>, u64, Arc<AtomicU32>) {
        (
            Arc::clone(&self.session_gen),
            self.session_gen.load(Ordering::Acquire),
            Arc::clone(&self.last_published_ping),
        )
    }

    fn publish_ping_if_changed(&self, pid: Option<u32>, ping_ms: u32) -> bool {
        let mut prev_opt = match self.last_published_ping.load(Ordering::Acquire) {
            PING_UNSET => None,
            v => Some(v),
        };
        let published = crate::launcher::server_tracker::ActiveServerState::update_ping_if_changed(
            pid,
            ping_ms,
            &mut prev_opt,
        );
        if published {
            self.last_published_ping.store(ping_ms, Ordering::Release);
        }
        published
    }

    fn request_ping(&mut self, pid: Option<u32>, server_ip: &str) {
        if self.tx.is_none() {
            let (tx, rx) = mpsc::sync_channel::<PingRequest>(1);
            let session_gen = Arc::clone(&self.session_gen);
            let last_published = Arc::clone(&self.last_published_ping);
            if let Ok(handle) = thread::Builder::new()
                .name("oxidestrap-ping-worker".to_string())
                .spawn(move || {
                    crate::launcher::process::set_current_thread_eco_qos(true);
                    while let Ok(req) = rx.recv() {
                        if session_gen.load(Ordering::Acquire) != req.session_gen {
                            continue;
                        }
                        if let Some(rtt) =
                            crate::launcher::server_tracker::ServerTracker::measure_ping(
                                &req.server_ip,
                            )
                        {
                            if session_gen.load(Ordering::Acquire) == req.session_gen {
                                let mut prev_opt = match last_published.load(Ordering::Acquire) {
                                    PING_UNSET => None,
                                    v => Some(v),
                                };
                                if crate::launcher::server_tracker::ActiveServerState::update_ping_if_changed(
                                    req.pid,
                                    rtt,
                                    &mut prev_opt,
                                ) {
                                    last_published.store(rtt, Ordering::Release);
                                }
                            }
                        }
                    }
                })
            {
                self.tx = Some(tx);
                self.handle = Some(handle);
            }
        }
        if let Some(ref tx) = self.tx {
            let _ = tx.try_send(PingRequest {
                pid,
                server_ip: server_ip.to_string(),
                session_gen: self.session_gen.load(Ordering::Acquire),
            });
        }
    }
}

impl Drop for PersistentPingWorker {
    fn drop(&mut self) {
        self.session_gen.fetch_add(1, Ordering::AcqRel);
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

const MAX_DISCORD_IPC_FRAME_BYTES: usize = 64 * 1024;

enum DiscordRpcCmd {
    Update {
        client_id: String,
        payload_json: String,
        pid: u32,
    },
    Clear {
        pid: u32,
    },
    Shutdown {
        clear_pid: Option<u32>,
    },
}

/// Dedicated lightweight background Discord IPC worker fed via `sync_channel(1)` + `try_send`
/// with latest-state-wins overwrite semantics so a frozen or stalled Discord named pipe can
/// NEVER block `--watch` loops.
struct DiscordRpcWorker {
    latest: Arc<Mutex<Option<DiscordRpcCmd>>>,
    notify_tx: Option<mpsc::SyncSender<()>>,
    done: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl DiscordRpcWorker {
    fn new() -> Self {
        Self {
            latest: Arc::new(Mutex::new(None)),
            notify_tx: None,
            done: Arc::new(AtomicBool::new(false)),
            handle: None,
        }
    }

    fn ensure_started(&mut self) {
        if self.notify_tx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel::<()>(1);
        let latest_arc = Arc::clone(&self.latest);
        let done_arc = Arc::clone(&self.done);
        done_arc.store(false, Ordering::Release);
        if let Ok(handle) = thread::Builder::new()
            .name("oxidestrap-discord-rpc".to_string())
            .stack_size(128 * 1024)
            .spawn(move || {
                crate::launcher::process::set_current_thread_eco_qos(true);
                let mut pipe: Option<File> = None;
                let mut connected_client_id: Option<String> = None;
                let mut last_reconnect: Option<Instant> = None;
                let mut desired: Option<(String, String, u32)> = None;
                let mut need_send = false;

                loop {
                    let cmd = latest_arc.lock().ok().and_then(|mut g| g.take());
                    match cmd {
                        Some(DiscordRpcCmd::Shutdown { clear_pid }) => {
                            if let (Some(pid), Some(ref mut p)) = (clear_pid, pipe.as_mut()) {
                                DiscordRpc::clear_activity(p, pid);
                            }
                            break;
                        }
                        Some(DiscordRpcCmd::Clear { pid }) => {
                            desired = None;
                            need_send = false;
                            if let Some(ref mut p) = pipe {
                                DiscordRpc::clear_activity(p, pid);
                            }
                            pipe = None;
                            connected_client_id = None;
                            last_reconnect = None;
                        }
                        Some(DiscordRpcCmd::Update {
                            client_id,
                            payload_json,
                            pid,
                        }) => {
                            let client_changed =
                                connected_client_id.as_deref() != Some(client_id.as_str());
                            if client_changed && pipe.is_some() {
                                if let Some(ref mut p) = pipe {
                                    DiscordRpc::clear_activity(p, pid);
                                }
                                pipe = None;
                                connected_client_id = None;
                                last_reconnect = None;
                            }
                            desired = Some((client_id, payload_json, pid));
                            need_send = true;
                        }
                        None => {}
                    }

                    if let Some((ref cid, ref payload, _pid)) = desired {
                        if pipe.is_none()
                            && last_reconnect
                                .map_or(true, |t| t.elapsed() >= Duration::from_secs(10))
                        {
                            last_reconnect = Some(Instant::now());
                            if let Some(p) = DiscordRpc::connect_and_handshake(cid) {
                                pipe = Some(p);
                                connected_client_id = Some(cid.clone());
                                need_send = true;
                            }
                        }
                        if need_send {
                            if let Some(ref mut p) = pipe {
                                if DiscordRpc::write_frame(p, 1, payload).is_err() {
                                    pipe = None;
                                    connected_client_id = None;
                                } else {
                                    need_send = false;
                                }
                            }
                        }
                    }

                    match rx.recv_timeout(Duration::from_secs(10)) {
                        Ok(()) => continue,
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            if let Some(DiscordRpcCmd::Shutdown { clear_pid }) =
                                latest_arc.lock().ok().and_then(|mut g| g.take())
                            {
                                if let (Some(pid), Some(ref mut p)) = (clear_pid, pipe.as_mut()) {
                                    DiscordRpc::clear_activity(p, pid);
                                }
                            }
                            break;
                        }
                    }
                }
                done_arc.store(true, Ordering::Release);
            })
        {
            self.notify_tx = Some(tx);
            self.handle = Some(handle);
        }
    }

    fn update_activity(&mut self, client_id: &str, payload_json: String, pid: u32) {
        self.ensure_started();
        if let Ok(mut guard) = self.latest.lock() {
            *guard = Some(DiscordRpcCmd::Update {
                client_id: client_id.to_string(),
                payload_json,
                pid,
            });
        }
        if let Some(ref tx) = self.notify_tx {
            let _ = tx.try_send(());
        }
    }

    fn clear_activity(&mut self, pid: u32) {
        if self.notify_tx.is_none() {
            return;
        }
        if let Ok(mut guard) = self.latest.lock() {
            *guard = Some(DiscordRpcCmd::Clear { pid });
        }
        if let Some(ref tx) = self.notify_tx {
            let _ = tx.try_send(());
        }
    }

    /// Signals shutdown (optionally clearing activity) and waits at most 200ms so a healthy
    /// Discord receives the CLEAR frame while a hung Discord pipe never blocks `--watch` exit.
    fn shutdown(&mut self, clear_pid: Option<u32>) {
        if let Some(tx) = self.notify_tx.take() {
            if let Ok(mut guard) = self.latest.lock() {
                *guard = Some(DiscordRpcCmd::Shutdown { clear_pid });
            }
            let _ = tx.try_send(());
            drop(tx);
            let deadline = Instant::now() + Duration::from_millis(200);
            while !self.done.load(Ordering::Acquire) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            if self.done.load(Ordering::Acquire) {
                if let Some(handle) = self.handle.take() {
                    let _ = handle.join();
                }
            } else {
                // Worker is stuck inside a frozen Discord pipe syscall; detach so process exits cleanly.
                let _ = self.handle.take();
            }
        }
    }
}

impl Drop for DiscordRpcWorker {
    fn drop(&mut self) {
        self.shutdown(None);
    }
}

/// Evaluates whether a log line updates or clears batch connection state, distinguishing
/// hard session-exit lines from per-socket soft disconnects so teleports never wipe `InGame`.
/// Returns `Some(job_id)` when this line yielded a new JobId (after clearing any prior join's JobId).
fn apply_batch_connection_line(
    line: &str,
    active_ip: Option<&str>,
    batch_ip: &mut Option<String>,
    last_join_job_id: &mut Option<String>,
    has_join_in_batch: &mut bool,
    has_explicit_new_join: &mut bool,
    has_leave_in_batch: &mut bool,
) -> Option<String> {
    use crate::launcher::server_tracker::ServerTracker;

    if ServerTracker::is_join_attempt_event(line) {
        *batch_ip = None;
        *has_leave_in_batch = false;
        *has_join_in_batch = true;
        if line.contains("! Joining game")
            || line.contains("launchUGCGame")
            || line.contains("doTeleport")
        {
            *last_join_job_id = None;
            *has_explicit_new_join = true;
        }
    }
    let extracted_job_id = ServerTracker::extract_job_id(line);
    if let Some(ref jid) = extracted_job_id {
        *last_join_job_id = Some(jid.clone());
    }
    if ServerTracker::is_hard_leave_event(line) {
        *batch_ip = None;
        *last_join_job_id = None;
        *has_join_in_batch = false;
        *has_leave_in_batch = true;
    } else if ServerTracker::is_soft_disconnect_event(line) {
        // Soft per-socket disconnects (e.g. Closing connection / Connection lost /
        // Disconnection Notification / Stopped ping thread) must NEVER clear a batch_ip
        // established earlier in the same batch or an active InGame server on a different IP.
        if batch_ip.is_none() && active_ip.is_some() {
            if let Some(disc_ip) = ServerTracker::extract_disconnect_ip(line) {
                if active_ip != Some(disc_ip.as_str()) {
                    return extracted_job_id;
                }
            }
            // Per-socket soft disconnect without a hard session-exit line: preserve InGame until
            // Roblox emits an explicit hard leave (leaveUGCGameInternal / returnToLuaApp / LuaApp).
        }
    } else if let Some(server_ip) = ServerTracker::extract_server_ip(line) {
        *batch_ip = Some(server_ip);
        *has_leave_in_batch = false;
    }
    extracted_job_id
}

/// Computes the `WaitForSingleObject` timeout for the Player `--watch` loop:
/// stays at 150 ms during boot, menu/connecting, window-close tracking, or pending Vulkan recovery,
/// and relaxes to 350 ms once joined in-game and stable (process exit always wakes at 0 ms).
fn compute_player_wait_ms(
    monitor_elapsed: Duration,
    in_game_joined: bool,
    has_visible_window: bool,
    exiting_or_shutdown: bool,
    pending_swapchain_recovery: bool,
) -> u32 {
    if monitor_elapsed >= Duration::from_secs(15)
        && in_game_joined
        && has_visible_window
        && !exiting_or_shutdown
        && !pending_swapchain_recovery
    {
        350
    } else {
        150
    }
}

fn crash_capture_flush_delay(exit_code: Option<u32>) -> Duration {
    match exit_code {
        Some(c) if crate::launcher::crash_reports::decode_windows_exit_code(c).2 => {
            Duration::from_millis(120)
        }
        Some(0) => Duration::from_millis(150),
        _ => Duration::from_millis(400),
    }
}

enum PendingCrashNotify {
    AutoSend {
        title: &'static str,
        crash_reason: String,
        exit_code_hex: String,
        rx: mpsc::Receiver<Result<crate::launcher::crash_reports::CrashSubmitReceipt, String>>,
    },
    ManualOnly {
        title: &'static str,
        crash_reason: String,
        exit_code_hex: String,
    },
}

impl PendingCrashNotify {
    fn start(
        title: &'static str,
        report: crate::launcher::crash_reports::CrashReport,
        auto_send: bool,
    ) -> Self {
        let crash_reason = report.crash_reason.clone();
        let exit_code_hex = report.exit_code_hex.clone();
        if auto_send {
            let (tx, rx) = mpsc::sync_channel(1);
            let mut report_for_upload = report;
            let _ = thread::Builder::new()
                .name("oxidestrap-crash-autosend".to_string())
                .spawn(move || {
                    let res = crate::launcher::crash_reports::CrashReportManager::submit_report_to_developers(
                        &mut report_for_upload,
                    );
                    let _ = tx.send(res);
                });
            Self::AutoSend {
                title,
                crash_reason,
                exit_code_hex,
                rx,
            }
        } else {
            Self::ManualOnly {
                title,
                crash_reason,
                exit_code_hex,
            }
        }
    }

    fn finish_and_notify(self) {
        let (title, crash_reason, exit_code_hex, suffix) = match self {
            Self::AutoSend {
                title,
                crash_reason,
                exit_code_hex,
                rx,
            } => {
                let suffix = match rx.recv_timeout(Duration::from_secs(8)) {
                    Ok(Ok(receipt)) => format!(" (Auto-sent to developers: {})", receipt.report_id),
                    Ok(Err(_)) | Err(_) => " (Saved locally & queued for auto-retry)".to_string(),
                };
                (title, crash_reason, exit_code_hex, suffix)
            }
            Self::ManualOnly {
                title,
                crash_reason,
                exit_code_hex,
            } => (
                title,
                crash_reason,
                exit_code_hex,
                " (Open OxideStrap to click Send Report to Developers)".to_string(),
            ),
        };
        let msg = format!("{} ({}){}", crash_reason, exit_code_hex, suffix);
        crate::launcher::notification::OsNotifier::send_notification_sync(
            title,
            &msg,
            true,
            true,
        );
    }
}

pub struct DiscordRpc;

impl DiscordRpc {
    pub const DEFAULT_CLIENT_ID: &'static str = "1005469189907173486";

    fn read_config_file_meta() -> Option<(SystemTime, u64)> {
        let meta = fs::metadata(Paths::config_file()).ok()?;
        let modified = meta.modified().ok()?;
        Some((modified, meta.len()))
    }

    fn should_run_startup_version_check(last_version_check_secs: u64, now_secs: u64) -> bool {
        now_secs.saturating_sub(last_version_check_secs) >= 600
    }

    const STARTUP_BURST_MAX_DURATION: Duration = Duration::from_secs(6);

    fn should_activate_startup_burst(
        safe_mode: bool,
        high_priority_process: bool,
        logical_threads: usize,
    ) -> bool {
        !safe_mode
            && high_priority_process
            && logical_threads >= crate::launcher::fast_launch::STARTUP_PRIORITY_BURST_MIN_THREADS
    }

    fn should_step_down_startup_burst(elapsed: Duration, has_visible_window: bool) -> bool {
        elapsed >= Self::STARTUP_BURST_MAX_DURATION || has_visible_window
    }

    #[allow(clippy::too_many_arguments)]
    fn guard_fps_and_power_qos(
        live_cfg: &AppConfig,
        last_config_mtime: Option<(SystemTime, u64)>,
        last_synced_fps: &mut Option<u32>,
        last_synced_config_mtime: &mut Option<(SystemTime, u64)>,
        primary_pid: Option<u32>,
        is_studio: bool,
        configured_vulkan: &mut bool,
        allow_full_discovery: bool,
        preserve_startup_burst: bool,
    ) {
        *configured_vulkan = live_cfg.rendering_api == crate::config::RenderingApi::Vulkan;
        let needs_fps_or_gpu_sync = *last_synced_fps != Some(live_cfg.target_fps)
            || *last_synced_config_mtime != last_config_mtime;
        if needs_fps_or_gpu_sync {
            // NEVER rewrite GlobalBasicSettings_13*.xml mid-session while Roblox is running;
            // only synchronize GPU driver presentation settings here.
            let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_fps_with_config(
                live_cfg.target_fps,
                live_cfg,
            );
            *last_synced_fps = Some(live_cfg.target_fps);
            *last_synced_config_mtime = last_config_mtime;
        }
        if preserve_startup_burst {
            if let Some(pid) = primary_pid {
                let _ = crate::launcher::process::apply_lossless_process_qos_with_burst(
                    pid,
                    live_cfg,
                    true,
                );
                return;
            }
        }
        crate::launcher::process::maintain_lossless_qos_fast(
            primary_pid,
            is_studio,
            allow_full_discovery,
            live_cfg,
        );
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
            .arg(start_time.to_string())
            .arg("--player");
        if safe_mode {
            cmd.arg("--safe-mode");
        }
        cmd.spawn()?;
        Ok(())
    }

    /// Spawns a read-only background worker process to provide Discord Rich Presence and crash
    /// capture for Roblox Studio. Never terminates Studio or touches Player session/orphan state.
    pub fn spawn_studio_background_watcher(studio_pid: u32) -> std::io::Result<()> {
        Self::spawn_studio_background_watcher_with_mode(studio_pid, false)
    }

    pub fn spawn_studio_background_watcher_with_mode(
        studio_pid: u32,
        safe_mode: bool,
    ) -> std::io::Result<()> {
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
        if safe_mode {
            cmd.arg("--safe-mode");
        }
        cmd.spawn()?;
        Ok(())
    }

    /// Returns the Discord-safe Studio activity `details` string, defaulting to
    /// `"Editing in Roblox Studio"` when `config.discord_studio_detail` is shorter than 2 chars.
    pub fn effective_studio_detail(config: &AppConfig) -> String {
        let trimmed = config.discord_studio_detail.trim();
        if trimmed.chars().count() < 2 {
            "Editing in Roblox Studio".to_string()
        } else {
            trimmed.chars().take(128).collect()
        }
    }

    fn effective_client_id(config: &AppConfig) -> &str {
        let trimmed = config.discord_client_id.trim();
        if trimmed.is_empty() {
            Self::DEFAULT_CLIENT_ID
        } else {
            trimmed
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
        async_ready: &Arc<AtomicBool>,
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
            let ready = Arc::clone(async_ready);
            thread::spawn(move || {
                if let Some(name) = crate::launcher::server_tracker::ServerTracker::resolve_game_name(pid) {
                    if let Ok(mut guard) = slot.lock() {
                        *guard = Some((pid, name));
                    }
                    ready.store(true, Ordering::Release);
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
            crate::launcher::process::set_current_thread_eco_qos(true);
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

            let session_start = if let Some(pid) = child_pid {
                Self::get_process_creation_time(pid).unwrap_or_else(SystemTime::now)
            } else {
                SystemTime::now()
            };
            let min_log_time = session_start
                .checked_sub(Duration::from_secs(30))
                .unwrap_or(session_start);

            if let Some(pid) = child_pid {
                crate::launcher::process::apply_lossless_process_qos(pid, &config);
            }
            let timer_sub_ms = config.sub_ms_timer_enabled;
            if config.high_res_timer_enabled {
                crate::launcher::process::enable_high_resolution_timer_with_mode(timer_sub_ms);
            }

            let mut rpc_cfg = config.clone();
            let mut prev_high_priority = rpc_cfg.high_priority_process;
            let mut prev_pin_p_cores = rpc_cfg.pin_p_cores_enabled;
            let mut last_config_mtime = Self::read_config_file_meta();
            let mut last_synced_fps: Option<u32> = Some(rpc_cfg.target_fps);
            let mut last_synced_config_mtime = last_config_mtime;
            let mut last_rpc_cfg_poll = Instant::now();
            let resolved_game_name: Arc<Mutex<Option<(u64, String)>>> = Arc::new(Mutex::new(None));
            let resolved_game_name_ready = Arc::new(AtomicBool::new(false));
            let mut game_name_requested_for: Option<u64> = None;
            let mut cached_exp_key: (Option<u64>, bool) =
                (None, rpc_cfg.discord_hide_experience_name);
            let mut cached_exp_name: Option<String> = None;

            let mut rpc_worker = DiscordRpcWorker::new();
            let mut rpc_active = false;
            let mut last_sent_client_id = Self::effective_client_id(&rpc_cfg).to_string();
            if rpc_cfg.enable_discord_rpc {
                let payload = Self::build_player_activity_payload(
                    child_pid.unwrap_or(0),
                    None,
                    None,
                    start_time,
                    &rpc_cfg,
                );
                rpc_worker.update_activity(
                    &last_sent_client_id,
                    payload.to_string(),
                    child_pid.unwrap_or(0),
                );
                rpc_active = true;
            }

            let mut last_detected_place_id: Option<u64> = None;
            let mut last_join_job_id: Option<String> = None;
            let mut last_notified_server_ip: Option<String> = None;
            let mut last_notified_job_id: Option<String> = None;
            let mut last_ping_poll = Instant::now();
            let mut ping_worker = PersistentPingWorker::new();
            let mut pending_handshake: Vec<(String, f64)> = Vec::new();
            let mut log_reader = LogTailer::new_for_session(min_log_time, session_start, child_pid);
            let mut last_fps_guard = Instant::now();
            let mut last_full_qos_discovery = Instant::now();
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
                        if rpc_cfg.disable_crash_handler {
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
                    Self::guard_fps_and_power_qos(
                        &rpc_cfg,
                        last_config_mtime,
                        &mut last_synced_fps,
                        &mut last_synced_config_mtime,
                        child_pid,
                        false,
                        &mut configured_vulkan,
                        allow_full,
                        false,
                    );
                }

                // Check logs for place ID, server IP, ping, and menu transitions
                let mut latest_ping_in_batch = None;
                let mut latest_handshake_ping_in_batch = None;
                let mut current_batch_ip = None;
                let mut has_join_in_batch = false;
                let mut has_explicit_new_join_in_batch = false;
                let mut has_leave_in_batch = false;
                let mut has_failed_join_in_batch = false;
                let active_ip_snapshot = last_notified_server_ip.clone();
                let saw_log_lines = log_reader.for_each_new_line(|line, _verified| {
                    Self::observe_account_log_line(line, child_pid, &mut last_user_id, &mut last_username);
                    if let Some(hs_rtt) =
                        crate::launcher::server_tracker::ServerTracker::extract_handshake_rtt(
                            line,
                            &mut pending_handshake,
                        )
                    {
                        latest_handshake_ping_in_batch = Some(hs_rtt);
                    }
                    if let Some(plid) = crate::launcher::server_tracker::ServerTracker::extract_place_id(line)
                        .or_else(|| Self::extract_place_id(line))
                    {
                        last_detected_place_id = Some(plid);
                        if let Some(pid) = child_pid {
                            crate::launcher::server_tracker::ActiveServerState::update_session_game_info(pid, None, Some(plid));
                        }
                    }
                    if let Some(ping) = crate::launcher::server_tracker::ServerTracker::extract_ping(line) {
                        latest_ping_in_batch = Some(ping);
                    }
                    if let Some(jid) = apply_batch_connection_line(
                        line,
                        active_ip_snapshot.as_deref(),
                        &mut current_batch_ip,
                        &mut last_join_job_id,
                        &mut has_join_in_batch,
                        &mut has_explicit_new_join_in_batch,
                        &mut has_leave_in_batch,
                    ) {
                        if let Some(pid) = child_pid {
                            crate::launcher::server_tracker::ActiveServerState::update_session_game_info(pid, Some(&jid), None);
                        }
                    }
                    swapchain_tracker.observe_log_line(line);
                    if crate::launcher::server_tracker::ServerTracker::is_failed_join_or_ended_server_line(line) {
                        has_failed_join_in_batch = true;
                    }
                });

                if saw_log_lines {
                    if has_failed_join_in_batch && current_batch_ip.is_none() && last_notified_server_ip.is_none() {
                        let _ = crate::launcher::server_tracker::ServerTracker::prune_ended_server_on_join_failure(
                            last_detected_place_id,
                            last_join_job_id.as_deref(),
                        );
                    }

                    let current_batch_status = if current_batch_ip.is_some() {
                        Some(crate::config::ServerStatus::InGame)
                    } else if has_join_in_batch
                        && (last_notified_server_ip.is_none() || has_explicit_new_join_in_batch)
                    {
                        Some(crate::config::ServerStatus::Connecting)
                    } else if has_leave_in_batch {
                        Some(crate::config::ServerStatus::InMenu)
                    } else {
                        None
                    };

                    match current_batch_status {
                        Some(crate::config::ServerStatus::InGame) => {
                            if let Some(server_ip) = current_batch_ip {
                                let is_new_server = Some(&server_ip) != last_notified_server_ip.as_ref()
                                    || (last_join_job_id.is_some()
                                        && last_join_job_id != last_notified_job_id);
                                if is_new_server {
                                    last_notified_server_ip = Some(server_ip.clone());
                                    last_notified_job_id = last_join_job_id.clone();
                                    last_ping_poll = Instant::now();
                                    ping_worker.reset_session();
                                    let current_meta = Self::read_config_file_meta();
                                    if current_meta.is_some() && current_meta != last_config_mtime {
                                        last_config_mtime = current_meta;
                                        rpc_cfg = AppConfig::load();
                                        configured_vulkan =
                                            rpc_cfg.rendering_api == crate::config::RenderingApi::Vulkan;
                                    }
                                    let enable_notif = rpc_cfg.enable_server_notification
                                        && (rpc_cfg.server_notify_windows_toast
                                            || rpc_cfg.server_notify_top_right_overlay);
                                    let notif_cfg = rpc_cfg.clone();
                                    let ping = latest_ping_in_batch.or(latest_handshake_ping_in_batch);
                                    let pid = child_pid;
                                    let (sgen_arc, sgen_val, last_pub_arc) =
                                        ping_worker.record_external_publish_handle();
                                    thread::spawn(move || {
                                        if let Some(resolved_ping) = crate::launcher::server_tracker::ServerTracker::on_server_detected_cancellable(
                                            &server_ip,
                                            enable_notif,
                                            ping,
                                            pid,
                                            Some(&notif_cfg),
                                            Some((sgen_arc.as_ref(), sgen_val)),
                                        ) {
                                            if sgen_arc.load(Ordering::Acquire) == sgen_val {
                                                last_pub_arc.store(resolved_ping, Ordering::Release);
                                            }
                                        }
                                    });
                                } else if let Some(ping) = latest_ping_in_batch {
                                    last_ping_poll = Instant::now();
                                    ping_worker.publish_ping_if_changed(child_pid, ping);
                                } else if let Some(hs_ping) = latest_handshake_ping_in_batch {
                                    if !ping_worker.has_published_ping() {
                                        ping_worker.publish_ping_if_changed(child_pid, hs_ping);
                                    }
                                }
                            }
                        }
                        Some(crate::config::ServerStatus::Connecting) => {
                            last_notified_server_ip = None;
                            last_notified_job_id = None;
                            ping_worker.reset_session();
                            crate::launcher::server_tracker::ActiveServerState::set_connecting(child_pid);
                        }
                        Some(crate::config::ServerStatus::InMenu) => {
                            last_notified_server_ip = None;
                            last_notified_job_id = None;
                            last_detected_place_id = None;
                            last_join_job_id = None;
                            pending_handshake.clear();
                            ping_worker.reset_session();
                            crate::launcher::server_tracker::ActiveServerState::set_in_menu(child_pid);
                        }
                        _ => {
                            if let Some(ping) = latest_ping_in_batch {
                                last_ping_poll = Instant::now();
                                ping_worker.publish_ping_if_changed(child_pid, ping);
                            } else if let Some(hs_ping) = latest_handshake_ping_in_batch {
                                if !ping_worker.has_published_ping() {
                                    ping_worker.publish_ping_if_changed(child_pid, hs_ping);
                                }
                            }
                        }
                    }
                }

                if last_rpc_cfg_poll.elapsed() >= Duration::from_secs(2) {
                    last_rpc_cfg_poll = Instant::now();
                    let current_meta = Self::read_config_file_meta();
                    if current_meta.is_some() && current_meta != last_config_mtime {
                        last_config_mtime = current_meta;
                        rpc_cfg = AppConfig::load();
                        configured_vulkan =
                            rpc_cfg.rendering_api == crate::config::RenderingApi::Vulkan;
                        if let Some(pid) = child_pid {
                            let reset_prio = prev_high_priority && !rpc_cfg.high_priority_process;
                            let reset_cpu = prev_pin_p_cores && !rpc_cfg.pin_p_cores_enabled;
                            if reset_prio || reset_cpu {
                                let _ = crate::launcher::process::reset_process_qos_to_normal(
                                    pid,
                                    reset_prio,
                                    reset_cpu,
                                );
                            }
                        }
                        prev_high_priority = rpc_cfg.high_priority_process;
                        prev_pin_p_cores = rpc_cfg.pin_p_cores_enabled;
                    }
                }

                // Periodic live ping probe: retry briskly (1.0s) while initial ping is still unresolved,
                // then relax to 3.5s steady-state on the persistent parked worker.
                if let Some(ref server_ip) = last_notified_server_ip {
                    let poll_interval = if ping_worker.has_published_ping() {
                        Duration::from_millis(3500)
                    } else {
                        Duration::from_millis(1000)
                    };
                    if last_ping_poll.elapsed() >= poll_interval {
                        last_ping_poll = Instant::now();
                        ping_worker.request_ping(child_pid, server_ip);
                    }
                }

                if !rpc_cfg.enable_discord_rpc {
                    if rpc_active {
                        rpc_worker.clear_activity(child_pid.unwrap_or(0));
                        rpc_active = false;
                    }
                } else {
                    let exp_key = (last_detected_place_id, rpc_cfg.discord_hide_experience_name);
                    if exp_key != cached_exp_key
                        || (cached_exp_name.is_none()
                            && resolved_game_name_ready.swap(false, Ordering::AcqRel))
                    {
                        cached_exp_key = exp_key;
                        cached_exp_name = Self::resolve_experience_name_cached_or_async(
                            last_detected_place_id,
                            rpc_cfg.discord_hide_experience_name,
                            &resolved_game_name,
                            &resolved_game_name_ready,
                            &mut game_name_requested_for,
                        );
                    }
                    let active_client_id = Self::effective_client_id(&rpc_cfg);
                    let rpc_state_changed = !rpc_active
                        || active_client_id != last_sent_client_id
                        || last_sent_rpc_state.0 != last_detected_place_id
                        || last_sent_rpc_state.1 != cached_exp_name
                        || last_sent_rpc_state.2 != rpc_cfg.discord_hide_experience_name
                        || last_sent_rpc_state.3 != rpc_cfg.discord_hide_join_button;
                    if rpc_state_changed {
                        let payload = Self::build_player_activity_payload(
                            child_pid.unwrap_or(0),
                            last_detected_place_id,
                            cached_exp_name.as_deref(),
                            start_time,
                            &rpc_cfg,
                        );
                        rpc_worker.update_activity(
                            active_client_id,
                            payload.to_string(),
                            child_pid.unwrap_or(0),
                        );
                        rpc_active = true;
                        last_sent_client_id = active_client_id.to_string();
                        last_sent_rpc_state = (
                            last_detected_place_id,
                            cached_exp_name.clone(),
                            rpc_cfg.discord_hide_experience_name,
                            rpc_cfg.discord_hide_join_button,
                        );
                    }
                }

                if let Some(pid) = child_pid {
                    swapchain_tracker.tick_for_pid(pid, configured_vulkan);
                }

                for _ in 0..2 {
                    if !running.load(Ordering::Relaxed) {
                        break;
                    }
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

            drop(ping_worker);

            // Real-time Lifecycle Updates: Remove this session from ActiveServerState
            if let Some(pid) = child_pid {
                crate::launcher::server_tracker::ActiveServerState::remove_session(pid);
            } else {
                crate::launcher::server_tracker::ActiveServerState::clear();
            }
            if config.high_res_timer_enabled {
                crate::launcher::process::disable_high_resolution_timer_with_mode(timer_sub_ms);
            }
            crate::launcher::process::invalidate_process_cache();

            let live_exit_cfg = crate::config::AppConfig::load();
            if !crate::launcher::process::is_roblox_running() {
                let _ = crate::fastflags::manager::FastFlagManager::update_global_basic_settings_for_target_xml_only(
                    live_exit_cfg.target_fps,
                    false,
                );
                crate::launcher::process::set_multi_instance_enabled(false);
                if live_exit_cfg.multi_instance_enabled {
                    crate::launcher::process::set_multi_instance_enabled(true);
                }
            }
            rpc_worker.shutdown(if rpc_active {
                Some(child_pid.unwrap_or(0))
            } else {
                None
            });
        });
    }

    /// Synchronously monitors the Roblox process in the detached background worker until Roblox exits.
    #[allow(dead_code)]
    pub fn run_process_monitor(child_pid: u32, start_time_secs: Option<u64>, config: &AppConfig) {
        Self::run_process_monitor_with_mode(child_pid, start_time_secs, config, false);
    }

    pub fn run_process_monitor_with_mode(
        initial_child_pid: u32,
        initial_start_time_secs: Option<u64>,
        initial_config: &AppConfig,
        safe_mode: bool,
    ) {
        let mut child_pid = initial_child_pid;
        let mut start_time_secs = initial_start_time_secs;
        let mut session_config = initial_config.clone();

        loop {
            let next_handoff = Self::run_process_monitor_single_pid(
                child_pid,
                start_time_secs,
                &session_config,
                safe_mode,
            );
            match next_handoff {
                Some((next_pid, latest_cfg)) => {
                    child_pid = next_pid;
                    start_time_secs = None;
                    session_config = latest_cfg;
                }
                None => return,
            }
        }
    }

    fn run_process_monitor_single_pid(
        child_pid: u32,
        start_time_secs: Option<u64>,
        config: &AppConfig,
        safe_mode: bool,
    ) -> Option<(u32, AppConfig)> {
        let lock_handle = crate::launcher::process::acquire_watcher_lock(child_pid);
        if lock_handle.is_none() {
            return None;
        }
        // Apply EcoQoS strictly to this --watch monitoring thread (never process-wide so the
        // cursor overlay thread stays unthrottled on P-cores).
        crate::launcher::process::set_current_thread_eco_qos(true);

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
            return None;
        }

        // Engage multi-instance synchronization for browser-launched Player sessions as well
        if !safe_mode {
            crate::launcher::process::set_multi_instance_enabled(config.multi_instance_enabled);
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

        let mut power_guard_attempted = !safe_mode && config.auto_best_performance_power;
        let mut power_guard = if !safe_mode {
            Some(crate::launcher::perf_runtime::SessionPowerGuard::enter(
                config.auto_best_performance_power,
            ))
        } else {
            None
        };
        let adlx_guard = if !safe_mode {
            Some(
                crate::launcher::gpu_driver::amd_adlx::AmdAdlxSessionGuard::enter(
                    config,
                    crate::launcher::display::DisplayManager::get_max_refresh_rate(),
                ),
            )
        } else {
            None
        };
        let mut mouse_guard_attempted = !safe_mode && config.disable_mouse_accel_while_playing;
        let mut mouse_guard = if !safe_mode {
            Some(crate::launcher::perf_runtime::SessionMouseAccelGuard::enter(
                config.disable_mouse_accel_while_playing,
            ))
        } else {
            None
        };
        let mut gamemode_guard_attempted = !safe_mode && config.auto_windows_game_mode;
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

        let mut startup_burst_active = Self::should_activate_startup_burst(
            safe_mode,
            config.high_priority_process,
            crate::launcher::perf_runtime::logical_processor_count(),
        );
        let mut startup_burst_step_down_attempts: u8 = 0;
        let mut prev_high_priority = !safe_mode && config.high_priority_process;
        let mut prev_pin_p_cores = !safe_mode && config.pin_p_cores_enabled;
        let mut prev_multi_instance = !safe_mode && config.multi_instance_enabled;

        if safe_mode {
            crate::launcher::process::apply_process_qos(child_pid, false);
        } else {
            crate::launcher::process::apply_lossless_process_qos_with_burst(
                child_pid,
                config,
                startup_burst_active,
            );
        }
        let mut timer_active = false;
        let mut timer_sub_ms = !safe_mode && config.sub_ms_timer_enabled;
        if !safe_mode && config.high_res_timer_enabled {
            crate::launcher::process::enable_high_resolution_timer_with_mode(timer_sub_ms);
            timer_active = true;
        }

        let monitor_start = Instant::now();
        let mut last_detected_place_id: Option<u64> = None;
        let mut last_join_job_id: Option<String> = None;
        let mut last_notified_server_ip: Option<String> = None;
        let mut last_notified_job_id: Option<String> = None;
        let mut last_ping_poll = Instant::now();
        let mut ping_worker = PersistentPingWorker::new();
        let mut pending_handshake: Vec<(String, f64)> = Vec::new();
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
        let mut latest_ip = None;
        let mut latest_ping = None;
        let mut latest_handshake_ping = None;
        let mut has_join_attempt = false;
        let mut has_explicit_initial_join = false;
        let mut has_leave_event = false;
        let mut has_failed_join = false;
        let saw_initial_lines = log_reader.for_each_new_line(|line, verified_for_pid| {
            if let Some(hs_rtt) =
                crate::launcher::server_tracker::ServerTracker::extract_handshake_rtt(
                    line,
                    &mut pending_handshake,
                )
            {
                latest_handshake_ping = Some(hs_rtt);
            }
            if line.contains("CrashReportLog") && line.contains("added file") {
                crash_handler_handshake_seen = true;
            }
            swapchain_tracker.observe_log_line(line);
            if verified_for_pid || exit_tracker.had_visible_window {
                exit_tracker.observe_log_line(line);
            }
            Self::observe_account_log_line(line, Some(child_pid), &mut last_user_id, &mut last_username);
            if let Some(plid) = crate::launcher::server_tracker::ServerTracker::extract_place_id(line)
                .or_else(|| Self::extract_place_id(line))
            {
                last_detected_place_id = Some(plid);
                crate::launcher::server_tracker::ActiveServerState::update_session_game_info(child_pid, None, Some(plid));
            }
            if let Some(ping) = crate::launcher::server_tracker::ServerTracker::extract_ping(line) {
                latest_ping = Some(ping);
            }
            if let Some(jid) = apply_batch_connection_line(
                line,
                existing_pid_server_ip.as_deref(),
                &mut latest_ip,
                &mut last_join_job_id,
                &mut has_join_attempt,
                &mut has_explicit_initial_join,
                &mut has_leave_event,
            ) {
                crate::launcher::server_tracker::ActiveServerState::update_session_game_info(child_pid, Some(&jid), None);
            }
            if crate::launcher::server_tracker::ServerTracker::is_failed_join_or_ended_server_line(line) {
                has_failed_join = true;
            }
        });
        let _ = has_explicit_initial_join;

        if saw_initial_lines {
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
                        let enable_notif = is_fresh_session
                            && !already_recorded
                            && config.enable_server_notification
                            && (config.server_notify_windows_toast
                                || config.server_notify_top_right_overlay);
                        let notif_cfg = config.clone();

                        last_notified_server_ip = Some(server_ip.clone());
                        last_notified_job_id = last_join_job_id.clone();
                        last_ping_poll = Instant::now();
                        ping_worker.reset_session();
                        let initial_ping = latest_ping.or(latest_handshake_ping);
                        let (sgen_arc, sgen_val, last_pub_arc) =
                            ping_worker.record_external_publish_handle();
                        thread::spawn(move || {
                            if let Some(resolved_ping) = crate::launcher::server_tracker::ServerTracker::on_server_detected_cancellable(
                                &server_ip,
                                enable_notif,
                                initial_ping,
                                Some(child_pid),
                                Some(&notif_cfg),
                                Some((sgen_arc.as_ref(), sgen_val)),
                            ) {
                                if sgen_arc.load(Ordering::Acquire) == sgen_val {
                                    last_pub_arc.store(resolved_ping, Ordering::Release);
                                }
                            }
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
        let mut last_config_mtime = Self::read_config_file_meta();
        let mut last_synced_fps: Option<u32> = Some(rpc_cfg.target_fps);
        let mut last_synced_config_mtime = last_config_mtime;
        let mut last_rpc_cfg_poll = Instant::now();
        let resolved_game_name: Arc<Mutex<Option<(u64, String)>>> = Arc::new(Mutex::new(None));
        let resolved_game_name_ready = Arc::new(AtomicBool::new(false));
        let mut game_name_requested_for: Option<u64> = None;

        let initial_exp_name = Self::resolve_experience_name_cached_or_async(
            last_detected_place_id,
            rpc_cfg.discord_hide_experience_name,
            &resolved_game_name,
            &resolved_game_name_ready,
            &mut game_name_requested_for,
        );
        let mut cached_exp_key: (Option<u64>, bool) = (
            last_detected_place_id,
            rpc_cfg.discord_hide_experience_name,
        );
        let mut cached_exp_name: Option<String> = initial_exp_name.clone();
        let mut last_sent_rpc_state: (Option<u64>, Option<String>, bool, bool) = (
            last_detected_place_id,
            initial_exp_name.clone(),
            rpc_cfg.discord_hide_experience_name,
            rpc_cfg.discord_hide_join_button,
        );

        let mut rpc_worker = DiscordRpcWorker::new();
        let mut rpc_active = false;
        let mut last_sent_client_id = Self::effective_client_id(&rpc_cfg).to_string();
        if rpc_cfg.enable_discord_rpc {
            let payload = Self::build_player_activity_payload(
                child_pid,
                last_detected_place_id,
                initial_exp_name.as_deref(),
                start_time,
                &rpc_cfg,
            );
            rpc_worker.update_activity(&last_sent_client_id, payload.to_string(), child_pid);
            rpc_active = true;
        }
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
        let mut configured_vulkan = config.rendering_api == crate::config::RenderingApi::Vulkan;
        let mut last_roblox_version_check = Instant::now();
        if config.auto_alert_roblox_update {
            let now_secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let last_check = crate::config::AppState::load_raw().last_version_check;
            if Self::should_run_startup_version_check(last_check, now_secs) {
                let cfg_clone = config.clone();
                thread::spawn(move || {
                    if let Some((current_ver, _)) = crate::launcher::updater::RobloxUpdater::get_installed_version_fast() {
                        crate::launcher::fast_launch::FastLaunchEngine::background_version_verifier(current_ver, &cfg_clone);
                    }
                });
            }
        }

        #[cfg(windows)]
        let proc_wait_handle = {
            use windows_sys::Win32::System::Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            };
            const SYNCHRONIZE: u32 = 0x0010_0000;
            unsafe { OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, child_pid) }
        };

        let cleanup_zombies_on_exit = |disable_ch: bool| {
            // Enforce cleanup of headless TrayMode orphans & non-Studio crash handlers when Roblox closes.
            let _ = crate::launcher::process::enforce_clean_orphan_roblox_on_exit();
            if disable_ch {
                let _ = crate::launcher::process::kill_orphan_crash_handler_processes();
            }
        };

        let mut cached_client_hwnd: Option<isize> =
            crate::launcher::process::find_primary_client_hwnd_for_pid(child_pid);
        let mut last_hwnd_enum = Instant::now();
        let initial_visible = cached_client_hwnd
            .and_then(crate::launcher::process::check_cached_hwnd_state)
            .map(|(vis, _)| vis)
            .unwrap_or_else(|| crate::launcher::process::process_has_visible_window(child_pid));
        let mut cached_has_visible_fallback = initial_visible;
        let _ = exit_tracker.tick(initial_visible, Instant::now());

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
                    cleanup_zombies_on_exit(rpc_cfg.disable_crash_handler);
                }
                break;
            }

            // Periodically check for Roblox updates (every 30 minutes) off-thread so the monitor loop never blocks
            if rpc_cfg.auto_alert_roblox_update && last_roblox_version_check.elapsed() >= Duration::from_secs(1800) {
                last_roblox_version_check = Instant::now();
                let cfg_clone = rpc_cfg.clone();
                thread::spawn(move || {
                    if let Some((current_ver, _)) = crate::launcher::updater::RobloxUpdater::get_installed_version_fast() {
                        crate::launcher::fast_launch::FastLaunchEngine::background_version_verifier(current_ver, &cfg_clone);
                    }
                });
            }

            // Step down bounded startup HIGH_PRIORITY_CLASS burst once Roblox window appears or 6s elapses
            if startup_burst_active
                && Self::should_step_down_startup_burst(
                    monitor_start.elapsed(),
                    exit_tracker.had_visible_window
                        || crate::launcher::process::process_has_visible_window(child_pid),
                )
            {
                startup_burst_step_down_attempts =
                    startup_burst_step_down_attempts.saturating_add(1);
                if crate::launcher::process::step_down_startup_priority_burst(
                    child_pid,
                    rpc_cfg.high_priority_process,
                ) || startup_burst_step_down_attempts >= 5
                {
                    startup_burst_active = false;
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
                Self::guard_fps_and_power_qos(
                    &rpc_cfg,
                    last_config_mtime,
                    &mut last_synced_fps,
                    &mut last_synced_config_mtime,
                    Some(child_pid),
                    false,
                    &mut configured_vulkan,
                    allow_full,
                    startup_burst_active,
                );
                if rpc_cfg.auto_best_performance_power {
                    if !power_guard_attempted {
                        power_guard_attempted = true;
                        power_guard = Some(
                            crate::launcher::perf_runtime::SessionPowerGuard::enter(true),
                        );
                    }
                } else {
                    power_guard_attempted = false;
                    if let Some(ref mut g) = power_guard {
                        g.release_now();
                    }
                }
                if rpc_cfg.disable_mouse_accel_while_playing {
                    if !mouse_guard_attempted {
                        mouse_guard_attempted = true;
                        mouse_guard = Some(
                            crate::launcher::perf_runtime::SessionMouseAccelGuard::enter(true),
                        );
                    }
                } else {
                    mouse_guard_attempted = false;
                    if let Some(ref mut g) = mouse_guard {
                        g.release_now();
                    }
                }
                if rpc_cfg.auto_windows_game_mode {
                    if !gamemode_guard_attempted {
                        gamemode_guard_attempted = true;
                        game_mode_guard = Some(
                            crate::launcher::perf_runtime::SessionGameModeGuard::enter(true),
                        );
                    }
                } else {
                    gamemode_guard_attempted = false;
                    if let Some(ref mut g) = game_mode_guard {
                        g.release_now();
                    }
                }
                if rpc_cfg.high_res_timer_enabled {
                    if !timer_active || timer_sub_ms != rpc_cfg.sub_ms_timer_enabled {
                        if timer_active {
                            crate::launcher::process::disable_high_resolution_timer_with_mode(
                                timer_sub_ms,
                            );
                        }
                        timer_sub_ms = rpc_cfg.sub_ms_timer_enabled;
                        crate::launcher::process::enable_high_resolution_timer_with_mode(
                            timer_sub_ms,
                        );
                        timer_active = true;
                    }
                } else if timer_active {
                    crate::launcher::process::disable_high_resolution_timer_with_mode(
                        timer_sub_ms,
                    );
                    timer_active = false;
                }
                if rpc_cfg.disable_crash_handler && !live_disable_crash_handler {
                    live_disable_crash_handler = true;
                    crash_handler_neutralized = false;
                    crash_handler_attempts = 0;
                    last_crash_handler_attempt = None;
                } else if !rpc_cfg.disable_crash_handler {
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
            let mut latest_ping_in_batch = None;
            let mut latest_handshake_ping_in_batch = None;
            let mut current_batch_ip = None;
            let mut has_join_in_batch = false;
            let mut has_explicit_new_join_in_batch = false;
            let mut has_leave_in_batch = false;
            let mut has_failed_join_in_batch = false;
            let active_ip_snapshot = last_notified_server_ip.clone();
            let saw_batch_lines = log_reader.for_each_new_line(|line, verified_for_pid| {
                Self::observe_account_log_line(line, Some(child_pid), &mut last_user_id, &mut last_username);
                if let Some(hs_rtt) =
                    crate::launcher::server_tracker::ServerTracker::extract_handshake_rtt(
                        line,
                        &mut pending_handshake,
                    )
                {
                    latest_handshake_ping_in_batch = Some(hs_rtt);
                }
                if let Some(plid) = crate::launcher::server_tracker::ServerTracker::extract_place_id(line)
                    .or_else(|| Self::extract_place_id(line))
                {
                    last_detected_place_id = Some(plid);
                    crate::launcher::server_tracker::ActiveServerState::update_session_game_info(child_pid, None, Some(plid));
                }
                if let Some(ping) = crate::launcher::server_tracker::ServerTracker::extract_ping(line) {
                    latest_ping_in_batch = Some(ping);
                }
                if let Some(jid) = apply_batch_connection_line(
                    line,
                    active_ip_snapshot.as_deref(),
                    &mut current_batch_ip,
                    &mut last_join_job_id,
                    &mut has_join_in_batch,
                    &mut has_explicit_new_join_in_batch,
                    &mut has_leave_in_batch,
                ) {
                    crate::launcher::server_tracker::ActiveServerState::update_session_game_info(child_pid, Some(&jid), None);
                }
                if line.contains("CrashReportLog") && line.contains("added file") {
                    crash_handler_handshake_seen = true;
                }
                swapchain_tracker.observe_log_line(line);
                if verified_for_pid || exit_tracker.had_visible_window {
                    exit_tracker.observe_log_line(line);
                }
                if crate::launcher::server_tracker::ServerTracker::is_failed_join_or_ended_server_line(line) {
                    has_failed_join_in_batch = true;
                }
            });

            let mut rpc_cfg_reloaded = false;
            if saw_batch_lines {
                if has_failed_join_in_batch && current_batch_ip.is_none() && last_notified_server_ip.is_none() {
                    let _ = crate::launcher::server_tracker::ServerTracker::prune_ended_server_on_join_failure(
                        last_detected_place_id,
                        last_join_job_id.as_deref(),
                    );
                }

                let current_batch_status = if current_batch_ip.is_some() {
                    Some(crate::config::ServerStatus::InGame)
                } else if has_join_in_batch
                    && (last_notified_server_ip.is_none() || has_explicit_new_join_in_batch)
                {
                    Some(crate::config::ServerStatus::Connecting)
                } else if has_leave_in_batch {
                    Some(crate::config::ServerStatus::InMenu)
                } else {
                    None
                };

                match current_batch_status {
                    Some(crate::config::ServerStatus::InGame) => {
                        if let Some(server_ip) = current_batch_ip {
                            let is_new_server = Some(&server_ip) != last_notified_server_ip.as_ref()
                                || (last_join_job_id.is_some()
                                    && last_join_job_id != last_notified_job_id);
                            if is_new_server {
                                last_notified_server_ip = Some(server_ip.clone());
                                last_notified_job_id = last_join_job_id.clone();
                                last_ping_poll = Instant::now();
                                ping_worker.reset_session();
                                let current_meta = Self::read_config_file_meta();
                                if current_meta.is_some() && current_meta != last_config_mtime {
                                    last_config_mtime = current_meta;
                                    rpc_cfg = AppConfig::load();
                                    configured_vulkan =
                                        rpc_cfg.rendering_api == crate::config::RenderingApi::Vulkan;
                                    rpc_cfg_reloaded = true;
                                }
                                let enable_notif = rpc_cfg.enable_server_notification
                                    && (rpc_cfg.server_notify_windows_toast
                                        || rpc_cfg.server_notify_top_right_overlay);
                                let notif_cfg = rpc_cfg.clone();
                                let ping = latest_ping_in_batch.or(latest_handshake_ping_in_batch);
                                let (sgen_arc, sgen_val, last_pub_arc) =
                                    ping_worker.record_external_publish_handle();
                                thread::spawn(move || {
                                    if let Some(resolved_ping) = crate::launcher::server_tracker::ServerTracker::on_server_detected_cancellable(
                                        &server_ip,
                                        enable_notif,
                                        ping,
                                        Some(child_pid),
                                        Some(&notif_cfg),
                                        Some((sgen_arc.as_ref(), sgen_val)),
                                    ) {
                                        if sgen_arc.load(Ordering::Acquire) == sgen_val {
                                            last_pub_arc.store(resolved_ping, Ordering::Release);
                                        }
                                    }
                                });
                            } else if let Some(ping) = latest_ping_in_batch {
                                last_ping_poll = Instant::now();
                                ping_worker.publish_ping_if_changed(Some(child_pid), ping);
                            } else if let Some(hs_ping) = latest_handshake_ping_in_batch {
                                if !ping_worker.has_published_ping() {
                                    ping_worker.publish_ping_if_changed(Some(child_pid), hs_ping);
                                }
                            }
                        }
                    }
                    Some(crate::config::ServerStatus::Connecting) => {
                        last_notified_server_ip = None;
                        last_notified_job_id = None;
                        ping_worker.reset_session();
                        crate::launcher::server_tracker::ActiveServerState::set_connecting(Some(child_pid));
                    }
                    Some(crate::config::ServerStatus::InMenu) => {
                        // Player left game back to Roblox menu
                        last_notified_server_ip = None;
                        last_notified_job_id = None;
                        last_detected_place_id = None;
                        last_join_job_id = None;
                        pending_handshake.clear();
                        ping_worker.reset_session();
                        crate::launcher::server_tracker::ActiveServerState::set_in_menu(Some(child_pid));
                    }
                    _ => {
                        if let Some(ping) = latest_ping_in_batch {
                            last_ping_poll = Instant::now();
                            ping_worker.publish_ping_if_changed(Some(child_pid), ping);
                        } else if let Some(hs_ping) = latest_handshake_ping_in_batch {
                            if !ping_worker.has_published_ping() {
                                ping_worker.publish_ping_if_changed(Some(child_pid), hs_ping);
                            }
                        }
                    }
                }
            }

            if last_rpc_cfg_poll.elapsed() >= Duration::from_secs(2) {
                last_rpc_cfg_poll = Instant::now();
                let current_meta = Self::read_config_file_meta();
                if current_meta.is_some() && current_meta != last_config_mtime {
                    last_config_mtime = current_meta;
                    rpc_cfg = AppConfig::load();
                    configured_vulkan =
                        rpc_cfg.rendering_api == crate::config::RenderingApi::Vulkan;
                    rpc_cfg_reloaded = true;
                }
            }

            if rpc_cfg_reloaded && !safe_mode {
                let reset_prio = prev_high_priority && !rpc_cfg.high_priority_process;
                let reset_cpu = prev_pin_p_cores && !rpc_cfg.pin_p_cores_enabled;
                if reset_prio || reset_cpu {
                    let _ = crate::launcher::process::reset_process_qos_to_normal(
                        child_pid,
                        reset_prio,
                        reset_cpu,
                    );
                }
                prev_high_priority = rpc_cfg.high_priority_process;
                prev_pin_p_cores = rpc_cfg.pin_p_cores_enabled;

                if prev_multi_instance != rpc_cfg.multi_instance_enabled {
                    prev_multi_instance = rpc_cfg.multi_instance_enabled;
                    crate::launcher::process::set_multi_instance_enabled(
                        rpc_cfg.multi_instance_enabled,
                    );
                }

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

            // Periodic live ping probe & active_server.json self-heal: retry briskly (1.0s) while
            // initial ping is still unresolved, then relax to 3.5s steady-state on the persistent worker.
            if let Some(ref server_ip) = last_notified_server_ip {
                let poll_interval = if ping_worker.has_published_ping() {
                    Duration::from_millis(3500)
                } else {
                    Duration::from_millis(1000)
                };
                if last_ping_poll.elapsed() >= poll_interval {
                    last_ping_poll = Instant::now();
                    if !crate::config::Paths::server_state_file().exists() {
                        let healed_loc =
                            crate::launcher::server_tracker::ServerTracker::get_cached_location(
                                server_ip,
                            )
                            .or_else(|| {
                                crate::launcher::server_tracker::lookup_persistent_datacenter(
                                    server_ip,
                                )
                            })
                            .or_else(|| {
                                crate::launcher::server_tracker::lookup_roblox_datacenter(server_ip)
                            })
                            .or_else(|| {
                                crate::launcher::server_tracker::lookup_roblox_historical_soft_fallback(
                                    server_ip,
                                )
                            })
                            .map(|l| l.formatted_string())
                            .unwrap_or_else(|| "Roblox Global Network (Roblox)".to_string());
                        crate::launcher::server_tracker::ActiveServerState::update_session_game_info(
                            child_pid,
                            last_join_job_id.as_deref(),
                            last_detected_place_id,
                        );
                        if let Some(ref uname) = last_username {
                            crate::launcher::server_tracker::ActiveServerState::update_session_username(
                                child_pid,
                                uname,
                            );
                        }
                        crate::launcher::server_tracker::ActiveServerState::set_in_game(
                            server_ip,
                            &healed_loc,
                            None,
                            Some(child_pid),
                        );
                    }
                    ping_worker.request_ping(Some(child_pid), server_ip);
                }
            }

            if !rpc_cfg.enable_discord_rpc {
                if rpc_active {
                    rpc_worker.clear_activity(child_pid);
                    rpc_active = false;
                }
            } else {
                let exp_key = (last_detected_place_id, rpc_cfg.discord_hide_experience_name);
                if exp_key != cached_exp_key
                    || (cached_exp_name.is_none()
                        && resolved_game_name_ready.swap(false, Ordering::AcqRel))
                {
                    cached_exp_key = exp_key;
                    cached_exp_name = Self::resolve_experience_name_cached_or_async(
                        last_detected_place_id,
                        rpc_cfg.discord_hide_experience_name,
                        &resolved_game_name,
                        &resolved_game_name_ready,
                        &mut game_name_requested_for,
                    );
                }
                let active_client_id = Self::effective_client_id(&rpc_cfg);
                let rpc_state_changed = !rpc_active
                    || active_client_id != last_sent_client_id
                    || last_sent_rpc_state.0 != last_detected_place_id
                    || last_sent_rpc_state.1 != cached_exp_name
                    || last_sent_rpc_state.2 != rpc_cfg.discord_hide_experience_name
                    || last_sent_rpc_state.3 != rpc_cfg.discord_hide_join_button;
                if rpc_state_changed {
                    let payload = Self::build_player_activity_payload(
                        child_pid,
                        last_detected_place_id,
                        cached_exp_name.as_deref(),
                        start_time,
                        &rpc_cfg,
                    );
                    rpc_worker.update_activity(active_client_id, payload.to_string(), child_pid);
                    rpc_active = true;
                    last_sent_client_id = active_client_id.to_string();
                    last_sent_rpc_state = (
                        last_detected_place_id,
                        cached_exp_name.clone(),
                        rpc_cfg.discord_hide_experience_name,
                        rpc_cfg.discord_hide_join_button,
                    );
                }
            }

            let mut hwnd_state = cached_client_hwnd
                .and_then(crate::launcher::process::check_cached_hwnd_state);
            if matches!(hwnd_state, Some((true, _))) {
                cached_has_visible_fallback = true;
            } else {
                if hwnd_state.is_none() {
                    cached_client_hwnd = None;
                }
                if last_hwnd_enum.elapsed() >= Duration::from_millis(500) {
                    last_hwnd_enum = Instant::now();
                    if let Some(new_hwnd) =
                        crate::launcher::process::find_primary_client_hwnd_for_pid(child_pid)
                    {
                        cached_client_hwnd = Some(new_hwnd);
                        hwnd_state = crate::launcher::process::check_cached_hwnd_state(new_hwnd);
                    }
                    cached_has_visible_fallback = matches!(hwnd_state, Some((true, _)))
                        || crate::launcher::process::process_has_visible_window(child_pid);
                }
            }

            let window_minimized = match hwnd_state {
                Some((true, is_iconic)) => Some(is_iconic),
                _ => None,
            };
            swapchain_tracker.tick_with_window_state(
                child_pid,
                configured_vulkan,
                window_minimized,
            );

            let has_visible =
                matches!(hwnd_state, Some((true, _))) || cached_has_visible_fallback;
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
                    cleanup_zombies_on_exit(rpc_cfg.disable_crash_handler);
                    break;
                }
            }

            let wait_ms = compute_player_wait_ms(
                monitor_start.elapsed(),
                last_notified_server_ip.is_some(),
                has_visible,
                exit_tracker.should_suppress_handoff(),
                swapchain_tracker.has_pending_recovery(),
            );

            #[cfg(windows)]
            {
                if !proc_wait_handle.is_null() {
                    use windows_sys::Win32::System::Threading::WaitForSingleObject;
                    if unsafe { WaitForSingleObject(proc_wait_handle, wait_ms) == 0 } {
                        handoff_pid = find_handoff_pid(
                            child_pid,
                            monitor_start.elapsed(),
                            &last_notified_server_ip,
                            exit_tracker.should_suppress_handoff(),
                        );
                        if handoff_pid.is_none() {
                            cleanup_zombies_on_exit(rpc_cfg.disable_crash_handler);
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
                            cleanup_zombies_on_exit(rpc_cfg.disable_crash_handler);
                        }
                        break;
                    }
                    thread::sleep(Duration::from_millis(wait_ms as u64));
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
                        cleanup_zombies_on_exit(rpc_cfg.disable_crash_handler);
                    }
                    break;
                }
                thread::sleep(Duration::from_millis(wait_ms as u64));
            }
        }

        drop(ping_worker);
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
            if timer_active {
                crate::launcher::process::disable_high_resolution_timer_with_mode(timer_sub_ms);
            }
            rpc_worker.shutdown(if rpc_active { Some(child_pid) } else { None });
            // Explicitly drop all session guards BEFORE handing off to next_pid so the next
            // iteration never snapshots already-mutated OS state or stacks duplicate guards.
            drop(game_mode_guard);
            drop(mouse_guard);
            drop(adlx_guard);
            drop(power_guard);
            if let Some(h) = lock_handle {
                unsafe {
                    windows_sys::Win32::Foundation::CloseHandle(h);
                }
            }
            crate::launcher::process::invalidate_process_cache();
            return Some((next_pid, rpc_cfg));
        }

        if timer_active {
            crate::launcher::process::disable_high_resolution_timer_with_mode(timer_sub_ms);
        }
        // Automatic crash report capture for Roblox Player (runs even if RobloxCrashHandler is disabled).
        // When auto-send is enabled, upload runs in parallel while teardown & tray sweep execute.
        let live_exit_cfg = crate::config::AppConfig::load();
        let mut pending_crash_notify: Option<PendingCrashNotify> = None;
        if !crate::launcher::gpu_driver::is_test_harness_active() {
            if live_exit_cfg.enable_crash_reports {
                thread::sleep(crash_capture_flush_delay(exited_code));
                let ctx = crate::launcher::crash_reports::CrashCaptureContext {
                    target: crate::launcher::crash_reports::CrashTarget::RobloxPlayer,
                    pid: child_pid,
                    exit_code: exited_code,
                    session_start,
                    was_intentional_cleanup: was_intentional_cleanup
                        || exit_tracker.should_suppress_handoff()
                        || crate::launcher::process::was_intentional_roblox_kill_recent(
                            Duration::from_secs(5),
                        ),
                    safe_mode,
                    place_id: last_detected_place_id,
                    job_id: last_join_job_id.clone(),
                    known_log_path: log_reader.current_file_path.clone(),
                };
                if let Some(report) =
                    crate::launcher::crash_reports::CrashReportManager::capture_if_crashed(
                        &ctx,
                        &live_exit_cfg,
                    )
                {
                    pending_crash_notify = Some(PendingCrashNotify::start(
                        "Roblox Player Crash Report Saved",
                        report,
                        live_exit_cfg.auto_send_crash_reports,
                    ));
                }
            }
        }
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
                        let _ = crate::fastflags::manager::FastFlagManager::apply_engine_xml_boost_profile_for_target_xml_only(
                            restored_cfg.target_fps,
                            Some(profile),
                            false,
                        );
                    }
                }
            }

            if !crate::launcher::process::is_roblox_running() {
                let _ = crate::fastflags::manager::FastFlagManager::update_global_basic_settings_for_target_xml_only(
                    live_exit_cfg.target_fps,
                    false,
                );
            }
        } else if !crate::launcher::process::is_roblox_running() {
            // Restore ClientAppSettings.json parked during Safe Mode once no Player instance remains active
            if let Some((_, ref version_dir)) =
                crate::launcher::updater::RobloxUpdater::resolve_player_version_for_launch(&live_exit_cfg)
            {
                let _ = crate::fastflags::manager::FastFlagManager::restore_version_flags_from_safe_mode(
                    version_dir,
                    false,
                );
            }
        }
        if !crate::launcher::process::is_roblox_running() {
            crate::launcher::process::set_multi_instance_enabled(false);
            if live_exit_cfg.multi_instance_enabled {
                crate::launcher::process::set_multi_instance_enabled(true);
            }
        }
        rpc_worker.shutdown(if rpc_active { Some(child_pid) } else { None });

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
            if live_exit_cfg.disable_crash_handler {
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
            let final_cfg = crate::config::AppConfig::load();
            crate::launcher::process::set_multi_instance_enabled(false);
            if final_cfg.multi_instance_enabled {
                crate::launcher::process::set_multi_instance_enabled(true);
            }
            if !safe_mode {
                let _ = crate::launcher::cleaner::RobloxCleaner::run_auto_clean_on_exit(None, &final_cfg);
            }
        }

        crate::launcher::process::invalidate_process_cache();
        drop(game_mode_guard);
        drop(mouse_guard);
        drop(adlx_guard);
        drop(power_guard);

        if let Some(pending) = pending_crash_notify {
            pending.finish_and_notify();
        }

        if let Some(h) = lock_handle {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(h);
            }
        }
        None
    }

    /// Read-only Discord Rich Presence + zero-downgrade runtime monitor for `RobloxStudioBeta.exe`.
    /// Strictly isolated from Player `ClientExitTracker`, `enforce_clean_orphan_roblox_on_exit`,
    /// `ActiveServerState`, and any process termination.
    #[allow(dead_code)]
    pub fn run_studio_process_monitor(
        studio_pid: u32,
        start_time_secs: Option<u64>,
        config: &AppConfig,
    ) {
        Self::run_studio_process_monitor_with_mode(studio_pid, start_time_secs, config, false);
    }

    pub fn run_studio_process_monitor_with_mode(
        studio_pid: u32,
        start_time_secs: Option<u64>,
        config: &AppConfig,
        safe_mode: bool,
    ) {
        if studio_pid == 0 {
            return;
        }
        let lock_handle = crate::launcher::process::acquire_watcher_lock(studio_pid);
        if lock_handle.is_none() {
            return;
        }
        // Apply EcoQoS strictly to this --watch monitoring thread (never process-wide so the
        // Studio Monitor-Hz cursor overlay thread stays unthrottled on P-cores).
        crate::launcher::process::set_current_thread_eco_qos(true);

        // Handle ultra-fast (<150ms) Studio startup crash where PID already exited before --watch attached.
        if !Self::is_process_running(studio_pid) {
            let studio_session_start = start_time_secs
                .map(|secs| SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
                .unwrap_or_else(|| {
                    SystemTime::now()
                        .checked_sub(Duration::from_secs(2))
                        .unwrap_or_else(SystemTime::now)
                });
            let studio_exit_cfg = crate::config::AppConfig::load();
            let mut pending_crash_notify: Option<PendingCrashNotify> = None;
            if !crate::launcher::gpu_driver::is_test_harness_active()
                && studio_exit_cfg.enable_crash_reports
            {
                thread::sleep(crash_capture_flush_delay(None));
                let ctx = crate::launcher::crash_reports::CrashCaptureContext {
                    target: crate::launcher::crash_reports::CrashTarget::RobloxStudio,
                    pid: studio_pid,
                    exit_code: None,
                    session_start: studio_session_start,
                    was_intentional_cleanup:
                        crate::launcher::process::was_intentional_roblox_kill_recent(
                            Duration::from_secs(5),
                        ),
                    safe_mode,
                    place_id: None,
                    job_id: None,
                    known_log_path: None,
                };
                if let Some(report) =
                    crate::launcher::crash_reports::CrashReportManager::capture_if_crashed(
                        &ctx,
                        &studio_exit_cfg,
                    )
                {
                    pending_crash_notify = Some(PendingCrashNotify::start(
                        "Roblox Studio Crash Report Saved",
                        report,
                        studio_exit_cfg.auto_send_crash_reports,
                    ));
                }
            }
            crate::launcher::process::invalidate_process_cache();
            if !crate::launcher::process::is_roblox_studio_running() {
                for studio_dir in
                    crate::launcher::updater::RobloxUpdater::get_all_installed_studio_dirs()
                {
                    let _ = crate::fastflags::manager::FastFlagManager::restore_version_flags_from_safe_mode(
                        &studio_dir,
                        true,
                    );
                }
            }
            if let Some(pending) = pending_crash_notify {
                pending.finish_and_notify();
            }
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
        let studio_session_start =
            Self::get_process_creation_time(studio_pid).unwrap_or_else(SystemTime::now);
        let studio_monitor_start = Instant::now();

        let mut live_cfg = config.clone();
        let mut prev_high_priority = !safe_mode && live_cfg.high_priority_process;
        let mut prev_pin_p_cores = !safe_mode && live_cfg.pin_p_cores_enabled;
        let mut last_config_mtime = Self::read_config_file_meta();
        let mut last_synced_fps: Option<u32> = Some(live_cfg.target_fps);
        let mut last_synced_config_mtime = last_config_mtime;
        let mut configured_vulkan = live_cfg.rendering_api == crate::config::RenderingApi::Vulkan;
        let mut last_cfg_poll = Instant::now();
        let mut last_qos_guard = Instant::now();
        let mut last_full_qos_discovery = Instant::now();

        // Engage session-scoped zero-downgrade runtime pacing for Studio & Play-Solo child processes
        // while preserving any active bounded startup HIGH_PRIORITY_CLASS burst until Studio finishes booting.
        let mut startup_burst_active = Self::should_activate_startup_burst(
            safe_mode,
            live_cfg.high_priority_process,
            crate::launcher::perf_runtime::logical_processor_count(),
        );
        let mut startup_burst_step_down_attempts: u8 = 0;
        if safe_mode {
            crate::launcher::process::apply_process_qos(studio_pid, false);
        } else {
            crate::launcher::process::apply_lossless_process_qos_with_burst(
                studio_pid,
                &live_cfg,
                startup_burst_active,
            );
        }
        let mut power_guard_attempted = !safe_mode && live_cfg.auto_best_performance_power;
        let mut power_guard = if !safe_mode {
            Some(crate::launcher::perf_runtime::SessionPowerGuard::enter(
                live_cfg.auto_best_performance_power,
            ))
        } else {
            None
        };
        let adlx_guard = if !safe_mode {
            Some(
                crate::launcher::gpu_driver::amd_adlx::AmdAdlxSessionGuard::enter(
                    &live_cfg,
                    crate::launcher::display::DisplayManager::get_max_refresh_rate(),
                ),
            )
        } else {
            None
        };
        let mut mouse_guard_attempted = !safe_mode && live_cfg.disable_mouse_accel_while_playing;
        let mut mouse_guard = if !safe_mode {
            Some(
                crate::launcher::perf_runtime::SessionMouseAccelGuard::enter(
                    live_cfg.disable_mouse_accel_while_playing,
                ),
            )
        } else {
            None
        };
        let mut gamemode_guard_attempted = !safe_mode && live_cfg.auto_windows_game_mode;
        let mut game_mode_guard = if !safe_mode {
            Some(crate::launcher::perf_runtime::SessionGameModeGuard::enter(
                live_cfg.auto_windows_game_mode,
            ))
        } else {
            None
        };
        let mut timer_active = false;
        let mut timer_sub_ms = !safe_mode && live_cfg.sub_ms_timer_enabled;
        if !safe_mode && live_cfg.high_res_timer_enabled {
            crate::launcher::process::enable_high_resolution_timer_with_mode(timer_sub_ms);
            timer_active = true;
        }
        let mut cursor_overlay_sig =
            crate::ui::cursor_overlay::cursor_overlay_config_signature(&live_cfg);
        let mut cursor_overlay = if !safe_mode
            && crate::mods::asset_manager::AssetModManager::should_use_cursor_overlay(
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

        let mut rpc_worker = DiscordRpcWorker::new();
        let mut rpc_active = false;
        let mut last_sent_client_id = Self::effective_client_id(&live_cfg).to_string();
        let mut last_sent_detail = Self::effective_studio_detail(&live_cfg);
        if live_cfg.enable_discord_rpc && live_cfg.discord_enable_studio_rpc {
            let payload = Self::build_studio_activity_payload(studio_pid, start_time, &live_cfg);
            rpc_worker.update_activity(&last_sent_client_id, payload.to_string(), studio_pid);
            rpc_active = true;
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
            let studio_wait_ms: u32 = if startup_burst_active { 500 } else { 2000 };
            let exited = {
                #[cfg(windows)]
                {
                    if !proc_wait_handle.is_null() {
                        use windows_sys::Win32::System::Threading::WaitForSingleObject;
                        // Kernel wait wakes at 0 ms on Studio exit; 500 ms during <=6s startup burst,
                        // relaxing to 2000 ms steady-state config poll cadence once stepped down.
                        unsafe { WaitForSingleObject(proc_wait_handle, studio_wait_ms) == 0 }
                    } else {
                        if !Self::is_process_running(studio_pid) {
                            true
                        } else {
                            thread::sleep(Duration::from_millis(if startup_burst_active {
                                500
                            } else {
                                1000
                            }));
                            false
                        }
                    }
                }
                #[cfg(not(windows))]
                {
                    if !Self::is_process_running(studio_pid) {
                        true
                    } else {
                        thread::sleep(Duration::from_millis(if startup_burst_active {
                            500
                        } else {
                            1000
                        }));
                        false
                    }
                }
            };
            if exited {
                break;
            }

            let mut config_changed = false;
            if last_cfg_poll.elapsed() >= Duration::from_secs(2) {
                last_cfg_poll = Instant::now();
                let current_meta = Self::read_config_file_meta();
                if current_meta.is_some() && current_meta != last_config_mtime {
                    last_config_mtime = current_meta;
                    live_cfg = AppConfig::load();
                    config_changed = true;
                    if !safe_mode {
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
                }
            }

            // Step down bounded startup HIGH_PRIORITY_CLASS burst once Studio shows a visible window or 6s elapses
            if startup_burst_active
                && Self::should_step_down_startup_burst(
                    studio_monitor_start.elapsed(),
                    crate::launcher::process::process_has_visible_window(studio_pid),
                )
            {
                startup_burst_step_down_attempts =
                    startup_burst_step_down_attempts.saturating_add(1);
                if crate::launcher::process::step_down_startup_priority_burst(
                    studio_pid,
                    live_cfg.high_priority_process,
                ) || startup_burst_step_down_attempts >= 5
                {
                    startup_burst_active = false;
                }
            }

            if config_changed && !safe_mode {
                let reset_prio = prev_high_priority && !live_cfg.high_priority_process;
                let reset_cpu = prev_pin_p_cores && !live_cfg.pin_p_cores_enabled;
                if reset_prio || reset_cpu {
                    let _ = crate::launcher::process::reset_process_qos_to_normal(
                        studio_pid,
                        reset_prio,
                        reset_cpu,
                    );
                }
                prev_high_priority = live_cfg.high_priority_process;
                prev_pin_p_cores = live_cfg.pin_p_cores_enabled;
            }

            // Re-assert Studio & Play-Solo HighQoS, memory priority, P-core pinning, and timer pacing
            // regardless of whether Discord Studio RPC is enabled (4s during first 12s launch ramp,
            // then 15s steady-state; applies immediately on config change).
            let studio_qos_interval = if studio_monitor_start.elapsed() < Duration::from_secs(12) {
                Duration::from_secs(4)
            } else {
                Duration::from_secs(15)
            };
            if !safe_mode && (config_changed || last_qos_guard.elapsed() >= studio_qos_interval) {
                last_qos_guard = Instant::now();
                let allow_full = crate::launcher::process::should_run_full_qos_discovery(
                    Some(studio_pid),
                    last_full_qos_discovery.elapsed().as_secs(),
                );
                if allow_full {
                    last_full_qos_discovery = Instant::now();
                }
                Self::guard_fps_and_power_qos(
                    &live_cfg,
                    last_config_mtime,
                    &mut last_synced_fps,
                    &mut last_synced_config_mtime,
                    Some(studio_pid),
                    true,
                    &mut configured_vulkan,
                    allow_full,
                    startup_burst_active,
                );
                if live_cfg.auto_best_performance_power {
                    if !power_guard_attempted {
                        power_guard_attempted = true;
                        power_guard = Some(
                            crate::launcher::perf_runtime::SessionPowerGuard::enter(true),
                        );
                    }
                } else {
                    power_guard_attempted = false;
                    if let Some(ref mut g) = power_guard {
                        g.release_now();
                    }
                }
                if live_cfg.disable_mouse_accel_while_playing {
                    if !mouse_guard_attempted {
                        mouse_guard_attempted = true;
                        mouse_guard = Some(
                            crate::launcher::perf_runtime::SessionMouseAccelGuard::enter(true),
                        );
                    }
                } else {
                    mouse_guard_attempted = false;
                    if let Some(ref mut g) = mouse_guard {
                        g.release_now();
                    }
                }
                if live_cfg.auto_windows_game_mode {
                    if !gamemode_guard_attempted {
                        gamemode_guard_attempted = true;
                        game_mode_guard = Some(
                            crate::launcher::perf_runtime::SessionGameModeGuard::enter(true),
                        );
                    }
                } else {
                    gamemode_guard_attempted = false;
                    if let Some(ref mut g) = game_mode_guard {
                        g.release_now();
                    }
                }
                if live_cfg.high_res_timer_enabled {
                    if !timer_active || timer_sub_ms != live_cfg.sub_ms_timer_enabled {
                        if timer_active {
                            crate::launcher::process::disable_high_resolution_timer_with_mode(
                                timer_sub_ms,
                            );
                        }
                        timer_sub_ms = live_cfg.sub_ms_timer_enabled;
                        crate::launcher::process::enable_high_resolution_timer_with_mode(
                            timer_sub_ms,
                        );
                        timer_active = true;
                    }
                } else if timer_active {
                    crate::launcher::process::disable_high_resolution_timer_with_mode(timer_sub_ms);
                    timer_active = false;
                }
            }

            if !live_cfg.enable_discord_rpc || !live_cfg.discord_enable_studio_rpc {
                if rpc_active {
                    rpc_worker.clear_activity(studio_pid);
                    rpc_active = false;
                }
                continue;
            }

            let active_client_id = Self::effective_client_id(&live_cfg);
            let desired_detail = Self::effective_studio_detail(&live_cfg);
            if !rpc_active || active_client_id != last_sent_client_id || desired_detail != last_sent_detail {
                let payload = Self::build_studio_activity_payload(studio_pid, start_time, &live_cfg);
                rpc_worker.update_activity(active_client_id, payload.to_string(), studio_pid);
                rpc_active = true;
                last_sent_client_id = active_client_id.to_string();
                last_sent_detail = desired_detail;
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
            crate::launcher::process::disable_high_resolution_timer_with_mode(timer_sub_ms);
        }
        let studio_exit_cfg = crate::config::AppConfig::load();
        let mut pending_crash_notify: Option<PendingCrashNotify> = None;
        if !crate::launcher::gpu_driver::is_test_harness_active()
            && studio_exit_cfg.enable_crash_reports
        {
            thread::sleep(crash_capture_flush_delay(studio_exit_code));
            let ctx = crate::launcher::crash_reports::CrashCaptureContext {
                target: crate::launcher::crash_reports::CrashTarget::RobloxStudio,
                pid: studio_pid,
                exit_code: studio_exit_code,
                session_start: studio_session_start,
                was_intentional_cleanup:
                    crate::launcher::process::was_intentional_roblox_kill_recent(
                        Duration::from_secs(5),
                    ),
                safe_mode,
                place_id: None,
                job_id: None,
                known_log_path: None,
            };
            if let Some(report) =
                crate::launcher::crash_reports::CrashReportManager::capture_if_crashed(
                    &ctx,
                    &studio_exit_cfg,
                )
            {
                pending_crash_notify = Some(PendingCrashNotify::start(
                    "Roblox Studio Crash Report Saved",
                    report,
                    studio_exit_cfg.auto_send_crash_reports,
                ));
            }
        }
        rpc_worker.shutdown(if rpc_active { Some(studio_pid) } else { None });
        crate::launcher::process::invalidate_process_cache();
        if !crate::launcher::process::is_roblox_studio_running() {
            for studio_dir in crate::launcher::updater::RobloxUpdater::get_all_installed_studio_dirs() {
                let _ = crate::fastflags::manager::FastFlagManager::restore_version_flags_from_safe_mode(
                    &studio_dir,
                    true,
                );
            }
        }
        drop(game_mode_guard);
        drop(mouse_guard);
        drop(adlx_guard);
        drop(power_guard);
        if let Some(pending) = pending_crash_notify {
            pending.finish_and_notify();
        }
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
    /// Probes `\\.\pipe\discord-ipc-0`..`9` via O(1) `WaitNamedPipeW` FIRST to avoid global
    /// `TH32CS_SNAPPROCESS` snapshots when Discord is running normally, falling back to
    /// process enumeration for custom firewall rules or restricted tokens.
    pub fn probe_discord_pipe_sync() -> bool {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::GetLastError;
            use windows_sys::Win32::System::Pipes::WaitNamedPipeW;

            let pipe_exists_or_busy = |wide: *const u16| -> bool {
                unsafe {
                    if WaitNamedPipeW(wide, 0) != 0 {
                        return true;
                    }
                    let err = GetLastError();
                    // 231 = ERROR_PIPE_BUSY
                    // 121 = ERROR_SEM_TIMEOUT
                    // 5   = ERROR_ACCESS_DENIED (locked-down named pipe / custom firewall / restricted token)
                    // 32  = ERROR_SHARING_VIOLATION
                    // 0   = ERROR_SUCCESS
                    err == 231 || err == 121 || err == 5 || err == 32 || err == 0
                }
            };

            let mut pipe_wide: [u16; 23] = [
                b'\\' as u16, b'\\' as u16, b'.' as u16, b'\\' as u16, b'p' as u16, b'i' as u16,
                b'p' as u16, b'e' as u16, b'\\' as u16, b'd' as u16, b'i' as u16, b's' as u16,
                b'c' as u16, b'o' as u16, b'r' as u16, b'd' as u16, b'-' as u16, b'i' as u16,
                b'p' as u16, b'c' as u16, b'-' as u16, b'0' as u16, 0,
            ];
            for i in 0u8..10 {
                pipe_wide[21] = (b'0' + i) as u16;
                if pipe_exists_or_busy(pipe_wide.as_ptr()) {
                    return true;
                }
            }

            if Self::is_discord_process_running() {
                return true;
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

    fn peek_bytes_available(pipe: &File) -> std::io::Result<u32> {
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
                Ok(bytes_avail)
            } else {
                Err(std::io::Error::last_os_error())
            }
        }
    }

    fn drain_pending_pipe_bytes(pipe: &mut File) -> std::io::Result<()> {
        let mut scratch = [0u8; 4096];
        let mut drained = 0usize;
        while drained < MAX_DISCORD_IPC_FRAME_BYTES {
            let avail = Self::peek_bytes_available(pipe)? as usize;
            if avail == 0 {
                break;
            }
            let to_read = avail
                .min(scratch.len())
                .min(MAX_DISCORD_IPC_FRAME_BYTES - drained);
            let n = pipe.read(&mut scratch[..to_read])?;
            if n == 0 {
                break;
            }
            drained += n;
        }
        Ok(())
    }

    fn read_frame_timeout(pipe: &mut File, timeout: Duration) -> std::io::Result<(u32, String)> {
        let start = Instant::now();
        while Self::peek_bytes_available(pipe)? < 8 {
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
        if len > MAX_DISCORD_IPC_FRAME_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "Discord IPC frame size ({} bytes) exceeds 64 KiB cap",
                    len
                ),
            ));
        }

        let payload_start = Instant::now();
        while (Self::peek_bytes_available(pipe)? as usize) < len {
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
        // Drain pending unread Discord response frames before writing so the named pipe buffer
        // never fills and deadlocks, and broken pipes fail immediately.
        Self::drain_pending_pipe_bytes(pipe)?;

        let len = json_str.len() as u32;
        let mut header = [0u8; 8];
        header[0..4].copy_from_slice(&opcode.to_le_bytes());
        header[4..8].copy_from_slice(&len.to_le_bytes());

        pipe.write_all(&header)?;
        pipe.write_all(json_str.as_bytes())?;
        pipe.flush()?;
        Ok(())
    }

    pub(crate) fn extract_place_id(line: &str) -> Option<u64> {
        if !line
            .as_bytes()
            .windows(5)
            .any(|w| w.eq_ignore_ascii_case(b"place"))
        {
            return None;
        }
        let lower = line.to_ascii_lowercase();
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

pub(crate) struct LogTailer {
    current_file_path: Option<PathBuf>,
    open_file: Option<(PathBuf, File)>,
    file_offset: u64,
    min_log_time: SystemTime,
    target_pid: Option<u32>,
    session_start: SystemTime,
    verified_for_pid: bool,
    last_unverified_scan: Option<Instant>,
    read_buffer: Vec<u8>,
}

impl LogTailer {
    #[allow(dead_code)]
    fn new(min_log_time: SystemTime) -> Self {
        Self {
            current_file_path: None,
            open_file: None,
            file_offset: 0,
            min_log_time,
            target_pid: None,
            session_start: min_log_time,
            verified_for_pid: false,
            last_unverified_scan: None,
            read_buffer: Vec::with_capacity(4096),
        }
    }

    fn new_for_session(min_log_time: SystemTime, session_start: SystemTime, target_pid: Option<u32>) -> Self {
        Self {
            current_file_path: None,
            open_file: None,
            file_offset: 0,
            min_log_time,
            target_pid,
            session_start,
            verified_for_pid: false,
            last_unverified_scan: None,
            read_buffer: Vec::with_capacity(4096),
        }
    }

    /// Parses UTC creation time from standard Roblox log filename:
    /// e.g. "0.741.0.7411058_20261006T034100Z_Player_86AA1_last.log"
    pub(crate) fn parse_roblox_log_filename_time(path: &Path) -> Option<SystemTime> {
        let name = path.file_name()?.to_str()?;
        let idx = name.find('_')?;
        let rem = &name[idx + 1..];
        let end_idx = rem.find('_')?;
        let ts_str = &rem[..end_idx];
        if ts_str.len() == 16 && ts_str.ends_with('Z') && ts_str.is_ascii() {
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

    fn parse_line_tid(line: &str) -> Option<u32> {
        let mut parts = line.split(',');
        let _ts = parts.next()?;
        let _up = parts.next()?;
        let hex_tid = parts.next()?;
        let tid = u32::from_str_radix(hex_tid.trim(), 16).ok()?;
        if tid > 0 { Some(tid) } else { None }
    }

    /// Extracts distinct hexadecimal thread IDs from BOTH the head 4 KB AND tail 8 KB of a
    /// Roblox log so `--watch` and live recovery match active worker threads even long after
    /// Roblox's early bootstrap TIDs have exited.
    pub(crate) fn extract_log_thread_ids(path: &Path) -> Vec<u32> {
        const HEAD_BYTES: usize = 4096;
        const TAIL_BYTES: u64 = 8192;
        const MAX_TIDS: usize = 32;

        let Ok(mut file) = File::open(path) else {
            return Vec::new();
        };
        let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);
        let mut tids = Vec::with_capacity(12);

        let mut head_buf = [0u8; HEAD_BYTES];
        if let Ok(n) = file.read(&mut head_buf) {
            let text = String::from_utf8_lossy(&head_buf[..n]);
            for line in text.lines().take(40) {
                if let Some(tid) = Self::parse_line_tid(line) {
                    if !tids.contains(&tid) {
                        tids.push(tid);
                        if tids.len() >= MAX_TIDS {
                            return tids;
                        }
                    }
                }
            }
        }

        if file_len > HEAD_BYTES as u64 {
            let tail_start = file_len.saturating_sub(TAIL_BYTES);
            if file.seek(SeekFrom::Start(tail_start)).is_ok() {
                let mut tail_buf = Vec::with_capacity(TAIL_BYTES as usize);
                if std::io::Read::by_ref(&mut file).take(TAIL_BYTES).read_to_end(&mut tail_buf).is_ok() {
                    let slice = if tail_start > 0 {
                        tail_buf
                            .iter()
                            .position(|&b| b == b'\n')
                            .map(|p| &tail_buf[p + 1..])
                            .unwrap_or(&tail_buf[..])
                    } else {
                        &tail_buf[..]
                    };
                    let tail_text = String::from_utf8_lossy(slice);
                    for line in tail_text.lines().rev().take(80) {
                        if let Some(tid) = Self::parse_line_tid(line) {
                            if !tids.contains(&tid) {
                                tids.push(tid);
                                if tids.len() >= MAX_TIDS {
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }

        tids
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
        // Fast path BEFORE taking a global TH32CS_SNAPTHREAD snapshot: once the PID's own log
        // is verified and still present on disk, return immediately with zero thread enumeration.
        if self.is_verified_for_pid() {
            if let Some(ref path) = self.current_file_path {
                if path.exists() {
                    return Some(path.clone());
                }
            }
        }

        // Throttle unverified directory + TH32CS_SNAPTHREAD scans to every 2.5s once a candidate
        // log is attached (or after the initial boot window) to eliminate repeated 150ms scans.
        if !self.is_verified_for_pid() {
            if let Some(last_scan) = self.last_unverified_scan {
                if last_scan.elapsed() < Duration::from_millis(2500) {
                    if let Some(ref path) = self.current_file_path {
                        if path.exists() {
                            return Some(path.clone());
                        }
                    }
                }
            }
            self.last_unverified_scan = Some(Instant::now());
        }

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

                // Check exact thread ID match against target PID across the log's active thread IDs
                if !target_threads.is_empty() {
                    let log_tids = Self::extract_log_thread_ids(&path);
                    if log_tids.iter().any(|tid| target_threads.contains(tid)) {
                        exact_match = Some((path.clone(), file_name.to_string()));
                        break;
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
                self.open_file = None;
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
                self.open_file = None;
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

    /// Streams newly appended complete log lines in bounded `<= 128 KB` chunks without
    /// allocating an intermediate `Vec<String>`, and shrinks `read_buffer` back to `16 KB`
    /// after bursts so long-running watchers never retain multi-megabyte log buffers.
    fn for_each_new_line(&mut self, mut on_line: impl FnMut(&str, bool)) -> bool {
        const LOG_READ_CHUNK_MAX_BYTES: usize = 128 * 1024;
        const LOG_READ_BUF_SHRINK_THRESHOLD: usize = 64 * 1024;
        const LOG_READ_BUF_SHRINK_TARGET: usize = 16 * 1024;

        let Some(latest) = self.find_latest_log() else {
            return false;
        };

        if self.current_file_path.as_ref() != Some(&latest) {
            self.current_file_path = Some(latest.clone());
            self.file_offset = 0;
            self.open_file = None;
        }

        let need_reopen = match self.open_file {
            Some((ref open_path, _)) => open_path != &latest,
            None => true,
        };
        if need_reopen {
            let Ok(opened) = File::open(&latest) else {
                return false;
            };
            self.open_file = Some((latest.clone(), opened));
        }

        let file_len = match self.open_file.as_ref().and_then(|(_, f)| f.metadata().ok()) {
            Some(meta) => meta.len(),
            None => {
                let Ok(opened) = File::open(&latest) else {
                    return false;
                };
                let Ok(meta) = opened.metadata() else {
                    return false;
                };
                let len = meta.len();
                self.open_file = Some((latest.clone(), opened));
                len
            }
        };

        if file_len < self.file_offset {
            self.file_offset = 0;
            match File::open(&latest) {
                Ok(opened) => self.open_file = Some((latest.clone(), opened)),
                Err(_) => {
                    self.open_file = None;
                    return false;
                }
            }
            if file_len == 0 {
                return false;
            }
        } else if file_len == self.file_offset {
            return false;
        }

        if let Some((_, file)) = self.open_file.as_mut() {
            if file.seek(SeekFrom::Start(self.file_offset)).is_err() {
                let Ok(mut reopened) = File::open(&latest) else {
                    return false;
                };
                if reopened.seek(SeekFrom::Start(self.file_offset)).is_err() {
                    return false;
                }
                self.open_file = Some((latest.clone(), reopened));
            }
        }

        let mut saw_any = false;
        loop {
            let Some((_, file)) = self.open_file.as_mut() else {
                break;
            };
            self.read_buffer.clear();
            let read_res = std::io::Read::by_ref(file)
                .take(LOG_READ_CHUNK_MAX_BYTES as u64)
                .read_to_end(&mut self.read_buffer);
            if read_res.is_err() {
                self.open_file = None;
                break;
            }
            if self.read_buffer.is_empty() {
                break;
            }

            let (valid_len, reached_incomplete_tail) =
                if let Some(last_nl) = self.read_buffer.iter().rposition(|&b| b == b'\n') {
                    (last_nl + 1, false)
                } else if self.read_buffer.len() >= LOG_READ_CHUNK_MAX_BYTES {
                    // Single line exceeded chunk cap: emit chunk so offset never stalls.
                    (self.read_buffer.len(), false)
                } else {
                    (0, true)
                };

            if reached_incomplete_tail || valid_len == 0 {
                break;
            }

            let consumed_full_chunk = valid_len == self.read_buffer.len();
            self.file_offset += valid_len as u64;

            let content = String::from_utf8_lossy(&self.read_buffer[..valid_len]);
            let mut effective_verified = self.is_verified_for_pid();
            if !effective_verified {
                if let Some(target_pid) = self.target_pid {
                    let mut chunk_tids: Vec<u32> = Vec::new();
                    for line in content.lines() {
                        if let Some(tid) = Self::parse_line_tid(line) {
                            if !chunk_tids.contains(&tid) {
                                chunk_tids.push(tid);
                                if chunk_tids.len() >= 16 {
                                    break;
                                }
                            }
                        }
                    }
                    if !chunk_tids.is_empty() {
                        let proc_tids = DiscordRpc::get_process_threads(target_pid);
                        if chunk_tids.iter().any(|t| proc_tids.contains(t)) {
                            self.verified_for_pid = true;
                            effective_verified = true;
                            if let Some(fname) = latest.file_name().and_then(|n| n.to_str()) {
                                crate::launcher::server_tracker::ActiveServerState::claim_log_file(
                                    target_pid,
                                    fname,
                                );
                            }
                        }
                    }
                }
            }
            for line in content.lines() {
                saw_any = true;
                on_line(line, effective_verified);
            }

            if !consumed_full_chunk {
                if let Some((_, file)) = self.open_file.as_mut() {
                    let _ = file.seek(SeekFrom::Start(self.file_offset));
                }
            }

            if self.read_buffer.len() < LOG_READ_CHUNK_MAX_BYTES || self.file_offset >= file_len {
                break;
            }
        }

        self.read_buffer.clear();
        if self.read_buffer.capacity() > LOG_READ_BUF_SHRINK_THRESHOLD {
            self.read_buffer.shrink_to(LOG_READ_BUF_SHRINK_TARGET);
        }

        saw_any
    }

    #[cfg(test)]
    fn read_new_lines(&mut self) -> Option<Vec<String>> {
        let mut lines = Vec::new();
        self.for_each_new_line(|line, _| lines.push(line.to_string()));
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

    #[test]
    fn test_log_tailer_verified_pid_fast_path_and_persistent_handle() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_log_tailer_fast_path_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let log_path = temp_dir.join("0.745.0.7450000_20261115T183430Z_Player_FAST01_last.log");
        fs::write(&log_path, "line one\n").unwrap();

        let now = SystemTime::now();
        let mut tailer = LogTailer::new_for_session(now, now, Some(999_999));
        tailer.current_file_path = Some(log_path.clone());
        tailer.verified_for_pid = true;

        // Verified PID fast path returns immediately before touching global thread snapshots or logs_dir
        assert_eq!(tailer.find_latest_log().as_ref(), Some(&log_path));

        // First read opens persistent handle and reads initial line
        assert_eq!(tailer.read_new_lines(), Some(vec!["line one".to_string()]));
        assert!(tailer.open_file.is_some());

        // Steady-state poll with unchanged size returns None while keeping persistent handle open
        assert_eq!(tailer.read_new_lines(), None);
        assert!(tailer.open_file.is_some());

        // Appending new lines is detected cleanly through the persistent handle
        {
            let mut f = OpenOptions::new().append(true).open(&log_path).unwrap();
            writeln!(f, "line two").unwrap();
        }
        assert_eq!(tailer.read_new_lines(), Some(vec!["line two".to_string()]));

        // Truncating the file resets file_offset cleanly and re-reads from byte 0
        fs::write(&log_path, "fresh\n").unwrap();
        assert_eq!(tailer.read_new_lines(), Some(vec!["fresh".to_string()]));

        drop(tailer);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_swapchain_recovery_tracker_short_circuits_when_vulkan_inactive() {
        let mut tracker = SwapchainRecoveryTracker::default();

        // Non-Vulkan (configured_vulkan=false, vulkan_active=false) short-circuits immediately
        tracker.tick_with_window_state(0, false, Some(true));
        assert!(
            !tracker.was_minimized,
            "Vulkan-inactive short-circuit must return before mutating minimize state"
        );
        assert_eq!(tracker.restore_settle_at, None);

        // Once configured_vulkan is enabled (or Vulkan log line seen), minimize/restore tracks normally
        tracker.tick_with_window_state(0, true, Some(true));
        assert!(tracker.was_minimized);
        tracker.tick_with_window_state(0, true, Some(false));
        assert!(!tracker.was_minimized);
        assert!(tracker.restore_settle_at.is_some());

        // Startup version check 600s gating helper
        assert!(!DiscordRpc::should_run_startup_version_check(1000, 1599));
        assert!(DiscordRpc::should_run_startup_version_check(1000, 1600));
        assert!(DiscordRpc::should_run_startup_version_check(0, 1600));
    }

    #[test]
    fn test_log_tailer_chunked_read_and_buffer_shrinks_after_large_burst() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_log_tailer_chunked_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let log_path = temp_dir.join("0.745.0.7450000_20261115T183430Z_Player_BURST01_last.log");
        // Write > 300 KB across multiple 128 KB chunks plus a partial trailing line without '\n'
        let mut payload = String::with_capacity(320 * 1024);
        for i in 0..4000usize {
            payload.push_str(&format!("line {:04} padding_abcdefghijklmnopqrstuvwxyz_0123456789_xyz\n", i));
        }
        payload.push_str("partial_trailing_line_without_newline");
        fs::write(&log_path, &payload).unwrap();

        let now = SystemTime::now();
        let mut tailer = LogTailer::new_for_session(now, now, Some(999_999));
        tailer.current_file_path = Some(log_path.clone());
        tailer.verified_for_pid = true;

        let mut count = 0usize;
        let mut first = String::new();
        let mut last = String::new();
        let saw = tailer.for_each_new_line(|line, verified| {
            assert!(verified);
            if count == 0 {
                first = line.to_string();
            }
            last = line.to_string();
            count += 1;
        });
        assert!(saw);
        assert_eq!(count, 4000);
        assert!(first.starts_with("line 0000"));
        assert!(last.starts_with("line 3999"));
        assert!(
            tailer.read_buffer.capacity() <= 64 * 1024,
            "read_buffer must shrink after draining large burst, got cap={}",
            tailer.read_buffer.capacity()
        );

        // Finishing the partial trailing line delivers it cleanly with zero duplication
        {
            let mut f = OpenOptions::new().append(true).open(&log_path).unwrap();
            writeln!(f, "_completed").unwrap();
        }
        let next = tailer.read_new_lines();
        assert_eq!(
            next,
            Some(vec!["partial_trailing_line_without_newline_completed".to_string()])
        );

        drop(tailer);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_compute_player_wait_ms_relaxes_only_when_joined_and_stable() {
        // Boot phase (< 15s) stays at 150 ms
        assert_eq!(
            compute_player_wait_ms(Duration::from_secs(5), true, true, false, false),
            150
        );
        // In menu / connecting stays at 150 ms for instant server join detection
        assert_eq!(
            compute_player_wait_ms(Duration::from_secs(60), false, true, false, false),
            150
        );
        // Window closed or shutdown observed stays at 150 ms for crisp cleanup
        assert_eq!(
            compute_player_wait_ms(Duration::from_secs(60), true, false, false, false),
            150
        );
        assert_eq!(
            compute_player_wait_ms(Duration::from_secs(60), true, true, true, false),
            150
        );
        // Pending Vulkan swapchain recovery stays at 150 ms
        assert_eq!(
            compute_player_wait_ms(Duration::from_secs(60), true, true, false, true),
            150
        );
        // Joined, visible, past boot ramp, no exit or Vulkan recovery -> relaxes to 350 ms
        assert_eq!(
            compute_player_wait_ms(Duration::from_secs(60), true, true, false, false),
            350
        );
    }

    #[test]
    fn test_persistent_ping_worker_clean_lifecycle_and_drop() {
        let mut worker = PersistentPingWorker::new();
        assert!(worker.handle.is_none(), "Worker thread must spawn lazily");
        worker.reset_session();
        // Spawn worker lazily with empty IP (no network or disk I/O), reuse single thread, and drop cleanly
        worker.request_ping(None, "");
        assert!(worker.handle.is_some());
        let tid_first = worker.handle.as_ref().map(|h| h.thread().id());
        worker.request_ping(None, "");
        let tid_second = worker.handle.as_ref().map(|h| h.thread().id());
        assert_eq!(tid_first, tid_second, "Must reuse single persistent ping worker thread");
        drop(worker);
    }

    #[test]
    fn test_startup_priority_burst_activation_and_step_down_gates() {
        let min_threads = crate::launcher::fast_launch::STARTUP_PRIORITY_BURST_MIN_THREADS;
        assert!(DiscordRpc::should_activate_startup_burst(false, true, min_threads));
        assert!(DiscordRpc::should_activate_startup_burst(false, true, 16));
        assert!(!DiscordRpc::should_activate_startup_burst(false, true, min_threads - 1));
        assert!(!DiscordRpc::should_activate_startup_burst(true, true, 16));
        assert!(!DiscordRpc::should_activate_startup_burst(false, false, 16));

        // Still active while < 6s and window not yet visible
        assert!(!DiscordRpc::should_step_down_startup_burst(
            Duration::from_millis(5999),
            false
        ));
        // Steps down immediately once visible window appears even at t=0
        assert!(DiscordRpc::should_step_down_startup_burst(
            Duration::from_millis(0),
            true
        ));
        // Steps down at 6s cap even if window not yet visible
        assert!(DiscordRpc::should_step_down_startup_burst(
            Duration::from_secs(6),
            false
        ));
    }

    #[test]
    fn test_unicode_place_id_non_ascii_log_filename_studio_detail_and_teleport_soft_disconnect() {
        // 1. Unicode 'İ' in extract_place_id must never panic
        assert_eq!(
            DiscordRpc::extract_place_id("İİİ placeId:1234567890"),
            Some(1234567890)
        );
        assert_eq!(DiscordRpc::extract_place_id("İİİ no place here"), None);

        // 2. Non-ASCII 16-byte log filename timestamp ending in 'Z' must never panic
        let non_ascii_log = PathBuf::from("0.751.0_ééééééé1Z_Player_123_last.log");
        assert_eq!(LogTailer::parse_roblox_log_filename_time(&non_ascii_log), None);
        let non_ascii_log2 = PathBuf::from("0.751.0_İİİİİİİ1Z_Player_123_last.log");
        assert_eq!(LogTailer::parse_roblox_log_filename_time(&non_ascii_log2), None);

        // 3. < 2-char discord_studio_detail falls back to default label
        let mut cfg = AppConfig::default();
        cfg.discord_studio_detail = "X".to_string();
        assert_eq!(DiscordRpc::effective_studio_detail(&cfg), "Editing in Roblox Studio");
        cfg.discord_studio_detail = "OK".to_string();
        assert_eq!(DiscordRpc::effective_studio_detail(&cfg), "OK");

        // 4. Teleport soft disconnects in same batch OR subsequent batch must NOT wipe InGame IP
        let mut batch_ip: Option<String> = None;
        let mut job_id: Option<String> = Some("04216e0f-0dde-4846".to_string());
        let mut has_join = false;
        let mut has_explicit_join = false;
        let mut has_leave = false;
        let teleport_lines = [
            "2026-10-06T04:50:36.669Z Client:Disconnect",
            "2026-10-06T04:50:36.701Z ! Joining game '04216e0f-0dde-4846' place 117398147513099 at 10.204.7.145",
            "2026-10-06T04:50:36.706Z UDMUX Address = 128.116.127.33, Port = 61938",
            "2026-10-06T04:50:36.767Z Connection lost",
            "2026-10-06T04:50:36.767Z Disconnection Notification. Reason: 285",
            "2026-10-06T04:50:36.783Z Closing connection to 128.116.1.33:58899",
            "2026-10-06T04:50:36.790Z Stopped ping thread",
        ];
        for line in &teleport_lines {
            let _ = apply_batch_connection_line(
                line,
                Some("128.116.1.33"),
                &mut batch_ip,
                &mut job_id,
                &mut has_join,
                &mut has_explicit_join,
                &mut has_leave,
            );
        }
        assert_eq!(batch_ip.as_deref(), Some("128.116.127.33"));
        assert_eq!(job_id.as_deref(), Some("04216e0f-0dde-4846"));
        assert!(!has_leave);

        // Subsequent batch containing only old-socket soft disconnect preserves active InGame server
        let mut batch2_ip: Option<String> = None;
        let mut batch2_join = false;
        let mut batch2_exp_join = false;
        let mut batch2_leave = false;
        apply_batch_connection_line(
            "2026-10-06T04:50:37.100Z Closing connection to 128.116.1.33:58899",
            Some("128.116.127.33"),
            &mut batch2_ip,
            &mut job_id,
            &mut batch2_join,
            &mut batch2_exp_join,
            &mut batch2_leave,
        );
        assert!(!batch2_leave, "old-socket soft disconnect must not wipe active InGame IP");

        // Hard leave line DOES transition to leave
        apply_batch_connection_line(
            "2026-10-06T04:55:00.000Z [FLog::SingleSurfaceApp] leaveUGCGameInternal",
            Some("128.116.127.33"),
            &mut batch2_ip,
            &mut job_id,
            &mut batch2_join,
            &mut batch2_exp_join,
            &mut batch2_leave,
        );
        assert!(batch2_leave);
        assert_eq!(batch2_ip, None);
        assert_eq!(job_id, None);
    }

    #[test]
    fn test_extract_log_thread_ids_reads_head_and_tail_of_large_log() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_tid_head_tail_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        let log_path = temp_dir.join("0.751.0_20261229T010203Z_Player_HT_last.log");

        let mut payload = String::with_capacity(20 * 1024);
        payload.push_str("2026-12-29T01:02:03.000Z,0.100,1111,6 [FLog::Output] boot line\n");
        for i in 0..250 {
            payload.push_str(&format!(
                "2026-12-29T01:02:04.000Z,{}.000,2222,6 [FLog::Graphics] middle padding line {:04} abcdefghijklmnopqrstuvwxyz\n",
                i, i
            ));
        }
        payload.push_str("2026-12-29T01:05:00.000Z,300.000,3333,6 [FLog::Network] late worker thread line\n");
        fs::write(&log_path, &payload).unwrap();

        let tids = LogTailer::extract_log_thread_ids(&log_path);
        assert!(tids.contains(&0x1111), "must include head TID 0x1111");
        assert!(tids.contains(&0x3333), "must include tail TID 0x3333");

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
