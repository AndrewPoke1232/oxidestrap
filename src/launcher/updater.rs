use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Cursor, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use serde::Deserialize;
use zip::ZipArchive;
use crate::config::{AppState, Paths};

const PKG_STREAM_BUF_SIZE: usize = 256 * 1024;
const PKG_SMALL_INMEM_LIMIT: usize = 2 * 1024 * 1024;
const MAX_PKG_UNCOMPRESSED_BYTES: u64 = 1024 * 1024 * 1024; // 1 GiB per-package safety cap
const MAX_SELF_UPDATE_BYTES: u64 = 64 * 1024 * 1024;
const PKG_RETRY_BACKOFFS_MS: [u64; 2] = [200, 600];
const STAGING_SWEEP_MAX_AGE_SECS: u64 = 600;
static STAGING_DIR_SEQ: AtomicUsize = AtomicUsize::new(1);

fn create_download_agent(https_only: bool) -> ureq::Agent {
    let mut builder = ureq::builder()
        .max_idle_connections_per_host(8)
        .timeout_connect(std::time::Duration::from_secs(10))
        .timeout_read(std::time::Duration::from_secs(30))
        .user_agent(concat!(
            "OxideStrap/",
            env!("CARGO_PKG_VERSION"),
            " (Windows NT 10.0; Win64; x64; RobloxBootstrapper)"
        ));
    if https_only {
        builder = builder.https_only(true);
    }
    if let Ok(tls) = ureq::native_tls::TlsConnector::new() {
        builder = builder.tls_connector(std::sync::Arc::new(tls));
    }
    builder.build()
}

fn is_fallback_core_package(pkg_name: &str) -> bool {
    let lower = pkg_name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "robloxapp.zip"
            | "robloxplayer.zip"
            | "robloxstudio.zip"
            | "ssl.zip"
            | "shaders.zip"
            | "librariesqt5.zip"
            | "webview2.zip"
    ) || lower.starts_with("content-")
}

fn parse_retry_after_duration(header_val: Option<&str>) -> Option<std::time::Duration> {
    let secs = header_val?.trim().parse::<u64>().ok()?;
    Some(std::time::Duration::from_secs(secs.clamp(1, 15)))
}

fn ureq_retry_after_duration(err: &ureq::Error) -> Option<std::time::Duration> {
    match err {
        ureq::Error::Status(429, resp) => parse_retry_after_duration(resp.header("Retry-After")),
        _ => None,
    }
}

struct VersionInstallLock {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

impl VersionInstallLock {
    fn acquire(version_hash: &str) -> Result<Self, String> {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
            let mutex_name = format!(
                "Local\\OxideStrap_VersionInstall_{}\0",
                version_hash.to_ascii_lowercase()
            );
            let wide: Vec<u16> = mutex_name.encode_utf16().collect();
            unsafe {
                let handle = CreateMutexW(std::ptr::null(), 0, wide.as_ptr());
                if handle.is_null() {
                    return Err(format!(
                        "Failed to create version install mutex for {}",
                        version_hash
                    ));
                }
                let res = WaitForSingleObject(handle, 60_000);
                // 0 = WAIT_OBJECT_0, 0x80 = WAIT_ABANDONED
                if res == 0 || res == 0x80 {
                    Ok(Self { handle })
                } else {
                    CloseHandle(handle);
                    Err(format!(
                        "Another OxideStrap installation for {} is already in progress (timed out after 60s).",
                        version_hash
                    ))
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = version_hash;
            Ok(Self {})
        }
    }
}

impl Drop for VersionInstallLock {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Threading::ReleaseMutex;
            unsafe {
                if !self.handle.is_null() {
                    let _ = ReleaseMutex(self.handle);
                    CloseHandle(self.handle);
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestPackage {
    pub name: String,
    pub md5: Option<String>,
    pub packed_size: u64,
    pub unpacked_size: u64,
}

/// Parses a Roblox `rbxPkgManifest.txt` payload (standard `v0` + 4-line entries:
/// `name.zip`, `md5`, `packed_size`, `unpacked_size`) with graceful fallback to
/// `.zip`-only line lists if the manifest format varies.
pub fn parse_rbx_pkg_manifest(text: &str, skip_webview_installer: bool) -> Vec<ManifestPackage> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();

    let mut packages = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut i = 0usize;

    // Skip standard manifest version header (e.g. "v0")
    if let Some(&first) = lines.first() {
        if first.len() >= 2
            && (first.starts_with('v') || first.starts_with('V'))
            && first[1..].chars().all(|c| c.is_ascii_digit())
        {
            i = 1;
        }
    }

    let is_zip_name = |s: &str| -> bool {
        let bytes = s.as_bytes();
        bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".zip")
    };

    while i < lines.len() {
        let name = lines[i];
        let has_4_line_meta = i + 3 < lines.len()
            && !is_zip_name(lines[i + 1])
            && lines[i + 2].parse::<u64>().is_ok()
            && lines[i + 3].parse::<u64>().is_ok();

        if is_zip_name(name) {
            let (md5, packed_size, unpacked_size, step) = if has_4_line_meta {
                let raw_md5 = lines[i + 1];
                let md5 = if raw_md5.len() == 32 && raw_md5.chars().all(|c| c.is_ascii_hexdigit()) {
                    Some(raw_md5.to_ascii_lowercase())
                } else if !raw_md5.is_empty() {
                    Some(raw_md5.to_string())
                } else {
                    None
                };
                let packed = lines[i + 2].parse::<u64>().unwrap_or(0);
                let unpacked = lines[i + 3].parse::<u64>().unwrap_or(0);
                (md5, packed, unpacked, 4usize)
            } else {
                (None, 0u64, 0u64, 1usize)
            };

            let should_skip = skip_webview_installer
                && name.eq_ignore_ascii_case("WebView2RuntimeInstaller.zip");
            if !should_skip {
                let dedup_key = name.to_ascii_lowercase();
                if seen.insert(dedup_key) {
                    packages.push(ManifestPackage {
                        name: name.to_string(),
                        md5,
                        packed_size,
                        unpacked_size,
                    });
                }
            }
            i += step;
        } else if has_4_line_meta {
            // Skip non-.zip 4-line entries (e.g., RobloxPlayerLauncher.exe) cleanly
            i += 4;
        } else {
            i += 1;
        }
    }

    packages
}

/// Schedules manifest packages in Largest Processing Time (LPT) order — descending by
/// `packed_size.max(unpacked_size)` — so multi-hundred-MB archives (`RobloxStudio.zip`,
/// `RobloxApp.zip`, `LibrariesQt5.zip`, `WebView2.zip`, `content-textures2.zip`) launch at T=0.
pub fn sort_packages_lpt(packages: &mut [ManifestPackage]) {
    packages.sort_by(|a, b| {
        b.packed_size
            .max(b.unpacked_size)
            .cmp(&a.packed_size.max(a.unpacked_size))
    });
}

#[inline]
fn is_hidden_or_staging_dir_name(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .map(|s| s.starts_with('.'))
        .unwrap_or_else(|| name.to_string_lossy().starts_with('.'))
}

/// Strict production check verifying a Roblox Studio installation directory has its executable
/// and essential runtime assets (`content/`, `ssl/cacert.pem`, and `ReflectionMetadata.xml` or `shaders/`).
/// Rejects hollow/zombie directories where assets were deleted while `.exe`/DLLs remained locked.
pub fn is_studio_install_intact_strict(version_dir: &Path) -> bool {
    version_dir.join("RobloxStudioBeta.exe").is_file()
        && version_dir.join("content").is_dir()
        && version_dir.join("ssl").join("cacert.pem").is_file()
        && (version_dir.join("ReflectionMetadata.xml").is_file()
            || version_dir.join("shaders").is_dir())
}

/// Strict production check verifying a Roblox Player installation directory has its executable
/// and essential runtime assets (`content/`, `shaders/`, and `ssl/cacert.pem`).
pub fn is_player_install_intact_strict(version_dir: &Path) -> bool {
    version_dir.join("RobloxPlayerBeta.exe").is_file()
        && version_dir.join("content").is_dir()
        && version_dir.join("shaders").is_dir()
        && version_dir.join("ssl").join("cacert.pem").is_file()
}

/// Validates that a Roblox Studio installation directory is launchable.
/// In unit/E2E test harnesses, only requires `RobloxStudioBeta.exe` so synthetic mock dirs stay valid;
/// in production, enforces `is_studio_install_intact_strict`.
pub fn is_studio_install_intact(version_dir: &Path) -> bool {
    if cfg!(test) || crate::launcher::gpu_driver::is_test_harness_active() {
        return version_dir.join("RobloxStudioBeta.exe").is_file();
    }
    is_studio_install_intact_strict(version_dir)
}

/// Validates that a Roblox Player installation directory is launchable.
/// In unit/E2E test harnesses, only requires `RobloxPlayerBeta.exe` so synthetic mock dirs stay valid;
/// in production, enforces `is_player_install_intact_strict`.
pub fn is_player_install_intact(version_dir: &Path) -> bool {
    if cfg!(test) || crate::launcher::gpu_driver::is_test_harness_active() {
        return version_dir.join("RobloxPlayerBeta.exe").is_file();
    }
    is_player_install_intact_strict(version_dir)
}

struct TempFileGuard {
    path: PathBuf,
    active: bool,
}

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = fs::remove_file(&self.path);
        }
    }
}

struct TempDirGuard {
    path: PathBuf,
    active: bool,
}

impl TempDirGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PidState {
    Alive,
    Dead,
    Unknown,
}

#[cfg(windows)]
fn query_staging_owner_pid_state(pid: u32) -> PidState {
    if pid == 0 {
        return PidState::Unknown;
    }
    if pid == std::process::id() {
        return PidState::Alive;
    }
    unsafe {
        use windows_sys::Win32::Foundation::{
            CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER,
        };
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return match GetLastError() {
                ERROR_ACCESS_DENIED => PidState::Alive,
                ERROR_INVALID_PARAMETER => PidState::Dead,
                _ => PidState::Unknown,
            };
        }
        let mut exit_code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut exit_code);
        CloseHandle(handle);
        if ok == 0 {
            return PidState::Unknown;
        }
        // STILL_ACTIVE == 259
        if exit_code == 259 {
            PidState::Alive
        } else {
            PidState::Dead
        }
    }
}

#[cfg(not(windows))]
fn query_staging_owner_pid_state(pid: u32) -> PidState {
    if pid == std::process::id() {
        PidState::Alive
    } else {
        PidState::Unknown
    }
}

fn parse_staging_owner_pid(name: &str) -> Option<u32> {
    let rest = name.strip_prefix(".staging_")?;
    let (before_last, last) = rest.rsplit_once('_')?;
    let last_is_digits = !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit());
    if !last_is_digits {
        return None;
    }
    if let Some((before_prev, prev)) = before_last.rsplit_once('_') {
        if !before_prev.is_empty() && !prev.is_empty() && prev.bytes().all(|b| b.is_ascii_digit()) {
            return prev.parse::<u32>().ok();
        }
    }
    last.parse::<u32>().ok()
}

fn extract_staging_prev_target_name(dir_name: &str) -> Option<&str> {
    let rest = dir_name.strip_prefix(".staging_prev_")?;
    let (before_last, last) = rest.rsplit_once('_')?;
    if !last.bytes().all(|b| b.is_ascii_digit()) {
        return Some(rest);
    }
    if let Some((before_prev, prev)) = before_last.rsplit_once('_') {
        if !before_prev.is_empty() && !prev.is_empty() && prev.bytes().all(|b| b.is_ascii_digit()) {
            return Some(before_prev);
        }
    }
    Some(before_last)
}

/// Removes stale `.staging_*` directories in `versions_root` whose owner PID is dead or
/// unknown+expired, while NEVER deleting an active (`PidState::Alive`) staging directory regardless
/// of age and NEVER deleting `.staging_prev_<name>_<pid>` while its `<name>` target is missing.
pub(crate) fn sweep_stale_staging_dirs(
    versions_root: &Path,
    max_age: std::time::Duration,
    exclude_dir: Option<&Path>,
) -> usize {
    let mut removed = 0usize;
    let now = std::time::SystemTime::now();
    let entries = match fs::read_dir(versions_root) {
        Ok(e) => e,
        Err(_) => return 0,
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if exclude_dir.map_or(false, |ex| ex == path) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with(".staging_") {
            continue;
        }

        let pid_state = parse_staging_owner_pid(&name)
            .map(query_staging_owner_pid_state)
            .unwrap_or(PidState::Unknown);

        // Never delete a staging directory belonging to an active installer process regardless of age.
        if pid_state == PidState::Alive {
            continue;
        }

        // Never sweep a `.staging_prev_<name>_<pid>` backup if `<name>` does not exist on disk!
        if let Some(target_name) = extract_staging_prev_target_name(&name) {
            if !target_name.is_empty() && !versions_root.join(target_name).exists() {
                if pid_state == PidState::Dead {
                    let _ = fs::rename(&path, versions_root.join(target_name));
                }
                continue;
            }
        }

        let is_old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|mtime| now.duration_since(mtime).ok())
            .map_or(false, |age| age >= max_age);

        let should_sweep = match pid_state {
            PidState::Alive => false,
            PidState::Dead => true,
            PidState::Unknown => is_old,
        };

        if should_sweep && fs::remove_dir_all(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[inline]
fn is_locked_file_io_error(err: &io::Error) -> bool {
    // Only treat Windows ERROR_SHARING_VIOLATION (32) / ERROR_LOCK_VIOLATION (33) as actively locked;
    // never mask read-only / ACL PermissionDenied (ERROR_ACCESS_DENIED = 5).
    matches!(err.raw_os_error(), Some(32 | 33))
}

fn clear_readonly_if_needed(path: &Path) {
    if let Ok(meta) = fs::metadata(path) {
        if meta.permissions().readonly() {
            let mut perms = meta.permissions();
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
    }
}

fn is_locked_binary_safe_to_skip(src_path: &Path, dst_path: &Path) -> bool {
    let dst_len = match fs::metadata(dst_path) {
        Ok(m) if m.is_file() => m.len(),
        _ => return false,
    };
    if dst_len == 0 {
        return false;
    }
    let is_binary = dst_path
        .extension()
        .and_then(|e| e.to_str())
        .map_or(false, |e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("dll"));
    if !is_binary {
        return true;
    }
    if dst_len < 64 {
        return false;
    }
    if let Ok(src_meta) = fs::metadata(src_path) {
        let src_len = src_meta.len();
        if src_len >= 64 {
            let min_len = dst_len.min(src_len);
            let max_len = dst_len.max(src_len);
            if max_len > min_len.saturating_mul(4) {
                return false;
            }
        }
    }
    true
}

fn merge_dir_recursive(src_dir: &Path, dst_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dst_dir).map_err(|e| {
        format!(
            "Failed to create target directory {:?} during merge-repair: {}",
            dst_dir, e
        )
    })?;

    let entries = fs::read_dir(src_dir).map_err(|e| {
        format!(
            "Failed to read staged directory {:?} during merge-repair: {}",
            src_dir, e
        )
    })?;

    for entry_res in entries {
        let entry = entry_res.map_err(|e| {
            format!(
                "Failed to inspect entry in {:?} during merge-repair: {}",
                src_dir, e
            )
        })?;
        let src_path = entry.path();
        let dst_path = dst_dir.join(entry.file_name());
        let file_type = entry.file_type().map_err(|e| {
            format!(
                "Failed to read file type for {:?} during merge-repair: {}",
                src_path, e
            )
        })?;

        if file_type.is_dir() {
            if !dst_path.exists() {
                // O(1) directory move on same volume for missing subtrees (ssl, content, shaders, etc.)
                if fs::rename(&src_path, &dst_path).is_ok() {
                    continue;
                }
                fs::create_dir_all(&dst_path).map_err(|e| {
                    format!(
                        "Failed to create subdirectory {:?} during merge-repair: {}",
                        dst_path, e
                    )
                })?;
            } else if !dst_path.is_dir() {
                clear_readonly_if_needed(&dst_path);
                fs::remove_file(&dst_path).map_err(|e| {
                    format!(
                        "Failed to replace conflicting file {:?} with directory during merge-repair: {}",
                        dst_path, e
                    )
                })?;
                if fs::rename(&src_path, &dst_path).is_ok() {
                    continue;
                }
                fs::create_dir_all(&dst_path).map_err(|e| {
                    format!(
                        "Failed to create subdirectory {:?} during merge-repair: {}",
                        dst_path, e
                    )
                })?;
            }
            merge_dir_recursive(&src_path, &dst_path)?;
        } else {
            if dst_path.is_file() {
                clear_readonly_if_needed(&dst_path);
            }
            if fs::rename(&src_path, &dst_path).is_ok() {
                continue;
            }
            match fs::copy(&src_path, &dst_path) {
                Ok(_) => {
                    let _ = fs::remove_file(&src_path);
                }
                Err(copy_err) => {
                    if is_locked_file_io_error(&copy_err)
                        && is_locked_binary_safe_to_skip(&src_path, &dst_path)
                    {
                        eprintln!(
                            "[OxideStrap] Merge-repair skipped locked in-use file {:?} ({})",
                            dst_path, copy_err
                        );
                        continue;
                    }
                    return Err(format!(
                        "Failed to write {:?} during merge-repair: {}",
                        dst_path, copy_err
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Non-destructively merges a staged Roblox/Studio version directory into a locked `target_dir`
/// when a running process prevents atomic directory rename. Restores missing directories & files,
/// skips locked non-empty in-use executables/DLLs, validates resulting integrity, and cleans up `staging_dir`.
pub(crate) fn merge_staged_into_locked_target_dir(
    staging_dir: &Path,
    target_dir: &Path,
) -> Result<(), String> {
    if !staging_dir.is_dir() {
        return Err(format!(
            "Staged version directory {:?} does not exist for merge-repair",
            staging_dir
        ));
    }

    let expect_studio = staging_dir.join("RobloxStudioBeta.exe").is_file()
        || target_dir.join("RobloxStudioBeta.exe").is_file();
    let expect_player = staging_dir.join("RobloxPlayerBeta.exe").is_file()
        || target_dir.join("RobloxPlayerBeta.exe").is_file();

    merge_dir_recursive(staging_dir, target_dir)?;

    let intact = if expect_studio && expect_player {
        is_studio_install_intact(target_dir) && is_player_install_intact(target_dir)
    } else if expect_studio {
        is_studio_install_intact(target_dir)
    } else if expect_player {
        is_player_install_intact(target_dir)
    } else {
        false
    };

    if !intact {
        return Err(format!(
            "Merge-repair into locked version directory {:?} completed without an intact Roblox/Studio installation",
            target_dir
        ));
    }

    let _ = fs::remove_dir_all(staging_dir);
    Ok(())
}

/// Atomically replaces `target_dir` with `staging_dir` on the same volume.
/// If `target_dir` already exists (reinstall/repair), moves it aside first and restores it
/// automatically if the final rename fails; if an active process locks `target_dir`, falls back
/// to non-destructive merge-repair via `merge_staged_into_locked_target_dir`.
pub(crate) fn commit_staged_version_dir(
    staging_dir: &Path,
    target_dir: &Path,
) -> Result<(), String> {
    let mut backup_dir: Option<PathBuf> = None;

    if target_dir.exists() {
        let parent = target_dir
            .parent()
            .unwrap_or_else(|| Path::new("."));
        let name = target_dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "version".to_string());
        let backup = parent.join(format!(".staging_prev_{}_{}", name, std::process::id()));
        if backup.exists() {
            let _ = fs::remove_dir_all(&backup);
        }

        let mut moved_aside = false;
        let mut last_err: Option<io::Error> = None;
        for _ in 0..5 {
            match fs::rename(target_dir, &backup) {
                Ok(()) => {
                    moved_aside = true;
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
            }
        }
        if !moved_aside {
            match merge_staged_into_locked_target_dir(staging_dir, target_dir) {
                Ok(()) => return Ok(()),
                Err(merge_err) => {
                    return Err(format!(
                        "Failed to move existing version directory aside before reinstall ({:?}): {}; merge-repair fallback failed: {}",
                        target_dir,
                        last_err
                            .map(|e| e.to_string())
                            .unwrap_or_else(|| "unknown error".to_string()),
                        merge_err
                    ));
                }
            }
        }
        backup_dir = Some(backup);
    }

    let mut renamed = false;
    let mut rename_err: Option<io::Error> = None;
    for _ in 0..5 {
        match fs::rename(staging_dir, target_dir) {
            Ok(()) => {
                renamed = true;
                break;
            }
            Err(e) => {
                rename_err = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
        }
    }

    if !renamed {
        let mut rollback_note = String::new();
        if let Some(ref backup) = backup_dir {
            let mut restored = false;
            let mut last_rb_err: Option<io::Error> = None;
            for _ in 0..10 {
                match fs::rename(backup, target_dir) {
                    Ok(()) => {
                        restored = true;
                        break;
                    }
                    Err(e) => {
                        last_rb_err = Some(e);
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                }
            }
            if !restored {
                rollback_note = format!(
                    "; WARNING: automatic rollback from backup {:?} to {:?} failed ({}) - previous installation is preserved at {:?}",
                    backup,
                    target_dir,
                    last_rb_err
                        .map(|e| e.to_string())
                        .unwrap_or_else(|| "unknown error".to_string()),
                    backup
                );
            }
        }
        return Err(format!(
            "Failed to atomically commit staged install {:?} -> {:?}: {}{}",
            staging_dir,
            target_dir,
            rename_err
                .map(|e| e.to_string())
                .unwrap_or_else(|| "unknown error".to_string()),
            rollback_note
        ));
    }

    if let Some(backup) = backup_dir {
        let _ = fs::remove_dir_all(&backup);
    }
    Ok(())
}

fn is_transient_ureq_error(err: &ureq::Error) -> bool {
    match err {
        ureq::Error::Transport(_) => true,
        ureq::Error::Status(code, _) => matches!(code, 408 | 429 | 500..=599),
    }
}

fn run_with_transient_retries_with_sleep<T, F, S>(
    mut attempt_fn: F,
    mut sleep_fn: S,
) -> Result<T, String>
where
    F: FnMut(usize) -> Result<T, (String, bool)>,
    S: FnMut(std::time::Duration),
{
    for attempt in 0..=PKG_RETRY_BACKOFFS_MS.len() {
        match attempt_fn(attempt) {
            Ok(val) => return Ok(val),
            Err((msg, is_transient)) => {
                if !is_transient || attempt >= PKG_RETRY_BACKOFFS_MS.len() {
                    return Err(msg);
                }
                sleep_fn(std::time::Duration::from_millis(
                    PKG_RETRY_BACKOFFS_MS[attempt],
                ));
            }
        }
    }
    unreachable!()
}

fn run_with_transient_retries<T, F>(attempt_fn: F) -> Result<T, String>
where
    F: FnMut(usize) -> Result<T, (String, bool)>,
{
    run_with_transient_retries_with_sleep(attempt_fn, std::thread::sleep)
}

fn copy_stream_with_buf<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    buf: &mut [u8],
) -> io::Result<u64> {
    let mut total = 0u64;
    loop {
        let n = match reader.read(buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        writer.write_all(&buf[..n])?;
        total = total.saturating_add(n as u64);
    }
    Ok(total)
}

#[derive(Debug)]
enum ZipExtractError {
    NeedsStagedFallback(String),
    Transient(String),
    Fatal(String),
}

impl ZipExtractError {
    #[allow(dead_code)]
    fn into_message(self) -> String {
        match self {
            Self::NeedsStagedFallback(m) | Self::Transient(m) | Self::Fatal(m) => m,
        }
    }
}

fn classify_stream_read_io_error(context: &str, err: io::Error) -> ZipExtractError {
    match err.kind() {
        io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput => {
            ZipExtractError::Fatal(format!("{}: {}", context, err))
        }
        _ => ZipExtractError::Transient(format!("{}: {}", context, err)),
    }
}

fn classify_zip_error(pkg_name: &str, err: zip::result::ZipError) -> ZipExtractError {
    match err {
        zip::result::ZipError::UnsupportedArchive(msg) => ZipExtractError::NeedsStagedFallback(
            format!("Zip stream fallback required in {}: {}", pkg_name, msg),
        ),
        zip::result::ZipError::Io(io_err) => {
            classify_stream_read_io_error(&format!("Zip I/O error in {}", pkg_name), io_err)
        }
        other => ZipExtractError::Fatal(format!("Zip error in {}: {}", pkg_name, other)),
    }
}

struct CountingReader<R> {
    inner: R,
    bytes_read: u64,
}

impl<R: Read> CountingReader<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            bytes_read: 0,
        }
    }
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.bytes_read = self.bytes_read.saturating_add(n as u64);
        Ok(n)
    }
}

/// Accumulates reads into the caller's single reusable buffer (`buf`, 256 KB) and issues
/// direct `write_all` calls to `writer` while enforcing `max_bytes` and distinguishing
/// read errors from fatal local-disk write errors.
fn copy_stream_buffered_direct_capped<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    buf: &mut [u8],
    max_bytes: u64,
    context: &str,
) -> Result<u64, ZipExtractError> {
    debug_assert!(!buf.is_empty());
    let mut total = 0u64;
    let mut filled = 0usize;
    loop {
        let n = match reader.read(&mut buf[filled..]) {
            Ok(0) => {
                if filled > 0 {
                    writer
                        .write_all(&buf[..filled])
                        .map_err(|e| ZipExtractError::Fatal(format!("Disk write failed ({}): {}", context, e)))?;
                    total = total.saturating_add(filled as u64);
                }
                break;
            }
            Ok(n) => n,
            Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(classify_stream_read_io_error(context, e)),
        };
        if total
            .saturating_add(filled as u64)
            .saturating_add(n as u64)
            > max_bytes
        {
            return Err(ZipExtractError::Fatal(format!(
                "{} exceeded {} byte uncompressed safety cap",
                context, max_bytes
            )));
        }
        filled += n;
        if filled == buf.len() {
            writer
                .write_all(&buf[..filled])
                .map_err(|e| ZipExtractError::Fatal(format!("Disk write failed ({}): {}", context, e)))?;
            total = total.saturating_add(filled as u64);
            filled = 0;
        }
    }
    Ok(total)
}

fn ensure_dir_cached(dir: &Path, created_dirs: &mut HashSet<PathBuf>) -> io::Result<()> {
    if created_dirs.contains(dir) {
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    created_dirs.insert(dir.to_path_buf());
    Ok(())
}

/// Validates and normalizes a Roblox CDN package ZIP entry path without allowing path escape.
/// Roblox's official Windows packager emits zero-byte directory entries with a single leading
/// separator (`"\\"`, `"\\Qt5\\"`, `"\\CoreScripts\\Modules\\"`); those are normalized relative
/// to `extract_root` (with root-only `"\\"` / `"/"` returning `Ok(None)`), while parent
/// traversal (`..`), UNC/double-slash prefixes (`\\`, `//`), drive letters/ADS (`:`), NUL bytes,
/// symlinks, and absolute file paths remain fatally rejected.
fn resolve_safe_pkg_zip_rel_path(
    raw_name: &str,
    is_dir: bool,
    is_symlink: bool,
    entry_size: u64,
) -> Result<Option<PathBuf>, ZipExtractError> {
    if is_symlink {
        return Err(ZipExtractError::Fatal(format!(
            "Rejected symlink ZIP entry {:?}",
            raw_name
        )));
    }
    if raw_name.contains('\0')
        || raw_name.contains(':')
        || raw_name.starts_with("\\\\")
        || raw_name.starts_with("//")
        || raw_name.starts_with("\\/")
        || raw_name.starts_with("/\\")
    {
        return Err(ZipExtractError::Fatal(format!(
            "Rejected unsafe ZIP entry path {:?}",
            raw_name
        )));
    }

    let trimmed = if is_dir {
        if entry_size != 0 {
            return Err(ZipExtractError::Fatal(format!(
                "Rejected non-empty directory ZIP entry {:?}",
                raw_name
            )));
        }
        let without_leading = raw_name
            .strip_prefix('\\')
            .or_else(|| raw_name.strip_prefix('/'))
            .unwrap_or(raw_name);
        without_leading.trim_end_matches(&['/', '\\'][..])
    } else {
        if raw_name.starts_with('\\') || raw_name.starts_with('/') {
            return Err(ZipExtractError::Fatal(format!(
                "Rejected unsafe ZIP entry path {:?}",
                raw_name
            )));
        }
        raw_name
    };

    let mut clean_rel = PathBuf::new();
    for seg in trimmed.split(|c| c == '/' || c == '\\') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(ZipExtractError::Fatal(format!(
                "Rejected unsafe ZIP entry path {:?}",
                raw_name
            )));
        }
        clean_rel.push(seg);
    }

    for comp in clean_rel.components() {
        if !matches!(comp, std::path::Component::Normal(_)) {
            return Err(ZipExtractError::Fatal(format!(
                "Rejected non-normal path component in ZIP entry {:?}",
                raw_name
            )));
        }
    }

    if clean_rel.as_os_str().is_empty() {
        if is_dir {
            return Ok(None);
        }
        return Err(ZipExtractError::Fatal(format!(
            "Rejected empty file path in ZIP entry {:?}",
            raw_name
        )));
    }

    Ok(Some(clean_rel))
}

fn extract_zip_entry(
    file: &mut zip::read::ZipFile<'_>,
    extract_root: &Path,
    buf: &mut [u8],
    created_dirs: &mut HashSet<PathBuf>,
    extracted_bytes: &mut u64,
) -> Result<(), ZipExtractError> {
    let is_dir = file.is_dir();
    let Some(clean_rel) =
        resolve_safe_pkg_zip_rel_path(file.name(), is_dir, file.is_symlink(), file.size())?
    else {
        return Ok(());
    };

    let outpath = extract_root.join(&clean_rel);

    if is_dir {
        ensure_dir_cached(&outpath, created_dirs)
            .map_err(|e| ZipExtractError::Fatal(e.to_string()))?;
    } else {
        let remaining_budget = MAX_PKG_UNCOMPRESSED_BYTES.saturating_sub(*extracted_bytes);
        if file.size() > remaining_budget {
            return Err(ZipExtractError::Fatal(format!(
                "ZIP entry {:?} exceeds 1 GiB per-package uncompressed safety cap",
                file.name()
            )));
        }
        if let Some(p) = outpath.parent() {
            ensure_dir_cached(p, created_dirs)
                .map_err(|e| ZipExtractError::Fatal(e.to_string()))?;
        }
        let mut out_file = File::create(&outpath)
            .map_err(|e| ZipExtractError::Fatal(e.to_string()))?;
        let entry_name = file.name().to_string();
        let written = copy_stream_buffered_direct_capped(
            file,
            &mut out_file,
            buf,
            remaining_budget,
            &entry_name,
        )?;
        *extracted_bytes = extracted_bytes.saturating_add(written);
    }
    Ok(())
}

fn extract_zip_archive_streaming<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    pkg_name: &str,
    extract_root: &Path,
    buf: &mut [u8],
    created_dirs: &mut HashSet<PathBuf>,
) -> Result<(), ZipExtractError> {
    let mut extracted_bytes: u64 = 0;
    for i in 0..archive.len() {
        let mut file = archive
            .by_index(i)
            .map_err(|e| ZipExtractError::Fatal(format!("Zip error in {}: {}", pkg_name, e)))?;
        extract_zip_entry(&mut file, extract_root, buf, created_dirs, &mut extracted_bytes)?;
    }
    Ok(())
}

/// Records the bytes consumed by the first `read_zipfile_from_stream` header probe so that
/// if `zip` returns `UnsupportedArchive(_)` before extracting any entry, every consumed
/// byte can be losslessly replayed into the staged `ZipArchive` fallback.
struct FirstHeaderRecorder<'a, R> {
    inner: &'a mut R,
    recorded: Vec<u8>,
    enabled: &'a std::cell::Cell<bool>,
}

impl<R: Read> Read for FirstHeaderRecorder<'_, R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(out)?;
        if n > 0 && self.enabled.get() {
            self.recorded.extend_from_slice(&out[..n]);
        }
        Ok(n)
    }
}

fn stage_and_extract_zip<R: Read>(
    mut reader: R,
    content_length: Option<u64>,
    pkg_name: &str,
    pkg_idx: usize,
    target_dir: &Path,
    extract_root: &Path,
    buf: &mut [u8],
    created_dirs: &mut HashSet<PathBuf>,
) -> Result<(), ZipExtractError> {
    let tmp_path = target_dir.join(format!(".pkg_tmp_{}_{}.zip", std::process::id(), pkg_idx));
    let mut tmp_guard: Option<TempFileGuard> = None;

    if let Some(cl) = content_length.filter(|&n| n <= PKG_SMALL_INMEM_LIMIT as u64) {
        let mut mem = Vec::with_capacity(cl as usize);
        let mut spilled_file: Option<File> = None;

        loop {
            let n = match reader.read(buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    return Err(classify_stream_read_io_error(
                        &format!("Failed to read {}", pkg_name),
                        e,
                    ));
                }
            };
            if let Some(ref mut f) = spilled_file {
                f.write_all(&buf[..n])
                    .map_err(|e| ZipExtractError::Fatal(format!("Failed to stage {}: {}", pkg_name, e)))?;
            } else if mem.len().saturating_add(n) <= PKG_SMALL_INMEM_LIMIT {
                mem.extend_from_slice(&buf[..n]);
            } else {
                // Server exceeded small-package threshold; spill cleanly to Drop-guarded temp zip
                let guard = TempFileGuard::new(tmp_path.clone());
                let mut f = File::create(&guard.path).map_err(|e| {
                    ZipExtractError::Fatal(format!("Failed to create temp zip for {}: {}", pkg_name, e))
                })?;
                f.write_all(&mem)
                    .map_err(|e| ZipExtractError::Fatal(format!("Failed to stage {}: {}", pkg_name, e)))?;
                mem = Vec::new();
                f.write_all(&buf[..n])
                    .map_err(|e| ZipExtractError::Fatal(format!("Failed to stage {}: {}", pkg_name, e)))?;
                tmp_guard = Some(guard);
                spilled_file = Some(f);
            }
        }

        if let Some(f) = spilled_file {
            drop(f);
        } else {
            let mut archive = ZipArchive::new(Cursor::new(mem))
                .map_err(|e| ZipExtractError::Fatal(format!("Zip error in {}: {}", pkg_name, e)))?;
            return extract_zip_archive_streaming(&mut archive, pkg_name, extract_root, buf, created_dirs);
        }
    } else {
        let guard = TempFileGuard::new(tmp_path);
        {
            let mut file = File::create(&guard.path).map_err(|e| {
                ZipExtractError::Fatal(format!("Failed to create temp zip for {}: {}", pkg_name, e))
            })?;
            copy_stream_buffered_direct_capped(
                &mut reader,
                &mut file,
                buf,
                MAX_PKG_UNCOMPRESSED_BYTES,
                pkg_name,
            )?;
        }
        tmp_guard = Some(guard);
    }

    // Scope archive & file handle so Windows file handle closes BEFORE TempFileGuard drops.
    if let Some(ref guard) = tmp_guard {
        let file = File::open(&guard.path).map_err(|e| {
            ZipExtractError::Fatal(format!("Failed to open staged zip {}: {}", pkg_name, e))
        })?;
        let mut archive = ZipArchive::new(BufReader::with_capacity(PKG_STREAM_BUF_SIZE, file))
            .map_err(|e| ZipExtractError::Fatal(format!("Zip error in {}: {}", pkg_name, e)))?;
        extract_zip_archive_streaming(&mut archive, pkg_name, extract_root, buf, created_dirs)?;
    }
    Ok(())
}

/// Checks whether a 30-byte ZIP local file header has valid `PK\x03\x04` signature and
/// general-purpose bit flag bit 3 (data descriptor) cleared so `read_zipfile_from_stream` can run.
#[inline]
fn zip_local_header_supports_streaming(hdr: &[u8]) -> bool {
    if hdr.len() < 30 || hdr[0..4] != [0x50, 0x4B, 0x03, 0x04] {
        return false;
    }
    let gp_flags = u16::from_le_bytes([hdr[6], hdr[7]]);
    // Bit 3 = data descriptor (sizes deferred after body); bit 0 = encrypted
    (gp_flags & 0x0008) == 0 && (gp_flags & 0x0001) == 0
}

fn try_stream_extract_or_fallback<R: Read>(
    stream: &mut R,
    content_length: Option<u64>,
    pkg_name: &str,
    pkg_idx: usize,
    target_dir: &Path,
    extract_root: &Path,
    buf: &mut [u8],
    created_dirs: &mut HashSet<PathBuf>,
) -> Result<(), ZipExtractError> {
    enum FirstEntryAction {
        More,
        Done,
        FallbackToStaged,
    }

    let mut extracted_bytes: u64 = 0;
    let (first_outcome, recorded_prefix) = {
        let record_enabled = std::cell::Cell::new(true);
        let mut rec = FirstHeaderRecorder {
            inner: stream,
            recorded: Vec::with_capacity(128),
            enabled: &record_enabled,
        };

        let outcome = match zip::read::read_zipfile_from_stream(&mut rec) {
            Ok(Some(mut first_file)) => {
                record_enabled.set(false);
                extract_zip_entry(
                    &mut first_file,
                    extract_root,
                    buf,
                    created_dirs,
                    &mut extracted_bytes,
                )?;
                Ok(FirstEntryAction::More)
            }
            Ok(None) => Ok(FirstEntryAction::Done),
            Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                Ok(FirstEntryAction::FallbackToStaged)
            }
            Err(e) => Err(classify_zip_error(pkg_name, e)),
        };
        (outcome, rec.recorded)
    };

    match first_outcome? {
        FirstEntryAction::FallbackToStaged => {
            return stage_and_extract_zip(
                Cursor::new(recorded_prefix).chain(stream),
                content_length,
                pkg_name,
                pkg_idx,
                target_dir,
                extract_root,
                buf,
                created_dirs,
            );
        }
        FirstEntryAction::More => loop {
            match zip::read::read_zipfile_from_stream(stream) {
                Ok(Some(mut file)) => {
                    extract_zip_entry(
                        &mut file,
                        extract_root,
                        buf,
                        created_dirs,
                        &mut extracted_bytes,
                    )?;
                }
                Ok(None) => break,
                Err(e) => return Err(classify_zip_error(pkg_name, e)),
            }
        },
        FirstEntryAction::Done => {}
    }

    // Drain remaining Central Directory + EOCD bytes to sink so ureq 2.12.1 recycles the
    // keep-alive TCP+TLS connection back into the connection pool!
    copy_stream_with_buf(stream, &mut io::sink(), buf)
        .map_err(|e| classify_stream_read_io_error(&format!("Failed to drain {}", pkg_name), e))?;
    Ok(())
}

/// Streams a downloaded Roblox/Studio package ZIP directly from HTTP -> `BufReader(256 KB)` ->
/// `zip::read::read_zipfile_from_stream` -> extracted files using the worker's single reusable
/// 256 KB buffer and cached directory set, verifying exact downloaded byte counts against
/// `content_length` and manifest `expected_packed_size`.
#[allow(clippy::too_many_arguments)]
fn stream_download_and_extract_zip_checked<R: Read>(
    reader: R,
    content_length: Option<u64>,
    expected_packed_size: Option<u64>,
    force_staged: bool,
    pkg_name: &str,
    pkg_idx: usize,
    target_dir: &Path,
    extract_root: &Path,
    buf: &mut [u8],
    created_dirs: &mut HashSet<PathBuf>,
) -> Result<(), ZipExtractError> {
    let mut counting = CountingReader::new(reader);

    if force_staged {
        stage_and_extract_zip(
            &mut counting,
            content_length,
            pkg_name,
            pkg_idx,
            target_dir,
            extract_root,
            buf,
            created_dirs,
        )?;
    } else {
        let mut br = BufReader::with_capacity(PKG_STREAM_BUF_SIZE, &mut counting);
        let peek_len = br
            .fill_buf()
            .map_err(|e| classify_stream_read_io_error(&format!("Failed to read {}", pkg_name), e))?
            .len();

        if peek_len >= 30 {
            let can_stream = zip_local_header_supports_streaming(&br.buffer()[..30]);
            if can_stream {
                try_stream_extract_or_fallback(
                    &mut br,
                    content_length,
                    pkg_name,
                    pkg_idx,
                    target_dir,
                    extract_root,
                    buf,
                    created_dirs,
                )?;
            } else {
                stage_and_extract_zip(
                    br,
                    content_length,
                    pkg_name,
                    pkg_idx,
                    target_dir,
                    extract_root,
                    buf,
                    created_dirs,
                )?;
            }
        } else {
            // Rare short first read (< 30 bytes): accumulate up to 30 bytes to inspect local header cleanly
            let mut hdr = [0u8; 30];
            let mut hdr_len = 0usize;
            while hdr_len < 30 {
                match br.read(&mut hdr[hdr_len..]) {
                    Ok(0) => break,
                    Ok(n) => hdr_len += n,
                    Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        return Err(classify_stream_read_io_error(
                            &format!("Failed to read {}", pkg_name),
                            e,
                        ));
                    }
                }
            }

            let mut chained = Cursor::new(&hdr[..hdr_len]).chain(br);
            if zip_local_header_supports_streaming(&hdr[..hdr_len]) {
                try_stream_extract_or_fallback(
                    &mut chained,
                    content_length,
                    pkg_name,
                    pkg_idx,
                    target_dir,
                    extract_root,
                    buf,
                    created_dirs,
                )?;
            } else {
                stage_and_extract_zip(
                    chained,
                    content_length,
                    pkg_name,
                    pkg_idx,
                    target_dir,
                    extract_root,
                    buf,
                    created_dirs,
                )?;
            }
        }
    }

    if let Some(cl) = content_length {
        if counting.bytes_read != cl {
            return Err(ZipExtractError::Transient(format!(
                "Truncated download for {} ({} of {} bytes received)",
                pkg_name, counting.bytes_read, cl
            )));
        }
    }
    if let Some(packed) = expected_packed_size.filter(|&p| p > 0) {
        if counting.bytes_read != packed {
            return Err(ZipExtractError::Transient(format!(
                "Download size mismatch for {} (received {} bytes, manifest declared {} bytes)",
                pkg_name, counting.bytes_read, packed
            )));
        }
    }

    Ok(())
}

#[allow(dead_code)]
fn stream_download_and_extract_zip<R: Read>(
    reader: R,
    content_length: Option<u64>,
    pkg_name: &str,
    pkg_idx: usize,
    target_dir: &Path,
    extract_root: &Path,
    buf: &mut [u8],
    created_dirs: &mut HashSet<PathBuf>,
) -> Result<(), String> {
    stream_download_and_extract_zip_checked(
        reader,
        content_length,
        None,
        false,
        pkg_name,
        pkg_idx,
        target_dir,
        extract_root,
        buf,
        created_dirs,
    )
    .map_err(ZipExtractError::into_message)
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
pub struct ClientVersionResponse {
    pub version: String,
    #[serde(rename = "clientVersionUpload")]
    pub client_version_upload: String,
    pub bootstrapper_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub struct RobloxStudioInfo {
    pub version_dir: PathBuf,
    pub exe_path: PathBuf,
    pub version_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerRollbackOutcome {
    SwitchedLocal {
        rolled_back_to: String,
        version_dir: PathBuf,
        superseded_version: Option<String>,
    },
    NeedsDownload {
        target_version: String,
    },
}

/// Parses an executable path from a shell command string (e.g., `"C:\path\to\exe" %1` or `C:\path\to\exe args`).
#[allow(dead_code)]
pub fn extract_exe_from_command(cmd: &str) -> Option<PathBuf> {
    let trimmed = cmd.trim();
    if trimmed.starts_with('"') {
        if let Some(end_quote) = trimmed[1..].find('"') {
            let path_str = &trimmed[1..1 + end_quote];
            let p = PathBuf::from(path_str);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if let Some(first_token) = trimmed.split_whitespace().next() {
        let p = PathBuf::from(first_token.trim_matches('"'));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

#[cfg(windows)]
fn expand_windows_env_string(input: &str) -> Option<String> {
    #[link(name = "kernel32")]
    extern "system" {
        fn ExpandEnvironmentStringsW(
            lp_src: *const u16,
            lp_dst: *mut u16,
            n_size: u32,
        ) -> u32;
    }
    let src_w: Vec<u16> = input.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let needed = ExpandEnvironmentStringsW(src_w.as_ptr(), std::ptr::null_mut(), 0);
        if needed == 0 || needed > 32_768 {
            return None;
        }
        let mut dst = vec![0u16; needed as usize];
        let written = ExpandEnvironmentStringsW(src_w.as_ptr(), dst.as_mut_ptr(), needed);
        if written == 0 || written > needed {
            return None;
        }
        let slice = &dst[..(written as usize).min(dst.len())];
        let nul_pos = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        Some(String::from_utf16_lossy(&slice[..nul_pos]))
    }
}

#[cfg(windows)]
#[allow(dead_code)]
pub fn query_hkcu_string(subkey: &str, value_name: Option<&str>) -> Option<String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        REG_EXPAND_SZ, REG_SZ,
    };

    let sub_key_w: Vec<u16> = OsStr::new(subkey)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub_key_w.as_ptr(), 0, KEY_READ, &mut hkey) == 0 {
            let val_name_w: Option<Vec<u16>> = value_name.map(|v| {
                OsStr::new(v)
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect()
            });
            let val_ptr = val_name_w.as_ref().map(|v| v.as_ptr()).unwrap_or(std::ptr::null());

            let mut buf = [0u16; 1024];
            let mut size = (buf.len() * 2) as u32;
            let mut val_type = 0u32;

            let status = RegQueryValueExW(
                hkey,
                val_ptr,
                std::ptr::null_mut(),
                &mut val_type,
                buf.as_mut_ptr() as *mut u8,
                &mut size,
            );
            RegCloseKey(hkey);

            if status == 0 && (val_type == REG_SZ || val_type == REG_EXPAND_SZ) {
                let wchar_count = ((size as usize) / 2).min(buf.len());
                let slice = &buf[..wchar_count];
                let nul_pos = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                let raw = String::from_utf16_lossy(&slice[..nul_pos]);
                let expanded = if val_type == REG_EXPAND_SZ && raw.contains('%') {
                    expand_windows_env_string(&raw).unwrap_or(raw)
                } else {
                    raw
                };
                let trimmed = expanded.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

#[cfg(not(windows))]
pub fn query_hkcu_string(_subkey: &str, _value_name: Option<&str>) -> Option<String> {
    None
}

pub struct RobloxUpdater;

/// Represents an installed local Roblox Player (`RobloxPlayerBeta.exe`) build.
/// Strictly excludes Roblox Studio installations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPlayerVersion {
    pub version_guid: String,
    pub path: PathBuf,
    pub modified_secs: u64,
    pub installed_secs: u64,
    pub is_latest_cached: bool,
}

impl InstalledPlayerVersion {
    /// Returns the local installation timestamp formatted as YYYY-MM-DD HH:MM, or "Unknown" if 0.
    pub fn formatted_install_date(&self) -> String {
        let secs = if self.installed_secs > 0 {
            self.installed_secs
        } else {
            self.modified_secs
        };
        if secs == 0 {
            return "Unknown".to_string();
        }
        let st = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
        let dt: chrono::DateTime<chrono::Local> = st.into();
        dt.format("%Y-%m-%d %H:%M").to_string()
    }
}

impl RobloxUpdater {
    pub const API_URL: &'static str = "https://clientsettings.roblox.com/v2/client-version/WindowsPlayer";
    pub const CDN_BASE: &'static str = "https://setup.rbxcdn.com";

    /// Validates a Roblox version hash slug (e.g., `version-0123456789abcdef`):
    /// requires 1..=128 ASCII bytes composed strictly of `[A-Za-z0-9_-]` (no `.`, `..`, `/`, `\`, `:`).
    pub fn validate_version_hash(hash: &str) -> Result<(), String> {
        if hash.is_empty() || hash.len() > 128 {
            return Err(format!(
                "Version hash length {} is out of range (expected 1..=128 bytes).",
                hash.len()
            ));
        }
        if !hash
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(format!(
                "Version hash '{}' contains invalid characters (only ASCII letters, digits, '_', and '-' are allowed).",
                hash
            ));
        }
        Ok(())
    }

    /// Normalizes a deployment channel slug (`"LIVE"` by default; strips whitespace/unsafe chars).
    pub fn normalize_channel_name(raw: &str) -> String {
        let cleaned: String = raw
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if cleaned.is_empty() || cleaned.eq_ignore_ascii_case("live") {
            "LIVE".to_string()
        } else {
            cleaned
        }
    }

    pub fn version_api_url_for_channel(channel: &str) -> String {
        let norm = Self::normalize_channel_name(channel);
        if norm.eq_ignore_ascii_case("LIVE") {
            Self::API_URL.to_string()
        } else {
            format!("{}/channel/{}", Self::API_URL, norm)
        }
    }

    pub fn cdn_base_for_channel(channel: &str) -> String {
        let norm = Self::normalize_channel_name(channel);
        if norm.eq_ignore_ascii_case("LIVE") {
            Self::CDN_BASE.to_string()
        } else {
            format!("{}/channel/{}", Self::CDN_BASE, norm.to_ascii_lowercase())
        }
    }

    /// Standard packages that make up the Windows Roblox Client
    pub const PACKAGES: &'static [&'static str] = &[
        "RobloxApp.zip",
        "shaders.zip",
        "ssl.zip",
        "WebView2.zip",
        "content-textures2.zip",
        "content-terrain.zip",
        "content-platform-fonts.zip",
        "content-sounds.zip",
        "content-avatar.zip",
    ];

    /// Ensures that AppSettings.xml exists and is valid in the specified version directory.
    /// Ensures valid AppSettings.xml exists in the Roblox/Studio version directory.
    /// Without a valid AppSettings.xml (e.g. if missing or 0 bytes), RobloxPlayerBeta.exe cannot locate content directories and immediately exits with error code 1.
    pub fn ensure_app_settings_xml(version_dir: &std::path::Path) -> std::io::Result<()> {
        static VALIDATED_DIRS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<PathBuf>>> =
            std::sync::OnceLock::new();
        let app_settings = version_dir.join("AppSettings.xml");
        let meta = fs::metadata(&app_settings);

        if let Ok(ref m) = meta {
            if m.len() >= 60 {
                let cache = VALIDATED_DIRS.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
                if let Ok(guard) = cache.lock() {
                    if guard.contains(version_dir) {
                        return Ok(());
                    }
                }
            }
        }

        let needs_write = match meta {
            Ok(m) if m.len() > 0 => {
                if let Ok(content) = fs::read_to_string(&app_settings) {
                    !content.contains("<ContentFolder>") || !content.contains("<BaseUrl>")
                } else {
                    true
                }
            }
            _ => true,
        };

        if needs_write {
            let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<Settings>\r\n\t<ContentFolder>content</ContentFolder>\r\n\t<BaseUrl>http://www.roblox.com</BaseUrl>\r\n</Settings>\r\n";
            fs::write(&app_settings, xml)?;
        }

        let cache = VALIDATED_DIRS.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
        if let Ok(mut guard) = cache.lock() {
            guard.insert(version_dir.to_path_buf());
        }
        Ok(())
    }

    #[inline]
    fn dir_mtime_ms(path: &Path) -> Option<u64> {
        fs::metadata(path)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
    }

    /// Computes a directory mtime watermark for O(1) install cache validation.
    /// Uses `Paths::roblox_versions_dir()` when present; otherwise falls back to the cached
    /// installation's parent `Versions` folder (Bloxstrap / Program Files) or standalone Studio
    /// folder so non-standard installs still achieve O(1) cache hits.
    fn effective_versions_mtime_ms(cached_dir: Option<&Path>) -> Option<u64> {
        if let Some(mt) = Self::dir_mtime_ms(&Paths::roblox_versions_dir()) {
            return Some(mt);
        }
        let dir = cached_dir?;
        let dir_is_version_folder = dir
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.starts_with("version-"))
            .unwrap_or(false)
            || dir
                .parent()
                .and_then(|p| p.file_name())
                .map(|n| n.eq_ignore_ascii_case("Versions"))
                .unwrap_or(false);
        if dir_is_version_folder {
            dir.parent()
                .and_then(Self::dir_mtime_ms)
                .or_else(|| Self::dir_mtime_ms(dir))
        } else {
            Self::dir_mtime_ms(dir).or_else(|| dir.parent().and_then(Self::dir_mtime_ms))
        }
    }

    /// Maps Roblox Player or Studio package zip file to its relative subdirectory inside the version folder
    pub fn package_destination(pkg_name: &str) -> &'static str {
        if pkg_name.starts_with("ApplicationConfig") {
            "ApplicationConfig"
        } else if pkg_name.starts_with("BuiltInStandalonePlugins") {
            "BuiltInStandalonePlugins"
        } else if pkg_name.starts_with("BuiltInPlugins") {
            "BuiltInPlugins"
        } else if pkg_name.starts_with("Plugins") {
            "Plugins"
        } else if pkg_name.starts_with("StudioFonts") {
            "StudioFonts"
        } else if pkg_name.starts_with("WebView2RuntimeInstaller") {
            "WebView2RuntimeInstaller"
        } else if pkg_name.starts_with("studiocontent-models") {
            "StudioContent/models"
        } else if pkg_name.starts_with("studiocontent-textures") {
            "StudioContent/textures"
        } else if pkg_name.starts_with("content-qt_translations") {
            "content/qt_translations"
        } else if pkg_name.starts_with("content-studio_svg_textures") {
            "content/studio_svg_textures"
        } else if pkg_name.starts_with("content-api-docs") || pkg_name.starts_with("content-api_docs") {
            "content/api_docs"
        } else if pkg_name.starts_with("content-avatar") {
            "content/avatar"
        } else if pkg_name.starts_with("content-configs") {
            "content/configs"
        } else if pkg_name.starts_with("content-fonts") {
            "content/fonts"
        } else if pkg_name.starts_with("content-sky") {
            "content/sky"
        } else if pkg_name.starts_with("content-sounds") {
            "content/sounds"
        } else if pkg_name.starts_with("content-models") {
            "content/models"
        } else if pkg_name.starts_with("content-textures2") || pkg_name == "content-textures.zip" {
            "content/textures"
        } else if pkg_name.starts_with("content-textures3") {
            "PlatformContent/pc/textures"
        } else if pkg_name.starts_with("content-terrain") {
            "PlatformContent/pc/terrain"
        } else if pkg_name.starts_with("content-platform-fonts") {
            "PlatformContent/pc/fonts"
        } else if pkg_name.starts_with("content-platform-dictionaries") {
            "PlatformContent/pc/shared_compression_dictionaries"
        } else if pkg_name.starts_with("extracontent-luapackages") {
            "ExtraContent/LuaPackages"
        } else if pkg_name.starts_with("extracontent-translations") {
            "ExtraContent/translations"
        } else if pkg_name.starts_with("extracontent-models") {
            "ExtraContent/models"
        } else if pkg_name.starts_with("extracontent-textures") {
            "ExtraContent/textures"
        } else if pkg_name.starts_with("extracontent-places") {
            "ExtraContent/places"
        } else if pkg_name.starts_with("extracontent-scripts") {
            "ExtraContent/scripts"
        } else if pkg_name.starts_with("shaders") {
            "shaders"
        } else if pkg_name.starts_with("ssl") {
            "ssl"
        } else {
            "" // Target root for RobloxApp.zip, RobloxStudio.zip, Libraries.zip, LibrariesQt5.zip, WebView2.zip, redist.zip, etc.
        }
    }

    /// Queries Roblox CDN manifest for all required packages (4-line metadata + LPT sorted) with transient retries.
    /// Returns `(packages, from_manifest)` where `from_manifest == false` indicates static fallback.
    pub fn fetch_manifest_packages_for_channel(
        version_hash: &str,
        channel: &str,
    ) -> (Vec<ManifestPackage>, bool) {
        let cdn_primary = Self::cdn_base_for_channel(channel);
        let candidates = if cdn_primary == Self::CDN_BASE {
            vec![Self::CDN_BASE.to_string()]
        } else {
            vec![cdn_primary, Self::CDN_BASE.to_string()]
        };
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        for base in candidates {
            let manifest_url = format!("{}/{}-rbxPkgManifest.txt", base, version_hash);
            let fetched = run_with_transient_retries(|_| {
                match agent
                    .get(&manifest_url)
                    .timeout(std::time::Duration::from_secs(8))
                    .call()
                {
                    Ok(resp) => {
                        if resp.status() != 200 {
                            return Err((format!("Unexpected manifest HTTP {}", resp.status()), true));
                        }
                        resp.into_string()
                            .map_err(|e| (format!("Failed reading manifest: {}", e), true))
                    }
                    Err(e) => {
                        if let Some(wait) = ureq_retry_after_duration(&e) {
                            std::thread::sleep(wait);
                        }
                        let transient = is_transient_ureq_error(&e);
                        Err((format!("Manifest request failed: {}", e), transient))
                    }
                }
            });
            if let Ok(text) = fetched {
                let mut pkgs = parse_rbx_pkg_manifest(&text, false);
                if !pkgs.is_empty() {
                    sort_packages_lpt(&mut pkgs);
                    return (pkgs, true);
                }
            }
        }
        let fallback = Self::PACKAGES
            .iter()
            .map(|s| ManifestPackage {
                name: (*s).to_string(),
                md5: None,
                packed_size: 0,
                unpacked_size: 0,
            })
            .collect();
        (fallback, false)
    }

    /// Queries Roblox CDN manifest for all required package names for the version
    #[allow(dead_code)]
    pub fn fetch_package_list(version_hash: &str) -> Vec<String> {
        Self::fetch_package_list_for_channel(version_hash, "LIVE")
    }

    pub fn fetch_package_list_for_channel(version_hash: &str, channel: &str) -> Vec<String> {
        Self::fetch_manifest_packages_for_channel(version_hash, channel)
            .0
            .into_iter()
            .map(|p| p.name)
            .collect()
    }

    /// Queries Roblox CDN for current client version
    #[allow(dead_code)]
    pub fn fetch_latest_version() -> Result<ClientVersionResponse, String> {
        let cfg = crate::config::AppConfig::load();
        Self::fetch_latest_version_for_channel(&cfg.roblox_channel)
    }

    pub fn fetch_latest_version_for_channel(channel: &str) -> Result<ClientVersionResponse, String> {
        Self::fetch_latest_version_for_channel_with_timeout(
            channel,
            std::time::Duration::from_secs(8),
        )
    }

    pub fn fetch_latest_version_for_channel_with_timeout(
        channel: &str,
        timeout: std::time::Duration,
    ) -> Result<ClientVersionResponse, String> {
        let url = Self::version_api_url_for_channel(channel);
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        let resp = agent
            .get(&url)
            .set("User-Agent", "OxideStrap/1.0 (Windows NT 10.0; Win64; x64; RobloxBootstrapper)")
            .timeout(timeout)
            .call()
            .map_err(|e| format!("Network request failed ({}): {}", url, e))?;

        let parsed: ClientVersionResponse = resp
            .into_json()
            .map_err(|e| format!("Failed to parse version JSON: {}", e))?;

        Ok(parsed)
    }

    /// Returns all local directories containing a valid `RobloxPlayerBeta.exe` installation
    pub fn get_all_installed_version_dirs() -> Vec<PathBuf> {
        let mut candidate_dirs = vec![Paths::roblox_versions_dir()];
        if !Paths::has_test_roblox_versions_dir() {
            candidate_dirs.push(Paths::bloxstrap_versions_dir());
            if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
                candidate_dirs.push(PathBuf::from(pf86).join("Roblox").join("Versions"));
            }
            if let Ok(pf) = std::env::var("ProgramFiles") {
                candidate_dirs.push(PathBuf::from(pf).join("Roblox").join("Versions"));
            }
        }

        let mut results = Vec::new();
        for versions_dir in candidate_dirs {
            if !versions_dir.exists() {
                continue;
            }
            if let Ok(entries) = fs::read_dir(&versions_dir) {
                for entry in entries.flatten() {
                    if is_hidden_or_staging_dir_name(&entry.file_name()) {
                        continue;
                    }
                    let path = entry.path();
                    if path.is_dir() && is_player_install_intact(&path) {
                        if !results.contains(&path) {
                            results.push(path);
                        }
                    }
                }
            }
        }
        results
    }

    /// Returns all locally installed Roblox Player (`RobloxPlayerBeta.exe`) versions sorted newest-first.
    /// Strictly excludes Roblox Studio (`RobloxStudioBeta.exe`) installations.
    pub fn list_installed_player_versions() -> Vec<InstalledPlayerVersion> {
        let state = AppState::load_raw();
        let dirs = Self::get_all_installed_version_dirs();
        let mut versions = Vec::with_capacity(dirs.len());

        for dir in dirs {
            let player_exe = dir.join("RobloxPlayerBeta.exe");
            if !player_exe.is_file() {
                continue;
            }
            let version_guid = dir
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "version-local".to_string());
            let modified_secs = player_exe
                .metadata()
                .and_then(|m| m.modified())
                .or_else(|_| dir.metadata().and_then(|m| m.modified()))
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let installed_secs = dir
                .metadata()
                .and_then(|m| m.created())
                .or_else(|_| player_exe.metadata().and_then(|m| m.created()))
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(modified_secs);
            let is_latest_cached = state.cached_version_guid.as_deref() == Some(version_guid.as_str());

            versions.push(InstalledPlayerVersion {
                version_guid,
                path: dir,
                modified_secs,
                installed_secs,
                is_latest_cached,
            });
        }

        versions.sort_by(|a, b| b.modified_secs.cmp(&a.modified_secs));
        versions
    }

    /// Resolves the target Roblox Player version to launch using a caller-preloaded `AppState`,
    /// honoring `config.pinned_player_version` with an O(1) direct check in `Roblox\Versions\<pinned>`
    /// before scanning secondary roots. Strictly Player-only; never affects Roblox Studio.
    #[allow(dead_code)]
    pub fn resolve_player_version_for_launch_with_state(
        config: &crate::config::AppConfig,
        state: &AppState,
    ) -> Option<(String, PathBuf)> {
        if let Some(ref pinned) = config.pinned_player_version {
            let pinned_trimmed = pinned.trim();
            if !pinned_trimmed.is_empty() {
                if Self::validate_version_hash(pinned_trimmed).is_err() {
                    return None;
                }
                // O(1) direct check in primary `%LocalAppData%\Roblox\Versions\<pinned>` FIRST
                let direct_candidate = Paths::roblox_versions_dir().join(pinned_trimmed);
                if is_player_install_intact(&direct_candidate) {
                    let _ = Self::ensure_app_settings_xml(&direct_candidate);
                    return Some((pinned_trimmed.to_string(), direct_candidate));
                }
                // Secondary roots fallback (Bloxstrap / Program Files / case-insensitive match)
                for dir in Self::get_all_installed_version_dirs() {
                    let folder_name = dir
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    if folder_name.eq_ignore_ascii_case(pinned_trimmed)
                        && is_player_install_intact(&dir)
                    {
                        let _ = Self::ensure_app_settings_xml(&dir);
                        return Some((folder_name, dir));
                    }
                }
                // Not yet downloaded locally; return None so `FastLaunchEngine::launch` downloads the pinned build
                return None;
            }
        }
        Self::get_installed_version_fast_with_state(state)
    }

    /// Resolves the target Roblox Player version to launch, honoring `config.pinned_player_version` if set.
    /// Strictly applies to Roblox Player (`RobloxPlayerBeta.exe`) and never affects Roblox Studio.
    pub fn resolve_player_version_for_launch(
        config: &crate::config::AppConfig,
    ) -> Option<(String, PathBuf)> {
        if let Some(ref pinned) = config.pinned_player_version {
            let pinned_trimmed = pinned.trim();
            if !pinned_trimmed.is_empty() {
                if Self::validate_version_hash(pinned_trimmed).is_err() {
                    return None;
                }
                let direct_candidate = Paths::roblox_versions_dir().join(pinned_trimmed);
                if is_player_install_intact(&direct_candidate) {
                    let _ = Self::ensure_app_settings_xml(&direct_candidate);
                    return Some((pinned_trimmed.to_string(), direct_candidate));
                }
            }
        }
        let state = AppState::load_raw();
        Self::resolve_player_version_for_launch_with_state(config, &state)
    }

    fn get_installed_version_fast_with_state(state: &AppState) -> Option<(String, PathBuf)> {
        let versions_mtime = Self::effective_versions_mtime_ms(state.cached_version_dir.as_deref());

        if versions_mtime.is_some() && state.cached_versions_dir_mtime_ms == versions_mtime {
            if let Some(ref dir) = state.cached_version_dir {
                if is_player_install_intact(dir) {
                    let _ = Self::ensure_app_settings_xml(dir);
                    let name = dir
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| state.cached_version_guid.clone().unwrap_or_else(|| "Roblox".to_string()));
                    return Some((name, dir.clone()));
                }
            }
        }

        if let Some((name, path)) = Self::find_local_installed_version() {
            return Some((name, path));
        }

        if let Some(ref dir) = state.cached_version_dir {
            if is_player_install_intact(dir) {
                let _ = Self::ensure_app_settings_xml(dir);
                let name = dir
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| state.cached_version_guid.clone().unwrap_or_else(|| "Roblox".to_string()));
                return Some((name, dir.clone()));
            }
        }

        None
    }

    /// Fast local version lookup with O(1) directory-mtime validated cache before scanning disk.
    pub fn get_installed_version_fast() -> Option<(String, PathBuf)> {
        let state = AppState::load_raw();
        Self::get_installed_version_fast_with_state(&state)
    }

    /// Finds the latest installed local Roblox directory
    pub fn find_local_installed_version() -> Option<(String, PathBuf)> {
        let versions_dir_main = Paths::roblox_versions_dir();
        let mut candidate_dirs = vec![versions_dir_main];
        if !Paths::has_test_roblox_versions_dir() {
            candidate_dirs.push(Paths::bloxstrap_versions_dir());
            if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
                candidate_dirs.push(PathBuf::from(pf86).join("Roblox").join("Versions"));
            }
            if let Ok(pf) = std::env::var("ProgramFiles") {
                candidate_dirs.push(PathBuf::from(pf).join("Roblox").join("Versions"));
            }
        }

        let mut candidate = None;
        let mut latest_time = std::time::SystemTime::UNIX_EPOCH;

        for versions_dir in candidate_dirs {
            if !versions_dir.exists() {
                continue;
            }

            if let Ok(entries) = fs::read_dir(&versions_dir) {
                for entry in entries.flatten() {
                    if is_hidden_or_staging_dir_name(&entry.file_name()) {
                        continue;
                    }
                    let path = entry.path();
                    if path.is_dir() && is_player_install_intact(&path) {
                        let player_exe = path.join("RobloxPlayerBeta.exe");
                        // Check the actual executable's modification timestamp for true latest version
                        let modified = player_exe
                            .metadata()
                            .and_then(|m| m.modified())
                            .or_else(|_| entry.metadata().and_then(|m| m.modified()))
                            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);

                        if modified >= latest_time {
                            latest_time = modified;
                            let folder_name = entry.file_name().to_string_lossy().to_string();
                            candidate = Some((folder_name, path));
                        }
                    }
                }
            }
        }

        if let Some((ref folder_name, ref path)) = candidate {
            let _ = Self::ensure_app_settings_xml(path);
            let versions_mtime = Self::effective_versions_mtime_ms(Some(path));
            let _lock = crate::config::ConfigFileLock::acquire();
            let mut state = AppState::load_raw();
            if state.cached_version_dir.as_ref() != Some(path)
                || state.cached_version_guid.as_ref() != Some(folder_name)
                || state.cached_versions_dir_mtime_ms != versions_mtime
            {
                let mut updated_previous = false;
                if let Some(old_guid) = state.cached_version_guid.clone() {
                    if !old_guid.eq_ignore_ascii_case(folder_name) {
                        let old_dir = state
                            .cached_version_dir
                            .clone()
                            .unwrap_or_else(|| Paths::roblox_versions_dir().join(&old_guid));
                        if is_player_install_intact(&old_dir)
                            && !old_dir.join("RobloxStudioBeta.exe").is_file()
                        {
                            let auto_retain = crate::config::AppConfig::load().auto_pin_on_update;
                            let prev_before = state.previous_player_version.clone();
                            Self::record_previous_player_version_on_update(
                                &mut state,
                                Some(&old_guid),
                                folder_name,
                                auto_retain,
                            );
                            updated_previous = state.previous_player_version != prev_before;
                        }
                    }
                }
                state.cached_version_dir = Some(path.clone());
                state.cached_version_guid = Some(folder_name.clone());
                state.cached_versions_dir_mtime_ms = versions_mtime;
                if updated_previous {
                    let _ = state.save();
                } else {
                    let _ = state.save_cache_fast();
                }
            }
        }

        candidate
    }

    fn get_all_installed_studio_dirs_with_state(state: &AppState) -> Vec<PathBuf> {
        let mut candidate_dirs = Vec::new();

        // 1. Direct LocalAppData Studio location (%LocalAppData%\Roblox Studio)
        let default_studio = Paths::roblox_studio_dir();
        if is_studio_install_intact(&default_studio) {
            candidate_dirs.push(default_studio.clone());
        }

        #[cfg(test)]
        {
            if Paths::roblox_studio_dir() != Paths::local_app_data().join("Roblox Studio") {
                return candidate_dirs;
            }
        }

        // 2. Scan standard Roblox and Bloxstrap versions directories
        let mut version_roots = vec![
            Paths::roblox_versions_dir(),
            Paths::bloxstrap_versions_dir(),
        ];
        if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
            let base86 = PathBuf::from(pf86);
            version_roots.push(base86.join("Roblox").join("Versions"));
            version_roots.push(base86.join("Roblox Studio"));
        }
        if let Ok(pf) = std::env::var("ProgramFiles") {
            let base = PathBuf::from(pf);
            version_roots.push(base.join("Roblox").join("Versions"));
            version_roots.push(base.join("Roblox Studio"));
        }

        for root in version_roots {
            if !root.exists() {
                continue;
            }
            if is_studio_install_intact(&root) && !candidate_dirs.contains(&root) {
                candidate_dirs.push(root.clone());
            }
            if let Ok(entries) = fs::read_dir(&root) {
                for entry in entries.flatten() {
                    if is_hidden_or_staging_dir_name(&entry.file_name()) {
                        continue;
                    }
                    let path = entry.path();
                    if path.is_dir() && is_studio_install_intact(&path) {
                        if !candidate_dirs.contains(&path) {
                            candidate_dirs.push(path);
                        }
                    }
                }
            }
        }

        // 3. Registry checks
        #[cfg(windows)]
        if !(crate::launcher::gpu_driver::is_test_harness_active()
            && std::env::var_os("OXIDESTRAP_TEST_NO_HOST_STUDIO").is_some())
        {
            let reg_keys: [(&str, Option<&str>); 4] = [
                (r"Software\Classes\roblox-studio\shell\open\command", None),
                (r"Software\Classes\Roblox.Place\shell\open\command", None),
                (r"Software\Roblox\RobloxStudio", Some("InstallLocation")),
                (r"Software\Roblox\RobloxStudio", Some("StudioDirectory")),
            ];
            for (key, val_name) in reg_keys {
                if let Some(cmd) = query_hkcu_string(key, val_name) {
                    if let Some(exe_path) = extract_exe_from_command(&cmd) {
                        if let Some(parent) = exe_path.parent() {
                            let parent_buf = parent.to_path_buf();
                            if !parent_buf
                                .file_name()
                                .map_or(false, is_hidden_or_staging_dir_name)
                                && is_studio_install_intact(&parent_buf)
                                && !candidate_dirs.contains(&parent_buf)
                            {
                                candidate_dirs.push(parent_buf);
                            }
                        }
                    }
                }
            }
        }

        // 4. Cached studio directory in caller-supplied AppState (zero redundant state.json load)
        if let Some(ref cached_dir) = state.cached_studio_dir {
            if !cached_dir
                .file_name()
                .map_or(false, is_hidden_or_staging_dir_name)
                && is_studio_install_intact(cached_dir)
                && !candidate_dirs.contains(cached_dir)
            {
                candidate_dirs.push(cached_dir.clone());
            }
        }

        candidate_dirs
    }

    /// Returns all local directories containing a valid `RobloxStudioBeta.exe` installation
    #[allow(dead_code)]
    pub fn get_all_installed_studio_dirs() -> Vec<PathBuf> {
        let state = AppState::load_raw();
        Self::get_all_installed_studio_dirs_with_state(&state)
    }

    fn is_standalone_studio_dir(dir: &Path) -> bool {
        !dir.file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.starts_with("version-"))
            .unwrap_or(false)
    }

    fn effective_studio_cache_mtime_ms(cached_dir: Option<&Path>) -> Option<u64> {
        let versions_mt = Self::effective_versions_mtime_ms(cached_dir);
        let Some(dir) = cached_dir else {
            return versions_mt;
        };
        if !Self::is_standalone_studio_dir(dir) {
            return versions_mt;
        }
        // Standalone Studio updates overwrite RobloxStudioBeta.exe in-place without changing
        // Roblox\Versions mtime; fold both the standalone directory mtime and exe mtime in.
        let dir_mt = Self::dir_mtime_ms(dir).unwrap_or(0);
        let exe_mt = Self::dir_mtime_ms(&dir.join("RobloxStudioBeta.exe")).unwrap_or(0);
        if dir_mt == 0 && exe_mt == 0 {
            return versions_mt;
        }
        let base = versions_mt.unwrap_or(0);
        Some(base.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ dir_mt.rotate_left(17) ^ exe_mt)
    }

    /// Finds the freshest installed local Roblox Studio installation using a caller-preloaded
    /// `AppState` (eliminating redundant `state.json` reads and supporting parent-dir mtime fallback
    /// when `Paths::roblox_versions_dir()` does not exist).
    #[allow(dead_code)]
    pub fn find_local_studio_with_state(state: &AppState) -> Option<RobloxStudioInfo> {
        let test_override = Paths::has_test_roblox_studio_dir();
        if test_override {
            let test_dir = Paths::roblox_studio_dir();
            let test_exe = test_dir.join("RobloxStudioBeta.exe");
            if is_studio_install_intact(&test_dir) {
                let _ = Self::ensure_app_settings_xml(&test_dir);
                let version_name = test_dir
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Roblox Studio".to_string());
                return Some(RobloxStudioInfo {
                    version_dir: test_dir,
                    exe_path: test_exe,
                    version_name,
                });
            }
            return None;
        }

        let versions_mtime = Self::effective_studio_cache_mtime_ms(state.cached_studio_dir.as_deref());

        if versions_mtime.is_some() && state.cached_studio_versions_dir_mtime_ms == versions_mtime {
            if let (Some(dir), Some(exe), Some(ver)) = (
                &state.cached_studio_dir,
                &state.cached_studio_exe,
                &state.cached_studio_version,
            ) {
                if !dir.file_name().map_or(false, is_hidden_or_staging_dir_name)
                    && exe.is_file()
                    && is_studio_install_intact(dir)
                {
                    let standalone_dir = Paths::roblox_studio_dir();
                    let standalone_exe = Paths::roblox_studio_exe();
                    let standalone_newer = if standalone_exe != *exe
                        && is_studio_install_intact(&standalone_dir)
                    {
                        let stand_m = standalone_exe.metadata().and_then(|m| m.modified()).ok();
                        let cached_m = exe.metadata().and_then(|m| m.modified()).ok();
                        match (stand_m, cached_m) {
                            (Some(s), Some(c)) => s > c,
                            _ => false,
                        }
                    } else {
                        false
                    };

                    if !standalone_newer {
                        let _ = Self::ensure_app_settings_xml(dir);
                        return Some(RobloxStudioInfo {
                            version_dir: dir.clone(),
                            exe_path: exe.clone(),
                            version_name: ver.clone(),
                        });
                    }
                }
            }
        }

        let candidate_dirs = Self::get_all_installed_studio_dirs_with_state(state);
        let mut best: Option<(PathBuf, PathBuf, std::time::SystemTime)> = None;

        for dir in candidate_dirs {
            let exe = dir.join("RobloxStudioBeta.exe");
            if is_studio_install_intact(&dir) && exe.is_file() {
                let modified = exe
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH);

                match &best {
                    Some((_, _, best_time)) if modified > *best_time => {
                        best = Some((dir, exe, modified));
                    }
                    None => {
                        best = Some((dir, exe, modified));
                    }
                    _ => {}
                }
            }
        }

        if let Some((version_dir, exe_path, _)) = best {
            let _ = Self::ensure_app_settings_xml(&version_dir);

            let folder_name = version_dir
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "Roblox Studio".to_string());

            let version_name = if folder_name.starts_with("version-") {
                folder_name
            } else {
                #[cfg(windows)]
                let reg_ver = query_hkcu_string(r"Software\Roblox\RobloxStudio", Some("PreviousVersion"));
                #[cfg(not(windows))]
                let reg_ver: Option<String> = None;

                reg_ver.unwrap_or(folder_name)
            };

            let resolved_mtime = Self::effective_studio_cache_mtime_ms(Some(&version_dir));
            if state.cached_studio_dir.as_ref() != Some(&version_dir)
                || state.cached_studio_exe.as_ref() != Some(&exe_path)
                || state.cached_studio_version.as_ref() != Some(&version_name)
                || state.cached_studio_versions_dir_mtime_ms != resolved_mtime
            {
                let _lock = crate::config::ConfigFileLock::acquire();
                let mut disk_state = AppState::load_raw();
                disk_state.cached_studio_dir = Some(version_dir.clone());
                disk_state.cached_studio_exe = Some(exe_path.clone());
                disk_state.cached_studio_version = Some(version_name.clone());
                disk_state.cached_studio_versions_dir_mtime_ms = resolved_mtime;
                let _ = disk_state.save_cache_fast();
            }

            return Some(RobloxStudioInfo {
                version_dir,
                exe_path,
                version_name,
            });
        }

        None
    }

    /// Finds the freshest installed local Roblox Studio installation across LocalAppData, registry, and versions.
    /// Uses an O(1) directory-mtime validated cache to skip multi-root filesystem/registry enumeration on hot launches.
    #[allow(dead_code)]
    pub fn find_local_studio() -> Option<RobloxStudioInfo> {
        if Paths::has_test_roblox_studio_dir() {
            return Self::find_local_studio_with_state(&AppState::default());
        }
        let state = AppState::load_raw();
        Self::find_local_studio_with_state(&state)
    }

    /// Downloads and installs a specific Roblox version
    pub fn download_and_install<F>(version_hash: &str, progress_cb: F) -> Result<PathBuf, String>
    where
        F: FnMut(f32, &str),
    {
        let cfg = crate::config::AppConfig::load();
        Self::download_and_install_for_channel(version_hash, &cfg.roblox_channel, progress_cb)
    }

    pub fn download_and_install_for_channel<F>(
        version_hash: &str,
        channel: &str,
        mut progress_cb: F,
    ) -> Result<PathBuf, String>
    where
        F: FnMut(f32, &str),
    {
        Self::validate_version_hash(version_hash)?;
        let _install_lock = VersionInstallLock::acquire(version_hash)?;

        let versions_root = Paths::roblox_versions_dir();
        fs::create_dir_all(&versions_root).map_err(|e| e.to_string())?;
        let target_dir = versions_root.join(version_hash);
        let seq = STAGING_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let staging_dir = versions_root.join(format!(
            ".staging_{}_{}_{}",
            version_hash,
            std::process::id(),
            seq
        ));

        let _ = sweep_stale_staging_dirs(
            &versions_root,
            std::time::Duration::from_secs(STAGING_SWEEP_MAX_AGE_SECS),
            Some(&staging_dir),
        );
        if staging_dir.exists() {
            let _ = fs::remove_dir_all(&staging_dir);
        }
        fs::create_dir_all(&staging_dir).map_err(|e| e.to_string())?;
        let mut staging_guard = TempDirGuard::new(staging_dir.clone());

        let (mut package_list, from_manifest) =
            Self::fetch_manifest_packages_for_channel(version_hash, channel);
        sort_packages_lpt(&mut package_list);
        let total_pkgs = package_list.len().max(1);
        let cdn_primary = Self::cdn_base_for_channel(channel);
        let completed_counter = std::sync::atomic::AtomicUsize::new(0);

        // Pre-create all destination directories sequentially inside staging_dir
        for pkg in &package_list {
            let sub_dir = Self::package_destination(&pkg.name);
            let extract_root = if sub_dir.is_empty() {
                staging_dir.clone()
            } else {
                staging_dir.join(sub_dir)
            };
            let _ = fs::create_dir_all(&extract_root);
        }

        progress_cb(
            0.15,
            &format!("Downloading & extracting {} Roblox packages in parallel...", total_pkgs),
        );

        let (prog_tx, prog_rx) = std::sync::mpsc::channel::<(f32, String)>();
        let staging_dir_ref = &staging_dir;
        let agent = create_download_agent(true);
        let agent_ref = &agent;
        let cdn_primary_ref = &cdn_primary;
        let counter_ref = &completed_counter;
        let package_slice = package_list.as_slice();
        let next_idx = AtomicUsize::new(0);
        let aborted = AtomicBool::new(false);
        let first_err: Mutex<Option<String>> = Mutex::new(None);
        let worker_count = package_slice.len().clamp(1, 6);

        let results: Result<(), String> = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(worker_count);
            for _ in 0..worker_count {
                let tx_worker = prog_tx.clone();
                let next_ref = &next_idx;
                let aborted_ref = &aborted;
                let err_ref = &first_err;
                handles.push(scope.spawn(move || {
                    let mut buf = vec![0u8; PKG_STREAM_BUF_SIZE];
                    let mut created_dirs: HashSet<PathBuf> = HashSet::with_capacity(64);
                    loop {
                        if aborted_ref.load(Ordering::Acquire) {
                            break;
                        }
                        let pkg_idx = next_ref.fetch_add(1, Ordering::Relaxed);
                        if pkg_idx >= package_slice.len() {
                            break;
                        }
                        let pkg_meta = &package_slice[pkg_idx];
                        let pkg_name = pkg_meta.name.as_str();
                        let manifest_packed_size = (pkg_meta.packed_size > 0).then_some(pkg_meta.packed_size);
                        let sub_dir = Self::package_destination(pkg_name);
                        let extract_root = if sub_dir.is_empty() {
                            staging_dir_ref.clone()
                        } else {
                            staging_dir_ref.join(sub_dir)
                        };

                        let fallback_name = if pkg_name == "RobloxApp.zip" {
                            Some("RobloxPlayer.zip")
                        } else if pkg_name == "RobloxPlayer.zip" {
                            Some("RobloxApp.zip")
                        } else if pkg_name == "content-textures.zip" {
                            Some("content-textures2.zip")
                        } else if pkg_name == "content-textures2.zip" {
                            Some("content-textures.zip")
                        } else {
                            None
                        };

                        let mut candidate_urls: Vec<(String, bool)> = Vec::with_capacity(4);
                        candidate_urls.push((format!("{}/{}-{}", cdn_primary_ref, version_hash, pkg_name), true));
                        if cdn_primary_ref != Self::CDN_BASE {
                            candidate_urls.push((format!("{}/{}-{}", Self::CDN_BASE, version_hash, pkg_name), true));
                        }
                        if let Some(alt) = fallback_name {
                            candidate_urls.push((format!("{}/{}-{}", cdn_primary_ref, version_hash, alt), false));
                            if cdn_primary_ref != Self::CDN_BASE {
                                candidate_urls.push((format!("{}/{}-{}", Self::CDN_BASE, version_hash, alt), false));
                            }
                        }

                        let is_required = from_manifest || is_fallback_core_package(pkg_name);

                        let mut force_staged = false;
                        let mut attempt = 0usize;
                        let pkg_res: Result<bool, String> = loop {
                            if aborted_ref.load(Ordering::Acquire) {
                                break Err("Installation aborted".to_string());
                            }
                            let mut saw_transient = false;
                            let mut retry_after_wait: Option<std::time::Duration> = None;
                            let mut last_err = String::new();
                            let mut outcome: Option<Result<bool, ZipExtractError>> = None;

                            for (url, is_primary_pkg) in &candidate_urls {
                                match agent_ref.get(url).call() {
                                    Ok(response) => {
                                        if response.status() != 200 {
                                            saw_transient = true;
                                            last_err = format!(
                                                "{} ({}): unexpected HTTP {}",
                                                pkg_name,
                                                url,
                                                response.status()
                                            );
                                            continue;
                                        }
                                        let content_length = response
                                            .header("Content-Length")
                                            .and_then(|v| v.trim().parse::<u64>().ok());
                                        let expected_packed = if *is_primary_pkg {
                                            manifest_packed_size
                                        } else {
                                            None
                                        };
                                        outcome = Some(
                                            stream_download_and_extract_zip_checked(
                                                response.into_reader(),
                                                content_length,
                                                expected_packed,
                                                force_staged,
                                                pkg_name,
                                                pkg_idx,
                                                staging_dir_ref,
                                                &extract_root,
                                                &mut buf,
                                                &mut created_dirs,
                                            )
                                            .map(|()| true),
                                        );
                                        break;
                                    }
                                    Err(e) => {
                                        if is_transient_ureq_error(&e) {
                                            saw_transient = true;
                                            if let Some(wait) = ureq_retry_after_duration(&e) {
                                                retry_after_wait = Some(
                                                    retry_after_wait.map_or(wait, |prev| prev.max(wait)),
                                                );
                                            }
                                        }
                                        last_err = format!("{} ({}): {}", pkg_name, url, e);
                                    }
                                }
                            }

                            match outcome {
                                Some(Ok(done_flag)) => break Ok(done_flag),
                                Some(Err(ZipExtractError::NeedsStagedFallback(msg))) => {
                                    if !force_staged {
                                        force_staged = true;
                                        continue;
                                    }
                                    break Err(msg);
                                }
                                Some(Err(ZipExtractError::Fatal(msg))) => break Err(msg),
                                Some(Err(ZipExtractError::Transient(msg))) => {
                                    if attempt >= PKG_RETRY_BACKOFFS_MS.len() {
                                        break Err(msg);
                                    }
                                    std::thread::sleep(std::time::Duration::from_millis(
                                        PKG_RETRY_BACKOFFS_MS[attempt],
                                    ));
                                    attempt += 1;
                                }
                                None => {
                                    if saw_transient {
                                        if attempt >= PKG_RETRY_BACKOFFS_MS.len() {
                                            break Err(format!("Transient download error for {}", last_err));
                                        }
                                        let wait = retry_after_wait.unwrap_or_else(|| {
                                            std::time::Duration::from_millis(
                                                PKG_RETRY_BACKOFFS_MS[attempt],
                                            )
                                        });
                                        std::thread::sleep(wait);
                                        attempt += 1;
                                    } else if is_required {
                                        break Err(format!(
                                            "Required package download failed: {}",
                                            last_err
                                        ));
                                    } else {
                                        break Ok(false);
                                    }
                                }
                            }
                        };

                        match pkg_res {
                            Ok(true) => {
                                let done = counter_ref.fetch_add(1, Ordering::SeqCst) + 1;
                                let pct = (0.15 + 0.82 * (done as f32 / total_pkgs as f32)).clamp(0.15, 0.98);
                                let _ = tx_worker.send((
                                    pct,
                                    format!(
                                        "Extracted Roblox package ({}/{}) - {}",
                                        done, total_pkgs, pkg_name
                                    ),
                                ));
                            }
                            Ok(false) => {}
                            Err(e) => {
                                aborted_ref.store(true, Ordering::Release);
                                if let Ok(mut g) = err_ref.lock() {
                                    if g.is_none() {
                                        *g = Some(e);
                                    }
                                }
                                break;
                            }
                        }
                    }
                    drop(tx_worker);
                }));
            }
            drop(prog_tx);

            while let Ok((pct, msg)) = prog_rx.recv() {
                progress_cb(pct, &msg);
            }

            let mut panicked = false;
            for h in handles {
                if h.join().is_err() {
                    panicked = true;
                }
            }
            if let Ok(mut g) = first_err.lock() {
                if let Some(e) = g.take() {
                    return Err(e);
                }
            }
            if panicked {
                return Err("Package installer worker panicked".to_string());
            }
            Ok(())
        });

        results?;

        if !is_player_install_intact(&staging_dir) {
            return Err(
                "Roblox Player installation is incomplete (missing RobloxPlayerBeta.exe, content/, shaders/, or ssl/cacert.pem)."
                    .to_string(),
            );
        }

        // Preserve any existing Player ClientAppSettings.json into staging before atomic commit
        let staged_client_settings = staging_dir.join("ClientSettings").join("ClientAppSettings.json");
        if !staged_client_settings.exists() {
            let existing_target_settings =
                target_dir.join("ClientSettings").join("ClientAppSettings.json");
            if existing_target_settings.is_file() {
                if let Some(parent) = staged_client_settings.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = fs::copy(&existing_target_settings, &staged_client_settings);
            }
        }

        let _ = Self::ensure_app_settings_xml(&staging_dir);
        commit_staged_version_dir(&staging_dir, &target_dir)?;
        staging_guard.disarm();

        progress_cb(1.0, "Roblox installation completed!");
        let versions_mtime = Self::dir_mtime_ms(&versions_root);
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let auto_retain = crate::config::AppConfig::load().auto_pin_on_update;
        let fallback_prior = Self::list_installed_player_versions()
            .into_iter()
            .find(|v| {
                !v.version_guid.eq_ignore_ascii_case(version_hash)
                    && !v.path.join("RobloxStudioBeta.exe").is_file()
            })
            .map(|v| v.version_guid);
        let norm_channel = Self::normalize_channel_name(channel);
        {
            let _lock = crate::config::ConfigFileLock::acquire();
            let mut state = AppState::load_raw();
            let prior_guid = state
                .cached_version_guid
                .clone()
                .filter(|g| {
                    !g.trim().is_empty()
                        && !g.eq_ignore_ascii_case(version_hash)
                        && state.cached_version_dir.as_ref().map_or(true, |d| {
                            !d.join("RobloxStudioBeta.exe").is_file()
                                || d.join("RobloxPlayerBeta.exe").is_file()
                        })
                })
                .or(fallback_prior);
            Self::record_previous_player_version_on_update(
                &mut state,
                prior_guid.as_deref(),
                version_hash,
                auto_retain,
            );
            state.cached_version_dir = Some(target_dir.clone());
            state.cached_version_guid = Some(version_hash.to_string());
            state.cached_version_channel = Some(norm_channel);
            state.cached_versions_dir_mtime_ms = versions_mtime;
            state.last_version_check = now_secs;
            state.last_notified_roblox_version = None;
            let _ = state.save();
        }
        Ok(target_dir)
    }

    /// Fetches the latest build and installs all packages from setup.rbxcdn.com
    #[allow(dead_code)]
    pub fn install_latest<F>(progress_cb: F) -> Result<(String, PathBuf), String>
    where
        F: FnMut(f32, &str),
    {
        let cfg = crate::config::AppConfig::load();
        Self::install_latest_for_channel(&cfg.roblox_channel, progress_cb)
    }

    pub fn install_latest_for_channel<F>(
        channel: &str,
        mut progress_cb: F,
    ) -> Result<(String, PathBuf), String>
    where
        F: FnMut(f32, &str),
    {
        let norm_channel = Self::normalize_channel_name(channel);
        progress_cb(
            0.05,
            &format!("Connecting to Roblox CDN (channel {})...", norm_channel),
        );
        let remote = Self::fetch_latest_version_for_channel(&norm_channel)?;
        let guid = remote.client_version_upload.clone();
        progress_cb(
            0.10,
            &format!("Found {} build {}; preparing packages...", norm_channel, guid),
        );
        let path = Self::download_and_install_for_channel(&guid, &norm_channel, |pct, msg| {
            let overall = 0.10 + pct * 0.90;
            progress_cb(overall, msg);
        })?;
        Ok((guid, path))
    }

    pub fn compute_dir_size_bytes(dir: &std::path::Path) -> u64 {
        let mut total = 0u64;
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    total = total.saturating_add(entry.metadata().map(|m| m.len()).unwrap_or(0));
                } else if path.is_dir() {
                    total = total.saturating_add(Self::compute_dir_size_bytes(&path));
                }
            }
        }
        total
    }

    /// Records the prior working Roblox Player build reference when updating to a different Player build.
    /// Strictly Player-only; never touches Studio.
    pub fn record_previous_player_version_on_update(
        state: &mut AppState,
        previous_guid: Option<&str>,
        new_guid: &str,
        auto_retain: bool,
    ) {
        if !auto_retain {
            return;
        }
        let new_trimmed = new_guid.trim();
        if new_trimmed.is_empty() {
            return;
        }
        if let Some(prev) = previous_guid.map(str::trim).filter(|s| !s.is_empty()) {
            if !prev.eq_ignore_ascii_case(new_trimmed) {
                state.previous_player_version = Some(prev.to_string());
            }
        }
    }

    /// Removes superseded `RobloxPlayerBeta.exe` directories in `versions_root` while strictly
    /// preserving the newest build, any pinned build, any active `cached_version_guid`, and all Studio directories.
    #[allow(dead_code)]
    pub fn prune_old_player_versions_in(
        versions_root: &std::path::Path,
        pinned_version: Option<&str>,
        cached_latest_guid: Option<&str>,
    ) -> Result<(usize, u64), String> {
        Self::prune_old_player_versions_preserving_in(
            versions_root,
            pinned_version,
            cached_latest_guid,
            None,
        )
    }

    /// Removes superseded `RobloxPlayerBeta.exe` directories in `versions_root` while strictly
    /// preserving the newest build, any pinned build, any active `cached_version_guid`,
    /// any `previous_version` rollback target, and all Studio directories.
    pub fn prune_old_player_versions_preserving_in(
        versions_root: &std::path::Path,
        pinned_version: Option<&str>,
        cached_latest_guid: Option<&str>,
        previous_version: Option<&str>,
    ) -> Result<(usize, u64), String> {
        if !versions_root.is_dir() {
            return Ok((0, 0));
        }

        let mut player_dirs: Vec<(String, PathBuf, std::time::SystemTime)> = Vec::new();
        let entries = fs::read_dir(versions_root).map_err(|e| e.to_string())?;
        for entry in entries.flatten() {
            if is_hidden_or_staging_dir_name(&entry.file_name()) {
                continue;
            }
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let player_exe = path.join("RobloxPlayerBeta.exe");
            let studio_exe = path.join("RobloxStudioBeta.exe");
            // Strictly skip Roblox Studio directories or empty/unrecognized folders
            if !player_exe.is_file() || studio_exe.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let modified = player_exe
                .metadata()
                .and_then(|m| m.modified())
                .or_else(|_| entry.metadata().and_then(|m| m.modified()))
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            player_dirs.push((name, path, modified));
        }

        // Keep at least the newest installed Player build even if cache is empty
        player_dirs.sort_by(|a, b| b.2.cmp(&a.2));
        let newest_guid = player_dirs.first().map(|v| v.0.clone());

        let mut removed_count = 0usize;
        let mut bytes_freed = 0u64;
        for (guid, path, _) in player_dirs {
            let is_newest = newest_guid.as_deref().map_or(false, |n| n.eq_ignore_ascii_case(&guid));
            let is_pinned = pinned_version.map_or(false, |p| !p.trim().is_empty() && p.trim().eq_ignore_ascii_case(&guid));
            let is_cached = cached_latest_guid.map_or(false, |c| c.eq_ignore_ascii_case(&guid));
            let is_previous = previous_version
                .map_or(false, |p| !p.trim().is_empty() && p.trim().eq_ignore_ascii_case(&guid));
            if is_newest || is_pinned || is_cached || is_previous {
                continue;
            }

            // Atomically rename candidate version dir to a hidden sibling first: Windows rejects
            // directory rename if ANY descendant file is open, preventing hollow partial deletions.
            let size = Self::compute_dir_size_bytes(&path);
            let trash_path = versions_root.join(format!(".prune_{}_{}", guid, std::process::id()));
            if trash_path.exists() {
                let _ = fs::remove_dir_all(&trash_path);
            }
            if fs::rename(&path, &trash_path).is_ok() {
                let _ = fs::remove_dir_all(&trash_path);
                removed_count += 1;
                bytes_freed = bytes_freed.saturating_add(size);
            }
        }
        Ok((removed_count, bytes_freed))
    }

    pub fn prune_old_player_versions(pinned_version: Option<&str>) -> Result<(usize, u64), String> {
        let state = AppState::load_raw();
        Self::prune_old_player_versions_preserving_in(
            &Paths::roblox_versions_dir(),
            pinned_version,
            state.cached_version_guid.as_deref(),
            state.previous_player_version.as_deref(),
        )
    }

    pub fn rollback_to_previous_player_version(
        config: &mut crate::config::AppConfig,
        state: &mut AppState,
    ) -> Result<PlayerRollbackOutcome, String> {
        let outcome = Self::rollback_to_previous_player_version_in(
            &Paths::roblox_versions_dir(),
            config,
            state,
            false,
        )?;
        match outcome {
            PlayerRollbackOutcome::SwitchedLocal { .. } => {
                config
                    .save()
                    .map_err(|e| format!("Failed to save rollback config: {}", e))?;
                state
                    .save()
                    .map_err(|e| format!("Failed to save rollback state: {}", e))?;
                Ok(outcome)
            }
            PlayerRollbackOutcome::NeedsDownload { ref target_version } => {
                // Also check secondary installed Player roots (e.g., Bloxstrap / ProgramFiles)
                for dir in Self::get_all_installed_version_dirs() {
                    let folder_name = dir
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    if folder_name.eq_ignore_ascii_case(target_version)
                        && is_player_install_intact(&dir)
                        && !dir.join("RobloxStudioBeta.exe").is_file()
                    {
                        let current_active = config
                            .pinned_player_version
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .or_else(|| {
                                state
                                    .cached_version_guid
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_string)
                            });
                        let _ = Self::ensure_app_settings_xml(&dir);
                        config.pinned_player_version = Some(folder_name.clone());
                        state.cached_version_guid = Some(folder_name.clone());
                        state.cached_version_dir = Some(dir.clone());
                        if let Some(ref cur) = current_active {
                            if !cur.eq_ignore_ascii_case(&folder_name) {
                                state.previous_player_version = Some(cur.clone());
                            }
                        }
                        config
                            .save()
                            .map_err(|e| format!("Failed to save rollback config: {}", e))?;
                        state
                            .save()
                            .map_err(|e| format!("Failed to save rollback state: {}", e))?;
                        return Ok(PlayerRollbackOutcome::SwitchedLocal {
                            rolled_back_to: folder_name,
                            version_dir: dir,
                            superseded_version: current_active,
                        });
                    }
                }
                Ok(outcome)
            }
        }
    }

    pub fn rollback_to_previous_player_version_in(
        versions_root: &std::path::Path,
        config: &mut crate::config::AppConfig,
        state: &mut AppState,
        persist: bool,
    ) -> Result<PlayerRollbackOutcome, String> {
        let prev_guid = state
            .previous_player_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "No previous Roblox Player build is recorded yet.".to_string())?
            .to_string();

        let current_active = config
            .pinned_player_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                state
                    .cached_version_guid
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            });

        let mut matched_dir: Option<(String, PathBuf)> = None;
        let direct = versions_root.join(&prev_guid);
        if direct.is_dir() {
            matched_dir = Some((prev_guid.clone(), direct));
        } else if versions_root.is_dir() {
            if let Ok(entries) = fs::read_dir(versions_root) {
                for entry in entries.flatten() {
                    if is_hidden_or_staging_dir_name(&entry.file_name()) {
                        continue;
                    }
                    let p = entry.path();
                    if p.is_dir() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if name.eq_ignore_ascii_case(&prev_guid) {
                            matched_dir = Some((name, p));
                            break;
                        }
                    }
                }
            }
        }

        if let Some((canonical_guid, dir)) = matched_dir {
            let player_exe = dir.join("RobloxPlayerBeta.exe");
            let studio_exe = dir.join("RobloxStudioBeta.exe");
            if studio_exe.is_file() && !player_exe.is_file() {
                return Err(format!(
                    "Version directory '{}' is a Roblox Studio build and cannot be used for Player rollback.",
                    canonical_guid
                ));
            }
            if is_player_install_intact(&dir) && !studio_exe.is_file() {
                let _ = Self::ensure_app_settings_xml(&dir);
                config.pinned_player_version = Some(canonical_guid.clone());
                state.cached_version_guid = Some(canonical_guid.clone());
                state.cached_version_dir = Some(dir.clone());
                if let Some(ref cur) = current_active {
                    if !cur.eq_ignore_ascii_case(&canonical_guid) {
                        state.previous_player_version = Some(cur.clone());
                    }
                }
                if persist {
                    config
                        .save()
                        .map_err(|e| format!("Failed to save rollback config: {}", e))?;
                    state
                        .save()
                        .map_err(|e| format!("Failed to save rollback state: {}", e))?;
                }
                return Ok(PlayerRollbackOutcome::SwitchedLocal {
                    rolled_back_to: canonical_guid,
                    version_dir: dir,
                    superseded_version: current_active,
                });
            }
        }

        Ok(PlayerRollbackOutcome::NeedsDownload {
            target_version: prev_guid,
        })
    }
}

pub(crate) enum StudioApiFetchError {
    HttpStatus(u16, String),
    Transport(String),
    JsonParse(String),
}

impl StudioApiFetchError {
    pub(crate) fn should_fallback_to_legacy(&self) -> bool {
        matches!(self, Self::HttpStatus(404 | 410, _) | Self::JsonParse(_))
    }

    pub(crate) fn into_message(self) -> String {
        match self {
            Self::HttpStatus(_, msg) | Self::Transport(msg) | Self::JsonParse(msg) => msg,
        }
    }
}

pub struct RobloxStudioUpdater;

impl RobloxStudioUpdater {
    pub const STUDIO_API_URL_64: &'static str =
        "https://clientsettings.roblox.com/v2/client-version/WindowsStudio64";
    pub const STUDIO_API_URL_LEGACY: &'static str =
        "https://clientsettings.roblox.com/v2/client-version/WindowsStudio";
    pub const CDN_BASE: &'static str = RobloxUpdater::CDN_BASE;

    pub const STUDIO_PACKAGES: &'static [&'static str] = &[
        "RobloxStudio.zip",
        "ApplicationConfig.zip",
        "Libraries.zip",
        "LibrariesQt5.zip",
        "BuiltInPlugins.zip",
        "BuiltInStandalonePlugins.zip",
        "Plugins.zip",
        "StudioFonts.zip",
        "WebView2.zip",
        "redist.zip",
        "shaders.zip",
        "ssl.zip",
        "content-avatar.zip",
        "content-configs.zip",
        "content-fonts.zip",
        "content-models.zip",
        "content-qt_translations.zip",
        "content-sky.zip",
        "content-sounds.zip",
        "content-studio_svg_textures.zip",
        "content-terrain.zip",
        "content-textures2.zip",
        "content-textures3.zip",
        "content-api-docs.zip",
        "content-platform-fonts.zip",
        "content-platform-dictionaries.zip",
        "extracontent-luapackages.zip",
        "extracontent-models.zip",
        "extracontent-scripts.zip",
        "extracontent-textures.zip",
        "extracontent-translations.zip",
        "studiocontent-models.zip",
        "studiocontent-textures.zip",
    ];

    /// Maps a Roblox Studio package `.zip` archive to its relative target folder inside the Studio installation directory.
    pub fn package_destination(pkg_name: &str) -> &'static str {
        RobloxUpdater::package_destination(pkg_name)
    }

    /// Queries Roblox CDN for the latest official 64-bit Roblox Studio version (`WindowsStudio64`, with `WindowsStudio` fallback).
    pub fn fetch_latest_studio_version() -> Result<ClientVersionResponse, String> {
        Self::fetch_latest_studio_version_with_timeout(std::time::Duration::from_secs(8))
    }

    pub fn fetch_latest_studio_version_with_timeout(
        timeout: std::time::Duration,
    ) -> Result<ClientVersionResponse, String> {
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());

        let try_url = |url: &str| -> Result<ClientVersionResponse, StudioApiFetchError> {
            let resp = agent
                .get(url)
                .set(
                    "User-Agent",
                    concat!("OxideStrap/", env!("CARGO_PKG_VERSION"), " (Windows NT 10.0; Win64; x64; RobloxStudioBootstrapper)"),
                )
                .timeout(timeout)
                .call()
                .map_err(|e| match e {
                    ureq::Error::Status(code, _) => StudioApiFetchError::HttpStatus(
                        code,
                        format!("Network request failed (HTTP {}): {}", code, url),
                    ),
                    ureq::Error::Transport(t) => {
                        StudioApiFetchError::Transport(format!("Network request failed: {}", t))
                    }
                })?;

            resp.into_json::<ClientVersionResponse>().map_err(|e| {
                if e.kind() == io::ErrorKind::InvalidData {
                    StudioApiFetchError::JsonParse(format!(
                        "Failed to parse Studio version JSON: {}",
                        e
                    ))
                } else {
                    StudioApiFetchError::Transport(format!(
                        "Failed to read Studio version response: {}",
                        e
                    ))
                }
            })
        };

        // ONLY fall back to legacy WindowsStudio endpoint on HTTP 404/410 or JSON parse errors —
        // NEVER on transport/timeout/5xx errors (halves offline worst-case from 5,000ms -> 2,500ms).
        match try_url(Self::STUDIO_API_URL_64) {
            Ok(parsed) => Ok(parsed),
            Err(err) if err.should_fallback_to_legacy() => {
                try_url(Self::STUDIO_API_URL_LEGACY).map_err(StudioApiFetchError::into_message)
            }
            Err(err) => Err(err.into_message()),
        }
    }

    /// Queries `{version_hash}-rbxPkgManifest.txt` on `setup.rbxcdn.com` for all Studio `.zip` packages
    /// with full 4-line size metadata (skipping `WebView2RuntimeInstaller.zip`) sorted in LPT order,
    /// retrying transient network/5xx/429 errors automatically.
    pub fn fetch_studio_manifest_packages(version_hash: &str) -> (Vec<ManifestPackage>, bool) {
        let manifest_url = format!("{}/{}-rbxPkgManifest.txt", Self::CDN_BASE, version_hash);
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        let fetched = run_with_transient_retries(|_| {
            match agent
                .get(&manifest_url)
                .timeout(std::time::Duration::from_secs(8))
                .call()
            {
                Ok(resp) => {
                    if resp.status() != 200 {
                        return Err((
                            format!("Unexpected Studio manifest HTTP {}", resp.status()),
                            true,
                        ));
                    }
                    resp.into_string()
                        .map_err(|e| (format!("Failed reading Studio manifest: {}", e), true))
                }
                Err(e) => {
                    if let Some(wait) = ureq_retry_after_duration(&e) {
                        std::thread::sleep(wait);
                    }
                    let transient = is_transient_ureq_error(&e);
                    Err((format!("Studio manifest request failed: {}", e), transient))
                }
            }
        });
        if let Ok(text) = fetched {
            let mut pkgs = parse_rbx_pkg_manifest(&text, true);
            if !pkgs.is_empty() {
                sort_packages_lpt(&mut pkgs);
                return (pkgs, true);
            }
        }
        let fallback = Self::STUDIO_PACKAGES
            .iter()
            .map(|s| ManifestPackage {
                name: (*s).to_string(),
                md5: None,
                packed_size: 0,
                unpacked_size: 0,
            })
            .collect();
        (fallback, false)
    }

    /// Queries `{version_hash}-rbxPkgManifest.txt` on `setup.rbxcdn.com` for all Studio `.zip` packages.
    #[allow(dead_code)]
    pub fn fetch_studio_package_list(version_hash: &str) -> Vec<String> {
        Self::fetch_studio_manifest_packages(version_hash)
            .0
            .into_iter()
            .map(|p| p.name)
            .collect()
    }

    #[cfg(windows)]
    fn update_studio_registry(version_hash: &str, studio_dir: &std::path::Path) {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return;
        }
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
            KEY_WRITE, REG_SZ,
        };

        let wide_null = |s: &str| -> Vec<u16> {
            OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
        };

        let set_sz = |hkey: HKEY, name: Option<&str>, val: &str| unsafe {
            let name_w = name.map(wide_null);
            let name_ptr = name_w.as_ref().map(|v| v.as_ptr()).unwrap_or(std::ptr::null());
            let val_w = wide_null(val);
            let _ = RegSetValueExW(
                hkey,
                name_ptr,
                0,
                REG_SZ,
                val_w.as_ptr() as *const u8,
                (val_w.len() * 2) as u32,
            );
        };

        unsafe {
            // 1. Update HKCU\Software\Roblox\RobloxStudio metadata
            let studio_key = wide_null(r"Software\Roblox\RobloxStudio");
            let mut hkey: HKEY = std::ptr::null_mut();
            let mut disp = 0u32;
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                studio_key.as_ptr(),
                0,
                std::ptr::null_mut(),
                0,
                KEY_WRITE | KEY_READ,
                std::ptr::null(),
                &mut hkey,
                &mut disp,
            ) == 0
            {
                set_sz(hkey, Some("PreviousVersion"), version_hash);
                set_sz(hkey, Some("StudioDirectory"), &studio_dir.to_string_lossy());
                set_sz(
                    hkey,
                    Some("ContentFolder"),
                    &studio_dir.join("content").to_string_lossy(),
                );
                RegCloseKey(hkey);
            }

            // 2. Register HKCU\Software\Classes\roblox-studio\shell\open\command:
            // Preserve OxideStrap's Studio Edit URI interceptor whenever OxideStrap is already installed/registered
            // AND the user has not opted out of Studio protocol registration (`config.register_studio_protocol`),
            // falling back to direct RobloxStudioBeta.exe otherwise.
            let oxidestrap_exe = crate::installer::Installer::get_target_exe_path();
            let allow_oxide_studio_protocol = crate::config::AppConfig::load().register_studio_protocol;
            if allow_oxide_studio_protocol
                && (crate::installer::registry::RegistryManager::is_registered(&oxidestrap_exe)
                    || crate::installer::registry::RegistryManager::is_studio_registered(&oxidestrap_exe))
            {
                let _ = crate::installer::registry::RegistryManager::register_studio_protocols(&oxidestrap_exe);
            } else {
                let studio_exe = studio_dir.join("RobloxStudioBeta.exe");
                if studio_exe.is_file() {
                    let proto_base = wide_null(r"Software\Classes\roblox-studio");
                    let mut hp_base: HKEY = std::ptr::null_mut();
                    if RegCreateKeyExW(
                        HKEY_CURRENT_USER,
                        proto_base.as_ptr(),
                        0,
                        std::ptr::null_mut(),
                        0,
                        KEY_WRITE | KEY_READ,
                        std::ptr::null(),
                        &mut hp_base,
                        &mut disp,
                    ) == 0
                    {
                        set_sz(hp_base, None, "URL: Roblox Studio Protocol");
                        set_sz(hp_base, Some("URL Protocol"), "");
                        RegCloseKey(hp_base);
                    }

                    let proto_cmd = wide_null(r"Software\Classes\roblox-studio\shell\open\command");
                    let mut hp_cmd: HKEY = std::ptr::null_mut();
                    if RegCreateKeyExW(
                        HKEY_CURRENT_USER,
                        proto_cmd.as_ptr(),
                        0,
                        std::ptr::null_mut(),
                        0,
                        KEY_WRITE | KEY_READ,
                        std::ptr::null(),
                        &mut hp_cmd,
                        &mut disp,
                    ) == 0
                    {
                        let cmd_str = format!("\"{}\" \"%1\"", studio_exe.to_string_lossy());
                        set_sz(hp_cmd, None, &cmd_str);
                        RegCloseKey(hp_cmd);
                    }
                }
            }
        }
    }

    #[cfg(not(windows))]
    fn update_studio_registry(_version_hash: &str, _studio_dir: &std::path::Path) {}

    /// Downloads and extracts a specific Roblox Studio build (`RobloxStudioBeta.exe` and all Studio packages)
    /// into `%LocalAppData%\Roblox\Versions\{version_hash}`, preserving Studio `ClientAppSettings.json`.
    pub fn download_and_install_studio<F>(version_hash: &str, mut progress_cb: F) -> Result<PathBuf, String>
    where
        F: FnMut(f32, &str) + Send,
    {
        RobloxUpdater::validate_version_hash(version_hash)?;
        let _install_lock = VersionInstallLock::acquire(version_hash)?;

        let previous_studio = RobloxUpdater::find_local_studio();
        let versions_root = Paths::roblox_versions_dir();
        fs::create_dir_all(&versions_root).map_err(|e| e.to_string())?;
        let target_dir = versions_root.join(version_hash);
        let seq = STAGING_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let staging_dir = versions_root.join(format!(
            ".staging_{}_{}_{}",
            version_hash,
            std::process::id(),
            seq
        ));

        let _ = sweep_stale_staging_dirs(
            &versions_root,
            std::time::Duration::from_secs(STAGING_SWEEP_MAX_AGE_SECS),
            Some(&staging_dir),
        );
        if staging_dir.exists() {
            let _ = fs::remove_dir_all(&staging_dir);
        }
        fs::create_dir_all(&staging_dir).map_err(|e| e.to_string())?;
        let mut staging_guard = TempDirGuard::new(staging_dir.clone());

        let (mut package_list, from_manifest) = Self::fetch_studio_manifest_packages(version_hash);
        sort_packages_lpt(&mut package_list);
        let total_pkgs = package_list.len().max(1);
        let completed_counter = std::sync::atomic::AtomicUsize::new(0);

        for pkg in &package_list {
            let sub_dir = Self::package_destination(&pkg.name);
            let extract_root = if sub_dir.is_empty() {
                staging_dir.clone()
            } else {
                staging_dir.join(sub_dir)
            };
            let _ = fs::create_dir_all(&extract_root);
        }

        progress_cb(
            0.12,
            &format!(
                "Downloading & extracting {} Roblox Studio packages in parallel...",
                total_pkgs
            ),
        );

        let (prog_tx, prog_rx) = std::sync::mpsc::channel::<(f32, String)>();
        let staging_dir_ref = &staging_dir;
        let agent = create_download_agent(true);
        let agent_ref = &agent;
        let counter_ref = &completed_counter;
        let package_slice = package_list.as_slice();
        let next_idx = AtomicUsize::new(0);
        let aborted = AtomicBool::new(false);
        let first_err: Mutex<Option<String>> = Mutex::new(None);
        let worker_count = package_slice.len().clamp(1, 6);

        let results: Result<(), String> = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(worker_count);
            for _ in 0..worker_count {
                let tx_worker = prog_tx.clone();
                let next_ref = &next_idx;
                let aborted_ref = &aborted;
                let err_ref = &first_err;
                handles.push(scope.spawn(move || {
                    let mut buf = vec![0u8; PKG_STREAM_BUF_SIZE];
                    let mut created_dirs: HashSet<PathBuf> = HashSet::with_capacity(64);
                    loop {
                        if aborted_ref.load(Ordering::Acquire) {
                            break;
                        }
                        let pkg_idx = next_ref.fetch_add(1, Ordering::Relaxed);
                        if pkg_idx >= package_slice.len() {
                            break;
                        }
                        let pkg_meta = &package_slice[pkg_idx];
                        let pkg_name = pkg_meta.name.as_str();
                        let manifest_packed_size =
                            (pkg_meta.packed_size > 0).then_some(pkg_meta.packed_size);
                        let url = format!("{}/{}-{}", Self::CDN_BASE, version_hash, pkg_name);
                        let sub_dir = Self::package_destination(pkg_name);
                        let extract_root = if sub_dir.is_empty() {
                            staging_dir_ref.clone()
                        } else {
                            staging_dir_ref.join(sub_dir)
                        };
                        let is_required = from_manifest || is_fallback_core_package(pkg_name);

                        let mut force_staged = false;
                        let mut attempt = 0usize;
                        let pkg_res: Result<bool, String> = loop {
                            if aborted_ref.load(Ordering::Acquire) {
                                break Err("Studio installation aborted".to_string());
                            }
                            match agent_ref.get(&url).call() {
                                Ok(response) => {
                                    if response.status() != 200 {
                                        if attempt >= PKG_RETRY_BACKOFFS_MS.len() {
                                            break Err(format!(
                                                "Unexpected HTTP {} downloading Studio package {}",
                                                response.status(),
                                                pkg_name
                                            ));
                                        }
                                        std::thread::sleep(std::time::Duration::from_millis(
                                            PKG_RETRY_BACKOFFS_MS[attempt],
                                        ));
                                        attempt += 1;
                                        continue;
                                    }
                                    let content_length = response
                                        .header("Content-Length")
                                        .and_then(|v| v.trim().parse::<u64>().ok());
                                    match stream_download_and_extract_zip_checked(
                                        response.into_reader(),
                                        content_length,
                                        manifest_packed_size,
                                        force_staged,
                                        pkg_name,
                                        pkg_idx,
                                        staging_dir_ref,
                                        &extract_root,
                                        &mut buf,
                                        &mut created_dirs,
                                    ) {
                                        Ok(()) => break Ok(true),
                                        Err(ZipExtractError::NeedsStagedFallback(msg)) => {
                                            if !force_staged {
                                                force_staged = true;
                                                continue;
                                            }
                                            break Err(format!("Studio package {}: {}", pkg_name, msg));
                                        }
                                        Err(ZipExtractError::Fatal(msg)) => {
                                            break Err(format!("Studio package {}: {}", pkg_name, msg));
                                        }
                                        Err(ZipExtractError::Transient(msg)) => {
                                            if attempt >= PKG_RETRY_BACKOFFS_MS.len() {
                                                break Err(format!("Studio package {}: {}", pkg_name, msg));
                                            }
                                            std::thread::sleep(std::time::Duration::from_millis(
                                                PKG_RETRY_BACKOFFS_MS[attempt],
                                            ));
                                            attempt += 1;
                                        }
                                    }
                                }
                                Err(e) => {
                                    if is_transient_ureq_error(&e) {
                                        if attempt >= PKG_RETRY_BACKOFFS_MS.len() {
                                            break Err(format!(
                                                "Transient download error for Studio {}: {}",
                                                pkg_name, e
                                            ));
                                        }
                                        let wait = ureq_retry_after_duration(&e).unwrap_or_else(|| {
                                            std::time::Duration::from_millis(
                                                PKG_RETRY_BACKOFFS_MS[attempt],
                                            )
                                        });
                                        std::thread::sleep(wait);
                                        attempt += 1;
                                    } else if is_required {
                                        break Err(format!(
                                            "Failed to download required Studio package {}: {}",
                                            pkg_name, e
                                        ));
                                    } else {
                                        break Ok(false);
                                    }
                                }
                            }
                        };

                        match pkg_res {
                            Ok(true) => {
                                let done = counter_ref.fetch_add(1, Ordering::SeqCst) + 1;
                                let pct = (0.12 + 0.85 * (done as f32 / total_pkgs as f32)).clamp(0.12, 0.98);
                                let _ = tx_worker.send((
                                    pct,
                                    format!(
                                        "Extracted Studio package ({}/{}) - {}",
                                        done, total_pkgs, pkg_name
                                    ),
                                ));
                            }
                            Ok(false) => {}
                            Err(e) => {
                                aborted_ref.store(true, Ordering::Release);
                                if let Ok(mut g) = err_ref.lock() {
                                    if g.is_none() {
                                        *g = Some(e);
                                    }
                                }
                                break;
                            }
                        }
                    }
                    drop(tx_worker);
                }));
            }
            drop(prog_tx);

            while let Ok((pct, msg)) = prog_rx.recv() {
                progress_cb(pct, &msg);
            }

            let mut panicked = false;
            for h in handles {
                if h.join().is_err() {
                    panicked = true;
                }
            }
            if let Ok(mut g) = first_err.lock() {
                if let Some(e) = g.take() {
                    return Err(e);
                }
            }
            if panicked {
                return Err("Studio package installer worker panicked".to_string());
            }
            Ok(())
        });

        results?;

        if !is_studio_install_intact(&staging_dir) {
            return Err(
                "Roblox Studio installation is incomplete (missing RobloxStudioBeta.exe, content/, ssl/cacert.pem, or shaders/ReflectionMetadata.xml)."
                    .to_string(),
            );
        }

        // Preserve any previous Studio ClientAppSettings.json into staging before atomic commit
        let staged_client_settings = staging_dir.join("ClientSettings").join("ClientAppSettings.json");
        if !staged_client_settings.exists() {
            let existing_target_settings = target_dir.join("ClientSettings").join("ClientAppSettings.json");
            let prev_settings = if existing_target_settings.is_file() {
                Some(existing_target_settings)
            } else {
                previous_studio
                    .map(|p| p.version_dir.join("ClientSettings").join("ClientAppSettings.json"))
                    .filter(|p| p.is_file())
            };
            if let Some(old_settings) = prev_settings {
                if let Some(parent) = staged_client_settings.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = fs::copy(&old_settings, &staged_client_settings);
            }
        }

        let _ = RobloxUpdater::ensure_app_settings_xml(&staging_dir);
        commit_staged_version_dir(&staging_dir, &target_dir)?;
        staging_guard.disarm();

        let studio_exe = target_dir.join("RobloxStudioBeta.exe");
        Self::update_studio_registry(version_hash, &target_dir);

        let versions_mtime = RobloxUpdater::dir_mtime_ms(&versions_root);
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        {
            let _lock = crate::config::ConfigFileLock::acquire();
            let mut state = AppState::load_raw();
            state.cached_studio_dir = Some(target_dir.clone());
            state.cached_studio_exe = Some(studio_exe);
            state.cached_studio_version = Some(version_hash.to_string());
            state.cached_studio_versions_dir_mtime_ms = versions_mtime;
            state.last_studio_version_check = now_secs;
            state.last_notified_studio_version = None;
            let _ = state.save();
        }

        progress_cb(1.0, "Roblox Studio installation completed!");
        Ok(target_dir)
    }

    /// Queries the latest official 64-bit Roblox Studio version and downloads/installs it from `setup.rbxcdn.com`.
    pub fn install_latest_studio<F>(mut progress_cb: F) -> Result<(String, PathBuf), String>
    where
        F: FnMut(f32, &str) + Send,
    {
        progress_cb(0.05, "Connecting to Roblox Studio CDN...");
        let remote = Self::fetch_latest_studio_version()?;
        let guid = remote.client_version_upload.clone();
        progress_cb(
            0.10,
            &format!("Found latest Roblox Studio build {}; preparing packages...", guid),
        );
        let path = Self::download_and_install_studio(&guid, |pct, msg| {
            let overall = 0.10 + pct * 0.90;
            progress_cb(overall, msg);
        })?;
        Ok((guid, path))
    }
}

pub struct OxideStrapUpdater;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OxideStrapReleaseInfo {
    pub tag_name: String,
    pub html_url: String,
    pub is_newer: bool,
    pub asset_name: Option<String>,
    pub download_url: Option<String>,
    /// Exact byte size GitHub reports for the selected asset (used to reject partial / mid-upload downloads).
    pub asset_size: Option<u64>,
    /// Lowercase hex SHA-256 digest GitHub reports for the selected asset (used to reject swapped / stale binaries).
    pub asset_sha256: Option<String>,
    /// Set when a newer release exists but is still being published (assets missing / uploading).
    pub pending_publish_tag: Option<String>,
    /// Raw GitHub Release markdown notes (used to build a plain-English post-update summary).
    pub release_body: Option<String>,
}

/// Minimal GitHub release asset metadata (`GET /repos/{owner}/{repo}/releases`).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct GhAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default = "GhAsset::default_state")]
    pub state: String,
    #[serde(default)]
    pub digest: Option<String>,
}

impl GhAsset {
    fn default_state() -> String {
        "uploaded".to_string()
    }

    fn sha256_hex(&self) -> Option<String> {
        self.digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
    }
}

/// Minimal GitHub release metadata (`GET /repos/{owner}/{repo}/releases`).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct GhRelease {
    pub tag_name: String,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub assets: Vec<GhAsset>,
}

impl OxideStrapUpdater {
    pub const CURRENT_VERSION: &'static str = concat!("v", env!("CARGO_PKG_VERSION"));
    /// Every official release must contain all of these assets before any client is offered the update.
    pub const REQUIRED_RELEASE_ASSETS: [&'static str; 3] =
        ["OxideStrap-Installer.exe", "OxideStrap-x64.exe", "OxideStrap-x32.exe"];
    pub const GITHUB_REPO: &'static str = "AndrewPoke1232/oxidestrap";
    #[allow(dead_code)]
    pub const GITHUB_RELEASES_URL: &'static str = "https://github.com/AndrewPoke1232/oxidestrap/releases";
    #[allow(dead_code)]
    pub const GITHUB_API_URL: &'static str = "https://api.github.com/repos/AndrewPoke1232/oxidestrap/releases/latest";

    /// Normalizes user input such as `"https://github.com/myuser/oxidestrap/"` or `"myuser/oxidestrap.git"`
    /// into a clean `"owner/repo"` slug. Falls back to `GITHUB_REPO` if invalid.
    pub fn normalize_repo_slug(input: &str) -> String {
        let mut s = input.trim();
        if let Some(rest) = s.strip_prefix("https://github.com/") {
            s = rest;
        } else if let Some(rest) = s.strip_prefix("http://github.com/") {
            s = rest;
        } else if let Some(rest) = s.strip_prefix("github.com/") {
            s = rest;
        }
        s = s.trim_matches('/');
        if let Some(rest) = s.strip_suffix("/releases/latest") {
            s = rest;
        } else if let Some(rest) = s.strip_suffix("/releases") {
            s = rest;
        } else if let Some(rest) = s.strip_suffix(".git") {
            s = rest;
        }

        let mut parts = s.split('/').filter(|p| !p.is_empty());
        if let (Some(owner), Some(repo)) = (parts.next(), parts.next()) {
            let valid_part = |p: &str| {
                !p.is_empty()
                    && p.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
            };
            if valid_part(owner) && valid_part(repo) {
                return format!("{}/{}", owner, repo);
            }
        }
        Self::GITHUB_REPO.to_string()
    }

    pub fn releases_url_for_repo(repo_input: &str) -> String {
        let slug = Self::normalize_repo_slug(repo_input);
        format!("https://github.com/{}/releases", slug)
    }

    #[allow(dead_code)]
    pub fn api_latest_url_for_repo(repo_input: &str) -> String {
        let slug = Self::normalize_repo_slug(repo_input);
        format!("https://api.github.com/repos/{}/releases/latest", slug)
    }

    fn is_allowed_github_release_https_url(url: &str) -> bool {
        url.starts_with("https://github.com/")
            || url.starts_with("https://objects.githubusercontent.com/")
            || url.starts_with("https://release-assets.githubusercontent.com/")
            || url.starts_with("https://github-releases.githubusercontent.com/")
    }

    /// Pure 3-architecture Windows `.exe` asset selector (`"aarch64"`, `"x86_64"`, `"x86"`).
    pub(crate) fn select_best_exe_asset_for_arch(
        assets: &[(String, String)],
        target_arch: &str,
    ) -> Option<(String, String)> {
        // Priority 1: Exact architecture launcher binary (never matching installer or cross-arch binaries)
        for (name, url) in assets {
            let lower = name.to_ascii_lowercase();
            if !lower.ends_with(".exe") || lower.contains("installer") {
                continue;
            }
            let is_arm64 = lower.contains("arm64") || lower.contains("aarch64");
            let is_x64 = (lower.contains("x64") || lower.contains("amd64") || lower.contains("x86_64"))
                && !is_arm64;
            let is_x86 = (lower.contains("x32")
                || lower.contains("i686")
                || lower.contains("win32")
                || lower.contains("x86"))
                && !lower.contains("64");

            let matched = match target_arch {
                "aarch64" => is_arm64 && !lower.contains("x64") && !lower.contains("x86") && !lower.contains("amd64"),
                "x86_64" => is_x64,
                "x86" => is_x86,
                _ => false,
            };
            if matched {
                return Some((name.clone(), url.clone()));
            }
        }

        // Priority 2: Generic OxideStrap.exe (standalone universal x64 binary) strictly on x86_64
        if target_arch == "x86_64" {
            for (name, url) in assets {
                let lower = name.to_ascii_lowercase();
                if lower == "oxidestrap.exe" {
                    return Some((name.clone(), url.clone()));
                }
            }
        }

        // Priority 3: Universal self-contained OxideStrap-Installer.exe (x64/x32 only; never cross-arch launcher exes)
        if target_arch == "x86_64" || target_arch == "x86" {
            for (name, url) in assets {
                let lower = name.to_ascii_lowercase();
                if lower.ends_with(".exe")
                    && lower.contains("oxidestrap")
                    && lower.contains("installer")
                    && !lower.contains("arm64")
                    && !lower.contains("aarch64")
                {
                    return Some((name.clone(), url.clone()));
                }
            }
        }

        None
    }

    /// Selects the best matching Windows `.exe` asset from a GitHub Release for the current CPU architecture
    pub fn select_best_exe_asset(assets: &[(String, String)]) -> Option<(String, String)> {
        let arch = if cfg!(target_arch = "aarch64") {
            "aarch64"
        } else if cfg!(target_arch = "x86_64") {
            "x86_64"
        } else if cfg!(target_arch = "x86") {
            "x86"
        } else if cfg!(target_pointer_width = "64") {
            "x86_64"
        } else {
            "x86"
        };
        Self::select_best_exe_asset_for_arch(assets, arch)
    }

    /// Parse a semantic version string such as "v1.0.0", "1.0.0", or "v1.0.1-beta" into (major, minor, patch)
    pub fn parse_version_tuple(v: &str) -> Option<(u64, u64, u64)> {
        let clean = v.trim().trim_start_matches('v').trim_start_matches('V');
        let mut parts = clean.split('.');
        let major_str: String = parts.next()?.chars().take_while(|c| c.is_ascii_digit()).collect();
        let major = major_str.parse::<u64>().ok()?;
        let minor_str: String = parts.next().unwrap_or("0").chars().take_while(|c| c.is_ascii_digit()).collect();
        let minor = if minor_str.is_empty() { 0 } else { minor_str.parse::<u64>().ok()? };
        let patch_str: String = parts.next().unwrap_or("0").chars().take_while(|c| c.is_ascii_digit()).collect();
        let patch = if patch_str.is_empty() { 0 } else { patch_str.parse::<u64>().ok()? };
        Some((major, minor, patch))
    }

    /// Determines if the remote version string is strictly newer than the current version
    pub fn is_newer_version(remote: &str, current: &str) -> bool {
        if let (Some(r), Some(c)) = (Self::parse_version_tuple(remote), Self::parse_version_tuple(current)) {
            r > c
        } else {
            false
        }
    }

    /// Queries GitHub Releases API for latest published release on the default repository
    #[allow(dead_code)]
    pub fn check_for_updates() -> Result<OxideStrapReleaseInfo, String> {
        Self::check_for_updates_for_repo(Self::GITHUB_REPO)
    }

    /// Lowercase hex SHA-256 of `bytes` (used to verify downloaded updates against GitHub's published asset digest).
    #[allow(dead_code)]
    pub fn sha256_hex(bytes: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        hasher
            .finalize()
            .iter()
            .map(|b| format!("{:02x}", b))
            .collect()
    }

    /// A release is "complete" only when EVERY asset has finished uploading (`state == "uploaded"`), the launcher
    /// executable matching this machine exists with a realistic size, and (for the official repository) the full
    /// set of required assets (`Installer`, `x64`, `x32`) is present. Half-published releases are never offered.
    pub(crate) fn release_assets_complete(assets: &[GhAsset], require_full_set: bool) -> bool {
        const MIN_EXE_BYTES: u64 = 128 * 1024;
        if assets.is_empty() {
            return false;
        }
        if assets.iter().any(|a| !a.state.eq_ignore_ascii_case("uploaded")) {
            return false;
        }
        let pairs: Vec<(String, String)> = assets
            .iter()
            .map(|a| (a.name.clone(), a.browser_download_url.clone()))
            .collect();
        let Some((best_name, _)) = Self::select_best_exe_asset(&pairs) else {
            return false;
        };
        let best_ok = assets
            .iter()
            .find(|a| a.name == best_name)
            .map_or(false, |a| a.size >= MIN_EXE_BYTES);
        if !best_ok {
            return false;
        }
        if require_full_set {
            return Self::REQUIRED_RELEASE_ASSETS.iter().all(|req| {
                assets
                    .iter()
                    .any(|a| a.name.eq_ignore_ascii_case(req) && a.size >= MIN_EXE_BYTES)
            });
        }
        true
    }

    /// Pure (network-free) release selection: returns the newest release that is both newer than `current` AND
    /// fully published. A newer release that is still uploading is reported through `pending_publish_tag`
    /// instead of being offered, so a user can never install a half-published or mid-replacement update.
    pub(crate) fn select_update_candidate(
        releases: Vec<GhRelease>,
        current: &str,
        require_full_set: bool,
        fallback_url: &str,
    ) -> OxideStrapReleaseInfo {
        let mut published: Vec<GhRelease> = releases.into_iter().filter(|r| !r.draft).collect();
        published.sort_by(|a, b| {
            Self::parse_version_tuple(&b.tag_name).cmp(&Self::parse_version_tuple(&a.tag_name))
        });

        let mut pending: Option<String> = None;
        let mut best_not_newer: Option<OxideStrapReleaseInfo> = None;

        for release in published {
            let is_newer = Self::is_newer_version(&release.tag_name, current);
            let ready = Self::release_assets_complete(&release.assets, require_full_set);
            if is_newer && !ready {
                if pending.is_none() {
                    pending = Some(release.tag_name.clone());
                }
                continue;
            }
            if !ready {
                continue;
            }

            let pairs: Vec<(String, String)> = release
                .assets
                .iter()
                .map(|a| (a.name.clone(), a.browser_download_url.clone()))
                .collect();
            let best = Self::select_best_exe_asset(&pairs);
            let meta = best
                .as_ref()
                .and_then(|(n, _)| release.assets.iter().find(|a| &a.name == n));
            let info = OxideStrapReleaseInfo {
                tag_name: release.tag_name.clone(),
                html_url: release
                    .html_url
                    .clone()
                    .unwrap_or_else(|| fallback_url.to_string()),
                is_newer,
                asset_name: best.as_ref().map(|(n, _)| n.clone()),
                download_url: best.as_ref().map(|(_, u)| u.clone()),
                asset_size: meta.map(|m| m.size).filter(|s| *s > 0),
                asset_sha256: meta.and_then(|m| m.sha256_hex()),
                pending_publish_tag: None,
                release_body: release.body.clone().filter(|b| !b.trim().is_empty()),
            };

            if is_newer {
                let mut out = info;
                out.pending_publish_tag = pending;
                return out;
            }
            if best_not_newer.is_none() {
                best_not_newer = Some(info);
            }
        }

        let mut out = best_not_newer.unwrap_or_else(|| OxideStrapReleaseInfo {
            tag_name: current.to_string(),
            html_url: fallback_url.to_string(),
            is_newer: false,
            asset_name: None,
            download_url: None,
            asset_size: None,
            asset_sha256: None,
            pending_publish_tag: None,
            release_body: None,
        });
        out.pending_publish_tag = pending;
        out
    }

    /// Queries the GitHub Releases list (`/releases?per_page=15`) and selects the newest
    /// FULLY PUBLISHED release newer than the running build (see `select_update_candidate`).
    pub fn check_for_updates_for_repo(repo_input: &str) -> Result<OxideStrapReleaseInfo, String> {
        Self::check_for_updates_for_repo_with_timeout(repo_input, std::time::Duration::from_secs(8))
    }

    /// Bounded-timeout variant of `check_for_updates_for_repo` for pre-launch Splash checks.
    pub fn check_for_updates_for_repo_with_timeout(
        repo_input: &str,
        timeout: std::time::Duration,
    ) -> Result<OxideStrapReleaseInfo, String> {
        let slug = Self::normalize_repo_slug(repo_input);
        let fallback_releases_url = Self::releases_url_for_repo(&slug);
        let list_url = format!("https://api.github.com/repos/{}/releases?per_page=15", slug);
        let require_full_set = slug.eq_ignore_ascii_case(Self::GITHUB_REPO);

        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        let resp = agent
            .get(&list_url)
            .set(
                "User-Agent",
                concat!(
                    "OxideStrap-Launcher/",
                    env!("CARGO_PKG_VERSION"),
                    " (Windows NT 10.0; Win64; x64; OxideStrapUpdater)"
                ),
            )
            .set("Accept", "application/vnd.github.v3+json")
            .set("Cache-Control", "no-cache")
            .timeout(timeout)
            .call();

        match resp {
            Ok(response) => {
                let releases: Vec<GhRelease> = response
                    .into_json()
                    .map_err(|e| format!("Failed to parse GitHub release JSON: {}", e))?;
                Ok(Self::select_update_candidate(
                    releases,
                    Self::CURRENT_VERSION,
                    require_full_set,
                    &fallback_releases_url,
                ))
            }
            Err(ureq::Error::Status(404, _)) => Ok(Self::select_update_candidate(
                Vec::new(),
                Self::CURRENT_VERSION,
                require_full_set,
                &fallback_releases_url,
            )),
            Err(ureq::Error::Status(403, _)) => {
                Err("GitHub API rate limit reached. Please check releases directly.".to_string())
            }
            Err(ureq::Error::Status(429, _)) => {
                Err("GitHub API rate limit reached (429). Please check releases directly.".to_string())
            }
            Err(e) => Err(format!("Network request failed: {}", e)),
        }
    }

    /// Suppresses `info.is_newer` when `skipped_version` matches `info.tag_name`.
    pub fn apply_skipped_version_filter(
        info: &mut OxideStrapReleaseInfo,
        skipped_version: Option<&str>,
    ) {
        if !info.is_newer {
            return;
        }
        if let Some(skipped) = skipped_version.map(str::trim).filter(|s| !s.is_empty()) {
            let same_tag = skipped.eq_ignore_ascii_case(&info.tag_name)
                || (Self::parse_version_tuple(skipped).is_some()
                    && Self::parse_version_tuple(skipped)
                        == Self::parse_version_tuple(&info.tag_name));
            if same_tag {
                info.is_newer = false;
            }
        }
    }

    /// Queries GitHub Releases for a newer OxideStrap version while honoring `skipped_version`.
    #[allow(dead_code)]
    pub fn check_for_update(
        repo_input: &str,
        skipped_version: Option<&str>,
    ) -> Result<OxideStrapReleaseInfo, String> {
        Self::check_for_update_with_timeout(
            repo_input,
            skipped_version,
            std::time::Duration::from_secs(8),
        )
    }

    /// Bounded-timeout OxideStrap update check honoring `skipped_version`.
    pub fn check_for_update_with_timeout(
        repo_input: &str,
        skipped_version: Option<&str>,
        timeout: std::time::Duration,
    ) -> Result<OxideStrapReleaseInfo, String> {
        let mut info = Self::check_for_updates_for_repo_with_timeout(repo_input, timeout)?;
        Self::apply_skipped_version_filter(&mut info, skipped_version);
        Ok(info)
    }

    /// Install path used by the UI: re-queries GitHub RIGHT BEFORE downloading (never trusts metadata from an
    /// earlier check, which may predate a re-upload), then downloads and verifies size + SHA-256 before installing.
    pub fn download_and_apply_verified_update(repo_input: &str) -> Result<PathBuf, String> {
        Self::download_and_apply_verified_update_with_progress(repo_input, |_, _| {})
    }

    /// Re-queries GitHub immediately before downloading, streams the release binary with live
    /// progress reporting `(0.0..=1.0, status)`, verifies exact byte size + SHA-256 + Windows PE `MZ`
    /// header, and atomically replaces the running executable.
    pub fn download_and_apply_verified_update_with_progress<F>(
        repo_input: &str,
        mut on_progress: F,
    ) -> Result<PathBuf, String>
    where
        F: FnMut(f32, &str),
    {
        on_progress(0.05, "Verifying latest OxideStrap release metadata...");
        let fresh = Self::check_for_updates_for_repo(repo_input)?;
        if !fresh.is_newer {
            return Err(match fresh.pending_publish_tag {
                Some(tag) => format!(
                    "{} is still being published (assets uploading). Nothing was installed - please try again in a minute.",
                    tag
                ),
                None => "No newer fully-published release is available right now.".to_string(),
            });
        }
        let url = fresh
            .download_url
            .clone()
            .ok_or_else(|| "The newest release has no matching Windows executable yet.".to_string())?;
        let is_official_repo =
            Self::normalize_repo_slug(repo_input).eq_ignore_ascii_case(Self::GITHUB_REPO);
        if is_official_repo && fresh.asset_sha256.is_none() {
            return Err(
                "Refused self-update: official GitHub release asset is missing a SHA-256 digest."
                    .to_string(),
            );
        }
        on_progress(
            0.12,
            &format!("Downloading OxideStrap {}...", fresh.tag_name),
        );
        let updated_path = Self::download_and_apply_self_update_with_progress(
            &url,
            fresh.asset_size,
            fresh.asset_sha256.as_deref(),
            on_progress,
        )?;
        let post_notes = Self::build_post_update_release_notes(
            Some(Self::CURRENT_VERSION),
            &fresh.tag_name,
            &fresh.html_url,
            fresh.release_body.as_deref(),
        );
        let _ = crate::config::AppState::update_atomic(|state| {
            state.pending_post_update_notes = Some(post_notes);
        });
        Ok(updated_path)
    }

    /// Hand-written plain-English highlights baked into each release so updates show a quick,
    /// jargon-free summary immediately even offline or when upgrading from older builds.
    pub fn builtin_plain_release_notes(tag: &str) -> Option<Vec<crate::config::PlainReleaseNoteItem>> {
        use crate::config::PlainReleaseNoteItem;
        let item = |t: &str, title: &str, detail: &str| PlainReleaseNoteItem {
            tag: t.to_string(),
            title: title.to_string(),
            detail: detail.to_string(),
        };
        match Self::parse_version_tuple(tag)? {
            (0, 8, 0) => Some(vec![
                item(
                    "NEW",
                    "3 UI Layouts",
                    "Pick between Top Tabs, Left Sidebar, or Slim Dock right in Themes or Settings.",
                ),
                item(
                    "FASTER",
                    "Quicker Roblox & Studio Startup",
                    "Added smart pre-warming and caching so Roblox and Roblox Studio open much faster.",
                ),
                item(
                    "NEW",
                    "Real 3D Nordic Aurora & 22 Languages",
                    "Upgraded Nordic Aurora with smooth volumetric lights and translated the app into 22 languages.",
                ),
                item(
                    "FIXED",
                    "Your Roblox Settings Stay Safe",
                    "Stopped Roblox graphics and volume settings from ever getting wiped or overwritten.",
                ),
            ]),
            (0, 9, 0) => Some(vec![
                item(
                    "NEW",
                    "Resize the Window Freely",
                    "Drag any edge or corner to resize OxideStrap cleanly without overlapping or cut-off buttons.",
                ),
                item(
                    "NEW",
                    "Optional RuStudio Fast Editor",
                    "Launch Roblox Studio places in RuStudio for a much snappier editor (off by default; toggle in Dashboard or Setup).",
                ),
                item(
                    "NEW",
                    "More Cursor Maker Freedom & Black & Silver Theme",
                    "Draw custom pixel cursors, mix more shapes and animations, and try the new Black & Silver theme.",
                ),
                item(
                    "FIXED",
                    "Smarter Automatic Crash Reports",
                    "Filtered out false crash alerts and enabled automatic crash sending to help fix real bugs faster (opt out anytime).",
                ),
                item(
                    "FIXED",
                    "Cleaner Theme Visuals & Update Notes",
                    "Fixed Nordic Aurora sky framing, smoothed Abyssal Deep Sea waves, and added quick plain-English update summaries.",
                ),
            ]),
            _ => None,
        }
    }

    fn strip_markdown_to_plain_text(raw: &str) -> String {
        // Convert markdown links `[label](url)` -> `label`, drop images `![alt](url)`.
        let mut s = String::with_capacity(raw.len());
        let bytes = raw.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'!' && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
                if let Some(close_b) = raw[i + 2..].find(']') {
                    let after_b = i + 2 + close_b + 1;
                    if after_b < bytes.len() && bytes[after_b] == b'(' {
                        if let Some(close_p) = raw[after_b + 1..].find(')') {
                            i = after_b + 1 + close_p + 1;
                            continue;
                        }
                    }
                }
            }
            if bytes[i] == b'[' {
                if let Some(close_b) = raw[i + 1..].find(']') {
                    let after_b = i + 1 + close_b + 1;
                    if after_b < bytes.len() && bytes[after_b] == b'(' {
                        if let Some(close_p) = raw[after_b + 1..].find(')') {
                            let label = &raw[i + 1..i + 1 + close_b];
                            // Skip bare commit hash links like `([0c01696](...))`
                            let is_hex_hash = label.len() >= 7
                                && label.len() <= 40
                                && label.chars().all(|c| c.is_ascii_hexdigit());
                            if !is_hex_hash {
                                s.push_str(label);
                            }
                            i = after_b + 1 + close_p + 1;
                            continue;
                        }
                    }
                }
            }
            let ch = raw[i..].chars().next().unwrap();
            i += ch.len_utf8();
            if ch == '*' || ch == '`' || ch == '~' {
                continue;
            }
            s.push(ch);
        }

        // Strip parenthetical developer noise: `(#123)`, `(0xC0000005)`, `(src/...)`, empty `()`
        let mut no_dev_parens = String::with_capacity(s.len());
        let mut idx = 0;
        while idx < s.len() {
            if s.as_bytes()[idx] == b'(' {
                if let Some(rel_close) = s[idx + 1..].find(')') {
                    let inner = s[idx + 1..idx + 1 + rel_close].trim();
                    let lower = inner.to_ascii_lowercase();
                    let is_dev_noise = inner.is_empty()
                        || lower.starts_with('#')
                        || lower.starts_with("0x")
                        || lower.starts_with("src/")
                        || lower.starts_with("src\\")
                        || lower.contains(".rs")
                        || lower.contains("status_")
                        || lower.contains("sha-256")
                        || lower.contains("sha256")
                        || (inner.len() >= 7
                            && inner.len() <= 40
                            && inner.chars().all(|c| c.is_ascii_hexdigit()));
                    if is_dev_noise {
                        idx = idx + 1 + rel_close + 1;
                        continue;
                    }
                }
            }
            let ch = s[idx..].chars().next().unwrap();
            idx += ch.len_utf8();
            no_dev_parens.push(ch);
        }

        // Strip bare https:// URLs and 64-hex hashes, replace common tech acronyms with plain words
        let mut words: Vec<String> = Vec::new();
        for tok in no_dev_parens.split_whitespace() {
            let trimmed = tok.trim_matches(|c: char| c == ',' || c == ';' || c == '(' || c == ')');
            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                continue;
            }
            if trimmed.len() == 64 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
                continue;
            }
            let replaced = match trimmed {
                "FBO" | "GLSL" => "graphics",
                "NVAPI" | "ADLX" | "IGCL" => "GPU driver",
                "HWND" => "window",
                "OAuth" => "sign-in",
                "CRT" | "+crt-static" => "Windows runtime",
                "CLI" => "command-line",
                "LTO" => "build",
                "PTR" => "server location",
                _ => tok,
            };
            words.push(replaced.to_string());
        }

        // Strip leading non-alphanumeric emoji/bullet noise (preserving `[NEW]` / `"..."` prefixes)
        let joined = words.join(" ");
        joined
            .trim_start_matches(|c: char| !c.is_ascii_alphanumeric() && c != '"' && c != '[')
            .replace(" ,", ",")
            .replace(" .", ".")
            .trim()
            .to_string()
    }

    fn truncate_plain_sentence(text: &str, max_chars: usize) -> String {
        let count = text.chars().count();
        if count <= max_chars {
            return text.to_string();
        }
        let budget = max_chars.saturating_sub(3);
        let prefix: String = text.chars().take(budget).collect();
        let cut = prefix.rfind(' ').unwrap_or(prefix.len());
        let clean = prefix[..cut]
            .trim_end_matches(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '-' || c == ':');
        format!("{}...", clean)
    }

    fn classify_plain_highlight(section_hint: &str, text: &str) -> &'static str {
        let lower_t = text.to_ascii_lowercase();
        let lower_s = section_hint.to_ascii_lowercase();
        let has_word = |hay: &str, needle: &str| {
            hay.split(|c: char| !c.is_ascii_alphanumeric())
                .any(|w| w == needle)
        };
        if lower_t.starts_with("fix")
            || lower_t.starts_with("resolv")
            || lower_t.starts_with("stop")
            || lower_t.starts_with("prevent")
            || lower_t.contains("crash")
            || has_word(&lower_t, "bug")
            || has_word(&lower_t, "bugs")
            || lower_s.contains("fix")
            || has_word(&lower_s, "bug")
        {
            "FIXED"
        } else if lower_t.contains("faster")
            || lower_t.contains("speed")
            || lower_t.contains("optim")
            || has_word(&lower_t, "cpu")
            || has_word(&lower_t, "memory")
            || has_word(&lower_t, "ram")
            || has_word(&lower_t, "latency")
            || has_word(&lower_t, "ping")
            || has_word(&lower_t, "fps")
            || lower_s.contains("perf")
            || lower_s.contains("speed")
        {
            "FASTER"
        } else if lower_t.starts_with("add")
            || has_word(&lower_t, "new")
            || lower_t.starts_with("introduc")
            || lower_t.contains("theme")
            || has_word(&lower_t, "mode")
            || lower_t.contains("resiz")
            || has_word(&lower_s, "new")
            || lower_s.contains("feature")
            || lower_s.contains("added")
        {
            "NEW"
        } else {
            "CHANGE"
        }
    }

    /// Distills arbitrary GitHub Release Markdown into up to `max_items` ultra-short,
    /// jargon-free plain-English highlights designed for people who skim in 5 seconds.
    pub fn summarize_release_notes_plain_english(
        raw_markdown: &str,
        max_items: usize,
    ) -> Vec<crate::config::PlainReleaseNoteItem> {
        use crate::config::PlainReleaseNoteItem;
        if max_items == 0 || raw_markdown.trim().is_empty() {
            return Vec::new();
        }

        let mut priority_items: Vec<PlainReleaseNoteItem> = Vec::new();
        let mut general_items: Vec<PlainReleaseNoteItem> = Vec::new();
        let mut seen_keys: std::collections::HashSet<String> = std::collections::HashSet::new();

        let mut in_code_block = false;
        let mut current_heading = String::new();
        let mut in_noise_section = false;
        let mut in_priority_section = false;

        for raw_line in raw_markdown.lines() {
            let trimmed = raw_line.trim();
            if trimmed.starts_with("```") {
                in_code_block = !in_code_block;
                continue;
            }
            if in_code_block || trimmed.is_empty() || trimmed.starts_with('|') || trimmed.starts_with("<!--") {
                continue;
            }
            if trimmed.chars().all(|c| c == '-' || c == '=' || c == '*' || c == '_') && trimmed.len() >= 3 {
                continue;
            }

            if trimmed.starts_with('#') {
                let heading = trimmed.trim_start_matches('#').trim();
                let h_low = heading.to_ascii_lowercase();
                current_heading = heading.to_string();
                in_priority_section = h_low.contains("plain english")
                    || h_low.contains("quick summary")
                    || h_low.contains("tl;dr")
                    || h_low.contains("tldr")
                    || h_low.contains("highlights")
                    || h_low.contains("what's new")
                    || h_low.contains("whats new");
                in_noise_section = h_low.contains("checksum")
                    || h_low.contains("sha-256")
                    || h_low.contains("sha256")
                    || h_low.contains("download")
                    || h_low.contains("asset")
                    || h_low.contains("install")
                    || h_low.contains("verif")
                    || h_low.contains("technical")
                    || h_low.contains("full changelog")
                    || h_low.contains("contributor")
                    || h_low.contains("build info");
                continue;
            }

            if in_noise_section {
                continue;
            }

            // Accept markdown bullets (`- `, `* `, `• `) or numbered items (`1. `)
            let bullet_body = if let Some(rest) = trimmed
                .strip_prefix("- ")
                .or_else(|| trimmed.strip_prefix("* "))
                .or_else(|| trimmed.strip_prefix("\u{2022} "))
            {
                rest
            } else {
                let digits = trimmed.chars().take_while(|c| c.is_ascii_digit()).count();
                if digits > 0 && trimmed[digits..].starts_with(". ") {
                    &trimmed[digits + 2..]
                } else {
                    continue;
                }
            };

            let plain = Self::strip_markdown_to_plain_text(bullet_body);
            if plain.len() < 8 {
                continue;
            }

            // Skip lines that are still mostly file paths or checksum boilerplate
            let low = plain.to_ascii_lowercase();
            if low.starts_with("full changelog")
                || low.starts_with("sha256")
                || low.starts_with("sha-256")
                || low.contains(".exe") && low.contains("mb")
            {
                continue;
            }

            // Extract optional explicit tag prefix like `[NEW] ...` / `NEW: ...`
            let mut explicit_tag: Option<&'static str> = None;
            let mut body_for_split = plain.as_str();
            for (prefix, tag) in [
                ("[NEW]", "NEW"),
                ("[FASTER]", "FASTER"),
                ("[FIXED]", "FIXED"),
                ("[CHANGE]", "CHANGE"),
                ("NEW:", "NEW"),
                ("FASTER:", "FASTER"),
                ("FIXED:", "FIXED"),
            ] {
                if let Some(rest) = body_for_split
                    .get(..prefix.len())
                    .filter(|p| p.eq_ignore_ascii_case(prefix))
                    .map(|_| body_for_split[prefix.len()..].trim())
                {
                    explicit_tag = Some(tag);
                    body_for_split = rest;
                    break;
                }
            }

            let tag = explicit_tag
                .unwrap_or_else(|| Self::classify_plain_highlight(&current_heading, body_for_split));

            // Split short `Title: Detail` or `Title - Detail` / `Title — Detail` for instant scanning
            let (title, detail) = if let Some((l, r)) = body_for_split
                .split_once(": ")
                .or_else(|| body_for_split.split_once(" \u{2014} "))
                .or_else(|| body_for_split.split_once(" -- "))
                .or_else(|| body_for_split.split_once(" - "))
            {
                let lt = l.trim();
                let rt = r.trim();
                if !lt.is_empty() && lt.chars().count() <= 46 && !rt.is_empty() {
                    (lt.to_string(), Self::truncate_plain_sentence(rt, 125))
                } else {
                    (String::new(), Self::truncate_plain_sentence(body_for_split, 125))
                }
            } else {
                (String::new(), Self::truncate_plain_sentence(body_for_split, 125))
            };

            let dedupe_key = format!("{}|{}", title.to_ascii_lowercase(), detail.to_ascii_lowercase());
            if !seen_keys.insert(dedupe_key) {
                continue;
            }

            let item = PlainReleaseNoteItem {
                tag: tag.to_string(),
                title,
                detail,
            };
            if in_priority_section {
                priority_items.push(item);
            } else {
                general_items.push(item);
            }
        }

        let mut out = Vec::with_capacity(max_items);
        for item in priority_items.into_iter().chain(general_items) {
            if out.len() >= max_items {
                break;
            }
            out.push(item);
        }
        out
    }

    /// Builds a ready-to-display `PostUpdateReleaseNotes` payload from live GitHub notes,
    /// built-in plain-English release highlights, or a clean universal fallback.
    pub fn build_post_update_release_notes(
        from_version: Option<&str>,
        to_version: &str,
        release_url: &str,
        raw_body: Option<&str>,
    ) -> crate::config::PostUpdateReleaseNotes {
        use crate::config::{PlainReleaseNoteItem, PostUpdateReleaseNotes};

        let raw_trimmed = raw_body.unwrap_or("").trim().to_string();
        let distilled = if raw_trimmed.is_empty() {
            Vec::new()
        } else {
            Self::summarize_release_notes_plain_english(&raw_trimmed, 5)
        };

        let items = if !distilled.is_empty() {
            distilled
        } else if let Some(builtin) = Self::builtin_plain_release_notes(to_version) {
            builtin
        } else {
            vec![PlainReleaseNoteItem {
                tag: "CHANGE".to_string(),
                title: "Updated to the latest version".to_string(),
                detail: "Includes the newest improvements, speedups, and bug fixes for OxideStrap."
                    .to_string(),
            }]
        };

        PostUpdateReleaseNotes {
            from_version: from_version
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case(to_version))
                .map(|s| s.to_string()),
            to_version: to_version.trim().to_string(),
            release_url: release_url.trim().to_string(),
            raw_body: raw_trimmed,
            items,
        }
    }

    /// Streams a self-update HTTP reader directly into `staging_path` using a 64 KB buffer while
    /// incrementally hashing SHA-256, enforcing `max_bytes`, and validating `MZ` PE header + >= 128 KB size.
    /// Automatically deletes `staging_path` on any error before touching `target_exe`.
    #[allow(dead_code)]
    fn stream_and_verify_self_update_to_file<R: Read>(
        reader: R,
        staging_path: &std::path::Path,
        expected_size: Option<u64>,
        expected_sha256: Option<&str>,
        max_bytes: u64,
    ) -> Result<u64, String> {
        Self::stream_and_verify_self_update_to_file_with_progress(
            reader,
            staging_path,
            expected_size,
            expected_size,
            expected_sha256,
            max_bytes,
            |_, _| {},
        )
    }

    fn stream_and_verify_self_update_to_file_with_progress<R: Read, F: FnMut(f32, &str)>(
        mut reader: R,
        staging_path: &std::path::Path,
        expected_size: Option<u64>,
        progress_total_hint: Option<u64>,
        expected_sha256: Option<&str>,
        max_bytes: u64,
        mut on_progress: F,
    ) -> Result<u64, String> {
        use sha2::{Digest, Sha256};

        let mut staging_guard = TempFileGuard::new(staging_path.to_path_buf());
        let mut hasher = Sha256::new();
        let mut total_bytes: u64 = 0;
        let mut last_reported_bytes: u64 = 0;
        let mut mz_magic = [0u8; 2];
        let mut mz_len = 0usize;

        {
            let file = File::create(staging_path)
                .map_err(|e| format!("Failed to stage downloaded executable: {}", e))?;
            let mut writer = BufWriter::with_capacity(PKG_STREAM_BUF_SIZE, file);
            let mut buf = vec![0u8; PKG_STREAM_BUF_SIZE];

            loop {
                let n = match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(format!("Interrupted while downloading update: {}", e)),
                };
                if mz_len < 2 {
                    let take = (2 - mz_len).min(n);
                    mz_magic[mz_len..mz_len + take].copy_from_slice(&buf[..take]);
                    mz_len += take;
                }
                total_bytes = total_bytes.saturating_add(n as u64);
                if total_bytes > max_bytes {
                    return Err(format!(
                        "Update download exceeded maximum size limit ({} bytes). Nothing was installed.",
                        max_bytes
                    ));
                }
                hasher.update(&buf[..n]);
                writer
                    .write_all(&buf[..n])
                    .map_err(|e| format!("Failed to stage downloaded executable: {}", e))?;

                if total_bytes.saturating_sub(last_reported_bytes) >= 128 * 1024
                    || progress_total_hint.map_or(false, |t| t > 0 && total_bytes >= t)
                {
                    last_reported_bytes = total_bytes;
                    let mb = total_bytes as f64 / (1024.0 * 1024.0);
                    if let Some(total_hint) = progress_total_hint.filter(|&t| t > 0) {
                        let frac = (total_bytes as f32 / total_hint as f32).clamp(0.0, 1.0);
                        let pct = 0.15 + 0.70 * frac;
                        let total_mb = total_hint as f64 / (1024.0 * 1024.0);
                        on_progress(
                            pct,
                            &format!("Downloading OxideStrap... {:.1} / {:.1} MB", mb, total_mb),
                        );
                    } else {
                        let approx = (0.15 + (total_bytes as f32 / (10.0 * 1024.0 * 1024.0)) * 0.65)
                            .clamp(0.15, 0.80);
                        on_progress(approx, &format!("Downloading OxideStrap... {:.1} MB", mb));
                    }
                }
            }
            writer
                .flush()
                .map_err(|e| format!("Failed to stage downloaded executable: {}", e))?;
        }

        on_progress(0.88, "Verifying SHA-256 checksum & executable integrity...");

        if let Some(expected) = expected_size {
            if total_bytes != expected {
                return Err(format!(
                    "Update download is incomplete or the release is still being published ({} of {} bytes). Nothing was installed - please try again in a minute.",
                    total_bytes, expected
                ));
            }
        }
        if let Some(expected_hash) = expected_sha256 {
            let actual: String = hasher
                .finalize()
                .iter()
                .map(|b| format!("{:02x}", b))
                .collect();
            if !actual.eq_ignore_ascii_case(expected_hash.trim()) {
                return Err(
                    "Update integrity check failed (SHA-256 mismatch): the release file changed while downloading. Nothing was installed - please check for updates again."
                        .to_string(),
                );
            }
        }

        if total_bytes < 128 * 1024 {
            return Err(format!(
                "Downloaded file is too small ({} bytes) to be a valid OxideStrap executable.",
                total_bytes
            ));
        }
        if mz_len < 2 || &mz_magic != b"MZ" {
            return Err(
                "Downloaded file does not have a valid Windows PE (MZ) executable header."
                    .to_string(),
            );
        }

        staging_guard.disarm();
        Ok(total_bytes)
    }

    /// Downloads a new OxideStrap release `.exe` from GitHub Releases directly to a staged file via 64 KB
    /// streaming, verifies its exact byte size, SHA-256 digest, and Windows PE `MZ` header, and only then
    /// atomically replaces the running executable in-place using NTFS rename (`OxideStrap.exe` -> `.old`).
    /// Nothing is touched on disk unless every integrity check passes.
    #[allow(dead_code)]
    pub fn download_and_apply_self_update(
        download_url: &str,
        expected_size: Option<u64>,
        expected_sha256: Option<&str>,
    ) -> Result<PathBuf, String> {
        Self::download_and_apply_self_update_with_progress(
            download_url,
            expected_size,
            expected_sha256,
            |_, _| {},
        )
    }

    pub fn download_and_apply_self_update_with_progress<F>(
        download_url: &str,
        expected_size: Option<u64>,
        expected_sha256: Option<&str>,
        mut on_progress: F,
    ) -> Result<PathBuf, String>
    where
        F: FnMut(f32, &str),
    {
        if !Self::is_allowed_github_release_https_url(download_url) {
            return Err("Rejected self-update URL: must originate from official GitHub Releases HTTPS domain.".to_string());
        }
        let official_prefix = format!("https://github.com/{}/", Self::GITHUB_REPO).to_ascii_lowercase();
        if download_url.to_ascii_lowercase().starts_with(&official_prefix) && expected_sha256.is_none() {
            return Err(
                "Refused self-update from official repository without an expected SHA-256 checksum."
                    .to_string(),
            );
        }

        let current_exe = std::env::current_exe()
            .map_err(|e| format!("Failed to locate running OxideStrap executable: {}", e))?;

        let agent = create_download_agent(true);
        let resp = agent
            .get(download_url)
            .set(
                "User-Agent",
                concat!(
                    "OxideStrap-Launcher/",
                    env!("CARGO_PKG_VERSION"),
                    " (Windows; SelfUpdater)"
                ),
            )
            .set("Cache-Control", "no-cache")
            .call()
            .map_err(|e| format!("Failed to download release binary: {}", e))?;

        if resp.status() != 200 {
            return Err(format!(
                "Unexpected HTTP {} while downloading OxideStrap release binary.",
                resp.status()
            ));
        }
        if !Self::is_allowed_github_release_https_url(resp.get_url()) {
            return Err(format!(
                "Rejected self-update redirect target: '{}' is not an allowlisted GitHub Releases HTTPS host.",
                resp.get_url()
            ));
        }

        let content_length_hint = expected_size.or_else(|| {
            resp.header("Content-Length")
                .and_then(|v| v.trim().parse::<u64>().ok())
        });
        let staging_path = current_exe.with_extension(format!("exe.update_tmp_{}", std::process::id()));
        Self::stream_and_verify_self_update_to_file_with_progress(
            resp.into_reader(),
            &staging_path,
            expected_size,
            content_length_hint,
            expected_sha256,
            MAX_SELF_UPDATE_BYTES,
            &mut on_progress,
        )?;
        on_progress(0.94, "Replacing OxideStrap executable...");
        Self::rotate_and_replace_executable_from_staged(&current_exe, &staging_path)?;

        // Also keep %LocalAppData%\OxideStrap\OxideStrap.exe synchronized via file-to-file copy (zero RAM spike)
        let installed_exe = Paths::oxidestrap_dir().join("OxideStrap.exe");
        if !crate::installer::Installer::is_same_file(&installed_exe, &current_exe) {
            if let Some(parent) = installed_exe.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let installed_staging =
                installed_exe.with_extension(format!("exe.update_tmp_{}", std::process::id()));
            if fs::copy(&current_exe, &installed_staging).is_ok() {
                let _ = Self::rotate_and_replace_executable_from_staged(
                    &installed_exe,
                    &installed_staging,
                );
                let _ = fs::remove_file(&installed_staging);
            }
        }

        on_progress(1.0, "OxideStrap update applied!");
        Ok(current_exe)
    }

    /// Normalizes CLI arguments forwarded across an OxideStrap self-update relaunch
    /// (drops empty entries while preserving launch URIs, file paths, and flags verbatim).
    pub fn sanitize_relaunch_forward_args(forward_args: &[String]) -> Vec<String> {
        forward_args
            .iter()
            .filter(|a| !a.trim().is_empty())
            .cloned()
            .collect()
    }

    /// Formats a display/command-line preview string for relaunching an updated executable
    /// with forwarded arguments (quoting arguments containing whitespace or quotes).
    #[allow(dead_code)]
    pub fn format_relaunch_command_line(
        exe_path: &std::path::Path,
        forward_args: &[String],
    ) -> String {
        let mut parts = Vec::with_capacity(forward_args.len() + 1);
        parts.push(format!("\"{}\"", exe_path.display()));
        for arg in Self::sanitize_relaunch_forward_args(forward_args) {
            if arg.contains(' ') || arg.contains('\t') || arg.contains('"') {
                parts.push(format!("\"{}\"", arg.replace('"', "\\\"")));
            } else {
                parts.push(arg);
            }
        }
        parts.join(" ")
    }

    /// Spawns the newly updated `OxideStrap.exe` forwarding the original CLI arguments
    /// (such as a `roblox-player:` or `roblox-studio:` launch URI) so self-updating during
    /// a website Play/Edit click seamlessly launches Roblox right afterward.
    pub fn relaunch_updated_exe_with_args(
        exe_path: &std::path::Path,
        forward_args: &[String],
    ) -> Result<(), String> {
        if !exe_path.is_file() {
            return Err(format!(
                "Updated OxideStrap executable not found at {}",
                exe_path.display()
            ));
        }
        let clean_args = Self::sanitize_relaunch_forward_args(forward_args);
        let mut cmd = std::process::Command::new(exe_path);
        cmd.args(&clean_args);
        if let Some(parent) = exe_path.parent() {
            cmd.current_dir(parent);
        }
        cmd.spawn()
            .map_err(|e| format!("Failed to relaunch updated OxideStrap: {}", e))?;
        Ok(())
    }

    /// Atomically rotates an executable on Windows (`target_exe` -> `target_exe.old` or a free `.old.<n>` slot
    /// if `.old` is locked by a running `--watch` background process) and moves an already-verified
    /// `staging_path` into `target_exe`.
    fn rotate_and_replace_executable_from_staged(
        target_exe: &std::path::Path,
        staging_path: &std::path::Path,
    ) -> Result<(), String> {
        let parent_dir = target_exe
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."));

        // Opportunistically clean up any old unlocked `.exe.old*` / `.exe.update_tmp*` files from earlier updates
        if let Ok(entries) = fs::read_dir(parent_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path == staging_path {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if name.contains(".exe.old") || name.contains(".exe.update_tmp") {
                    let _ = fs::remove_file(path);
                }
            }
        }

        let mut chosen_backup = target_exe.with_extension("exe.old");
        if chosen_backup.exists() && fs::remove_file(&chosen_backup).is_err() {
            // `OxideStrap.exe.old` is currently locked by a running background `--watch` process!
            // First try renaming the locked `.exe.old` out of the way; if not, pick a free `.exe.old.<n>` slot.
            let mut moved_locked = false;
            for i in 1..=32 {
                let alt = target_exe.with_extension(format!("exe.old.{}", i));
                if !alt.exists() || fs::remove_file(&alt).is_ok() {
                    if fs::rename(&chosen_backup, &alt).is_ok() {
                        moved_locked = true;
                        break;
                    } else {
                        chosen_backup = alt;
                        moved_locked = true;
                        break;
                    }
                }
            }
            if !moved_locked {
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis();
                chosen_backup = target_exe.with_extension(format!("exe.old.{}", ts));
            }
        }

        let had_existing_target = target_exe.exists();
        if had_existing_target {
            fs::rename(target_exe, &chosen_backup).map_err(|e| {
                let _ = fs::remove_file(staging_path);
                format!("Failed to rotate running executable for self-update: {}", e)
            })?;
        }

        let mut moved_new = false;
        let mut last_move_err: Option<io::Error> = None;
        for _ in 0..10 {
            match fs::rename(staging_path, target_exe) {
                Ok(()) => {
                    moved_new = true;
                    break;
                }
                Err(e) => {
                    last_move_err = Some(e);
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        }

        if !moved_new {
            let mut rollback_note = String::new();
            if had_existing_target {
                let mut restored = false;
                let mut last_rb_err: Option<io::Error> = None;
                for _ in 0..10 {
                    match fs::rename(&chosen_backup, target_exe) {
                        Ok(()) => {
                            restored = true;
                            break;
                        }
                        Err(e) => {
                            last_rb_err = Some(e);
                            std::thread::sleep(std::time::Duration::from_millis(50));
                        }
                    }
                }
                if !restored {
                    rollback_note = format!(
                        "; WARNING: rollback from {:?} failed ({}) - original binary preserved at {:?}",
                        chosen_backup,
                        last_rb_err
                            .map(|e| e.to_string())
                            .unwrap_or_else(|| "unknown error".to_string()),
                        chosen_backup
                    );
                }
            }
            let _ = fs::remove_file(staging_path);
            return Err(format!(
                "Failed to finalize updated executable: {}{}",
                last_move_err
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "unknown error".to_string()),
                rollback_note
            ));
        }

        let _ = fs::remove_file(&chosen_backup);
        Ok(())
    }

    /// Atomically rotates an executable on Windows (`target_exe` -> `target_exe.old` or a free `.old.<n>` slot
    /// if `.old` is locked by a running `--watch` background process) and places `new_bytes` at `target_exe`.
    #[allow(dead_code)]
    pub fn rotate_and_replace_executable(target_exe: &std::path::Path, new_bytes: &[u8]) -> Result<(), String> {
        let staging_path = target_exe.with_extension(format!("exe.update_tmp_{}", std::process::id()));
        fs::write(&staging_path, new_bytes)
            .map_err(|e| format!("Failed to stage downloaded executable: {}", e))?;
        Self::rotate_and_replace_executable_from_staged(target_exe, &staging_path)
    }

    /// Verifies that downloaded bytes represent a genuine Windows PE executable (`MZ` header and realistic size)
    #[allow(dead_code)]
    pub fn validate_pe_executable_bytes(bytes: &[u8]) -> Result<(), String> {
        if bytes.len() < 128 * 1024 {
            return Err(format!(
                "Downloaded file is too small ({} bytes) to be a valid OxideStrap executable.",
                bytes.len()
            ));
        }
        if &bytes[0..2] != b"MZ" {
            return Err("Downloaded file does not have a valid Windows PE (MZ) executable header.".to_string());
        }
        Ok(())
    }
}

/// Module-level helper delegating to `OxideStrapUpdater::relaunch_updated_exe_with_args`.
#[allow(dead_code)]
pub fn relaunch_updated_exe_with_args(
    exe_path: &std::path::Path,
    forward_args: &[String],
) -> Result<(), String> {
    OxideStrapUpdater::relaunch_updated_exe_with_args(exe_path, forward_args)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct UpdaterOxideGuard(PathBuf);
    impl UpdaterOxideGuard {
        fn new(label: &str) -> Self {
            static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let dir = std::env::temp_dir().join(format!(
                "oxidestrap_updater_ox_{}_{}_{}",
                label,
                std::process::id(),
                seq
            ));
            let _ = fs::remove_dir_all(&dir);
            let _ = fs::create_dir_all(&dir);
            Paths::set_test_oxidestrap_dir(Some(dir.clone()));
            Self(dir)
        }
    }
    impl Drop for UpdaterOxideGuard {
        fn drop(&mut self) {
            Paths::set_test_oxidestrap_dir(None);
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn test_local_version_detection() {
        let _ox_guard = UpdaterOxideGuard::new("local_ver");
        let version = RobloxUpdater::find_local_installed_version();
        if let Some((name, path)) = version {
            assert!(path.join("RobloxPlayerBeta.exe").is_file());
            assert!(!name.is_empty());
        }
    }

    #[test]
    fn test_fetch_latest_version() {
        let _ox_guard = UpdaterOxideGuard::new("fetch_latest");
        let res = RobloxUpdater::fetch_latest_version();
        println!("fetch_latest_version result: {:?}", res);
    }

    #[test]
    fn test_launcher_version_parsing() {
        assert_eq!(OxideStrapUpdater::parse_version_tuple("v0.1.0"), Some((0, 1, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("0.1.0"), Some((0, 1, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("v0.10.0"), Some((0, 10, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("v0.10"), Some((0, 10, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("0.10v"), Some((0, 10, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("v1.0.0"), Some((1, 0, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("1.0.0"), Some((1, 0, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("v2.3.4"), Some((2, 3, 4)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("v1.0.1-beta"), Some((1, 0, 1)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("v0.9.0-rc1"), Some((0, 9, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("v1.2"), Some((1, 2, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("invalid"), None);
    }

    #[test]
    fn test_launcher_is_newer_version() {
        assert!(OxideStrapUpdater::is_newer_version("v0.1.1", "v0.1.0"));
        assert!(OxideStrapUpdater::is_newer_version("v0.2.0", "v0.1.0"));
        assert!(!OxideStrapUpdater::is_newer_version("v0.1.0", "v0.1.0"));
        assert!(OxideStrapUpdater::is_newer_version("v0.10.1", "v0.10.0"));
        assert!(OxideStrapUpdater::is_newer_version("v0.11.0", "v0.10.0"));
        assert!(!OxideStrapUpdater::is_newer_version("v0.10.0", "v0.10.0"));
        assert!(!OxideStrapUpdater::is_newer_version("0.10v", "v0.10.0"));
        assert!(!OxideStrapUpdater::is_newer_version("v0.9.9", "v0.10.0"));
        assert!(OxideStrapUpdater::is_newer_version("v1.0.1", "v1.0.0"));
        assert!(OxideStrapUpdater::is_newer_version("v1.0.1-beta", "v1.0.0"));
        assert!(OxideStrapUpdater::is_newer_version("v1.1.0", "v1.0.0"));
        assert!(OxideStrapUpdater::is_newer_version("v2.0.0", "v1.0.0"));
        assert!(!OxideStrapUpdater::is_newer_version("v1.0.0", "v1.0.0"));
        assert!(!OxideStrapUpdater::is_newer_version("v0.9.9", "v1.0.0"));
        assert!(!OxideStrapUpdater::is_newer_version("v0.9.0-rc1", "v1.0.0"));
        assert!(!OxideStrapUpdater::is_newer_version("invalid", "v1.0.0"));
    }

    fn gh_asset(name: &str, size: u64, state: &str, digest: Option<&str>) -> GhAsset {
        GhAsset {
            name: name.to_string(),
            browser_download_url: format!(
                "https://github.com/AndrewPoke1232/oxidestrap/releases/download/vX/{}",
                name
            ),
            size,
            state: state.to_string(),
            digest: digest.map(|d| d.to_string()),
        }
    }

    fn gh_release(tag: &str, draft: bool, assets: Vec<GhAsset>) -> GhRelease {
        GhRelease {
            tag_name: tag.to_string(),
            html_url: Some(format!("https://github.com/AndrewPoke1232/oxidestrap/releases/tag/{}", tag)),
            body: None,
            draft,
            assets,
        }
    }

    fn full_asset_set() -> Vec<GhAsset> {
        let digest = format!("sha256:{}", "ab".repeat(32));
        vec![
            gh_asset("OxideStrap-Installer.exe", 18_000_000, "uploaded", None),
            gh_asset("OxideStrap-x64.exe", 7_000_000, "uploaded", Some(&digest)),
            gh_asset("OxideStrap-x32.exe", 6_700_000, "uploaded", None),
        ]
    }

    #[test]
    fn test_release_without_assets_is_never_offered_and_reports_pending() {
        let info = OxideStrapUpdater::select_update_candidate(
            vec![gh_release("v0.3.0", false, vec![])],
            "v0.2.0",
            true,
            "https://example.invalid/releases",
        );
        assert!(!info.is_newer);
        assert!(info.download_url.is_none());
        assert_eq!(info.pending_publish_tag.as_deref(), Some("v0.3.0"));
    }

    #[test]
    fn test_partial_asset_set_or_unfinished_upload_is_never_offered() {
        // Only the x64 binary was uploaded so far (official repo requires the full set)
        let partial = vec![gh_asset("OxideStrap-x64.exe", 7_000_000, "uploaded", None)];
        let info = OxideStrapUpdater::select_update_candidate(
            vec![gh_release("v0.3.0", false, partial)],
            "v0.2.0",
            true,
            "https://example.invalid/releases",
        );
        assert!(!info.is_newer);
        assert_eq!(info.pending_publish_tag.as_deref(), Some("v0.3.0"));

        // Every asset present but one is still uploading
        let mut in_flight = full_asset_set();
        in_flight[2].state = "starter".to_string();
        let info = OxideStrapUpdater::select_update_candidate(
            vec![gh_release("v0.3.0", false, in_flight)],
            "v0.2.0",
            true,
            "https://example.invalid/releases",
        );
        assert!(!info.is_newer);
        assert_eq!(info.pending_publish_tag.as_deref(), Some("v0.3.0"));

        // Truncated / zero-byte launcher asset
        let mut truncated = full_asset_set();
        truncated[1].size = 0;
        let info = OxideStrapUpdater::select_update_candidate(
            vec![gh_release("v0.3.0", false, truncated)],
            "v0.2.0",
            true,
            "https://example.invalid/releases",
        );
        assert!(!info.is_newer);
    }

    #[test]
    fn test_complete_release_is_offered_with_size_and_sha256() {
        let info = OxideStrapUpdater::select_update_candidate(
            vec![gh_release("v0.3.0", false, full_asset_set())],
            "v0.2.0",
            true,
            "https://example.invalid/releases",
        );
        assert!(info.is_newer);
        assert_eq!(info.tag_name, "v0.3.0");
        assert!(info.download_url.is_some());
        assert_eq!(info.asset_size, Some(7_000_000));
        assert_eq!(info.asset_sha256.as_deref(), Some("ab".repeat(32).as_str()));
        assert!(info.pending_publish_tag.is_none());
    }

    #[test]
    fn test_draft_ignored_and_older_complete_release_offered_while_newest_pending() {
        let info = OxideStrapUpdater::select_update_candidate(
            vec![
                gh_release("v0.4.0", true, full_asset_set()),
                gh_release("v0.3.0", false, vec![]),
                gh_release("v0.2.5", false, full_asset_set()),
            ],
            "v0.2.0",
            true,
            "https://example.invalid/releases",
        );
        assert!(info.is_newer);
        assert_eq!(info.tag_name, "v0.2.5");
        assert_eq!(info.pending_publish_tag.as_deref(), Some("v0.3.0"));
    }

    #[test]
    fn test_fork_repo_with_single_launcher_asset_is_accepted() {
        let assets = vec![gh_asset("OxideStrap-x64.exe", 5_000_000, "uploaded", None)];
        let info = OxideStrapUpdater::select_update_candidate(
            vec![gh_release("v0.3.0", false, assets)],
            "v0.2.0",
            false,
            "https://example.invalid/releases",
        );
        assert!(info.is_newer);
        assert!(info.download_url.is_some());
    }

    #[test]
    fn test_sha256_hex_known_vector_and_digest_parsing() {
        assert_eq!(
            OxideStrapUpdater::sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let upper = gh_asset("a.exe", 1, "uploaded", Some(&format!("sha256:{}", "AB".repeat(32))));
        assert_eq!(upper.sha256_hex().as_deref(), Some("ab".repeat(32).as_str()));
        let bad = gh_asset("a.exe", 1, "uploaded", Some("sha256:nothex"));
        assert!(bad.sha256_hex().is_none());
        let none = gh_asset("a.exe", 1, "uploaded", None);
        assert!(none.sha256_hex().is_none());
    }

    #[test]
    fn test_download_rejects_non_github_urls_before_any_network_or_disk_access() {
        let res = OxideStrapUpdater::download_and_apply_self_update("https://evil.example/OxideStrap.exe", None, None);
        assert!(res.is_err());
    }

    #[test]
    fn test_launcher_check_for_updates_safe() {
        let res = OxideStrapUpdater::check_for_updates();
        match res {
            Ok(info) => {
                assert!(!info.tag_name.is_empty());
                assert!(!info.html_url.is_empty());
            }
            Err(e) => {
                assert!(!e.is_empty());
            }
        }
    }

    #[test]
    fn test_ensure_app_settings_xml_heals_empty_or_corrupt() {
        let temp_dir = std::env::temp_dir().join(format!("test_app_settings_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let xml_path = temp_dir.join("AppSettings.xml");

        // 1. Missing file creates valid xml
        let _ = fs::remove_file(&xml_path);
        assert!(RobloxUpdater::ensure_app_settings_xml(&temp_dir).is_ok());
        let content1 = fs::read_to_string(&xml_path).unwrap();
        assert!(content1.contains("<ContentFolder>content</ContentFolder>"));

        // 2. 0-byte empty file is healed
        fs::write(&xml_path, "").unwrap();
        assert_eq!(fs::metadata(&xml_path).unwrap().len(), 0);
        assert!(RobloxUpdater::ensure_app_settings_xml(&temp_dir).is_ok());
        let content2 = fs::read_to_string(&xml_path).unwrap();
        assert!(content2.contains("<ContentFolder>content</ContentFolder>"));

        // 3. Corrupt file without ContentFolder is healed
        fs::write(&xml_path, "<Settings><Broken/></Settings>").unwrap();
        assert!(RobloxUpdater::ensure_app_settings_xml(&temp_dir).is_ok());
        let content3 = fs::read_to_string(&xml_path).unwrap();
        assert!(content3.contains("<ContentFolder>content</ContentFolder>"));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_extract_exe_from_command() {
        let temp_dir = std::env::temp_dir().join(format!("test_extract_exe_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let fake_exe = temp_dir.join("RobloxStudioModManager.exe");
        fs::write(&fake_exe, b"MZtest").unwrap();

        let cmd_quoted = format!("\"{}\" %1", fake_exe.to_string_lossy());
        let parsed = extract_exe_from_command(&cmd_quoted);
        assert_eq!(parsed, Some(fake_exe.clone()));

        let cmd_unquoted = format!("{} -task EditFile", fake_exe.to_string_lossy());
        let parsed_unquoted = extract_exe_from_command(&cmd_unquoted);
        assert_eq!(parsed_unquoted, Some(fake_exe));

        let invalid = extract_exe_from_command("\"C:\\non_existent_folder\\fake.exe\" %1");
        assert_eq!(invalid, None);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_find_local_studio_in_isolated_dir() {
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                Paths::set_test_roblox_studio_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!("test_studio_isolated_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let _guard = Guard(temp_dir.clone());
        let fake_studio_exe = temp_dir.join("RobloxStudioBeta.exe");
        fs::write(&fake_studio_exe, b"MZfake_studio").unwrap();

        Paths::set_test_roblox_studio_dir(Some(temp_dir.clone()));

        let studio_opt = RobloxUpdater::find_local_studio();
        assert!(studio_opt.is_some(), "Studio must be discovered in test directory");
        let studio = studio_opt.unwrap();
        assert_eq!(studio.version_dir, temp_dir);
        assert_eq!(studio.exe_path, fake_studio_exe);
        assert!(temp_dir.join("AppSettings.xml").is_file(), "AppSettings.xml must be ensured");
    }

    #[test]
    fn test_find_local_studio_system_live() {
        let _ox_guard = UpdaterOxideGuard::new("studio_live");
        // Test discovery on actual system if installed
        if let Some(studio) = RobloxUpdater::find_local_studio() {
            assert!(studio.exe_path.is_file(), "Studio executable must exist");
            assert!(studio.version_dir.is_dir(), "Studio directory must exist");
            assert!(!studio.version_name.is_empty(), "Version name must not be empty");
        }
    }

    #[test]
    fn test_github_repo_slug_normalization_and_asset_selection() {
        assert_eq!(
            OxideStrapUpdater::normalize_repo_slug("https://github.com/djuser/OxideStrap/releases"),
            "djuser/OxideStrap"
        );
        assert_eq!(
            OxideStrapUpdater::normalize_repo_slug("djuser/OxideStrap.git"),
            "djuser/OxideStrap"
        );
        assert_eq!(
            OxideStrapUpdater::normalize_repo_slug(""),
            OxideStrapUpdater::GITHUB_REPO
        );

        let assets = vec![
            (
                "OxideStrap-Installer.exe".to_string(),
                "https://github.com/djuser/OxideStrap/releases/download/v1.0.1/OxideStrap-Installer.exe".to_string(),
            ),
            (
                "OxideStrap-x64.exe".to_string(),
                "https://github.com/djuser/OxideStrap/releases/download/v1.0.1/OxideStrap-x64.exe".to_string(),
            ),
            (
                "OxideStrap-x32.exe".to_string(),
                "https://github.com/djuser/OxideStrap/releases/download/v1.0.1/OxideStrap-x32.exe".to_string(),
            ),
        ];
        let picked = OxideStrapUpdater::select_best_exe_asset(&assets).unwrap();
        if cfg!(target_pointer_width = "64") {
            assert_eq!(picked.0, "OxideStrap-x64.exe");
        } else {
            assert_eq!(picked.0, "OxideStrap-x32.exe");
        }

        // PE validation rejects tiny or HTML payloads and accepts valid MZ PE buffers
        assert!(OxideStrapUpdater::validate_pe_executable_bytes(b"<html>404</html>").is_err());
        let mut valid_pe = vec![0u8; 140 * 1024];
        valid_pe[0] = b'M';
        valid_pe[1] = b'Z';
        assert!(OxideStrapUpdater::validate_pe_executable_bytes(&valid_pe).is_ok());
    }

    #[test]
    fn test_roblox_studio_package_destinations_complete() {
        assert_eq!(RobloxStudioUpdater::package_destination("RobloxStudio.zip"), "");
        assert_eq!(RobloxStudioUpdater::package_destination("Libraries.zip"), "");
        assert_eq!(RobloxStudioUpdater::package_destination("LibrariesQt5.zip"), "");
        assert_eq!(RobloxStudioUpdater::package_destination("WebView2.zip"), "");
        assert_eq!(RobloxStudioUpdater::package_destination("redist.zip"), "");
        assert_eq!(
            RobloxStudioUpdater::package_destination("ApplicationConfig.zip"),
            "ApplicationConfig"
        );
        assert_eq!(
            RobloxStudioUpdater::package_destination("BuiltInPlugins.zip"),
            "BuiltInPlugins"
        );
        assert_eq!(
            RobloxStudioUpdater::package_destination("BuiltInStandalonePlugins.zip"),
            "BuiltInStandalonePlugins"
        );
        assert_eq!(RobloxStudioUpdater::package_destination("Plugins.zip"), "Plugins");
        assert_eq!(
            RobloxStudioUpdater::package_destination("StudioFonts.zip"),
            "StudioFonts"
        );
        assert_eq!(
            RobloxStudioUpdater::package_destination("content-qt_translations.zip"),
            "content/qt_translations"
        );
        assert_eq!(
            RobloxStudioUpdater::package_destination("content-studio_svg_textures.zip"),
            "content/studio_svg_textures"
        );
        assert_eq!(
            RobloxStudioUpdater::package_destination("content-api-docs.zip"),
            "content/api_docs"
        );
        assert_eq!(
            RobloxStudioUpdater::package_destination("extracontent-scripts.zip"),
            "ExtraContent/scripts"
        );
        assert_eq!(
            RobloxStudioUpdater::package_destination("studiocontent-models.zip"),
            "StudioContent/models"
        );
        assert_eq!(
            RobloxStudioUpdater::package_destination("studiocontent-textures.zip"),
            "StudioContent/textures"
        );
    }

    #[test]
    fn test_fetch_latest_studio_version_safe() {
        if let Ok(resp) = RobloxStudioUpdater::fetch_latest_studio_version() {
            assert!(resp.client_version_upload.starts_with("version-"));
            assert!(!resp.version.is_empty());
        }
    }

    #[test]
    fn test_updater_dir_mtime_app_settings_and_studio_override() {
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                Paths::set_test_roblox_studio_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_updater_fast_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        let _guard = Guard(temp_dir.clone());

        let mt1 = RobloxUpdater::dir_mtime_ms(&temp_dir);
        assert!(mt1.is_some());

        // AppSettings.xml creation + idempotent validation
        RobloxUpdater::ensure_app_settings_xml(&temp_dir).unwrap();
        let xml_path = temp_dir.join("AppSettings.xml");
        assert!(xml_path.is_file());
        let mod1 = fs::metadata(&xml_path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(25));
        RobloxUpdater::ensure_app_settings_xml(&temp_dir).unwrap();
        assert_eq!(fs::metadata(&xml_path).unwrap().modified().unwrap(), mod1);

        // Studio test override resolves instantly without touching real Studio install
        let fake_exe = temp_dir.join("RobloxStudioBeta.exe");
        fs::write(&fake_exe, b"MZ").unwrap();
        Paths::set_test_roblox_studio_dir(Some(temp_dir.clone()));
        let found = RobloxUpdater::find_local_studio().expect("Studio test override must resolve");
        assert_eq!(found.version_dir, temp_dir);
        assert_eq!(found.exe_path, fake_exe);
    }

    #[test]
    fn test_installed_player_version_formatted_install_date() {
        let with_installed = InstalledPlayerVersion {
            version_guid: "version-abc".to_string(),
            path: PathBuf::from("version-abc"),
            modified_secs: 1_700_000_000,
            installed_secs: 1_700_100_000,
            is_latest_cached: false,
        };
        let fmt_installed = with_installed.formatted_install_date();
        assert_ne!(fmt_installed, "Unknown");
        assert_eq!(fmt_installed.len(), 16);
        assert_eq!(&fmt_installed[4..5], "-");
        assert_eq!(&fmt_installed[7..8], "-");
        assert_eq!(&fmt_installed[10..11], " ");
        assert_eq!(&fmt_installed[13..14], ":");

        let fallback_modified = InstalledPlayerVersion {
            version_guid: "version-def".to_string(),
            path: PathBuf::from("version-def"),
            modified_secs: 1_700_000_000,
            installed_secs: 0,
            is_latest_cached: false,
        };
        assert_ne!(fallback_modified.formatted_install_date(), "Unknown");

        let unknown = InstalledPlayerVersion {
            version_guid: "version-zero".to_string(),
            path: PathBuf::from("version-zero"),
            modified_secs: 0,
            installed_secs: 0,
            is_latest_cached: false,
        };
        assert_eq!(unknown.formatted_install_date(), "Unknown");
    }

    #[test]
    fn test_channel_url_builder_and_old_version_pruner() {
        assert_eq!(RobloxUpdater::normalize_channel_name("  live "), "LIVE");
        assert_eq!(
            RobloxUpdater::version_api_url_for_channel("LIVE"),
            "https://clientsettings.roblox.com/v2/client-version/WindowsPlayer"
        );
        assert_eq!(
            RobloxUpdater::version_api_url_for_channel("zcanary!"),
            "https://clientsettings.roblox.com/v2/client-version/WindowsPlayer/channel/zcanary"
        );
        assert_eq!(
            RobloxUpdater::cdn_base_for_channel("zcanary"),
            "https://setup.rbxcdn.com/channel/zcanary"
        );

        let temp_versions = std::env::temp_dir().join(format!(
            "oxidestrap_prune_versions_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_versions);

        let v_old = temp_versions.join("version-old-001");
        let v_pinned = temp_versions.join("version-pinned-002");
        let v_newest = temp_versions.join("version-new-003");
        let v_studio = temp_versions.join("version-studio-999");

        for dir in [&v_old, &v_pinned, &v_newest, &v_studio] {
            fs::create_dir_all(dir).unwrap();
        }

        fs::write(v_old.join("RobloxPlayerBeta.exe"), vec![1u8; 4096]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(25));
        fs::write(v_pinned.join("RobloxPlayerBeta.exe"), vec![2u8; 2048]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(25));
        fs::write(v_newest.join("RobloxPlayerBeta.exe"), vec![3u8; 2048]).unwrap();
        fs::write(v_studio.join("RobloxStudioBeta.exe"), vec![4u8; 4096]).unwrap();

        let (removed, freed) = RobloxUpdater::prune_old_player_versions_in(
            &temp_versions,
            Some("version-pinned-002"),
            None,
        )
        .unwrap();
        assert_eq!(removed, 1);
        assert!(freed >= 4096);
        assert!(!v_old.exists(), "Older unpinned Player build must be pruned");
        assert!(v_pinned.exists(), "Pinned Player build must be preserved");
        assert!(v_newest.exists(), "Newest Player build must be preserved");
        assert!(v_studio.exists(), "Roblox Studio folder must NEVER be touched");

        let _ = fs::remove_dir_all(&temp_versions);
    }

    #[test]
    fn test_previous_player_version_retention_pruner_and_rollback() {
        let mut state = AppState::default();
        RobloxUpdater::record_previous_player_version_on_update(&mut state, None, "version-aaa", true);
        assert_eq!(state.previous_player_version, None);

        RobloxUpdater::record_previous_player_version_on_update(
            &mut state,
            Some("version-aaa"),
            "version-bbb",
            true,
        );
        assert_eq!(state.previous_player_version.as_deref(), Some("version-aaa"));

        // Reinstalling same build must NOT overwrite previous_player_version
        RobloxUpdater::record_previous_player_version_on_update(
            &mut state,
            Some("version-bbb"),
            "version-bbb",
            true,
        );
        assert_eq!(state.previous_player_version.as_deref(), Some("version-aaa"));

        // auto_pin_on_update = false must NOT overwrite
        RobloxUpdater::record_previous_player_version_on_update(
            &mut state,
            Some("version-bbb"),
            "version-ccc",
            false,
        );
        assert_eq!(state.previous_player_version.as_deref(), Some("version-aaa"));

        let temp_versions = std::env::temp_dir().join(format!(
            "oxidestrap_rollback_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_versions);

        let v_oldest = temp_versions.join("version-oldest-000");
        let v_prev = temp_versions.join("version-prev-001");
        let v_pinned = temp_versions.join("version-pinned-002");
        let v_newest = temp_versions.join("version-newest-003");
        let v_studio = temp_versions.join("version-studio-999");

        for dir in [&v_oldest, &v_prev, &v_pinned, &v_newest, &v_studio] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(v_oldest.join("RobloxPlayerBeta.exe"), vec![1u8; 512]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(v_prev.join("RobloxPlayerBeta.exe"), vec![2u8; 512]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(v_pinned.join("RobloxPlayerBeta.exe"), vec![3u8; 512]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(v_newest.join("RobloxPlayerBeta.exe"), vec![4u8; 512]).unwrap();
        fs::write(v_studio.join("RobloxStudioBeta.exe"), vec![5u8; 512]).unwrap();

        let (removed, _) = RobloxUpdater::prune_old_player_versions_preserving_in(
            &temp_versions,
            Some("version-pinned-002"),
            Some("version-newest-003"),
            Some("version-prev-001"),
        )
        .unwrap();
        assert_eq!(removed, 1);
        assert!(!v_oldest.exists());
        assert!(v_prev.exists());
        assert!(v_pinned.exists());
        assert!(v_newest.exists());
        assert!(v_studio.exists());

        // Local rollback succeeds cleanly
        let mut cfg = crate::config::AppConfig::default();
        let mut st = AppState::default();
        st.cached_version_guid = Some("version-newest-003".to_string());
        st.previous_player_version = Some("version-prev-001".to_string());

        let outcome = RobloxUpdater::rollback_to_previous_player_version_in(
            &temp_versions,
            &mut cfg,
            &mut st,
            false,
        )
        .unwrap();
        assert_eq!(
            outcome,
            PlayerRollbackOutcome::SwitchedLocal {
                rolled_back_to: "version-prev-001".to_string(),
                version_dir: v_prev.clone(),
                superseded_version: Some("version-newest-003".to_string()),
            }
        );
        assert_eq!(cfg.pinned_player_version.as_deref(), Some("version-prev-001"));
        assert_eq!(st.cached_version_guid.as_deref(), Some("version-prev-001"));
        assert_eq!(st.previous_player_version.as_deref(), Some("version-newest-003"));
        assert!(v_prev.join("AppSettings.xml").is_file());

        // Missing version returns NeedsDownload without corrupting pinned_player_version
        let mut cfg2 = crate::config::AppConfig::default();
        let mut st2 = AppState::default();
        st2.previous_player_version = Some("version-missing-404".to_string());
        let missing_outcome = RobloxUpdater::rollback_to_previous_player_version_in(
            &temp_versions,
            &mut cfg2,
            &mut st2,
            false,
        )
        .unwrap();
        assert_eq!(
            missing_outcome,
            PlayerRollbackOutcome::NeedsDownload {
                target_version: "version-missing-404".to_string(),
            }
        );
        assert_eq!(cfg2.pinned_player_version, None);

        // Studio-only directory is strictly rejected
        let mut st_studio = AppState::default();
        st_studio.previous_player_version = Some("version-studio-999".to_string());
        assert!(RobloxUpdater::rollback_to_previous_player_version_in(
            &temp_versions,
            &mut cfg2,
            &mut st_studio,
            false,
        )
        .is_err());

        let _ = fs::remove_dir_all(&temp_versions);
    }

    #[test]
    fn test_streaming_zip_extract_and_temp_cleanup_on_error() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_updater_stream_zip_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let extract_dir = dir.join("extracted");
        fs::create_dir_all(&extract_dir).unwrap();

        let mut zip_bytes = Vec::new();
        {
            let mut w = zip::ZipWriter::new(Cursor::new(&mut zip_bytes));
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("sub/hello.txt", opts).unwrap();
            w.write_all(b"streaming_zip_ok").unwrap();
            w.finish().unwrap();
        }
        let mut buf = vec![0u8; PKG_STREAM_BUF_SIZE];
        let mut created_dirs = HashSet::new();

        // 1. Small known Content-Length path extracts without leaving temp files
        stream_download_and_extract_zip(
            Cursor::new(&zip_bytes),
            Some(zip_bytes.len() as u64),
            "small.zip",
            0,
            &dir,
            &extract_dir,
            &mut buf,
            &mut created_dirs,
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(extract_dir.join("sub/hello.txt")).unwrap(),
            "streaming_zip_ok"
        );
        assert!(!dir.join(format!(".pkg_tmp_{}_0.zip", std::process::id())).exists());

        // 2. Unknown Content-Length streams directly and leaves no temp zip behind
        let extract_dir2 = dir.join("extracted2");
        fs::create_dir_all(&extract_dir2).unwrap();
        let mut created_dirs2 = HashSet::new();
        stream_download_and_extract_zip(
            Cursor::new(&zip_bytes),
            None,
            "streamed.zip",
            1,
            &dir,
            &extract_dir2,
            &mut buf,
            &mut created_dirs2,
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(extract_dir2.join("sub/hello.txt")).unwrap(),
            "streaming_zip_ok"
        );
        assert!(!dir.join(format!(".pkg_tmp_{}_1.zip", std::process::id())).exists());

        // 3. Corrupt zip returns Err AND deletes its temp zip via Drop guard
        let err = stream_download_and_extract_zip(
            Cursor::new(b"not a valid zip file"),
            None,
            "corrupt.zip",
            2,
            &dir,
            &extract_dir2,
            &mut buf,
            &mut created_dirs2,
        )
        .unwrap_err();
        assert!(err.contains("Zip error"));
        assert!(!dir.join(format!(".pkg_tmp_{}_2.zip", std::process::id())).exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_streaming_self_update_verification_and_staging_cleanup() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_updater_self_stream_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let target_exe = dir.join("OxideStrap.exe");
        let staging_path = dir.join("OxideStrap.exe.update_tmp_test");
        fs::write(&target_exe, b"MZ_OLD_EXE").unwrap();

        // Build valid 140 KB PE payload
        let mut pe = vec![0x33u8; 140 * 1024];
        pe[0] = b'M';
        pe[1] = b'Z';
        let pe_hash = OxideStrapUpdater::sha256_hex(&pe);

        // 1. Bad magic deletes staging file
        let mut bad_magic = vec![0x41u8; 140 * 1024];
        bad_magic[0] = b'<';
        assert!(OxideStrapUpdater::stream_and_verify_self_update_to_file(
            Cursor::new(&bad_magic),
            &staging_path,
            None,
            None,
            MAX_SELF_UPDATE_BYTES,
        )
        .is_err());
        assert!(!staging_path.exists());

        // 2. Wrong expected_size deletes staging file
        assert!(OxideStrapUpdater::stream_and_verify_self_update_to_file(
            Cursor::new(&pe),
            &staging_path,
            Some(999_999),
            Some(&pe_hash),
            MAX_SELF_UPDATE_BYTES,
        )
        .is_err());
        assert!(!staging_path.exists());

        // 3. Wrong SHA-256 deletes staging file
        assert!(OxideStrapUpdater::stream_and_verify_self_update_to_file(
            Cursor::new(&pe),
            &staging_path,
            Some(pe.len() as u64),
            Some(&"00".repeat(32)),
            MAX_SELF_UPDATE_BYTES,
        )
        .is_err());
        assert!(!staging_path.exists());

        // 4. Exceeding max_bytes deletes staging file
        assert!(OxideStrapUpdater::stream_and_verify_self_update_to_file(
            Cursor::new(&pe),
            &staging_path,
            None,
            None,
            100 * 1024,
        )
        .is_err());
        assert!(!staging_path.exists());

        // Target executable still untouched after all validation failures
        assert_eq!(fs::read(&target_exe).unwrap(), b"MZ_OLD_EXE");

        // 5. Valid stream verifies and rotates cleanly into target_exe
        let sz = OxideStrapUpdater::stream_and_verify_self_update_to_file(
            Cursor::new(&pe),
            &staging_path,
            Some(pe.len() as u64),
            Some(&pe_hash),
            MAX_SELF_UPDATE_BYTES,
        )
        .unwrap();
        assert_eq!(sz, pe.len() as u64);
        assert!(staging_path.is_file());
        OxideStrapUpdater::rotate_and_replace_executable_from_staged(&target_exe, &staging_path)
            .unwrap();
        assert_eq!(fs::read(&target_exe).unwrap(), pe);
        assert!(!staging_path.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_relaunch_arg_sanitization_and_command_line_formatting() {
        let exe = std::path::Path::new(r"C:\Users\Admin\AppData\Local\OxideStrap\OxideStrap.exe");
        let args = vec![
            "".to_string(),
            "   ".to_string(),
            "roblox-player:1+launchmode:play+gameinfo:abc+placeId:1818".to_string(),
            "--safe-mode".to_string(),
        ];
        let clean = OxideStrapUpdater::sanitize_relaunch_forward_args(&args);
        assert_eq!(
            clean,
            vec![
                "roblox-player:1+launchmode:play+gameinfo:abc+placeId:1818".to_string(),
                "--safe-mode".to_string(),
            ]
        );
        let cmdline = OxideStrapUpdater::format_relaunch_command_line(exe, &args);
        assert_eq!(
            cmdline,
            r#""C:\Users\Admin\AppData\Local\OxideStrap\OxideStrap.exe" roblox-player:1+launchmode:play+gameinfo:abc+placeId:1818 --safe-mode"#
        );

        let studio_file_args = vec![
            "--splash-studio".to_string(),
            r"C:\Users\Admin\Downloads\My Model (1).rbxm".to_string(),
        ];
        let studio_cmd = OxideStrapUpdater::format_relaunch_command_line(exe, &studio_file_args);
        assert_eq!(
            studio_cmd,
            r#""C:\Users\Admin\AppData\Local\OxideStrap\OxideStrap.exe" --splash-studio "C:\Users\Admin\Downloads\My Model (1).rbxm""#
        );

        // Missing executable fails cleanly without spawning
        let missing = std::path::Path::new(r"C:\NonExistent\OxideStrap_Missing.exe");
        assert!(OxideStrapUpdater::relaunch_updated_exe_with_args(missing, &args).is_err());
    }

    #[test]
    fn test_check_for_update_skipped_version_filter_and_progress_callback() {
        let mut info = OxideStrapUpdater::select_update_candidate(
            vec![gh_release("v0.8.0", false, full_asset_set())],
            "v0.7.0",
            true,
            "https://example.invalid/releases",
        );
        assert!(info.is_newer);
        OxideStrapUpdater::apply_skipped_version_filter(&mut info, Some("v0.7.5"));
        assert!(info.is_newer);
        OxideStrapUpdater::apply_skipped_version_filter(&mut info, Some("0.8.0"));
        assert!(!info.is_newer, "Matching skipped version must suppress is_newer");

        // Verify streaming self-update progress callback emits monotonic updates
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_updater_self_prog_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let staging_path = dir.join("OxideStrap.exe.update_tmp_prog");

        let mut pe = vec![0x55u8; 256 * 1024];
        pe[0] = b'M';
        pe[1] = b'Z';
        let pe_hash = OxideStrapUpdater::sha256_hex(&pe);

        let mut progress_points: Vec<(f32, String)> = Vec::new();
        let sz = OxideStrapUpdater::stream_and_verify_self_update_to_file_with_progress(
            Cursor::new(&pe),
            &staging_path,
            Some(pe.len() as u64),
            Some(pe.len() as u64),
            Some(&pe_hash),
            MAX_SELF_UPDATE_BYTES,
            |pct, msg| {
                progress_points.push((pct, msg.to_string()));
            },
        )
        .unwrap();
        assert_eq!(sz, pe.len() as u64);
        assert!(
            progress_points.len() >= 2,
            "Expected download and verification progress updates, got {:?}",
            progress_points
        );
        for w in progress_points.windows(2) {
            assert!(
                w[1].0 >= w[0].0,
                "Progress values must be non-decreasing: {:?}",
                progress_points
            );
        }
        assert!(progress_points.last().unwrap().1.contains("SHA-256"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_parse_rbx_pkg_manifest_4line_fallback_skip_webview_and_lpt() {
        let manifest = "\
v0
RobloxPlayerLauncher.exe
0123456789abcdef0123456789abcdef
1200000
2400000
shaders.zip
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
150000
420000
WebView2RuntimeInstaller.zip
bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
140000000
140000000
content-textures2.zip
cccccccccccccccccccccccccccccccc
28000000
95000000
RobloxStudio.zip
dddddddddddddddddddddddddddddddd
185000000
510000000
LibrariesQt5.zip
eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee
92000000
260000000
";

        // 1. Player mode (skip_webview_installer = false) parses all 5 .zip entries with full metadata
        let all_pkgs = parse_rbx_pkg_manifest(manifest, false);
        assert_eq!(all_pkgs.len(), 5);
        assert_eq!(all_pkgs[0].name, "shaders.zip");
        assert_eq!(
            all_pkgs[0].md5.as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );
        assert_eq!(all_pkgs[0].packed_size, 150_000);
        assert_eq!(all_pkgs[0].unpacked_size, 420_000);
        assert!(all_pkgs
            .iter()
            .any(|p| p.name == "WebView2RuntimeInstaller.zip"));

        // 2. Studio mode (skip_webview_installer = true) omits WebView2RuntimeInstaller.zip
        let mut studio_pkgs = parse_rbx_pkg_manifest(manifest, true);
        assert_eq!(studio_pkgs.len(), 4);
        assert!(!studio_pkgs
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case("WebView2RuntimeInstaller.zip")));

        // 3. LPT scheduling sorts descending by packed_size.max(unpacked_size)
        sort_packages_lpt(&mut studio_pkgs);
        let ordered_names: Vec<&str> = studio_pkgs.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            ordered_names,
            vec![
                "RobloxStudio.zip",
                "LibrariesQt5.zip",
                "content-textures2.zip",
                "shaders.zip"
            ]
        );

        // 4. Graceful fallback for .zip-only manifest format (no MD5/sizes)
        let simple_manifest = "v0\nRobloxApp.zip\nshaders.zip\nssl.zip\n";
        let fallback_pkgs = parse_rbx_pkg_manifest(simple_manifest, false);
        assert_eq!(fallback_pkgs.len(), 3);
        assert_eq!(fallback_pkgs[0].name, "RobloxApp.zip");
        assert_eq!(fallback_pkgs[0].md5, None);
        assert_eq!(fallback_pkgs[0].packed_size, 0);
        assert_eq!(fallback_pkgs[0].unpacked_size, 0);
    }

    #[test]
    fn test_streaming_zip_keepalive_drain_chunked_peek_and_bit3_fallback() {
        struct TrackingChunkedReader {
            data: Vec<u8>,
            pos: usize,
            max_chunk: usize,
            eof_seen: bool,
        }
        impl Read for TrackingChunkedReader {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if self.pos >= self.data.len() {
                    self.eof_seen = true;
                    return Ok(0);
                }
                let take = (self.data.len() - self.pos).min(buf.len()).min(self.max_chunk);
                buf[..take].copy_from_slice(&self.data[self.pos..self.pos + take]);
                self.pos += take;
                Ok(take)
            }
        }

        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_updater_stream_keepalive_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let extract_stream = dir.join("stream");
        let extract_chunked = dir.join("chunked");
        let extract_bit3 = dir.join("bit3");
        fs::create_dir_all(&extract_stream).unwrap();
        fs::create_dir_all(&extract_chunked).unwrap();
        fs::create_dir_all(&extract_bit3).unwrap();

        // Build multi-file standard ZIP (bit 3 clear) including a >256 KB file to exercise multi-chunk direct write
        let large_payload: Vec<u8> = (0..(320 * 1024)).map(|i| ((i * 31) % 251) as u8).collect();
        let mut std_zip = Vec::new();
        {
            let mut w = zip::ZipWriter::new(Cursor::new(&mut std_zip));
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("a/one.txt", opts).unwrap();
            w.write_all(b"first_entry_data").unwrap();
            w.start_file("a/big.bin", opts).unwrap();
            w.write_all(&large_payload).unwrap();
            w.start_file("b/c/two.txt", opts).unwrap();
            w.write_all(b"second_entry_data").unwrap();
            w.finish().unwrap();
        }
        assert!(zip_local_header_supports_streaming(&std_zip[..30]));

        let mut buf = vec![0u8; PKG_STREAM_BUF_SIZE];
        let mut created_dirs = HashSet::new();

        // 1. Streaming extraction drains 100% of Central Directory + EOCD to EOF for keep-alive recycling
        let mut reader1 = TrackingChunkedReader {
            data: std_zip.clone(),
            pos: 0,
            max_chunk: 4096,
            eof_seen: false,
        };
        stream_download_and_extract_zip(
            &mut reader1,
            Some(std_zip.len() as u64),
            "std.zip",
            10,
            &dir,
            &extract_stream,
            &mut buf,
            &mut created_dirs,
        )
        .unwrap();
        assert!(reader1.eof_seen, "Streaming path must drain remaining CD+EOCD to EOF for ureq keep-alive");
        assert_eq!(reader1.pos, std_zip.len());
        assert_eq!(fs::read_to_string(extract_stream.join("a/one.txt")).unwrap(), "first_entry_data");
        assert_eq!(fs::read(extract_stream.join("a/big.bin")).unwrap(), large_payload);
        assert_eq!(fs::read_to_string(extract_stream.join("b/c/two.txt")).unwrap(), "second_entry_data");
        assert!(created_dirs.contains(&extract_stream.join("a")));
        assert!(created_dirs.contains(&extract_stream.join("b/c")));
        assert!(!dir.join(format!(".pkg_tmp_{}_10.zip", std::process::id())).exists());

        // 2. Fragmented 7-byte reads (< 30 byte initial peek) still stream cleanly and drain to EOF
        let mut reader2 = TrackingChunkedReader {
            data: std_zip.clone(),
            pos: 0,
            max_chunk: 7,
            eof_seen: false,
        };
        let mut created_dirs2 = HashSet::new();
        stream_download_and_extract_zip(
            &mut reader2,
            None,
            "chunked.zip",
            11,
            &dir,
            &extract_chunked,
            &mut buf,
            &mut created_dirs2,
        )
        .unwrap();
        assert!(reader2.eof_seen);
        assert_eq!(fs::read(extract_chunked.join("a/big.bin")).unwrap(), large_payload);

        // 3. Bit-3 data descriptor ZIP falls back seamlessly to staged TempFileGuard extraction
        let mut base_zip = Vec::new();
        {
            let mut w = zip::ZipWriter::new(Cursor::new(&mut base_zip));
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("dd/descriptor.txt", opts).unwrap();
            w.write_all(b"bit3_data_descriptor_ok").unwrap();
            w.finish().unwrap();
        }
        // Convert single-entry ZIP into a spec-compliant bit-3 (0x0008) data-descriptor ZIP
        let name_len = u16::from_le_bytes([base_zip[26], base_zip[27]]) as usize;
        let extra_len = u16::from_le_bytes([base_zip[28], base_zip[29]]) as usize;
        let comp_size =
            u32::from_le_bytes([base_zip[18], base_zip[19], base_zip[20], base_zip[21]]) as usize;
        let data_end = 30 + name_len + extra_len + comp_size;
        let crc_and_sizes = base_zip[14..26].to_vec();

        let mut bit3_zip = Vec::with_capacity(base_zip.len() + 16);
        bit3_zip.extend_from_slice(&base_zip[..data_end]);
        bit3_zip[6] |= 0x08;
        bit3_zip[14..26].fill(0);
        bit3_zip.extend_from_slice(b"PK\x07\x08");
        bit3_zip.extend_from_slice(&crc_and_sizes);
        let cd_start = bit3_zip.len();
        bit3_zip.extend_from_slice(&base_zip[data_end..]);
        // Set bit 3 in Central Directory general-purpose flags and shift EOCD CD offset by +16
        bit3_zip[cd_start + 8] |= 0x08;
        let eocd_start = bit3_zip.len() - 22;
        assert_eq!(&bit3_zip[eocd_start..eocd_start + 4], b"PK\x05\x06");
        let old_cd_off = u32::from_le_bytes([
            bit3_zip[eocd_start + 16],
            bit3_zip[eocd_start + 17],
            bit3_zip[eocd_start + 18],
            bit3_zip[eocd_start + 19],
        ]);
        bit3_zip[eocd_start + 16..eocd_start + 20]
            .copy_from_slice(&(old_cd_off + 16).to_le_bytes());

        assert!(
            !zip_local_header_supports_streaming(&bit3_zip[..30]),
            "Patched bit-3 ZIP must have bit 3 (0x0008) data descriptor flag set"
        );
        let mut created_dirs3 = HashSet::new();
        stream_download_and_extract_zip(
            Cursor::new(&bit3_zip),
            None,
            "bit3.zip",
            12,
            &dir,
            &extract_bit3,
            &mut buf,
            &mut created_dirs3,
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(extract_bit3.join("dd/descriptor.txt")).unwrap(),
            "bit3_data_descriptor_ok"
        );
        assert!(!dir.join(format!(".pkg_tmp_{}_12.zip", std::process::id())).exists());

        // Also test direct entry into try_stream_extract_or_fallback with bit-3 ZIP to verify
        // FirstHeaderRecorder losslessly replays consumed bytes on ZipError::UnsupportedArchive!
        let extract_replay = dir.join("replay");
        fs::create_dir_all(&extract_replay).unwrap();
        let mut created_dirs4 = HashSet::new();
        let mut bit3_cursor = Cursor::new(&bit3_zip);
        try_stream_extract_or_fallback(
            &mut bit3_cursor,
            None,
            "bit3_replay.zip",
            13,
            &dir,
            &extract_replay,
            &mut buf,
            &mut created_dirs4,
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(extract_replay.join("dd/descriptor.txt")).unwrap(),
            "bit3_data_descriptor_ok"
        );
        assert!(!dir.join(format!(".pkg_tmp_{}_13.zip", std::process::id())).exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_transient_retry_backoff_and_studio_legacy_fallback_policy() {
        // 1. Succeeds on 3rd attempt after 2 transient failures -> sleeps exact [200ms, 600ms]
        let mut sleeps = Vec::new();
        let mut attempts = 0usize;
        let res = run_with_transient_retries_with_sleep(
            |attempt| {
                attempts += 1;
                if attempt < 2 {
                    Err((format!("transient #{}", attempt), true))
                } else {
                    Ok("recovered")
                }
            },
            |d| sleeps.push(d.as_millis() as u64),
        );
        assert_eq!(res.unwrap(), "recovered");
        assert_eq!(attempts, 3);
        assert_eq!(sleeps, vec![200, 600]);

        // 2. Permanent failure fails immediately with 0 sleeps and 1 attempt
        let mut perm_sleeps = Vec::new();
        let mut perm_attempts = 0usize;
        let perm_res: Result<(), String> = run_with_transient_retries_with_sleep(
            |_| {
                perm_attempts += 1;
                Err(("HTTP 404".to_string(), false))
            },
            |d| perm_sleeps.push(d.as_millis() as u64),
        );
        assert!(perm_res.is_err());
        assert_eq!(perm_attempts, 1);
        assert!(perm_sleeps.is_empty());

        // 3. Exhausted transient retries still fail with real Err after [200ms, 600ms]
        let mut exhaust_sleeps = Vec::new();
        let exhaust_res: Result<(), String> = run_with_transient_retries_with_sleep(
            |_| Err(("connection reset".to_string(), true)),
            |d| exhaust_sleeps.push(d.as_millis() as u64),
        );
        assert!(exhaust_res.is_err());
        assert_eq!(exhaust_sleeps, vec![200, 600]);

        // 4. Studio API legacy fallback policy: ONLY 404/410/JsonParse retry legacy; Transport/5xx never do
        assert!(StudioApiFetchError::HttpStatus(404, "404".into()).should_fallback_to_legacy());
        assert!(StudioApiFetchError::HttpStatus(410, "410".into()).should_fallback_to_legacy());
        assert!(StudioApiFetchError::JsonParse("bad json".into()).should_fallback_to_legacy());
        assert!(!StudioApiFetchError::Transport("timeout".into()).should_fallback_to_legacy());
        assert!(!StudioApiFetchError::HttpStatus(500, "500".into()).should_fallback_to_legacy());
        assert!(!StudioApiFetchError::HttpStatus(503, "503".into()).should_fallback_to_legacy());
        assert!(!StudioApiFetchError::HttpStatus(429, "429".into()).should_fallback_to_legacy());
    }

    #[test]
    fn test_atomic_staged_commit_sweep_and_hidden_staging_dir_filtering() {
        struct VersionsGuard(PathBuf);
        impl Drop for VersionsGuard {
            fn drop(&mut self) {
                Paths::set_test_roblox_versions_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let _ox_guard = UpdaterOxideGuard::new("atomic_staging");
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_atomic_staging_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let _guard = VersionsGuard(root.clone());
        Paths::set_test_roblox_versions_dir(Some(root.clone()));

        // Create a half-extracted .staging_* dir containing both Player and Studio exes
        let stale_staging = root.join(".staging_version-half_99999999");
        fs::create_dir_all(&stale_staging).unwrap();
        fs::write(stale_staging.join("RobloxPlayerBeta.exe"), b"MZhalf").unwrap();
        fs::write(stale_staging.join("RobloxStudioBeta.exe"), b"MZhalf").unwrap();

        // Real installed version
        let live_ver = root.join("version-live001");
        fs::create_dir_all(&live_ver).unwrap();
        fs::write(live_ver.join("RobloxPlayerBeta.exe"), b"MZlive_v1").unwrap();

        // Hidden .staging_* dir MUST NEVER be mistaken for a valid Player install
        let found_dirs = RobloxUpdater::get_all_installed_version_dirs();
        assert_eq!(found_dirs, vec![live_ver.clone()]);
        let (found_name, found_path) = RobloxUpdater::find_local_installed_version().unwrap();
        assert_eq!(found_name, "version-live001");
        assert_eq!(found_path, live_ver);

        // Stale staging dir (dead PID or old age) is swept while live version & excluded active staging stay
        let active_staging = root.join(format!(".staging_version-live001_{}", std::process::id()));
        fs::create_dir_all(&active_staging).unwrap();
        fs::write(active_staging.join("RobloxPlayerBeta.exe"), b"MZlive_v2_reinstall").unwrap();
        let swept = sweep_stale_staging_dirs(
            &root,
            std::time::Duration::from_secs(600),
            Some(&active_staging),
        );
        assert_eq!(swept, 1);
        assert!(!stale_staging.exists());
        assert!(active_staging.exists());
        assert!(live_ver.exists());

        // Atomic commit over pre-existing target_dir (reinstall) replaces contents cleanly
        commit_staged_version_dir(&active_staging, &live_ver).unwrap();
        assert!(!active_staging.exists());
        assert_eq!(
            fs::read(live_ver.join("RobloxPlayerBeta.exe")).unwrap(),
            b"MZlive_v2_reinstall"
        );
        // No leftover .staging_prev_* backup directory
        let remaining_staging: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".staging_"))
            .collect();
        assert!(remaining_staging.is_empty());
    }

    #[test]
    fn test_resolve_player_and_studio_with_state_and_parent_mtime_fallback() {
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                Paths::set_test_roblox_versions_dir(None);
                Paths::set_test_roblox_studio_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let _ox_guard = UpdaterOxideGuard::new("locator_with_state");
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_locator_state_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let primary_versions = root.join("Roblox").join("Versions");
        let pinned_dir = primary_versions.join("version-pinned-777");
        fs::create_dir_all(&pinned_dir).unwrap();
        fs::write(pinned_dir.join("RobloxPlayerBeta.exe"), b"MZpinned").unwrap();

        let _guard = Guard(root.clone());
        Paths::set_test_roblox_versions_dir(Some(primary_versions.clone()));

        // 1. Pinned version resolves via O(1) direct path with preloaded empty AppState
        let mut cfg = crate::config::AppConfig::default();
        cfg.pinned_player_version = Some("version-pinned-777".to_string());
        let empty_state = AppState::default();
        let (ver, dir) =
            RobloxUpdater::resolve_player_version_for_launch_with_state(&cfg, &empty_state)
                .expect("pinned version must resolve");
        assert_eq!(ver, "version-pinned-777");
        assert_eq!(dir, pinned_dir);

        // 2. Parent-dir mtime fallback when Paths::roblox_versions_dir() does NOT exist (Bloxstrap / alt root)
        let missing_primary = root.join("NonExistentRoblox").join("Versions");
        Paths::set_test_roblox_versions_dir(Some(missing_primary));
        let alt_versions = root.join("Bloxstrap").join("Versions");
        let alt_player = alt_versions.join("version-blox-888");
        let alt_studio = alt_versions.join("version-studio-999");
        fs::create_dir_all(&alt_player).unwrap();
        fs::create_dir_all(&alt_studio).unwrap();
        fs::write(alt_player.join("RobloxPlayerBeta.exe"), b"MZblox").unwrap();
        fs::write(alt_studio.join("RobloxStudioBeta.exe"), b"MZstudio").unwrap();

        let alt_parent_mtime = RobloxUpdater::effective_versions_mtime_ms(Some(&alt_player));
        assert!(alt_parent_mtime.is_some());
        assert_eq!(alt_parent_mtime, RobloxUpdater::dir_mtime_ms(&alt_versions));

        let mut cached_state = AppState::default();
        cached_state.cached_version_dir = Some(alt_player.clone());
        cached_state.cached_version_guid = Some("version-blox-888".to_string());
        cached_state.cached_versions_dir_mtime_ms = alt_parent_mtime;

        let cfg_unpinned = crate::config::AppConfig::default();
        let (res_ver, res_dir) =
            RobloxUpdater::resolve_player_version_for_launch_with_state(&cfg_unpinned, &cached_state)
                .expect("Parent-dir mtime cache must hit without primary Versions dir");
        assert_eq!(res_ver, "version-blox-888");
        assert_eq!(res_dir, alt_player);

        // 3. find_local_studio_with_state hits O(1) cache using parent-dir mtime fallback
        let mut studio_state = AppState::default();
        studio_state.cached_studio_dir = Some(alt_studio.clone());
        studio_state.cached_studio_exe = Some(alt_studio.join("RobloxStudioBeta.exe"));
        studio_state.cached_studio_version = Some("version-studio-999".to_string());
        studio_state.cached_studio_versions_dir_mtime_ms = alt_parent_mtime;

        let studio_info = RobloxUpdater::find_local_studio_with_state(&studio_state)
            .expect("Studio O(1) parent-dir mtime cache must hit");
        assert_eq!(studio_info.version_dir, alt_studio);
        assert_eq!(studio_info.version_name, "version-studio-999");
    }

    #[test]
    fn test_install_intact_strict_rejects_hollow_zombie_studio_and_player_dirs() {
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_intact_strict_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        // 1. Hollow zombie Studio dir (exe only, missing ssl/content/ReflectionMetadata/shaders) -> FALSE
        let studio_dir = root.join("version-studio-hollow");
        fs::create_dir_all(&studio_dir).unwrap();
        fs::write(studio_dir.join("RobloxStudioBeta.exe"), b"MZstudio").unwrap();
        assert!(
            !is_studio_install_intact_strict(&studio_dir),
            "Hollow Studio dir with only .exe must fail strict check"
        );

        // Add content/ only -> still FALSE (missing ssl/cacert.pem and ReflectionMetadata/shaders)
        fs::create_dir_all(studio_dir.join("content")).unwrap();
        assert!(!is_studio_install_intact_strict(&studio_dir));

        // Add ssl/cacert.pem -> still FALSE (missing ReflectionMetadata.xml and shaders/)
        fs::create_dir_all(studio_dir.join("ssl")).unwrap();
        fs::write(
            studio_dir.join("ssl").join("cacert.pem"),
            b"-----BEGIN CERTIFICATE-----\n",
        )
        .unwrap();
        assert!(!is_studio_install_intact_strict(&studio_dir));

        // Add ReflectionMetadata.xml -> TRUE
        fs::write(studio_dir.join("ReflectionMetadata.xml"), b"<roblox/>").unwrap();
        assert!(
            is_studio_install_intact_strict(&studio_dir),
            "Complete Studio dir with ReflectionMetadata.xml must pass strict check"
        );

        // Swap ReflectionMetadata.xml for shaders/ -> still TRUE
        fs::remove_file(studio_dir.join("ReflectionMetadata.xml")).unwrap();
        assert!(!is_studio_install_intact_strict(&studio_dir));
        fs::create_dir_all(studio_dir.join("shaders")).unwrap();
        assert!(
            is_studio_install_intact_strict(&studio_dir),
            "Complete Studio dir with shaders/ must pass strict check"
        );

        // Remove ssl/cacert.pem -> FALSE
        fs::remove_file(studio_dir.join("ssl").join("cacert.pem")).unwrap();
        assert!(!is_studio_install_intact_strict(&studio_dir));

        // Restore cacert.pem, remove content/ -> FALSE
        fs::write(
            studio_dir.join("ssl").join("cacert.pem"),
            b"-----BEGIN CERTIFICATE-----\n",
        )
        .unwrap();
        fs::remove_dir_all(studio_dir.join("content")).unwrap();
        assert!(!is_studio_install_intact_strict(&studio_dir));

        // 2. Hollow zombie Player dir (exe only) -> FALSE
        let player_dir = root.join("version-player-hollow");
        fs::create_dir_all(&player_dir).unwrap();
        fs::write(player_dir.join("RobloxPlayerBeta.exe"), b"MZplayer").unwrap();
        assert!(
            !is_player_install_intact_strict(&player_dir),
            "Hollow Player dir with only .exe must fail strict check"
        );

        // Add content/, shaders/, ssl/cacert.pem one by one
        fs::create_dir_all(player_dir.join("content")).unwrap();
        assert!(!is_player_install_intact_strict(&player_dir));
        fs::create_dir_all(player_dir.join("shaders")).unwrap();
        assert!(!is_player_install_intact_strict(&player_dir));
        fs::create_dir_all(player_dir.join("ssl")).unwrap();
        fs::write(
            player_dir.join("ssl").join("cacert.pem"),
            b"-----BEGIN CERTIFICATE-----\n",
        )
        .unwrap();
        assert!(
            is_player_install_intact_strict(&player_dir),
            "Complete Player dir must pass strict check"
        );

        // Removing any single required Player artifact fails strict check
        fs::remove_dir_all(player_dir.join("shaders")).unwrap();
        assert!(!is_player_install_intact_strict(&player_dir));
        fs::create_dir_all(player_dir.join("shaders")).unwrap();
        fs::remove_file(player_dir.join("ssl").join("cacert.pem")).unwrap();
        assert!(!is_player_install_intact_strict(&player_dir));
        fs::write(
            player_dir.join("ssl").join("cacert.pem"),
            b"-----BEGIN CERTIFICATE-----\n",
        )
        .unwrap();
        fs::remove_file(player_dir.join("RobloxPlayerBeta.exe")).unwrap();
        assert!(!is_player_install_intact_strict(&player_dir));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_merge_staged_into_locked_target_dir_repairs_missing_assets_while_preserving_existing_exe() {
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_merge_repair_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let target_dir = root.join("version-f5b76192db064e09");
        let staging_dir = root.join(".staging_version-f5b76192db064e09_test");
        fs::create_dir_all(&target_dir).unwrap();
        fs::create_dir_all(staging_dir.join("ssl")).unwrap();
        fs::create_dir_all(staging_dir.join("content").join("fonts")).unwrap();
        fs::create_dir_all(staging_dir.join("shaders")).unwrap();
        fs::create_dir_all(staging_dir.join("ExtraContent").join("scripts")).unwrap();

        // Pre-existing hollow target has only RobloxStudioBeta.exe + Qt5Core.dll (>= 64 bytes realistic PE size)
        let target_exe = target_dir.join("RobloxStudioBeta.exe");
        let target_dll = target_dir.join("Qt5Core.dll");
        let mut locked_exe_bytes = b"MZ_LOCKED_RUNNING_STUDIO_EXE".to_vec();
        locked_exe_bytes.resize(128, b'A');
        let mut locked_dll_bytes = b"MZ_LOCKED_RUNNING_QT5_DLL".to_vec();
        locked_dll_bytes.resize(128, b'B');
        fs::write(&target_exe, &locked_exe_bytes).unwrap();
        fs::write(&target_dll, &locked_dll_bytes).unwrap();
        assert!(
            !is_studio_install_intact_strict(&target_dir),
            "Target directory starts hollow before merge-repair"
        );

        // Staged install contains full binaries + all missing runtime assets
        let mut staged_exe_bytes = b"MZ_STAGED_STUDIO_EXE".to_vec();
        staged_exe_bytes.resize(128, b'C');
        let mut staged_dll_bytes = b"MZ_STAGED_QT5_DLL".to_vec();
        staged_dll_bytes.resize(128, b'D');
        fs::write(staging_dir.join("RobloxStudioBeta.exe"), &staged_exe_bytes).unwrap();
        fs::write(staging_dir.join("Qt5Core.dll"), &staged_dll_bytes).unwrap();
        fs::write(staging_dir.join("ReflectionMetadata.xml"), b"<roblox version=\"4\"/>").unwrap();
        fs::write(
            staging_dir.join("ssl").join("cacert.pem"),
            b"-----BEGIN CERTIFICATE-----\nOK\n-----END CERTIFICATE-----\n",
        )
        .unwrap();
        fs::write(
            staging_dir.join("content").join("fonts").join("arial.ttf"),
            b"FONT_BYTES",
        )
        .unwrap();
        fs::write(staging_dir.join("shaders").join("shaders_d3d11.pack"), b"SHADER_PACK").unwrap();
        fs::write(
            staging_dir
                .join("ExtraContent")
                .join("scripts")
                .join("CoreScripts.lua"),
            b"-- core",
        )
        .unwrap();

        // Hold a Windows non-write/non-delete lock on RobloxStudioBeta.exe (simulating running Studio)
        // so commit_staged_version_dir cannot rename target_dir and must invoke merge-repair!
        #[cfg(windows)]
        let _locked_exe_handle = {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 0x0000_0001;
            fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(&target_exe)
                .expect("open target exe with FILE_SHARE_READ lock")
        };

        #[cfg(windows)]
        commit_staged_version_dir(&staging_dir, &target_dir)
            .expect("commit_staged_version_dir must fall back to merge-repair on locked target");

        #[cfg(not(windows))]
        merge_staged_into_locked_target_dir(&staging_dir, &target_dir)
            .expect("merge_staged_into_locked_target_dir must repair missing assets");

        #[cfg(windows)]
        drop(_locked_exe_handle);

        // Staging directory must be cleaned up and target directory must now pass strict intact check!
        assert!(!staging_dir.exists(), "staging_dir must be removed after merge-repair");
        assert!(
            is_studio_install_intact_strict(&target_dir),
            "Repaired target directory must satisfy is_studio_install_intact_strict"
        );
        assert_eq!(
            fs::read_to_string(target_dir.join("ReflectionMetadata.xml")).unwrap(),
            "<roblox version=\"4\"/>"
        );
        assert!(target_dir
            .join("ssl")
            .join("cacert.pem")
            .is_file());
        assert_eq!(
            fs::read(target_dir.join("content").join("fonts").join("arial.ttf")).unwrap(),
            b"FONT_BYTES"
        );
        assert_eq!(
            fs::read(target_dir.join("shaders").join("shaders_d3d11.pack")).unwrap(),
            b"SHADER_PACK"
        );
        assert_eq!(
            fs::read(
                target_dir
                    .join("ExtraContent")
                    .join("scripts")
                    .join("CoreScripts.lua")
            )
            .unwrap(),
            b"-- core"
        );
        // Locked exe was preserved intact; unlocked DLL was refreshed cleanly
        #[cfg(windows)]
        assert_eq!(fs::read(&target_exe).unwrap(), locked_exe_bytes);
        assert_eq!(fs::read(&target_dll).unwrap(), staged_dll_bytes);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_updater_utf8_manifest_version_hash_validation_and_3arch_asset_matrix() {
        // 1. Non-ASCII manifest line ("日本語") must never panic on UTF-8 byte slicing
        let utf8_manifest = "v0\n日本語\nshaders.zip\n0123456789abcdef0123456789abcdef\n100\n200\n";
        let parsed = parse_rbx_pkg_manifest(utf8_manifest, false);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "shaders.zip");

        // 2. validate_version_hash accepts valid hashes and rejects traversal / invalid chars
        assert!(RobloxUpdater::validate_version_hash("version-0123456789abcdef").is_ok());
        assert!(RobloxUpdater::validate_version_hash("version_test-99").is_ok());
        for bad in [
            "",
            "..",
            "..\\LocalStorage",
            "../LocalStorage",
            "a/b",
            "a\\b",
            "version:ads",
            ".staging_evil",
            &"a".repeat(129),
        ] {
            assert!(
                RobloxUpdater::validate_version_hash(bad).is_err(),
                "validate_version_hash must reject {:?}",
                bad
            );
        }

        // 3. 3-arch asset selection matrix (x86_64, x86, aarch64)
        let all_assets = vec![
            (
                "OxideStrap-Installer.exe".to_string(),
                "https://github.com/AndrewPoke1232/oxidestrap/releases/download/v1/OxideStrap-Installer.exe".to_string(),
            ),
            (
                "OxideStrap-arm64.exe".to_string(),
                "https://github.com/AndrewPoke1232/oxidestrap/releases/download/v1/OxideStrap-arm64.exe".to_string(),
            ),
            (
                "OxideStrap-x64.exe".to_string(),
                "https://github.com/AndrewPoke1232/oxidestrap/releases/download/v1/OxideStrap-x64.exe".to_string(),
            ),
            (
                "OxideStrap-x32.exe".to_string(),
                "https://github.com/AndrewPoke1232/oxidestrap/releases/download/v1/OxideStrap-x32.exe".to_string(),
            ),
        ];
        assert_eq!(
            OxideStrapUpdater::select_best_exe_asset_for_arch(&all_assets, "aarch64")
                .map(|(n, _)| n)
                .as_deref(),
            Some("OxideStrap-arm64.exe")
        );
        assert_eq!(
            OxideStrapUpdater::select_best_exe_asset_for_arch(&all_assets, "x86_64")
                .map(|(n, _)| n)
                .as_deref(),
            Some("OxideStrap-x64.exe")
        );
        assert_eq!(
            OxideStrapUpdater::select_best_exe_asset_for_arch(&all_assets, "x86")
                .map(|(n, _)| n)
                .as_deref(),
            Some("OxideStrap-x32.exe")
        );

        // x86_64 must NEVER pick arm64
        let arm_only = vec![(
            "OxideStrap-arm64.exe".to_string(),
            "https://github.com/AndrewPoke1232/oxidestrap/releases/download/v1/OxideStrap-arm64.exe".to_string(),
        )];
        assert_eq!(
            OxideStrapUpdater::select_best_exe_asset_for_arch(&arm_only, "x86_64"),
            None
        );

        // x86 must NEVER pick x86_64
        let x64_only = vec![(
            "OxideStrap-x86_64.exe".to_string(),
            "https://github.com/AndrewPoke1232/oxidestrap/releases/download/v1/OxideStrap-x86_64.exe".to_string(),
        )];
        assert_eq!(
            OxideStrapUpdater::select_best_exe_asset_for_arch(&x64_only, "x86"),
            None
        );

        // aarch64 must NEVER pick x64 or x86
        let x86_and_x64 = vec![
            (
                "OxideStrap-x64.exe".to_string(),
                "https://github.com/AndrewPoke1232/oxidestrap/releases/download/v1/OxideStrap-x64.exe".to_string(),
            ),
            (
                "OxideStrap-x32.exe".to_string(),
                "https://github.com/AndrewPoke1232/oxidestrap/releases/download/v1/OxideStrap-x32.exe".to_string(),
            ),
        ];
        assert_eq!(
            OxideStrapUpdater::select_best_exe_asset_for_arch(&x86_and_x64, "aarch64"),
            None
        );

        // 4. Retry-After clamping and GitHub release host allowlist
        assert_eq!(
            parse_retry_after_duration(Some("0")),
            Some(std::time::Duration::from_secs(1))
        );
        assert_eq!(
            parse_retry_after_duration(Some("5")),
            Some(std::time::Duration::from_secs(5))
        );
        assert_eq!(
            parse_retry_after_duration(Some("999")),
            Some(std::time::Duration::from_secs(15))
        );
        assert!(OxideStrapUpdater::is_allowed_github_release_https_url(
            "https://github-releases.githubusercontent.com/123/OxideStrap-x64.exe"
        ));
        assert!(!OxideStrapUpdater::is_allowed_github_release_https_url(
            "http://github.com/AndrewPoke1232/oxidestrap/releases/download/v1/OxideStrap-x64.exe"
        ));
    }

    #[test]
    fn test_sweep_preserves_alive_pid_and_restores_orphan_staging_prev() {
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_sweep_safety_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        // Active staging dir owned by THIS live PID must NEVER be swept even with max_age = 0
        let alive_staging = root.join(format!(".staging_version-live_{}_1", std::process::id()));
        fs::create_dir_all(&alive_staging).unwrap();
        fs::write(alive_staging.join("RobloxPlayerBeta.exe"), b"MZ").unwrap();

        // Orphan .staging_prev_<name>_<dead_pid> whose <name> target does not exist must be restored, not deleted
        let orphan_prev = root.join(".staging_prev_version-orphan_99999999");
        fs::create_dir_all(&orphan_prev).unwrap();
        fs::write(orphan_prev.join("RobloxPlayerBeta.exe"), b"MZ_RESTORED").unwrap();

        let swept = sweep_stale_staging_dirs(&root, std::time::Duration::from_secs(0), None);
        assert_eq!(swept, 0);
        assert!(alive_staging.is_dir(), "Alive PID staging dir must never be deleted");
        let restored = root.join("version-orphan");
        assert!(
            restored.is_dir() || orphan_prev.is_dir(),
            "Orphan .staging_prev must be restored or preserved when target is missing"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_zip_extraction_rejects_traversal_and_truncated_content_length() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_zip_sec_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let extract_dir = dir.join("extract");
        fs::create_dir_all(&extract_dir).unwrap();

        let mut buf = vec![0u8; PKG_STREAM_BUF_SIZE];
        let mut created_dirs = HashSet::new();

        // 1. Traversal entry "../escape.txt" must be rejected as Fatal (never silently Ok)
        let mut evil_zip = Vec::new();
        {
            let mut w = zip::ZipWriter::new(Cursor::new(&mut evil_zip));
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("../escape.txt", opts).unwrap();
            w.write_all(b"escaped").unwrap();
            w.finish().unwrap();
        }
        let traversal_res = stream_download_and_extract_zip_checked(
            Cursor::new(&evil_zip),
            Some(evil_zip.len() as u64),
            None,
            true,
            "evil.zip",
            99,
            &dir,
            &extract_dir,
            &mut buf,
            &mut created_dirs,
        );
        assert!(
            matches!(traversal_res, Err(ZipExtractError::Fatal(_))),
            "Expected Fatal error for traversal ZIP entry, got {:?}",
            traversal_res
        );
        assert!(!dir.join("escape.txt").exists());

        // 2. Valid ZIP with Content-Length larger than actual downloaded bytes fails as Transient truncation
        let mut good_zip = Vec::new();
        {
            let mut w = zip::ZipWriter::new(Cursor::new(&mut good_zip));
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("ok.txt", opts).unwrap();
            w.write_all(b"hello").unwrap();
            w.finish().unwrap();
        }
        let trunc_res = stream_download_and_extract_zip_checked(
            Cursor::new(&good_zip),
            Some((good_zip.len() + 100) as u64),
            None,
            false,
            "good.zip",
            100,
            &dir,
            &extract_dir,
            &mut buf,
            &mut created_dirs,
        );
        assert!(
            matches!(trunc_res, Err(ZipExtractError::Transient(_))),
            "Expected Transient truncation error on Content-Length mismatch, got {:?}",
            trunc_res
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_roblox_cdn_leading_backslash_dir_entries_allowed_while_attacks_rejected() {
        // 1. Unit-level verification of Roblox CDN leading-backslash directory quirk vs attacks
        assert_eq!(resolve_safe_pkg_zip_rel_path("\\", true, false, 0).unwrap(), None);
        assert_eq!(resolve_safe_pkg_zip_rel_path("/", true, false, 0).unwrap(), None);
        assert_eq!(
            resolve_safe_pkg_zip_rel_path("\\Qt5\\", true, false, 0).unwrap(),
            Some(PathBuf::from("Qt5"))
        );
        assert_eq!(
            resolve_safe_pkg_zip_rel_path("\\Qt5\\imageformats\\", true, false, 0).unwrap(),
            Some(PathBuf::from("Qt5").join("imageformats"))
        );
        assert_eq!(
            resolve_safe_pkg_zip_rel_path("Qt5\\imageformats\\qgif.dll", false, false, 128)
                .unwrap(),
            Some(PathBuf::from("Qt5").join("imageformats").join("qgif.dll"))
        );
        assert_eq!(
            resolve_safe_pkg_zip_rel_path(".robloxrc", false, false, 46).unwrap(),
            Some(PathBuf::from(".robloxrc"))
        );

        for (raw, is_dir, is_sym, sz) in [
            ("../escape.txt", false, false, 5),
            ("\\..\\escape\\", true, false, 0),
            ("a/b/../c.txt", false, false, 5),
            ("/etc/passwd", false, false, 5),
            ("\\Windows\\evil.dll", false, false, 5),
            ("C:\\Windows\\evil.dll", false, false, 5),
            ("C:\\dir\\", true, false, 0),
            ("\\\\server\\share\\dir\\", true, false, 0),
            ("//server/share/", true, false, 0),
            ("\\/evil\\", true, false, 0),
            ("bad\0name.txt", false, false, 5),
            ("link.txt", false, true, 5),
            ("\\", true, false, 16),
            ("", false, false, 0),
        ] {
            let res = resolve_safe_pkg_zip_rel_path(raw, is_dir, is_sym, sz);
            assert!(
                matches!(res, Err(ZipExtractError::Fatal(_))),
                "Expected Fatal rejection for ({:?}, is_dir={}, is_sym={}, sz={}), got {:?}",
                raw,
                is_dir,
                is_sym,
                sz,
                res
            );
        }

        // 2. End-to-end streaming AND staged extraction of a Roblox-style StudioFonts/Plugins ZIP
        // containing literal `"\\"` and `"\\Qt5\\imageformats\\"` directory entries.
        let mut rbx_zip = Vec::new();
        {
            let mut w = zip::ZipWriter::new(Cursor::new(&mut rbx_zip));
            let opts = zip::write::SimpleFileOptions::default();
            // Use start_file with 0 bytes so zip::ZipWriter preserves exact literal `"\\"` and `"\\Qt5\\"` names
            w.start_file("\\", opts).unwrap();
            w.start_file("\\Qt5\\", opts).unwrap();
            w.start_file("\\Qt5\\imageformats\\", opts).unwrap();
            w.start_file("\\EmptyDir\\", opts).unwrap();
            w.start_file("FiraMono-Bold.ttf", opts).unwrap();
            w.write_all(b"FONT_BYTES").unwrap();
            w.start_file("Qt5\\imageformats\\qgif.dll", opts).unwrap();
            w.write_all(b"DLL_BYTES").unwrap();
            w.start_file(".robloxrc", opts).unwrap();
            w.write_all(b"{}").unwrap();
            w.finish().unwrap();
        }
        // Verify the test archive actually contains the literal Roblox `"\\"` entry!
        {
            let mut verify_arch = ZipArchive::new(Cursor::new(&rbx_zip)).unwrap();
            assert_eq!(verify_arch.by_index(0).unwrap().name(), "\\");
            assert_eq!(verify_arch.by_index(1).unwrap().name(), "\\Qt5\\");
        }

        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_rbx_slash_dir_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);

        for (label, force_staged) in [("streaming", false), ("staged", true)] {
            let extract_dir = dir.join(label);
            fs::create_dir_all(&extract_dir).unwrap();
            let mut buf = vec![0u8; PKG_STREAM_BUF_SIZE];
            let mut created_dirs = HashSet::new();
            stream_download_and_extract_zip_checked(
                Cursor::new(&rbx_zip),
                Some(rbx_zip.len() as u64),
                Some(rbx_zip.len() as u64),
                force_staged,
                "StudioFonts.zip",
                1,
                &dir,
                &extract_dir,
                &mut buf,
                &mut created_dirs,
            )
            .unwrap_or_else(|e| panic!("{} Roblox ZIP extraction failed: {:?}", label, e));

            assert_eq!(fs::read(extract_dir.join("FiraMono-Bold.ttf")).unwrap(), b"FONT_BYTES");
            assert_eq!(
                fs::read(extract_dir.join("Qt5").join("imageformats").join("qgif.dll")).unwrap(),
                b"DLL_BYTES"
            );
            assert_eq!(fs::read(extract_dir.join(".robloxrc")).unwrap(), b"{}");
            assert!(extract_dir.join("EmptyDir").is_dir());
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_plain_english_release_notes_distiller_strips_jargon_noise_and_caps_items() {
        let raw_md = r#"
## Technical Details
- Refactored `ScrollArea` layout in (src/ui/app.rs) to prevent NVAPI and FBO drift (#123) ([0c01696](https://github.com/AndrewPoke1232/oxidestrap/commit/0c01696))

## Quick Summary (Plain English)
- [NEW] **Resizable Window**: Drag any edge or corner to resize OxideStrap without anything overlapping (src/ui/app.rs).
- [FASTER] **Faster Startup**: Starts Roblox faster with lower CPU usage and smoother HWND rendering.
- [FIXED] **No More Fake Crash Popups**: Fixed false crash alerts (0xC0000005) and sends real crashes automatically https://example.com/debug
- **Black & Silver Theme**: Added a sleek dark platinum theme with smooth animations.
- Fixed Abyssal Deep Sea wave loop so the ocean never jumps.
- Extra sixth bullet that should be dropped by the 5-item cap for skimmers.

## Checksums (SHA-256)
| File | SHA-256 |
| --- | --- |
| OxideStrap-x64.exe | aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa |
```
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  OxideStrap-x64.exe
```
"#;
        let items = OxideStrapUpdater::summarize_release_notes_plain_english(raw_md, 5);
        assert_eq!(items.len(), 5, "Must cap highlights at 5 items: {:?}", items);
        assert_eq!(items[0].tag, "NEW");
        assert_eq!(items[0].title, "Resizable Window");
        assert!(!items[0].detail.contains("src/ui/app.rs"));
        assert_eq!(items[1].tag, "FASTER");
        assert!(items[1].detail.contains("window"), "HWND should soften to window: {:?}", items[1]);
        assert_eq!(items[2].tag, "FIXED");
        assert!(!items[2].detail.contains("0xC0000005"));
        assert!(!items[2].detail.contains("https://"));
        for item in &items {
            assert!(!item.detail.contains("aaaaaaaa"), "Checksums must never leak into summary");
            assert!(!item.title.contains("**") && !item.detail.contains('`'));
            assert!(item.detail.chars().count() <= 125);
        }

        // Verify select_update_candidate captures GitHub release body verbatim
        let mut rel = gh_release("v0.9.0", false, full_asset_set());
        rel.body = Some(raw_md.to_string());
        let info = OxideStrapUpdater::select_update_candidate(
            vec![rel],
            "v0.8.0",
            true,
            "https://github.com/AndrewPoke1232/oxidestrap/releases",
        );
        assert!(info.is_newer);
        assert_eq!(info.release_body.as_deref(), Some(raw_md));
    }

    #[test]
    fn test_build_post_update_release_notes_fallbacks_builtin_and_universal() {
        let builtin_v9 = OxideStrapUpdater::build_post_update_release_notes(
            Some("v0.8.0"),
            "v0.9.0",
            "https://github.com/AndrewPoke1232/oxidestrap/releases/tag/v0.9.0",
            None,
        );
        assert_eq!(builtin_v9.from_version.as_deref(), Some("v0.8.0"));
        assert_eq!(builtin_v9.to_version, "v0.9.0");
        assert!(builtin_v9.items.len() >= 4 && builtin_v9.items.len() <= 5);
        assert!(builtin_v9.items.iter().any(|i| i.title.contains("Resize")));

        let builtin_v8 = OxideStrapUpdater::build_post_update_release_notes(
            None,
            "v0.8.0",
            "https://github.com/AndrewPoke1232/oxidestrap/releases",
            Some("   "),
        );
        assert!(builtin_v8.items.len() >= 3);

        let unknown_future = OxideStrapUpdater::build_post_update_release_notes(
            Some("v0.9.0"),
            "v9.9.9",
            "https://github.com/AndrewPoke1232/oxidestrap/releases/tag/v9.9.9",
            None,
        );
        assert_eq!(unknown_future.items.len(), 1);
        assert!(!unknown_future.items[0].detail.is_empty());
    }
}
