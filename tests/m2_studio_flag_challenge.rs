//! Empirical Adversarial Challenge Test Harness for Roblox Studio FastFlag Injection
//! Milestone M2 — Challenger 2
//!
//! Evaluates:
//! 1. Existing custom flag preservation across diverse data types, scale (1,000+ flags), and preset overrides.
//! 2. Atomic writing semantics, resilience under high-concurrency contention, and no temp-file leaks.
//! 3. Launch argument pre-injection invariant (flags exist on disk before process spawn) and argument formatting.
//! 4. Isolation of Studio settings from Player settings.
//! 5. Edge cases: empty file, corrupt JSON, non-existent directories.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use oxidestrap::config::{
    AppConfig, LightingTech, RenderingApi,
};
use oxidestrap::fastflags::manager::FastFlagManager;
use oxidestrap::launcher::fast_launch::{FastLaunchEngine, StudioLaunchEngine};
use oxidestrap::launcher::process::{acquire_process_test_lock, set_test_safety_guard};
use oxidestrap::launcher::updater::RobloxUpdater;

/// Helper to generate an isolated unique temporary test directory
fn create_test_dir(prefix: &str) -> PathBuf {
    static DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);
    let count = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("{}_{}_{}_{}", prefix, std::process::id(), count, Instant::now().elapsed().as_nanos()));
    let _ = fs::create_dir_all(&path);
    path
}

/// Helper to clean up a test directory safely
fn cleanup_test_dir(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
}

// =========================================================================
// Category 1: Existing Custom Flag Preservation
// =========================================================================

#[test]
fn test_challenge_01_custom_flag_types_preservation() {
    let test_dir = create_test_dir("challenge_flags_types");
    let settings_dir = test_dir.join("ClientSettings");
    let settings_file = settings_dir.join("ClientAppSettings.json");
    fs::create_dir_all(&settings_dir).unwrap();

    // Seed file with diverse JSON types that developers and modders place in Studio settings
    let initial_json = json!({
        "StudioCustomString": "CustomValueString",
        "StudioCustomBoolTrue": true,
        "StudioCustomBoolFalse": false,
        "StudioCustomStringBool": "True",
        "StudioCustomInteger": 4242,
        "StudioCustomNegativeInt": -99,
        "StudioCustomFloat": 3.14159,
        "StudioCustomArray": [1, 2, 3, "four"],
        "StudioCustomNestedObject": {
            "sub_key": "sub_value",
            "nested_number": 100
        },
        // Existing preset flag that should be cleanly overridden by config
        "DFIntTaskSchedulerTargetFps": 30,
        "FFlagDebugGraphicsPreferD3D11": "True"
    });

    fs::write(&settings_file, serde_json::to_string_pretty(&initial_json).unwrap()).unwrap();

    // Configure new settings in AppConfig
    let mut config = AppConfig::default();
    config.target_fps = 240;
    config.rendering_api = RenderingApi::Vulkan;
    config.lighting_technology = LightingTech::FutureIsBright;
    config.custom_flags.insert("NewUserFlagFromConfig".to_string(), json!("ConfigVal"));

    // Apply flags to studio version
    let injected_path = FastFlagManager::apply_to_studio_version(&test_dir, &config)
        .expect("apply_to_studio_version must succeed");
    assert_eq!(injected_path, settings_file);

    // Read back and verify
    let content = fs::read_to_string(&settings_file).expect("Must read back injected file");
    let parsed: serde_json::Map<String, Value> = serde_json::from_str(&content)
        .expect("Injected file must be valid JSON");

    // Assert ALL custom types were preserved exactly
    assert_eq!(parsed.get("StudioCustomString"), Some(&json!("CustomValueString")));
    assert_eq!(parsed.get("StudioCustomBoolTrue"), Some(&json!(true)));
    assert_eq!(parsed.get("StudioCustomBoolFalse"), Some(&json!(false)));
    assert_eq!(parsed.get("StudioCustomStringBool"), Some(&json!("True")));
    assert_eq!(parsed.get("StudioCustomInteger"), Some(&json!(4242)));
    assert_eq!(parsed.get("StudioCustomNegativeInt"), Some(&json!(-99)));
    assert_eq!(parsed.get("StudioCustomFloat"), Some(&json!(3.14159)));
    assert_eq!(parsed.get("StudioCustomArray"), Some(&json!([1, 2, 3, "four"])));
    assert_eq!(
        parsed.get("StudioCustomNestedObject"),
        Some(&json!({"sub_key": "sub_value", "nested_number": 100}))
    );

    // Assert config custom flags were merged
    assert_eq!(parsed.get("NewUserFlagFromConfig"), Some(&json!("ConfigVal")));

    // Assert preset overrides: target FPS updated from 30 to 240
    assert_eq!(parsed.get("DFIntTaskSchedulerTargetFps"), Some(&json!(240)));

    // Assert obsolete preset purged: D3D11 removed, Vulkan preferred
    assert_eq!(parsed.get("FFlagDebugGraphicsPreferD3D11"), None);
    assert_eq!(parsed.get("FFlagDebugGraphicsPreferVulkan"), Some(&json!("True")));
    assert_eq!(parsed.get("FFlagDebugGraphicsDisableVulkan"), Some(&json!("False")));

    // Assert FutureIsBright preset applied
    assert_eq!(parsed.get("FFlagDebugForceFutureIsBrightPhase3"), Some(&json!("True")));

    cleanup_test_dir(&test_dir);
}

#[test]
fn test_challenge_02_scale_1000_custom_flags_preservation() {
    let test_dir = create_test_dir("challenge_flags_scale");
    let settings_dir = test_dir.join("ClientSettings");
    let settings_file = settings_dir.join("ClientAppSettings.json");
    fs::create_dir_all(&settings_dir).unwrap();

    // Generate 1000 unique custom flags across all flag types:
    // 250 FFlag (booleans), 250 DFInt (integers), 250 FString (strings), 250 Custom user keys
    let mut large_map = serde_json::Map::new();
    let mut expected_map = HashMap::new();

    for i in 0..250 {
        let k = format!("FFlagStudioStressBool_{:04}", i);
        let v = if i % 2 == 0 { json!(true) } else { json!(false) };
        large_map.insert(k.clone(), v.clone());
        expected_map.insert(k, v);
    }
    for i in 0..250 {
        let k = format!("DFIntStudioStressInt_{:04}", i);
        let v = json!(1000 + i);
        large_map.insert(k.clone(), v.clone());
        expected_map.insert(k, v);
    }
    for i in 0..250 {
        let k = format!("FStringStudioStressStr_{:04}", i);
        let v = json!(format!("PayloadString_{}", i));
        large_map.insert(k.clone(), v.clone());
        expected_map.insert(k, v);
    }
    for i in 0..250 {
        let k = format!("StudioCustomObject_{:04}", i);
        let v = json!({ "id": i, "active": true });
        large_map.insert(k.clone(), v.clone());
        expected_map.insert(k, v);
    }

    fs::write(&settings_file, serde_json::to_string_pretty(&large_map).unwrap()).unwrap();

    let mut config = AppConfig::default();
    config.target_fps = 165;
    config.rendering_api = RenderingApi::Direct3D11;

    let res = FastFlagManager::apply_to_studio_version(&test_dir, &config);
    assert!(res.is_ok(), "apply_to_studio_version failed on large flag set: {:?}", res);

    let content = fs::read_to_string(&settings_file).unwrap();
    let parsed: serde_json::Map<String, Value> = serde_json::from_str(&content).unwrap();

    // Verify all 1000 custom flags survived exactly
    for (k, expected_val) in &expected_map {
        assert_eq!(
            parsed.get(k),
            Some(expected_val),
            "Custom flag {} was lost or corrupted during injection",
            k
        );
    }

    // Verify presets injected alongside the 1000 flags
    assert_eq!(parsed.get("DFIntTaskSchedulerTargetFps"), Some(&json!(165)));
    assert_eq!(parsed.get("FFlagDebugGraphicsPreferD3D11"), Some(&json!("True")));

    // Total size should be 1000 + presets
    assert!(parsed.len() >= 1002);

    cleanup_test_dir(&test_dir);
}

#[test]
fn test_challenge_03_malformed_and_empty_existing_json_resilience() {
    let test_dir = create_test_dir("challenge_flags_malformed");
    let settings_dir = test_dir.join("ClientSettings");
    let settings_file = settings_dir.join("ClientAppSettings.json");
    fs::create_dir_all(&settings_dir).unwrap();

    let mut config = AppConfig::default();
    config.target_fps = 120;

    // Subcase A: 0-byte empty file
    fs::write(&settings_file, "").unwrap();
    assert_eq!(fs::metadata(&settings_file).unwrap().len(), 0);

    let res = FastFlagManager::apply_to_studio_version(&test_dir, &config);
    assert!(res.is_ok(), "Must succeed when ClientAppSettings.json is empty 0-bytes");
    let content = fs::read_to_string(&settings_file).unwrap();
    let parsed: serde_json::Map<String, Value> = serde_json::from_str(&content)
        .expect("Result must be valid parseable JSON after recovering from empty file");
    assert_eq!(parsed.get("DFIntTaskSchedulerTargetFps"), Some(&json!(120)));

    // Subcase B: Severely malformed JSON (unterminated braces, invalid tokens)
    fs::write(&settings_file, "{\"broken\": [true, 42, {invalid_json").unwrap();
    let res2 = FastFlagManager::apply_to_studio_version(&test_dir, &config);
    assert!(res2.is_ok(), "Must gracefully recover from malformed JSON without panic");
    let content2 = fs::read_to_string(&settings_file).unwrap();
    let parsed2: serde_json::Map<String, Value> = serde_json::from_str(&content2)
        .expect("Result must be valid parseable JSON after recovering from malformed JSON");
    assert_eq!(parsed2.get("DFIntTaskSchedulerTargetFps"), Some(&json!(120)));

    // Subcase C: Non-existent ClientSettings directory
    let non_existent_studio_dir = test_dir.join("BrandNewStudioFolder");
    assert!(!non_existent_studio_dir.exists());

    let res3 = FastFlagManager::apply_to_studio_version(&non_existent_studio_dir, &config);
    assert!(res3.is_ok(), "Must automatically create missing directory structure");
    let target_in_new = non_existent_studio_dir.join("ClientSettings").join("ClientAppSettings.json");
    assert!(target_in_new.is_file(), "File must exist in newly created directory");

    cleanup_test_dir(&test_dir);
}

// =========================================================================
// Category 2: Atomic Writing & High-Concurrency Contention
// =========================================================================

#[test]
fn test_challenge_04_atomic_write_concurrency_stress() {
    let test_dir = create_test_dir("challenge_atomic_concurrency");
    let settings_dir = test_dir.join("ClientSettings");
    let settings_file = settings_dir.join("ClientAppSettings.json");
    fs::create_dir_all(&settings_dir).unwrap();

    // Seed file
    fs::write(
        &settings_file,
        r#"{"InitialCustomFlag": "Present", "DFIntTaskSchedulerTargetFps": 60}"#,
    )
    .unwrap();

    let writer_threads = 16;
    let reader_threads = 4;
    let iterations_per_writer = 50;

    let stop_signal = Arc::new(AtomicBool::new(false));
    let successful_writes = Arc::new(AtomicUsize::new(0));
    let successful_reads = Arc::new(AtomicUsize::new(0));
    let failed_reads = Arc::new(AtomicUsize::new(0));

    let mut handles = Vec::new();

    // Spawn 16 writers hammering apply_to_studio_version simultaneously with different FPS values
    for thread_id in 0..writer_threads {
        let dir = test_dir.clone();
        let writes = Arc::clone(&successful_writes);
        let stop = Arc::clone(&stop_signal);

        let handle = thread::spawn(move || {
            let mut cfg = AppConfig::default();
            cfg.target_fps = 60 + (thread_id as u32 * 10);
            cfg.custom_flags.insert(format!("WorkerThread_{}", thread_id), json!(thread_id));

            for _ in 0..iterations_per_writer {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                match FastFlagManager::apply_to_studio_version(&dir, &cfg) {
                    Ok(_) => {
                        writes.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(e) => {
                        eprintln!("Writer {} error: {}", thread_id, e);
                    }
                }
                thread::yield_now();
            }
        });
        handles.push(handle);
    }

    // Spawn 4 readers concurrently verifying file consistency (no torn reads, no invalid JSON)
    for _ in 0..reader_threads {
        let file = settings_file.clone();
        let reads = Arc::clone(&successful_reads);
        let fails = Arc::clone(&failed_reads);
        let stop = Arc::clone(&stop_signal);

        let handle = thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                if let Ok(content) = fs::read_to_string(&file) {
                    if !content.is_empty() {
                        match serde_json::from_str::<serde_json::Map<String, Value>>(&content) {
                            Ok(map) => {
                                // Integrity check: Must always have DFIntTaskSchedulerTargetFps
                                if map.contains_key("DFIntTaskSchedulerTargetFps") {
                                    reads.fetch_add(1, Ordering::Relaxed);
                                } else {
                                    fails.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                            Err(_) => {
                                // Torn read / corrupted JSON
                                fails.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                }
                thread::sleep(Duration::from_millis(1));
            }
        });
        handles.push(handle);
    }

    // Wait for writers to complete
    for handle in handles.drain(0..writer_threads) {
        handle.join().expect("Writer thread panicked");
    }

    // Stop readers
    stop_signal.store(true, Ordering::SeqCst);
    for handle in handles {
        handle.join().expect("Reader thread panicked");
    }

    let writes_done = successful_writes.load(Ordering::SeqCst);
    let reads_done = successful_reads.load(Ordering::SeqCst);
    let torn_reads = failed_reads.load(Ordering::SeqCst);

    println!(
        "Concurrency Stress: {} successful writes, {} clean atomic reads, {} torn/corrupt reads",
        writes_done, reads_done, torn_reads
    );

    assert_eq!(
        torn_reads, 0,
        "Zero torn reads allowed! Readers encountered corrupted or half-written JSON."
    );
    assert!(
        writes_done >= (writer_threads * iterations_per_writer) / 2,
        "Expected substantial successful writes under contention"
    );

    // Verify no temporary files leaked in ClientSettings
    let entries = fs::read_dir(&settings_dir).unwrap();
    let mut tmp_files = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.contains(".tmp.") {
            tmp_files.push(name);
        }
    }
    assert!(
        tmp_files.is_empty(),
        "Leaked temporary files found after concurrent writes: {:?}",
        tmp_files
    );

    cleanup_test_dir(&test_dir);
}

#[test]
fn test_challenge_05_atomic_write_idempotence_and_disk_avoidance() {
    let test_dir = create_test_dir("challenge_atomic_idempotence");
    let settings_dir = test_dir.join("ClientSettings");
    let settings_file = settings_dir.join("ClientAppSettings.json");
    fs::create_dir_all(&settings_dir).unwrap();

    let mut config = AppConfig::default();
    config.target_fps = 144;
    config.rendering_api = RenderingApi::Vulkan;

    // First write: creates file
    FastFlagManager::apply_to_studio_version(&test_dir, &config).unwrap();
    assert!(settings_file.is_file());

    let mtime_1 = fs::metadata(&settings_file).unwrap().modified().unwrap();

    // Sleep 15ms so timestamp would advance if written
    thread::sleep(Duration::from_millis(15));

    // Second write: identical config
    FastFlagManager::apply_to_studio_version(&test_dir, &config).unwrap();
    let mtime_2 = fs::metadata(&settings_file).unwrap().modified().unwrap();

    // Fast-path should recognize content is unchanged and avoid redundant rewrite
    assert_eq!(
        mtime_1, mtime_2,
        "Redundant disk write occurred when content was identical! Fast-path failed."
    );

    cleanup_test_dir(&test_dir);
}

// =========================================================================
// Category 3: Launch Argument Pre-Injection Invariant
// =========================================================================

#[test]
fn test_challenge_06_studio_launch_pre_injection_ordering_and_mock_execution() {
    struct Guard {
        _lock: std::sync::MutexGuard<'static, ()>,
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            oxidestrap::launcher::process::set_mock_roblox_pids(None);
            set_test_safety_guard(false);
        }
    }
    let _guard = Guard {
        _lock: acquire_process_test_lock(),
    };
    oxidestrap::launcher::process::set_mock_roblox_pids(None);
    set_test_safety_guard(true);

    let test_dir = create_test_dir("challenge_pre_injection_order");
    let settings_dir = test_dir.join("ClientSettings");
    let settings_file = settings_dir.join("ClientAppSettings.json");

    // Copy a benign system binary that exits immediately as RobloxStudioBeta.exe
    let studio_fake_exe = test_dir.join("RobloxStudioBeta.exe");
    let sys_exe = Path::new(r"C:\Windows\System32\where.exe");
    if sys_exe.is_file() {
        fs::copy(sys_exe, &studio_fake_exe).expect("Must copy test binary");
    } else {
        let cmd_exe = Path::new(r"C:\Windows\System32\cmd.exe");
        fs::copy(cmd_exe, &studio_fake_exe).expect("Must copy test binary");
    }

    // Verify file DOES NOT EXIST before pre-injection
    assert!(!settings_file.exists(), "Settings file must not exist prior to launch pre-injection");

    let mut config = AppConfig::default();
    config.target_fps = 200;
    config.rendering_api = RenderingApi::Direct3D11;
    config.custom_flags.insert("FFlagPreInjectionVerified".to_string(), json!("True"));

    // Pre-injection stage: apply FastFlags to Studio version directory
    let injected_path = FastFlagManager::apply_to_studio_version(&test_dir, &config)
        .expect("apply_to_studio_version must succeed");
    assert_eq!(injected_path, settings_file);

    // Invariant: The file MUST exist on disk with the injected flags immediately
    assert!(
        settings_file.is_file(),
        "ClientAppSettings.json was not injected before spawn"
    );

    // Ensure AppSettings.xml is also present before launch
    let xml_res = RobloxUpdater::ensure_app_settings_xml(&test_dir);
    assert!(xml_res.is_ok(), "ensure_app_settings_xml must succeed");
    assert!(test_dir.join("AppSettings.xml").is_file());

    // Build launch command with place arguments
    let place_path = Path::new(r"C:\Projects\Roblox\MainGame.rbxl");
    let args = FastLaunchEngine::build_studio_args(Some(place_path));
    assert_eq!(args.len(), 4);
    assert_eq!(args[0], "-task");
    assert_eq!(args[1], "EditFile");
    assert_eq!(args[2], "-localPlaceFile");
    assert_eq!(args[3], place_path.as_os_str());

    // Spawn the mock binary with the exact arguments and working directory
    let mut cmd = Command::new(&studio_fake_exe);
    cmd.args(&args);
    cmd.current_dir(&test_dir);
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::null());
    cmd.stderr(std::process::Stdio::null());

    let mut child = cmd.spawn().expect("Spawn mock studio process must succeed");
    let pid = child.id();
    assert!(pid > 0, "Spawned child PID must be positive");

    // Verify the process terminates cleanly
    let status = child.wait().expect("Child must exit cleanly");
    assert!(status.code().is_some());

    // Validate the content that was present during the execution
    let content = fs::read_to_string(&settings_file).unwrap();
    let parsed: serde_json::Map<String, Value> = serde_json::from_str(&content).unwrap();

    assert_eq!(parsed.get("DFIntTaskSchedulerTargetFps"), Some(&json!(200)));
    assert_eq!(parsed.get("FFlagPreInjectionVerified"), Some(&json!("True")));
    assert_eq!(parsed.get("FFlagDebugGraphicsPreferD3D11"), Some(&json!("True")));

    cleanup_test_dir(&test_dir);
}

#[test]
fn test_challenge_07_studio_launch_arguments_matrix() {
    // Test case matrix for Studio launch arguments
    let test_cases = vec![
        // (Input place path, Expected arg count, Expected tokens)
        (None, 0, vec![]),
        (
            Some(Path::new(r"C:\Projects\Roblox\StarterPlace.rbxl")),
            4,
            vec!["-task", "EditFile", "-localPlaceFile", r"C:\Projects\Roblox\StarterPlace.rbxl"],
        ),
        (
            Some(Path::new(r"D:\Games\XML Format\MyPlace.rbxlx")),
            4,
            vec!["-task", "EditFile", "-localPlaceFile", r"D:\Games\XML Format\MyPlace.rbxlx"],
        ),
        (
            Some(Path::new(r"C:\Program Files (x86)\Studio Projects\Space & Sci-Fi [v2.0] #1.rbxl")),
            4,
            vec!["-task", "EditFile", "-localPlaceFile", r"C:\Program Files (x86)\Studio Projects\Space & Sci-Fi [v2.0] #1.rbxl"],
        ),
        (
            Some(Path::new(r"C:\ユーザー\Admin\ゲーム\メインプロジェクト.rbxl")),
            4,
            vec!["-task", "EditFile", "-localPlaceFile", r"C:\ユーザー\Admin\ゲーム\メインプロジェクト.rbxl"],
        ),
    ];

    for (input, expected_len, expected_tokens) in test_cases {
        let args = FastLaunchEngine::build_studio_args(input);
        assert_eq!(
            args.len(),
            expected_len,
            "Arg count mismatch for input {:?}",
            input
        );

        for (idx, token) in expected_tokens.iter().enumerate() {
            assert_eq!(
                args[idx].to_string_lossy(),
                *token,
                "Token mismatch at index {} for input {:?}",
                idx,
                input
            );
        }

        // Verify StudioLaunchEngine alias matches FastLaunchEngine exactly
        let alias_args = StudioLaunchEngine::build_args(input);
        assert_eq!(alias_args, args);
    }
}

// =========================================================================
// Category 4: Studio vs Player Path Isolation
// =========================================================================

#[test]
fn test_challenge_08_studio_injection_does_not_mutate_player_settings() {
    let studio_dir = create_test_dir("challenge_isolation_studio");
    let player_dir = create_test_dir("challenge_isolation_player");

    let player_settings = player_dir.join("ClientSettings").join("ClientAppSettings.json");
    fs::create_dir_all(player_dir.join("ClientSettings")).unwrap();
    fs::write(
        &player_settings,
        r#"{"PlayerSpecificFlag": "UntouchedPlayerContent", "DFIntTaskSchedulerTargetFps": 60}"#,
    )
    .unwrap();

    let initial_player_content = fs::read_to_string(&player_settings).unwrap();

    // Studio config with completely different settings
    let mut studio_config = AppConfig::default();
    studio_config.target_fps = 360;
    studio_config.rendering_api = RenderingApi::Vulkan;
    studio_config.custom_flags.insert("StudioOnlyFlag".to_string(), json!("StudioValue"));

    // Apply flags exclusively to Studio directory
    FastFlagManager::apply_to_studio_version(&studio_dir, &studio_config)
        .expect("apply_to_studio_version must succeed");

    // Check Studio file has new flags
    let studio_content = fs::read_to_string(studio_dir.join("ClientSettings").join("ClientAppSettings.json")).unwrap();
    assert!(studio_content.contains("360"));
    assert!(studio_content.contains("StudioOnlyFlag"));

    // CRUCIAL ISOLATION CHECK: Player's file must remain completely unmodified
    let player_content_after = fs::read_to_string(&player_settings).unwrap();
    assert_eq!(
        player_content_after, initial_player_content,
        "Studio injection leaked and modified Player ClientAppSettings.json!"
    );

    cleanup_test_dir(&studio_dir);
    cleanup_test_dir(&player_dir);
}
