//! Automatic Local Crash Reports & Pre-Filled GitHub Issue Submission
//!
//! Captures privacy-redacted crash diagnostics whenever:
//! - Roblox Player (`RobloxPlayerBeta.exe`) crashes or emits fatal log/dump evidence,
//! - Roblox Studio (`RobloxStudioBeta.exe`) crashes or emits fatal log/dump evidence, or
//! - OxideStrap itself encounters an unexpected Rust panic.
//!
//! Safety & privacy invariants:
//! - 100% local on-disk storage (`%LocalAppData%\OxideStrap\crash_reports\`, capped at 25 files).
//! - Zero automatic network uploads; users explicitly review and click Submit on the
//!   pre-filled GitHub Issue (`AndrewPoke1232/oxidestrap/issues/new`) when they choose to share.
//! - Redacts Windows usernames (`C:\Users\<USER>\`), `.ROBLOSECURITY` cookies, auth tickets,
//!   bearer/session tokens, and Crashpad `sentry_key` values before saving or copying.
//! - Zero process injection or debugging hooks: reads `GetExitCodeProcess` only after exit,
//!   plus read-only scanning of Roblox's own logs and Crashpad `.dmp` metadata.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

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
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashSubmitReceipt {
    pub report_id: String,
    pub fingerprint: String,
    pub deduplicated: bool,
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

/// Solves a SHA-256 Proof-of-Work challenge (`SHA-256("<challenge_id>:<nonce>")` having
/// at least `difficulty_bits` leading zero bits). Bounded to `1..=22` bits and `8M` iterations
/// so an untrusted server can never hang the client CPU.
pub fn solve_pow_challenge(challenge_id: &str, difficulty_bits: u32) -> Option<String> {
    use sha2::{Digest, Sha256};

    if challenge_id.is_empty()
        || challenge_id.len() > 64
        || difficulty_bits == 0
        || difficulty_bits > MAX_ACCEPTED_POW_BITS
    {
        return None;
    }

    let mut buf = Vec::with_capacity(challenge_id.len() + 24);
    buf.extend_from_slice(challenge_id.as_bytes());
    buf.push(b':');
    let prefix_len = buf.len();

    for nonce in 0..MAX_POW_ITERATIONS {
        buf.truncate(prefix_len);
        use std::io::Write;
        let _ = write!(&mut buf, "{}", nonce);
        let digest = Sha256::digest(&buf);
        if count_leading_zero_bits(&digest) >= difficulty_bits {
            return Some(nonce.to_string());
        }
    }
    None
}

/// Compacts a cloned `CrashReport` so the serialized `{ challenge, nonce, report }` envelope
/// strictly fits within the Cloudflare Worker's 64 KB cap without dropping root-cause metadata.
pub fn build_compact_upload_report(report: &CrashReport) -> CrashReport {
    let mut r = report.clone();
    // Re-redact defensively before any network transmission
    r.crash_reason = sanitize_text(&r.crash_reason);
    r.probable_cause = sanitize_text(&r.probable_cause);
    r.hardware_summary = sanitize_text(&r.hardware_summary);
    r.error_highlights = r.error_highlights.iter().map(|s| sanitize_text(s)).collect();
    r.sanitized_log_tail = r.sanitized_log_tail.iter().map(|s| sanitize_text(s)).collect();
    r.panic_location = r.panic_location.as_deref().map(sanitize_text);
    r.panic_message = r.panic_message.as_deref().map(sanitize_text);
    r.panic_backtrace = r.panic_backtrace.as_deref().map(|s| {
        let clean = sanitize_text(s);
        clean.chars().take(5_500).collect()
    });

    if serde_json::to_vec(&r).map_or(0, |v| v.len()) <= MAX_INBOX_UPLOAD_BYTES {
        return r;
    }

    // Progressively trim log tail, then FastFlags, then highlights to guarantee <= 62 KB
    for max_tail in [40usize, 15, 0] {
        if r.sanitized_log_tail.len() > max_tail {
            let skip = r.sanitized_log_tail.len() - max_tail;
            r.sanitized_log_tail = r.sanitized_log_tail.split_off(skip);
        }
        if serde_json::to_vec(&r).map_or(0, |v| v.len()) <= MAX_INBOX_UPLOAD_BYTES {
            return r;
        }
    }
    if r.active_fastflags.len() > 40 {
        let trimmed: serde_json::Map<String, Value> =
            r.active_fastflags.into_iter().take(40).collect();
        r.active_fastflags_count = trimmed.len();
        r.active_fastflags = trimmed;
    }
    if r.error_highlights.len() > 15 {
        let skip = r.error_highlights.len() - 15;
        r.error_highlights = r.error_highlights.split_off(skip);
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
                out.push_str(&format!("  \"{}\": {}{}\n", k, v, comma));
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
        0xC000_0005 => (hex, "STATUS_ACCESS_VIOLATION", true),
        0xC000_00FD => (hex, "STATUS_STACK_OVERFLOW", true),
        0xC000_0409 => (hex, "STATUS_STACK_BUFFER_OVERRUN (Fail-Fast)", true),
        0xC000_001D => (hex, "STATUS_ILLEGAL_INSTRUCTION", true),
        0xC000_0374 => (hex, "STATUS_HEAP_CORRUPTION", true),
        0xC000_0094 => (hex, "STATUS_INTEGER_DIVIDE_BY_ZERO", true),
        0xC000_0006 => (hex, "STATUS_IN_PAGE_ERROR", true),
        0xC000_0017 => (hex, "STATUS_NO_MEMORY", true),
        0xC000_0135 => (hex, "STATUS_DLL_NOT_FOUND", true),
        0xC000_0142 => (hex, "STATUS_DLL_INIT_FAILED", true),
        0x8000_0003 => (hex, "STATUS_BREAKPOINT (Assertion/Trap)", true),
        0xE06D_7363 => (hex, "MSVC C++ Unhandled Exception", true),
        0xE043_4352 => (hex, "CLR Unhandled Exception", true),
        c if c >= 0x8000_0000 => (hex, "Abnormal Windows Exception / NTSTATUS", true),
        _ => (hex, "Non-Zero Exit Code", false),
    }
}

/// Scans log text (typically last 256 KB of the session log) for fatal Roblox / GPU / anti-cheat crash signatures.
pub fn detect_log_crash_signature(log_text: &str) -> Option<String> {
    let lower = log_text.to_ascii_lowercase();
    if lower.contains("0xc0000005") || lower.contains("access violation") {
        return Some("Access Violation (0xC0000005) in engine or graphics driver".to_string());
    }
    if lower.contains("0xc000001d") || lower.contains("illegal instruction") {
        return Some("Illegal Instruction (0xC000001D) - unsupported CPU instruction".to_string());
    }
    if lower.contains("dxgi_error_device_removed") || lower.contains("dxgi_error_device_reset") {
        return Some("Direct3D GPU Device Reset (DXGI_ERROR_DEVICE_REMOVED / RESET)".to_string());
    }
    if lower.contains("vk_error_device_lost") {
        return Some("Vulkan GPU Device Lost (VK_ERROR_DEVICE_LOST)".to_string());
    }
    if lower.contains("vk_error_out_of_date_khr") || lower.contains("vk_error_surface_lost_khr") {
        return Some("Vulkan Swapchain Desync (VK_ERROR_OUT_OF_DATE_KHR)".to_string());
    }
    if (lower.contains("byfron") || lower.contains("hyperion"))
        && (lower.contains("violation")
            || lower.contains("tamper")
            || lower.contains("security error"))
    {
        return Some("Anti-Cheat Security Violation (Byfron/Hyperion)".to_string());
    }
    if lower.contains("failed to initialize crash reporter") || lower.contains("invaid_handler_path") {
        return Some("Startup Crash Reporter Initialization Failure".to_string());
    }
    if lower.contains("std::bad_alloc") || lower.contains("out of memory") {
        return Some("Out of Memory (std::bad_alloc)".to_string());
    }
    if lower.contains("hanging past timeout") {
        return Some("Client Hang Past Timeout (Process Freeze)".to_string());
    }
    if lower.contains("roblox has crashed")
        || lower.contains("fatal error occurred")
        || lower.contains("unhandled exception")
    {
        return Some("Fatal Engine Crash / Unhandled Exception".to_string());
    }
    if lower.contains("error 280")
        || (lower.contains("disconnection notification") && lower.contains("reason: 280"))
    {
        return Some("Roblox Version Mismatch (Error 280)".to_string());
    }
    None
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
    let (exit_code_hex, exit_code_name, exit_is_crash) = match exit_code {
        Some(c) => {
            let (h, n, crash) = decode_windows_exit_code(c);
            (h, n.to_string(), crash)
        }
        None => ("N/A".to_string(), "Unknown".to_string(), false),
    };

    let has_dump = !crash_dumps.is_empty();
    let is_crash = if was_intentional_cleanup {
        // Intentional cleanup after user closed the window should only file a report if
        // Roblox itself emitted an explicit crash log signature or a new minidump.
        log_signature.is_some() || has_dump
    } else {
        exit_is_crash || log_signature.is_some() || has_dump
    };

    let crash_reason = if let Some(sig) = log_signature {
        sig.to_string()
    } else if exit_is_crash {
        format!("{} ({})", exit_code_name, exit_code_hex)
    } else if has_dump {
        format!("Crash Minidump Generated ({})", crash_dumps[0])
    } else {
        "Normal Exit".to_string()
    };

    let probable_cause = if !is_crash {
        "Session ended normally.".to_string()
    } else if !crash_doctor_issues.is_empty() {
        format!(
            "FastFlag conflict detected by Crash Doctor ({}). Try Auto-Repair or Safe Mode.",
            crash_doctor_issues[0]
        )
    } else if crash_reason.to_ascii_lowercase().contains("vulkan")
        || (rendering_api.eq_ignore_ascii_case("Vulkan") && exit_code == Some(0xC000_0005))
    {
        "Graphics backend instability under Vulkan; test switching Rendering API to Direct3D 11."
            .to_string()
    } else if crash_reason.to_ascii_lowercase().contains("dxgi_error") {
        "GPU driver reset (TDR) or unstable GPU overclock/driver; check GPU driver version."
            .to_string()
    } else if session_duration_secs.map_or(false, |s| s <= 10) {
        "Immediate startup crash (<10s) - check custom FastFlags, mods, or try Launch in Safe Mode."
            .to_string()
    } else if exit_code == Some(0xC000_0005) {
        "Invalid memory access inside Roblox or a graphics/overlay driver (try disabling third-party overlays or testing Safe Mode)."
            .to_string()
    } else if exit_code == Some(0xC000_0409) || exit_code == Some(0xC000_0374) {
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

/// Redacts Windows usernames (`C:\Users\<name>\`), auth cookies, tickets, bearer/session tokens,
/// and Crashpad `sentry_key` tokens so reports are safe to save locally or post on GitHub Issues.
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
    redact_sensitive_tokens(&out)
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
            // Consume username segment up to next slash, whitespace, quote, or punctuation delimiter
            let start = i;
            while i < len {
                let b = bytes[i];
                if b == b'\\'
                    || b == b'/'
                    || b == b' '
                    || b == b'\t'
                    || b == b'\n'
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

fn redact_sensitive_tokens(input: &str) -> String {
    const LOWER_MARKERS: [&str; 12] = [
        ".roblosecurity=",
        ".roblosecurity:",
        "authenticationticket=",
        "authenticationticket\":",
        "authticket=",
        "authticket:",
        "sentry_key=",
        "access_token=",
        "session_token=",
        "rbx_ticket=",
        "cookie:",
        "authorization:",
    ];

    let mut current = input.to_string();
    let mut lower = current.to_ascii_lowercase();
    for lower_marker in LOWER_MARKERS {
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
                while skip < ab.len() && ab[skip] != b'"' && ab[skip] != b'\n' {
                    skip += 1;
                }
                if skip < ab.len() && ab[skip] == b'"' {
                    skip += 1;
                }
            } else {
                while skip < ab.len() {
                    let c = ab[skip];
                    if c == b' '
                        || c == b'\t'
                        || c == b'\n'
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
    &encoded[..end]
}

fn read_tail_utf8_lossy(path: &Path, max_bytes: u64) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len > max_bytes {
        let _ = file.seek(SeekFrom::End(-(max_bytes as i64)));
    }
    let mut buf = Vec::with_capacity(len.min(max_bytes) as usize);
    file.take(max_bytes).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    // Drop partial first line if we seeked into the middle of the file
    if len > max_bytes {
        if let Some(nl) = text.find('\n') {
            return Some(text[nl + 1..].to_string());
        }
    }
    Some(text)
}

fn find_matching_session_log(
    logs_dir: &Path,
    target: CrashTarget,
    min_mtime: Option<SystemTime>,
) -> Option<PathBuf> {
    if !logs_dir.is_dir() {
        return None;
    }
    let target_token = match target {
        CrashTarget::RobloxPlayer => "_player_",
        CrashTarget::RobloxStudio => "_studio_",
        CrashTarget::OxideStrap => return None,
    };

    let mut best: Option<(SystemTime, PathBuf)> = None;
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
            if best.as_ref().map_or(true, |(b_t, _)| mtime > *b_t) {
                best = Some((mtime, path));
            }
        }
    }
    best.map(|(_, p)| p)
}

fn find_recent_crash_dumps(logs_dir: &Path, min_mtime: SystemTime) -> Vec<String> {
    let candidate_dirs = [
        logs_dir.join("crashes").join("reports"),
        logs_dir.join("crashes").join("completed"),
        logs_dir.join("archive"),
        logs_dir.to_path_buf(),
    ];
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
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                if mtime < min_mtime {
                    continue;
                }
                let fname = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("dump.dmp");
                let kb = (meta.len() + 1023) / 1024;
                let label = format!("{} ({} KB)", fname, kb);
                if !found.iter().any(|(_, existing)| existing == &label) {
                    found.push((mtime, label));
                }
            }
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().take(5).map(|(_, l)| l).collect()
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
            || lower.contains("dxgi_error")
            || lower.contains("vk_error")
            || lower.contains("access violation")
            || lower.contains("hanging past timeout")
            || lower.contains("assert")
            || lower.contains("out of memory")
            || lower.contains("bad_alloc")
            || lower.contains("error 280");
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
        let cfg = AppConfig::load();
        if !cfg.enable_crash_reports {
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
        let id = format!(
            "{}_OxideStrap_pid{}",
            now.format("%Y%m%d_%H%M%S"),
            pid
        );

        let report = CrashReport {
            id: id.clone(),
            captured_at_utc: now.to_rfc3339(),
            target: CrashTarget::OxideStrap,
            pid,
            session_duration_secs: None,
            exit_code: None,
            exit_code_hex: "PANIC".to_string(),
            exit_code_name: "OxideStrap Rust Panic".to_string(),
            crash_reason: sanitize_text(&msg),
            probable_cause: "OxideStrap encountered an internal panic. Please click 'Report Crash on GitHub' so we can fix it."
                .to_string(),
            is_manual_snapshot: false,
            safe_mode: false,
            oxidestrap_version: env!("CARGO_PKG_VERSION").to_string(),
            roblox_version: None,
            place_id: None,
            job_id: None,
            os_version: os_summary_line(),
            hardware_summary: SmartFpsOptimizer::detect_hardware_specs().hardware_summary_line(),
            cpu_pinning_strategy: detect_cpu_topology().strategy.summary_label(),
            vendor_gpu_sdks: vendor_sdk_summary(),
            rendering_api: format!("{:?}", cfg.rendering_api),
            target_fps: cfg.target_fps,
            active_network_boost: cfg.active_network_boost.clone(),
            runtime_flags_summary: runtime_summary_for_config(&cfg),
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
        };

        if Self::save_report_in(&Paths::crash_reports_dir(), &report).is_ok() {
            let mut state = AppState::load_raw();
            state.last_unread_crash_report_id = Some(id);
            let _ = state.save();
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
            .checked_sub(Duration::from_secs(15))
            .unwrap_or(ctx.session_start);
        let min_dump_time = ctx
            .session_start
            .checked_sub(Duration::from_secs(5))
            .unwrap_or(ctx.session_start);

        let matched_log = find_matching_session_log(logs_dir, ctx.target, Some(min_log_time));
        let raw_log_tail = matched_log
            .as_deref()
            .and_then(|p| read_tail_utf8_lossy(p, MAX_LOG_TAIL_READ_BYTES));
        let log_sig = raw_log_tail
            .as_deref()
            .and_then(detect_log_crash_signature);
        let dumps = find_recent_crash_dumps(logs_dir, min_dump_time);

        let duration_secs = ctx.session_start.elapsed().ok().map(|d| d.as_secs());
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

        let (active_flags, cd_issues) = load_active_fastflags_for_target(ctx.target, config);
        let cls = if cd_issues.is_empty() {
            initial_cls
        } else {
            classify_exit_and_log(
                ctx.exit_code,
                log_sig.as_deref(),
                &dumps,
                ctx.was_intentional_cleanup,
                duration_secs,
                &rendering_str,
                &cd_issues,
            )
        };

        let (error_highlights, sanitized_log_tail) = raw_log_tail
            .as_deref()
            .map(extract_error_highlights_and_tail)
            .unwrap_or_default();

        let roblox_version = match ctx.target {
            CrashTarget::RobloxPlayer => RobloxUpdater::resolve_player_version_for_launch(config)
                .map(|(v, _)| v),
            CrashTarget::RobloxStudio => RobloxUpdater::find_local_studio().map(|s| s.version_name),
            CrashTarget::OxideStrap => None,
        };

        let now = Utc::now();
        let id = format!(
            "{}_{}_pid{}",
            now.format("%Y%m%d_%H%M%S"),
            ctx.target.file_slug(),
            ctx.pid
        );
        let report = CrashReport {
            id: id.clone(),
            captured_at_utc: now.to_rfc3339(),
            target: ctx.target,
            pid: ctx.pid,
            session_duration_secs: duration_secs,
            exit_code: ctx.exit_code,
            exit_code_hex: cls.exit_code_hex,
            exit_code_name: cls.exit_code_name,
            crash_reason: cls.crash_reason,
            probable_cause: cls.probable_cause,
            is_manual_snapshot: false,
            safe_mode: ctx.safe_mode,
            oxidestrap_version: env!("CARGO_PKG_VERSION").to_string(),
            roblox_version,
            place_id: ctx.place_id,
            job_id: ctx.job_id.clone(),
            os_version: os_summary_line(),
            hardware_summary: SmartFpsOptimizer::detect_hardware_specs().hardware_summary_line(),
            cpu_pinning_strategy: detect_cpu_topology().strategy.summary_label(),
            vendor_gpu_sdks: vendor_sdk_summary(),
            rendering_api: rendering_str,
            target_fps: config.target_fps,
            active_network_boost: config.active_network_boost.clone(),
            runtime_flags_summary: runtime_summary_for_config(config),
            active_fastflags_count: active_flags.len(),
            active_fastflags: active_flags,
            crash_doctor_issues: cd_issues,
            log_file_name: matched_log
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string())),
            crash_dumps_detected: dumps,
            error_highlights,
            sanitized_log_tail,
            panic_location: None,
            panic_message: None,
            panic_backtrace: None,
            uploaded_report_id: None,
            uploaded_at_utc: None,
        };

        if Self::save_report_in(reports_dir, &report).is_ok() {
            if mark_unread_in_state {
                let mut state = AppState::load_raw();
                state.last_unread_crash_report_id = Some(id);
                let _ = state.save();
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
        let matched_log = find_matching_session_log(logs_dir, target, None);
        let raw_log_tail = matched_log
            .as_deref()
            .and_then(|p| read_tail_utf8_lossy(p, MAX_LOG_TAIL_READ_BYTES));
        let log_sig = raw_log_tail
            .as_deref()
            .and_then(detect_log_crash_signature);
        let recent_window = SystemTime::now()
            .checked_sub(Duration::from_secs(3600))
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let dumps = find_recent_crash_dumps(logs_dir, recent_window);
        let (error_highlights, sanitized_log_tail) = raw_log_tail
            .as_deref()
            .map(extract_error_highlights_and_tail)
            .unwrap_or_default();
        let (active_flags, cd_issues) = load_active_fastflags_for_target(target, config);
        let roblox_version = match target {
            CrashTarget::RobloxPlayer => RobloxUpdater::resolve_player_version_for_launch(config)
                .map(|(v, _)| v),
            CrashTarget::RobloxStudio => RobloxUpdater::find_local_studio().map(|s| s.version_name),
            CrashTarget::OxideStrap => None,
        };

        let now = Utc::now();
        let id = format!(
            "{}_{}_manual",
            now.format("%Y%m%d_%H%M%S"),
            target.file_slug()
        );
        let crash_reason = log_sig
            .clone()
            .unwrap_or_else(|| "Manual Diagnostic Snapshot".to_string());
        let probable_cause = if log_sig.is_some() {
            "Recent log contains a crash signature; inspect Key Error Lines and Crash Doctor warnings."
                .to_string()
        } else if !cd_issues.is_empty() {
            format!("Crash Doctor flagged configuration issue: {}", cd_issues[0])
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
            crash_reason,
            probable_cause,
            is_manual_snapshot: true,
            safe_mode: false,
            oxidestrap_version: env!("CARGO_PKG_VERSION").to_string(),
            roblox_version,
            place_id: None,
            job_id: None,
            os_version: os_summary_line(),
            hardware_summary: SmartFpsOptimizer::detect_hardware_specs().hardware_summary_line(),
            cpu_pinning_strategy: detect_cpu_topology().strategy.summary_label(),
            vendor_gpu_sdks: vendor_sdk_summary(),
            rendering_api: format!("{:?}", config.rendering_api),
            target_fps: config.target_fps,
            active_network_boost: config.active_network_boost.clone(),
            runtime_flags_summary: runtime_summary_for_config(config),
            active_fastflags_count: active_flags.len(),
            active_fastflags: active_flags,
            crash_doctor_issues: cd_issues,
            log_file_name: matched_log
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string())),
            crash_dumps_detected: dumps,
            error_highlights,
            sanitized_log_tail,
            panic_location: None,
            panic_message: None,
            panic_backtrace: None,
            uploaded_report_id: None,
            uploaded_at_utc: None,
        };

        Self::save_report_in(reports_dir, &report)
            .map_err(|e| format!("Failed to save crash report snapshot: {}", e))?;
        Ok(report)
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
        Self::submit_report_to_endpoint(CRASH_INBOX_BASE_URL, report, true)
    }

    fn create_inbox_agent() -> Result<ureq::Agent, String> {
        crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
    }

    fn submit_report_to_endpoint(
        base_url: &str,
        report: &mut CrashReport,
        persist_receipt_locally: bool,
    ) -> Result<CrashSubmitReceipt, String> {
        let base = base_url.trim_end_matches('/');
        let agent = Self::create_inbox_agent()
            .map_err(|e| format!("Could not initialize HTTPS client for Crash Inbox: {}", e))?;
        let ua = format!("OxideStrap/{}", env!("CARGO_PKG_VERSION"));

        // 1. Request short-lived IP-bound HMAC-signed PoW challenge
        let chal_url = format!("{}/v1/challenge", base);
        let chal_resp = match agent
            .get(&chal_url)
            .set("User-Agent", &ua)
            .timeout(Duration::from_secs(12))
            .call()
        {
            Ok(r) => r,
            Err(ureq::Error::Status(429, _)) => {
                return Err("Too many crash reports sent recently from this network. Please wait a few minutes and try again.".to_string());
            }
            Err(ureq::Error::Status(code, resp)) => {
                let detail = resp.into_string().unwrap_or_default();
                return Err(format!("Crash inbox rejected challenge request (HTTP {}): {}", code, detail));
            }
            Err(e) => {
                return Err(format!("Could not reach OxideStrap Crash Inbox: {}", e));
            }
        };
        let chal_data: InboxChallengeResponse = chal_resp
            .into_json()
            .map_err(|e| format!("Invalid challenge response from Crash Inbox: {}", e))?;
        if !chal_data.ok {
            return Err(chal_data
                .error
                .unwrap_or_else(|| "Crash Inbox declined challenge.".to_string()));
        }
        let challenge = chal_data
            .challenge
            .ok_or_else(|| "Crash Inbox returned an empty challenge.".to_string())?;

        // 2. Solve SHA-256 Proof-of-Work locally (~15-30ms for 16 bits in release Rust)
        let nonce = solve_pow_challenge(&challenge.challenge_id, challenge.difficulty_bits)
            .ok_or_else(|| {
                format!(
                    "Failed to solve anti-spam challenge ({} bits).",
                    challenge.difficulty_bits
                )
            })?;

        // 3. Compact & re-redact payload to strictly fit Worker 64 KB cap, then POST
        let compact_report = build_compact_upload_report(report);
        let envelope = serde_json::json!({
            "challenge": challenge,
            "nonce": nonce,
            "report": compact_report,
        });

        let post_url = format!("{}/v1/report", base);
        let post_resp = match agent
            .post(&post_url)
            .set("User-Agent", &ua)
            .set("Content-Type", "application/json")
            .timeout(Duration::from_secs(15))
            .send_json(envelope)
        {
            Ok(r) => r,
            Err(ureq::Error::Status(429, _)) => {
                return Err("Crash report rate limit reached (max 3 per 10 min / 10 per day per network).".to_string());
            }
            Err(ureq::Error::Status(code, resp)) => {
                let err_msg = resp
                    .into_json::<InboxSubmitResponse>()
                    .ok()
                    .and_then(|d| d.error)
                    .unwrap_or_else(|| format!("HTTP {}", code));
                return Err(format!("Crash Inbox rejected report ({}): {}", code, err_msg));
            }
            Err(e) => {
                return Err(format!("Failed sending crash report: {}", e));
            }
        };

        let submit_data: InboxSubmitResponse = post_resp
            .into_json()
            .map_err(|e| format!("Invalid response from Crash Inbox: {}", e))?;
        if !submit_data.ok {
            return Err(submit_data
                .error
                .unwrap_or_else(|| "Crash Inbox rejected report.".to_string()));
        }

        let server_id = submit_data
            .report_id
            .ok_or_else(|| "Crash Inbox response missing report_id.".to_string())?;
        let fingerprint = submit_data.fingerprint.unwrap_or_default();

        report.uploaded_report_id = Some(server_id.clone());
        report.uploaded_at_utc = Some(Utc::now().to_rfc3339());
        if persist_receipt_locally && !report.id.is_empty() {
            let _ = Self::save_report_in(&Paths::crash_reports_dir(), report);
        }

        Ok(CrashSubmitReceipt {
            report_id: server_id,
            fingerprint,
            deduplicated: submit_data.deduplicated,
        })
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
        if let Ok(entries) = fs::read_dir(reports_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .map_or(false, |ext| ext.eq_ignore_ascii_case("json"))
                {
                    let name = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("")
                        .to_string();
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
                if p.is_file()
                    && p.extension()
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

        // Multiple occurrences of the same marker, mixed casing, quoted JSON values, and trailing marker
        let raw = r#"AuthTicket=AAA111 authticket=BBB222 {"authenticationTicket": "CCC 333", "ok": 1} Authorization: BearerToken999; .ROBLOSECURITY="#;
        let redacted = redact_sensitive_tokens(raw);
        assert_eq!(
            redacted,
            r#"AuthTicket=[REDACTED] authticket=[REDACTED] {"authenticationTicket":[REDACTED], "ok": 1} Authorization:[REDACTED]; .ROBLOSECURITY=[REDACTED]"#
        );

        // Multi-byte UTF-8 around markers remains valid UTF-8 and preserves non-secret text
        let utf8_raw = "prefix-\u{00E9} sentry_key=deadbeef01234567&keep=1 \u{2605} Cookie:   \"quoted secret\" tail";
        let utf8_out = redact_sensitive_tokens(utf8_raw);
        assert_eq!(
            utf8_out,
            "prefix-\u{00E9} sentry_key=[REDACTED]&keep=1 \u{2605} Cookie:[REDACTED] tail"
        );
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
}
