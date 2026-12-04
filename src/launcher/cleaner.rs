use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use crate::config::{AppConfig, Paths};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CleanOptions {
    pub clean_logs: bool,
    pub clean_http_cache: bool,
    pub clean_crash_dumps: bool,
    pub log_retention_days: u32,
}

impl Default for CleanOptions {
    fn default() -> Self {
        Self {
            clean_logs: true,
            clean_http_cache: true,
            clean_crash_dumps: true,
            log_retention_days: 1,
        }
    }
}

impl CleanOptions {
    pub fn from_config(config: &AppConfig) -> Self {
        Self {
            clean_logs: config.clean_logs,
            clean_http_cache: config.clean_http_cache,
            clean_crash_dumps: config.clean_crash_dumps,
            log_retention_days: config.log_retention_days,
        }
    }

    pub fn log_max_age(&self) -> Duration {
        Duration::from_secs((self.log_retention_days as u64).saturating_mul(86_400))
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanerReport {
    pub stale_log_bytes: u64,
    pub stale_log_count: usize,
    pub http_cache_bytes: u64,
    pub http_cache_count: usize,
    pub crash_dump_bytes: u64,
    pub crash_dump_count: usize,
    pub total_bytes: u64,
    pub total_files: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanerResult {
    pub bytes_freed: u64,
    pub files_deleted: usize,
    pub skipped_files: usize,
    pub errors: Vec<String>,
}

pub struct RobloxCleaner;

impl RobloxCleaner {
    /// Formats raw byte count into human-readable representation (e.g. "124.5 MB", "42.0 KB")
    pub fn format_bytes(bytes: u64) -> String {
        const KB: u64 = 1024;
        const MB: u64 = 1024 * 1024;
        const GB: u64 = 1024 * 1024 * 1024;

        if bytes >= GB {
            format!("{:.2} GB", bytes as f64 / GB as f64)
        } else if bytes >= MB {
            format!("{:.1} MB", bytes as f64 / MB as f64)
        } else if bytes >= KB {
            format!("{:.1} KB", bytes as f64 / KB as f64)
        } else {
            format!("{} B", bytes)
        }
    }

    /// Verifies if a path is safe to delete. Strictly prevents deletion of critical files.
    pub fn is_safe_to_delete(path: &Path) -> bool {
        let path_str = path.to_string_lossy();
        let lower = path_str.to_lowercase();

        // Critical safety checks: NEVER delete configuration, credentials, session storage, or binaries
        if lower.contains("clientappsettings.json")
            || lower.contains("appsettings.xml")
            || lower.contains("globalbasicsettings")
            || lower.contains("globalsettings")
            || lower.contains("analysticssettings")
            || lower.contains("appstorage.json")
            || lower.ends_with("frm.cfg")
            || lower.ends_with(".exe")
            || lower.ends_with(".dll")
            || lower.contains("robloxcookies.dat")
            || lower.contains("cookie")
            || lower.contains("credentials")
        {
            return false;
        }

        // Never delete entire Versions folder
        if lower.ends_with("\\versions") || lower.ends_with("/versions") || lower == "versions" {
            return false;
        }

        true
    }

    /// Identifies log files eligible for purging (older than max_age or stale).
    /// Skips files actively claimed by running Roblox sessions or locked by another process.
    pub fn is_stale_log(path: &Path, max_age: Duration) -> bool {
        if !Self::is_safe_to_delete(path) {
            return false;
        }

        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !extension.eq_ignore_ascii_case("log") && !extension.eq_ignore_ascii_case("txt") {
            return false;
        }

        // Check file age
        if let Ok(metadata) = fs::metadata(path) {
            if let Ok(modified) = metadata.modified() {
                if let Ok(elapsed) = SystemTime::now().duration_since(modified) {
                    if elapsed >= max_age {
                        // Check if file is currently open by attempting to open with write permission
                        return fs::OpenOptions::new().write(true).open(path).is_ok();
                    }
                }
            }
        }
        false
    }

    /// Scans Roblox directory and calculates disk space reclaimable from temporary caches
    #[allow(dead_code)]
    pub fn analyze_cache(base_dir: Option<&Path>) -> CleanerReport {
        Self::analyze_selective(base_dir, CleanOptions::default())
    }

    pub fn analyze_cache_with_config(base_dir: Option<&Path>, config: &AppConfig) -> CleanerReport {
        Self::analyze_selective(base_dir, CleanOptions::from_config(config))
    }

    pub fn analyze_selective(base_dir: Option<&Path>, opts: CleanOptions) -> CleanerReport {
        let roblox_root = base_dir.map(PathBuf::from).unwrap_or_else(Paths::roblox_dir);
        let mut report = CleanerReport::default();
        let max_log_age = opts.log_max_age();

        // 1. Logs directory (only touch host Bloxstrap\Logs when base_dir is None)
        if opts.clean_logs {
            let mut logs_dirs = vec![roblox_root.join("logs")];
            if base_dir.is_none() {
                logs_dirs.push(Paths::local_app_data().join("Bloxstrap").join("Logs"));
            }

            for logs_dir in &logs_dirs {
                if logs_dir.exists() {
                    if let Ok(entries) = fs::read_dir(logs_dir) {
                        for entry in entries.flatten() {
                            let path = entry.path();
                            if path.is_file() && Self::is_stale_log(&path, max_log_age) {
                                if let Ok(meta) = entry.metadata() {
                                    report.stale_log_bytes += meta.len();
                                    report.stale_log_count += 1;
                                }
                            }
                        }
                    }
                }
            }
        }

        // 2. HTTP and texture cache directories
        if opts.clean_http_cache {
            let cache_dirs = [
                roblox_root.join("http"),
                roblox_root.join("rbx-storage"),
                roblox_root.join("Downloads"),
                roblox_root.join("LocalStorage"),
            ];

            for cache_dir in &cache_dirs {
                if cache_dir.exists() {
                    Self::accumulate_dir_size(cache_dir, &mut report.http_cache_bytes, &mut report.http_cache_count);
                }
            }
        }

        // 3. Crash dumps (*.dmp, *.mdmp)
        if opts.clean_crash_dumps {
            Self::scan_crash_dumps(&roblox_root, &mut report.crash_dump_bytes, &mut report.crash_dump_count);
        }

        report.total_bytes = report.stale_log_bytes + report.http_cache_bytes + report.crash_dump_bytes;
        report.total_files = report.stale_log_count + report.http_cache_count + report.crash_dump_count;

        report
    }

    #[allow(dead_code)]
    fn accumulate_dir_size(dir: &Path, total_bytes: &mut u64, total_files: &mut usize) {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() && Self::is_safe_to_delete(&path) {
                    if let Ok(meta) = entry.metadata() {
                        *total_bytes += meta.len();
                        *total_files += 1;
                    }
                } else if path.is_dir() && Self::is_safe_to_delete(&path) {
                    Self::accumulate_dir_size(&path, total_bytes, total_files);
                }
            }
        }
    }

    #[allow(dead_code)]
    fn scan_crash_dumps(dir: &Path, total_bytes: &mut u64, total_files: &mut usize) {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                    if (ext.eq_ignore_ascii_case("dmp") || ext.eq_ignore_ascii_case("mdmp"))
                        && Self::is_safe_to_delete(&path)
                    {
                        if let Ok(meta) = entry.metadata() {
                            *total_bytes += meta.len();
                            *total_files += 1;
                        }
                    }
                } else if path.is_dir() && Self::is_safe_to_delete(&path) {
                    // Do not recurse into Versions
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if !name.eq_ignore_ascii_case("versions") {
                        Self::scan_crash_dumps(&path, total_bytes, total_files);
                    }
                }
            }
        }
    }

    /// Safely cleans stale logs, cache files, and crash dumps.
    /// Handles locked files gracefully by skipping them without interrupting the clean operation.
    #[allow(dead_code)]
    pub fn clean(base_dir: Option<&Path>) -> CleanerResult {
        Self::clean_selective(base_dir, CleanOptions::default())
    }

    /// Cleans cache and logs older than the specified max_log_age threshold
    #[allow(dead_code)]
    pub fn clean_with_age(base_dir: Option<&Path>, max_log_age: Duration) -> CleanerResult {
        Self::clean_with_age_selective(base_dir, max_log_age, true, true, true)
    }

    pub fn clean_with_config(base_dir: Option<&Path>, config: &AppConfig) -> CleanerResult {
        Self::clean_selective(base_dir, CleanOptions::from_config(config))
    }

    pub fn clean_selective(base_dir: Option<&Path>, opts: CleanOptions) -> CleanerResult {
        Self::clean_with_age_selective(
            base_dir,
            opts.log_max_age(),
            opts.clean_logs,
            opts.clean_http_cache,
            opts.clean_crash_dumps,
        )
    }

    pub fn run_auto_clean_on_launch(base_dir: Option<&Path>, config: &AppConfig) -> Option<CleanerResult> {
        if !config.auto_clean_on_launch {
            return None;
        }
        if base_dir.is_none() && crate::launcher::gpu_driver::is_test_harness_active() {
            return None;
        }
        Some(Self::clean_with_config(base_dir, config))
    }

    pub fn run_auto_clean_on_exit(base_dir: Option<&Path>, config: &AppConfig) -> Option<CleanerResult> {
        if !config.auto_clean_on_exit {
            return None;
        }
        if base_dir.is_none() && crate::launcher::gpu_driver::is_test_harness_active() {
            return None;
        }
        Some(Self::clean_with_config(base_dir, config))
    }

    fn clean_with_age_selective(
        base_dir: Option<&Path>,
        max_log_age: Duration,
        clean_logs: bool,
        clean_http_cache: bool,
        clean_crash_dumps: bool,
    ) -> CleanerResult {
        let roblox_root = base_dir.map(PathBuf::from).unwrap_or_else(Paths::roblox_dir);
        let mut result = CleanerResult::default();

        // 1. Clean Stale Logs (only touch host Bloxstrap\Logs when base_dir is None)
        if clean_logs {
            let mut logs_dirs = vec![roblox_root.join("logs")];
            if base_dir.is_none() {
                logs_dirs.push(Paths::local_app_data().join("Bloxstrap").join("Logs"));
            }

            for logs_dir in &logs_dirs {
                if logs_dir.exists() {
                    if let Ok(entries) = fs::read_dir(logs_dir) {
                        for entry in entries.flatten() {
                            let path = entry.path();
                            if path.is_file() && Self::is_stale_log(&path, max_log_age) {
                                if let Ok(meta) = entry.metadata() {
                                    let size = meta.len();
                                    if fs::remove_file(&path).is_ok() {
                                        result.bytes_freed += size;
                                        result.files_deleted += 1;
                                    } else {
                                        result.skipped_files += 1;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 2. Clean HTTP texture/asset cache
        if clean_http_cache {
            let cache_dirs = [
                roblox_root.join("http"),
                roblox_root.join("rbx-storage"),
                roblox_root.join("Downloads"),
                roblox_root.join("LocalStorage"),
            ];

            for cache_dir in &cache_dirs {
                if cache_dir.exists() {
                    Self::clean_dir_contents(cache_dir, &mut result);
                }
            }
        }

        // 3. Clean Crash Dumps
        if clean_crash_dumps {
            Self::clean_crash_dumps(&roblox_root, &mut result);
        }

        result
    }

    fn clean_dir_contents(dir: &Path, result: &mut CleanerResult) {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    if Self::is_safe_to_delete(&path) {
                        if let Ok(meta) = entry.metadata() {
                            let size = meta.len();
                            if fs::remove_file(&path).is_ok() {
                                result.bytes_freed += size;
                                result.files_deleted += 1;
                            } else {
                                result.skipped_files += 1;
                            }
                        }
                    }
                } else if path.is_dir() && Self::is_safe_to_delete(&path) {
                    Self::clean_dir_contents(&path, result);
                    // Remove directory if empty
                    let _ = fs::remove_dir(&path);
                }
            }
        }
    }

    fn clean_crash_dumps(dir: &Path, result: &mut CleanerResult) {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                    if (ext.eq_ignore_ascii_case("dmp") || ext.eq_ignore_ascii_case("mdmp"))
                        && Self::is_safe_to_delete(&path)
                    {
                        if let Ok(meta) = entry.metadata() {
                            let size = meta.len();
                            if fs::remove_file(&path).is_ok() {
                                result.bytes_freed += size;
                                result.files_deleted += 1;
                            } else {
                                result.skipped_files += 1;
                            }
                        }
                    }
                } else if path.is_dir() && Self::is_safe_to_delete(&path) {
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if !name.eq_ignore_ascii_case("versions") {
                        Self::clean_crash_dumps(&path, result);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_bytes() {
        assert_eq!(RobloxCleaner::format_bytes(500), "500 B");
        assert_eq!(RobloxCleaner::format_bytes(2048), "2.0 KB");
        assert_eq!(RobloxCleaner::format_bytes(1048576 * 10), "10.0 MB");
        assert_eq!(RobloxCleaner::format_bytes(1073741824 * 3), "3.00 GB");
    }

    #[test]
    fn test_is_safe_to_delete_whitelist() {
        // Must reject critical configuration and executables
        assert!(!RobloxCleaner::is_safe_to_delete(Path::new("C:\\Roblox\\ClientSettings\\ClientAppSettings.json")));
        assert!(!RobloxCleaner::is_safe_to_delete(Path::new("C:\\Roblox\\AppSettings.xml")));
        assert!(!RobloxCleaner::is_safe_to_delete(Path::new("C:\\Roblox\\RobloxPlayerBeta.exe")));
        assert!(!RobloxCleaner::is_safe_to_delete(Path::new("C:\\Roblox\\RobloxCookies.dat")));
        assert!(!RobloxCleaner::is_safe_to_delete(Path::new("C:\\Roblox\\Versions")));

        // Must allow temporary logs, cache, and crash dumps
        assert!(RobloxCleaner::is_safe_to_delete(Path::new("C:\\Roblox\\logs\\0.600.0_abcdef.log")));
        assert!(RobloxCleaner::is_safe_to_delete(Path::new("C:\\Roblox\\http\\temp_asset.tmp")));
        assert!(RobloxCleaner::is_safe_to_delete(Path::new("C:\\Roblox\\crash_dump.dmp")));
    }

    #[test]
    fn test_cleaner_mock_execution() {
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_cleaner_test_{}", std::process::id()));
        let logs_dir = temp_dir.join("logs");
        let http_dir = temp_dir.join("http");
        let client_settings_dir = temp_dir.join("ClientSettings");
        fs::create_dir_all(&logs_dir).unwrap();
        fs::create_dir_all(&http_dir).unwrap();
        fs::create_dir_all(&client_settings_dir).unwrap();

        // 1. Create a dummy crash dump
        let dmp_file = temp_dir.join("crash.dmp");
        fs::write(&dmp_file, vec![0u8; 1024]).unwrap();

        // 2. Create http cache files
        let cache_file = http_dir.join("cached_texture.dat");
        fs::write(&cache_file, vec![1u8; 2048]).unwrap();

        // 3. Create ClientAppSettings.json (MUST NOT BE DELETED!)
        let settings_file = client_settings_dir.join("ClientAppSettings.json");
        fs::write(&settings_file, r#"{"DFIntTaskSchedulerTargetFps": 240}"#).unwrap();

        // Run analysis
        let report = RobloxCleaner::analyze_cache(Some(&temp_dir));
        assert!(report.crash_dump_count >= 1);
        assert!(report.http_cache_count >= 1);
        assert!(report.total_bytes >= 3072);

        // Run cleaning
        let res = RobloxCleaner::clean(Some(&temp_dir));
        assert!(res.files_deleted >= 2);
        assert!(res.bytes_freed >= 3072);

        // Critical check: ClientAppSettings.json must still exist!
        assert!(settings_file.exists());
        assert_eq!(fs::read_to_string(&settings_file).unwrap(), r#"{"DFIntTaskSchedulerTargetFps": 240}"#);

        // Cleaned files should be gone
        assert!(!dmp_file.exists());
        assert!(!cache_file.exists());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_clean_selective_categories_and_retention_age() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_cleaner_selective_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        let logs_dir = temp_dir.join("logs");
        let http_dir = temp_dir.join("http");
        fs::create_dir_all(&logs_dir).unwrap();
        fs::create_dir_all(&http_dir).unwrap();

        let log_file = logs_dir.join("fresh.log");
        let cache_file = http_dir.join("asset.bin");
        let dmp_file = temp_dir.join("crash.dmp");
        fs::write(&log_file, b"logdata").unwrap();
        fs::write(&cache_file, b"cachedata").unwrap();
        fs::write(&dmp_file, b"dumpdata").unwrap();

        // Overflow safety on log_max_age
        let max_opts = CleanOptions {
            log_retention_days: u32::MAX,
            ..Default::default()
        };
        assert_eq!(
            max_opts.log_max_age(),
            Duration::from_secs((u32::MAX as u64) * 86_400)
        );

        // Clean only crash dumps first
        let only_dumps = CleanOptions {
            clean_logs: false,
            clean_http_cache: false,
            clean_crash_dumps: true,
            log_retention_days: 0,
        };
        let rep = RobloxCleaner::analyze_selective(Some(&temp_dir), only_dumps);
        assert_eq!(rep.crash_dump_count, 1);
        assert_eq!(rep.http_cache_count, 0);
        assert_eq!(rep.stale_log_count, 0);

        let res = RobloxCleaner::clean_selective(Some(&temp_dir), only_dumps);
        assert_eq!(res.files_deleted, 1);
        assert!(!dmp_file.exists());
        assert!(cache_file.exists());
        assert!(log_file.exists());

        // Clean only logs with retention 0d
        let only_logs_0d = CleanOptions {
            clean_logs: true,
            clean_http_cache: false,
            clean_crash_dumps: false,
            log_retention_days: 0,
        };
        let res_logs = RobloxCleaner::clean_selective(Some(&temp_dir), only_logs_0d);
        assert_eq!(res_logs.files_deleted, 1);
        assert!(!log_file.exists());
        assert!(cache_file.exists());

        // Auto-clean respects flags & None safety guard under test harness
        let mut cfg = AppConfig::default();
        cfg.auto_clean_on_launch = true;
        cfg.auto_clean_on_exit = true;
        assert!(RobloxCleaner::run_auto_clean_on_launch(None, &cfg).is_none());
        assert!(RobloxCleaner::run_auto_clean_on_exit(None, &cfg).is_none());
        let res_sb = RobloxCleaner::run_auto_clean_on_exit(Some(&temp_dir), &cfg).unwrap();
        assert_eq!(res_sb.files_deleted, 1);
        assert!(!cache_file.exists());

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
