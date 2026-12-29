use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use serde_json::Value;
use crate::config::{AppConfig, Paths, RenderingApi};

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiagnosticSeverity {
    Warning,
    CriticalCrashRisk,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticIssue {
    pub severity: DiagnosticSeverity,
    pub title: String,
    pub description: String,
    pub affected_keys: Vec<String>,
    pub recommended_action: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiagnosticReport {
    pub issues: Vec<DiagnosticIssue>,
    pub detected_log_crash: Option<String>,
    pub is_healthy: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepairReport {
    pub repaired_issues: usize,
    pub removed_keys: Vec<String>,
    pub details: Vec<String>,
}

pub struct CrashDoctor;

impl CrashDoctor {
    /// Scans flags and recent logs for known crash patterns and configuration conflicts.
    #[allow(dead_code)]
    pub fn diagnose(config: &AppConfig, live_flags_text: Option<&str>) -> DiagnosticReport {
        let log_crash = Self::inspect_recent_logs_for_crashes(None);
        Self::diagnose_with_cached_log_crash(config, live_flags_text, log_crash)
    }

    fn filter_prelaunch_critical_issues(issues: Vec<DiagnosticIssue>) -> Vec<DiagnosticIssue> {
        issues
            .into_iter()
            .filter_map(|mut issue| {
                if issue.severity == DiagnosticSeverity::CriticalCrashRisk {
                    Some(issue)
                } else if issue.title == "Invalid Type for DFIntTaskSchedulerTargetFps" {
                    issue.severity = DiagnosticSeverity::CriticalCrashRisk;
                    Some(issue)
                } else {
                    None
                }
            })
            .collect()
    }

    /// Evaluates active FastFlags before launch and returns only flag-level `CriticalCrashRisk`
    /// issues (excluding historical log-only crash signatures that `auto_repair` does not delete).
    pub fn diagnose_prelaunch_critical_flags(
        config: &AppConfig,
        live_flags_text: Option<&str>,
    ) -> Vec<DiagnosticIssue> {
        Self::filter_prelaunch_critical_issues(
            Self::diagnose_with_cached_log_crash(config, live_flags_text, None).issues,
        )
    }

    /// Evaluates active FastFlags directly from an already-parsed `serde_json::Map` before launch
    /// without pretty-printing and re-parsing JSON, applying the exact same critical pre-launch rules
    /// as `diagnose_prelaunch_critical_flags`.
    #[allow(dead_code)]
    pub fn diagnose_prelaunch_critical_flags_from_map(
        _config: &AppConfig,
        flags: &serde_json::Map<String, serde_json::Value>,
    ) -> Vec<DiagnosticIssue> {
        let mut issues = Vec::new();
        Self::check_graphics_conflicts_iter(flags.iter(), &mut issues);
        Self::check_deprecated_flags_iter(flags.iter(), &mut issues);
        let fps_val = flags.get("DFIntTaskSchedulerTargetFps").or_else(|| {
            flags
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("DFIntTaskSchedulerTargetFps"))
                .map(|(_, v)| v)
        });
        Self::check_task_scheduler_val(fps_val, &mut issues);
        Self::filter_prelaunch_critical_issues(issues)
    }

    /// Scans flags using a caller-supplied cached log crash string so UI frames never block on disk log scans.
    pub fn diagnose_with_cached_log_crash(
        config: &AppConfig,
        live_flags_text: Option<&str>,
        cached_log_crash: Option<String>,
    ) -> DiagnosticReport {
        let mut report = DiagnosticReport::default();

        // 1. Parse current flags map from text (stripping UTF-8 BOM and // comments) or config.
        // Non-empty malformed JSON emits a CriticalCrashRisk syntax issue instead of silently
        // falling back to a healthy generated baseline.
        let flags: HashMap<String, Value> = if let Some(text) = live_flags_text {
            let stripped = crate::fastflags::manager::FastFlagManager::strip_json_comments(text);
            if stripped.trim().is_empty() {
                HashMap::new()
            } else {
                match serde_json::from_str::<HashMap<String, Value>>(&stripped) {
                    Ok(parsed) => parsed,
                    Err(err) => {
                        report.issues.push(DiagnosticIssue {
                            severity: DiagnosticSeverity::CriticalCrashRisk,
                            title: "Invalid FastFlags JSON Syntax".to_string(),
                            description: format!(
                                "ClientAppSettings.json contains a JSON syntax error ({}); Roblox will ignore or fail to load FastFlags.",
                                err
                            ),
                            affected_keys: Vec::new(),
                            recommended_action: "Fix the JSON syntax error or run Auto-Repair to salvage valid flags.".to_string(),
                        });
                        HashMap::new()
                    }
                }
            }
        } else {
            crate::fastflags::manager::FastFlagManager::generate_flags(config)
        };

        // 2. Check for conflicting graphics backends
        Self::check_graphics_conflicts(&flags, &mut report.issues);

        // 3. Check for deprecated or crash-prone flags
        Self::check_deprecated_flags(&flags, &mut report.issues);

        // 4. Check for invalid or dangerous task scheduler values
        Self::check_task_scheduler(&flags, &mut report.issues);

        // 5. Attach cached recent Roblox log crash indicator
        if let Some(log_crash) = cached_log_crash {
            report.detected_log_crash = Some(log_crash.clone());
            report.issues.push(DiagnosticIssue {
                severity: DiagnosticSeverity::CriticalCrashRisk,
                title: "Recent Client Crash Signature Detected".to_string(),
                description: format!("Recent Roblox logs contain crash indicator: {}", log_crash),
                affected_keys: Vec::new(),
                recommended_action: "Run Auto-Repair to reset rendering parameters and clear stale cache.".to_string(),
            });
        }

        report.is_healthy = report.issues.is_empty();
        report
    }

    fn is_truthy_flag_value(v: &Value) -> bool {
        v.as_str()
            .map(|s| s.eq_ignore_ascii_case("true") || s.trim() == "1")
            .unwrap_or(false)
            || v.as_bool() == Some(true)
            || v.as_i64() == Some(1)
            || v.as_u64() == Some(1)
    }

    fn has_true_flag_ci<'a, I>(entries: I, target: &str) -> bool
    where
        I: IntoIterator<Item = (&'a String, &'a Value)>,
    {
        entries
            .into_iter()
            .any(|(k, v)| k.eq_ignore_ascii_case(target) && Self::is_truthy_flag_value(v))
    }

    fn collect_matching_keys_ci<'a, I>(entries: I, target: &str) -> Vec<String>
    where
        I: IntoIterator<Item = (&'a String, &'a Value)>,
    {
        entries
            .into_iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case(target))
            .map(|(k, _)| k.clone())
            .collect()
    }

    fn remove_keys_ci_with_report(
        map: &mut serde_json::Map<String, Value>,
        target: &str,
        report: &mut RepairReport,
    ) -> usize {
        let keys: Vec<String> = map
            .keys()
            .filter(|k| k.eq_ignore_ascii_case(target))
            .cloned()
            .collect();
        let count = keys.len();
        for key in keys {
            if map.remove(&key).is_some() {
                report.removed_keys.push(key);
            }
        }
        count
    }

    fn check_graphics_conflicts(flags: &HashMap<String, Value>, issues: &mut Vec<DiagnosticIssue>) {
        Self::check_graphics_conflicts_iter(flags.iter(), issues);
    }

    fn check_graphics_conflicts_iter<'a, I>(entries: I, issues: &mut Vec<DiagnosticIssue>)
    where
        I: Clone + IntoIterator<Item = (&'a String, &'a Value)>,
    {
        let vulkan_prefer = Self::has_true_flag_ci(entries.clone(), "FFlagDebugGraphicsPreferVulkan");
        let d3d11_prefer = Self::has_true_flag_ci(entries.clone(), "FFlagDebugGraphicsPreferD3D11");
        let d3d11_fl10_prefer = Self::has_true_flag_ci(entries.clone(), "FFlagDebugGraphicsPreferD3D11FL10");
        let d3d12_prefer = Self::has_true_flag_ci(entries.clone(), "FFlagDebugGraphicsPreferD3D12");
        let vulkan_disable = Self::has_true_flag_ci(entries.clone(), "FFlagDebugGraphicsDisableVulkan");
        let d3d11_disable = Self::has_true_flag_ci(entries.clone(), "FFlagDebugGraphicsDisableDirect3D11");

        let push_unique_keys = |dst: &mut Vec<String>, canonical: &str| {
            let mut matched = Self::collect_matching_keys_ci(entries.clone(), canonical);
            matched.sort();
            for k in matched {
                if !dst.contains(&k) {
                    dst.push(k);
                }
            }
            if !dst.iter().any(|k| k == canonical) {
                dst.push(canonical.to_string());
            }
        };

        // Vulkan + Direct3D 11 / 12 conflict
        if vulkan_prefer && (d3d11_prefer || d3d11_fl10_prefer || d3d12_prefer) {
            let other_api = if d3d12_prefer { "Direct3D 12" } else { "Direct3D 11" };
            let mut affected_keys = Vec::new();
            push_unique_keys(&mut affected_keys, "FFlagDebugGraphicsPreferVulkan");
            if d3d12_prefer {
                push_unique_keys(&mut affected_keys, "FFlagDebugGraphicsPreferD3D12");
            } else if d3d11_prefer {
                push_unique_keys(&mut affected_keys, "FFlagDebugGraphicsPreferD3D11");
            } else {
                push_unique_keys(&mut affected_keys, "FFlagDebugGraphicsPreferD3D11FL10");
            }
            issues.push(DiagnosticIssue {
                severity: DiagnosticSeverity::CriticalCrashRisk,
                title: format!("Conflicting Graphics APIs (Vulkan & {} both forced)", other_api),
                description: format!("Both Vulkan and {} are set to true simultaneously, causing client crash on startup.", other_api),
                affected_keys,
                recommended_action: "Reset rendering backend to Direct3D 11 (Automatic / Default).".to_string(),
            });
        }

        // Direct3D 11 + Direct3D 12 conflict
        if (d3d11_prefer || d3d11_fl10_prefer) && d3d12_prefer {
            let mut affected_keys = Vec::new();
            if d3d11_prefer {
                push_unique_keys(&mut affected_keys, "FFlagDebugGraphicsPreferD3D11");
            }
            if d3d11_fl10_prefer {
                push_unique_keys(&mut affected_keys, "FFlagDebugGraphicsPreferD3D11FL10");
            }
            push_unique_keys(&mut affected_keys, "FFlagDebugGraphicsPreferD3D12");
            issues.push(DiagnosticIssue {
                severity: DiagnosticSeverity::CriticalCrashRisk,
                title: "Conflicting Graphics APIs (Direct3D 11 & Direct3D 12 both forced)".to_string(),
                description: "Both Direct3D 11 and Direct3D 12 are forced simultaneously, leading to undefined graphics driver state.".to_string(),
                affected_keys,
                recommended_action: "Reset rendering backend to Direct3D 11 (Automatic / Default).".to_string(),
            });
        }

        // Vulkan enabled but disabled
        if vulkan_prefer && vulkan_disable {
            let mut affected_keys = Vec::new();
            push_unique_keys(&mut affected_keys, "FFlagDebugGraphicsPreferVulkan");
            push_unique_keys(&mut affected_keys, "FFlagDebugGraphicsDisableVulkan");
            issues.push(DiagnosticIssue {
                severity: DiagnosticSeverity::CriticalCrashRisk,
                title: "Contradictory Vulkan Flags (PreferVulkan & DisableVulkan both true)".to_string(),
                description: "FFlagDebugGraphicsPreferVulkan and FFlagDebugGraphicsDisableVulkan are both true.".to_string(),
                affected_keys,
                recommended_action: "Remove conflicting Vulkan flags.".to_string(),
            });
        }

        // Direct3D 11 / 10 enabled but Direct3D 11 disabled
        if (d3d11_prefer || d3d11_fl10_prefer) && d3d11_disable {
            let mut affected_keys = Vec::new();
            if d3d11_prefer {
                push_unique_keys(&mut affected_keys, "FFlagDebugGraphicsPreferD3D11");
            }
            if d3d11_fl10_prefer {
                push_unique_keys(&mut affected_keys, "FFlagDebugGraphicsPreferD3D11FL10");
            }
            push_unique_keys(&mut affected_keys, "FFlagDebugGraphicsDisableDirect3D11");
            let prefer_label = if d3d11_prefer && d3d11_fl10_prefer {
                "PreferD3D11 / PreferD3D11FL10"
            } else if d3d11_fl10_prefer {
                "PreferD3D11FL10"
            } else {
                "PreferD3D11"
            };
            issues.push(DiagnosticIssue {
                severity: DiagnosticSeverity::CriticalCrashRisk,
                title: format!(
                    "Contradictory Direct3D 11 Flags ({} & DisableDirect3D11 both true)",
                    prefer_label
                ),
                description: format!(
                    "{} and FFlagDebugGraphicsDisableDirect3D11 are both true.",
                    if d3d11_fl10_prefer && !d3d11_prefer {
                        "FFlagDebugGraphicsPreferD3D11FL10"
                    } else {
                        "FFlagDebugGraphicsPreferD3D11"
                    }
                ),
                affected_keys,
                recommended_action: "Remove FFlagDebugGraphicsDisableDirect3D11 or switch rendering backend.".to_string(),
            });
        }
    }

    fn check_deprecated_flags(flags: &HashMap<String, Value>, issues: &mut Vec<DiagnosticIssue>) {
        Self::check_deprecated_flags_iter(flags.iter(), issues);
    }

    fn check_deprecated_flags_iter<'a, I>(entries: I, issues: &mut Vec<DiagnosticIssue>)
    where
        I: Clone + IntoIterator<Item = (&'a String, &'a Value)>,
    {
        let deprecated_keys = [
            ("FFlagDebugGraphicsPreferOpenGL", "OpenGL backend has been completely removed in modern Roblox client; forcing it crashes immediately."),
            ("FFlagDebugDisableGpuCrashHandling", "Disables GPU timeout detection, causing hard driver hangs."),
            ("FFlagDebugForceVulkanSurface", "Deprecated experimental Vulkan surface flag known to fail window composition."),
        ];

        for (key, reason) in deprecated_keys {
            if Self::has_true_flag_ci(entries.clone(), key) {
                let mut affected_keys = Self::collect_matching_keys_ci(entries.clone(), key);
                if !affected_keys.iter().any(|k| k == key) {
                    affected_keys.push(key.to_string());
                }
                issues.push(DiagnosticIssue {
                    severity: DiagnosticSeverity::CriticalCrashRisk,
                    title: format!("Deprecated / Crash-Prone Flag: {}", key),
                    description: reason.to_string(),
                    affected_keys,
                    recommended_action: format!("Remove '{}' from ClientAppSettings.json.", key),
                });
            }
        }
    }

    fn check_task_scheduler(flags: &HashMap<String, Value>, issues: &mut Vec<DiagnosticIssue>) {
        let val = flags
            .get("DFIntTaskSchedulerTargetFps")
            .or_else(|| {
                flags
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("DFIntTaskSchedulerTargetFps"))
                    .map(|(_, v)| v)
            });
        Self::check_task_scheduler_val(val, issues);
    }

    fn check_task_scheduler_val(val_opt: Option<&Value>, issues: &mut Vec<DiagnosticIssue>) {
        if let Some(val) = val_opt {
            let num_opt = match val {
                Value::Number(n) => n.as_i64(),
                Value::String(s) => s.trim().parse::<i64>().ok(),
                _ => None,
            };

            match num_opt {
                Some(0) => {
                    issues.push(DiagnosticIssue {
                        severity: DiagnosticSeverity::Warning,
                        title: "0 FPS Cap Freezes Startup Window".to_string(),
                        description: "A 0 FPS cap stalls Roblox's LuaApp bootstrap on launch (solid white window). OxideStrap clamps GlobalBasicSettings_13.xml to >= 1 FPS when syncing.".to_string(),
                        affected_keys: vec!["DFIntTaskSchedulerTargetFps".to_string()],
                        recommended_action: "Raise Target FPS to 60+ or Uncapped (9999) for normal rendering.".to_string(),
                    });
                }
                Some(num) if num < 0 || num >= 2147483647 => {
                    issues.push(DiagnosticIssue {
                        severity: DiagnosticSeverity::Warning,
                        title: "Corrupted TaskScheduler FPS Target".to_string(),
                        description: format!("Target FPS is out of engine range ({}). May cause client framerate clamp.", num),
                        affected_keys: vec!["DFIntTaskSchedulerTargetFps".to_string()],
                        recommended_action: "Reset Target FPS to 9999 (Uncapped) or 240.".to_string(),
                    });
                }
                None => {
                    issues.push(DiagnosticIssue {
                        severity: DiagnosticSeverity::Warning,
                        title: "Invalid Type for DFIntTaskSchedulerTargetFps".to_string(),
                        description: "TaskSchedulerTargetFps must be a valid numeric integer.".to_string(),
                        affected_keys: vec!["DFIntTaskSchedulerTargetFps".to_string()],
                        recommended_action: "Normalize Target FPS to an integer value.".to_string(),
                    });
                }
                _ => {}
            }
        }
    }

    /// Maximum bytes read from the tail of each Roblox log file (256 KiB -> <= 1.25 MiB across 5 files).
    pub const MAX_LOG_TAIL_BYTES: u64 = 256 * 1024;

    /// Reads at most the final `max_bytes` of `path` using bounded seeking + `.take(max_bytes)` so
    /// multi-gigabyte Roblox Studio logs can never OOM or stall the GUI thread.
    pub fn read_log_tail_bounded(path: &Path, max_bytes: u64) -> Option<String> {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = fs::File::open(path).ok()?;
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
        Some(String::from_utf8_lossy(&buf).into_owned())
    }

    /// Computes a lightweight metadata fingerprint of the latest 5 Roblox log files so UI callers
    /// can skip re-reading disk tails when no log file has grown or rotated.
    pub fn recent_logs_fingerprint(logs_dir: Option<&Path>) -> u64 {
        use std::hash::{Hash, Hasher};
        let dir = logs_dir.map(PathBuf::from).unwrap_or_else(Paths::roblox_logs_dir);
        let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if name.to_ascii_lowercase().contains("crashhandler") {
                        continue;
                    }
                    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                    if ext.eq_ignore_ascii_case("log") || ext.eq_ignore_ascii_case("txt") {
                        if let Ok(meta) = entry.metadata() {
                            let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                            files.push((path, meta.len(), mtime));
                        }
                    }
                }
            }
        }
        files.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.0.cmp(&a.0)));
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (path, len, mtime) in files.iter().take(5) {
            path.file_name().hash(&mut h);
            len.hash(&mut h);
            if let Ok(dur) = mtime.duration_since(std::time::UNIX_EPOCH) {
                dur.as_secs().hash(&mut h);
                dur.subsec_nanos().hash(&mut h);
            }
        }
        h.finish()
    }

    /// Inspects the bounded tail (<= 256 KiB each) of the latest 5 recent (<= 24h) Roblox logs
    /// (excluding `*crashhandler*` wrappers) for crash codes and security violations.
    pub fn inspect_recent_logs_for_crashes(logs_dir: Option<&Path>) -> Option<String> {
        let dir = logs_dir.map(PathBuf::from).unwrap_or_else(Paths::roblox_logs_dir);
        if !dir.exists() {
            return None;
        }

        let recency_cutoff = std::time::SystemTime::now()
            .checked_sub(std::time::Duration::from_secs(24 * 3600))
            .unwrap_or(std::time::UNIX_EPOCH);

        let mut files: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if name.to_ascii_lowercase().contains("crashhandler") {
                        continue;
                    }
                    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                    if ext.eq_ignore_ascii_case("log") || ext.eq_ignore_ascii_case("txt") {
                        let mtime = entry
                            .metadata()
                            .and_then(|m| m.modified())
                            .unwrap_or(std::time::UNIX_EPOCH);
                        if mtime >= recency_cutoff {
                            files.push((path, mtime));
                        }
                    }
                }
            }
        }

        // Sort latest first
        files.sort_by(|a, b| b.1.cmp(&a.1));

        for (path, _) in files.iter().take(5) {
            if let Some(content) = Self::read_log_tail_bounded(path, Self::MAX_LOG_TAIL_BYTES) {
                let mut found_priority: Option<(u8, String)> = None;
                let mut record = |prio: u8, msg: &str| {
                    if found_priority.as_ref().map_or(true, |(p, _)| prio < *p) {
                        found_priority = Some((prio, msg.to_string()));
                    }
                };

                for line in content.lines() {
                    let lower = line.to_ascii_lowercase();
                    let is_lua_output = lower.contains("[flog::output]");

                    if !is_lua_output {
                        if lower.contains("0xc0000005") {
                            record(1, "Access Violation (0xC0000005) - Invalid memory address or graphics crash");
                        }
                        if lower.contains("0xc000001d") {
                            record(2, "Illegal Instruction (0xC000001D) - Missing CPU instruction set");
                        }
                        if (lower.contains("byfron") || lower.contains("hyperion"))
                            && (lower.contains("violation")
                                || lower.contains("tamper")
                                || lower.contains("security error"))
                        {
                            record(3, "Anti-Cheat Security Violation (Byfron/Hyperion)");
                        }
                        if lower.contains("error 280")
                            || (lower.contains("disconnection notification")
                                && lower.contains("reason: 280"))
                        {
                            record(4, "Roblox Version Mismatch (Error 280) - Outdated client files");
                        }
                        if lower.contains("vk_error_out_of_date_khr")
                            || lower.contains("vk_error_surface_lost_khr")
                        {
                            record(
                                5,
                                "Vulkan Swapchain Desync (VK_ERROR_OUT_OF_DATE_KHR) - Can leave window solid white after minimize or long unfocus; switch to Direct3D 11 for stability",
                            );
                        }
                        if lower.contains("dxgi_error_device_removed")
                            || lower.contains("dxgi_error_device_reset")
                        {
                            record(
                                6,
                                "Direct3D Device Reset (DXGI_ERROR_DEVICE_REMOVED) - GPU driver reset or display sleep stalled rendering",
                            );
                        }
                        if lower.contains("roblox has crashed")
                            || lower.contains("fatal error occurred")
                        {
                            record(8, "Roblox Fatal Engine Crash");
                        }
                    }

                    if lower.contains("hanging past timeout") {
                        record(
                            7,
                            "Client Hang Past Timeout - Process froze at startup or unfocus (check 0 FPS cap or Vulkan swapchain desync)",
                        );
                    }
                }

                if let Some((_, msg)) = found_priority {
                    return Some(msg);
                }
            }
        }

        None
    }

    /// Strips UTF-8 BOM + `//` comment lines and removes trailing commas before closing
    /// braces/brackets without altering string literals.
    pub fn sanitize_json_commas(raw: &str) -> String {
        let stripped = crate::fastflags::manager::FastFlagManager::strip_json_comments(raw);
        let mut out = String::with_capacity(stripped.len());
        let chars: Vec<char> = stripped.chars().collect();
        let len = chars.len();
        let mut i = 0;
        let mut in_string = false;
        let mut escape = false;

        while i < len {
            let c = chars[i];
            if in_string {
                if escape {
                    escape = false;
                } else if c == '\\' {
                    escape = true;
                } else if c == '"' {
                    in_string = false;
                }
                out.push(c);
            } else if c == '"' {
                in_string = true;
                out.push(c);
            } else if c == ',' {
                let mut j = i + 1;
                while j < len && chars[j].is_whitespace() {
                    j += 1;
                }
                if j < len && (chars[j] == '}' || chars[j] == ']') {
                    // Omit trailing comma
                } else {
                    out.push(c);
                }
            } else {
                out.push(c);
            }
            i += 1;
        }
        out
    }

    /// Resilient JSON flag parser: preserves existing user flags even when syntax contains
    /// UTF-8 BOM, `//` comments, minor errors, or trailing commas.
    pub fn parse_or_recover_flags(live_flags_text: &str, config: &AppConfig) -> serde_json::Map<String, Value> {
        let stripped = crate::fastflags::manager::FastFlagManager::strip_json_comments(live_flags_text);

        // 1. Standard parser (after BOM & comment stripping)
        if let Ok(Value::Object(map)) = serde_json::from_str(&stripped) {
            return map;
        }

        // 2. Trailing comma sanitized parser
        let sanitized = Self::sanitize_json_commas(&stripped);
        if let Ok(Value::Object(map)) = serde_json::from_str(&sanitized) {
            return map;
        }

        // 3. Line-by-line key/value salvage (including F/D/S-prefixed flags like SFFlag/SFInt/SFString)
        let mut rescued = serde_json::Map::new();
        for line in stripped.lines() {
            let trimmed = line.trim().trim_end_matches(',');
            if let Some((k, v)) = trimmed.split_once(':') {
                let k_clean = k.trim().trim_matches('"').trim_matches('\'').trim();
                let v_clean = v.trim().trim_matches('"').trim_matches('\'').trim();
                let valid_prefix = k_clean
                    .as_bytes()
                    .first()
                    .map(|b| matches!(b.to_ascii_uppercase(), b'F' | b'D' | b'S'))
                    .unwrap_or(false);
                if !k_clean.is_empty() && valid_prefix {
                    if let Ok(num) = v_clean.parse::<i64>() {
                        rescued.insert(k_clean.to_string(), Value::Number(num.into()));
                    } else if v_clean.eq_ignore_ascii_case("true") {
                        rescued.insert(k_clean.to_string(), Value::String("True".to_string()));
                    } else if v_clean.eq_ignore_ascii_case("false") {
                        rescued.insert(k_clean.to_string(), Value::String("False".to_string()));
                    } else {
                        rescued.insert(k_clean.to_string(), Value::String(v_clean.to_string()));
                    }
                }
            }
        }
        if !rescued.is_empty() {
            return rescued;
        }

        // 4. Safe fallback baseline from config
        let baseline = crate::fastflags::manager::FastFlagManager::generate_flags(config);
        baseline.into_iter().collect()
    }

    /// Performs 1-click Auto-Repair: cleans invalid and conflicting flags while preserving custom FPS caps and legitimate preferences
    pub fn auto_repair(config: &mut AppConfig, live_flags_text: &mut String) -> RepairReport {
        let mut report = RepairReport::default();
        let mut map: serde_json::Map<String, Value> = Self::parse_or_recover_flags(live_flags_text, config);

        // 1. Resolve conflicting graphics flags (case-insensitively)
        let vulkan_prefer = Self::has_true_flag_ci(map.iter(), "FFlagDebugGraphicsPreferVulkan");
        let d3d11_prefer = Self::has_true_flag_ci(map.iter(), "FFlagDebugGraphicsPreferD3D11");
        let d3d11_fl10_prefer = Self::has_true_flag_ci(map.iter(), "FFlagDebugGraphicsPreferD3D11FL10");
        let d3d12_prefer = Self::has_true_flag_ci(map.iter(), "FFlagDebugGraphicsPreferD3D12");

        let has_graphics_conflict = (vulkan_prefer && (d3d11_prefer || d3d11_fl10_prefer || d3d12_prefer))
            || ((d3d11_prefer || d3d11_fl10_prefer) && d3d12_prefer);

        if has_graphics_conflict {
            if config.rendering_api == RenderingApi::Vulkan {
                for key in [
                    "FFlagDebugGraphicsPreferD3D11",
                    "FFlagDebugGraphicsPreferD3D11FL10",
                    "FFlagDebugGraphicsPreferD3D12",
                    "FFlagDebugGraphicsPreferVulkan",
                    "FFlagDebugGraphicsDisableVulkan",
                ] {
                    Self::remove_keys_ci_with_report(&mut map, key, &mut report);
                }
                map.insert("FFlagDebugGraphicsPreferVulkan".to_string(), Value::String("True".to_string()));
                map.insert("FFlagDebugGraphicsDisableVulkan".to_string(), Value::String("False".to_string()));
                report.details.push("Resolved Graphics API conflict: Preserved Vulkan and removed conflicting DirectX flags.".to_string());
                report.repaired_issues += 1;
            } else {
                // Revert rendering backend to Direct3D 11 safe default
                for key in [
                    "FFlagDebugGraphicsPreferVulkan",
                    "FFlagDebugGraphicsPreferD3D11FL10",
                    "FFlagDebugGraphicsPreferD3D12",
                    "FFlagDebugGraphicsDisableVulkan",
                    "FFlagDebugGraphicsPreferD3D11",
                ] {
                    Self::remove_keys_ci_with_report(&mut map, key, &mut report);
                }
                map.insert("FFlagDebugGraphicsPreferD3D11".to_string(), Value::String("True".to_string()));
                config.rendering_api = RenderingApi::Direct3D11;
                report.details.push("Resolved Graphics API conflict: Reset to Direct3D 11 safe baseline.".to_string());
                report.repaired_issues += 1;
            }
        }

        // 2. Remove contradictory Vulkan flags (case-insensitively)
        let vulkan_prefer_now = Self::has_true_flag_ci(map.iter(), "FFlagDebugGraphicsPreferVulkan");
        let vulkan_disable_now = Self::has_true_flag_ci(map.iter(), "FFlagDebugGraphicsDisableVulkan");
        if vulkan_prefer_now && vulkan_disable_now {
            if config.rendering_api == RenderingApi::Vulkan {
                Self::remove_keys_ci_with_report(&mut map, "FFlagDebugGraphicsDisableVulkan", &mut report);
                map.insert("FFlagDebugGraphicsDisableVulkan".to_string(), Value::String("False".to_string()));
                report.details.push("Resolved contradictory Vulkan flags: Set DisableVulkan to False.".to_string());
                report.repaired_issues += 1;
            } else {
                Self::remove_keys_ci_with_report(&mut map, "FFlagDebugGraphicsPreferVulkan", &mut report);
                if !report.removed_keys.iter().any(|k| k == "FFlagDebugGraphicsPreferVulkan") {
                    report.removed_keys.push("FFlagDebugGraphicsPreferVulkan".to_string());
                }
                report.details.push("Removed contradictory PreferVulkan flag.".to_string());
                report.repaired_issues += 1;
            }
        }

        // 2b. Remove contradictory Direct3D 11 / 10 flags (case-insensitively)
        let d3d11_prefer_now = Self::has_true_flag_ci(map.iter(), "FFlagDebugGraphicsPreferD3D11");
        let d3d11_fl10_prefer_now = Self::has_true_flag_ci(map.iter(), "FFlagDebugGraphicsPreferD3D11FL10");
        let d3d11_disable_keys: Vec<String> = map
            .iter()
            .filter(|(k, v)| {
                k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")
                    && Self::is_truthy_flag_value(v)
            })
            .map(|(k, _)| k.clone())
            .collect();

        if (d3d11_prefer_now || d3d11_fl10_prefer_now) && !d3d11_disable_keys.is_empty() {
            if config.rendering_api == RenderingApi::Vulkan {
                let mut removed_any = false;
                for key in ["FFlagDebugGraphicsPreferD3D11", "FFlagDebugGraphicsPreferD3D11FL10"] {
                    if Self::remove_keys_ci_with_report(&mut map, key, &mut report) > 0 {
                        removed_any = true;
                    }
                }
                if removed_any {
                    report.details.push("Removed contradictory Direct3D 11 preference flags under Vulkan backend.".to_string());
                    report.repaired_issues += 1;
                }
            } else {
                for key in d3d11_disable_keys {
                    if map.remove(&key).is_some() {
                        report.removed_keys.push(key);
                    }
                }
                report.details.push("Resolved contradictory Direct3D 11 flags: Removed FFlagDebugGraphicsDisableDirect3D11.".to_string());
                report.repaired_issues += 1;
            }
        }

        // 3. Remove deprecated crash-inducing flags (case-insensitively)
        let deprecated = [
            "FFlagDebugGraphicsPreferOpenGL",
            "FFlagDebugDisableGpuCrashHandling",
            "FFlagDebugForceVulkanSurface",
        ];

        for key in deprecated {
            if Self::remove_keys_ci_with_report(&mut map, key, &mut report) > 0 {
                report.details.push(format!("Removed deprecated crash-prone flag: {}", key));
                report.repaired_issues += 1;
            }
        }

        // 4. Validate and preserve TaskScheduler FPS target
        if let Some(val) = map
            .get("DFIntTaskSchedulerTargetFps")
            .cloned()
            .or_else(|| {
                map.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("DFIntTaskSchedulerTargetFps"))
                    .map(|(_, v)| v.clone())
            })
        {
            // Remove ALL case-variants before inserting canonical DFIntTaskSchedulerTargetFps
            map.retain(|k, _| !k.eq_ignore_ascii_case("DFIntTaskSchedulerTargetFps"));
            let num_opt = match &val {
                Value::Number(n) => n.as_i64(),
                Value::String(s) => s.trim().parse::<i64>().ok(),
                _ => None,
            };

            match num_opt {
                Some(0) => {
                    // Valid 0 FPS clamp target: strictly preserve as 0
                    map.insert("DFIntTaskSchedulerTargetFps".to_string(), Value::Number(serde_json::Number::from(0)));
                    config.target_fps = 0;
                }
                Some(num) if num >= 2147483647 => {
                    // 2147483647 overflows Roblox client engine TaskScheduler: normalize to UNLIMITED_FPS (9999)
                    map.insert("DFIntTaskSchedulerTargetFps".to_string(), Value::Number(serde_json::Number::from(crate::config::UNLIMITED_FPS)));
                    config.target_fps = crate::config::UNLIMITED_FPS;
                    report.details.push(format!(
                        "Clamped overflowing DFIntTaskSchedulerTargetFps ({}) to {} (Uncapped).",
                        num,
                        crate::config::UNLIMITED_FPS
                    ));
                    report.repaired_issues += 1;
                }
                Some(num) if num >= 9999 => {
                    // Uncapped FPS target: 9999 or more
                    map.insert("DFIntTaskSchedulerTargetFps".to_string(), Value::Number(serde_json::Number::from(num)));
                    config.target_fps = num as u32;
                }
                Some(num) if num > 0 && num < 9999 => {
                    // Valid custom FPS: preserve and ensure integer
                    map.insert("DFIntTaskSchedulerTargetFps".to_string(), Value::Number(serde_json::Number::from(num)));
                    config.target_fps = num as u32;
                }
                _ => {
                    // Out of range or corrupt: normalize to 240
                    map.insert("DFIntTaskSchedulerTargetFps".to_string(), Value::Number(serde_json::Number::from(240)));
                    config.target_fps = 240;
                    report.details.push("Restored corrupted DFIntTaskSchedulerTargetFps to 240 FPS.".to_string());
                    report.repaired_issues += 1;
                }
            }
        }

        // 5. Update custom_flags map inside config
        for key in &report.removed_keys {
            config.custom_flags.retain(|k, _| !k.eq_ignore_ascii_case(key));
        }

        // 6. Serialize cleaned flags back to live editor text
        if let Ok(serialized) = serde_json::to_string_pretty(&map) {
            *live_flags_text = serialized;
        }

        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_diagnose_detects_graphics_conflict() {
        let mut flags = HashMap::new();
        flags.insert("FFlagDebugGraphicsPreferVulkan".to_string(), Value::String("True".to_string()));
        flags.insert("FFlagDebugGraphicsPreferD3D11".to_string(), Value::String("True".to_string()));

        let json = serde_json::to_string(&flags).unwrap();
        let config = AppConfig::default();
        let report = CrashDoctor::diagnose(&config, Some(&json));

        assert!(!report.is_healthy);
        assert!(report.issues.iter().any(|i| i.title.contains("Conflicting Graphics APIs")));
    }

    #[test]
    fn test_diagnose_detects_deprecated_flags() {
        let mut flags = HashMap::new();
        flags.insert("FFlagDebugGraphicsPreferOpenGL".to_string(), Value::String("True".to_string()));

        let json = serde_json::to_string(&flags).unwrap();
        let config = AppConfig::default();
        let report = CrashDoctor::diagnose(&config, Some(&json));

        assert!(!report.is_healthy);
        assert!(report.issues.iter().any(|i| i.title.contains("FFlagDebugGraphicsPreferOpenGL")));
    }

    #[test]
    fn test_auto_repair_preserves_custom_fps_and_cleans_conflicts() {
        let mut config = AppConfig::default();
        config.target_fps = 165; // User's customized 165Hz monitor refresh rate

        let mut flags_json = r#"{
            "DFIntTaskSchedulerTargetFps": 165,
            "FFlagDebugGraphicsPreferVulkan": "True",
            "FFlagDebugGraphicsPreferD3D11": "True",
            "FFlagDebugGraphicsPreferOpenGL": "True"
        }"#.to_string();

        let report = CrashDoctor::auto_repair(&mut config, &mut flags_json);

        assert!(report.repaired_issues >= 2);
        assert!(flags_json.contains("\"DFIntTaskSchedulerTargetFps\": 165"));
        assert!(!flags_json.contains("FFlagDebugGraphicsPreferOpenGL"));
        assert!(!flags_json.contains("\"FFlagDebugGraphicsPreferVulkan\": \"True\""));
        assert_eq!(config.target_fps, 165); // Preserved!
    }

    #[test]
    fn test_diagnose_warns_zero_fps_luaapp_hang() {
        let mut flags = HashMap::new();
        flags.insert("DFIntTaskSchedulerTargetFps".to_string(), Value::Number(0.into()));
        let json = serde_json::to_string(&flags).unwrap();
        let mut config = AppConfig::default();
        config.target_fps = 0;

        let report = CrashDoctor::diagnose(&config, Some(&json));
        assert!(report.issues.iter().any(|i| i.title.contains("0 FPS")));
    }

    #[test]
    fn test_inspect_logs_detects_vulkan_out_of_date_and_hang() {
        let dir = std::env::temp_dir().join(format!("oxidestrap_cd_logs_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let vk_log = dir.join("0.747_Player_last.log");
        std::fs::write(&vk_log, "[FLog::Error] vkAcquireNextImageKHR returned -1000001004 (VK_ERROR_OUT_OF_DATE_KHR)\n").unwrap();
        let vk_diag = CrashDoctor::inspect_recent_logs_for_crashes(Some(&dir)).unwrap();
        assert!(vk_diag.contains("VK_ERROR_OUT_OF_DATE_KHR"));

        let _ = std::fs::remove_file(&vk_log);
        let hang_log = dir.join("0.747_Player_hang.log");
        std::fs::write(&hang_log, "[FLog::Output] Terminated due it was hanging past timeout.\n").unwrap();
        let hang_diag = CrashDoctor::inspect_recent_logs_for_crashes(Some(&dir)).unwrap();
        assert!(hang_diag.contains("Hang Past Timeout"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_inspect_logs_bounded_tail_handles_oversized_and_non_utf8_logs() {
        let dir = std::env::temp_dir().join(format!("oxidestrap_cd_biglog_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let big_log = dir.join("0.751_Studio_oversized_last.log");
        // Write > 1 MiB of filler + invalid UTF-8 bytes before the tail + crash signature at tail
        let mut raw = vec![b'A'; 1024 * 1024];
        raw.extend_from_slice(&[0xFF, 0xFE, 0x80, b'\n']);
        raw.extend_from_slice(
            b"[FLog::Error] vkAcquireNextImageKHR failed (VK_ERROR_OUT_OF_DATE_KHR)\n",
        );
        std::fs::write(&big_log, &raw).unwrap();

        let tail = CrashDoctor::read_log_tail_bounded(&big_log, CrashDoctor::MAX_LOG_TAIL_BYTES)
            .expect("bounded tail read must succeed even with invalid UTF-8");
        assert!(
            tail.len() <= (CrashDoctor::MAX_LOG_TAIL_BYTES as usize) + 16,
            "tail read must remain strictly bounded near MAX_LOG_TAIL_BYTES"
        );
        let fp1 = CrashDoctor::recent_logs_fingerprint(Some(&dir));
        let fp2 = CrashDoctor::recent_logs_fingerprint(Some(&dir));
        assert_eq!(fp1, fp2);

        let diag = CrashDoctor::inspect_recent_logs_for_crashes(Some(&dir))
            .expect("tail crash signature must still be detected on oversized logs");
        assert!(diag.contains("VK_ERROR_OUT_OF_DATE_KHR"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_diagnose_prelaunch_critical_flags_and_bool_auto_repair() {
        let mut cfg = AppConfig::default();
        cfg.target_fps = 165;

        // 1. Conflicting graphics flags + JSON boolean DisableVulkan trigger prelaunch critical guard
        let mut bool_conflict = serde_json::json!({
            "DFIntTaskSchedulerTargetFps": 165,
            "FFlagDebugGraphicsPreferVulkan": "True",
            "FFlagDebugGraphicsDisableVulkan": true
        })
        .to_string();
        let critical = CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&bool_conflict));
        assert!(!critical.is_empty());

        // 2. Auto-repair resolves JSON bool DisableVulkan conflict & preserves FPS
        let repair = CrashDoctor::auto_repair(&mut cfg, &mut bool_conflict);
        assert!(repair.repaired_issues >= 1);
        assert_eq!(cfg.target_fps, 165);
        assert!(CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&bool_conflict)).is_empty());

        // 3. Stale log crash signature does NOT trigger flag-level prelaunch guard
        let clean_flags = serde_json::json!({
            "DFIntTaskSchedulerTargetFps": 165,
            "FFlagDebugGraphicsPreferD3D11": "True"
        })
        .to_string();
        let with_cached_log = CrashDoctor::diagnose_with_cached_log_crash(
            &cfg,
            Some(&clean_flags),
            Some("Access Violation (0xC0000005)".to_string()),
        );
        assert!(with_cached_log
            .issues
            .iter()
            .any(|i| i.severity == DiagnosticSeverity::CriticalCrashRisk));
        assert!(CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&clean_flags)).is_empty());
    }

    #[test]
    fn test_auto_repair_cleans_d3d11_fl10_from_flags_and_custom_flags() {
        // 1. Vulkan mode with conflicting FFlagDebugGraphicsPreferD3D11FL10
        let mut vulkan_cfg = AppConfig::default();
        vulkan_cfg.rendering_api = RenderingApi::Vulkan;
        vulkan_cfg.custom_flags.insert(
            "FFlagDebugGraphicsPreferD3D11FL10".to_string(),
            Value::String("True".to_string()),
        );
        let mut vulkan_flags = serde_json::json!({
            "FFlagDebugGraphicsPreferVulkan": "True",
            "FFlagDebugGraphicsPreferD3D11FL10": "True"
        })
        .to_string();

        let vk_report = CrashDoctor::auto_repair(&mut vulkan_cfg, &mut vulkan_flags);
        assert!(vk_report.repaired_issues >= 1);
        assert!(vk_report
            .removed_keys
            .iter()
            .any(|k| k == "FFlagDebugGraphicsPreferD3D11FL10"));
        assert!(!vk_report
            .removed_keys
            .iter()
            .any(|k| k == "FFlagDebugGraphicsPreferD3D11"));
        assert!(!vulkan_flags.contains("FFlagDebugGraphicsPreferD3D11FL10"));
        assert!(!vulkan_cfg
            .custom_flags
            .contains_key("FFlagDebugGraphicsPreferD3D11FL10"));

        // 2. Non-Vulkan mode with conflicting D3D11FL10 + D3D12
        let mut d3d_cfg = AppConfig::default();
        d3d_cfg.rendering_api = RenderingApi::Automatic;
        d3d_cfg.custom_flags.insert(
            "FFlagDebugGraphicsPreferD3D11FL10".to_string(),
            Value::String("True".to_string()),
        );
        d3d_cfg.custom_flags.insert(
            "FFlagDebugGraphicsPreferD3D12".to_string(),
            Value::String("True".to_string()),
        );
        let mut d3d_flags = serde_json::json!({
            "FFlagDebugGraphicsPreferD3D11FL10": "True",
            "FFlagDebugGraphicsPreferD3D12": "True"
        })
        .to_string();

        let d3d_report = CrashDoctor::auto_repair(&mut d3d_cfg, &mut d3d_flags);
        assert!(d3d_report.repaired_issues >= 1);
        assert!(!d3d_flags.contains("FFlagDebugGraphicsPreferD3D11FL10"));
        assert!(!d3d_flags.contains("FFlagDebugGraphicsPreferD3D12"));
        assert!(!d3d_cfg
            .custom_flags
            .contains_key("FFlagDebugGraphicsPreferD3D11FL10"));
        assert!(!d3d_cfg
            .custom_flags
            .contains_key("FFlagDebugGraphicsPreferD3D12"));
        assert_eq!(d3d_cfg.rendering_api, RenderingApi::Direct3D11);
    }

    #[test]
    fn test_diagnose_prelaunch_critical_flags_from_map_matches_text_path_exactly() {
        let cfg = AppConfig::default();

        let cases = [
            // 1. Clean baseline
            serde_json::json!({
                "DFIntTaskSchedulerTargetFps": 240,
                "FFlagDebugGraphicsPreferD3D11": "True"
            }),
            // 2. Vulkan + D3D11 conflict + deprecated OpenGL + invalid FPS type
            serde_json::json!({
                "DFIntTaskSchedulerTargetFps": "not_a_number",
                "fflagdebuggraphicsprefervulkan": true,
                "FFlagDebugGraphicsPreferD3D11": "True",
                "FFlagDebugGraphicsPreferOpenGL": "True"
            }),
            // 3. Contradictory D3D11FL10 + DisableDirect3D11 + deprecated VulkanSurface
            serde_json::json!({
                "DFIntTaskSchedulerTargetFps": 165,
                "FFlagDebugGraphicsPreferD3D11FL10": "True",
                "FFlagDebugGraphicsDisableDirect3D11": true,
                "FFlagDebugForceVulkanSurface": "True"
            }),
            // 4. 0 FPS is warning-only (must NOT trigger critical prelaunch block)
            serde_json::json!({
                "DFIntTaskSchedulerTargetFps": 0,
                "FFlagDebugGraphicsPreferD3D11": "True"
            }),
            // 5. Out-of-range FPS is warning-only (must NOT trigger critical prelaunch block)
            serde_json::json!({
                "DFIntTaskSchedulerTargetFps": 2147483647,
                "FFlagDebugGraphicsPreferD3D11": "True"
            }),
        ];

        for case in &cases {
            let map = case.as_object().unwrap();
            let text = serde_json::to_string_pretty(map).unwrap();
            let from_text = CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&text));
            let from_map = CrashDoctor::diagnose_prelaunch_critical_flags_from_map(&cfg, map);
            assert_eq!(
                from_map, from_text,
                "Zero-double-parse map path must match text path identically for {:?}",
                case
            );
        }

        // Explicitly confirm case #2 surfaced 3 critical issues including promoted invalid FPS type
        let map2 = cases[1].as_object().unwrap();
        let issues2 = CrashDoctor::diagnose_prelaunch_critical_flags_from_map(&cfg, map2);
        assert_eq!(issues2.len(), 3);
        assert!(issues2.iter().all(|i| i.severity == DiagnosticSeverity::CriticalCrashRisk));
        assert!(issues2
            .iter()
            .any(|i| i.title == "Invalid Type for DFIntTaskSchedulerTargetFps"));

        // Confirm cases #1, #4, #5 return empty critical list
        assert!(CrashDoctor::diagnose_prelaunch_critical_flags_from_map(&cfg, cases[0].as_object().unwrap()).is_empty());
        assert!(CrashDoctor::diagnose_prelaunch_critical_flags_from_map(&cfg, cases[3].as_object().unwrap()).is_empty());
        assert!(CrashDoctor::diagnose_prelaunch_critical_flags_from_map(&cfg, cases[4].as_object().unwrap()).is_empty());
    }

    #[test]
    fn test_crash_doctor_opengl_false_not_critical_numeric_one_bom_sfflag_and_syntax_error() {
        let cfg = AppConfig::default();

        // 1. OpenGL set to "False" or false must NOT trigger critical crash block
        let opengl_false = r#"{"FFlagDebugGraphicsPreferOpenGL": "False", "DFIntTaskSchedulerTargetFps": 240}"#;
        let report_false = CrashDoctor::diagnose_with_cached_log_crash(&cfg, Some(opengl_false), None);
        assert!(
            report_false.is_healthy,
            "FFlagDebugGraphicsPreferOpenGL=False must not trigger crash risk: {:?}",
            report_false.issues
        );
        assert!(CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(opengl_false)).is_empty());

        // 2. Numeric 1 is recognized as truthy for deprecated / conflicting flags
        let opengl_one = r#"{"FFlagDebugGraphicsPreferOpenGL": 1}"#;
        let critical_one = CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(opengl_one));
        assert_eq!(critical_one.len(), 1);
        assert!(critical_one[0].title.contains("FFlagDebugGraphicsPreferOpenGL"));

        // 3. Malformed non-empty live JSON emits CriticalCrashRisk instead of silent healthy fallback
        let bad_json = "{ \"DFIntTaskSchedulerTargetFps\": 240, broken";
        let syntax_report = CrashDoctor::diagnose_with_cached_log_crash(&cfg, Some(bad_json), None);
        assert!(!syntax_report.is_healthy);
        assert!(syntax_report
            .issues
            .iter()
            .any(|i| i.severity == DiagnosticSeverity::CriticalCrashRisk && i.title.contains("Syntax")));

        // 4. BOM + // commented JSON parses cleanly, and line salvage preserves SFFlag/SFInt keys
        let bom_commented = "\u{FEFF}{\n  // Comment\n  \"DFIntTaskSchedulerTargetFps\": 144,\n  \"SFFlagKeepMe\": \"True\",\n}";
        let parsed = CrashDoctor::parse_or_recover_flags(bom_commented, &cfg);
        assert_eq!(parsed.get("DFIntTaskSchedulerTargetFps"), Some(&serde_json::json!(144)));
        assert_eq!(parsed.get("SFFlagKeepMe"), Some(&serde_json::json!("True")));

        let broken_with_sfflag = "\u{FEFF}// header\n\"SFFlagSalvaged\": \"True\"\n\"SFIntCounter\": 7\nBROKEN{{{";
        let salvaged = CrashDoctor::parse_or_recover_flags(broken_with_sfflag, &cfg);
        assert_eq!(salvaged.get("SFFlagSalvaged"), Some(&serde_json::json!("True")));
        assert_eq!(salvaged.get("SFIntCounter"), Some(&serde_json::json!(7)));

        // 5. auto_repair removes ALL case-variants of DFIntTaskSchedulerTargetFps and counts >= 2147483647 clamp
        let mut repair_cfg = AppConfig::default();
        let mut dup_fps = r#"{"DFIntTaskSchedulerTargetFps": 2147483647, "dfinttaskschedulertargetfps": 60}"#.to_string();
        let rep = CrashDoctor::auto_repair(&mut repair_cfg, &mut dup_fps);
        assert!(rep.repaired_issues >= 1);
        assert!(rep.details.iter().any(|d| d.contains("2147483647")));
        let repaired_map: serde_json::Map<String, Value> = serde_json::from_str(&dup_fps).unwrap();
        assert_eq!(repaired_map.len(), 1);
        assert_eq!(
            repaired_map.get("DFIntTaskSchedulerTargetFps"),
            Some(&serde_json::json!(crate::config::UNLIMITED_FPS))
        );
    }

    #[test]
    fn test_inspect_recent_logs_skips_crashhandler_and_requires_same_line_non_output_byfron() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_cd_filter_logs_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // 1. CrashHandler log containing 0xC0000005 must be skipped
        std::fs::write(
            dir.join("0.751_Player_CrashHandler_last.log"),
            "[FLog::Error] 0xC0000005\n",
        )
        .unwrap();

        // 2. Lua [FLog::Output] print mentioning Byfron tamper and cross-line separate mentions must NOT match
        std::fs::write(
            dir.join("0.751_Player_clean_last.log"),
            "[FLog::Output] Hyperion security error tamper test\n\
             [FLog::Info] Byfron initialized\n\
             [FLog::Info] No violation found\n",
        )
        .unwrap();
        assert!(CrashDoctor::inspect_recent_logs_for_crashes(Some(&dir)).is_none());

        // 3. Same-line non-Output Byfron/Hyperion tamper MUST match
        std::fs::write(
            dir.join("0.751_Player_real_last.log"),
            "[FLog::Error] Hyperion tamper detected\n",
        )
        .unwrap();
        let hit = CrashDoctor::inspect_recent_logs_for_crashes(Some(&dir))
            .expect("Same-line engine Hyperion tamper must be detected");
        assert!(hit.contains("Byfron/Hyperion"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
