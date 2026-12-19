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

/// Locates the most recently modified active Roblox or Roblox Studio log file in a directory,
/// honoring an explicit `LogTargetFilter` (`Auto`, `PlayerOnly`, or `StudioOnly`).
pub fn find_latest_roblox_log_with_filter(logs_dir: &Path, filter: LogTargetFilter) -> Option<PathBuf> {
    if !logs_dir.is_dir() {
        return None;
    }

    let studio_running = crate::launcher::process::is_roblox_studio_running();
    let player_running = crate::launcher::process::is_roblox_running();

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
        LogTargetFilter::PlayerOnly => latest_player.or(latest_any).map(|(p, _)| p),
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

/// Non-blocking live Developer Console log mirror and ring buffer
pub struct LogMirror {
    entries: Arc<RwLock<VecDeque<LogEntry>>>,
    summary_cache: Arc<RwLock<LogMirrorSummaryCache>>,
    active_log_path: Arc<RwLock<Option<PathBuf>>>,
    target_filter: Arc<RwLock<LogTargetFilter>>,
    force_rescan: Arc<AtomicBool>,
    is_running: Arc<AtomicBool>,
    is_paused: Arc<AtomicBool>,
    ui_active: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    capacity: usize,
    stop_wake: Arc<(Mutex<bool>, Condvar)>,
    worker_handle: Option<std::thread::JoinHandle<()>>,
}

impl Default for LogMirror {
    fn default() -> Self {
        Self::new()
    }
}

fn wait_for_poll_or_stop(stop_wake: &(Mutex<bool>, Condvar), running_flag: &AtomicBool, dur: Duration) {
    if !running_flag.load(Ordering::SeqCst) {
        return;
    }
    if let Ok(guard) = stop_wake.0.lock() {
        let _ = stop_wake.1.wait_timeout_while(guard, dur, |stopped| {
            !*stopped && running_flag.load(Ordering::SeqCst)
        });
    } else {
        std::thread::sleep(dur);
    }
}

impl LogMirror {
    pub const DEFAULT_CAPACITY: usize = 2000;

    pub fn new() -> Self {
        Self::with_capacity(Self::DEFAULT_CAPACITY)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: Arc::new(RwLock::new(VecDeque::with_capacity(capacity))),
            summary_cache: Arc::new(RwLock::new(LogMirrorSummaryCache::default())),
            active_log_path: Arc::new(RwLock::new(None)),
            target_filter: Arc::new(RwLock::new(LogTargetFilter::Auto)),
            force_rescan: Arc::new(AtomicBool::new(false)),
            is_running: Arc::new(AtomicBool::new(false)),
            is_paused: Arc::new(AtomicBool::new(false)),
            ui_active: Arc::new(AtomicBool::new(false)),
            generation: Arc::new(AtomicU64::new(0)),
            capacity,
            stop_wake: Arc::new((Mutex::new(false), Condvar::new())),
            worker_handle: None,
        }
    }

    pub fn set_ui_active(&self, active: bool) {
        self.ui_active.store(active, Ordering::Relaxed);
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn set_target_filter(&self, filter: LogTargetFilter) {
        if let Ok(mut guard) = self.target_filter.write() {
            if *guard != filter {
                *guard = filter;
                self.force_rescan.store(true, Ordering::SeqCst);
            }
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
        if self.is_running.swap(true, Ordering::SeqCst) {
            return;
        }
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
        let generation_ref = Arc::clone(&self.generation);
        let stop_wake_ref = Arc::clone(&self.stop_wake);
        let max_capacity = self.capacity;

        let handle = std::thread::Builder::new()
            .name("oxidestrap-log-watcher".to_string())
            .spawn(move || {
                let mut current_path: Option<PathBuf> = None;
                let mut file_offset: u64 = 0;
                let mut in_game_session = false;
                let mut read_buffer: Vec<u8> = Vec::with_capacity(8192);
                let mut last_scan = Instant::now() - Duration::from_secs(5);

                while running_flag.load(Ordering::SeqCst) {
                    if paused_flag.load(Ordering::SeqCst) {
                        wait_for_poll_or_stop(&stop_wake_ref, &running_flag, Duration::from_millis(250));
                        continue;
                    }

                    let active_mode = ui_active_flag.load(Ordering::Relaxed);
                    let scan_interval = if active_mode {
                        Duration::from_millis(500)
                    } else {
                        Duration::from_millis(2500)
                    };

                    // Periodically re-check for newly created log files or explicit filter switch
                    let forced = rescan_flag.swap(false, Ordering::SeqCst);
                    if forced || last_scan.elapsed() >= scan_interval {
                        last_scan = Instant::now();
                        let logs_dir = crate::config::Paths::roblox_logs_dir();
                        let active_filter = filter_ref
                            .read()
                            .map(|g| *g)
                            .unwrap_or(LogTargetFilter::Auto);
                        let newest_opt = find_latest_roblox_log_with_filter(&logs_dir, active_filter);
                        if let Some(newest) = newest_opt {
                            if current_path.as_ref() != Some(&newest) || forced {
                                current_path = Some(newest.clone());
                                file_offset = 0; // Read from beginning for full session history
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

                    if let Some(ref path) = current_path {
                        if let Ok(meta) = std::fs::metadata(path) {
                            let file_len = meta.len();
                            if file_len > file_offset {
                                if let Ok(mut file) = File::open(path) {
                                    // Avoid parsing tens of megabytes of stale Studio history on initial attach
                                    const MAX_INITIAL_TAIL_BYTES: u64 = 4 * 1024 * 1024;
                                    let mut skipped_prefix = false;
                                    if file_offset == 0 && file_len > MAX_INITIAL_TAIL_BYTES {
                                        file_offset = file_len - MAX_INITIAL_TAIL_BYTES;
                                        skipped_prefix = true;
                                    }
                                    if file.seek(SeekFrom::Start(file_offset)).is_ok() {
                                        read_buffer.clear();
                                        if let Ok(bytes_read) = file.read_to_end(&mut read_buffer) {
                                            if bytes_read > 0 {
                                                let start_trim = if skipped_prefix {
                                                    read_buffer.iter().position(|&b| b == b'\n').map(|p| p + 1).unwrap_or(0)
                                                } else {
                                                    0
                                                };
                                                // Advance up to the last newline to guarantee zero split lines
                                                let valid_len = if let Some(pos) = read_buffer.iter().rposition(|&b| b == b'\n') {
                                                    pos + 1
                                                } else {
                                                    0
                                                };

                                                if valid_len > start_trim {
                                                    file_offset += valid_len as u64;
                                                    let text = String::from_utf8_lossy(&read_buffer[start_trim..valid_len]);
                                                    let mut pushed_any = false;
                                                    if let Ok(mut lock) = entries_ref.write() {
                                                        for line in text.lines() {
                                                            if !running_flag.load(Ordering::Relaxed) {
                                                                break;
                                                            }
                                                            if let Some(entry) = process_log_stream_line(line, &mut in_game_session) {
                                                                if max_capacity > 0 {
                                                                    if lock.len() >= max_capacity {
                                                                        lock.pop_front();
                                                                    }
                                                                    lock.push_back(entry);
                                                                    pushed_any = true;
                                                                }
                                                            }
                                                        }
                                                    }
                                                    if pushed_any {
                                                        generation_ref.fetch_add(1, Ordering::Release);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            } else if file_len < file_offset {
                                // File truncated or rotated
                                file_offset = 0;
                                in_game_session = false;
                            }
                        }
                    }

                    let sleep_ms = if ui_active_flag.load(Ordering::Relaxed) {
                        140
                    } else {
                        900
                    };
                    wait_for_poll_or_stop(&stop_wake_ref, &running_flag, Duration::from_millis(sleep_ms));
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
            .map(|l| l.iter().cloned().collect())
            .unwrap_or_default()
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

    fn ensure_summary_cache(&self) -> Option<LogMirrorSummaryCache> {
        let entries_guard = self.entries.read().ok()?;
        let current_gen = self.generation.load(Ordering::Acquire);
        if let Ok(cache) = self.summary_cache.read() {
            if cache.generation == current_gen {
                return Some(cache.clone());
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

        let updated = LogMirrorSummaryCache {
            generation: current_gen,
            error_count,
            warning_count,
            channels,
        };
        if let Ok(mut cache_write) = self.summary_cache.write() {
            *cache_write = updated.clone();
        }
        Some(updated)
    }

    pub fn error_and_warning_counts(&self) -> (usize, usize) {
        self.ensure_summary_cache()
            .map(|c| (c.error_count, c.warning_count))
            .unwrap_or((0, 0))
    }

    pub fn active_channels(&self) -> Vec<(String, usize)> {
        self.ensure_summary_cache()
            .map(|c| c.channels)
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

                if let Some(ref re) = compiled_regex {
                    if !re.is_match(&entry.message)
                        && !re.is_match(&entry.channel)
                        && !re.is_match(&entry.raw)
                    {
                        return false;
                    }
                } else if let Some(ref tokens) = parsed_tokens {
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
            })
            .cloned()
            .collect();

        Ok(out)
    }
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
}
