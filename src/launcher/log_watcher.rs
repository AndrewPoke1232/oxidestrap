#![allow(dead_code)]

use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LogLevel {
    Info,
    Warning,
    Error,
}

impl LogLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            LogLevel::Info => "Info",
            LogLevel::Warning => "Warning",
            LogLevel::Error => "Error",
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LogEntry {
    pub timestamp: String,
    pub uptime_sec: Option<f64>,
    pub thread_id: Option<u32>,
    pub level: LogLevel,
    pub channel: String,
    pub message: String,
    pub raw: String,
    #[serde(default)]
    pub in_game: bool,
}

impl LogEntry {
    pub fn is_luau_output(&self) -> bool {
        self.channel.eq_ignore_ascii_case("[Output]")
            || self.channel.eq_ignore_ascii_case("[FLog::Output]")
    }

    pub fn format_display(&self) -> String {
        format!("{} [{}] [{}] {}", self.timestamp, self.channel, self.level.as_str(), self.message)
    }
}

/// Parses a single line from a Roblox engine or Luau script log
pub fn parse_log_line(line: &str) -> LogEntry {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let parts: Vec<&str> = trimmed.splitn(4, ',').collect();

    if parts.len() == 4 {
        let ts = parts[0].trim().to_string();
        let uptime = parts[1].trim().parse::<f64>().ok();
        let tid = u32::from_str_radix(parts[2].trim(), 16).ok();

        let remainder = parts[3].trim_start();
        let mut level = LogLevel::Info;
        let mut message_start = remainder;

        // Check level prefix: legacy "1 [Output]"/"2 [Warn]"/"3 [Err]" OR modern "6,Info [FLog::...]"/"6,Warning ..."/"6,Error ..."
        if let Some(first_char) = remainder.chars().next() {
            if first_char.is_ascii_digit() {
                level = match first_char {
                    '2' => LogLevel::Warning,
                    '3' => LogLevel::Error,
                    _ => LogLevel::Info,
                };
                if remainder.len() > 1 && remainder.as_bytes()[1] == b',' {
                    let after_comma = remainder[2..].trim_start();
                    if let Some(rest) = after_comma.strip_prefix("Error") {
                        level = LogLevel::Error;
                        message_start = rest.trim_start();
                    } else if let Some(rest) = after_comma.strip_prefix("Warning") {
                        level = LogLevel::Warning;
                        message_start = rest.trim_start();
                    } else if let Some(rest) = after_comma.strip_prefix("Info") {
                        level = LogLevel::Info;
                        message_start = rest.trim_start();
                    } else {
                        message_start = after_comma;
                    }
                } else if remainder.len() > 1 && remainder.as_bytes()[1] == b' ' {
                    message_start = remainder[2..].trim_start();
                }
            }
        }

        // Parse channel tag, e.g. [Output] or [FLog::Network]
        let (channel, message) = if message_start.starts_with('[') {
            if let Some(close_bracket) = message_start.find(']') {
                let chan = &message_start[..=close_bracket];
                let msg = message_start[close_bracket + 1..].trim_start();
                (chan.to_string(), msg.to_string())
            } else {
                ("[Output]".to_string(), message_start.to_string())
            }
        } else {
            ("[Output]".to_string(), message_start.to_string())
        };

        LogEntry {
            timestamp: ts,
            uptime_sec: uptime,
            thread_id: tid,
            level,
            channel,
            message,
            raw: trimmed.to_string(),
            in_game: false,
        }
    } else {
        // Fallback for stack traces or unformatted output lines
        let lower = trimmed.to_ascii_lowercase();
        let level = if lower.contains("error")
            || lower.contains("failed")
            || lower.contains("exception")
            || lower.contains("attempt to")
            || lower.contains("syntax error")
            || lower.contains("stack begin")
        {
            LogLevel::Error
        } else if lower.contains("warn") {
            LogLevel::Warning
        } else {
            LogLevel::Info
        };

        LogEntry {
            timestamp: String::new(),
            uptime_sec: None,
            thread_id: None,
            level,
            channel: "[Output]".to_string(),
            message: trimmed.to_string(),
            raw: trimmed.to_string(),
            in_game: false,
        }
    }
}

/// Updates tracked in-game state for a live Player or Studio log stream.
/// Returns `true` while inside an active Player UGC game or Studio Play/Server test.
pub fn update_in_game_state(line: &str, in_game: &mut bool) {
    if line.contains("StudioGameStateType_Edit")
        || line.contains("StudioGameStateType_Null")
        || line.contains("setStage: (stage:LuaApp)")
        || line.contains("setStage: (stage:InitializedLuaApp)")
        || line.contains("setStage: (stage:None)")
        || line.contains("setStage: (stage:Native)")
        || line.contains("leaveUGCGameInternal")
        || line.contains("returnToLuaApp")
        || line.contains("destroyLuaApp")
        || line.contains("Disconnected from server")
    {
        *in_game = false;
        return;
    }

    if line.contains("setStage: (stage:UGCGame)")
        || line.contains("launchUGCGame")
        || line.contains("! Joining game")
        || line.contains("UDMUX Address =")
        || line.contains("Connection accepted from")
        || line.contains("StudioGameStateType_PlayClient")
        || line.contains("StudioGameStateType_PlayServer")
        || line.contains("StudioGameStateType_StandaloneLaunch")
        || line.contains("PlaySoloInit")
        || line.contains("PlaySoloLoadServer")
    {
        *in_game = true;
    }
}

/// Parses a streamed log line with active game-session awareness.
/// Out-of-game Luau `[Output]`/`[FLog::Output]` lines return `None` so idle menu or
/// Studio-Edit chatter never enters Luau output capture, while engine Info/Warning/Error
/// logs are always preserved.
pub fn process_log_stream_line(line: &str, in_game_session: &mut bool) -> Option<LogEntry> {
    if line.trim().is_empty() {
        return None;
    }
    update_in_game_state(line, in_game_session);
    let mut entry = parse_log_line(line);
    entry.in_game = *in_game_session;
    if entry.is_luau_output() && !*in_game_session {
        return None;
    }
    Some(entry)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LogSourceType {
    Player,
    Studio,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LogTargetFilter {
    Auto,
    PlayerOnly,
    StudioOnly,
}

pub fn classify_log_file(path: &Path) -> LogSourceType {
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        let lower = name.to_ascii_lowercase();
        if lower.contains("studio") {
            return LogSourceType::Studio;
        }
        if lower.contains("player") {
            return LogSourceType::Player;
        }
    }
    LogSourceType::Unknown
}

fn is_target_process_running(filter: LogTargetFilter) -> bool {
    match filter {
        LogTargetFilter::Auto => {
            let (player_pids, studio_pids) =
                crate::launcher::process::find_player_and_studio_pids_single_snapshot();
            !player_pids.is_empty() || !studio_pids.is_empty()
        }
        LogTargetFilter::PlayerOnly => crate::launcher::process::is_roblox_running(),
        LogTargetFilter::StudioOnly => crate::launcher::process::is_roblox_studio_running(),
    }
}

fn find_latest_roblox_log_with_proc_state(
    logs_dir: &Path,
    filter: LogTargetFilter,
    player_running: bool,
    studio_running: bool,
) -> Option<PathBuf> {
    if !logs_dir.is_dir() {
        return None;
    }

    let mut latest_any: Option<(PathBuf, std::time::SystemTime)> = None;
    let mut latest_player: Option<(PathBuf, std::time::SystemTime)> = None;
    let mut latest_studio: Option<(PathBuf, std::time::SystemTime)> = None;

    if let Ok(entries) = std::fs::read_dir(logs_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                if let Some(ext) = path.extension() {
                    if ext.eq_ignore_ascii_case("log") {
                        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                            if name.to_ascii_lowercase().contains("crashhandler") {
                                continue;
                            }
                        }
                        if let Ok(meta) = entry.metadata() {
                            if let Ok(mod_time) = meta.modified() {
                                if latest_any.as_ref().map_or(true, |(_, t)| mod_time > *t) {
                                    latest_any = Some((path.clone(), mod_time));
                                }
                                match classify_log_file(&path) {
                                    LogSourceType::Studio => {
                                        if latest_studio.as_ref().map_or(true, |(_, t)| mod_time > *t) {
                                            latest_studio = Some((path, mod_time));
                                        }
                                    }
                                    LogSourceType::Player => {
                                        if latest_player.as_ref().map_or(true, |(_, t)| mod_time > *t) {
                                            latest_player = Some((path, mod_time));
                                        }
                                    }
                                    LogSourceType::Unknown => {}
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    match filter {
        LogTargetFilter::StudioOnly => latest_studio.map(|(p, _)| p),
        LogTargetFilter::PlayerOnly => latest_player.map(|(p, _)| p),
        LogTargetFilter::Auto => {
            if studio_running && !player_running {
                if let Some((studio_path, _)) = latest_studio {
                    return Some(studio_path);
                }
            } else if player_running && !studio_running {
                if let Some((player_path, _)) = latest_player {
                    return Some(player_path);
                }
            }
            latest_any.map(|(p, _)| p)
        }
    }
}

/// Locates the most recently modified active Roblox or Roblox Studio log file in a directory,
/// honoring an explicit `LogTargetFilter` (`Auto`, `PlayerOnly`, or `StudioOnly`).
pub fn find_latest_roblox_log_with_filter(logs_dir: &Path, filter: LogTargetFilter) -> Option<PathBuf> {
    if !logs_dir.is_dir() {
        return None;
    }

    // Skip unused ToolHelp32 process snapshots when filter pins PlayerOnly or StudioOnly
    let (player_running, studio_running) = match filter {
        LogTargetFilter::Auto => {
            let (player_pids, studio_pids) =
                crate::launcher::process::find_player_and_studio_pids_single_snapshot();
            (!player_pids.is_empty(), !studio_pids.is_empty())
        }
        LogTargetFilter::PlayerOnly | LogTargetFilter::StudioOnly => (false, false),
    };

    find_latest_roblox_log_with_proc_state(logs_dir, filter, player_running, studio_running)
}

/// Locates the most recently modified active Roblox or Roblox Studio log file in a directory.
/// When Roblox Studio is actively running and Roblox Player is not, prioritizes Studio logs so
/// live place editing and Play Solo output sync immediately to the Developer Console.
pub fn find_latest_roblox_log(logs_dir: &Path) -> Option<PathBuf> {
    find_latest_roblox_log_with_filter(logs_dir, LogTargetFilter::Auto)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogSearchOptions {
    pub level_filter: Option<LogLevel>,
    pub channel_filter: Option<String>,
    pub exclude_luau_output: bool,
    pub luau_in_game_only: bool,
    pub case_sensitive: bool,
    pub use_regex: bool,
}

#[derive(Debug, Clone)]
struct LogMirrorSummaryCache {
    generation: u64,
    error_count: usize,
    warning_count: usize,
    channels: Vec<(String, usize)>,
}

impl Default for LogMirrorSummaryCache {
    fn default() -> Self {
        Self {
            generation: u64::MAX,
            error_count: 0,
            warning_count: 0,
            channels: Vec::new(),
        }
    }
}

const MAX_INITIAL_TAIL_BYTES: u64 = 512 * 1024;
const READ_CHUNK_BYTES: usize = 64 * 1024;
const READ_BUF_SHRINK_THRESHOLD: usize = 64 * 1024;
const READ_BUF_SHRINK_TARGET: usize = 16 * 1024;

/// Non-blocking live Developer Console log mirror and ring buffer
pub struct LogMirror {
    entries: Arc<RwLock<VecDeque<Arc<LogEntry>>>>,
    summary_cache: Arc<RwLock<LogMirrorSummaryCache>>,
    active_log_path: Arc<RwLock<Option<PathBuf>>>,
    target_filter: Arc<RwLock<LogTargetFilter>>,
    force_rescan: Arc<AtomicBool>,
    is_running: Arc<AtomicBool>,
    is_paused: Arc<AtomicBool>,
    ui_active: Arc<AtomicBool>,
    deferred_idle: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    wake_epoch: Arc<AtomicU64>,
    capacity: usize,
    stop_wake: Arc<(Mutex<bool>, Condvar)>,
    worker_handle: Option<std::thread::JoinHandle<()>>,
}

impl Default for LogMirror {
    fn default() -> Self {
        Self::new()
    }
}

fn log_watcher_cadence(ui_active: bool) -> (Duration, Duration) {
    if ui_active {
        (Duration::from_millis(500), Duration::from_millis(140))
    } else {
        (Duration::from_millis(10_000), Duration::from_millis(2500))
    }
}

fn wait_for_poll_or_stop(
    stop_wake: &(Mutex<bool>, Condvar),
    running_flag: &AtomicBool,
    ui_active_flag: &AtomicBool,
    wake_epoch: &AtomicU64,
    was_active: bool,
    dur: Duration,
) {
    if !running_flag.load(Ordering::SeqCst) {
        return;
    }
    if let Ok(guard) = stop_wake.0.lock() {
        let start_epoch = wake_epoch.load(Ordering::Acquire);
        let _ = stop_wake.1.wait_timeout_while(guard, dur, |stopped| {
            !*stopped
                && running_flag.load(Ordering::SeqCst)
                && wake_epoch.load(Ordering::Acquire) == start_epoch
                && (was_active || !ui_active_flag.load(Ordering::Relaxed))
        });
    } else {
        std::thread::sleep(dur);
    }
}

/// Scans the skipped prefix (`0..skip_offset`, capped to the last 16 MiB) for join/leave
/// transitions so initial >512 KB tail attach preserves accurate `in_game_session` state
/// without dropping live Luau `[Output]` lines.
fn infer_in_game_state_from_prefix(
    file: &mut File,
    path: &Path,
    skip_offset: u64,
    in_game_session: &mut bool,
    running_flag: &AtomicBool,
) {
    if !running_flag.load(Ordering::Relaxed) {
        return;
    }
    const MAX_PREFIX_SCAN_BYTES: u64 = 16 * 1024 * 1024;
    let scan_start = skip_offset.saturating_sub(MAX_PREFIX_SCAN_BYTES);
    if file.seek(SeekFrom::Start(scan_start)).is_err() {
        return;
    }

    let mut remaining = skip_offset.saturating_sub(scan_start);
    let mut buf = Vec::new();
    let mut saw_transition = false;
    let mut skip_first_partial = scan_start > 0;

    while remaining > 0 && running_flag.load(Ordering::Relaxed) {
        let to_read = remaining.min(READ_CHUNK_BYTES as u64);
        let prev_len = buf.len();
        let n = match file.by_ref().take(to_read).read_to_end(&mut buf) {
            Ok(n) => n,
            Err(_) => break,
        };
        if n == 0 {
            break;
        }
        remaining = remaining.saturating_sub(n as u64);

        let Some(last_nl) = buf.iter().rposition(|&b| b == b'\n') else {
            if buf.len() >= MAX_INITIAL_TAIL_BYTES as usize {
                buf.clear();
                skip_first_partial = false;
            } else if buf.len() == prev_len {
                break;
            }
            continue;
        };
        let valid_len = last_nl + 1;
        let start_trim = if skip_first_partial {
            skip_first_partial = false;
            buf[..valid_len]
                .iter()
                .position(|&b| b == b'\n')
                .map(|p| p + 1)
                .unwrap_or(valid_len)
        } else {
            0
        };
        if valid_len > start_trim {
            let text = String::from_utf8_lossy(&buf[start_trim..valid_len]);
            for line in text.lines() {
                let prev = *in_game_session;
                update_in_game_state(line, in_game_session);
                if *in_game_session != prev {
                    saw_transition = true;
                }
            }
        }
        buf.drain(..valid_len);
    }

    // Fallback: if the scanned prefix had no explicit join/leave marker for a live Player log,
    // consult ActiveServerState only when an active InGame session exists.
    if !saw_transition
        && !*in_game_session
        && classify_log_file(path) == LogSourceType::Player
        && !crate::launcher::gpu_driver::is_test_harness_active()
    {
        if let Some(active) = crate::launcher::server_tracker::ActiveServerState::load() {
            if active.status == crate::config::ServerStatus::InGame {
                *in_game_session = true;
            }
        }
    }
}

fn tail_log_file_chunked(
    path: &Path,
    file_offset: &mut u64,
    in_game_session: &mut bool,
    read_buffer: &mut Vec<u8>,
    entries_ref: &RwLock<VecDeque<Arc<LogEntry>>>,
    generation_ref: &AtomicU64,
    running_flag: &AtomicBool,
    max_capacity: usize,
) {
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    let file_len = meta.len();
    if file_len < *file_offset {
        // File truncated or rotated
        *file_offset = 0;
        *in_game_session = false;
        return;
    }
    if file_len == *file_offset {
        return;
    }

    let Ok(mut file) = File::open(path) else {
        return;
    };

    // Tail at most 512 KB (~2,500 lines) on initial attach so we fill the 2,000-entry ring
    // without parsing and discarding megabytes of stale history.
    let mut skipped_prefix = false;
    if *file_offset == 0 && file_len > MAX_INITIAL_TAIL_BYTES {
        let skip_to = file_len - MAX_INITIAL_TAIL_BYTES;
        infer_in_game_state_from_prefix(&mut file, path, skip_to, in_game_session, running_flag);
        *file_offset = skip_to;
        skipped_prefix = true;
    }
    if !running_flag.load(Ordering::Relaxed) {
        return;
    }
    if file.seek(SeekFrom::Start(*file_offset)).is_err() {
        return;
    }

    let mut remaining_budget = (file_len - *file_offset).min(MAX_INITIAL_TAIL_BYTES);
    let mut parsed_batch: Vec<Arc<LogEntry>> = Vec::new();
    read_buffer.clear();

    while remaining_budget > 0 && running_flag.load(Ordering::Relaxed) {
        let chunk_limit = remaining_budget.min(READ_CHUNK_BYTES as u64);
        let before_len = read_buffer.len();
        let bytes_read = match file.by_ref().take(chunk_limit).read_to_end(read_buffer) {
            Ok(n) => n,
            Err(_) => break,
        };
        if bytes_read == 0 {
            break;
        }
        remaining_budget = remaining_budget.saturating_sub(bytes_read as u64);

        // Advance strictly up to the last newline to guarantee zero split lines
        let Some(last_nl) = read_buffer.iter().rposition(|&b| b == b'\n') else {
            if read_buffer.len() >= MAX_INITIAL_TAIL_BYTES as usize {
                // Single line exceeded 512 KB without '\n': emit chunk and advance offset so tailing never stalls
                let chunk_len = read_buffer.len();
                skipped_prefix = false;
                *file_offset += chunk_len as u64;
                if max_capacity > 0 {
                    let text = String::from_utf8_lossy(&read_buffer[..chunk_len]);
                    if let Some(entry) = process_log_stream_line(&text, in_game_session) {
                        if let Ok(mut lock) = entries_ref.write() {
                            if lock.len() >= max_capacity {
                                lock.pop_front();
                            }
                            lock.push_back(Arc::new(entry));
                            generation_ref.fetch_add(1, Ordering::Release);
                        }
                    }
                }
                read_buffer.clear();
            } else if read_buffer.len() == before_len {
                break;
            }
            continue;
        };
        let valid_len = last_nl + 1;

        let start_trim = if skipped_prefix {
            skipped_prefix = false;
            read_buffer[..valid_len]
                .iter()
                .position(|&b| b == b'\n')
                .map(|p| p + 1)
                .unwrap_or(valid_len)
        } else {
            0
        };

        *file_offset += valid_len as u64;

        if valid_len > start_trim && max_capacity > 0 {
            let text = String::from_utf8_lossy(&read_buffer[start_trim..valid_len]);
            parsed_batch.clear();
            for line in text.lines() {
                if !running_flag.load(Ordering::Relaxed) {
                    break;
                }
                if let Some(entry) = process_log_stream_line(line, in_game_session) {
                    parsed_batch.push(Arc::new(entry));
                }
            }
            if !parsed_batch.is_empty() {
                if let Ok(mut lock) = entries_ref.write() {
                    for entry in parsed_batch.drain(..) {
                        if lock.len() >= max_capacity {
                            lock.pop_front();
                        }
                        lock.push_back(entry);
                    }
                    generation_ref.fetch_add(1, Ordering::Release);
                }
            }
        }

        read_buffer.drain(..valid_len);
    }

    read_buffer.clear();
    if read_buffer.capacity() > READ_BUF_SHRINK_THRESHOLD {
        read_buffer.shrink_to(READ_BUF_SHRINK_TARGET);
    }
}

impl LogMirror {
    pub const DEFAULT_CAPACITY: usize = 2000;

    pub fn new() -> Self {
        Self::with_capacity(Self::DEFAULT_CAPACITY)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: Arc::new(RwLock::new(VecDeque::new())),
            summary_cache: Arc::new(RwLock::new(LogMirrorSummaryCache::default())),
            active_log_path: Arc::new(RwLock::new(None)),
            target_filter: Arc::new(RwLock::new(LogTargetFilter::Auto)),
            force_rescan: Arc::new(AtomicBool::new(false)),
            is_running: Arc::new(AtomicBool::new(false)),
            is_paused: Arc::new(AtomicBool::new(false)),
            ui_active: Arc::new(AtomicBool::new(false)),
            deferred_idle: Arc::new(AtomicBool::new(false)),
            generation: Arc::new(AtomicU64::new(0)),
            wake_epoch: Arc::new(AtomicU64::new(0)),
            capacity,
            stop_wake: Arc::new((Mutex::new(false), Condvar::new())),
            worker_handle: None,
        }
    }

    /// Creates a `LogMirror` configured with `target_filter` and starts it in deferred/idle mode:
    /// when neither Roblox Player nor Studio is running on GUI boot, it avoids eagerly opening and
    /// parsing yesterday's closed log file until `set_ui_demand(true)` / `set_ui_active(true)` or
    /// a matching Roblox/Studio process starts.
    pub fn start_deferred(target_filter: LogTargetFilter) -> Self {
        let mut mirror = Self::new();
        if let Ok(mut guard) = mirror.target_filter.write() {
            *guard = target_filter;
        }
        mirror.start_deferred_in_place();
        mirror
    }

    /// Starts an existing `LogMirror` in deferred/idle mode.
    pub fn start_deferred_in_place(&mut self) {
        self.start_internal(true);
    }

    pub fn is_deferred_idle(&self) -> bool {
        self.deferred_idle.load(Ordering::Acquire)
    }

    fn notify_worker(&self) {
        if let Ok(_guard) = self.stop_wake.0.lock() {
            self.wake_epoch.fetch_add(1, Ordering::Release);
            self.stop_wake.1.notify_all();
        }
    }

    pub fn set_ui_active(&self, active: bool) {
        let prev = self.ui_active.swap(active, Ordering::Relaxed);
        // Wake immediately from calm background sleep or deferred idle when user enters Dev Console
        if !prev && active {
            self.notify_worker();
        }
    }

    /// Signals UI demand for live Developer Console logs (wakes deferred idle mode immediately).
    pub fn set_ui_demand(&self, active: bool) {
        self.set_ui_active(active);
    }

    /// Wakes the background log watcher immediately and triggers a fresh directory check.
    pub fn wake_now(&self) {
        self.force_rescan.store(true, Ordering::SeqCst);
        self.notify_worker();
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn set_target_filter(&self, filter: LogTargetFilter) {
        let changed = if let Ok(mut guard) = self.target_filter.write() {
            if *guard != filter {
                *guard = filter;
                self.force_rescan.store(true, Ordering::SeqCst);
                true
            } else {
                false
            }
        } else {
            false
        };
        if changed {
            self.notify_worker();
        }
    }

    pub fn get_target_filter(&self) -> LogTargetFilter {
        self.target_filter
            .read()
            .map(|g| *g)
            .unwrap_or(LogTargetFilter::Auto)
    }

    /// Starts non-blocking background tailing of `Paths::roblox_logs_dir()`
    pub fn start(&mut self) {
        self.start_internal(false);
    }

    fn start_internal(&mut self, deferred: bool) {
        if self.is_running.swap(true, Ordering::SeqCst) {
            return;
        }
        self.deferred_idle.store(deferred, Ordering::Release);
        if let Ok(mut stopped) = self.stop_wake.0.lock() {
            *stopped = false;
        }

        let entries_ref = Arc::clone(&self.entries);
        let active_path_ref = Arc::clone(&self.active_log_path);
        let filter_ref = Arc::clone(&self.target_filter);
        let rescan_flag = Arc::clone(&self.force_rescan);
        let running_flag = Arc::clone(&self.is_running);
        let paused_flag = Arc::clone(&self.is_paused);
        let ui_active_flag = Arc::clone(&self.ui_active);
        let deferred_idle_flag = Arc::clone(&self.deferred_idle);
        let generation_ref = Arc::clone(&self.generation);
        let wake_epoch_ref = Arc::clone(&self.wake_epoch);
        let stop_wake_ref = Arc::clone(&self.stop_wake);
        let max_capacity = self.capacity;

        let handle = std::thread::Builder::new()
            .name("oxidestrap-log-watcher".to_string())
            .spawn(move || {
                let mut current_path: Option<PathBuf> = None;
                let mut file_offset: u64 = 0;
                let mut in_game_session = false;
                let mut read_buffer: Vec<u8> = Vec::new();
                let mut last_scan: Option<Instant> = None;
                let mut last_dir_enum: Option<Instant> = None;
                let mut last_dir_cache: Option<(
                    PathBuf,
                    Option<std::time::SystemTime>,
                    LogTargetFilter,
                    (bool, bool),
                )> = None;

                while running_flag.load(Ordering::SeqCst) {
                    if paused_flag.load(Ordering::SeqCst) {
                        wait_for_poll_or_stop(
                            &stop_wake_ref,
                            &running_flag,
                            &ui_active_flag,
                            &wake_epoch_ref,
                            true,
                            Duration::from_millis(250),
                        );
                        continue;
                    }

                    let active_mode = ui_active_flag.load(Ordering::Relaxed);
                    let forced = rescan_flag.swap(false, Ordering::SeqCst);

                    if deferred_idle_flag.load(Ordering::Acquire) {
                        let active_filter = filter_ref
                            .read()
                            .map(|g| *g)
                            .unwrap_or(LogTargetFilter::Auto);
                        let should_attach =
                            active_mode || forced || is_target_process_running(active_filter);
                        if !should_attach {
                            wait_for_poll_or_stop(
                                &stop_wake_ref,
                                &running_flag,
                                &ui_active_flag,
                                &wake_epoch_ref,
                                false,
                                Duration::from_secs(10),
                            );
                            continue;
                        }
                        deferred_idle_flag.store(false, Ordering::Release);
                        last_scan = None;
                    }

                    let (scan_interval, _) = log_watcher_cadence(active_mode);

                    // Periodically re-check for newly created log files or explicit filter switch
                    if forced || last_scan.map_or(true, |t| t.elapsed() >= scan_interval) {
                        last_scan = Some(Instant::now());
                        let logs_dir = crate::config::Paths::roblox_logs_dir();
                        let active_filter = filter_ref
                            .read()
                            .map(|g| *g)
                            .unwrap_or(LogTargetFilter::Auto);
                        let dir_mtime = std::fs::metadata(&logs_dir)
                            .and_then(|m| m.modified())
                            .ok();
                        let proc_state = match active_filter {
                            LogTargetFilter::Auto => {
                                let (player_pids, studio_pids) =
                                    crate::launcher::process::find_player_and_studio_pids_single_snapshot();
                                (!player_pids.is_empty(), !studio_pids.is_empty())
                            }
                            LogTargetFilter::PlayerOnly | LogTargetFilter::StudioOnly => {
                                (false, false)
                            }
                        };

                        let periodic_ui_refresh = active_mode
                            && last_dir_enum
                                .map_or(true, |t| t.elapsed() >= Duration::from_secs(5));

                        let can_skip_dir_enum = !forced
                            && !periodic_ui_refresh
                            && current_path.is_some()
                            && dir_mtime.is_some()
                            && last_dir_cache.as_ref().map_or(
                                false,
                                |(cached_dir, cached_mtime, cached_filter, cached_proc)| {
                                    cached_dir == &logs_dir
                                        && *cached_mtime == dir_mtime
                                        && *cached_filter == active_filter
                                        && *cached_proc == proc_state
                                },
                            );

                        if !can_skip_dir_enum {
                            last_dir_enum = Some(Instant::now());
                            last_dir_cache =
                                Some((logs_dir.clone(), dir_mtime, active_filter, proc_state));
                            let newest_opt = find_latest_roblox_log_with_proc_state(
                                &logs_dir,
                                active_filter,
                                proc_state.0,
                                proc_state.1,
                            );
                            if let Some(newest) = newest_opt {
                                if current_path.as_ref() != Some(&newest) || forced {
                                    current_path = Some(newest.clone());
                                    file_offset = 0; // Read from beginning (bounded to last 512 KB)
                                    in_game_session = false;
                                    if let Ok(mut lock) = entries_ref.write() {
                                        lock.clear();
                                        generation_ref.fetch_add(1, Ordering::Release);
                                    }
                                    if let Ok(mut lock) = active_path_ref.write() {
                                        *lock = Some(newest);
                                    }
                                }
                            } else if forced {
                                current_path = None;
                                file_offset = 0;
                                in_game_session = false;
                                if let Ok(mut lock) = entries_ref.write() {
                                    lock.clear();
                                    generation_ref.fetch_add(1, Ordering::Release);
                                }
                                if let Ok(mut lock) = active_path_ref.write() {
                                    *lock = None;
                                }
                            }
                        }
                    }

                    if running_flag.load(Ordering::Relaxed) {
                        if let Some(ref path) = current_path {
                            tail_log_file_chunked(
                                path,
                                &mut file_offset,
                                &mut in_game_session,
                                &mut read_buffer,
                                &entries_ref,
                                &generation_ref,
                                &running_flag,
                                max_capacity,
                            );
                        }
                    }

                    let sleep_active = ui_active_flag.load(Ordering::Relaxed);
                    let (_, sleep_dur) = log_watcher_cadence(sleep_active);
                    wait_for_poll_or_stop(
                        &stop_wake_ref,
                        &running_flag,
                        &ui_active_flag,
                        &wake_epoch_ref,
                        sleep_active,
                        sleep_dur,
                    );
                }
            })
            .ok();

        self.worker_handle = handle;
    }

    /// Wakes the background log watcher immediately to begin exiting without blocking on join.
    pub fn signal_stop(&self) {
        self.is_running.store(false, Ordering::SeqCst);
        if let Ok(mut stopped) = self.stop_wake.0.lock() {
            *stopped = true;
            self.stop_wake.1.notify_all();
        }
    }

    /// Stops background tailing thread immediately.
    pub fn stop(&mut self) {
        self.signal_stop();
        if let Some(handle) = self.worker_handle.take() {
            let _ = handle.join();
        }
    }

    pub fn is_running(&self) -> bool {
        self.is_running.load(Ordering::SeqCst)
    }

    pub fn pause(&self) {
        self.is_paused.store(true, Ordering::SeqCst);
    }

    pub fn resume(&self) {
        self.is_paused.store(false, Ordering::SeqCst);
    }

    pub fn is_paused(&self) -> bool {
        self.is_paused.load(Ordering::SeqCst)
    }

    pub fn clear(&self) {
        if let Ok(mut lock) = self.entries.write() {
            lock.clear();
            self.generation.fetch_add(1, Ordering::Release);
        }
    }

    pub fn len(&self) -> usize {
        self.entries.read().map(|l| l.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get_entries(&self) -> Vec<LogEntry> {
        self.entries
            .read()
            .map(|l| l.iter().map(|e| (**e).clone()).collect())
            .unwrap_or_default()
    }

    /// Zero-String-allocation snapshot of the ring buffer: clones only `Arc` refcounts
    /// alongside the matching ring generation counter.
    pub fn snapshot_arc(&self) -> (u64, Vec<Arc<LogEntry>>) {
        match self.entries.read() {
            Ok(lock) => {
                let current_gen = self.generation.load(Ordering::Acquire);
                let items = lock.iter().cloned().collect();
                (current_gen, items)
            }
            Err(_) => (self.generation.load(Ordering::Acquire), Vec::new()),
        }
    }

    pub fn active_file(&self) -> Option<PathBuf> {
        self.active_log_path.read().ok().and_then(|p| p.clone())
    }

    pub fn active_source_type(&self) -> LogSourceType {
        self.active_file()
            .as_deref()
            .map(classify_log_file)
            .unwrap_or(LogSourceType::Unknown)
    }

    pub fn push_entry(&self, entry: LogEntry) {
        self.push_entry_arc(Arc::new(entry));
    }

    pub fn push_entry_arc(&self, entry: Arc<LogEntry>) {
        if self.capacity == 0 {
            return;
        }
        if let Ok(mut lock) = self.entries.write() {
            if lock.len() >= self.capacity {
                lock.pop_front();
            }
            lock.push_back(entry);
            self.generation.fetch_add(1, Ordering::Release);
        }
    }

    fn refresh_summary_cache_if_stale(&self) {
        let Ok(entries_guard) = self.entries.read() else {
            return;
        };
        let current_gen = self.generation.load(Ordering::Acquire);
        if let Ok(cache) = self.summary_cache.read() {
            if cache.generation == current_gen {
                return;
            }
        }

        let mut error_count = 0usize;
        let mut warning_count = 0usize;
        let mut channel_counts: BTreeMap<String, usize> = BTreeMap::new();
        for entry in entries_guard.iter() {
            match entry.level {
                LogLevel::Error => error_count += 1,
                LogLevel::Warning => warning_count += 1,
                LogLevel::Info => {}
            }
            if !entry.channel.is_empty() {
                *channel_counts.entry(entry.channel.clone()).or_insert(0) += 1;
            }
        }

        let mut channels: Vec<(String, usize)> = channel_counts.into_iter().collect();
        channels.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        if let Ok(mut cache_write) = self.summary_cache.write() {
            cache_write.generation = current_gen;
            cache_write.error_count = error_count;
            cache_write.warning_count = warning_count;
            cache_write.channels = channels;
        }
    }

    pub fn error_and_warning_counts(&self) -> (usize, usize) {
        let current_gen = self.generation.load(Ordering::Acquire);
        if let Ok(cache) = self.summary_cache.read() {
            if cache.generation == current_gen {
                return (cache.error_count, cache.warning_count);
            }
        }
        self.refresh_summary_cache_if_stale();
        self.summary_cache
            .read()
            .map(|c| (c.error_count, c.warning_count))
            .unwrap_or((0, 0))
    }

    pub fn active_channels(&self) -> Vec<(String, usize)> {
        self.refresh_summary_cache_if_stale();
        self.summary_cache
            .read()
            .map(|c| c.channels.clone())
            .unwrap_or_default()
    }

    pub fn distinct_channels(&self) -> Vec<String> {
        self.active_channels()
            .into_iter()
            .map(|(ch, _)| ch)
            .collect()
    }

    /// Filters entries by text search, optional level, and optional channel without per-entry lowercasing allocations
    pub fn filter_entries(
        &self,
        search: &str,
        level_filter: Option<LogLevel>,
        channel_filter: Option<&str>,
    ) -> Vec<LogEntry> {
        self.filter_entries_with_options(search, level_filter, channel_filter, false, false)
    }

    /// Extended filter supporting software-only level isolation (`exclude_luau_output`)
    /// and strict in-game Luau script capture (`luau_in_game_only`).
    pub fn filter_entries_with_options(
        &self,
        search: &str,
        level_filter: Option<LogLevel>,
        channel_filter: Option<&str>,
        exclude_luau_output: bool,
        luau_in_game_only: bool,
    ) -> Vec<LogEntry> {
        let opts = LogSearchOptions {
            level_filter,
            channel_filter: channel_filter.map(str::to_string),
            exclude_luau_output,
            luau_in_game_only,
            case_sensitive: false,
            use_regex: false,
        };
        self.filter_entries_advanced(search, &opts)
            .unwrap_or_default()
    }

    /// Advanced filter supporting `-exclude` tokens, case-sensitive search, and regex search,
    /// returning `Arc<LogEntry>` references with zero `String` allocations.
    pub fn filter_entries_advanced_arc(
        &self,
        search: &str,
        opts: &LogSearchOptions,
    ) -> Result<Vec<Arc<LogEntry>>, String> {
        let search_trimmed = search.trim();
        let compiled_regex = if opts.use_regex && !search_trimmed.is_empty() {
            Some(SimpleRegex::compile(search_trimmed, opts.case_sensitive)?)
        } else {
            None
        };
        let parsed_tokens = if !opts.use_regex && !search_trimmed.is_empty() {
            Some(parse_search_tokens(search_trimmed))
        } else {
            None
        };

        let Ok(lock) = self.entries.read() else {
            return Ok(Vec::new());
        };

        let out = lock
            .iter()
            .filter(|entry| {
                entry_matches_advanced_filter(
                    entry,
                    opts,
                    compiled_regex.as_ref(),
                    parsed_tokens.as_ref(),
                )
            })
            .cloned()
            .collect();

        Ok(out)
    }

    /// Advanced filter supporting `-exclude` tokens, case-sensitive search, and regex search.
    /// Returns `Err` if `opts.use_regex` is `true` and `search` is not a valid regex pattern.
    pub fn filter_entries_advanced(
        &self,
        search: &str,
        opts: &LogSearchOptions,
    ) -> Result<Vec<LogEntry>, String> {
        let search_trimmed = search.trim();
        let compiled_regex = if opts.use_regex && !search_trimmed.is_empty() {
            Some(SimpleRegex::compile(search_trimmed, opts.case_sensitive)?)
        } else {
            None
        };
        let parsed_tokens = if !opts.use_regex && !search_trimmed.is_empty() {
            Some(parse_search_tokens(search_trimmed))
        } else {
            None
        };

        let Ok(lock) = self.entries.read() else {
            return Ok(Vec::new());
        };

        let out = lock
            .iter()
            .filter(|entry| {
                entry_matches_advanced_filter(
                    entry,
                    opts,
                    compiled_regex.as_ref(),
                    parsed_tokens.as_ref(),
                )
            })
            .map(|e| (**e).clone())
            .collect();

        Ok(out)
    }
}

fn entry_matches_advanced_filter(
    entry: &LogEntry,
    opts: &LogSearchOptions,
    compiled_regex: Option<&SimpleRegex>,
    parsed_tokens: Option<&ParsedSearchTokens>,
) -> bool {
    if opts.exclude_luau_output && entry.is_luau_output() {
        return false;
    }
    if let Some(expected_level) = opts.level_filter {
        if entry.level != expected_level {
            return false;
        }
    }

    if let Some(ref expected_chan) = opts.channel_filter {
        if expected_chan.eq_ignore_ascii_case("[Output]") {
            if !entry.is_luau_output() {
                return false;
            }
            if opts.luau_in_game_only && !entry.in_game {
                return false;
            }
        } else if !entry.channel.eq_ignore_ascii_case(expected_chan) {
            return false;
        }
    }

    if let Some(re) = compiled_regex {
        if !re.is_match(&entry.message)
            && !re.is_match(&entry.channel)
            && !re.is_match(&entry.raw)
        {
            return false;
        }
    } else if let Some(tokens) = parsed_tokens {
        for pos in &tokens.positive {
            if !entry_contains_term(entry, pos, opts.case_sensitive) {
                return false;
            }
        }
        for neg in &tokens.exclude {
            if entry_contains_term(entry, neg, opts.case_sensitive) {
                return false;
            }
        }
    }

    true
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ParsedSearchTokens {
    positive: Vec<String>,
    exclude: Vec<String>,
}

fn parse_search_tokens(query: &str) -> ParsedSearchTokens {
    let mut out = ParsedSearchTokens::default();
    let chars: Vec<char> = query.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        while i < chars.len() && chars[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }

        let mut is_exclude = false;
        if chars[i] == '-' {
            if i + 1 < chars.len() && !chars[i + 1].is_ascii_whitespace() {
                is_exclude = true;
                i += 1;
            } else {
                // Bare "-" is a literal positive token
                out.positive.push("-".to_string());
                i += 1;
                continue;
            }
        }

        let mut term = String::new();
        let mut had_quotes = false;
        while i < chars.len() && !chars[i].is_ascii_whitespace() {
            if chars[i] == '"' {
                had_quotes = true;
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    term.push(chars[i]);
                    i += 1;
                }
                if i < chars.len() && chars[i] == '"' {
                    i += 1;
                }
            } else {
                term.push(chars[i]);
                i += 1;
            }
        }

        if term.is_empty() {
            if is_exclude && !had_quotes {
                out.positive.push("-".to_string());
            }
        } else if is_exclude {
            out.exclude.push(term);
        } else {
            out.positive.push(term);
        }
    }

    out
}

fn entry_contains_term(entry: &LogEntry, term: &str, case_sensitive: bool) -> bool {
    if term.is_empty() {
        return true;
    }
    if case_sensitive {
        entry.message.contains(term) || entry.channel.contains(term) || entry.raw.contains(term)
    } else {
        contains_ignore_ascii_case(&entry.message, term)
            || contains_ignore_ascii_case(&entry.channel, term)
            || contains_ignore_ascii_case(&entry.raw, term)
    }
}

fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.len() > h.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

#[derive(Debug, Clone, Copy)]
enum ShorthandKind {
    Digit,
    NonDigit,
    Word,
    NonWord,
    Space,
    NonSpace,
}

impl ShorthandKind {
    fn matches(self, c: char) -> bool {
        match self {
            ShorthandKind::Digit => c.is_ascii_digit(),
            ShorthandKind::NonDigit => !c.is_ascii_digit(),
            ShorthandKind::Word => c.is_alphanumeric() || c == '_',
            ShorthandKind::NonWord => !(c.is_alphanumeric() || c == '_'),
            ShorthandKind::Space => c.is_whitespace(),
            ShorthandKind::NonSpace => !c.is_whitespace(),
        }
    }
}

#[derive(Debug, Clone)]
enum ClassItem {
    Char(char),
    Range(char, char),
    Shorthand(ShorthandKind),
}

#[derive(Debug, Clone)]
enum RegexAst {
    Empty,
    AssertStart,
    AssertEnd,
    AnyNonNewline,
    Literal(char),
    Shorthand(ShorthandKind),
    Class { items: Vec<ClassItem>, negated: bool },
    Concat(Vec<RegexAst>),
    Alt(Vec<RegexAst>),
    Repeat { inner: Box<RegexAst>, min: usize, max: Option<usize> },
}

#[derive(Debug, Clone)]
enum NfaState {
    Match,
    AssertStart(usize),
    AssertEnd(usize),
    Split(usize, usize),
    Any(usize),
    Char(char, usize),
    Shorthand(ShorthandKind, usize),
    Class { items: Vec<ClassItem>, negated: bool, next: usize },
}

/// Zero-dependency pure-Rust Thompson NFA regular expression matcher.
/// Worst-case matching complexity is strictly O(pattern_states * input_chars) with zero backtracking.
#[derive(Debug, Clone)]
struct SimpleRegex {
    states: Vec<NfaState>,
    start: usize,
    case_sensitive: bool,
}

impl SimpleRegex {
    const MAX_PATTERN_CHARS: usize = 1024;
    const MAX_REPEAT_BOUND: usize = 128;
    const MAX_NFA_STATES: usize = 4096;

    fn compile(pattern: &str, case_sensitive: bool) -> Result<Self, String> {
        let chars: Vec<char> = pattern.chars().collect();
        if chars.len() > Self::MAX_PATTERN_CHARS {
            return Err(format!(
                "Pattern exceeds {} character limit",
                Self::MAX_PATTERN_CHARS
            ));
        }

        let mut parser = RegexParser { chars: &chars, pos: 0 };
        let ast = parser.parse_expr()?;
        if parser.pos != chars.len() {
            return Err(format!("Unexpected character '{}'", chars[parser.pos]));
        }

        let mut states = vec![NfaState::Match];
        let start = Self::compile_ast(&ast, 0, &mut states)?;
        Ok(Self {
            states,
            start,
            case_sensitive,
        })
    }

    fn alloc_state(states: &mut Vec<NfaState>, state: NfaState) -> Result<usize, String> {
        if states.len() >= Self::MAX_NFA_STATES {
            return Err("Regex complexity limit exceeded".to_string());
        }
        let id = states.len();
        states.push(state);
        Ok(id)
    }

    fn compile_ast(
        ast: &RegexAst,
        next: usize,
        states: &mut Vec<NfaState>,
    ) -> Result<usize, String> {
        match ast {
            RegexAst::Empty => Ok(next),
            RegexAst::AssertStart => Self::alloc_state(states, NfaState::AssertStart(next)),
            RegexAst::AssertEnd => Self::alloc_state(states, NfaState::AssertEnd(next)),
            RegexAst::AnyNonNewline => Self::alloc_state(states, NfaState::Any(next)),
            RegexAst::Literal(c) => Self::alloc_state(states, NfaState::Char(*c, next)),
            RegexAst::Shorthand(s) => Self::alloc_state(states, NfaState::Shorthand(*s, next)),
            RegexAst::Class { items, negated } => Self::alloc_state(
                states,
                NfaState::Class {
                    items: items.clone(),
                    negated: *negated,
                    next,
                },
            ),
            RegexAst::Concat(nodes) => {
                let mut cur = next;
                for node in nodes.iter().rev() {
                    cur = Self::compile_ast(node, cur, states)?;
                }
                Ok(cur)
            }
            RegexAst::Alt(branches) => {
                if branches.is_empty() {
                    return Ok(next);
                }
                let mut iter = branches.iter().rev();
                let last = iter.next().unwrap();
                let mut cur = Self::compile_ast(last, next, states)?;
                for branch in iter {
                    let b_start = Self::compile_ast(branch, next, states)?;
                    cur = Self::alloc_state(states, NfaState::Split(b_start, cur))?;
                }
                Ok(cur)
            }
            RegexAst::Repeat { inner, min, max } => match max {
                Some(max_val) => {
                    let mut cur = next;
                    let opt_count = max_val.saturating_sub(*min);
                    for _ in 0..opt_count {
                        let inner_start = Self::compile_ast(inner, cur, states)?;
                        cur = Self::alloc_state(states, NfaState::Split(inner_start, cur))?;
                    }
                    for _ in 0..*min {
                        cur = Self::compile_ast(inner, cur, states)?;
                    }
                    Ok(cur)
                }
                None => {
                    let loop_split = Self::alloc_state(states, NfaState::Split(next, next))?;
                    let body_start = Self::compile_ast(inner, loop_split, states)?;
                    states[loop_split] = NfaState::Split(body_start, next);
                    let mut cur = loop_split;
                    for _ in 0..*min {
                        cur = Self::compile_ast(inner, cur, states)?;
                    }
                    Ok(cur)
                }
            },
        }
    }

    fn chars_equal(&self, a: char, b: char) -> bool {
        if self.case_sensitive {
            a == b
        } else {
            a == b || a.to_ascii_lowercase() == b.to_ascii_lowercase()
                || a.to_lowercase().eq(b.to_lowercase())
        }
    }

    fn class_matches(&self, items: &[ClassItem], negated: bool, c: char) -> bool {
        let mut matched = false;
        let c_lower = if self.case_sensitive { None } else { c.to_lowercase().next() };
        let c_upper = if self.case_sensitive { None } else { c.to_uppercase().next() };

        for item in items {
            let hit = match item {
                ClassItem::Char(pat) => self.chars_equal(*pat, c),
                ClassItem::Range(start, end) => {
                    (c >= *start && c <= *end)
                        || c_lower.map_or(false, |cl| cl >= *start && cl <= *end)
                        || c_upper.map_or(false, |cu| cu >= *start && cu <= *end)
                }
                ClassItem::Shorthand(s) => s.matches(c),
            };
            if hit {
                matched = true;
                break;
            }
        }
        if negated {
            !matched
        } else {
            matched
        }
    }

    fn epsilon_closure(
        &self,
        seeds: &[usize],
        pos: usize,
        len: usize,
        visited: &mut [u32],
        visit_gen: u32,
        out: &mut Vec<usize>,
    ) -> bool {
        out.clear();
        let mut stack: Vec<usize> = Vec::with_capacity(seeds.len() + 8);
        stack.extend_from_slice(seeds);

        while let Some(id) = stack.pop() {
            if visited[id] == visit_gen {
                continue;
            }
            visited[id] = visit_gen;
            match &self.states[id] {
                NfaState::Match => return true,
                NfaState::AssertStart(next) => {
                    if pos == 0 {
                        stack.push(*next);
                    }
                }
                NfaState::AssertEnd(next) => {
                    if pos == len {
                        stack.push(*next);
                    }
                }
                NfaState::Split(a, b) => {
                    stack.push(*b);
                    stack.push(*a);
                }
                NfaState::Any(_)
                | NfaState::Char(_, _)
                | NfaState::Shorthand(_, _)
                | NfaState::Class { .. } => {
                    out.push(id);
                }
            }
        }
        false
    }

    fn is_match(&self, text: &str) -> bool {
        let chars: Vec<char> = text.chars().collect();
        let len = chars.len();
        let mut visited = vec![0u32; self.states.len()];
        let mut visit_gen = 1u32;

        let mut active: Vec<usize> = Vec::with_capacity(16);
        let mut next_seeds: Vec<usize> = Vec::with_capacity(16);
        let seeds = [self.start];

        if self.epsilon_closure(&seeds, 0, len, &mut visited, visit_gen, &mut active) {
            return true;
        }

        for (pos, &ch) in chars.iter().enumerate() {
            next_seeds.clear();
            for &state_id in &active {
                match &self.states[state_id] {
                    NfaState::Any(next) => {
                        if ch != '\n' {
                            next_seeds.push(*next);
                        }
                    }
                    NfaState::Char(expected, next) => {
                        if self.chars_equal(*expected, ch) {
                            next_seeds.push(*next);
                        }
                    }
                    NfaState::Shorthand(kind, next) => {
                        if kind.matches(ch) {
                            next_seeds.push(*next);
                        }
                    }
                    NfaState::Class { items, negated, next } => {
                        if self.class_matches(items, *negated, ch) {
                            next_seeds.push(*next);
                        }
                    }
                    _ => {}
                }
            }
            next_seeds.push(self.start);

            visit_gen = visit_gen.wrapping_add(1);
            if visit_gen == 0 {
                visited.fill(0);
                visit_gen = 1;
            }
            if self.epsilon_closure(
                &next_seeds,
                pos + 1,
                len,
                &mut visited,
                visit_gen,
                &mut active,
            ) {
                return true;
            }
        }

        false
    }
}

struct RegexParser<'a> {
    chars: &'a [char],
    pos: usize,
}

impl<'a> RegexParser<'a> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.chars.get(self.pos).copied();
        if c.is_some() {
            self.pos += 1;
        }
        c
    }

    fn parse_expr(&mut self) -> Result<RegexAst, String> {
        let mut branches = vec![self.parse_seq()?];
        while self.peek() == Some('|') {
            self.pos += 1;
            branches.push(self.parse_seq()?);
        }
        if branches.len() == 1 {
            Ok(branches.pop().unwrap())
        } else {
            Ok(RegexAst::Alt(branches))
        }
    }

    fn parse_seq(&mut self) -> Result<RegexAst, String> {
        let mut nodes = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            nodes.push(self.parse_quantified()?);
        }
        if nodes.is_empty() {
            Ok(RegexAst::Empty)
        } else if nodes.len() == 1 {
            Ok(nodes.pop().unwrap())
        } else {
            Ok(RegexAst::Concat(nodes))
        }
    }

    fn parse_quantified(&mut self) -> Result<RegexAst, String> {
        let atom = self.parse_atom()?;
        let is_anchor = matches!(atom, RegexAst::AssertStart | RegexAst::AssertEnd);
        let Some(q) = self.peek() else {
            return Ok(atom);
        };

        let (min, max) = match q {
            '*' => {
                self.pos += 1;
                (0, None)
            }
            '+' => {
                self.pos += 1;
                (1, None)
            }
            '?' => {
                self.pos += 1;
                (0, Some(1))
            }
            '{' => self.parse_braced_quantifier()?,
            _ => return Ok(atom),
        };

        if is_anchor {
            return Err("Cannot apply quantifier to anchor".to_string());
        }

        // Optional single lazy modifier `?`
        if self.peek() == Some('?') {
            self.pos += 1;
        }

        // Reject stacked quantifiers like `*+?` or `a**`
        if let Some(next_c) = self.peek() {
            if matches!(next_c, '*' | '+' | '?' | '{') {
                return Err(format!("Unexpected quantifier '{}'", next_c));
            }
        }

        Ok(RegexAst::Repeat {
            inner: Box::new(atom),
            min,
            max,
        })
    }

    fn parse_braced_quantifier(&mut self) -> Result<(usize, Option<usize>), String> {
        self.pos += 1; // consume '{'
        let min = self.parse_digits()?;
        if min > SimpleRegex::MAX_REPEAT_BOUND {
            return Err(format!(
                "Repetition count {} exceeds limit ({})",
                min,
                SimpleRegex::MAX_REPEAT_BOUND
            ));
        }
        match self.next() {
            Some('}') => Ok((min, Some(min))),
            Some(',') => {
                if self.peek() == Some('}') {
                    self.pos += 1;
                    return Ok((min, None));
                }
                let max = self.parse_digits()?;
                if max > SimpleRegex::MAX_REPEAT_BOUND {
                    return Err(format!(
                        "Repetition count {} exceeds limit ({})",
                        max,
                        SimpleRegex::MAX_REPEAT_BOUND
                    ));
                }
                if max < min {
                    return Err(format!("Invalid repetition range {{{},{}}}", min, max));
                }
                if self.next() != Some('}') {
                    return Err("Unclosed repetition quantifier '{'".to_string());
                }
                Ok((min, Some(max)))
            }
            _ => Err("Malformed repetition quantifier '{...}'".to_string()),
        }
    }

    fn parse_digits(&mut self) -> Result<usize, String> {
        let start = self.pos;
        let mut val: usize = 0;
        while let Some(c) = self.peek() {
            if let Some(d) = c.to_digit(10) {
                val = val
                    .checked_mul(10)
                    .and_then(|v| v.checked_add(d as usize))
                    .ok_or_else(|| "Repetition number overflow".to_string())?;
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err("Expected repetition count inside '{...}'".to_string());
        }
        Ok(val)
    }

    fn parse_atom(&mut self) -> Result<RegexAst, String> {
        let c = self
            .next()
            .ok_or_else(|| "Unexpected end of pattern".to_string())?;
        match c {
            '*' | '+' | '?' | '{' => Err(format!("Quantifier '{}' has no preceding atom", c)),
            '^' => Ok(RegexAst::AssertStart),
            '$' => Ok(RegexAst::AssertEnd),
            '.' => Ok(RegexAst::AnyNonNewline),
            '(' => {
                if self.peek() == Some('?') {
                    self.pos += 1;
                    if self.peek() == Some(':') {
                        self.pos += 1;
                    } else {
                        return Err("Unsupported group syntax '(?...)'".to_string());
                    }
                }
                let inner = self.parse_expr()?;
                if self.next() != Some(')') {
                    return Err("Unclosed group '('".to_string());
                }
                Ok(inner)
            }
            '[' => self.parse_char_class(),
            '\\' => self.parse_escape(),
            _ => Ok(RegexAst::Literal(c)),
        }
    }

    fn parse_escape(&mut self) -> Result<RegexAst, String> {
        let esc = self
            .next()
            .ok_or_else(|| "Trailing backslash '\\'".to_string())?;
        Ok(match esc {
            'd' => RegexAst::Shorthand(ShorthandKind::Digit),
            'D' => RegexAst::Shorthand(ShorthandKind::NonDigit),
            'w' => RegexAst::Shorthand(ShorthandKind::Word),
            'W' => RegexAst::Shorthand(ShorthandKind::NonWord),
            's' => RegexAst::Shorthand(ShorthandKind::Space),
            'S' => RegexAst::Shorthand(ShorthandKind::NonSpace),
            'n' => RegexAst::Literal('\n'),
            'r' => RegexAst::Literal('\r'),
            't' => RegexAst::Literal('\t'),
            other => RegexAst::Literal(other),
        })
    }

    fn parse_class_escape(&mut self) -> Result<ClassItem, String> {
        let esc = self
            .next()
            .ok_or_else(|| "Trailing backslash inside '[...]'".to_string())?;
        Ok(match esc {
            'd' => ClassItem::Shorthand(ShorthandKind::Digit),
            'D' => ClassItem::Shorthand(ShorthandKind::NonDigit),
            'w' => ClassItem::Shorthand(ShorthandKind::Word),
            'W' => ClassItem::Shorthand(ShorthandKind::NonWord),
            's' => ClassItem::Shorthand(ShorthandKind::Space),
            'S' => ClassItem::Shorthand(ShorthandKind::NonSpace),
            'n' => ClassItem::Char('\n'),
            'r' => ClassItem::Char('\r'),
            't' => ClassItem::Char('\t'),
            other => ClassItem::Char(other),
        })
    }

    fn parse_char_class(&mut self) -> Result<RegexAst, String> {
        let negated = if self.peek() == Some('^') {
            self.pos += 1;
            true
        } else {
            false
        };

        let mut items = Vec::new();
        let mut first = true;
        loop {
            let Some(c) = self.next() else {
                return Err("Unclosed character class '['".to_string());
            };
            if c == ']' && !first {
                break;
            }
            first = false;

            let item = if c == '\\' {
                self.parse_class_escape()?
            } else {
                ClassItem::Char(c)
            };

            if self.peek() == Some('-') && self.chars.get(self.pos + 1).copied() != Some(']') {
                let ClassItem::Char(range_start) = item else {
                    return Err("Invalid shorthand in character range".to_string());
                };
                self.pos += 1; // consume '-'
                let Some(end_raw) = self.next() else {
                    return Err("Unclosed character class '['".to_string());
                };
                let end_item = if end_raw == '\\' {
                    self.parse_class_escape()?
                } else {
                    ClassItem::Char(end_raw)
                };
                let ClassItem::Char(range_end) = end_item else {
                    return Err("Invalid shorthand in character range".to_string());
                };
                if range_start > range_end {
                    return Err(format!(
                        "Invalid character range '{}-{}'",
                        range_start, range_end
                    ));
                }
                items.push(ClassItem::Range(range_start, range_end));
            } else {
                items.push(item);
            }
        }

        if items.is_empty() {
            return Err("Empty character class '[]'".to_string());
        }

        Ok(RegexAst::Class { items, negated })
    }
}

impl Drop for LogMirror {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn test_parse_standard_engine_log_line() {
        let line = "2026-10-31T01:23:45.678Z,12.345,1a2b,1 [FLog::Graphics] Direct3D11 device initialized successfully";
        let entry = parse_log_line(line);

        assert_eq!(entry.timestamp, "2026-10-31T01:23:45.678Z");
        assert_eq!(entry.uptime_sec, Some(12.345));
        assert_eq!(entry.thread_id, Some(0x1a2b));
        assert_eq!(entry.level, LogLevel::Info);
        assert_eq!(entry.channel, "[FLog::Graphics]");
        assert_eq!(entry.message, "Direct3D11 device initialized successfully");
    }

    #[test]
    fn test_parse_luau_output_log_line() {
        let line = "2026-10-31T01:23:46.000Z,13.000,00f1,1 [Output] Hello world from Luau client script!";
        let entry = parse_log_line(line);

        assert_eq!(entry.level, LogLevel::Info);
        assert_eq!(entry.channel, "[Output]");
        assert_eq!(entry.message, "Hello world from Luau client script!");
    }

    #[test]
    fn test_parse_warning_and_error_lines() {
        let warn_line = "2026-10-31T01:23:47.123Z,14.500,00f1,2 [FLog::Warning] Mesh asset 12345 failed to load";
        let warn_entry = parse_log_line(warn_line);
        assert_eq!(warn_entry.level, LogLevel::Warning);
        assert_eq!(warn_entry.channel, "[FLog::Warning]");

        let err_line = "2026-10-31T01:23:48.555Z,15.900,00f1,3 [Output] Workspace.Script:12: attempt to index nil with 'Parent'";
        let err_entry = parse_log_line(err_line);
        assert_eq!(err_entry.level, LogLevel::Error);
        assert_eq!(err_entry.channel, "[Output]");
    }

    #[test]
    fn test_parse_raw_fallback_line() {
        let raw_err = "Stack Begin\nScript 'Workspace.Main', Line 4\nStack End";
        let entry = parse_log_line(raw_err);
        assert_eq!(entry.channel, "[Output]");
        assert!(entry.raw.contains("Stack Begin"));
    }

    #[test]
    fn test_ring_buffer_capacity_limit() {
        let mirror = LogMirror::with_capacity(5);
        for i in 0..10 {
            mirror.push_entry(LogEntry {
                timestamp: format!("ts_{}", i),
                uptime_sec: Some(i as f64),
                thread_id: None,
                level: LogLevel::Info,
                channel: "[Output]".to_string(),
                message: format!("Message {}", i),
                raw: format!("Message {}", i),
                in_game: true,
            });
        }

        assert_eq!(mirror.len(), 5);
        let entries = mirror.get_entries();
        assert_eq!(entries.first().unwrap().message, "Message 5");
        assert_eq!(entries.last().unwrap().message, "Message 9");
    }

    #[test]
    fn test_filter_entries() {
        let mirror = LogMirror::with_capacity(10);
        mirror.push_entry(LogEntry {
            timestamp: "1".into(),
            uptime_sec: None,
            thread_id: None,
            level: LogLevel::Info,
            channel: "[Output]".into(),
            message: "Alpha item".into(),
            raw: "Alpha item".into(),
            in_game: true,
        });
        mirror.push_entry(LogEntry {
            timestamp: "2".into(),
            uptime_sec: None,
            thread_id: None,
            level: LogLevel::Warning,
            channel: "[FLog::Network]".into(),
            message: "Beta warning".into(),
            raw: "Beta warning".into(),
            in_game: false,
        });
        mirror.push_entry(LogEntry {
            timestamp: "3".into(),
            uptime_sec: None,
            thread_id: None,
            level: LogLevel::Error,
            channel: "[Output]".into(),
            message: "Gamma crash".into(),
            raw: "Gamma crash".into(),
            in_game: true,
        });
        mirror.push_entry(LogEntry {
            timestamp: "4".into(),
            uptime_sec: None,
            thread_id: None,
            level: LogLevel::Error,
            channel: "[FLog::Graphics]".into(),
            message: "Vulkan surface lost".into(),
            raw: "Vulkan surface lost".into(),
            in_game: false,
        });

        let warnings = mirror.filter_entries("", Some(LogLevel::Warning), None);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].message, "Beta warning");

        let search = mirror.filter_entries("crash", None, None);
        assert_eq!(search.len(), 1);
        assert_eq!(search[0].message, "Gamma crash");

        let channel_filter = mirror.filter_entries("", None, Some("[Output]"));
        assert_eq!(channel_filter.len(), 2);

        // Info / Warnings / Errors mode excludes Luau [Output] when exclude_luau_output = true
        let engine_errors = mirror.filter_entries_with_options("", Some(LogLevel::Error), None, true, true);
        assert_eq!(engine_errors.len(), 1);
        assert_eq!(engine_errors[0].channel, "[FLog::Graphics]");

        // Luau [Output] mode only includes in-game Luau output entries
        let luau_only = mirror.filter_entries_with_options("", None, Some("[Output]"), false, true);
        assert_eq!(luau_only.len(), 2);
    }

    #[test]
    fn test_out_of_game_skips_luau_output_but_captures_engine_logs() {
        let mut in_game = false;

        // Startup Studio/Client chatter on [FLog::Output] while not in game is NOT captured as Luau input
        assert!(process_log_stream_line(
            "2026-11-14T21:33:02.134Z,1.134,0830,6,Warning [FLog::Output] Hello world, CLI-208683!",
            &mut in_game
        )
        .is_none());
        assert!(!in_game);

        // Out-of-game engine Info/Warning/Error logs ARE still captured
        let eng_warn = process_log_stream_line(
            "2026-11-14T21:33:05.000Z,4.000,0830,2 [FLog::Graphics] Shader cache warm warning",
            &mut in_game,
        )
        .expect("Out-of-game engine warning must be captured");
        assert!(!eng_warn.in_game);
        assert_eq!(eng_warn.level, LogLevel::Warning);
        assert_eq!(eng_warn.channel, "[FLog::Graphics]");

        // Entering game / Studio Play Solo enables Luau capture
        let stage = process_log_stream_line(
            "2026-11-14T21:33:21.186Z,20.186,6ccc,6,Info [FLog::DMListenerBridge] currentGst=StudioGameStateType_PlayClient",
            &mut in_game,
        )
        .unwrap();
        assert!(in_game);
        assert!(stage.in_game);

        let luau_line = process_log_stream_line(
            "2026-11-14T21:33:22.000Z,21.000,6ccc,6 [FLog::Output] Player spawned in arena!",
            &mut in_game,
        )
        .expect("In-game Luau output must be captured");
        assert!(luau_line.in_game);
        assert!(luau_line.is_luau_output());

        // Returning to Edit / LuaApp disables Luau capture again
        let _ = process_log_stream_line(
            "2026-11-14T21:34:00.000Z,59.000,6ccc,6,Info [FLog::AssetDataModelManager] Setting StudioGameStateType to StudioGameStateType_Edit",
            &mut in_game,
        );
        assert!(!in_game);
        assert!(process_log_stream_line(
            "2026-11-14T21:34:01.000Z,60.000,6ccc,6 [FLog::Output] RobloxDocManager::removeDoc type 0",
            &mut in_game,
        )
        .is_none());
    }

    #[test]
    fn test_find_latest_roblox_log_in_temp_dir() {
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_test_logs_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp_dir);

        let file1 = temp_dir.join("0.1_20261031T010000Z_Player_1.log");
        let file2 = temp_dir.join("0.1_20261031T020000Z_Player_2.log");

        let mut f1 = File::create(&file1).unwrap();
        writeln!(f1, "log 1").unwrap();
        drop(f1);

        std::thread::sleep(Duration::from_millis(50));

        let mut f2 = File::create(&file2).unwrap();
        writeln!(f2, "log 2").unwrap();
        drop(f2);

        let latest = find_latest_roblox_log(&temp_dir);
        assert_eq!(latest, Some(file2.clone()));

        let _ = std::fs::remove_file(file1);
        let _ = std::fs::remove_file(file2);
        let _ = std::fs::remove_dir(temp_dir);
    }

    #[test]
    fn test_log_mirror_stop_wakes_immediately_without_sleep_stall() {
        let mut mirror = LogMirror::new();
        mirror.set_ui_active(false);
        mirror.start();
        std::thread::sleep(Duration::from_millis(40));
        let start = Instant::now();
        mirror.stop();
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_millis(550),
            "LogMirror::stop() should wake immediately via Condvar instead of waiting 900ms, took {:?}",
            elapsed
        );
    }

    #[test]
    fn test_m6_summary_cache_counts_and_channels_track_eviction_and_clear() {
        let mirror = LogMirror::with_capacity(4);
        assert_eq!(mirror.error_and_warning_counts(), (0, 0));
        assert!(mirror.active_channels().is_empty());

        for (lvl, chan, msg) in [
            (LogLevel::Error, "[FLog::Http]", "err1"),
            (LogLevel::Warning, "[FLog::Http]", "warn1"),
            (LogLevel::Error, "[FLog::Graphics]", "err2"),
            (LogLevel::Info, "[FLog::Output]", "info1"),
        ] {
            mirror.push_entry(LogEntry {
                timestamp: "t".into(),
                uptime_sec: None,
                thread_id: None,
                level: lvl,
                channel: chan.into(),
                message: msg.into(),
                raw: msg.into(),
                in_game: true,
            });
        }

        assert_eq!(mirror.error_and_warning_counts(), (2, 1));
        assert_eq!(
            mirror.active_channels(),
            vec![
                ("[FLog::Http]".to_string(), 2),
                ("[FLog::Graphics]".to_string(), 1),
                ("[FLog::Output]".to_string(), 1),
            ]
        );
        assert_eq!(
            mirror.distinct_channels(),
            vec![
                "[FLog::Http]".to_string(),
                "[FLog::Graphics]".to_string(),
                "[FLog::Output]".to_string(),
            ]
        );

        // Ring buffer eviction removes oldest Error ("[FLog::Http]")
        mirror.push_entry(LogEntry {
            timestamp: "t2".into(),
            uptime_sec: None,
            thread_id: None,
            level: LogLevel::Warning,
            channel: "[FLog::Network]".into(),
            message: "warn2".into(),
            raw: "warn2".into(),
            in_game: true,
        });
        assert_eq!(mirror.error_and_warning_counts(), (1, 2));
        assert_eq!(
            mirror.active_channels(),
            vec![
                ("[FLog::Graphics]".to_string(), 1),
                ("[FLog::Http]".to_string(), 1),
                ("[FLog::Network]".to_string(), 1),
                ("[FLog::Output]".to_string(), 1),
            ]
        );

        mirror.clear();
        assert_eq!(mirror.error_and_warning_counts(), (0, 0));
        assert!(mirror.active_channels().is_empty());
    }

    #[test]
    fn test_m6_exclude_filters_and_quoted_tokens() {
        let mirror = LogMirror::with_capacity(16);
        for (chan, msg) in [
            ("[FLog::Http]", "GET /asset telemetry ping"),
            ("[FLog::Network]", "Connected to game server"),
            ("[FLog::Network]", "Heartbeat telemetry ping"),
            ("[FLog::Graphics]", "foo-bar device - ready"),
        ] {
            mirror.push_entry(LogEntry {
                timestamp: "t".into(),
                uptime_sec: None,
                thread_id: None,
                level: LogLevel::Info,
                channel: chan.into(),
                message: msg.into(),
                raw: format!("{} {}", chan, msg),
                in_game: true,
            });
        }

        let no_http = mirror.filter_entries("-FLog::Http", None, None);
        assert_eq!(no_http.len(), 3);
        assert!(no_http.iter().all(|e| e.channel != "[FLog::Http]"));

        let net_no_tel = mirror.filter_entries("Network -telemetry", None, None);
        assert_eq!(net_no_tel.len(), 1);
        assert_eq!(net_no_tel[0].message, "Connected to game server");

        let quoted = mirror.filter_entries(r#""game server" -"telemetry ping""#, None, None);
        assert_eq!(quoted.len(), 1);
        assert_eq!(quoted[0].message, "Connected to game server");

        // Bare "-" and intra-word "foo-bar" remain literal positive tokens
        assert_eq!(mirror.filter_entries("-", None, None).len(), 1);
        assert_eq!(mirror.filter_entries("foo-bar", None, None).len(), 1);
    }

    #[test]
    fn test_m6_case_sensitive_and_simple_regex_matching_and_errors() {
        let mirror = LogMirror::with_capacity(16);
        mirror.push_entry(LogEntry {
            timestamp: "t".into(),
            uptime_sec: None,
            thread_id: None,
            level: LogLevel::Error,
            channel: "[FLog::Http]".into(),
            message: "Request failed with HTTP 503 error".into(),
            raw: "[FLog::Http] Request failed with HTTP 503 error".into(),
            in_game: true,
        });
        mirror.push_entry(LogEntry {
            timestamp: "t".into(),
            uptime_sec: None,
            thread_id: None,
            level: LogLevel::Info,
            channel: "[FLog::Graphics]".into(),
            message: "Direct3D11 Vulkan Ready".into(),
            raw: "[FLog::Graphics] Direct3D11 Vulkan Ready".into(),
            in_game: true,
        });

        let cs_opts = LogSearchOptions {
            case_sensitive: true,
            ..Default::default()
        };
        assert_eq!(
            mirror.filter_entries_advanced("Vulkan", &cs_opts).unwrap().len(),
            1
        );
        assert_eq!(
            mirror.filter_entries_advanced("vulkan", &cs_opts).unwrap().len(),
            0
        );

        let rx_ci = LogSearchOptions {
            use_regex: true,
            case_sensitive: false,
            ..Default::default()
        };
        assert_eq!(
            mirror
                .filter_entries_advanced(r"^request.*(500|503)\s+error$", &rx_ci)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            mirror
                .filter_entries_advanced(r"Direct3D\d{2}\s+[V-Z][a-z]+", &rx_ci)
                .unwrap()
                .len(),
            1
        );

        let rx_cs = LogSearchOptions {
            use_regex: true,
            case_sensitive: true,
            ..Default::default()
        };
        assert_eq!(
            mirror
                .filter_entries_advanced(r"^Request", &rx_cs)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            mirror
                .filter_entries_advanced(r"^request", &rx_cs)
                .unwrap()
                .len(),
            0
        );

        // Invalid patterns must cleanly return Err without panicking
        for bad in ["[unclosed", "(?bad)", "*+?", "\\", "a{5,2}", "unmatched)", "(a*)*{2}"] {
            assert!(
                mirror.filter_entries_advanced(bad, &rx_ci).is_err(),
                "Expected Err for malformed regex {:?}",
                bad
            );
        }

        // ReDoS-prone nested quantifier pattern terminates immediately
        let redos_re = SimpleRegex::compile("(a+)+b", true).unwrap();
        assert!(!redos_re.is_match(&"a".repeat(200)));
        assert!(redos_re.is_match(&format!("{}b", "a".repeat(200))));
    }

    #[test]
    fn test_find_latest_roblox_log_skips_crash_handler_logs() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_log_filter_crashhandler_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let player_log = dir.join("0.751.0_Player_ABC_last.log");
        let crash_log = dir.join("0.751.0_Player_ABC_CrashHandler_last.log");
        std::fs::write(&player_log, "player session").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&crash_log, "crash handler session").unwrap();

        let picked = find_latest_roblox_log_with_filter(&dir, LogTargetFilter::PlayerOnly);
        assert_eq!(picked.as_deref(), Some(player_log.as_path()));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_log_watcher_calm_cadence_and_zero_clone_counts_cache() {
        assert_eq!(
            log_watcher_cadence(true),
            (Duration::from_millis(500), Duration::from_millis(140))
        );
        assert_eq!(
            log_watcher_cadence(false),
            (Duration::from_millis(10_000), Duration::from_millis(2500))
        );

        let mirror = LogMirror::with_capacity(8);
        assert_eq!(mirror.error_and_warning_counts(), (0, 0));
        // Second call serves directly from generation-matched cache without cloning
        assert_eq!(mirror.error_and_warning_counts(), (0, 0));

        mirror.push_entry(LogEntry {
            timestamp: "t1".into(),
            uptime_sec: None,
            thread_id: None,
            level: LogLevel::Error,
            channel: "[FLog::Graphics]".into(),
            message: "err".into(),
            raw: "err".into(),
            in_game: true,
        });
        assert_eq!(mirror.error_and_warning_counts(), (1, 0));
        assert_eq!(mirror.error_and_warning_counts(), (1, 0));
        assert_eq!(
            mirror.active_channels(),
            vec![("[FLog::Graphics]".to_string(), 1)]
        );
    }

    #[test]
    fn test_chunked_tail_512kb_cap_buffer_shrink_and_arc_snapshot() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_log_chunked_tail_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log_path = dir.join("0.751.0_Player_big.log");

        // Write ~700 KB of structured engine log lines (> 512 KB MAX_INITIAL_TAIL_BYTES)
        {
            let mut f = File::create(&log_path).unwrap();
            for i in 0..8000u32 {
                writeln!(
                    f,
                    "2026-12-23T01:00:00.000Z,{}.000,1a2b,1 [FLog::Graphics] Frame pipeline tick {:05} payload_padding_abcdef0123456789",
                    i, i
                )
                .unwrap();
            }
        }
        let file_len = std::fs::metadata(&log_path).unwrap().len();
        assert!(file_len > MAX_INITIAL_TAIL_BYTES);

        let entries = RwLock::new(VecDeque::new());
        let generation = AtomicU64::new(0);
        let running = AtomicBool::new(true);
        let mut offset = 0u64;
        let mut in_game = false;
        let mut read_buf = Vec::new();

        tail_log_file_chunked(
            &log_path,
            &mut offset,
            &mut in_game,
            &mut read_buf,
            &entries,
            &generation,
            &running,
            LogMirror::DEFAULT_CAPACITY,
        );

        assert_eq!(offset, file_len);
        assert!(
            read_buf.capacity() <= READ_BUF_SHRINK_THRESHOLD,
            "read_buffer should shrink after chunked burst, cap={}",
            read_buf.capacity()
        );
        let guard = entries.read().unwrap();
        assert_eq!(guard.len(), LogMirror::DEFAULT_CAPACITY);
        // Last line must be intact with zero split lines
        assert!(guard.back().unwrap().message.contains("tick 07999"));
        // Verify no split/corrupt lines
        for e in guard.iter() {
            assert_eq!(e.channel, "[FLog::Graphics]");
            assert!(e.message.starts_with("Frame pipeline tick "));
        }
        drop(guard);

        // Verify Arc snapshot shares exact pointers (zero String clone)
        let mirror = LogMirror::with_capacity(8);
        mirror.push_entry(parse_log_line(
            "2026-12-23T01:00:00.000Z,1.000,1a2b,2 [FLog::Network] Snapshot arc test",
        ));
        let (g1, snap1) = mirror.snapshot_arc();
        let (g2, snap2) = mirror.snapshot_arc();
        assert_eq!(g1, g2);
        assert_eq!(snap1.len(), 1);
        assert!(Arc::ptr_eq(&snap1[0], &snap2[0]));

        let filtered = mirror
            .filter_entries_advanced_arc("Snapshot", &LogSearchOptions::default())
            .unwrap();
        assert_eq!(filtered.len(), 1);
        assert!(Arc::ptr_eq(&snap1[0], &filtered[0]));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_start_deferred_stays_idle_and_wakes_fast_on_ui_demand_or_stop() {
        let mut mirror = LogMirror::start_deferred(LogTargetFilter::StudioOnly);
        assert!(mirror.is_running());
        std::thread::sleep(Duration::from_millis(30));
        // Unless Studio happens to be actively running on the host, mirror stays deferred idle
        if !crate::launcher::process::is_roblox_studio_running() {
            assert!(mirror.is_deferred_idle());
            assert!(mirror.is_empty());
        }
        mirror.set_ui_demand(true);
        let start = Instant::now();
        mirror.stop();
        assert!(start.elapsed() < Duration::from_millis(550));
    }

    #[test]
    fn test_overlong_single_line_advances_offset_and_skipped_prefix_preserves_in_game_luau() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_log_overlong_and_prefix_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // 1. Overlong >512 KB single line with zero '\n' must emit & advance without stalling
        let overlong_path = dir.join("0.751.0_Player_overlong.log");
        let mut payload = b"2026-12-23T01:00:00.000Z,1.000,1a2b,1 [FLog::Graphics] ".to_vec();
        payload.resize((MAX_INITIAL_TAIL_BYTES as usize) + 4096, b'X');
        std::fs::write(&overlong_path, &payload).unwrap();

        let entries = RwLock::new(VecDeque::new());
        let generation = AtomicU64::new(0);
        let running = AtomicBool::new(true);
        let mut offset = 0u64;
        let mut in_game = true;
        let mut read_buf = Vec::new();
        tail_log_file_chunked(
            &overlong_path,
            &mut offset,
            &mut in_game,
            &mut read_buf,
            &entries,
            &generation,
            &running,
            16,
        );
        assert_eq!(offset, payload.len() as u64);
        assert_eq!(entries.read().unwrap().len(), 1);

        // 2. Large (>512 KB) log where '! Joining game' appears in skipped prefix must keep in_game=true
        // so subsequent Luau [Output] lines in the tail are captured instead of dropped
        let prefix_path = dir.join("0.751.0_Player_prefix_ingame.log");
        {
            let mut f = File::create(&prefix_path).unwrap();
            writeln!(
                f,
                "2026-12-23T01:00:00.000Z,1.000,1a2b,6,Info [FLog::Output] ! Joining game 'abc' place 123"
            )
            .unwrap();
            for i in 0..7000u32 {
                writeln!(
                    f,
                    "2026-12-23T01:00:01.000Z,{}.000,1a2b,6,Info [FLog::Output] Live Luau message {:05} padding_0123456789abcdef0123456789",
                    i, i
                )
                .unwrap();
            }
        }
        let entries2 = RwLock::new(VecDeque::new());
        let generation2 = AtomicU64::new(0);
        let mut offset2 = 0u64;
        let mut in_game2 = false;
        let mut read_buf2 = Vec::new();
        tail_log_file_chunked(
            &prefix_path,
            &mut offset2,
            &mut in_game2,
            &mut read_buf2,
            &entries2,
            &generation2,
            &running,
            64,
        );
        assert!(in_game2, "in_game_session must be initialized from skipped prefix");
        let guard2 = entries2.read().unwrap();
        assert_eq!(guard2.len(), 64);
        assert!(guard2.back().unwrap().message.contains("Live Luau message 06999"));
        assert!(guard2.back().unwrap().in_game);

        // 3. PlayerOnly filter must ignore Studio logs (no Studio fallback)
        let studio_only_dir = dir.join("studio_only");
        std::fs::create_dir_all(&studio_only_dir).unwrap();
        let studio_log = studio_only_dir.join("0.751.0_Studio_XYZ_last.log");
        std::fs::write(&studio_log, "studio log").unwrap();
        assert_eq!(
            find_latest_roblox_log_with_filter(&studio_only_dir, LogTargetFilter::PlayerOnly),
            None
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
