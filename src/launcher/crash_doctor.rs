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
    /// Scans flags and recent logs for known crash patterns and configuration conflicts
    pub fn diagnose(config: &AppConfig, live_flags_text: Option<&str>) -> DiagnosticReport {
        let mut report = DiagnosticReport::default();

        // 1. Parse current flags map from text or config
        let flags: HashMap<String, Value> = if let Some(text) = live_flags_text {
            serde_json::from_str(text).unwrap_or_else(|_| crate::fastflags::manager::FastFlagManager::generate_flags(config))
        } else {
            crate::fastflags::manager::FastFlagManager::generate_flags(config)
        };

        // 2. Check for conflicting graphics backends
        Self::check_graphics_conflicts(&flags, &mut report.issues);

        // 3. Check for deprecated or crash-prone flags
        Self::check_deprecated_flags(&flags, &mut report.issues);

        // 4. Check for invalid or dangerous task scheduler values
        Self::check_task_scheduler(&flags, &mut report.issues);

        // 5. Inspect recent Roblox log files for crash exit codes
        if let Some(log_crash) = Self::inspect_recent_logs_for_crashes(None) {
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

    fn check_graphics_conflicts(flags: &HashMap<String, Value>, issues: &mut Vec<DiagnosticIssue>) {
        let vulkan_prefer = flags.get("FFlagDebugGraphicsPreferVulkan")
            .and_then(|v| v.as_str().map(|s| s.eq_ignore_ascii_case("true")).or_else(|| v.as_bool()))
            .unwrap_or(false);

        let d3d11_prefer = flags.get("FFlagDebugGraphicsPreferD3D11")
            .and_then(|v| v.as_str().map(|s| s.eq_ignore_ascii_case("true")).or_else(|| v.as_bool()))
            .unwrap_or(false);

        let d3d11_fl10_prefer = flags.get("FFlagDebugGraphicsPreferD3D11FL10")
            .and_then(|v| v.as_str().map(|s| s.eq_ignore_ascii_case("true")).or_else(|| v.as_bool()))
            .unwrap_or(false);

        let d3d12_prefer = flags.get("FFlagDebugGraphicsPreferD3D12")
            .and_then(|v| v.as_str().map(|s| s.eq_ignore_ascii_case("true")).or_else(|| v.as_bool()))
            .unwrap_or(false);

        let vulkan_disable = flags.get("FFlagDebugGraphicsDisableVulkan")
            .and_then(|v| v.as_str().map(|s| s.eq_ignore_ascii_case("true")).or_else(|| v.as_bool()))
            .unwrap_or(false);

        // Vulkan + Direct3D 11 / 12 conflict
        if vulkan_prefer && (d3d11_prefer || d3d11_fl10_prefer || d3d12_prefer) {
            let other_api = if d3d12_prefer { "Direct3D 12" } else { "Direct3D 11" };
            let other_key = if d3d12_prefer { "FFlagDebugGraphicsPreferD3D12" } else { "FFlagDebugGraphicsPreferD3D11" };
            issues.push(DiagnosticIssue {
                severity: DiagnosticSeverity::CriticalCrashRisk,
                title: format!("Conflicting Graphics APIs (Vulkan & {} both forced)", other_api),
                description: format!("Both Vulkan and {} are set to true simultaneously, causing client crash on startup.", other_api),
                affected_keys: vec![
                    "FFlagDebugGraphicsPreferVulkan".to_string(),
                    other_key.to_string(),
                ],
                recommended_action: "Reset rendering backend to Direct3D 11 (Automatic / Default).".to_string(),
            });
        }

        // Direct3D 11 + Direct3D 12 conflict
        if (d3d11_prefer || d3d11_fl10_prefer) && d3d12_prefer {
            issues.push(DiagnosticIssue {
                severity: DiagnosticSeverity::CriticalCrashRisk,
                title: "Conflicting Graphics APIs (Direct3D 11 & Direct3D 12 both forced)".to_string(),
                description: "Both Direct3D 11 and Direct3D 12 are forced simultaneously, leading to undefined graphics driver state.".to_string(),
                affected_keys: vec![
                    "FFlagDebugGraphicsPreferD3D11".to_string(),
                    "FFlagDebugGraphicsPreferD3D12".to_string(),
                ],
                recommended_action: "Reset rendering backend to Direct3D 11 (Automatic / Default).".to_string(),
            });
        }

        // Vulkan enabled but disabled
        if vulkan_prefer && vulkan_disable {
            issues.push(DiagnosticIssue {
                severity: DiagnosticSeverity::CriticalCrashRisk,
                title: "Contradictory Vulkan Flags (PreferVulkan & DisableVulkan both true)".to_string(),
                description: "FFlagDebugGraphicsPreferVulkan and FFlagDebugGraphicsDisableVulkan are both true.".to_string(),
                affected_keys: vec![
                    "FFlagDebugGraphicsPreferVulkan".to_string(),
                    "FFlagDebugGraphicsDisableVulkan".to_string(),
                ],
                recommended_action: "Remove conflicting Vulkan flags.".to_string(),
            });
        }
    }

    fn check_deprecated_flags(flags: &HashMap<String, Value>, issues: &mut Vec<DiagnosticIssue>) {
        let deprecated_keys = [
            ("FFlagDebugGraphicsPreferOpenGL", "OpenGL backend has been completely removed in modern Roblox client; forcing it crashes immediately."),
            ("FFlagDebugDisableGpuCrashHandling", "Disables GPU timeout detection, causing hard driver hangs."),
            ("FFlagDebugForceVulkanSurface", "Deprecated experimental Vulkan surface flag known to fail window composition."),
        ];

        for (key, reason) in deprecated_keys {
            if flags.contains_key(key) {
                issues.push(DiagnosticIssue {
                    severity: DiagnosticSeverity::CriticalCrashRisk,
                    title: format!("Deprecated / Crash-Prone Flag: {}", key),
                    description: reason.to_string(),
                    affected_keys: vec![key.to_string()],
                    recommended_action: format!("Remove '{}' from ClientAppSettings.json.", key),
                });
            }
        }
    }

    fn check_task_scheduler(flags: &HashMap<String, Value>, issues: &mut Vec<DiagnosticIssue>) {
        if let Some(val) = flags.get("DFIntTaskSchedulerTargetFps") {
            let num_opt = match val {
                Value::Number(n) => n.as_i64(),
                Value::String(s) => s.parse::<i64>().ok(),
                _ => None,
            };

            match num_opt {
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

    /// Inspects the latest 5 Roblox logs for crash codes and security violations
    pub fn inspect_recent_logs_for_crashes(logs_dir: Option<&Path>) -> Option<String> {
        let dir = logs_dir.map(PathBuf::from).unwrap_or_else(Paths::roblox_logs_dir);
        if !dir.exists() {
            return None;
        }

        let mut files: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                    if ext.eq_ignore_ascii_case("log") || ext.eq_ignore_ascii_case("txt") {
                        let mtime = entry.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                        files.push((path, mtime));
                    }
                }
            }
        }

        // Sort latest first
        files.sort_by(|a, b| b.1.cmp(&a.1));

        for (path, _) in files.iter().take(5) {
            if let Ok(content) = fs::read_to_string(path) {
                let lower = content.to_lowercase();
                if lower.contains("0xc0000005") {
                    return Some("Access Violation (0xC0000005) - Invalid memory address or graphics crash".to_string());
                }
                if lower.contains("0xc000001d") {
                    return Some("Illegal Instruction (0xC000001D) - Missing CPU instruction set".to_string());
                }
                if lower.contains("byfron") || lower.contains("hyperion") {
                    if lower.contains("violation") || lower.contains("tamper") || lower.contains("security error") {
                        return Some("Anti-Cheat Security Violation (Byfron/Hyperion)".to_string());
                    }
                }
                if lower.contains("error 280") || (lower.contains("disconnection notification") && lower.contains("reason: 280")) {
                    return Some("Roblox Version Mismatch (Error 280) - Outdated client files".to_string());
                }
                if lower.contains("roblox has crashed") || lower.contains("fatal error occurred") {
                    return Some("Roblox Fatal Engine Crash".to_string());
                }
            }
        }

        None
    }

    /// Sanitizes trailing commas before closing braces/brackets without altering string literals
    pub fn sanitize_json_commas(raw: &str) -> String {
        let mut out = String::with_capacity(raw.len());
        let chars: Vec<char> = raw.chars().collect();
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

    /// Resilient JSON flag parser: preserves existing user flags even when syntax contains minor errors or trailing commas
    pub fn parse_or_recover_flags(live_flags_text: &str, config: &AppConfig) -> serde_json::Map<String, Value> {
        // 1. Standard parser
        if let Ok(Value::Object(map)) = serde_json::from_str(live_flags_text) {
            return map;
        }

        // 2. Trailing comma sanitized parser
        let sanitized = Self::sanitize_json_commas(live_flags_text);
        if let Ok(Value::Object(map)) = serde_json::from_str(&sanitized) {
            return map;
        }

        // 3. Line-by-line key/value salvage
        let mut rescued = serde_json::Map::new();
        for line in live_flags_text.lines() {
            let trimmed = line.trim().trim_end_matches(',');
            if let Some((k, v)) = trimmed.split_once(':') {
                let k_clean = k.trim().trim_matches('"').trim_matches('\'').trim();
                let v_clean = v.trim().trim_matches('"').trim_matches('\'').trim();
                if !k_clean.is_empty() && (k_clean.starts_with('F') || k_clean.starts_with('D')) {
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

        // 1. Resolve conflicting graphics flags
        let vulkan_prefer = map.get("FFlagDebugGraphicsPreferVulkan")
            .and_then(|v| v.as_str().map(|s| s.eq_ignore_ascii_case("true")).or_else(|| v.as_bool()))
            .unwrap_or(false);
        let d3d11_prefer = map.get("FFlagDebugGraphicsPreferD3D11")
            .and_then(|v| v.as_str().map(|s| s.eq_ignore_ascii_case("true")).or_else(|| v.as_bool()))
            .unwrap_or(false);
        let d3d11_fl10_prefer = map.get("FFlagDebugGraphicsPreferD3D11FL10")
            .and_then(|v| v.as_str().map(|s| s.eq_ignore_ascii_case("true")).or_else(|| v.as_bool()))
            .unwrap_or(false);
        let d3d12_prefer = map.get("FFlagDebugGraphicsPreferD3D12")
            .and_then(|v| v.as_str().map(|s| s.eq_ignore_ascii_case("true")).or_else(|| v.as_bool()))
            .unwrap_or(false);

        let has_graphics_conflict = (vulkan_prefer && (d3d11_prefer || d3d11_fl10_prefer || d3d12_prefer))
            || ((d3d11_prefer || d3d11_fl10_prefer) && d3d12_prefer);

        if has_graphics_conflict {
            if config.rendering_api == RenderingApi::Vulkan {
                map.remove("FFlagDebugGraphicsPreferD3D11");
                map.remove("FFlagDebugGraphicsPreferD3D11FL10");
                map.remove("FFlagDebugGraphicsPreferD3D12");
                map.insert("FFlagDebugGraphicsPreferVulkan".to_string(), Value::String("True".to_string()));
                map.insert("FFlagDebugGraphicsDisableVulkan".to_string(), Value::String("False".to_string()));
                report.removed_keys.push("FFlagDebugGraphicsPreferD3D11".to_string());
                if d3d12_prefer {
                    report.removed_keys.push("FFlagDebugGraphicsPreferD3D12".to_string());
                }
                report.details.push("Resolved Graphics API conflict: Preserved Vulkan and removed conflicting DirectX flags.".to_string());
                report.repaired_issues += 1;
            } else {
                // Revert rendering backend to Direct3D 11 safe default
                map.remove("FFlagDebugGraphicsPreferVulkan");
                map.remove("FFlagDebugGraphicsDisableVulkan");
                map.remove("FFlagDebugGraphicsPreferD3D12");
                map.insert("FFlagDebugGraphicsPreferD3D11".to_string(), Value::String("True".to_string()));
                config.rendering_api = RenderingApi::Direct3D11;
                report.removed_keys.push("FFlagDebugGraphicsPreferVulkan".to_string());
                if d3d12_prefer {
                    report.removed_keys.push("FFlagDebugGraphicsPreferD3D12".to_string());
                }
                report.details.push("Resolved Graphics API conflict: Reset to Direct3D 11 safe baseline.".to_string());
                report.repaired_issues += 1;
            }
        }

        // 2. Remove contradictory Vulkan flags
        if map.get("FFlagDebugGraphicsPreferVulkan").is_some() && map.get("FFlagDebugGraphicsDisableVulkan").is_some() {
            let disable = map.get("FFlagDebugGraphicsDisableVulkan").and_then(|v| v.as_str()).unwrap_or("");
            if disable.eq_ignore_ascii_case("true") {
                if config.rendering_api == RenderingApi::Vulkan {
                    map.insert("FFlagDebugGraphicsDisableVulkan".to_string(), Value::String("False".to_string()));
                    report.details.push("Resolved contradictory Vulkan flags: Set DisableVulkan to False.".to_string());
                    report.repaired_issues += 1;
                } else {
                    map.remove("FFlagDebugGraphicsPreferVulkan");
                    report.removed_keys.push("FFlagDebugGraphicsPreferVulkan".to_string());
                    report.details.push("Removed contradictory PreferVulkan flag.".to_string());
                    report.repaired_issues += 1;
                }
            }
        }

        // 3. Remove deprecated crash-inducing flags
        let deprecated = [
            "FFlagDebugGraphicsPreferOpenGL",
            "FFlagDebugDisableGpuCrashHandling",
            "FFlagDebugForceVulkanSurface",
        ];

        for key in deprecated {
            if map.remove(key).is_some() {
                report.removed_keys.push(key.to_string());
                report.details.push(format!("Removed deprecated crash-prone flag: {}", key));
                report.repaired_issues += 1;
            }
        }

        // 4. Validate and preserve TaskScheduler FPS target
        if let Some(val) = map.get("DFIntTaskSchedulerTargetFps") {
            let num_opt = match val {
                Value::Number(n) => n.as_i64(),
                Value::String(s) => s.parse::<i64>().ok(),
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
            config.custom_flags.remove(key);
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
}
