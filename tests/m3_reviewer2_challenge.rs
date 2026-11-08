//! Milestone M3 Reviewer 2 Independent Adversarial Challenge Harness
//! Focus Areas:
//! 1. Network Failure Recovery (HTTP 400, offline endpoints, partial failures)
//! 2. Legacy Cache Backward Compatibility (v2, v1 arrays, applicationSettings, flat dicts, typed values, empty/corrupt files)
//! 3. Thread-Safety & UI Read Guard (concurrency stress, lock poisoning, bounds safety)

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

use serde_json::json;

use oxidestrap::fastflags::catalog::{
    DynamicFlagAggregator, FastFlagCatalogCache, FastFlagFilterState, FlagCategory, FlagScope,
    OnlineFlagCatalog, OnlineFlagItem,
};

fn create_temp_dir(prefix: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("oxidestrap_m3_rev2_{}_{}_{}", prefix, std::process::id(), id));
    let _ = fs::create_dir_all(&p);
    p
}

fn cleanup_temp_dir(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
}

// =========================================================================
// Category 1: Network Failure Recovery
// =========================================================================

#[test]
fn test_adversarial_network_400_and_invalid_endpoints() {
    // 1. Verify fetch_endpoint handles HTTP 400 Bad Request cleanly without panic
    let result_400 = DynamicFlagAggregator::fetch_endpoint(
        "https://clientsettingscdn.roblox.com/v1/settings/application?applicationName=WindowsStudio",
    );
    // Roblox CDN returns HTTP 400 for WindowsStudio
    assert!(result_400.is_err(), "WindowsStudio endpoint must return Err on 400");
    let err_msg = result_400.unwrap_err();
    assert!(err_msg.contains("CDN HTTP request failed"), "Error message should describe HTTP failure: {}", err_msg);

    // 2. Verify fetch_endpoint handles unreachable / offline domain cleanly
    let result_offline = DynamicFlagAggregator::fetch_endpoint("https://invalid-non-existent-subdomain.roblox.com/v1/settings");
    assert!(result_offline.is_err());

    // 3. Verify fetch_endpoint handles invalid response JSON
    // Pointing to a plain text or invalid JSON endpoint
    let result_invalid_json = DynamicFlagAggregator::fetch_endpoint("https://www.roblox.com/robots.txt");
    assert!(result_invalid_json.is_err());
}

#[test]
fn test_adversarial_network_merging_partial_endpoints() {
    // Simulate aggregator behavior when some endpoints fail and some succeed
    let mut merged: HashMap<String, (String, bool, bool)> = HashMap::new();

    // Player endpoint succeeds
    merged.insert("DFIntTaskSchedulerTargetFps".to_string(), ("144".to_string(), true, false));
    merged.insert("FFlagInGameMenuModernUI".to_string(), ("True".to_string(), true, false));

    // Studio endpoint fails (empty / not present)
    // Bootstrapper endpoint succeeds
    merged.insert("FFlagStudioRibbonBar".to_string(), ("True".to_string(), false, true));

    let items = DynamicFlagAggregator::build_catalog(merged);
    assert!(!items.is_empty());

    let fps_flag = items.iter().find(|f| f.name == "DFIntTaskSchedulerTargetFps").expect("FPS flag must exist");
    assert_eq!(fps_flag.scope, FlagScope::Shared);

    let menu_flag = items.iter().find(|f| f.name == "FFlagInGameMenuModernUI").expect("Menu flag must exist");
    assert_eq!(menu_flag.scope, FlagScope::Player);

    let ribbon_flag = items.iter().find(|f| f.name == "FFlagStudioRibbonBar").expect("Ribbon flag must exist");
    assert_eq!(ribbon_flag.scope, FlagScope::Studio);
}

// =========================================================================
// Category 2: Legacy Cache Backward Compatibility
// =========================================================================

#[test]
fn test_adversarial_cache_compat_version_2() {
    let dir = create_temp_dir("v2");
    let cache_file = dir.join("cache_v2.json");

    let cache = FastFlagCatalogCache {
        version: 2,
        last_synced_utc: "2026-10-30T04:00:00Z".to_string(),
        total_count: 2,
        sources: vec!["PCDesktopClient".to_string(), "PCStudioApp".to_string()],
        flags: vec![
            OnlineFlagItem {
                name: "DFIntTaskSchedulerTargetFps".to_string(),
                category: FlagCategory::Performance,
                scope: FlagScope::Shared,
                description: "Target FPS".to_string(),
                default_val_str: "144".to_string(),
                flag_type: "Int".to_string(),
            },
            OnlineFlagItem {
                name: "FFlagStudioRibbonBar".to_string(),
                category: FlagCategory::Debug,
                scope: FlagScope::Studio,
                description: "Studio Ribbon".to_string(),
                default_val_str: "True".to_string(),
                flag_type: "Bool".to_string(),
            },
        ],
    };

    OnlineFlagCatalog::save_cache_to_path(&cache, &cache_file).expect("Save cache v2 must succeed");
    let loaded = OnlineFlagCatalog::load_cache_from_path(&cache_file).expect("Load cache v2 must succeed");
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].name, "DFIntTaskSchedulerTargetFps");
    assert_eq!(loaded[0].scope, FlagScope::Shared);
    assert_eq!(loaded[1].name, "FFlagStudioRibbonBar");
    assert_eq!(loaded[1].scope, FlagScope::Studio);

    cleanup_temp_dir(&dir);
}

#[test]
fn test_adversarial_cache_compat_legacy_v1_array() {
    let dir = create_temp_dir("v1_array");
    let cache_file = dir.join("legacy_array.json");

    // Legacy v1 array format: OnlineFlagItem WITHOUT the `scope` field!
    let legacy_array_json = json!([
        {
            "name": "DFIntTaskSchedulerTargetFps",
            "category": "Performance",
            "description": "Custom FPS limit target",
            "default_val_str": "0",
            "flag_type": "Int"
        },
        {
            "name": "FFlagDebugGraphicsPreferVulkan",
            "category": "Graphics",
            "description": "Enables Vulkan rendering backend",
            "default_val_str": "\"True\"",
            "flag_type": "Bool"
        }
    ]);

    fs::write(&cache_file, serde_json::to_string_pretty(&legacy_array_json).unwrap()).unwrap();

    let loaded = OnlineFlagCatalog::load_cache_from_path(&cache_file)
        .expect("Must load legacy v1 array format without error");

    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].name, "DFIntTaskSchedulerTargetFps");
    assert_eq!(loaded[0].category, FlagCategory::Performance);
    // When scope was missing in v1, serde default must populate default_flag_scope() -> Shared
    assert_eq!(loaded[0].scope, FlagScope::Shared);

    assert_eq!(loaded[1].name, "FFlagDebugGraphicsPreferVulkan");
    assert_eq!(loaded[1].category, FlagCategory::Graphics);
    assert_eq!(loaded[1].scope, FlagScope::Shared);

    cleanup_temp_dir(&dir);
}

#[test]
fn test_adversarial_cache_compat_legacy_application_settings_object() {
    let dir = create_temp_dir("app_settings");
    let cache_file = dir.join("raw_cdn_cache.json");

    // Legacy Roblox CDN raw payload format: {"applicationSettings": { ... }}
    let cdn_json = json!({
        "applicationSettings": {
            "DFIntTaskSchedulerTargetFps": "240",
            "FFlagDebugGraphicsPreferVulkan": "True",
            "FFlagStudioPluginManagerEnabled": "True",
            "FFlagInGameMenuModernUI": "True"
        }
    });

    fs::write(&cache_file, serde_json::to_string_pretty(&cdn_json).unwrap()).unwrap();

    let loaded = OnlineFlagCatalog::load_cache_from_path(&cache_file)
        .expect("Must load legacy applicationSettings object format");

    assert!(loaded.len() >= 4);

    let fps = loaded.iter().find(|f| f.name == "DFIntTaskSchedulerTargetFps").unwrap();
    assert_eq!(fps.default_val_str, "240");
    assert_eq!(fps.scope, FlagScope::Shared);

    let studio = loaded.iter().find(|f| f.name == "FFlagStudioPluginManagerEnabled").unwrap();
    assert_eq!(studio.scope, FlagScope::Studio);

    let player = loaded.iter().find(|f| f.name == "FFlagInGameMenuModernUI").unwrap();
    assert_eq!(player.scope, FlagScope::Player);

    cleanup_temp_dir(&dir);
}

#[test]
fn test_adversarial_cache_compat_flat_dictionary_and_mixed_types() {
    let dir = create_temp_dir("flat_dict");
    let cache_file = dir.join("flat_dict.json");

    // Flat dictionary with mixed types: raw strings, booleans, integers, floats, nulls
    let flat_json = json!({
        "DFIntTaskSchedulerTargetFps": 144,
        "FFlagBoolLiteralTrue": true,
        "FFlagBoolLiteralFalse": false,
        "FStringGreeting": "HelloOxide",
        "FLogNullVal": null,
        "FFlagStudioRibbonBar": "True"
    });

    fs::write(&cache_file, serde_json::to_string_pretty(&flat_json).unwrap()).unwrap();

    let loaded = OnlineFlagCatalog::load_cache_from_path(&cache_file)
        .expect("Must load flat dictionary with mixed types");

    assert!(loaded.len() >= 6);

    let fps = loaded.iter().find(|f| f.name == "DFIntTaskSchedulerTargetFps").unwrap();
    assert_eq!(fps.default_val_str, "144");
    assert_eq!(fps.flag_type, "Int");

    let bool_true = loaded.iter().find(|f| f.name == "FFlagBoolLiteralTrue").unwrap();
    assert_eq!(bool_true.default_val_str, "True");
    assert_eq!(bool_true.flag_type, "Bool");

    let bool_false = loaded.iter().find(|f| f.name == "FFlagBoolLiteralFalse").unwrap();
    assert_eq!(bool_false.default_val_str, "False");
    assert_eq!(bool_false.flag_type, "Bool");

    let null_val = loaded.iter().find(|f| f.name == "FLogNullVal").unwrap();
    assert_eq!(null_val.default_val_str, "null");

    let studio = loaded.iter().find(|f| f.name == "FFlagStudioRibbonBar").unwrap();
    assert_eq!(studio.scope, FlagScope::Studio);

    cleanup_temp_dir(&dir);
}

#[test]
fn test_adversarial_cache_edge_cases_empty_corrupt_nonexistent() {
    let dir = create_temp_dir("edge_cases");

    // 1. Nonexistent file
    let non_existent = dir.join("does_not_exist.json");
    let res_none = OnlineFlagCatalog::load_cache_from_path(&non_existent);
    assert!(res_none.is_err(), "Nonexistent file must return Err");

    // 2. Completely empty file (0 bytes)
    let empty_file = dir.join("empty.json");
    fs::write(&empty_file, b"").unwrap();
    let res_empty = OnlineFlagCatalog::load_cache_from_path(&empty_file);
    assert!(res_empty.is_ok(), "Empty file must return Ok empty vec");
    assert!(res_empty.unwrap().is_empty());

    // 3. Whitespace-only file
    let ws_file = dir.join("whitespace.json");
    fs::write(&ws_file, b"   \r\n\t  \n ").unwrap();
    let res_ws = OnlineFlagCatalog::load_cache_from_path(&ws_file);
    assert!(res_ws.is_ok(), "Whitespace-only file must return Ok empty vec");
    assert!(res_ws.unwrap().is_empty());

    // 4. Corrupted JSON file
    let corrupt_file = dir.join("corrupt.json");
    fs::write(&corrupt_file, b"{ not json at all }").unwrap();
    let res_corrupt = OnlineFlagCatalog::load_cache_from_path(&corrupt_file);
    assert!(res_corrupt.is_err(), "Corrupt JSON must return Err");

    // 5. Unexpected JSON root type: array of numbers
    let bad_array = dir.join("bad_array.json");
    fs::write(&bad_array, b"[1, 2, 3]").unwrap();
    let res_bad_array = OnlineFlagCatalog::load_cache_from_path(&bad_array);
    assert!(res_bad_array.is_err(), "Array of numbers must return Err");

    // 6. Unexpected JSON root type: integer literal
    let bad_int = dir.join("bad_int.json");
    fs::write(&bad_int, b"12345").unwrap();
    let res_bad_int = OnlineFlagCatalog::load_cache_from_path(&bad_int);
    assert!(res_bad_int.is_err(), "Scalar integer must return Err");

    cleanup_temp_dir(&dir);
}

// =========================================================================
// Category 3: Thread-Safety & UI Read Guard
// =========================================================================

#[test]
fn test_adversarial_ui_read_guard_high_concurrency_stress() {
    let initial_flags = vec![
        OnlineFlagItem {
            name: "DFIntTaskSchedulerTargetFps".to_string(),
            category: FlagCategory::Performance,
            scope: FlagScope::Shared,
            description: "Target FPS".to_string(),
            default_val_str: "144".to_string(),
            flag_type: "Int".to_string(),
        },
        OnlineFlagItem {
            name: "FFlagDebugGraphicsPreferVulkan".to_string(),
            category: FlagCategory::Graphics,
            scope: FlagScope::Shared,
            description: "Vulkan renderer".to_string(),
            default_val_str: "True".to_string(),
            flag_type: "Bool".to_string(),
        },
    ];

    let online_flags = Arc::new(RwLock::new(initial_flags));
    let stop_signal = Arc::new(AtomicBool::new(false));
    let read_frames_completed = Arc::new(AtomicUsize::new(0));
    let write_updates_completed = Arc::new(AtomicUsize::new(0));

    // Spawn 8 reader threads simulating 60-144 FPS UI frame rendering
    let mut reader_handles = Vec::new();
    for _ in 0..8 {
        let flags_clone = Arc::clone(&online_flags);
        let stop_clone = Arc::clone(&stop_signal);
        let reads_clone = Arc::clone(&read_frames_completed);

        reader_handles.push(thread::spawn(move || {
            let mut filter_state = FastFlagFilterState::default();
            while !stop_clone.load(Ordering::Relaxed) {
                // Exact UI read pattern used in MainWindow::render_fastflags_library
                let flags_guard = flags_clone.read().ok();
                let flags = flags_guard.as_deref().map(|v| v.as_slice()).unwrap_or(&[]);

                // Query filter update
                filter_state.update_if_needed(flags, "vulkan", None, None);

                // Access filtered items
                for &idx in &filter_state.matching_indices {
                    if let Some(item) = flags.get(idx) {
                        assert!(!item.name.is_empty());
                    }
                }

                reads_clone.fetch_add(1, Ordering::Relaxed);
                thread::yield_now();
            }
        }));
    }

    // Spawn 2 background writer threads simulating CDN sync updates
    let mut writer_handles = Vec::new();
    for writer_id in 0..2 {
        let flags_clone = Arc::clone(&online_flags);
        let stop_clone = Arc::clone(&stop_signal);
        let writes_clone = Arc::clone(&write_updates_completed);

        writer_handles.push(thread::spawn(move || {
            let mut iteration = 0;
            while !stop_clone.load(Ordering::Relaxed) {
                iteration += 1;
                let mut new_batch = Vec::new();
                for i in 0..100 {
                    new_batch.push(OnlineFlagItem {
                        name: format!("FFlagStressFlag_{}_{}_{}", writer_id, iteration, i),
                        category: if i % 2 == 0 { FlagCategory::Graphics } else { FlagCategory::Performance },
                        scope: if i % 3 == 0 { FlagScope::Studio } else { FlagScope::Shared },
                        description: "Stress test flag".to_string(),
                        default_val_str: "True".to_string(),
                        flag_type: "Bool".to_string(),
                    });
                }

                // Writer acquiring write lock
                if let Ok(mut lock) = flags_clone.write() {
                    *lock = new_batch;
                    writes_clone.fetch_add(1, Ordering::Relaxed);
                }

                thread::sleep(Duration::from_millis(2));
            }
        }));
    }

    // Let the stress test run for 1.5 seconds
    thread::sleep(Duration::from_millis(1500));
    stop_signal.store(true, Ordering::SeqCst);

    for h in reader_handles {
        h.join().expect("Reader thread must not panic or deadlock");
    }
    for h in writer_handles {
        h.join().expect("Writer thread must not panic or deadlock");
    }

    let total_reads = read_frames_completed.load(Ordering::SeqCst);
    let total_writes = write_updates_completed.load(Ordering::SeqCst);

    assert!(total_reads > 500, "Must have performed hundreds of concurrent reads, got {}", total_reads);
    assert!(total_writes > 10, "Must have performed concurrent writes, got {}", total_writes);
}

#[test]
fn test_adversarial_ui_read_guard_poisoned_lock_recovery() {
    let online_flags = Arc::new(RwLock::new(vec![
        OnlineFlagItem {
            name: "DFIntTaskSchedulerTargetFps".to_string(),
            category: FlagCategory::Performance,
            scope: FlagScope::Shared,
            description: "Target FPS".to_string(),
            default_val_str: "144".to_string(),
            flag_type: "Int".to_string(),
        },
    ]));

    // Deliberately poison the lock in a child thread
    let flags_clone = Arc::clone(&online_flags);
    let join_handle = thread::spawn(move || {
        let _guard = flags_clone.write().unwrap();
        panic!("Intentional panic to poison RwLock for adversarial test");
    });
    let _ = join_handle.join(); // Expect failure

    // Verify lock is indeed poisoned
    assert!(online_flags.is_poisoned(), "RwLock must be poisoned after thread panic");

    // Verify UI read pattern: `let flags_guard = self.online_flags.read().ok();`
    // In std::sync::RwLock, when poisoned, read() returns Err(PoisonError).
    // .ok() converts Err into None.
    // .as_deref().map(|v| v.as_slice()).unwrap_or(&[]) returns &[].
    let flags_guard = online_flags.read().ok();
    assert!(flags_guard.is_none(), "Poisoned lock returns None via .ok()");

    let flags = flags_guard.as_deref().map(|v| v.as_slice()).unwrap_or(&[]);
    assert_eq!(flags.len(), 0, "UI safely falls back to empty slice without panicking");
}

#[test]
fn test_adversarial_filter_state_index_bounds_safety() {
    // Scenario: UI has cached filter indices for a large catalog (e.g. 100 items),
    // and then the catalog shrinks (e.g. to 2 items).
    // Test that row rendering indexing never panics when accessing flags.get(flag_idx).

    let mut large_catalog = Vec::new();
    for i in 0..100 {
        large_catalog.push(OnlineFlagItem {
            name: format!("FFlagTestItem_{:03}", i),
            category: FlagCategory::Performance,
            scope: FlagScope::Shared,
            description: "Test item".to_string(),
            default_val_str: "True".to_string(),
            flag_type: "Bool".to_string(),
        });
    }

    let mut filter_state = FastFlagFilterState::default();
    filter_state.update_if_needed(&large_catalog, "test", None, None);
    assert_eq!(filter_state.matching_indices.len(), 100);

    // Now catalog suddenly shrinks to 2 items
    let small_catalog = vec![
        large_catalog[0].clone(),
        large_catalog[1].clone(),
    ];

    // Simulate UI rendering loop using old filter_state matching_indices before filter update
    for row_idx in 0..filter_state.matching_indices.len() {
        if let Some(&flag_idx) = filter_state.matching_indices.get(row_idx) {
            // Must use safe `.get()`
            let flag_opt = small_catalog.get(flag_idx);
            if flag_idx >= small_catalog.len() {
                assert!(flag_opt.is_none(), "Out-of-bounds flag index must safely return None");
            } else {
                assert!(flag_opt.is_some());
            }
        }
    }

    // Now update filter_state with small catalog
    filter_state.update_if_needed(&small_catalog, "test", None, None);
    assert_eq!(filter_state.matching_indices.len(), 2);
}
