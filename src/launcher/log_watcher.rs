#![allow(dead_code)]

use std::collections::VecDeque;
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

/// Non-blocking live Developer Console log mirror and ring buffer
pub struct LogMirror {
    entries: Arc<RwLock<VecDeque<LogEntry>>>,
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
                                                                if lock.len() >= max_capacity {
                                                                    lock.pop_front();
                                                                }
                                                                lock.push_back(entry);
                                                                pushed_any = true;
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
        if let Ok(mut lock) = self.entries.write() {
            if lock.len() >= self.capacity {
                lock.pop_front();
            }
            lock.push_back(entry);
            self.generation.fetch_add(1, Ordering::Release);
        }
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
        let search_trimmed = search.trim();
        let Ok(lock) = self.entries.read() else {
            return Vec::new();
        };

        lock.iter()
            .filter(|entry| {
                if let Some(expected_level) = level_filter {
                    if entry.level != expected_level {
                        return false;
                    }
                    if exclude_luau_output && entry.is_luau_output() {
                        return false;
                    }
                }

                if let Some(expected_chan) = channel_filter {
                    if expected_chan.eq_ignore_ascii_case("[Output]") {
                        if !entry.is_luau_output() {
                            return false;
                        }
                        if luau_in_game_only && !entry.in_game {
                            return false;
                        }
                    } else if !entry.channel.eq_ignore_ascii_case(expected_chan) {
                        return false;
                    }
                }

                if !search_trimmed.is_empty()
                    && !contains_ignore_ascii_case(&entry.message, search_trimmed)
                    && !contains_ignore_ascii_case(&entry.channel, search_trimmed)
                    && !contains_ignore_ascii_case(&entry.raw, search_trimmed)
                {
                    return false;
                }

                true
            })
            .cloned()
            .collect()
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
            elapsed < Duration::from_millis(250),
            "LogMirror::stop() should wake immediately via Condvar instead of waiting 900ms, took {:?}",
            elapsed
        );
    }
}
