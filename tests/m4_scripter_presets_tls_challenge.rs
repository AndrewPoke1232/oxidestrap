use std::fs;
use std::path::{Path, PathBuf};
use serde_json::Value;

use oxidestrap::config::AppConfig;
use oxidestrap::fastflags::catalog::DynamicFlagAggregator;
use oxidestrap::fastflags::manager::FastFlagManager;
use oxidestrap::fastflags::presets::*;
use oxidestrap::launcher::fast_launch::FastLaunchEngine;

// ============================================================================
// SUITE 1: SCRIPTER & ENGINEERING PRESETS - AST PRESERVATION & JSON ROUNDTRIP
// ============================================================================

#[test]
fn test_challenge_preset_definitions_and_flag_values() {
    let presets = [
        (PRESET_COLLISION_GEOMETRY, vec![
            ("FFlagDebugDisplayUnthemedCollisionGeometry", "True"),
            ("FFlagDebugPhysicsShowCollisionGeometry", "True"),
            ("FFlagDebugPhysicsShowContactPoints", "True"),
        ]),
        (PRESET_WIREFRAME, vec![
            ("FFlagDebugRenderingSetWireframe", "True"),
        ]),
        (PRESET_MICROPROFILER, vec![
            ("FIntMicroprofilerWebServerPort", "1338"),
            ("DFFlagDebugEnableMicroProfilerWebServer", "True"),
            ("FFlagDebugEnableMicroProfilerWebServer", "True"),
        ]),
        (PRESET_MESH_LOD, vec![
            ("FFlagDebugShowMeshLod", "True"),
        ]),
        (PRESET_GRAY_SKYBOX, vec![
            ("FFlagDebugSkyGray", "True"),
        ]),
    ];

    for (preset_id, expected_flags) in presets {
        let preset = get_preset(preset_id).unwrap_or_else(|| panic!("Preset '{}' must exist", preset_id));
        assert_eq!(preset.flags.len(), expected_flags.len(), "Flag count mismatch for preset '{}'", preset_id);
        for (k, v) in expected_flags {
            assert!(
                preset.flags.iter().any(|(pk, pv)| *pk == k && *pv == v),
                "Preset '{}' missing expected flag {}={}",
                preset_id, k, v
            );
        }
    }
}

#[test]
fn test_challenge_ast_preservation_complex_json() {
    // Rich JSON AST containing strings, numbers, booleans, nested objects, and arrays
    let initial_json = r#"{
  "CustomBooleanFlag": true,
  "CustomIntFlag": 1337,
  "CustomStringFlag": "OxideStrapCustom",
  "DFIntTaskSchedulerTargetFps": 2147483647,
  "FFlagDebugGraphicsPreferVulkan": true,
  "NestedMetadata": {
    "version": 1,
    "tags": ["alpha", "beta"]
  }
}"#;

    // 1. Inject Collision Preset
    let with_collision = apply_preset_to_json(initial_json, PRESET_COLLISION_GEOMETRY)
        .expect("Applying collision preset must succeed");

    let val1: Value = serde_json::from_str(&with_collision).expect("Must parse as valid JSON");
    assert_eq!(val1["CustomBooleanFlag"], Value::Bool(true));
    assert_eq!(val1["CustomIntFlag"], Value::Number(1337.into()));
    assert_eq!(val1["CustomStringFlag"], Value::String("OxideStrapCustom".to_string()));
    assert_eq!(val1["DFIntTaskSchedulerTargetFps"], Value::Number(2147483647.into()));
    assert_eq!(val1["FFlagDebugGraphicsPreferVulkan"], Value::Bool(true));
    assert_eq!(val1["NestedMetadata"]["version"], Value::Number(1.into()));
    assert_eq!(val1["NestedMetadata"]["tags"][0], Value::String("alpha".to_string()));

    // Verify injected flags
    assert_eq!(val1["FFlagDebugDisplayUnthemedCollisionGeometry"], Value::Bool(true));
    assert_eq!(val1["FFlagDebugPhysicsShowCollisionGeometry"], Value::Bool(true));
    assert_eq!(val1["FFlagDebugPhysicsShowContactPoints"], Value::Bool(true));

    // 2. Inject Microprofiler Preset (verifying Port 1338 is integer)
    let with_micro = apply_preset_to_json(&with_collision, PRESET_MICROPROFILER)
        .expect("Applying microprofiler preset must succeed");
    let val2: Value = serde_json::from_str(&with_micro).expect("Must parse as valid JSON");
    assert_eq!(val2["FIntMicroprofilerWebServerPort"], Value::Number(1338.into()));
    assert_eq!(val2["DFFlagDebugEnableMicroProfilerWebServer"], Value::Bool(true));
    assert_eq!(val2["FFlagDebugEnableMicroProfilerWebServer"], Value::Bool(true));
    // Prior flags still preserved
    assert_eq!(val2["CustomBooleanFlag"], Value::Bool(true));
    assert_eq!(val2["FFlagDebugDisplayUnthemedCollisionGeometry"], Value::Bool(true));

    // 3. Inject Wireframe Preset
    let with_wireframe = apply_preset_to_json(&with_micro, PRESET_WIREFRAME)
        .expect("Applying wireframe preset must succeed");
    let val3: Value = serde_json::from_str(&with_wireframe).expect("Must parse as valid JSON");
    assert_eq!(val3["FFlagDebugRenderingSetWireframe"], Value::Bool(true));

    // 4. Inject Mesh LOD Preset
    let with_mesh_lod = apply_preset_to_json(&with_wireframe, PRESET_MESH_LOD)
        .expect("Applying mesh LOD preset must succeed");
    let val4: Value = serde_json::from_str(&with_mesh_lod).expect("Must parse as valid JSON");
    assert_eq!(val4["FFlagDebugShowMeshLod"], Value::Bool(true));

    // All presets currently active
    assert!(is_preset_applied_to_json(&with_mesh_lod, PRESET_COLLISION_GEOMETRY));
    assert!(is_preset_applied_to_json(&with_mesh_lod, PRESET_MICROPROFILER));
    assert!(is_preset_applied_to_json(&with_mesh_lod, PRESET_WIREFRAME));
    assert!(is_preset_applied_to_json(&with_mesh_lod, PRESET_MESH_LOD));

    // 5. Remove presets selectively
    let removed_micro = remove_preset_from_json(&with_mesh_lod, PRESET_MICROPROFILER)
        .expect("Removing microprofiler preset must succeed");
    assert!(!is_preset_applied_to_json(&removed_micro, PRESET_MICROPROFILER));
    assert!(is_preset_applied_to_json(&removed_micro, PRESET_COLLISION_GEOMETRY));
    assert!(is_preset_applied_to_json(&removed_micro, PRESET_WIREFRAME));
    assert!(is_preset_applied_to_json(&removed_micro, PRESET_MESH_LOD));

    // 6. Remove all remaining presets
    let clean1 = remove_preset_from_json(&removed_micro, PRESET_COLLISION_GEOMETRY).unwrap();
    let clean2 = remove_preset_from_json(&clean1, PRESET_WIREFRAME).unwrap();
    let clean3 = remove_preset_from_json(&clean2, PRESET_MESH_LOD).unwrap();

    let final_val: Value = serde_json::from_str(&clean3).expect("Must parse as valid JSON");
    // Verify initial values completely intact
    assert_eq!(final_val["CustomBooleanFlag"], Value::Bool(true));
    assert_eq!(final_val["CustomIntFlag"], Value::Number(1337.into()));
    assert_eq!(final_val["CustomStringFlag"], Value::String("OxideStrapCustom".to_string()));
    assert_eq!(final_val["DFIntTaskSchedulerTargetFps"], Value::Number(2147483647.into()));
    assert_eq!(final_val["FFlagDebugGraphicsPreferVulkan"], Value::Bool(true));
    assert_eq!(final_val["NestedMetadata"]["version"], Value::Number(1.into()));

    // Verify all preset flags completely removed
    assert!(final_val.get("FFlagDebugDisplayUnthemedCollisionGeometry").is_none());
    assert!(final_val.get("FIntMicroprofilerWebServerPort").is_none());
    assert!(final_val.get("FFlagDebugRenderingSetWireframe").is_none());
    assert!(final_val.get("FFlagDebugShowMeshLod").is_none());
}

#[test]
fn test_challenge_presets_edge_cases_empty_whitespace_corrupt() {
    // 1. Empty string should produce valid JSON with preset
    let empty_applied = apply_preset_to_json("", PRESET_WIREFRAME).expect("Empty string should apply preset");
    assert!(is_preset_applied_to_json(&empty_applied, PRESET_WIREFRAME));
    let parsed: Value = serde_json::from_str(&empty_applied).unwrap();
    assert_eq!(parsed["FFlagDebugRenderingSetWireframe"], Value::Bool(true));

    // 2. Whitespace only should produce valid JSON
    let whitespace_applied = apply_preset_to_json("   \n\t  ", PRESET_MESH_LOD).expect("Whitespace should apply preset");
    assert!(is_preset_applied_to_json(&whitespace_applied, PRESET_MESH_LOD));

    // 3. Corrupt JSON must return Err and not panic
    let corrupt_res = apply_preset_to_json("NOT_JSON{{{", PRESET_WIREFRAME);
    assert!(corrupt_res.is_err(), "Corrupt JSON must return Err");

    // 4. Unknown preset id must return Err
    let unknown_res = apply_preset_to_json("{}", "non_existent_preset_xyz");
    assert!(unknown_res.is_err(), "Unknown preset ID must return Err");

    // 5. Removing from empty/whitespace returns "{}"
    let empty_removed = remove_preset_from_json("", PRESET_WIREFRAME).unwrap();
    assert_eq!(empty_removed.trim(), "{}");

    // 6. Non-object JSON inputs (array, number, string, null) must return Err gracefully
    assert!(apply_preset_to_json("[1, 2, 3]", PRESET_COLLISION_GEOMETRY).is_err());
    assert!(apply_preset_to_json("12345", PRESET_COLLISION_GEOMETRY).is_err());
    assert!(apply_preset_to_json("\"string_only\"", PRESET_COLLISION_GEOMETRY).is_err());
    assert!(apply_preset_to_json("null", PRESET_COLLISION_GEOMETRY).is_err());
    assert!(remove_preset_from_json("[1, 2, 3]", PRESET_COLLISION_GEOMETRY).is_err());
    assert!(remove_preset_from_json("null", PRESET_COLLISION_GEOMETRY).is_err());
}

#[test]
fn test_challenge_concurrent_multithreaded_preset_application() {
    let base_json = r#"{"DFIntTaskSchedulerTargetFps": 144, "OriginalCustom": "Persist"}"#;
    let mut handles = Vec::new();

    for thread_id in 0..16 {
        let base = base_json.to_string();
        handles.push(std::thread::spawn(move || {
            let preset = match thread_id % 4 {
                0 => PRESET_COLLISION_GEOMETRY,
                1 => PRESET_WIREFRAME,
                2 => PRESET_MICROPROFILER,
                _ => PRESET_MESH_LOD,
            };

            let applied = apply_preset_to_json(&base, preset).unwrap();
            assert!(is_preset_applied_to_json(&applied, preset));
            let unapplied = remove_preset_from_json(&applied, preset).unwrap();
            assert!(!is_preset_applied_to_json(&unapplied, preset));
            assert!(unapplied.contains("OriginalCustom"));
        }));
    }

    for h in handles {
        h.join().unwrap();
    }
}

#[test]
fn test_challenge_idempotence_and_no_op_removal() {
    let json = r#"{"FFlagExisting": "True"}"#;

    // Apply collision preset twice
    let once = apply_preset_to_json(json, PRESET_COLLISION_GEOMETRY).unwrap();
    let twice = apply_preset_to_json(&once, PRESET_COLLISION_GEOMETRY).unwrap();
    assert_eq!(once, twice, "Applying an already applied preset must be idempotent");

    // Remove a preset that was never applied
    let no_op = remove_preset_from_json(&once, PRESET_WIREFRAME).unwrap();
    let once_val: Value = serde_json::from_str(&once).unwrap();
    let no_op_val: Value = serde_json::from_str(&no_op).unwrap();
    assert_eq!(once_val, no_op_val, "Removing unapplied preset must not alter JSON content");
}

#[test]
fn test_challenge_studio_client_app_settings_injection() {
    let temp_dir = std::env::temp_dir().join(format!("oxidestrap_m4_studio_inject_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir).unwrap();

    let mut config = AppConfig::default();
    config.custom_flags.insert("CustomFlagStudio".to_string(), Value::String("Active".to_string()));

    let settings_path = FastFlagManager::apply_to_studio_version(&temp_dir, &config)
        .expect("apply_to_studio_version must succeed");

    assert!(settings_path.is_file());
    assert_eq!(settings_path, temp_dir.join("ClientSettings").join("ClientAppSettings.json"));

    let content = fs::read_to_string(&settings_path).unwrap();
    let parsed: serde_json::Map<String, Value> = serde_json::from_str(&content).unwrap();
    assert_eq!(parsed.get("CustomFlagStudio"), Some(&Value::String("Active".to_string())));

    // Cleanup
    let _ = fs::remove_dir_all(temp_dir);
}

// ============================================================================
// SUITE 2: DASHBOARD STUDIO LAUNCH & ARGUMENT FORMATTING
// ============================================================================

#[test]
fn test_challenge_studio_launch_argument_formatting_matrix() {
    // 1. None (Default launch) -> Empty argument list
    let empty_args = FastLaunchEngine::build_studio_args(None);
    assert!(empty_args.is_empty(), "Empty studio launch must have zero CLI args");

    // 2. Standard path
    let standard = PathBuf::from("C:\\Roblox\\MyGame.rbxl");
    let args = FastLaunchEngine::build_studio_args(Some(&standard));
    let args_str: Vec<String> = args.into_iter().map(|s| s.to_string_lossy().to_string()).collect();
    assert_eq!(args_str, vec!["-task", "EditFile", "-localPlaceFile", "C:\\Roblox\\MyGame.rbxl"]);

    // 3. XML Place file (.rbxlx)
    let xml_place = PathBuf::from("D:\\Workspace\\Roblox\\World.rbxlx");
    let xml_args = FastLaunchEngine::build_studio_args(Some(&xml_place));
    let xml_str: Vec<String> = xml_args.into_iter().map(|s| s.to_string_lossy().to_string()).collect();
    assert_eq!(xml_str, vec!["-task", "EditFile", "-localPlaceFile", "D:\\Workspace\\Roblox\\World.rbxlx"]);

    // 4. Paths with spaces and parenthesis
    let spaced = PathBuf::from("C:\\Users\\John Doe\\My Documents\\Roblox Places\\Mega Place (Final) v2.rbxl");
    let spaced_args = FastLaunchEngine::build_studio_args(Some(&spaced));
    let spaced_str: Vec<String> = spaced_args.into_iter().map(|s| s.to_string_lossy().to_string()).collect();
    assert_eq!(spaced_str.len(), 4);
    assert_eq!(spaced_str[0], "-task");
    assert_eq!(spaced_str[1], "EditFile");
    assert_eq!(spaced_str[2], "-localPlaceFile");
    assert_eq!(spaced_str[3], "C:\\Users\\John Doe\\My Documents\\Roblox Places\\Mega Place (Final) v2.rbxl");

    // 5. Paths with Unicode characters
    let unicode = PathBuf::from("C:\\Roblox\\ゲーム開発\\ワールド01.rbxl");
    let unicode_args = FastLaunchEngine::build_studio_args(Some(&unicode));
    let unicode_str: Vec<String> = unicode_args.into_iter().map(|s| s.to_string_lossy().to_string()).collect();
    assert_eq!(unicode_str.len(), 4);
    assert_eq!(unicode_str[3], "C:\\Roblox\\ゲーム開発\\ワールド01.rbxl");

    // 6. UNC Network Path
    let unc = PathBuf::from("\\\\nas\\roblox_shares\\team_game.rbxl");
    let unc_args = FastLaunchEngine::build_studio_args(Some(&unc));
    let unc_str: Vec<String> = unc_args.into_iter().map(|s| s.to_string_lossy().to_string()).collect();
    assert_eq!(unc_str.len(), 4);
    assert_eq!(unc_str[3], "\\\\nas\\roblox_shares\\team_game.rbxl");

    // 7. Relative Path
    let rel = PathBuf::from(".\\places\\local.rbxlx");
    let rel_args = FastLaunchEngine::build_studio_args(Some(&rel));
    let rel_str: Vec<String> = rel_args.into_iter().map(|s| s.to_string_lossy().to_string()).collect();
    assert_eq!(rel_str.len(), 4);
    assert_eq!(rel_str[3], ".\\places\\local.rbxlx");
}

#[test]
fn test_challenge_studio_launch_engine_missing_studio_graceful_error() {
    let fake_config = AppConfig::default();
    // In test environment, if Studio is not installed in standard registry/paths, launch_studio must return Err (not panic)
    let result = FastLaunchEngine::launch_studio(None, &fake_config);
    // Either it launched if Studio is installed or returned a descriptive Err
    match result {
        Ok(launch_res) => {
            assert!(launch_res.success);
        }
        Err(e) => {
            assert!(!e.is_empty(), "Error message must be non-empty");
            assert!(
                e.contains("Roblox Studio") || e.contains("not found"),
                "Error message should mention Studio or not found: {}", e
            );
        }
    }
}

// ============================================================================
// SUITE 3: UNIVERSAL TLS AGENT - ZERO BARE ureq::get AND NATIVE-TLS SCHANNEL
// ============================================================================

#[test]
fn test_challenge_zero_bare_ureq_calls_in_entire_codebase() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    
    fn scan_dir_for_bare_ureq(dir: &Path, violations: &mut Vec<String>) {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    scan_dir_for_bare_ureq(&path, violations);
                } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                    let content = fs::read_to_string(&path).unwrap_or_default();
                    for (line_idx, line) in content.lines().enumerate() {
                        let trimmed = line.trim();
                        // Ignore comments
                        if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*') {
                            continue;
                        }
                        if trimmed.contains("ureq::get(") {
                            violations.push(format!("{}:{}: bare ureq::get(: {}", path.display(), line_idx + 1, trimmed));
                        }
                        if trimmed.contains("ureq::post(") {
                            violations.push(format!("{}:{}: bare ureq::post(: {}", path.display(), line_idx + 1, trimmed));
                        }
                        if trimmed.contains("ureq::put(") {
                            violations.push(format!("{}:{}: bare ureq::put(: {}", path.display(), line_idx + 1, trimmed));
                        }
                        if trimmed.contains("ureq::delete(") {
                            violations.push(format!("{}:{}: bare ureq::delete(: {}", path.display(), line_idx + 1, trimmed));
                        }
                    }
                }
            }
        }
    }

    let mut violations = Vec::new();
    scan_dir_for_bare_ureq(&src_dir, &mut violations);

    assert!(
        violations.is_empty(),
        "Detected forbidden bare ureq HTTP call(s) in src/:\n{}",
        violations.join("\n")
    );
}

#[test]
fn test_challenge_dynamic_flag_aggregator_agent_creation_and_tls_config() {
    // 1. Verify create_agent builds without errors
    let agent_res = DynamicFlagAggregator::create_agent();
    assert!(agent_res.is_ok(), "create_agent() must succeed: {:?}", agent_res.err());

    let agent = agent_res.unwrap();

    // 2. Verify that network requests using the agent do not encounter "Unknown scheme" TLS errors
    // Query a known official Roblox endpoint or public HTTPS endpoint
    let test_url = "https://clientsettingscdn.roblox.com/v1/settings/application?applicationName=PCClientBootstrapper";
    let fetch_res = DynamicFlagAggregator::fetch_endpoint_with_agent(&agent, test_url);

    match fetch_res {
        Ok(flags) => {
            assert!(!flags.is_empty(), "PCClientBootstrapper should return flags");
            println!("[TLS Agent] Successfully fetched {} flags via native-tls Schannel", flags.len());
        }
        Err(e) => {
            // If offline, error might be DNS/timeout, but MUST NEVER be "Unknown scheme" or TLS configuration failure
            assert!(
                !e.contains("Unknown scheme"),
                "FATAL: TLS failed with Unknown Scheme error: {}", e
            );
            assert!(
                !e.contains("TlsConnector"),
                "FATAL: TlsConnector initialization error: {}", e
            );
            println!("[TLS Agent] Network fetch returned non-TLS error (likely offline): {}", e);
        }
    }
}
