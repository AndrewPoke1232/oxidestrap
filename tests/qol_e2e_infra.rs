//! Un-ignored Infrastructure & Harness Smoke Tests for OxideStrap 24 QoL E2E Suite (Milestone E2E-1).
//!
//! Run with: `cargo test --test qol_e2e_infra`

mod qol_common;

use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use oxidestrap::config::{AppConfig, AppState, Paths, ServerStatus};
use oxidestrap::launcher::gpu_driver::is_test_harness_active;
use oxidestrap::launcher::log_watcher::{
    find_latest_roblox_log_with_filter, parse_log_line, process_log_stream_line, LogLevel,
    LogTargetFilter,
};
use oxidestrap::launcher::process::{set_mock_roblox_pids, terminate_process_by_pid};
use oxidestrap::launcher::server_tracker::ActiveServerState;
use oxidestrap::mods::asset_manager::AssetModManager;
use oxidestrap::profiles::ProfileManager;

use qol_common::{
    acquire_env_lock, active_server_state_json, assert_json_fields, create_mod_pack,
    create_test_png, create_zip_fixture, create_zip_slip_fixture, default_config_json,
    default_state_json, format_roblox_log_line, has_zip_slip_risk, inspect_zip_for_traversal,
    list_zip_entries, merge_json_fields, read_all_zip_entries, read_env_var_locked,
    read_json_file, read_studio_flags_stripped, read_zip_entry, run_oxidestrap_cli,
    server_history_entry_json, valid_test_ogg_bytes, write_json_file, write_profile_json,
    write_roblox_log_file, write_studio_flags_json, QolTestSandbox,
};

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(1_700_000_000)
}

#[test]
fn test_qol_infra_01_sandbox_layout_isolation_and_drop_cleanup() {
    let captured_root: PathBuf;
    let real_local_app_data = read_env_var_locked("LOCALAPPDATA").map(PathBuf::from);

    {
        let sandbox = QolTestSandbox::with_prefix("infra_layout");
        captured_root = sandbox.root().to_path_buf();

        assert!(sandbox.root().is_dir());
        assert!(sandbox.local_app_data_dir().is_dir());
        assert!(sandbox.oxidestrap_dir().is_dir());
        assert!(sandbox.profiles_dir().is_dir());
        assert!(sandbox.mods_dir().is_dir());
        assert!(sandbox.mod_packs_dir().is_dir());
        assert!(sandbox.mods_content_dir().is_dir());
        assert!(sandbox.mods_client_settings_dir().is_dir());
        assert!(sandbox.roblox_dir().is_dir());
        assert!(sandbox.roblox_versions_dir().is_dir());
        assert!(sandbox.roblox_logs_dir().is_dir());
        assert!(sandbox.roblox_studio_dir().is_dir());
        assert!(sandbox.app_data_dir().is_dir());
        assert!(sandbox.user_profile_dir().is_dir());
        assert!(sandbox.temp_dir().is_dir());
        assert!(sandbox.program_files_dir().is_dir());
        assert!(sandbox.program_files_x86_dir().is_dir());

        // Verify sandbox never points at live %LocalAppData%\OxideStrap or %LocalAppData%\Roblox
        if let Some(ref live_lad) = real_local_app_data {
            assert_ne!(sandbox.local_app_data_dir(), *live_lad);
            assert_ne!(sandbox.oxidestrap_dir(), live_lad.join("OxideStrap"));
            assert_ne!(sandbox.roblox_dir(), live_lad.join("Roblox"));
        }

        // Verify fake player version provisions config/content dirs without creating real .exe files
        let ver_dir = sandbox.create_fake_player_version("version-qol-infra-001");
        assert!(ver_dir.join("AppSettings.xml").is_file());
        assert!(ver_dir.join("content").join("sounds").is_dir());
        assert!(ver_dir.join("content").join("fonts").is_dir());
        assert!(ver_dir.join("ClientSettings").is_dir());
        assert!(!ver_dir.join("RobloxPlayerBeta.exe").exists());
        assert!(!ver_dir.join("RobloxStudioBeta.exe").exists());
    }

    assert!(
        !captured_root.exists(),
        "QolTestSandbox Drop must clean up {:?}",
        captured_root
    );
}

#[test]
fn test_qol_infra_02_raii_process_guard_and_scoped_env_unwind_safety() {
    let expected_host_lad = read_env_var_locked("LOCALAPPDATA");
    let sandbox = QolTestSandbox::with_prefix("infra_guards");

    // Verify normal guard behavior
    {
        let _proc_guard = sandbox.enter_process_guard();
        let _env_guard = sandbox.enter_in_process_env();

        assert!(
            is_test_harness_active(),
            "In-process integration test under deps/ must report is_test_harness_active() == true"
        );
        assert_eq!(Paths::oxidestrap_dir(), sandbox.oxidestrap_dir());
        assert_eq!(Paths::roblox_dir(), sandbox.roblox_dir());
        assert_eq!(Paths::profiles_dir(), sandbox.profiles_dir());
        assert_eq!(Paths::mod_packs_dir(), sandbox.mod_packs_dir());

        // Even if mock PIDs are set to other IDs, unauthorized PIDs and self PID must not be killed
        set_mock_roblox_pids(Some(vec![999_881]));
        assert!(!terminate_process_by_pid(123_456, 1));
        assert!(!terminate_process_by_pid(std::process::id(), 1));

        // Simulate writing into PID-scoped test sandbox dir and ensure Drop removes it
        let pid_dir = QolTestSandbox::in_process_harness_sandbox_dir();
        fs::create_dir_all(&pid_dir).expect("create pid sandbox dir");
        fs::write(pid_dir.join("probe.txt"), b"ok").expect("write probe");
    }

    {
        let env_lock = acquire_env_lock();
        assert_eq!(env_lock.var_os("LOCALAPPDATA"), expected_host_lad);
        assert!(!QolTestSandbox::in_process_harness_sandbox_dir().exists());
    }

    // Verify RAII Drop cleanup across panic unwind
    let panic_res = catch_unwind(AssertUnwindSafe(|| {
        let _proc_guard = sandbox.enter_process_guard();
        let _env_guard = sandbox.enter_in_process_env();
        set_mock_roblox_pids(Some(vec![777_666]));
        panic!("intentional unwind check");
    }));
    assert!(panic_res.is_err());

    // Locks and env vars must be cleanly restored and non-poisoned after panic
    {
        let env_lock = acquire_env_lock();
        assert_eq!(env_lock.var_os("LOCALAPPDATA"), expected_host_lad);
        assert!(!QolTestSandbox::in_process_harness_sandbox_dir().exists());
    }
    {
        let _proc_guard_after = sandbox.enter_process_guard();
        let _env_guard_after = sandbox.enter_in_process_env();
        assert_eq!(Paths::oxidestrap_dir(), sandbox.oxidestrap_dir());
    }
}

#[test]
fn test_qol_infra_03_cli_help_sandboxed_zero_live_writes() {
    let sandbox = QolTestSandbox::with_prefix("infra_cli");

    let (out, live_config_mtime_before, live_config_mtime_after) = {
        let env_lock = acquire_env_lock();
        let live_oxidestrap_dir = env_lock
            .var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|p| p.join("OxideStrap"));
        let live_config_mtime_before = live_oxidestrap_dir
            .as_ref()
            .and_then(|d| fs::metadata(d.join("config.json")).ok())
            .and_then(|m| m.modified().ok());

        let out = run_oxidestrap_cli(&sandbox, &["--help"])
            .expect("Failed to execute CARGO_BIN_EXE_oxidestrap --help");

        // Ensure --help created zero config files in live %LocalAppData%\OxideStrap
        let live_config_mtime_after = live_oxidestrap_dir
            .as_ref()
            .and_then(|d| fs::metadata(d.join("config.json")).ok())
            .and_then(|m| m.modified().ok());

        (out, live_config_mtime_before, live_config_mtime_after)
    };

    assert!(
        out.success,
        "Expected --help to exit 0, got {:?}, stderr: {}",
        out.exit_code, out.stderr
    );
    assert_eq!(out.exit_code, Some(0));
    assert!(
        out.stdout.contains("OxideStrap"),
        "Expected stdout to contain 'OxideStrap', got:\n{}",
        out.stdout
    );
    assert!(
        out.stdout.contains("--sync-settings"),
        "Expected usage flags in --help output, got:\n{}",
        out.stdout
    );
    assert_eq!(live_config_mtime_before, live_config_mtime_after);
}

#[test]
fn test_qol_infra_04_json_schema_builders_and_serde_forward_compat() {
    let sandbox = QolTestSandbox::with_prefix("infra_json");

    // 1. AppConfig JSON + forward-compatible future QoL keys
    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("target_fps", json!(144)),
            ("ui_scale", json!(1.15)),
            ("compact_density", json!(true)),
            ("future_qol_unimplemented_flag", json!({"enabled": true})),
        ],
    );
    let cfg_path = sandbox.oxidestrap_dir().join("config.json");
    write_json_file(&cfg_path, &cfg_val).expect("write config.json");
    let read_cfg = read_json_file(&cfg_path).expect("read config.json");
    assert_json_fields(
        &read_cfg,
        &[
            ("target_fps", json!(144)),
            ("ui_scale", json!(1.15)),
            ("compact_density", json!(true)),
        ],
    );
    let parsed_cfg: AppConfig = serde_json::from_value(read_cfg)
        .expect("AppConfig with future unknown QoL fields must deserialize cleanly");
    assert_eq!(parsed_cfg.target_fps, 144);

    // 2. AppState + ServerHistoryEntry JSON + unknown future keys
    let mut state_val = default_state_json();
    let entry = server_history_entry_json(
        Some(1818),
        Some("job-infra-abc"),
        "128.116.50.10",
        "Ashburn, US",
        Some(34),
        1_700_000_123,
    );
    merge_json_fields(
        &mut state_val,
        &[
            ("server_history", json!([entry])),
            ("favorite_servers", json!(["job:job-infra-abc"])),
            (
                "server_notes",
                json!({"job:job-infra-abc": "Low-ping trading server"}),
            ),
            ("future_qol_state_field", json!(42)),
        ],
    );
    let state_path = sandbox.oxidestrap_dir().join("state.json");
    write_json_file(&state_path, &state_val).expect("write state.json");
    let read_state = read_json_file(&state_path).expect("read state.json");
    let parsed_state: AppState = serde_json::from_value(read_state)
        .expect("AppState with ServerHistoryEntry & future fields must deserialize cleanly");
    assert_eq!(parsed_state.server_history.len(), 1);
    assert_eq!(parsed_state.server_history[0].place_id, Some(1818));
    assert!(parsed_state.favorite_servers.contains("job:job-infra-abc"));

    // 3. Profile JSON round-trip via ProfileManager::load_profile_from
    let prof_path = write_profile_json(&sandbox.profiles_dir(), "Competitive", &cfg_val)
        .expect("write profile json");
    assert!(prof_path.is_file());
    let loaded_prof = ProfileManager::load_profile_from(
        &sandbox.profiles_dir(),
        "Competitive",
        &AppConfig::default(),
    )
    .expect("ProfileManager::load_profile_from should succeed");
    assert_eq!(loaded_prof.target_fps, 144);
    assert_eq!(loaded_prof.active_profile_name.as_deref(), Some("Competitive"));

    // 4. studio_flags.json comment stripping
    let studio_flags_path = sandbox.oxidestrap_dir().join("studio_flags.json");
    write_studio_flags_json(
        &studio_flags_path,
        &json!({"DFIntTaskSchedulerTargetFps": 120, "FFlagDebugForceFutureIsBrightPhase3": true}),
    )
    .expect("write studio_flags.json");
    let stripped_studio =
        read_studio_flags_stripped(&studio_flags_path).expect("read stripped studio flags");
    assert_json_fields(
        &stripped_studio,
        &[
            ("DFIntTaskSchedulerTargetFps", json!(120)),
            ("FFlagDebugForceFutureIsBrightPhase3", json!(true)),
        ],
    );

    // 5. active_server.json live PID round-trip via ActiveServerState::load()
    {
        let _env = sandbox.enter_in_process_env();
        let live_pid = std::process::id();
        let active_val = active_server_state_json(
            live_pid,
            "InGame",
            Some("128.116.50.10"),
            Some("Chicago, US"),
            Some(28),
            Some("job-active-01"),
            Some(4483381587),
            now_unix_secs(),
        );
        write_json_file(&Paths::server_state_file(), &active_val)
            .expect("write active_server.json");

        let loaded_active = ActiveServerState::load()
            .expect("ActiveServerState::load should load live-PID fixture");
        assert_eq!(loaded_active.status, ServerStatus::InGame);
        assert_eq!(loaded_active.ping_ms, Some(28));
        assert_eq!(loaded_active.place_id, Some(4483381587));
        assert!(loaded_active.sessions.contains_key(&live_pid));
    }
}

#[test]
fn test_qol_infra_05_zip_roundtrip_and_zip_slip_detection() {
    let sandbox = QolTestSandbox::with_prefix("infra_zip");

    // Clean backup/modpack archive round-trip
    let clean_zip = sandbox.root().join("clean_backup.zip");
    create_zip_fixture(
        &clean_zip,
        &[
            ("config.json", b"{\"target_fps\":240}"),
            ("mods/packs/CustomPack/content/sounds/ouch.ogg", b"OggS_payload"),
        ],
    )
    .expect("create clean zip");

    let entries = list_zip_entries(&clean_zip).expect("list zip entries");
    assert_eq!(
        entries,
        vec![
            "config.json".to_string(),
            "mods/packs/CustomPack/content/sounds/ouch.ogg".to_string()
        ]
    );
    assert_eq!(
        read_zip_entry(&clean_zip, "config.json").expect("read config.json"),
        b"{\"target_fps\":240}"
    );
    let all = read_all_zip_entries(&clean_zip).expect("read all entries");
    assert_eq!(all.len(), 2);
    assert!(
        inspect_zip_for_traversal(&clean_zip)
            .expect("inspect clean zip")
            .is_empty()
    );

    // Adversarial Zip-Slip archive
    let evil_zip = sandbox.root().join("zip_slip.zip");
    create_zip_slip_fixture(
        &evil_zip,
        &[
            ("../evil.txt", b"pwn1"),
            ("..\\evil_win.txt", b"pwn2"),
            ("/abs/evil.txt", b"pwn3"),
            ("C:\\temp\\evil.txt", b"pwn4"),
        ],
        &[("content/sounds/ouch.ogg", b"benign")],
    )
    .expect("create zip-slip fixture");

    assert!(has_zip_slip_risk("../evil.txt"));
    assert!(has_zip_slip_risk("..\\evil_win.txt"));
    assert!(has_zip_slip_risk("/abs/evil.txt"));
    assert!(has_zip_slip_risk("C:\\temp\\evil.txt"));
    assert!(!has_zip_slip_risk("content/sounds/ouch.ogg"));

    let flagged = inspect_zip_for_traversal(&evil_zip).expect("inspect zip-slip archive");
    assert_eq!(flagged.len(), 4);
    assert!(flagged.contains(&"../evil.txt".to_string()));
    assert!(flagged.contains(&"..\\evil_win.txt".to_string()));
}

#[test]
fn test_qol_infra_06_mod_pack_conflict_png_ogg_and_log_mirror_fixtures() {
    let sandbox = QolTestSandbox::with_prefix("infra_mods_logs");

    // 1. Valid .ogg + .png + conflicting mod packs
    let ogg = valid_test_ogg_bytes();
    assert!(ogg.len() >= 1024 && ogg.starts_with(b"OggS"));

    let pack_a = create_mod_pack(
        &sandbox.mod_packs_dir(),
        "PackAlpha",
        &[("sounds/ouch.ogg", &ogg)],
    );
    let _pack_b = create_mod_pack(
        &sandbox.mod_packs_dir(),
        "PackBeta",
        &[("sounds/ouch.ogg", &ogg)],
    );
    assert!(!AssetModManager::is_corrupt_placeholder(
        &pack_a.join("content").join("sounds").join("ouch.ogg")
    ));

    let png_path = sandbox.mods_content_dir().join("textures").join("cursor.png");
    create_test_png(&png_path, 32, 32).expect("create test PNG");
    assert!(fs::read(&png_path)
        .expect("read PNG")
        .starts_with(b"\x89PNG\r\n\x1a\n"));

    let (packs, conflicts) =
        AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &AppConfig::default());
    assert_eq!(packs.len(), 2);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].rel_path, "sounds/ouch.ogg");
    assert_eq!(conflicts[0].packs.len(), 2);

    // 2. LogMirror parsing & target log file discovery
    let player_lines = vec![
        format_roblox_log_line(
            "2026-12-02T02:00:00.100Z",
            1.000,
            "10a",
            "Info",
            "FLog::Output",
            "Menu idle chatter should be filtered out of game",
        ),
        format_roblox_log_line(
            "2026-12-02T02:00:01.200Z",
            2.200,
            "10a",
            "Info",
            "FLog::Network",
            "! Joining game 'abc' place 1818 at 128.116.50.10",
        ),
        format_roblox_log_line(
            "2026-12-02T02:00:02.300Z",
            3.300,
            "10a",
            "Warning",
            "FLog::Http",
            "Retrying asset fetch",
        ),
        format_roblox_log_line(
            "2026-12-02T02:00:03.400Z",
            4.400,
            "10a",
            "Error",
            "FLog::Output",
            "Script runtime error in workspace.Main",
        ),
    ];

    let player_log = write_roblox_log_file(
        &sandbox.roblox_logs_dir(),
        "0.650.0_20261202T020000Z_Player_12345_last.log",
        &player_lines,
    )
    .expect("write player log");

    let found_player =
        find_latest_roblox_log_with_filter(&sandbox.roblox_logs_dir(), LogTargetFilter::PlayerOnly)
            .expect("find player log");
    assert_eq!(found_player, player_log);

    let parsed_err = parse_log_line(&player_lines[3]);
    assert_eq!(parsed_err.level, LogLevel::Error);
    assert_eq!(parsed_err.channel, "[FLog::Output]");
    assert_eq!(parsed_err.message, "Script runtime error in workspace.Main");

    let mut in_game = false;
    assert!(
        process_log_stream_line(&player_lines[0], &mut in_game).is_none(),
        "Out-of-game [FLog::Output] must be suppressed"
    );
    let join_entry = process_log_stream_line(&player_lines[1], &mut in_game)
        .expect("Engine join line should be captured");
    assert!(in_game);
    assert!(join_entry.in_game);

    let warn_entry = process_log_stream_line(&player_lines[2], &mut in_game)
        .expect("Warning line should be captured");
    assert_eq!(warn_entry.level, LogLevel::Warning);
    assert_eq!(warn_entry.channel, "[FLog::Http]");

    let err_entry = process_log_stream_line(&player_lines[3], &mut in_game)
        .expect("In-game [FLog::Output] error should be captured");
    assert_eq!(err_entry.level, LogLevel::Error);
    assert!(err_entry.in_game);
}

#[test]
fn test_qol_infra_07_in_process_harness_guard_and_lock_order_enforcement() {
    let expected_host_lad = read_env_var_locked("LOCALAPPDATA");
    let sandbox = QolTestSandbox::with_prefix("infra_harness");

    // 1. Canonical combined InProcessHarnessGuard acquires ProcessGuard then ScopedLocalAppData
    {
        let _harness = sandbox.enter_in_process_harness();
        assert!(is_test_harness_active());
        assert_eq!(Paths::oxidestrap_dir(), sandbox.oxidestrap_dir());
        assert_eq!(Paths::roblox_dir(), sandbox.roblox_dir());
        assert!(!terminate_process_by_pid(123_456, 1));
    }

    {
        let env_lock = acquire_env_lock();
        assert_eq!(env_lock.var_os("LOCALAPPDATA"), expected_host_lad);
        assert!(!QolTestSandbox::in_process_harness_sandbox_dir().exists());
    }

    // 2. Wrong lock order (ScopedLocalAppData -> ProcessGuard) must fail fast with a clear panic
    //    instead of risking an ABBA deadlock.
    let wrong_order_res = catch_unwind(AssertUnwindSafe(|| {
        let _env = sandbox.enter_in_process_env();
        let _proc = sandbox.enter_process_guard();
    }));
    let panic_payload = wrong_order_res.expect_err("wrong lock order must panic");
    let panic_msg = if let Some(s) = panic_payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = panic_payload.downcast_ref::<String>() {
        s.clone()
    } else {
        String::new()
    };
    assert!(
        panic_msg.contains("Lock-order violation"),
        "Expected 'Lock-order violation' panic message, got: {:?}",
        panic_msg
    );

    // 3. Re-entrant QOL_ENV_LOCK acquisition on the same thread must also fail fast rather than self-deadlock
    let reentrant_res = catch_unwind(AssertUnwindSafe(|| {
        let _env_lock = acquire_env_lock();
        let _nested = read_env_var_locked("LOCALAPPDATA");
    }));
    let reentrant_payload = reentrant_res.expect_err("re-entrant env lock must panic");
    let reentrant_msg = if let Some(s) = reentrant_payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = reentrant_payload.downcast_ref::<String>() {
        s.clone()
    } else {
        String::new()
    };
    assert!(
        reentrant_msg.contains("Re-entrant QOL_ENV_LOCK"),
        "Expected 'Re-entrant QOL_ENV_LOCK' panic message, got: {:?}",
        reentrant_msg
    );

    // 4. After both unwinds, thread-local state and locks are clean and fully reusable
    {
        let env_lock = acquire_env_lock();
        assert_eq!(env_lock.var_os("LOCALAPPDATA"), expected_host_lad);
        assert!(!QolTestSandbox::in_process_harness_sandbox_dir().exists());
    }
    {
        let _harness_after = sandbox.enter_in_process_harness();
        assert_eq!(Paths::oxidestrap_dir(), sandbox.oxidestrap_dir());
    }
}
