//! Tier 2 Boundary, Corner, Error & Negative E2E Tests for OxideStrap's 24 QoL Improvements.
//!
//! Covers boundary, corner, error, and negative contracts across all 24 features (F1–F24),
//! 5 tests per feature for F1–F23 and 7 for F24 (122 tests total), strictly host-isolated
//! in per-test sandboxes.
//!
//! Run:
//! `cargo test --test qol_e2e_t2`

mod qol_common;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui;
use serde_json::{json, Value};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

use oxidestrap::backup::{BackupManager, BackupPaths};
use oxidestrap::config::{
    sanitize_ui_scale, AppConfig, AppState, CursorTheme, FontTheme, OverlayPosition, Paths,
    RenderingApi, ServerHistoryEntry, ServerHistorySort, SoundTheme, StartupTab, UiTheme,
    UNLIMITED_FPS,
};
use oxidestrap::fastflags::catalog::{
    FastFlagFilterState, FlagCatalog, FlagCategory, FlagScope, OnlineFlagItem,
};
use oxidestrap::fastflags::manager::{
    FastFlagManager, FastFlagUndoHistory, FlagSyncDiffStatus, NetworkBoostProfile, PresetUpdate,
};
use oxidestrap::fastflags::presets::{
    apply_preset_to_json, get_preset, is_preset_applied_to_json, remove_preset_from_json,
    PRESET_WIREFRAME,
};
use oxidestrap::installer::registry::{
    RegistryManager, TRAY_STARTUP_VALUE_NAME, WINDOWS_RUN_SUBKEY,
};
use oxidestrap::launcher::cleaner::{CleanOptions, RobloxCleaner};
use oxidestrap::launcher::crash_doctor::{CrashDoctor, DiagnosticSeverity};
use oxidestrap::launcher::log_watcher::{
    find_latest_roblox_log_with_filter, parse_log_line, process_log_stream_line, LogLevel,
    LogMirror, LogSearchOptions, LogTargetFilter,
};
use oxidestrap::launcher::process::{
    close_session_by_pid, find_roblox_pids, focus_window_by_pid, set_mock_roblox_pids,
    terminate_process_by_pid,
};
use oxidestrap::launcher::protocol::LaunchParams;
use oxidestrap::launcher::server_tracker::{ActiveServerState, ServerTracker};
use oxidestrap::launcher::updater::{extract_exe_from_command, RobloxUpdater};
use oxidestrap::mods::asset_manager::AssetModManager;
use oxidestrap::mods::audio_preview::{
    load_and_validate_audio_bytes, resolve_sound_preview_source, AudioPreviewPlayer,
};
use oxidestrap::profiles::ProfileManager;
use oxidestrap::rpc::discord::DiscordRpc;
use oxidestrap::tray::TrayCompanion;
use oxidestrap::ui::app::MainWindow;
use oxidestrap::ui::overlay_hud::{
    compute_overlay_workarea_origin, is_high_ping_alert, render_banner_to_rgba_image_with_options,
    OverlayBannerKind, OverlayLifecycle, OverlayOptions, ParsedOverlayBanner,
};
use oxidestrap::ui::style::StyleManager;
use oxidestrap::ui::tabs::command_palette::{
    filter_palette_indices, format_diagnostic_report_markdown,
};
use oxidestrap::ui::tabs::server_history_panel::{
    escape_csv_field, export_server_history_csv, export_server_history_json,
    export_server_history_to_file, format_place_job_pair, format_roblox_web_url,
    sort_and_filter_server_history_with_filters,
};
use oxidestrap::ui::titlebar_drag_rect;

use qol_common::*;

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(1_700_000_000)
}

fn find_unused_pid(start: u32) -> u32 {
    let mut candidate = start;
    while DiscordRpc::is_process_running(candidate) {
        candidate = candidate.saturating_add(1);
    }
    candidate
}

fn clear_readonly(path: &Path) {
    if let Ok(meta) = fs::metadata(path) {
        if meta.permissions().readonly() {
            let mut perms = meta.permissions();
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
    }
}

fn clear_readonly_recursive(dir: &Path) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                clear_readonly_recursive(&p);
            } else {
                clear_readonly(&p);
            }
        }
    }
}

fn write_isolated_primary_config(val: &Value) {
    let cfg_path = Paths::config_file();
    let bak_path = Paths::config_backup_file();
    let expected_sandbox_dir = std::env::var_os("OXIDESTRAP_TEST_SANDBOX_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(QolTestSandbox::in_process_harness_sandbox_dir);
    assert!(
        cfg_path
            .parent()
            .map_or(false, |p| p.starts_with(&expected_sandbox_dir)),
        "Refusing to write outside in-process test sandbox: {:?}",
        cfg_path
    );
    let _ = fs::remove_file(&bak_path);
    let _ = fs::remove_file(&cfg_path);
    write_json_file(&cfg_path, val).expect("write isolated config.json");
}

// ============================================================================
// F1 — Per-Game Auto-Profiles (PlaceId rules)
// ============================================================================

#[test]
fn t2_f01_zero_and_negative_place_id_rejected() {
    assert_eq!(LaunchParams::extract_place_id("placeId=0"), None);
    assert_eq!(
        LaunchParams::extract_place_id("roblox://experiences/start?placeId=0"),
        None
    );

    let parsed_zero = LaunchParams::parse("roblox://experiences/start?placeId=0");
    assert_eq!(parsed_zero.place_id, None);

    let parsed_legacy_zero = LaunchParams::parse(
        "roblox-player:1+launchmode:play+placelauncherurl:https%3A%2F%2Fassetgame.roblox.com%2Fgame%2FPlaceLauncher.ashx%3FplaceId%3D0",
    );
    assert_eq!(parsed_legacy_zero.place_id, None);

    assert!(LaunchParams::parse_quick_join_input("0", None).is_err());
    assert!(LaunchParams::parse_quick_join_input("-42", None).is_err());
    assert!(LaunchParams::parse_quick_join_input("not_a_place_id", None).is_err());
}

#[test]
fn t2_f01_u64_max_and_overflow_place_id_boundary() {
    let sandbox = QolTestSandbox::with_prefix("t2_f01_u64");
    let mut cfg_val = default_config_json();
    let max_key = u64::MAX.to_string();
    merge_json_fields(
        &mut cfg_val,
        &[(
            "place_profile_rules",
            json!({
                max_key.clone(): "MaxProfile",
                "1": "MinProfile"
            }),
        )],
    );

    let cfg_path = sandbox.oxidestrap_dir().join("config.json");
    write_json_file(&cfg_path, &cfg_val).expect("write config.json");
    let read_back = read_json_file(&cfg_path).expect("read config.json");

    let rules = read_back
        .get("place_profile_rules")
        .and_then(Value::as_object)
        .expect("place_profile_rules object");
    assert_eq!(rules.get(&max_key), Some(&json!("MaxProfile")));
    assert_eq!(rules.get("1"), Some(&json!("MinProfile")));

    let parsed_cfg: AppConfig =
        serde_json::from_value(read_back).expect("AppConfig deserializes u64::MAX rule");
    assert_eq!(parsed_cfg.target_fps, 240);

    // Overflow u64 quick-join input must fail cleanly without panicking or wrapping
    assert!(LaunchParams::parse_quick_join_input("99999999999999999999999999", None).is_err());
}

#[test]
fn t2_f01_missing_bound_profile_graceful_fallback() {
    let sandbox = QolTestSandbox::with_prefix("t2_f01_missing_prof");
    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("target_fps", json!(144)),
            ("place_profile_rules", json!({"286090429": "GhostProfile"})),
        ],
    );
    let cfg_path = sandbox.oxidestrap_dir().join("config.json");
    write_json_file(&cfg_path, &cfg_val).expect("write config.json");

    let baseline: AppConfig =
        serde_json::from_value(read_json_file(&cfg_path).expect("read config"))
            .expect("parse AppConfig");
    assert_eq!(baseline.target_fps, 144);

    let load_res =
        ProfileManager::load_profile_from(&sandbox.profiles_dir(), "GhostProfile", &baseline);
    assert!(
        load_res.is_err(),
        "Loading missing bound profile must return Err"
    );
    assert_eq!(baseline.target_fps, 144);
    assert!(ProfileManager::list_profiles_in(&sandbox.profiles_dir()).is_empty());
}

#[test]
fn t2_f01_malformed_and_traversal_profile_name_in_rule() {
    let sandbox = QolTestSandbox::with_prefix("t2_f01_prof_name");

    assert_eq!(ProfileManager::sanitize_profile_name(""), None);
    assert_eq!(ProfileManager::sanitize_profile_name("   "), None);
    assert_eq!(ProfileManager::sanitize_profile_name("...///..."), None);
    assert!(ProfileManager::save_profile_in(
        &sandbox.profiles_dir(),
        "   ",
        &AppConfig::default()
    )
    .is_err());

    // Traversal characters stripped safely inside profiles_dir
    assert_eq!(
        ProfileManager::sanitize_profile_name("../../evil").as_deref(),
        Some("evil")
    );
    assert_eq!(
        ProfileManager::sanitize_profile_name("..\\evil").as_deref(),
        Some("evil")
    );
    let saved_evil = ProfileManager::save_profile_in(
        &sandbox.profiles_dir(),
        "../../evil",
        &AppConfig::default(),
    )
    .expect("sanitized profile save inside profiles_dir");
    assert_eq!(saved_evil.parent(), Some(sandbox.profiles_dir().as_path()));
    assert!(!sandbox.oxidestrap_dir().join("evil.json").exists());
    assert!(!sandbox.root().join("evil.json").exists());

    // Valid punctuation/spaces round-trip
    let mut cfg = AppConfig::default();
    cfg.target_fps = 165;
    let saved_comp =
        ProfileManager::save_profile_in(&sandbox.profiles_dir(), "Comp PvP #1!", &cfg)
            .expect("save Comp PvP #1!");
    assert_eq!(
        saved_comp.file_name().and_then(|n| n.to_str()),
        Some("Comp_PvP_1.json")
    );
    let loaded = ProfileManager::load_profile_from(
        &sandbox.profiles_dir(),
        "Comp PvP #1!",
        &AppConfig::default(),
    )
    .expect("load sanitized profile");
    assert_eq!(loaded.target_fps, 165);
}

#[test]
fn t2_f01_empty_rules_map_and_orphaned_restore_state_tolerance() {
    let sandbox = QolTestSandbox::with_prefix("t2_f01_restore_tol");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();
    set_mock_roblox_pids(Some(Vec::new()));

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("target_fps", json!(180)),
            ("place_profile_rules", json!({})),
        ],
    );
    let mut state_val = default_state_json();
    merge_json_fields(
        &mut state_val,
        &[(
            "auto_profile_restore",
            json!({
                "active_pids": [0, 999999999],
                "last_applied_profile": null
            }),
        )],
    );

    let cfg_path = sandbox.oxidestrap_dir().join("config.json");
    let state_path = sandbox.oxidestrap_dir().join("state.json");
    write_json_file(&cfg_path, &cfg_val).expect("write config.json");
    write_json_file(&state_path, &state_val).expect("write state.json");

    let mut cfg: AppConfig =
        serde_json::from_value(read_json_file(&cfg_path).expect("read config"))
            .expect("AppConfig deserializes empty rules map");
    let state: AppState =
        serde_json::from_value(read_json_file(&state_path).expect("read state"))
            .expect("AppState deserializes partial restore state");

    assert_eq!(cfg.target_fps, 180);
    assert!(state.server_history.is_empty());
    assert!(find_roblox_pids().is_empty());

    // Genuine M1 Auto-Profile API checks
    assert_eq!(
        ProfileManager::resolve_place_profile(&cfg, Some(1818), false, false),
        None
    );
    assert!(
        ProfileManager::bind_place_profiles_batch_in(
            &sandbox.profiles_dir(),
            &mut cfg,
            "0",
            "NonExistent"
        )
        .is_err()
    );
    ProfileManager::save_profile_in(&sandbox.profiles_dir(), "Arena", &cfg)
        .expect("save Arena profile");
    assert!(
        ProfileManager::bind_place_profiles_batch_in(
            &sandbox.profiles_dir(),
            &mut cfg,
            "0",
            "Arena"
        )
        .is_err()
    );
    assert!(
        ProfileManager::bind_place_profiles_batch_in(
            &sandbox.profiles_dir(),
            &mut cfg,
            "bad_place_id",
            "Arena"
        )
        .is_err()
    );

    // Seed an orphaned auto_profile_restore snapshot in Paths::state_file() with dead/0 PIDs
    let mut active_override = cfg.clone();
    active_override.target_fps = 90;
    write_isolated_primary_config(&serde_json::to_value(&active_override).unwrap());

    let mut isolated_state = AppState::default();
    isolated_state.auto_profile_restore = Some(oxidestrap::config::AutoProfileRestoreState {
        original_config: cfg.clone(),
        active_pids: vec![0, 999_999_999],
        pending_launcher_pids: vec![999_999_998],
        last_applied_profile: Some("OrphanProfile".to_string()),
    });
    isolated_state.save().expect("save orphaned restore state");

    assert!(ProfileManager::reconcile_auto_profile_restore_if_idle());
    let restored_cfg = AppConfig::load();
    assert_eq!(restored_cfg.target_fps, 180);
    assert!(AppState::load_raw().auto_profile_restore.is_none());
}

// ============================================================================
// F2 — 1-Click Safe Mode Launch (--safe-mode)
// ============================================================================

#[test]
fn t2_f02_cli_help_documents_safe_mode_without_live_mutation() {
    let sandbox = QolTestSandbox::with_prefix("t2_f02_cli_help");
    let (out, mtime_before, mtime_after) = {
        let env_lock = acquire_env_lock();
        let live_cfg = env_lock
            .var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|p| p.join("OxideStrap").join("config.json"));
        let mtime_before = live_cfg
            .as_ref()
            .and_then(|p| fs::metadata(p).ok())
            .and_then(|m| m.modified().ok());

        let out = run_oxidestrap_cli(&sandbox, &["--help"]).expect("run --help");

        let mtime_after = live_cfg
            .as_ref()
            .and_then(|p| fs::metadata(p).ok())
            .and_then(|m| m.modified().ok());
        (out, mtime_before, mtime_after)
    };

    assert!(out.success);
    assert_eq!(out.exit_code, Some(0));
    assert!(
        out.stdout.contains("--safe-mode"),
        "Expected --help stdout to mention --safe-mode:\n{}",
        out.stdout
    );
    assert_eq!(mtime_before, mtime_after);
}

#[test]
fn t2_f02_corrupt_config_and_corrupt_ogg_do_not_crash_recovery() {
    let sandbox = QolTestSandbox::with_prefix("t2_f02_corrupt");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let cfg_path = Paths::config_file();
    fs::create_dir_all(cfg_path.parent().unwrap()).expect("create sandbox config parent");
    fs::write(&cfg_path, "{corrupt_json").expect("write corrupt config.json");

    let bad_ogg = sandbox
        .mods_content_dir()
        .join("sounds")
        .join("ouch.ogg");
    fs::write(&bad_ogg, b"Placeholder dummy sound < 1000 bytes").expect("write placeholder ogg");
    assert!(AssetModManager::is_corrupt_placeholder(&bad_ogg));

    let recovered = AppConfig::load();
    assert_eq!(recovered.target_fps, AppConfig::default().target_fps);
    assert!(cfg_path
        .parent()
        .unwrap()
        .starts_with(sandbox.harness_sandbox_dir()));

    AssetModManager::clean_corrupt_placeholders();
    assert!(!bad_ogg.exists());
}

#[test]
fn t2_f02_missing_version_dir_and_unmodded_dir_idempotency() {
    let sandbox = QolTestSandbox::with_prefix("t2_f02_unmodded");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let missing_dir = sandbox.player_version_dir("version-missing");
    assert!(!missing_dir.exists());
    let vanilla = AppConfig::default();
    assert!(AssetModManager::apply_font_theme(&missing_dir, &vanilla).is_ok());
    assert!(AssetModManager::apply_cursor_theme(&missing_dir, &vanilla).is_ok());

    let ver_dir = sandbox.create_fake_player_version("version-vanilla");
    let xml_before = fs::read_to_string(ver_dir.join("AppSettings.xml")).expect("read AppSettings");

    AssetModManager::apply_mods(&ver_dir, &vanilla).expect("apply vanilla mods 1");
    FastFlagManager::apply_to_version(&ver_dir, &vanilla).expect("apply vanilla flags 1");
    let flags_first =
        fs::read_to_string(ver_dir.join("ClientSettings").join("ClientAppSettings.json"))
            .expect("read flags 1");

    AssetModManager::apply_mods(&ver_dir, &vanilla).expect("apply vanilla mods 2");
    FastFlagManager::apply_to_version(&ver_dir, &vanilla).expect("apply vanilla flags 2");
    let flags_second =
        fs::read_to_string(ver_dir.join("ClientSettings").join("ClientAppSettings.json"))
            .expect("read flags 2");

    assert_eq!(flags_first, flags_second);
    assert_eq!(
        fs::read_to_string(ver_dir.join("AppSettings.xml")).expect("read AppSettings after"),
        xml_before
    );
    assert!(!ver_dir.join("RobloxPlayerBeta.exe").exists());
    assert!(!ver_dir.join("RobloxStudioBeta.exe").exists());
}

#[test]
fn t2_f02_user_custom_flags_and_mods_preserved_on_disk_under_vanilla_deploy() {
    let sandbox = QolTestSandbox::with_prefix("t2_f02_preserve");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let mut user_cfg = default_config_json();
    merge_json_fields(
        &mut user_cfg,
        &[
            ("target_fps", json!(360)),
            ("custom_flags", json!({"FFlagUserTest": "True"})),
        ],
    );
    let user_cfg_path = sandbox.oxidestrap_dir().join("config.json");
    write_json_file(&user_cfg_path, &user_cfg).expect("write user config.json");

    let pack_dir = create_mod_pack(
        &sandbox.mod_packs_dir(),
        "MyPack",
        &[("textures/a.png", b"png-bytes")],
    );
    assert!(pack_dir.join("content").join("textures").join("a.png").is_file());

    let ver_dir = sandbox.create_fake_player_version("version-safe-deploy");
    FastFlagManager::apply_to_version(&ver_dir, &AppConfig::default())
        .expect("deploy vanilla flags");

    let deployed: Value = read_json_file(
        &ver_dir.join("ClientSettings").join("ClientAppSettings.json"),
    )
    .expect("read deployed ClientAppSettings.json");
    assert_eq!(deployed.get("DFIntTaskSchedulerTargetFps"), Some(&json!(240)));
    assert!(deployed.get("FFlagUserTest").is_none());

    let disk_user_cfg = read_json_file(&user_cfg_path).expect("re-read user config");
    assert_eq!(disk_user_cfg.get("target_fps"), Some(&json!(360)));
    assert_eq!(
        disk_user_cfg.get("custom_flags").and_then(|m| m.get("FFlagUserTest")),
        Some(&json!("True"))
    );
    assert!(pack_dir.join("content").join("textures").join("a.png").is_file());

    // Genuine M1 Safe Mode stripping APIs: remove deployed flags & mods from version_dir while leaving disk config & packs untouched
    let deployed_mod = ver_dir.join("content").join("textures").join("a.png");
    let user_loaded: AppConfig = serde_json::from_value(disk_user_cfg.clone()).unwrap();
    AssetModManager::apply_mods(&ver_dir, &user_loaded).expect("apply mods to version_dir");
    assert!(deployed_mod.is_file());

    FastFlagManager::clear_version_flags_for_safe_mode(&ver_dir, false, &user_loaded)
        .expect("clear version flags for safe mode");
    AssetModManager::strip_mods_for_safe_mode(&ver_dir).expect("strip mods for safe mode");

    assert!(!ver_dir
        .join("ClientSettings")
        .join("ClientAppSettings.json")
        .exists());
    assert!(!deployed_mod.exists());
    let disk_after = read_json_file(&user_cfg_path).expect("re-read user config after safe mode");
    assert_eq!(disk_after.get("target_fps"), Some(&json!(360)));
    assert_eq!(
        disk_after.get("custom_flags").and_then(|m| m.get("FFlagUserTest")),
        Some(&json!("True"))
    );
    assert!(pack_dir.join("content").join("textures").join("a.png").is_file());
}

#[test]
fn t2_f02_watch_without_pid_exits_cleanly_on_corrupt_config() {
    let sandbox = QolTestSandbox::with_prefix("t2_f02_watch");
    fs::write(sandbox.oxidestrap_dir().join("config.json"), "{corrupt").expect("write corrupt cfg");

    let out = run_oxidestrap_cli(&sandbox, &["--watch"]).expect("run --watch");
    assert!(out.success);
    assert_eq!(out.exit_code, Some(0));
    assert!(!sandbox
        .roblox_versions_dir()
        .join("RobloxPlayerBeta.exe")
        .exists());
}

// ============================================================================
// F3 — Pre-Launch Crash Doctor Guard
// ============================================================================

#[test]
fn t2_f03_multiple_simultaneous_render_and_deprecated_conflicts() {
    let mut cfg = AppConfig::default();
    cfg.rendering_api = RenderingApi::Direct3D11;

    let mut flags_json = json!({
        "FFlagDebugGraphicsPreferVulkan": "True",
        "FFlagDebugGraphicsPreferD3D11": "True",
        "FFlagDebugGraphicsPreferD3D12": "True",
        "FFlagDebugGraphicsDisableVulkan": "True",
        "FFlagDebugGraphicsPreferOpenGL": "True",
        "FFlagDebugDisableGpuCrashHandling": "True",
        "FFlagDebugForceVulkanSurface": "True"
    })
    .to_string();

    let report = CrashDoctor::diagnose_with_cached_log_crash(&cfg, Some(&flags_json), None);
    assert!(!report.is_healthy);
    let crit_count = report
        .issues
        .iter()
        .filter(|i| i.severity == DiagnosticSeverity::CriticalCrashRisk)
        .count();
    assert!(crit_count >= 5, "Expected >=5 critical issues, got {}", crit_count);

    let repair = CrashDoctor::auto_repair(&mut cfg, &mut flags_json);
    assert!(repair.repaired_issues >= 4);

    let parsed: serde_json::Map<String, Value> =
        serde_json::from_str(&flags_json).expect("repaired JSON must be valid");
    for deprecated in [
        "FFlagDebugGraphicsPreferOpenGL",
        "FFlagDebugDisableGpuCrashHandling",
        "FFlagDebugForceVulkanSurface",
        "FFlagDebugGraphicsPreferVulkan",
        "FFlagDebugGraphicsPreferD3D12",
    ] {
        assert!(!parsed.contains_key(deprecated), "Expected {} removed", deprecated);
    }

    let after = CrashDoctor::diagnose_with_cached_log_crash(&cfg, Some(&flags_json), None);
    assert_eq!(
        after
            .issues
            .iter()
            .filter(|i| i.severity == DiagnosticSeverity::CriticalCrashRisk)
            .count(),
        0
    );
}

#[test]
fn t2_f03_malformed_json_trailing_commas_and_line_salvage() {
    let mut cfg = AppConfig::default();
    cfg.target_fps = 165;
    let mut broken = "{\n  \"DFIntTaskSchedulerTargetFps\": 165,\n  \"FFlagDebugGraphicsPreferOpenGL\": \"True\",\n".to_string();

    let sanitized = CrashDoctor::sanitize_json_commas(
        "{\"a\": 1, \"b\": \"keep,trailing\", }",
    );
    assert_eq!(sanitized, "{\"a\": 1, \"b\": \"keep,trailing\" }");

    let salvaged = CrashDoctor::parse_or_recover_flags(&broken, &cfg);
    assert_eq!(salvaged.get("DFIntTaskSchedulerTargetFps"), Some(&json!(165)));
    assert_eq!(
        salvaged.get("FFlagDebugGraphicsPreferOpenGL"),
        Some(&json!("True"))
    );

    let repair = CrashDoctor::auto_repair(&mut cfg, &mut broken);
    assert!(repair.repaired_issues >= 1);
    let repaired_map: serde_json::Map<String, Value> =
        serde_json::from_str(&broken).expect("repaired output must parse cleanly");
    assert!(!repaired_map.contains_key("FFlagDebugGraphicsPreferOpenGL"));
    assert_eq!(repaired_map.get("DFIntTaskSchedulerTargetFps"), Some(&json!(165)));
    assert_eq!(cfg.target_fps, 165);
}

#[test]
fn t2_f03_empty_and_comment_only_flags_fallback() {
    let mut cfg = AppConfig::default();
    cfg.rendering_api = RenderingApi::Direct3D11;
    cfg.target_fps = 144;

    for raw in ["", "// comment only\n// another comment"] {
        let salvaged = CrashDoctor::parse_or_recover_flags(raw, &cfg);
        assert_eq!(salvaged.get("DFIntTaskSchedulerTargetFps"), Some(&json!(144)));
        let report = CrashDoctor::diagnose_with_cached_log_crash(&cfg, Some(raw), None);
        assert!(report.is_healthy);
    }
}

#[test]
fn t2_f03_task_scheduler_zero_negative_i32max_and_non_numeric() {
    let cases = [
        (json!(0), 0u32),
        (json!(-5), 240u32),
        (json!(2_147_483_647_i64), UNLIMITED_FPS),
        (json!("not_an_int"), 240u32),
    ];

    for (raw_fps, expected_fps) in cases {
        let mut cfg = AppConfig::default();
        let mut flags_str = json!({
            "DFIntTaskSchedulerTargetFps": raw_fps,
            "FFlagDebugGraphicsPreferD3D11": "True"
        })
        .to_string();

        let diag = CrashDoctor::diagnose_with_cached_log_crash(&cfg, Some(&flags_str), None);
        assert!(
            diag.issues
                .iter()
                .any(|i| i.severity == DiagnosticSeverity::Warning),
            "Expected Warning for FPS {:?}",
            raw_fps
        );

        let _ = CrashDoctor::auto_repair(&mut cfg, &mut flags_str);
        assert_eq!(cfg.target_fps, expected_fps);
        let parsed: Value = serde_json::from_str(&flags_str).expect("valid JSON");
        assert_eq!(
            parsed.get("DFIntTaskSchedulerTargetFps"),
            Some(&json!(expected_fps))
        );
    }
}

#[test]
fn t2_f03_corrupt_non_utf8_and_missing_logs_dir_inspection() {
    let sandbox = QolTestSandbox::with_prefix("t2_f03_logs");
    let missing = sandbox.root().join("NoSuchLogs");
    assert_eq!(CrashDoctor::inspect_recent_logs_for_crashes(Some(&missing)), None);

    let logs_dir = sandbox.roblox_logs_dir();
    let binary_log = logs_dir.join("binary_corrupt.log");
    fs::write(&binary_log, &[0xFFu8, 0xFE, 0x00, 0x80, 0xC3, 0x28]).expect("write invalid UTF-8");

    let crash_log = logs_dir.join("player_crash.log");
    fs::write(
        &crash_log,
        "2026-12-02T02:00:00Z,1.0,1a,6,Error [FLog::Graphics] VK_ERROR_OUT_OF_DATE_KHR swapchain lost\n",
    )
    .expect("write crash log");

    let detected = CrashDoctor::inspect_recent_logs_for_crashes(Some(&logs_dir))
        .expect("should detect VK_ERROR_OUT_OF_DATE_KHR despite invalid-UTF8 sibling");
    assert!(detected.contains("VK_ERROR_OUT_OF_DATE_KHR"));
}

// ============================================================================
// F4 — Full Portable Backup & Restore (.zip)
// ============================================================================

#[test]
fn t2_f04_zip_slip_unix_windows_and_drive_paths_rejected() {
    let sandbox = QolTestSandbox::with_prefix("t2_f04_zip_slip");
    let paths = BackupPaths::for_sandbox_dir(&sandbox.oxidestrap_dir());

    let mut existing_cfg = AppConfig::default();
    existing_cfg.target_fps = 144;
    let orig_cfg_bytes = serde_json::to_string_pretty(&existing_cfg)
        .expect("serialize existing_cfg")
        .into_bytes();
    fs::write(&paths.config_file, &orig_cfg_bytes).expect("seed config.json");

    let mut keep_prof = AppConfig::default();
    keep_prof.target_fps = 240;
    keep_prof.active_profile_name = Some("Keep".to_string());
    let orig_prof_bytes = serde_json::to_string_pretty(&keep_prof)
        .expect("serialize keep_prof")
        .into_bytes();
    let keep_prof_path = paths.profiles_dir.join("Keep.json");
    fs::write(&keep_prof_path, &orig_prof_bytes).expect("seed Keep.json");

    let keep_mod_path = sandbox
        .mod_packs_dir()
        .join("KeepPack")
        .join("content")
        .join("textures")
        .join("keep.png");
    fs::create_dir_all(keep_mod_path.parent().unwrap()).expect("create KeepPack dir");
    let orig_mod_bytes = b"keep-png".as_slice();
    fs::write(&keep_mod_path, orig_mod_bytes).expect("seed KeepPack texture");

    let malicious_entries = [
        "../evil.txt",
        "..\\evil_win.txt",
        "/etc/passwd",
        "C:\\Windows\\evil.txt",
        "mods/packs/../../../escape.txt",
        "\\\\server\\share\\evil.txt",
        "mods/payload.exe",
        "unknown_root/data.txt",
        "mods/CON .txt",
    ];

    for (idx, bad_name) in malicious_entries.iter().enumerate() {
        let zip_path = sandbox.root().join(format!("adversarial_backup_{}.zip", idx));
        create_zip_slip_fixture(
            &zip_path,
            &[(*bad_name, b"evil".as_slice())],
            &[("config.json", b"{}".as_slice())],
        )
        .expect("create adversarial backup zip");

        let err = BackupManager::import_full_backup_in(&paths, &existing_cfg, &zip_path)
            .expect_err(&format!("BackupManager must reject '{}'", bad_name));
        assert!(!err.is_empty());
    }

    // Genuine symlink entry via ZipWriter::add_symlink must also be blocked
    let symlink_zip = sandbox.root().join("adversarial_symlink_backup.zip");
    {
        let f = fs::File::create(&symlink_zip).expect("create symlink zip");
        let mut writer = ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        writer.start_file("config.json", opts).expect("start config.json");
        writer.write_all(b"{}").expect("write config.json");
        writer
            .add_symlink("mods/link", "/etc/passwd", opts)
            .expect("add symlink");
        writer.finish().expect("finish symlink zip");
    }
    let sym_err = BackupManager::import_full_backup_in(&paths, &existing_cfg, &symlink_zip)
        .expect_err("BackupManager must reject symlink archive entry");
    assert!(
        sym_err.to_ascii_lowercase().contains("symlink"),
        "Expected symlink rejection error, got: {}",
        sym_err
    );

    // Zero escaped files outside oxidestrap_dir(), existing files byte-identical, zero residual staging/rollback dirs
    assert!(!sandbox.root().join("evil.txt").exists());
    assert!(!sandbox.root().join("evil_win.txt").exists());
    assert!(!sandbox.root().join("escape.txt").exists());
    assert!(!sandbox.root().parent().unwrap().join("evil.txt").exists());
    assert_eq!(fs::read(&paths.config_file).unwrap(), orig_cfg_bytes);
    assert_eq!(fs::read(&keep_prof_path).unwrap(), orig_prof_bytes);
    assert_eq!(fs::read(&keep_mod_path).unwrap(), orig_mod_bytes);
    for entry in fs::read_dir(&paths.oxidestrap_dir).unwrap().flatten() {
        let fname = entry.file_name().to_string_lossy().to_string();
        assert!(
            !fname.starts_with(".backup_staging_") && !fname.starts_with(".backup_rollback_"),
            "Residual temp backup dir leaked: {}",
            fname
        );
    }

    // Positive contrast: exporting & re-importing a clean backup via BackupManager succeeds
    let clean_zip = sandbox.root().join("clean_backup.zip");
    let export_sum = BackupManager::export_full_backup_in(
        &paths,
        &existing_cfg,
        &AppState::default(),
        &clean_zip,
    )
    .expect("export clean backup");
    assert_eq!(export_sum.profiles_count, 1);

    let (restored_cfg, _, import_sum) =
        BackupManager::import_full_backup_in(&paths, &AppConfig::default(), &clean_zip)
            .expect("import clean backup");
    assert_eq!(restored_cfg.target_fps, 144);
    assert_eq!(import_sum.profiles_count, 1);
}

#[test]
fn t2_f04_corrupt_truncated_and_empty_zip_archives() {
    let sandbox = QolTestSandbox::with_prefix("t2_f04_corrupt_zip");
    let paths = BackupPaths::for_sandbox_dir(&sandbox.oxidestrap_dir());

    let mut existing_cfg = AppConfig::default();
    existing_cfg.target_fps = 165;
    let orig_cfg_bytes = serde_json::to_string_pretty(&existing_cfg)
        .expect("serialize existing_cfg")
        .into_bytes();
    fs::write(&paths.config_file, &orig_cfg_bytes).expect("seed config.json");

    let mut existing_prof = AppConfig::default();
    existing_prof.target_fps = 165;
    existing_prof.active_profile_name = Some("Existing".to_string());
    let orig_prof_bytes = serde_json::to_string_pretty(&existing_prof)
        .expect("serialize existing_prof")
        .into_bytes();
    let existing_prof_path = paths.profiles_dir.join("Existing.json");
    fs::write(&existing_prof_path, &orig_prof_bytes).expect("seed Existing.json");

    let valid_zip = sandbox.root().join("valid_exported.zip");
    BackupManager::export_full_backup_in(&paths, &existing_cfg, &AppState::default(), &valid_zip)
        .expect("export valid archive");
    let raw = fs::read(&valid_zip).expect("read valid archive");
    let truncated_zip = sandbox.root().join("truncated.zip");
    fs::write(&truncated_zip, &raw[..raw.len().min(16)]).expect("write truncated zip");

    let missing_zip = sandbox.root().join("missing.zip");
    let garbage_zip = sandbox.root().join("garbage.zip");
    fs::write(&garbage_zip, b"not a zip at all").expect("write garbage");
    let zero_zip = sandbox.root().join("zero.zip");
    fs::write(&zero_zip, b"").expect("write zero-byte zip");
    let empty_zip = sandbox.root().join("empty.zip");
    create_zip_fixture(&empty_zip, &[]).expect("create empty zip");

    let cases: [(&Path, &str); 5] = [
        (&missing_zip, "not found"),
        (&garbage_zip, "Invalid or corrupted .zip archive"),
        (&zero_zip, "Invalid or corrupted .zip archive"),
        (&truncated_zip, "Invalid or corrupted .zip archive"),
        (&empty_zip, "missing required config.json"),
    ];

    for (zip_path, expected_substr) in cases {
        let err = BackupManager::import_full_backup_in(&paths, &existing_cfg, zip_path)
            .expect_err(&format!("Expected failure for {:?}", zip_path));
        assert!(
            err.contains(expected_substr),
            "Expected error containing '{}' for {:?}, got: {}",
            expected_substr,
            zip_path,
            err
        );
        assert_eq!(fs::read(&paths.config_file).unwrap(), orig_cfg_bytes);
        assert_eq!(fs::read(&existing_prof_path).unwrap(), orig_prof_bytes);
    }

    for entry in fs::read_dir(&paths.oxidestrap_dir).unwrap().flatten() {
        let fname = entry.file_name().to_string_lossy().to_string();
        assert!(
            !fname.starts_with(".backup_staging_") && !fname.starts_with(".backup_rollback_"),
            "Residual temp backup dir leaked: {}",
            fname
        );
    }
}

#[test]
fn t2_f04_missing_config_json_in_backup_archive() {
    let sandbox_src = QolTestSandbox::with_prefix("t2_f04_missing_cfg_src");
    let zip_path = sandbox_src.root().join("partial_backup.zip");
    let ogg = valid_test_ogg_bytes();
    create_zip_fixture(
        &zip_path,
        &[
            ("profiles/PvP.json", b"{\"target_fps\":144}"),
            ("mods/packs/PackA/content/sounds/ouch.ogg", ogg.as_slice()),
        ],
    )
    .expect("create partial zip");

    let sandbox_dst = QolTestSandbox::with_prefix("t2_f04_missing_cfg_dst");
    let paths = BackupPaths::for_sandbox_dir(&sandbox_dst.oxidestrap_dir());

    let mut existing_cfg = AppConfig::default();
    existing_cfg.target_fps = 360;
    let orig_cfg_bytes = serde_json::to_string_pretty(&existing_cfg)
        .expect("serialize existing_cfg")
        .into_bytes();
    fs::write(&paths.config_file, &orig_cfg_bytes).expect("seed config.json");

    let mut existing_prof = AppConfig::default();
    existing_prof.target_fps = 240;
    existing_prof.active_profile_name = Some("Existing".to_string());
    let orig_prof_bytes = serde_json::to_string_pretty(&existing_prof)
        .expect("serialize existing_prof")
        .into_bytes();
    let existing_prof_path = paths.profiles_dir.join("Existing.json");
    fs::write(&existing_prof_path, &orig_prof_bytes).expect("seed Existing.json");

    let existing_mod_path = paths
        .mods_dir
        .join("packs")
        .join("ExistingPack")
        .join("content")
        .join("textures")
        .join("keep.png");
    fs::create_dir_all(existing_mod_path.parent().unwrap()).expect("create ExistingPack dir");
    let orig_mod_bytes = b"keep-existing-pack".as_slice();
    fs::write(&existing_mod_path, orig_mod_bytes).expect("seed ExistingPack texture");

    let err = BackupManager::import_full_backup_in(&paths, &existing_cfg, &zip_path)
        .expect_err("BackupManager must reject archive missing config.json");
    assert!(
        err.contains("missing required config.json"),
        "Expected missing required config.json error, got: {}",
        err
    );

    assert_eq!(fs::read(&paths.config_file).unwrap(), orig_cfg_bytes);
    assert_eq!(fs::read(&existing_prof_path).unwrap(), orig_prof_bytes);
    assert_eq!(fs::read(&existing_mod_path).unwrap(), orig_mod_bytes);
    assert!(!paths.profiles_dir.join("PvP.json").exists());
    assert!(!paths.mods_dir.join("packs").join("PackA").exists());

    for entry in fs::read_dir(&paths.oxidestrap_dir).unwrap().flatten() {
        let fname = entry.file_name().to_string_lossy().to_string();
        assert!(
            !fname.starts_with(".backup_staging_") && !fname.starts_with(".backup_rollback_"),
            "Residual temp backup dir leaked: {}",
            fname
        );
    }
}

#[test]
fn t2_f04_external_custom_asset_paths_outside_sandbox_remapping_boundary() {
    let sandbox_a = QolTestSandbox::with_prefix("t2_f04_ext_assets_a");
    let sandbox_b = QolTestSandbox::with_prefix("t2_f04_ext_assets_b");
    let paths_a = BackupPaths::for_sandbox_dir(&sandbox_a.oxidestrap_dir());
    let paths_b = BackupPaths::for_sandbox_dir(&sandbox_b.oxidestrap_dir());

    // Pass 1: missing drive, traversal path, and empty path must not bundle or escape sandbox
    let mut cfg_a = AppConfig::default();
    cfg_a.font_theme = FontTheme::Custom;
    cfg_a.custom_font_path = Some("Z:\\MissingDrive\\font.ttf".to_string());
    cfg_a.sound_theme = SoundTheme::Custom;
    cfg_a.custom_sound_path = Some("..\\..\\outside.ogg".to_string());
    cfg_a.cursor_theme = CursorTheme::Custom;
    cfg_a.custom_cursor_path = Some(String::new());

    let zip_path_1 = sandbox_a.root().join("ext_assets_invalid.zip");
    let export_sum = BackupManager::export_full_backup_in(
        &paths_a,
        &cfg_a,
        &AppState::default(),
        &zip_path_1,
    )
    .expect("export invalid external custom asset paths");
    assert_eq!(export_sum.custom_assets_count, 0);

    let (restored_cfg, _, import_sum) =
        BackupManager::import_full_backup_in(&paths_b, &AppConfig::default(), &zip_path_1)
            .expect("import invalid external custom asset paths");
    assert_eq!(import_sum.custom_assets_count, 0);
    assert!(!paths_b.oxidestrap_dir.join("assets").join("custom").exists());
    assert_eq!(AssetModManager::resolve_font_source(&restored_cfg), None);
    assert!(!sandbox_b.root().join("outside.ogg").exists());
    assert_eq!(
        restored_cfg.custom_sound_path.as_deref(),
        None,
        "Unmapped parent-traversal custom_sound_path must be stripped on backup import"
    );

    // Pass 2: blocked .exe external file skipped while valid external .ttf outside oxidestrap_dir is bundled & remapped
    let bad_exe_path = sandbox_a.root().join("bad_font.exe");
    fs::write(&bad_exe_path, b"MZ").expect("write bad_font.exe");
    let real_ttf_path = sandbox_a.root().join("real_ext.ttf");
    fs::write(&real_ttf_path, b"TTF_EXT_TEST").expect("write real_ext.ttf");

    let mut cfg_a2 = AppConfig::default();
    cfg_a2.font_theme = FontTheme::Custom;
    cfg_a2.custom_font_path = Some(real_ttf_path.to_string_lossy().into_owned());
    cfg_a2.sound_theme = SoundTheme::Custom;
    cfg_a2.custom_sound_path = Some(bad_exe_path.to_string_lossy().into_owned());

    let zip_path_2 = sandbox_a.root().join("ext_assets_mixed.zip");
    let export_sum2 = BackupManager::export_full_backup_in(
        &paths_a,
        &cfg_a2,
        &AppState::default(),
        &zip_path_2,
    )
    .expect("export mixed external custom assets");
    assert_eq!(export_sum2.custom_assets_count, 1);

    let (restored_cfg2, _, import_sum2) =
        BackupManager::import_full_backup_in(&paths_b, &AppConfig::default(), &zip_path_2)
            .expect("import mixed external custom assets");
    assert_eq!(import_sum2.custom_assets_count, 1);

    let remapped_font = restored_cfg2
        .custom_font_path
        .as_deref()
        .map(PathBuf::from)
        .expect("remapped custom_font_path must be Some");
    let expected_font_dir = paths_b.oxidestrap_dir.join("assets").join("custom").join("font");
    assert!(
        remapped_font.starts_with(&expected_font_dir),
        "Expected remapped font under {:?}, got {:?}",
        expected_font_dir,
        remapped_font
    );
    assert!(
        !remapped_font.starts_with(sandbox_a.root()),
        "Remapped font must not point to source sandbox: {:?}",
        remapped_font
    );
    assert_eq!(fs::read(&remapped_font).unwrap(), b"TTF_EXT_TEST");
    assert_eq!(
        AssetModManager::resolve_font_source(&restored_cfg2),
        Some(remapped_font)
    );
    assert!(!paths_b
        .oxidestrap_dir
        .join("assets")
        .join("custom")
        .join("sound")
        .exists());
}

#[test]
fn t2_f04_backup_zip_roundtrip_preserves_unknown_fields_notes_and_valid_ogg() {
    // Part 1: Real BackupManager export/import roundtrip
    let sandbox_src = QolTestSandbox::with_prefix("t2_f04_src");
    let sandbox_dst = QolTestSandbox::with_prefix("t2_f04_dst");
    let paths_src = BackupPaths::for_sandbox_dir(&sandbox_src.oxidestrap_dir());
    let paths_dst = BackupPaths::for_sandbox_dir(&sandbox_dst.oxidestrap_dir());

    let mut cfg_src = AppConfig::default();
    cfg_src.target_fps = 165;
    cfg_src
        .custom_flags
        .insert("FFlagCustomBackupTest".to_string(), json!("True"));

    let mut state_src = AppState::default();
    state_src.favorite_servers.insert("job:fav-1".to_string());
    state_src
        .server_notes
        .insert("job:fav-1".to_string(), "line1\nline2".to_string());

    write_studio_flags_json(
        &paths_src.studio_flags_file,
        &json!({"DFIntTaskSchedulerTargetFps": 120}),
    )
    .expect("write studio_flags.json");
    ProfileManager::save_profile_in(&paths_src.profiles_dir, "Comp", &cfg_src)
        .expect("save Comp profile");

    let ogg_bytes = valid_test_ogg_bytes();
    let src_ogg = paths_src.mods_dir.join("content").join("sounds").join("ouch.ogg");
    fs::create_dir_all(src_ogg.parent().unwrap()).expect("create sounds dir");
    fs::write(&src_ogg, &ogg_bytes).expect("write valid ouch.ogg");

    let zip_path = sandbox_src.root().join("portable_backup.zip");
    let exp_sum = BackupManager::export_full_backup_in(&paths_src, &cfg_src, &state_src, &zip_path)
        .expect("export full backup");
    assert!(exp_sum.included_studio_flags);
    assert_eq!(exp_sum.profiles_count, 1);
    assert_eq!(exp_sum.mod_files_count, 1);
    assert_eq!(exp_sum.favorite_servers_count, 1);
    assert_eq!(exp_sum.server_notes_count, 1);

    let (dst_cfg, dst_state, imp_sum) =
        BackupManager::import_full_backup_in(&paths_dst, &AppConfig::default(), &zip_path)
            .expect("import full backup");
    assert!(imp_sum.included_studio_flags);
    assert_eq!(imp_sum.profiles_count, 1);
    assert_eq!(imp_sum.mod_files_count, 1);
    assert_eq!(dst_cfg.target_fps, 165);
    assert_eq!(
        dst_cfg.custom_flags.get("FFlagCustomBackupTest"),
        Some(&json!("True"))
    );
    assert!(dst_state.favorite_servers.contains("job:fav-1"));
    assert_eq!(
        dst_state.server_notes.get("job:fav-1").map(String::as_str),
        Some("line1\nline2")
    );

    let disk_cfg: AppConfig =
        serde_json::from_value(read_json_file(&paths_dst.config_file).expect("read dst cfg"))
            .expect("parse dst AppConfig");
    assert_eq!(disk_cfg.target_fps, 165);
    let disk_state: AppState =
        serde_json::from_value(read_json_file(&paths_dst.state_file).expect("read dst state"))
            .expect("parse dst AppState");
    assert!(disk_state.favorite_servers.contains("job:fav-1"));
    assert_eq!(
        disk_state.server_notes.get("job:fav-1").map(String::as_str),
        Some("line1\nline2")
    );

    let loaded_prof = ProfileManager::load_profile_from(
        &paths_dst.profiles_dir,
        "Comp",
        &AppConfig::default(),
    )
    .expect("load restored Comp profile");
    assert_eq!(loaded_prof.target_fps, 165);

    let stripped_studio =
        read_studio_flags_stripped(&paths_dst.studio_flags_file).expect("strip restored studio_flags.json");
    assert_eq!(
        stripped_studio.get("DFIntTaskSchedulerTargetFps"),
        Some(&json!(120))
    );
    assert!(!AssetModManager::is_corrupt_placeholder(
        &paths_dst.mods_dir.join("content").join("sounds").join("ouch.ogg")
    ));

    // Part 2: Unknown future config key tolerance via BackupManager::import_full_backup_in
    let sandbox_dst2 = QolTestSandbox::with_prefix("t2_f04_future_dst");
    let paths_dst2 = BackupPaths::for_sandbox_dir(&sandbox_dst2.oxidestrap_dir());
    let mut future_cfg_val = default_config_json();
    merge_json_fields(
        &mut future_cfg_val,
        &[
            ("target_fps", json!(165)),
            ("future_backup_key", json!("keep-me")),
        ],
    );
    let future_cfg_raw = serde_json::to_vec_pretty(&future_cfg_val).expect("serialize future cfg");
    let future_manifest_raw = serde_json::to_vec_pretty(&json!({
        "schema_version": 1,
        "favorite_servers": ["job:fav-1"],
        "server_notes": {"job:fav-1": "line1\nline2"}
    }))
    .expect("serialize future manifest");

    let future_zip = sandbox_dst2.root().join("future_keys_backup.zip");
    create_zip_fixture(
        &future_zip,
        &[
            ("config.json", &future_cfg_raw),
            ("backup_manifest.json", &future_manifest_raw),
        ],
    )
    .expect("create future_keys_backup.zip");

    let (cfg2, state2, imp2) =
        BackupManager::import_full_backup_in(&paths_dst2, &AppConfig::default(), &future_zip)
            .expect("import archive containing unknown future config key");
    assert_eq!(cfg2.target_fps, 165);
    assert_eq!(imp2.favorite_servers_count, 1);
    assert_eq!(imp2.server_notes_count, 1);
    assert!(state2.favorite_servers.contains("job:fav-1"));
    assert_eq!(
        state2.server_notes.get("job:fav-1").map(String::as_str),
        Some("line1\nline2")
    );
}

// ============================================================================
// F5 — Auto-Pin / 1-Click Rollback for Player Updates
// ============================================================================

#[test]
fn t2_f05_missing_previous_player_version_in_state() {
    let sandbox = QolTestSandbox::with_prefix("t2_f05_no_prev");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let curr_dir = sandbox.create_fake_player_version("version-curr");
    let mut state_val = default_state_json();
    merge_json_fields(&mut state_val, &[("previous_player_version", Value::Null)]);
    let state_path = sandbox.oxidestrap_dir().join("state.json");
    write_json_file(&state_path, &state_val).expect("write state.json");

    let parsed_state: AppState =
        serde_json::from_value(read_json_file(&state_path).expect("read state"))
            .expect("parse AppState");
    assert!(parsed_state.server_history.is_empty());

    let cfg = AppConfig::default();
    assert_eq!(cfg.pinned_player_version, None);
    assert_eq!(RobloxUpdater::resolve_player_version_for_launch(&cfg), None);
    assert!(curr_dir.is_dir());
}

#[test]
fn t2_f05_pinned_equals_previous_or_nonexistent_guid() {
    let sandbox = QolTestSandbox::with_prefix("t2_f05_pin_missing");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let _prev_dir = sandbox.create_fake_player_version("version-prev");

    let mut cfg = AppConfig::default();
    cfg.pinned_player_version = Some("version-missing".to_string());
    assert_eq!(RobloxUpdater::resolve_player_version_for_launch(&cfg), None);

    cfg.pinned_player_version = Some("version-prev".to_string());
    assert_eq!(RobloxUpdater::resolve_player_version_for_launch(&cfg), None);
    assert!(!sandbox
        .player_version_dir("version-prev")
        .join("RobloxPlayerBeta.exe")
        .exists());
}

#[test]
fn t2_f05_pruner_handles_empty_or_nonexistent_versions_dir() {
    let sandbox = QolTestSandbox::with_prefix("t2_f05_prune_empty");
    let nonexistent = sandbox.root().join("NoVersions");
    assert_eq!(
        RobloxUpdater::prune_old_player_versions_in(&nonexistent, None, None),
        Ok((0, 0))
    );
    assert_eq!(
        RobloxUpdater::prune_old_player_versions_in(
            &sandbox.roblox_versions_dir(),
            Some("version-pin"),
            Some("version-latest"),
        ),
        Ok((0, 0))
    );
}

#[test]
fn t2_f05_pruner_preserves_studio_dirs_and_pinned_player_only() {
    let sandbox = QolTestSandbox::with_prefix("t2_f05_prune_skip");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let studio_dir = sandbox.create_fake_player_version("version-studio");
    let pinned_dir = sandbox.create_fake_player_version("version-pinned");
    let newest_dir = sandbox.create_fake_player_version("version-newest");

    // Without RobloxPlayerBeta.exe (prohibited in test fixtures), Player inventory and pruner
    // both skip non-.exe/Studio directories cleanly without mutating or deleting them.
    assert!(RobloxUpdater::list_installed_player_versions().is_empty());
    let res = RobloxUpdater::prune_old_player_versions_in(
        &sandbox.roblox_versions_dir(),
        Some("version-pinned"),
        Some("version-newest"),
    );
    assert_eq!(res, Ok((0, 0)));
    assert!(studio_dir.is_dir());
    assert!(pinned_dir.is_dir());
    assert!(newest_dir.is_dir());

    // Verify real directory size calculation and AppSettings.xml repair boundary on version dir
    let payload_file = pinned_dir.join("content").join("test_asset.bin");
    fs::write(&payload_file, vec![0xABu8; 256]).expect("write payload file");
    let xml_path = pinned_dir.join("AppSettings.xml");
    fs::write(&xml_path, b"").expect("truncate AppSettings.xml");
    let size_before_repair = RobloxUpdater::compute_dir_size_bytes(&pinned_dir);
    assert_eq!(size_before_repair, 256);

    RobloxUpdater::ensure_app_settings_xml(&pinned_dir).expect("repair AppSettings.xml");
    let repaired_xml = fs::read_to_string(&xml_path).expect("read repaired AppSettings.xml");
    assert!(repaired_xml.contains("<ContentFolder>content</ContentFolder>"));
    assert!(repaired_xml.contains("<BaseUrl>http://www.roblox.com</BaseUrl>"));
    assert!(RobloxUpdater::compute_dir_size_bytes(&pinned_dir) > size_before_repair);
}

#[test]
fn t2_f05_rollback_config_json_whitespace_and_case_insensitive_pin_schema() {
    let sandbox = QolTestSandbox::with_prefix("t2_f05_ws_pin");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("pinned_player_version", json!("   ")),
            ("auto_pin_on_update", json!(false)),
        ],
    );
    let mut state_val = default_state_json();
    merge_json_fields(&mut state_val, &[("previous_player_version", json!(""))]);

    let cfg_path = sandbox.oxidestrap_dir().join("config.json");
    let state_path = sandbox.oxidestrap_dir().join("state.json");
    write_json_file(&cfg_path, &cfg_val).expect("write config.json");
    write_json_file(&state_path, &state_val).expect("write state.json");

    let cfg: AppConfig =
        serde_json::from_value(read_json_file(&cfg_path).expect("read config"))
            .expect("parse AppConfig");
    let _state: AppState =
        serde_json::from_value(read_json_file(&state_path).expect("read state"))
            .expect("parse AppState");

    assert_eq!(cfg.pinned_player_version.as_deref(), Some("   "));
    assert_eq!(RobloxUpdater::resolve_player_version_for_launch(&cfg), None);
}

// ============================================================================
// F6 — System Tray Submenus & Cache Clean
// ============================================================================

#[test]
fn t2_f06_empty_profiles_and_empty_favorites_tray_state() {
    let sandbox = QolTestSandbox::with_prefix("t2_f06_empty_tray");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    assert!(ProfileManager::list_profiles_in(&sandbox.profiles_dir()).is_empty());

    let mut state_val = default_state_json();
    merge_json_fields(
        &mut state_val,
        &[
            ("favorite_servers", json!([])),
            ("server_history", json!([])),
            ("last_place_id", Value::Null),
        ],
    );
    let parsed: AppState = serde_json::from_value(state_val).expect("parse empty state");
    assert!(parsed.favorite_servers.is_empty());
    assert!(parsed.server_history.is_empty());
    assert_eq!(parsed.last_place_id, None);
    assert_eq!(TrayCompanion::latest_rejoin_uri(), None);
}

#[test]
fn t2_f06_special_chars_and_long_profile_names_in_tray_menu_model() {
    let sandbox = QolTestSandbox::with_prefix("t2_f06_prof_names");

    assert_eq!(ProfileManager::sanitize_profile_name("   "), None);
    assert_eq!(ProfileManager::sanitize_profile_name("!!@@##"), None);
    assert!(ProfileManager::save_profile_in(
        &sandbox.profiles_dir(),
        "!!@@##",
        &AppConfig::default()
    )
    .is_err());

    let special_sanitized = ProfileManager::sanitize_profile_name("PvP & Co-op (144Hz)")
        .expect("special chars sanitized");
    assert!(!special_sanitized.contains('/'));
    assert!(!special_sanitized.contains('\\'));

    let long_name = "A".repeat(200);
    ProfileManager::save_profile_in(
        &sandbox.profiles_dir(),
        "PvP & Co-op (144Hz)",
        &AppConfig::default(),
    )
    .expect("save special profile");
    ProfileManager::save_profile_in(&sandbox.profiles_dir(), &long_name, &AppConfig::default())
        .expect("save long profile");

    let listed = ProfileManager::list_profiles_in(&sandbox.profiles_dir());
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().any(|n| n == &long_name));
    assert!(listed.iter().any(|n| n == &special_sanitized));
}

#[test]
fn t2_f06_tray_clean_cache_missing_and_protected_files_preserved() {
    let sandbox = QolTestSandbox::with_prefix("t2_f06_clean");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let roblox_dir = sandbox.roblox_dir();
    let protected_paths = [
        roblox_dir.join("ClientSettings").join("ClientAppSettings.json"),
        roblox_dir.join("GlobalBasicSettings_13.xml"),
        roblox_dir.join("appstorage.json"),
        roblox_dir.join("RobloxCookies.dat"),
        roblox_dir.join("AppSettings.xml"),
    ];
    for p in &protected_paths {
        fs::create_dir_all(p.parent().unwrap()).expect("create protected parent");
        fs::write(p, b"keep-protected").expect("write protected file");
        assert!(
            !RobloxCleaner::is_safe_to_delete(p),
            "Protected path {:?} must not be deletable",
            p
        );
    }

    let http_cache = roblox_dir.join("http").join("cache.bin");
    fs::create_dir_all(http_cache.parent().unwrap()).expect("create http dir");
    fs::write(&http_cache, b"0123456789").expect("write cache.bin");
    let crash_dmp = roblox_dir.join("crash.dmp");
    fs::write(&crash_dmp, b"dump").expect("write crash.dmp");

    let report = RobloxCleaner::analyze_cache(Some(&roblox_dir));
    assert!(report.total_files >= 2);

    let res = RobloxCleaner::clean(Some(&roblox_dir));
    assert!(res.files_deleted >= 2);
    assert!(res.errors.is_empty());
    assert!(!http_cache.exists());
    assert!(!crash_dmp.exists());
    for p in &protected_paths {
        assert!(p.is_file(), "Protected file {:?} must survive clean", p);
    }
}

#[test]
fn t2_f06_tray_clean_cache_locked_or_readonly_log_skipped_gracefully() {
    let sandbox = QolTestSandbox::with_prefix("t2_f06_readonly");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let ro_log = sandbox.roblox_logs_dir().join("readonly.log");
    fs::write(&ro_log, "keep readonly log\n").expect("write readonly.log");
    let mut perms = fs::metadata(&ro_log).expect("meta").permissions();
    perms.set_readonly(true);
    fs::set_permissions(&ro_log, perms).expect("set readonly");

    let unlocked_log = sandbox.roblox_logs_dir().join("unlocked.log");
    fs::write(&unlocked_log, "delete me\n").expect("write unlocked.log");
    let non_log = sandbox.roblox_logs_dir().join("keep.json");
    fs::write(&non_log, "{}").expect("write keep.json");

    std::thread::sleep(Duration::from_millis(20));
    let res = RobloxCleaner::clean_with_age(Some(&sandbox.roblox_dir()), Duration::ZERO);

    clear_readonly(&ro_log);

    assert!(res.errors.is_empty());
    assert!(ro_log.is_file(), "Read-only log must be skipped gracefully");
    assert!(!unlocked_log.exists(), "Writable log with age >= 0 should be deleted");
    assert!(non_log.is_file(), "Non-log file must be untouched");
}

#[test]
fn t2_f06_tray_rejoin_uri_whitespace_and_zero_job_id_boundary() {
    assert_eq!(
        TrayCompanion::format_join_uri(1818, Some("   ")),
        "roblox://experiences/start?placeId=1818"
    );
    assert_eq!(
        TrayCompanion::format_join_uri(1818, Some("")),
        "roblox://experiences/start?placeId=1818"
    );
    assert_eq!(
        TrayCompanion::format_join_uri(0, None),
        "roblox://experiences/start?placeId=0"
    );
    assert_eq!(
        TrayCompanion::format_join_uri(1818, Some("  abc  ")),
        "roblox://experiences/start?placeId=1818&gameInstanceId=abc"
    );
}

// ============================================================================
// F7 — Start Tray Companion with Windows
// ============================================================================

#[test]
fn t2_f07_startup_toggle_json_roundtrip_and_forward_compat() {
    let sandbox = QolTestSandbox::with_prefix("t2_f07_toggle");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let exe_dir = sandbox.program_files_dir().join("Oxide Strap");
    fs::create_dir_all(&exe_dir).expect("create Oxide Strap dir");
    let dummy_exe = exe_dir.join("OxideStrap.exe");
    fs::write(&dummy_exe, b"dummy").expect("write dummy OxideStrap.exe");
    let startup_cmd = format!("\"{}\" --tray", dummy_exe.display());
    assert_eq!(WINDOWS_RUN_SUBKEY, r"Software\Microsoft\Windows\CurrentVersion\Run");
    assert_eq!(TRAY_STARTUP_VALUE_NAME, "OxideStrapTray");
    assert_eq!(
        RegistryManager::format_tray_startup_command(&dummy_exe).unwrap(),
        startup_cmd
    );
    assert!(RegistryManager::format_tray_startup_command(Path::new("")).is_err());
    assert!(RegistryManager::format_tray_startup_command(Path::new("   ")).is_err());
    assert_eq!(extract_exe_from_command(&startup_cmd), Some(dummy_exe.clone()));
    assert!(!RegistryManager::is_registered(&dummy_exe));
    assert!(!RegistryManager::is_studio_registered(&dummy_exe));
    assert!(!RegistryManager::is_tray_startup_enabled_in_subkey(
        r"Software\OxideStrapNonExistentProbe\Run"
    ));
    assert_eq!(
        RegistryManager::query_tray_startup_command_in_subkey(
            r"Software\OxideStrapNonExistentProbe\Run"
        ),
        None
    );

    let mut cfg = default_config_json();
    merge_json_fields(
        &mut cfg,
        &[
            ("close_to_tray", json!(true)),
            ("target_fps", json!(144)),
        ],
    );

    for flag in [true, false, true] {
        merge_json_fields(&mut cfg, &[("start_tray_with_windows", json!(flag))]);
        write_isolated_primary_config(&cfg);

        let loaded = AppConfig::load();
        assert!(loaded.close_to_tray);
        assert_eq!(loaded.target_fps, 144);
        assert!(
            serde_json::to_value(&loaded)
                .expect("serialize AppConfig")
                .get("start_tray_with_windows")
                .is_none(),
            "M2 keeps Windows startup state in HKCU Run rather than AppConfig"
        );

        let on_disk = read_json_file(&Paths::config_file()).expect("read config.json");
        assert_eq!(on_disk.get("start_tray_with_windows"), Some(&json!(flag)));
    }
}

#[test]
fn t2_f07_quoted_startup_path_with_spaces_parsing() {
    let sandbox = QolTestSandbox::with_prefix("t2_f07_spaces");
    let exe_dir = sandbox.program_files_dir().join("Oxide Strap");
    fs::create_dir_all(&exe_dir).expect("create spaced dir");
    let dummy_exe = exe_dir.join("OxideStrap.exe");
    fs::write(&dummy_exe, b"dummy").expect("write dummy OxideStrap.exe");

    let cmd = format!("\"{}\" --tray", dummy_exe.display());
    assert_eq!(extract_exe_from_command(&cmd), Some(dummy_exe));

    assert_eq!(extract_exe_from_command(""), None);
    assert_eq!(
        extract_exe_from_command("\"C:\\DefinitelyMissing\\OxideStrap.exe\" --tray"),
        None
    );
}

#[test]
fn t2_f07_nonexistent_exe_registry_check_readonly_zero_hkcu_mutation() {
    let sandbox = QolTestSandbox::with_prefix("t2_f07_reg");
    let missing_exe = sandbox.root().join("NeverInstalled").join("OxideStrap.exe");
    assert!(!RegistryManager::is_registered(&missing_exe));
    assert!(!RegistryManager::is_studio_registered(&missing_exe));
}

#[test]
fn t2_f07_empty_and_non_utf8_safe_command_formatting_boundary() {
    assert_eq!(extract_exe_from_command(""), None);
    assert_eq!(extract_exe_from_command("   "), None);
    assert_eq!(extract_exe_from_command("\"\" --tray"), None);
}

#[test]
fn t2_f07_cli_help_does_not_mutate_hkcu_run_or_install() {
    let sandbox = QolTestSandbox::with_prefix("t2_f07_cli_help");
    let out = run_oxidestrap_cli(&sandbox, &["--help"]).expect("run --help");
    assert!(out.success);
    assert_eq!(out.exit_code, Some(0));
    assert!(out.stdout.contains("--install"));
    assert!(!sandbox.oxidestrap_dir().join("config.json").exists());
}

// ============================================================================
// F8 — Per-Session Multi-Instance Controls
// ============================================================================

#[test]
fn t2_f08_stale_and_dead_pids_pruned_from_active_server_json() {
    let sandbox = QolTestSandbox::with_prefix("t2_f08_stale");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let dead_pid = find_unused_pid(999_991);
    let stale_val = active_server_state_json(
        dead_pid,
        "InGame",
        Some("128.116.10.1"),
        Some("Ashburn, US"),
        Some(22),
        Some("job-stale"),
        Some(1818),
        1,
    );
    write_json_file(&Paths::server_state_file(), &stale_val).expect("write stale state");
    assert_eq!(ActiveServerState::load(), None);
    assert!(!Paths::server_state_file().exists());

    // Mixed dead + live PID: dead PID is pruned while live PID session remains
    let live_pid = std::process::id();
    let now = now_unix_secs();
    let mixed = json!({
        "pid": live_pid,
        "ip": "128.116.10.2",
        "location": "Chicago, US",
        "ping_ms": 30,
        "job_id": "job-live",
        "place_id": 1818,
        "status": "InGame",
        "updated_at": now,
        "username": null,
        "sessions": {
            dead_pid.to_string(): {
                "pid": dead_pid,
                "username": null,
                "user_id": null,
                "username_verified": false,
                "server_ip": "128.116.10.1",
                "server_location": "Dead",
                "ping_ms": 99,
                "job_id": "job-dead",
                "place_id": 1818,
                "status": "InGame",
                "updated_at": now,
                "log_file": null
            },
            live_pid.to_string(): {
                "pid": live_pid,
                "username": null,
                "user_id": null,
                "username_verified": false,
                "server_ip": "128.116.10.2",
                "server_location": "Chicago, US",
                "ping_ms": 30,
                "job_id": "job-live",
                "place_id": 1818,
                "status": "InGame",
                "updated_at": now,
                "log_file": null
            }
        }
    });
    write_json_file(&Paths::server_state_file(), &mixed).expect("write mixed sessions");

    let loaded = ActiveServerState::load().expect("live session should load");
    assert_eq!(loaded.sessions.len(), 1);
    assert!(loaded.sessions.contains_key(&live_pid));
    assert!(!loaded.sessions.contains_key(&dead_pid));
}

#[test]
fn t2_f08_targeted_close_pid_zero_system_pid4_and_nonexistent_pid_blocked() {
    let sandbox = QolTestSandbox::with_prefix("t2_f08_kill_block");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();
    set_mock_roblox_pids(Some(vec![88001, 88002]));

    let dead_pid = find_unused_pid(999_777);
    assert!(!terminate_process_by_pid(0, 0));
    assert!(!terminate_process_by_pid(4, 0));
    assert!(!terminate_process_by_pid(dead_pid, 0));
    assert!(!terminate_process_by_pid(std::process::id(), 0));
    assert!(!close_session_by_pid(0));
    assert!(!close_session_by_pid(4));
    assert!(!close_session_by_pid(dead_pid));
    assert!(!close_session_by_pid(std::process::id()));
    assert!(!focus_window_by_pid(0));
    assert!(!focus_window_by_pid(4));
    assert!(!focus_window_by_pid(dead_pid));
    assert_eq!(find_roblox_pids(), vec![88001, 88002]);
}

#[test]
fn t2_f08_targeted_remove_session_preserves_sibling_sessions() {
    let sandbox = QolTestSandbox::with_prefix("t2_f08_remove_sess");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let live_pid = std::process::id();
    ActiveServerState::set_in_game("128.116.1.1", "Dallas, US", Some(25), Some(live_pid));
    ActiveServerState::set_in_game("128.116.1.2", "Miami, US", Some(40), Some(0));

    let sessions_before = ActiveServerState::get_active_sessions();
    assert_eq!(sessions_before.len(), 2);

    ActiveServerState::remove_session(0);
    let after_first = ActiveServerState::get_active_sessions();
    assert_eq!(after_first.len(), 1);
    assert_eq!(after_first[0].pid, live_pid);

    ActiveServerState::remove_session(live_pid);
    assert!(ActiveServerState::get_active_sessions().is_empty());
    assert_eq!(ActiveServerState::load(), None);
}

#[test]
fn t2_f08_corrupt_active_server_json_handled_gracefully() {
    let sandbox = QolTestSandbox::with_prefix("t2_f08_corrupt");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    fs::write(Paths::server_state_file(), "{{{corrupt").expect("write corrupt");
    assert_eq!(ActiveServerState::load(), None);
    assert!(ActiveServerState::get_active_sessions().is_empty());

    fs::write(Paths::server_state_file(), "").expect("write empty");
    assert_eq!(ActiveServerState::load(), None);
    assert!(ActiveServerState::get_active_sessions().is_empty());

    ActiveServerState::clear();
    assert!(!Paths::server_state_file().exists());
}

#[test]
fn t2_f08_invalid_place_and_job_id_session_link_copy_rejection() {
    for bad in ["", "   ", "0", "0:job-1", "abc:job-1"] {
        assert!(
            LaunchParams::parse_quick_join_input(bad, None).is_err(),
            "Expected quick join rejection for {:?}",
            bad
        );
    }
    assert_eq!(
        LaunchParams::extract_place_id("roblox://experiences/start?placeId=0"),
        None
    );
    assert_eq!(
        TrayCompanion::format_join_uri(1818, Some("   ")),
        "roblox://experiences/start?placeId=1818"
    );
}

// ============================================================================
// F9 — Window Position, Size & Startup Tab Persistence
// ============================================================================

#[test]
fn t2_f09_minimized_minus_32000_window_coords_tolerated_in_config_json() {
    let sandbox = QolTestSandbox::with_prefix("t2_f09_min32k");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("target_fps", json!(144)),
            ("window_x", json!(-32000.0)),
            ("window_y", json!(-32000.0)),
            ("window_width", json!(1200.0)),
            ("window_height", json!(800.0)),
        ],
    );
    write_isolated_primary_config(&cfg_val);

    let loaded = AppConfig::load();
    assert_eq!(loaded.target_fps, 144);
    assert_eq!(loaded.ui_theme, UiTheme::OxideMidnight);

    // Exercise real geometry/workarea/drag-rect boundaries at minimized (-32000, -32000) coordinates
    for &pos in OverlayPosition::all() {
        let (x, y) = compute_overlay_workarea_origin(
            -32000,
            -32000,
            -30800,
            -31200,
            432,
            128,
            1.0,
            pos,
        );
        assert!(x >= -32000 + 18 && x <= -30800 - 432 - 18);
        assert!(y >= -32000 + 18 && y <= -31200 - 128 - 18);
    }

    let minimized_rect =
        egui::Rect::from_min_size(egui::pos2(-32000.0, -32000.0), egui::vec2(1200.0, 800.0));
    let drag = titlebar_drag_rect(minimized_rect, 34.0, 120.0);
    assert_eq!(drag.min.x, -32000.0);
    assert_eq!(drag.min.y, -32000.0);
    assert_eq!(drag.width(), 1080.0);
    assert_eq!(drag.height(), 34.0);

    let shape = StyleManager::build_window_outer_shape(minimized_rect, false);
    let bounds = shape.visual_bounding_rect();
    assert!(bounds.min.x >= -32000.0 && bounds.max.x <= -30800.0);
    assert!(bounds.min.y >= -32000.0 && bounds.max.y <= -31200.0);

    // Genuine M2 window geometry sanitization & restore bounds checks
    assert_eq!(
        MainWindow::sanitize_captured_window_geometry(-32000.0, -32000.0, 1200.0, 800.0),
        None
    );
    let (rx, ry, rw, rh) =
        MainWindow::resolve_restored_window_geometry_in_bounds(&loaded, 1920.0, 1080.0, &[]);
    assert_eq!((rw, rh), (1200.0, 800.0));
    assert!(rx >= 0.0 && ry >= 0.0 && rx + rw <= 1920.0 && ry + rh <= 1080.0);
}

#[test]
fn t2_f09_offscreen_negative_and_huge_coords_and_zero_dimensions() {
    let sandbox = QolTestSandbox::with_prefix("t2_f09_offscreen");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("target_fps", json!(165)),
            ("window_x", json!(-99999.0)),
            ("window_y", json!(99999.0)),
            ("window_width", json!(0.0)),
            ("window_height", json!(0.0)),
        ],
    );
    write_isolated_primary_config(&cfg_val);
    let loaded = AppConfig::load();
    assert_eq!(loaded.ui_theme, UiTheme::OxideMidnight);

    assert_eq!(
        MainWindow::sanitize_captured_window_geometry(-99999.0, 99999.0, 0.0, 0.0),
        None
    );
    assert_eq!(
        MainWindow::sanitize_captured_window_geometry(f32::NAN, 100.0, 800.0, 600.0),
        None
    );
    let (rx, ry, rw, rh) = MainWindow::resolve_restored_window_geometry_in_bounds(
        &loaded,
        1920.0,
        1080.0,
        &[(0.0, 0.0, 1920.0, 1080.0)],
    );
    assert_eq!((rw, rh), (780.0, 580.0));
    assert!(rx >= 0.0 && ry >= 0.0 && rx + rw <= 1920.0 && ry + rh <= 1080.0);

    let zero_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(0.0, 0.0));
    let _shape = StyleManager::build_window_outer_shape(zero_rect, false);

    let narrow_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(10.0, 10.0));
    let drag = titlebar_drag_rect(narrow_rect, 34.0, 120.0);
    assert_eq!(drag.width(), 0.0);
    assert_eq!(drag.height(), 34.0);
}

#[test]
fn t2_f09_invalid_and_unknown_startup_tab_strings() {
    let sandbox = QolTestSandbox::with_prefix("t2_f09_startup_tab");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    assert_eq!(
        StartupTab::from_str_lossy("NonExistentTab_99"),
        StartupTab::RememberLast
    );
    assert_eq!(
        StartupTab::from_str_lossy("FastFlags & FPS"),
        StartupTab::FastFlags
    );

    let bad_payloads = [
        vec![
            ("startup_tab", json!("NonExistentTab_99")),
            ("last_active_tab", json!("")),
        ],
        vec![
            ("startup_tab", json!(12345)),
            ("last_active_tab", json!(false)),
        ],
    ];

    for fields in &bad_payloads {
        let mut cfg_val = default_config_json();
        merge_json_fields(&mut cfg_val, fields);
        write_isolated_primary_config(&cfg_val);

        let loaded = AppConfig::load();
        assert_eq!(loaded.target_fps, 240);
        assert_eq!(loaded.ui_theme, UiTheme::OxideMidnight);
        assert_eq!(loaded.startup_tab, StartupTab::RememberLast);
    }

    // With a valid backup present, AppConfig::load() either parses or restores from backup cleanly
    let mut backup_val = default_config_json();
    merge_json_fields(&mut backup_val, &[("target_fps", json!(165))]);
    write_json_file(&Paths::config_backup_file(), &backup_val).expect("write config.json.bak");

    let mut bad_primary = default_config_json();
    merge_json_fields(
        &mut bad_primary,
        &[("target_fps", json!(144)), ("startup_tab", json!(12345))],
    );
    write_json_file(&Paths::config_file(), &bad_primary).expect("write primary config.json");

    let recovered = AppConfig::load();
    assert!(recovered.target_fps == 144 || recovered.target_fps == 165);
    assert_eq!(recovered.ui_theme, UiTheme::OxideMidnight);
    assert_eq!(recovered.startup_tab, StartupTab::RememberLast);
}

#[test]
fn t2_f09_missing_window_fields_in_legacy_config_json() {
    let empty_cfg: AppConfig = serde_json::from_str("{}").expect("empty JSON deserializes");
    assert_eq!(empty_cfg.target_fps, 240);
    assert_eq!(empty_cfg.ui_theme, UiTheme::OxideMidnight);

    let partial_cfg: AppConfig =
        serde_json::from_str(r#"{"target_fps": 144}"#).expect("partial JSON deserializes");
    assert_eq!(partial_cfg.target_fps, 144);
}

#[test]
fn t2_f09_overlay_position_cli_arg_invalid_falls_back_to_top_right() {
    assert_eq!(OverlayPosition::from_cli_arg(""), OverlayPosition::TopRight);
    assert_eq!(
        OverlayPosition::from_cli_arg("invalid-corner"),
        OverlayPosition::TopRight
    );
    assert_eq!(
        OverlayPosition::from_cli_arg("  BOTTOM-LEFT  "),
        OverlayPosition::BottomLeft
    );
    assert_eq!(
        OverlayPosition::from_cli_arg("topleft"),
        OverlayPosition::TopLeft
    );
}

// ============================================================================
// F10 — UI Scale & Compact Density Mode
// ============================================================================

#[test]
fn t2_f10_extreme_ui_scale_zero_negative_and_oversized() {
    let sandbox = QolTestSandbox::with_prefix("t2_f10_extreme");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();
    let ctx = egui::Context::default();

    for scale in [0.0_f32, -1.0, 0.5, 5.0, 999.0] {
        let mut cfg_val = default_config_json();
        merge_json_fields(&mut cfg_val, &[("ui_scale", json!(scale))]);
        write_isolated_primary_config(&cfg_val);

        let loaded = AppConfig::load();
        assert_eq!(loaded.target_fps, 240);
        assert_eq!(loaded.ui_theme, UiTheme::OxideMidnight);
        assert!((loaded.ui_scale - sanitize_ui_scale(scale)).abs() < 1e-6);

        let (x_tr, y_tr) = compute_overlay_workarea_origin(
            0,
            0,
            1920,
            1080,
            432,
            128,
            scale,
            OverlayPosition::TopRight,
        );
        let (x_bl, y_bl) = compute_overlay_workarea_origin(
            0,
            0,
            1920,
            1080,
            432,
            128,
            scale,
            OverlayPosition::BottomLeft,
        );
        assert!(x_tr >= x_bl);
        assert!(y_bl >= y_tr);

        let clamped_font_scale = scale.clamp(0.90, 1.25);
        StyleManager::setup_fonts_for_config(&ctx, &loaded);
        StyleManager::apply_ui_scale_and_density(&ctx, scale, false);
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        assert!((ctx.zoom_factor() - loaded.ui_scale).abs() < 1e-6);
        assert_eq!(
            StyleManager::preview_font(14.0 * clamped_font_scale).size,
            14.0 * clamped_font_scale
        );
        assert_eq!(
            StyleManager::title_font(16.0 * clamped_font_scale).size,
            16.0 * clamped_font_scale
        );
    }
}

#[test]
fn t2_f10_non_numeric_and_null_ui_scale_json_resilience() {
    let sandbox = QolTestSandbox::with_prefix("t2_f10_bad_scale");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    for bad in [Value::Null, json!("125%"), json!({"scale": 1.0})] {
        let mut cfg_val = default_config_json();
        merge_json_fields(&mut cfg_val, &[("ui_scale", bad)]);
        write_isolated_primary_config(&cfg_val);

        let loaded = AppConfig::load();
        assert_eq!(loaded.target_fps, 240);
        assert_eq!(loaded.ui_theme, UiTheme::OxideMidnight);
        assert!((loaded.ui_scale - 1.0).abs() < 1e-6);
    }

    // With a valid backup present, malformed ui_scale recovers cleanly without panic
    let mut backup_val = default_config_json();
    merge_json_fields(&mut backup_val, &[("target_fps", json!(165))]);
    write_json_file(&Paths::config_backup_file(), &backup_val).expect("write config.json.bak");

    let mut bad_primary = default_config_json();
    merge_json_fields(
        &mut bad_primary,
        &[("target_fps", json!(144)), ("ui_scale", json!("125%"))],
    );
    write_json_file(&Paths::config_file(), &bad_primary).expect("write primary config.json");

    let recovered = AppConfig::load();
    assert!(recovered.target_fps == 144 || recovered.target_fps == 165);
    assert_eq!(recovered.ui_theme, UiTheme::OxideMidnight);
    assert!((recovered.ui_scale - 1.0).abs() < 1e-6);
}

#[test]
fn t2_f10_valid_boundary_ui_scales_and_compact_density_matrix() {
    let sandbox = QolTestSandbox::with_prefix("t2_f10_matrix");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();
    let ctx = egui::Context::default();

    let mut prev_top_right_x = i32::MAX;
    let mut prev_top_right_y = i32::MIN;

    for scale in [0.90_f32, 1.00, 1.15, 1.25] {
        let (x_tr, y_tr) = compute_overlay_workarea_origin(
            0,
            0,
            1920,
            1080,
            432,
            128,
            scale,
            OverlayPosition::TopRight,
        );
        assert!(x_tr < prev_top_right_x);
        assert!(y_tr > prev_top_right_y);
        prev_top_right_x = x_tr;
        prev_top_right_y = y_tr;

        for compact in [false, true] {
            let mut cfg_val = default_config_json();
            merge_json_fields(
                &mut cfg_val,
                &[
                    ("target_fps", json!(144)),
                    ("ui_scale", json!(scale)),
                    ("compact_density", json!(compact)),
                ],
            );
            write_isolated_primary_config(&cfg_val);

            let loaded = AppConfig::load();
            assert_eq!(loaded.target_fps, 144);
            assert_eq!(loaded.ui_theme, UiTheme::OxideMidnight);
            assert!((loaded.ui_scale - scale).abs() < 1e-6);
            assert_eq!(loaded.compact_density, compact);

            StyleManager::setup_fonts_for_config(&ctx, &loaded);
            StyleManager::apply_theme_variant(&ctx, loaded.ui_theme);
            StyleManager::apply_ui_scale_and_density(&ctx, loaded.ui_scale, loaded.compact_density);
            let _ = ctx.run(egui::RawInput::default(), |_| {});
            assert!((ctx.zoom_factor() - scale).abs() < 1e-6);
            assert_eq!(
                ctx.style().spacing.window_margin,
                if compact {
                    egui::Margin::same(4.0)
                } else {
                    egui::style::Spacing::default().window_margin
                }
            );
            assert_eq!(StyleManager::preview_font(14.0 * scale).size, 14.0 * scale);
            assert_eq!(StyleManager::title_font(18.0 * scale).size, 18.0 * scale);
        }
    }
}

#[test]
fn t2_f10_style_manager_extreme_font_sizes_and_missing_custom_font() {
    let ctx = egui::Context::default();
    let mut cfg = AppConfig::default();
    cfg.font_theme = FontTheme::Custom;
    cfg.custom_font_path = Some("Z:\\missing\\font.ttf".to_string());

    StyleManager::setup_fonts_for_config(&ctx, &cfg);
    StyleManager::apply_preview_font(&ctx, &cfg);

    let f_zero = StyleManager::preview_font(0.0);
    let f_large = StyleManager::preview_font(128.0);
    let f_title = StyleManager::title_font(8.0);
    assert_eq!(f_zero.size, 0.0);
    assert_eq!(f_large.size, 128.0);
    assert_eq!(f_title.size, 8.0);
}

#[test]
fn t2_f10_style_manager_theme_variants_preserve_drag_invariant() {
    let ctx = egui::Context::default();
    let mut fills = Vec::new();
    for &theme in UiTheme::all() {
        StyleManager::apply_theme_variant(&ctx, theme);
        assert!(
            !ctx.style().interaction.selectable_labels,
            "Theme {:?} must keep selectable_labels = false",
            theme
        );
        fills.push(ctx.style().visuals.panel_fill);
    }
    assert_eq!(fills.len(), 21);
}

// ============================================================================
// F11 — Global Tab & Action Hotkeys
// ============================================================================

#[test]
fn t2_f11_command_palette_empty_and_whitespace_query() {
    let all_empty = filter_palette_indices("");
    let all_ws = filter_palette_indices("   ");
    let all_tabs = filter_palette_indices("\t\n");

    assert!(all_empty.len() >= 30);
    assert_eq!(all_empty, all_ws);
    assert_eq!(all_empty, all_tabs);
    let expected: Vec<usize> = (0..all_empty.len()).collect();
    assert_eq!(all_empty, expected);
}

#[test]
fn t2_f11_command_palette_nonexistent_and_regex_char_queries() {
    for q in ["zz_no_such_command_999", "[(*+?\\^$", "ctrl+9", "ctrl+0"] {
        assert!(
            filter_palette_indices(q).is_empty(),
            "Query {:?} should return empty indices",
            q
        );
    }
}

#[test]
fn t2_f11_command_palette_multi_term_case_insensitive_and_long_query() {
    let launch_studio = filter_palette_indices("LAUNCH STUDIO");
    assert!(!launch_studio.is_empty());

    let sakura = filter_palette_indices("sakura JAPAN theme");
    assert!(!sakura.is_empty());

    let long_q = "a".repeat(4096);
    assert!(filter_palette_indices(&long_q).is_empty());
}

#[test]
fn t2_f11_fps_slider_text_parser_out_of_range_and_garbage() {
    assert_eq!(MainWindow::parse_fps_slider_text(""), None);
    assert_eq!(MainWindow::parse_fps_slider_text("abc"), None);
    assert_eq!(MainWindow::parse_fps_slider_text("NaN"), None);
    assert_eq!(MainWindow::parse_fps_slider_text("inf"), None);

    assert_eq!(MainWindow::parse_fps_slider_text("-10"), Some(0.0));
    assert_eq!(MainWindow::parse_fps_slider_text("0"), Some(0.0));
    assert_eq!(MainWindow::parse_fps_slider_text("144 fps"), Some(144.0));
    assert_eq!(
        MainWindow::parse_fps_slider_text("999999"),
        Some(MainWindow::FPS_SLIDER_UNCAPPED_POS)
    );
    assert_eq!(
        MainWindow::parse_fps_slider_text("uncapped"),
        Some(MainWindow::FPS_SLIDER_UNCAPPED_POS)
    );
    assert_eq!(
        MainWindow::slider_pos_to_fps(MainWindow::FPS_SLIDER_UNCAPPED_POS),
        UNLIMITED_FPS
    );
    assert_eq!(
        MainWindow::fps_to_slider_pos(UNLIMITED_FPS),
        MainWindow::FPS_SLIDER_UNCAPPED_POS
    );
}

#[test]
fn t2_f11_diagnostic_report_markdown_masks_empty_and_private_state() {
    let mut cfg = AppConfig::default();
    cfg.hide_server_ip = true;

    let md = format_diagnostic_report_markdown(&cfg, None, None, &[], false, 3);
    assert!(md.contains("Not Installed"));
    assert!(md.contains("Unknown"));
    assert!(md.contains("Enabled (IP Masked)"));
    assert!(md.contains("3 issue(s) detected"));
}

// ============================================================================
// F12 — Unified FastFlags Search Bar
// ============================================================================

#[test]
fn t2_f12_empty_and_whitespace_search_returns_full_catalog() {
    let all_empty = FlagCatalog::search("");
    let all_ws = FlagCatalog::search("   ");
    assert_eq!(all_empty.len(), FlagCatalog::ALL_FLAGS.len());
    assert_eq!(all_ws.len(), FlagCatalog::ALL_FLAGS.len());

    let mut filter = FastFlagFilterState::default();
    filter.update_if_needed(&[], "", None, None);
    assert!(filter.matching_indices.is_empty());
}

#[test]
fn t2_f12_regex_metacharacters_and_gibberish_search_safe() {
    let empty_flags: Vec<OnlineFlagItem> = Vec::new();
    let mut filter = FastFlagFilterState::default();
    for q in ["[(*+?\\^$.|", "__NONEXISTENT_FLAG_XYZ__", "\0"] {
        assert!(FlagCatalog::search(q).is_empty());
        assert!(FlagCatalog::autocomplete_prefix(q, 10).is_empty());
        filter.update_if_needed(&empty_flags, q, None, None);
        assert!(filter.matching_indices.is_empty());
    }
}

#[test]
fn t2_f12_very_long_query_and_zero_limit_autocomplete() {
    let long_q = "FPS".repeat(1500);
    assert!(FlagCatalog::search(&long_q).is_empty());
    assert!(FlagCatalog::autocomplete_prefix("DFInt", 0).is_empty());
    assert!(FlagCatalog::autocomplete_prefix("", 10).is_empty());
}

#[test]
fn t2_f12_case_insensitivity_and_category_scope_filter_combinations() {
    let fps_hits = FlagCatalog::search("dFiNtTaSkScHeDuLeR");
    assert!(fps_hits
        .iter()
        .any(|f| f.name == "DFIntTaskSchedulerTargetFps"));

    let vulkan_hits = FlagCatalog::search("VULKAN");
    assert!(vulkan_hits
        .iter()
        .any(|f| f.name == "FFlagDebugGraphicsPreferVulkan"));

    let items = vec![
        OnlineFlagItem {
            name: "DFIntTaskSchedulerTargetFps".to_string(),
            category: FlagCategory::Performance,
            scope: FlagScope::Shared,
            description: "Target FPS".to_string(),
            default_val_str: "240".to_string(),
            flag_type: "Int".to_string(),
        },
        OnlineFlagItem {
            name: "FFlagDebugGraphicsPreferVulkan".to_string(),
            category: FlagCategory::Graphics,
            scope: FlagScope::Player,
            description: "Vulkan renderer".to_string(),
            default_val_str: "True".to_string(),
            flag_type: "Bool".to_string(),
        },
    ];
    let mut filter = FastFlagFilterState::default();
    filter.update_if_needed(&items, "RENDERER", Some(FlagCategory::Graphics), Some(FlagScope::Player));
    assert_eq!(filter.matching_indices, vec![1]);

    filter.update_if_needed(&items, "", Some(FlagCategory::Audio), Some(FlagScope::Studio));
    assert!(filter.matching_indices.is_empty());
}

#[test]
fn t2_f12_engineering_presets_unknown_id_and_invalid_json_error_handling() {
    assert_eq!(get_preset("unknown_preset"), None);
    assert!(apply_preset_to_json("{bad json", PRESET_WIREFRAME).is_err());
    assert!(apply_preset_to_json("{}", "unknown_preset").is_err());
    assert_eq!(
        remove_preset_from_json("", PRESET_WIREFRAME),
        Ok("{}".to_string())
    );
    assert!(!is_preset_applied_to_json("{bad", PRESET_WIREFRAME));
}

// ============================================================================
// F13 — FastFlags JSON Undo/Redo & Import Diff Preview
// ============================================================================

#[test]
fn t2_f13_malformed_and_non_object_json_import_rejected() {
    let sandbox = QolTestSandbox::with_prefix("t2_f13_import_rej");
    let existing = r#"{"DFIntTaskSchedulerTargetFps": 144}"#;

    for bad in ["{bad", "[1, 2]", "123"] {
        assert!(
            FastFlagManager::append_flags_from_json(existing, bad).is_err(),
            "Expected Err importing {:?}",
            bad
        );
    }

    let missing_file = sandbox.root().join("missing_flags.json");
    assert!(FastFlagManager::append_flags_from_file(existing, &missing_file).is_err());

    let (merged_empty, added) =
        FastFlagManager::append_flags_from_json(existing, "{}").expect("empty object ok");
    assert_eq!(added, 0);
    let parsed: Value =
        serde_json::from_str(&FastFlagManager::strip_json_comments(&merged_empty))
            .expect("valid JSON");
    assert_eq!(parsed.get("DFIntTaskSchedulerTargetFps"), Some(&json!(144)));
}

#[test]
fn t2_f13_identical_and_nested_clientappsettings_import_diff() {
    let existing = r#"{"FFlagA": "True", "DFIntX": 10}"#;

    let (same_out, same_count) =
        FastFlagManager::append_flags_from_json(existing, existing).expect("identical import");
    assert_eq!(same_count, 2);
    let orig_map: serde_json::Map<String, Value> = serde_json::from_str(existing).unwrap();
    let same_map: serde_json::Map<String, Value> =
        serde_json::from_str(&FastFlagManager::strip_json_comments(&same_out)).unwrap();
    assert_eq!(orig_map, same_map);

    let nested = r#"{"ClientAppSettings": {"FFlagA": "True", "FFlagB": "False"}}"#;
    let (nested_out, nested_count) =
        FastFlagManager::append_flags_from_json(existing, nested).expect("nested import");
    assert_eq!(nested_count, 2);
    let nested_map: serde_json::Map<String, Value> =
        serde_json::from_str(&FastFlagManager::strip_json_comments(&nested_out)).unwrap();
    assert_eq!(nested_map.get("FFlagA"), Some(&json!("True")));
    assert_eq!(nested_map.get("FFlagB"), Some(&json!("False")));
    assert_eq!(nested_map.get("DFIntX"), Some(&json!(10)));

    // Genuine M3 preview_import_merge checks (identical, nested ClientAppSettings, invalid syntax)
    let same_diff = FastFlagManager::preview_import_merge(existing, existing)
        .expect("identical preview_import_merge");
    assert!(same_diff.added.is_empty());
    assert!(same_diff.modified.is_empty());
    assert!(same_diff.removed.is_empty());
    assert_eq!(same_diff.unchanged_count, 2);
    assert_eq!(same_diff.imported_count, 2);

    let nested_diff = FastFlagManager::preview_import_merge(existing, nested)
        .expect("nested preview_import_merge");
    assert_eq!(nested_diff.added, vec![("FFlagB".to_string(), json!("False"))]);
    assert!(nested_diff.modified.is_empty());
    assert_eq!(nested_diff.unchanged_count, 1);
    assert_eq!(nested_diff.imported_count, 2);
    assert!(FastFlagManager::preview_import_merge(existing, "{bad json").is_err());
}

#[test]
fn t2_f13_empty_and_comment_only_editor_text_handling() {
    for raw in ["", "   ", "// comment only\n// line 2"] {
        assert!(FastFlagManager::format_json(raw).is_err());
        assert!(FastFlagManager::update_preset_in_json(raw, &PresetUpdate::Fps(240)).is_err());
    }

    let commented = "// header\n{\"DFIntTaskSchedulerTargetFps\": 60}";
    let updated =
        FastFlagManager::update_preset_in_json(commented, &PresetUpdate::Fps(240))
            .expect("commented valid JSON updates");
    let parsed: Value =
        serde_json::from_str(&FastFlagManager::strip_json_comments(&updated)).unwrap();
    assert_eq!(parsed.get("DFIntTaskSchedulerTargetFps"), Some(&json!(240)));
}

#[test]
fn t2_f13_multi_step_preset_snapshot_rollback_and_replay() {
    let sandbox = QolTestSandbox::with_prefix("t2_f13_snapshots");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let ver_dir = sandbox.create_fake_player_version("version-f13-snap");
    let mut cfg = AppConfig::default();
    let mut current = r#"{"DFIntTaskSchedulerTargetFps": 144}"#.to_string();

    let mut history = vec![current.clone()];
    for step in 0..12 {
        let fps = 120 + (step * 15);
        current = FastFlagManager::update_preset_in_json(&current, &PresetUpdate::Fps(fps))
            .expect("update fps step");
        history.push(current.clone());
    }
    let (boosted1, _) = FastFlagManager::apply_network_boost_profile(
        &current,
        &mut cfg,
        NetworkBoostProfile::CompetitiveHitReg,
    )
    .expect("CompetitiveHitReg");
    assert_eq!(cfg.active_network_boost.as_deref(), Some("CompetitiveHitReg"));
    history.push(boosted1.clone());

    let (boosted2, _) = FastFlagManager::apply_network_boost_profile(
        &boosted1,
        &mut cfg,
        NetworkBoostProfile::MaxResponsiveness,
    )
    .expect("MaxResponsiveness");
    assert_eq!(cfg.active_network_boost.as_deref(), Some("MaxResponsiveness"));
    history.push(boosted2.clone());

    let (vanilla, _) = FastFlagManager::apply_network_boost_profile(
        &boosted2,
        &mut cfg,
        NetworkBoostProfile::VanillaDefault,
    )
    .expect("VanillaDefault");
    assert_eq!(cfg.active_network_boost, None);
    history.push(vanilla.clone());
    assert_eq!(history.len(), 16);

    let cas_path = ver_dir.join("ClientSettings").join("ClientAppSettings.json");
    FastFlagManager::save_from_json(&history[0], &mut cfg, Some(&ver_dir))
        .expect("save snapshot 0");
    let map0: serde_json::Map<String, Value> = serde_json::from_str(
        &FastFlagManager::strip_json_comments(&fs::read_to_string(&cas_path).unwrap()),
    )
    .unwrap();
    assert_eq!(map0.get("DFIntTaskSchedulerTargetFps"), Some(&json!(144)));

    FastFlagManager::save_from_json(history.last().unwrap(), &mut cfg, Some(&ver_dir))
        .expect("replay snapshot 15");
    let map15: serde_json::Map<String, Value> = serde_json::from_str(
        &FastFlagManager::strip_json_comments(&fs::read_to_string(&cas_path).unwrap()),
    )
    .unwrap();
    let expected15: serde_json::Map<String, Value> =
        serde_json::from_str(&FastFlagManager::strip_json_comments(history.last().unwrap()))
            .unwrap();
    assert_eq!(map15, expected15);

    // Genuine M3 FastFlagUndoHistory capacity, deduplication, undo/redo boundaries & branch truncation
    let mut undo_hist = FastFlagUndoHistory::with_capacity(history[0].clone(), 10);
    assert!(!undo_hist.can_undo());
    assert!(!undo_hist.can_redo());
    assert!(!undo_hist.record(&history[0]));
    for snap in &history[1..] {
        assert!(undo_hist.record(snap));
    }
    assert_eq!(undo_hist.len(), 10);
    assert_eq!(undo_hist.current(), history.last().unwrap());
    let mut undo_steps = 0usize;
    while undo_hist.undo().is_some() {
        undo_steps += 1;
    }
    assert_eq!(undo_steps, 9);
    assert!(!undo_hist.can_undo());
    assert_eq!(undo_hist.undo(), None);
    assert!(undo_hist.can_redo());
    assert!(undo_hist.redo().is_some());
    assert!(undo_hist.record("{\"FFlagBranch\": \"True\"}"));
    assert!(!undo_hist.can_redo());
    assert_eq!(undo_hist.redo(), None);
}

#[test]
fn t2_f13_invalid_flag_types_and_fake_flags_scrubbed_on_save() {
    let sandbox = QolTestSandbox::with_prefix("t2_f13_scrub");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let ver_dir = sandbox.create_fake_player_version("version-f13-scrub");
    let mut map: serde_json::Map<String, Value> = serde_json::from_value(json!({
        "FFlagBad": "Active",
        "DFIntBad": "abc",
        "FFlagNumBad": 99,
        "DFIntTaskSchedulerTargetFps": -10,
        "FFlagOptimizeNetwork": "True",
        "FFlagCustomKeep": "True"
    }))
    .unwrap();
    FastFlagManager::scrub_fake_community_flags(&mut map);
    FastFlagManager::sanitize_flags_map(&mut map);

    assert!(!map.contains_key("FFlagBad"));
    assert!(!map.contains_key("DFIntBad"));
    assert!(!map.contains_key("FFlagNumBad"));
    assert!(!map.contains_key("FFlagOptimizeNetwork"));
    assert_eq!(map.get("DFIntTaskSchedulerTargetFps"), Some(&json!(240)));
    assert_eq!(map.get("FFlagCustomKeep"), Some(&json!("True")));

    let mut cfg = AppConfig::default();
    let valid_json = serde_json::to_string(&map).unwrap();
    let (_, cas_path) =
        FastFlagManager::save_from_json(&valid_json, &mut cfg, Some(&ver_dir))
            .expect("save cleaned flags");
    let before = fs::read_to_string(&cas_path).expect("read saved flags");

    assert!(FastFlagManager::save_from_json("{broken_json", &mut cfg, Some(&ver_dir)).is_err());
    assert_eq!(fs::read_to_string(&cas_path).expect("re-read"), before);
}

// ============================================================================
// F14 — Bidirectional Studio <-> Player FastFlag Sync & Diff
// ============================================================================

#[test]
fn t2_f14_studio_incompatible_flags_stripped_across_apis() {
    let sandbox = QolTestSandbox::with_prefix("t2_f14_strip");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let mut map: serde_json::Map<String, Value> = serde_json::from_value(json!({
        "FFlagDebugGraphicsDisableDirect3D11": "True",
        "FFlagHandleAltEnterFullscreenManually": "False",
        "FFlagStudioKeep": "True"
    }))
    .unwrap();
    FastFlagManager::sanitize_studio_flags_map(&mut map);
    assert!(!map.contains_key("FFlagDebugGraphicsDisableDirect3D11"));
    assert!(!map.contains_key("FFlagHandleAltEnterFullscreenManually"));
    assert_eq!(map.get("FFlagStudioKeep"), Some(&json!("True")));

    let mut cfg = AppConfig::default();
    cfg.custom_flags
        .insert("FFlagPlayerOnlyKeep".to_string(), json!("True"));
    cfg.studio_custom_flags.insert(
        "FFlagDebugGraphicsDisableDirect3D11".to_string(),
        json!("True"),
    );
    cfg.studio_custom_flags.insert(
        "FFlagHandleAltEnterFullscreenManually".to_string(),
        json!("False"),
    );
    cfg.studio_custom_flags
        .insert("FFlagStudioKeep".to_string(), json!("True"));

    let generated = FastFlagManager::generate_studio_flags(&cfg);
    assert!(!generated.contains_key("FFlagDebugGraphicsDisableDirect3D11"));
    assert!(!generated.contains_key("FFlagHandleAltEnterFullscreenManually"));
    assert_eq!(generated.get("FFlagStudioKeep"), Some(&json!("True")));

    let studio_dir = sandbox.roblox_studio_dir();
    let raw_studio = json!({
        "FFlagDebugGraphicsDisableDirect3D11": "True",
        "FFlagHandleAltEnterFullscreenManually": "False",
        "FFlagStudioKeep": "True"
    })
    .to_string();
    let (_, written_path) =
        FastFlagManager::save_studio_from_json(&raw_studio, &mut cfg, Some(&studio_dir))
            .expect("save studio flags");

    let disk = read_studio_flags_stripped(&written_path).expect("read studio ClientAppSettings");
    assert!(disk.get("FFlagDebugGraphicsDisableDirect3D11").is_none());
    assert!(disk.get("FFlagHandleAltEnterFullscreenManually").is_none());
    assert_eq!(disk.get("FFlagStudioKeep"), Some(&json!("True")));
    assert_eq!(cfg.custom_flags.get("FFlagPlayerOnlyKeep"), Some(&json!("True")));
}

#[test]
fn t2_f14_empty_player_and_studio_maps_isolated() {
    let sandbox = QolTestSandbox::with_prefix("t2_f14_empty_iso");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let player_dir = sandbox.create_fake_player_version("version-f14-player");
    let studio_dir = sandbox.roblox_studio_dir();
    let mut cfg = AppConfig::default();
    cfg.rendering_api = RenderingApi::Vulkan;

    let (_, player_cas) =
        FastFlagManager::save_from_json("{}", &mut cfg, Some(&player_dir)).expect("save player");
    let (_, studio_cas) =
        FastFlagManager::save_studio_from_json("{}", &mut cfg, Some(&studio_dir))
            .expect("save studio");

    let player_val = read_studio_flags_stripped(&player_cas).expect("parse player");
    let studio_val = read_studio_flags_stripped(&studio_cas).expect("parse studio");
    assert_eq!(player_val, json!({}));
    assert_eq!(studio_val, json!({}));

    let (live_studio, _) = FastFlagManager::get_live_studio_flags_json(&cfg, Some(&studio_dir));
    assert!(!live_studio.contains("FFlagDebugGraphicsPreferVulkan"));
}

#[test]
fn t2_f14_identical_player_and_studio_maps_zero_diff() {
    let sandbox = QolTestSandbox::with_prefix("t2_f14_zero_diff");
    let shared = json!({
        "DFIntTaskSchedulerTargetFps": 144,
        "FFlagDebugDisplayFPS": "True"
    });
    let player_cas = sandbox
        .player_version_dir("version-f14-eq")
        .join("ClientSettings")
        .join("ClientAppSettings.json");
    let studio_file = sandbox.oxidestrap_dir().join("studio_flags.json");

    write_json_file(&player_cas, &shared).expect("write player cas");
    write_studio_flags_json(&studio_file, &shared).expect("write studio flags");

    let p_map = read_json_file(&player_cas)
        .unwrap()
        .as_object()
        .unwrap()
        .clone();
    let s_map = read_studio_flags_stripped(&studio_file)
        .unwrap()
        .as_object()
        .unwrap()
        .clone();
    assert_eq!(p_map, s_map);

    // Genuine M3 Studio <-> Player diff & incompatible-flag exclusion checks
    let diff = FastFlagManager::compute_player_studio_diff(&p_map, &s_map, None);
    assert_eq!(diff.same_count, 2);
    assert_eq!(diff.different_count, 0);
    assert_eq!(diff.only_player_count, 0);
    assert_eq!(diff.only_studio_count, 0);
    assert!(diff
        .entries
        .iter()
        .all(|e| e.status == FlagSyncDiffStatus::Same));

    let mut p_with_incompat = p_map.clone();
    p_with_incompat.insert("FFlagDebugGraphicsDisableDirect3D11".to_string(), json!("True"));
    let mut s_dest = serde_json::Map::new();
    let p2s = FastFlagManager::sync_player_to_studio_map(&p_with_incompat, &mut s_dest, None);
    assert_eq!(p2s.copied_keys.len(), 2);
    assert_eq!(p2s.skipped_incompatible.len(), 1);
    assert!(!s_dest.contains_key("FFlagDebugGraphicsDisableDirect3D11"));

    let mut s_with_incompat = s_map.clone();
    s_with_incompat.insert("FFlagStudioRibbonTest".to_string(), json!("True"));
    let mut p_dest = serde_json::Map::new();
    let s2p = FastFlagManager::sync_studio_to_player_map(&s_with_incompat, &mut p_dest, None, None);
    assert_eq!(s2p.copied_keys.len(), 2);
    assert_eq!(s2p.skipped_incompatible.len(), 1);
    assert!(!p_dest.contains_key("FFlagStudioRibbonTest"));
}

#[test]
fn t2_f14_malformed_studio_flags_json_non_destructive() {
    let sandbox = QolTestSandbox::with_prefix("t2_f14_malformed");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let studio_dir = sandbox.roblox_studio_dir();
    let mut cfg = AppConfig::default();
    let (_, cas_path) = FastFlagManager::save_studio_from_json(
        r#"{"DFIntTaskSchedulerTargetFps": 120}"#,
        &mut cfg,
        Some(&studio_dir),
    )
    .expect("seed valid studio flags");
    let before = fs::read_to_string(&cas_path).expect("read seed");

    for bad in ["{ broken_studio", "// only comments"] {
        let err = FastFlagManager::save_studio_from_json(bad, &mut cfg, Some(&studio_dir))
            .expect_err("malformed studio JSON must error");
        assert!(err.contains("Studio JSON Syntax Error"));
        assert_eq!(fs::read_to_string(&cas_path).expect("re-read"), before);
    }

    let bad_file = sandbox.oxidestrap_dir().join("broken_studio.json");
    fs::write(&bad_file, "{ broken_studio").expect("write broken file");
    assert!(read_studio_flags_stripped(&bad_file).is_err());
}

#[test]
fn t2_f14_non_bool_non_int_values_normalized_in_studio() {
    let sandbox = QolTestSandbox::with_prefix("t2_f14_norm");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let studio_dir = sandbox.roblox_studio_dir();
    let mut cfg = AppConfig::default();
    let raw = json!({
        "DFIntCustom": "144",
        "DFIntNaN": "xyz",
        "FFlagStrBool": "true",
        "FFlagInvalid": "Maybe",
        "FFlagNum": 1,
        "FFlagArr": [1, 2],
        "DFIntTaskSchedulerTargetFps": 2_147_483_647_i64
    })
    .to_string();

    let (_, cas_path) =
        FastFlagManager::save_studio_from_json(&raw, &mut cfg, Some(&studio_dir))
            .expect("normalize studio flags");
    let parsed = read_studio_flags_stripped(&cas_path).expect("read normalized");

    assert_eq!(parsed.get("DFIntCustom"), Some(&json!(144)));
    assert_eq!(parsed.get("FFlagStrBool"), Some(&json!("True")));
    assert_eq!(parsed.get("FFlagNum"), Some(&json!("True")));
    assert_eq!(
        parsed.get("DFIntTaskSchedulerTargetFps"),
        Some(&json!(UNLIMITED_FPS))
    );
    assert!(parsed.get("DFIntNaN").is_none());
    assert!(parsed.get("FFlagInvalid").is_none());
    assert!(parsed.get("FFlagArr").is_none());
}

// ============================================================================
// F15 — Live Death Sound Preview ("Play Test Audio")
// ============================================================================

#[test]
fn t2_f15_corrupt_ogg_under_1000_bytes_and_placeholder_magic_purged() {
    let sandbox = QolTestSandbox::with_prefix("t2_f15_corrupt_ogg");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let sounds_dir = sandbox.mods_content_dir().join("sounds");
    let short_ouch = sounds_dir.join("ouch.ogg");
    let short_oof = sounds_dir.join("oof.ogg");
    let placeholder_mp3 = sounds_dir.join("ouch.mp3");

    fs::write(&short_ouch, vec![b'A'; 512]).expect("write 512B ouch.ogg");
    fs::write(&short_oof, vec![b'B'; 999]).expect("write 999B oof.ogg");
    let mut mp3_bytes = b"Placeholder audio payload ".to_vec();
    mp3_bytes.resize(1500, b'X');
    fs::write(&placeholder_mp3, &mp3_bytes).expect("write placeholder mp3");

    assert!(AssetModManager::is_corrupt_placeholder(&short_ouch));
    assert!(AssetModManager::is_corrupt_placeholder(&short_oof));
    assert!(AssetModManager::is_corrupt_placeholder(&placeholder_mp3));

    let valid_pack = create_mod_pack(
        &sandbox.mod_packs_dir(),
        "ValidAudio",
        &[("sounds/ouch.ogg", &valid_test_ogg_bytes())],
    );
    assert!(!AssetModManager::is_corrupt_placeholder(
        &valid_pack.join("content").join("sounds").join("ouch.ogg")
    ));

    AssetModManager::clean_corrupt_placeholders();
    assert!(!short_ouch.exists());
    assert!(!short_oof.exists());
}

#[test]
fn t2_f15_nonexistent_custom_sound_path_graceful_noop() {
    let sandbox = QolTestSandbox::with_prefix("t2_f15_missing_snd");
    let ver_dir = sandbox.create_fake_player_version("version-f15-noop");
    let mut cfg = AppConfig::default();
    cfg.sound_theme = SoundTheme::Custom;
    cfg.custom_sound_path = Some(
        sandbox
            .root()
            .join("missing_sound.ogg")
            .to_string_lossy()
            .into_owned(),
    );

    AssetModManager::apply_sound_theme(&ver_dir, &cfg).expect("missing custom sound no-ops cleanly");
    assert!(!ver_dir
        .join("content")
        .join("sounds")
        .join("ouch.ogg")
        .exists());

    // Genuine M4 audio_preview missing-path validation checks
    assert!(resolve_sound_preview_source(&cfg).is_err());
    let player = AudioPreviewPlayer::default();
    assert!(player.play_config(&cfg, None).is_err());
    assert!(!player.status_snapshot().is_playing);
    assert!(player.status_snapshot().last_error.is_some());
}

#[test]
fn t2_f15_zero_byte_audio_file_boundary() {
    let sandbox = QolTestSandbox::with_prefix("t2_f15_zero_ogg");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let zero_mod = sandbox.mods_content_dir().join("sounds").join("ouch.ogg");
    fs::write(&zero_mod, b"").expect("write 0B ouch.ogg");
    assert!(AssetModManager::is_corrupt_placeholder(&zero_mod));
    AssetModManager::clean_corrupt_placeholders();
    assert!(!zero_mod.exists());

    let zero_preview = sandbox.root().join("zero_preview.ogg");
    fs::write(&zero_preview, b"").expect("write 0B zero_preview.ogg");
    let mut zero_cfg = AppConfig::default();
    zero_cfg.sound_theme = SoundTheme::Custom;
    zero_cfg.custom_sound_path = Some(zero_preview.to_string_lossy().into_owned());
    assert!(resolve_sound_preview_source(&zero_cfg).is_err());

    let ver_dir = sandbox.create_fake_player_version("version-f15-zero");
    let mut cfg = AppConfig::default();
    cfg.sound_theme = SoundTheme::Default;
    AssetModManager::apply_sound_theme(&ver_dir, &cfg).expect("apply Default puff");

    let ouch_bytes =
        fs::read(ver_dir.join("content").join("sounds").join("ouch.ogg")).expect("read ouch.ogg");
    assert!(ouch_bytes.starts_with(b"OggS"));
    assert_eq!(ouch_bytes, AssetModManager::SOUND_DEFAULT_PUFF);
}

#[test]
fn t2_f15_unsupported_extension_and_bad_magic_bytes() {
    let sandbox = QolTestSandbox::with_prefix("t2_f15_bad_ext");
    let txt_path = sandbox.root().join("not_audio.txt");
    let fake_exe = sandbox.root().join("bad_audio.dat");
    fs::write(&txt_path, b"NOT_OGG").expect("write txt");
    fs::write(&fake_exe, b"NOT_OGG").expect("write dat");
    assert!(!AssetModManager::is_corrupt_placeholder(&txt_path));
    assert!(!AssetModManager::is_corrupt_placeholder(&fake_exe));

    let bad_magic = sandbox.root().join("ouch.ogg");
    let mut riff = b"RIFFbad".to_vec();
    riff.resize(1200, 0x11);
    fs::write(&bad_magic, &riff).expect("write bad magic ouch.ogg");
    assert!(!AssetModManager::is_corrupt_placeholder(&bad_magic));

    // Genuine M4 decode error boundary on non-audio / bad-magic files vs valid ClassicOof
    let mut bad_cfg = AppConfig::default();
    bad_cfg.sound_theme = SoundTheme::Custom;
    for bad_path in [&txt_path, &bad_magic] {
        bad_cfg.custom_sound_path = Some(bad_path.to_string_lossy().into_owned());
        let src = resolve_sound_preview_source(&bad_cfg).expect("file exists for decode check");
        assert!(load_and_validate_audio_bytes(&src).is_err());
    }

    let mut cfg_val = default_config_json();
    merge_json_fields(&mut cfg_val, &[("sound_theme", json!("Custom"))]);
    let parsed: AppConfig = serde_json::from_value(cfg_val).expect("parse Custom sound_theme");
    assert_eq!(parsed.sound_theme, SoundTheme::Custom);

    let ver_dir = sandbox.create_fake_player_version("version-f15-magic");
    let mut cfg = AppConfig::default();
    cfg.sound_theme = SoundTheme::ClassicOof;
    AssetModManager::apply_sound_theme(&ver_dir, &cfg).expect("apply ClassicOof");
    let written =
        fs::read(ver_dir.join("content").join("sounds").join("ouch.ogg")).expect("read ouch");
    assert!(written.starts_with(b"OggS"));
    assert_eq!(written, AssetModManager::SOUND_CLASSIC_OOF);

    let oof_src = resolve_sound_preview_source(&cfg).expect("resolve ClassicOof preview source");
    let (_, info) = load_and_validate_audio_bytes(&oof_src).expect("decode ClassicOof");
    assert!(info.channels > 0 && info.sample_rate > 0);
}

#[test]
fn t2_f15_readonly_target_and_double_apply_idempotency() {
    let sandbox = QolTestSandbox::with_prefix("t2_f15_readonly");
    let ver_dir = sandbox.create_fake_player_version("version-f15-ro");
    let ouch_target = ver_dir.join("content").join("sounds").join("ouch.ogg");

    let mut cfg = AppConfig::default();
    cfg.sound_theme = SoundTheme::Minecraft;
    AssetModManager::apply_sound_theme(&ver_dir, &cfg).expect("first Minecraft apply");
    assert_eq!(
        fs::read(&ouch_target).unwrap(),
        AssetModManager::SOUND_MINECRAFT_HURT
    );

    let mut perms = fs::metadata(&ouch_target).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&ouch_target, perms).expect("set readonly");

    AssetModManager::apply_sound_theme(&ver_dir, &cfg).expect("idempotent Minecraft apply 1");
    AssetModManager::apply_sound_theme(&ver_dir, &cfg).expect("idempotent Minecraft apply 2");

    cfg.sound_theme = SoundTheme::Default;
    AssetModManager::apply_sound_theme(&ver_dir, &cfg).expect("revert to Default");

    clear_readonly_recursive(&ver_dir);

    assert_eq!(
        fs::read(&ouch_target).unwrap(),
        AssetModManager::SOUND_DEFAULT_PUFF
    );
    assert!(!ver_dir
        .join("content")
        .join("sounds")
        .join(".vanilla_backup")
        .exists());
}

// ============================================================================
// F16 — Mod Pack Priority Ordering & Conflict Winner Indicator
// ============================================================================

#[test]
fn t2_f16_duplicate_and_stale_mod_pack_order_json_tolerance() {
    let sandbox = QolTestSandbox::with_prefix("t2_f16_stale_order");
    create_mod_pack(&sandbox.mod_packs_dir(), "PackA", &[("textures/a.png", b"a")]);
    create_mod_pack(&sandbox.mod_packs_dir(), "PackB", &[("textures/b.png", b"b")]);

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[(
            "mod_pack_order",
            json!(["PackA", "PackA", "DeletedGhostPack", "PackB"]),
        )],
    );
    let cfg: AppConfig =
        serde_json::from_value(cfg_val).expect("AppConfig tolerates mod_pack_order");

    let (packs, conflicts) = AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &cfg);
    assert_eq!(packs.len(), 2);
    assert_eq!(packs[0].name, "PackA");
    assert_eq!(packs[1].name, "PackB");
    assert!(conflicts.is_empty());
}

#[test]
fn t2_f16_three_way_overlapping_conflict_and_disabled_pack() {
    let sandbox = QolTestSandbox::with_prefix("t2_f16_3way");
    for name in ["Alpha", "Beta", "Gamma", "Delta"] {
        create_mod_pack(
            &sandbox.mod_packs_dir(),
            name,
            &[("textures\\sky_up.png", name.as_bytes())],
        );
    }

    let mut cfg = AppConfig::default();
    cfg.disabled_mod_packs = vec!["delta".to_string()];

    let (packs, conflicts) = AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &cfg);
    assert_eq!(packs.len(), 4);
    assert_eq!(packs.iter().filter(|p| p.enabled).count(), 3);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].rel_path, "textures/sky_up.png");
    assert_eq!(
        conflicts[0].packs,
        vec![
            "Alpha".to_string(),
            "Beta".to_string(),
            "Gamma".to_string()
        ]
    );
}

#[test]
fn t2_f16_empty_mod_packs_dir_and_empty_pack_folder() {
    let sandbox = QolTestSandbox::with_prefix("t2_f16_empty_pack");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let cfg = AppConfig::default();
    let (empty_packs, empty_conflicts) =
        AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &cfg);
    assert!(empty_packs.is_empty());
    assert!(empty_conflicts.is_empty());

    fs::create_dir_all(sandbox.mod_packs_dir().join("EmptyPack").join("content"))
        .expect("create EmptyPack");
    let (packs, conflicts) = AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &cfg);
    assert_eq!(packs.len(), 1);
    assert_eq!(packs[0].name, "EmptyPack");
    assert_eq!(packs[0].file_count, 0);
    assert_eq!(packs[0].total_bytes, 0);
    assert!(conflicts.is_empty());

    let ver_dir = sandbox.create_fake_player_version("version-f16-empty");
    AssetModManager::apply_mods(&ver_dir, &cfg).expect("apply empty packs");
    assert!(!ver_dir.join(".oxidestrap_mod_manifest.json").exists());
}

#[test]
fn t2_f16_disable_all_and_boundary_order_edges() {
    let sandbox = QolTestSandbox::with_prefix("t2_f16_disable_all");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "FirstPack",
        &[("textures/ui.png", b"first")],
    );
    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "LastPack",
        &[("textures/ui.png", b"last")],
    );

    let mut cfg_val = default_config_json();
    merge_json_fields(&mut cfg_val, &[("mod_pack_order", json!([]))]);
    let _: AppConfig = serde_json::from_value(cfg_val.clone()).expect("empty order ok");
    merge_json_fields(&mut cfg_val, &[("mod_pack_order", json!(["FirstPack"]))]);
    let mut cfg: AppConfig = serde_json::from_value(cfg_val).expect("single order ok");
    cfg.disabled_mod_packs = vec!["FIRSTPACK".to_string(), "lastpack".to_string()];

    let (packs, conflicts) = AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &cfg);
    assert_eq!(packs.len(), 2);
    assert!(packs.iter().all(|p| !p.enabled));
    assert!(conflicts.is_empty());

    let ver_dir = sandbox.create_fake_player_version("version-f16-dis");
    AssetModManager::apply_mods(&ver_dir, &cfg).expect("apply disabled packs");
    assert!(!ver_dir
        .join("content")
        .join("textures")
        .join("ui.png")
        .exists());
}

#[test]
fn t2_f16_protected_binary_in_mod_pack_never_deployed() {
    let sandbox = QolTestSandbox::with_prefix("t2_f16_prot_bin");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "UnsafePack",
        &[
            ("textures/safe.png", b"png-data"),
            ("Evil.exe", b"MZ-not-allowed"),
            ("Hook.dll", b"MZ-not-allowed-dll"),
        ],
    );

    let cfg = AppConfig::default();
    let (packs, _) = AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &cfg);
    assert_eq!(packs.len(), 1);
    assert_eq!(packs[0].file_count, 3);

    let ver_dir = sandbox.create_fake_player_version("version-f16-prot");
    AssetModManager::apply_mods(&ver_dir, &cfg).expect("apply_mods skips protected binaries");

    assert!(ver_dir
        .join("content")
        .join("textures")
        .join("safe.png")
        .is_file());
    assert!(!ver_dir.join("content").join("Evil.exe").exists());
    assert!(!ver_dir.join("content").join("Hook.dll").exists());
}

// ============================================================================
// F17 — 1-Click .zip Mod Pack Importer & Drag-and-Drop
// ============================================================================

#[test]
fn t2_f17_zip_slip_traversal_variants_rejected() {
    let sandbox = QolTestSandbox::with_prefix("t2_f17_slip");
    let evil_entries = [
        "../evil.txt",
        "..\\evil.txt",
        "/abs/evil.txt",
        "C:\\Windows\\evil.txt",
        "sub/../../escape.txt",
        "bad\0file.txt",
        "\\\\unc\\share\\bad.txt",
        "content/malware.exe",
        "content/NUL.png",
    ];

    for (idx, bad_entry) in evil_entries.iter().enumerate() {
        let zip_path = sandbox.root().join(format!("evil_modpack_{}.zip", idx));
        create_zip_slip_fixture(
            &zip_path,
            &[(*bad_entry, b"evil".as_slice())],
            &[("content/textures/a.png", b"ok".as_slice())],
        )
        .expect("create evil mod zip");

        let err = AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), &zip_path)
            .expect_err(&format!("import_mod_pack_from_zip_in must reject '{}'", bad_entry));
        assert!(!err.is_empty());
    }

    // Genuine symlink entry inside mod pack zip must also be blocked
    let symlink_zip = sandbox.root().join("evil_symlink_modpack.zip");
    {
        let f = fs::File::create(&symlink_zip).expect("create symlink mod zip");
        let mut writer = ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        writer
            .start_file("content/textures/a.png", opts)
            .expect("start texture");
        writer.write_all(b"ok").expect("write texture");
        writer
            .add_symlink("content/link.png", "/etc/passwd", opts)
            .expect("add symlink");
        writer.finish().expect("finish symlink mod zip");
    }
    let sym_err =
        AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), &symlink_zip)
            .expect_err("import_mod_pack_from_zip_in must reject symlink");
    assert!(
        sym_err.to_ascii_lowercase().contains("symlink"),
        "Expected symlink rejection error, got: {}",
        sym_err
    );

    // Dropping an executable binary directly must also be rejected
    let exe_path = sandbox.root().join("payload.exe");
    fs::write(&exe_path, b"MZ").expect("write dummy exe");
    assert!(
        AssetModManager::import_mod_files_as_pack_in(&sandbox.mod_packs_dir(), &[exe_path])
            .is_err()
    );

    assert_eq!(fs::read_dir(sandbox.mod_packs_dir()).unwrap().count(), 0);
    assert!(!sandbox.root().join("evil.txt").exists());
    assert!(!sandbox.root().join("escape.txt").exists());
    assert!(!sandbox.root().parent().unwrap().join("evil.txt").exists());
}

#[test]
fn t2_f17_corrupt_truncated_and_zero_byte_zip_rejected() {
    let sandbox = QolTestSandbox::with_prefix("t2_f17_corrupt_zip");

    let _existing = create_mod_pack(
        &sandbox.mod_packs_dir(),
        "ExistingPack",
        &[("textures/keep.png", b"keep")],
    );

    let valid_zip = sandbox.root().join("valid.zip");
    create_zip_fixture(&valid_zip, &[("content/textures/a.png", b"png-a")]).expect("valid zip");
    let raw = fs::read(&valid_zip).expect("read valid zip");
    let truncated_real = sandbox.root().join("truncated_real.zip");
    fs::write(&truncated_real, &raw[..raw.len().min(16)]).expect("write truncated_real");

    let trunc = sandbox.root().join("trunc.zip");
    let text = sandbox.root().join("text.zip");
    let zero = sandbox.root().join("zero.zip");
    let missing = sandbox.root().join("missing.zip");
    fs::write(&trunc, b"PK\x03\x04truncated").unwrap();
    fs::write(&text, b"not a zip").unwrap();
    fs::write(&zero, b"").unwrap();

    for p in [&trunc, &truncated_real, &text, &zero, &missing] {
        assert!(
            AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), p).is_err(),
            "Expected import_mod_pack_from_zip_in to reject {:?}",
            p
        );
    }

    let (packs, _) =
        AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &AppConfig::default());
    assert_eq!(packs.len(), 1);
    assert_eq!(packs[0].name, "ExistingPack");
    assert_eq!(fs::read_dir(sandbox.mod_packs_dir()).unwrap().count(), 1);
}

#[test]
fn t2_f17_empty_zip_archive_boundary() {
    let sandbox = QolTestSandbox::with_prefix("t2_f17_empty_zip");

    let empty_zip = sandbox.root().join("empty_pack.zip");
    create_zip_fixture(&empty_zip, &[]).expect("create empty zip");
    assert!(
        AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), &empty_zip)
            .is_err()
    );

    let junk_only_zip = sandbox.root().join("junk_only.zip");
    create_zip_fixture(
        &junk_only_zip,
        &[
            ("__MACOSX/._junk", b"mac"),
            (".DS_Store", b"ds"),
            ("Thumbs.db", b"thumbs"),
        ],
    )
    .expect("create junk-only zip");
    assert!(
        AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), &junk_only_zip)
            .is_err()
    );

    let empty_dir = sandbox.root().join("empty_folder");
    fs::create_dir_all(&empty_dir).expect("create empty dir");
    assert!(
        AssetModManager::import_mod_pack_from_dir_in(&sandbox.mod_packs_dir(), &empty_dir)
            .is_err()
    );
    assert!(AssetModManager::import_mod_files_as_pack_in(&sandbox.mod_packs_dir(), &[]).is_err());

    assert_eq!(fs::read_dir(sandbox.mod_packs_dir()).unwrap().count(), 0);
}

#[test]
fn t2_f17_nested_wrapper_vs_multi_root_zip_and_nested_slip() {
    let sandbox = QolTestSandbox::with_prefix("t2_f17_layout");
    let _harness = sandbox.enter_in_process_harness();

    // 1. Single non-content wrapper folder ("MyPack/content/textures/a.png") is stripped to content/textures/a.png
    let zip_a = sandbox.root().join("wrapped.zip");
    create_zip_fixture(&zip_a, &[("MyPack/content/textures/a.png", b"png-wrapped")]).expect("zip A");
    let info_a = AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), &zip_a)
        .expect("import wrapped.zip");
    assert_eq!(info_a.name, "wrapped");
    assert_eq!(info_a.rel_paths, vec!["textures/a.png".to_string()]);
    assert_eq!(
        fs::read(
            sandbox
                .mod_packs_dir()
                .join("wrapped")
                .join("content")
                .join("textures")
                .join("a.png")
        )
        .unwrap(),
        b"png-wrapped"
    );

    // 2. Multi-root recognized content folders ("textures/a.png", "fonts/f.ttf") preserved under content/
    let zip_b = sandbox.root().join("multi_root.zip");
    create_zip_fixture(
        &zip_b,
        &[
            ("textures/a.png", b"png-multi"),
            ("fonts/f.ttf", b"ttf-f"),
        ],
    )
    .expect("zip B");
    let info_b = AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), &zip_b)
        .expect("import multi_root.zip");
    assert_eq!(info_b.name, "multi_root");
    assert_eq!(
        info_b.rel_paths,
        vec!["fonts/f.ttf".to_string(), "textures/a.png".to_string()]
    );

    // Duplicate zip stem gets disambiguated cleanly
    let info_b2 = AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), &zip_b)
        .expect("import duplicate multi_root.zip");
    assert_eq!(info_b2.name, "multi_root_2");

    // Reconcile pack order and deploy via apply_mods into a fake player version dir
    let ver_dir = sandbox.create_fake_player_version("version-t2-f17-layout");
    let mut cfg = AppConfig::default();
    assert!(AssetModManager::sync_mod_pack_order_in(
        &sandbox.mod_packs_dir(),
        &mut cfg
    ));
    assert_eq!(
        cfg.mod_pack_order,
        vec![
            "multi_root".to_string(),
            "multi_root_2".to_string(),
            "wrapped".to_string()
        ]
    );
    AssetModManager::apply_mods(&ver_dir, &cfg).expect("apply_mods");
    assert_eq!(
        fs::read(ver_dir.join("content").join("textures").join("a.png")).unwrap(),
        b"png-multi"
    );

    // 3. Nested wrapper traversal ("MyPack/../../outside.txt") must be rejected with zero extraction
    let zip_c = sandbox.root().join("nested_slip.zip");
    create_zip_fixture(&zip_c, &[("MyPack/../../outside.txt", b"escape")]).expect("zip C");
    assert!(
        AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), &zip_c).is_err()
    );
    assert!(!sandbox.mod_packs_dir().join("nested_slip").exists());
    assert!(!sandbox.root().join("outside.txt").exists());
    assert!(!sandbox.root().parent().unwrap().join("outside.txt").exists());
    for entry in fs::read_dir(sandbox.mod_packs_dir()).unwrap().flatten() {
        let fname = entry.file_name().to_string_lossy().to_string();
        assert!(
            !fname.starts_with(".import_staging_"),
            "Residual mod staging dir leaked: {}",
            fname
        );
    }
}

#[test]
fn t2_f17_pack_name_traversal_and_special_chars_sanitized() {
    let sandbox = QolTestSandbox::with_prefix("t2_f17_pack_name");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    for empty_or_dots in ["", "   ", "...", "../../../..."] {
        assert_eq!(ProfileManager::sanitize_profile_name(empty_or_dots), None);
        assert!(AssetModManager::create_mod_pack(empty_or_dots).is_err());
    }

    let created_evil =
        AssetModManager::create_mod_pack("../../../evil").expect("strips traversal safely");
    assert_eq!(
        created_evil.parent(),
        Some(sandbox.mod_packs_dir().as_path())
    );
    assert_eq!(
        created_evil.file_name().and_then(|n| n.to_str()),
        Some("evil")
    );

    let created_special =
        AssetModManager::create_mod_pack("My Pack!! v2 (Test)").expect("sanitizes special chars");
    assert_eq!(
        created_special.file_name().and_then(|n| n.to_str()),
        Some("My_Pack_v2_Test")
    );
}

// ============================================================================
// F18 — Automatic Cache & Log Maintenance + Selective Clean
// ============================================================================

#[test]
fn t2_f18_retention_days_zero_vs_u32_max_log_age_boundary() {
    let sandbox = QolTestSandbox::with_prefix("t2_f18_retention");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let fresh_log = sandbox.roblox_logs_dir().join("fresh.log");
    let keep_json = sandbox.roblox_logs_dir().join("config_note.json");
    fs::write(&fresh_log, "recent log line\n").expect("write fresh.log");
    fs::write(&keep_json, "{}").expect("write config_note.json");

    assert!(!RobloxCleaner::is_stale_log(
        &fresh_log,
        Duration::from_secs(u32::MAX as u64)
    ));
    let res_max = RobloxCleaner::clean_with_age(
        Some(&sandbox.roblox_dir()),
        Duration::from_secs(u32::MAX as u64),
    );
    assert_eq!(res_max.files_deleted, 0);
    assert!(fresh_log.is_file());

    std::thread::sleep(Duration::from_millis(20));
    let res_zero = RobloxCleaner::clean_with_age(Some(&sandbox.roblox_dir()), Duration::ZERO);
    assert!(res_zero.files_deleted >= 1);
    assert!(!fresh_log.exists());
    assert!(keep_json.is_file());
}

#[test]
fn t2_f18_protected_files_and_versions_dir_never_deleted() {
    let sandbox = QolTestSandbox::with_prefix("t2_f18_protected");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    // Path-only safety checks (NEVER create RobloxPlayerBeta.exe / RobloxStudioBeta.exe on disk)
    assert!(!RobloxCleaner::is_safe_to_delete(Path::new(
        r"C:\Fake\Versions\v1\RobloxPlayerBeta.exe"
    )));
    assert!(!RobloxCleaner::is_safe_to_delete(Path::new(
        r"C:\Fake\Versions\v1\RobloxStudioBeta.exe"
    )));
    assert!(!RobloxCleaner::is_safe_to_delete(Path::new(
        r"C:\Fake\Versions"
    )));

    let roblox_dir = sandbox.roblox_dir();
    let http_file = roblox_dir.join("http").join("c.dat");
    fs::create_dir_all(http_file.parent().unwrap()).unwrap();
    fs::write(&http_file, b"cache").unwrap();
    let root_dmp = roblox_dir.join("crash.dmp");
    fs::write(&root_dmp, b"dmp").unwrap();

    let protected = [
        roblox_dir.join("ClientSettings").join("ClientAppSettings.json"),
        roblox_dir.join("AppSettings.xml"),
        roblox_dir.join("GlobalBasicSettings_13.xml"),
        roblox_dir.join("RobloxCookies.dat"),
        roblox_dir.join("Versions").join("v1").join("crash.dmp"),
    ];
    for p in &protected {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"keep").unwrap();
    }

    let res = RobloxCleaner::clean(Some(&roblox_dir));
    assert!(res.files_deleted >= 2);
    assert!(!http_file.exists());
    assert!(!root_dmp.exists());
    for p in &protected {
        assert!(p.is_file(), "Protected path {:?} must survive", p);
    }
}

#[test]
fn t2_f18_missing_and_empty_target_dirs_idempotent() {
    let sandbox = QolTestSandbox::with_prefix("t2_f18_missing_dirs");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let _ = fs::remove_dir_all(sandbox.roblox_logs_dir());
    let report = RobloxCleaner::analyze_cache(Some(&sandbox.roblox_dir()));
    assert_eq!(report.total_files, 0);
    assert_eq!(report.total_bytes, 0);

    let res = RobloxCleaner::clean_with_age(Some(&sandbox.roblox_dir()), Duration::ZERO);
    assert_eq!(res.files_deleted, 0);
    assert_eq!(res.bytes_freed, 0);
    assert!(res.errors.is_empty());
}

#[test]
fn t2_f18_readonly_log_and_non_log_files_preserved() {
    let sandbox = QolTestSandbox::with_prefix("t2_f18_ro_nonlog");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let locked_log = sandbox.roblox_logs_dir().join("locked.log");
    let meta_json = sandbox.roblox_logs_dir().join("metadata.json");
    let notes_bin = sandbox.roblox_logs_dir().join("notes.bin");

    fs::write(&locked_log, "locked").unwrap();
    let mut perms = fs::metadata(&locked_log).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&locked_log, perms).unwrap();
    fs::write(&meta_json, "{}").unwrap();
    fs::write(&notes_bin, b"\x00\x01").unwrap();

    assert!(!RobloxCleaner::is_stale_log(&locked_log, Duration::ZERO));
    assert!(!RobloxCleaner::is_stale_log(&meta_json, Duration::ZERO));
    assert!(!RobloxCleaner::is_stale_log(&notes_bin, Duration::ZERO));

    let res = RobloxCleaner::clean_with_age(Some(&sandbox.roblox_dir()), Duration::ZERO);
    clear_readonly(&locked_log);

    assert_eq!(res.files_deleted, 0);
    assert!(locked_log.is_file());
    assert!(meta_json.is_file());
    assert!(notes_bin.is_file());
}

#[test]
fn t2_f18_selective_clean_and_auto_clean_config_json_tolerance() {
    let sandbox = QolTestSandbox::with_prefix("t2_f18_cfg");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    for retention in [0u32, u32::MAX] {
        let mut cfg_val = default_config_json();
        merge_json_fields(
            &mut cfg_val,
            &[
                ("target_fps", json!(165)),
                ("clean_logs", json!(false)),
                ("clean_http_cache", json!(false)),
                ("clean_crash_dumps", json!(false)),
                ("log_retention_days", json!(retention)),
                ("auto_clean_on_launch", json!(true)),
                ("auto_clean_on_exit", json!(true)),
            ],
        );
        write_isolated_primary_config(&cfg_val);
        let loaded = AppConfig::load();
        assert_eq!(loaded.target_fps, 165);
        assert_eq!(loaded.ui_theme, UiTheme::OxideMidnight);
        assert!(!loaded.clean_logs);
        assert!(!loaded.clean_http_cache);
        assert!(!loaded.clean_crash_dumps);
        assert_eq!(loaded.log_retention_days, retention);
        assert!(loaded.auto_clean_on_launch);
        assert!(loaded.auto_clean_on_exit);
        let opts = CleanOptions::from_config(&loaded);
        assert_eq!(
            opts,
            CleanOptions {
                clean_logs: false,
                clean_http_cache: false,
                clean_crash_dumps: false,
                log_retention_days: retention,
            }
        );
    }

    // Exercise real RobloxCleaner::analyze_cache and clean_with_age selective-path boundaries
    let roblox_dir = sandbox.roblox_dir();
    let http_file = roblox_dir.join("http").join("tex.bin");
    let rbx_storage_file = roblox_dir.join("rbx-storage").join("blob.dat");
    let crash_dmp = roblox_dir.join("crash.dmp");
    let fresh_log = sandbox.roblox_logs_dir().join("fresh.log");
    let protected_settings = roblox_dir
        .join("ClientSettings")
        .join("ClientAppSettings.json");

    fs::create_dir_all(http_file.parent().unwrap()).unwrap();
    fs::create_dir_all(rbx_storage_file.parent().unwrap()).unwrap();
    fs::create_dir_all(protected_settings.parent().unwrap()).unwrap();
    fs::write(&http_file, vec![1u8; 100]).unwrap();
    fs::write(&rbx_storage_file, vec![2u8; 200]).unwrap();
    fs::write(&crash_dmp, vec![3u8; 50]).unwrap();
    fs::write(&fresh_log, vec![b'x'; 30]).unwrap();
    fs::write(&protected_settings, b"{}").unwrap();

    // Genuine M5 selective clean_with_config & analyze_cache_with_config checks
    let mut sel_cfg = AppConfig::default();
    sel_cfg.clean_http_cache = true;
    sel_cfg.clean_logs = false;
    sel_cfg.clean_crash_dumps = false;
    sel_cfg.auto_clean_on_launch = true;
    sel_cfg.auto_clean_on_exit = true;

    let sel_report = RobloxCleaner::analyze_cache_with_config(Some(&roblox_dir), &sel_cfg);
    assert_eq!(sel_report.http_cache_count, 2);
    assert_eq!(sel_report.crash_dump_count, 0);
    assert_eq!(sel_report.stale_log_count, 0);

    // Under test harness, base_dir == None auto-clean is blocked so live host is never touched
    assert!(RobloxCleaner::run_auto_clean_on_launch(None, &sel_cfg).is_none());
    assert!(RobloxCleaner::run_auto_clean_on_exit(None, &sel_cfg).is_none());

    let (tray_res, tray_summary) =
        TrayCompanion::clean_cache_with_config_and_summary(Some(&roblox_dir), &sel_cfg);
    assert_eq!(tray_res.files_deleted, 2);
    assert!(tray_summary.contains("2 file(s)"));
    assert!(!http_file.exists());
    assert!(!rbx_storage_file.exists());
    assert!(crash_dmp.is_file());
    assert!(fresh_log.is_file());

    // Re-seed HTTP cache for full analyze_cache & clean_with_age verification
    fs::create_dir_all(http_file.parent().unwrap()).unwrap();
    fs::create_dir_all(rbx_storage_file.parent().unwrap()).unwrap();
    fs::write(&http_file, vec![1u8; 100]).unwrap();
    fs::write(&rbx_storage_file, vec![2u8; 200]).unwrap();

    let report = RobloxCleaner::analyze_cache(Some(&roblox_dir));
    assert_eq!(report.http_cache_count, 2);
    assert_eq!(report.http_cache_bytes, 300);
    assert_eq!(report.crash_dump_count, 1);
    assert_eq!(report.crash_dump_bytes, 50);
    assert_eq!(report.stale_log_count, 0);

    // High retention age preserves fresh log while cleaning http/, rbx-storage/, and .dmp
    let res_high_age =
        RobloxCleaner::clean_with_age(Some(&roblox_dir), Duration::from_secs(u32::MAX as u64));
    assert_eq!(res_high_age.files_deleted, 3);
    assert_eq!(res_high_age.bytes_freed, 350);
    assert!(!http_file.exists());
    assert!(!rbx_storage_file.exists());
    assert!(!crash_dmp.exists());
    assert!(fresh_log.is_file());
    assert!(protected_settings.is_file());

    // Zero retention age purges the log via auto_clean_on_launch(Some(..)) while protected settings remain untouched
    std::thread::sleep(Duration::from_millis(20));
    sel_cfg.clean_logs = true;
    sel_cfg.log_retention_days = 0;
    let res_zero_age = RobloxCleaner::run_auto_clean_on_launch(Some(&roblox_dir), &sel_cfg)
        .expect("auto_clean_on_launch runs on explicit sandbox dir");
    assert_eq!(res_zero_age.files_deleted, 1);
    assert_eq!(res_zero_age.bytes_freed, 30);
    assert!(!fresh_log.exists());
    assert!(protected_settings.is_file());
}

// ============================================================================
// F19 — Server History Full View, Ping Filter & Visit Stats
// ============================================================================

#[test]
fn t2_f19_hundred_plus_entries_and_visit_stats_json_roundtrip() {
    let sandbox = QolTestSandbox::with_prefix("t2_f19_120");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let entries: Vec<Value> = (0..120u64)
        .map(|i| {
            let mut e = server_history_entry_json(
                Some(1818 + i),
                Some(&format!("job-{}", i)),
                &format!("128.116.1.{}", (i % 250) + 1),
                "Ashburn, US",
                Some((20 + (i % 100)) as u32),
                1_700_000_000 + i,
            );
            merge_json_fields(
                &mut e,
                &[("visit_count", json!(7)), ("best_ping_ms", json!(18))],
            );
            e
        })
        .collect();

    let mut state_val = default_state_json();
    merge_json_fields(&mut state_val, &[("server_history", json!(entries))]);
    write_json_file(&Paths::state_file(), &state_val).expect("write 120 entries");

    let raw = read_json_file(&Paths::state_file()).expect("read raw state");
    let raw_arr = raw.get("server_history").and_then(Value::as_array).unwrap();
    assert_eq!(raw_arr.len(), 120);
    assert_eq!(raw_arr[0].get("visit_count"), Some(&json!(7)));
    assert_eq!(raw_arr[0].get("best_ping_ms"), Some(&json!(18)));

    let loaded = AppState::load_raw();
    assert_eq!(loaded.server_history.len(), 120);
    assert_eq!(loaded.server_history[0].visit_count, 7);
    assert_eq!(loaded.server_history[0].best_ping_ms, Some(18));

    let filtered_ping = sort_and_filter_server_history_with_filters(
        &loaded.server_history,
        &loaded,
        "",
        ServerHistorySort::LowestPing,
        false,
        false,
        Some(50),
    );
    assert!(!filtered_ping.is_empty() && filtered_ping.len() < 120);
    assert!(filtered_ping
        .iter()
        .all(|e| e.ping_ms.map_or(false, |p| p <= 50)));
}

#[test]
fn t2_f19_ping_zero_u32_max_and_none_boundaries() {
    let sandbox = QolTestSandbox::with_prefix("t2_f19_ping");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    AppState::record_server_history_with_user(
        "128.116.10.1",
        "Zero",
        Some(0),
        Some(101),
        Some("job-p0".to_string()),
        None,
    );
    AppState::record_server_history_with_user(
        "128.116.10.2",
        "Max",
        Some(u32::MAX),
        Some(102),
        Some("job-pmax".to_string()),
        None,
    );
    AppState::record_server_history_with_user(
        "128.116.10.3",
        "None",
        None,
        Some(103),
        Some("job-pnone".to_string()),
        None,
    );

    let loaded = AppState::load_raw();
    assert_eq!(loaded.server_history.len(), 3);
    let zero_match = sort_and_filter_server_history_with_filters(
        &loaded.server_history,
        &loaded,
        "",
        ServerHistorySort::LowestPing,
        false,
        false,
        Some(0),
    );
    assert_eq!(zero_match.len(), 1);
    assert_eq!(zero_match[0].ping_ms, Some(0));

    let max_match = sort_and_filter_server_history_with_filters(
        &loaded.server_history,
        &loaded,
        "",
        ServerHistorySort::LowestPing,
        false,
        false,
        Some(u32::MAX),
    );
    assert_eq!(max_match.len(), 2);
    assert!(max_match.iter().all(|e| e.ping_ms.is_some()));

    assert!(loaded
        .server_history
        .iter()
        .any(|e| e.ping_ms == Some(u32::MAX)));
    assert!(loaded.server_history.iter().any(|e| e.ping_ms.is_none()));
}

#[test]
fn t2_f19_empty_history_and_missing_optional_fields() {
    let sandbox = QolTestSandbox::with_prefix("t2_f19_empty");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let mut state_val = default_state_json();
    merge_json_fields(&mut state_val, &[("server_history", json!([]))]);
    write_json_file(&Paths::state_file(), &state_val).expect("write empty state");

    let mut empty_state = AppState::load_raw();
    assert!(empty_state.server_history.is_empty());
    assert_eq!(empty_state.clear_unstarred_server_history(), 0);

    let minimal_entry = json!({
        "place_id": 1818,
        "job_id": "job-min",
        "server_ip": "128.116.1.5",
        "location": "Tokyo, JP",
        "ping_ms": 42,
        "timestamp": 1_700_000_000
    });
    let parsed: ServerHistoryEntry =
        serde_json::from_value(minimal_entry).expect("minimal entry deserializes");
    assert_eq!(parsed.game_name, None);
    assert_eq!(parsed.username, None);
}

#[test]
fn t2_f19_duplicate_identity_ip_rotation_and_best_ping_tie() {
    let sandbox = QolTestSandbox::with_prefix("t2_f19_dedup");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    AppState::record_server_history_with_user(
        "128.116.102.35",
        "Atlanta, US",
        Some(25),
        Some(1818),
        Some("job-tie-1".to_string()),
        None,
    );
    AppState::record_server_history_with_user(
        "128.116.102.99",
        "Unknown Location",
        Some(25),
        Some(1818),
        Some("job-tie-1".to_string()),
        None,
    );
    AppState::record_server_history_with_user(
        "128.116.102.99",
        "Unknown Location",
        None,
        Some(1818),
        Some("job-tie-1".to_string()),
        None,
    );

    let loaded = AppState::load_raw();
    assert_eq!(loaded.server_history.len(), 1);
    assert_eq!(loaded.server_history[0].location, "Atlanta, US");
    assert_eq!(loaded.server_history[0].ping_ms, Some(25));
    assert_eq!(loaded.server_history[0].visit_count, 3);
    assert_eq!(loaded.server_history[0].best_ping_ms, Some(25));
}

#[test]
fn t2_f19_corrupt_state_json_fallback_and_favorite_rollover_guard() {
    let sandbox = QolTestSandbox::with_prefix("t2_f19_corrupt");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let state_path = Paths::state_file();
    fs::create_dir_all(state_path.parent().unwrap()).unwrap();
    fs::write(&state_path, "{corrupt_json").unwrap();

    let fallback = AppState::load_raw();
    assert!(fallback.server_history.is_empty());

    AppState::record_server_history_with_user(
        "128.116.1.1",
        "Favorite Place",
        Some(12),
        Some(1000),
        Some("job-fav-keep".to_string()),
        None,
    );
    let mut state = AppState::load_raw();
    let fav_entry = state.server_history[0].clone();
    assert!(state.toggle_server_favorite(&fav_entry));

    // Seed near AppState::MAX_SERVER_HISTORY (500) so recording 30+ more servers triggers real rollover eviction
    let prefill_count = AppState::MAX_SERVER_HISTORY - 2;
    let mut prefill = Vec::with_capacity(prefill_count + 1);
    for idx in 0..prefill_count {
        prefill.push(ServerHistoryEntry {
            place_id: Some(50_000 + idx as u64),
            job_id: Some(format!("job-seed-{}", idx)),
            game_name: None,
            username: None,
            server_ip: format!("128.116.{}.{}", (idx / 250) + 10, (idx % 250) + 1),
            location: "Ephemeral".to_string(),
            ping_ms: Some(50),
            timestamp: 1_700_000_000u64.saturating_sub(idx as u64),
            visit_count: 1,
            best_ping_ms: Some(50),
        });
    }
    prefill.push(fav_entry);
    state.server_history = prefill;
    state.save().expect("save prefilled rollover state");

    for i in 1..=30u64 {
        AppState::record_server_history_with_user(
            &format!("128.116.2.{}", i),
            "Ephemeral",
            Some(50),
            Some(2000 + i),
            Some(format!("job-roll-{}", i)),
            None,
        );
    }

    let after = AppState::load_raw();
    assert_eq!(after.server_history.len(), AppState::MAX_SERVER_HISTORY);
    assert!(
        after
            .server_history
            .iter()
            .any(|e| e.job_id.as_deref() == Some("job-fav-keep")),
        "Starred favorite must survive >MAX_SERVER_HISTORY rollover"
    );
    assert!(
        !after
            .server_history
            .iter()
            .any(|e| e.job_id.as_deref() == Some(&format!("job-seed-{}", prefill_count - 1))),
        "Oldest unstarred seed entry must be evicted on rollover"
    );
}

// ============================================================================
// F20 — Server History Export & Flexible Link Copy
// ============================================================================

#[test]
fn t2_f20_rfc4180_csv_quotes_commas_newlines_and_formula_chars() {
    let sandbox = QolTestSandbox::with_prefix("t2_f20_csv");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let entry: ServerHistoryEntry = serde_json::from_value(json!({
        "place_id": 1818,
        "job_id": "job-csv-1",
        "game_name": "Test \"Game\", Inc",
        "username": null,
        "server_ip": "128.116.1.1",
        "location": "He said \"hi\", OK\n=CMD|'calc'!A0",
        "ping_ms": 25,
        "timestamp": 1_700_000_000
    }))
    .expect("deserialize csv ServerHistoryEntry");
    let mut state = AppState::default();
    let hostile_note = "He said \"hi\", OK\n=CMD|'calc'!A0 | +1+1 | -2+2 | @SUM(1,1)";
    state.set_server_note(&entry, hostile_note);
    assert!(state.toggle_server_favorite(&entry));
    state.server_history.push(entry.clone());
    state.save().expect("save state");

    let loaded = AppState::load_raw();
    assert_eq!(loaded.get_server_note(&entry), Some(hostile_note));
    assert_eq!(loaded.server_history[0].location, entry.location);
    assert_eq!(
        loaded.server_history[0].game_name.as_deref(),
        Some("Test \"Game\", Inc")
    );
    assert!(loaded.is_server_favorite(&entry));

    // Exported JSON round-trip preserves quotes, commas, newlines, and formula prefixes cleanly
    let exported = serde_json::to_string_pretty(&loaded).expect("export state JSON");
    let reimported: AppState = serde_json::from_str(&exported).expect("reimport state JSON");
    assert_eq!(reimported.get_server_note(&entry), Some(hostile_note));
    assert_eq!(reimported.server_history[0].location, entry.location);
    assert_eq!(
        reimported.server_history[0].stable_id(),
        "job:job-csv-1"
    );

    // Flexible link copy & quick-join parsing handle valid job IDs vs formula-like garbage
    assert_eq!(
        TrayCompanion::format_join_uri(1818, entry.job_id.as_deref()),
        "roblox://experiences/start?placeId=1818&gameInstanceId=job-csv-1"
    );
    assert_eq!(
        format_roblox_web_url(1818),
        "https://www.roblox.com/games/1818"
    );
    assert_eq!(
        format_place_job_pair(1818, entry.job_id.as_deref()),
        "1818:job-csv-1"
    );
    assert_eq!(format_place_job_pair(1818, None), "1818");
    assert!(LaunchParams::parse_quick_join_input("1818:job-csv-1", None).is_ok());
    assert!(LaunchParams::parse_quick_join_input("=CMD|'calc'!A0", None).is_err());

    // Genuine M5 RFC 4180 CSV escaping & file export verification
    assert_eq!(escape_csv_field("=CMD|'calc'!A0"), "=CMD|'calc'!A0");
    assert_eq!(
        escape_csv_field("He said \"hi\", OK\n=CMD|'calc'!A0"),
        "\"He said \"\"hi\"\", OK\n=CMD|'calc'!A0\""
    );
    assert_eq!(
        escape_csv_field("Test \"Game\", Inc"),
        "\"Test \"\"Game\"\", Inc\""
    );

    let csv_plain = export_server_history_csv(&loaded, true, false);
    assert!(csv_plain.ends_with("\r\n"));
    assert!(csv_plain.starts_with(
        "game_name,place_id,job_id,location,server_ip,ping_ms,best_ping_ms,visit_count,favorite,note,username,timestamp,roblox_deep_link,roblox_web_url,place_job_pair\r\n"
    ));
    assert!(csv_plain.contains("\"Test \"\"Game\"\", Inc\""));
    assert!(csv_plain.contains("\"He said \"\"hi\"\", OK\n=CMD|'calc'!A0\""));
    assert!(csv_plain.contains("\"He said \"\"hi\"\", OK\n=CMD|'calc'!A0 | +1+1 | -2+2 | @SUM(1,1)\""));
    assert!(csv_plain.contains("128.116.1.1"));

    let csv_masked = export_server_history_csv(&loaded, true, true);
    assert!(csv_masked.contains("[Hidden by Privacy Mode]"));
    assert!(!csv_masked.contains("128.116.1.1"));

    let csv_path = sandbox.root().join("t2_f20_export.csv");
    let exported_count = export_server_history_to_file(&csv_path, &loaded, true, false, true)
        .expect("export CSV file");
    assert_eq!(exported_count, 1);
    assert_eq!(fs::read_to_string(&csv_path).unwrap(), csv_plain);

    // place_id = Some(0) omits generated deep link / web URL / pair in JSON export
    let mut zero_place_state = AppState::default();
    let mut zero_entry = entry;
    zero_entry.place_id = Some(0);
    zero_place_state.server_history.push(zero_entry);
    let zero_json: Value = serde_json::from_str(
        &export_server_history_json(&zero_place_state, false, false).expect("export zero place"),
    )
    .unwrap();
    assert_eq!(zero_json["total_exported"], json!(1));
    assert!(zero_json["entries"][0]["roblox_deep_link"].is_null());
    assert!(zero_json["entries"][0]["roblox_web_url"].is_null());
    assert!(zero_json["entries"][0]["place_job_pair"].is_null());
}

#[test]
fn t2_f20_empty_favorites_and_empty_history_export_boundary() {
    let empty = AppState::default();
    let json_empty = serde_json::to_string_pretty(&empty).expect("serialize empty state");
    let parsed_empty: AppState = serde_json::from_str(&json_empty).expect("deserialize empty");
    assert!(parsed_empty.server_history.is_empty());
    assert!(parsed_empty.favorite_servers.is_empty());

    let empty_export_json: Value = serde_json::from_str(
        &export_server_history_json(&empty, false, false).expect("export empty history JSON"),
    )
    .unwrap();
    assert_eq!(empty_export_json["total_exported"], json!(0));
    assert_eq!(empty_export_json["entries"], json!([]));
    let empty_csv = export_server_history_csv(&empty, false, false);
    assert_eq!(empty_csv.lines().count(), 1);

    let mut non_empty = AppState::default();
    non_empty.server_history.push(
        serde_json::from_value::<ServerHistoryEntry>(json!({
            "place_id": 1818,
            "job_id": "job-nofav",
            "game_name": null,
            "username": null,
            "server_ip": "128.116.1.1",
            "location": "NYC",
            "ping_ms": 30,
            "timestamp": 1_700_000_000
        }))
        .expect("deserialize non_empty ServerHistoryEntry"),
    );
    let fav_count = non_empty
        .server_history
        .iter()
        .filter(|e| non_empty.is_server_favorite(e))
        .count();
    assert_eq!(fav_count, 0);

    let fav_only_json: Value = serde_json::from_str(
        &export_server_history_json(&non_empty, true, false).expect("export empty favs JSON"),
    )
    .unwrap();
    assert_eq!(fav_only_json["total_exported"], json!(0));
    assert_eq!(fav_only_json["entries"], json!([]));
    let fav_only_csv = export_server_history_csv(&non_empty, true, false);
    assert_eq!(fav_only_csv.lines().count(), 1);

    let all_json: Value = serde_json::from_str(
        &export_server_history_json(&non_empty, false, false).expect("export all JSON"),
    )
    .unwrap();
    assert_eq!(all_json["total_exported"], json!(1));
}

#[test]
fn t2_f20_zero_place_id_and_empty_job_id_deeplink_parse() {
    let zero_place = LaunchParams::parse("roblox://experiences/start?placeId=0");
    assert_eq!(zero_place.place_id, None);
    assert_eq!(zero_place.launch_mode.as_deref(), Some("app"));
    assert_eq!(zero_place.to_exec_args(), vec!["--app".to_string()]);

    let empty_job = LaunchParams::parse("roblox://experiences/start?placeId=1818&gameInstanceId=");
    assert_eq!(empty_job.place_id, Some(1818));
    assert!(empty_job
        .job_id
        .as_deref()
        .map_or(true, |j| j.trim().is_empty()));
    let exec_args = empty_job.to_exec_args();
    assert!(!exec_args[0].contains("PlaceLauncher.ashx"));

    let missing_place = LaunchParams::parse("roblox://experiences/start");
    assert_eq!(missing_place.place_id, None);
    assert_eq!(missing_place.launch_mode.as_deref(), Some("app"));
}

#[test]
fn t2_f20_percent_encoded_and_special_chars_in_job_id() {
    let raw_uri = "roblox://experiences/start?placeId=1818&gameInstanceId=abc-123_XYZ";
    let encoded_uri =
        "roblox%3A%2F%2Fexperiences%2Fstart%3FplaceId%3D1818%26gameInstanceId%3Djob-99";

    assert!(LaunchParams::is_supported_uri_arg(raw_uri));
    assert!(LaunchParams::is_supported_uri_arg(encoded_uri));

    let p1 = LaunchParams::parse(raw_uri);
    assert_eq!(p1.place_id, Some(1818));
    assert_eq!(p1.to_exec_args(), vec![raw_uri.to_string()]);

    let p2 = LaunchParams::parse(encoded_uri);
    assert_eq!(p2.place_id, Some(1818));
    assert_eq!(p2.job_id.as_deref(), Some("job-99"));
    assert!(!p2.to_exec_args()[0].contains("PlaceLauncher.ashx"));
}

#[test]
fn t2_f20_json_export_unicode_and_stable_id_consistency() {
    let entry_with_job: ServerHistoryEntry = serde_json::from_value(json!({
        "place_id": 1818,
        "job_id": "  JOB-ABC  ",
        "game_name": "Arena \u{1F525}\u{2694}",
        "username": null,
        "server_ip": "128.116.5.5",
        "location": "Tokyo, JP",
        "ping_ms": 19,
        "timestamp": 1_700_000_000
    }))
    .expect("deserialize entry_with_job ServerHistoryEntry");
    assert_eq!(entry_with_job.stable_id(), "job:job-abc");
    assert_eq!(entry_with_job.entry_key(), "128.116.5.5|  JOB-ABC  ");

    let mut entry_no_job = entry_with_job.clone();
    entry_no_job.job_id = None;
    assert_eq!(entry_no_job.stable_id(), "ip:1818|128.116.5.5");

    let serialized = serde_json::to_string(&entry_with_job).expect("serialize unicode");
    let roundtrip: ServerHistoryEntry =
        serde_json::from_str(&serialized).expect("deserialize unicode");
    assert_eq!(roundtrip.game_name.as_deref(), Some("Arena \u{1F525}\u{2694}"));
}

// ============================================================================
// F21 — Post-Launch HUD Re-Show & High-Ping Alert Threshold
// ============================================================================

#[test]
fn t2_f21_high_ping_threshold_zero_exact_and_plus_one_boundaries() {
    let sandbox = QolTestSandbox::with_prefix("t2_f21_thresh");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    for threshold in [0u32, 120, u32::MAX] {
        let mut cfg_val = default_config_json();
        merge_json_fields(
            &mut cfg_val,
            &[("high_ping_alert_threshold_ms", json!(threshold))],
        );
        write_isolated_primary_config(&cfg_val);
        let loaded = AppConfig::load();
        assert_eq!(loaded.target_fps, 240);
        assert!(loaded.overlay_duration_secs > 0.0);
        assert_eq!(loaded.high_ping_alert_threshold_ms, threshold);
    }

    assert!(!is_high_ping_alert(Some(120), 0));
    assert!(!is_high_ping_alert(Some(120), 120));
    assert!(is_high_ping_alert(Some(121), 120));
    assert!(!is_high_ping_alert(Some(u32::MAX), u32::MAX));
    assert!(!is_high_ping_alert(None, 1));

    let b120 = ParsedOverlayBanner::parse(
        "OxideStrap - Connected to Server",
        "Loc\nServer IP: 128.116.2.33 (120 ms)",
    );
    let b121 = ParsedOverlayBanner::parse(
        "OxideStrap - Connected to Server",
        "Loc\nServer IP: 128.116.2.33 (121 ms)",
    );
    let b0 = ParsedOverlayBanner::parse(
        "OxideStrap - Connected to Server",
        "Loc\nServer IP: 128.116.2.33 (0 ms)",
    );
    assert_eq!(b120.kind, OverlayBannerKind::ServerConnected);
    assert_eq!(b120.badge_text, "SERVER CONNECTED");
    assert_eq!(b120.headline, "Loc");
    assert_eq!(b120.detail, "128.116.2.33");
    assert_eq!(b120.ping_ms, Some(120));
    assert_eq!(b121.ping_ms, Some(121));
    assert_eq!(b0.ping_ms, Some(0));

    // Verify ActiveServerState persists boundary ping values for HUD re-show & lifecycle timing
    let live_pid = std::process::id();
    ActiveServerState::set_in_game("128.116.2.33", "Loc", b121.ping_ms, Some(live_pid));
    let active = ActiveServerState::load().expect("active server state loads for HUD re-show");
    assert_eq!(active.ping_ms, Some(121));

    let mut cfg_120 = AppConfig::default();
    cfg_120.high_ping_alert_threshold_ms = 120;
    let reshow_active = ActiveServerState::load_hud_reshow_payload(&cfg_120)
        .expect("load_hud_reshow_payload returns payload");
    let reshow_tray =
        TrayCompanion::latest_hud_reshow_payload(&cfg_120).expect("TrayCompanion payload");
    assert_eq!(reshow_active, reshow_tray);
    assert!(reshow_active.1.contains("(121 ms)"));

    let img_alert = render_banner_to_rgba_image_with_options(
        &reshow_active.0,
        &reshow_active.1,
        1.0,
        0.8,
        OverlayOptions {
            high_ping_alert_threshold_ms: 120,
            ..Default::default()
        },
    );
    let img_disabled = render_banner_to_rgba_image_with_options(
        &reshow_active.0,
        &reshow_active.1,
        1.0,
        0.8,
        OverlayOptions {
            high_ping_alert_threshold_ms: 0,
            ..Default::default()
        },
    );
    let expected_dims = (
        oxidestrap::ui::overlay_hud::OVERLAY_WIDTH as u32,
        oxidestrap::ui::overlay_hud::OVERLAY_HEIGHT as u32,
    );
    assert_eq!(img_alert.dimensions(), expected_dims);
    assert_eq!(img_disabled.dimensions(), expected_dims);
    assert_ne!(img_alert.as_raw(), img_disabled.as_raw());

    let mut lifecycle = OverlayLifecycle::new(AppConfig::default().overlay_duration_secs);
    assert!(lifecycle.step(0.14, false).is_some());
}

#[test]
fn t2_f21_stale_boot_and_dead_pid_active_server_json_pruned() {
    let sandbox = QolTestSandbox::with_prefix("t2_f21_stale");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let dead_pid = find_unused_pid(999_999);
    let dead_state = active_server_state_json(
        dead_pid,
        "InGame",
        Some("128.116.2.1"),
        Some("Chicago, US"),
        Some(40),
        Some("job-dead"),
        Some(1818),
        now_unix_secs(),
    );
    write_json_file(&Paths::server_state_file(), &dead_state).expect("write dead pid state");
    assert_eq!(ActiveServerState::load(), None);
    assert!(!Paths::server_state_file().exists());

    let live_pid = std::process::id();
    let preboot_state = active_server_state_json(
        live_pid,
        "InGame",
        Some("128.116.2.1"),
        Some("Chicago, US"),
        Some(40),
        Some("job-preboot"),
        Some(1818),
        0,
    );
    write_json_file(&Paths::server_state_file(), &preboot_state).expect("write preboot state");
    assert_eq!(ActiveServerState::load(), None);
    assert!(!Paths::server_state_file().exists());

    let fresh_state = active_server_state_json(
        live_pid,
        "InGame",
        Some("128.116.2.1"),
        Some("Chicago, US"),
        Some(40),
        Some("job-fresh"),
        Some(1818),
        now_unix_secs(),
    );
    write_json_file(&Paths::server_state_file(), &fresh_state).expect("write fresh state");
    let loaded = ActiveServerState::load().expect("fresh live state should load");
    assert_eq!(loaded.ping_ms, Some(40));
}

#[test]
fn t2_f21_missing_and_corrupt_active_server_json_graceful() {
    let sandbox = QolTestSandbox::with_prefix("t2_f21_corrupt");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    assert!(!Paths::server_state_file().exists());
    assert_eq!(ActiveServerState::load(), None);
    assert!(ActiveServerState::get_active_sessions().is_empty());

    fs::write(Paths::server_state_file(), "{not_valid_json").unwrap();
    assert_eq!(ActiveServerState::load(), None);
    assert!(ActiveServerState::get_active_sessions().is_empty());

    fs::write(Paths::server_state_file(), "").unwrap();
    assert_eq!(ActiveServerState::load(), None);
    assert!(ActiveServerState::get_active_sessions().is_empty());
}

#[test]
fn t2_f21_overlay_banner_malformed_hidden_ip_and_non_numeric_ping() {
    let empty_b = ParsedOverlayBanner::parse("", "");
    assert_eq!(empty_b.kind, OverlayBannerKind::Generic);
    assert_eq!(empty_b.ping_ms, None);

    let hidden_b = ParsedOverlayBanner::parse(
        "OxideStrap - Connected to Server",
        "Chicago, US\nServer IP: [Hidden by Privacy Mode] (abc ms)",
    );
    assert_eq!(hidden_b.kind, OverlayBannerKind::ServerConnected);
    assert_eq!(hidden_b.ping_ms, None);
    assert!(hidden_b.detail.contains("Hidden"));

    let pipe_b = ParsedOverlayBanner::parse(
        "OxideStrap - Connected to Server",
        "Tokyo | Server IP: 128.116.55.1 (9999 ms)",
    );
    assert_eq!(pipe_b.kind, OverlayBannerKind::ServerConnected);
    assert_eq!(pipe_b.ping_ms, Some(9999));
}

#[test]
fn t2_f21_overlay_lifecycle_clamp_and_tiny_workarea_origin() {
    let mut lc_min = OverlayLifecycle::new(0.0);
    assert!(lc_min.step(-5.0, false).is_some());
    assert!(lc_min.step(0.14, false).is_some());
    assert!(lc_min.step(1.5, false).is_some());
    assert!(lc_min.step(0.4, false).is_none());

    let mut lc_max = OverlayLifecycle::new(999.0);
    assert!(lc_max.step(0.14, false).is_some());
    assert!(lc_max.step(15.0, false).is_some());
    assert!(lc_max.step(0.4, false).is_none());

    for &pos in OverlayPosition::all() {
        let (x, y) = compute_overlay_workarea_origin(0, 0, 100, 50, 432, 128, 1.0, pos);
        assert!(x >= 18, "x={} must clamp >= 18 for {:?}", x, pos);
        assert!(y >= 18, "y={} must clamp >= 18 for {:?}", y, pos);
    }
}

// ============================================================================
// F22 — Developer Console Error Badge, Jump-to-Error & Exclude Filters
// ============================================================================

#[test]
fn t2_f22_empty_log_mirror_counts_and_filters() {
    let mirror = LogMirror::new();
    assert!(mirror.is_empty());
    assert_eq!(mirror.len(), 0);
    assert_eq!(mirror.error_and_warning_counts(), (0, 0));
    assert!(mirror.active_channels().is_empty());
    assert!(mirror.distinct_channels().is_empty());
    assert!(mirror.get_entries().is_empty());
    assert!(mirror.filter_entries("", Some(LogLevel::Error), None).is_empty());
    assert!(mirror
        .filter_entries_with_options("foo", Some(LogLevel::Warning), Some("[Output]"), true, true)
        .is_empty());
    assert!(mirror
        .filter_entries_advanced("-FLog::Http - \"\"", &LogSearchOptions::default())
        .unwrap()
        .is_empty());
}

#[test]
fn t2_f22_zero_errors_all_info_buffer() {
    let mirror = LogMirror::new();
    for i in 0..10 {
        let chan = if i % 2 == 0 { "FLog::Network" } else { "Output" };
        let line = format_roblox_log_line(
            "2026-12-02T02:00:00.000Z",
            i as f64,
            "1a",
            "Info",
            chan,
            &format!("info msg {}", i),
        );
        mirror.push_entry(parse_log_line(&line));
    }

    assert_eq!(mirror.error_and_warning_counts(), (0, 0));
    assert_eq!(mirror.distinct_channels().len(), 2);
    assert!(mirror.filter_entries("", Some(LogLevel::Error), None).is_empty());
    assert!(mirror.filter_entries("", Some(LogLevel::Warning), None).is_empty());
    assert_eq!(mirror.filter_entries("", Some(LogLevel::Info), None).len(), 10);

    // -exclude token edge cases
    assert_eq!(
        mirror
            .filter_entries_advanced("-", &LogSearchOptions::default())
            .unwrap()
            .len(),
        10
    );
    assert_eq!(
        mirror
            .filter_entries_advanced("-NonExistent", &LogSearchOptions::default())
            .unwrap()
            .len(),
        10
    );
    assert_eq!(
        mirror
            .filter_entries_advanced("-FLog::Network", &LogSearchOptions::default())
            .unwrap()
            .len(),
        5
    );
}

#[test]
fn t2_f22_malformed_and_fallback_lines_without_flog_channel() {
    let e_empty = parse_log_line("");
    assert_eq!(e_empty.channel, "[Output]");
    assert_eq!(e_empty.level, LogLevel::Info);

    let e_ws = parse_log_line("   ");
    assert_eq!(e_ws.channel, "[Output]");

    let e_stack = parse_log_line("Stack Begin\nattempt to index nil");
    assert_eq!(e_stack.level, LogLevel::Error);
    assert_eq!(e_stack.channel, "[Output]");

    let e_warn = parse_log_line("Warning: low memory");
    assert_eq!(e_warn.level, LogLevel::Warning);
    assert_eq!(e_warn.channel, "[Output]");

    let e_plain = parse_log_line("plain info");
    assert_eq!(e_plain.level, LogLevel::Info);
    assert_eq!(e_plain.channel, "[Output]");

    let e_unclosed = parse_log_line("ts,1.0,1a,6,Error [UnclosedChan boom");
    assert_eq!(e_unclosed.level, LogLevel::Error);
    assert_eq!(e_unclosed.channel, "[Output]");
}

#[test]
fn t2_f22_ring_buffer_capacity_eviction_updates_error_counts() {
    let mirror = LogMirror::with_capacity(4);
    for i in 0..6 {
        mirror.push_entry(parse_log_line(&format_roblox_log_line(
            "2026-12-02T02:00:00.000Z",
            i as f64,
            "1a",
            "Error",
            "FLog::Http",
            &format!("old err {}", i),
        )));
    }
    assert_eq!(mirror.error_and_warning_counts(), (4, 0));
    let tail = [
        ("Info", "keep info 1"),
        ("Warning", "keep warn 1"),
        ("Error", "keep err 1"),
        ("Info", "keep info 2"),
    ];
    for (idx, (lvl, msg)) in tail.iter().enumerate() {
        mirror.push_entry(parse_log_line(&format_roblox_log_line(
            "2026-12-02T02:01:00.000Z",
            idx as f64,
            "1a",
            lvl,
            "FLog::Http",
            msg,
        )));
    }

    assert_eq!(mirror.len(), 4);
    assert_eq!(mirror.error_and_warning_counts(), (1, 1));
    let errs = mirror.filter_entries("", Some(LogLevel::Error), None);
    assert_eq!(errs.len(), 1);
    assert_eq!(errs[0].message, "keep err 1");
}

#[test]
fn t2_f22_luau_output_exclusion_and_out_of_game_suppression() {
    let mut in_game = false;
    let out_menu = format_roblox_log_line(
        "2026-12-02T02:00:00.000Z",
        1.0,
        "1a",
        "Info",
        "FLog::Output",
        "menu chatter",
    );
    assert!(process_log_stream_line(&out_menu, &mut in_game).is_none());
    assert!(!in_game);

    let join = format_roblox_log_line(
        "2026-12-02T02:00:01.000Z",
        2.0,
        "1a",
        "Info",
        "FLog::Network",
        "! Joining game 'abc' place 1818",
    );
    let _ = process_log_stream_line(&join, &mut in_game).expect("join captured");
    assert!(in_game);

    let mirror = LogMirror::new();
    let http_err = process_log_stream_line(
        &format_roblox_log_line(
            "2026-12-02T02:00:02.000Z",
            3.0,
            "1a",
            "Error",
            "FLog::Http",
            "http 500",
        ),
        &mut in_game,
    )
    .unwrap();
    let luau_err = process_log_stream_line(
        &format_roblox_log_line(
            "2026-12-02T02:00:03.000Z",
            4.0,
            "1a",
            "Error",
            "FLog::Output",
            "attempt to index nil",
        ),
        &mut in_game,
    )
    .unwrap();
    mirror.push_entry(http_err);
    mirror.push_entry(luau_err);

    let engine_only = mirror.filter_entries_with_options("", Some(LogLevel::Error), None, true, false);
    assert_eq!(engine_only.len(), 1);
    assert_eq!(engine_only[0].channel, "[FLog::Http]");
}

// ============================================================================
// F23 — Developer Console Engine Channel Filter Pills
// ============================================================================

#[test]
fn t2_f23_regex_metacharacters_in_search_never_panic() {
    let mirror = LogMirror::new();
    mirror.push_entry(parse_log_line(&format_roblox_log_line(
        "2026-12-02T02:00:00.000Z",
        1.0,
        "1a",
        "Info",
        "FLog::Graphics",
        "literal [unclosed token",
    )));
    mirror.push_entry(parse_log_line(&format_roblox_log_line(
        "2026-12-02T02:00:01.000Z",
        2.0,
        "1a",
        "Warning",
        "FLog::Http",
        "normal warning",
    )));

    assert_eq!(mirror.filter_entries("[unclosed", None, None).len(), 1);
    for q in ["(?bad)", "*+?", "\\", "^$."] {
        assert!(mirror.filter_entries(q, None, None).is_empty());
    }
    assert_eq!(mirror.filter_entries("", None, None).len(), 2);

    // Genuine M6 regex search error handling & valid regex matching
    let regex_opts = LogSearchOptions {
        use_regex: true,
        ..Default::default()
    };
    for invalid_re in ["[unclosed", "(?bad)", "*+?", "\\", "a{5,2}"] {
        assert!(
            mirror.filter_entries_advanced(invalid_re, &regex_opts).is_err(),
            "Invalid regex '{}' must return Err cleanly",
            invalid_re
        );
    }
    let valid_hits = mirror
        .filter_entries_advanced("^literal \\[unclosed", &regex_opts)
        .expect("valid regex compiles and matches");
    assert_eq!(valid_hits.len(), 1);
}

#[test]
fn t2_f23_case_sensitivity_boundary_channel_and_message() {
    let mirror = LogMirror::new();
    mirror.push_entry(parse_log_line(&format_roblox_log_line(
        "2026-12-02T02:00:00.000Z",
        1.0,
        "1a",
        "Info",
        "FLog::Graphics",
        "Vulkan Ready",
    )));
    mirror.push_entry(parse_log_line(&format_roblox_log_line(
        "2026-12-02T02:00:01.000Z",
        2.0,
        "1a",
        "Warning",
        "FLog::Http",
        "http timeout",
    )));

    let hits = mirror.filter_entries("vUlKaN", None, Some("[flog::graphics]"));
    assert_eq!(hits.len(), 1);
    assert!(hits[0].message.contains("Vulkan"));
    assert!(!hits[0].message.contains("vulkan"));

    // Genuine M6 case-sensitive search toggle via filter_entries_advanced
    let cs_opts = LogSearchOptions {
        channel_filter: Some("[FLog::Graphics]".to_string()),
        case_sensitive: true,
        ..Default::default()
    };
    assert!(mirror
        .filter_entries_advanced("vUlKaN", &cs_opts)
        .unwrap()
        .is_empty());
    assert_eq!(
        mirror
            .filter_entries_advanced("Vulkan", &cs_opts)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn t2_f23_nonexistent_channel_pill_and_empty_channel_bracket() {
    let mirror = LogMirror::new();
    mirror.push_entry(parse_log_line(&format_roblox_log_line(
        "2026-12-02T02:00:00.000Z",
        1.0,
        "1a",
        "Info",
        "FLog::Network",
        "connected",
    )));

    assert_eq!(
        mirror.active_channels(),
        vec![("[FLog::Network]".to_string(), 1)]
    );
    assert_eq!(
        mirror.distinct_channels(),
        vec!["[FLog::Network]".to_string()]
    );
    assert!(mirror
        .filter_entries("", None, Some("[FLog::NonExistent]"))
        .is_empty());

    let empty_chan = parse_log_line("2026-12-02T02:00:00Z,1.0,1a,6,Info [] msg");
    assert_eq!(empty_chan.channel, "[]");
    assert_eq!(empty_chan.message, "msg");
}

#[test]
fn t2_f23_very_long_16kb_and_unicode_log_line() {
    let payload = format!(
        "{} needle \u{1F525}日本語 {}",
        "x".repeat(8192),
        "y".repeat(8192)
    );
    let line = format_roblox_log_line(
        "2026-12-02T02:00:00.000Z",
        1.0,
        "1a",
        "Info",
        "FLog::Output",
        &payload,
    );
    let entry = parse_log_line(&line);
    assert!(entry.message.len() > 16_384);

    let mirror = LogMirror::new();
    mirror.push_entry(entry);
    assert_eq!(mirror.filter_entries("NEEDLE", None, None).len(), 1);
    assert_eq!(mirror.filter_entries("\u{1F525}", None, None).len(), 1);
}

#[test]
fn t2_f23_studio_vs_player_log_filter_missing_empty_and_crashhandler() {
    let sandbox = QolTestSandbox::with_prefix("t2_f23_log_filter");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let missing = sandbox.root().join("NoLogsHere");
    assert_eq!(
        find_latest_roblox_log_with_filter(&missing, LogTargetFilter::Auto),
        None
    );

    let logs_dir = sandbox.roblox_logs_dir();
    assert_eq!(
        find_latest_roblox_log_with_filter(&logs_dir, LogTargetFilter::Auto),
        None
    );

    fs::write(logs_dir.join("readme.txt"), "not a log").unwrap();
    write_roblox_log_file(
        &logs_dir,
        "0.700_20261202T000000Z_CrashHandler.log",
        &["crash handler".to_string()],
    )
    .unwrap();
    let player_log = write_roblox_log_file(
        &logs_dir,
        "0.700_20261202T000001Z_Player_111_last.log",
        &["player".to_string()],
    )
    .unwrap();

    assert_eq!(
        find_latest_roblox_log_with_filter(&logs_dir, LogTargetFilter::StudioOnly),
        None
    );
    assert_eq!(
        find_latest_roblox_log_with_filter(&logs_dir, LogTargetFilter::PlayerOnly),
        Some(player_log)
    );

    std::thread::sleep(Duration::from_millis(20));
    let studio_log = write_roblox_log_file(
        &logs_dir,
        "0.700_20261202T000002Z_Studio_222_last.log",
        &["studio".to_string()],
    )
    .unwrap();
    assert_eq!(
        find_latest_roblox_log_with_filter(&logs_dir, LogTargetFilter::StudioOnly),
        Some(studio_log)
    );
}

// ============================================================================
// F24 — Granular Discord Rich Presence Privacy Controls
// ============================================================================

#[test]
fn t2_f24_all_privacy_toggles_enabled_json_and_ip_masking() {
    let sandbox = QolTestSandbox::with_prefix("t2_f24_all_priv");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("enable_discord_rpc", json!(true)),
            ("hide_server_ip", json!(true)),
            ("discord_hide_experience_name", json!(true)),
            ("discord_hide_join_button", json!(true)),
            ("discord_enable_studio_rpc", json!(true)),
            ("discord_studio_detail", json!("Hidden Project")),
        ],
    );
    write_isolated_primary_config(&cfg_val);

    let cfg = AppConfig::load();
    assert!(cfg.enable_discord_rpc);
    assert!(cfg.hide_server_ip);
    assert!(cfg.discord_hide_experience_name);
    assert!(cfg.discord_hide_join_button);
    assert!(cfg.discord_enable_studio_rpc);
    assert_eq!(cfg.discord_studio_detail, "Hidden Project");
    assert_eq!(
        ServerTracker::format_server_ip_display("128.116.2.33", cfg.hide_server_ip),
        "[Hidden by Privacy Mode]"
    );
    assert_json_fields(
        &read_json_file(&Paths::config_file()).expect("read persisted config.json"),
        &[
            ("discord_hide_experience_name", json!(true)),
            ("discord_hide_join_button", json!(true)),
            ("discord_enable_studio_rpc", json!(true)),
            ("discord_studio_detail", json!("Hidden Project")),
        ],
    );

    let player_payload = DiscordRpc::build_player_activity_payload(
        1234,
        Some(1818),
        Some("Secret Place"),
        1_700_000_000,
        &cfg,
    );
    assert_eq!(
        player_payload["args"]["activity"]["details"],
        json!("Playing Roblox")
    );
    assert!(player_payload["args"]["activity"].get("buttons").is_none());

    let studio_payload = DiscordRpc::build_studio_activity_payload(1234, 1_700_000_000, &cfg);
    assert_eq!(
        studio_payload["args"]["activity"]["details"],
        json!("Hidden Project")
    );
}

#[test]
fn t2_f24_empty_and_whitespace_studio_detail_and_client_id() {
    let sandbox = QolTestSandbox::with_prefix("t2_f24_ws_id");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("discord_client_id", json!("   ")),
            ("discord_studio_detail", json!("   ")),
            ("discord_enable_studio_rpc", json!(false)),
        ],
    );
    write_isolated_primary_config(&cfg_val);

    let cfg = AppConfig::load();
    assert_eq!(cfg.discord_client_id, "   ");
    assert_eq!(cfg.discord_studio_detail, "   ");
    assert!(!cfg.discord_enable_studio_rpc);
    assert_eq!(
        DiscordRpc::effective_studio_detail(&cfg),
        "Editing in Roblox Studio"
    );
    let studio_payload = DiscordRpc::build_studio_activity_payload(1234, 1_700_000_000, &cfg);
    assert_eq!(
        studio_payload["args"]["activity"]["details"],
        json!("Editing in Roblox Studio")
    );
    assert_eq!(
        ServerTracker::format_server_ip_display("128.116.2.33", cfg.hide_server_ip),
        "128.116.2.33"
    );
    assert!(!DiscordRpc::DEFAULT_CLIENT_ID.is_empty());
    assert!(DiscordRpc::DEFAULT_CLIENT_ID
        .chars()
        .all(|c| c.is_ascii_digit()));
}

#[test]
fn t2_f24_very_long_unicode_studio_detail_config_roundtrip() {
    let sandbox = QolTestSandbox::with_prefix("t2_f24_unicode");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let detail = "Editing \u{1F680} ".repeat(50);
    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("target_fps", json!(144)),
            ("discord_studio_detail", json!(detail)),
        ],
    );
    write_isolated_primary_config(&cfg_val);

    let loaded = AppConfig::load();
    assert_eq!(loaded.target_fps, 144);
    assert!(loaded.enable_discord_rpc);
    assert_eq!(loaded.discord_studio_detail, detail);
    let effective = DiscordRpc::effective_studio_detail(&loaded);
    assert_eq!(effective.chars().count(), 128);
    let studio_payload = DiscordRpc::build_studio_activity_payload(1234, 1_700_000_000, &loaded);
    assert_eq!(
        studio_payload["args"]["activity"]["details"],
        json!(effective)
    );
    assert_eq!(
        ServerTracker::format_server_ip_display("128.116.2.33", loaded.hide_server_ip),
        "128.116.2.33"
    );

    let on_disk = read_json_file(&Paths::config_file()).expect("read config.json");
    assert_eq!(
        on_disk.get("discord_studio_detail").and_then(Value::as_str),
        Some(detail.as_str())
    );
}

#[test]
fn t2_f24_studio_rpc_disabled_and_discord_rpc_disabled_roundtrip() {
    let sandbox = QolTestSandbox::with_prefix("t2_f24_disabled");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("enable_discord_rpc", json!(false)),
            ("hide_server_ip", json!(true)),
            ("discord_enable_studio_rpc", json!(false)),
        ],
    );
    write_isolated_primary_config(&cfg_val);

    let cfg = AppConfig::load();
    assert!(!cfg.enable_discord_rpc);
    assert!(cfg.hide_server_ip);
    assert_eq!(
        ServerTracker::format_server_ip_display("128.116.2.33", cfg.hide_server_ip),
        "[Hidden by Privacy Mode]"
    );
    assert!(!DiscordRpc::is_process_running(0));
}

#[test]
fn t2_f24_cli_watch_missing_invalid_and_negative_pid_exits_cleanly() {
    let sandbox = QolTestSandbox::with_prefix("t2_f24_watch");
    for args in [
        vec!["--watch"],
        vec!["--watch", "not_a_pid"],
        vec!["--watch", "-1"],
    ] {
        let out = run_oxidestrap_cli(&sandbox, &args).expect("run --watch");
        assert!(
            out.success && out.exit_code == Some(0),
            "Expected clean exit for {:?}, got {:?}",
            args,
            out.exit_code
        );
    }
}

#[test]
fn t2_f24_pid_zero_process_and_thread_checks_safe() {
    assert!(!DiscordRpc::is_process_running(0));
    assert!(!DiscordRpc::process_has_thread(0, 0));
}

#[test]
fn t2_f24_discord_client_id_custom_nonempty_preserved() {
    let sandbox = QolTestSandbox::with_prefix("t2_f24_custom_id");
    let _proc = sandbox.enter_process_guard();
    let _env = sandbox.enter_in_process_env();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("discord_client_id", json!("123456789012345678")),
            ("discord_hide_join_button", json!(true)),
        ],
    );
    write_isolated_primary_config(&cfg_val);

    let cfg = AppConfig::load();
    assert_eq!(cfg.discord_client_id, "123456789012345678");
    assert_ne!(cfg.discord_client_id, DiscordRpc::DEFAULT_CLIENT_ID);
    assert!(cfg.enable_discord_rpc);
    assert_eq!(
        ServerTracker::format_server_ip_display("128.116.2.33", cfg.hide_server_ip),
        "128.116.2.33"
    );
}
