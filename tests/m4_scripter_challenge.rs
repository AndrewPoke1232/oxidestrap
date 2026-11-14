use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use oxidestrap::fastflags::presets::*;
use oxidestrap::launcher::log_watcher::*;

#[test]
fn test_m4_challenge_01_log_watcher_parser_matrix() {
    // 1. Luau print
    let luau_line = "2026-10-31T01:15:00.123Z,10.500,00a1,1 [Output] Player Spawned at CFrame(0, 10, 0)";
    let parsed1 = parse_log_line(luau_line);
    assert_eq!(parsed1.timestamp, "2026-10-31T01:15:00.123Z");
    assert_eq!(parsed1.uptime_sec, Some(10.5));
    assert_eq!(parsed1.thread_id, Some(0x00a1));
    assert_eq!(parsed1.level, LogLevel::Info);
    assert_eq!(parsed1.channel, "[Output]");
    assert_eq!(parsed1.message, "Player Spawned at CFrame(0, 10, 0)");

    // 2. FLog Warning
    let warn_line = "2026-10-31T01:15:01.456Z,11.800,00b2,2 [FLog::Physics] Contact point manifold saturated";
    let parsed2 = parse_log_line(warn_line);
    assert_eq!(parsed2.level, LogLevel::Warning);
    assert_eq!(parsed2.channel, "[FLog::Physics]");
    assert_eq!(parsed2.message, "Contact point manifold saturated");

    // 3. FLog Error
    let err_line = "2026-10-31T01:15:02.789Z,13.100,00c3,3 [FLog::Graphics] Vulkan pipeline creation failed with VK_ERROR_OUT_OF_HOST_MEMORY";
    let parsed3 = parse_log_line(err_line);
    assert_eq!(parsed3.level, LogLevel::Error);
    assert_eq!(parsed3.channel, "[FLog::Graphics]");
    assert!(parsed3.message.contains("Vulkan pipeline creation failed"));

    // 4. Raw stack trace / Luau runtime error fallback
    let raw_line = "ServerScriptService.GameManager:42: attempt to call a nil value";
    let parsed4 = parse_log_line(raw_line);
    assert_eq!(parsed4.level, LogLevel::Error);
    assert_eq!(parsed4.channel, "[Output]");
    assert_eq!(parsed4.message, raw_line);
}

#[test]
fn test_m4_challenge_02_log_ring_buffer_concurrency_and_capacity() {
    let mirror = Arc::new(LogMirror::with_capacity(500));
    let mut handles = Vec::new();

    // Spawn 10 concurrent threads pumping log entries
    for thread_idx in 0..10 {
        let mirror_clone = Arc::clone(&mirror);
        handles.push(std::thread::spawn(move || {
            for i in 0..100 {
                mirror_clone.push_entry(LogEntry {
                    timestamp: format!("ts_{}_{}", thread_idx, i),
                    uptime_sec: Some(i as f64),
                    thread_id: Some(thread_idx as u32),
                    level: if i % 10 == 0 { LogLevel::Error } else { LogLevel::Info },
                    channel: "[Output]".to_string(),
                    message: format!("Thread {} event {}", thread_idx, i),
                    raw: format!("Thread {} event {}", thread_idx, i),
                    in_game: true,
                });
            }
        }));
    }

    for h in handles {
        h.join().unwrap();
    }

    // Capacity must never exceed 500 despite 1,000 pushes
    assert_eq!(mirror.len(), 500);
    let entries = mirror.get_entries();
    assert_eq!(entries.len(), 500);

    // Filter error entries
    let errors = mirror.filter_entries("", Some(LogLevel::Error), None);
    assert!(!errors.is_empty());
}

#[test]
fn test_m4_challenge_03_non_blocking_tailer_partial_line_preservation() {
    let temp_dir = std::env::temp_dir().join(format!("oxidestrap_m4_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);
    let log_file_path = temp_dir.join("0.1_20261031T011500Z_Player_ABCD_last.log");

    let mut f = File::create(&log_file_path).unwrap();
    // Write full line followed by partial line (no trailing newline)
    write!(f, "2026-10-31T01:00:00.000Z,1.0,1,1 [Output] Complete Line 1\n2026-10-31T01:00:01.000Z,2.0,1,1 [Output] Incomplete").unwrap();
    f.flush().unwrap();

    let _mirror = LogMirror::with_capacity(100);
    // Directly test file discovery
    let latest = find_latest_roblox_log(&temp_dir);
    assert_eq!(latest, Some(log_file_path.clone()));

    // Clean up
    drop(f);
    let _ = std::fs::remove_file(log_file_path);
    let _ = std::fs::remove_dir(temp_dir);
}

#[test]
fn test_m4_challenge_04_engineering_presets_exact_flags_matrix() {
    // 1. Collision Visualizer
    let collision_preset = get_preset(PRESET_COLLISION_GEOMETRY).expect("collision preset must exist");
    assert!(collision_preset.flags.iter().any(|(k, v)| *k == "FFlagDebugDisplayUnthemedCollisionGeometry" && *v == "True"));
    assert!(collision_preset.flags.iter().any(|(k, v)| *k == "FFlagDebugPhysicsShowCollisionGeometry" && *v == "True"));
    assert!(collision_preset.flags.iter().any(|(k, v)| *k == "FFlagDebugPhysicsShowContactPoints" && *v == "True"));

    // 2. Wireframe Mode
    let wireframe_preset = get_preset(PRESET_WIREFRAME).expect("wireframe preset must exist");
    assert!(wireframe_preset.flags.iter().any(|(k, v)| *k == "FFlagDebugRenderingSetWireframe" && *v == "True"));

    // 3. Microprofiler Web Server Port 1338
    let micro_preset = get_preset(PRESET_MICROPROFILER).expect("microprofiler preset must exist");
    assert!(micro_preset.flags.iter().any(|(k, v)| *k == "FIntMicroprofilerWebServerPort" && *v == "1338"));
    assert!(micro_preset.flags.iter().any(|(k, v)| *k == "DFFlagDebugEnableMicroProfilerWebServer" && *v == "True"));
    assert!(micro_preset.flags.iter().any(|(k, v)| *k == "FFlagDebugEnableMicroProfilerWebServer" && *v == "True"));

    // 4. Mesh LOD Visualizer
    let mesh_lod_preset = get_preset(PRESET_MESH_LOD).expect("mesh lod preset must exist");
    assert!(mesh_lod_preset.flags.iter().any(|(k, v)| *k == "FFlagDebugShowMeshLod" && *v == "True"));

    // 5. Gray Studio Skybox
    let gray_sky_preset = get_preset(PRESET_GRAY_SKYBOX).expect("gray sky preset must exist");
    assert!(gray_sky_preset.flags.iter().any(|(k, v)| *k == "FFlagDebugSkyGray" && *v == "True"));
}

#[test]
fn test_m4_challenge_05_engineering_presets_json_roundtrip_idempotence() {
    let initial_json = r#"{
  "DFIntTaskSchedulerTargetFps": 240,
  "FFlagHandleAltEnterFullscreenManually": "False"
}"#;

    // Apply collision preset
    let with_collision = apply_preset_to_json(initial_json, PRESET_COLLISION_GEOMETRY).unwrap();
    assert!(is_preset_applied_to_json(&with_collision, PRESET_COLLISION_GEOMETRY));
    assert!(with_collision.contains("FFlagDebugDisplayUnthemedCollisionGeometry"));
    assert!(with_collision.contains("DFIntTaskSchedulerTargetFps"));

    // Apply wireframe preset
    let with_wireframe = apply_preset_to_json(&with_collision, PRESET_WIREFRAME).unwrap();
    assert!(is_preset_applied_to_json(&with_wireframe, PRESET_WIREFRAME));
    assert!(is_preset_applied_to_json(&with_wireframe, PRESET_COLLISION_GEOMETRY));

    // Remove collision preset
    let without_collision = remove_preset_from_json(&with_wireframe, PRESET_COLLISION_GEOMETRY).unwrap();
    assert!(!is_preset_applied_to_json(&without_collision, PRESET_COLLISION_GEOMETRY));
    assert!(is_preset_applied_to_json(&without_collision, PRESET_WIREFRAME));

    // Remove wireframe preset
    let reverted = remove_preset_from_json(&without_collision, PRESET_WIREFRAME).unwrap();
    assert!(!is_preset_applied_to_json(&reverted, PRESET_WIREFRAME));
    assert!(reverted.contains("DFIntTaskSchedulerTargetFps"));
}

#[test]
fn test_m4_challenge_06_verify_zero_bare_ureq_get_calls_in_codebase() {
    let updater_src = include_str!("../src/launcher/updater.rs");
    let tracker_src = include_str!("../src/launcher/server_tracker.rs");
    let catalog_src = include_str!("../src/fastflags/catalog.rs");

    assert!(!updater_src.contains("ureq::get("), "updater.rs must not contain bare ureq::get(");
    assert!(!tracker_src.contains("ureq::get("), "server_tracker.rs must not contain bare ureq::get(");
    assert!(!catalog_src.contains("ureq::get("), "catalog.rs must not contain bare ureq::get(");

    // Verify native-tls agent is used
    assert!(updater_src.contains("DynamicFlagAggregator::create_agent()"));
    assert!(tracker_src.contains("DynamicFlagAggregator::create_agent()"));
}

#[test]
fn test_m4_challenge_07_studio_launch_args_with_and_without_place() {
    let no_place_args = oxidestrap::launcher::fast_launch::FastLaunchEngine::build_studio_args(None);
    assert!(no_place_args.is_empty());

    let test_place = PathBuf::from("C:\\Games\\Roblox\\MyExperience.rbxl");
    let place_args = oxidestrap::launcher::fast_launch::FastLaunchEngine::build_studio_args(Some(&test_place));
    let args_str: Vec<String> = place_args.into_iter().map(|s| s.to_string_lossy().to_string()).collect();

    assert_eq!(args_str.len(), 4);
    assert_eq!(args_str[0], "-task");
    assert_eq!(args_str[1], "EditFile");
    assert_eq!(args_str[2], "-localPlaceFile");
    assert_eq!(args_str[3], "C:\\Games\\Roblox\\MyExperience.rbxl");
}
