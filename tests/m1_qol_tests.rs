//! OxideStrap Milestone M1 Integration Tests (Items 1–5)
//!
//! All tests run in isolated RAII temp sandboxes and never touch `%LocalAppData%\OxideStrap`,
//! `%LocalAppData%\Roblox`, `RobloxPlayerBeta.exe`, or `RobloxStudioBeta.exe`.

use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

use oxidestrap::backup::{BackupManager, BackupPaths};
use oxidestrap::config::{
    AppConfig, AppState, CursorTheme, FontTheme, LightingTech, RenderingApi, ServerHistoryEntry,
    SoundTheme, UNLIMITED_FPS,
};
use oxidestrap::fastflags::manager::FastFlagManager;
use oxidestrap::launcher::crash_doctor::{CrashDoctor, DiagnosticSeverity};
use oxidestrap::launcher::protocol::LaunchParams;
use oxidestrap::launcher::updater::{PlayerRollbackOutcome, RobloxUpdater};
use oxidestrap::mods::asset_manager::AssetModManager;
use oxidestrap::profiles::{BuiltInPreset, ProfileManager};

static M1_TEST_SEQ: AtomicUsize = AtomicUsize::new(1);

struct Sandbox {
    dir: PathBuf,
}

impl Sandbox {
    fn new(name: &str) -> Self {
        let id = M1_TEST_SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_m1_qol_{}_{}_{}",
            name,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create sandbox");
        Self { dir }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn test_m1_item1_place_profile_rules_batch_preserve_and_prune() {
    let sb = Sandbox::new("item1");
    let profiles_dir = sb.dir.join("profiles");
    fs::create_dir_all(&profiles_dir).unwrap();

    let mut comp = AppConfig::default();
    BuiltInPreset::CompetitiveFps.apply_to_config(&mut comp);
    ProfileManager::save_profile_in(&profiles_dir, "ArenaPvP", &comp).unwrap();

    let mut cfg = AppConfig::default();
    cfg.target_fps = 144;
    let bound = ProfileManager::bind_place_profiles_batch_in(
        &profiles_dir,
        &mut cfg,
        "1818, https://www.roblox.com/games/286090429/Arsenal",
        "ArenaPvP",
    )
    .unwrap();
    assert_eq!(bound, vec![1818, 286090429]);
    assert_eq!(
        ProfileManager::resolve_place_profile(&cfg, Some(286090429), false, false).as_deref(),
        Some("ArenaPvP")
    );
    assert_eq!(
        ProfileManager::resolve_place_profile(&cfg, Some(286090429), true, false),
        None
    );
    assert_eq!(
        ProfileManager::resolve_place_profile(&cfg, Some(286090429), false, true),
        None
    );

    // Loading a saved profile must keep existing PlaceId rules intact
    let loaded = ProfileManager::load_profile_from(&profiles_dir, "ArenaPvP", &cfg).unwrap();
    assert_eq!(loaded.target_fps, UNLIMITED_FPS);
    assert_eq!(loaded.lighting_technology, LightingTech::Voxel);
    assert_eq!(loaded.place_profile_rules.len(), 2);

    // Deleting a profile prunes its bound PlaceId rules
    ProfileManager::delete_profile_in(&profiles_dir, "ArenaPvP").unwrap();
    let pruned = ProfileManager::prune_rules_for_deleted_profile(&mut cfg, "ArenaPvP");
    assert_eq!(pruned, 2);
    assert!(cfg.place_profile_rules.is_empty());
}

#[test]
fn test_m1_item2_safe_mode_non_destructive_and_cli_help() {
    let sb = Sandbox::new("item2");
    let version_dir = sb.dir.join("Versions").join("version-safe-001");
    fs::create_dir_all(version_dir.join("content").join("fonts").join("families")).unwrap();
    fs::create_dir_all(version_dir.join("content").join("sounds")).unwrap();
    fs::create_dir_all(
        version_dir
            .join("content")
            .join("textures")
            .join("Cursors")
            .join("KeyboardMouse"),
    )
    .unwrap();

    // Seed vanilla assets
    let font_path = version_dir.join("content").join("fonts").join("BuilderSans-Regular.otf");
    let sound_path = version_dir.join("content").join("sounds").join("ouch.ogg");
    let cursor_path = version_dir
        .join("content")
        .join("textures")
        .join("Cursors")
        .join("KeyboardMouse")
        .join("ArrowCursor.png");
    let dummy_exe = version_dir.join("RobloxPlayerBeta.exe");
    let mut vanilla_sound = b"OggS_VANILLA_SOUND_".to_vec();
    vanilla_sound.resize(1200, b'S');
    fs::write(&font_path, b"VANILLA_FONT").unwrap();
    fs::write(&sound_path, &vanilla_sound).unwrap();
    fs::write(&cursor_path, b"\x89PNG\r\n\x1a\nVANILLA_CUR").unwrap();
    fs::write(&dummy_exe, b"MZ_FAKE_PLAYER_BIN").unwrap();

    let mut cfg = AppConfig::default();
    cfg.target_fps = 360;
    cfg.custom_flags
        .insert("FFlagSafeModePreserveCheck".to_string(), json!("True"));
    cfg.sound_theme = SoundTheme::Minecraft;
    cfg.cursor_theme = CursorTheme::Crosshair;
    cfg.font_theme = FontTheme::Default;

    FastFlagManager::apply_to_version(&version_dir, &cfg).unwrap();
    AssetModManager::apply_sound_theme(&version_dir, &cfg).unwrap();
    AssetModManager::apply_cursor_theme(&version_dir, &cfg).unwrap();

    assert!(version_dir
        .join("ClientSettings")
        .join("ClientAppSettings.json")
        .is_file());
    assert_ne!(fs::read(&sound_path).unwrap(), b"VANILLA_SOUND");

    // Strip for Safe Mode
    FastFlagManager::clear_version_flags_for_safe_mode(&version_dir, false, &cfg).unwrap();
    AssetModManager::strip_mods_for_safe_mode(&version_dir).unwrap();

    assert!(
        !version_dir
            .join("ClientSettings")
            .join("ClientAppSettings.json")
            .exists(),
        "Safe mode must delete ClientAppSettings.json rather than writing {{}}"
    );
    assert_eq!(fs::read(&sound_path).unwrap(), vanilla_sound);
    assert_eq!(fs::read(&cursor_path).unwrap(), b"\x89PNG\r\n\x1a\nVANILLA_CUR");
    assert_eq!(fs::read(&dummy_exe).unwrap(), b"MZ_FAKE_PLAYER_BIN");

    // Verify CLI binary advertises --safe-mode in --help inside sandboxed LOCALAPPDATA
    let exe = env!("CARGO_BIN_EXE_oxidestrap");
    let out = Command::new(exe)
        .arg("--help")
        .env("LOCALAPPDATA", &sb.dir)
        .output()
        .expect("run oxidestrap --help");
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("--safe-mode"),
        "--help output must document --safe-mode"
    );

    // Verify LaunchParams default safe_mode is false
    assert!(!LaunchParams::default().safe_mode);
}

#[test]
fn test_m1_item3_prelaunch_crash_doctor_guard_and_repair() {
    let mut cfg = AppConfig::default();
    cfg.target_fps = 144;
    cfg.rendering_api = RenderingApi::Direct3D11;

    let mut flags_text = serde_json::json!({
        "DFIntTaskSchedulerTargetFps": 144,
        "FFlagDebugGraphicsPreferVulkan": "True",
        "FFlagDebugGraphicsDisableVulkan": true,
        "FFlagDebugGraphicsPreferD3D12": "True",
        "FFlagDebugGraphicsPreferOpenGL": "True"
    })
    .to_string();

    let issues = CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&flags_text));
    assert!(issues.len() >= 2);
    assert!(issues
        .iter()
        .all(|i| i.severity == DiagnosticSeverity::CriticalCrashRisk));

    let repair = CrashDoctor::auto_repair(&mut cfg, &mut flags_text);
    assert!(repair.repaired_issues >= 2);
    assert_eq!(cfg.target_fps, 144);
    assert!(
        CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&flags_text)).is_empty(),
        "All critical pre-launch risks must be cleared after 1-click Auto-Repair"
    );
}

#[test]
fn test_m1_item4_portable_backup_round_trip_and_zip_slip_rejection() {
    let sb = Sandbox::new("item4");
    let host_a_root = sb.dir.join("host_a");
    let host_b_root = sb.dir.join("host_b");
    let ext_root = sb.dir.join("external_assets");
    fs::create_dir_all(&ext_root).unwrap();

    let ext_font = ext_root.join("CustomUI.ttf");
    let ext_sound = ext_root.join("OofCustom.ogg");
    let ext_cursor = ext_root.join("Reticle.png");
    fs::write(&ext_font, b"CUSTOM_FONT_DATA").unwrap();
    fs::write(&ext_sound, b"CUSTOM_SOUND_DATA").unwrap();
    fs::write(&ext_cursor, b"\x89PNG\r\n\x1a\nRETICLE").unwrap();

    let paths_a = BackupPaths::for_sandbox_dir(&host_a_root);
    fs::create_dir_all(&paths_a.profiles_dir).unwrap();
    fs::create_dir_all(paths_a.mods_dir.join("packs/NeonPack/content/textures")).unwrap();
    fs::create_dir_all(paths_a.mods_dir.join("content/textures")).unwrap();

    let mut cfg_a = AppConfig::default();
    cfg_a.target_fps = 240;
    cfg_a.custom_font_path = Some(ext_font.to_string_lossy().into_owned());
    cfg_a.custom_sound_path = Some(ext_sound.to_string_lossy().into_owned());
    cfg_a.custom_cursor_path = Some(ext_cursor.to_string_lossy().into_owned());
    cfg_a.place_profile_rules.insert(1818, "Ranked".to_string());

    let mut ranked = cfg_a.clone();
    ranked.target_fps = UNLIMITED_FPS;
    fs::write(
        paths_a.profiles_dir.join("Ranked.json"),
        serde_json::to_string_pretty(&ranked).unwrap(),
    )
    .unwrap();
    fs::write(&paths_a.studio_flags_file, r#"{"FFlagStudioKeep":true}"#).unwrap();
    fs::write(
        paths_a.mods_dir.join("packs/NeonPack/content/textures/neon.png"),
        b"NEON_TEX",
    )
    .unwrap();
    fs::write(
        paths_a.mods_dir.join("content/textures/cross.png"),
        b"CROSS_TEX",
    )
    .unwrap();

    let mut state_a = AppState::default();
    state_a.cached_version_dir = Some(PathBuf::from(r"C:\HostA\Versions\v1"));
    state_a.favorite_servers.insert("job:srv-1".to_string());
    state_a
        .server_notes
        .insert("job:srv-1".to_string(), "Low ping EU".to_string());
    state_a.server_history.push(ServerHistoryEntry {
        place_id: Some(1818),
        job_id: Some("srv-1".to_string()),
        game_name: Some("TestPlace".to_string()),
        username: Some("Player1".to_string()),
        server_ip: "127.0.0.1:49152".to_string(),
        location: "Frankfurt".to_string(),
        ping_ms: Some(19),
        timestamp: 1700001234,
        ..Default::default()
    });

    let zip_path = sb.dir.join("portable_backup.zip");
    let export_sum = BackupManager::export_full_backup_in(&paths_a, &cfg_a, &state_a, &zip_path).unwrap();
    assert_eq!(export_sum.profiles_count, 1);
    assert_eq!(export_sum.mod_files_count, 2);
    assert_eq!(export_sum.custom_assets_count, 3);

    // Delete original external assets before restoring to Host B
    let _ = fs::remove_dir_all(&ext_root);

    let paths_b = BackupPaths::for_sandbox_dir(&host_b_root);
    fs::create_dir_all(&paths_b.oxidestrap_dir).unwrap();
    let mut state_b = AppState::default();
    state_b.is_installed = true;
    state_b.cached_version_guid = Some("version-host-b".to_string());
    state_b.cached_version_dir = Some(PathBuf::from(r"C:\HostB\Versions\v9"));
    fs::write(
        &paths_b.state_file,
        serde_json::to_string_pretty(&state_b).unwrap(),
    )
    .unwrap();

    let (restored_cfg, restored_state, _) =
        BackupManager::import_full_backup_in(&paths_b, &AppConfig::default(), &zip_path).unwrap();
    assert_eq!(
        restored_cfg.place_profile_rules.get(&1818).map(String::as_str),
        Some("Ranked")
    );
    assert!(restored_state.favorite_servers.contains("job:srv-1"));
    assert_eq!(
        restored_state.server_notes.get("job:srv-1").map(String::as_str),
        Some("Low ping EU")
    );
    assert_eq!(
        restored_state.cached_version_dir,
        Some(PathBuf::from(r"C:\HostB\Versions\v9"))
    );
    assert_eq!(
        fs::read(restored_cfg.custom_font_path.as_ref().unwrap()).unwrap(),
        b"CUSTOM_FONT_DATA"
    );
    assert_eq!(
        fs::read(paths_b.mods_dir.join("packs/NeonPack/content/textures/neon.png")).unwrap(),
        b"NEON_TEX"
    );

    // Adversarial Zip Slip test must fail and preserve Host B config
    let bad_zip = sb.dir.join("zip_slip.zip");
    {
        let f = File::create(&bad_zip).unwrap();
        let mut w = ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        w.start_file("config.json", opts).unwrap();
        w.write_all(b"{}").unwrap();
        w.start_file("../../escape.txt", opts).unwrap();
        w.write_all(b"evil").unwrap();
        w.finish().unwrap();
    }
    assert!(BackupManager::import_full_backup_in(&paths_b, &restored_cfg, &bad_zip).is_err());
    assert!(paths_b.profiles_dir.join("Ranked.json").is_file());
}

#[test]
fn test_m1_item5_player_update_retention_pruner_and_rollback() {
    let sb = Sandbox::new("item5");
    let versions_root = sb.dir.join("Versions");

    let v_old = versions_root.join("version-old-001");
    let v_prev = versions_root.join("version-prev-002");
    let v_new = versions_root.join("version-new-003");
    let v_studio = versions_root.join("version-studio-999");

    for dir in [&v_old, &v_prev, &v_new, &v_studio] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::write(v_old.join("RobloxPlayerBeta.exe"), vec![1u8; 256]).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(v_prev.join("RobloxPlayerBeta.exe"), vec![2u8; 256]).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(v_new.join("RobloxPlayerBeta.exe"), vec![3u8; 256]).unwrap();
    fs::write(v_studio.join("RobloxStudioBeta.exe"), vec![4u8; 256]).unwrap();

    let mut cfg = AppConfig::default();
    assert!(cfg.auto_pin_on_update);

    let mut state = AppState::default();
    state.cached_version_guid = Some("version-prev-002".to_string());
    let prior_guid = state.cached_version_guid.clone();
    RobloxUpdater::record_previous_player_version_on_update(
        &mut state,
        prior_guid.as_deref(),
        "version-new-003",
        cfg.auto_pin_on_update,
    );
    state.cached_version_guid = Some("version-new-003".to_string());
    assert_eq!(
        state.previous_player_version.as_deref(),
        Some("version-prev-002")
    );

    // Pruner must delete only v_old, preserving v_prev (rollback target), v_new, and v_studio
    let (removed, _) = RobloxUpdater::prune_old_player_versions_preserving_in(
        &versions_root,
        cfg.pinned_player_version.as_deref(),
        state.cached_version_guid.as_deref(),
        state.previous_player_version.as_deref(),
    )
    .unwrap();
    assert_eq!(removed, 1);
    assert!(!v_old.exists());
    assert!(v_prev.exists());
    assert!(v_new.exists());
    assert!(v_studio.exists());

    // 1-click rollback switches & pins to v_prev
    let outcome = RobloxUpdater::rollback_to_previous_player_version_in(
        &versions_root,
        &mut cfg,
        &mut state,
        false,
    )
    .unwrap();
    assert_eq!(
        outcome,
        PlayerRollbackOutcome::SwitchedLocal {
            rolled_back_to: "version-prev-002".to_string(),
            version_dir: v_prev,
            superseded_version: Some("version-new-003".to_string()),
        }
    );
    assert_eq!(
        cfg.pinned_player_version.as_deref(),
        Some("version-prev-002")
    );
    assert_eq!(
        state.cached_version_guid.as_deref(),
        Some("version-prev-002")
    );
}
