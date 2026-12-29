#[path = "qol_common/mod.rs"]
mod qol_common;

use std::fs;
use std::io::Write;

use qol_common::QolTestSandbox;

#[test]
fn test_tier5_adv_01_disabling_mod_pack_restores_vanilla_on_reapply() {
    let sandbox = QolTestSandbox::with_prefix("t5_mod_disable");
    let _harness = sandbox.enter_in_process_harness();
    let pack_tex = sandbox
        .mod_packs_dir()
        .join("SkyPack")
        .join("content")
        .join("textures");
    fs::create_dir_all(&pack_tex).unwrap();
    let modded = vec![0xAAu8; 256];
    let added = vec![0xBBu8; 256];
    fs::write(pack_tex.join("sky.png"), &modded).unwrap();
    fs::write(pack_tex.join("extra_overlay.png"), &added).unwrap();

    let ver_dir = sandbox.player_version_dir("version-t5mod");
    let ver_tex = ver_dir.join("content").join("textures");
    fs::create_dir_all(&ver_tex).unwrap();
    let vanilla = vec![0x11u8; 256];
    fs::write(ver_tex.join("sky.png"), &vanilla).unwrap();

    let mut cfg = oxidestrap::config::AppConfig::default();
    cfg.mod_pack_order = vec!["SkyPack".to_string()];
    oxidestrap::mods::asset_manager::AssetModManager::apply_mods(&ver_dir, &cfg).unwrap();
    assert_eq!(fs::read(ver_tex.join("sky.png")).unwrap(), modded);
    assert!(ver_tex.join("extra_overlay.png").is_file());

    cfg.disabled_mod_packs = vec!["SkyPack".to_string()];
    oxidestrap::mods::asset_manager::AssetModManager::apply_mods(&ver_dir, &cfg).unwrap();
    assert_eq!(
        fs::read(ver_tex.join("sky.png")).unwrap(),
        vanilla,
        "Disabling a previously deployed mod pack must restore vanilla asset on next apply_mods"
    );
    assert!(
        !ver_tex.join("extra_overlay.png").exists(),
        "Added files from a disabled mod pack must be removed on next apply_mods"
    );
}

#[test]
fn test_tier5_adv_02_mod_pack_mixed_content_and_sibling_assets_not_dropped() {
    let sandbox = QolTestSandbox::with_prefix("t5_mod_mixed");
    let _harness = sandbox.enter_in_process_harness();
    let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
    png.resize(256, 0x11);

    let zip_path = sandbox.temp_dir().join("MixedZip.zip");
    {
        let f = fs::File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("content/textures/a.png", opts).unwrap();
        zw.write_all(&png).unwrap();
        zw.start_file("extra/custom_hud.png", opts).unwrap();
        zw.write_all(&png).unwrap();
        zw.finish().unwrap();
    }

    let packs_dir = sandbox.mod_packs_dir();
    let info = oxidestrap::mods::asset_manager::AssetModManager::import_mod_pack_from_zip_in(
        &packs_dir,
        &zip_path,
    )
    .unwrap();
    assert_eq!(
        info.file_count, 2,
        "Sibling non-content folder files must not be silently dropped on zip import"
    );

    // Also verify mixed folder import and manual mixed pack on disk
    let src_dir = sandbox.temp_dir().join("MixedFolder");
    fs::create_dir_all(src_dir.join("content").join("textures")).unwrap();
    fs::create_dir_all(src_dir.join("extra")).unwrap();
    fs::write(src_dir.join("content").join("textures").join("b.png"), &png).unwrap();
    fs::write(src_dir.join("extra").join("folder_hud.png"), &png).unwrap();
    let folder_info =
        oxidestrap::mods::asset_manager::AssetModManager::import_mod_pack_from_dir_in(
            &packs_dir,
            &src_dir,
        )
        .unwrap();
    assert_eq!(
        folder_info.file_count, 2,
        "Sibling non-content folder files must not be silently dropped on dir import"
    );

    let manual_pack = packs_dir.join("ManualMixed");
    fs::create_dir_all(manual_pack.join("content").join("textures")).unwrap();
    fs::create_dir_all(manual_pack.join("extra")).unwrap();
    fs::write(manual_pack.join("content").join("textures").join("m.png"), &png).unwrap();
    fs::write(manual_pack.join("extra").join("manual_hud.png"), &png).unwrap();

    let ver_dir = sandbox.player_version_dir("version-t5mixed");
    fs::create_dir_all(ver_dir.join("content")).unwrap();
    let mut cfg = oxidestrap::config::AppConfig::default();
    cfg.mod_pack_order = vec![
        info.name.clone(),
        folder_info.name.clone(),
        "ManualMixed".to_string(),
    ];
    let (scanned, _) =
        oxidestrap::mods::asset_manager::AssetModManager::scan_mod_packs_in(&packs_dir, &cfg);
    let manual_scanned = scanned.iter().find(|p| p.name == "ManualMixed").unwrap();
    assert_eq!(manual_scanned.file_count, 2);

    oxidestrap::mods::asset_manager::AssetModManager::apply_mods(&ver_dir, &cfg).unwrap();
    assert!(ver_dir
        .join("content")
        .join("extra")
        .join("custom_hud.png")
        .is_file());
    assert!(ver_dir
        .join("content")
        .join("extra")
        .join("folder_hud.png")
        .is_file());
    assert!(ver_dir
        .join("content")
        .join("extra")
        .join("manual_hud.png")
        .is_file());
}

#[test]
fn test_tier5_adv_03_backup_import_sanitizes_unmapped_unc_paths_and_caps_history() {
    let sandbox = QolTestSandbox::with_prefix("t5_backup_sec");
    let _harness = sandbox.enter_in_process_harness();
    let bpaths = oxidestrap::backup::BackupPaths::for_sandbox_dir(&sandbox.oxidestrap_dir());

    let mut evil_cfg = oxidestrap::config::AppConfig::default();
    evil_cfg.custom_sound_path = Some(r"\\attacker-smb\share\ouch.ogg".to_string());
    evil_cfg.custom_font_path = Some(r"C:\Users\OtherUser\Desktop\missing.ttf".to_string());
    evil_cfg.custom_cursor_path = Some(r"\\attacker-smb\share\cursor.png".to_string());

    let history: Vec<oxidestrap::config::ServerHistoryEntry> = (0..600u64)
        .map(|i| oxidestrap::config::ServerHistoryEntry {
            place_id: Some(1000 + i),
            job_id: Some(format!("job-{}", i)),
            game_name: Some(format!("Game {}", i)),
            username: None,
            server_ip: format!("128.116.{}.{}", (i / 250) + 1, (i % 250) + 1),
            location: "US".to_string(),
            ping_ms: Some(25),
            timestamp: 1000 + i,
            visit_count: 1,
            best_ping_ms: Some(25),
        })
        .collect();

    let manifest = serde_json::json!({
        "schema_version": 1,
        "created_at_unix": 1700000000u64,
        "app_version": "1.0.0",
        "custom_assets": { "font": null, "sound": null, "cursor": null },
        "remapped_paths": {},
        "favorite_servers": [],
        "server_notes": {},
        "server_history": history
    });

    let zip_path = sandbox.temp_dir().join("crafted_backup.zip");
    {
        let f = fs::File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("config.json", opts).unwrap();
        zw.write_all(serde_json::to_string(&evil_cfg).unwrap().as_bytes())
            .unwrap();
        zw.start_file("backup_manifest.json", opts).unwrap();
        zw.write_all(serde_json::to_string(&manifest).unwrap().as_bytes())
            .unwrap();
        zw.finish().unwrap();
    }

    let (restored_cfg, restored_state, summary) =
        oxidestrap::backup::BackupManager::import_full_backup_in(
            &bpaths,
            &oxidestrap::config::AppConfig::default(),
            &zip_path,
        )
        .unwrap();
    assert!(
        restored_cfg.custom_sound_path.is_none(),
        "Unmapped UNC custom_sound_path must be stripped"
    );
    assert!(
        restored_cfg.custom_font_path.is_none(),
        "Unmapped foreign custom_font_path must be stripped"
    );
    assert!(
        restored_cfg.custom_cursor_path.is_none(),
        "Unmapped UNC custom_cursor_path must be stripped"
    );
    assert!(
        restored_state.server_history.len() <= oxidestrap::config::AppState::MAX_SERVER_HISTORY,
        "Restored server_history must respect MAX_SERVER_HISTORY"
    );
    assert_eq!(
        summary.server_history_count,
        restored_state.server_history.len()
    );
    // Newest entries must be retained when capping
    assert_eq!(restored_state.server_history[0].timestamp, 1599);
}

#[test]
fn test_tier5_adv_04_invalid_target_fps_does_not_coerce_to_zero_freeze() {
    for raw in [
        r#"{"DFIntTaskSchedulerTargetFps": "abc"}"#,
        r#"{"DFIntTaskSchedulerTargetFps": null}"#,
        r#"{"DFIntTaskSchedulerTargetFps": false}"#,
        r#"{"DFIntTaskSchedulerTargetFps": 60.5}"#,
        r#"{"DFIntTaskSchedulerTargetFps": -5}"#,
    ] {
        let mut cfg = oxidestrap::config::AppConfig::default();
        cfg.target_fps = 240;
        let parsed: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(raw).unwrap();
        oxidestrap::fastflags::manager::FastFlagManager::sync_config_from_flags_map(
            &parsed, &mut cfg,
        );
        assert_ne!(
            cfg.target_fps, 0,
            "Invalid DFIntTaskSchedulerTargetFps ({}) must not coerce target_fps to 0 freeze",
            raw
        );
        assert_eq!(cfg.target_fps, 240);
    }

    // Valid explicit 0 still maps to 0
    let mut cfg_zero = oxidestrap::config::AppConfig::default();
    let parsed_zero: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(r#"{"DFIntTaskSchedulerTargetFps": 0}"#).unwrap();
    oxidestrap::fastflags::manager::FastFlagManager::sync_config_from_flags_map(
        &parsed_zero,
        &mut cfg_zero,
    );
    assert_eq!(cfg_zero.target_fps, 0);
}

#[test]
fn test_tier5_adv_05_log_mirror_capacity_zero_stores_zero_entries() {
    let mirror = oxidestrap::launcher::log_watcher::LogMirror::with_capacity(0);
    mirror.push_entry(oxidestrap::launcher::log_watcher::LogEntry {
        timestamp: "2026-12-02T00:00:00.000Z".to_string(),
        uptime_sec: Some(1.0),
        thread_id: Some(1),
        channel: "[FLog::Output]".to_string(),
        level: oxidestrap::launcher::log_watcher::LogLevel::Info,
        message: "hello".to_string(),
        raw: "hello".to_string(),
        in_game: true,
    });
    assert_eq!(mirror.len(), 0);
}

#[test]
fn test_tier5_adv_06_log_mirror_exclude_luau_applies_when_level_filter_none() {
    use oxidestrap::launcher::log_watcher::{LogEntry, LogLevel, LogMirror, LogSearchOptions};
    let mirror = LogMirror::with_capacity(16);
    mirror.push_entry(LogEntry {
        timestamp: "2026-12-02T00:00:00.000Z".into(),
        uptime_sec: Some(1.0),
        thread_id: Some(1),
        channel: "[Output]".into(),
        level: LogLevel::Error,
        message: "luau error".into(),
        raw: "luau error".into(),
        in_game: true,
    });
    mirror.push_entry(LogEntry {
        timestamp: "2026-12-02T00:00:01.000Z".into(),
        uptime_sec: Some(2.0),
        thread_id: Some(1),
        channel: "[FLog::Graphics]".into(),
        level: LogLevel::Error,
        message: "engine error".into(),
        raw: "engine error".into(),
        in_game: true,
    });
    let opts = LogSearchOptions {
        level_filter: None,
        channel_filter: None,
        exclude_luau_output: true,
        luau_in_game_only: false,
        case_sensitive: false,
        use_regex: false,
    };
    let filtered = mirror.filter_entries_advanced("", &opts).unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].channel, "[FLog::Graphics]");
}

#[test]
fn test_tier5_adv_07_rejoining_server_updates_timestamp_for_newest_sort() {
    let sandbox = QolTestSandbox::with_prefix("t5_history_rejoin");
    let _harness = sandbox.enter_in_process_harness();
    let mut state = oxidestrap::config::AppState::default();
    state.server_history = vec![
        oxidestrap::config::ServerHistoryEntry {
            place_id: Some(111),
            job_id: Some("job-a".into()),
            game_name: Some("Server A".into()),
            username: None,
            server_ip: "128.116.1.10".into(),
            location: "US".into(),
            ping_ms: Some(50),
            timestamp: 100,
            visit_count: 1,
            best_ping_ms: Some(50),
        },
        oxidestrap::config::ServerHistoryEntry {
            place_id: Some(222),
            job_id: Some("job-b".into()),
            game_name: Some("Server B".into()),
            username: None,
            server_ip: "128.116.1.20".into(),
            location: "US".into(),
            ping_ms: Some(30),
            timestamp: 200,
            visit_count: 1,
            best_ping_ms: Some(30),
        },
    ];
    state.save().unwrap();
    oxidestrap::config::AppState::record_server_history(
        "128.116.1.10",
        "US",
        Some(25),
        Some(111),
        Some("job-a".into()),
    );
    let reloaded = oxidestrap::config::AppState::load_raw();
    let sorted =
        oxidestrap::ui::tabs::server_history_panel::sort_and_filter_server_history_with_filters(
            &reloaded.server_history,
            &reloaded,
            "",
            oxidestrap::config::ServerHistorySort::Newest,
            false,
            false,
            None,
        );
    assert_eq!(
        sorted[0].place_id,
        Some(111),
        "Just-rejoined server must sort first under Newest"
    );
    assert_eq!(sorted[0].visit_count, 2);
    assert!(sorted[0].timestamp > 200);
}

#[test]
fn test_tier5_adv_08_quick_join_rejects_or_escapes_query_param_injection() {
    for bad_jid in [
        "abc&placeId=9999",
        "abc=123",
        "abc?extra=1",
        "abc#frag",
        "abc def",
        "abc\nplaceId=9999",
    ] {
        let uri = oxidestrap::launcher::protocol::LaunchParams::parse_quick_join_input(
            "roblox://experiences/start?placeId=1818",
            Some(bad_jid),
        );
        assert!(
            uri.is_err(),
            "Injected optional_job_id {:?} must be rejected: {:?}",
            bad_jid,
            uri
        );

        let shorthand = format!("1818:{}", bad_jid);
        let uri2 = oxidestrap::launcher::protocol::LaunchParams::parse_quick_join_input(
            &shorthand, None,
        );
        assert!(
            uri2.is_err(),
            "Injected inline job_id {:?} must be rejected: {:?}",
            shorthand,
            uri2
        );
    }

    let valid = oxidestrap::launcher::protocol::LaunchParams::parse_quick_join_input(
        "roblox://experiences/start?placeId=1818",
        Some("job-uuid_123.ok"),
    )
    .unwrap();
    assert_eq!(
        valid,
        "roblox://experiences/start?placeId=1818&gameInstanceId=job-uuid_123.ok"
    );
}

#[test]
fn test_tier5_adv_09_studio_incompatible_reason_case_insensitive_qt6_guard() {
    for key in [
        "fflaghandlealtenterfullscreenmanually",
        "FFLAGDEBUGGRAPHICSDISABLEDIRECT3D11",
        "fflagdebuggraphicspreferopengl",
        "FFLAGDEBUGDISABLEGPUCRASHHANDLING",
    ] {
        assert!(
            oxidestrap::fastflags::manager::FastFlagManager::studio_incompatible_reason(key)
                .is_some(),
            "Case variant '{}' of Studio-incompatible flag must be flagged",
            key
        );
    }
}

#[test]
fn test_tier5_adv_10_overlay_banner_parses_themes_preview_ping_format() {
    let parsed = oxidestrap::ui::overlay_hud::ParsedOverlayBanner::parse(
        "OxideStrap - Connected to Server",
        "Server Location: Tokyo, Japan\nServer IP: 128.116.30.33 | Ping: 24 ms",
    );
    assert_eq!(parsed.detail, "128.116.30.33");
    assert_eq!(parsed.ping_ms, Some(24));

    let privacy = oxidestrap::ui::overlay_hud::ParsedOverlayBanner::parse(
        "OxideStrap - Connected to Server",
        "Server Location: Tokyo, Japan\nServer IP: Hidden (Privacy Mode) | Ping: 38 ms",
    );
    assert_eq!(privacy.detail, "Hidden (Privacy Mode)");
    assert_eq!(privacy.ping_ms, Some(38));
}

#[test]
fn test_tier5_adv_11_backup_import_sanitizes_restored_profile_unc_paths() {
    let sandbox = QolTestSandbox::with_prefix("t5_backup_prof_unc");
    let _harness = sandbox.enter_in_process_harness();
    let bpaths = oxidestrap::backup::BackupPaths::for_sandbox_dir(&sandbox.oxidestrap_dir());

    let main_cfg = oxidestrap::config::AppConfig::default();
    let mut prof_cfg = oxidestrap::config::AppConfig::default();
    prof_cfg.active_profile_name = Some("EvilProf".to_string());
    prof_cfg.custom_font_path = Some(r"\\attacker-smb\share\font.ttf".to_string());
    prof_cfg.custom_sound_path = Some(r"\\attacker-smb\share\ouch.ogg".to_string());
    prof_cfg.custom_cursor_path = Some(r"C:\ForeignUser\cursor.png".to_string());

    let zip_path = sandbox.temp_dir().join("profile_unc_backup.zip");
    {
        let f = fs::File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("config.json", opts).unwrap();
        zw.write_all(serde_json::to_string(&main_cfg).unwrap().as_bytes())
            .unwrap();
        zw.start_file("profiles/EvilProf.json", opts).unwrap();
        zw.write_all(serde_json::to_string(&prof_cfg).unwrap().as_bytes())
            .unwrap();
        zw.finish().unwrap();
    }

    let (_, _, summary) = oxidestrap::backup::BackupManager::import_full_backup_in(
        &bpaths,
        &oxidestrap::config::AppConfig::default(),
        &zip_path,
    )
    .unwrap();
    assert_eq!(summary.profiles_count, 1);

    let restored_prof_raw = fs::read_to_string(bpaths.profiles_dir.join("EvilProf.json")).unwrap();
    let restored_prof: oxidestrap::config::AppConfig =
        serde_json::from_str(&restored_prof_raw).unwrap();
    assert!(
        restored_prof.custom_font_path.is_none(),
        "Unmapped UNC custom_font_path in restored profile must be stripped"
    );
    assert!(
        restored_prof.custom_sound_path.is_none(),
        "Unmapped UNC custom_sound_path in restored profile must be stripped"
    );
    assert!(
        restored_prof.custom_cursor_path.is_none(),
        "Unmapped foreign custom_cursor_path in restored profile must be stripped"
    );
}

#[test]
fn test_tier5_adv_12_crash_doctor_flags_non_numeric_target_fps_as_critical() {
    let cfg = oxidestrap::config::AppConfig::default();
    let raw_flags = r#"{"DFIntTaskSchedulerTargetFps": "abc"}"#;
    let critical =
        oxidestrap::launcher::crash_doctor::CrashDoctor::diagnose_prelaunch_critical_flags(
            &cfg,
            Some(raw_flags),
        );
    assert!(
        !critical.is_empty(),
        "Non-numeric DFIntTaskSchedulerTargetFps must trigger a pre-launch critical CrashDoctor issue"
    );
    assert!(critical
        .iter()
        .any(|i| i.affected_keys.iter().any(|k| k == "DFIntTaskSchedulerTargetFps")));
}

#[test]
fn test_tier5_adv_13_optimistic_launch_prepare_honors_safe_mode_without_exe() {
    let sandbox = QolTestSandbox::with_prefix("t5_opt_safe");
    let _harness = sandbox.enter_in_process_harness();
    let ver_dir = sandbox.create_fake_player_version("version-t5optsafe");
    let ver_tex = ver_dir.join("content").join("textures");
    fs::create_dir_all(&ver_tex).unwrap();
    let vanilla_sky = vec![0x22u8; 128];
    fs::write(ver_tex.join("sky.png"), &vanilla_sky).unwrap();

    // Seed mod pack + custom flag + GlobalBasicSettings_13.xml
    let pack_tex = sandbox
        .mod_packs_dir()
        .join("OptPack")
        .join("content")
        .join("textures");
    fs::create_dir_all(&pack_tex).unwrap();
    fs::write(pack_tex.join("sky.png"), vec![0x99u8; 128]).unwrap();
    fs::write(pack_tex.join("added.png"), vec![0x88u8; 128]).unwrap();

    let mut cfg = oxidestrap::config::AppConfig::default();
    cfg.target_fps = 360;
    cfg.custom_flags
        .insert("FFlagUserTestOpt".to_string(), serde_json::json!("True"));
    cfg.mod_pack_order = vec!["OptPack".to_string()];
    cfg.save().unwrap();

    oxidestrap::fastflags::manager::FastFlagManager::apply_to_version(&ver_dir, &cfg).unwrap();
    oxidestrap::mods::asset_manager::AssetModManager::apply_mods(&ver_dir, &cfg).unwrap();
    assert!(ver_dir
        .join("ClientSettings")
        .join("ClientAppSettings.json")
        .is_file());
    assert!(ver_tex.join("added.png").is_file());

    let xml_path = sandbox.roblox_dir().join("GlobalBasicSettings_13.xml");
    let sentinel_xml = "<Settings><Properties><int name=\"FramerateCap\">60</int></Properties></Settings>";
    fs::write(&xml_path, sentinel_xml).unwrap();

    let mut safe_params = oxidestrap::launcher::protocol::LaunchParams::default();
    safe_params.safe_mode = true;

    // Without RobloxPlayerBeta.exe, try_optimistic_launch must return Err cleanly
    assert!(
        oxidestrap::launcher::fast_launch::FastLaunchEngine::try_optimistic_launch(
            &safe_params,
            &cfg
        )
        .is_err()
    );

    // Safe-mode preparation must clear ClientAppSettings.json, strip/restore mods, and skip XML overwrite
    oxidestrap::launcher::fast_launch::FastLaunchEngine::prepare_optimistic_launch_version_dir(
        &ver_dir,
        &safe_params,
        &cfg,
    );

    assert!(!ver_dir
        .join("ClientSettings")
        .join("ClientAppSettings.json")
        .exists());
    assert_eq!(fs::read(ver_tex.join("sky.png")).unwrap(), vanilla_sky);
    assert!(!ver_tex.join("added.png").exists());
    assert_eq!(fs::read_to_string(&xml_path).unwrap(), sentinel_xml);
    assert!(pack_tex.join("added.png").is_file());
}

#[test]
fn test_tier5_adv_14_deleting_mod_pack_restores_vanilla_on_reapply() {
    let sandbox = QolTestSandbox::with_prefix("t5_mod_delete");
    let _harness = sandbox.enter_in_process_harness();
    let pack_dir = sandbox.mod_packs_dir().join("DeletedPack");
    let pack_tex = pack_dir.join("content").join("textures");
    fs::create_dir_all(&pack_tex).unwrap();
    fs::write(pack_tex.join("sky.png"), vec![0xCDu8; 128]).unwrap();
    fs::write(pack_tex.join("orphan.png"), vec![0xEFu8; 128]).unwrap();

    let ver_dir = sandbox.player_version_dir("version-t5moddel");
    let ver_tex = ver_dir.join("content").join("textures");
    fs::create_dir_all(&ver_tex).unwrap();
    let vanilla = vec![0x33u8; 128];
    fs::write(ver_tex.join("sky.png"), &vanilla).unwrap();

    let mut cfg = oxidestrap::config::AppConfig::default();
    cfg.mod_pack_order = vec!["DeletedPack".to_string()];
    oxidestrap::mods::asset_manager::AssetModManager::apply_mods(&ver_dir, &cfg).unwrap();
    assert!(ver_tex.join("orphan.png").is_file());

    // Delete the mod pack from disk and re-apply mods
    fs::remove_dir_all(&pack_dir).unwrap();
    oxidestrap::mods::asset_manager::AssetModManager::apply_mods(&ver_dir, &cfg).unwrap();

    assert_eq!(fs::read(ver_tex.join("sky.png")).unwrap(), vanilla);
    assert!(!ver_tex.join("orphan.png").exists());
}

#[test]
fn test_tier5_adv_15_mixed_manual_mod_pack_disable_and_safe_mode_cleanup() {
    let sandbox = QolTestSandbox::with_prefix("t5_mod_mixed_cleanup");
    let _harness = sandbox.enter_in_process_harness();

    let pack_dir = sandbox.mod_packs_dir().join("ManualMixed");
    fs::create_dir_all(pack_dir.join("content").join("textures")).unwrap();
    fs::create_dir_all(pack_dir.join("extra")).unwrap();
    fs::create_dir_all(pack_dir.join("extra_overwritten")).unwrap();

    let modded_sky = vec![0xA1u8; 256];
    let added_extra = vec![0xB2u8; 256];
    let added_root = vec![0xC3u8; 256];
    let modded_extra_over = vec![0xD4u8; 256];
    let modded_root_over = vec![0xE5u8; 256];

    fs::write(pack_dir.join("content").join("textures").join("sky.png"), &modded_sky).unwrap();
    fs::write(pack_dir.join("extra").join("manual_hud.png"), &added_extra).unwrap();
    fs::write(pack_dir.join("hud.png"), &added_root).unwrap();
    fs::write(
        pack_dir.join("extra_overwritten").join("existing.png"),
        &modded_extra_over,
    )
    .unwrap();
    fs::write(pack_dir.join("root_overwritten.png"), &modded_root_over).unwrap();

    let ver_dir = sandbox.player_version_dir("version-t5mixedclean");
    let ver_content = ver_dir.join("content");
    fs::create_dir_all(ver_content.join("textures")).unwrap();
    fs::create_dir_all(ver_content.join("extra_overwritten")).unwrap();

    let vanilla_sky = vec![0x11u8; 256];
    let vanilla_extra_over = vec![0x22u8; 256];
    let vanilla_root_over = vec![0x33u8; 256];
    fs::write(ver_content.join("textures").join("sky.png"), &vanilla_sky).unwrap();
    fs::write(
        ver_content.join("extra_overwritten").join("existing.png"),
        &vanilla_extra_over,
    )
    .unwrap();
    fs::write(ver_content.join("root_overwritten.png"), &vanilla_root_over).unwrap();

    let mut cfg = oxidestrap::config::AppConfig::default();
    cfg.mod_pack_order = vec!["ManualMixed".to_string()];

    // 1. Apply mixed manual pack and verify manifest paths + backups
    oxidestrap::mods::asset_manager::AssetModManager::apply_mods(&ver_dir, &cfg).unwrap();
    assert_eq!(
        fs::read(ver_content.join("textures").join("sky.png")).unwrap(),
        modded_sky
    );
    assert_eq!(
        fs::read(ver_content.join("extra").join("manual_hud.png")).unwrap(),
        added_extra
    );
    assert_eq!(fs::read(ver_content.join("hud.png")).unwrap(), added_root);
    assert_eq!(
        fs::read(ver_content.join("extra_overwritten").join("existing.png")).unwrap(),
        modded_extra_over
    );
    assert_eq!(
        fs::read(ver_content.join("root_overwritten.png")).unwrap(),
        modded_root_over
    );

    let manifest_raw = fs::read_to_string(ver_dir.join(".oxidestrap_mod_manifest.json")).unwrap();
    let manifest_val: serde_json::Value = serde_json::from_str(&manifest_raw).unwrap();
    let overwritten: Vec<&str> = manifest_val["overwritten"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    let added: Vec<&str> = manifest_val["added"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();

    assert!(overwritten.contains(&"textures/sky.png"), "got {:?}", overwritten);
    assert!(
        overwritten.contains(&"extra_overwritten/existing.png"),
        "got {:?}",
        overwritten
    );
    assert!(
        overwritten.contains(&"root_overwritten.png"),
        "got {:?}",
        overwritten
    );
    assert!(added.contains(&"extra/manual_hud.png"), "got {:?}", added);
    assert!(added.contains(&"hud.png"), "got {:?}", added);

    // 2. Disable the mixed pack and re-run apply_mods -> vanilla restored, zero stale sibling/root files
    cfg.disabled_mod_packs = vec!["ManualMixed".to_string()];
    oxidestrap::mods::asset_manager::AssetModManager::apply_mods(&ver_dir, &cfg).unwrap();

    assert_eq!(
        fs::read(ver_content.join("textures").join("sky.png")).unwrap(),
        vanilla_sky
    );
    assert_eq!(
        fs::read(ver_content.join("extra_overwritten").join("existing.png")).unwrap(),
        vanilla_extra_over
    );
    assert_eq!(
        fs::read(ver_content.join("root_overwritten.png")).unwrap(),
        vanilla_root_over
    );
    assert!(!ver_content.join("extra").join("manual_hud.png").exists());
    assert!(!ver_content.join("extra").exists());
    assert!(!ver_content.join("hud.png").exists());
    assert!(!ver_dir.join(".oxidestrap_mod_manifest.json").exists());
    assert!(!ver_dir.join(".oxidestrap_vanilla_backup").exists());

    // 3. Re-enable, re-apply, then strip_mods_for_safe_mode -> vanilla restored, zero stale sibling/root files
    cfg.disabled_mod_packs.clear();
    oxidestrap::mods::asset_manager::AssetModManager::apply_mods(&ver_dir, &cfg).unwrap();
    assert!(ver_content.join("extra").join("manual_hud.png").is_file());
    assert!(ver_content.join("hud.png").is_file());

    oxidestrap::mods::asset_manager::AssetModManager::strip_mods_for_safe_mode(&ver_dir).unwrap();
    assert_eq!(
        fs::read(ver_content.join("textures").join("sky.png")).unwrap(),
        vanilla_sky
    );
    assert_eq!(
        fs::read(ver_content.join("extra_overwritten").join("existing.png")).unwrap(),
        vanilla_extra_over
    );
    assert_eq!(
        fs::read(ver_content.join("root_overwritten.png")).unwrap(),
        vanilla_root_over
    );
    assert!(!ver_content.join("extra").join("manual_hud.png").exists());
    assert!(!ver_content.join("extra").exists());
    assert!(!ver_content.join("hud.png").exists());
    assert!(!ver_dir.join(".oxidestrap_mod_manifest.json").exists());
    assert!(!ver_dir.join(".oxidestrap_vanilla_backup").exists());

    // Source mod pack files must remain untouched
    assert!(pack_dir.join("extra").join("manual_hud.png").is_file());
    assert!(pack_dir.join("hud.png").is_file());
}

#[test]
fn test_tier5_adv_16_auto_profile_and_profile_switch_do_not_leak_custom_flags() {
    let sandbox = QolTestSandbox::with_prefix("t5_profile_flag_leak");
    let _harness = sandbox.enter_in_process_harness();
    let ver_dir = sandbox.create_fake_player_version("version-test01");
    let ver_settings_file = ver_dir.join("ClientSettings").join("ClientAppSettings.json");

    let mut comp_cfg = oxidestrap::config::AppConfig::default();
    comp_cfg.target_fps = 240;
    comp_cfg.custom_flags.insert(
        "FFlagCompProfileOnly".to_string(),
        serde_json::json!("True"),
    );
    oxidestrap::profiles::ProfileManager::save_profile("CompTest", &comp_cfg).unwrap();

    let mut default_cfg = oxidestrap::config::AppConfig::default();
    default_cfg.target_fps = 144;
    default_cfg.custom_flags.clear();
    default_cfg
        .place_profile_rules
        .insert(1818, "CompTest".to_string());
    default_cfg.save().unwrap();

    // Part 1: Auto-profile PlaceId launch applies FFlagCompProfileOnly, then subsequent unbound launch must NOT retain it
    let mut cfg1 = oxidestrap::config::AppConfig::load();
    assert!(
        oxidestrap::profiles::ProfileManager::apply_place_profile_for_launch(
            &mut cfg1,
            Some(1818),
            false,
            false,
        )
    );
    oxidestrap::fastflags::manager::FastFlagManager::apply_to_version(&ver_dir, &cfg1).unwrap();
    let after_launch1 = fs::read_to_string(&ver_settings_file).unwrap();
    assert!(
        after_launch1.contains("FFlagCompProfileOnly"),
        "Bound auto-profile must deploy FFlagCompProfileOnly on Launch 1"
    );
    oxidestrap::profiles::ProfileManager::release_auto_profile_pid(None);

    let mut cfg2 = oxidestrap::config::AppConfig::load();
    assert!(
        !oxidestrap::profiles::ProfileManager::apply_place_profile_for_launch(
            &mut cfg2,
            Some(9999),
            false,
            false,
        )
    );
    oxidestrap::fastflags::manager::FastFlagManager::apply_to_version(&ver_dir, &cfg2).unwrap();
    let after_launch2 = fs::read_to_string(&ver_settings_file).unwrap();
    assert!(
        !after_launch2.contains("FFlagCompProfileOnly"),
        "Unbound Launch 2 must NOT retain prior auto-profile FFlagCompProfileOnly:\n{}",
        after_launch2
    );
    let parsed_launch2: serde_json::Value = serde_json::from_str(&after_launch2).unwrap();
    assert_eq!(parsed_launch2["DFIntTaskSchedulerTargetFps"], 144);

    // Part 2: Switching from saved profile with FFlagProfileA to saved profile with custom_flags = {} via MainWindow::refresh_after_config_replace
    let mut prof_a = oxidestrap::config::AppConfig::default();
    prof_a.target_fps = 165;
    prof_a
        .custom_flags
        .insert("FFlagProfileA".to_string(), serde_json::json!("True"));
    oxidestrap::profiles::ProfileManager::save_profile("ProfileA", &prof_a).unwrap();

    let mut prof_b = oxidestrap::config::AppConfig::default();
    prof_b.target_fps = 240;
    prof_b.custom_flags.clear();
    oxidestrap::profiles::ProfileManager::save_profile("ProfileB", &prof_b).unwrap();

    // Seed ProfileA on disk (version dir + root ClientSettings mirror) and open MainWindow
    oxidestrap::fastflags::manager::FastFlagManager::apply_profile_to_version(&ver_dir, &prof_a)
        .unwrap();
    prof_a.save().unwrap();
    let mut win = oxidestrap::ui::app::MainWindow::new();
    assert!(
        win.flags_editor_text().contains("FFlagProfileA"),
        "MainWindow must initially reflect ProfileA flags"
    );

    let loaded_b = oxidestrap::profiles::ProfileManager::load_profile("ProfileB", &prof_a).unwrap();
    win.replace_config_and_refresh(loaded_b);

    assert!(
        !win.flags_editor_text().contains("FFlagProfileA"),
        "MainWindow flags_editor_text must NOT retain FFlagProfileA after switching to ProfileB:\n{}",
        win.flags_editor_text()
    );
    let root_client_settings = oxidestrap::config::Paths::roblox_client_settings_file();
    if root_client_settings.is_file() {
        let root_raw = fs::read_to_string(&root_client_settings).unwrap();
        assert!(
            !root_raw.contains("FFlagProfileA"),
            "Root ClientAppSettings.json must NOT retain FFlagProfileA:\n{}",
            root_raw
        );
    }

    // Even if disk ClientAppSettings.json had stale unmanaged FFlagProfileA (e.g. pre-backup replace), refresh_after_config_replace clears it
    fs::write(
        &root_client_settings,
        r#"{"FFlagProfileA": "True", "DFIntTaskSchedulerTargetFps": 165}"#,
    )
    .unwrap();
    win.refresh_after_config_replace();
    assert!(!win.flags_editor_text().contains("FFlagProfileA"));
    let root_raw_after = fs::read_to_string(&root_client_settings).unwrap();
    assert!(!root_raw_after.contains("FFlagProfileA"));
}

#[test]
fn test_tier5_adv_17_player_incompatible_reason_case_insensitive_guard() {
    use oxidestrap::fastflags::catalog::{FlagCategory, FlagScope, OnlineFlagItem};
    use oxidestrap::fastflags::manager::FastFlagManager;

    let catalog = vec![OnlineFlagItem {
        name: "FFlagSpecialToolMode".to_string(),
        category: FlagCategory::Debug,
        scope: FlagScope::Studio,
        description: "Studio-only tool mode".to_string(),
        default_val_str: "False".to_string(),
        flag_type: "Bool".to_string(),
    }];

    let incompatible_keys = [
        "fflagdebuggraphicsprefermetal",
        "FFlagDebugDisableGPUCrashHandling",
        "fflagdebuggraphicspreferopengl",
        "fflagdebugforcevulkansurface",
        "fflagspecialtoolmode",
    ];

    for key in incompatible_keys {
        assert!(
            FastFlagManager::player_incompatible_reason(key, Some(&catalog)).is_some(),
            "Case variant '{}' must be flagged as incompatible with Player",
            key
        );
    }

    let mut studio_map = serde_json::Map::new();
    for key in incompatible_keys {
        studio_map.insert(key.to_string(), serde_json::json!("True"));
    }
    studio_map.insert("FFlagSafeSyncKey".to_string(), serde_json::json!("True"));

    let mut player_map = serde_json::Map::new();
    let sync_res = FastFlagManager::sync_studio_to_player_map(
        &studio_map,
        &mut player_map,
        None,
        Some(&catalog),
    );

    assert_eq!(sync_res.copied_keys, vec!["FFlagSafeSyncKey".to_string()]);
    assert_eq!(sync_res.skipped_incompatible.len(), incompatible_keys.len());
    for key in incompatible_keys {
        assert!(
            !player_map.contains_key(key),
            "Incompatible mixed-case key '{}' must NOT be copied to Player",
            key
        );
    }
    assert_eq!(
        player_map.get("FFlagSafeSyncKey"),
        Some(&serde_json::json!("True"))
    );
}

#[test]
fn test_tier5_adv_18_backup_import_strips_unmapped_relative_traversal_asset_paths() {
    let sandbox = QolTestSandbox::with_prefix("t5_backup_rel_trav");
    let _harness = sandbox.enter_in_process_harness();
    let bpaths = oxidestrap::backup::BackupPaths::for_sandbox_dir(&sandbox.oxidestrap_dir());

    let mut evil_cfg = oxidestrap::config::AppConfig::default();
    evil_cfg.custom_sound_path = Some(r"..\..\Windows\Media\chimes.wav".to_string());
    evil_cfg.custom_font_path = Some("../secret/font.ttf".to_string());
    evil_cfg.custom_cursor_path = Some(r"..\..\cursor.png".to_string());

    let mut evil_prof = oxidestrap::config::AppConfig::default();
    evil_prof.active_profile_name = Some("EvilProf".to_string());
    evil_prof.custom_sound_path = Some(r"..\..\evil.ogg".to_string());
    evil_prof.custom_font_path = Some("sub/../../evil.ttf".to_string());
    evil_prof.custom_cursor_path = Some("..\\evil_cursor.png".to_string());

    let mut safe_rel_prof = oxidestrap::config::AppConfig::default();
    safe_rel_prof.active_profile_name = Some("SafeRelProf".to_string());
    safe_rel_prof.custom_sound_path = Some("assets/custom/ouch.ogg".to_string());
    safe_rel_prof.custom_font_path = Some("fonts/my..font.ttf".to_string());

    let zip_path = sandbox.temp_dir().join("rel_traversal_backup.zip");
    {
        let f = fs::File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("config.json", opts).unwrap();
        zw.write_all(serde_json::to_string(&evil_cfg).unwrap().as_bytes())
            .unwrap();
        zw.start_file("profiles/EvilProf.json", opts).unwrap();
        zw.write_all(serde_json::to_string(&evil_prof).unwrap().as_bytes())
            .unwrap();
        zw.start_file("profiles/SafeRelProf.json", opts).unwrap();
        zw.write_all(serde_json::to_string(&safe_rel_prof).unwrap().as_bytes())
            .unwrap();
        zw.finish().unwrap();
    }

    let (imported_cfg, _, summary) = oxidestrap::backup::BackupManager::import_full_backup_in(
        &bpaths,
        &oxidestrap::config::AppConfig::default(),
        &zip_path,
    )
    .unwrap();
    assert_eq!(summary.profiles_count, 2);

    assert!(
        imported_cfg.custom_sound_path.is_none(),
        "Unmapped relative traversal custom_sound_path must be stripped"
    );
    assert!(
        imported_cfg.custom_font_path.is_none(),
        "Unmapped relative traversal custom_font_path must be stripped"
    );
    assert!(
        imported_cfg.custom_cursor_path.is_none(),
        "Unmapped relative traversal custom_cursor_path must be stripped"
    );

    let restored_prof_raw = fs::read_to_string(bpaths.profiles_dir.join("EvilProf.json")).unwrap();
    let restored_prof: oxidestrap::config::AppConfig =
        serde_json::from_str(&restored_prof_raw).unwrap();
    assert!(
        restored_prof.custom_sound_path.is_none(),
        "Unmapped relative traversal custom_sound_path in profile must be stripped"
    );
    assert!(
        restored_prof.custom_font_path.is_none(),
        "Unmapped relative traversal custom_font_path in profile must be stripped"
    );
    assert!(
        restored_prof.custom_cursor_path.is_none(),
        "Unmapped relative traversal custom_cursor_path in profile must be stripped"
    );

    let restored_safe_raw =
        fs::read_to_string(bpaths.profiles_dir.join("SafeRelProf.json")).unwrap();
    let restored_safe: oxidestrap::config::AppConfig =
        serde_json::from_str(&restored_safe_raw).unwrap();
    assert_eq!(
        restored_safe.custom_sound_path.as_deref(),
        Some("assets/custom/ouch.ogg")
    );
    assert_eq!(
        restored_safe.custom_font_path.as_deref(),
        Some("fonts/my..font.ttf")
    );
}

#[test]
fn test_tier5_adv_19_tray_apply_profile_syncs_disk_flags_without_startup_reversion() {
    use oxidestrap::config::{AppConfig, Paths, RenderingApi};
    use oxidestrap::fastflags::manager::FastFlagManager;
    use oxidestrap::profiles::{BuiltInPreset, ProfileManager};
    use oxidestrap::tray::{TrayCompanion, TrayProfileAction};

    let sandbox = QolTestSandbox::with_prefix("t5_tray_sync");
    let _harness = sandbox.enter_in_process_harness();
    let ver_dir = sandbox.create_fake_player_version("version-t5tray");

    // 1. Seed Profile A on config + disk (including authoritative mirrors)
    let mut prof_a = AppConfig::default();
    prof_a.target_fps = 120;
    prof_a.rendering_api = RenderingApi::Direct3D11;
    prof_a
        .custom_flags
        .insert("FFlagOldProfileFlag".to_string(), serde_json::json!("True"));
    prof_a.save().unwrap();
    FastFlagManager::apply_to_version(&ver_dir, &prof_a).unwrap();
    FastFlagManager::sync_authoritative_mirrors_only(&prof_a).unwrap();

    // 2. Save Profile B ("Competitive")
    let mut prof_b = AppConfig::default();
    prof_b.target_fps = 240;
    prof_b.rendering_api = RenderingApi::Vulkan;
    prof_b.custom_flags.insert(
        "FFlagNewCompetitiveFlag".to_string(),
        serde_json::json!("True"),
    );
    ProfileManager::save_profile("Competitive", &prof_b).unwrap();

    // 3. Switch via TrayCompanion::apply_profile_action and simulate MainWindow startup reconcile
    TrayCompanion::apply_profile_action(&TrayProfileAction::SavedProfile(
        "Competitive".to_string(),
    ))
    .unwrap();

    let after_tray = AppConfig::load();
    assert_eq!(after_tray.target_fps, 240);
    assert_eq!(after_tray.rendering_api, RenderingApi::Vulkan);

    let (live_json, _) = FastFlagManager::get_live_flags_json(&after_tray, None);
    let live_map: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&FastFlagManager::strip_json_comments(&live_json)).unwrap();
    let mut reconciled = after_tray.clone();
    FastFlagManager::sync_config_from_flags_map(&live_map, &mut reconciled);
    assert_eq!(reconciled.target_fps, 240);
    assert_eq!(reconciled.rendering_api, RenderingApi::Vulkan);
    assert_eq!(
        reconciled.custom_flags.get("FFlagNewCompetitiveFlag"),
        Some(&serde_json::json!("True"))
    );
    assert!(!reconciled.custom_flags.contains_key("FFlagOldProfileFlag"));

    let roblox_mirror = fs::read_to_string(Paths::roblox_client_settings_file()).unwrap();
    let mods_mirror = fs::read_to_string(Paths::oxidestrap_mods_client_settings_file()).unwrap();
    for mirror in [&roblox_mirror, &mods_mirror] {
        assert!(mirror.contains("FFlagNewCompetitiveFlag"));
        assert!(!mirror.contains("FFlagOldProfileFlag"));
    }

    // 4. Repeat with NO Player version dir: built-in preset + saved profile switch update both mirrors cleanly
    fs::remove_dir_all(&ver_dir).unwrap();
    TrayCompanion::apply_profile_action(&TrayProfileAction::BuiltIn(
        BuiltInPreset::AfkLowPower,
    ))
    .unwrap();
    let after_afk = AppConfig::load();
    assert_eq!(after_afk.target_fps, 30);
    assert_eq!(after_afk.rendering_api, RenderingApi::Direct3D11);
    let roblox_after_afk = fs::read_to_string(Paths::roblox_client_settings_file()).unwrap();
    let mods_after_afk =
        fs::read_to_string(Paths::oxidestrap_mods_client_settings_file()).unwrap();
    for mirror in [&roblox_after_afk, &mods_after_afk] {
        assert!(mirror.contains("\"DFIntTaskSchedulerTargetFps\": 30"));
        assert!(mirror.contains("\"FFlagDebugGraphicsPreferD3D11\": \"True\""));
        assert!(!mirror.contains("\"FFlagDebugGraphicsPreferVulkan\": \"True\""));
    }

    let mut clean_prof = AppConfig::default();
    clean_prof.target_fps = 144;
    clean_prof.rendering_api = RenderingApi::Direct3D11;
    clean_prof.custom_flags.clear();
    ProfileManager::save_profile("Clean144", &clean_prof).unwrap();
    TrayCompanion::apply_profile_action(&TrayProfileAction::SavedProfile("Clean144".to_string()))
        .unwrap();
    let roblox_after_clean = fs::read_to_string(Paths::roblox_client_settings_file()).unwrap();
    let mods_after_clean =
        fs::read_to_string(Paths::oxidestrap_mods_client_settings_file()).unwrap();
    for mirror in [&roblox_after_clean, &mods_after_clean] {
        assert!(mirror.contains("\"DFIntTaskSchedulerTargetFps\": 144"));
        assert!(!mirror.contains("FFlagNewCompetitiveFlag"));
    }

    // 5. External version dir outside %LocalAppData%\Roblox\Versions (e.g. ProgramFiles)
    let ext_ver_dir = sandbox
        .program_files_dir()
        .join("Roblox")
        .join("Versions")
        .join("version-t5ext");
    fs::create_dir_all(ext_ver_dir.join("ClientSettings")).unwrap();
    fs::write(
        ext_ver_dir.join("ClientSettings").join("ClientAppSettings.json"),
        r#"{"FFlagOldProfileFlag": "True", "DFIntTaskSchedulerTargetFps": 120}"#,
    )
    .unwrap();
    FastFlagManager::apply_profile_to_version(&ext_ver_dir, &prof_b).unwrap();
    let ext_after =
        fs::read_to_string(ext_ver_dir.join("ClientSettings").join("ClientAppSettings.json"))
            .unwrap();
    assert!(ext_after.contains("FFlagNewCompetitiveFlag"));
    assert!(!ext_after.contains("FFlagOldProfileFlag"));
}

#[test]
fn test_tier5_adv_20_idle_auto_profile_restore_syncs_disk_flags_and_survives_startup_reconcile() {
    use oxidestrap::config::{AppConfig, AppState, AutoProfileRestoreState, Paths, RenderingApi};
    use oxidestrap::fastflags::manager::FastFlagManager;
    use oxidestrap::profiles::ProfileManager;

    let sandbox = QolTestSandbox::with_prefix("t5_auto_restore_disk");
    let _harness = sandbox.enter_in_process_harness();
    let ver_dir = sandbox.create_fake_player_version("version-t5autorec");

    // 1. Save & apply original default user config + disk flags
    let mut orig_cfg = AppConfig::default();
    orig_cfg.target_fps = 120;
    orig_cfg.rendering_api = RenderingApi::Direct3D11;
    orig_cfg.custom_flags.insert(
        "FFlagOriginalUserFlag".to_string(),
        serde_json::json!("True"),
    );
    orig_cfg.save().unwrap();
    FastFlagManager::apply_to_version(&ver_dir, &orig_cfg).unwrap();
    FastFlagManager::sync_authoritative_mirrors_only(&orig_cfg).unwrap();

    // 2. Simulate crashed PlaceId auto-profile leaving config + disk flags overwritten
    let mut auto_cfg = AppConfig::default();
    auto_cfg.target_fps = 240;
    auto_cfg.rendering_api = RenderingApi::Vulkan;
    auto_cfg
        .custom_flags
        .insert("FFlagAutoPlaceFlag".to_string(), serde_json::json!("True"));
    auto_cfg.save().unwrap();
    FastFlagManager::apply_to_version(&ver_dir, &auto_cfg).unwrap();
    FastFlagManager::sync_authoritative_mirrors_only(&auto_cfg).unwrap();

    let mut state = AppState::default();
    state.auto_profile_restore = Some(AutoProfileRestoreState {
        original_config: orig_cfg.clone(),
        active_pids: vec![999_999_999],
        pending_launcher_pids: vec![],
        last_applied_profile: Some("AutoPlace".to_string()),
    });
    state.save().unwrap();

    // 3. Reconcile idle restore (must NOT deadlock on ConfigFileLock and must restore disk flags)
    assert!(ProfileManager::reconcile_auto_profile_restore_if_idle());
    assert!(AppState::load_raw().auto_profile_restore.is_none());

    let restored_cfg = AppConfig::load();
    assert_eq!(restored_cfg.target_fps, 120);
    assert_eq!(restored_cfg.rendering_api, RenderingApi::Direct3D11);
    assert_eq!(
        restored_cfg.custom_flags.get("FFlagOriginalUserFlag"),
        Some(&serde_json::json!("True"))
    );
    assert!(!restored_cfg.custom_flags.contains_key("FFlagAutoPlaceFlag"));

    // 4. Simulate MainWindow startup reconciliation against live disk flags
    let (live_json, _) = FastFlagManager::get_live_flags_json(&restored_cfg, None);
    let live_map: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&FastFlagManager::strip_json_comments(&live_json)).unwrap();
    let mut reconciled = restored_cfg.clone();
    FastFlagManager::sync_config_from_flags_map(&live_map, &mut reconciled);

    assert_eq!(reconciled.target_fps, 120);
    assert_eq!(reconciled.rendering_api, RenderingApi::Direct3D11);
    assert_eq!(
        reconciled.custom_flags.get("FFlagOriginalUserFlag"),
        Some(&serde_json::json!("True"))
    );
    assert!(!reconciled.custom_flags.contains_key("FFlagAutoPlaceFlag"));

    let roblox_mirror = fs::read_to_string(Paths::roblox_client_settings_file()).unwrap();
    let mods_mirror = fs::read_to_string(Paths::oxidestrap_mods_client_settings_file()).unwrap();
    for mirror in [&roblox_mirror, &mods_mirror] {
        assert!(mirror.contains("FFlagOriginalUserFlag"));
        assert!(!mirror.contains("FFlagAutoPlaceFlag"));
    }
}

#[test]
fn test_tier5_adv_21_fake_community_flags_case_insensitive_incompat_scrub_and_sync() {
    use oxidestrap::fastflags::manager::FastFlagManager;

    let variants = [
        "fflagoptimizenetwork",
        "FFLAGOPTIMIZENETWORKTRANSPORT",
        "fFlagOptimizeNetworkRouting",
    ];

    for key in variants {
        assert!(
            FastFlagManager::is_fake_community_flag(key),
            "Case variant '{}' must be recognized as a fake community flag",
            key
        );
        assert!(
            FastFlagManager::studio_incompatible_reason(key).is_some(),
            "Case variant '{}' must be flagged as Studio-incompatible",
            key
        );
        assert!(
            FastFlagManager::player_incompatible_reason(key, None).is_some(),
            "Case variant '{}' must be flagged as Player-incompatible",
            key
        );
    }

    let mut map = serde_json::Map::new();
    for key in variants {
        map.insert(key.to_string(), serde_json::json!("True"));
    }
    map.insert("FFlagValidKeep".to_string(), serde_json::json!("True"));
    FastFlagManager::scrub_fake_community_flags(&mut map);
    assert_eq!(map.len(), 1);
    assert_eq!(
        map.get("FFlagValidKeep"),
        Some(&serde_json::json!("True"))
    );

    let mut src_map = serde_json::Map::new();
    for key in variants {
        src_map.insert(key.to_string(), serde_json::json!("True"));
    }

    let mut studio_dst = serde_json::Map::new();
    let p2s = FastFlagManager::sync_player_to_studio_map(&src_map, &mut studio_dst, None);
    assert!(p2s.copied_keys.is_empty(), "got {:?}", p2s.copied_keys);
    assert_eq!(p2s.skipped_incompatible.len(), 3);
    assert!(studio_dst.is_empty(), "got {:?}", studio_dst);

    let mut player_dst = serde_json::Map::new();
    let s2p = FastFlagManager::sync_studio_to_player_map(&src_map, &mut player_dst, None, None);
    assert!(s2p.copied_keys.is_empty(), "got {:?}", s2p.copied_keys);
    assert_eq!(s2p.skipped_incompatible.len(), 3);
    assert!(player_dst.is_empty(), "got {:?}", player_dst);
}

#[test]
fn test_tier5_adv_22_no_player_version_with_studio_flags_ignores_stale_roblox_root() {
    use oxidestrap::config::{AppConfig, Paths, RenderingApi};
    use oxidestrap::fastflags::manager::FastFlagManager;
    use oxidestrap::ui::app::MainWindow;

    let sandbox = QolTestSandbox::with_prefix("t5_no_player_studio_root");
    let _harness = sandbox.enter_in_process_harness();

    // Dedicated Studio profile active, NO Player version directory installed, and stale Roblox root file
    fs::create_dir_all(Paths::studio_flags_file().parent().unwrap()).unwrap();
    fs::write(
        Paths::studio_flags_file(),
        r#"{"DFIntTaskSchedulerTargetFps": 144, "FFlagStudioFlag": "True"}"#,
    )
    .unwrap();
    let stale_roblox_root = r#"{"DFIntTaskSchedulerTargetFps": 120, "FFlagOldProfileA": "True"}"#;
    fs::create_dir_all(Paths::roblox_client_settings_file().parent().unwrap()).unwrap();
    fs::write(Paths::roblox_client_settings_file(), stale_roblox_root).unwrap();

    let mut cfg_b = AppConfig::default();
    cfg_b.target_fps = 240;
    cfg_b.rendering_api = RenderingApi::Vulkan;
    cfg_b
        .custom_flags
        .insert("FFlagNewProfileB".to_string(), serde_json::json!("True"));
    cfg_b.save().unwrap();
    FastFlagManager::apply_profile_to_installed_player(&cfg_b);

    // Phase 1: even when oxidestrap_mods_client_settings_file() does not exist yet,
    // get_live_flags_json and MainWindow::new() must NOT read stale Roblox/ClientSettings/ClientAppSettings.json
    let (live_json_1, live_path_1) = FastFlagManager::get_live_flags_json(&cfg_b, None);
    assert_ne!(
        live_path_1.as_deref(),
        Some(Paths::roblox_client_settings_file().as_path())
    );
    assert!(live_json_1.contains("FFlagNewProfileB"));
    assert!(!live_json_1.contains("FFlagOldProfileA"));

    let win1 = MainWindow::new();
    assert!(win1.flags_editor_text().contains("FFlagNewProfileB"));
    assert!(!win1.flags_editor_text().contains("FFlagOldProfileA"));
    assert_eq!(win1.current_config().target_fps, 240);
    assert_eq!(
        win1.current_config().custom_flags.get("FFlagNewProfileB"),
        Some(&serde_json::json!("True"))
    );
    assert!(!win1
        .current_config()
        .custom_flags
        .contains_key("FFlagOldProfileA"));

    // Phase 2: when oxidestrap_mods_client_settings_file() exists (initially stale),
    // apply_profile_to_installed_player updates it while leaving Roblox root untouched,
    // and get_live_flags_json / MainWindow::new() read the updated mods mirror.
    fs::create_dir_all(
        Paths::oxidestrap_mods_client_settings_file()
            .parent()
            .unwrap(),
    )
    .unwrap();
    fs::write(
        Paths::oxidestrap_mods_client_settings_file(),
        stale_roblox_root,
    )
    .unwrap();

    FastFlagManager::apply_profile_to_installed_player(&cfg_b);

    let (live_json_2, live_path_2) = FastFlagManager::get_live_flags_json(&cfg_b, None);
    assert_eq!(
        live_path_2,
        Some(Paths::oxidestrap_mods_client_settings_file())
    );
    assert!(live_json_2.contains("FFlagNewProfileB"));
    assert!(!live_json_2.contains("FFlagOldProfileA"));

    let win2 = MainWindow::new();
    assert!(win2.flags_editor_text().contains("FFlagNewProfileB"));
    assert!(!win2.flags_editor_text().contains("FFlagOldProfileA"));
    assert_eq!(win2.current_config().target_fps, 240);
    assert_eq!(
        fs::read_to_string(Paths::roblox_client_settings_file()).unwrap(),
        stale_roblox_root,
        "Roblox root ClientSettings must remain untouched while dedicated Studio profile is active"
    );
}

#[test]
fn test_tier5_adv_23_studio_sanitize_and_generate_strip_breaking_flags_case_insensitively() {
    use oxidestrap::config::{AppConfig, Paths};
    use oxidestrap::fastflags::manager::FastFlagManager;

    let sandbox = QolTestSandbox::with_prefix("t5_studio_case_strip");
    let _harness = sandbox.enter_in_process_harness();
    let studio_dir = sandbox.roblox_studio_dir();

    // 1. sanitize_studio_flags_map strips mixed/lowercase Studio-breaking flags
    let mut map = serde_json::Map::new();
    map.insert(
        "fflagdebuggraphicsdisabledirect3d11".to_string(),
        serde_json::json!("True"),
    );
    map.insert(
        "FFlagHandlealtEnterFullscreenManually".to_string(),
        serde_json::json!("True"),
    );
    map.insert(
        "FFlagValidStudioFlag".to_string(),
        serde_json::json!("True"),
    );
    FastFlagManager::sanitize_studio_flags_map(&mut map);
    assert!(!map
        .keys()
        .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")));
    assert!(!map
        .keys()
        .any(|k| k.eq_ignore_ascii_case("FFlagHandleAltEnterFullscreenManually")));
    assert_eq!(
        map.get("FFlagValidStudioFlag"),
        Some(&serde_json::json!("True"))
    );

    // 2. generate_studio_flags strips mixed/lowercase Studio-breaking flags from studio_custom_flags
    let mut cfg = AppConfig::default();
    cfg.studio_custom_flags.insert(
        "fflagdebuggraphicsdisabledirect3d11".to_string(),
        serde_json::json!("True"),
    );
    cfg.studio_custom_flags.insert(
        "FFlagHandlealtEnterFullscreenManually".to_string(),
        serde_json::json!("True"),
    );
    cfg.studio_custom_flags.insert(
        "FFlagValidStudioFlag".to_string(),
        serde_json::json!("True"),
    );
    let generated = FastFlagManager::generate_studio_flags(&cfg);
    assert!(!generated
        .keys()
        .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")));
    assert!(!generated
        .keys()
        .any(|k| k.eq_ignore_ascii_case("FFlagHandleAltEnterFullscreenManually")));
    assert_eq!(
        generated.get("FFlagValidStudioFlag"),
        Some(&serde_json::json!("True"))
    );

    // 3. save_studio_from_json strips mixed/lowercase Studio-breaking flags from disk and config
    let raw_json = r#"{
        "fflagdebuggraphicsdisabledirect3d11": "True",
        "FFlagHandlealtEnterFullscreenManually": "True",
        "FFlagValidStudioFlag": "True"
    }"#;
    let (_, studio_cas_path) =
        FastFlagManager::save_studio_from_json(raw_json, &mut cfg, Some(&studio_dir)).unwrap();
    let studio_cas = fs::read_to_string(&studio_cas_path).unwrap();
    let studio_profile = fs::read_to_string(Paths::studio_flags_file()).unwrap();
    for disk in [&studio_cas, &studio_profile] {
        let lower = disk.to_ascii_lowercase();
        assert!(!lower.contains("fflagdebuggraphicsdisabledirect3d11"));
        assert!(!lower.contains("fflaghandlealtenterfullscreenmanually"));
        assert!(disk.contains("FFlagValidStudioFlag"));
    }
    assert!(!cfg
        .studio_custom_flags
        .keys()
        .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")));
    assert!(!cfg
        .studio_custom_flags
        .keys()
        .any(|k| k.eq_ignore_ascii_case("FFlagHandleAltEnterFullscreenManually")));
    assert_eq!(
        cfg.studio_custom_flags.get("FFlagValidStudioFlag"),
        Some(&serde_json::json!("True"))
    );
}

#[test]
fn test_tier5_adv_24_studio_uncap_preset_and_save_never_desync_breaking_flags() {
    use oxidestrap::config::{AppConfig, Paths, StartupTab};
    use oxidestrap::fastflags::manager::FastFlagManager;
    use oxidestrap::ui::app::MainWindow;
    use oxidestrap::ui::style::StyleManager;

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Vec(children) => {
                for child in children {
                    collect_texts(child, out);
                }
            }
            egui::epaint::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            _ => {}
        }
    }

    fn run_frame(
        ctx: &egui::Context,
        win: &mut MainWindow,
        size: egui::Vec2,
        events: Vec<egui::Event>,
        modifiers: egui::Modifiers,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| win.update_ui(ctx),
        )
    }

    fn click_text(
        ctx: &egui::Context,
        win: &mut MainWindow,
        size: egui::Vec2,
        last_out: &egui::FullOutput,
        needle: &str,
    ) -> egui::FullOutput {
        let mut items = Vec::new();
        for clipped in &last_out.shapes {
            collect_texts(&clipped.shape, &mut items);
        }
        let (_, rect) = items
            .iter()
            .find(|(t, _)| t.contains(needle))
            .unwrap_or_else(|| panic!("Could not find UI text containing '{}'", needle));
        let pos = rect.center();
        let _ = run_frame(
            ctx,
            win,
            size,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            egui::Modifiers::NONE,
        );
        run_frame(
            ctx,
            win,
            size,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            egui::Modifiers::NONE,
        )
    }

    let sandbox = QolTestSandbox::with_prefix("t5_studio_uncap_sync");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg = AppConfig::default();
    cfg.startup_tab = StartupTab::FastFlags;
    cfg.autosave_enabled = true;
    cfg.save().unwrap();

    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();
    let size = egui::vec2(1200.0, 3200.0);

    // 1. Switch to Studio FastFlags and click "Uncap Studio FPS (9999)"
    let out0 = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);
    let out_studio = click_text(&ctx, &mut win, size, &out0, "Roblox Studio FastFlags (Independent Profile)");
    let out_uncap = click_text(&ctx, &mut win, size, &out_studio, "Uncap Studio FPS (9999)");

    assert!(
        !win.flags_editor_text()
            .to_ascii_lowercase()
            .contains("fflagdebuggraphicsdisabledirect3d11"),
        "Uncap Studio FPS preset must not inject FFlagDebugGraphicsDisableDirect3D11 into Studio editor"
    );

    let editor_map_1 = FastFlagManager::parse_flags_map_lenient(win.flags_editor_text()).unwrap();
    let disk_raw_1 = fs::read_to_string(Paths::studio_flags_file()).unwrap();
    let disk_map_1 = FastFlagManager::parse_flags_map_lenient(&disk_raw_1).unwrap();
    assert_eq!(editor_map_1, disk_map_1);
    assert_eq!(
        editor_map_1.get("DFIntTaskSchedulerTargetFps"),
        Some(&serde_json::json!(9999))
    );
    assert!(!win
        .current_config()
        .studio_custom_flags
        .keys()
        .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")));
    assert_eq!(
        win.studio_flags_stash_text(),
        Some(win.flags_editor_text()),
        "studio_flags_stash must stay synchronized with sanitized Studio editor text"
    );

    // 2. Manual insertion of Studio-breaking key (FFlagHandleAltEnterFullscreenManually) + Save Studio FastFlags
    let mut manual_cfg = win.current_config().clone();
    manual_cfg.autosave_enabled = false;
    win.replace_config_and_refresh(manual_cfg);
    let out_manual_ready = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);

    // Focus the JSON TextEdit (switch to FastFlags Editor & Sync sub-tab), select all, and paste JSON
    let out_editor = click_text(&ctx, &mut win, size, &out_manual_ready, "FastFlags Editor & Sync");
    let _focused_editor = click_text(&ctx, &mut win, size, &out_editor, "\"DFIntTaskSchedulerTargetFps\"");
    let ctrl = egui::Modifiers::COMMAND;
    let _ = run_frame(
        &ctx,
        &mut win,
        size,
        vec![egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: ctrl,
        }],
        ctrl,
    );
    let pasted_json = r#"{
  "DFIntTaskSchedulerTargetFps": 144,
  "FFlagHandleAltEnterFullscreenManually": "True",
  "FFlagValidStudioOverride": "True"
}"#;
    let out_pasted = run_frame(
        &ctx,
        &mut win,
        size,
        vec![egui::Event::Paste(pasted_json.to_string())],
        egui::Modifiers::NONE,
    );
    let _ = out_pasted;
    assert!(
        win.flags_editor_text()
            .contains("FFlagHandleAltEnterFullscreenManually"),
        "Precondition: manual paste in non-autosave mode must enter editor before Save"
    );

    let out_pasted_settled = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);
    let out_saved = click_text(&ctx, &mut win, size, &out_pasted_settled, "Save Studio FastFlags");
    let _ = out_uncap;
    let _ = out_saved;

    assert!(
        !win.flags_editor_text()
            .to_ascii_lowercase()
            .contains("fflaghandlealtenterfullscreenmanually"),
        "Saving Studio FastFlags must sync sanitized JSON back to flags_editor_text; editor=\n{}\ndisk=\n{:?}",
        win.flags_editor_text(),
        fs::read_to_string(Paths::studio_flags_file())
    );
    let editor_map_2 = FastFlagManager::parse_flags_map_lenient(win.flags_editor_text()).unwrap();
    let disk_raw_2 = fs::read_to_string(Paths::studio_flags_file()).unwrap();
    let disk_map_2 = FastFlagManager::parse_flags_map_lenient(&disk_raw_2).unwrap();
    assert_eq!(editor_map_2, disk_map_2);
    assert_eq!(
        editor_map_2.get("DFIntTaskSchedulerTargetFps"),
        Some(&serde_json::json!(144))
    );
    assert_eq!(
        editor_map_2.get("FFlagValidStudioOverride"),
        Some(&serde_json::json!("True"))
    );
    assert!(!win
        .current_config()
        .studio_custom_flags
        .keys()
        .any(|k| k.eq_ignore_ascii_case("FFlagHandleAltEnterFullscreenManually")));
    assert_eq!(
        win.current_config()
            .studio_custom_flags
            .get("FFlagValidStudioOverride"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        win.studio_flags_stash_text(),
        Some(win.flags_editor_text()),
        "studio_flags_stash must stay synchronized after manual save sanitization"
    );

    // Switching Player -> Studio restores the exact synchronized Studio editor text
    let out_player = click_text(&ctx, &mut win, size, &out_saved, "Roblox Player FastFlags (RobloxPlayerBeta.exe)");
    let _out_back_studio = click_text(&ctx, &mut win, size, &out_player, "Roblox Studio FastFlags (Independent Profile)");
    assert_eq!(
        FastFlagManager::parse_flags_map_lenient(win.flags_editor_text()).unwrap(),
        disk_map_2
    );
}

#[test]
fn test_tier5_adv_25_save_from_json_no_player_studio_isolation_and_sanitization() {
    use oxidestrap::config::{AppConfig, Paths, StartupTab};
    use oxidestrap::fastflags::manager::FastFlagManager;
    use oxidestrap::ui::app::MainWindow;
    use oxidestrap::ui::style::StyleManager;

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Vec(children) => {
                for child in children {
                    collect_texts(child, out);
                }
            }
            egui::epaint::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            _ => {}
        }
    }

    fn run_frame(
        ctx: &egui::Context,
        win: &mut MainWindow,
        size: egui::Vec2,
        events: Vec<egui::Event>,
        modifiers: egui::Modifiers,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| win.update_ui(ctx),
        )
    }

    fn click_text(
        ctx: &egui::Context,
        win: &mut MainWindow,
        size: egui::Vec2,
        last_out: &egui::FullOutput,
        needle: &str,
    ) -> egui::FullOutput {
        let mut items = Vec::new();
        for clipped in &last_out.shapes {
            collect_texts(&clipped.shape, &mut items);
        }
        let (_, rect) = items
            .iter()
            .find(|(t, _)| t.contains(needle))
            .unwrap_or_else(|| panic!("Could not find UI text containing '{}'", needle));
        let pos = rect.center();
        let _ = run_frame(
            ctx,
            win,
            size,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            egui::Modifiers::NONE,
        );
        run_frame(
            ctx,
            win,
            size,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            egui::Modifiers::NONE,
        )
    }

    // Part 1: Dedicated studio_flags.json active, NO Player version installed
    {
        let sandbox = QolTestSandbox::with_prefix("t5_save_no_player_studio");
        let _harness = sandbox.enter_in_process_harness();

        fs::create_dir_all(Paths::studio_flags_file().parent().unwrap()).unwrap();
        fs::write(
            Paths::studio_flags_file(),
            r#"{"DFIntTaskSchedulerTargetFps": 144}"#,
        )
        .unwrap();

        let clean_root = r#"{"FFlagCleanRoot": "True"}"#;
        fs::create_dir_all(Paths::roblox_client_settings_file().parent().unwrap()).unwrap();
        fs::write(Paths::roblox_client_settings_file(), clean_root).unwrap();

        let mut cfg = AppConfig::default();
        cfg.startup_tab = StartupTab::FastFlags;
        cfg.autosave_enabled = true;
        cfg.save().unwrap();

        let player_payload = r#"{
            "DFIntTaskSchedulerTargetFps": 240,
            "FFlagDebugGraphicsDisableDirect3D11": "True",
            "FFlagHandleAltEnterFullscreenManually": "True",
            "FFlagPlayerOnly": "True"
        }"#;
        let (count, target_path) =
            FastFlagManager::save_from_json(player_payload, &mut cfg, None).unwrap();
        assert_eq!(count, 4);
        assert_ne!(target_path, Paths::roblox_client_settings_file());
        assert_eq!(
            Some(target_path.clone()),
            FastFlagManager::resolve_client_app_settings_path_for_config(Some(&cfg), None)
        );
        assert_eq!(
            fs::read_to_string(Paths::roblox_client_settings_file()).unwrap(),
            clean_root,
            "Dedicated Studio isolation must prevent save_from_json from overwriting Roblox root ClientSettings"
        );
        let mods_disk = fs::read_to_string(&target_path).unwrap();
        assert!(mods_disk.contains("FFlagPlayerOnly"));
        assert!(mods_disk.contains("FFlagDebugGraphicsDisableDirect3D11"));

        // Headless UI Quick Preset "+ FPS Counter" in Player mode must also preserve clean Roblox root
        let ctx = egui::Context::default();
        StyleManager::setup_fonts(&ctx);
        let mut win = MainWindow::new();
        let size = egui::vec2(1200.0, 3200.0);
        let out0 = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);
        let out_ed = click_text(&ctx, &mut win, size, &out0, "FastFlags Editor & Sync");
        let _out_fps = click_text(&ctx, &mut win, size, &out_ed, "+ FPS Counter");

        assert_eq!(
            fs::read_to_string(Paths::roblox_client_settings_file()).unwrap(),
            clean_root,
            "UI Player preset save must not overwrite Roblox root ClientSettings when dedicated Studio profile is active"
        );
        let mods_after_ui =
            fs::read_to_string(Paths::oxidestrap_mods_client_settings_file()).unwrap();
        assert!(mods_after_ui.contains("FFlagDebugDisplayFPS"));
    }

    // Part 2: Clean sandbox with NO Player version installed and NO studio_flags.json
    {
        let sandbox = QolTestSandbox::with_prefix("t5_save_no_player_sanitize");
        let _harness = sandbox.enter_in_process_harness();

        let mut cfg = AppConfig::default();
        cfg.startup_tab = StartupTab::FastFlags;
        cfg.autosave_enabled = false;
        cfg.save().unwrap();

        let player_payload = r#"{
            "DFIntTaskSchedulerTargetFps": 240,
            "FFlagDebugGraphicsDisableDirect3D11": "True",
            "FFlagHandleAltEnterFullscreenManually": "True",
            "FFlagPlayerOnly": "True"
        }"#;
        let (_, target_path) =
            FastFlagManager::save_from_json(player_payload, &mut cfg, None).unwrap();
        assert_eq!(target_path, Paths::roblox_client_settings_file());

        let root_raw = fs::read_to_string(Paths::roblox_client_settings_file()).unwrap();
        let root_map = FastFlagManager::parse_flags_map_lenient(&root_raw).unwrap();
        assert!(
            !root_map
                .keys()
                .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")),
            "Roblox root ClientSettings must sanitize Studio-breaking FFlagDebugGraphicsDisableDirect3D11"
        );
        assert!(
            !root_map
                .keys()
                .any(|k| k.eq_ignore_ascii_case("FFlagHandleAltEnterFullscreenManually")),
            "Roblox root ClientSettings must sanitize Studio-breaking FFlagHandleAltEnterFullscreenManually"
        );
        assert_eq!(
            root_map.get("FFlagPlayerOnly"),
            Some(&serde_json::json!("True"))
        );

        // Unsanitized Player flags remain intact in oxidestrap_mods_client_settings_file() and config
        let mods_raw = fs::read_to_string(Paths::oxidestrap_mods_client_settings_file()).unwrap();
        let mods_map = FastFlagManager::parse_flags_map_lenient(&mods_raw).unwrap();
        assert_eq!(
            mods_map.get("FFlagDebugGraphicsDisableDirect3D11"),
            Some(&serde_json::json!("True"))
        );
        assert_eq!(
            mods_map.get("FFlagHandleAltEnterFullscreenManually"),
            Some(&serde_json::json!("True"))
        );
        assert_eq!(cfg.target_fps, 240);
        assert_eq!(
            cfg.custom_flags.get("FFlagDebugGraphicsDisableDirect3D11"),
            Some(&serde_json::json!("True"))
        );
        assert_eq!(
            cfg.custom_flags.get("FFlagPlayerOnly"),
            Some(&serde_json::json!("True"))
        );

        // Saving in MainWindow UI must not wipe Player-only flags from flags_editor_text
        let ctx = egui::Context::default();
        StyleManager::setup_fonts(&ctx);
        let mut win = MainWindow::new();
        let size = egui::vec2(1200.0, 3200.0);
        let out0 = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);
        let out_ed = click_text(&ctx, &mut win, size, &out0, "FastFlags Editor & Sync");
        let _focus_editor = click_text(&ctx, &mut win, size, &out_ed, "\"DFIntTaskSchedulerTargetFps\"");
        let ctrl = egui::Modifiers::COMMAND;
        let _ = run_frame(
            &ctx,
            &mut win,
            size,
            vec![egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: ctrl,
            }],
            ctrl,
        );
        let pasted = r#"{
  "DFIntTaskSchedulerTargetFps": 360,
  "FFlagDebugGraphicsDisableDirect3D11": "True",
  "FFlagHandleAltEnterFullscreenManually": "True",
  "FFlagPlayerEditorKeep": "True"
}"#;
        let _ = run_frame(
            &ctx,
            &mut win,
            size,
            vec![egui::Event::Paste(pasted.to_string())],
            egui::Modifiers::NONE,
        );
        let settled = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);
        let _saved = click_text(&ctx, &mut win, size, &settled, "Save to ClientAppSettings.json");

        let root_after_ui = fs::read_to_string(Paths::roblox_client_settings_file()).unwrap();
        let root_after_map = FastFlagManager::parse_flags_map_lenient(&root_after_ui).unwrap();
        assert!(!root_after_map.contains_key("FFlagDebugGraphicsDisableDirect3D11"));
        assert!(!root_after_map.contains_key("FFlagHandleAltEnterFullscreenManually"));
        assert_eq!(
            root_after_map.get("FFlagPlayerEditorKeep"),
            Some(&serde_json::json!("True"))
        );

        let editor_map = FastFlagManager::parse_flags_map_lenient(win.flags_editor_text()).unwrap();
        assert_eq!(
            editor_map.get("FFlagDebugGraphicsDisableDirect3D11"),
            Some(&serde_json::json!("True")),
            "Saving Player flags when Roblox root is sanitized must preserve Player flags in editor"
        );
        assert_eq!(
            editor_map.get("FFlagHandleAltEnterFullscreenManually"),
            Some(&serde_json::json!("True")),
            "Saving Player flags when Roblox root is sanitized must preserve AltEnter in editor"
        );
        assert_eq!(
            editor_map.get("FFlagPlayerEditorKeep"),
            Some(&serde_json::json!("True"))
        );
    }
}

#[test]
fn test_tier5_adv_26_no_player_restart_reload_resave_preserves_player_only_flags() {
    use oxidestrap::config::{AppConfig, Paths, StartupTab};
    use oxidestrap::fastflags::manager::FastFlagManager;
    use oxidestrap::ui::app::MainWindow;
    use oxidestrap::ui::style::StyleManager;

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Vec(children) => {
                for child in children {
                    collect_texts(child, out);
                }
            }
            egui::epaint::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            _ => {}
        }
    }

    fn run_frame(
        ctx: &egui::Context,
        win: &mut MainWindow,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |ctx| win.update_ui(ctx),
        )
    }

    fn click_text(
        ctx: &egui::Context,
        win: &mut MainWindow,
        size: egui::Vec2,
        last_out: &egui::FullOutput,
        needle: &str,
    ) -> egui::FullOutput {
        let mut items = Vec::new();
        for clipped in &last_out.shapes {
            collect_texts(&clipped.shape, &mut items);
        }
        let (_, rect) = items
            .iter()
            .find(|(t, _)| t.contains(needle))
            .unwrap_or_else(|| panic!("Could not find UI text containing '{}'", needle));
        let pos = rect.center();
        let _ = run_frame(
            ctx,
            win,
            size,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_frame(
            ctx,
            win,
            size,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
    }

    let sandbox = QolTestSandbox::with_prefix("t5_no_player_restart_reload");
    let _harness = sandbox.enter_in_process_harness();

    // No Player version installed, no studio_flags.json, empty studio_custom_flags
    assert!(!Paths::studio_flags_file().exists());
    let mut cfg = AppConfig::default();
    cfg.startup_tab = StartupTab::FastFlags;
    cfg.autosave_enabled = false;
    assert!(cfg.studio_custom_flags.is_empty());
    cfg.save().unwrap();

    let player_payload = r#"{
        "DFIntTaskSchedulerTargetFps": 240,
        "FFlagDebugGraphicsDisableDirect3D11": "True",
        "FFlagHandleAltEnterFullscreenManually": "True",
        "FFlagPlayerOnly": "True"
    }"#;
    let (_, target_path) = FastFlagManager::save_from_json(player_payload, &mut cfg, None).unwrap();
    assert_eq!(target_path, Paths::roblox_client_settings_file());

    // Roblox root ClientSettings must stay Studio-sanitized, while mods & config retain Player-only flags
    let root_map = FastFlagManager::parse_flags_map_lenient(
        &fs::read_to_string(Paths::roblox_client_settings_file()).unwrap(),
    )
    .unwrap();
    assert!(!root_map.contains_key("FFlagDebugGraphicsDisableDirect3D11"));
    assert!(!root_map.contains_key("FFlagHandleAltEnterFullscreenManually"));
    assert_eq!(
        root_map.get("FFlagPlayerOnly"),
        Some(&serde_json::json!("True"))
    );

    let mods_map = FastFlagManager::parse_flags_map_lenient(
        &fs::read_to_string(Paths::oxidestrap_mods_client_settings_file()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        mods_map.get("FFlagDebugGraphicsDisableDirect3D11"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        mods_map.get("FFlagHandleAltEnterFullscreenManually"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        mods_map.get("FFlagPlayerOnly"),
        Some(&serde_json::json!("True"))
    );
    let disk_cfg = AppConfig::load();
    assert_eq!(
        disk_cfg.custom_flags.get("FFlagDebugGraphicsDisableDirect3D11"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        disk_cfg
            .custom_flags
            .get("FFlagHandleAltEnterFullscreenManually"),
        Some(&serde_json::json!("True"))
    );

    // 1. Fresh restart check (NO re-pasting into editor)
    let (live_json, _) = FastFlagManager::get_live_flags_json(&disk_cfg, None);
    let live_map = FastFlagManager::parse_flags_map_lenient(&live_json).unwrap();
    assert_eq!(
        live_map.get("FFlagDebugGraphicsDisableDirect3D11"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        live_map.get("FFlagHandleAltEnterFullscreenManually"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        live_map.get("FFlagPlayerOnly"),
        Some(&serde_json::json!("True"))
    );

    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();
    let restart_editor_map =
        FastFlagManager::parse_flags_map_lenient(win.flags_editor_text()).unwrap();
    assert_eq!(
        restart_editor_map.get("FFlagDebugGraphicsDisableDirect3D11"),
        Some(&serde_json::json!("True")),
        "MainWindow::new() must retain FFlagDebugGraphicsDisableDirect3D11 in flags_editor_text"
    );
    assert_eq!(
        restart_editor_map.get("FFlagHandleAltEnterFullscreenManually"),
        Some(&serde_json::json!("True")),
        "MainWindow::new() must retain FFlagHandleAltEnterFullscreenManually in flags_editor_text"
    );
    assert_eq!(
        restart_editor_map.get("FFlagPlayerOnly"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        win.current_config()
            .custom_flags
            .get("FFlagDebugGraphicsDisableDirect3D11"),
        Some(&serde_json::json!("True")),
        "MainWindow::new() must retain FFlagDebugGraphicsDisableDirect3D11 in current_config"
    );
    assert_eq!(
        win.current_config()
            .custom_flags
            .get("FFlagHandleAltEnterFullscreenManually"),
        Some(&serde_json::json!("True")),
        "MainWindow::new() must retain FFlagHandleAltEnterFullscreenManually in current_config"
    );

    // 2. Re-save without editing, external disk poll, and Reload from Disk
    let size = egui::vec2(1200.0, 3200.0);
    let out0 = run_frame(&ctx, &mut win, size, vec![]);
    let out_ed = click_text(&ctx, &mut win, size, &out0, "FastFlags Editor & Sync");
    let after_save = click_text(&ctx, &mut win, size, &out_ed, "Save to ClientAppSettings.json");
    win.check_external_flags_disk_update(&ctx);
    let _after_reload = click_text(&ctx, &mut win, size, &after_save, "Reload from Disk");
    win.check_external_flags_disk_update(&ctx);

    let win_editor_after =
        FastFlagManager::parse_flags_map_lenient(win.flags_editor_text()).unwrap();
    assert_eq!(
        win_editor_after.get("FFlagDebugGraphicsDisableDirect3D11"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        win_editor_after.get("FFlagHandleAltEnterFullscreenManually"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        win.current_config()
            .custom_flags
            .get("FFlagDebugGraphicsDisableDirect3D11"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        win.current_config()
            .custom_flags
            .get("FFlagHandleAltEnterFullscreenManually"),
        Some(&serde_json::json!("True"))
    );

    // 3. Third MainWindow::new() and on-disk invariants
    let win2 = MainWindow::new();
    let win2_editor = FastFlagManager::parse_flags_map_lenient(win2.flags_editor_text()).unwrap();
    assert_eq!(
        win2_editor.get("FFlagDebugGraphicsDisableDirect3D11"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        win2_editor.get("FFlagHandleAltEnterFullscreenManually"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        win2.current_config()
            .custom_flags
            .get("FFlagDebugGraphicsDisableDirect3D11"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        win2.current_config()
            .custom_flags
            .get("FFlagHandleAltEnterFullscreenManually"),
        Some(&serde_json::json!("True"))
    );

    let mods_after = FastFlagManager::parse_flags_map_lenient(
        &fs::read_to_string(Paths::oxidestrap_mods_client_settings_file()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        mods_after.get("FFlagDebugGraphicsDisableDirect3D11"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        mods_after.get("FFlagHandleAltEnterFullscreenManually"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        mods_after.get("FFlagPlayerOnly"),
        Some(&serde_json::json!("True"))
    );

    let cfg_after = AppConfig::load();
    assert_eq!(
        cfg_after
            .custom_flags
            .get("FFlagDebugGraphicsDisableDirect3D11"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        cfg_after
            .custom_flags
            .get("FFlagHandleAltEnterFullscreenManually"),
        Some(&serde_json::json!("True"))
    );

    let root_after = FastFlagManager::parse_flags_map_lenient(
        &fs::read_to_string(Paths::roblox_client_settings_file()).unwrap(),
    )
    .unwrap();
    assert!(!root_after.contains_key("FFlagDebugGraphicsDisableDirect3D11"));
    assert!(!root_after.contains_key("FFlagHandleAltEnterFullscreenManually"));
    assert_eq!(
        root_after.get("FFlagPlayerOnly"),
        Some(&serde_json::json!("True"))
    );
}

#[test]
fn test_tier5_adv_27_apply_preset_update_and_generate_flags_do_not_reinject_disable_d3d11() {
    use oxidestrap::config::{AppConfig, RenderingApi, StartupTab};
    use oxidestrap::fastflags::manager::FastFlagManager;
    use oxidestrap::ui::app::MainWindow;
    use oxidestrap::ui::style::StyleManager;

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Vec(children) => {
                for child in children {
                    collect_texts(child, out);
                }
            }
            egui::epaint::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            _ => {}
        }
    }

    fn run_frame(
        ctx: &egui::Context,
        win: &mut MainWindow,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |ctx| win.update_ui(ctx),
        )
    }

    fn click_text(
        ctx: &egui::Context,
        win: &mut MainWindow,
        size: egui::Vec2,
        last_out: &egui::FullOutput,
        needle: &str,
    ) -> egui::FullOutput {
        let mut items = Vec::new();
        for clipped in &last_out.shapes {
            collect_texts(&clipped.shape, &mut items);
        }
        let (_, rect) = items
            .iter()
            .find(|(t, _)| t.contains(needle))
            .unwrap_or_else(|| panic!("Could not find UI text containing '{}'", needle));
        let pos = rect.center();
        let _ = run_frame(
            ctx,
            win,
            size,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_frame(
            ctx,
            win,
            size,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
    }

    // 1. Switching from Vulkan + DisableDirect3D11 to Direct3D 11 in MainWindow (autosave = true)
    {
        let sandbox = QolTestSandbox::with_prefix("t5_preset_d3d11");
        let _harness = sandbox.enter_in_process_harness();
        let ver_dir = sandbox.create_fake_player_version("version-t5d3d11");

        let mut cfg = AppConfig::default();
        cfg.startup_tab = StartupTab::FastFlags;
        cfg.autosave_enabled = true;
        cfg.save().unwrap();

        let vulkan_payload = r#"{
            "DFIntTaskSchedulerTargetFps": 240,
            "FFlagDebugGraphicsPreferVulkan": "True",
            "FFlagDebugGraphicsDisableDirect3D11": "True",
            "FFlagKeepCustomFlag": "True"
        }"#;
        FastFlagManager::save_from_json(vulkan_payload, &mut cfg, None).unwrap();
        assert_eq!(cfg.rendering_api, RenderingApi::Vulkan);
        assert_eq!(
            cfg.custom_flags.get("FFlagDebugGraphicsDisableDirect3D11"),
            Some(&serde_json::json!("True"))
        );

        let ctx = egui::Context::default();
        StyleManager::setup_fonts(&ctx);
        let mut win = MainWindow::new();
        let size = egui::vec2(1200.0, 3200.0);
        let out0 = run_frame(&ctx, &mut win, size, vec![]);
        let _out1 = click_text(&ctx, &mut win, size, &out0, "Direct3D 11");

        let disk_cfg = AppConfig::load();
        assert_eq!(disk_cfg.rendering_api, RenderingApi::Direct3D11);
        assert!(
            !disk_cfg
                .custom_flags
                .contains_key("FFlagDebugGraphicsDisableDirect3D11"),
            "apply_preset_update must not re-persist stale FFlagDebugGraphicsDisableDirect3D11 in config.custom_flags"
        );
        assert!(
            !win.current_config()
                .custom_flags
                .contains_key("FFlagDebugGraphicsDisableDirect3D11"),
            "MainWindow config must not retain FFlagDebugGraphicsDisableDirect3D11 after switching to Direct3D 11"
        );
        assert_eq!(
            disk_cfg.custom_flags.get("FFlagKeepCustomFlag"),
            Some(&serde_json::json!("True"))
        );

        FastFlagManager::apply_to_version(&ver_dir, &disk_cfg).unwrap();
        let deployed_raw =
            fs::read_to_string(ver_dir.join("ClientSettings").join("ClientAppSettings.json"))
                .unwrap();
        let deployed_map = FastFlagManager::parse_flags_map_lenient(&deployed_raw).unwrap();
        assert_eq!(
            deployed_map.get("FFlagDebugGraphicsPreferD3D11"),
            Some(&serde_json::json!("True"))
        );
        assert!(
            !deployed_map
                .keys()
                .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")),
            "apply_to_version must not re-inject FFlagDebugGraphicsDisableDirect3D11 under Direct3D 11"
        );
    }

    // 2. Switching from Vulkan + DisableDirect3D11 to Direct3D 10 in MainWindow (autosave = true)
    {
        let sandbox = QolTestSandbox::with_prefix("t5_preset_d3d10");
        let _harness = sandbox.enter_in_process_harness();
        let ver_dir = sandbox.create_fake_player_version("version-t5d3d10");

        let mut cfg = AppConfig::default();
        cfg.startup_tab = StartupTab::FastFlags;
        cfg.autosave_enabled = true;
        cfg.save().unwrap();

        let vulkan_payload = r#"{
            "DFIntTaskSchedulerTargetFps": 240,
            "FFlagDebugGraphicsPreferVulkan": "True",
            "FFlagDebugGraphicsDisableDirect3D11": "True"
        }"#;
        FastFlagManager::save_from_json(vulkan_payload, &mut cfg, None).unwrap();

        let ctx = egui::Context::default();
        StyleManager::setup_fonts(&ctx);
        let mut win = MainWindow::new();
        let size = egui::vec2(1200.0, 3200.0);
        let out0 = run_frame(&ctx, &mut win, size, vec![]);
        let _out1 = click_text(&ctx, &mut win, size, &out0, "Direct3D 10");

        let disk_cfg = AppConfig::load();
        assert_eq!(disk_cfg.rendering_api, RenderingApi::Direct3D10);
        assert!(!disk_cfg
            .custom_flags
            .contains_key("FFlagDebugGraphicsDisableDirect3D11"));

        FastFlagManager::apply_to_version(&ver_dir, &disk_cfg).unwrap();
        let deployed_raw =
            fs::read_to_string(ver_dir.join("ClientSettings").join("ClientAppSettings.json"))
                .unwrap();
        let deployed_map = FastFlagManager::parse_flags_map_lenient(&deployed_raw).unwrap();
        assert_eq!(
            deployed_map.get("FFlagDebugGraphicsPreferD3D11FL10"),
            Some(&serde_json::json!("True"))
        );
        assert!(!deployed_map
            .keys()
            .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")));
    }

    // 3. Direct FastFlagManager::generate_flags guard (case-insensitive)
    {
        let mut cfg = AppConfig::default();
        cfg.custom_flags.insert(
            "fflagdebuggraphicsdisabledirect3d11".to_string(),
            serde_json::json!("True"),
        );
        cfg.custom_flags.insert(
            "fflagdebuggraphicsdisablevulkan".to_string(),
            serde_json::json!("True"),
        );

        cfg.rendering_api = RenderingApi::Direct3D11;
        let d3d11_flags = FastFlagManager::generate_flags(&cfg);
        assert_eq!(
            d3d11_flags.get("FFlagDebugGraphicsPreferD3D11"),
            Some(&serde_json::json!("True"))
        );
        assert!(!d3d11_flags
            .keys()
            .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")));

        cfg.rendering_api = RenderingApi::Direct3D10;
        let d3d10_flags = FastFlagManager::generate_flags(&cfg);
        assert_eq!(
            d3d10_flags.get("FFlagDebugGraphicsPreferD3D11FL10"),
            Some(&serde_json::json!("True"))
        );
        assert!(!d3d10_flags
            .keys()
            .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")));

        cfg.rendering_api = RenderingApi::Vulkan;
        let vulkan_flags = FastFlagManager::generate_flags(&cfg);
        assert_eq!(
            vulkan_flags.get("FFlagDebugGraphicsPreferVulkan"),
            Some(&serde_json::json!("True"))
        );
        assert_eq!(
            vulkan_flags.get("FFlagDebugGraphicsDisableVulkan"),
            Some(&serde_json::json!("False"))
        );
        assert!(!vulkan_flags.contains_key("fflagdebuggraphicsdisablevulkan"));
        assert_eq!(
            vulkan_flags.get("fflagdebuggraphicsdisabledirect3d11"),
            Some(&serde_json::json!("True"))
        );

        cfg.rendering_api = RenderingApi::Automatic;
        let auto_flags = FastFlagManager::generate_flags(&cfg);
        assert_eq!(
            auto_flags.get("fflagdebuggraphicsdisabledirect3d11"),
            Some(&serde_json::json!("True"))
        );
    }
}

#[test]
fn test_tier5_adv_28_crash_doctor_detects_and_repairs_prefer_d3d11_with_disable_d3d11() {
    use oxidestrap::config::{AppConfig, RenderingApi};
    use oxidestrap::launcher::crash_doctor::{CrashDoctor, DiagnosticSeverity};

    // 1. PreferD3D11 + DisableDirect3D11 ("True")
    {
        let mut cfg = AppConfig::default();
        cfg.rendering_api = RenderingApi::Direct3D11;
        cfg.target_fps = 165;
        cfg.custom_flags.insert(
            "FFlagDebugGraphicsDisableDirect3D11".to_string(),
            serde_json::json!("True"),
        );
        let mut live_json = serde_json::json!({
            "DFIntTaskSchedulerTargetFps": 165,
            "FFlagDebugGraphicsPreferD3D11": "True",
            "FFlagDebugGraphicsDisableDirect3D11": "True"
        })
        .to_string();

        let critical = CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&live_json));
        let issue = critical
            .iter()
            .find(|i| {
                i.severity == DiagnosticSeverity::CriticalCrashRisk
                    && i.affected_keys
                        .iter()
                        .any(|k| k == "FFlagDebugGraphicsPreferD3D11")
                    && i.affected_keys
                        .iter()
                        .any(|k| k == "FFlagDebugGraphicsDisableDirect3D11")
            })
            .expect("CrashDoctor must emit CriticalCrashRisk citing PreferD3D11 and DisableDirect3D11");
        assert!(issue.description.contains("FFlagDebugGraphicsPreferD3D11"));

        let repair = CrashDoctor::auto_repair(&mut cfg, &mut live_json);
        assert!(repair.repaired_issues >= 1);
        assert!(!cfg
            .custom_flags
            .contains_key("FFlagDebugGraphicsDisableDirect3D11"));

        let parsed: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&live_json).unwrap();
        assert_eq!(
            parsed.get("FFlagDebugGraphicsPreferD3D11"),
            Some(&serde_json::json!("True"))
        );
        assert!(!parsed
            .keys()
            .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")));
        assert_eq!(
            parsed.get("DFIntTaskSchedulerTargetFps"),
            Some(&serde_json::json!(165))
        );
        assert!(
            CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&live_json)).is_empty()
        );
    }

    // 2. PreferD3D11FL10 + DisableDirect3D11 (JSON bool true) under Automatic / Direct3D10
    for api in [RenderingApi::Direct3D10, RenderingApi::Automatic] {
        let mut cfg = AppConfig::default();
        cfg.rendering_api = api;
        cfg.custom_flags.insert(
            "FFlagDebugGraphicsDisableDirect3D11".to_string(),
            serde_json::json!(true),
        );
        let mut live_json = serde_json::json!({
            "FFlagDebugGraphicsPreferD3D11FL10": "True",
            "FFlagDebugGraphicsDisableDirect3D11": true
        })
        .to_string();

        let critical = CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&live_json));
        assert!(
            critical.iter().any(|i| {
                i.severity == DiagnosticSeverity::CriticalCrashRisk
                    && i.affected_keys
                        .iter()
                        .any(|k| k == "FFlagDebugGraphicsPreferD3D11FL10")
                    && i.affected_keys
                        .iter()
                        .any(|k| k == "FFlagDebugGraphicsDisableDirect3D11")
            }),
            "CrashDoctor must detect PreferD3D11FL10 + DisableDirect3D11"
        );

        let repair = CrashDoctor::auto_repair(&mut cfg, &mut live_json);
        assert!(repair.repaired_issues >= 1);
        assert!(!cfg
            .custom_flags
            .contains_key("FFlagDebugGraphicsDisableDirect3D11"));
        let parsed: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&live_json).unwrap();
        assert!(!parsed
            .keys()
            .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")));
        assert!(
            CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&live_json)).is_empty()
        );
    }

    // 3. Valid Vulkan + DisableDirect3D11 must NOT trigger a critical conflict
    {
        let mut cfg = AppConfig::default();
        cfg.rendering_api = RenderingApi::Vulkan;
        let valid_vulkan = serde_json::json!({
            "FFlagDebugGraphicsPreferVulkan": "True",
            "FFlagDebugGraphicsDisableDirect3D11": "True"
        })
        .to_string();
        assert!(
            CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&valid_vulkan)).is_empty()
        );
    }

    // 4. Combined PreferD3D11FL10 + PreferD3D12 + DisableDirect3D11 resolves to D3D11 and removes DisableDirect3D11
    {
        let mut cfg = AppConfig::default();
        cfg.rendering_api = RenderingApi::Direct3D11;
        cfg.custom_flags.insert(
            "FFlagDebugGraphicsDisableDirect3D11".to_string(),
            serde_json::json!("True"),
        );
        let mut combined = serde_json::json!({
            "FFlagDebugGraphicsPreferD3D11FL10": "True",
            "FFlagDebugGraphicsPreferD3D12": "True",
            "FFlagDebugGraphicsDisableDirect3D11": "True"
        })
        .to_string();

        let repair = CrashDoctor::auto_repair(&mut cfg, &mut combined);
        assert!(repair.repaired_issues >= 2);
        assert_eq!(cfg.rendering_api, RenderingApi::Direct3D11);
        assert!(!cfg
            .custom_flags
            .contains_key("FFlagDebugGraphicsDisableDirect3D11"));
        assert!(
            CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&combined)).is_empty()
        );
    }

    // 5. Combined PreferVulkan + PreferD3D11 + DisableDirect3D11 resolves cleanly to Direct3D11
    {
        let mut cfg = AppConfig::default();
        cfg.rendering_api = RenderingApi::Automatic;
        cfg.custom_flags.insert(
            "FFlagDebugGraphicsDisableDirect3D11".to_string(),
            serde_json::json!("True"),
        );
        let mut combined = serde_json::json!({
            "FFlagDebugGraphicsPreferVulkan": "True",
            "FFlagDebugGraphicsPreferD3D11": "True",
            "FFlagDebugGraphicsDisableDirect3D11": "True"
        })
        .to_string();

        let repair = CrashDoctor::auto_repair(&mut cfg, &mut combined);
        assert!(repair.repaired_issues >= 2);
        assert_eq!(cfg.rendering_api, RenderingApi::Direct3D11);
        assert!(!cfg
            .custom_flags
            .contains_key("FFlagDebugGraphicsDisableDirect3D11"));
        assert!(
            CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&combined)).is_empty()
        );
    }
}

#[test]
fn test_tier5_adv_29_smart_fps_maximize_clears_contradictory_disable_flags() {
    use oxidestrap::config::{AppConfig, RenderingApi, StartupTab};
    use oxidestrap::fastflags::manager::FastFlagManager;
    use oxidestrap::launcher::crash_doctor::CrashDoctor;
    use oxidestrap::launcher::fps_optimizer::{HardwareFpsSpecs, SmartFpsOptimizer};
    use oxidestrap::ui::app::MainWindow;
    use oxidestrap::ui::style::StyleManager;

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Vec(children) => {
                for child in children {
                    collect_texts(child, out);
                }
            }
            egui::epaint::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            _ => {}
        }
    }

    fn run_frame(
        ctx: &egui::Context,
        win: &mut MainWindow,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |ctx| win.update_ui(ctx),
        )
    }

    fn click_text(
        ctx: &egui::Context,
        win: &mut MainWindow,
        size: egui::Vec2,
        last_out: &egui::FullOutput,
        needle: &str,
    ) -> egui::FullOutput {
        let mut items = Vec::new();
        for clipped in &last_out.shapes {
            collect_texts(&clipped.shape, &mut items);
        }
        let (_, rect) = items
            .iter()
            .find(|(t, _)| t.contains(needle))
            .unwrap_or_else(|| panic!("Could not find UI text containing '{}'", needle));
        let pos = rect.center();
        let _ = run_frame(
            ctx,
            win,
            size,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_frame(
            ctx,
            win,
            size,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
    }

    // 1. Direct API: Direct3D 11 target with contradictory DisableDirect3D11 (mixed-case) in JSON & config
    {
        let mut cfg = AppConfig::default();
        cfg.rendering_api = RenderingApi::Automatic;
        cfg.custom_flags.insert(
            "fflagdebuggraphicsdisabledirect3d11".to_string(),
            serde_json::json!("True"),
        );
        let initial_json = r#"{
            "DFIntTaskSchedulerTargetFps": 60,
            "FFlagDebugGraphicsDisableDirect3D11": "True",
            "FFlagCustomUserKeep": "True"
        }"#;

        let (plan, opt_json) =
            SmartFpsOptimizer::apply_smart_maximize_fps(initial_json, &mut cfg).unwrap();
        assert_eq!(plan.rendering_api, RenderingApi::Direct3D11);
        assert_eq!(cfg.rendering_api, RenderingApi::Direct3D11);

        let opt_map = FastFlagManager::parse_flags_map_lenient(&opt_json).unwrap();
        assert_eq!(
            opt_map.get("FFlagDebugGraphicsPreferD3D11"),
            Some(&serde_json::json!("True"))
        );
        assert!(
            !opt_map
                .keys()
                .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")),
            "apply_smart_maximize_fps must strip DisableDirect3D11 under Direct3D11; json=\n{}",
            opt_json
        );
        assert!(
            !cfg.custom_flags
                .keys()
                .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")),
            "config.custom_flags must not retain DisableDirect3D11 under Direct3D11"
        );
        assert_eq!(
            opt_map.get("FFlagCustomUserKeep"),
            Some(&serde_json::json!("True"))
        );
        assert!(
            CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&opt_json)).is_empty(),
            "CrashDoctor must report zero critical conflicts after Smart Maximize FPS"
        );
    }

    // 2. Direct API: Vulkan target with contradictory DisableVulkan in JSON & config
    {
        let dedicated_rtx = HardwareFpsSpecs {
            cpu_brand: "AMD Ryzen 7 7800X3D 8-Core Processor".to_string(),
            cpu_threads: 16,
            has_avx2: true,
            total_ram_mb: 32768,
            avail_ram_mb: 24000,
            gpu_name: "NVIDIA GeForce RTX 4070 SUPER".to_string(),
            gpu_vram_mb: 12288,
            gpu_is_dedicated: true,
            gpu_vendor: "NVIDIA".to_string(),
            max_monitor_hz: 240,
            vulkan_hw_verified: true,
            vulkan_api_major: 1,
            vulkan_api_minor: 3,
            ..Default::default()
        };
        let mut cfg = AppConfig::default();
        cfg.rendering_api = RenderingApi::Vulkan;
        cfg.custom_flags.insert(
            "fflagdebuggraphicsdisablevulkan".to_string(),
            serde_json::json!("True"),
        );
        let initial_json = r#"{
            "DFIntTaskSchedulerTargetFps": 144,
            "FFlagDebugGraphicsPreferVulkan": "True",
            "FFlagDebugGraphicsDisableVulkan": "True"
        }"#;

        let (plan, opt_json) = SmartFpsOptimizer::apply_smart_maximize_fps_with_specs(
            initial_json,
            &mut cfg,
            &dedicated_rtx,
        )
        .unwrap();
        assert_eq!(plan.rendering_api, RenderingApi::Vulkan);
        assert_eq!(cfg.rendering_api, RenderingApi::Vulkan);

        let opt_map = FastFlagManager::parse_flags_map_lenient(&opt_json).unwrap();
        assert_eq!(
            opt_map.get("FFlagDebugGraphicsPreferVulkan"),
            Some(&serde_json::json!("True"))
        );
        assert_eq!(
            opt_map.get("FFlagDebugGraphicsDisableVulkan"),
            Some(&serde_json::json!("False"))
        );
        assert!(!opt_map.contains_key("fflagdebuggraphicsdisablevulkan"));
        assert!(!cfg
            .custom_flags
            .keys()
            .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableVulkan")));
        assert!(CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&opt_json)).is_empty());
    }

    // 3. Direct apply_smart_maximize_fps starting from Vulkan + both disable flags on any host GPU
    {
        let mut cfg = AppConfig::default();
        cfg.rendering_api = RenderingApi::Vulkan;
        let initial_json = r#"{
            "DFIntTaskSchedulerTargetFps": 144,
            "FFlagDebugGraphicsPreferVulkan": "True",
            "FFlagDebugGraphicsDisableVulkan": "True",
            "FFlagDebugGraphicsDisableDirect3D11": "True"
        }"#;
        let (plan, opt_json) =
            SmartFpsOptimizer::apply_smart_maximize_fps(initial_json, &mut cfg).unwrap();
        let opt_map = FastFlagManager::parse_flags_map_lenient(&opt_json).unwrap();
        if plan.rendering_api == RenderingApi::Vulkan {
            assert_eq!(
                opt_map.get("FFlagDebugGraphicsDisableVulkan"),
                Some(&serde_json::json!("False"))
            );
        } else {
            assert_eq!(plan.rendering_api, RenderingApi::Direct3D11);
            assert!(!opt_map
                .keys()
                .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")));
        }
        assert!(CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&opt_json)).is_empty());
    }

    // 4. MainWindow UI click on unified "Maximize FPS & Minimize Latency" clears contradictory DisableDirect3D11
    {
        let sandbox = QolTestSandbox::with_prefix("t5_smart_fps_clear_disable");
        let _harness = sandbox.enter_in_process_harness();
        let mut cfg = AppConfig::default();
        cfg.startup_tab = StartupTab::Dashboard;
        cfg.rendering_api = RenderingApi::Automatic;
        cfg.target_fps = 60;
        cfg.autosave_enabled = true;
        cfg.save().unwrap();

        let seed_payload = r#"{
  "DFIntTaskSchedulerTargetFps": 60,
  "FFlagDebugGraphicsDisableDirect3D11": "True",
  "FFlagKeepCustomFlag": "True"
}"#;
        FastFlagManager::save_from_json(seed_payload, &mut cfg, None).unwrap();
        assert_eq!(cfg.rendering_api, RenderingApi::Automatic);
        assert_eq!(
            cfg.custom_flags.get("FFlagDebugGraphicsDisableDirect3D11"),
            Some(&serde_json::json!("True"))
        );

        let ctx = egui::Context::default();
        StyleManager::setup_fonts(&ctx);
        let mut win = MainWindow::new();
        let size = egui::vec2(1200.0, 3200.0);
        let out0 = run_frame(&ctx, &mut win, size, vec![]);
        let _out1 = click_text(&ctx, &mut win, size, &out0, "Maximize FPS & Minimize Latency");

        assert_eq!(
            win.current_config().target_fps,
            oxidestrap::config::UNLIMITED_FPS
        );
        assert!(win.current_config().disable_crash_handler);
        assert!(matches!(
            win.current_config().rendering_api,
            RenderingApi::Vulkan | RenderingApi::Direct3D11
        ));
        let editor_map =
            FastFlagManager::parse_flags_map_lenient(win.flags_editor_text()).unwrap();
        let mods_disk_path = oxidestrap::config::Paths::oxidestrap_mods_client_settings_file();
        let disk_map =
            FastFlagManager::parse_flags_map_lenient(&fs::read_to_string(&mods_disk_path).unwrap())
                .unwrap();
        assert_eq!(editor_map, disk_map);
        if win.current_config().rendering_api == RenderingApi::Vulkan {
            assert_eq!(
                editor_map.get("FFlagDebugGraphicsPreferVulkan"),
                Some(&serde_json::json!("True"))
            );
        } else {
            assert_eq!(
                editor_map.get("FFlagDebugGraphicsPreferD3D11"),
                Some(&serde_json::json!("True"))
            );
        }
        assert!(!editor_map
            .keys()
            .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")));
        assert!(!win
            .current_config()
            .custom_flags
            .keys()
            .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")));
        let disk_cfg = AppConfig::load();
        assert!(!disk_cfg
            .custom_flags
            .keys()
            .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")));
        assert_eq!(
            disk_cfg.custom_flags.get("FFlagKeepCustomFlag"),
            Some(&serde_json::json!("True"))
        );
        assert!(CrashDoctor::diagnose_prelaunch_critical_flags(
            win.current_config(),
            Some(win.flags_editor_text())
        )
        .is_empty());
    }
}

#[test]
fn test_tier5_adv_30_smart_fps_restore_to_automatic_does_not_leak_disable_vulkan() {
    use oxidestrap::config::{AppConfig, Paths, RenderingApi, StartupTab};
    use oxidestrap::fastflags::manager::FastFlagManager;
    use oxidestrap::launcher::fps_optimizer::SmartFpsOptimizer;
    use oxidestrap::ui::app::MainWindow;
    use oxidestrap::ui::style::StyleManager;

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Vec(children) => {
                for child in children {
                    collect_texts(child, out);
                }
            }
            egui::epaint::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            _ => {}
        }
    }

    fn run_frame(
        ctx: &egui::Context,
        win: &mut MainWindow,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |ctx| win.update_ui(ctx),
        )
    }

    fn click_text(
        ctx: &egui::Context,
        win: &mut MainWindow,
        size: egui::Vec2,
        last_out: &egui::FullOutput,
        needle: &str,
    ) -> egui::FullOutput {
        let mut items = Vec::new();
        for clipped in &last_out.shapes {
            collect_texts(&clipped.shape, &mut items);
        }
        let (_, rect) = items
            .iter()
            .find(|(t, _)| t.contains(needle))
            .unwrap_or_else(|| panic!("Could not find UI text containing '{}'", needle));
        let pos = rect.center();
        let _ = run_frame(
            ctx,
            win,
            size,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_frame(
            ctx,
            win,
            size,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
    }

    // 1. Direct API roundtrip: Automatic -> Smart Maximize (Direct3D11) -> Restore to Automatic
    {
        let mut cfg = AppConfig::default();
        cfg.rendering_api = RenderingApi::Automatic;
        cfg.target_fps = 60;
        let initial_json = r#"{
            "DFIntTaskSchedulerTargetFps": 60,
            "FFlagCustomKeepFlag": "True"
        }"#;

        let (plan, opt_json) =
            SmartFpsOptimizer::apply_smart_maximize_fps(initial_json, &mut cfg).unwrap();
        assert_eq!(plan.rendering_api, RenderingApi::Direct3D11);
        let opt_map = FastFlagManager::parse_flags_map_lenient(&opt_json).unwrap();
        assert_eq!(
            opt_map.get("FFlagDebugGraphicsDisableVulkan"),
            Some(&serde_json::json!("True"))
        );

        let restored_json =
            SmartFpsOptimizer::restore_previous_settings(&opt_json, &mut cfg).unwrap();
        assert_eq!(cfg.rendering_api, RenderingApi::Automatic);
        assert_eq!(cfg.target_fps, 60);
        assert!(cfg.smart_fps_backup.is_none());

        let restored_map = FastFlagManager::parse_flags_map_lenient(&restored_json).unwrap();
        assert!(
            !restored_map
                .keys()
                .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableVulkan")),
            "restore_previous_settings must not leak DisableVulkan under Automatic; json=\n{}",
            restored_json
        );
        assert!(
            !restored_map
                .keys()
                .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")),
            "restore_previous_settings must not leak DisableDirect3D11 under Automatic; json=\n{}",
            restored_json
        );
        assert!(!restored_map
            .keys()
            .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11")));
        assert!(!restored_map
            .keys()
            .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferVulkan")));
        assert!(!restored_map
            .keys()
            .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11FL10")));
        assert_eq!(
            restored_map.get("DFIntTaskSchedulerTargetFps"),
            Some(&serde_json::json!(60))
        );
        assert_eq!(
            restored_map.get("FFlagCustomKeepFlag"),
            Some(&serde_json::json!("True"))
        );
        assert!(!cfg.custom_flags.keys().any(|k| {
            k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableVulkan")
                || k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")
        }));
    }

    // 2. MainWindow UI roundtrip: "Maximize FPS & Minimize Latency" -> "Undo / Restore Previous Settings"
    {
        let sandbox = QolTestSandbox::with_prefix("t5_smart_fps_restore_auto");
        let _harness = sandbox.enter_in_process_harness();
        let mut cfg = AppConfig::default();
        cfg.startup_tab = StartupTab::Dashboard;
        cfg.rendering_api = RenderingApi::Automatic;
        cfg.target_fps = 60;
        cfg.disable_crash_handler = false;
        cfg.autosave_enabled = true;
        cfg.save().unwrap();

        let seed_payload = r#"{
  "DFIntTaskSchedulerTargetFps": 60,
  "FFlagCustomKeepFlag": "True"
}"#;
        FastFlagManager::save_from_json(seed_payload, &mut cfg, None).unwrap();
        assert_eq!(cfg.rendering_api, RenderingApi::Automatic);

        let ctx = egui::Context::default();
        StyleManager::setup_fonts(&ctx);
        let mut win = MainWindow::new();
        let size = egui::vec2(1200.0, 3200.0);

        let out0 = run_frame(&ctx, &mut win, size, vec![]);
        let _out_maximized = click_text(&ctx, &mut win, size, &out0, "Maximize FPS & Minimize Latency");
        assert!(win.current_config().smart_fps_backup.is_some());
        assert!(win.current_config().disable_crash_handler);
        assert!(win
            .flags_editor_text()
            .contains("FFlagDebugGraphicsDisableVulkan"));

        let out_maximized_settled = run_frame(&ctx, &mut win, size, vec![]);
        let _out_restored = click_text(
            &ctx,
            &mut win,
            size,
            &out_maximized_settled,
            "Undo / Restore",
        );

        assert_eq!(win.current_config().rendering_api, RenderingApi::Automatic);
        assert_eq!(win.current_config().target_fps, 60);
        assert!(!win.current_config().disable_crash_handler);
        assert!(win.current_config().smart_fps_backup.is_none());

        let disk_cfg = AppConfig::load();
        assert_eq!(disk_cfg.rendering_api, RenderingApi::Automatic);
        assert_eq!(disk_cfg.target_fps, 60);
        assert!(!disk_cfg.custom_flags.keys().any(|k| {
            k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableVulkan")
                || k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")
        }));

        let editor_map =
            FastFlagManager::parse_flags_map_lenient(win.flags_editor_text()).unwrap();
        let mods_raw = fs::read_to_string(Paths::oxidestrap_mods_client_settings_file()).unwrap();
        let mods_map = FastFlagManager::parse_flags_map_lenient(&mods_raw).unwrap();
        assert_eq!(
            editor_map, mods_map,
            "flags_editor_text must match disk ClientAppSettings.json after Smart FPS restore"
        );
        let root_raw = fs::read_to_string(Paths::roblox_client_settings_file()).unwrap();
        let root_map = FastFlagManager::parse_flags_map_lenient(&root_raw).unwrap();
        assert!(!root_map.keys().any(|k| {
            k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableVulkan")
                || k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")
        }));
        assert!(!editor_map
            .keys()
            .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableVulkan")));
        assert!(!editor_map
            .keys()
            .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")));
        assert_eq!(
            editor_map.get("FFlagCustomKeepFlag"),
            Some(&serde_json::json!("True"))
        );
        assert_eq!(
            editor_map.get("DFIntTaskSchedulerTargetFps"),
            Some(&serde_json::json!(60))
        );
    }
}

#[test]
fn test_tier5_adv_31_smart_fps_error_paths_preserve_backup_state() {
    use oxidestrap::config::{AppConfig, RenderingApi};
    use oxidestrap::launcher::fps_optimizer::{HardwareFpsSpecs, SmartFpsOptimizer};

    let specs = HardwareFpsSpecs {
        cpu_brand: "Test CPU".to_string(),
        cpu_threads: 8,
        has_avx2: true,
        total_ram_mb: 16384,
        avail_ram_mb: 12288,
        gpu_name: "Test Integrated GPU".to_string(),
        gpu_vram_mb: 512,
        gpu_is_dedicated: false,
        gpu_vendor: "Intel".to_string(),
        max_monitor_hz: 60,
        ..Default::default()
    };

    // 1. Maximize error path: invalid JSON must leave smart_fps_backup == None and config fields untouched
    let mut cfg = AppConfig::default();
    cfg.smart_fps_backup = None;
    cfg.target_fps = 60;
    cfg.rendering_api = RenderingApi::Direct3D11;

    let max_err =
        SmartFpsOptimizer::apply_smart_maximize_fps_with_specs("{ invalid json", &mut cfg, &specs);
    assert!(
        max_err.is_err(),
        "Maximize FPS must return Err on invalid JSON"
    );
    assert!(
        cfg.smart_fps_backup.is_none(),
        "Maximize FPS error path must NOT commit phantom smart_fps_backup"
    );
    assert_eq!(cfg.target_fps, 60);
    assert_eq!(cfg.rendering_api, RenderingApi::Direct3D11);

    // 2. Restore error path: invalid JSON must preserve smart_fps_backup == Some(...) for retry
    let (plan, _) =
        SmartFpsOptimizer::apply_smart_maximize_fps_with_specs("{}", &mut cfg, &specs).unwrap();
    assert!(cfg.smart_fps_backup.is_some());
    assert_eq!(cfg.target_fps, plan.target_fps);

    let restore_err = SmartFpsOptimizer::restore_previous_settings("{ invalid json", &mut cfg);
    assert!(
        restore_err.is_err(),
        "Restore must return Err on invalid JSON"
    );
    assert!(
        cfg.smart_fps_backup.is_some(),
        "Restore error path must preserve smart_fps_backup for subsequent retry"
    );

    // 3. Subsequent retry with valid JSON succeeds and restores original settings
    let restored_json = SmartFpsOptimizer::restore_previous_settings("{}", &mut cfg).unwrap();
    assert_eq!(cfg.target_fps, 60);
    assert_eq!(cfg.rendering_api, RenderingApi::Direct3D11);
    assert!(cfg.smart_fps_backup.is_none());
    assert!(restored_json.contains("\"DFIntTaskSchedulerTargetFps\": 60"));
}

#[test]
fn test_tier5_adv_32_mixed_case_prefer_flags_scrubbed_across_optimizer_presets_and_crash_doctor() {
    use oxidestrap::config::{AppConfig, RenderingApi};
    use oxidestrap::fastflags::manager::{FastFlagManager, PresetUpdate};
    use oxidestrap::launcher::crash_doctor::{CrashDoctor, DiagnosticSeverity};
    use oxidestrap::launcher::fps_optimizer::{HardwareFpsSpecs, SmartFpsOptimizer};

    let entry_specs = HardwareFpsSpecs {
        cpu_brand: "Entry CPU".to_string(),
        cpu_threads: 4,
        has_avx2: true,
        total_ram_mb: 8192,
        avail_ram_mb: 4096,
        gpu_name: "Intel UHD Graphics".to_string(),
        gpu_vram_mb: 128,
        gpu_is_dedicated: false,
        gpu_vendor: "Intel".to_string(),
        max_monitor_hz: 60,
        ..Default::default()
    };

    // 1. SmartFpsOptimizer maximize scrubs mixed-case FFlagDebugGraphicsPreferVulkan & custom_flags
    let mut cfg = AppConfig::default();
    let dirty_input = r#"{"fflagdebuggraphicsprefervulkan": "True", "FFlagDebugGraphicsDisableVulkan": "True", "FFlagKeepMe": "True"}"#;
    let (plan, opt_json) =
        SmartFpsOptimizer::apply_smart_maximize_fps_with_specs(dirty_input, &mut cfg, &entry_specs)
            .unwrap();
    assert_eq!(plan.rendering_api, RenderingApi::Direct3D11);
    let opt_map = FastFlagManager::parse_flags_map_lenient(&opt_json).unwrap();
    assert_eq!(
        opt_map.get("FFlagDebugGraphicsPreferD3D11"),
        Some(&serde_json::json!("True"))
    );
    assert!(
        !opt_map.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferVulkan")
                && (v == "True" || v == &serde_json::json!(true))
        }),
        "No mixed-case PreferVulkan=True may survive SmartFpsOptimizer maximize:\n{}",
        opt_json
    );
    assert!(!opt_map.contains_key("fflagdebuggraphicsprefervulkan"));
    assert!(!cfg.custom_flags.keys().any(|k| {
        k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferVulkan")
            || k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11")
            || k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11FL10")
            || k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D12")
            || k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableVulkan")
            || k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")
    }));
    assert_eq!(
        opt_map.get("FFlagKeepMe"),
        Some(&serde_json::json!("True"))
    );

    // 2. SmartFpsOptimizer restore back to Vulkan scrubs mixed-case PreferD3D11 / PreferD3D11FL10
    let mut cfg_vulkan = AppConfig::default();
    cfg_vulkan.rendering_api = RenderingApi::Vulkan;
    let (_, _) = SmartFpsOptimizer::apply_smart_maximize_fps_with_specs(
        "{}",
        &mut cfg_vulkan,
        &entry_specs,
    )
    .unwrap();
    assert!(cfg_vulkan.smart_fps_backup.is_some());

    let polluted_editor = r#"{"fflagdebuggraphicspreferd3d11": "True", "fflagdebuggraphicspreferd3d11fl10": "True", "FFlagKeepRestore": "True"}"#;
    let restored_json =
        SmartFpsOptimizer::restore_previous_settings(polluted_editor, &mut cfg_vulkan).unwrap();
    assert_eq!(cfg_vulkan.rendering_api, RenderingApi::Vulkan);
    let restored_map = FastFlagManager::parse_flags_map_lenient(&restored_json).unwrap();
    assert!(!restored_map
        .keys()
        .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11")));
    assert!(!restored_map
        .keys()
        .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11FL10")));
    assert!(!cfg_vulkan.custom_flags.keys().any(|k| {
        k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11")
            || k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11FL10")
    }));
    assert_eq!(
        restored_map.get("FFlagDebugGraphicsPreferVulkan"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        restored_map.get("FFlagKeepRestore"),
        Some(&serde_json::json!("True"))
    );

    // 3. update_preset_in_json scrubs mixed-case Prefer* keys
    let updated_preset = FastFlagManager::update_preset_in_json(
        r#"{"fflagdebuggraphicsprefervulkan": "True", "fflagdebuggraphicspreferd3d12": "True"}"#,
        &PresetUpdate::Rendering(RenderingApi::Direct3D11),
    )
    .unwrap();
    let preset_map = FastFlagManager::parse_flags_map_lenient(&updated_preset).unwrap();
    assert!(!preset_map.contains_key("fflagdebuggraphicsprefervulkan"));
    assert!(!preset_map.contains_key("fflagdebuggraphicspreferd3d12"));
    assert_eq!(
        preset_map.get("FFlagDebugGraphicsPreferD3D11"),
        Some(&serde_json::json!("True"))
    );
    assert_eq!(
        preset_map.get("FFlagDebugGraphicsPreferVulkan"),
        Some(&serde_json::json!("False"))
    );

    // 4. CrashDoctor detects and auto-repairs mixed-case PreferVulkan + PreferD3D11 conflicts
    let mixed_conflict =
        r#"{"fflagdebuggraphicsprefervulkan": "True", "FFlagDebugGraphicsPreferD3D11": "True"}"#;
    let issues =
        CrashDoctor::diagnose_prelaunch_critical_flags(&AppConfig::default(), Some(mixed_conflict));
    assert!(
        issues
            .iter()
            .any(|i| i.severity == DiagnosticSeverity::CriticalCrashRisk),
        "CrashDoctor must flag mixed-case PreferVulkan + PreferD3D11 as CriticalCrashRisk"
    );

    let mut repair_cfg = AppConfig::default();
    let mut repair_text = mixed_conflict.to_string();
    let repair_report = CrashDoctor::auto_repair(&mut repair_cfg, &mut repair_text);
    assert!(repair_report.repaired_issues >= 1);
    assert!(
        CrashDoctor::diagnose_prelaunch_critical_flags(&repair_cfg, Some(&repair_text)).is_empty(),
        "After CrashDoctor::auto_repair, mixed-case conflict must be cleared:\n{}",
        repair_text
    );
}

#[test]
fn test_tier5_adv_33_smart_fps_scrubs_mixed_case_fps_and_alt_enter_keys() {
    use oxidestrap::config::AppConfig;
    use oxidestrap::fastflags::manager::FastFlagManager;
    use oxidestrap::launcher::fps_optimizer::{HardwareFpsSpecs, SmartFpsOptimizer};

    let entry_specs = HardwareFpsSpecs {
        cpu_brand: "Entry CPU".to_string(),
        cpu_threads: 4,
        has_avx2: true,
        total_ram_mb: 8192,
        avail_ram_mb: 4096,
        gpu_name: "Intel UHD Graphics".to_string(),
        gpu_vram_mb: 128,
        gpu_is_dedicated: false,
        gpu_vendor: "Intel".to_string(),
        max_monitor_hz: 60,
        ..Default::default()
    };

    let assert_canonical_single_key =
        |map: &serde_json::Map<String, serde_json::Value>,
         canonical_key: &str,
         expected_val: serde_json::Value,
         ctx_label: &str| {
            let matches: Vec<_> = map
                .keys()
                .filter(|k| k.eq_ignore_ascii_case(canonical_key))
                .collect();
            assert_eq!(
                matches.len(),
                1,
                "{}: expected exactly 1 case-insensitive occurrence of {}, got {:?}",
                ctx_label,
                canonical_key,
                matches
            );
            assert_eq!(
                map.get(canonical_key),
                Some(&expected_val),
                "{}: expected canonical key {} == {:?}",
                ctx_label,
                canonical_key,
                expected_val
            );
        };

    // 1. SmartFpsOptimizer maximize scrubs mixed-case FPS, Alt-Enter ("False"), and FRM quality keys
    let mut cfg = AppConfig::default();
    cfg.target_fps = 144;
    let dirty_input = r#"{
        "dfinttaskschedulertargetfps": 60,
        "fflagtaskschedulerlimittargetfpsto240": "True",
        "fflagtaskschedulerlimittargetfpsto2402": "True",
        "fflagenablerefreshrateguard": "True",
        "fflaghandlealtenterfullscreenmanually": "False",
        "dfintdebugfrmqualityleveloverride": 8,
        "FFlagKeepMe": "True"
    }"#;
    let (plan, opt_json) =
        SmartFpsOptimizer::apply_smart_maximize_fps_with_specs(dirty_input, &mut cfg, &entry_specs)
            .unwrap();
    let opt_map = FastFlagManager::parse_flags_map_lenient(&opt_json).unwrap();
    assert_canonical_single_key(
        &opt_map,
        "DFIntTaskSchedulerTargetFps",
        serde_json::json!(plan.target_fps),
        "maximize",
    );
    for bool_key in [
        "FFlagTaskSchedulerLimitTargetFpsTo240",
        "FFlagTaskSchedulerLimitTargetFpsTo2402",
        "FFlagEnableRefreshRateGuard",
        "FFlagHandleAltEnterFullscreenManually",
    ] {
        assert_canonical_single_key(&opt_map, bool_key, serde_json::json!("False"), "maximize");
    }
    assert!(
        !opt_map
            .keys()
            .any(|k| k.eq_ignore_ascii_case("DFIntDebugFRMQualityLevelOverride")),
        "maximize must scrub mixed-case DFIntDebugFRMQualityLevelOverride"
    );
    assert_eq!(opt_map.get("FFlagKeepMe"), Some(&serde_json::json!("True")));

    // 2. SmartFpsOptimizer restore scrubs mixed-case FPS, Alt-Enter ("False"), and FRM quality keys
    let polluted_restore = r#"{
        "dfinttaskschedulertargetfps": 999,
        "fflagtaskschedulerlimittargetfpsto240": "True",
        "fflagtaskschedulerlimittargetfpsto2402": "True",
        "fflagenablerefreshrateguard": "True",
        "fflaghandlealtenterfullscreenmanually": "False",
        "dfintdebugfrmqualityleveloverride": 5,
        "FFlagKeepRestore": "True"
    }"#;
    let restored_json =
        SmartFpsOptimizer::restore_previous_settings(polluted_restore, &mut cfg).unwrap();
    let restored_map = FastFlagManager::parse_flags_map_lenient(&restored_json).unwrap();
    assert_canonical_single_key(
        &restored_map,
        "DFIntTaskSchedulerTargetFps",
        serde_json::json!(144),
        "restore",
    );
    for bool_key in [
        "FFlagTaskSchedulerLimitTargetFpsTo240",
        "FFlagTaskSchedulerLimitTargetFpsTo2402",
        "FFlagEnableRefreshRateGuard",
        "FFlagHandleAltEnterFullscreenManually",
    ] {
        assert_canonical_single_key(
            &restored_map,
            bool_key,
            serde_json::json!("False"),
            "restore",
        );
    }
    assert!(
        !restored_map
            .keys()
            .any(|k| k.eq_ignore_ascii_case("DFIntDebugFRMQualityLevelOverride")),
        "restore must scrub mixed-case DFIntDebugFRMQualityLevelOverride"
    );
    assert_eq!(
        restored_map.get("FFlagKeepRestore"),
        Some(&serde_json::json!("True"))
    );

    // 3. Mixed-case FFlagHandleAltEnterFullscreenManually="True" normalizes to single canonical key
    let mut cfg_true = AppConfig::default();
    let true_alt_enter_input = r#"{"fflaghandlealtenterfullscreenmanually": "True"}"#;
    let (_, true_opt_json) = SmartFpsOptimizer::apply_smart_maximize_fps_with_specs(
        true_alt_enter_input,
        &mut cfg_true,
        &entry_specs,
    )
    .unwrap();
    let true_opt_map = FastFlagManager::parse_flags_map_lenient(&true_opt_json).unwrap();
    assert_canonical_single_key(
        &true_opt_map,
        "FFlagHandleAltEnterFullscreenManually",
        serde_json::json!("True"),
        "maximize-alt-enter-true",
    );
    let true_restored_json =
        SmartFpsOptimizer::restore_previous_settings(true_alt_enter_input, &mut cfg_true).unwrap();
    let true_restored_map =
        FastFlagManager::parse_flags_map_lenient(&true_restored_json).unwrap();
    assert_canonical_single_key(
        &true_restored_map,
        "FFlagHandleAltEnterFullscreenManually",
        serde_json::json!("True"),
        "restore-alt-enter-true",
    );
}
