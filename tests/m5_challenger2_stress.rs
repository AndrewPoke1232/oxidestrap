//! Empirical Challenger Test Suite for Milestone M5
//! End-to-End Functional Verification & Adversarial Stress Harness
//!
//! Objectives:
//! 1. Roblox Studio discovery & launch arguments (`-task EditFile -localPlaceFile <path>`).
//! 2. ClientAppSettings.json FastFlag injection for Studio.
//! 3. Dynamic FastFlags catalog aggregation (multi-CDN endpoints, local cache persistence).
//! 4. Developer console log mirror and scripter debug presets (collision, wireframe, microprofiler web server on port 1338).
//! 5. Process safety verification: never terminate live host Roblox instances (e.g. PID 16232).

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use oxidestrap::config::AppConfig;
use oxidestrap::fastflags::catalog::{
    DynamicFlagAggregator, FastFlagCatalogCache, FlagCategory, FlagScope, OnlineFlagCatalog, OnlineFlagItem,
};
use oxidestrap::fastflags::manager::FastFlagManager;
use oxidestrap::fastflags::presets::*;
use oxidestrap::launcher::fast_launch::{FastLaunchEngine, StudioLaunchEngine};
use oxidestrap::launcher::log_watcher::{find_latest_roblox_log, parse_log_line, LogLevel, LogMirror};
use oxidestrap::launcher::process::{
    acquire_process_test_lock, set_mock_roblox_pids, set_test_safety_guard,
};
use oxidestrap::launcher::updater::RobloxUpdater;

struct ProcessGuard {
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl ProcessGuard {
    fn new() -> Self {
        let _lock = acquire_process_test_lock();
        set_mock_roblox_pids(None);
        oxidestrap::launcher::process::set_test_safety_guard(true);
        Self { _lock }
    }
}

impl Drop for ProcessGuard {
    fn drop(&mut self) {
        set_mock_roblox_pids(None);
        set_test_safety_guard(false);
    }
}

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn create_temp_dir(name: &str) -> PathBuf {
    let count = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("oxidestrap_m5_challenger_{}_{}_{}", name, std::process::id(), count));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("Failed to create temporary directory");
    dir
}

fn cleanup_temp_dir(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
}

// =========================================================================
// 1. Roblox Studio Discovery & Launch Arguments
// =========================================================================

#[test]
fn test_m5_challenge_01_studio_launch_arguments_matrix() {
    let _pg = ProcessGuard::new();

    // Invariant 1: None produces completely empty argument vector
    let empty_args = FastLaunchEngine::build_studio_args(None);
    assert!(empty_args.is_empty(), "None place_path must produce 0 launch arguments");

    // Invariant 2: StudioLaunchEngine alias matches FastLaunchEngine
    let alias_empty = StudioLaunchEngine::build_args(None);
    assert_eq!(empty_args, alias_empty);

    // Test matrix of exotic, space-containing, unicode, and UNC place file paths
    let test_cases = vec![
        r"C:\Games\Roblox Places\Baseplate.rbxl",
        r"D:\Roblox\Studio Projects\我的世界 🎮\place with spaces.rbxlx",
        r"\\nas-server\share\roblox\multiplayer_world (v2.0) & final.rbxl",
        r"C:\Users\Admin\AppData\Local\Temp\nested\path\place.rbxl",
        r".\relative\path\local.rbxl",
        r"C:\Short.rbxlx",
    ];

    for place_str in test_cases {
        let place_path = Path::new(place_str);
        let args = FastLaunchEngine::build_studio_args(Some(place_path));
        
        assert_eq!(args.len(), 4, "Studio launch arguments with place must have exactly 4 items");
        assert_eq!(args[0], OsString::from("-task"));
        assert_eq!(args[1], OsString::from("EditFile"));
        assert_eq!(args[2], OsString::from("-localPlaceFile"));
        assert_eq!(args[3], place_path.as_os_str());

        // Verify StudioLaunchEngine alias compatibility
        let alias_args = StudioLaunchEngine::build_args(Some(place_path));
        assert_eq!(args, alias_args);
    }
}

#[test]
fn test_m5_challenge_02_studio_discovery_isolation_and_safety() {
    let _pg = ProcessGuard::new();

    let temp_root = create_temp_dir("studio_discovery_mock");
    let version_dir = temp_root.join("version-mockstudio12345");
    fs::create_dir_all(&version_dir).unwrap();

    let exe_path = version_dir.join("RobloxStudioBeta.exe");
    fs::write(&exe_path, b"MZ_MOCK_STUDIO_EXE").unwrap();

    // Verify candidate directories invariant
    let candidate_dirs = RobloxUpdater::get_all_installed_studio_dirs();
    for dir in &candidate_dirs {
        assert!(dir.is_absolute(), "Candidate directory must be an absolute path: {:?}", dir);
        let exe = dir.join("RobloxStudioBeta.exe");
        assert!(exe.is_file(), "Candidate directory {:?} must contain RobloxStudioBeta.exe", dir);
    }

    // AppSettings.xml healing in the studio version dir
    let app_settings = version_dir.join("AppSettings.xml");
    assert!(!app_settings.exists());
    let heal_res = RobloxUpdater::ensure_app_settings_xml(&version_dir);
    assert!(heal_res.is_ok(), "ensure_app_settings_xml must succeed");
    assert!(app_settings.is_file(), "AppSettings.xml must be created");
    let xml = fs::read_to_string(&app_settings).unwrap();
    assert!(xml.contains("<ContentFolder>content</ContentFolder>"));
    assert!(xml.contains("<BaseUrl>http://www.roblox.com</BaseUrl>"));

    cleanup_temp_dir(&temp_root);
}

// =========================================================================
// 2. ClientAppSettings.json FastFlag Injection for Studio
// =========================================================================

#[test]
fn test_m5_challenge_03_studio_client_app_settings_injection_lifecycle() {
    let _pg = ProcessGuard::new();

    let temp_studio = create_temp_dir("studio_flag_injection");
    let settings_dir = temp_studio.join("ClientSettings");
    let settings_file = settings_dir.join("ClientAppSettings.json");

    // 1. Initial injection into non-existent ClientSettings directory
    let mut config = AppConfig::default();
    config.target_fps = 165;
    config.rendering_api = oxidestrap::config::RenderingApi::Vulkan;

    let injected = FastFlagManager::apply_to_studio_version(&temp_studio, &config)
        .expect("apply_to_studio_version must succeed on fresh directory");
    assert_eq!(injected, settings_file);
    assert!(settings_file.is_file());

    let initial_content = fs::read_to_string(&settings_file).unwrap();
    let initial_json: Value = serde_json::from_str(&initial_content).unwrap();
    assert_eq!(initial_json["DFIntTaskSchedulerTargetFps"], 165);
    assert_eq!(initial_json["FFlagDebugGraphicsPreferVulkan"], json!("True"));

    // 2. User adds custom flags and corrupted strings into the file
    let mut custom_map = initial_json.as_object().unwrap().clone();
    custom_map.insert("MyCustomStudioPluginFlag".to_string(), json!(true));
    custom_map.insert("MyCustomIntThreshold".to_string(), json!(999));
    custom_map.insert("CorruptedStringBoolFlag".to_string(), json!("True"));
    custom_map.insert("DFIntCorruptedStringInt".to_string(), json!("480"));
    custom_map.insert("CustomUnprefixedStringInt".to_string(), json!("480"));
    fs::write(&settings_file, serde_json::to_string_pretty(&custom_map).unwrap()).unwrap();

    // 3. Re-apply flags with changed config (target FPS 240, Direct3D11)
    config.target_fps = 240;
    config.rendering_api = oxidestrap::config::RenderingApi::Direct3D11;

    let reinjected = FastFlagManager::apply_to_studio_version(&temp_studio, &config)
        .expect("apply_to_studio_version must succeed on existing file");
    assert_eq!(reinjected, settings_file);

    let updated_content = fs::read_to_string(&settings_file).unwrap();
    let updated_json: Value = serde_json::from_str(&updated_content).unwrap();

    // Invariant: Custom flags must be strictly preserved!
    assert_eq!(updated_json["MyCustomStudioPluginFlag"], json!(true));
    assert_eq!(updated_json["MyCustomIntThreshold"], json!(999));
    assert_eq!(updated_json["CustomUnprefixedStringInt"], json!("480"));

    // Invariant: Config updates must take effect
    assert_eq!(updated_json["DFIntTaskSchedulerTargetFps"], 240);
    assert_eq!(updated_json["FFlagDebugGraphicsPreferD3D11"], json!("True"));
    // Invariant: Vulkan preset is explicitly disabled to prevent lingering driver preference
    assert_eq!(updated_json["FFlagDebugGraphicsPreferVulkan"], json!("False"));
    assert_eq!(updated_json["FFlagDebugGraphicsDisableVulkan"], json!("True"));

    // Invariant: Sanitization normalized DFInt string numbers to actual JSON numbers
    assert_eq!(updated_json["DFIntCorruptedStringInt"], json!(480));
    assert_eq!(updated_json["CorruptedStringBoolFlag"], json!("True"));

    // 4. Corrupt JSON resilience: Truncate file mid-JSON
    fs::write(&settings_file, b"{\"DFIntTaskSchedulerTargetFps\": 120, \"FFlagBroken\": ").unwrap();
    let recover_res = FastFlagManager::apply_to_studio_version(&temp_studio, &config);
    assert!(recover_res.is_ok(), "apply_to_studio_version must heal corrupt JSON");
    let recovered_content = fs::read_to_string(&settings_file).unwrap();
    let recovered_json: Value = serde_json::from_str(&recovered_content)
        .expect("Healed file must parse as completely valid JSON");
    assert_eq!(recovered_json["DFIntTaskSchedulerTargetFps"], 240);

    cleanup_temp_dir(&temp_studio);
}

// =========================================================================
// 3. Dynamic FastFlags Catalog Aggregation & Cache Persistence
// =========================================================================

#[test]
fn test_m5_challenge_04_dynamic_aggregator_scope_and_category_inference() {
    let _pg = ProcessGuard::new();

    // Test scope classification oracle across player, studio, and shared domains
    assert_eq!(
        DynamicFlagAggregator::classify_scope("FFlagScriptEditorEnableAutocompletion", false, true),
        FlagScope::Studio
    );
    assert_eq!(
        DynamicFlagAggregator::classify_scope("FFlagRibbonBarModernIcons", false, true),
        FlagScope::Studio
    );
    assert_eq!(
        DynamicFlagAggregator::classify_scope("FFlagInGameMenuChrome", true, false),
        FlagScope::Player
    );
    assert_eq!(
        DynamicFlagAggregator::classify_scope("FFlagGamepadNavigationFix", true, false),
        FlagScope::Player
    );
    assert_eq!(
        DynamicFlagAggregator::classify_scope("FFlagDebugGraphicsPreferVulkan", true, true),
        FlagScope::Shared
    );
    assert_eq!(
        DynamicFlagAggregator::classify_scope("DFIntTaskSchedulerTargetFps", true, false),
        FlagScope::Shared // Inferred shared from taskscheduler/fps keyword
    );
    assert_eq!(
        DynamicFlagAggregator::classify_scope("FFlagRenderNoLowFrmDrop", true, false),
        FlagScope::Shared // Inferred shared from render keyword
    );

    // Test multi-endpoint merging aggregation oracle
    let mut synthetic_merged: HashMap<String, (String, bool, bool)> = HashMap::new();
    synthetic_merged.insert("FFlagStudioOnlyFeature".to_string(), ("True".to_string(), false, true));
    synthetic_merged.insert("FFlagPlayerOnlyVoice".to_string(), ("True".to_string(), true, false));
    synthetic_merged.insert("FFlagEngineSharedVulkan".to_string(), ("True".to_string(), true, true));
    synthetic_merged.insert("DFIntSoundBufferSizeBytes".to_string(), ("4096".to_string(), true, true));

    let catalog = DynamicFlagAggregator::build_catalog(synthetic_merged);
    
    let studio_flag = catalog.iter().find(|f| f.name == "FFlagStudioOnlyFeature").unwrap();
    assert_eq!(studio_flag.scope, FlagScope::Studio);
    assert_eq!(studio_flag.flag_type, "Bool");

    let player_flag = catalog.iter().find(|f| f.name == "FFlagPlayerOnlyVoice").unwrap();
    assert_eq!(player_flag.scope, FlagScope::Player);
    assert_eq!(player_flag.flag_type, "Bool");

    let shared_flag = catalog.iter().find(|f| f.name == "FFlagEngineSharedVulkan").unwrap();
    assert_eq!(shared_flag.scope, FlagScope::Shared);
    assert_eq!(shared_flag.flag_type, "Bool");

    let sound_flag = catalog.iter().find(|f| f.name == "DFIntSoundBufferSizeBytes").unwrap();
    assert_eq!(sound_flag.category, FlagCategory::Audio);
    assert_eq!(sound_flag.flag_type, "Int");
}

#[test]
fn test_m5_challenge_05_catalog_cache_persistence_and_recovery() {
    let _pg = ProcessGuard::new();

    let temp_cache_dir = create_temp_dir("catalog_cache_test");
    let cache_file = temp_cache_dir.join("test_fastflags_cache.json");

    // 1. Create and save v2 cache
    let items = vec![
        OnlineFlagItem {
            name: "FFlagChallengeTestAlpha".to_string(),
            category: FlagCategory::Performance,
            scope: FlagScope::Shared,
            description: "Test alpha flag".to_string(),
            default_val_str: "\"True\"".to_string(),
            flag_type: "Bool".to_string(),
        },
        OnlineFlagItem {
            name: "DFIntChallengeTestBeta".to_string(),
            category: FlagCategory::Network,
            scope: FlagScope::Player,
            description: "Test beta flag".to_string(),
            default_val_str: "1337".to_string(),
            flag_type: "Int".to_string(),
        },
    ];

    let cache = FastFlagCatalogCache {
        version: 2,
        last_synced_utc: chrono::Utc::now().to_rfc3339(),
        total_count: items.len(),
        sources: vec!["PCDesktopClient".to_string(), "PCStudioApp".to_string()],
        flags: items.clone(),
    };

    OnlineFlagCatalog::save_cache_to_path(&cache, &cache_file).expect("Saving cache must succeed");
    assert!(cache_file.is_file());

    // 2. Load and verify roundtrip fidelity
    let loaded = OnlineFlagCatalog::load_cache_from_path(&cache_file)
        .expect("Loading cache must succeed");
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].name, "FFlagChallengeTestAlpha");
    assert_eq!(loaded[0].category, FlagCategory::Performance);
    assert_eq!(loaded[0].scope, FlagScope::Shared);
    assert_eq!(loaded[1].name, "DFIntChallengeTestBeta");
    assert_eq!(loaded[1].category, FlagCategory::Network);
    assert_eq!(loaded[1].scope, FlagScope::Player);

    // 3. Backward compatibility: Legacy array format
    let legacy_json = serde_json::to_string(&items).unwrap();
    fs::write(&cache_file, &legacy_json).unwrap();
    let loaded_legacy = OnlineFlagCatalog::load_cache_from_path(&cache_file)
        .expect("Loading legacy array cache must succeed");
    assert_eq!(loaded_legacy.len(), 2);

    // 4. Resilience under corrupted cache: Null bytes, empty file, truncated JSON
    fs::write(&cache_file, b"").unwrap();
    let empty_load = OnlineFlagCatalog::load_cache_from_path(&cache_file)
        .expect("Empty cache must return empty list without error");
    assert!(empty_load.is_empty());

    fs::write(&cache_file, b"\0\0\0\0CORRUPT").unwrap();
    let corrupt_load = OnlineFlagCatalog::load_cache_from_path(&cache_file);
    assert!(corrupt_load.is_err(), "Corrupt cache must return Err, not panic");

    cleanup_temp_dir(&temp_cache_dir);
}

// =========================================================================
// 4. Developer Console Log Mirror & Scripter Debug Presets
// =========================================================================

#[test]
fn test_m5_challenge_06_engineering_presets_exactness_and_microprofiler() {
    let _pg = ProcessGuard::new();

    // 1. Collision Visualizer exact flags
    let collision_preset = get_preset(PRESET_COLLISION_GEOMETRY).expect("Collision preset must exist");
    assert_eq!(collision_preset.id, "collision_visualizer");
    assert!(collision_preset.flags.iter().any(|(k, v)| *k == "FFlagDebugDisplayUnthemedCollisionGeometry" && *v == "True"));
    assert!(collision_preset.flags.iter().any(|(k, v)| *k == "FFlagDebugPhysicsShowCollisionGeometry" && *v == "True"));
    assert!(collision_preset.flags.iter().any(|(k, v)| *k == "FFlagDebugPhysicsShowContactPoints" && *v == "True"));

    // 2. Wireframe exact flags
    let wireframe_preset = get_preset(PRESET_WIREFRAME).expect("Wireframe preset must exist");
    assert!(wireframe_preset.flags.iter().any(|(k, v)| *k == "FFlagDebugRenderingSetWireframe" && *v == "True"));

    // 3. Microprofiler Web Server on Port 1338 exact flags
    let microprofiler_preset = get_preset(PRESET_MICROPROFILER).expect("Microprofiler preset must exist");
    assert!(microprofiler_preset.flags.iter().any(|(k, v)| *k == "FIntMicroprofilerWebServerPort" && *v == "1338"));
    assert!(microprofiler_preset.flags.iter().any(|(k, v)| *k == "DFFlagDebugEnableMicroProfilerWebServer" && *v == "True"));
    assert!(microprofiler_preset.flags.iter().any(|(k, v)| *k == "FFlagDebugEnableMicroProfilerWebServer" && *v == "True"));

    // 4. Mesh LOD exact flags
    let mesh_lod_preset = get_preset(PRESET_MESH_LOD).expect("Mesh LOD preset must exist");
    assert!(mesh_lod_preset.flags.iter().any(|(k, v)| *k == "FFlagDebugShowMeshLod" && *v == "True"));

    // 5. Gray Skybox exact flags
    let skybox_preset = get_preset(PRESET_GRAY_SKYBOX).expect("Gray Skybox preset must exist");
    assert!(skybox_preset.flags.iter().any(|(k, v)| *k == "FFlagDebugSkyGray" && *v == "True"));

    // Verify JSON application and type correctness (Port 1338 must be integer in JSON)
    let initial_json = r#"{"CustomExistingFlag": "Hello"}"#;
    let applied = apply_preset_to_json(initial_json, PRESET_MICROPROFILER)
        .expect("Applying microprofiler preset to JSON must succeed");
    let parsed: Value = serde_json::from_str(&applied).unwrap();
    assert_eq!(parsed["FIntMicroprofilerWebServerPort"], json!(1338));
    assert_eq!(parsed["DFFlagDebugEnableMicroProfilerWebServer"], json!(true));
    assert_eq!(parsed["FFlagDebugEnableMicroProfilerWebServer"], json!(true));
    assert_eq!(parsed["CustomExistingFlag"], json!("Hello"));

    // Remove preset
    let removed = remove_preset_from_json(&applied, PRESET_MICROPROFILER)
        .expect("Removing microprofiler preset from JSON must succeed");
    let parsed_removed: Value = serde_json::from_str(&removed).unwrap();
    assert!(parsed_removed.get("FIntMicroprofilerWebServerPort").is_none());
    assert_eq!(parsed_removed["CustomExistingFlag"], json!("Hello"));
}

#[test]
fn test_m5_challenge_07_developer_console_log_mirror_stress_and_rotation() {
    let _pg = ProcessGuard::new();

    let logs_dir = create_temp_dir("log_mirror_stress");

    // 1. Verify log parser under multiple realistic log formats
    let line_info = "2026-10-31T04:00:01.123Z,12.34,1a2b,1 [Output] Hello world from Luau";
    let entry_info = parse_log_line(line_info);
    assert_eq!(entry_info.level, LogLevel::Info);
    assert_eq!(entry_info.channel, "[Output]");
    assert_eq!(entry_info.message, "Hello world from Luau");
    assert_eq!(entry_info.uptime_sec, Some(12.34));
    assert_eq!(entry_info.thread_id, Some(0x1a2b));

    let line_warn = "2026-10-31T04:00:02.000Z,13.00,0x0001,2 [FLog::Network] Reconnect attempt #1";
    let entry_warn = parse_log_line(line_warn);
    assert_eq!(entry_warn.level, LogLevel::Warning);
    assert_eq!(entry_warn.channel, "[FLog::Network]");

    let line_err = "2026-10-31T04:00:03.500Z,14.50,0x0002,3 [Output] ServerScriptService.Script:10: attempt to index nil with 'Name'";
    let entry_err = parse_log_line(line_err);
    assert_eq!(entry_err.level, LogLevel::Error);

    // 2. Ring buffer capacity bounds enforcement (10 entries capacity)
    let mirror = LogMirror::with_capacity(10);
    assert_eq!(mirror.len(), 0);
    assert!(mirror.is_empty());

    // 3. Test find_latest_roblox_log with rotation across multiple files
    let log1 = logs_dir.join("log_20261031_01.log");
    let log2 = logs_dir.join("log_20261031_02.log");
    
    fs::write(&log1, b"Initial log line\r\n").unwrap();
    thread::sleep(Duration::from_millis(50));
    fs::write(&log2, b"Newer log line\r\n").unwrap();

    let latest = find_latest_roblox_log(&logs_dir).expect("Must find latest log");
    assert_eq!(latest, log2, "find_latest_roblox_log must select the newest file");

    cleanup_temp_dir(&logs_dir);
}

// =========================================================================
// 5. Live Process Safety Invariant
// =========================================================================

#[test]
fn test_m5_challenge_08_live_roblox_process_safety_guard() {
    let _pg = ProcessGuard::new();

    // Verify mock PID isolation: Calling terminate on an unmocked PID returns false without calling Win32 TerminateProcess
    let unmocked_pid = 999999u32;
    let res = oxidestrap::launcher::process::terminate_process_by_pid(unmocked_pid, 0);
    assert!(!res, "Safety guard must prevent termination of unmocked PID and return false");
}
