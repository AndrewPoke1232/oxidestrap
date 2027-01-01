//! Automatic Local Crash Reports & Privacy-Redacted Crash Submission
//!
//! Captures privacy-redacted crash diagnostics whenever:
//! - Roblox Player (`RobloxPlayerBeta.exe`) crashes or emits fatal log/dump evidence,
//! - Roblox Studio (`RobloxStudioBeta.exe`) crashes or emits fatal log/dump evidence, or
//! - OxideStrap itself encounters an unexpected Rust panic.
//!
//! Safety & privacy invariants:
//! - Local on-disk storage (`%LocalAppData%\OxideStrap\crash_reports\`, capped at 25 files).
//! - Automatic privacy-redacted submission to OxideStrap's Crash Inbox is enabled by default
//!   (`AppConfig::auto_send_crash_reports = true`) and can be disabled anytime in Settings;
//!   manual submission and pre-filled GitHub Issues (`AndrewPoke1232/oxidestrap/issues/new`)
//!   remain available in the Crash Reports tab.
//! - Redacts Windows usernames (`C:\Users\<USER>\`), `.ROBLOSECURITY` cookies, auth tickets,
//!   bearer/session tokens, and Crashpad `sentry_key` values before saving or transmitting.
//! - Zero process injection or debugging hooks: reads `GetExitCodeProcess` only after exit,
//!   plus read-only scanning of Roblox's own logs and Crashpad/WER `.dmp` metadata.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{AppConfig, AppState, Paths};
use crate::fastflags::manager::FastFlagManager;
use crate::launcher::crash_doctor::CrashDoctor;
use crate::launcher::fps_optimizer::SmartFpsOptimizer;
use crate::launcher::gpu_driver::probe_vendor_driver_apis;
use crate::launcher::os_compat::OsInfo;
use crate::launcher::perf_runtime::detect_cpu_topology;
use crate::launcher::updater::{OxideStrapUpdater, RobloxUpdater};

pub const MAX_STORED_CRASH_REPORTS: usize = 25;
pub const CRASH_INBOX_BASE_URL: &str = "https://oxidestrap-crash-inbox.andrewsoft45.workers.dev";
const MAX_LOG_TAIL_READ_BYTES: u64 = 262_144;
const MAX_LOG_TAIL_LINES: usize = 80;
const MAX_ERROR_HIGHLIGHTS: usize = 35;
const MAX_GITHUB_ISSUE_URL_LEN: usize = 5_500;
const MAX_INBOX_UPLOAD_BYTES: usize = 62_000;
const MAX_ACCEPTED_POW_BITS: u32 = 22;
const MAX_POW_ITERATIONS: u64 = 8_000_000;
const AUTO_SEND_MAX_ATTEMPTS: u32 = 6;
const AUTO_SEND_MAX_PER_WAVE: usize = 2;
const AUTO_SEND_MAX_AGE_SECS: u64 = 14 * 86_400;
const CRASH_UPLOAD_MUTEX_NAME: &str = "Local\\OxideStrap_CrashUpload_Lock";

static PANIC_HOOK_ACTIVE: AtomicBool = AtomicBool::new(false);
static CRASH_REPORTS_ENABLED_CACHE: AtomicBool = AtomicBool::new(true);
static REPORT_ID_COUNTER: AtomicU64 = AtomicU64::new(0);
static CRASH_UPLOAD_WAVE_ACTIVE: AtomicBool = AtomicBool::new(false);
static INBOX_AGENT: OnceLock<Result<ureq::Agent, String>> = OnceLock::new();

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Returns the required retry backoff in seconds before the next automatic crash upload attempt.
pub fn auto_send_backoff_secs(upload_attempts: u32) -> u64 {
    match upload_attempts {
        0 => 0,
        1 => 30,
        2 => 120,
        3 => 600,
        4 => 1800,
        _ => 7200,
    }
}

fn is_report_within_max_age(report: &CrashReport, now_unix: u64, max_age_secs: u64) -> bool {
    let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(&report.captured_at_utc) else {
        return false;
    };
    let ts = parsed.timestamp();
    if ts < 0 {
        return false;
    }
    now_unix.saturating_sub(ts as u64) <= max_age_secs
}

fn is_report_eligible_for_auto_send(report: &CrashReport, now_unix: u64) -> bool {
    if !report.auto_send_eligible
        || report.is_manual_snapshot
        || report.uploaded_report_id.is_some()
        || report.upload_attempts >= AUTO_SEND_MAX_ATTEMPTS
    {
        return false;
    }
    if !is_report_within_max_age(report, now_unix, AUTO_SEND_MAX_AGE_SECS) {
        return false;
    }
    if report.upload_attempts > 0 {
        if let Some(last_try) = report.last_upload_attempt_unix {
            let required = auto_send_backoff_secs(report.upload_attempts);
            if now_unix.saturating_sub(last_try) < required {
                return false;
            }
        }
    }
    true
}

struct CrashUploadLockGuard {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
    #[cfg(windows)]
    mutex_acquired: bool,
}

impl CrashUploadLockGuard {
    fn try_acquire(timeout_ms: u32) -> Option<Self> {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Threading::{
                CreateMutexW, ReleaseMutex, WaitForSingleObject,
            };

            let wide: Vec<u16> = CRASH_UPLOAD_MUTEX_NAME
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            unsafe {
                let handle = CreateMutexW(std::ptr::null(), 0, wide.as_ptr());
                if !handle.is_null() {
                    let wait_res = WaitForSingleObject(handle, timeout_ms);
                    // 0 = WAIT_OBJECT_0, 0x80 = WAIT_ABANDONED
                    if wait_res == 0 || wait_res == 0x80 {
                        if CRASH_UPLOAD_WAVE_ACTIVE
                            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                            .is_err()
                        {
                            let _ = ReleaseMutex(handle);
                            CloseHandle(handle);
                            return None;
                        }
                        return Some(Self {
                            handle,
                            mutex_acquired: true,
                        });
                    }
                    CloseHandle(handle);
                    return None;
                }
            }
            // Fallback to in-process guard only if OS mutex could not be created
            if CRASH_UPLOAD_WAVE_ACTIVE
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                return None;
            }
            Some(Self {
                handle: std::ptr::null_mut(),
                mutex_acquired: false,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = timeout_ms;
            if CRASH_UPLOAD_WAVE_ACTIVE
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                return None;
            }
            Some(Self {})
        }
    }
}

impl Drop for CrashUploadLockGuard {
    fn drop(&mut self) {
        CRASH_UPLOAD_WAVE_ACTIVE.store(false, Ordering::Release);
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Threading::ReleaseMutex;
            if !self.handle.is_null() {
                if self.mutex_acquired {
                    let _ = ReleaseMutex(self.handle);
                }
                CloseHandle(self.handle);
            }
        }
    }
}

/// Updates the lock-free cache of `AppConfig::enable_crash_reports` read by the Rust panic hook.
#[allow(dead_code)]
pub fn set_crash_reports_enabled_cache(enabled: bool) {
    CRASH_REPORTS_ENABLED_CACHE.store(enabled, Ordering::Relaxed);
}

fn next_report_id(now: chrono::DateTime<Utc>, slug: &str, detail: &str) -> String {
    let seq = REPORT_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!(
        "{}_{:03}_{}_{}_{}",
        now.format("%Y%m%d_%H%M%S"),
        now.timestamp_subsec_millis(),
        slug,
        detail,
        seq
    )
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        s.chars().take(max_chars).collect()
    }
}

fn sanitize_json_value(val: &Value) -> Value {
    match val {
        Value::String(s) => Value::String(sanitize_text(s)),
        Value::Array(arr) => Value::Array(arr.iter().map(sanitize_json_value).collect()),
        Value::Object(obj) => Value::Object(
            obj.iter()
                .map(|(k, v)| (sanitize_text(k), sanitize_json_value(v)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn sanitize_flags_map(map: &serde_json::Map<String, Value>) -> serde_json::Map<String, Value> {
    map.iter()
        .map(|(k, v)| (sanitize_text(k), sanitize_json_value(v)))
        .collect()
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum CrashTarget {
    RobloxPlayer,
    RobloxStudio,
    OxideStrap,
}

impl CrashTarget {
    pub fn display_name(self) -> &'static str {
        match self {
            CrashTarget::RobloxPlayer => "Roblox Player",
            CrashTarget::RobloxStudio => "Roblox Studio",
            CrashTarget::OxideStrap => "OxideStrap",
        }
    }

    pub fn file_slug(self) -> &'static str {
        match self {
            CrashTarget::RobloxPlayer => "RobloxPlayer",
            CrashTarget::RobloxStudio => "RobloxStudio",
            CrashTarget::OxideStrap => "OxideStrap",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CrashReport {
    pub id: String,
    pub captured_at_utc: String,
    pub target: CrashTarget,
    pub pid: u32,
    pub session_duration_secs: Option<u64>,
    pub exit_code: Option<u32>,
    pub exit_code_hex: String,
    pub exit_code_name: String,
    pub crash_reason: String,
    pub probable_cause: String,
    pub is_manual_snapshot: bool,
    pub safe_mode: bool,
    pub oxidestrap_version: String,
    pub roblox_version: Option<String>,
    pub place_id: Option<u64>,
    pub job_id: Option<String>,
    pub os_version: String,
    pub hardware_summary: String,
    pub cpu_pinning_strategy: String,
    pub vendor_gpu_sdks: String,
    pub rendering_api: String,
    pub target_fps: u32,
    pub active_network_boost: Option<String>,
    pub runtime_flags_summary: String,
    pub active_fastflags_count: usize,
    pub active_fastflags: serde_json::Map<String, Value>,
    pub crash_doctor_issues: Vec<String>,
    pub log_file_name: Option<String>,
    pub crash_dumps_detected: Vec<String>,
    pub error_highlights: Vec<String>,
    pub sanitized_log_tail: Vec<String>,
    pub panic_location: Option<String>,
    pub panic_message: Option<String>,
    pub panic_backtrace: Option<String>,
    #[serde(default)]
    pub uploaded_report_id: Option<String>,
    #[serde(default)]
    pub uploaded_at_utc: Option<String>,
    #[serde(default)]
    pub auto_send_eligible: bool,
    #[serde(default)]
    pub upload_attempts: u32,
    #[serde(default)]
    pub last_upload_attempt_unix: Option<u64>,
    #[serde(default)]
    pub last_upload_error: Option<String>,
}

impl Default for CrashReport {
    fn default() -> Self {
        Self {
            id: String::new(),
            captured_at_utc: String::new(),
            target: CrashTarget::RobloxPlayer,
            pid: 0,
            session_duration_secs: None,
            exit_code: None,
            exit_code_hex: "N/A".to_string(),
            exit_code_name: "Unknown".to_string(),
            crash_reason: String::new(),
            probable_cause: String::new(),
            is_manual_snapshot: false,
            safe_mode: false,
            oxidestrap_version: env!("CARGO_PKG_VERSION").to_string(),
            roblox_version: None,
            place_id: None,
            job_id: None,
            os_version: String::new(),
            hardware_summary: String::new(),
            cpu_pinning_strategy: String::new(),
            vendor_gpu_sdks: String::new(),
            rendering_api: String::new(),
            target_fps: 0,
            active_network_boost: None,
            runtime_flags_summary: String::new(),
            active_fastflags_count: 0,
            active_fastflags: serde_json::Map::new(),
            crash_doctor_issues: Vec::new(),
            log_file_name: None,
            crash_dumps_detected: Vec::new(),
            error_highlights: Vec::new(),
            sanitized_log_tail: Vec::new(),
            panic_location: None,
            panic_message: None,
            panic_backtrace: None,
            uploaded_report_id: None,
            uploaded_at_utc: None,
            auto_send_eligible: false,
            upload_attempts: 0,
            last_upload_attempt_unix: None,
            last_upload_error: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashSubmitReceipt {
    pub report_id: String,
    pub fingerprint: String,
    pub deduplicated: bool,
}

#[derive(Debug, Clone)]
struct SubmitWaveError {
    message: String,
    abort_wave: bool,
}

impl SubmitWaveError {
    fn rate_limited(message: String) -> Self {
        Self {
            message,
            abort_wave: true,
        }
    }

    fn transport(message: String) -> Self {
        Self {
            message,
            abort_wave: true,
        }
    }

    fn permanent(message: String) -> Self {
        Self {
            message,
            abort_wave: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct InboxChallengeToken {
    challenge_id: String,
    issued_at: i64,
    expires_at: i64,
    difficulty_bits: u32,
    sig: String,
}

#[derive(Debug, Deserialize)]
struct InboxChallengeResponse {
    ok: bool,
    challenge: Option<InboxChallengeToken>,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct InboxSubmitResponse {
    ok: bool,
    report_id: Option<String>,
    fingerprint: Option<String>,
    #[serde(default)]
    deduplicated: bool,
    error: Option<String>,
}

/// Counts leading zero bits in a SHA-256 digest (matches Cloudflare Worker `countLeadingZeroBits`).
pub fn count_leading_zero_bits(bytes: &[u8]) -> u32 {
    let mut count = 0u32;
    for &b in bytes {
        if b == 0 {
            count += 8;
        } else {
            count += b.leading_zeros();
            break;
        }
    }
    count
}

#[inline]
fn format_u64_ascii(mut n: u64, buf: &mut [u8; 20]) -> &[u8] {
    if n == 0 {
        buf[19] = b'0';
        return &buf[19..];
    }
    let mut i = 20usize;
    while n > 0 {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    &buf[i..]
}

/// Solves a SHA-256 Proof-of-Work challenge (`SHA-256("<challenge_id>:<nonce>")` having
/// at least `difficulty_bits` leading zero bits). Pre-hashes `<challenge_id>:` once,
/// formats decimal nonces onto a stack buffer, and fast-checks leading zero bytes.
/// Bounded to `1..=22` bits and `8M` iterations so an untrusted server can never hang the CPU.
pub fn solve_pow_challenge(challenge_id: &str, difficulty_bits: u32) -> Option<String> {
    use sha2::{Digest, Sha256};

    if challenge_id.is_empty()
        || challenge_id.len() > 64
        || difficulty_bits == 0
        || difficulty_bits > MAX_ACCEPTED_POW_BITS
    {
        return None;
    }

    let mut base_hasher = Sha256::new();
    base_hasher.update(challenge_id.as_bytes());
    base_hasher.update(b":");

    let full_zero_bytes = (difficulty_bits / 8) as usize;
    let rem_bits = difficulty_bits % 8;
    let rem_mask: u8 = if rem_bits == 0 {
        0
    } else {
        !((1u8 << (8 - rem_bits)) - 1)
    };

    let mut digits = [0u8; 20];
    for nonce in 0..MAX_POW_ITERATIONS {
        let slice = format_u64_ascii(nonce, &mut digits);
        let mut hasher = base_hasher.clone();
        hasher.update(slice);
        let digest = hasher.finalize();

        let mut ok = true;
        let mut idx = 0usize;
        while idx < full_zero_bytes {
            if digest[idx] != 0 {
                ok = false;
                break;
            }
            idx += 1;
        }
        if ok && (rem_mask == 0 || (digest[full_zero_bytes] & rem_mask) == 0) {
            debug_assert!(count_leading_zero_bits(&digest) >= difficulty_bits);
            return Some(nonce.to_string());
        }
    }
    None
}

/// Compacts a cloned `CrashReport` so the serialized `{ challenge, nonce, report }` envelope
/// strictly fits within the Cloudflare Worker's 64 KB cap without dropping root-cause metadata
/// or altering `active_fastflags_count`.
pub fn build_compact_upload_report(report: &CrashReport) -> CrashReport {
    let original_flags_count = report
        .active_fastflags_count
        .max(report.active_fastflags.len());
    let mut r = report.clone();
    r.active_fastflags_count = original_flags_count;
    // Strip local-only transport error text so wire payloads stay minimal and never leak local URLs
    r.last_upload_error = None;

    // Re-redact defensively before any network transmission and cap individual fields
    r.crash_reason = truncate_chars(&sanitize_text(&r.crash_reason), 1_024);
    r.probable_cause = truncate_chars(&sanitize_text(&r.probable_cause), 1_024);
    r.hardware_summary = truncate_chars(&sanitize_text(&r.hardware_summary), 512);
    r.os_version = truncate_chars(&sanitize_text(&r.os_version), 256);
    r.cpu_pinning_strategy = truncate_chars(&sanitize_text(&r.cpu_pinning_strategy), 256);
    r.vendor_gpu_sdks = truncate_chars(&sanitize_text(&r.vendor_gpu_sdks), 512);
    r.runtime_flags_summary = truncate_chars(&sanitize_text(&r.runtime_flags_summary), 512);
    r.job_id = r.job_id.as_deref().map(|s| truncate_chars(&sanitize_text(s), 128));
    r.log_file_name = r
        .log_file_name
        .as_deref()
        .map(|s| truncate_chars(&sanitize_text(s), 256));
    r.crash_dumps_detected = r
        .crash_dumps_detected
        .iter()
        .map(|s| truncate_chars(&sanitize_text(s), 256))
        .collect();
    r.crash_doctor_issues = r
        .crash_doctor_issues
        .iter()
        .map(|s| truncate_chars(&sanitize_text(s), 512))
        .collect();
    r.active_fastflags = sanitize_flags_map(&r.active_fastflags);
    r.error_highlights = r
        .error_highlights
        .iter()
        .map(|s| truncate_chars(&sanitize_text(s), 1_024))
        .collect();
    r.sanitized_log_tail = r
        .sanitized_log_tail
        .iter()
        .map(|s| truncate_chars(&sanitize_text(s), 1_024))
        .collect();
    r.panic_location = r
        .panic_location
        .as_deref()
        .map(|s| truncate_chars(&sanitize_text(s), 512));
    r.panic_message = r
        .panic_message
        .as_deref()
        .map(|s| truncate_chars(&sanitize_text(s), 2_048));
    r.panic_backtrace = r
        .panic_backtrace
        .as_deref()
        .map(|s| truncate_chars(&sanitize_text(s), 5_500));

    let serialized_len = |rep: &CrashReport| serde_json::to_vec(rep).map_or(usize::MAX, |v| v.len());

    if serialized_len(&r) <= MAX_INBOX_UPLOAD_BYTES {
        return r;
    }

    // 1. Loop-trim sanitized_log_tail (keeping newest lines)
    while !r.sanitized_log_tail.is_empty() && serialized_len(&r) > MAX_INBOX_UPLOAD_BYTES {
        let keep = r.sanitized_log_tail.len() / 2;
        if keep == 0 {
            r.sanitized_log_tail.clear();
        } else {
            let skip = r.sanitized_log_tail.len() - keep;
            r.sanitized_log_tail = r.sanitized_log_tail.split_off(skip);
        }
    }

    // 2. Loop-trim active_fastflags (preserving r.active_fastflags_count = original count!)
    while !r.active_fastflags.is_empty() && serialized_len(&r) > MAX_INBOX_UPLOAD_BYTES {
        let keep = r.active_fastflags.len() / 2;
        if keep == 0 {
            r.active_fastflags.clear();
        } else {
            r.active_fastflags = r.active_fastflags.into_iter().take(keep).collect();
        }
    }

    // 3. Loop-trim error_highlights (keeping newest lines)
    while !r.error_highlights.is_empty() && serialized_len(&r) > MAX_INBOX_UPLOAD_BYTES {
        let keep = r.error_highlights.len() / 2;
        if keep == 0 {
            r.error_highlights.clear();
        } else {
            let skip = r.error_highlights.len() - keep;
            r.error_highlights = r.error_highlights.split_off(skip);
        }
    }

    // 4. Loop-trim crash_doctor_issues
    while !r.crash_doctor_issues.is_empty() && serialized_len(&r) > MAX_INBOX_UPLOAD_BYTES {
        let keep = r.crash_doctor_issues.len() / 2;
        r.crash_doctor_issues.truncate(keep);
    }

    // 5. Loop-trim panic_backtrace
    while serialized_len(&r) > MAX_INBOX_UPLOAD_BYTES {
        match r.panic_backtrace.as_deref() {
            Some(bt) if !bt.is_empty() => {
                let next_chars = bt.chars().count() / 2;
                if next_chars < 64 {
                    r.panic_backtrace = None;
                } else {
                    r.panic_backtrace = Some(truncate_chars(bt, next_chars));
                }
            }
            _ => break,
        }
    }

    // 6. Ultimate safety cap on remaining fields so serialized payload is guaranteed <= cap
    if serialized_len(&r) > MAX_INBOX_UPLOAD_BYTES {
        r.crash_dumps_detected.truncate(2);
        r.panic_message = r.panic_message.as_deref().map(|s| truncate_chars(s, 512));
        r.crash_reason = truncate_chars(&r.crash_reason, 256);
        r.probable_cause = truncate_chars(&r.probable_cause, 256);
    }
    r
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashClassification {
    pub is_crash: bool,
    pub exit_code_hex: String,
    pub exit_code_name: String,
    pub crash_reason: String,
    pub probable_cause: String,
}

#[derive(Debug, Clone)]
pub struct CrashCaptureContext {
    pub target: CrashTarget,
    pub pid: u32,
    pub exit_code: Option<u32>,
    pub session_start: SystemTime,
    pub was_intentional_cleanup: bool,
    pub safe_mode: bool,
    pub place_id: Option<u64>,
    pub job_id: Option<String>,
    pub known_log_path: Option<PathBuf>,
}

pub struct CrashReportManager;

impl CrashReport {
    /// Formats a clean, privacy-redacted Markdown report suitable for pasting into
    /// GitHub Issues or support chats.
    pub fn format_markdown(&self) -> String {
        self.format_markdown_with_limits(MAX_ERROR_HIGHLIGHTS, MAX_LOG_TAIL_LINES, 120)
    }

    fn format_markdown_with_limits(
        &self,
        max_highlights: usize,
        max_tail_lines: usize,
        max_flag_lines: usize,
    ) -> String {
        let mut out = String::with_capacity(4096);
        out.push_str(&format!(
            "## OxideStrap Crash Report ({})\n\n",
            self.target.display_name()
        ));
        out.push_str(&format!("- **Report ID:** `{}`\n", self.id));
        out.push_str(&format!("- **Captured (UTC):** `{}`\n", self.captured_at_utc));
        out.push_str(&format!(
            "- **Type:** {}\n",
            if self.is_manual_snapshot {
                "Manual Diagnostic Snapshot"
            } else {
                "Automatic Crash Detection"
            }
        ));
        out.push_str(&format!(
            "- **Exit Code:** `{}` ({})\n",
            self.exit_code_hex, self.exit_code_name
        ));
        out.push_str(&format!("- **Crash Reason:** {}\n", self.crash_reason));
        out.push_str(&format!("- **Probable Cause:** {}\n", self.probable_cause));
        if let Some(secs) = self.session_duration_secs {
            out.push_str(&format!("- **Session Duration:** `{}s`\n", secs));
        }
        out.push_str(&format!(
            "- **OxideStrap Version:** `v{}` (Safe Mode: `{}`)\n",
            self.oxidestrap_version, self.safe_mode
        ));
        if let Some(ref ver) = self.roblox_version {
            out.push_str(&format!("- **Roblox Version:** `{}`\n", ver));
        }
        if let Some(pl) = self.place_id {
            out.push_str(&format!("- **Place ID:** `{}`\n", pl));
        }
        if let Some(ref jid) = self.job_id {
            out.push_str(&format!("- **Job ID:** `{}`\n", jid));
        }
        out.push_str(&format!("- **OS:** {}\n", self.os_version));
        out.push_str(&format!("- **Hardware:** {}\n", self.hardware_summary));
        out.push_str(&format!(
            "- **CPU Strategy:** {}\n",
            self.cpu_pinning_strategy
        ));
        out.push_str(&format!("- **GPU Driver SDKs:** {}\n", self.vendor_gpu_sdks));
        out.push_str(&format!(
            "- **Renderer / FPS / Boost:** `{}` | `{} FPS` | `{}`\n",
            self.rendering_api,
            self.target_fps,
            self.active_network_boost.as_deref().unwrap_or("None")
        ));
        if !self.runtime_flags_summary.is_empty() {
            out.push_str(&format!("- **Runtime Tuning:** {}\n", self.runtime_flags_summary));
        }
        if let Some(ref log_name) = self.log_file_name {
            out.push_str(&format!("- **Matched Log File:** `{}`\n", log_name));
        }
        if !self.crash_dumps_detected.is_empty() {
            out.push_str(&format!(
                "- **Crash Dumps Detected:** {}\n",
                self.crash_dumps_detected.join(", ")
            ));
        }

        if let Some(ref msg) = self.panic_message {
            out.push_str("\n### OxideStrap Panic Details\n");
            if let Some(ref loc) = self.panic_location {
                out.push_str(&format!("- **Location:** `{}`\n", loc));
            }
            out.push_str(&format!("- **Message:** `{}`\n", msg));
            if let Some(ref bt) = self.panic_backtrace {
                let bt_lines: Vec<&str> = bt.lines().take(max_tail_lines.min(35)).collect();
                if !bt_lines.is_empty() {
                    out.push_str("\n```text\n");
                    out.push_str(&bt_lines.join("\n"));
                    out.push_str("\n```\n");
                }
            }
        }

        if !self.crash_doctor_issues.is_empty() {
            out.push_str("\n### Crash Doctor Warnings\n");
            for issue in &self.crash_doctor_issues {
                out.push_str(&format!("- {}\n", issue));
            }
        }

        if !self.active_fastflags.is_empty() {
            out.push_str(&format!(
                "\n### Active FastFlags ({} total)\n```json\n",
                self.active_fastflags_count
            ));
            let mut shown = 0usize;
            out.push_str("{\n");
            let total = self.active_fastflags.len();
            for (idx, (k, v)) in self.active_fastflags.iter().enumerate() {
                if shown >= max_flag_lines {
                    let rem = total.saturating_sub(shown);
                    out.push_str(&format!("  \"_truncated\": \"... {} more flags omitted ...\"\n", rem));
                    break;
                }
                let comma = if idx + 1 < total && shown + 1 < max_flag_lines {
                    ","
                } else {
                    ""
                };
                let key_json =
                    serde_json::to_string(k).unwrap_or_else(|_| format!("\"{}\"", k));
                out.push_str(&format!("  {}: {}{}\n", key_json, v, comma));
                shown += 1;
            }
            out.push_str("}\n```\n");
        }

        if !self.error_highlights.is_empty() && max_highlights > 0 {
            out.push_str("\n### Key Error & Crash Lines\n```text\n");
            for line in self.error_highlights.iter().take(max_highlights) {
                out.push_str(line);
                out.push('\n');
            }
            out.push_str("```\n");
        }

        if !self.sanitized_log_tail.is_empty() && max_tail_lines > 0 {
            let skip = self.sanitized_log_tail.len().saturating_sub(max_tail_lines);
            out.push_str(&format!(
                "\n### Sanitized Log Tail (last {} lines)\n```text\n",
                self.sanitized_log_tail.len().saturating_sub(skip)
            ));
            for line in self.sanitized_log_tail.iter().skip(skip) {
                out.push_str(line);
                out.push('\n');
            }
            out.push_str("```\n");
        }

        out
    }

    /// Builds a pre-filled GitHub New Issue URL for `repo_slug` (defaults to `AndrewPoke1232/oxidestrap`)
    /// while strictly staying under safe URL length bounds (`<= 5500` chars) so browsers and
    /// Windows `ShellExecuteW` never fail with `414 URI Too Long`.
    /// Returns `(url, body_was_compacted_for_url)`.
    pub fn build_github_issue_url(&self, repo_slug: &str) -> (String, bool) {
        let slug = OxideStrapUpdater::normalize_repo_slug(repo_slug);
        let raw_title = format!(
            "[Crash Report] {}: {} ({})",
            self.target.display_name(),
            self.crash_reason,
            self.exit_code_hex
        );
        let title: String = raw_title.chars().take(120).collect();
        let enc_title = percent_encode_query(&title);
        let prefix = format!(
            "https://github.com/{}/issues/new?labels=crash-report&title={}&body=",
            slug, enc_title
        );

        let full_md = self.format_markdown();
        let full_encoded = percent_encode_query(&full_md);
        if prefix.len() + full_encoded.len() <= MAX_GITHUB_ISSUE_URL_LEN {
            return (format!("{}{}", prefix, full_encoded), false);
        }

        // Progressively compact sections to fit safely inside URL budget while keeping all root-cause info
        let attempts: [(usize, usize, usize); 4] = [
            (18, 25, 40),
            (10, 12, 20),
            (6, 0, 10),
            (0, 0, 0),
        ];
        for (hl, tail, flags) in attempts {
            let mut md = self.format_markdown_with_limits(hl, tail, flags);
            md.push_str("\n> _Full untruncated crash report was copied to clipboard -- paste below if needed._\n");
            let enc = percent_encode_query(&md);
            if prefix.len() + enc.len() <= MAX_GITHUB_ISSUE_URL_LEN {
                return (format!("{}{}", prefix, enc), true);
            }
        }

        // Ultra-minimal guaranteed fallback
        let minimal = format!(
            "## OxideStrap Crash Report ({})\n- Report ID: `{}`\n- Exit: `{}` ({})\n- Reason: {}\n- OS: {}\n- Hardware: {}\n\n> _Paste the full crash report from your clipboard here._\n",
            self.target.display_name(),
            self.id,
            self.exit_code_hex,
            self.exit_code_name,
            self.crash_reason,
            self.os_version,
            self.hardware_summary
        );
        let enc_min = percent_encode_query(&minimal);
        let budget = MAX_GITHUB_ISSUE_URL_LEN.saturating_sub(prefix.len());
        let trimmed = trim_percent_encoded_to_budget(&enc_min, budget);
        (format!("{}{}", prefix, trimmed), true)
    }
}

/// Decodes a Windows process exit code into `(hex_string, symbolic_name, is_crash_code)`.
pub fn decode_windows_exit_code(code: u32) -> (String, &'static str, bool) {
    let hex = format!("0x{:08X}", code);
    match code {
        0 => (hex, "Normal Exit (0)", false),
        1 => (hex, "Process Exit (1)", false),
        0x0000_0103 => (hex, "STILL_ACTIVE (259)", false),
        0xC000_013A => (hex, "STATUS_CONTROL_C_EXIT (User/Console Close)", false),
        0x4001_0004 => (hex, "DBG_TERMINATE_PROCESS (System/User Close)", false),
        0x4001_0005 => (hex, "DBG_CONTROL_C", false),
        0x4001_0008 => (hex, "DBG_CONTROL_BREAK", false),
        0x8007_04C7 => (hex, "ERROR_CANCELLED", false),
        0xC000_010A => (hex, "STATUS_PROCESS_IS_TERMINATING", false),
        0xFFFF_FFFF => (hex, "External Termination (-1)", false),
        0x0000_0003 => (hex, "CRT Abort / SIGABRT (3)", true),
        0x0000_023E => (hex, "ERROR_UNHANDLED_EXCEPTION (574)", true),
        0x0000_042B => (hex, "ERROR_PROCESS_ABORTED (1067)", true),
        0x4000_0015 => (hex, "STATUS_FATAL_APP_EXIT", true),
        0xC000_0005 => (hex, "STATUS_ACCESS_VIOLATION", true),
        0xC000_00FD => (hex, "STATUS_STACK_OVERFLOW", true),
        0xC000_0409 => (hex, "STATUS_STACK_BUFFER_OVERRUN (Fail-Fast)", true),
        0xC000_001D => (hex, "STATUS_ILLEGAL_INSTRUCTION", true),
        0xC000_0096 => (hex, "STATUS_PRIVILEGED_INSTRUCTION", true),
        0xC000_0374 => (hex, "STATUS_HEAP_CORRUPTION", true),
        0xC000_0094 => (hex, "STATUS_INTEGER_DIVIDE_BY_ZERO", true),
        0xC000_008E => (hex, "STATUS_FLOAT_DIVIDE_BY_ZERO", true),
        0xC000_0090 => (hex, "STATUS_FLOAT_INVALID_OPERATION", true),
        0xC000_0095 => (hex, "STATUS_INTEGER_OVERFLOW", true),
        0xC000_008C => (hex, "STATUS_ARRAY_BOUNDS_EXCEEDED", true),
        0xC000_0006 => (hex, "STATUS_IN_PAGE_ERROR", true),
        0xC000_0017 => (hex, "STATUS_NO_MEMORY", true),
        0xC000_0135 => (hex, "STATUS_DLL_NOT_FOUND", true),
        0xC000_0139 => (hex, "STATUS_ENTRYPOINT_NOT_FOUND", true),
        0xC000_0138 => (hex, "STATUS_ORDINAL_NOT_FOUND", true),
        0xC000_007B => (hex, "STATUS_INVALID_IMAGE_FORMAT", true),
        0xC000_0142 => (hex, "STATUS_DLL_INIT_FAILED", true),
        0xC000_0420 => (hex, "STATUS_ASSERTION_FAILURE", true),
        0xC000_0602 => (hex, "STATUS_FAIL_FAST_EXCEPTION", true),
        0xC000_0008 => (hex, "STATUS_INVALID_HANDLE", true),
        0xC000_0025 => (hex, "STATUS_NONCONTINUABLE_EXCEPTION", true),
        0xC000_0194 => (hex, "STATUS_POSSIBLE_DEADLOCK", true),
        0x8000_0002 => (hex, "STATUS_DATATYPE_MISALIGNMENT", true),
        0x8000_0003 => (hex, "STATUS_BREAKPOINT (Assertion/Trap)", true),
        0xCFFF_FFFF => (hex, "WER Hung Application Termination", true),
        0xE06D_7363 => (hex, "MSVC C++ Unhandled Exception", true),
        0xE043_4352 => (hex, "CLR Unhandled Exception", true),
        c if c >= 0x8000_0000 => (hex, "Abnormal Windows Exception / NTSTATUS", true),
        _ => (hex, "Non-Zero Exit Code", false),
    }
}

/// Scans log text (typically last 256 KB of the session log) line-by-line (excluding noisy
/// script/UI/warning/HTTP channels) for fatal Roblox / GPU / native / anti-cheat crash signatures.
pub fn detect_log_crash_signature(log_text: &str) -> Option<String> {
    let mut best: Option<(u8, &'static str)> = None;
    let mut record = |prio: u8, msg: &'static str| {
        if best.map_or(true, |(p, _)| prio < p) {
            best = Some((prio, msg));
        }
    };

    for line in log_text.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("[flog::output]")
            || lower.contains("[flog::creatoroutput]")
            || lower.contains("[flog::studiooutput]")
            || lower.contains("[flog::luaapp]")
            || lower.contains("[flog::scriptcontext]")
            || lower.contains("[flog::warning]")
            || lower.contains("[flog::http]")
        {
            continue;
        }
        if lower.contains("0xc0000005") || lower.contains("access violation") {
            record(1, "Access Violation (0xC0000005) in engine or graphics driver");
        }
        if lower.contains("0xc000001d") || lower.contains("illegal instruction") {
            record(2, "Illegal Instruction (0xC000001D) - unsupported CPU instruction");
        }
        if lower.contains("0xc0000374") || lower.contains("heap corruption") {
            record(3, "Heap Corruption (0xC0000374)");
        }
        if lower.contains("0xc0000409") || lower.contains("stack buffer overrun") {
            record(4, "Stack Buffer Overrun (0xC0000409)");
        }
        if lower.contains("0xc00000fd") || lower.contains("stack overflow") {
            record(5, "Stack Overflow (0xC00000FD)");
        }
        if lower.contains("0xc0000094") || lower.contains("integer divide by zero") {
            record(6, "Integer Divide by Zero (0xC0000094)");
        }
        if lower.contains("0xc0000096") {
            record(7, "Privileged Instruction (0xC0000096)");
        }
        if lower.contains("0xc0000135") {
            record(8, "Missing DLL Dependency (0xC0000135)");
        }
        if lower.contains("0xc0000139") {
            record(9, "DLL Entrypoint Not Found (0xC0000139)");
        }
        if lower.contains("0xc0000420") {
            record(10, "Native Assertion Failure (0xC0000420)");
        }
        if lower.contains("0xe06d7363") {
            record(11, "MSVC C++ Unhandled Exception (0xE06D7363)");
        }
        if lower.contains("pure virtual function call")
            || lower.contains("abort() has been called")
            || lower.contains("std::terminate")
        {
            record(12, "C++ Runtime Abort / Fatal Termination");
        }
        if lower.contains("dxgi_error_device_removed")
            || lower.contains("dxgi_error_device_reset")
            || lower.contains("dxgi_error_device_hung")
            || lower.contains("dxgi_error_driver_internal_error")
        {
            record(13, "Direct3D GPU Device Reset (DXGI_ERROR_DEVICE_REMOVED / RESET)");
        }
        if lower.contains("d3d11createdevice failed")
            || lower.contains("failed to create d3d11 device")
        {
            record(14, "Direct3D 11 Device Initialization Failure");
        }
        if lower.contains("vk_error_device_lost") {
            record(15, "Vulkan GPU Device Lost (VK_ERROR_DEVICE_LOST)");
        }
        if lower.contains("vk_error_initialization_failed")
            || lower.contains("vk_error_incompatible_driver")
        {
            record(16, "Vulkan Graphics Initialization / Driver Failure");
        }
        if lower.contains("vk_error_out_of_host_memory")
            || lower.contains("vk_error_out_of_device_memory")
        {
            record(17, "Vulkan Out of Memory (VK_ERROR_OUT_OF_MEMORY)");
        }
        if (lower.contains("byfron") || lower.contains("hyperion"))
            && (lower.contains("violation")
                || lower.contains("tamper")
                || lower.contains("security error")
                || lower.contains("unexpected error")
                || lower.contains("integrity")
                || lower.contains("terminated"))
        {
            record(18, "Anti-Cheat Security Violation (Byfron/Hyperion)");
        }
        if lower.contains("failed to initialize crash reporter")
            || lower.contains("invaid_handler_path")
        {
            record(19, "Startup Crash Reporter Initialization Failure");
        }
        if lower.contains("std::bad_alloc")
            || (lower.contains("out of memory")
                && !lower.contains("memory pressure")
                && !lower.contains("memory budget")
                && (lower.contains("fatal")
                    || lower.contains("crash")
                    || lower.contains("alloc")
                    || lower.contains("failed")
                    || lower.contains("dxgi")
                    || lower.contains("vk_error")
                    || lower.contains("critical")
                    || lower.contains("[flog::graphics]")
                    || lower.contains("[dflog::mimalloc]")))
        {
            record(20, "Out of Memory (std::bad_alloc)");
        }
        if lower.contains("hanging past timeout") {
            record(21, "Client Hang Past Timeout (Process Freeze)");
        }
        if lower.contains("an unexpected error occurred and roblox needs to quit")
            || lower.contains("roblox has crashed")
            || lower.contains("fatal error occurred")
            || lower.contains("unhandled exception")
        {
            record(22, "Fatal Engine Crash / Unhandled Exception");
        }
        if let Some(tag_pos) = lower.find("[flog::crashreportlog]") {
            let msg_after = &lower[tag_pos + "[flog::crashreportlog]".len()..];
            if !msg_after.contains("added file")
                && (msg_after.contains("uploading")
                    || msg_after.contains("minidump")
                    || msg_after.contains("exception")
                    || (msg_after.contains("crash")
                        && !msg_after.contains("crashhandler")
                        && !msg_after.contains("crashreporter")))
            {
                record(23, "Roblox Crashpad Minidump / Exception Reported");
            }
        }
    }

    best.map(|(_, msg)| msg.to_string())
}

/// Pure deterministic classifier deciding whether a completed Roblox Player/Studio session
/// represents a real crash (vs normal close or intentional orphan cleanup) and producing an
/// actionable probable-cause hint using log tail, error highlights, and install-integrity evidence.
#[allow(clippy::too_many_arguments)]
pub fn classify_exit_and_log_with_evidence(
    exit_code: Option<u32>,
    log_signature: Option<&str>,
    crash_dumps: &[String],
    was_intentional_cleanup: bool,
    session_duration_secs: Option<u64>,
    rendering_api: &str,
    crash_doctor_issues: &[String],
    error_highlights: &[String],
    log_tail: &[String],
    install_intact: bool,
) -> CrashClassification {
    let (exit_code_hex, exit_code_name, exit_is_crash) = match exit_code {
        Some(c) => {
            let (h, n, crash) = decode_windows_exit_code(c);
            (h, n.to_string(), crash)
        }
        None => ("N/A".to_string(), "Unknown".to_string(), false),
    };

    let has_dump = !crash_dumps.is_empty();
    // A transient freeze that later exited cleanly with exit code 0 and no minidump is a
    // recovered hang, not a crash.
    let effective_log_signature = match log_signature {
        Some(sig)
            if sig == "Client Hang Past Timeout (Process Freeze)"
                && exit_code == Some(0)
                && !has_dump =>
        {
            None
        }
        other => other,
    };

    let is_crash = if was_intentional_cleanup {
        // Intentional cleanup after user closed the window should only file a report if
        // Roblox itself emitted an explicit crash log signature or a new minidump.
        effective_log_signature.is_some() || has_dump
    } else {
        exit_is_crash || effective_log_signature.is_some() || has_dump
    };

    let crash_reason = if let Some(sig) = effective_log_signature {
        sig.to_string()
    } else if exit_is_crash {
        format!("{} ({})", exit_code_name, exit_code_hex)
    } else if has_dump {
        format!("Crash Minidump Generated ({})", crash_dumps[0])
    } else {
        "Normal Exit".to_string()
    };

    let log_has_graphics_init = log_tail
        .iter()
        .chain(error_highlights.iter())
        .any(|l| {
            l.contains("[FLog::Graphics]")
                || l.contains("CreateGraphicsEngine")
                || l.contains("Vulkan:")
        });
    let log_has_startup_http_ssl_failure = error_highlights
        .iter()
        .chain(log_tail.iter())
        .any(|l| l.contains("HttpError: Unknown"));
    let log_has_vulkan_swapchain_error = error_highlights
        .iter()
        .chain(log_tail.iter())
        .any(|l| {
            let low = l.to_ascii_lowercase();
            low.contains("vk_error_out_of_date_khr") || low.contains("vk_error_surface_lost_khr")
        });
    let is_early_startup = session_duration_secs.map_or(false, |s| s <= 3);
    let ran_past_early_startup = session_duration_secs.map_or(false, |s| s > 3);

    let reason_lower = crash_reason.to_ascii_lowercase();
    let probable_cause = if !is_crash {
        "Session ended normally.".to_string()
    } else if !install_intact
        || (is_early_startup && log_has_startup_http_ssl_failure && !log_has_graphics_init)
    {
        "Corrupted or incomplete Roblox/Studio installation (missing content, SSL certificates, or reflection files - crashed before graphics initialized). Reinstall or repair from Setup & Maintenance."
            .to_string()
    } else if matches!(
        exit_code,
        Some(0xC000_0135 | 0xC000_0139 | 0xC000_0138 | 0xC000_0142 | 0xC000_007B)
    ) || reason_lower.contains("0xc0000135")
        || reason_lower.contains("0xc0000139")
        || reason_lower.contains("0xc0000138")
        || reason_lower.contains("0xc0000142")
        || reason_lower.contains("0xc000007b")
        || reason_lower.contains("status_dll_")
        || reason_lower.contains("missing dll")
        || reason_lower.contains("dll entrypoint")
    {
        "Missing, mismatched, or corrupted DLL/runtime dependency (install or repair Visual C++ Redistributable and reinstall Roblox from Setup & Maintenance)."
            .to_string()
    } else if reason_lower.contains("vulkan")
        || ((exit_is_crash || has_dump) && log_has_vulkan_swapchain_error)
    {
        "Graphics backend instability under Vulkan (swapchain/device error); test switching Rendering API to Direct3D 11."
            .to_string()
    } else if reason_lower.contains("dxgi_error") || reason_lower.contains("d3d11") {
        "GPU driver reset (TDR) or unstable GPU overclock/driver; check GPU driver version."
            .to_string()
    } else if reason_lower.contains("out of memory")
        || reason_lower.contains("bad_alloc")
        || exit_code == Some(0xC000_0017)
    {
        "System or video memory exhaustion (Out of Memory); close background apps or lower graphics quality."
            .to_string()
    } else if reason_lower.contains("error 280") {
        "Outdated Roblox client version (Error 280); update or reinstall Roblox from Setup & Maintenance."
            .to_string()
    } else if reason_lower.contains("byfron") || reason_lower.contains("hyperion") {
        "Anti-cheat security check triggered (Byfron/Hyperion); disable third-party overlays/hooks or test Safe Mode."
            .to_string()
    } else if reason_lower.contains("illegal instruction")
        || matches!(exit_code, Some(0xC000_001D | 0xC000_0096))
    {
        "Unsupported or privileged CPU instruction executed; verify OS/CPU compatibility and GPU drivers."
            .to_string()
    } else if exit_code == Some(0xC000_00FD) || reason_lower.contains("stack overflow") {
        "Stack overflow (0xC00000FD) caused by runaway recursion or a conflicting driver/overlay hook; test Safe Mode or disable overlays."
            .to_string()
    } else if exit_code == Some(0xC000_0006) {
        "Disk or memory paging I/O error (0xC0000006 - STATUS_IN_PAGE_ERROR); check storage health, antivirus quarantine, or reinstall Roblox."
            .to_string()
    } else if matches!(
        exit_code,
        Some(0x0000_0003 | 0x4000_0015 | 0x8000_0003 | 0xC000_0420)
    ) || reason_lower.contains("assertion failure")
        || reason_lower.contains("runtime abort")
    {
        "Process terminated via C++ runtime abort or failed assertion; test Safe Mode to rule out FastFlag or mod conflicts."
            .to_string()
    } else if matches!(exit_code, Some(0xC000_0194 | 0xCFFF_FFFF))
        || reason_lower.contains("hang past timeout")
        || reason_lower.contains("deadlock")
    {
        "Application freeze or thread deadlock detected (hung-app termination); check overlays, GPU drivers, or test Safe Mode."
            .to_string()
    } else if !crash_doctor_issues.is_empty() {
        format!(
            "FastFlag conflict detected by Crash Doctor ({}). Try Auto-Repair or Safe Mode.",
            crash_doctor_issues[0]
        )
    } else if rendering_api.eq_ignore_ascii_case("Vulkan")
        && exit_code == Some(0xC000_0005)
        && (log_has_graphics_init || ran_past_early_startup)
    {
        "Graphics backend instability under Vulkan; test switching Rendering API to Direct3D 11."
            .to_string()
    } else if session_duration_secs.map_or(false, |s| s <= 10) {
        "Immediate startup crash (<10s) - check custom FastFlags, mods, or try Launch in Safe Mode."
            .to_string()
    } else if exit_code == Some(0xC000_0005) {
        "Invalid memory access inside Roblox or a graphics/overlay driver (try disabling third-party overlays or testing Safe Mode)."
            .to_string()
    } else if matches!(exit_code, Some(0xC000_0409 | 0xC000_0374 | 0xC000_0602)) {
        "Memory/stack guard termination inside Roblox or an injected third-party hook/overlay."
            .to_string()
    } else {
        "Unexpected process termination; inspect Key Error Lines and Sanitized Log Tail below."
            .to_string()
    };

    CrashClassification {
        is_crash,
        exit_code_hex,
        exit_code_name,
        crash_reason,
        probable_cause,
    }
}

/// Pure deterministic classifier deciding whether a completed Roblox Player/Studio session
/// represents a real crash (vs normal close or intentional orphan cleanup) and producing an
/// actionable probable-cause hint.
pub fn classify_exit_and_log(
    exit_code: Option<u32>,
    log_signature: Option<&str>,
    crash_dumps: &[String],
    was_intentional_cleanup: bool,
    session_duration_secs: Option<u64>,
    rendering_api: &str,
    crash_doctor_issues: &[String],
) -> CrashClassification {
    classify_exit_and_log_with_evidence(
        exit_code,
        log_signature,
        crash_dumps,
        was_intentional_cleanup,
        session_duration_secs,
        rendering_api,
        crash_doctor_issues,
        &[],
        &[],
        true,
    )
}

/// Redacts Windows usernames (`C:\Users\<name>\`), `%USERNAME%`/`%COMPUTERNAME%`,
/// auth cookies, tickets, bearer/session tokens, and Crashpad `sentry_key` tokens so reports
/// are safe to save locally or post on GitHub Issues.
pub fn sanitize_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if ch == '\r' {
            continue;
        }
        if ch == '\n' || ch == '\t' || (ch.is_ascii() && !ch.is_ascii_control()) {
            out.push(ch);
        } else if !ch.is_control() {
            out.push('?');
        }
    }

    let out = redact_windows_user_paths(&out);
    let out = redact_sensitive_tokens(&out);
    redact_env_identities(&out)
}

fn replace_token_boundary_ci(input: &str, needle: &str, replacement: &str) -> String {
    if needle.len() < 3 || !needle.is_ascii() || input.len() < needle.len() {
        return input.to_string();
    }
    let lower_in = input.to_ascii_lowercase();
    let lower_needle = needle.to_ascii_lowercase();
    if !lower_in.contains(&lower_needle) {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let nlen = lower_needle.len();
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;
    while let Some(rel) = lower_in[pos..].find(&lower_needle) {
        let start = pos + rel;
        let end = start + nlen;
        let left_ok = start == 0 || {
            let b = bytes[start - 1];
            !b.is_ascii_alphanumeric() && b != b'_'
        };
        let right_ok = end == bytes.len() || {
            let b = bytes[end];
            !b.is_ascii_alphanumeric() && b != b'_'
        };
        if left_ok && right_ok {
            out.push_str(&input[pos..start]);
            out.push_str(replacement);
            pos = end;
        } else {
            out.push_str(&input[pos..start + 1]);
            pos = start + 1;
        }
    }
    out.push_str(&input[pos..]);
    out
}

fn redact_env_identities(input: &str) -> String {
    static ENV_IDENTITIES: std::sync::OnceLock<(Option<String>, Option<String>)> =
        std::sync::OnceLock::new();
    let (user_opt, host_opt) = ENV_IDENTITIES.get_or_init(|| {
        let user = std::env::var("USERNAME")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| s.len() >= 3 && s.is_ascii());
        let host = std::env::var("COMPUTERNAME")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| s.len() >= 3 && s.is_ascii());
        (user, host)
    });

    let mut cur = input.to_string();
    if let Some(ref user) = user_opt {
        cur = replace_token_boundary_ci(&cur, user, "<USER>");
    }
    if let Some(ref host) = host_opt {
        cur = replace_token_boundary_ci(&cur, host, "<HOST>");
    }
    cur
}

fn redact_windows_user_paths(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        // Match `\Users\<name>\` or `/Users/<name>/` (case-insensitive)
        if i + 7 <= len
            && (bytes[i] == b'\\' || bytes[i] == b'/')
            && input[i + 1..i + 6].eq_ignore_ascii_case("users")
            && (bytes[i + 6] == b'\\' || bytes[i + 6] == b'/')
        {
            result.push(bytes[i] as char);
            result.push_str("Users");
            result.push(bytes[i + 6] as char);
            i += 7;
            // Also preserve any doubled JSON-escaped separators (`\\Users\\<USER>\\`) before username
            while i < len && (bytes[i] == b'\\' || bytes[i] == b'/') {
                result.push(bytes[i] as char);
                i += 1;
            }
            // Consume username segment up to next slash, quote, tab, newline, or structural punctuation
            // (do NOT stop on space ' ' so usernames like `John Smith` are fully redacted).
            let start = i;
            while i < len {
                let b = bytes[i];
                if b == b'\\'
                    || b == b'/'
                    || b == b'\t'
                    || b == b'\n'
                    || b == b'\r'
                    || b == b'"'
                    || b == b'\''
                    || b == b';'
                    || b == b','
                    || b == b')'
                    || b == b']'
                {
                    break;
                }
                i += 1;
            }
            if i > start {
                result.push_str("<USER>");
            }
        } else {
            result.push(bytes[i] as char);
            i += 1;
        }
    }
    result
}

fn redact_json_secret_keys(input: &str) -> String {
    const JSON_SECRET_KEYS: [&str; 12] = [
        "\"authenticationticket\"",
        "\"authticket\"",
        "\"authorization\"",
        "\"set-cookie\"",
        "\"cookie\"",
        "\"x-csrf-token\"",
        "\"rbx-authentication-ticket\"",
        "\"rbx-session-token\"",
        "\"access_token\"",
        "\"session_token\"",
        "\"sentry_key\"",
        "\".roblosecurity\"",
    ];

    let mut current = input.to_string();
    let mut lower = current.to_ascii_lowercase();
    for key_lit in JSON_SECRET_KEYS {
        if !lower.contains(key_lit) {
            continue;
        }
        let klen = key_lit.len();
        let mut next = String::with_capacity(current.len());
        let mut offset = 0usize;
        while let Some(rel_pos) = lower[offset..].find(key_lit) {
            let key_end = offset + rel_pos + klen;
            let bytes = current.as_bytes();
            let mut colon_idx = key_end;
            while colon_idx < bytes.len() && (bytes[colon_idx] == b' ' || bytes[colon_idx] == b'\t')
            {
                colon_idx += 1;
            }
            if colon_idx < bytes.len() && bytes[colon_idx] == b':' {
                let match_end = colon_idx + 1;
                next.push_str(&current[offset..match_end]);
                next.push_str("[REDACTED]");
                let ab = &bytes[match_end..];
                let mut skip = 0usize;
                while skip < ab.len() && (ab[skip] == b' ' || ab[skip] == b'\t') {
                    skip += 1;
                }
                if skip < ab.len() && ab[skip] == b'"' {
                    skip += 1;
                    let mut escaped = false;
                    while skip < ab.len() && ab[skip] != b'\n' && ab[skip] != b'\r' {
                        let c = ab[skip];
                        skip += 1;
                        if escaped {
                            escaped = false;
                        } else if c == b'\\' {
                            escaped = true;
                        } else if c == b'"' {
                            break;
                        }
                    }
                } else {
                    while skip < ab.len() {
                        let c = ab[skip];
                        if matches!(c, b',' | b'}' | b']' | b'\n' | b'\r') {
                            break;
                        }
                        skip += 1;
                    }
                }
                offset = match_end + skip;
            } else {
                next.push_str(&current[offset..key_end]);
                offset = key_end;
            }
        }
        next.push_str(&current[offset..]);
        current = next;
        lower = current.to_ascii_lowercase();
    }
    current
}

fn redact_sensitive_tokens(input: &str) -> String {
    // Pass 1: JSON key-value pairs with optional whitespace before `:` (e.g. `"authenticationTicket" : "..."`)
    let mut current = redact_json_secret_keys(input);
    let mut lower = current.to_ascii_lowercase();

    // Pass 2: HTTP header / Bearer markers — redact the ENTIRE value through EOL or closing JSON quote/brace
    // so multi-part values like `Authorization: Bearer eyJ...` and `Cookie: a=1; .ROBLOSECURITY=...` never leak.
    const HEADER_MARKERS: [&str; 7] = [
        "authorization:",
        "set-cookie:",
        "cookie:",
        "x-csrf-token:",
        "rbx-authentication-ticket:",
        "rbx-session-token:",
        "bearer ",
    ];
    for lower_marker in HEADER_MARKERS {
        let Some(first_pos) = lower.find(lower_marker) else {
            continue;
        };
        let marker_len = lower_marker.len();
        let mut next = String::with_capacity(current.len());
        let mut offset = 0usize;
        let mut rel_pos = first_pos;
        loop {
            let match_end = offset + rel_pos + marker_len;
            next.push_str(&current[offset..match_end]);
            next.push_str("[REDACTED]");
            let after = &current[match_end..];
            let ab = after.as_bytes();
            let mut skip = 0usize;
            while skip < ab.len() && (ab[skip] == b' ' || ab[skip] == b'\t') {
                skip += 1;
            }
            if skip < ab.len() && ab[skip] == b'"' {
                skip += 1;
                let mut escaped = false;
                while skip < ab.len() && ab[skip] != b'\n' && ab[skip] != b'\r' {
                    let c = ab[skip];
                    skip += 1;
                    if escaped {
                        escaped = false;
                    } else if c == b'\\' {
                        escaped = true;
                    } else if c == b'"' {
                        break;
                    }
                }
            } else {
                while skip < ab.len() {
                    let c = ab[skip];
                    if matches!(c, b'\n' | b'\r' | b'"' | b'}' | b']') {
                        break;
                    }
                    skip += 1;
                }
            }
            offset = match_end + skip;
            match lower[offset..].find(lower_marker) {
                Some(p) => rel_pos = p,
                None => break,
            }
        }
        next.push_str(&current[offset..]);
        current = next;
        lower = current.to_ascii_lowercase();
    }

    // Pass 3: Query / key-value token markers
    const KV_MARKERS: [&str; 9] = [
        ".roblosecurity=",
        ".roblosecurity:",
        "authenticationticket=",
        "authticket=",
        "authticket:",
        "sentry_key=",
        "access_token=",
        "session_token=",
        "rbx_ticket=",
    ];
    for lower_marker in KV_MARKERS {
        let Some(first_pos) = lower.find(lower_marker) else {
            continue;
        };
        let marker_len = lower_marker.len();
        let mut next = String::with_capacity(current.len());
        let mut offset = 0usize;
        let mut rel_pos = first_pos;
        loop {
            let match_end = offset + rel_pos + marker_len;
            next.push_str(&current[offset..match_end]);
            next.push_str("[REDACTED]");
            let after = &current[match_end..];
            // Skip token characters until whitespace or structural delimiter
            let mut skip = 0usize;
            let ab = after.as_bytes();
            while skip < ab.len() && ab[skip] == b' ' {
                skip += 1;
            }
            if skip < ab.len() && ab[skip] == b'"' {
                skip += 1;
                let mut escaped = false;
                while skip < ab.len() && ab[skip] != b'\n' && ab[skip] != b'\r' {
                    let c = ab[skip];
                    skip += 1;
                    if escaped {
                        escaped = false;
                    } else if c == b'\\' {
                        escaped = true;
                    } else if c == b'"' {
                        break;
                    }
                }
            } else {
                while skip < ab.len() {
                    let c = ab[skip];
                    if c == b' '
                        || c == b'\t'
                        || c == b'\n'
                        || c == b'\r'
                        || c == b'&'
                        || c == b';'
                        || c == b','
                        || c == b'"'
                        || c == b'\''
                        || c == b')'
                        || c == b'}'
                        || c == b']'
                    {
                        break;
                    }
                    skip += 1;
                }
            }
            offset = match_end + skip;
            match lower[offset..].find(lower_marker) {
                Some(p) => rel_pos = p,
                None => break,
            }
        }
        next.push_str(&current[offset..]);
        current = next;
        lower = current.to_ascii_lowercase();
    }
    current
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + input.len() / 3);
    for &b in input.as_bytes() {
        let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if unreserved {
            out.push(b as char);
        } else {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    out
}

fn parse_pct_byte_ending_at(bytes: &[u8], pos: usize) -> Option<u8> {
    if pos < 3 || bytes[pos - 3] != b'%' {
        return None;
    }
    let hex_val = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let hi = hex_val(bytes[pos - 2])?;
    let lo = hex_val(bytes[pos - 1])?;
    Some((hi << 4) | lo)
}

fn trim_percent_encoded_to_budget(encoded: &str, max_len: usize) -> &str {
    if encoded.len() <= max_len {
        return encoded;
    }
    let mut end = max_len;
    let bytes = encoded.as_bytes();
    // Avoid slicing in the middle of a `%XX` triplet
    if end >= 1 && bytes[end - 1] == b'%' {
        end -= 1;
    } else if end >= 2 && bytes[end - 2] == b'%' {
        end -= 2;
    }
    // Avoid splitting a multi-byte UTF-8 sequence across `%XX` triplets
    let mut cur = end;
    let mut cont = 0usize;
    while cont < 3 {
        if let Some(b) = parse_pct_byte_ending_at(bytes, cur) {
            if (b & 0xC0) == 0x80 {
                cur -= 3;
                cont += 1;
                continue;
            }
        }
        break;
    }
    if let Some(lead) = parse_pct_byte_ending_at(bytes, cur) {
        if lead >= 0xC0 {
            let expected = if (lead & 0xE0) == 0xC0 {
                2
            } else if (lead & 0xF0) == 0xE0 {
                3
            } else if (lead & 0xF8) == 0xF0 {
                4
            } else {
                1
            };
            if 1 + cont < expected {
                end = cur - 3;
            }
        } else if cont > 0 {
            end = cur;
        }
    } else if cont > 0 {
        end = cur;
    }
    &encoded[..end]
}

fn read_tail_utf8_lossy(path: &Path, max_bytes: u64) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let bounded = max_bytes.min(i64::MAX as u64);
    if len > bounded {
        file.seek(SeekFrom::End(-(bounded as i64))).ok()?;
    }
    let cap = usize::try_from(len.min(bounded))
        .unwrap_or(1024 * 1024)
        .min(1024 * 1024);
    let mut buf = Vec::with_capacity(cap);
    file.take(bounded).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    // Drop partial first line if we seeked into the middle of the file
    if len > bounded {
        if let Some(nl) = text.find('\n') {
            return Some(text[nl + 1..].to_string());
        }
    }
    Some(text)
}

fn log_matches_pid(path: &Path, lower_name: &str, pid: u32) -> bool {
    let dec_tag = format!("_{}_", pid);
    let hex_tag = format!("_{:x}_", pid);
    if lower_name.contains(&dec_tag) || lower_name.contains(&hex_tag) {
        return true;
    }
    let Ok(file) = File::open(path) else {
        return false;
    };
    let mut buf = Vec::with_capacity(8192);
    if file.take(8192).read_to_end(&mut buf).is_err() {
        return false;
    }
    let head = String::from_utf8_lossy(&buf).to_ascii_lowercase();
    let dec_pid_eq = format!("pid={}", pid);
    let dec_pid_col = format!("pid: {}", pid);
    let proc_eq = format!("processid={}", pid);
    let proc_col = format!("processid: {}", pid);
    head.contains(&dec_pid_eq)
        || head.contains(&dec_pid_col)
        || head.contains(&proc_eq)
        || head.contains(&proc_col)
}

fn find_matching_session_log(
    logs_dir: &Path,
    target: CrashTarget,
    min_mtime: Option<SystemTime>,
    pid: Option<u32>,
) -> Option<PathBuf> {
    if !logs_dir.is_dir() {
        return None;
    }
    let target_token = match target {
        CrashTarget::RobloxPlayer => "_player_",
        CrashTarget::RobloxStudio => "_studio_",
        CrashTarget::OxideStrap => return None,
    };

    let mut candidates: Vec<(SystemTime, String, PathBuf)> = Vec::new();
    if let Ok(entries) = fs::read_dir(logs_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = match path.file_name().and_then(|n| n.to_str()) {
                Some(n) => n,
                None => continue,
            };
            let lower = name.to_ascii_lowercase();
            if !(lower.ends_with(".log") || lower.ends_with(".txt")) {
                continue;
            }
            // Prefer real Roblox Player / Studio engine logs, not CrashHandler launcher wrappers
            if lower.contains("crashhandler") || !lower.contains(target_token) {
                continue;
            }
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            if let Some(min_t) = min_mtime {
                if mtime < min_t {
                    continue;
                }
            }
            candidates.push((mtime, lower, path));
        }
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0));

    if let Some(p) = pid.filter(|&p| p > 0) {
        for (_, lower_name, path) in candidates.iter().take(8) {
            if log_matches_pid(path, lower_name, p) {
                return Some(path.clone());
            }
        }
    }

    candidates.into_iter().next().map(|(_, _, p)| p)
}

fn contains_utf16le_ascii_ci(haystack: &[u8], ascii_needle: &[u8]) -> bool {
    let needle_bytes = ascii_needle.len() * 2;
    if needle_bytes == 0 || haystack.len() < needle_bytes {
        return false;
    }
    let last_start = haystack.len() - needle_bytes;
    let first_lo = ascii_needle[0].to_ascii_lowercase();
    let first_hi = ascii_needle[0].to_ascii_uppercase();
    for start in 0..=last_start {
        let b0 = haystack[start];
        if (b0 != first_lo && b0 != first_hi) || haystack[start + 1] != 0 {
            continue;
        }
        let mut matched = true;
        for j in 1..ascii_needle.len() {
            let hb = haystack[start + j * 2];
            if haystack[start + j * 2 + 1] != 0 || !hb.eq_ignore_ascii_case(&ascii_needle[j]) {
                matched = false;
                break;
            }
        }
        if matched {
            return true;
        }
    }
    false
}

fn dump_belongs_to_other_target(path: &Path, target: CrashTarget) -> bool {
    const MAX_DUMP_INSPECT_BYTES: u64 = 128 * 1024;
    let Ok(file) = File::open(path) else {
        return false;
    };
    let mut buf = Vec::new();
    if file.take(MAX_DUMP_INSPECT_BYTES).read_to_end(&mut buf).is_err() || buf.is_empty() {
        return false;
    }
    let has_player = contains_utf16le_ascii_ci(&buf, b"RobloxPlayerBeta.exe");
    let has_studio = contains_utf16le_ascii_ci(&buf, b"RobloxStudioBeta.exe");
    match target {
        CrashTarget::RobloxPlayer => has_studio && !has_player,
        CrashTarget::RobloxStudio => has_player && !has_studio,
        CrashTarget::OxideStrap => true,
    }
}

fn extract_dump_filename_lower(entry: &str) -> String {
    let trimmed = entry.trim();
    let name_part = match trimmed.rfind(" (") {
        Some(idx) if trimmed.ends_with(')') => trimmed[..idx].trim(),
        _ => trimmed,
    };
    name_part.to_ascii_lowercase()
}

fn collect_claimed_dump_filenames_in(reports_dir: &Path) -> HashSet<String> {
    let mut claimed = HashSet::new();
    for report in CrashReportManager::list_reports_in(reports_dir) {
        for entry in &report.crash_dumps_detected {
            let lower = extract_dump_filename_lower(entry);
            if !lower.is_empty() {
                claimed.insert(lower);
            }
        }
    }
    claimed
}

fn wer_dump_matches_target_and_pid(lower_fname: &str, target: CrashTarget, pid: u32) -> bool {
    let prefix = match target {
        CrashTarget::RobloxPlayer => "robloxplayerbeta.exe.",
        CrashTarget::RobloxStudio => "robloxstudiobeta.exe.",
        CrashTarget::OxideStrap => return false,
    };
    let Some(rest) = lower_fname.strip_prefix(prefix) else {
        return false;
    };
    let pid_part = rest
        .strip_suffix(".dmp")
        .or_else(|| rest.strip_suffix(".mdmp"))
        .unwrap_or("");
    if pid_part.is_empty() || !pid_part.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if pid > 0 {
        pid_part.parse::<u32>().ok() == Some(pid)
    } else {
        true
    }
}

fn find_recent_crash_dumps_with_options(
    logs_dir: &Path,
    wer_dir: Option<&Path>,
    target: CrashTarget,
    pid: u32,
    min_mtime: SystemTime,
    reports_dir_for_dedup: Option<&Path>,
) -> Vec<String> {
    if matches!(target, CrashTarget::OxideStrap) {
        return Vec::new();
    }
    let candidate_dirs = [
        logs_dir.join("crashes").join("reports"),
        logs_dir.join("crashes").join("completed"),
        logs_dir.join("crashes").join("pending"),
        logs_dir.join("crashes").join("new"),
        logs_dir.join("archive"),
        logs_dir.to_path_buf(),
    ];
    let mut claimed_cache: Option<HashSet<String>> = None;
    let mut is_claimed = |fname: &str, lower_fname: &str| -> bool {
        let Some(rdir) = reports_dir_for_dedup else {
            return false;
        };
        let set = claimed_cache.get_or_insert_with(|| collect_claimed_dump_filenames_in(rdir));
        let sanitized_lower = sanitize_text(fname).to_ascii_lowercase();
        set.contains(lower_fname) || set.contains(&sanitized_lower)
    };

    let mut found: Vec<(SystemTime, String)> = Vec::new();
    for dir in candidate_dirs {
        if !dir.is_dir() {
            continue;
        }
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                if !(ext.eq_ignore_ascii_case("dmp") || ext.eq_ignore_ascii_case("mdmp")) {
                    continue;
                }
                let fname = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("dump.dmp");
                let lower_fname = fname.to_ascii_lowercase();
                let has_player_name = lower_fname.contains("player");
                let has_studio_name = lower_fname.contains("studio");
                // Separate Player vs Studio crash dumps when filename indicates process kind
                match target {
                    CrashTarget::RobloxPlayer => {
                        if has_studio_name && !has_player_name {
                            continue;
                        }
                    }
                    CrashTarget::RobloxStudio => {
                        if has_player_name && !has_studio_name {
                            continue;
                        }
                    }
                    CrashTarget::OxideStrap => continue,
                }
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                if mtime < min_mtime {
                    continue;
                }
                if is_claimed(fname, &lower_fname) {
                    continue;
                }
                // For UUID .dmp files without player/studio in filename, inspect first 128 KB
                // for UTF-16LE RobloxPlayerBeta.exe vs RobloxStudioBeta.exe module paths.
                if !has_player_name
                    && !has_studio_name
                    && dump_belongs_to_other_target(&path, target)
                {
                    continue;
                }
                let kb = (meta.len() + 1023) / 1024;
                let label = sanitize_text(&format!("{} ({} KB)", fname, kb));
                if !found.iter().any(|(_, existing)| existing == &label) {
                    found.push((mtime, label));
                }
            }
        }
    }

    // Also inspect Windows Error Reporting (%LocalAppData%\CrashDumps) when explicitly enabled
    // (only for the real Roblox logs dir in production, or explicit test wer_dir).
    if let Some(wer) = wer_dir {
        if wer.is_dir() {
            if let Ok(entries) = fs::read_dir(wer) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if !path.is_file() {
                        continue;
                    }
                    let fname = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("");
                    let lower_fname = fname.to_ascii_lowercase();
                    if !wer_dump_matches_target_and_pid(&lower_fname, target, pid) {
                        continue;
                    }
                    let Ok(meta) = entry.metadata() else {
                        continue;
                    };
                    let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    if mtime < min_mtime {
                        continue;
                    }
                    if is_claimed(fname, &lower_fname) {
                        continue;
                    }
                    let kb = (meta.len() + 1023) / 1024;
                    let label = sanitize_text(&format!("{} ({} KB)", fname, kb));
                    if !found.iter().any(|(_, existing)| existing == &label) {
                        found.push((mtime, label));
                    }
                }
            }
        }
    }

    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().take(5).map(|(_, l)| l).collect()
}

fn find_recent_crash_dumps(
    logs_dir: &Path,
    target: CrashTarget,
    pid: u32,
    min_mtime: SystemTime,
    reports_dir_for_dedup: Option<&Path>,
) -> Vec<String> {
    let include_wer = !cfg!(test)
        && !crate::launcher::gpu_driver::is_test_harness_active()
        && logs_dir == Paths::roblox_logs_dir().as_path();
    let wer_path = if include_wer {
        Some(Paths::local_app_data().join("CrashDumps"))
    } else {
        None
    };
    find_recent_crash_dumps_with_options(
        logs_dir,
        wer_path.as_deref(),
        target,
        pid,
        min_mtime,
        reports_dir_for_dedup,
    )
}

fn extract_error_highlights_and_tail(raw_log: &str) -> (Vec<String>, Vec<String>) {
    let mut highlights: Vec<String> = Vec::new();
    let all_lines: Vec<&str> = raw_log.lines().collect();

    for line in &all_lines {
        let lower = line.to_ascii_lowercase();
        let is_interesting = lower.contains(",error")
            || lower.contains("[error]")
            || lower.contains("fatal")
            || lower.contains("crash")
            || lower.contains("exception")
            || lower.contains("0xc000")
            || lower.contains("0xe06d7363")
            || lower.contains("dxgi_error")
            || lower.contains("d3d11createdevice failed")
            || lower.contains("vk_error")
            || lower.contains("access violation")
            || lower.contains("hanging past timeout")
            || lower.contains("assert")
            || lower.contains("out of memory")
            || lower.contains("bad_alloc")
            || lower.contains("std::terminate")
            || lower.contains("pure virtual")
            || lower.contains("error 280")
            || lower.contains("httperror: unknown");
        if is_interesting {
            let clean = sanitize_text(line.trim());
            if !clean.is_empty() && highlights.last().map(|s| s.as_str()) != Some(clean.as_str()) {
                highlights.push(clean);
            }
        }
    }
    if highlights.len() > MAX_ERROR_HIGHLIGHTS {
        let start = highlights.len() - MAX_ERROR_HIGHLIGHTS;
        highlights = highlights.split_off(start);
    }

    let tail_start = all_lines.len().saturating_sub(MAX_LOG_TAIL_LINES);
    let tail: Vec<String> = all_lines[tail_start..]
        .iter()
        .map(|l| sanitize_text(l.trim_end()))
        .filter(|l| !l.is_empty())
        .collect();

    (highlights, tail)
}

fn runtime_summary_for_config(config: &AppConfig) -> String {
    format!(
        "HighPrio={}, HighResTimer={}, SubMsTimer={}, PinPCores={}, MemPrio={}, AutoBestPerfPower={}, GpuMaxPerf={}, GpuLowLat={}, EnforceDGPU={}, StudioCursorOverlay={}",
        config.high_priority_process,
        config.high_res_timer_enabled,
        config.sub_ms_timer_enabled,
        config.pin_p_cores_enabled,
        config.protect_memory_priority,
        config.auto_best_performance_power,
        config.gpu_driver_max_perf_enabled,
        config.gpu_low_latency_enabled,
        config.enforce_dedicated_gpu,
        config.monitor_hz_cursor_overlay,
    )
}

fn os_summary_line() -> String {
    let os = OsInfo::detect();
    format!("{:?} ({}.{}.{})", os.version, os.major, os.minor, os.build)
}

fn vendor_sdk_summary() -> String {
    let apis = probe_vendor_driver_apis();
    format!(
        "NVIDIA NVAPI: {} | AMD ADLX: {} | Intel IGCL: {}",
        if apis.nvapi_dll_present { "Ready" } else { "No" },
        if apis.amd_adlx_dll_present { "Ready" } else { "No" },
        if apis.intel_igcl_dll_present { "Ready" } else { "No" },
    )
}

fn load_active_fastflags_for_target(
    target: CrashTarget,
    config: &AppConfig,
) -> (serde_json::Map<String, Value>, Vec<String>) {
    let raw_json = match target {
        CrashTarget::RobloxStudio => FastFlagManager::get_live_studio_flags_json(config, None).0,
        CrashTarget::RobloxPlayer | CrashTarget::OxideStrap => {
            FastFlagManager::get_live_flags_json(config, None).0
        }
    };
    let cleaned = FastFlagManager::strip_json_comments(&raw_json);
    let map: serde_json::Map<String, Value> =
        serde_json::from_str(&cleaned).unwrap_or_default();
    let diag = CrashDoctor::diagnose_with_cached_log_crash(config, Some(&raw_json), None);
    let issues: Vec<String> = diag
        .issues
        .into_iter()
        .map(|i| format!("{}: {}", i.title, i.description))
        .collect();
    (map, issues)
}

impl CrashReportManager {
    /// Installs a non-panicking Rust panic hook so OxideStrap's own unexpected panics
    /// save a redacted crash report and alert the user on next launch.
    pub fn install_panic_hook() {
        if cfg!(test) || crate::launcher::gpu_driver::is_test_harness_active() {
            return;
        }
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let _ = Self::capture_oxidestrap_panic(info);
            prev(info);
        }));
    }

    fn capture_oxidestrap_panic(info: &std::panic::PanicHookInfo<'_>) -> Option<CrashReport> {
        // Strict re-entrancy guard: if the panic hook itself panics, bail immediately
        if PANIC_HOOK_ACTIVE
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return None;
        }
        struct PanicHookResetGuard;
        impl Drop for PanicHookResetGuard {
            fn drop(&mut self) {
                PANIC_HOOK_ACTIVE.store(false, Ordering::Release);
            }
        }
        let _reset_guard = PanicHookResetGuard;

        // Lock-free cached flag check: NEVER acquire ConfigFileLock, load AppConfig/AppState,
        // or run heavy WMI/DXGI probes inside a panic hook.
        if !CRASH_REPORTS_ENABLED_CACHE.load(Ordering::Relaxed) {
            return None;
        }

        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "Non-string panic payload".to_string()
        };
        let location = info
            .location()
            .map(|l| sanitize_text(&format!("{}:{}:{}", l.file(), l.line(), l.column())));
        let bt = std::backtrace::Backtrace::force_capture();
        let bt_text = sanitize_text(&format!("{}", bt));

        let now = Utc::now();
        let pid = std::process::id();
        let id = next_report_id(now, "OxideStrap", &format!("pid{}", pid));

        let report = CrashReport {
            id,
            captured_at_utc: now.to_rfc3339(),
            target: CrashTarget::OxideStrap,
            pid,
            session_duration_secs: None,
            exit_code: None,
            exit_code_hex: "PANIC".to_string(),
            exit_code_name: "OxideStrap Rust Panic".to_string(),
            crash_reason: sanitize_text(&msg),
            probable_cause: "OxideStrap encountered an internal panic. This report is queued for automatic submission on next launch (or open the Crash Reports tab to inspect/send manually)."
                .to_string(),
            is_manual_snapshot: false,
            safe_mode: false,
            oxidestrap_version: env!("CARGO_PKG_VERSION").to_string(),
            roblox_version: None,
            place_id: None,
            job_id: None,
            os_version: "Windows (panic capture)".to_string(),
            hardware_summary: "Skipped during lock-free panic capture".to_string(),
            cpu_pinning_strategy: "N/A".to_string(),
            vendor_gpu_sdks: "Skipped during lock-free panic capture".to_string(),
            rendering_api: "Unknown".to_string(),
            target_fps: 0,
            active_network_boost: None,
            runtime_flags_summary: String::new(),
            active_fastflags_count: 0,
            active_fastflags: serde_json::Map::new(),
            crash_doctor_issues: Vec::new(),
            log_file_name: None,
            crash_dumps_detected: Vec::new(),
            error_highlights: Vec::new(),
            sanitized_log_tail: Vec::new(),
            panic_location: location,
            panic_message: Some(sanitize_text(&msg)),
            panic_backtrace: Some(bt_text),
            uploaded_report_id: None,
            uploaded_at_utc: None,
            auto_send_eligible: true,
            upload_attempts: 0,
            last_upload_attempt_unix: None,
            last_upload_error: None,
        };

        if Self::save_report_in(&Paths::crash_reports_dir(), &report).is_ok() {
            Some(report)
        } else {
            None
        }
    }

    /// Reads the raw Windows exit code from an open process handle (`PROCESS_QUERY_LIMITED_INFORMATION`).
    /// Returns `None` if the process is still running (`STILL_ACTIVE = 259`) or the query fails.
    #[cfg(windows)]
    pub fn query_exit_code_from_handle(
        handle: windows_sys::Win32::Foundation::HANDLE,
    ) -> Option<u32> {
        if handle.is_null() {
            return None;
        }
        unsafe {
            let mut code: u32 = 0;
            if windows_sys::Win32::System::Threading::GetExitCodeProcess(handle, &mut code) != 0
                && code != 259
            {
                return Some(code);
            }
        }
        None
    }

    /// Evaluates a just-exited Roblox Player or Roblox Studio session. If a crash occurred,
    /// saves a redacted `CrashReport` to `%LocalAppData%\OxideStrap\crash_reports\`, marks it
    /// unread in `AppState`, and returns `Some(report)`.
    pub fn capture_if_crashed(
        ctx: &CrashCaptureContext,
        config: &AppConfig,
    ) -> Option<CrashReport> {
        set_crash_reports_enabled_cache(config.enable_crash_reports);
        if !config.enable_crash_reports || crate::launcher::gpu_driver::is_test_harness_active() {
            return None;
        }
        Self::capture_if_crashed_in(
            ctx,
            config,
            &Paths::roblox_logs_dir(),
            &Paths::crash_reports_dir(),
            true,
        )
    }

    /// Deterministic testable variant allowing explicit `logs_dir` and `reports_dir`.
    pub fn capture_if_crashed_in(
        ctx: &CrashCaptureContext,
        config: &AppConfig,
        logs_dir: &Path,
        reports_dir: &Path,
        mark_unread_in_state: bool,
    ) -> Option<CrashReport> {
        let min_log_time = ctx
            .session_start
            .checked_sub(Duration::from_secs(2))
            .unwrap_or(ctx.session_start);
        let duration_secs = ctx.session_start.elapsed().ok().map(|d| d.as_secs());

        // Strict dump recency: never look before session_start, and on a clean exit (0) after >45s
        // require dump mtime within the final 45 seconds so stale mid-session dumps cannot false-fire.
        let mut min_dump_time = ctx.session_start;
        if ctx.exit_code == Some(0) && duration_secs.map_or(false, |d| d > 45) {
            if let Some(recent_cutoff) = SystemTime::now().checked_sub(Duration::from_secs(45)) {
                if recent_cutoff > min_dump_time {
                    min_dump_time = recent_cutoff;
                }
            }
        }

        let matched_log = ctx
            .known_log_path
            .as_ref()
            .filter(|p| p.is_file())
            .cloned()
            .or_else(|| {
                find_matching_session_log(
                    logs_dir,
                    ctx.target,
                    Some(min_log_time),
                    Some(ctx.pid),
                )
            });
        let raw_log_tail = matched_log
            .as_deref()
            .and_then(|p| read_tail_utf8_lossy(p, MAX_LOG_TAIL_READ_BYTES));
        let log_sig = raw_log_tail
            .as_deref()
            .and_then(detect_log_crash_signature);
        let dumps = find_recent_crash_dumps(
            logs_dir,
            ctx.target,
            ctx.pid,
            min_dump_time,
            Some(reports_dir),
        );

        let rendering_str = format!("{:?}", config.rendering_api);

        // Classify exit code / log signature / crash dumps FIRST so normal exits skip
        // FastFlag disk I/O and CrashDoctor diagnostics completely.
        let initial_cls = classify_exit_and_log(
            ctx.exit_code,
            log_sig.as_deref(),
            &dumps,
            ctx.was_intentional_cleanup,
            duration_secs,
            &rendering_str,
            &[],
        );
        if !initial_cls.is_crash {
            return None;
        }

        let (error_highlights, sanitized_log_tail) = raw_log_tail
            .as_deref()
            .map(extract_error_highlights_and_tail)
            .unwrap_or_default();

        let (active_flags, cd_issues) = load_active_fastflags_for_target(ctx.target, config);

        let in_test_harness =
            cfg!(test) || crate::launcher::gpu_driver::is_test_harness_active();
        let (roblox_version, resolved_version_dir): (Option<String>, Option<PathBuf>) =
            match ctx.target {
                CrashTarget::RobloxPlayer => {
                    RobloxUpdater::resolve_player_version_for_launch(config)
                        .map(|(v, d)| (Some(v), Some(d)))
                        .unwrap_or_else(|| {
                            if in_test_harness {
                                (None, None)
                            } else {
                                let st = AppState::load_raw();
                                (st.cached_version_guid, st.cached_version_dir)
                            }
                        })
                }
                CrashTarget::RobloxStudio => RobloxUpdater::find_local_studio()
                    .map(|s| (Some(s.version_name), Some(s.version_dir)))
                    .unwrap_or_else(|| {
                        if in_test_harness {
                            (None, None)
                        } else {
                            let st = AppState::load_raw();
                            (st.cached_studio_version, st.cached_studio_dir)
                        }
                    }),
                CrashTarget::OxideStrap => (None, None),
            };

        let install_intact = if in_test_harness {
            true
        } else if let Some(version_dir) = resolved_version_dir.or_else(|| {
            roblox_version
                .as_deref()
                .filter(|v| !v.trim().is_empty())
                .map(|v| Paths::roblox_versions_dir().join(v))
        }) {
            match ctx.target {
                CrashTarget::RobloxStudio => {
                    crate::launcher::updater::is_studio_install_intact_strict(&version_dir)
                }
                CrashTarget::RobloxPlayer => {
                    crate::launcher::updater::is_player_install_intact_strict(&version_dir)
                }
                CrashTarget::OxideStrap => true,
            }
        } else {
            true
        };

        let cls = classify_exit_and_log_with_evidence(
            ctx.exit_code,
            log_sig.as_deref(),
            &dumps,
            ctx.was_intentional_cleanup,
            duration_secs,
            &rendering_str,
            &cd_issues,
            &error_highlights,
            &sanitized_log_tail,
            install_intact,
        );

        let now = Utc::now();
        let id = next_report_id(now, ctx.target.file_slug(), &format!("pid{}", ctx.pid));
        let sanitized_flags = sanitize_flags_map(&active_flags);
        let sanitized_cd_issues: Vec<String> =
            cd_issues.iter().map(|s| sanitize_text(s)).collect();
        let sanitized_dumps: Vec<String> = dumps.iter().map(|s| sanitize_text(s)).collect();
        let report = CrashReport {
            id: id.clone(),
            captured_at_utc: now.to_rfc3339(),
            target: ctx.target,
            pid: ctx.pid,
            session_duration_secs: duration_secs,
            exit_code: ctx.exit_code,
            exit_code_hex: cls.exit_code_hex,
            exit_code_name: cls.exit_code_name,
            crash_reason: sanitize_text(&cls.crash_reason),
            probable_cause: sanitize_text(&cls.probable_cause),
            is_manual_snapshot: false,
            safe_mode: ctx.safe_mode,
            oxidestrap_version: env!("CARGO_PKG_VERSION").to_string(),
            roblox_version,
            place_id: ctx.place_id,
            job_id: ctx.job_id.as_deref().map(sanitize_text),
            os_version: os_summary_line(),
            hardware_summary: sanitize_text(
                &SmartFpsOptimizer::detect_hardware_specs().hardware_summary_line(),
            ),
            cpu_pinning_strategy: detect_cpu_topology().strategy.summary_label(),
            vendor_gpu_sdks: vendor_sdk_summary(),
            rendering_api: rendering_str,
            target_fps: config.target_fps,
            active_network_boost: config.active_network_boost.clone(),
            runtime_flags_summary: runtime_summary_for_config(config),
            active_fastflags_count: sanitized_flags.len(),
            active_fastflags: sanitized_flags,
            crash_doctor_issues: sanitized_cd_issues,
            log_file_name: matched_log
                .and_then(|p| p.file_name().map(|n| sanitize_text(&n.to_string_lossy()))),
            crash_dumps_detected: sanitized_dumps,
            error_highlights,
            sanitized_log_tail,
            panic_location: None,
            panic_message: None,
            panic_backtrace: None,
            uploaded_report_id: None,
            uploaded_at_utc: None,
            auto_send_eligible: true,
            upload_attempts: 0,
            last_upload_attempt_unix: None,
            last_upload_error: None,
        };

        if Self::save_report_in(reports_dir, &report).is_ok() {
            if mark_unread_in_state {
                let _ = AppState::update_atomic(|s| {
                    s.last_unread_crash_report_id = Some(id.clone());
                });
            }
            Some(report)
        } else {
            None
        }
    }

    /// Captures an on-demand diagnostic snapshot for the latest Roblox Player or Roblox Studio log
    /// (useful after a freeze/hang or manual kill).
    pub fn capture_manual_snapshot(
        target: CrashTarget,
        config: &AppConfig,
    ) -> Result<CrashReport, String> {
        set_crash_reports_enabled_cache(config.enable_crash_reports);
        Self::capture_manual_snapshot_in(
            target,
            config,
            &Paths::roblox_logs_dir(),
            &Paths::crash_reports_dir(),
        )
    }

    pub fn capture_manual_snapshot_in(
        target: CrashTarget,
        config: &AppConfig,
        logs_dir: &Path,
        reports_dir: &Path,
    ) -> Result<CrashReport, String> {
        let matched_log = find_matching_session_log(logs_dir, target, None, None);
        let raw_log_tail = matched_log
            .as_deref()
            .and_then(|p| read_tail_utf8_lossy(p, MAX_LOG_TAIL_READ_BYTES));
        let log_sig = raw_log_tail
            .as_deref()
            .and_then(detect_log_crash_signature);
        let recent_window = SystemTime::now()
            .checked_sub(Duration::from_secs(3600))
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let dumps = find_recent_crash_dumps(logs_dir, target, 0, recent_window, None);
        let (error_highlights, sanitized_log_tail) = raw_log_tail
            .as_deref()
            .map(extract_error_highlights_and_tail)
            .unwrap_or_default();
        let (active_flags, cd_issues) = load_active_fastflags_for_target(target, config);
        let sanitized_flags = sanitize_flags_map(&active_flags);
        let sanitized_cd_issues: Vec<String> =
            cd_issues.iter().map(|s| sanitize_text(s)).collect();
        let sanitized_dumps: Vec<String> = dumps.iter().map(|s| sanitize_text(s)).collect();
        let roblox_version = match target {
            CrashTarget::RobloxPlayer => RobloxUpdater::resolve_player_version_for_launch(config)
                .map(|(v, _)| v),
            CrashTarget::RobloxStudio => RobloxUpdater::find_local_studio().map(|s| s.version_name),
            CrashTarget::OxideStrap => None,
        };

        let now = Utc::now();
        let id = next_report_id(now, target.file_slug(), "manual");
        let crash_reason = log_sig
            .clone()
            .unwrap_or_else(|| "Manual Diagnostic Snapshot".to_string());
        let probable_cause = if log_sig.is_some() {
            "Recent log contains a crash signature; inspect Key Error Lines and Crash Doctor warnings."
                .to_string()
        } else if !sanitized_cd_issues.is_empty() {
            format!(
                "Crash Doctor flagged configuration issue: {}",
                sanitized_cd_issues[0]
            )
        } else {
            "Manual snapshot captured for troubleshooting or freeze/hang investigation.".to_string()
        };

        let report = CrashReport {
            id,
            captured_at_utc: now.to_rfc3339(),
            target,
            pid: 0,
            session_duration_secs: None,
            exit_code: None,
            exit_code_hex: "MANUAL".to_string(),
            exit_code_name: "Manual Snapshot".to_string(),
            crash_reason: sanitize_text(&crash_reason),
            probable_cause: sanitize_text(&probable_cause),
            is_manual_snapshot: true,
            safe_mode: false,
            oxidestrap_version: env!("CARGO_PKG_VERSION").to_string(),
            roblox_version,
            place_id: None,
            job_id: None,
            os_version: os_summary_line(),
            hardware_summary: sanitize_text(
                &SmartFpsOptimizer::detect_hardware_specs().hardware_summary_line(),
            ),
            cpu_pinning_strategy: detect_cpu_topology().strategy.summary_label(),
            vendor_gpu_sdks: vendor_sdk_summary(),
            rendering_api: format!("{:?}", config.rendering_api),
            target_fps: config.target_fps,
            active_network_boost: config.active_network_boost.clone(),
            runtime_flags_summary: runtime_summary_for_config(config),
            active_fastflags_count: sanitized_flags.len(),
            active_fastflags: sanitized_flags,
            crash_doctor_issues: sanitized_cd_issues,
            log_file_name: matched_log
                .and_then(|p| p.file_name().map(|n| sanitize_text(&n.to_string_lossy()))),
            crash_dumps_detected: sanitized_dumps,
            error_highlights,
            sanitized_log_tail,
            panic_location: None,
            panic_message: None,
            panic_backtrace: None,
            uploaded_report_id: None,
            uploaded_at_utc: None,
            auto_send_eligible: false,
            upload_attempts: 0,
            last_upload_attempt_unix: None,
            last_upload_error: None,
        };

        Self::save_report_in(reports_dir, &report)
            .map_err(|e| format!("Failed to save crash report snapshot: {}", e))?;
        Ok(report)
    }

    /// Promotes recent unread OxideStrap panic reports to `AppState` and flushes up to 2
    /// pending automatic crash uploads (newest first, respecting retry backoff and 14-day window).
    pub fn flush_pending_auto_sends(config: &AppConfig) -> usize {
        set_crash_reports_enabled_cache(config.enable_crash_reports);
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return 0;
        }
        Self::flush_pending_auto_sends_in(
            &Paths::crash_reports_dir(),
            config,
            CRASH_INBOX_BASE_URL,
            true,
        )
    }

    /// Testable variant of `flush_pending_auto_sends` allowing explicit `reports_dir` and `base_url`.
    pub fn flush_pending_auto_sends_in(
        reports_dir: &Path,
        config: &AppConfig,
        base_url: &str,
        update_unread_state: bool,
    ) -> usize {
        if !config.enable_crash_reports {
            return 0;
        }

        let now_unix = now_unix_secs();

        // Promote any recent unread OxideStrap panic report (within 14 days, not yet uploaded)
        // before gating on auto_send_crash_reports so GUI users still see local panic alerts.
        if update_unread_state {
            let initial_reports = Self::list_reports_in(reports_dir);
            if let Some(newest_panic) = initial_reports.iter().find(|r| {
                r.target == CrashTarget::OxideStrap
                    && !r.is_manual_snapshot
                    && r.uploaded_report_id.is_none()
                    && is_report_within_max_age(r, now_unix, AUTO_SEND_MAX_AGE_SECS)
            }) {
                let panic_id = newest_panic.id.clone();
                let _ = AppState::update_atomic(|state| {
                    if state.last_unread_crash_report_id.is_none() {
                        state.last_unread_crash_report_id = Some(panic_id);
                    }
                });
            }
        }

        if !config.auto_send_crash_reports {
            return 0;
        }

        // Prevent concurrent GUI startup and --watch uploads from double-sending the same report.
        let Some(_lock_guard) = CrashUploadLockGuard::try_acquire(150) else {
            return 0;
        };

        // Re-read reports after acquiring lock so reports just uploaded by a sibling process are skipped.
        let reports = Self::list_reports_in(reports_dir);
        let now_unix = now_unix_secs();
        let mut uploaded = 0usize;

        for mut report in reports {
            if !is_report_eligible_for_auto_send(&report, now_unix) {
                continue;
            }
            match Self::submit_report_to_endpoint_in(base_url, &mut report, Some(reports_dir)) {
                Ok(_) => {
                    uploaded += 1;
                    if uploaded >= AUTO_SEND_MAX_PER_WAVE {
                        break;
                    }
                }
                Err(err) => {
                    if err.abort_wave {
                        break;
                    }
                }
            }
        }

        uploaded
    }

    /// Submits a redacted `CrashReport` to OxideStrap's hardened Cloudflare Workers + D1 Crash Inbox
    /// using an IP-bound single-use SHA-256 Proof-of-Work challenge (no GitHub account or embedded secret needed).
    /// Persists the returned server receipt ID back onto the local report JSON file.
    pub fn submit_report_to_developers(
        report: &mut CrashReport,
    ) -> Result<CrashSubmitReceipt, String> {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Err("Crash report upload is disabled inside automated tests.".to_string());
        }
        let _lock_guard = CrashUploadLockGuard::try_acquire(2_000);
        // If another process uploaded this exact report while we waited for the lock, reuse its receipt.
        if !report.id.is_empty() {
            if let Some(path) = Self::report_file_path(&report.id) {
                if let Ok(content) = fs::read_to_string(&path) {
                    if let Ok(existing) = serde_json::from_str::<CrashReport>(&content) {
                        if let Some(existing_id) = existing.uploaded_report_id {
                            report.uploaded_report_id = Some(existing_id.clone());
                            report.uploaded_at_utc = existing.uploaded_at_utc;
                            report.last_upload_error = None;
                            return Ok(CrashSubmitReceipt {
                                report_id: existing_id,
                                fingerprint: String::new(),
                                deduplicated: true,
                            });
                        }
                    }
                }
            }
        }
        Self::submit_report_to_endpoint_in(
            CRASH_INBOX_BASE_URL,
            report,
            Some(&Paths::crash_reports_dir()),
        )
        .map_err(|e| e.message)
    }

    fn create_inbox_agent() -> Result<ureq::Agent, String> {
        let cached = INBOX_AGENT.get_or_init(|| {
            let tls = ureq::native_tls::TlsConnector::new()
                .map_err(|e| format!("Failed to initialize native-tls connector: {}", e))?;
            Ok(ureq::builder()
                .tls_connector(std::sync::Arc::new(tls))
                .max_idle_connections_per_host(4)
                .timeout_connect(Duration::from_secs(4))
                .timeout_read(Duration::from_secs(8))
                .timeout_write(Duration::from_secs(6))
                .user_agent(&format!("OxideStrap/{}", env!("CARGO_PKG_VERSION")))
                .build())
        });
        cached.clone()
    }

    fn retry_backoff_sleep(try_idx: usize) {
        let base_ms: u64 = if try_idx == 0 { 150 } else { 450 };
        let jitter_ms = (SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .subsec_nanos() as u64)
            % 50;
        std::thread::sleep(Duration::from_millis(base_ms + jitter_ms));
    }

    fn submit_report_to_endpoint_in(
        base_url: &str,
        report: &mut CrashReport,
        persist_dir: Option<&Path>,
    ) -> Result<CrashSubmitReceipt, SubmitWaveError> {
        let now_unix = now_unix_secs();
        report.upload_attempts = report.upload_attempts.saturating_add(1);
        report.last_upload_attempt_unix = Some(now_unix);

        let persist_failure = |rep: &mut CrashReport, err: SubmitWaveError| -> SubmitWaveError {
            rep.last_upload_error = Some(truncate_chars(&err.message, 200));
            if let Some(dir) = persist_dir {
                if !rep.id.is_empty() {
                    let _ = Self::save_report_in(dir, rep);
                }
            }
            err
        };

        let base = base_url.trim_end_matches('/');
        let agent = match Self::create_inbox_agent() {
            Ok(a) => a,
            Err(e) => {
                return Err(persist_failure(
                    report,
                    SubmitWaveError::transport(format!(
                        "Could not initialize HTTPS client for Crash Inbox: {}",
                        e
                    )),
                ));
            }
        };
        let ua = format!("OxideStrap/{}", env!("CARGO_PKG_VERSION"));
        let chal_url = format!("{}/v1/challenge", base);
        let post_url = format!("{}/v1/report", base);
        let compact_report = build_compact_upload_report(report);

        let mut last_err: Option<SubmitWaveError> = None;
        for attempt in 0..3 {
            let can_retry = attempt < 2;

            // 1. Request short-lived IP-bound HMAC-signed PoW challenge
            let chal_resp = match agent.get(&chal_url).set("User-Agent", &ua).call() {
                Ok(r) => r,
                Err(ureq::Error::Status(429, _)) => {
                    return Err(persist_failure(
                        report,
                        SubmitWaveError::rate_limited(
                            "Too many crash reports sent recently from this network. Please wait a few minutes and try again.".to_string(),
                        ),
                    ));
                }
                Err(ureq::Error::Status(code, resp)) => {
                    let detail = resp.into_string().unwrap_or_default();
                    let err_str = format!(
                        "Crash inbox rejected challenge request (HTTP {}): {}",
                        code, detail
                    );
                    if (500..=599).contains(&code) {
                        let werr = SubmitWaveError::transport(err_str);
                        if can_retry {
                            last_err = Some(werr);
                            Self::retry_backoff_sleep(attempt);
                            continue;
                        }
                        return Err(persist_failure(report, werr));
                    }
                    return Err(persist_failure(report, SubmitWaveError::permanent(err_str)));
                }
                Err(e) => {
                    let werr = SubmitWaveError::transport(format!(
                        "Could not reach OxideStrap Crash Inbox: {}",
                        e
                    ));
                    if can_retry {
                        last_err = Some(werr);
                        Self::retry_backoff_sleep(attempt);
                        continue;
                    }
                    return Err(persist_failure(report, werr));
                }
            };
            let chal_data: InboxChallengeResponse = match chal_resp.into_json() {
                Ok(d) => d,
                Err(e) => {
                    return Err(persist_failure(
                        report,
                        SubmitWaveError::permanent(format!(
                            "Invalid challenge response from Crash Inbox: {}",
                            e
                        )),
                    ));
                }
            };
            if !chal_data.ok {
                return Err(persist_failure(
                    report,
                    SubmitWaveError::permanent(
                        chal_data
                            .error
                            .unwrap_or_else(|| "Crash Inbox declined challenge.".to_string()),
                    ),
                ));
            }
            let Some(challenge) = chal_data.challenge else {
                return Err(persist_failure(
                    report,
                    SubmitWaveError::permanent(
                        "Crash Inbox returned an empty challenge.".to_string(),
                    ),
                ));
            };

            // 2. Solve SHA-256 Proof-of-Work locally
            let Some(nonce) =
                solve_pow_challenge(&challenge.challenge_id, challenge.difficulty_bits)
            else {
                return Err(persist_failure(
                    report,
                    SubmitWaveError::permanent(format!(
                        "Failed to solve anti-spam challenge ({} bits).",
                        challenge.difficulty_bits
                    )),
                ));
            };

            // 3. POST compacted & re-redacted envelope
            let envelope = serde_json::json!({
                "challenge": challenge,
                "nonce": nonce,
                "report": &compact_report,
            });

            let post_resp = match agent
                .post(&post_url)
                .set("User-Agent", &ua)
                .set("Content-Type", "application/json")
                .send_json(envelope)
            {
                Ok(r) => r,
                Err(ureq::Error::Status(429, _)) => {
                    return Err(persist_failure(
                        report,
                        SubmitWaveError::rate_limited(
                            "Crash report rate limit reached (max 3 per 10 min / 10 per day per network).".to_string(),
                        ),
                    ));
                }
                Err(ureq::Error::Status(code, resp)) => {
                    let err_msg = resp
                        .into_json::<InboxSubmitResponse>()
                        .ok()
                        .and_then(|d| d.error)
                        .unwrap_or_else(|| format!("HTTP {}", code));
                    let err_lower = err_msg.to_ascii_lowercase();
                    let is_expired_challenge = matches!(code, 400 | 401 | 403)
                        && (err_lower.contains("expired") || err_lower.contains("challenge"));
                    let full_err = format!("Crash Inbox rejected report ({}): {}", code, err_msg);
                    if (500..=599).contains(&code) {
                        let werr = SubmitWaveError::transport(full_err);
                        if can_retry {
                            last_err = Some(werr);
                            Self::retry_backoff_sleep(attempt);
                            continue;
                        }
                        return Err(persist_failure(report, werr));
                    }
                    if is_expired_challenge && can_retry {
                        last_err = Some(SubmitWaveError::permanent(full_err));
                        Self::retry_backoff_sleep(attempt);
                        continue;
                    }
                    return Err(persist_failure(report, SubmitWaveError::permanent(full_err)));
                }
                Err(e) => {
                    let werr = SubmitWaveError::transport(format!(
                        "Failed sending crash report: {}",
                        e
                    ));
                    if can_retry {
                        last_err = Some(werr);
                        Self::retry_backoff_sleep(attempt);
                        continue;
                    }
                    return Err(persist_failure(report, werr));
                }
            };

            let submit_data: InboxSubmitResponse = match post_resp.into_json() {
                Ok(d) => d,
                Err(e) => {
                    return Err(persist_failure(
                        report,
                        SubmitWaveError::permanent(format!(
                            "Invalid response from Crash Inbox: {}",
                            e
                        )),
                    ));
                }
            };
            if !submit_data.ok {
                let err_msg = submit_data
                    .error
                    .unwrap_or_else(|| "Crash Inbox rejected report.".to_string());
                let err_lower = err_msg.to_ascii_lowercase();
                if can_retry
                    && (err_lower.contains("expired") || err_lower.contains("challenge"))
                {
                    last_err = Some(SubmitWaveError::permanent(err_msg));
                    Self::retry_backoff_sleep(attempt);
                    continue;
                }
                return Err(persist_failure(report, SubmitWaveError::permanent(err_msg)));
            }

            let Some(server_id) = submit_data.report_id else {
                return Err(persist_failure(
                    report,
                    SubmitWaveError::permanent(
                        "Crash Inbox response missing report_id.".to_string(),
                    ),
                ));
            };
            let fingerprint = submit_data.fingerprint.unwrap_or_default();

            report.uploaded_report_id = Some(server_id.clone());
            report.uploaded_at_utc = Some(Utc::now().to_rfc3339());
            report.last_upload_error = None;
            if let Some(dir) = persist_dir {
                if !report.id.is_empty() {
                    let _ = Self::save_report_in(dir, report);
                }
            }

            return Ok(CrashSubmitReceipt {
                report_id: server_id,
                fingerprint,
                deduplicated: submit_data.deduplicated,
            });
        }

        Err(persist_failure(
            report,
            last_err.unwrap_or_else(|| {
                SubmitWaveError::transport("Failed sending crash report.".to_string())
            }),
        ))
    }

    pub fn report_file_path_in(reports_dir: &Path, report_id: &str) -> Option<PathBuf> {
        // Strict single-segment filename validation prevents path traversal
        if report_id.is_empty()
            || !report_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return None;
        }
        Some(reports_dir.join(format!("{}.json", report_id)))
    }

    pub fn report_file_path(report_id: &str) -> Option<PathBuf> {
        Self::report_file_path_in(&Paths::crash_reports_dir(), report_id)
    }

    pub fn save_report_in(reports_dir: &Path, report: &CrashReport) -> std::io::Result<PathBuf> {
        fs::create_dir_all(reports_dir)?;
        let path = Self::report_file_path_in(reports_dir, &report.id).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "Invalid crash report ID")
        })?;
        let json = serde_json::to_string_pretty(report)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        crate::config::atomic_write_file(&path, &json)?;
        Self::rotate_old_reports_in(reports_dir, MAX_STORED_CRASH_REPORTS);
        Ok(path)
    }

    fn rotate_old_reports_in(reports_dir: &Path, keep_max: usize) {
        let mut files: Vec<(String, PathBuf)> = Vec::new();
        let stale_tmp_cutoff = SystemTime::now()
            .checked_sub(Duration::from_secs(300))
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if let Ok(entries) = fs::read_dir(reports_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_string();
                if name.contains(".tmp.") {
                    let is_stale = entry
                        .metadata()
                        .and_then(|m| m.modified())
                        .map_or(false, |mtime| mtime <= stale_tmp_cutoff);
                    if is_stale {
                        let _ = fs::remove_file(&p);
                    }
                    continue;
                }
                if p.extension()
                    .and_then(|e| e.to_str())
                    .map_or(false, |ext| ext.eq_ignore_ascii_case("json"))
                {
                    files.push((name, p));
                }
            }
        }
        // Filenames start with `YYYYMMDD_HHMMSS_...`, so descending sort keeps newest first
        files.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, old_path) in files.into_iter().skip(keep_max) {
            let _ = fs::remove_file(old_path);
        }
    }

    pub fn list_reports() -> Vec<CrashReport> {
        Self::list_reports_in(&Paths::crash_reports_dir())
    }

    pub fn list_reports_in(reports_dir: &Path) -> Vec<CrashReport> {
        let mut out = Vec::new();
        if !reports_dir.is_dir() {
            return out;
        }
        if let Ok(entries) = fs::read_dir(reports_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .map_or(false, |ext| ext.eq_ignore_ascii_case("json"))
                {
                    if let Ok(content) = fs::read_to_string(&p) {
                        if let Ok(rep) = serde_json::from_str::<CrashReport>(&content) {
                            out.push(rep);
                        }
                    }
                }
            }
        }
        out.sort_by(|a, b| b.captured_at_utc.cmp(&a.captured_at_utc).then_with(|| b.id.cmp(&a.id)));
        out
    }

    pub fn delete_report(report_id: &str) -> std::io::Result<()> {
        Self::delete_report_in(&Paths::crash_reports_dir(), report_id)
    }

    pub fn delete_report_in(reports_dir: &Path, report_id: &str) -> std::io::Result<()> {
        if let Some(path) = Self::report_file_path_in(reports_dir, report_id) {
            if path.exists() {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    pub fn clear_all_reports() -> usize {
        Self::clear_all_reports_in(&Paths::crash_reports_dir())
    }

    pub fn clear_all_reports_in(reports_dir: &Path) -> usize {
        let mut removed = 0usize;
        if let Ok(entries) = fs::read_dir(reports_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if name.contains(".tmp.") {
                    let _ = fs::remove_file(&p);
                    continue;
                }
                if p.extension()
                    .and_then(|e| e.to_str())
                    .map_or(false, |ext| ext.eq_ignore_ascii_case("json"))
                    && fs::remove_file(&p).is_ok()
                {
                    removed += 1;
                }
            }
        }
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_windows_exit_code_classification_and_false_positive_guards() {
        // Normal close / Ctrl+C / intentional cleanup without log crash -> NOT a crash
        assert!(!classify_exit_and_log(Some(0), None, &[], false, Some(60), "Direct3D11", &[]).is_crash);
        assert!(!classify_exit_and_log(Some(1), None, &[], false, Some(60), "Direct3D11", &[]).is_crash);
        assert!(!classify_exit_and_log(Some(0xC000_013A), None, &[], false, Some(60), "Direct3D11", &[]).is_crash);
        assert!(!classify_exit_and_log(Some(0xC000_0005), None, &[], true, Some(60), "Direct3D11", &[]).is_crash);

        // Real Access Violation -> IS a crash with Vulkan hint when Vulkan active
        let av = classify_exit_and_log(Some(0xC000_0005), None, &[], false, Some(120), "Vulkan", &[]);
        assert!(av.is_crash);
        assert_eq!(av.exit_code_hex, "0xC0000005");
        assert!(av.exit_code_name.contains("ACCESS_VIOLATION"));
        assert!(av.probable_cause.contains("Direct3D 11"));

        // Exit code 0 with explicit log crash signature -> IS a crash
        let log_crash = classify_exit_and_log(
            Some(0),
            Some("Direct3D GPU Device Reset (DXGI_ERROR_DEVICE_REMOVED / RESET)"),
            &[],
            false,
            Some(90),
            "Direct3D11",
            &[],
        );
        assert!(log_crash.is_crash);
        assert!(log_crash.probable_cause.contains("GPU driver"));

        // Startup crash <10s -> startup hint
        let fast_crash = classify_exit_and_log(Some(0xE06D_7363), None, &[], false, Some(2), "Direct3D11", &[]);
        assert!(fast_crash.is_crash);
        assert!(fast_crash.probable_cause.contains("Safe Mode"));
    }

    #[test]
    fn test_sanitize_text_redacts_usernames_and_auth_secrets() {
        let raw = r#"C:\Users\dj\AppData\Local\Roblox\logs\test.log C:\\Users\\JsonUser\\a.log --sentryUrl https://sentry.example/?sentry_key=812d501908401e9ad67861e1d6d1edbb .ROBLOSECURITY=SECRET_COOKIE_123&authenticationTicket=TICKET_ABC Cookie: foo=bar"#;
        let clean = sanitize_text(raw);
        assert!(clean.contains(r"C:\Users\<USER>\AppData\Local\Roblox\logs\test.log"));
        assert!(clean.contains(r"C:\\Users\\<USER>\\a.log"));
        assert!(!clean.contains("dj"));
        assert!(!clean.contains("JsonUser"));
        assert!(!clean.contains("812d501908401e9ad67861e1d6d1edbb"));
        assert!(!clean.contains("SECRET_COOKIE_123"));
        assert!(!clean.contains("TICKET_ABC"));
        assert!(clean.contains("sentry_key=[REDACTED]"));
        assert!(clean.contains(".ROBLOSECURITY=[REDACTED]"));
        assert!(clean.contains("authenticationTicket=[REDACTED]"));
    }

    #[test]
    fn test_capture_save_list_rotation_and_github_issue_url_budget() {
        let base = std::env::temp_dir().join(format!("test_crash_reports_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let logs_dir = base.join("logs");
        let crashes_reports = logs_dir.join("crashes").join("reports");
        let reports_dir = base.join("saved_reports");
        fs::create_dir_all(&crashes_reports).unwrap();
        fs::create_dir_all(&reports_dir).unwrap();

        // Write a CrashHandler wrapper (must be ignored as primary) and a real Studio log + minidump
        fs::write(
            logs_dir.join("0.749_20261206_Studio_AAA_CrashHandler_last.log"),
            "Crashpad handler logging initialized\n",
        )
        .unwrap();
        fs::write(
            logs_dir.join("0.749_20261206_Studio_BBB_last.log"),
            "2026-12-06T05:00:00Z,1.0,1a,6,Info [FLog::Output] C:\\Users\\SecretName\\Desktop\\Place.rbxl\n\
             2026-12-06T05:00:05Z,6.0,1a,6,Error [FLog::Graphics] DXGI_ERROR_DEVICE_REMOVED detected\n",
        )
        .unwrap();
        fs::write(crashes_reports.join("test-crash-id.dmp"), vec![0u8; 2048]).unwrap();

        let cfg = AppConfig::default();
        let ctx = CrashCaptureContext {
            target: CrashTarget::RobloxStudio,
            pid: 4242,
            exit_code: Some(0xC000_0005),
            session_start: SystemTime::now() - Duration::from_secs(10),
            was_intentional_cleanup: false,
            safe_mode: false,
            place_id: None,
            job_id: None,
            known_log_path: None,
        };

        let captured = CrashReportManager::capture_if_crashed_in(
            &ctx,
            &cfg,
            &logs_dir,
            &reports_dir,
            false,
        )
        .expect("Studio crash with 0xC0000005 and DXGI error must be captured");

        assert_eq!(captured.target, CrashTarget::RobloxStudio);
        assert_eq!(
            captured.log_file_name.as_deref(),
            Some("0.749_20261206_Studio_BBB_last.log")
        );
        assert!(!captured.crash_dumps_detected.is_empty());
        assert!(captured.sanitized_log_tail.iter().all(|l| !l.contains("SecretName")));
        assert!(captured.error_highlights.iter().any(|l| l.contains("DXGI_ERROR_DEVICE_REMOVED")));

        let listed = CrashReportManager::list_reports_in(&reports_dir);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, captured.id);

        // Verify GitHub issue URL stays strictly within URL budget even with massive log tail
        let mut huge = captured.clone();
        huge.sanitized_log_tail = (0..100)
            .map(|i| format!("Line {:03}: {}", i, "X".repeat(120)))
            .collect();
        let (url, compacted) = huge.build_github_issue_url("AndrewPoke1232/oxidestrap");
        assert!(url.starts_with("https://github.com/AndrewPoke1232/oxidestrap/issues/new?labels=crash-report&title="));
        assert!(url.len() <= MAX_GITHUB_ISSUE_URL_LEN);
        assert!(compacted);

        // Verify rotation cap (25)
        for i in 0..30 {
            let mut r = captured.clone();
            r.id = format!("20261206_0000{:02}_RobloxStudio_pid{}", i, i);
            CrashReportManager::save_report_in(&reports_dir, &r).unwrap();
        }
        assert_eq!(
            CrashReportManager::list_reports_in(&reports_dir).len(),
            MAX_STORED_CRASH_REPORTS
        );

        assert!(CrashReportManager::clear_all_reports_in(&reports_dir) == MAX_STORED_CRASH_REPORTS);
        assert!(CrashReportManager::list_reports_in(&reports_dir).is_empty());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_pow_solver_matches_worker_sha256_zero_bits_and_caps_difficulty() {
        use sha2::{Digest, Sha256};

        let cid = "0123456789abcdef0123456789abcdef";
        let nonce = solve_pow_challenge(cid, 12).expect("12-bit PoW must solve rapidly");
        let digest = Sha256::digest(format!("{}:{}", cid, nonce).as_bytes());
        assert!(count_leading_zero_bits(&digest) >= 12);

        // Excessively high difficulty requested by a hostile server must be refused safely
        assert!(solve_pow_challenge(cid, 30).is_none());
        assert!(solve_pow_challenge("", 12).is_none());
    }

    #[test]
    fn test_compact_upload_report_stays_under_64kb_and_redacts_secrets() {
        let mut huge = CrashReport::default();
        huge.id = "20261206_120000_RobloxPlayer_pid1".to_string();
        huge.target = CrashTarget::RobloxPlayer;
        huge.crash_reason = "Access Violation at C:\\Users\\SecretUser\\test".to_string();
        huge.sanitized_log_tail = (0..120)
            .map(|i| format!("Line {:03}: {} .ROBLOSECURITY=LEAKED_COOKIE", i, "A".repeat(700)))
            .collect();
        for i in 0..100 {
            huge.active_fastflags.insert(format!("FFlagSampleKey{}", i), serde_json::json!("True"));
        }

        let compact = build_compact_upload_report(&huge);
        let bytes = serde_json::to_vec(&compact).unwrap();
        assert!(
            bytes.len() <= MAX_INBOX_UPLOAD_BYTES,
            "Compacted upload payload {} exceeded cap {}",
            bytes.len(),
            MAX_INBOX_UPLOAD_BYTES
        );
        let json_str = String::from_utf8(bytes).unwrap();
        assert!(!json_str.contains("SecretUser"));
        assert!(!json_str.contains("LEAKED_COOKIE"));
    }

    #[test]
    fn test_redact_sensitive_tokens_linear_pass_parity() {
        assert_eq!(redact_sensitive_tokens(""), "");
        assert_eq!(
            redact_sensitive_tokens("clean log line with no secrets"),
            "clean log line with no secrets"
        );

        // Multiple occurrences of the same marker, mixed casing, JSON optional spaces before ':',
        // full-line HTTP header redaction (Authorization: Bearer <JWT> & multi-cookie Cookie:), and trailing marker.
        let raw = "AuthTicket=AAA111 authticket=BBB222 {\"authenticationTicket\" : \"CCC 333\", \"ok\": 1}\nAuthorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig\nCookie: sid=abc; .ROBLOSECURITY=SUPER_SECRET_COOKIE; theme=dark\n.ROBLOSECURITY=";
        let redacted = redact_sensitive_tokens(raw);
        assert_eq!(
            redacted,
            "AuthTicket=[REDACTED] authticket=[REDACTED] {\"authenticationTicket\" :[REDACTED], \"ok\": 1}\nAuthorization:[REDACTED]\nCookie:[REDACTED]\n.ROBLOSECURITY=[REDACTED]"
        );
        assert!(!redacted.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert!(!redacted.contains("SUPER_SECRET_COOKIE"));

        // Multi-byte UTF-8 around markers remains valid UTF-8 and preserves non-secret text
        let utf8_raw = "prefix-\u{00E9} sentry_key=deadbeef01234567&keep=1 \u{2605} Cookie:   \"quoted secret\" tail";
        let utf8_out = redact_sensitive_tokens(utf8_raw);
        assert_eq!(
            utf8_out,
            "prefix-\u{00E9} sentry_key=[REDACTED]&keep=1 \u{2605} Cookie:[REDACTED] tail"
        );

        // Windows username containing space (`C:\Users\John Smith\...`) is completely redacted
        let spaced_user = sanitize_text(r"Error opening C:\Users\John Smith\AppData\Local\Roblox\logs\a.log");
        assert!(spaced_user.contains(r"C:\Users\<USER>\AppData\Local\Roblox\logs\a.log"));
        assert!(!spaced_user.contains("John"));
        assert!(!spaced_user.contains("Smith"));
    }

    #[test]
    fn test_compact_upload_report_preserves_flag_count_and_enforces_strict_budget() {
        let mut huge = CrashReport::default();
        huge.id = "20261229_120000_000_RobloxPlayer_pid1_0".to_string();
        huge.target = CrashTarget::RobloxPlayer;
        huge.crash_reason = "Huge reason ".repeat(300);
        huge.log_file_name = Some(r"C:\Users\John Smith\AppData\Local\Roblox\logs\a.log".to_string());
        huge.job_id = Some("Authorization: Bearer eyJsecret.jwt.token".to_string());
        huge.crash_doctor_issues = vec![r"Cookie: a=1; .ROBLOSECURITY=LEAKED".to_string()];
        for i in 0..180 {
            huge.active_fastflags.insert(
                format!("FStringFlag{:03}", i),
                serde_json::json!(format!("C:\\Users\\John Smith\\val_{}_{}", i, "Z".repeat(400))),
            );
        }
        huge.active_fastflags_count = huge.active_fastflags.len();
        huge.error_highlights = (0..50)
            .map(|i| format!("Err {:02}: {}", i, "E".repeat(1500)))
            .collect();
        huge.panic_backtrace = Some("frame\n".repeat(3000));

        let compact = build_compact_upload_report(&huge);
        assert_eq!(
            compact.active_fastflags_count, 180,
            "Compaction must preserve true original active_fastflags_count"
        );
        let bytes = serde_json::to_vec(&compact).unwrap();
        assert!(
            bytes.len() <= MAX_INBOX_UPLOAD_BYTES,
            "Compacted upload payload {} exceeded cap {}",
            bytes.len(),
            MAX_INBOX_UPLOAD_BYTES
        );
        let json_str = String::from_utf8(bytes).unwrap();
        assert!(!json_str.contains("John Smith"));
        assert!(!json_str.contains("eyJsecret"));
        assert!(!json_str.contains("LEAKED"));
    }

    #[test]
    fn test_exit_code_fatal_app_exit_log_output_filter_and_utf8_percent_trim() {
        // STATUS_FATAL_APP_EXIT (0x40000015) classified as crash
        let (hex, name, is_crash) = decode_windows_exit_code(0x4000_0015);
        assert_eq!(hex, "0x40000015");
        assert_eq!(name, "STATUS_FATAL_APP_EXIT");
        assert!(is_crash);

        // [FLog::Output] Lua print lines and cross-line Byfron+violation must NOT trigger crash signature
        let fake_log = "2026-12-29T00:00:00Z,1.0,1a,6,Info [FLog::Output] 0xC0000005 Hyperion tamper\n\
                        2026-12-29T00:00:01Z,2.0,1a,6,Info [FLog::Engine] Byfron loaded\n\
                        2026-12-29T00:00:02Z,3.0,1a,6,Info [FLog::Engine] No violation\n";
        assert!(detect_log_crash_signature(fake_log).is_none());

        // Concrete GPU crash signature beats warning-level CrashDoctor notes
        let gpu_cls = classify_exit_and_log_with_evidence(
            Some(0),
            Some("Direct3D GPU Device Reset (DXGI_ERROR_DEVICE_REMOVED / RESET)"),
            &[],
            false,
            Some(120),
            "Direct3D11",
            &["0 FPS Cap Warning".to_string()],
            &[],
            &[],
            true,
        );
        assert!(gpu_cls.probable_cause.contains("GPU driver reset"));

        // trim_percent_encoded_to_budget backs off past partial multi-byte UTF-8 sequences
        let star_encoded = percent_encode_query("abc\u{2605}");
        assert_eq!(star_encoded, "abc%E2%98%85");
        assert_eq!(trim_percent_encoded_to_budget(&star_encoded, 12), "abc%E2%98%85");
        assert_eq!(trim_percent_encoded_to_budget(&star_encoded, 10), "abc");
        assert_eq!(trim_percent_encoded_to_budget(&star_encoded, 9), "abc");
        assert_eq!(trim_percent_encoded_to_budget(&star_encoded, 6), "abc");
    }

    #[test]
    fn test_capture_if_crashed_in_returns_none_fast_on_normal_exit() {
        let base = std::env::temp_dir().join(format!(
            "test_crash_normal_exit_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let logs_dir = base.join("logs");
        let reports_dir = base.join("reports");
        fs::create_dir_all(&logs_dir).unwrap();
        fs::create_dir_all(&reports_dir).unwrap();

        fs::write(
            logs_dir.join("0.749_20261206_Player_NORMAL_last.log"),
            "2026-12-06T05:00:00Z,1.0,1a,6,Info [FLog::Output] Normal shutdown complete\n",
        )
        .unwrap();

        let cfg = AppConfig::default();
        let ctx = CrashCaptureContext {
            target: CrashTarget::RobloxPlayer,
            pid: 9999,
            exit_code: Some(0),
            session_start: SystemTime::now() - Duration::from_secs(60),
            was_intentional_cleanup: false,
            safe_mode: false,
            place_id: None,
            job_id: None,
            known_log_path: None,
        };

        let result = CrashReportManager::capture_if_crashed_in(
            &ctx,
            &cfg,
            &logs_dir,
            &reports_dir,
            false,
        );
        assert!(result.is_none());
        assert!(CrashReportManager::list_reports_in(&reports_dir).is_empty());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_inbox_agent_supports_https_native_tls() {
        let agent = CrashReportManager::create_inbox_agent()
            .expect("Crash inbox agent must initialize native-tls connector");
        // Verify HTTPS transport is wired (never fails with 'https is not enabled' / 'Tls' config error)
        let chal_url = format!("{}/v1/challenge", CRASH_INBOX_BASE_URL);
        match agent.get(&chal_url).timeout(Duration::from_secs(8)).call() {
            Ok(resp) => {
                assert_eq!(resp.status(), 200);
                let data: InboxChallengeResponse = resp
                    .into_json()
                    .expect("Challenge endpoint must return valid JSON");
                assert!(data.ok);
                assert!(data.challenge.is_some());
            }
            Err(ureq::Error::Transport(t)) => {
                let msg = t.to_string().to_ascii_lowercase();
                assert!(
                    !msg.contains("tls") && !msg.contains("https"),
                    "HTTPS/native-tls connector must be configured on Crash Inbox agent, got: {}",
                    t
                );
            }
            Err(_) => {}
        }
    }

    #[test]
    fn test_early_studio_ssl_crash_under_vulkan_diagnoses_corrupted_install_not_vulkan() {
        // 1. Hollow/corrupted Studio crash at 0s with 0xC0000005, HttpError: Unknown, and zero [FLog::Graphics]
        //    under Vulkan must diagnose corrupted/incomplete install rather than blaming Vulkan.
        let ssl_highlights = vec![
            "2026-12-29T03:00:00Z,0.296,1a2b,6,Error [FLog::Http] HttpError: Unknown/-1".to_string(),
        ];
        let ssl_tail = vec![
            "2026-12-29T03:00:00Z,0.100,1a2b,6,Info [FLog::Output] Studio starting".to_string(),
            "2026-12-29T03:00:00Z,0.296,1a2b,6,Error [FLog::Http] HttpError: Unknown/-1".to_string(),
        ];
        let hollow_cls = classify_exit_and_log_with_evidence(
            Some(0xC000_0005),
            None,
            &[],
            false,
            Some(0),
            "Vulkan",
            &[],
            &ssl_highlights,
            &ssl_tail,
            true,
        );
        assert!(hollow_cls.is_crash);
        assert!(
            hollow_cls
                .probable_cause
                .contains("Corrupted or incomplete Roblox/Studio installation"),
            "Expected corrupted installation diagnosis, got: {}",
            hollow_cls.probable_cause
        );
        assert!(
            !hollow_cls.probable_cause.contains("Vulkan"),
            "Must NOT falsely blame Vulkan when graphics never initialized: {}",
            hollow_cls.probable_cause
        );

        // 2. Failing install_intact on disk also diagnoses corrupted/incomplete install even with empty log
        let disk_hollow_cls = classify_exit_and_log_with_evidence(
            Some(0xC000_0005),
            None,
            &[],
            false,
            Some(1),
            "Vulkan",
            &[],
            &[],
            &[],
            false,
        );
        assert!(disk_hollow_cls.is_crash);
        assert!(disk_hollow_cls
            .probable_cause
            .contains("Corrupted or incomplete Roblox/Studio installation"));
        assert!(!disk_hollow_cls.probable_cause.contains("Vulkan"));

        // 3. Real Vulkan crash WITH [FLog::Graphics] initialized (even at 1s) STILL diagnoses Vulkan
        let vk_tail = vec![
            "2026-12-29T03:00:00Z,0.400,1a2b,6,Info [FLog::Graphics] Vulkan: vkCreateDevice succeeded"
                .to_string(),
        ];
        let real_vk_cls = classify_exit_and_log_with_evidence(
            Some(0xC000_0005),
            None,
            &[],
            false,
            Some(1),
            "Vulkan",
            &[],
            &[],
            &vk_tail,
            true,
        );
        assert!(real_vk_cls.is_crash);
        assert!(
            real_vk_cls
                .probable_cause
                .contains("Graphics backend instability under Vulkan"),
            "Real Vulkan crash with [FLog::Graphics] must still diagnose Vulkan, got: {}",
            real_vk_cls.probable_cause
        );

        // 4. End-to-end capture_if_crashed_in with synthetic Studio log under Vulkan confirms full wiring
        let base = std::env::temp_dir().join(format!(
            "test_crash_hollow_studio_vk_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let logs_dir = base.join("logs");
        let reports_dir = base.join("reports");
        fs::create_dir_all(&logs_dir).unwrap();
        fs::create_dir_all(&reports_dir).unwrap();

        fs::write(
            logs_dir.join("0.749_20261229_Studio_HOLLOW_last.log"),
            "2026-12-29T03:00:00Z,0.120,1a,6,Info [FLog::Output] Starting Studio\n\
             2026-12-29T03:00:00Z,0.296,1a,6,Error [FLog::Http] HttpError: Unknown\n",
        )
        .unwrap();

        let mut cfg = AppConfig::default();
        cfg.rendering_api = crate::config::RenderingApi::Vulkan;
        let ctx = CrashCaptureContext {
            target: CrashTarget::RobloxStudio,
            pid: 5151,
            exit_code: Some(0xC000_0005),
            session_start: SystemTime::now(),
            was_intentional_cleanup: false,
            safe_mode: false,
            place_id: None,
            job_id: None,
            known_log_path: None,
        };
        let captured = CrashReportManager::capture_if_crashed_in(
            &ctx,
            &cfg,
            &logs_dir,
            &reports_dir,
            false,
        )
        .expect("0s 0xC0000005 Studio crash must be captured");
        assert!(
            captured
                .probable_cause
                .contains("Corrupted or incomplete Roblox/Studio installation"),
            "End-to-end capture must diagnose corrupted install, got: {}",
            captured.probable_cause
        );
        assert!(!captured.probable_cause.contains("Vulkan"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_vulkan_swapchain_zero_false_positive_and_real_crash_hint() {
        // 1. VK_ERROR_OUT_OF_DATE_KHR and VK_ERROR_SURFACE_LOST_KHR on clean exit (0) with no dump -> NOT a crash
        let swapchain_log = "2026-12-29T01:00:00Z,5.0,1a,6,Error [FLog::Graphics] vkAcquireNextImageKHR returned VK_ERROR_OUT_OF_DATE_KHR\n\
                             2026-12-29T01:00:01Z,6.0,1a,6,Error [FLog::Graphics] VK_ERROR_SURFACE_LOST_KHR recreating swapchain\n";
        assert!(
            detect_log_crash_signature(swapchain_log).is_none(),
            "Recoverable Vulkan swapchain states must not trigger standalone crash signature"
        );
        let (highlights, tail) = extract_error_highlights_and_tail(swapchain_log);
        let benign = classify_exit_and_log_with_evidence(
            Some(0),
            None,
            &[],
            false,
            Some(300),
            "Vulkan",
            &[],
            &highlights,
            &tail,
            true,
        );
        assert!(!benign.is_crash);

        // 2. Real crash (0xC0000005) WITH VK_ERROR_OUT_OF_DATE_KHR in log -> IS a crash + Vulkan hint
        let real_crash = classify_exit_and_log_with_evidence(
            Some(0xC000_0005),
            None,
            &[],
            false,
            Some(120),
            "Direct3D11",
            &[],
            &highlights,
            &tail,
            true,
        );
        assert!(real_crash.is_crash);
        assert!(
            real_crash.probable_cause.contains("Vulkan"),
            "Real crash with VK_ERROR_OUT_OF_DATE_KHR must include Vulkan hint, got: {}",
            real_crash.probable_cause
        );
        assert!(real_crash.probable_cause.contains("Direct3D 11"));
    }

    #[test]
    fn test_noisy_channels_error_280_benign_oom_and_recovered_hang_zero_false_positives() {
        let noisy_log = "2026-12-29T01:00:00Z,1.0,1a,6,Info [FLog::CreatorOutput] 0xC0000005 Access Violation\n\
                         2026-12-29T01:00:01Z,2.0,1a,6,Info [FLog::StudioOutput] Roblox has crashed\n\
                         2026-12-29T01:00:02Z,3.0,1a,6,Info [FLog::LuaApp] DXGI_ERROR_DEVICE_REMOVED\n\
                         2026-12-29T01:00:03Z,4.0,1a,6,Info [FLog::ScriptContext] unhandled exception\n\
                         2026-12-29T01:00:04Z,5.0,1a,6,Warning [FLog::Warning] VK_ERROR_DEVICE_LOST\n\
                         2026-12-29T01:00:05Z,6.0,1a,6,Error [FLog::Http] fatal error occurred 0xC0000005\n\
                         2026-12-29T01:00:06Z,7.0,1a,6,Info [FLog::Network] Disconnection Notification. Reason: 280 (Error 280)\n\
                         2026-12-29T01:00:07Z,8.0,1a,6,Info [FLog::Graphics] out of memory pressure detected, trimming mip cache\n\
                         2026-12-29T01:00:08Z,9.0,1a,6,Info [FLog::Graphics] out of memory budget warning\n\
                         2026-12-29T01:00:09Z,10.0,1a,6,Info [FLog::CrashReportLog] added file: 0.749_last.log\n";
        assert!(
            detect_log_crash_signature(noisy_log).is_none(),
            "Noisy channels, Error 280, memory pressure/budget, and CrashReportLog added file must not false-fire"
        );

        // Real OOM and real Crashpad log lines DO match
        assert!(detect_log_crash_signature(
            "2026-12-29T01:00:10Z,11.0,1a,6,Error [FLog::Graphics] Fatal out of memory allocation failed\n"
        )
        .is_some());
        assert!(detect_log_crash_signature(
            "2026-12-29T01:00:11Z,12.0,1a,6,Error [FLog::CrashReportLog] Uploading minidump report\n"
        )
        .is_some());

        // "hanging past timeout" on clean exit (0) without dump -> recovered freeze -> NOT a crash
        let hang_sig = detect_log_crash_signature(
            "2026-12-29T01:00:12Z,13.0,1a,6,Error [FLog::Engine] Main thread hanging past timeout\n",
        );
        assert_eq!(
            hang_sig.as_deref(),
            Some("Client Hang Past Timeout (Process Freeze)")
        );
        let recovered = classify_exit_and_log(
            Some(0),
            hang_sig.as_deref(),
            &[],
            false,
            Some(200),
            "Direct3D11",
            &[],
        );
        assert!(!recovered.is_crash, "Recovered hang with exit code 0 and no dump must not file crash");

        // Same hang signature with non-zero exit (1) or None -> IS a crash with hang/deadlock hint
        let real_hang = classify_exit_and_log(
            Some(1),
            hang_sig.as_deref(),
            &[],
            false,
            Some(200),
            "Direct3D11",
            &[],
        );
        assert!(real_hang.is_crash);
        assert!(real_hang.probable_cause.contains("freeze") || real_hang.probable_cause.contains("deadlock"));
    }

    #[test]
    fn test_expanded_benign_and_crash_exit_codes_with_actionable_causes() {
        // Explicit benign termination codes
        for benign_code in [0xFFFF_FFFF, 0x8007_04C7, 0xC000_010A, 0x4001_0005, 0x4001_0008] {
            let (_, _, is_crash) = decode_windows_exit_code(benign_code);
            assert!(
                !is_crash,
                "Benign exit code 0x{:08X} must not be classified as a crash",
                benign_code
            );
        }

        // Expanded deterministic crash codes + actionable probable causes
        let crt_abort = classify_exit_and_log(Some(3), None, &[], false, Some(60), "Direct3D11", &[]);
        assert!(crt_abort.is_crash);
        assert!(crt_abort.exit_code_name.contains("SIGABRT"));
        assert!(crt_abort.probable_cause.contains("abort"));

        let entrypoint = classify_exit_and_log(
            Some(0xC000_0139),
            None,
            &[],
            false,
            Some(2),
            "Direct3D11",
            &[],
        );
        assert!(entrypoint.is_crash);
        assert!(entrypoint.exit_code_name.contains("ENTRYPOINT_NOT_FOUND"));
        assert!(entrypoint.probable_cause.contains("DLL"));

        let assert_fail = classify_exit_and_log(
            Some(0xC000_0420),
            None,
            &[],
            false,
            Some(60),
            "Direct3D11",
            &[],
        );
        assert!(assert_fail.is_crash);
        assert!(assert_fail.exit_code_name.contains("ASSERTION_FAILURE"));
        assert!(assert_fail.probable_cause.contains("assertion"));

        let priv_instr = classify_exit_and_log(
            Some(0xC000_0096),
            None,
            &[],
            false,
            Some(60),
            "Direct3D11",
            &[],
        );
        assert!(priv_instr.is_crash);
        assert!(priv_instr.exit_code_name.contains("PRIVILEGED_INSTRUCTION"));
        assert!(priv_instr.probable_cause.contains("CPU instruction"));

        let wer_hang = classify_exit_and_log(
            Some(0xCFFF_FFFF),
            None,
            &[],
            false,
            Some(120),
            "Direct3D11",
            &[],
        );
        assert!(wer_hang.is_crash);
        assert!(wer_hang.exit_code_name.contains("WER Hung"));
        assert!(wer_hang.probable_cause.contains("freeze") || wer_hang.probable_cause.contains("deadlock"));

        let stack_ovf = classify_exit_and_log(
            Some(0xC000_00FD),
            None,
            &[],
            false,
            Some(60),
            "Direct3D11",
            &[],
        );
        assert!(stack_ovf.is_crash);
        assert!(stack_ovf.probable_cause.contains("Stack overflow"));

        let in_page = classify_exit_and_log(
            Some(0xC000_0006),
            None,
            &[],
            false,
            Some(60),
            "Direct3D11",
            &[],
        );
        assert!(in_page.is_crash);
        assert!(in_page.probable_cause.contains("STATUS_IN_PAGE_ERROR"));

        // Verify remaining expanded crash codes decode with is_crash == true
        for code in [
            0x0000_023E,
            0x0000_042B,
            0xC000_008E,
            0xC000_0090,
            0xC000_0095,
            0xC000_008C,
            0xC000_0138,
            0xC000_007B,
            0xC000_0602,
            0xC000_0008,
            0xC000_0025,
            0xC000_0194,
            0x8000_0002,
        ] {
            let (_, _, is_crash) = decode_windows_exit_code(code);
            assert!(is_crash, "Expected exit code 0x{:08X} to be a crash", code);
        }
    }

    #[test]
    fn test_cross_process_uuid_dump_isolation_and_already_claimed_dedup() {
        let base = std::env::temp_dir().join(format!(
            "test_crash_dump_isolation_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let logs_dir = base.join("logs");
        let crashes_reports = logs_dir.join("crashes").join("reports");
        let wer_dir = base.join("wer_dumps");
        let reports_dir = base.join("reports");
        fs::create_dir_all(&crashes_reports).unwrap();
        fs::create_dir_all(&wer_dir).unwrap();
        fs::create_dir_all(&reports_dir).unwrap();

        // Build UTF-16LE payloads inside UUID .dmp files
        let studio_utf16: Vec<u8> = "C:\\Roblox\\RobloxStudioBeta.exe"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        let player_utf16: Vec<u8> = "C:\\Roblox\\RobloxPlayerBeta.exe"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();

        fs::write(crashes_reports.join("11111111-aaaa-bbbb-cccc-000000000001.dmp"), &studio_utf16)
            .unwrap();
        fs::write(crashes_reports.join("22222222-aaaa-bbbb-cccc-000000000002.dmp"), &player_utf16)
            .unwrap();

        // WER dumps with exact PID matching
        fs::write(wer_dir.join("RobloxPlayerBeta.exe.4444.dmp"), b"MDMP").unwrap();
        fs::write(wer_dir.join("RobloxPlayerBeta.exe.5555.dmp"), b"MDMP").unwrap();
        fs::write(wer_dir.join("RobloxStudioBeta.exe.4444.dmp"), b"MDMP").unwrap();

        let min_time = SystemTime::now() - Duration::from_secs(30);

        // Player (PID 4444) must skip Studio UUID dump & wrong-PID/Studio WER dumps
        let player_dumps = find_recent_crash_dumps_with_options(
            &logs_dir,
            Some(&wer_dir),
            CrashTarget::RobloxPlayer,
            4444,
            min_time,
            Some(&reports_dir),
        );
        assert!(player_dumps
            .iter()
            .any(|d| d.contains("22222222-aaaa-bbbb-cccc-000000000002.dmp")));
        assert!(player_dumps
            .iter()
            .any(|d| d.contains("RobloxPlayerBeta.exe.4444.dmp")));
        assert!(!player_dumps
            .iter()
            .any(|d| d.contains("11111111-aaaa-bbbb-cccc-000000000001.dmp")));
        assert!(!player_dumps
            .iter()
            .any(|d| d.contains("RobloxPlayerBeta.exe.5555.dmp")));
        assert!(!player_dumps
            .iter()
            .any(|d| d.contains("RobloxStudioBeta.exe.4444.dmp")));

        // Studio must skip Player UUID dump
        let studio_dumps = find_recent_crash_dumps_with_options(
            &logs_dir,
            Some(&wer_dir),
            CrashTarget::RobloxStudio,
            4444,
            min_time,
            Some(&reports_dir),
        );
        assert!(studio_dumps
            .iter()
            .any(|d| d.contains("11111111-aaaa-bbbb-cccc-000000000001.dmp")));
        assert!(!studio_dumps
            .iter()
            .any(|d| d.contains("22222222-aaaa-bbbb-cccc-000000000002.dmp")));

        // Already-claimed dump deduplication across two reports: first capture claims the Player UUID dump;
        // a second clean-exit capture must NOT claim the exact same UUID dump again!
        let cfg = AppConfig::default();
        let ctx1 = CrashCaptureContext {
            target: CrashTarget::RobloxPlayer,
            pid: 7001,
            exit_code: Some(0),
            session_start: min_time,
            was_intentional_cleanup: false,
            safe_mode: false,
            place_id: None,
            job_id: None,
            known_log_path: None,
        };
        let first = CrashReportManager::capture_if_crashed_in(
            &ctx1,
            &cfg,
            &logs_dir,
            &reports_dir,
            false,
        )
        .expect("First process should claim unclaimed Player UUID dump");
        assert!(first
            .crash_dumps_detected
            .iter()
            .any(|d| d.contains("22222222-aaaa-bbbb-cccc-000000000002.dmp")));

        let ctx2 = CrashCaptureContext {
            target: CrashTarget::RobloxPlayer,
            pid: 7002,
            exit_code: Some(0),
            session_start: min_time,
            was_intentional_cleanup: false,
            safe_mode: false,
            place_id: None,
            job_id: None,
            known_log_path: None,
        };
        let second = CrashReportManager::capture_if_crashed_in(
            &ctx2,
            &cfg,
            &logs_dir,
            &reports_dir,
            false,
        );
        assert!(
            second.is_none(),
            "Second clean-exit process must NOT re-claim already-recorded UUID dump"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_known_log_path_auto_send_eligibility_and_fast_pow_parity() {
        use sha2::{Digest, Sha256};

        let base = std::env::temp_dir().join(format!(
            "test_crash_known_log_and_pow_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let logs_dir = base.join("logs");
        let reports_dir = base.join("reports");
        fs::create_dir_all(&logs_dir).unwrap();
        fs::create_dir_all(&reports_dir).unwrap();

        // Create two Player logs; the newer one is clean, the pinned known_log_path has the real crash!
        let exact_log = logs_dir.join("0.749_20261229_Player_EXACT_last.log");
        fs::write(
            &exact_log,
            "2026-12-29T05:00:00Z,1.0,1a,6,Error [FLog::Graphics] VK_ERROR_DEVICE_LOST fatal\n",
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(
            logs_dir.join("0.749_20261229_Player_OTHER_last.log"),
            "2026-12-29T05:00:05Z,1.0,2b,6,Info [FLog::Output] Normal session\n",
        )
        .unwrap();

        let cfg = AppConfig::default();
        let ctx = CrashCaptureContext {
            target: CrashTarget::RobloxPlayer,
            pid: 8888,
            exit_code: Some(0),
            session_start: SystemTime::now() - Duration::from_secs(10),
            was_intentional_cleanup: false,
            safe_mode: false,
            place_id: None,
            job_id: None,
            known_log_path: Some(exact_log.clone()),
        };

        let auto_rep = CrashReportManager::capture_if_crashed_in(
            &ctx,
            &cfg,
            &logs_dir,
            &reports_dir,
            false,
        )
        .expect("known_log_path with VK_ERROR_DEVICE_LOST must capture crash");
        assert_eq!(
            auto_rep.log_file_name.as_deref(),
            Some("0.749_20261229_Player_EXACT_last.log")
        );
        assert!(
            auto_rep.auto_send_eligible,
            "Automatic crash captures must set auto_send_eligible = true"
        );

        let manual_rep = CrashReportManager::capture_manual_snapshot_in(
            CrashTarget::RobloxPlayer,
            &cfg,
            &logs_dir,
            &reports_dir,
        )
        .expect("Manual snapshot must succeed");
        assert!(
            !manual_rep.auto_send_eligible,
            "Manual snapshots must set auto_send_eligible = false"
        );

        // Pre-hashed fast PoW solver parity across byte-aligned and non-byte-aligned bit difficulties
        let cid = "fedcba9876543210fedcba9876543210";
        for bits in [1u32, 4, 7, 8, 9, 12, 13] {
            let nonce = solve_pow_challenge(cid, bits).expect("PoW must solve");
            let digest = Sha256::digest(format!("{}:{}", cid, nonce).as_bytes());
            assert!(
                count_leading_zero_bits(&digest) >= bits,
                "Solved nonce '{}' for {} bits did not satisfy Sha256 zero-bit check",
                nonce,
                bits
            );
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_flush_pending_auto_sends_backoff_wave_cap_legacy_skip_and_429_stop() {
        use std::io::{Read, Write};
        use std::net::{Shutdown, TcpListener};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        fn spawn_mock_inbox(
            max_requests: usize,
            return_429: bool,
        ) -> (String, Arc<AtomicUsize>, std::thread::JoinHandle<()>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let req_count = Arc::new(AtomicUsize::new(0));
            let req_count_bg = Arc::clone(&req_count);
            let handle = std::thread::spawn(move || {
                let mut seq = 0usize;
                for _ in 0..max_requests {
                    let Ok((mut stream, _)) = listener.accept() else {
                        break;
                    };
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                    let mut raw = Vec::with_capacity(2048);
                    let mut buf = [0u8; 1024];
                    let mut header_end: Option<usize> = None;
                    let mut content_len: usize = 0;
                    loop {
                        match stream.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                raw.extend_from_slice(&buf[..n]);
                                if header_end.is_none() {
                                    if let Some(pos) =
                                        raw.windows(4).position(|w| w == b"\r\n\r\n")
                                    {
                                        let end = pos + 4;
                                        header_end = Some(end);
                                        let hdrs = String::from_utf8_lossy(&raw[..end]);
                                        for line in hdrs.lines() {
                                            if let Some((k, v)) = line.split_once(':') {
                                                if k.trim().eq_ignore_ascii_case("content-length") {
                                                    content_len = v.trim().parse().unwrap_or(0);
                                                }
                                            }
                                        }
                                    }
                                }
                                if let Some(end) = header_end {
                                    if raw.len() >= end + content_len {
                                        break;
                                    }
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    req_count_bg.fetch_add(1, Ordering::AcqRel);
                    let head =
                        String::from_utf8_lossy(&raw[..header_end.unwrap_or(raw.len())]);
                    let first_line = head.lines().next().unwrap_or("");
                    let (status, body) = if first_line.starts_with("GET /v1/challenge") {
                        if return_429 {
                            (
                                "429 Too Many Requests",
                                r#"{"ok":false,"error":"rate limited"}"#.to_string(),
                            )
                        } else {
                            (
                                "200 OK",
                                r#"{"ok":true,"challenge":{"challenge_id":"mockchal00112233","issued_at":1700000000,"expires_at":2000000000,"difficulty_bits":4,"sig":"mocksig"}}"#
                                    .to_string(),
                            )
                        }
                    } else if first_line.starts_with("POST /v1/report") {
                        seq += 1;
                        (
                            "200 OK",
                            format!(
                                r#"{{"ok":true,"report_id":"CR-MOCK-{}","fingerprint":"fp{}","deduplicated":false}}"#,
                                seq, seq
                            ),
                        )
                    } else {
                        (
                            "404 Not Found",
                            r#"{"ok":false,"error":"not found"}"#.to_string(),
                        )
                    };
                    let resp = format!(
                        "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        status,
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                    let _ = stream.shutdown(Shutdown::Write);
                }
            });
            (format!("http://{}", addr), req_count, handle)
        }

        // Verify backoff schedule values
        assert_eq!(auto_send_backoff_secs(0), 0);
        assert_eq!(auto_send_backoff_secs(1), 30);
        assert_eq!(auto_send_backoff_secs(2), 120);
        assert_eq!(auto_send_backoff_secs(3), 600);
        assert_eq!(auto_send_backoff_secs(4), 1800);
        assert_eq!(auto_send_backoff_secs(5), 7200);

        let base = std::env::temp_dir().join(format!(
            "test_crash_flush_autosend_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let reports_dir = base.join("reports");
        fs::create_dir_all(&reports_dir).unwrap();

        let now = Utc::now();
        let now_u = now_unix_secs();

        let make_rep = |id: &str, secs_ago: i64, eligible: bool, manual: bool, attempts: u32, last_try: Option<u64>| {
            let mut r = CrashReport::default();
            r.id = id.to_string();
            r.captured_at_utc = (now - chrono::Duration::seconds(secs_ago)).to_rfc3339();
            r.crash_reason = "STATUS_ACCESS_VIOLATION (0xC0000005)".to_string();
            r.auto_send_eligible = eligible;
            r.is_manual_snapshot = manual;
            r.upload_attempts = attempts;
            r.last_upload_attempt_unix = last_try;
            r
        };

        // 1. Historical pre-upgrade report (auto_send_eligible = false) -> MUST be skipped
        CrashReportManager::save_report_in(
            &reports_dir,
            &make_rep("20261229_010001_legacy", 10, false, false, 0, None),
        )
        .unwrap();
        // 2. Manual snapshot -> MUST be skipped
        CrashReportManager::save_report_in(
            &reports_dir,
            &make_rep("20261229_010002_manual", 10, false, true, 0, None),
        )
        .unwrap();
        // 3. Backoff not yet elapsed (attempt 2 requires 120s, last tried 20s ago) -> MUST be skipped
        CrashReportManager::save_report_in(
            &reports_dir,
            &make_rep("20261229_010003_backoff", 10, true, false, 2, Some(now_u.saturating_sub(20))),
        )
        .unwrap();
        // 4. Exhausted attempts (6) -> MUST be skipped
        CrashReportManager::save_report_in(
            &reports_dir,
            &make_rep("20261229_010004_exhausted", 10, true, false, 6, Some(now_u.saturating_sub(99_999))),
        )
        .unwrap();
        // 5. Too old (> 14 days) -> MUST be skipped
        CrashReportManager::save_report_in(
            &reports_dir,
            &make_rep("20261201_010005_expired", 20 * 86_400, true, false, 0, None),
        )
        .unwrap();
        // 6-8. Three eligible reports (newest first: ok_c, ok_b, ok_a) -> Wave 1 caps at 2!
        CrashReportManager::save_report_in(
            &reports_dir,
            &make_rep("20261229_010006_ok_a", 300, true, false, 1, Some(now_u.saturating_sub(60))),
        )
        .unwrap();
        CrashReportManager::save_report_in(
            &reports_dir,
            &make_rep("20261229_010007_ok_b", 60, true, false, 0, None),
        )
        .unwrap();
        CrashReportManager::save_report_in(
            &reports_dir,
            &make_rep("20261229_010008_ok_c", 5, true, false, 0, None),
        )
        .unwrap();

        let mut cfg = AppConfig::default();
        cfg.enable_crash_reports = true;
        cfg.auto_send_crash_reports = true;

        // Disabled auto_send returns 0 without touching server
        cfg.auto_send_crash_reports = false;
        assert_eq!(
            CrashReportManager::flush_pending_auto_sends_in(&reports_dir, &cfg, "http://127.0.0.1:1", false),
            0
        );
        cfg.auto_send_crash_reports = true;

        // Wave 1: uploads exactly 2 newest eligible reports (ok_c and ok_b)
        let (url1, count1, h1) = spawn_mock_inbox(4, false);
        let sent1 = CrashReportManager::flush_pending_auto_sends_in(&reports_dir, &cfg, &url1, false);
        h1.join().unwrap();
        assert_eq!(sent1, 2, "Wave must cap at 2 reports per flush");
        assert_eq!(count1.load(Ordering::Acquire), 4);

        let after_wave1 = CrashReportManager::list_reports_in(&reports_dir);
        let by_id = |id: &str| after_wave1.iter().find(|r| r.id == id).unwrap().clone();
        assert!(by_id("20261229_010008_ok_c").uploaded_report_id.is_some());
        assert!(by_id("20261229_010007_ok_b").uploaded_report_id.is_some());
        assert!(by_id("20261229_010006_ok_a").uploaded_report_id.is_none());
        assert!(by_id("20261229_010001_legacy").uploaded_report_id.is_none());
        assert!(by_id("20261229_010002_manual").uploaded_report_id.is_none());
        assert!(by_id("20261229_010003_backoff").uploaded_report_id.is_none());
        assert!(by_id("20261229_010004_exhausted").uploaded_report_id.is_none());
        assert!(by_id("20261201_010005_expired").uploaded_report_id.is_none());

        // Wave 2: uploads remaining ok_a (which had 1 prior attempt with elapsed 60s >= 30s backoff)
        let (url2, count2, h2) = spawn_mock_inbox(2, false);
        let sent2 = CrashReportManager::flush_pending_auto_sends_in(&reports_dir, &cfg, &url2, false);
        h2.join().unwrap();
        assert_eq!(sent2, 1);
        assert_eq!(count2.load(Ordering::Acquire), 2);
        let after_wave2 = CrashReportManager::list_reports_in(&reports_dir);
        let ok_a_done = after_wave2.iter().find(|r| r.id == "20261229_010006_ok_a").unwrap();
        assert!(ok_a_done.uploaded_report_id.is_some());
        assert_eq!(ok_a_done.upload_attempts, 2);
        assert!(ok_a_done.last_upload_error.is_none());

        // Wave 3: HTTP 429 stops wave immediately after 1st report without touching 2nd report
        CrashReportManager::save_report_in(
            &reports_dir,
            &make_rep("20261229_020001_rl_first", 2, true, false, 0, None),
        )
        .unwrap();
        CrashReportManager::save_report_in(
            &reports_dir,
            &make_rep("20261229_020000_rl_second", 3, true, false, 0, None),
        )
        .unwrap();
        let (url3, count3, h3) = spawn_mock_inbox(1, true);
        let sent3 = CrashReportManager::flush_pending_auto_sends_in(&reports_dir, &cfg, &url3, false);
        h3.join().unwrap();
        assert_eq!(sent3, 0);
        assert_eq!(count3.load(Ordering::Acquire), 1, "HTTP 429 must never retry or continue wave");
        let after_wave3 = CrashReportManager::list_reports_in(&reports_dir);
        let rl_first = after_wave3.iter().find(|r| r.id == "20261229_020001_rl_first").unwrap();
        let rl_second = after_wave3.iter().find(|r| r.id == "20261229_020000_rl_second").unwrap();
        assert_eq!(rl_first.upload_attempts, 1);
        assert!(rl_first.last_upload_attempt_unix.is_some());
        assert!(rl_first.last_upload_error.is_some());
        assert_eq!(rl_second.upload_attempts, 0, "Wave must stop immediately on HTTP 429");
        assert!(rl_second.last_upload_attempt_unix.is_none());

        let _ = fs::remove_dir_all(&base);
    }
}
