#![allow(dead_code)]

//! Shared opaque-box E2E test harness for OxideStrap's 24 QoL Improvements.
//!
//! # Safety & Sandboxing Model
//! - `Paths::set_test_*` and `Installer::set_test_shortcut_dirs` are `#[cfg(test)]`-only
//!   in `src/` and do NOT exist when compiling `tests/*.rs`. Never reference them here.
//! - `gpu_driver::is_test_harness_active()` returns `true` for in-process integration test
//!   binaries (under `target/debug/deps/`), redirecting `config.json`, `config.json.bak`,
//!   `state.json`, and `studio_flags.json` to `%TEMP%\oxidestrap_test_sandbox_<PID>`.
//!   Meanwhile `Paths::oxidestrap_dir()`, `profiles_dir()`, `mods_dir()`, `server_state_file()`,
//!   and `roblox_dir()` resolve via `LOCALAPPDATA`.
//! - Inside child processes spawned via `CARGO_BIN_EXE_oxidestrap` (`target/debug/oxidestrap.exe`),
//!   `is_test_harness_active()` returns `false`. Env overrides (`LOCALAPPDATA`, `APPDATA`,
//!   `USERPROFILE`, `TEMP`, `TMP`, `ProgramFiles`, `ProgramFiles(x86)`) isolate all filesystem
//!   paths, **but** HKCU-mutating flags (`--install`, `--uninstall`, `--sync-settings`) and
//!   blocking GUI flags (`--menu`, `--tray`, `--notify-overlay`, `--installer`, `--splash`)
//!   MUST NEVER be invoked on `CARGO_BIN_EXE_oxidestrap`.
//! - NEVER create, modify, or delete `RobloxPlayerBeta.exe` or `RobloxStudioBeta.exe`, and
//!   NEVER mutate live `%LocalAppData%\OxideStrap` or `%LocalAppData%\Roblox`.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use image::{Rgba, RgbaImage};
use serde_json::{json, Value};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use oxidestrap::config::{AppConfig, AppState};
use oxidestrap::fastflags::manager::FastFlagManager;
use oxidestrap::launcher::gpu_driver::set_gpu_driver_test_mode;
use oxidestrap::launcher::process::{
    acquire_process_test_lock, set_mock_roblox_pids, set_test_safety_guard,
};

static QOL_SANDBOX_COUNTER: AtomicU64 = AtomicU64::new(1);
static QOL_ENV_LOCK: Mutex<()> = Mutex::new(());

thread_local! {
    static THREAD_HOLDS_QOL_ENV_LOCK: Cell<bool> = const { Cell::new(false) };
}

struct QolEnvMutexToken {
    _guard: MutexGuard<'static, ()>,
}

impl QolEnvMutexToken {
    fn acquire() -> Self {
        if THREAD_HOLDS_QOL_ENV_LOCK.with(|held| held.get()) {
            panic!(
                "Re-entrant QOL_ENV_LOCK acquisition on the same thread: \
                 do not call acquire_env_lock(), read_env_var_locked(), with_env_lock(), or \
                 enter_in_process_env() while already holding ScopedLocalAppData or EnvLockGuard"
            );
        }
        let guard = QOL_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        THREAD_HOLDS_QOL_ENV_LOCK.with(|held| held.set(true));
        Self { _guard: guard }
    }
}

impl Drop for QolEnvMutexToken {
    fn drop(&mut self) {
        THREAD_HOLDS_QOL_ENV_LOCK.with(|held| held.set(false));
    }
}

// ============================================================================
// RAII Sandbox & Safety Guards
// ============================================================================

/// Isolated temporary sandbox directory layout for opaque-box E2E tests.
/// Cleaned up automatically on `Drop`.
pub struct QolTestSandbox {
    root: PathBuf,
}

impl QolTestSandbox {
    /// Creates a new unique sandbox directory under `std::env::temp_dir()`.
    pub fn new() -> Self {
        Self::with_prefix("qol")
    }

    /// Creates a new unique sandbox directory with a custom prefix.
    pub fn with_prefix(prefix: &str) -> Self {
        let seq = QOL_SANDBOX_COUNTER.fetch_add(1, Ordering::SeqCst);
        let pid = std::process::id();
        let sanitized_prefix: String = prefix
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
            .collect();
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_{}_{}_{}",
            sanitized_prefix, pid, seq
        ));
        let _ = fs::remove_dir_all(&root);

        let sandbox = Self { root };
        sandbox.ensure_base_layout();
        sandbox
    }

    fn ensure_base_layout(&self) {
        for dir in [
            self.local_app_data_dir(),
            self.oxidestrap_dir(),
            self.profiles_dir(),
            self.mods_dir(),
            self.mod_packs_dir(),
            self.mods_content_dir(),
            self.mods_content_dir().join("sounds"),
            self.mods_content_dir().join("textures"),
            self.mods_content_dir().join("fonts"),
            self.mods_client_settings_dir(),
            self.roblox_dir(),
            self.roblox_versions_dir(),
            self.roblox_logs_dir(),
            self.roblox_dir().join("ClientSettings"),
            self.roblox_studio_dir(),
            self.roblox_studio_dir().join("ClientSettings"),
            self.app_data_dir(),
            self.user_profile_dir(),
            self.temp_dir(),
            self.program_files_dir(),
            self.program_files_x86_dir(),
            self.harness_sandbox_dir(),
        ] {
            fs::create_dir_all(&dir).expect("Failed to create QolTestSandbox directory");
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn harness_sandbox_dir(&self) -> PathBuf {
        self.root.join("HarnessSandbox")
    }

    pub fn local_app_data_dir(&self) -> PathBuf {
        self.root.join("LocalAppData")
    }

    pub fn oxidestrap_dir(&self) -> PathBuf {
        self.local_app_data_dir().join("OxideStrap")
    }

    pub fn profiles_dir(&self) -> PathBuf {
        self.oxidestrap_dir().join("profiles")
    }

    pub fn mods_dir(&self) -> PathBuf {
        self.oxidestrap_dir().join("mods")
    }

    pub fn mod_packs_dir(&self) -> PathBuf {
        self.mods_dir().join("packs")
    }

    pub fn mods_content_dir(&self) -> PathBuf {
        self.mods_dir().join("content")
    }

    pub fn mods_client_settings_dir(&self) -> PathBuf {
        self.mods_dir().join("ClientSettings")
    }

    pub fn roblox_dir(&self) -> PathBuf {
        self.local_app_data_dir().join("Roblox")
    }

    pub fn roblox_versions_dir(&self) -> PathBuf {
        self.roblox_dir().join("Versions")
    }

    pub fn roblox_logs_dir(&self) -> PathBuf {
        self.roblox_dir().join("logs")
    }

    pub fn player_version_dir(&self, guid: &str) -> PathBuf {
        self.roblox_versions_dir().join(guid)
    }

    pub fn roblox_studio_dir(&self) -> PathBuf {
        self.local_app_data_dir().join("Roblox Studio")
    }

    pub fn app_data_dir(&self) -> PathBuf {
        self.root.join("AppData")
    }

    pub fn user_profile_dir(&self) -> PathBuf {
        self.root.join("UserProfile")
    }

    pub fn temp_dir(&self) -> PathBuf {
        self.root.join("Temp")
    }

    pub fn program_files_dir(&self) -> PathBuf {
        self.root.join("ProgramFiles")
    }

    pub fn program_files_x86_dir(&self) -> PathBuf {
        self.root.join("ProgramFilesX86")
    }

    /// Creates a fake Roblox Player version directory containing `AppSettings.xml`,
    /// `content/sounds/`, `content/fonts/`, and `ClientSettings/` (NEVER creates real `.exe` files).
    pub fn create_fake_player_version(&self, guid: &str) -> PathBuf {
        let ver_dir = self.player_version_dir(guid);
        fs::create_dir_all(ver_dir.join("content").join("sounds"))
            .expect("create sounds dir");
        fs::create_dir_all(ver_dir.join("content").join("fonts"))
            .expect("create fonts dir");
        fs::create_dir_all(ver_dir.join("ClientSettings"))
            .expect("create ClientSettings dir");
        fs::write(
            ver_dir.join("AppSettings.xml"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Settings>\n  <ContentFolder>content</ContentFolder>\n  <BaseUrl>http://www.roblox.com</BaseUrl>\n</Settings>\n",
        )
        .expect("write AppSettings.xml");
        ver_dir
    }

    /// Returns the PID-scoped directory used by `Paths::config_file()`, `config_backup_file()`,
    /// `state_file()`, and `studio_flags_file()` when `is_test_harness_active() == true`.
    pub fn in_process_harness_sandbox_dir() -> PathBuf {
        std::env::temp_dir().join(format!("oxidestrap_test_sandbox_{}", std::process::id()))
    }

    /// Acquires `ProcessGuard` (`acquire_process_test_lock()`, `set_test_safety_guard(true)`,
    /// `set_gpu_driver_test_mode(true)`), automatically resetting on `Drop`.
    pub fn enter_process_guard(&self) -> ProcessGuard {
        ProcessGuard::new()
    }

    /// Acquires `ScopedLocalAppData` redirecting `LOCALAPPDATA`, `APPDATA`, `USERPROFILE`,
    /// `ProgramFiles`, and `ProgramFiles(x86)` inside this sandbox, restoring on `Drop`.
    pub fn enter_in_process_env(&self) -> ScopedLocalAppData {
        ScopedLocalAppData::enter(self)
    }

    /// Acquires `InProcessHarnessGuard` (`ProcessGuard` first, then `ScopedLocalAppData`)
    /// in canonical lock order, dropping `ScopedLocalAppData` before `ProcessGuard`.
    pub fn enter_in_process_harness(&self) -> InProcessHarnessGuard {
        InProcessHarnessGuard::enter(self)
    }
}

impl Default for QolTestSandbox {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for QolTestSandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// RAII guard for process termination safety and GPU driver mock mode.
/// Resets `set_mock_roblox_pids(None)` and `set_test_safety_guard(false)` on `Drop`, even on panic.
///
/// Enforces lock ordering: panics immediately if the current thread already holds `QOL_ENV_LOCK`.
pub struct ProcessGuard {
    _lock: MutexGuard<'static, ()>,
}

impl ProcessGuard {
    pub fn new() -> Self {
        if THREAD_HOLDS_QOL_ENV_LOCK.with(|held| held.get()) {
            panic!(
                "Lock-order violation: acquire ProcessGuard before ScopedLocalAppData/EnvLockGuard, \
                 or use enter_in_process_harness()"
            );
        }
        let lock = acquire_process_test_lock();
        set_mock_roblox_pids(None);
        set_test_safety_guard(true);
        set_gpu_driver_test_mode(true);
        Self { _lock: lock }
    }
}

impl Drop for ProcessGuard {
    fn drop(&mut self) {
        set_mock_roblox_pids(None);
        set_test_safety_guard(false);
    }
}

/// RAII read/synchronization guard for `QOL_ENV_LOCK` when inspecting process environment
/// variables or `%TEMP%\oxidestrap_test_sandbox_<PID>` concurrently with `ScopedLocalAppData`.
pub struct EnvLockGuard {
    _lock: QolEnvMutexToken,
}

impl EnvLockGuard {
    /// Reads an environment variable while this guard already holds `QOL_ENV_LOCK`.
    pub fn var_os(&self, key: &str) -> Option<OsString> {
        std::env::var_os(key)
    }
}

/// Acquires `QOL_ENV_LOCK` so callers can safely read process environment variables or check
/// `in_process_harness_sandbox_dir()` without racing parallel `ScopedLocalAppData` guards.
pub fn acquire_env_lock() -> EnvLockGuard {
    EnvLockGuard {
        _lock: QolEnvMutexToken::acquire(),
    }
}

/// Runs `f` while holding `QOL_ENV_LOCK` (non-reentrant on the same thread).
pub fn with_env_lock<F, R>(f: F) -> R
where
    F: FnOnce() -> R,
{
    let _guard = acquire_env_lock();
    f()
}

/// Reads an environment variable under `QOL_ENV_LOCK` (non-reentrant on the same thread).
pub fn read_env_var_locked(key: &str) -> Option<OsString> {
    with_env_lock(|| std::env::var_os(key))
}

/// Mutex-serialized RAII guard overriding process environment variables for in-process `Paths::*`
/// calls and cleaning `%TEMP%\oxidestrap_test_sandbox_<PID>` before entry and on `Drop`.
///
/// Lock ordering: Always acquire `ProcessGuard` before `ScopedLocalAppData` (or use
/// `sandbox.enter_in_process_harness()`); acquiring `ProcessGuard` while holding
/// `ScopedLocalAppData` panics immediately rather than risking an ABBA deadlock.
pub struct ScopedLocalAppData {
    _lock: QolEnvMutexToken,
    prev_vars: Vec<(&'static str, Option<OsString>)>,
}

fn clean_pid_sandbox_dir(pid_sandbox: &Path) {
    if !pid_sandbox.exists() {
        return;
    }
    for attempt in 0..20 {
        for name in [
            "config.json",
            "config.json.bak",
            "state.json",
            "studio_flags.json",
        ] {
            let p = pid_sandbox.join(name);
            if p.exists() {
                let _ = fs::remove_file(&p);
            }
        }
        if fs::remove_dir_all(pid_sandbox).is_ok() || !pid_sandbox.exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5 * (attempt + 1)));
    }
}

impl ScopedLocalAppData {
    fn enter(sandbox: &QolTestSandbox) -> Self {
        let lock = QolEnvMutexToken::acquire();
        let pid_sandbox = QolTestSandbox::in_process_harness_sandbox_dir();
        clean_pid_sandbox_dir(&pid_sandbox);
        for name in ["config.json", "config.json.bak", "state.json", "studio_flags.json"] {
            assert!(
                !pid_sandbox.join(name).exists(),
                "Stale {} remained in PID sandbox {:?}",
                name,
                pid_sandbox
            );
        }

        let overrides: [(&'static str, OsString); 7] = [
            ("LOCALAPPDATA", sandbox.local_app_data_dir().into_os_string()),
            ("APPDATA", sandbox.app_data_dir().into_os_string()),
            ("USERPROFILE", sandbox.user_profile_dir().into_os_string()),
            ("ProgramFiles", sandbox.program_files_dir().into_os_string()),
            (
                "ProgramFiles(x86)",
                sandbox.program_files_x86_dir().into_os_string(),
            ),
            ("OXIDESTRAP_TEST_NO_HOST_STUDIO", OsString::from("1")),
            (
                "OXIDESTRAP_TEST_SANDBOX_DIR",
                sandbox.harness_sandbox_dir().into_os_string(),
            ),
        ];

        let mut prev_vars = Vec::with_capacity(overrides.len());
        for (key, val) in overrides {
            prev_vars.push((key, std::env::var_os(key)));
            std::env::set_var(key, val);
        }

        Self {
            _lock: lock,
            prev_vars,
        }
    }
}

impl Drop for ScopedLocalAppData {
    fn drop(&mut self) {
        for (key, prev) in &self.prev_vars {
            match prev {
                Some(v) => std::env::set_var(key, v),
                None => std::env::remove_var(key),
            }
        }
        let pid_sandbox = QolTestSandbox::in_process_harness_sandbox_dir();
        clean_pid_sandbox_dir(&pid_sandbox);
    }
}

/// Canonical combined RAII guard acquiring `ProcessGuard` first and `ScopedLocalAppData` second,
/// and dropping `ScopedLocalAppData` before `ProcessGuard`.
pub struct InProcessHarnessGuard {
    _env_guard: ScopedLocalAppData,
    _proc_guard: ProcessGuard,
}

impl InProcessHarnessGuard {
    pub fn enter(sandbox: &QolTestSandbox) -> Self {
        let proc_guard = ProcessGuard::new();
        let env_guard = ScopedLocalAppData::enter(sandbox);
        Self {
            _env_guard: env_guard,
            _proc_guard: proc_guard,
        }
    }
}

// ============================================================================
// Sandboxed Child-Process CLI Runner
// ============================================================================

#[derive(Debug, Clone)]
pub struct CliOutput {
    pub success: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Runs `CARGO_BIN_EXE_oxidestrap` inside `sandbox`'s isolated environment (`LOCALAPPDATA`,
/// `APPDATA`, `USERPROFILE`, `TEMP`, `TMP`, `ProgramFiles`, `ProgramFiles(x86)`).
///
/// # Safety Warning
/// Because `target/debug/oxidestrap.exe` is NOT under `deps/`, `is_test_harness_active()` returns
/// `false` inside the child process! Therefore tests MUST NEVER pass HKCU-mutating flags
/// (`--install`, `--uninstall`, `--sync-settings`) or blocking GUI flags (`--menu`, `--tray`,
/// `--notify-overlay`, `--installer`, `--splash`, `--splash-studio`, `--preview-splash`,
/// `--preview-splash-studio`, or unknown flags that fall through to `MainWindow`).
pub fn run_oxidestrap_cli(sandbox: &QolTestSandbox, args: &[&str]) -> std::io::Result<CliOutput> {
    run_oxidestrap_cli_with_env(sandbox, args, &[])
}

/// Same as `run_oxidestrap_cli`, with additional explicit environment overrides.
pub fn run_oxidestrap_cli_with_env(
    sandbox: &QolTestSandbox,
    args: &[&str],
    extra_env: &[(&str, &str)],
) -> std::io::Result<CliOutput> {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_oxidestrap"));
    cmd.args(args)
        .current_dir(sandbox.root())
        .env("LOCALAPPDATA", sandbox.local_app_data_dir())
        .env("APPDATA", sandbox.app_data_dir())
        .env("USERPROFILE", sandbox.user_profile_dir())
        .env("TEMP", sandbox.temp_dir())
        .env("TMP", sandbox.temp_dir())
        .env("ProgramFiles", sandbox.program_files_dir())
        .env("ProgramFiles(x86)", sandbox.program_files_x86_dir());

    for (k, v) in extra_env {
        cmd.env(k, v);
    }

    let output = cmd.output()?;
    Ok(CliOutput {
        success: output.status.success(),
        exit_code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

// ============================================================================
// JSON Fixture Builders, Readers, Writers & Assertions
// ============================================================================

/// Serializes `AppConfig::default()` into a mutable `serde_json::Value` object.
pub fn default_config_json() -> Value {
    serde_json::to_value(AppConfig::default()).expect("AppConfig::default should serialize")
}

/// Serializes `AppState::default()` into a mutable `serde_json::Value` object.
pub fn default_state_json() -> Value {
    serde_json::to_value(AppState::default()).expect("AppState::default should serialize")
}

/// Merges `(key, value)` pairs into a JSON object `Value`.
pub fn merge_json_fields(base: &mut Value, fields: &[(&str, Value)]) {
    let obj = base
        .as_object_mut()
        .expect("merge_json_fields expects a JSON object");
    for (k, v) in fields {
        obj.insert((*k).to_string(), v.clone());
    }
}

/// Pretty-writes a `serde_json::Value` to `path`, creating parent directories as needed.
pub fn write_json_file(path: &Path, val: &Value) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let pretty = serde_json::to_string_pretty(val)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    fs::write(path, pretty)
}

/// Reads and parses a JSON file into `serde_json::Value`.
pub fn read_json_file(path: &Path) -> Result<Value, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed to read JSON file {:?}: {}", path, e))?;
    serde_json::from_str(&raw)
        .map_err(|e| format!("Failed to parse JSON file {:?}: {}", path, e))
}

/// Asserts that `actual` is a JSON object containing every `(key, expected_val)` pair.
pub fn assert_json_fields(actual: &Value, expected: &[(&str, Value)]) {
    let obj = actual
        .as_object()
        .expect("assert_json_fields expects a JSON object");
    for (k, exp) in expected {
        let got = obj
            .get(*k)
            .unwrap_or_else(|| panic!("Missing expected JSON key '{}' in {:?}", k, actual));
        assert_eq!(
            got, exp,
            "Mismatch for JSON key '{}': expected {:?}, got {:?}",
            k, exp, got
        );
    }
}

/// Builds a `serde_json::Value` conforming to `ServerHistoryEntry` (all required non-defaulted fields).
pub fn server_history_entry_json(
    place_id: Option<u64>,
    job_id: Option<&str>,
    server_ip: &str,
    location: &str,
    ping_ms: Option<u32>,
    timestamp: u64,
) -> Value {
    json!({
        "place_id": place_id,
        "job_id": job_id,
        "game_name": null,
        "username": null,
        "server_ip": server_ip,
        "location": location,
        "ping_ms": ping_ms,
        "timestamp": timestamp
    })
}

/// Builds a `serde_json::Value` conforming to `ActiveServerState` and its nested `RobloxSession`
/// (populating all required non-defaulted fields).
#[allow(clippy::too_many_arguments)]
pub fn active_server_state_json(
    pid: u32,
    status: &str,
    ip: Option<&str>,
    location: Option<&str>,
    ping_ms: Option<u32>,
    job_id: Option<&str>,
    place_id: Option<u64>,
    updated_at: u64,
) -> Value {
    let pid_key = pid.to_string();
    json!({
        "pid": pid,
        "ip": ip,
        "location": location,
        "ping_ms": ping_ms,
        "job_id": job_id,
        "place_id": place_id,
        "status": status,
        "updated_at": updated_at,
        "username": null,
        "sessions": {
            pid_key: {
                "pid": pid,
                "username": null,
                "user_id": null,
                "username_verified": false,
                "server_ip": ip,
                "server_location": location,
                "ping_ms": ping_ms,
                "job_id": job_id,
                "place_id": place_id,
                "status": status,
                "updated_at": updated_at,
                "log_file": null
            }
        }
    })
}

/// Writes `studio_flags.json` (with an optional section comment header matching `FastFlagManager` style).
pub fn write_studio_flags_json(path: &Path, flags: &Value) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let body = serde_json::to_string_pretty(flags)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let content = format!("// === OxideStrap Studio FastFlags ===\n{}", body);
    fs::write(path, content)
}

/// Reads `studio_flags.json` after stripping `//` comment lines via `FastFlagManager::strip_json_comments`.
pub fn read_studio_flags_stripped(path: &Path) -> Result<Value, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed to read studio flags {:?}: {}", path, e))?;
    let stripped = FastFlagManager::strip_json_comments(&raw);
    serde_json::from_str(&stripped)
        .map_err(|e| format!("Failed to parse stripped studio flags {:?}: {}", path, e))
}

/// Writes `<profiles_dir>/<name>.json` setting `active_profile_name = name`.
pub fn write_profile_json(
    profiles_dir: &Path,
    name: &str,
    val: &Value,
) -> std::io::Result<PathBuf> {
    fs::create_dir_all(profiles_dir)?;
    let mut cloned = val.clone();
    if let Some(obj) = cloned.as_object_mut() {
        obj.insert("active_profile_name".to_string(), json!(name));
    }
    let path = profiles_dir.join(format!("{}.json", name));
    write_json_file(&path, &cloned)?;
    Ok(path)
}

// ============================================================================
// .zip Fixture Builders & Zip-Slip Inspectors (`zip 2.2`)
// ============================================================================

/// Creates a Deflate `.zip` archive at `zip_path` containing `(entry_name, bytes)` entries.
pub fn create_zip_fixture(zip_path: &Path, entries: &[(&str, &[u8])]) -> Result<(), String> {
    if let Some(parent) = zip_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create zip parent {:?}: {}", parent, e))?;
    }
    let file = fs::File::create(zip_path)
        .map_err(|e| format!("Failed to create zip {:?}: {}", zip_path, e))?;
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    for (name, bytes) in entries {
        writer
            .start_file(*name, options)
            .map_err(|e| format!("start_file '{}' failed: {}", name, e))?;
        writer
            .write_all(bytes)
            .map_err(|e| format!("write_all '{}' failed: {}", name, e))?;
    }
    writer
        .finish()
        .map_err(|e| format!("Zip finish failed: {}", e))?;
    Ok(())
}

/// Creates a `.zip` archive mixing adversarial traversal entries (written verbatim) and benign entries.
pub fn create_zip_slip_fixture(
    zip_path: &Path,
    evil_entries: &[(&str, &[u8])],
    benign_entries: &[(&str, &[u8])],
) -> Result<(), String> {
    let mut all = Vec::with_capacity(evil_entries.len() + benign_entries.len());
    all.extend_from_slice(evil_entries);
    all.extend_from_slice(benign_entries);
    create_zip_fixture(zip_path, &all)
}

/// Lists all entry names inside `zip_path` in archive order.
pub fn list_zip_entries(zip_path: &Path) -> Result<Vec<String>, String> {
    let file = fs::File::open(zip_path)
        .map_err(|e| format!("Failed to open zip {:?}: {}", zip_path, e))?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| format!("Failed to parse zip {:?}: {}", zip_path, e))?;
    let mut names = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("zip entry {} error: {}", i, e))?;
        names.push(entry.name().to_string());
    }
    Ok(names)
}

/// Reads the raw bytes of a named entry from `zip_path`.
pub fn read_zip_entry(zip_path: &Path, name: &str) -> Result<Vec<u8>, String> {
    let file = fs::File::open(zip_path)
        .map_err(|e| format!("Failed to open zip {:?}: {}", zip_path, e))?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| format!("Failed to parse zip {:?}: {}", zip_path, e))?;
    let mut entry = archive
        .by_name(name)
        .map_err(|e| format!("zip entry '{}' not found: {}", name, e))?;
    let mut buf = Vec::new();
    entry
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed to read zip entry '{}': {}", name, e))?;
    Ok(buf)
}

/// Reads all entries in `zip_path` into a sorted `BTreeMap<String, Vec<u8>>`.
pub fn read_all_zip_entries(zip_path: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let file = fs::File::open(zip_path)
        .map_err(|e| format!("Failed to open zip {:?}: {}", zip_path, e))?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| format!("Failed to parse zip {:?}: {}", zip_path, e))?;
    let mut out = BTreeMap::new();
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("zip entry {} error: {}", i, e))?;
        if entry.is_dir() {
            continue;
        }
        let mut buf = Vec::new();
        entry
            .read_to_end(&mut buf)
            .map_err(|e| format!("Failed to read zip entry '{}': {}", entry.name(), e))?;
        out.insert(entry.name().to_string(), buf);
    }
    Ok(out)
}

/// Returns `true` if a raw zip entry name exhibits Zip-Slip / path-traversal indicators
/// (`..` segments, leading `/` or `\`, NUL bytes, or Windows drive prefixes).
pub fn has_zip_slip_risk(entry_name: &str) -> bool {
    if entry_name.contains('\0')
        || entry_name.starts_with('/')
        || entry_name.starts_with('\\')
    {
        return true;
    }
    let bytes = entry_name.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    entry_name
        .split(['/', '\\'])
        .any(|seg| seg == "..")
}

/// Inspects every entry in `zip_path` using both `ZipFile::enclosed_name().is_none()` and
/// `has_zip_slip_risk`, returning the list of unsafe entry names.
pub fn inspect_zip_for_traversal(zip_path: &Path) -> Result<Vec<String>, String> {
    let file = fs::File::open(zip_path)
        .map_err(|e| format!("Failed to open zip {:?}: {}", zip_path, e))?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| format!("Failed to parse zip {:?}: {}", zip_path, e))?;
    let mut flagged = Vec::new();
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("zip entry {} error: {}", i, e))?;
        let name = entry.name().to_string();
        if entry.enclosed_name().is_none() || has_zip_slip_risk(&name) {
            flagged.push(name);
        }
    }
    Ok(flagged)
}

// ============================================================================
// Mod Pack & Log Mirror Fixture Helpers
// ============================================================================

/// Creates a mod pack under `<packs_dir>/<pack_name>/content/<rel_path>`.
pub fn create_mod_pack(packs_dir: &Path, pack_name: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let pack_dir = packs_dir.join(pack_name);
    let content_dir = pack_dir.join("content");
    fs::create_dir_all(&content_dir).expect("create mod pack content dir");
    for (rel, data) in files {
        let normalized = rel.trim_start_matches(['/', '\\']);
        let dst = content_dir.join(normalized);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).expect("create mod pack file parent");
        }
        fs::write(&dst, data).expect("write mod pack file");
    }
    pack_dir
}

/// Returns >= 1024 valid bytes starting with `b"OggS"` so `AssetModManager::is_corrupt_placeholder`
/// does NOT treat `.ogg` test fixtures as corrupt placeholders.
pub fn valid_test_ogg_bytes() -> Vec<u8> {
    let mut buf = Vec::with_capacity(1280);
    buf.extend_from_slice(b"OggS");
    buf.extend_from_slice(&[0u8; 22]);
    // Minimal Identification packet framing bytes (not containing "Placeholder")
    buf.push(1); // 1 segment
    buf.push(30); // segment length
    buf.push(0x01);
    buf.extend_from_slice(b"vorbis");
    buf.extend_from_slice(&0u32.to_le_bytes()); // version
    buf.push(1); // channels
    buf.extend_from_slice(&44100u32.to_le_bytes()); // sample rate
    buf.resize(1280, 0x42);
    buf
}

/// Generates a solid RGBA `.png` file at `path` using `image 0.25`.
pub fn create_test_png(path: &Path, width: u32, height: u32) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create PNG parent {:?}: {}", parent, e))?;
    }
    let img = RgbaImage::from_pixel(width, height, Rgba([40, 210, 180, 255]));
    img.save(path)
        .map_err(|e| format!("Failed to save PNG {:?}: {}", path, e))
}

/// Formats a modern Roblox engine log line compatible with `log_watcher::parse_log_line`.
/// Example: `format_roblox_log_line("2026-12-02T02:00:00.123Z", 12.345, "1a2b", "Error", "FLog::Network", "Timeout")`
pub fn format_roblox_log_line(
    ts: &str,
    uptime: f64,
    hex_tid: &str,
    level: &str,
    channel: &str,
    msg: &str,
) -> String {
    let chan = channel
        .trim_start_matches('[')
        .trim_end_matches(']');
    let lvl = match level.to_ascii_lowercase().as_str() {
        "error" | "err" | "3" => "6,Error",
        "warning" | "warn" | "2" => "6,Warning",
        _ => "6,Info",
    };
    format!("{},{:.3},{},{} [{}] {}", ts, uptime, hex_tid, lvl, chan, msg)
}

/// Writes a synthetic Roblox `.log` file inside `logs_dir` and returns its full path.
pub fn write_roblox_log_file(
    logs_dir: &Path,
    filename: &str,
    lines: &[String],
) -> std::io::Result<PathBuf> {
    fs::create_dir_all(logs_dir)?;
    let path = logs_dir.join(filename);
    let mut content = lines.join("\n");
    if !content.is_empty() {
        content.push('\n');
    }
    fs::write(&path, content)?;
    Ok(path)
}
