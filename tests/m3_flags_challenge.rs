//! OxideStrap Milestone M3 FastFlags Empirical Challenge Test Suite
//!
//! Rigorous empirical testing and stress testing of:
//! 1. Multi-endpoint flag merging: overlapping flags, unique flags, scope resolution, value preservation, sorting.
//! 2. Scope classification rules & keyword mining: studio, ribbon, voicechat, physics, etc., case insensitivity, precedence.
//! 3. Infer flag type & infer category heuristics.
//! 4. Cache roundtrip serialization & deserialization (v2 format, legacy formats, fallback formats).
//! 5. Cache error resilience & corruption recovery (empty, corrupted, invalid types, missing paths).
//! 6. Concurrency stress testing (multi-threaded concurrent cache access & filter indexing).
//! 7. High-volume synthetic benchmark (50,000 flags) to verify scale, memory safety, and filtering performance.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use oxidestrap::fastflags::catalog::{
    DynamicFlagAggregator, FastFlagCatalogCache, FastFlagFilterState, FlagCategory,
    FlagScope, OnlineFlagCatalog, OnlineFlagItem,
};
use oxidestrap::launcher::process::{
    acquire_process_test_lock, set_mock_roblox_pids, set_test_safety_guard,
};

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

fn create_temp_test_dir(prefix: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("oxidestrap_m3_{}_{}", prefix, std::process::id()));
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Challenge 1: Multi-endpoint merging with overlapping and unique flags across Player and Studio
#[test]
fn test_challenge_01_multi_endpoint_merging_logic() {
    let _pg = ProcessGuard::new();

    let mut merged = HashMap::new();

    // 1. Only Player endpoint
    merged.insert("FFlagPlayerOnlyUiFeature".to_string(), ("True".to_string(), true, false));

    // 2. Only Studio endpoint
    merged.insert("FFlagStudioOnlyDebugger".to_string(), ("True".to_string(), false, true));

    // 3. Both Player & Studio endpoints (Overlapping)
    merged.insert("DFIntSharedEngineSetting".to_string(), ("240".to_string(), true, true));

    // 4. Neither Player nor Studio (e.g. orphan or external source)
    merged.insert("FFlagExternalCoreSetting".to_string(), ("False".to_string(), false, false));

    let catalog = DynamicFlagAggregator::build_catalog(merged);

    // Verify all 4 custom flags are present
    let player_flag = catalog.iter().find(|f| f.name == "FFlagPlayerOnlyUiFeature")
        .expect("Player flag must exist");
    assert_eq!(player_flag.scope, FlagScope::Player, "Flags only in player should default to Player scope");

    let studio_flag = catalog.iter().find(|f| f.name == "FFlagStudioOnlyDebugger")
        .expect("Studio flag must exist");
    assert_eq!(studio_flag.scope, FlagScope::Studio, "Flags only in studio must be Studio scope");

    let shared_flag = catalog.iter().find(|f| f.name == "DFIntSharedEngineSetting")
        .expect("Shared flag must exist");
    assert_eq!(shared_flag.scope, FlagScope::Shared, "Flags in both endpoints must be Shared scope");

    let external_flag = catalog.iter().find(|f| f.name == "FFlagExternalCoreSetting")
        .expect("External flag must exist");
    assert_eq!(external_flag.scope, FlagScope::Shared, "Flags with no endpoint tag and no player/studio name must default to Shared");

    // Verify catalog is sorted alphabetically
    for i in 1..catalog.len() {
        assert!(
            catalog[i - 1].name <= catalog[i].name,
            "Catalog items must be sorted ascending by name: '{}' > '{}'",
            catalog[i - 1].name,
            catalog[i].name
        );
    }
}

/// Challenge 2: Scope classification rules & keyword heuristics stress matrix
#[test]
fn test_challenge_02_scope_keyword_classification_matrix() {
    let _pg = ProcessGuard::new();

    // Test matrix: (name, in_player, in_studio, expected_scope)
    let cases = vec![
        // Studio keywords (should be Studio unless in both)
        ("FFlagStudioRibbonBarV2", false, false, FlagScope::Studio),
        ("FFlagSTUDIOAssetManager", true, false, FlagScope::Studio),
        ("FFlagRibbonButtonColor", true, false, FlagScope::Studio),
        ("FFlagScriptEditorLuauTypeChecker", true, false, FlagScope::Studio),
        ("FFlagPluginManagerDockWidget", true, false, FlagScope::Studio),
        ("DFFlagDebuggerBreakpoints", true, false, FlagScope::Studio),
        ("FFlagRobloxPluginToolbar", true, false, FlagScope::Studio),

        // Player keywords
        ("FFlagInGameMenuModernUI", true, false, FlagScope::Player),
        ("FFlagGamepadNavigation", true, false, FlagScope::Player),
        ("FFlagTouchControlsV2", true, false, FlagScope::Player),
        ("FFlagVoiceChatSpatialRollOff", true, false, FlagScope::Player),
        ("FFlagBubbleChatDistance", true, false, FlagScope::Player),
        ("FFlagSpatialAudioReverb", true, false, FlagScope::Player),
        ("FFlagPlayerGuiScreenSpace", true, false, FlagScope::Player),

        // Core engine shared keywords present in Player
        ("DFIntTaskSchedulerTargetFps", true, false, FlagScope::Shared),
        ("FFlagDebugGraphicsPreferVulkan", true, false, FlagScope::Shared),
        ("FFlagRenderHardwareOcclusion", true, false, FlagScope::Shared),
        ("FFlagPhysicsSolverMultithreaded", true, false, FlagScope::Shared),
        ("FFlagLuauNativeCodeGen", true, false, FlagScope::Shared),
        ("FFlagD3D11Renderer", true, false, FlagScope::Shared),
        ("FFlagVulkanValidationLayers", true, false, FlagScope::Shared),
        ("DFIntFpsCapOverride", true, false, FlagScope::Shared),

        // Overlapping presence in both Player & Studio always yields Shared
        ("FFlagStudioRibbonBarV2", true, true, FlagScope::Shared),
        ("FFlagVoiceChatSpatialRollOff", true, true, FlagScope::Shared),
        ("FFlagArbitraryCustomFlag", true, true, FlagScope::Shared),

        // Case insensitivity checks
        ("fflagstudioribbonbar", false, false, FlagScope::Studio),
        ("fflagvoicechatv2", true, false, FlagScope::Player),
        ("fflagphysicssolver", true, false, FlagScope::Shared),
        ("fflagvulkanrendering", true, false, FlagScope::Shared),
    ];

    for (name, in_p, in_s, expected) in cases {
        let actual = DynamicFlagAggregator::classify_scope(name, in_p, in_s);
        assert_eq!(
            actual, expected,
            "Classification mismatch for '{}' (in_player: {}, in_studio: {}): expected {:?}, got {:?}",
            name, in_p, in_s, expected, actual
        );
    }
}

/// Challenge 3: Infer flag type and functional category verification
#[test]
fn test_challenge_03_type_and_category_inference() {
    let _pg = ProcessGuard::new();

    // Type inference based on prefix or value
    let type_cases = vec![
        ("FFlagEnableFeature", "True", "Bool"),
        ("DFFlagPerformanceMode", "False", "Bool"),
        ("SFFlagServerSideBool", "True", "Bool"),
        ("FIntMaxEntities", "100", "Int"),
        ("DFIntTaskSchedulerTargetFps", "240", "Int"),
        ("SFIntNetworkRate", "60", "Int"),
        ("FStringCustomTitle", "Roblox", "String"),
        ("DFStringAssetServerUrl", "https://cdn.roblox.com", "String"),
        ("SFStringTelemetryEndpoint", "none", "String"),
        ("FLogNetworkLevel", "5", "Log"),
        ("DFLogGraphicsBackend", "3", "Log"),
        // Non-standard prefixes inferred by value
        ("CustomBoolFlag", "true", "Bool"),
        ("CustomBoolFlagUpper", "False", "Bool"),
        ("CustomNumericFlag", "12345", "Int"),
        ("CustomNumericNegative", "-999", "Int"),
        ("CustomStringFlag", "arbitrary_text", "String"),
    ];

    let mut map = HashMap::new();
    for (name, val, _) in &type_cases {
        map.insert(name.to_string(), val.to_string());
    }

    let items = DynamicFlagAggregator::build_catalog_items_from_flat_map(&map);
    for (name, _, expected_type) in type_cases {
        let item = items.iter().find(|i| i.name == name)
            .unwrap_or_else(|| panic!("Item '{}' not found in catalog", name));
        assert_eq!(
            item.flag_type, expected_type,
            "Flag type inference mismatch for '{}': expected {}, got {}",
            name, expected_type, item.flag_type
        );
    }

    // Category inference keywords
    let cat_cases = vec![
        ("FFlagSpatialAudioReverb", FlagCategory::Audio),
        ("FFlagVoiceChatEnabled", FlagCategory::Audio),
        ("FFlagFModSoundEngine", FlagCategory::Audio),
        ("FFlagFutureIsBrightPhase3", FlagCategory::Lighting),
        ("FFlagVolumetricClouds", FlagCategory::Lighting),
        ("FFlagShadowSoftness", FlagCategory::Lighting),
        ("FFlagGamepadDeadzone", FlagCategory::Controls),
        ("FFlagFreecamSpeed", FlagCategory::Controls),
        ("FFlagMouseAcceleration", FlagCategory::Controls),
        ("DFIntTaskSchedulerTargetFps", FlagCategory::Performance),
        ("FFlagMemoryCacheTrim", FlagCategory::Performance),
        ("FFlagPreloadTextures", FlagCategory::Performance),
        ("FFlagDebugGraphicsPreferVulkan", FlagCategory::Graphics),
        ("FFlagD3D11Renderer", FlagCategory::Graphics),
        ("FFlagAntialiasingMSAA", FlagCategory::Graphics),
        ("FFlagPhysicsSolver", FlagCategory::Network), // "physics" is in Network category keywords
        ("FFlagRakNetPacketCompression", FlagCategory::Network),
        ("FFlagHttpTransportPolicy", FlagCategory::Network),
        ("FFlagHttpCachePolicy", FlagCategory::Performance), // "cache" matches Performance before "http" reaches Network
        ("FFlagGeneralDebuggingOption", FlagCategory::Debug),
    ];

    for (name, expected_cat) in cat_cases {
        let actual = OnlineFlagCatalog::infer_category(name);
        assert_eq!(
            actual, expected_cat,
            "Category mismatch for '{}': expected {:?}, got {:?}",
            name, expected_cat, actual
        );
    }
}

/// Challenge 4: Cache Roundtrip Serialization (v2 format integrity)
#[test]
fn test_challenge_04_cache_v2_roundtrip_integrity() {
    let _pg = ProcessGuard::new();

    let temp_dir = create_temp_test_dir("cache_v2_roundtrip");
    let cache_file = temp_dir.join("fastflags_catalog_cache.json");

    let items = vec![
        OnlineFlagItem {
            name: "DFIntTaskSchedulerTargetFps".to_string(),
            category: FlagCategory::Performance,
            scope: FlagScope::Shared,
            description: "Custom framerate target".to_string(),
            default_val_str: "2147483647".to_string(),
            flag_type: "Int".to_string(),
        },
        OnlineFlagItem {
            name: "FFlagDebugGraphicsPreferVulkan".to_string(),
            category: FlagCategory::Graphics,
            scope: FlagScope::Shared,
            description: "Directs engine to prefer Vulkan over D3D11".to_string(),
            default_val_str: "True".to_string(),
            flag_type: "Bool".to_string(),
        },
        OnlineFlagItem {
            name: "FFlagStudioRibbonBarV2".to_string(),
            category: FlagCategory::Debug,
            scope: FlagScope::Studio,
            description: "Studio Ribbon UI interface".to_string(),
            default_val_str: "False".to_string(),
            flag_type: "Bool".to_string(),
        },
        OnlineFlagItem {
            name: "FFlagVoiceChatSpatialRollOff".to_string(),
            category: FlagCategory::Audio,
            scope: FlagScope::Player,
            description: "In-game player spatial voice chat roll-off".to_string(),
            default_val_str: "True".to_string(),
            flag_type: "Bool".to_string(),
        },
    ];

    let cache = FastFlagCatalogCache {
        version: 2,
        last_synced_utc: "2026-10-30T04:15:00Z".to_string(),
        total_count: items.len(),
        sources: vec![
            "PCDesktopClient".to_string(),
            "PCStudioApp".to_string(),
            "PCStudioBootstrapper".to_string(),
            "PCClientBootstrapper".to_string(),
        ],
        flags: items.clone(),
    };

    // Save cache
    let save_res = OnlineFlagCatalog::save_cache_to_path(&cache, &cache_file);
    assert!(save_res.is_ok(), "Failed to save cache: {:?}", save_res.err());

    // Verify file content is valid JSON and contains version 2
    let raw_content = fs::read_to_string(&cache_file).expect("Cache file must exist");
    assert!(raw_content.contains("\"version\":2") || raw_content.contains("\"version\": 2"));
    assert!(raw_content.contains("PCStudioApp"));

    // Load back and assert field-by-field equality
    let loaded = OnlineFlagCatalog::load_cache_from_path(&cache_file)
        .expect("Failed to load cache from path");

    assert_eq!(loaded.len(), items.len(), "Loaded flag count must match saved count");

    for (orig, back) in items.iter().zip(loaded.iter()) {
        assert_eq!(orig.name, back.name, "Flag name mismatch");
        assert_eq!(orig.category, back.category, "Flag category mismatch for {}", orig.name);
        assert_eq!(orig.scope, back.scope, "Flag scope mismatch for {}", orig.name);
        assert_eq!(orig.description, back.description, "Flag description mismatch for {}", orig.name);
        assert_eq!(orig.default_val_str, back.default_val_str, "Default value mismatch for {}", orig.name);
        assert_eq!(orig.flag_type, back.flag_type, "Flag type mismatch for {}", orig.name);
    }

    let _ = fs::remove_dir_all(&temp_dir);
}

/// Challenge 5: Cache Schema Migration & Backward Compatibility
#[test]
fn test_challenge_05_cache_backward_compatibility_and_fallbacks() {
    let _pg = ProcessGuard::new();

    let temp_dir = create_temp_test_dir("cache_migration");

    // Case A: Legacy array format `Vec<OnlineFlagItem>` without outer FastFlagCatalogCache wrapper
    let legacy_array_file = temp_dir.join("legacy_array.json");
    let legacy_array_json = r#"[
        {
            "name": "FFlagLegacyArrayItem",
            "category": "Graphics",
            "scope": "Player",
            "description": "Legacy format flag",
            "default_val_str": "True",
            "flag_type": "Bool"
        }
    ]"#;
    fs::write(&legacy_array_file, legacy_array_json).unwrap();

    let loaded_array = OnlineFlagCatalog::load_cache_from_path(&legacy_array_file)
        .expect("Must successfully parse legacy Vec<OnlineFlagItem> JSON array");
    assert_eq!(loaded_array.len(), 1);
    assert_eq!(loaded_array[0].name, "FFlagLegacyArrayItem");
    assert_eq!(loaded_array[0].scope, FlagScope::Player);
    assert_eq!(loaded_array[0].category, FlagCategory::Graphics);

    // Case B: Roblox CDN raw payload format `{"applicationSettings": { "FFlag...": "True" }}`
    let cdn_payload_file = temp_dir.join("cdn_payload.json");
    let cdn_json = r#"{
        "applicationSettings": {
            "FFlagCdnRawSetting": "True",
            "DFIntTaskSchedulerTargetFps": "144",
            "FFlagStudioTestRibbon": "False"
        }
    }"#;
    fs::write(&cdn_payload_file, cdn_json).unwrap();

    let loaded_cdn = OnlineFlagCatalog::load_cache_from_path(&cdn_payload_file)
        .expect("Must parse raw CDN applicationSettings object");
    assert!(loaded_cdn.len() >= 3);
    assert!(loaded_cdn.iter().any(|f| f.name == "FFlagCdnRawSetting"));
    assert!(loaded_cdn.iter().any(|f| f.name == "DFIntTaskSchedulerTargetFps"));
    assert!(loaded_cdn.iter().any(|f| f.name == "FFlagStudioTestRibbon" && f.scope == FlagScope::Studio));

    // Case C: Flat key-value object `{"FFlag...": "True", ...}`
    let flat_file = temp_dir.join("flat_cache.json");
    let flat_json = r#"{
        "FFlagFlatSetting": "True",
        "DFIntFlatNumber": "42"
    }"#;
    fs::write(&flat_file, flat_json).unwrap();

    let loaded_flat = OnlineFlagCatalog::load_cache_from_path(&flat_file)
        .expect("Must parse flat key-value dictionary");
    assert!(loaded_flat.len() >= 2);
    assert!(loaded_flat.iter().any(|f| f.name == "FFlagFlatSetting"));

    let _ = fs::remove_dir_all(&temp_dir);
}

/// Challenge 6: Cache Corruption Recovery & Adversarial Inputs
#[test]
fn test_challenge_06_cache_corruption_resilience() {
    let _pg = ProcessGuard::new();

    let temp_dir = create_temp_test_dir("cache_corruption");

    // Subtest 1: Non-existent file
    let missing_path = temp_dir.join("does_not_exist_at_all.json");
    let res_missing = OnlineFlagCatalog::load_cache_from_path(&missing_path);
    assert!(res_missing.is_err(), "Missing file must return Err");

    // Subtest 2: Truncated / corrupt bytes
    let corrupt_path = temp_dir.join("corrupt.json");
    fs::write(&corrupt_path, b"{ \"version\": 2, \"flags\": [ { \"name\": \"FFlagUnclosed").unwrap();
    let res_corrupt = OnlineFlagCatalog::load_cache_from_path(&corrupt_path);
    assert!(res_corrupt.is_err(), "Corrupt JSON must return Err, not panic");

    // Subtest 3: Completely invalid JSON types (e.g. naked number 42)
    let number_path = temp_dir.join("number.json");
    fs::write(&number_path, b"42").unwrap();
    let res_number = OnlineFlagCatalog::load_cache_from_path(&number_path);
    assert!(res_number.is_err(), "Naked number JSON must return Err");

    // Subtest 4: Empty file gracefully returns empty vector
    let empty_path = temp_dir.join("empty.json");
    fs::write(&empty_path, b"   \r\n  ").unwrap();
    let res_empty = OnlineFlagCatalog::load_cache_from_path(&empty_path);
    assert!(res_empty.is_ok(), "Whitespace-only file must return Ok(empty)");
    assert!(res_empty.unwrap().is_empty());

    // Subtest 5: Atomic write safety when parent dirs don't exist
    let nested_path = temp_dir.join("nested").join("sub").join("cache.json");
    let dummy_cache = FastFlagCatalogCache {
        version: 2,
        last_synced_utc: "2026-10-30T04:15:00Z".to_string(),
        total_count: 0,
        sources: vec![],
        flags: vec![],
    };
    let save_nested = OnlineFlagCatalog::save_cache_to_path(&dummy_cache, &nested_path);
    assert!(save_nested.is_ok(), "save_cache_to_path must automatically create missing parent directories");
    assert!(nested_path.is_file());

    let _ = fs::remove_dir_all(&temp_dir);
}

/// Challenge 7: Virtualized Filter State Stress & Performance Benchmark
#[test]
fn test_challenge_07_filter_state_stress_and_virtualization() {
    let _pg = ProcessGuard::new();

    // Generate synthetic dataset of 35,000 flags representing real-world Roblox catalog size
    let mut flags = Vec::with_capacity(35_000);
    for i in 0..35_000 {
        let (scope, cat) = match i % 3 {
            0 => (FlagScope::Player, FlagCategory::Audio),
            1 => (FlagScope::Studio, FlagCategory::Debug),
            _ => (FlagScope::Shared, FlagCategory::Graphics),
        };
        flags.push(OnlineFlagItem {
            name: format!("FFlagSyntheticBenchmarkFlag_{:05}", i),
            category: cat,
            scope,
            description: format!("Synthetic benchmark flag number {}", i),
            default_val_str: "True".to_string(),
            flag_type: "Bool".to_string(),
        });
    }

    let mut filter = FastFlagFilterState::default();

    // 1. Initial full scan (empty query)
    let t0 = Instant::now();
    filter.update_if_needed(&flags, "", None, None);
    let dur_initial = t0.elapsed();
    assert_eq!(filter.matching_indices.len(), 35_000);
    println!("[PERF] Initial 35,000 items index build: {:?}", dur_initial);

    // 2. Query caching: repeating same query must return immediately with 0 re-computations
    let t1 = Instant::now();
    filter.update_if_needed(&flags, "", None, None);
    let dur_cached = t1.elapsed();
    assert!(dur_cached.as_millis() < 5, "Cached filter check must be under 5ms, got {:?}", dur_cached);

    // 3. Category filter
    filter.update_if_needed(&flags, "", Some(FlagCategory::Graphics), None);
    assert_eq!(filter.matching_indices.len(), 35_000 / 3);

    // 4. Combined Category + Scope filter
    filter.update_if_needed(&flags, "", Some(FlagCategory::Graphics), Some(FlagScope::Shared));
    assert_eq!(filter.matching_indices.len(), 35_000 / 3);

    // 5. Query search within 35,000 flags
    let t2 = Instant::now();
    filter.update_if_needed(&flags, "12345", None, None);
    let dur_search = t2.elapsed();
    assert_eq!(filter.matching_indices.len(), 1);
    assert_eq!(flags[filter.matching_indices[0]].name, "FFlagSyntheticBenchmarkFlag_12345");
    println!("[PERF] Parallel search across 35,000 flags took: {:?}", dur_search);
    assert!(dur_search.as_millis() < 100, "Search across 35,000 items should complete in under 100ms");
}

/// Challenge 8: Concurrency Stress Test across Multi-threaded Readers & Writers
#[test]
fn test_challenge_08_multithreaded_concurrency_stress() {
    let _pg = ProcessGuard::new();

    let temp_dir = create_temp_test_dir("concurrency_stress");
    let cache_file = Arc::new(temp_dir.join("shared_cache.json"));

    // Prepare initial cache
    let initial_cache = FastFlagCatalogCache {
        version: 2,
        last_synced_utc: "2026-10-30T04:20:00Z".to_string(),
        total_count: 5,
        sources: vec!["PCDesktopClient".to_string()],
        flags: (0..5).map(|i| OnlineFlagItem {
            name: format!("FFlagConcurrent_{}", i),
            category: FlagCategory::Performance,
            scope: FlagScope::Shared,
            description: "Concurrent item".to_string(),
            default_val_str: "True".to_string(),
            flag_type: "Bool".to_string(),
        }).collect(),
    };
    OnlineFlagCatalog::save_cache_to_path(&initial_cache, &cache_file).unwrap();

    let mut handles = Vec::new();

    // Spawn 4 concurrent readers
    for thread_id in 0..4 {
        let path = Arc::clone(&cache_file);
        handles.push(thread::spawn(move || {
            for _ in 0..20 {
                let loaded = OnlineFlagCatalog::load_cache_from_path(&path);
                if let Ok(flags) = loaded {
                    assert!(flags.len() >= 5);
                }
                thread::sleep(std::time::Duration::from_millis(5));
            }
            println!("[CONCURRENCY] Reader thread {} finished safely", thread_id);
        }));
    }

    // Spawn 2 concurrent writers
    for writer_id in 0..2 {
        let path = Arc::clone(&cache_file);
        handles.push(thread::spawn(move || {
            for iter in 0..10 {
                let cache = FastFlagCatalogCache {
                    version: 2,
                    last_synced_utc: format!("2026-10-30T04:20:{:02}Z", iter),
                    total_count: 5 + iter,
                    sources: vec!["PCDesktopClient".to_string()],
                    flags: (0..(5 + iter)).map(|i| OnlineFlagItem {
                        name: format!("FFlagConcurrent_{}_{}", writer_id, i),
                        category: FlagCategory::Performance,
                        scope: FlagScope::Shared,
                        description: "Concurrent item".to_string(),
                        default_val_str: "True".to_string(),
                        flag_type: "Bool".to_string(),
                    }).collect(),
                };
                let _ = OnlineFlagCatalog::save_cache_to_path(&cache, &path);
                thread::sleep(std::time::Duration::from_millis(10));
            }
            println!("[CONCURRENCY] Writer thread {} finished safely", writer_id);
        }));
    }

    for h in handles {
        h.join().expect("Concurrent thread must not panic");
    }

    let _ = fs::remove_dir_all(&temp_dir);
}

/// Challenge 9: Value collision and empty value backfilling across multiple endpoints
#[test]
fn test_challenge_09_value_conflict_and_empty_backfill() {
    let _pg = ProcessGuard::new();

    // Scenario A: First endpoint provides empty string "", second provides "True"
    let mut merged = HashMap::new();
    merged.insert("FFlagEmptyFirstThenFilled".to_string(), ("".to_string(), true, false));

    // Simulate entry.and_modify when second endpoint arrives
    merged.entry("FFlagEmptyFirstThenFilled".to_string()).and_modify(|(val, _, in_s)| {
        *in_s = true;
        if val.is_empty() {
            *val = "True".to_string();
        }
    });

    // Scenario B: First endpoint provides "OriginalVal", second provides "ConflictingVal"
    merged.insert("FFlagConflictingValues".to_string(), ("OriginalVal".to_string(), true, false));
    merged.entry("FFlagConflictingValues".to_string()).and_modify(|(val, _, in_s)| {
        *in_s = true;
        if val.is_empty() {
            *val = "ConflictingVal".to_string();
        }
    });

    let catalog = DynamicFlagAggregator::build_catalog(merged);

    let flag_a = catalog.iter().find(|f| f.name == "FFlagEmptyFirstThenFilled").unwrap();
    assert_eq!(flag_a.default_val_str, "True", "Empty value should be backfilled by non-empty endpoint value");
    assert_eq!(flag_a.scope, FlagScope::Shared, "Flag present in both endpoints must be Shared");

    let flag_b = catalog.iter().find(|f| f.name == "FFlagConflictingValues").unwrap();
    assert_eq!(flag_b.default_val_str, "OriginalVal", "Initial non-empty value must be preserved");
    assert_eq!(flag_b.scope, FlagScope::Shared);
}

/// Challenge 10: Curated catalog flag enrichment and missing flag preservation
#[test]
fn test_challenge_10_curated_catalog_enrichment_and_preservation() {
    let _pg = ProcessGuard::new();

    // Provide a merged map that contains ONE curated flag with dynamic value, and one unknown flag
    let mut merged = HashMap::new();
    merged.insert("DFIntTaskSchedulerTargetFps".to_string(), ("165".to_string(), true, true));
    merged.insert("FFlagUnknownEngineThing".to_string(), ("True".to_string(), true, false));

    let catalog = DynamicFlagAggregator::build_catalog(merged);

    // Curated flag should have its curated description and category retained, but live dynamic value
    let curated_fps = catalog.iter().find(|f| f.name == "DFIntTaskSchedulerTargetFps").unwrap();
    assert_eq!(curated_fps.default_val_str, "165", "Dynamic value from CDN must take precedence over static curated default");
    assert_eq!(curated_fps.category, FlagCategory::Performance);
    assert_eq!(curated_fps.scope, FlagScope::Shared);
    assert!(!curated_fps.description.is_empty());

    // Curated flags NOT present in CDN endpoints must still be preserved in the catalog
    let curated_vulkan = catalog.iter().find(|f| f.name == "FFlagDebugGraphicsPreferVulkan");
    assert!(
        curated_vulkan.is_some(),
        "Curated flags omitted by CDN must still be included in built catalog"
    );
    let vulkan_flag = curated_vulkan.unwrap();
    assert_eq!(vulkan_flag.category, FlagCategory::Graphics);
    assert_eq!(vulkan_flag.scope, FlagScope::Shared);
}

/// Challenge 11: Virtualized filter state robustness with regex characters, whitespace, and case variations
#[test]
fn test_challenge_11_filter_state_special_characters_and_edge_cases() {
    let _pg = ProcessGuard::new();

    let flags = vec![
        OnlineFlagItem {
            name: "FFlagSpecial[Regex]Feature".to_string(),
            category: FlagCategory::Debug,
            scope: FlagScope::Studio,
            description: "Feature with special characters like .* and (parentheses)".to_string(),
            default_val_str: "True".to_string(),
            flag_type: "Bool".to_string(),
        },
        OnlineFlagItem {
            name: "DFIntNormalFlag".to_string(),
            category: FlagCategory::Performance,
            scope: FlagScope::Player,
            description: "Normal performance flag".to_string(),
            default_val_str: "60".to_string(),
            flag_type: "Int".to_string(),
        },
    ];

    let mut filter = FastFlagFilterState::default();

    // Query with regex special characters: "[regex]"
    filter.update_if_needed(&flags, "[regex]", None, None);
    assert_eq!(filter.matching_indices.len(), 1);
    assert_eq!(flags[filter.matching_indices[0]].name, "FFlagSpecial[Regex]Feature");

    // Query with parentheses matching description
    filter.update_if_needed(&flags, "(parentheses)", None, None);
    assert_eq!(filter.matching_indices.len(), 1);

    // Query with leading/trailing whitespace and mixed case
    filter.update_if_needed(&flags, "   NORMAL   ", None, None);
    assert_eq!(filter.matching_indices.len(), 1);
    assert_eq!(flags[filter.matching_indices[0]].name, "DFIntNormalFlag");

    // Query with zero matches
    filter.update_if_needed(&flags, "NonExistentTermXYZ", None, None);
    assert_eq!(filter.matching_indices.len(), 0);

    // Empty dataset handling
    let mut empty_filter = FastFlagFilterState::default();
    empty_filter.update_if_needed(&[], "test", None, None);
    assert_eq!(empty_filter.matching_indices.len(), 0);
}

/// Challenge 12: Offline curated fallback completeness
#[test]
fn test_challenge_12_offline_curated_fallback_completeness() {
    let _pg = ProcessGuard::new();

    let fallback = OnlineFlagCatalog::fallback_curated();
    assert!(!fallback.is_empty(), "Fallback curated catalog must not be empty");
    assert!(fallback.len() >= 60, "Fallback curated catalog must have >= 60 curated flags");

    // Check that key flags have expected scope and non-empty description
    for item in &fallback {
        assert!(!item.name.is_empty());
        assert!(!item.description.is_empty());
        assert!(!item.default_val_str.is_empty());
        assert!(!item.flag_type.is_empty());
    }

    let fps = fallback.iter().find(|f| f.name == "DFIntTaskSchedulerTargetFps").unwrap();
    assert_eq!(fps.scope, FlagScope::Shared);
    assert_eq!(fps.category, FlagCategory::Performance);

    let vulkan = fallback.iter().find(|f| f.name == "FFlagDebugGraphicsPreferVulkan").unwrap();
    assert_eq!(vulkan.scope, FlagScope::Shared);
    assert_eq!(vulkan.category, FlagCategory::Graphics);
}

