//! OxideStrap Milestone M2 Roblox Studio Empirical Challenge Test Suite
//!
//! Rigorous empirical testing and stress testing of:
//! 1. Real Windows environment discovery of Roblox Studio on host system.
//! 2. Candidate directory enumeration (`RobloxUpdater::get_all_installed_studio_dirs`) invariant verification.
//! 3. AppSettings.xml corruption healing in Studio directories (`RobloxUpdater::ensure_app_settings_xml`).
//! 4. Registry shell command string parsing and executable extraction (`extract_exe_from_command`).
//! 5. Place file argument generation matrix (.rbxl, .rbxlx, spaces, unicode, special chars, relative, UNC).
//! 6. FastFlag injection into Studio directories (preservation of user flags, atomic write, valid JSON).
//! 7. StudioLaunchEngine and FastLaunchEngine interface contract compliance.

use std::ffi::OsString;
use std::fs;
use std::path::Path;

use oxidestrap::config::{AppConfig, Paths};
use oxidestrap::fastflags::manager::FastFlagManager;
use oxidestrap::launcher::fast_launch::{FastLaunchEngine, StudioLaunchEngine};
use oxidestrap::launcher::process::{
    acquire_process_test_lock, set_mock_roblox_pids, set_test_safety_guard,
};
use oxidestrap::launcher::updater::{extract_exe_from_command, RobloxUpdater};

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
        let pid_sb = std::env::temp_dir().join(format!("oxidestrap_test_sandbox_{}", std::process::id()));
        let _ = fs::remove_dir_all(&pid_sb);
        set_mock_roblox_pids(None);
        set_test_safety_guard(false);
    }
}

/// Challenge 1: Verify real Windows environment discovers Roblox Studio on this machine
#[test]
fn test_challenge_01_real_windows_studio_discovery() {
    let _pg = ProcessGuard::new();

    let expected_dir = Paths::local_app_data().join("Roblox Studio");
    let expected_exe = expected_dir.join("RobloxStudioBeta.exe");

    if expected_exe.is_file() {
        println!("[CHALLENGE] Discovered live Studio on host at: {:?}", expected_exe);

        // Discovery engine must locate it
        let studio_opt = RobloxUpdater::find_local_studio();
        assert!(
            studio_opt.is_some(),
            "RobloxUpdater::find_local_studio() must discover the live installation"
        );

        let studio = studio_opt.unwrap();
        assert!(studio.exe_path.is_file(), "Discovered exe must be a real file");
        assert!(studio.version_dir.is_dir(), "Discovered version dir must be a directory");
        assert!(
            !studio.version_name.is_empty(),
            "Discovered version name must not be empty"
        );

        // AppSettings.xml must exist and be valid in the discovered version directory
        let app_settings = studio.version_dir.join("AppSettings.xml");
        assert!(
            app_settings.is_file(),
            "AppSettings.xml must exist in discovered Studio directory"
        );
        let xml_content = fs::read_to_string(&app_settings).expect("Must read AppSettings.xml");
        assert!(
            xml_content.contains("<ContentFolder>content</ContentFolder>"),
            "AppSettings.xml must have valid ContentFolder tag"
        );
        assert!(
            xml_content.contains("<BaseUrl>http://www.roblox.com</BaseUrl>"),
            "AppSettings.xml must have valid BaseUrl tag"
        );
    } else {
        println!("[CHALLENGE] Live RobloxStudioBeta.exe not present at standard path; skipping host path assert.");
    }
}

/// Challenge 2: Verify candidate directory enumeration invariants
#[test]
fn test_challenge_02_candidate_directories_invariants() {
    let _pg = ProcessGuard::new();

    let candidates = RobloxUpdater::get_all_installed_studio_dirs();
    println!("[CHALLENGE] Discovered {} candidate Studio directories", candidates.len());

    // Invariant 1: Every candidate directory returned MUST contain a real RobloxStudioBeta.exe
    for dir in &candidates {
        let exe = dir.join("RobloxStudioBeta.exe");
        assert!(
            exe.is_file(),
            "Candidate directory {:?} must contain a real RobloxStudioBeta.exe",
            dir
        );
    }

    // Invariant 2: No duplicates in candidate directories
    let mut deduped = candidates.clone();
    deduped.sort();
    deduped.dedup();
    assert_eq!(
        candidates.len(),
        deduped.len(),
        "RobloxUpdater::get_all_installed_studio_dirs() must not contain duplicate paths"
    );
}

/// Challenge 3: Healing corrupt, missing, and zero-byte AppSettings.xml in Studio dir
#[test]
fn test_challenge_03_app_settings_xml_healing() {
    let _pg = ProcessGuard::new();

    let temp_dir = std::env::temp_dir().join(format!("test_m2_challenge_xml_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir).unwrap();

    let xml_path = temp_dir.join("AppSettings.xml");

    // Case 1: File is completely missing
    assert!(!xml_path.exists());
    let res = RobloxUpdater::ensure_app_settings_xml(&temp_dir);
    assert!(res.is_ok(), "ensure_app_settings_xml must succeed on missing file");
    assert!(xml_path.is_file());
    let content = fs::read_to_string(&xml_path).unwrap();
    assert!(content.contains("<ContentFolder>content</ContentFolder>"));
    assert!(content.contains("<BaseUrl>http://www.roblox.com</BaseUrl>"));

    // Case 2: File is 0 bytes (empty)
    fs::write(&xml_path, "").unwrap();
    assert_eq!(fs::metadata(&xml_path).unwrap().len(), 0);
    let res = RobloxUpdater::ensure_app_settings_xml(&temp_dir);
    assert!(res.is_ok(), "ensure_app_settings_xml must succeed on empty file");
    let content = fs::read_to_string(&xml_path).unwrap();
    assert!(content.contains("<ContentFolder>content</ContentFolder>"));

    // Case 3: File is corrupted XML without <ContentFolder>
    fs::write(&xml_path, "<Corrupted><GarbageTag>XYZ</GarbageTag></Corrupted>").unwrap();
    let res = RobloxUpdater::ensure_app_settings_xml(&temp_dir);
    assert!(res.is_ok(), "ensure_app_settings_xml must heal corrupted content");
    let content = fs::read_to_string(&xml_path).unwrap();
    assert!(content.contains("<ContentFolder>content</ContentFolder>"));

    let _ = fs::remove_dir_all(&temp_dir);
}

/// Challenge 4: Registry command string parsing and executable extraction
#[test]
fn test_challenge_04_registry_command_extraction_matrix() {
    let _pg = ProcessGuard::new();

    let temp_dir = std::env::temp_dir().join(format!("test_m2_challenge_cmd_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir).unwrap();

    let real_exe = temp_dir.join("RobloxStudioBeta.exe");
    fs::write(&real_exe, b"MZ_MOCK").unwrap();

    // Matrix Case 1: Quoted path with %1 argument
    let cmd1 = format!("\"{}\" %1", real_exe.to_string_lossy());
    assert_eq!(extract_exe_from_command(&cmd1), Some(real_exe.clone()));

    // Matrix Case 2: Quoted path with multiple flags
    let cmd2 = format!("\"{}\" -task EditFile -localPlaceFile \"C:\\test.rbxl\"", real_exe.to_string_lossy());
    assert_eq!(extract_exe_from_command(&cmd2), Some(real_exe.clone()));

    // Matrix Case 3: Leading / trailing whitespace around quotes
    let cmd3 = format!("   \"{}\"   %1  ", real_exe.to_string_lossy());
    assert_eq!(extract_exe_from_command(&cmd3), Some(real_exe.clone()));

    // Matrix Case 4: Unquoted path without spaces
    let unquoted_dir = temp_dir.join("NoSpaces");
    fs::create_dir_all(&unquoted_dir).unwrap();
    let unquoted_exe = unquoted_dir.join("Studio.exe");
    fs::write(&unquoted_exe, b"MZ_UNQUOTED").unwrap();
    let cmd4 = format!("{} %1", unquoted_exe.to_string_lossy());
    assert_eq!(extract_exe_from_command(&cmd4), Some(unquoted_exe));

    // Matrix Case 5: Non-existent executable path returns None
    let fake_cmd = "\"C:\\NonExistentPath_xyz123\\FakeStudio.exe\" %1";
    assert_eq!(extract_exe_from_command(fake_cmd), None);

    // Matrix Case 6: Empty and whitespace strings return None
    assert_eq!(extract_exe_from_command(""), None);
    assert_eq!(extract_exe_from_command("   "), None);

    // Matrix Case 7: Malformed input (single quote, special chars) does not crash
    assert_eq!(extract_exe_from_command("\"incomplete quote"), None);
    assert_eq!(extract_exe_from_command("<>|?*!@#$%^&*()"), None);

    let _ = fs::remove_dir_all(&temp_dir);
}

/// Challenge 5: Place argument generation matrix
#[test]
fn test_challenge_05_place_argument_generation_matrix() {
    // Sub-case A: None produces empty arguments vector
    let args_none = FastLaunchEngine::build_studio_args(None);
    assert!(args_none.is_empty(), "Empty place path must produce empty arguments");
    assert_eq!(StudioLaunchEngine::build_args(None), args_none);

    // Test cases matrix for place paths
    let test_paths = [
        // Standard .rbxl
        (r"C:\Roblox\Places\StartPlace.rbxl", ".rbxl standard"),
        // Standard .rbxlx (XML place file format)
        (r"C:\Roblox\Places\MainWorld.rbxlx", ".rbxlx XML place format"),
        // Path with spaces
        (r"C:\Users\Admin\Documents\Roblox Projects\Mega Island 2026.rbxl", "Path with spaces"),
        // Unicode paths (Japanese, Cyrillic, Chinese)
        (r"C:\Roblox\日本語\場所.rbxl", "Unicode Japanese path"),
        (r"C:\Users\Admin\Мои_Игры\Карта.rbxlx", "Unicode Cyrillic path"),
        (r"C:\Roblox\项目\游戏.rbxl", "Unicode Chinese path"),
        // Special shell metacharacters
        (r"C:\Roblox\Map&Run^Test(1)[2]!@#$%+-=.rbxl", "Shell metacharacters"),
        // Deeply nested with dots
        (r"C:\Dev\Proj.1.2\Build.v3\Place.dev.rbxlx", "Dots in path"),
        // Relative paths
        (r".\places\island.rbxl", "Relative dot path"),
        (r"..\shared\base.rbxlx", "Relative parent path"),
        // Forward slash paths
        ("C:/Users/Admin/Documents/game.rbxl", "Forward slash path"),
        // UNC path format
        (r"\\localhost\c$\Games\test.rbxl", "UNC path"),
    ];

    for (raw_path, description) in test_paths {
        let path = Path::new(raw_path);
        let args = FastLaunchEngine::build_studio_args(Some(path));

        assert_eq!(
            args.len(),
            4,
            "Argument list must contain exactly 4 tokens for {}",
            description
        );
        assert_eq!(args[0], OsString::from("-task"));
        assert_eq!(args[1], OsString::from("EditFile"));
        assert_eq!(args[2], OsString::from("-localPlaceFile"));
        assert_eq!(
            args[3],
            path.as_os_str(),
            "4th argument must match exact path as OsStr for {}",
            description
        );

        // Verify StudioLaunchEngine alias matches
        let alias_args = StudioLaunchEngine::build_args(Some(path));
        assert_eq!(
            alias_args, args,
            "StudioLaunchEngine::build_args must match FastLaunchEngine for {}",
            description
        );
    }
}

/// Challenge 6: FastFlag injection into Studio directory
#[test]
fn test_challenge_06_fastflag_injection_into_studio_directory() {
    let _pg = ProcessGuard::new();

    let temp_dir = std::env::temp_dir().join(format!("test_m2_challenge_fflag_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir).unwrap();

    let client_settings_dir = temp_dir.join("ClientSettings");
    fs::create_dir_all(&client_settings_dir).unwrap();
    let settings_file = client_settings_dir.join("ClientAppSettings.json");

    // Put pre-existing custom user flag to test flag preservation
    fs::write(
        &settings_file,
        r#"{"FFlagPreExistingUserCustom": "True", "DFIntTaskSchedulerTargetFps": 60}"#,
    )
    .unwrap();

    let mut config = AppConfig::default();
    config.target_fps = 240;
    config.custom_flags.insert("FFlagNewBoolean".to_string(), serde_json::json!("True"));
    config.custom_flags.insert("FStringNewString".to_string(), serde_json::json!("ActiveValue"));
    config.custom_flags.insert("DFIntNewInteger".to_string(), serde_json::json!(42));
    // Also insert an invalid boolean string that sanitizer should purge
    config.custom_flags.insert("FFlagInvalidCorrupted".to_string(), serde_json::json!("NotABoolean"));

    // Inject flags
    let write_res = FastFlagManager::apply_to_studio_version(&temp_dir, &config);
    assert!(write_res.is_ok(), "apply_to_studio_version must succeed");

    // Verify injected file
    assert!(settings_file.is_file(), "ClientAppSettings.json must exist");
    let content = fs::read_to_string(&settings_file).expect("Must read ClientAppSettings.json");
    let parsed: serde_json::Value = serde_json::from_str(&content).expect("JSON must be valid");

    assert_eq!(
        parsed["FFlagPreExistingUserCustom"],
        "True",
        "Pre-existing user flags must be preserved"
    );
    assert_eq!(
        parsed["DFIntTaskSchedulerTargetFps"],
        240,
        "Target FPS setting must be applied to Studio"
    );
    assert_eq!(
        parsed["FFlagNewBoolean"],
        "True",
        "Valid custom boolean flag must be applied to Studio"
    );
    assert_eq!(
        parsed["FStringNewString"],
        "ActiveValue",
        "Custom string flag must be applied to Studio"
    );
    assert_eq!(
        parsed["DFIntNewInteger"],
        42,
        "Custom integer flag must be applied to Studio"
    );
    assert!(
        parsed.get("FFlagInvalidCorrupted").is_none(),
        "Sanitizer must purge corrupt non-boolean values from FFlag* keys"
    );

    let _ = fs::remove_dir_all(&temp_dir);
}

/// Challenge 7: Unquoted command with spaces stress test
#[test]
fn test_challenge_07_unquoted_registry_command_with_spaces_behavior() {
    let _pg = ProcessGuard::new();

    let temp_dir = std::env::temp_dir().join(format!("test_m2_challenge_unquoted_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    let dir_with_spaces = temp_dir.join("Folder With Spaces");
    fs::create_dir_all(&dir_with_spaces).unwrap();

    let exe_path = dir_with_spaces.join("Studio.exe");
    fs::write(&exe_path, b"MZ_SPACES").unwrap();

    // Registry string missing quotes around a path with spaces:
    // e.g. "C:\Folder With Spaces\Studio.exe %1"
    let raw_unquoted_cmd = format!("{} %1", exe_path.to_string_lossy());
    let extracted = extract_exe_from_command(&raw_unquoted_cmd);

    // Document empirical behavior:
    // extract_exe_from_command uses split_whitespace().next() for unquoted strings.
    // If an unquoted path has spaces, split_whitespace takes only up to the first space.
    // Therefore, extracted will be None because the first token is not a file.
    // When properly quoted:
    let quoted_cmd = format!("\"{}\" %1", exe_path.to_string_lossy());
    assert_eq!(
        extract_exe_from_command(&quoted_cmd),
        Some(exe_path),
        "Quoted paths with spaces must be successfully extracted"
    );

    println!(
        "[CHALLENGE RESULT] Unquoted path with spaces extraction result: {:?}",
        extracted
    );

    let _ = fs::remove_dir_all(&temp_dir);
}
