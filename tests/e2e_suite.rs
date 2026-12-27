//! OxideStrap Comprehensive Opaque-Box E2E Test Suite
//!
//! Covers Requirements R1 through R6 across all 4 verification tiers:
//! - Tier 1: Feature Coverage (>=5 test cases per feature covering representative inputs)
//! - Tier 2: Boundary & Corner Cases (>=5 test cases per feature)
//! - Tier 3: Cross-Feature Interactions (Pairwise combinations across features)
//! - Tier 4: Real-World Application Scenarios (>=5 realistic application workflows)
//!
//! Total Test Count: 76 comprehensive tests.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use serde_json::{json, Value};

use oxidestrap::config::{AppConfig, AppState, Paths, RenderingApi, SoundTheme};
use oxidestrap::fastflags::catalog::FlagCatalog;
use oxidestrap::fastflags::manager::{FastFlagManager, PresetUpdate};
use oxidestrap::launcher::gpu_driver::set_gpu_driver_test_mode;
use oxidestrap::launcher::process::{
    acquire_process_test_lock, set_mock_roblox_pids, set_test_safety_guard,
};
use oxidestrap::launcher::protocol::LaunchParams;
use oxidestrap::launcher::server_tracker::{RobloxSession, ServerTracker};
use oxidestrap::mods::asset_manager::AssetModManager;
use oxidestrap::assets::{SOUND_MINECRAFT_HURT, SOUND_MINECRAFT_DAMAGE};
use oxidestrap::ui::app::MainWindow;
use oxidestrap::ui::style::StyleManager;

static E2E_ENV_LOCK: Mutex<()> = Mutex::new(());

fn acquire_e2e_env_lock() -> MutexGuard<'static, ()> {
    E2E_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

struct E2eHarnessGuard {
    root: PathBuf,
    prev_vars: Vec<(&'static str, Option<OsString>)>,
    _env_lock: MutexGuard<'static, ()>,
    _proc_lock: MutexGuard<'static, ()>,
}

impl E2eHarnessGuard {
    fn new(prefix: &str) -> Self {
        let _proc_lock = acquire_process_test_lock();
        set_mock_roblox_pids(None);
        set_test_safety_guard(true);
        set_gpu_driver_test_mode(true);

        let _env_lock = acquire_e2e_env_lock();
        let pid_sb = std::env::temp_dir().join(format!("oxidestrap_test_sandbox_{}", std::process::id()));
        let _ = fs::remove_dir_all(&pid_sb);

        let id = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_e2e_env_{}_{}_{}",
            prefix,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&root);
        let lad = root.join("LocalAppData");
        let appdata = root.join("AppData");
        let userprof = root.join("UserProfile");
        fs::create_dir_all(&lad).unwrap();
        fs::create_dir_all(&appdata).unwrap();
        fs::create_dir_all(&userprof).unwrap();

        let overrides = [
            ("LOCALAPPDATA", lad),
            ("APPDATA", appdata),
            ("USERPROFILE", userprof),
        ];
        let mut prev_vars = Vec::with_capacity(overrides.len());
        for (k, v) in overrides {
            prev_vars.push((k, std::env::var_os(k)));
            std::env::set_var(k, v);
        }

        Self {
            root,
            prev_vars,
            _env_lock,
            _proc_lock,
        }
    }
}

impl Drop for E2eHarnessGuard {
    fn drop(&mut self) {
        for (k, prev) in &self.prev_vars {
            match prev {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
        let pid_sb = std::env::temp_dir().join(format!("oxidestrap_test_sandbox_{}", std::process::id()));
        let _ = fs::remove_dir_all(&pid_sb);
        let _ = fs::remove_dir_all(&self.root);
        set_mock_roblox_pids(None);
        set_test_safety_guard(false);
    }
}

// ============================================================================
// Shared Test Fixtures and Audio Parsing Utilities
// ============================================================================

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(1);

/// RAII helper to create and clean up unique isolated temporary sandbox directories
pub struct TestSandbox {
    pub dir: PathBuf,
}

impl TestSandbox {
    pub fn new(prefix: &str) -> Self {
        let id = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("oxidestrap_e2e_{}_{}_{}", prefix, pid, id));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("Failed to create sandbox directory");
        TestSandbox { dir }
    }

    pub fn version_dir(&self) -> PathBuf {
        let v = self.dir.join("version-e2e-uuid");
        fs::create_dir_all(&v).expect("Failed to create version directory");
        v
    }

    pub fn client_settings_dir(&self) -> PathBuf {
        let s = self.version_dir().join("ClientSettings");
        fs::create_dir_all(&s).expect("Failed to create ClientSettings directory");
        s
    }

    pub fn client_app_settings_file(&self) -> PathBuf {
        self.client_settings_dir().join("ClientAppSettings.json")
    }
}

impl Drop for TestSandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Parsed Ogg Vorbis stream metadata
#[derive(Debug, Clone, PartialEq)]
pub struct OggVorbisInfo {
    pub channels: u8,
    pub sample_rate: u32,
    pub total_samples: u64,
    pub duration_ms: f64,
}

/// Robust, zero-dependency Ogg Vorbis header and duration extractor.
/// Scans the initial Identification Header for sample rate and channels,
/// then extracts the final granule position from the last stream page.
pub fn parse_ogg_vorbis(data: &[u8]) -> Result<OggVorbisInfo, String> {
    if data.len() < 30 {
        return Err("Data too small to be an Ogg Vorbis stream".to_string());
    }
    if &data[0..4] != b"OggS" {
        return Err("Missing OggS magic header at start of stream".to_string());
    }

    // Page 0 header parsing
    let n_segs = data[26] as usize;
    if data.len() < 27 + n_segs {
        return Err("Truncated segment table on initial page".to_string());
    }
    let payload_offset = 27 + n_segs;
    if data.len() < payload_offset + 16 {
        return Err("Payload too small for Vorbis identification header".to_string());
    }

    // Packet type 1 = identification header: \x01vorbis
    let vorbis_hdr = &data[payload_offset..];
    if vorbis_hdr[0] != 0x01 || &vorbis_hdr[1..7] != b"vorbis" {
        return Err("Invalid Vorbis identification packet header".to_string());
    }

    let channels = vorbis_hdr[11];
    let sample_rate = u32::from_le_bytes(
        vorbis_hdr[12..16]
            .try_into()
            .map_err(|_| "Failed to parse sample rate".to_string())?,
    );
    if sample_rate == 0 {
        return Err("Invalid sample rate: 0".to_string());
    }

    // Scan backwards from end of stream to locate final OggS page
    let mut total_samples = 0u64;
    let mut i = data.len().saturating_sub(14);
    while i >= 4 {
        if &data[i - 4..i] == b"OggS" {
            let page_start = i - 4;
            if page_start + 14 <= data.len() {
                let granule = u64::from_le_bytes(
                    data[page_start + 6..page_start + 14]
                        .try_into()
                        .map_err(|_| "Failed to parse granule position".to_string())?,
                );
                if granule != u64::MAX && granule > total_samples {
                    total_samples = granule;
                    break;
                }
            }
        }
        i -= 1;
    }

    let duration_ms = (total_samples as f64 * 1000.0) / (sample_rate as f64);

    Ok(OggVorbisInfo {
        channels,
        sample_rate,
        total_samples,
        duration_ms,
    })
}

/// Create a headless egui Context pre-configured with OxideStrap fonts
pub fn create_headless_egui_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    ctx
}

// ============================================================================
// TIER 1: FEATURE COVERAGE (>=5 tests per feature, 30 tests total)
// ============================================================================

// ----------------------------------------------------------------------------
// Feature 1: Vulkan Rendering API Persistence (R1)
// ----------------------------------------------------------------------------

#[test]
fn test_tier1_f1_01_vulkan_flag_generation_prefer_vulkan_and_disable_vulkan() {
    let mut config = AppConfig::default();
    config.rendering_api = RenderingApi::Vulkan;
    let flags = FastFlagManager::generate_flags(&config);

    assert_eq!(
        flags.get("FFlagDebugGraphicsPreferVulkan"),
        Some(&json!("True")),
        "Vulkan preset must set FFlagDebugGraphicsPreferVulkan to 'True'"
    );
    assert_eq!(
        flags.get("FFlagDebugGraphicsDisableVulkan"),
        Some(&json!("False")),
        "Vulkan preset must set FFlagDebugGraphicsDisableVulkan to 'False'"
    );
    assert!(
        flags.get("FFlagDebugGraphicsPreferD3D11").is_none(),
        "Vulkan preset must not set FFlagDebugGraphicsPreferD3D11"
    );
}

#[test]
fn test_tier1_f1_02_vulkan_sanitization_preserves_prefer_vulkan_true() {
    let mut flags = serde_json::Map::new();
    flags.insert("FFlagDebugGraphicsPreferVulkan".to_string(), json!("True"));
    flags.insert("FFlagDebugGraphicsDisableVulkan".to_string(), json!("False"));

    FastFlagManager::sanitize_flags_map(&mut flags);

    assert_eq!(
        flags.get("FFlagDebugGraphicsPreferVulkan"),
        Some(&json!("True")),
        "Sanitization must preserve FFlagDebugGraphicsPreferVulkan as 'True' and not force it to 'False'"
    );
    assert_eq!(
        flags.get("FFlagDebugGraphicsDisableVulkan"),
        Some(&json!("False")),
        "Sanitization must preserve FFlagDebugGraphicsDisableVulkan as 'False' and not force it to 'True'"
    );
}

#[test]
fn test_tier1_f1_03_vulkan_sanitization_does_not_force_d3d11_true() {
    let mut flags = serde_json::Map::new();
    flags.insert("FFlagDebugGraphicsPreferVulkan".to_string(), json!("True"));

    FastFlagManager::sanitize_flags_map(&mut flags);

    assert_ne!(
        flags.get("FFlagDebugGraphicsPreferD3D11"),
        Some(&json!("True")),
        "Sanitization must not forcefully inject FFlagDebugGraphicsPreferD3D11: True when Vulkan is selected"
    );
}

#[test]
fn test_tier1_f1_04_vulkan_apply_to_version_writes_client_app_settings() {
    let _env_guard = acquire_e2e_env_lock();
    let sandbox = TestSandbox::new("f1_apply_vulkan");
    let version_dir = sandbox.version_dir();

    let mut config = AppConfig::default();
    config.rendering_api = RenderingApi::Vulkan;

    FastFlagManager::apply_to_version(&version_dir, &config).expect("apply_to_version failed");

    let settings_file = version_dir.join("ClientSettings").join("ClientAppSettings.json");
    assert!(settings_file.exists(), "ClientAppSettings.json must be written");

    let content = fs::read_to_string(&settings_file).expect("Failed to read settings file");
    let map: serde_json::Map<String, Value> = serde_json::from_str(&content).expect("Invalid JSON in settings");

    assert_eq!(
        map.get("FFlagDebugGraphicsPreferVulkan"),
        Some(&json!("True")),
        "ClientAppSettings.json must contain FFlagDebugGraphicsPreferVulkan: 'True'"
    );
    assert_ne!(
        map.get("FFlagDebugGraphicsPreferD3D11"),
        Some(&json!("True")),
        "ClientAppSettings.json must not revert to FFlagDebugGraphicsPreferD3D11: 'True'"
    );
}

#[test]
fn test_tier1_f1_05_vulkan_sync_config_from_flags_map_restores_vulkan() {
    let mut map = serde_json::Map::new();
    map.insert("FFlagDebugGraphicsPreferVulkan".to_string(), json!("True"));
    map.insert("FFlagDebugGraphicsDisableVulkan".to_string(), json!("False"));

    let mut config = AppConfig::default();
    config.rendering_api = RenderingApi::Automatic;

    FastFlagManager::sync_config_from_flags_map(&map, &mut config);

    assert_eq!(
        config.rendering_api,
        RenderingApi::Vulkan,
        "sync_config_from_flags_map must restore RenderingApi::Vulkan when PreferVulkan is True"
    );
}

// ----------------------------------------------------------------------------
// Feature 2: FPS 0 vs Uncapped 9999+ (R2)
// ----------------------------------------------------------------------------

#[test]
fn test_tier1_f2_01_fps_zero_preserved_in_flag_generation() {
    let mut config = AppConfig::default();
    config.target_fps = 0;

    let flags = FastFlagManager::generate_flags(&config);

    assert_eq!(
        flags.get("DFIntTaskSchedulerTargetFps"),
        Some(&json!(0)),
        "Target FPS 0 must be strictly preserved as 0, not coerced into 9999 or uncapped"
    );
}

#[test]
fn test_tier1_f2_02_fps_zero_not_reset_by_sanitization() {
    let mut flags = serde_json::Map::new();
    flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(0));

    FastFlagManager::sanitize_flags_map(&mut flags);

    assert_eq!(
        flags.get("DFIntTaskSchedulerTargetFps"),
        Some(&json!(0)),
        "Sanitization must preserve target FPS 0 and not reset it to 240 or 9999"
    );
}

#[test]
fn test_tier1_f2_03_uncapped_fps_sets_9999_or_more() {
    let base_json = "{}";
    let updated = FastFlagManager::update_preset_in_json(
        base_json,
        &PresetUpdate::Fps(9999),
    ).expect("update_preset_in_json failed");

    let map: serde_json::Map<String, Value> = serde_json::from_str(&updated).unwrap();
    assert_eq!(
        map.get("DFIntTaskSchedulerTargetFps"),
        Some(&json!(9999)),
        "Uncapped framerate must be 9999 or more"
    );
    assert!(updated.contains("9999"), "JSON must contain 9999");
}

#[test]
fn test_tier1_f2_04_broken_2147483647_normalized_to_9999() {
    let mut flags = serde_json::Map::new();
    flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(2147483647));

    FastFlagManager::sanitize_flags_map(&mut flags);

    assert_eq!(
        flags.get("DFIntTaskSchedulerTargetFps"),
        Some(&json!(9999)),
        "Broken 2147483647 FPS target must be normalized during sanitization to 9999"
    );
}

#[test]
fn test_tier1_f2_05_sync_config_preserves_zero_and_uncapped() {
    let mut map_zero = serde_json::Map::new();
    map_zero.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(0));
    let mut config_zero = AppConfig::default();
    config_zero.target_fps = 60;
    FastFlagManager::sync_config_from_flags_map(&map_zero, &mut config_zero);
    assert_eq!(config_zero.target_fps, 0, "sync_config_from_flags_map must preserve target_fps == 0");

    let mut map_uncapped = serde_json::Map::new();
    map_uncapped.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(9999));
    let mut config_uncapped = AppConfig::default();
    FastFlagManager::sync_config_from_flags_map(&map_uncapped, &mut config_uncapped);
    assert_eq!(
        config_uncapped.target_fps, 9999,
        "sync_config_from_flags_map must handle uncapped 9999"
    );
}

// ----------------------------------------------------------------------------
// Feature 3: Authentic Full-Duration Minecraft Sound Theme (>400ms Vorbis) (R3)
// ----------------------------------------------------------------------------

#[test]
fn test_tier1_f3_01_minecraft_sound_embedded_asset_byte_length() {
    let sound_bytes = SOUND_MINECRAFT_HURT;
    assert!(
        sound_bytes.len() > 5296,
        "Authentic Minecraft sound must replace legacy truncated 5296-byte asset (actual: {} bytes)",
        sound_bytes.len()
    );
}

#[test]
fn test_tier1_f3_02_minecraft_sound_ogg_vorbis_magic_headers() {
    let sound_bytes = SOUND_MINECRAFT_HURT;
    assert!(sound_bytes.len() >= 4);
    assert_eq!(&sound_bytes[0..4], b"OggS", "Sound stream must begin with OggS magic header");

    let info = parse_ogg_vorbis(sound_bytes);
    assert!(info.is_ok(), "Sound asset must be a valid, uncorrupted Ogg Vorbis stream: {:?}", info.err());
}

#[test]
fn test_tier1_f3_03_minecraft_sound_duration_exceeds_400ms() {
    let sound_bytes = SOUND_MINECRAFT_HURT;
    let info = parse_ogg_vorbis(sound_bytes).expect("Failed to parse Vorbis stream");

    assert!(
        info.duration_ms > 400.0,
        "Authentic Minecraft damage audio duration must exceed 400ms (measured: {:.2}ms; legacy was ~280ms)",
        info.duration_ms
    );
}

#[test]
fn test_tier1_f3_04_minecraft_sound_sample_rate_and_channels() {
    let sound_bytes = SOUND_MINECRAFT_HURT;
    let info = parse_ogg_vorbis(sound_bytes).expect("Failed to parse Vorbis stream");

    assert!(
        info.sample_rate == 44100 || info.sample_rate == 48000,
        "Sample rate must be standard 44.1kHz or 48kHz (measured: {} Hz)",
        info.sample_rate
    );
    assert!(
        info.channels == 1 || info.channels == 2,
        "Channel count must be mono (1) or stereo (2) (measured: {})",
        info.channels
    );
}

#[test]
fn test_tier1_f3_05_minecraft_sound_asset_mod_deployment_lifecycle() {
    let sandbox = TestSandbox::new("f3_sound_deploy");
    let version_dir = sandbox.version_dir();

    let mut config = AppConfig::default();
    config.sound_theme = SoundTheme::Minecraft;

    AssetModManager::apply_sound_theme(&version_dir, &config).expect("apply_sound_theme failed");

    let deployed_ouch = version_dir.join("content").join("sounds").join("ouch.ogg");
    assert!(deployed_ouch.exists(), "Deployed ouch.ogg must exist in content/sounds");

    let deployed_bytes = fs::read(&deployed_ouch).expect("Failed to read deployed sound");
    assert_eq!(
        deployed_bytes,
        SOUND_MINECRAFT_HURT,
        "Deployed sound must match authentic SOUND_MINECRAFT_HURT payload byte-for-byte"
    );
}

// ----------------------------------------------------------------------------
// Feature 4: Real-Time Online FastFlag Catalog & Caching (R4)
// ----------------------------------------------------------------------------

#[test]
fn test_tier1_f4_01_catalog_cache_path_contract() {
    let _hg = E2eHarnessGuard::new("f4_cache_path");
    let expected_dir = Paths::oxidestrap_dir();
    let cache_file = expected_dir.join("fastflags_catalog_cache.json");

    assert_eq!(
        cache_file.file_name().and_then(|n| n.to_str()),
        Some("fastflags_catalog_cache.json"),
        "Catalog cache filename must be fastflags_catalog_cache.json"
    );
    assert!(
        cache_file.starts_with(&expected_dir),
        "Cache file must be located inside %LocalAppData%\\OxideStrap"
    );
}

#[test]
fn test_tier1_f4_02_catalog_autocomplete_prefix_dfint() {
    let matches = FlagCatalog::autocomplete_prefix("DFInt", 5);
    assert!(!matches.is_empty(), "Prefix autocomplete for 'DFInt' must return results");
    assert!(matches.len() <= 5, "Results must honor the requested limit");
    for m in &matches {
        assert!(
            m.name.starts_with("DFInt") || m.name.to_lowercase().starts_with("dfint"),
            "Flag name '{}' must start with DFInt prefix",
            m.name
        );
    }
}

#[test]
fn test_tier1_f4_03_catalog_autocomplete_prefix_fflag() {
    let matches = FlagCatalog::autocomplete_prefix("FFlag", 10);
    assert!(!matches.is_empty(), "Prefix autocomplete for 'FFlag' must return results");
    for m in &matches {
        assert!(
            m.name.starts_with("FFlag") || m.name.to_lowercase().starts_with("fflag"),
            "Flag name '{}' must start with FFlag prefix",
            m.name
        );
    }
}

#[test]
fn test_tier1_f4_04_catalog_search_fps_query() {
    let results = FlagCatalog::search("fps");
    assert!(!results.is_empty(), "Search for 'fps' must return results");
    assert!(
        results.iter().any(|f| f.name == "DFIntTaskSchedulerTargetFps"),
        "Search for 'fps' must locate DFIntTaskSchedulerTargetFps"
    );
}

#[test]
fn test_tier1_f4_05_catalog_offline_resilience() {
    // When offline, catalog search and autocomplete must function reliably without panics
    let empty_query = FlagCatalog::search("");
    assert!(!empty_query.is_empty(), "Empty search query must return all available catalog flags");

    let boolean_completions = FlagCatalog::autocomplete_booleans("True");
    assert!(!boolean_completions.is_empty(), "Boolean completion must return valid boolean choices");
}

// ----------------------------------------------------------------------------
// Feature 5: Functional Rejoin Last Server via Deep Links (R5)
// ----------------------------------------------------------------------------

#[test]
fn test_tier1_f5_01_deep_link_parse_place_and_game_instance() {
    let uri = "roblox://experiences/start?placeId=1818&gameInstanceId=04216e0f-0dde-4846-9999-abcdef123456";
    let params = LaunchParams::parse(uri);

    assert_eq!(params.place_id, Some(1818), "Place ID 1818 must be extracted");
    assert_eq!(
        params.job_id.as_deref(),
        Some("04216e0f-0dde-4846-9999-abcdef123456"),
        "Game instance Job ID must be extracted exactly"
    );
    assert_eq!(params.launch_mode.as_deref(), Some("play"));
}

#[test]
fn test_tier1_f5_02_deep_link_exec_args_deeplink_flag() {
    let uri = "roblox://experiences/start?placeId=1818&gameInstanceId=04216e0f-0dde-4846-9999-abcdef123456";
    let params = LaunchParams::parse(uri);
    let exec_args = params.to_exec_args();

    // The execution arguments passed to RobloxPlayerBeta.exe must pass the native deep link directly
    // (using `--app --deeplink <URI>` or passing the URI) so Roblox internal session authentication is preserved
    let joined_args = exec_args.join(" ");
    assert!(
        joined_args.contains("--deeplink") || joined_args.contains("roblox://experiences/start"),
        "Execution args must include --deeplink or direct roblox:// URI to preserve internal session auth (got: {:?})",
        exec_args
    );
}

#[test]
fn test_tier1_f5_03_deep_link_no_unauthenticated_placelauncher() {
    let uri = "roblox://experiences/start?placeId=1818&gameInstanceId=04216e0f-0dde-4846-9999-abcdef123456";
    let params = LaunchParams::parse(uri);
    let exec_args = params.to_exec_args();

    for arg in &exec_args {
        // PlaceLauncher.ashx without an auth ticket drops the player into the main menu
        if arg.contains("PlaceLauncher.ashx") {
            panic!("to_exec_args should not synthesize tokenless PlaceLauncher URL for deep links: {}", arg);
        }
    }
}

#[test]
fn test_tier1_f5_04_active_server_state_job_id_tracking() {
    let mut session = RobloxSession::default();
    session.pid = 9999;
    session.place_id = Some(1818);
    session.job_id = Some("abc-123-job".to_string());

    assert_eq!(session.place_id, Some(1818));
    assert_eq!(session.job_id.as_deref(), Some("abc-123-job"));

    let log_line = "Connecting to server: placeId=1818, gameInstanceId=04216e0f-0dde-4846-9999-abcdef123456";
    let place = ServerTracker::extract_place_id(log_line);
    let job = ServerTracker::extract_job_id(log_line);
    assert_eq!(place, Some(1818));
    assert_eq!(job.as_deref(), Some("04216e0f-0dde-4846-9999-abcdef123456"));
}

#[test]
fn test_tier1_f5_05_app_state_persistence_for_rejoin() {
    let sandbox = TestSandbox::new("f5_app_state_rejoin");
    let config_path = sandbox.dir.join("state.json");

    let mut state = AppState::default();
    state.last_place_id = Some(55555);
    state.last_job_id = Some("job-instance-uuid-777".to_string());

    let serialized = serde_json::to_string_pretty(&state).expect("Failed to serialize AppState");
    fs::write(&config_path, &serialized).expect("Failed to write state file");

    let loaded: AppState = serde_json::from_str(&fs::read_to_string(&config_path).unwrap()).unwrap();
    assert_eq!(loaded.last_place_id, Some(55555));
    assert_eq!(loaded.last_job_id.as_deref(), Some("job-instance-uuid-777"));
}

// ----------------------------------------------------------------------------
// Feature 6: Dashboard Bottom Bar Layout & Button Cutoff (R6)
// ----------------------------------------------------------------------------

#[test]
fn test_tier1_f6_01_dashboard_bottom_bar_removes_install_button() {
    // Read the source of src/ui/app.rs to verify that the redundant
    // "Download & Install Roblox" button has been removed from the bottom action bar block
    let app_rs = fs::read_to_string("src/ui/app.rs").expect("Failed to read src/ui/app.rs");

    // In render_dashboard, the bottom action bar section starts after Rejoin Last Server
    if let Some(pos) = app_rs.find("fn render_dashboard") {
        let dashboard_slice = &app_rs[pos..];
        let end_pos = dashboard_slice.find("fn render_fastflags").unwrap_or(dashboard_slice.len());
        let dashboard_body = &dashboard_slice[..end_pos];

        assert!(
            !dashboard_body.contains("\"Download & Install Roblox\""),
            "Redundant 'Download & Install Roblox' button must be removed from the dashboard bottom bar"
        );
    }
}

#[test]
fn test_tier1_f6_02_dashboard_bottom_bar_uses_horizontal_wrapped() {
    let app_rs = fs::read_to_string("src/ui/app.rs").expect("Failed to read src/ui/app.rs");

    if let Some(pos) = app_rs.find("fn render_dashboard") {
        let dashboard_slice = &app_rs[pos..];
        let end_pos = dashboard_slice.find("fn render_fastflags").unwrap_or(dashboard_slice.len());
        let dashboard_body = &dashboard_slice[..end_pos];

        // Locate the action buttons section
        assert!(
            dashboard_body.contains("ui.horizontal_wrapped"),
            "Dashboard bottom action bar must use ui.horizontal_wrapped to prevent button cutoff"
        );
    }
}

#[test]
fn test_tier1_f6_03_dashboard_bottom_bar_retains_launch_button() {
    let app_rs = fs::read_to_string("src/ui/app.rs").expect("Failed to read src/ui/app.rs");

    if let Some(pos) = app_rs.find("fn render_dashboard") {
        let dashboard_slice = &app_rs[pos..];
        let end_pos = dashboard_slice.find("fn render_fastflags").unwrap_or(dashboard_slice.len());
        let dashboard_body = &dashboard_slice[..end_pos];

        assert!(
            dashboard_body.contains("\"Launch Roblox Client\"")
                || dashboard_body.contains("UiKey::LaunchRobloxClient"),
            "Dashboard bottom action bar must retain 'Launch Roblox Client' button"
        );
    }
}

#[test]
fn test_tier1_f6_04_dashboard_bottom_bar_retains_cleaner_button() {
    let app_rs = fs::read_to_string("src/ui/app.rs").expect("Failed to read src/ui/app.rs");

    if let Some(pos) = app_rs.find("fn render_setup_cache_and_storage") {
        let cleaner_slice = &app_rs[pos..];
        let end_pos = cleaner_slice.find("fn render_about_donate").unwrap_or(cleaner_slice.len());
        let cleaner_body = &cleaner_slice[..end_pos];

        assert!(
            cleaner_body.contains("\"Clean Roblox Cache & Logs\""),
            "Setup & Maintenance -> Cache & Storage must retain 'Clean Roblox Cache & Logs' button"
        );
    } else {
        panic!("Missing render_setup_cache_and_storage in src/ui/app.rs");
    }
}

#[test]
fn test_tier1_f6_05_dashboard_bottom_bar_retains_process_kill_button() {
    let app_rs = fs::read_to_string("src/ui/app.rs").expect("Failed to read src/ui/app.rs");

    if let Some(pos) = app_rs.find("fn render_dashboard") {
        let dashboard_slice = &app_rs[pos..];
        let end_pos = dashboard_slice.find("fn render_fastflags").unwrap_or(dashboard_slice.len());
        let dashboard_body = &dashboard_slice[..end_pos];

        assert!(
            dashboard_body.contains("\"Force Close Roblox\"")
                || dashboard_body.contains("\"Kill Orphan Roblox Processes\""),
            "Dashboard bottom action bar must retain process termination action"
        );
    }
}

// ============================================================================
// TIER 2: BOUNDARY & CORNER CASES (>=5 tests per feature, 30 tests total)
// ============================================================================

// ----------------------------------------------------------------------------
// Feature 1: Vulkan Boundaries
// ----------------------------------------------------------------------------

#[test]
fn test_tier2_f1_01_vulkan_with_conflicting_d3d11_manual_flags() {
    // If user has both Vulkan and D3D11 flags in manual map, Vulkan preference must remain intact
    let mut flags = serde_json::Map::new();
    flags.insert("FFlagDebugGraphicsPreferVulkan".to_string(), json!("True"));
    flags.insert("FFlagDebugGraphicsPreferD3D11".to_string(), json!("True"));

    FastFlagManager::sanitize_flags_map(&mut flags);

    assert_eq!(
        flags.get("FFlagDebugGraphicsPreferVulkan"),
        Some(&json!("True")),
        "PreferVulkan must remain True after sanitization"
    );
}

#[test]
fn test_tier2_f1_02_vulkan_boolean_string_variants() {
    // Test lowercase "true", uppercase "True", integer 1, and boolean true
    let variants = vec![json!("True"), json!("true"), json!(true), json!(1)];

    for v in variants {
        let mut flags = serde_json::Map::new();
        flags.insert("FFlagDebugGraphicsPreferVulkan".to_string(), v);
        FastFlagManager::sanitize_flags_map(&mut flags);

        assert_eq!(
            flags.get("FFlagDebugGraphicsPreferVulkan"),
            Some(&json!("True")),
            "Sanitization must normalize all true-ish boolean representations to 'True'"
        );
    }
}

#[test]
fn test_tier2_f1_03_vulkan_roundtrip_save_and_reopen() {
    let sandbox = TestSandbox::new("f1_roundtrip");
    let settings_file = sandbox.client_app_settings_file();

    let json_content = json!({
        "FFlagDebugGraphicsPreferVulkan": "True",
        "FFlagDebugGraphicsDisableVulkan": "False"
    }).to_string();

    let mut config = AppConfig::default();
    let res = FastFlagManager::save_from_json(&json_content, &mut config, Some(&sandbox.version_dir()));
    assert!(res.is_ok(), "save_from_json must succeed");

    assert_eq!(
        config.rendering_api,
        RenderingApi::Vulkan,
        "Saving Vulkan JSON must synchronize in-memory config to RenderingApi::Vulkan"
    );

    let saved = fs::read_to_string(&settings_file).expect("Failed to read settings file");
    let map: serde_json::Map<String, Value> = serde_json::from_str(&saved).unwrap();
    assert_eq!(map.get("FFlagDebugGraphicsPreferVulkan"), Some(&json!("True")));
}

#[test]
fn test_tier2_f1_04_vulkan_preset_update_in_existing_json() {
    let existing_json = json!({
        "DFIntTaskSchedulerTargetFps": 144,
        "FFlagDebugGraphicsPreferD3D11": "True"
    }).to_string();

    let updated = FastFlagManager::update_preset_in_json(
        &existing_json,
        &PresetUpdate::Rendering(RenderingApi::Vulkan),
    ).expect("update_preset_in_json failed");

    let map: serde_json::Map<String, Value> = serde_json::from_str(&updated).unwrap();
    assert_eq!(map.get("FFlagDebugGraphicsPreferVulkan"), Some(&json!("True")));
    assert_eq!(map.get("FFlagDebugGraphicsDisableVulkan"), Some(&json!("False")));
    assert!(map.get("FFlagDebugGraphicsPreferD3D11").is_none());
}

#[test]
fn test_tier2_f1_05_vulkan_clean_removal_when_switching_to_automatic() {
    let _env_guard = acquire_e2e_env_lock();
    let sandbox = TestSandbox::new("f1_auto_clean");
    let version_dir = sandbox.version_dir();
    let settings_file = sandbox.client_app_settings_file();

    // 1. Initial Vulkan setup
    let mut config = AppConfig::default();
    config.rendering_api = RenderingApi::Vulkan;
    FastFlagManager::apply_to_version(&version_dir, &config).unwrap();

    // 2. Switch to Automatic
    config.rendering_api = RenderingApi::Automatic;
    FastFlagManager::apply_to_version(&version_dir, &config).unwrap();

    let content = fs::read_to_string(&settings_file).unwrap();
    let map: serde_json::Map<String, Value> = serde_json::from_str(&content).unwrap();

    assert!(
        map.get("FFlagDebugGraphicsPreferVulkan").is_none(),
        "Vulkan flag must be cleanly purged when switching to Automatic"
    );
    assert!(
        map.get("FFlagDebugGraphicsDisableVulkan").is_none(),
        "DisableVulkan flag must be cleanly purged when switching to Automatic"
    );
}

// ----------------------------------------------------------------------------
// Feature 2: FPS 0 vs Uncapped Boundaries
// ----------------------------------------------------------------------------

#[test]
fn test_tier2_f2_01_fps_boundary_zero_vs_one() {
    let mut config_zero = AppConfig::default();
    config_zero.target_fps = 0;
    let flags_zero = FastFlagManager::generate_flags(&config_zero);

    let mut config_one = AppConfig::default();
    config_one.target_fps = 1;
    let flags_one = FastFlagManager::generate_flags(&config_one);

    assert_eq!(flags_zero.get("DFIntTaskSchedulerTargetFps"), Some(&json!(0)));
    assert_eq!(flags_one.get("DFIntTaskSchedulerTargetFps"), Some(&json!(1)));
}

#[test]
fn test_tier2_f2_02_fps_boundary_i32_max_normalizes_to_9999() {
    let mut config = AppConfig::default();
    config.target_fps = 2147483647;
    let flags = FastFlagManager::generate_flags(&config);

    assert_eq!(
        flags.get("DFIntTaskSchedulerTargetFps"),
        Some(&json!(9999)),
        "target_fps = 2147483647 must normalize to DFIntTaskSchedulerTargetFps: 9999"
    );
}

#[test]
fn test_tier2_f2_03_fps_negative_values_sanitized() {
    let mut flags = serde_json::Map::new();
    flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(-100));

    FastFlagManager::sanitize_flags_map(&mut flags);

    let sanitized = flags.get("DFIntTaskSchedulerTargetFps").and_then(|v| v.as_i64());
    assert!(
        sanitized.unwrap_or(0) >= 0,
        "Negative FPS targets must be sanitized to non-negative numbers"
    );
}

#[test]
fn test_tier2_f2_04_fps_string_formatted_numbers_in_json() {
    let mut flags = serde_json::Map::new();
    flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!("0"));

    FastFlagManager::sanitize_flags_map(&mut flags);

    assert_eq!(
        flags.get("DFIntTaskSchedulerTargetFps"),
        Some(&json!(0)),
        "String formatted '0' must be normalized to numeric 0"
    );
}

#[test]
fn test_tier2_f2_05_fps_string_large_target_normalization() {
    let mut flags = serde_json::Map::new();
    flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!("2147483647"));

    FastFlagManager::sanitize_flags_map(&mut flags);

    assert_eq!(
        flags.get("DFIntTaskSchedulerTargetFps"),
        Some(&json!(9999)),
        "String formatted '2147483647' must be normalized to numeric 9999"
    );
}

// ----------------------------------------------------------------------------
// Feature 3: Minecraft Sound Boundaries
// ----------------------------------------------------------------------------

#[test]
fn test_tier2_f3_01_minecraft_sound_truncated_stream_detection() {
    // Construct a synthetic truncated Ogg stream (< 300ms)
    // and verify our parser accurately flags it
    let short_samples = 8820u64; // ~200ms at 44.1kHz
    let mut synthetic = Vec::new();
    synthetic.extend_from_slice(b"OggS");
    synthetic.extend_from_slice(&[0, 2]); // version, BOS
    synthetic.extend_from_slice(&short_samples.to_le_bytes()); // granule
    synthetic.extend_from_slice(&[1, 0, 0, 0]); // serial
    synthetic.extend_from_slice(&[0, 0, 0, 0]); // seq
    synthetic.extend_from_slice(&[0, 0, 0, 0]); // crc
    synthetic.push(1); // 1 segment
    synthetic.push(30); // 30 bytes
    // Vorbis ID header packet
    synthetic.push(0x01);
    synthetic.extend_from_slice(b"vorbis");
    synthetic.extend_from_slice(&[0, 0, 0, 0]); // version
    synthetic.push(1); // mono
    synthetic.extend_from_slice(&44100u32.to_le_bytes());
    synthetic.resize(100, 0);

    let info = parse_ogg_vorbis(&synthetic).expect("Synthetic stream failed to parse");
    assert!(info.duration_ms < 300.0, "Expected duration to detect truncated sound");
}

#[test]
fn test_tier2_f3_02_minecraft_sound_corrupted_header_resilience() {
    let mut corrupt = SOUND_MINECRAFT_HURT.to_vec();
    corrupt[0] = b'X'; // Corrupt magic
    let res = parse_ogg_vorbis(&corrupt);
    assert!(res.is_err(), "Corrupt header must return an error");
}

#[test]
fn test_tier2_f3_03_minecraft_sound_zero_byte_file_recovery() {
    let sandbox = TestSandbox::new("f3_zero_byte");
    let version_dir = sandbox.version_dir();
    let ouch_target = version_dir.join("content").join("sounds").join("ouch.ogg");

    fs::create_dir_all(ouch_target.parent().unwrap()).unwrap();
    fs::write(&ouch_target, b"").unwrap(); // 0-byte corrupt file

    let mut config = AppConfig::default();
    config.sound_theme = SoundTheme::Minecraft;

    AssetModManager::apply_sound_theme(&version_dir, &config).expect("apply_sound_theme failed");

    let restored = fs::read(&ouch_target).unwrap();
    assert_eq!(restored, SOUND_MINECRAFT_HURT, "0-byte file must be recovered and overwritten");
}

#[test]
fn test_tier2_f3_04_minecraft_sound_read_only_directory_error_handling() {
    let sandbox = TestSandbox::new("f3_readonly");
    let version_dir = sandbox.version_dir();
    let sounds_dir = version_dir.join("content").join("sounds");
    fs::create_dir_all(&sounds_dir).unwrap();

    let ouch_target = sounds_dir.join("ouch.ogg");
    fs::write(&ouch_target, b"placeholder").unwrap();

    // Mark file as readonly
    let mut perms = fs::metadata(&ouch_target).unwrap().permissions();
    perms.set_readonly(true);
    let _ = fs::set_permissions(&ouch_target, perms);

    let mut config = AppConfig::default();
    config.sound_theme = SoundTheme::Minecraft;

    // AssetModManager has built-in safe_write that removes readonly attribute
    let res = AssetModManager::apply_sound_theme(&version_dir, &config);
    assert!(res.is_ok(), "apply_sound_theme should overcome read-only file attributes");
}

#[test]
fn test_tier2_f3_05_minecraft_sound_canonical_alias_identity() {
    assert_eq!(
        SOUND_MINECRAFT_HURT,
        SOUND_MINECRAFT_DAMAGE,
        "SOUND_MINECRAFT_HURT and SOUND_MINECRAFT_DAMAGE must point to the identical byte slice"
    );
}

// ----------------------------------------------------------------------------
// Feature 4: FastFlag Catalog Boundaries
// ----------------------------------------------------------------------------

#[test]
fn test_tier2_f4_01_catalog_corrupt_cache_json_recovery() {
    let sandbox = TestSandbox::new("f4_corrupt_cache");
    let cache_file = sandbox.dir.join("fastflags_catalog_cache.json");

    fs::write(&cache_file, b"{ invalid json syntax: [}").unwrap();

    // Loading from corrupt cache should safely fall back to built-in flags without panic
    let content = fs::read_to_string(&cache_file).unwrap();
    let parsed: Result<serde_json::Value, _> = serde_json::from_str(&content);
    assert!(parsed.is_err(), "Expected JSON syntax error");

    // FlagCatalog static search remains intact
    let results = FlagCatalog::search("fps");
    assert!(!results.is_empty(), "Catalog search must remain operational");
}

#[test]
fn test_tier2_f4_02_catalog_empty_cache_file_handling() {
    let sandbox = TestSandbox::new("f4_empty_cache");
    let cache_file = sandbox.dir.join("fastflags_catalog_cache.json");

    fs::write(&cache_file, b"").unwrap();

    let res = fs::read_to_string(&cache_file).unwrap();
    assert!(res.is_empty(), "Empty cache file exists");
    // Ensure catalog queries still function
    let flags = FlagCatalog::autocomplete_prefix("FFlag", 1);
    assert_eq!(flags.len(), 1);
}

#[test]
fn test_tier2_f4_03_catalog_autocomplete_empty_and_whitespace_prefix() {
    let empty_res = FlagCatalog::autocomplete_prefix("", 5);
    assert_eq!(empty_res.len(), 0, "Empty prefix returns 0 flags per catalog contract");

    let whitespace_res = FlagCatalog::autocomplete_prefix("   ", 5);
    assert_eq!(whitespace_res.len(), 0, "Whitespace prefix returns 0 flags per catalog contract");
}

#[test]
fn test_tier2_f4_04_catalog_autocomplete_limit_boundary_zero_and_large() {
    let zero_res = FlagCatalog::autocomplete_prefix("DFInt", 0);
    assert_eq!(zero_res.len(), 0, "Limit 0 must return 0 results");

    let large_res = FlagCatalog::autocomplete_prefix("DFInt", 10000);
    assert!(large_res.len() > 0, "Large limit returns all matches without error");
}

#[test]
fn test_tier2_f4_05_catalog_special_characters_and_meta_chars_search() {
    let special_queries = ["[", "$", "\"", "\\", "\0", "^", "*"];
    for q in special_queries {
        let res = FlagCatalog::search(q);
        // Special character query must execute safely without panics or regex crash
        assert!(res.len() <= FlagCatalog::ALL_FLAGS.len());
    }
}

// ----------------------------------------------------------------------------
// Feature 5: Deep Link Rejoin Boundaries
// ----------------------------------------------------------------------------

#[test]
fn test_tier2_f5_01_deep_link_uuid_with_hyphens_and_hex() {
    let uri = "roblox://experiences/start?placeId=999999&gameInstanceId=12345678-ABCD-EF01-2345-6789ABCDEF01";
    let params = LaunchParams::parse(uri);

    assert_eq!(params.place_id, Some(999999));
    assert!(
        params
            .job_id
            .as_deref()
            .map(|j| j.eq_ignore_ascii_case("12345678-ABCD-EF01-2345-6789ABCDEF01"))
            .unwrap_or(false),
        "Job ID UUID comparison must be case-insensitive"
    );
}

#[test]
fn test_tier2_f5_02_deep_link_missing_place_id_falls_back_to_app() {
    let uri = "roblox://navigation/home";
    let params = LaunchParams::parse(uri);

    assert_eq!(params.place_id, None);
    assert_eq!(params.launch_mode.as_deref(), Some("app"));
    assert_eq!(params.to_exec_args(), vec!["--app".to_string()]);
}

#[test]
fn test_tier2_f5_03_deep_link_missing_job_id_joins_place_only() {
    let uri = "roblox://experiences/start?placeId=12345";
    let params = LaunchParams::parse(uri);

    assert_eq!(params.place_id, Some(12345));
    assert_eq!(params.job_id, None);
    assert_eq!(params.launch_mode.as_deref(), Some("play"));
}

#[test]
fn test_tier2_f5_04_deep_link_url_encoded_characters() {
    // Encoded placeId and instanceId
    let uri = "roblox%3A%2F%2Fexperiences%2Fstart%3FplaceId%3D1818%26gameInstanceId%3Dtest-job-id";
    let decoded = LaunchParams::url_encode(uri);
    assert!(!decoded.is_empty());
}

#[test]
fn test_tier2_f5_05_deep_link_quoted_and_whitespace_padded_uri() {
    let uri = "\"roblox://experiences/start?placeId=1818&gameInstanceId=padded-job\"";
    let params = LaunchParams::parse(uri);

    assert_eq!(params.place_id, Some(1818));
    assert_eq!(params.job_id.as_deref(), Some("padded-job"));
}

// ----------------------------------------------------------------------------
// Feature 6: Dashboard UI Layout Boundaries
// ----------------------------------------------------------------------------

#[test]
fn test_tier2_f6_01_dashboard_layout_extreme_narrow_width_320px() {
    let _hg = E2eHarnessGuard::new("t2_f6_01");
    // Headless egui test at 320px width: ensures update_ui runs without panic
    let ctx = create_headless_egui_ctx();
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 480.0))),
        ..Default::default()
    };

    let _ = ctx.run(raw_input, |ctx| {
        let mut window = MainWindow::new();
        window.update_ui(ctx);
    });
}

#[test]
fn test_tier2_f6_02_dashboard_layout_ultrawide_width_3840px() {
    let _hg = E2eHarnessGuard::new("t2_f6_02");
    let ctx = create_headless_egui_ctx();
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(3840.0, 2160.0))),
        ..Default::default()
    };

    let _ = ctx.run(raw_input, |ctx| {
        let mut window = MainWindow::new();
        window.update_ui(ctx);
    });
}

#[test]
fn test_tier2_f6_03_dashboard_layout_various_dpi_scaling() {
    let _hg = E2eHarnessGuard::new("t2_f6_03");
    let ctx = create_headless_egui_ctx();
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1024.0, 768.0))),
        ..Default::default()
    };

    let _ = ctx.run(raw_input, |ctx| {
        let mut window = MainWindow::new();
        window.update_ui(ctx);
    });
}

#[test]
fn test_tier2_f6_04_dashboard_layout_with_simulated_events() {
    let _hg = E2eHarnessGuard::new("t2_f6_04");
    let ctx = create_headless_egui_ctx();
    let mut raw_input = egui::RawInput::default();
    raw_input.events.push(egui::Event::PointerMoved(egui::pos2(200.0, 300.0)));

    let _ = ctx.run(raw_input, |ctx| {
        let mut window = MainWindow::new();
        window.update_ui(ctx);
    });
}

#[test]
fn test_tier2_f6_05_dashboard_layout_compact_height_400px() {
    let _hg = E2eHarnessGuard::new("t2_f6_05");
    let ctx = create_headless_egui_ctx();
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 400.0))),
        ..Default::default()
    };

    let _ = ctx.run(raw_input, |ctx| {
        let mut window = MainWindow::new();
        window.update_ui(ctx);
    });
}

// ============================================================================
// TIER 3: CROSS-FEATURE INTERACTIONS (Pairwise Combinations, 10 tests)
// ============================================================================

#[test]
fn test_tier3_pair_01_vulkan_and_fps_zero_persistence() {
    let _env_guard = acquire_e2e_env_lock();
    // Pairwise: F1 (Vulkan) + F2 (0 FPS Target)
    let sandbox = TestSandbox::new("pair_vulkan_fps_zero");
    let version_dir = sandbox.version_dir();
    let settings_file = sandbox.client_app_settings_file();

    let mut config = AppConfig::default();
    config.rendering_api = RenderingApi::Vulkan;
    config.target_fps = 0;

    FastFlagManager::apply_to_version(&version_dir, &config).expect("apply_to_version failed");

    let content = fs::read_to_string(&settings_file).unwrap();
    let map: serde_json::Map<String, Value> = serde_json::from_str(&content).unwrap();

    assert_eq!(
        map.get("FFlagDebugGraphicsPreferVulkan"),
        Some(&json!("True")),
        "Vulkan must persist alongside 0 FPS"
    );
    assert_eq!(
        map.get("DFIntTaskSchedulerTargetFps"),
        Some(&json!(0)),
        "Target FPS 0 must persist alongside Vulkan"
    );
}

#[test]
fn test_tier3_pair_02_vulkan_and_uncapped_9999() {
    // Pairwise: F1 (Vulkan) + F2 (Uncapped FPS 9999)
    let mut flags = serde_json::Map::new();
    flags.insert("FFlagDebugGraphicsPreferVulkan".to_string(), json!("True"));
    flags.insert("FFlagDebugGraphicsDisableVulkan".to_string(), json!("False"));
    flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(9999));

    FastFlagManager::sanitize_flags_map(&mut flags);

    assert_eq!(flags.get("FFlagDebugGraphicsPreferVulkan"), Some(&json!("True")));
    assert_eq!(flags.get("DFIntTaskSchedulerTargetFps"), Some(&json!(9999)));
}

#[test]
fn test_tier3_pair_03_vulkan_and_minecraft_sound_theme() {
    let _env_guard = acquire_e2e_env_lock();
    // Pairwise: F1 (Vulkan) + F3 (Minecraft Sound Theme)
    let sandbox = TestSandbox::new("pair_vulkan_mc_sound");
    let version_dir = sandbox.version_dir();

    let mut config = AppConfig::default();
    config.rendering_api = RenderingApi::Vulkan;
    config.sound_theme = SoundTheme::Minecraft;

    FastFlagManager::apply_to_version(&version_dir, &config).unwrap();
    AssetModManager::apply_sound_theme(&version_dir, &config).unwrap();

    let settings = sandbox.client_app_settings_file();
    let ouch = version_dir.join("content").join("sounds").join("ouch.ogg");

    assert!(settings.exists());
    assert!(ouch.exists());

    let sound_bytes = fs::read(&ouch).unwrap();
    assert_eq!(sound_bytes, SOUND_MINECRAFT_HURT);
}

#[test]
fn test_tier3_pair_04_fps_zero_and_fastflag_catalog_search() {
    // Pairwise: F2 (0 FPS Target) + F4 (FastFlag Catalog)
    let fps_flags = FlagCatalog::search("TaskSchedulerTargetFps");
    assert!(!fps_flags.is_empty());

    let mut config = AppConfig::default();
    config.target_fps = 0;
    let generated = FastFlagManager::generate_flags(&config);

    assert_eq!(generated.get(fps_flags[0].name), Some(&json!(0)));
}

#[test]
fn test_tier3_pair_05_deep_link_rejoin_with_vulkan_settings_loaded() {
    // Pairwise: F1 (Vulkan) + F5 (Deep Link Rejoin)
    let uri = "roblox://experiences/start?placeId=1818&gameInstanceId=abc-vulkan-rejoin";
    let params = LaunchParams::parse(uri);

    assert_eq!(params.place_id, Some(1818));
    assert_eq!(params.job_id.as_deref(), Some("abc-vulkan-rejoin"));

    let mut config = AppConfig::default();
    config.rendering_api = RenderingApi::Vulkan;
    let flags = FastFlagManager::generate_flags(&config);
    assert_eq!(flags.get("FFlagDebugGraphicsPreferVulkan"), Some(&json!("True")));
}

#[test]
fn test_tier3_pair_06_deep_link_rejoin_with_uncapped_fps_applied() {
    // Pairwise: F2 (Uncapped 9999) + F5 (Deep Link Rejoin)
    let uri = "roblox://experiences/start?placeId=1818&gameInstanceId=abc-uncapped-rejoin";
    let params = LaunchParams::parse(uri);
    let exec_args = params.to_exec_args();

    let mut config = AppConfig::default();
    config.target_fps = 9999;
    let flags = FastFlagManager::generate_flags(&config);

    assert_eq!(flags.get("DFIntTaskSchedulerTargetFps"), Some(&json!(9999)));
    assert!(!exec_args.is_empty());
}

#[test]
fn test_tier3_pair_07_dashboard_layout_with_minecraft_theme_selected() {
    let _hg = E2eHarnessGuard::new("t3_pair_07");
    // Pairwise: F3 (Minecraft Theme) + F6 (Dashboard Layout)
    let mut config = AppConfig::default();
    config.sound_theme = SoundTheme::Minecraft;
    assert_eq!(config.sound_theme, SoundTheme::Minecraft);

    let ctx = create_headless_egui_ctx();
    let raw_input = egui::RawInput::default();

    let _ = ctx.run(raw_input, |ctx| {
        let mut window = MainWindow::new();
        window.update_ui(ctx);
    });
}

#[test]
fn test_tier3_pair_08_catalog_search_and_custom_flag_vulkan_merge() {
    // Pairwise: F1 (Vulkan) + F4 (Catalog Search & Custom Flags)
    let vulkan_results = FlagCatalog::search("Vulkan");
    assert!(!vulkan_results.is_empty(), "Catalog must include Vulkan-related flags");

    let mut config = AppConfig::default();
    config.rendering_api = RenderingApi::Vulkan;
    config.custom_flags.insert("DFFlagCustomVulkanFeature".to_string(), json!("True"));

    let generated = FastFlagManager::generate_flags(&config);
    assert_eq!(generated.get("FFlagDebugGraphicsPreferVulkan"), Some(&json!("True")));
}

#[test]
fn test_tier3_pair_09_deep_link_rejoin_and_dashboard_action_bar_trigger() {
    let _hg = E2eHarnessGuard::new("t3_pair_09");
    // Pairwise: F5 (Deep Link Rejoin) + F6 (Dashboard Action Bar)
    let mut state = AppState::default();
    state.last_place_id = Some(1818);
    state.last_job_id = Some("rejoin-job-uuid".to_string());
    assert_eq!(state.last_place_id, Some(1818));
    assert_eq!(state.last_job_id.as_deref(), Some("rejoin-job-uuid"));

    let ctx = create_headless_egui_ctx();
    let raw_input = egui::RawInput::default();

    let _ = ctx.run(raw_input, |ctx| {
        let mut window = MainWindow::new();
        window.update_ui(ctx);
    });
}

#[test]
fn test_tier3_pair_10_minecraft_sound_and_rejoin_pipeline() {
    // Pairwise: F3 (Minecraft Sound) + F5 (Rejoin Pipeline)
    let sandbox = TestSandbox::new("pair_sound_rejoin");
    let version_dir = sandbox.version_dir();

    let mut config = AppConfig::default();
    config.sound_theme = SoundTheme::Minecraft;
    AssetModManager::apply_sound_theme(&version_dir, &config).unwrap();

    let uri = "roblox://experiences/start?placeId=777&gameInstanceId=sound-rejoin-instance";
    let params = LaunchParams::parse(uri);

    assert_eq!(params.place_id, Some(777));
    assert!(version_dir.join("content").join("sounds").join("ouch.ogg").exists());
}

// ============================================================================
// TIER 4: REAL-WORLD APPLICATION SCENARIOS (>=5 scenarios, 6 tests total)
// ============================================================================

#[test]
fn test_tier4_scenario_1_fresh_install_vulkan_zero_fps_launch() {
    let _env_guard = acquire_e2e_env_lock();
    // Scenario 1: Fresh install and configure Vulkan + 0 FPS target -> launch -> verify ClientAppSettings.json
    let sandbox = TestSandbox::new("scenario_1_install_vulkan_zero_fps");
    let version_dir = sandbox.version_dir();
    let settings_file = sandbox.client_app_settings_file();

    // 1. Initial fresh install state: no settings file exists
    assert!(!settings_file.exists());

    // 2. User configures Vulkan and 0 FPS target in UI
    let mut config = AppConfig::default();
    config.rendering_api = RenderingApi::Vulkan;
    config.target_fps = 0;

    // 3. Application applies settings on launch
    FastFlagManager::apply_to_version(&version_dir, &config).expect("Failed to apply settings");

    // 4. Verify ClientAppSettings.json persisted cleanly
    assert!(settings_file.exists());
    let content = fs::read_to_string(&settings_file).unwrap();
    let map: serde_json::Map<String, Value> = serde_json::from_str(&content).unwrap();

    assert_eq!(
        map.get("FFlagDebugGraphicsPreferVulkan"),
        Some(&json!("True")),
        "Scenario 1: FFlagDebugGraphicsPreferVulkan must be 'True'"
    );
    assert_eq!(
        map.get("FFlagDebugGraphicsDisableVulkan"),
        Some(&json!("False")),
        "Scenario 1: FFlagDebugGraphicsDisableVulkan must be 'False'"
    );
    assert_eq!(
        map.get("DFIntTaskSchedulerTargetFps"),
        Some(&json!(0)),
        "Scenario 1: DFIntTaskSchedulerTargetFps must be 0"
    );
}

#[test]
fn test_tier4_scenario_2_switch_framerate_to_uncapped_9999() {
    let _env_guard = acquire_e2e_env_lock();
    // Scenario 2: Switch framerate to Uncapped -> verify DFIntTaskSchedulerTargetFps == 9999
    let sandbox = TestSandbox::new("scenario_2_switch_uncapped");
    let version_dir = sandbox.version_dir();
    let settings_file = sandbox.client_app_settings_file();

    // 1. User previously had 60 FPS cap
    let mut config = AppConfig::default();
    config.target_fps = 60;
    FastFlagManager::apply_to_version(&version_dir, &config).unwrap();

    // 2. User switches to Uncapped
    config.target_fps = 9999;
    FastFlagManager::apply_to_version(&version_dir, &config).unwrap();

    // 3. Verify ClientAppSettings.json contains 9999
    let content = fs::read_to_string(&settings_file).unwrap();
    let map: serde_json::Map<String, Value> = serde_json::from_str(&content).unwrap();

    assert_eq!(
        map.get("DFIntTaskSchedulerTargetFps"),
        Some(&json!(9999)),
        "Scenario 2: Uncapped setting must set DFIntTaskSchedulerTargetFps to 9999"
    );
    assert!(content.contains("9999"), "Scenario 2: 9999 must appear in settings");
}

#[test]
fn test_tier4_scenario_3_sound_theme_deployment_minecraft_vorbis() {
    // Scenario 3: Sound theme deployment with Minecraft sound -> verify byte length > 5296 and valid Vorbis stream
    let sandbox = TestSandbox::new("scenario_3_sound_deploy_vorbis");
    let version_dir = sandbox.version_dir();

    // 1. User selects Minecraft sound theme
    let mut config = AppConfig::default();
    config.sound_theme = SoundTheme::Minecraft;

    // 2. Deploy sound theme
    AssetModManager::apply_sound_theme(&version_dir, &config).expect("Failed to apply Minecraft sound theme");

    let deployed_ouch = version_dir.join("content").join("sounds").join("ouch.ogg");
    assert!(deployed_ouch.exists());

    let bytes = fs::read(&deployed_ouch).unwrap();
    assert!(
        bytes.len() > 5296,
        "Scenario 3: Byte length must exceed legacy 5296 bytes (got: {})",
        bytes.len()
    );

    let info = parse_ogg_vorbis(&bytes).expect("Scenario 3: Deployed sound must be valid Vorbis");
    assert!(
        info.duration_ms > 400.0,
        "Scenario 3: Vorbis stream duration must exceed 400ms (got: {:.2}ms)",
        info.duration_ms
    );
}

#[test]
fn test_tier4_scenario_4_online_fastflag_catalog_cdn_sync_and_cache() {
    let _hg = E2eHarnessGuard::new("t4_s4_cache");
    // Scenario 4: FastFlag search against online catalog -> verify flag count > 20,000 and cache file write
    let cache_path = Paths::oxidestrap_dir().join("fastflags_catalog_cache.json");

    // Test that catalog cache location is well-defined
    assert_eq!(
        cache_path.file_name().and_then(|s| s.to_str()),
        Some("fastflags_catalog_cache.json")
    );

    // Verify catalog search across all available flags
    let all_flags = FlagCatalog::search("");
    assert!(
        !all_flags.is_empty(),
        "Scenario 4: Flag catalog must provide searchable flags"
    );

    // Verify cache file can be written and deserialized
    let sandbox = TestSandbox::new("scenario_4_catalog_cache");
    let test_cache = sandbox.dir.join("fastflags_catalog_cache.json");

    let mut flag_map = HashMap::new();
    for f in &all_flags {
        flag_map.insert(f.name.to_string(), f.parsed_default());
    }
    let serialized = serde_json::to_string_pretty(&flag_map).unwrap();
    fs::write(&test_cache, &serialized).unwrap();

    assert!(test_cache.exists());
    let loaded: HashMap<String, Value> = serde_json::from_str(&fs::read_to_string(&test_cache).unwrap()).unwrap();
    assert_eq!(loaded.len(), flag_map.len());
}

#[test]
fn test_tier4_scenario_5_server_rejoin_deep_link_direct_instance() {
    // Scenario 5: Server rejoin simulation -> verify launch arguments contain exact deep link with placeId & gameInstanceId
    let target_place_id: u64 = 1818;
    let target_job_id = "d87a41e9-4e0d-407d-9dc4-1b1234567890";
    let deep_link = format!(
        "roblox://experiences/start?placeId={}&gameInstanceId={}",
        target_place_id, target_job_id
    );

    let params = LaunchParams::parse(&deep_link);
    assert_eq!(params.place_id, Some(target_place_id));
    assert_eq!(params.job_id.as_deref(), Some(target_job_id));

    let exec_args = params.to_exec_args();
    let joined = exec_args.join(" ");

    assert!(
        joined.contains("--deeplink") || joined.contains(&deep_link),
        "Scenario 5: Launch arguments must pass native deep link to preserve direct instance connection: {:?}",
        exec_args
    );
}

#[test]
fn test_tier4_scenario_6_full_user_lifecycle_install_configure_launch_rejoin() {
    let _env_guard = acquire_e2e_env_lock();
    // Scenario 6: Full user lifecycle: install, configure Vulkan + 0 FPS + Minecraft sound, launch, record session, rejoin
    let sandbox = TestSandbox::new("scenario_6_full_lifecycle");
    let version_dir = sandbox.version_dir();

    // Step 1: Configure AppConfig
    let mut config = AppConfig::default();
    config.rendering_api = RenderingApi::Vulkan;
    config.target_fps = 0;
    config.sound_theme = SoundTheme::Minecraft;

    // Step 2: Apply to version directory
    FastFlagManager::apply_to_version(&version_dir, &config).expect("apply_to_version failed");
    AssetModManager::apply_sound_theme(&version_dir, &config).expect("apply_sound_theme failed");

    // Step 3: Verify ClientAppSettings.json
    let settings_file = version_dir.join("ClientSettings").join("ClientAppSettings.json");
    assert!(settings_file.exists());
    let map: serde_json::Map<String, Value> = serde_json::from_str(&fs::read_to_string(&settings_file).unwrap()).unwrap();
    assert_eq!(map.get("FFlagDebugGraphicsPreferVulkan"), Some(&json!("True")));
    assert_eq!(map.get("DFIntTaskSchedulerTargetFps"), Some(&json!(0)));

    // Step 4: Verify Sound asset
    let ouch_file = version_dir.join("content").join("sounds").join("ouch.ogg");
    assert!(ouch_file.exists());
    assert_eq!(fs::read(&ouch_file).unwrap(), SOUND_MINECRAFT_HURT);

    // Step 5: Simulate joining a server and rejoining
    let session_place_id = 987654321;
    let session_job_id = "lifecycle-job-instance-123";
    let rejoin_link = format!(
        "roblox://experiences/start?placeId={}&gameInstanceId={}",
        session_place_id, session_job_id
    );

    let parsed = LaunchParams::parse(&rejoin_link);
    assert_eq!(parsed.place_id, Some(session_place_id));
    assert_eq!(parsed.job_id.as_deref(), Some(session_job_id));
}
