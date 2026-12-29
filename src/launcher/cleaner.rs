use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};
use crate::config::{AppConfig, Paths};

const MAX_CLEANER_RECURSION_DEPTH: usize = 32;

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

    fn is_reparse_point_or_symlink(meta: &fs::Metadata) -> bool {
        if meta.file_type().is_symlink() {
            return true;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
            if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                return true;
            }
        }
        false
    }

    fn symlink_meta_if_real(path: &Path) -> Option<fs::Metadata> {
        let meta = fs::symlink_metadata(path).ok()?;
        if Self::is_reparse_point_or_symlink(&meta) {
            return None;
        }
        Some(meta)
    }

    fn is_protected_file_name(lower_name: &str) -> bool {
        lower_name == "clientappsettings.json"
            || lower_name == "appsettings.xml"
            || lower_name == "studioappsettings.json"
            || lower_name == "ixpsettings.json"
            || lower_name.contains("globalbasicsettings")
            || lower_name.contains("globalsettings")
            || lower_name.contains("analysticssettings")
            || lower_name == "appstorage.json"
            || lower_name == "robloxcookies.dat"
            || lower_name.starts_with("rbx-storage.db")
            || lower_name.contains("assistantsettings")
            || lower_name.contains("studiomcp")
            || lower_name.contains("localstorage")
            || lower_name.contains("cookie")
            || lower_name.contains("credentials")
            || lower_name.ends_with("frm.cfg")
            || lower_name.ends_with(".exe")
            || lower_name.ends_with(".dll")
            || lower_name.ends_with(".rbxl")
            || lower_name.ends_with(".rbxm")
            || lower_name.ends_with(".rbxlx")
            || lower_name.ends_with(".rbxmx")
    }

    fn is_protected_component(lower_comp: &str) -> bool {
        lower_comp == "versions"
            || lower_comp == "localstorage"
            || lower_comp == "clientsettings"
            || lower_comp == "assistantsettings"
            || lower_comp == "studiomcp"
            || Self::is_protected_file_name(lower_comp)
    }

    /// Verifies if a path is safe to delete relative to an optional scan root,
    /// ignoring any ancestor directory names (such as a Windows username containing `"cookie"`).
    pub fn is_safe_to_delete_in_root(path: &Path, root: Option<&Path>) -> bool {
        let effective_path = root
            .and_then(|r| path.strip_prefix(r).ok())
            .unwrap_or(path);

        let normals: Vec<String> = effective_path
            .components()
            .filter_map(|c| match c {
                Component::Normal(s) => Some(s.to_string_lossy().to_ascii_lowercase()),
                _ => None,
            })
            .collect();

        if normals.is_empty() {
            return false;
        }

        // When no explicit root was supplied, skip the Windows `Users\<username>` prefix so a
        // username containing "cookie" or "credentials" does not block cleaning Roblox caches.
        let start_idx = if root.is_none()
            && normals.len() >= 2
            && normals[0] == "users"
        {
            2
        } else {
            0
        };

        for comp in &normals[start_idx..] {
            if Self::is_protected_component(comp) {
                return false;
            }
        }

        if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
            let lower_name = file_name.to_ascii_lowercase();
            if Self::is_protected_component(&lower_name) {
                return false;
            }
        }

        true
    }

    /// Verifies if a path is safe to delete. Strictly prevents deletion of critical files.
    #[allow(dead_code)]
    pub fn is_safe_to_delete(path: &Path) -> bool {
        Self::is_safe_to_delete_in_root(path, None)
    }

    fn is_stale_log_in_root(path: &Path, root: Option<&Path>, max_age: Duration) -> bool {
        if !Self::is_safe_to_delete_in_root(path, root) {
            return false;
        }

        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !extension.eq_ignore_ascii_case("log") && !extension.eq_ignore_ascii_case("txt") {
            return false;
        }

        // Read-only metadata check (rejects symlinks/reparse points, read-only logs, and avoids opening writable)
        if let Some(metadata) = Self::symlink_meta_if_real(path) {
            if metadata.is_file() && !metadata.permissions().readonly() {
                if let Ok(modified) = metadata.modified() {
                    if let Ok(elapsed) = SystemTime::now().duration_since(modified) {
                        return elapsed >= max_age;
                    }
                }
            }
        }
        false
    }

    /// Identifies log files eligible for purging (older than max_age or stale).
    /// Performs a read-only metadata check (age, extension, safety, non-symlink); locked files
    /// are naturally skipped when `fs::remove_file` fails during clean.
    #[allow(dead_code)]
    pub fn is_stale_log(path: &Path, max_age: Duration) -> bool {
        Self::is_stale_log_in_root(path, None, max_age)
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
                if let Some(dir_meta) = Self::symlink_meta_if_real(logs_dir) {
                    if dir_meta.is_dir() {
                        if let Ok(entries) = fs::read_dir(logs_dir) {
                            for entry in entries.flatten() {
                                let path = entry.path();
                                if let Some(meta) = Self::symlink_meta_if_real(&path) {
                                    if meta.is_file()
                                        && Self::is_stale_log_in_root(&path, Some(logs_dir), max_log_age)
                                    {
                                        report.stale_log_bytes += meta.len();
                                        report.stale_log_count += 1;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 2. HTTP and texture cache directories (NEVER LocalStorage or Downloads)
        if opts.clean_http_cache {
            let cache_dirs = [
                roblox_root.join("http"),
                roblox_root.join("rbx-storage"),
            ];

            for cache_dir in &cache_dirs {
                if let Some(dir_meta) = Self::symlink_meta_if_real(cache_dir) {
                    if dir_meta.is_dir() {
                        Self::accumulate_dir_size(
                            cache_dir,
                            &roblox_root,
                            0,
                            &mut report.http_cache_bytes,
                            &mut report.http_cache_count,
                        );
                    }
                }
            }
        }

        // 3. Crash dumps (*.dmp, *.mdmp)
        if opts.clean_crash_dumps {
            if let Some(root_meta) = Self::symlink_meta_if_real(&roblox_root) {
                if root_meta.is_dir() {
                    Self::scan_crash_dumps(
                        &roblox_root,
                        &roblox_root,
                        0,
                        &mut report.crash_dump_bytes,
                        &mut report.crash_dump_count,
                    );
                }
            }
        }

        report.total_bytes = report.stale_log_bytes + report.http_cache_bytes + report.crash_dump_bytes;
        report.total_files = report.stale_log_count + report.http_cache_count + report.crash_dump_count;

        report
    }

    #[allow(dead_code)]
    fn accumulate_dir_size(
        dir: &Path,
        root: &Path,
        depth: usize,
        total_bytes: &mut u64,
        total_files: &mut usize,
    ) {
        if depth > MAX_CLEANER_RECURSION_DEPTH {
            return;
        }
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(meta) = Self::symlink_meta_if_real(&path) else {
                    continue;
                };
                if !Self::is_safe_to_delete_in_root(&path, Some(root)) {
                    continue;
                }
                if meta.is_file() {
                    *total_bytes += meta.len();
                    *total_files += 1;
                } else if meta.is_dir() {
                    Self::accumulate_dir_size(&path, root, depth + 1, total_bytes, total_files);
                }
            }
        }
    }

    #[allow(dead_code)]
    fn scan_crash_dumps(
        dir: &Path,
        root: &Path,
        depth: usize,
        total_bytes: &mut u64,
        total_files: &mut usize,
    ) {
        if depth > MAX_CLEANER_RECURSION_DEPTH {
            return;
        }
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(meta) = Self::symlink_meta_if_real(&path) else {
                    continue;
                };
                if meta.is_file() {
                    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                    if (ext.eq_ignore_ascii_case("dmp") || ext.eq_ignore_ascii_case("mdmp"))
                        && Self::is_safe_to_delete_in_root(&path, Some(root))
                    {
                        *total_bytes += meta.len();
                        *total_files += 1;
                    }
                } else if meta.is_dir() && Self::is_safe_to_delete_in_root(&path, Some(root)) {
                    // Do not recurse into Versions
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if !name.eq_ignore_ascii_case("versions") {
                        Self::scan_crash_dumps(&path, root, depth + 1, total_bytes, total_files);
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

    /// Launch-time auto-clean variant that preserves `http/` and `rbx-storage/` asset caches
    /// (`clean_http_cache: false`) while cleaning stale logs and crash dumps so launching Roblox
    /// never wipes 133+ MB of cached meshes/textures while the client is booting.
    #[allow(dead_code)]
    pub fn run_auto_clean_on_launch_preserve_asset_cache(
        base_dir: Option<&Path>,
        config: &AppConfig,
    ) -> Option<CleanerResult> {
        if !config.auto_clean_on_launch {
            return None;
        }
        if base_dir.is_none() && crate::launcher::gpu_driver::is_test_harness_active() {
            return None;
        }
        let mut opts = CleanOptions::from_config(config);
        opts.clean_http_cache = false;
        Some(Self::clean_selective(base_dir, opts))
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
                if let Some(dir_meta) = Self::symlink_meta_if_real(logs_dir) {
                    if dir_meta.is_dir() {
                        if let Ok(entries) = fs::read_dir(logs_dir) {
                            for entry in entries.flatten() {
                                let path = entry.path();
                                let Some(meta) = Self::symlink_meta_if_real(&path) else {
                                    result.skipped_files += 1;
                                    continue;
                                };
                                if meta.is_file()
                                    && Self::is_stale_log_in_root(&path, Some(logs_dir), max_log_age)
                                {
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

        // 2. Clean HTTP texture/asset cache (NEVER LocalStorage or Downloads)
        if clean_http_cache {
            let live_roblox_active = base_dir.is_none()
                && (crate::launcher::process::is_roblox_running()
                    || crate::launcher::process::is_roblox_studio_running());

            if !live_roblox_active {
                let http_dir = roblox_root.join("http");
                if let Some(dir_meta) = Self::symlink_meta_if_real(&http_dir) {
                    if dir_meta.is_dir() {
                        Self::clean_dir_contents(&http_dir, &roblox_root, 0, &mut result);
                    }
                }

                // Only clean rbx-storage when its SQLite index (rbx-storage.db) is unlocked and
                // removed cleanly together with -wal/-shm so SQLite never desyncs from blobs.
                let rbx_storage_dir = roblox_root.join("rbx-storage");
                if let Some(dir_meta) = Self::symlink_meta_if_real(&rbx_storage_dir) {
                    if dir_meta.is_dir() {
                        let db_main = roblox_root.join("rbx-storage.db");
                        let db_ok = match fs::symlink_metadata(&db_main) {
                            Ok(meta) => {
                                if Self::is_reparse_point_or_symlink(&meta) || !meta.is_file() {
                                    result.skipped_files += 1;
                                    false
                                } else {
                                    let size = meta.len();
                                    if fs::remove_file(&db_main).is_ok() {
                                        result.bytes_freed += size;
                                        result.files_deleted += 1;
                                        for sidecar in ["rbx-storage.db-wal", "rbx-storage.db-shm"] {
                                            let sc_path = roblox_root.join(sidecar);
                                            if let Some(sc_meta) = Self::symlink_meta_if_real(&sc_path) {
                                                if sc_meta.is_file() {
                                                    let sc_size = sc_meta.len();
                                                    if fs::remove_file(&sc_path).is_ok() {
                                                        result.bytes_freed += sc_size;
                                                        result.files_deleted += 1;
                                                    } else {
                                                        result.skipped_files += 1;
                                                    }
                                                }
                                            }
                                        }
                                        true
                                    } else {
                                        result.skipped_files += 1;
                                        false
                                    }
                                }
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
                            Err(_) => {
                                result.skipped_files += 1;
                                false
                            }
                        };

                        if db_ok {
                            Self::clean_dir_contents(&rbx_storage_dir, &roblox_root, 0, &mut result);
                        }
                    }
                }
            }
        }

        // 3. Clean Crash Dumps
        if clean_crash_dumps {
            if let Some(root_meta) = Self::symlink_meta_if_real(&roblox_root) {
                if root_meta.is_dir() {
                    Self::clean_crash_dumps(&roblox_root, &roblox_root, 0, &mut result);
                }
            }
        }

        result
    }

    fn clean_dir_contents(dir: &Path, root: &Path, depth: usize, result: &mut CleanerResult) {
        if depth > MAX_CLEANER_RECURSION_DEPTH {
            return;
        }
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(meta) = Self::symlink_meta_if_real(&path) else {
                    result.skipped_files += 1;
                    continue;
                };
                if meta.is_file() {
                    if Self::is_safe_to_delete_in_root(&path, Some(root)) {
                        let size = meta.len();
                        if fs::remove_file(&path).is_ok() {
                            result.bytes_freed += size;
                            result.files_deleted += 1;
                        } else {
                            result.skipped_files += 1;
                        }
                    }
                } else if meta.is_dir() && Self::is_safe_to_delete_in_root(&path, Some(root)) {
                    Self::clean_dir_contents(&path, root, depth + 1, result);
                    // Remove directory if empty
                    let _ = fs::remove_dir(&path);
                }
            }
        }
    }

    fn clean_crash_dumps(dir: &Path, root: &Path, depth: usize, result: &mut CleanerResult) {
        if depth > MAX_CLEANER_RECURSION_DEPTH {
            return;
        }
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(meta) = Self::symlink_meta_if_real(&path) else {
                    result.skipped_files += 1;
                    continue;
                };
                if meta.is_file() {
                    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                    if (ext.eq_ignore_ascii_case("dmp") || ext.eq_ignore_ascii_case("mdmp"))
                        && Self::is_safe_to_delete_in_root(&path, Some(root))
                    {
                        let size = meta.len();
                        if fs::remove_file(&path).is_ok() {
                            result.bytes_freed += size;
                            result.files_deleted += 1;
                        } else {
                            result.skipped_files += 1;
                        }
                    }
                } else if meta.is_dir() && Self::is_safe_to_delete_in_root(&path, Some(root)) {
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if !name.eq_ignore_ascii_case("versions") {
                        Self::clean_crash_dumps(&path, root, depth + 1, result);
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

    #[test]
    fn test_run_auto_clean_on_launch_preserve_asset_cache_keeps_http_and_rbx_storage() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_cleaner_preserve_assets_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        let logs_dir = temp_dir.join("logs");
        let http_dir = temp_dir.join("http");
        let rbx_storage_dir = temp_dir.join("rbx-storage");
        fs::create_dir_all(&logs_dir).unwrap();
        fs::create_dir_all(&http_dir).unwrap();
        fs::create_dir_all(&rbx_storage_dir).unwrap();

        let log_file = logs_dir.join("stale.log");
        let dmp_file = temp_dir.join("crash.dmp");
        let http_file = http_dir.join("mesh_cache.bin");
        let storage_file = rbx_storage_dir.join("tex_cache.bin");
        fs::write(&log_file, b"oldlog").unwrap();
        fs::write(&dmp_file, b"dump").unwrap();
        fs::write(&http_file, b"cached-mesh").unwrap();
        fs::write(&storage_file, b"cached-tex").unwrap();

        let mut cfg = AppConfig::default();
        cfg.auto_clean_on_launch = false;
        cfg.clean_logs = true;
        cfg.clean_http_cache = true;
        cfg.clean_crash_dumps = true;
        cfg.log_retention_days = 0;

        assert!(
            RobloxCleaner::run_auto_clean_on_launch_preserve_asset_cache(Some(&temp_dir), &cfg)
                .is_none()
        );

        cfg.auto_clean_on_launch = true;
        assert!(
            RobloxCleaner::run_auto_clean_on_launch_preserve_asset_cache(None, &cfg).is_none()
        );

        let res =
            RobloxCleaner::run_auto_clean_on_launch_preserve_asset_cache(Some(&temp_dir), &cfg)
                .expect("preserve-asset-cache auto-clean should run on explicit dir");
        assert_eq!(res.files_deleted, 2);
        assert!(!log_file.exists());
        assert!(!dmp_file.exists());
        assert!(http_file.is_file(), "http asset cache must be preserved");
        assert!(
            storage_file.is_file(),
            "rbx-storage asset cache must be preserved"
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_cleaner_preserves_localstorage_downloads_protected_files_and_cookie_base_path() {
        // Base path intentionally contains "cookie" to verify ancestor path names never break cleaning
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_cookie_user_cleaner_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        let http_dir = temp_dir.join("http");
        let rbx_storage_dir = temp_dir.join("rbx-storage");
        let local_storage_dir = temp_dir.join("LocalStorage");
        let downloads_dir = temp_dir.join("Downloads");
        fs::create_dir_all(&http_dir).unwrap();
        fs::create_dir_all(&rbx_storage_dir).unwrap();
        fs::create_dir_all(&local_storage_dir).unwrap();
        fs::create_dir_all(&downloads_dir).unwrap();

        let http_asset = http_dir.join("tex.bin");
        let storage_blob = rbx_storage_dir.join("blob.bin");
        let storage_db = temp_dir.join("rbx-storage.db");
        let storage_wal = temp_dir.join("rbx-storage.db-wal");
        let local_storage_file = local_storage_dir.join("appStorage.json");
        let local_storage_extra = local_storage_dir.join("session.db");
        let download_file = downloads_dir.join("exported_model.rbxm");
        let studio_settings = temp_dir.join("StudioAppSettings.json");
        let ixp_settings = temp_dir.join("IXPSettings.json");
        let place_file = temp_dir.join("MyGame.rbxl");

        fs::write(&http_asset, b"httpcache").unwrap();
        fs::write(&storage_blob, b"blobdata").unwrap();
        fs::write(&storage_db, b"sqlitedb").unwrap();
        fs::write(&storage_wal, b"waldata").unwrap();
        fs::write(&local_storage_file, b"{}").unwrap();
        fs::write(&local_storage_extra, b"keep").unwrap();
        fs::write(&download_file, b"rbxm").unwrap();
        fs::write(&studio_settings, b"{}").unwrap();
        fs::write(&ixp_settings, b"{}").unwrap();
        fs::write(&place_file, b"rbxl").unwrap();

        // Verify standalone username containing "cookie" / "credentials" is safe, while protected files are blocked
        assert!(RobloxCleaner::is_safe_to_delete(Path::new(
            "C:\\Users\\cookie_monster\\AppData\\Local\\Roblox\\logs\\0.750_Player.log"
        )));
        assert!(!RobloxCleaner::is_safe_to_delete(Path::new(
            "C:\\Roblox\\StudioAppSettings.json"
        )));
        assert!(!RobloxCleaner::is_safe_to_delete(Path::new(
            "C:\\Roblox\\IXPSettings.json"
        )));
        assert!(!RobloxCleaner::is_safe_to_delete(Path::new(
            "C:\\Roblox\\LocalStorage\\data.bin"
        )));
        assert!(!RobloxCleaner::is_safe_to_delete(Path::new(
            "C:\\Roblox\\AssistantSettings.json"
        )));
        assert!(!RobloxCleaner::is_safe_to_delete(Path::new(
            "C:\\Roblox\\StudioMCP\\config.json"
        )));
        assert!(!RobloxCleaner::is_safe_to_delete(Path::new(
            "C:\\Roblox\\Place.rbxl"
        )));
        assert!(!RobloxCleaner::is_safe_to_delete(Path::new(
            "C:\\Roblox\\Place.rbxlx"
        )));
        assert!(!RobloxCleaner::is_safe_to_delete(Path::new(
            "C:\\Roblox\\Model.rbxm"
        )));
        assert!(!RobloxCleaner::is_safe_to_delete(Path::new(
            "C:\\Roblox\\Model.rbxmx"
        )));

        // Analysis must NOT count LocalStorage or Downloads
        let report = RobloxCleaner::analyze_cache(Some(&temp_dir));
        assert_eq!(report.http_cache_count, 2);

        // Cleaning cleans http + rbx-storage (+ SQLite db/wal together) even under a "cookie" base path,
        // while leaving LocalStorage, Downloads, and protected files untouched.
        let res = RobloxCleaner::clean(Some(&temp_dir));
        assert!(!http_asset.exists());
        assert!(!storage_blob.exists());
        assert!(!storage_db.exists());
        assert!(!storage_wal.exists());
        assert!(res.files_deleted >= 4);

        assert!(local_storage_file.is_file());
        assert!(local_storage_extra.is_file());
        assert!(download_file.is_file());
        assert!(studio_settings.is_file());
        assert!(ixp_settings.is_file());
        assert!(place_file.is_file());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[cfg(windows)]
    #[test]
    fn test_cleaner_skips_ntfs_junction_reparse_points() {
        let base = std::env::temp_dir().join(format!(
            "oxidestrap_cleaner_junction_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let roblox_root = base.join("roblox");
        let http_dir = roblox_root.join("http");
        let outside_dir = base.join("outside_secret");
        fs::create_dir_all(&http_dir).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();

        let outside_file = outside_dir.join("do_not_delete.bin");
        fs::write(&outside_file, b"precious_user_data").unwrap();

        let junction_path = http_dir.join("escape_link");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junction_path.to_string_lossy(),
                &outside_dir.to_string_lossy(),
            ])
            .status();

        if let Ok(st) = status {
            if st.success() {
                let report = RobloxCleaner::analyze_cache(Some(&roblox_root));
                assert_eq!(
                    report.http_cache_count, 0,
                    "Cleaner analysis must never traverse NTFS junction reparse points"
                );

                let res = RobloxCleaner::clean(Some(&roblox_root));
                assert_eq!(res.files_deleted, 0);
                assert!(res.skipped_files >= 1);
                assert!(
                    outside_file.is_file(),
                    "File behind NTFS junction must NEVER be deleted"
                );
                let _ = fs::remove_dir(&junction_path);
            }
        }

        let _ = fs::remove_dir_all(&base);
    }
}
