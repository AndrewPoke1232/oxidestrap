//! Tier 4 Real-World Application Scenario E2E Tests for OxideStrap 24 QoL Improvements (M7-T4).
//!
//! Implements all 12 named scenarios (`S01`–`S12` from `TEST_INFRA.md` §4), collectively
//! exercising all 24 features (`F1`–`F24`) using sandboxed JSON/ZIP/FS/Log/CLI contracts,
//! M1–M6 public APIs, and headless `MainWindow` verification.
//!
//! Run with:
//! `cargo test --test qol_e2e_t4`

mod qol_common;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui;
use serde_json::{json, Map, Value};

use oxidestrap::backup::{BackupManager, BackupPaths};
use oxidestrap::config::{
    AppConfig, AppState, LightingTech, Paths, ServerHistoryEntry, ServerHistorySort,
    SoundTheme, UNLIMITED_FPS,
};
use oxidestrap::fastflags::catalog::FlagCatalog;
use oxidestrap::fastflags::manager::{FastFlagManager, FastFlagUndoHistory};
use oxidestrap::fastflags::presets::{
    apply_preset_to_json, is_preset_applied_to_json, ENGINEERING_PRESETS, PRESET_WIREFRAME,
};
use oxidestrap::installer::registry::{
    RegistryManager, TRAY_STARTUP_VALUE_NAME, WINDOWS_RUN_SUBKEY,
};
use oxidestrap::launcher::cleaner::{CleanOptions, RobloxCleaner};
use oxidestrap::launcher::crash_doctor::{CrashDoctor, DiagnosticSeverity};
use oxidestrap::launcher::log_watcher::{
    classify_log_file, find_latest_roblox_log_with_filter, process_log_stream_line, LogLevel,
    LogMirror, LogSearchOptions, LogSourceType, LogTargetFilter,
};
use oxidestrap::launcher::process::{
    close_session_by_pid, find_roblox_pids, focus_window_by_pid, set_mock_roblox_pids,
    terminate_process_by_pid,
};
use oxidestrap::launcher::protocol::LaunchParams;
use oxidestrap::launcher::server_tracker::{ActiveServerState, ServerTracker};
use oxidestrap::launcher::updater::{PlayerRollbackOutcome, RobloxUpdater};
use oxidestrap::mods::asset_manager::AssetModManager;
use oxidestrap::mods::audio_preview::{
    load_and_validate_audio_bytes, resolve_sound_preview_source, AudioPreviewPlayer,
};
use oxidestrap::profiles::{BuiltInPreset, ProfileManager};
use oxidestrap::rpc::discord::DiscordRpc;
use oxidestrap::tray::{TrayCompanion, TrayProfileAction};
use oxidestrap::ui::app::MainWindow;
use oxidestrap::ui::overlay_hud::{
    is_high_ping_alert, render_banner_to_rgba_image_with_options, OverlayLifecycle, OverlayOptions,
    ParsedOverlayBanner,
};
use oxidestrap::ui::style::StyleManager;
use oxidestrap::ui::tabs::command_palette::filter_palette_indices;
use oxidestrap::ui::tabs::server_history_panel::{
    escape_csv_field, export_server_history_csv, export_server_history_json,
    export_server_history_to_file, format_place_job_pair, format_roblox_web_url,
    sort_and_filter_server_history, sort_and_filter_server_history_with_filters,
};

use qol_common::{
    active_server_state_json, assert_json_fields, create_mod_pack, create_test_png,
    create_zip_fixture, create_zip_slip_fixture, default_config_json, default_state_json,
    format_roblox_log_line, merge_json_fields, read_json_file, read_studio_flags_stripped,
    run_oxidestrap_cli, server_history_entry_json, write_json_file, write_roblox_log_file,
    write_studio_flags_json, QolTestSandbox,
};

// ============================================================================
// Approved Opaque-Box Harness Helpers (No Self-Certifying Feature Facades)
// ============================================================================

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(1_700_000_000)
}

/// Safely configures `cfg_val` to open `tab_name` on startup without triggering
/// `config.json` serde quarantine if `startup_tab` lacks a matching variant.
/// Returns `false` if neither `startup_tab` nor `last_active_tab` is accepted by `AppConfig`.
fn configure_startup_tab_json(cfg_val: &mut Value, tab_name: &str) -> bool {
    let has_startup = cfg_val.get("startup_tab").is_some();
    let has_last = cfg_val.get("last_active_tab").is_some();
    if !has_startup && !has_last {
        return false;
    }

    if has_startup {
        let mut probe = cfg_val.clone();
        merge_json_fields(&mut probe, &[("startup_tab", json!(tab_name))]);
        if has_last {
            merge_json_fields(&mut probe, &[("last_active_tab", json!(tab_name))]);
        }
        if serde_json::from_value::<AppConfig>(probe).is_ok() {
            merge_json_fields(cfg_val, &[("startup_tab", json!(tab_name))]);
            if has_last {
                merge_json_fields(cfg_val, &[("last_active_tab", json!(tab_name))]);
            }
            return true;
        }
    }

    if has_last {
        if has_startup {
            let mut probe_remember = cfg_val.clone();
            merge_json_fields(
                &mut probe_remember,
                &[
                    ("startup_tab", json!("RememberLast")),
                    ("last_active_tab", json!(tab_name)),
                ],
            );
            if serde_json::from_value::<AppConfig>(probe_remember).is_ok() {
                merge_json_fields(
                    cfg_val,
                    &[
                        ("startup_tab", json!("RememberLast")),
                        ("last_active_tab", json!(tab_name)),
                    ],
                );
                return true;
            }
        }
        let mut probe_last = cfg_val.clone();
        merge_json_fields(&mut probe_last, &[("last_active_tab", json!(tab_name))]);
        if serde_json::from_value::<AppConfig>(probe_last).is_ok() {
            merge_json_fields(cfg_val, &[("last_active_tab", json!(tab_name))]);
            return true;
        }
    }

    false
}

fn collect_texts_from_shape(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
    match shape {
        egui::epaint::Shape::Text(ts) => {
            let txt = ts.galley.text();
            if !txt.is_empty() {
                out.push(txt.to_string());
            }
        }
        egui::epaint::Shape::Vec(children) => {
            for child in children {
                collect_texts_from_shape(child, out);
            }
        }
        _ => {}
    }
}

fn extract_egui_texts(output: &egui::FullOutput) -> String {
    let mut parts = Vec::new();
    for clipped in &output.shapes {
        collect_texts_from_shape(&clipped.shape, &mut parts);
    }
    parts.join("\n")
}

fn count_dashboard_hud_card_images(output: &egui::FullOutput) -> usize {
    fn is_hud_globe_or_card_rect(rect: egui::Rect) -> bool {
        let w = rect.width();
        let h = rect.height();
        (w >= 64.0 && h >= 64.0 && w <= 96.0 && (w - h).abs() <= 4.0)
            || (w >= 180.0 && h >= 80.0 && h <= 220.0)
    }
    fn walk(shape: &egui::epaint::Shape, count: &mut usize) {
        match shape {
            egui::epaint::Shape::Rect(r) => {
                if r.fill_texture_id != egui::TextureId::Managed(0)
                    && is_hud_globe_or_card_rect(r.rect)
                {
                    *count += 1;
                }
            }
            egui::epaint::Shape::Mesh(m) => {
                if m.texture_id != egui::TextureId::Managed(0)
                    && is_hud_globe_or_card_rect(m.calc_bounds())
                {
                    *count += 1;
                }
            }
            egui::epaint::Shape::Vec(children) => {
                for child in children {
                    walk(child, count);
                }
            }
            _ => {}
        }
    }
    let mut count = 0;
    for clipped in &output.shapes {
        walk(&clipped.shape, &mut count);
    }
    count
}

fn create_headless_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    ctx
}

fn run_window_frame_sized(
    ctx: &egui::Context,
    win: &mut MainWindow,
    events: Vec<egui::Event>,
    modifiers: egui::Modifiers,
    size: egui::Vec2,
) -> egui::FullOutput {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        modifiers,
        events,
        ..Default::default()
    };
    ctx.run(raw, |c| win.update_ui(c))
}

fn run_window_frame(
    ctx: &egui::Context,
    win: &mut MainWindow,
    events: Vec<egui::Event>,
    modifiers: egui::Modifiers,
) -> egui::FullOutput {
    run_window_frame_sized(ctx, win, events, modifiers, egui::vec2(1024.0, 768.0))
}

fn run_window_frames(
    ctx: &egui::Context,
    win: &mut MainWindow,
    passes: usize,
) -> egui::FullOutput {
    let mut out = run_window_frame(ctx, win, Vec::new(), egui::Modifiers::NONE);
    for _ in 1..passes {
        out = run_window_frame(ctx, win, Vec::new(), egui::Modifiers::NONE);
    }
    out
}

fn find_text_rect_in_shape(shape: &egui::epaint::Shape, needle: &str) -> Option<egui::Rect> {
    match shape {
        egui::epaint::Shape::Vec(children) => {
            for child in children {
                if let Some(r) = find_text_rect_in_shape(child, needle) {
                    return Some(r);
                }
            }
            None
        }
        egui::epaint::Shape::Text(ts) => {
            if ts.galley.text().contains(needle) {
                Some(ts.visual_bounding_rect())
            } else {
                None
            }
        }
        _ => None,
    }
}

fn click_text_sized(
    ctx: &egui::Context,
    win: &mut MainWindow,
    prev_out: &egui::FullOutput,
    needle: &str,
    size: egui::Vec2,
) -> egui::FullOutput {
    let rect = prev_out
        .shapes
        .iter()
        .find_map(|c| find_text_rect_in_shape(&c.shape, needle))
        .unwrap_or_else(|| panic!("Could not find '{}' in frame", needle));
    let pos = rect.center();
    let _ = run_window_frame_sized(
        ctx,
        win,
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
        size,
    );
    let _ = run_window_frame_sized(
        ctx,
        win,
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        egui::Modifiers::NONE,
        size,
    );
    run_window_frame_sized(ctx, win, Vec::new(), egui::Modifiers::NONE, size)
}

fn send_key_frame_sized(
    ctx: &egui::Context,
    win: &mut MainWindow,
    key: egui::Key,
    modifiers: egui::Modifiers,
    size: egui::Vec2,
) -> egui::FullOutput {
    let ev = egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    };
    let _ = run_window_frame_sized(ctx, win, vec![ev], modifiers, size);
    run_window_frame_sized(ctx, win, Vec::new(), egui::Modifiers::NONE, size)
}

fn send_key_frame(
    ctx: &egui::Context,
    win: &mut MainWindow,
    key: egui::Key,
    modifiers: egui::Modifiers,
) -> egui::FullOutput {
    send_key_frame_sized(ctx, win, key, modifiers, egui::vec2(1024.0, 768.0))
}

fn ctrl_modifiers() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    }
}

fn ctrl_shift_modifiers() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..Default::default()
    }
}

struct ScopedTrayRegSubkey(String);

impl Drop for ScopedTrayRegSubkey {
    fn drop(&mut self) {
        let _ = RegistryManager::remove_tray_startup_in_subkey(&self.0);
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Registry::{RegDeleteKeyW, HKEY_CURRENT_USER};
            let sub_w: Vec<u16> = self.0.encode_utf16().chain(std::iter::once(0)).collect();
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, sub_w.as_ptr());
            let parent_w: Vec<u16> = r"Software\OxideStrapTest"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, parent_w.as_ptr());
        }
    }
}

struct BenignChildGuard {
    child: Child,
}

impl BenignChildGuard {
    fn spawn_idle() -> Self {
        let child = Command::new("cmd")
            .args(["/C", "ping -n 30 127.0.0.1 >nul"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("Failed to spawn benign idle cmd child for multi-PID session test");
        Self { child }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }
}

impl Drop for BenignChildGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ============================================================================
// Tier 4 Scenarios S01–S12 (Collectively Exercising All 24 Features F1–F24)
// ============================================================================

/// S01 (F1, F2, F3): Competitive FPS Auto-Profile & Crash Doctor Safe Recovery
#[test]
fn t4_s01_competitive_fps_auto_profile_and_crash_doctor_safe_recovery() {
    let sandbox = QolTestSandbox::with_prefix("t4_s01");
    let _harness = sandbox.enter_in_process_harness();

    // 1. User configures default profile + creates "CompFPS" with conflicting graphics flags
    let mut comp = AppConfig::default();
    BuiltInPreset::CompetitiveFps.apply_to_config(&mut comp);
    comp.lighting_technology = LightingTech::Voxel;
    comp.custom_flags
        .insert("FFlagDebugGraphicsPreferVulkan".into(), "True".into());
    comp.custom_flags
        .insert("FFlagDebugGraphicsPreferD3D11".into(), "True".into());
    ProfileManager::save_profile_in(&sandbox.profiles_dir(), "CompFPS", &comp)
        .expect("save CompFPS profile");

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("target_fps", json!(144)),
            ("place_profile_rules", json!({"286090429": "CompFPS"})),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write baseline config");

    let loaded_cfg = AppConfig::load();
    let cfg_out = serde_json::to_value(&loaded_cfg).expect("serialize AppConfig");
    assert_eq!(loaded_cfg.target_fps, 144);
    assert_eq!(cfg_out["place_profile_rules"]["286090429"], json!("CompFPS"));

    // 2. Launching PlaceId 286090429 resolves "CompFPS" via ProfileManager and records restore snapshot
    let launch = LaunchParams::parse("roblox://experiences/start?placeId=286090429");
    let mut launch_cfg = AppConfig::load();
    assert_eq!(
        ProfileManager::resolve_place_profile(&launch_cfg, launch.place_id, false, true),
        None,
        "Safe Mode must bypass PlaceId auto-profile resolution"
    );
    assert_eq!(
        ProfileManager::resolve_place_profile(&launch_cfg, launch.place_id, true, false),
        None,
        "Studio launches must bypass Player PlaceId auto-profile resolution"
    );
    assert_eq!(
        ProfileManager::resolve_place_profile(&launch_cfg, launch.place_id, false, false).as_deref(),
        Some("CompFPS")
    );
    assert!(ProfileManager::apply_place_profile_for_launch(
        &mut launch_cfg,
        launch.place_id,
        false,
        false
    ));
    assert_eq!(launch_cfg.target_fps, UNLIMITED_FPS);
    let loaded_state = AppState::load_raw();
    let state_out = serde_json::to_value(&loaded_state).unwrap();
    assert_eq!(
        state_out["auto_profile_restore"]["original_config"]["target_fps"],
        json!(144)
    );
    assert_eq!(
        state_out["auto_profile_restore"]["last_applied_profile"],
        json!("CompFPS")
    );

    // Headless MainWindow Ctrl+Shift+L triggers Pre-Launch Crash Doctor Guard when conflicting flags are active
    {
        let conflict_json = serde_json::to_string_pretty(&json!({
            "DFIntTaskSchedulerTargetFps": launch_cfg.target_fps,
            "FFlagDebugGraphicsPreferVulkan": "True",
            "FFlagDebugGraphicsPreferD3D11": "True"
        }))
        .unwrap();
        let mut ui_cfg = launch_cfg.clone();
        FastFlagManager::save_from_json(&conflict_json, &mut ui_cfg, None)
            .expect("save conflicting live ClientAppSettings.json");
        set_mock_roblox_pids(Some(vec![]));
        let ctx = create_headless_ctx();
        let mut win = MainWindow::new();
        let _ = run_window_frame(&ctx, &mut win, Vec::new(), egui::Modifiers::NONE);
        let guard_frame = send_key_frame(&ctx, &mut win, egui::Key::L, ctrl_shift_modifiers());
        let guard_txt = extract_egui_texts(&guard_frame);
        assert!(
            guard_txt.contains("Pre-Launch Crash Doctor Guard")
                && guard_txt.contains("1-Click Auto-Repair & Launch"),
            "Ctrl+Shift+L with Vulkan+D3D11 conflict must show Pre-Launch Crash Doctor Guard:\n{}",
            guard_txt
        );
        let _ = fs::remove_file(Paths::roblox_client_settings_file());
    }

    // 3. Pre-launch Crash Doctor catches Vulkan+D3D11 conflict & repairs without losing 9999 FPS
    let mut active_comp = ProfileManager::load_profile_from(
        &sandbox.profiles_dir(),
        "CompFPS",
        &AppConfig::default(),
    )
    .expect("load CompFPS");
    let mut raw_flags = serde_json::to_string_pretty(&json!({
        "DFIntTaskSchedulerTargetFps": active_comp.target_fps,
        "FFlagDebugGraphicsPreferVulkan": active_comp.custom_flags.get("FFlagDebugGraphicsPreferVulkan"),
        "FFlagDebugGraphicsPreferD3D11": active_comp.custom_flags.get("FFlagDebugGraphicsPreferD3D11")
    }))
    .unwrap();
    let prelaunch_critical = CrashDoctor::diagnose_prelaunch_critical_flags(&active_comp, Some(&raw_flags));
    assert!(!prelaunch_critical.is_empty());
    let diag = CrashDoctor::diagnose_with_cached_log_crash(&active_comp, Some(&raw_flags), None);
    assert!(diag
        .issues
        .iter()
        .any(|i| i.severity == DiagnosticSeverity::CriticalCrashRisk));

    let repair = CrashDoctor::auto_repair(&mut active_comp, &mut raw_flags);
    assert!(repair.repaired_issues >= 1);
    assert_eq!(active_comp.target_fps, UNLIMITED_FPS);

    let ver_dir = sandbox.create_fake_player_version("version-s01");
    FastFlagManager::apply_to_version(&ver_dir, &active_comp).expect("apply repaired flags");
    let pack_dir = create_mod_pack(
        &sandbox.mod_packs_dir(),
        "CompHud",
        &[("textures/hud.png", b"COMP_HUD")],
    );
    AssetModManager::apply_mods(&ver_dir, &active_comp).expect("apply mod pack");
    assert!(ver_dir.join("ClientSettings").join("ClientAppSettings.json").is_file());
    assert!(ver_dir.join("content").join("textures").join("hud.png").is_file());

    // 4. Safe Mode fallback checks CLI --help + clears deployed version flags/mods without clobbering config.json/mods
    let help = run_oxidestrap_cli(&sandbox, &["--help"]).expect("cli --help");
    assert!(help.success && help.stdout.contains("--safe-mode"));

    FastFlagManager::clear_version_flags_for_safe_mode(&ver_dir, false, &active_comp)
        .expect("clear version flags for safe mode");
    AssetModManager::strip_mods_for_safe_mode(&ver_dir).expect("strip mods for safe mode");
    assert!(
        !ver_dir
            .join("ClientSettings")
            .join("ClientAppSettings.json")
            .exists(),
        "Safe Mode must remove deployed ClientAppSettings.json"
    );
    assert!(
        !ver_dir
            .join("content")
            .join("textures")
            .join("hud.png")
            .exists(),
        "Safe Mode must remove deployed mod files"
    );

    // 5. Exiting tracked mock PID restores saved default config (target_fps=144 + place_profile_rules),
    //    while CompFPS.json and CompHud mod pack remain intact
    let mock_pid = 991_001u32;
    set_mock_roblox_pids(Some(vec![mock_pid]));
    ProfileManager::register_auto_profile_pid(mock_pid);
    let restored = ProfileManager::release_auto_profile_pid(Some(mock_pid))
        .expect("release_auto_profile_pid must restore original config");
    assert_eq!(restored.target_fps, 144);

    let after_cfg = AppConfig::load();
    let after_val = serde_json::to_value(&after_cfg).unwrap();
    assert_eq!(after_cfg.target_fps, 144);
    assert_eq!(after_val["place_profile_rules"]["286090429"], json!("CompFPS"));
    assert!(sandbox.profiles_dir().join("CompFPS.json").is_file());
    assert!(pack_dir.join("content").join("textures").join("hud.png").is_file());
}

/// S02 (F4, F5, F18): New-PC Migration via Portable Backup & Player Build Rollback
#[test]
fn t4_s02_new_pc_migration_portable_backup_and_player_rollback() {
    let sandbox_a = QolTestSandbox::with_prefix("t4_s02_a");
    let sandbox_b = QolTestSandbox::with_prefix("t4_s02_b");
    let migration_zip = sandbox_a.root().join("pc_migration.zip");

    // 1. Provision Sandbox A & verify AppConfig::load() / AppState::load_raw() before exporting .zip via BackupManager
    {
        let _harness_a = sandbox_a.enter_in_process_harness();
        let mut main_cfg = AppConfig::default();
        main_cfg.target_fps = 240;
        ProfileManager::save_profile_in(&sandbox_a.profiles_dir(), "MainProfile", &main_cfg)
            .expect("save MainProfile");
        write_studio_flags_json(
            &Paths::studio_flags_file(),
            &json!({"DFIntTaskSchedulerTargetFps": 120}),
        )
        .expect("write studio_flags");
        create_mod_pack(
            &sandbox_a.mod_packs_dir(),
            "SkyPack",
            &[("textures/sky.png", b"sky_png_data")],
        );

        let mut cfg_val = default_config_json();
        merge_json_fields(
            &mut cfg_val,
            &[
                ("auto_pin_on_update", json!(true)),
                ("pinned_player_version", json!("version-new-002")),
                ("clean_logs", json!(true)),
                ("clean_http_cache", json!(true)),
                ("clean_crash_dumps", json!(true)),
                ("log_retention_days", json!(7)),
            ],
        );
        write_json_file(&Paths::config_file(), &cfg_val).unwrap();
        let cfg_a = AppConfig::load();
        let cfg_a_out = serde_json::to_value(&cfg_a).unwrap();
        assert_eq!(cfg_a_out["pinned_player_version"], json!("version-new-002"));

        let fav_entry = server_history_entry_json(
            Some(1818),
            Some("job-mig-1"),
            "128.116.50.1",
            "Ashburn, US",
            Some(22),
            1_700_000_000,
        );
        let mut state_val = default_state_json();
        merge_json_fields(
            &mut state_val,
            &[
                ("cached_version_guid", json!("version-new-002")),
                ("server_history", json!([fav_entry])),
                ("favorite_servers", json!(["job:job-mig-1"])),
                ("server_notes", json!({"job:job-mig-1": "Home server"})),
            ],
        );
        write_json_file(&Paths::state_file(), &state_val).unwrap();
        let mut state_a = AppState::load_raw();
        RobloxUpdater::record_previous_player_version_on_update(
            &mut state_a,
            Some("version-good-001"),
            "version-new-002",
            cfg_a.auto_pin_on_update,
        );
        state_a.save().expect("save state with recorded previous_player_version");
        let state_a_out = serde_json::to_value(&state_a).unwrap();
        assert_eq!(
            state_a_out["previous_player_version"],
            json!("version-good-001")
        );

        let export_sum = BackupManager::export_full_backup_in(
            &BackupPaths::from_live_paths(),
            &cfg_a,
            &state_a,
            &migration_zip,
        )
        .expect("BackupManager export migration zip");
        assert!(export_sum.profiles_count >= 1);
        assert!(export_sum.mod_files_count >= 1);
        assert!(export_sum.favorite_servers_count >= 1);
        assert!(export_sum.server_notes_count >= 1);
        assert!(export_sum.included_studio_flags);
    }

    // 2. Restore into clean Sandbox B via BackupManager inside _harness_b
    {
        let _harness_b = sandbox_b.enter_in_process_harness();
        let (restored_cfg, restored_state, import_sum) = BackupManager::import_full_backup_in(
            &BackupPaths::from_live_paths(),
            &AppConfig::default(),
            &migration_zip,
        )
        .expect("BackupManager import migration zip");
        assert!(import_sum.profiles_count >= 1);
        assert!(import_sum.mod_files_count >= 1);
        assert!(import_sum.included_studio_flags);

        let reloaded_cfg = AppConfig::load();
        assert_eq!(reloaded_cfg.pinned_player_version, restored_cfg.pinned_player_version);
        let restored_cfg_val = serde_json::to_value(&reloaded_cfg).unwrap();
        assert_json_fields(
            &restored_cfg_val,
            &[
                ("auto_pin_on_update", json!(true)),
                ("pinned_player_version", json!("version-new-002")),
                ("clean_logs", json!(true)),
                ("clean_http_cache", json!(true)),
                ("clean_crash_dumps", json!(true)),
                ("log_retention_days", json!(7)),
            ],
        );

        let mut reloaded_state = AppState::load_raw();
        assert_eq!(
            reloaded_state.previous_player_version, None,
            "BackupManager import preserves machine-local previous_player_version"
        );
        assert!(restored_state.favorite_servers.contains("job:job-mig-1"));
        assert!(reloaded_state.favorite_servers.contains("job:job-mig-1"));
        assert_eq!(
            reloaded_state.server_notes.get("job:job-mig-1").map(String::as_str),
            Some("Home server")
        );
        assert_eq!(
            read_studio_flags_stripped(&Paths::studio_flags_file()).unwrap()
                ["DFIntTaskSchedulerTargetFps"],
            json!(120)
        );
        assert!(sandbox_b.profiles_dir().join("MainProfile.json").is_file());
        assert!(sandbox_b
            .mod_packs_dir()
            .join("SkyPack")
            .join("content")
            .join("textures")
            .join("sky.png")
            .is_file());

        // 3. Simulated Player update on restored machine B -> previous_player_version + pruner + rollback + isolated RobloxCleaner
        reloaded_state.cached_version_guid = Some("version-new-002".to_string());
        RobloxUpdater::record_previous_player_version_on_update(
            &mut reloaded_state,
            Some("version-good-001"),
            "version-new-002",
            reloaded_cfg.auto_pin_on_update,
        );
        reloaded_state
            .save()
            .expect("persist previous_player_version on target machine");
        assert_eq!(
            reloaded_state.previous_player_version.as_deref(),
            Some("version-good-001")
        );

        let v_prev = sandbox_b.create_fake_player_version("version-good-001");
        let v_new = sandbox_b.create_fake_player_version("version-new-002");
        let studio_dir = sandbox_b.roblox_versions_dir().join("RobloxStudio");
        fs::create_dir_all(&studio_dir).unwrap();

        let pruned = RobloxUpdater::prune_old_player_versions_preserving_in(
            &sandbox_b.roblox_versions_dir(),
            reloaded_cfg.pinned_player_version.as_deref(),
            reloaded_state.cached_version_guid.as_deref(),
            reloaded_state.previous_player_version.as_deref(),
        )
        .expect("prune player versions preserving previous");
        assert_eq!(pruned, (0, 0));

        let mut rb_cfg = reloaded_cfg.clone();
        let mut rb_state = reloaded_state.clone();
        let outcome = RobloxUpdater::rollback_to_previous_player_version_in(
            &sandbox_b.roblox_versions_dir(),
            &mut rb_cfg,
            &mut rb_state,
            false,
        )
        .expect("rollback outcome without fake exe");
        assert_eq!(
            outcome,
            PlayerRollbackOutcome::NeedsDownload {
                target_version: "version-good-001".to_string(),
            }
        );

        set_mock_roblox_pids(Some(vec![]));
        let ctx = create_headless_ctx();
        let mut win = MainWindow::new();
        let sz = egui::vec2(1024.0, 2600.0);
        let tab7 = send_key_frame_sized(&ctx, &mut win, egui::Key::Num7, ctrl_modifiers(), sz);
        let ver_tab = click_text_sized(&ctx, &mut win, &tab7, "Versions & Rollback", sz);
        let ver_txt = extract_egui_texts(&ver_tab);
        assert!(
            ver_txt.contains("Rollback to Previous Build") || ver_txt.contains("Re-download & Rollback"),
            "Setup & Maintenance -> Versions & Rollback must expose rollback button when previous_player_version is recorded"
        );
        let cache_tab = click_text_sized(&ctx, &mut win, &ver_tab, "Cache & Storage", sz);
        let tab7_txt = extract_egui_texts(&cache_tab);
        assert!(tab7_txt.contains("Logs"));
        assert!(tab7_txt.contains("HTTP / Texture Cache"));
        assert!(tab7_txt.contains("Crash Dumps (.dmp/.mdmp)"));
        assert!(tab7_txt.contains("Auto-clean before Roblox launch"));
        assert!(tab7_txt.contains("Auto-clean after Roblox exit"));

        let http_cache_file = sandbox_b.roblox_dir().join("http").join("temp.dat");
        let crash_dump_file = sandbox_b.roblox_dir().join("crash_s02.dmp");
        let fresh_log_file = sandbox_b.roblox_logs_dir().join("fresh_s02.log");
        fs::create_dir_all(http_cache_file.parent().unwrap()).unwrap();
        fs::write(&http_cache_file, vec![1; 512]).unwrap();
        fs::write(&crash_dump_file, vec![2; 256]).unwrap();
        fs::write(&fresh_log_file, b"fresh log within 7d retention").unwrap();
        let studio_sentinel = sandbox_b.roblox_studio_dir().join("studio_marker.txt");
        fs::write(&studio_sentinel, b"keep_studio").unwrap();

        let report = RobloxCleaner::analyze_cache_with_config(
            Some(&sandbox_b.roblox_dir()),
            &reloaded_cfg,
        );
        assert!(report.http_cache_count >= 1);
        assert!(report.crash_dump_count >= 1);
        assert_eq!(report.stale_log_count, 0);

        let dump_only_res = RobloxCleaner::clean_selective(
            Some(&sandbox_b.roblox_dir()),
            CleanOptions {
                clean_logs: false,
                clean_http_cache: false,
                clean_crash_dumps: true,
                log_retention_days: 7,
            },
        );
        assert!(dump_only_res.files_deleted >= 1);
        assert!(!crash_dump_file.exists(), "Selective dump clean must delete crash_s02.dmp");
        assert!(http_cache_file.is_file(), "Selective dump-only clean must preserve HTTP cache");

        let clean_res = RobloxCleaner::clean_with_config(
            Some(&sandbox_b.roblox_dir()),
            &reloaded_cfg,
        );
        assert!(clean_res.files_deleted >= 1);
        assert!(!http_cache_file.exists(), "Config clean must delete HTTP cache");
        assert!(fresh_log_file.is_file(), "7-day retention must preserve fresh log");
        assert!(v_prev.join("AppSettings.xml").is_file());
        assert!(v_new.join("AppSettings.xml").is_file());
        assert!(studio_dir.is_dir());
        assert!(studio_sentinel.is_file());

        assert!(
            RobloxCleaner::run_auto_clean_on_launch(Some(&sandbox_b.roblox_dir()), &reloaded_cfg)
                .is_none(),
            "run_auto_clean_on_launch must be None when auto_clean_on_launch is false"
        );
        let auto_launch_file = sandbox_b.roblox_dir().join("http").join("auto_launch.dat");
        fs::write(&auto_launch_file, vec![3; 128]).unwrap();
        let mut auto_cfg = reloaded_cfg.clone();
        auto_cfg.auto_clean_on_launch = true;
        let auto_res = RobloxCleaner::run_auto_clean_on_launch(
            Some(&sandbox_b.roblox_dir()),
            &auto_cfg,
        )
        .expect("run_auto_clean_on_launch must execute when enabled");
        assert!(auto_res.files_deleted >= 1);
        assert!(!auto_launch_file.exists());
    }
}

/// S03 (F3, F11, F12, F13, F14): Power-User FastFlags Tuning, Undo/Redo & Studio Sync
#[test]
fn t4_s03_power_user_fastflags_tuning_undo_redo_and_studio_sync() {
    let sandbox = QolTestSandbox::with_prefix("t4_s03");
    let _harness = sandbox.enter_in_process_harness();

    // 1. Headless MainWindow Ctrl+2 -> FastFlags tab, Ctrl+F -> search focus + live search + Ctrl+Shift+L
    set_mock_roblox_pids(Some(vec![]));
    let tall = egui::vec2(1024.0, 2600.0);
    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab2 = send_key_frame_sized(&ctx, &mut win, egui::Key::Num2, ctrl_modifiers(), tall);
    assert!(extract_egui_texts(&tab2).contains("Performance & FastFlags"));
    let tab2_ed = click_text_sized(&ctx, &mut win, &tab2, "FastFlags Editor & Sync", tall);
    let tab2_txt = extract_egui_texts(&tab2_ed);
    assert!(tab2_txt.contains("Undo (Ctrl+Z)"));
    assert!(tab2_txt.contains("Redo (Ctrl+Y)"));
    assert!(tab2_txt.contains("Studio <-> Player Sync & Diff"));
    let _ = send_key_frame_sized(&ctx, &mut win, egui::Key::F, ctrl_modifiers(), tall);
    assert!(
        ctx.memory(|m| m.focused()).is_some(),
        "Ctrl+F on FastFlags tab must focus search input"
    );
    let search_out = run_window_frame_sized(
        &ctx,
        &mut win,
        vec![egui::Event::Text("wireframe".to_string())],
        egui::Modifiers::NONE,
        tall,
    );
    let search_txt = extract_egui_texts(&search_out);
    assert!(search_txt.contains("Unified FastFlags Search:"));
    assert!(search_txt.contains("Wireframe Rendering"));

    let launch_out = send_key_frame_sized(&ctx, &mut win, egui::Key::L, ctrl_shift_modifiers(), tall);
    assert!(
        extract_egui_texts(&launch_out).contains("Roblox loader started! (test harness)"),
        "Ctrl+Shift+L must invoke launch_roblox() from FastFlags tab"
    );

    assert!(!filter_palette_indices("fastflags").is_empty());
    assert!(!FlagCatalog::search("fps").is_empty());
    assert!(ENGINEERING_PRESETS
        .iter()
        .any(|p| p.id == PRESET_WIREFRAME && p.name.to_ascii_lowercase().contains("wireframe")));

    // 2. Multi-step FastFlagUndoHistory + preview_import_merge diff + Crash Doctor repair
    let snap_v0 = serde_json::to_string_pretty(&json!({"DFIntTaskSchedulerTargetFps": 240})).unwrap();
    let snap_v1 = apply_preset_to_json(&snap_v0, PRESET_WIREFRAME).expect("apply wireframe");
    assert!(is_preset_applied_to_json(&snap_v1, PRESET_WIREFRAME));

    let mut history = FastFlagUndoHistory::new(snap_v0.clone());
    assert!(!history.can_undo());
    assert!(history.record(&snap_v1));

    let import_payload = serde_json::to_string_pretty(&json!({
        "FFlagDebugGraphicsPreferOpenGL": "True",
        "FFlagDebugGraphicsDisableDirect3D11": "True",
        "FFlagHandleAltEnterFullscreenManually": "False",
        "FFlagDisablePostFx": "True",
        "DFIntTaskSchedulerTargetFps": 360
    }))
    .unwrap();
    let diff = FastFlagManager::preview_import_merge(&snap_v1, &import_payload)
        .expect("preview import diff");
    assert_eq!(diff.added.len(), 4);
    assert_eq!(diff.modified.len(), 1);
    assert_eq!(diff.modified[0].key, "DFIntTaskSchedulerTargetFps");
    assert!(diff.removed.is_empty());

    let mut snap_v2 = diff.merged_json.clone();
    assert!(history.record(&snap_v2));

    let mut cfg = AppConfig::default();
    let diag = CrashDoctor::diagnose_with_cached_log_crash(&cfg, Some(&snap_v2), None);
    assert!(diag
        .issues
        .iter()
        .any(|i| i.severity == DiagnosticSeverity::CriticalCrashRisk));
    let repair = CrashDoctor::auto_repair(&mut cfg, &mut snap_v2);
    assert!(repair.repaired_issues >= 1);
    assert!(!snap_v2.contains("FFlagDebugGraphicsPreferOpenGL"));
    assert!(history.record(&snap_v2));

    assert!(history.undo().is_some());
    assert!(history.undo().is_some());
    assert_eq!(history.current(), snap_v1);
    assert!(history.undo().is_some());
    assert_eq!(history.current(), snap_v0);
    assert!(!is_preset_applied_to_json(history.current(), PRESET_WIREFRAME));
    assert!(!history.can_undo());
    assert!(history.redo().is_some());
    assert!(is_preset_applied_to_json(history.current(), PRESET_WIREFRAME));

    // 3. Bidirectional Player <-> Studio diff & selective sync via FastFlagManager
    let player_map: Map<String, Value> =
        serde_json::from_str(&FastFlagManager::strip_json_comments(&snap_v2)).unwrap();
    let mut studio_map = Map::new();
    studio_map.insert("FFlagStudioPluginDebug".into(), json!("True"));

    let sync_diff = FastFlagManager::compute_player_studio_diff(&player_map, &studio_map, None);
    assert!(sync_diff.only_player_count >= 3);
    assert_eq!(sync_diff.only_studio_count, 1);
    assert!(sync_diff.excluded_for_studio_count >= 2);
    assert_eq!(sync_diff.excluded_for_player_count, 1);

    let p2s = FastFlagManager::sync_player_to_studio_map(&player_map, &mut studio_map, None);
    assert!(p2s
        .skipped_incompatible
        .iter()
        .any(|(k, _)| k == "FFlagDebugGraphicsDisableDirect3D11"));
    assert!(p2s
        .skipped_incompatible
        .iter()
        .any(|(k, _)| k == "FFlagHandleAltEnterFullscreenManually"));
    assert!(p2s.copied_keys.iter().any(|k| k == "FFlagDisablePostFx"));

    let sanitized_studio_json =
        serde_json::to_string_pretty(&Value::Object(studio_map.clone())).unwrap();
    let (_, studio_path) = FastFlagManager::save_studio_from_json(
        &sanitized_studio_json,
        &mut cfg,
        Some(&sandbox.roblox_studio_dir()),
    )
    .expect("save studio flags");
    assert!(studio_path.is_file());

    let (live_studio_json, _) =
        FastFlagManager::get_live_studio_flags_json(&cfg, Some(&sandbox.roblox_studio_dir()));
    let live_studio: Value = serde_json::from_str(&live_studio_json).unwrap();
    assert!(live_studio.get("FFlagDebugGraphicsDisableDirect3D11").is_none());
    assert!(live_studio.get("FFlagHandleAltEnterFullscreenManually").is_none());
    assert_eq!(live_studio["FFlagDisablePostFx"], json!("True"));

    // Reverse sync Studio -> Player preserves Player flags and excludes Studio-only flags
    let player_dir = sandbox.create_fake_player_version("version-s03-player");
    let mut player_dest_map: Map<String, Value> = serde_json::from_value(json!({
        "FFlagPlayerExclusive": "True",
        "DFIntTaskSchedulerTargetFps": 240
    }))
    .unwrap();
    let s2p =
        FastFlagManager::sync_studio_to_player_map(&studio_map, &mut player_dest_map, None, None);
    assert!(s2p
        .skipped_incompatible
        .iter()
        .any(|(k, _)| k == "FFlagStudioPluginDebug"));
    assert!(s2p.copied_keys.iter().any(|k| k == "FFlagDisablePostFx"));

    let player_merged = serde_json::to_string_pretty(&Value::Object(player_dest_map)).unwrap();
    FastFlagManager::save_from_json(&player_merged, &mut cfg, Some(&player_dir))
        .expect("save player flags");
    let player_disk =
        read_json_file(&player_dir.join("ClientSettings").join("ClientAppSettings.json")).unwrap();
    assert_eq!(player_disk["FFlagPlayerExclusive"], json!("True"));
    assert_eq!(player_disk["FFlagDisablePostFx"], json!("True"));
    assert!(player_disk.get("FFlagStudioPluginDebug").is_none());
}

/// S04 (F6, F7, F8, F9): Multi-Account Tray Companion Workstation
#[test]
fn t4_s04_multi_account_tray_companion_workstation() {
    let sandbox = QolTestSandbox::with_prefix("t4_s04");
    let _harness = sandbox.enter_in_process_harness();

    // 1. CLI --help confirms --tray & isolated HKCU subkey round-trip (zero live HKCU mutation)
    let cli = run_oxidestrap_cli(&sandbox, &["--help"]).expect("cli --help");
    assert!(cli.success && cli.stdout.contains("--tray"));
    assert_eq!(
        WINDOWS_RUN_SUBKEY,
        r"Software\Microsoft\Windows\CurrentVersion\Run"
    );
    assert_eq!(TRAY_STARTUP_VALUE_NAME, "OxideStrapTray");
    let exe_probe = sandbox
        .program_files_dir()
        .join("Oxide Strap")
        .join("OxideStrap.exe");
    assert_eq!(
        RegistryManager::format_tray_startup_command(&exe_probe).expect("format tray startup cmd"),
        format!("\"{}\" --tray", exe_probe.display())
    );
    assert!(RegistryManager::format_tray_startup_command(Path::new("")).is_err());
    let fake_exe = sandbox.oxidestrap_dir().join("NonExistentTray.exe");
    assert!(!RegistryManager::is_registered(&fake_exe));
    assert!(!RegistryManager::is_tray_startup_enabled_in_subkey(
        r"Software\OxideStrapNonExistentProbe\Run"
    ));

    let isolated_subkey = format!(r"Software\OxideStrapTest\qol_t4_s04_{}", std::process::id());
    let _reg_guard = ScopedTrayRegSubkey(isolated_subkey.clone());
    RegistryManager::set_tray_startup_in_subkey(&isolated_subkey, &exe_probe)
        .expect("set isolated tray startup");
    assert!(RegistryManager::is_tray_startup_enabled_in_subkey(
        &isolated_subkey
    ));
    RegistryManager::remove_tray_startup_in_subkey(&isolated_subkey)
        .expect("remove isolated tray startup");
    assert!(!RegistryManager::is_tray_startup_enabled_in_subkey(
        &isolated_subkey
    ));

    // 2. Persist close_to_tray + valid window geometry + startup tab via AppConfig::load()
    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("close_to_tray", json!(true)),
            ("window_x", json!(100.0)),
            ("window_y", json!(60.0)),
            ("window_width", json!(1280.0)),
            ("window_height", json!(800.0)),
        ],
    );
    assert!(
        configure_startup_tab_json(&mut cfg_val, "FastFlags"),
        "AppConfig must support startup_tab or last_active_tab (M2)"
    );
    write_json_file(&Paths::config_file(), &cfg_val).unwrap();
    let loaded_cfg = AppConfig::load();
    let cfg_out = serde_json::to_value(&loaded_cfg).unwrap();
    assert!(
        cfg_out.get("start_tray_with_windows").is_none(),
        "F7 single source of truth is HKCU Run registry, not AppConfig JSON"
    );
    assert_json_fields(
        &cfg_out,
        &[
            ("close_to_tray", json!(true)),
            ("window_x", json!(100.0)),
            ("window_y", json!(60.0)),
            ("window_width", json!(1280.0)),
            ("window_height", json!(800.0)),
        ],
    );
    assert!(
        cfg_out.get("startup_tab") == Some(&json!("FastFlags"))
            || cfg_out.get("last_active_tab") == Some(&json!("FastFlags"))
    );

    assert_eq!(
        MainWindow::sanitize_captured_window_geometry(-32000.0, -32000.0, 1280.0, 800.0),
        None,
        "Minimized window coordinates must be rejected"
    );
    assert_eq!(
        MainWindow::sanitize_captured_window_geometry(100.0, 60.0, 1280.0, 800.0),
        Some((100.0, 60.0, 1280.0, 800.0))
    );
    assert_eq!(
        MainWindow::resolve_restored_window_geometry_in_bounds(
            &loaded_cfg,
            1920.0,
            1080.0,
            &[(0.0, 0.0, 1920.0, 1040.0)]
        ),
        (100.0, 60.0, 1280.0, 800.0)
    );
    let mut offscreen_cfg = loaded_cfg.clone();
    offscreen_cfg.window_x = Some(9500.0);
    offscreen_cfg.window_y = Some(9500.0);
    let (rx, ry, _, _) = MainWindow::resolve_restored_window_geometry_in_bounds(
        &offscreen_cfg,
        1920.0,
        1080.0,
        &[(0.0, 0.0, 1920.0, 1040.0)],
    );
    assert!(rx < 1920.0 && ry < 1080.0, "Off-screen geometry must clamp onto monitor");

    // 3. Multi-instance sessions in active_server.json + headless MainWindow UI checks
    let live_pid = std::process::id();
    let alt_child = BenignChildGuard::spawn_idle();
    let alt_pid = alt_child.pid();
    set_mock_roblox_pids(Some(vec![live_pid, alt_pid]));

    let now = now_unix_secs();
    let multi = json!({
        "pid": live_pid,
        "ip": "128.116.50.1",
        "location": "Ashburn, US",
        "ping_ms": 25,
        "job_id": "job-main-acct",
        "place_id": 1818,
        "status": "InGame",
        "updated_at": now,
        "username": "MainAcct",
        "sessions": {
            live_pid.to_string(): {
                "pid": live_pid, "username": "MainAcct", "user_id": 1, "username_verified": true,
                "server_ip": "128.116.50.1", "server_location": "Ashburn, US",
                "ping_ms": 25, "job_id": "job-main-acct", "place_id": 1818,
                "status": "InGame", "updated_at": now, "log_file": null
            },
            alt_pid.to_string(): {
                "pid": alt_pid, "username": "AltAcct", "user_id": 2, "username_verified": true,
                "server_ip": "128.116.50.2", "server_location": "Chicago, US",
                "ping_ms": 48, "job_id": "job-alt-acct", "place_id": 286090429,
                "status": "InGame", "updated_at": now, "log_file": null
            }
        }
    });
    write_json_file(&Paths::server_state_file(), &multi).unwrap();

    // Headless MainWindow renders configured startup_tab on frame 1, Tray startup checkbox on Ctrl+8,
    // and multi-session controls on Ctrl+1
    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let frame = run_window_frame(&ctx, &mut win, Vec::new(), egui::Modifiers::NONE);
    assert!(extract_egui_texts(&frame).contains("Performance & FastFlags"));

    let tab8 = send_key_frame_sized(
        &ctx,
        &mut win,
        egui::Key::Num8,
        ctrl_modifiers(),
        egui::vec2(1024.0, 1800.0),
    );
    assert!(
        extract_egui_texts(&tab8)
            .contains("Start Tray Companion automatically with Windows (Sign-in)"),
        "Settings & About -> App Settings & Tray must render Tray startup checkbox"
    );

    let tab1 = send_key_frame_sized(
        &ctx,
        &mut win,
        egui::Key::Num1,
        ctrl_modifiers(),
        egui::vec2(1024.0, 1400.0),
    );
    let tab1_txt = extract_egui_texts(&tab1);
    // Dashboard renders pure info-only active server cards with @username labels and ZERO action buttons
    assert!(tab1_txt.contains("@MainAcct"));
    assert!(tab1_txt.contains("@AltAcct"));
    assert!(!tab1_txt.contains("Focus Window"));
    assert!(!tab1_txt.contains("Copy Server Link"));
    assert!(!tab1_txt.contains("Close This Session"));
    assert!(!tab1_txt.contains("Rejoin Last Server"));
    assert!(
        count_dashboard_hud_card_images(&tab1) >= 2,
        "Dashboard must render 2 stacked info-only active server HUD card images"
    );

    let alt_uri = TrayCompanion::format_join_uri(286090429, Some("job-alt-acct"));
    assert_eq!(
        alt_uri,
        "roblox://experiences/start?placeId=286090429&gameInstanceId=job-alt-acct"
    );
    assert!(!focus_window_by_pid(alt_pid));
    assert!(close_session_by_pid(alt_pid));
    assert_eq!(find_roblox_pids(), vec![live_pid]);
    let _ = terminate_process_by_pid(0, 0);

    // 4. TrayCompanion dynamic menu model, profile switch, & Clean Cache
    let mut low = AppConfig::default();
    BuiltInPreset::AfkLowPower.apply_to_config(&mut low);
    ProfileManager::save_profile_in(&sandbox.profiles_dir(), "LowPower", &low).unwrap();
    let mut comp = AppConfig::default();
    BuiltInPreset::CompetitiveFps.apply_to_config(&mut comp);
    ProfileManager::save_profile_in(&sandbox.profiles_dir(), "Competitive", &comp).unwrap();
    assert_eq!(
        ProfileManager::list_profiles_in(&sandbox.profiles_dir()),
        vec!["Competitive".to_string(), "LowPower".to_string()]
    );

    let fav_entry = server_history_entry_json(
        Some(1818),
        Some("job-fav-tray"),
        "128.116.50.1",
        "Ashburn, US",
        Some(25),
        now,
    );
    let mut state_val = default_state_json();
    merge_json_fields(
        &mut state_val,
        &[
            ("server_history", json!([fav_entry])),
            ("favorite_servers", json!(["job:job-fav-tray"])),
        ],
    );
    let fav_state: AppState = serde_json::from_value(state_val).unwrap();
    let menu_model = TrayCompanion::build_dynamic_menu_model(
        &loaded_cfg,
        &fav_state,
        &["Competitive".into(), "LowPower".into()],
    );
    assert!(menu_model
        .profiles
        .iter()
        .any(|p| p.label == "Competitive"));
    assert!(menu_model.profiles.iter().any(|p| p.label == "LowPower"));
    assert_eq!(menu_model.favorites.len(), 1);
    assert_eq!(
        menu_model.favorites[0].uri,
        "roblox://experiences/start?placeId=1818&gameInstanceId=job-fav-tray"
    );

    let apply_msg =
        TrayCompanion::apply_profile_action(&TrayProfileAction::SavedProfile("Competitive".into()))
            .expect("tray apply Competitive");
    assert!(apply_msg.contains("Competitive"));
    assert_eq!(AppConfig::load().active_profile_name.as_deref(), Some("Competitive"));

    fs::write(sandbox.roblox_dir().join("tray_clean.dmp"), vec![0u8; 512]).unwrap();
    let (clean_res, summary) = TrayCompanion::clean_cache_with_summary(Some(&sandbox.roblox_dir()));
    assert!(clean_res.files_deleted >= 1);
    assert!(summary.contains("Freed"));

    let remaining = ActiveServerState::load().expect("main session must survive");
    assert!(remaining.sessions.contains_key(&live_pid));
    assert!(!remaining.sessions.contains_key(&alt_pid));
}

/// S05 (F2, F15, F16, F17): Modder .zip Import, Priority Conflict Resolution & Audio Test
#[test]
fn t4_s05_modder_zip_import_priority_conflict_and_audio_test() {
    let sandbox = QolTestSandbox::with_prefix("t4_s05");
    let _harness = sandbox.enter_in_process_harness();

    let ogg = AssetModManager::SOUND_CLASSIC_OOF;

    // 1. Reject adversarial Zip-Slip pack, import two clean overlapping .zip mod packs via AssetModManager
    let bad_zip = sandbox.root().join("BadPack.zip");
    create_zip_slip_fixture(
        &bad_zip,
        &[("..\\..\\Windows\\evil.txt", b"pwn")],
        &[("content/textures/sky.png", b"sky")],
    )
    .unwrap();
    assert!(
        AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), &bad_zip).is_err(),
        "import_mod_pack_from_zip_in must reject Zip-Slip traversal entries"
    );

    let pack_low = sandbox.root().join("PackLow.zip");
    create_zip_fixture(
        &pack_low,
        &[
            ("PackLow/content/textures/sky.png", b"sky_low_res"),
            ("PackLow/content/sounds/ouch.ogg", ogg),
        ],
    )
    .unwrap();
    let pack_high = sandbox.root().join("PackHigh.zip");
    create_zip_fixture(
        &pack_high,
        &[
            ("PackHigh/content/textures/sky.png", b"sky_high_res"),
            ("PackHigh/content/sounds/ouch.ogg", ogg),
        ],
    )
    .unwrap();

    let imported_low =
        AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), &pack_low)
            .expect("import PackLow zip");
    let imported_high =
        AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), &pack_high)
            .expect("import PackHigh zip");
    assert_eq!(imported_low.file_count, 2);
    assert_eq!(imported_high.file_count, 2);

    // 2. Priority order flip via AssetModManager::move_mod_pack_in + scan_mod_packs_in + apply_mods
    let ver_dir = sandbox.create_fake_player_version("version-s05");
    let sky_dst = ver_dir.join("content").join("textures").join("sky.png");
    fs::create_dir_all(sky_dst.parent().unwrap()).unwrap();
    fs::write(&sky_dst, b"vanilla_sky").unwrap();

    let mut cfg1_val = default_config_json();
    merge_json_fields(
        &mut cfg1_val,
        &[
            ("mod_pack_order", json!(["PackHigh", "PackLow"])),
            ("sound_theme", json!("ClassicOof")),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg1_val).unwrap();
    let mut cfg1 = AppConfig::load();
    AssetModManager::sync_mod_pack_order_in(&sandbox.mod_packs_dir(), &mut cfg1);
    assert_eq!(
        serde_json::to_value(&cfg1).unwrap()["mod_pack_order"],
        json!(["PackHigh", "PackLow"])
    );

    let (packs, conflicts) = AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &cfg1);
    assert_eq!(packs.len(), 2);
    assert_eq!(conflicts.len(), 2);
    let sky_conflict = conflicts
        .iter()
        .find(|c| c.rel_path == "textures/sky.png")
        .expect("sky.png conflict");
    assert_eq!(sky_conflict.winner(), Some("PackHigh"));

    // F15: Real Vorbis audio preview validation + AudioPreviewPlayer state
    let preview_src = resolve_sound_preview_source(&cfg1).expect("resolve ClassicOof preview");
    let (audio_bytes, audio_info) =
        load_and_validate_audio_bytes(&preview_src).expect("decode ClassicOof preview");
    assert!(!audio_bytes.is_empty());
    assert!(audio_info.channels >= 1 && audio_info.sample_rate > 0);

    let custom_ogg_path = sandbox
        .mod_packs_dir()
        .join("PackHigh")
        .join("content")
        .join("sounds")
        .join("ouch.ogg");
    let mut custom_audio_cfg = cfg1.clone();
    custom_audio_cfg.sound_theme = SoundTheme::Custom;
    custom_audio_cfg.custom_sound_path = Some(custom_ogg_path.to_string_lossy().into_owned());
    let custom_src =
        resolve_sound_preview_source(&custom_audio_cfg).expect("resolve custom .ogg preview");
    let (_, custom_info) =
        load_and_validate_audio_bytes(&custom_src).expect("decode custom .ogg preview");
    assert!(custom_info.channels >= 1 && custom_info.sample_rate > 0);
    let player = AudioPreviewPlayer::default();
    assert!(!player.is_playing());

    // Headless MainWindow Ctrl+4 renders Play Test Audio, Import .zip Pack..., Move Up/Down, Conflict Winner
    {
        set_mock_roblox_pids(Some(vec![]));
        let ctx = create_headless_ctx();
        let mut win = MainWindow::new();
        let sz = egui::vec2(1024.0, 2600.0);
        let tab4 = send_key_frame_sized(&ctx, &mut win, egui::Key::Num4, ctrl_modifiers(), sz);
        let tab4_fs = click_text_sized(&ctx, &mut win, &tab4, "Fonts & Sounds", sz);
        assert!(extract_egui_texts(&tab4_fs).contains("Play Test Audio"));
        let tab4_packs = click_text_sized(&ctx, &mut win, &tab4_fs, "Mod Packs", sz);
        let tab4_txt = extract_egui_texts(&tab4_packs);
        assert!(tab4_txt.contains("Import .zip Pack..."));
        assert!(tab4_txt.contains("Move Up"));
        assert!(tab4_txt.contains("Move Down"));
        assert!(tab4_txt.contains("Conflict Winner: PackHigh (overrides PackLow)"));
    }

    FastFlagManager::apply_to_version(&ver_dir, &cfg1).expect("apply flags");
    AssetModManager::apply_mods(&ver_dir, &cfg1).expect("apply mods order 1");
    let deployed_1 = fs::read(&sky_dst).unwrap();
    assert_eq!(deployed_1, b"sky_high_res");
    assert_eq!(
        fs::read(ver_dir.join("content").join("sounds").join("ouch.ogg")).unwrap(),
        AssetModManager::SOUND_CLASSIC_OOF
    );

    let mut cfg2 = cfg1.clone();
    assert!(AssetModManager::move_mod_pack_in(
        &sandbox.mod_packs_dir(),
        &mut cfg2,
        "PackLow",
        -1
    ));
    assert_eq!(cfg2.mod_pack_order, vec!["PackLow", "PackHigh"]);
    let (_, conflicts2) = AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &cfg2);
    assert_eq!(conflicts2[0].winner(), Some("PackLow"));
    AssetModManager::apply_mods(&ver_dir, &cfg2).expect("apply mods order 2");
    let deployed_2 = fs::read(&sky_dst).unwrap();
    assert_eq!(deployed_2, b"sky_low_res");
    assert_ne!(deployed_1, deployed_2);

    // 3. F2 Safe Mode strips deployed flags and mods cleanly while preserving PackHigh/PackLow and config.json
    FastFlagManager::clear_version_flags_for_safe_mode(&ver_dir, false, &cfg2)
        .expect("safe mode clear flags");
    AssetModManager::strip_mods_for_safe_mode(&ver_dir).expect("safe mode strip mods");
    assert!(!ver_dir.join("ClientSettings").join("ClientAppSettings.json").exists());
    assert_eq!(fs::read(&sky_dst).unwrap(), b"vanilla_sky");
    assert_eq!(
        fs::read(ver_dir.join("content").join("sounds").join("ouch.ogg")).unwrap(),
        AssetModManager::SOUND_DEFAULT_PUFF
    );
    assert!(sandbox
        .mod_packs_dir()
        .join("PackHigh")
        .join("content")
        .join("textures")
        .join("sky.png")
        .is_file());
    assert_eq!(AppConfig::load().sound_theme, SoundTheme::ClassicOof);

    let help = run_oxidestrap_cli(&sandbox, &["--help"]).expect("cli --help");
    assert!(help.success && help.stdout.contains("--safe-mode"));
}

/// S06 (F1, F9, F10, F11, F12): Ultrawide High-DPI Workspace & Keyboard-Only Navigation
#[test]
fn t4_s06_ultrawide_high_dpi_workspace_and_keyboard_navigation() {
    let sandbox = QolTestSandbox::with_prefix("t4_s06");
    let _harness = sandbox.enter_in_process_harness();

    let mut ultrawide_prof = AppConfig::default();
    ultrawide_prof.target_fps = 165;
    ProfileManager::save_profile_in(&sandbox.profiles_dir(), "Ultrawide", &ultrawide_prof)
        .expect("save Ultrawide profile");

    // 1. Capture baseline spacing/scale at (1.0, false)
    let mut base_val = default_config_json();
    merge_json_fields(
        &mut base_val,
        &[("ui_scale", json!(1.0)), ("compact_density", json!(false))],
    );
    write_json_file(&Paths::config_file(), &base_val).unwrap();
    set_mock_roblox_pids(Some(vec![]));
    let ctx_base = create_headless_ctx();
    let mut win_base = MainWindow::new();
    let _ = run_window_frames(&ctx_base, &mut win_base, 2);
    let base_spacing = ctx_base.style().spacing.clone();
    let base_zoom = ctx_base.zoom_factor();
    let base_ppp = ctx_base.pixels_per_point();

    // 2. Write 125% scale + compact density + ultrawide geometry + FastFlags startup tab + PlaceId rule
    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("ui_scale", json!(1.25)),
            ("compact_density", json!(true)),
            ("window_x", json!(320.0)),
            ("window_y", json!(90.0)),
            ("window_width", json!(1920.0)),
            ("window_height", json!(1080.0)),
            ("place_profile_rules", json!({"4483381587": "Ultrawide"})),
        ],
    );
    assert!(
        configure_startup_tab_json(&mut cfg_val, "FastFlags"),
        "AppConfig must support startup_tab or last_active_tab (M2)"
    );
    write_json_file(&Paths::config_file(), &cfg_val).unwrap();

    let loaded = AppConfig::load();
    let out = serde_json::to_value(&loaded).unwrap();
    assert_json_fields(
        &out,
        &[
            ("ui_scale", json!(1.25)),
            ("compact_density", json!(true)),
            ("window_x", json!(320.0)),
            ("window_y", json!(90.0)),
            ("window_width", json!(1920.0)),
            ("window_height", json!(1080.0)),
            ("place_profile_rules", json!({"4483381587": "Ultrawide"})),
        ],
    );
    assert!(
        out.get("startup_tab") == Some(&json!("FastFlags"))
            || out.get("last_active_tab") == Some(&json!("FastFlags"))
    );

    assert_eq!(
        ProfileManager::resolve_place_profile(&loaded, Some(4483381587), false, false).as_deref(),
        Some("Ultrawide")
    );
    assert_eq!(
        MainWindow::sanitize_captured_window_geometry(320.0, 90.0, 1920.0, 1080.0),
        Some((320.0, 90.0, 1920.0, 1080.0))
    );
    assert_eq!(
        MainWindow::resolve_restored_window_geometry_in_bounds(
            &loaded,
            2560.0,
            1440.0,
            &[(0.0, 0.0, 2560.0, 1400.0)]
        ),
        (320.0, 90.0, 1920.0, 1080.0)
    );

    // 3. Scaled MainWindow verifies frame-2 startup tab, compact density, UI scale, Ctrl+1..8, and Ctrl+F
    set_mock_roblox_pids(Some(vec![]));
    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let frame2 = run_window_frames(&ctx, &mut win, 2);
    assert!(extract_egui_texts(&frame2).contains("Performance & FastFlags"));

    let scaled_spacing = ctx.style().spacing.clone();
    let scaled_zoom = ctx.zoom_factor();
    let scaled_ppp = ctx.pixels_per_point();
    assert!(scaled_spacing.item_spacing.y < base_spacing.item_spacing.y);
    assert!((base_zoom - 1.0).abs() < 1e-4, "expected base zoom 1.0, got {}", base_zoom);
    assert!((scaled_zoom - 1.25).abs() < 1e-4, "expected scaled zoom 1.25, got {}", scaled_zoom);
    assert!(scaled_zoom > base_zoom);
    assert!(scaled_ppp > base_ppp);

    let tab_checks = [
        (egui::Key::Num1, "System & Launch Overview"),
        (egui::Key::Num3, "Console & Crashes"),
        (egui::Key::Num4, "Mods & Assets"),
        (egui::Key::Num5, "Active Theme:"),
        (egui::Key::Num6, "Social & Profiles"),
        (egui::Key::Num7, "Setup & Maintenance"),
        (egui::Key::Num8, "Settings & About"),
        (egui::Key::Num2, "Performance & FastFlags"),
    ];
    for (key, heading) in tab_checks {
        let out_frame = send_key_frame(&ctx, &mut win, key, ctrl_modifiers());
        let txt = extract_egui_texts(&out_frame);
        assert!(txt.contains(heading), "Ctrl+{:?} must render '{}'", key, heading);
        if key == egui::Key::Num8 {
            for scale in ["90%", "100%", "115%", "125%"] {
                assert!(txt.contains(scale));
            }
            assert!(txt.to_ascii_lowercase().contains("compact"));
        }
    }

    // Currently on tab 2 (Performance & FastFlags); switch to FastFlags Editor & Sync, Ctrl+F focuses unified search
    let tall = egui::vec2(1024.0, 2600.0);
    let tab2_frame = run_window_frame_sized(&ctx, &mut win, Vec::new(), egui::Modifiers::NONE, tall);
    let _tab2_ed = click_text_sized(&ctx, &mut win, &tab2_frame, "FastFlags Editor & Sync", tall);
    let _ = send_key_frame_sized(&ctx, &mut win, egui::Key::F, ctrl_modifiers(), tall);
    assert!(ctx.memory(|m| m.focused()).is_some());
    let search_out = run_window_frame_sized(
        &ctx,
        &mut win,
        vec![egui::Event::Text("wireframe".to_string())],
        egui::Modifiers::NONE,
        tall,
    );
    let search_txt = extract_egui_texts(&search_out);
    assert!(search_txt.contains("Unified FastFlags Search:"));
    assert!(search_txt.contains("Wireframe Rendering"));
    assert!(search_txt.contains("Matches:"));

    for tab_query in [
        "dashboard",
        "fastflags",
        "console",
        "mods",
        "themes",
        "integrations",
        "installation",
        "about",
    ] {
        assert!(!filter_palette_indices(tab_query).is_empty());
    }
    let dpi_flags = FlagCatalog::search("dpi");
    assert!(dpi_flags.iter().any(|f| f.name == "DFFlagDisableDPIScale"));
}

/// S07 (F4, F15, F16, F17): Custom Death Sound & Cursor Asset Pack Backup Round-Trip
#[test]
fn t4_s07_custom_death_sound_and_cursor_asset_pack_backup_round_trip() {
    let sandbox_a = QolTestSandbox::with_prefix("t4_s07_a");
    let sandbox_b = QolTestSandbox::with_prefix("t4_s07_b");
    let backup_zip = sandbox_a.root().join("assets_backup.zip");
    let ogg_bytes = AssetModManager::SOUND_CLASSIC_OOF;
    let ext_dir = sandbox_a.root().join("external_assets");

    {
        let _harness_a = sandbox_a.enter_in_process_harness();
        fs::create_dir_all(&ext_dir).unwrap();
        let ext_ogg = ext_dir.join("custom_death.ogg");
        fs::write(&ext_ogg, ogg_bytes).unwrap();
        let ext_png = ext_dir.join("custom_cursor.png");
        create_test_png(&ext_png, 64, 64).expect("create custom_cursor.png");
        let png_bytes = fs::read(&ext_png).unwrap();

        let pack_a_zip = sandbox_a.root().join("CursorAudioPack.zip");
        create_zip_fixture(
            &pack_a_zip,
            &[
                ("CursorAudioPack/content/sounds/ouch.ogg", ogg_bytes),
                ("CursorAudioPack/content/textures/crosshair.png", b"PACK_A_CROSSHAIR"),
                (
                    "CursorAudioPack/content/textures/Cursors/KeyboardMouse/ArrowCursor.png",
                    &png_bytes,
                ),
            ],
        )
        .unwrap();
        let pack_b_zip = sandbox_a.root().join("BaseAudioPack.zip");
        create_zip_fixture(
            &pack_b_zip,
            &[
                ("BaseAudioPack/content/sounds/ouch.ogg", ogg_bytes),
                ("BaseAudioPack/content/textures/crosshair.png", b"PACK_B_CROSSHAIR"),
            ],
        )
        .unwrap();

        AssetModManager::import_mod_pack_from_zip_in(&sandbox_a.mod_packs_dir(), &pack_a_zip)
            .expect("import CursorAudioPack");
        AssetModManager::import_mod_pack_from_zip_in(&sandbox_a.mod_packs_dir(), &pack_b_zip)
            .expect("import BaseAudioPack");

        let mut cfg_val = default_config_json();
        merge_json_fields(
            &mut cfg_val,
            &[
                ("sound_theme", json!("Custom")),
                ("custom_sound_path", json!(ext_ogg.to_string_lossy())),
                ("cursor_theme", json!("Custom")),
                ("custom_cursor_path", json!(ext_png.to_string_lossy())),
                ("mod_pack_order", json!(["CursorAudioPack", "BaseAudioPack"])),
            ],
        );
        write_json_file(&Paths::config_file(), &cfg_val).unwrap();
        let cfg_a = AppConfig::load();
        assert_eq!(
            serde_json::to_value(&cfg_a).unwrap()["mod_pack_order"],
            json!(["CursorAudioPack", "BaseAudioPack"])
        );

        let (w, h, rgba, label) =
            AssetModManager::load_cursor_preview_rgba(&cfg_a).expect("load custom cursor preview");
        assert_eq!((w, h), (64, 64));
        assert_eq!(rgba.len(), 64 * 64 * 4);
        assert!(label.contains("custom_cursor.png"));
        let src_a = resolve_sound_preview_source(&cfg_a).expect("resolve custom sound preview");
        let (_, info_a) =
            load_and_validate_audio_bytes(&src_a).expect("decode custom sound preview");
        assert!(info_a.channels >= 1 && info_a.sample_rate > 0);

        // F16 conflict scan + move_mod_pack_in flip check
        let (packs, conflicts) =
            AssetModManager::scan_mod_packs_in(&sandbox_a.mod_packs_dir(), &cfg_a);
        assert_eq!(packs.len(), 2);
        assert!(conflicts.iter().any(|c| c.rel_path == "sounds/ouch.ogg"));
        let crosshair_c = conflicts
            .iter()
            .find(|c| c.rel_path == "textures/crosshair.png")
            .expect("crosshair conflict");
        assert_eq!(crosshair_c.winner(), Some("CursorAudioPack"));

        let ver_a = sandbox_a.create_fake_player_version("version-s07-a");
        AssetModManager::apply_mods(&ver_a, &cfg_a).expect("apply order 1");
        let deployed_1 = fs::read(ver_a.join("content").join("textures").join("crosshair.png")).unwrap();

        let mut cfg_a2 = cfg_a.clone();
        assert!(AssetModManager::move_mod_pack_in(
            &sandbox_a.mod_packs_dir(),
            &mut cfg_a2,
            "BaseAudioPack",
            -1
        ));
        cfg_a2.save().expect("save flipped mod_pack_order");
        AssetModManager::apply_mods(&ver_a, &cfg_a2).expect("apply order 2");
        let deployed_2 = fs::read(ver_a.join("content").join("textures").join("crosshair.png")).unwrap();
        assert_ne!(deployed_1, deployed_2);

        // Export portable backup via BackupManager including external custom assets, then delete ext_dir
        let sum = BackupManager::export_full_backup_in(
            &BackupPaths::from_live_paths(),
            &cfg_a2,
            &AppState::default(),
            &backup_zip,
        )
        .expect("BackupManager export assets backup");
        assert!(sum.custom_assets_count >= 2);
        assert!(sum.mod_files_count >= 1);
        fs::remove_dir_all(&ext_dir).unwrap();
    }

    // Restore via BackupManager in Sandbox B & verify BackupManager remapped custom asset paths
    {
        let _harness_b = sandbox_b.enter_in_process_harness();
        let (restored_cfg, _restored_state, import_sum) = BackupManager::import_full_backup_in(
            &BackupPaths::from_live_paths(),
            &AppConfig::default(),
            &backup_zip,
        )
        .expect("BackupManager import assets backup");
        assert!(import_sum.custom_assets_count >= 2);
        assert!(import_sum.mod_files_count >= 1);

        let remapped_sound = restored_cfg
            .custom_sound_path
            .as_deref()
            .map(PathBuf::from)
            .expect("BackupManager must populate remapped custom_sound_path");
        let remapped_cursor = restored_cfg
            .custom_cursor_path
            .as_deref()
            .map(PathBuf::from)
            .expect("BackupManager must populate remapped custom_cursor_path");
        assert!(
            remapped_sound.starts_with(sandbox_b.oxidestrap_dir()) && remapped_sound.is_file(),
            "remapped_sound must live inside Sandbox B: {:?}",
            remapped_sound
        );
        assert!(
            remapped_cursor.starts_with(sandbox_b.oxidestrap_dir()) && remapped_cursor.is_file(),
            "remapped_cursor must live inside Sandbox B: {:?}",
            remapped_cursor
        );
        assert!(!remapped_sound.starts_with(&ext_dir));
        assert!(!remapped_cursor.starts_with(&ext_dir));

        let cfg_b = AppConfig::load();
        let (rw, rh, _, _) = AssetModManager::load_cursor_preview_rgba(&cfg_b)
            .expect("load remapped cursor preview in Sandbox B");
        assert_eq!((rw, rh), (64, 64));
        let src_b =
            resolve_sound_preview_source(&cfg_b).expect("resolve remapped sound in Sandbox B");
        let (_, info_b) =
            load_and_validate_audio_bytes(&src_b).expect("decode remapped sound in Sandbox B");
        assert!(info_b.channels >= 1 && info_b.sample_rate > 0);

        let ver_b = sandbox_b.create_fake_player_version("version-s07-b");
        AssetModManager::apply_sound_theme(&ver_b, &cfg_b).expect("apply remapped sound");
        assert_eq!(
            fs::read(ver_b.join("content").join("sounds").join("ouch.ogg")).unwrap(),
            ogg_bytes
        );

        set_mock_roblox_pids(Some(vec![]));
        let ctx = create_headless_ctx();
        let mut win = MainWindow::new();
        let sz = egui::vec2(1024.0, 2600.0);
        let tab4 = send_key_frame_sized(&ctx, &mut win, egui::Key::Num4, ctrl_modifiers(), sz);
        let tab4_fs = click_text_sized(&ctx, &mut win, &tab4, "Fonts & Sounds", sz);
        assert!(extract_egui_texts(&tab4_fs).contains("Play Test Audio"));
        let tab4_packs = click_text_sized(&ctx, &mut win, &tab4_fs, "Mod Packs", sz);
        assert!(extract_egui_texts(&tab4_packs).contains("Import .zip Pack..."));
    }
}

/// S08 (F6, F8, F11, F18, F19, F20, F21): Server Hopper Multi-Session Analytics, Export & High-Ping HUD
#[test]
fn t4_s08_server_hopper_multi_session_analytics_export_and_high_ping_hud() {
    let sandbox = QolTestSandbox::with_prefix("t4_s08");
    let _harness = sandbox.enter_in_process_harness();

    // 1. F19: Record 32 distinct servers + 3 rejoins on server 0 ([68, 21, 44]) via real AppState API
    for i in 0..32u32 {
        AppState::record_server_history_with_user(
            &format!("128.116.40.{}", i + 1),
            "Frankfurt, DE",
            Some(25 + i * 8),
            Some(1818 + i as u64),
            Some(format!("job-hop-{:02}", i)),
            Some("Hopper".to_string()),
        );
    }
    for ping in [68u32, 21, 44] {
        AppState::record_server_history_with_user(
            "128.116.40.1",
            "Frankfurt, DE",
            Some(ping),
            Some(1818),
            Some("job-hop-00".to_string()),
            Some("Hopper".to_string()),
        );
    }

    let mut state = AppState::load_raw();
    assert_eq!(
        state.server_history.len(),
        32,
        "AppState must retain all 32 entries (>25)"
    );
    let state_json = serde_json::to_value(&state).unwrap();
    let hop0 = state_json["server_history"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["job_id"] == json!("job-hop-00"))
        .expect("job-hop-00 present");
    assert_eq!(hop0.get("visit_count"), Some(&json!(4)));
    assert_eq!(hop0.get("best_ping_ms"), Some(&json!(21)));

    // Star a realistic mix: 2 low-ping servers (<= 100 ms) and 2 high-ping servers (> 100 ms)
    let low_ping_favs: Vec<ServerHistoryEntry> = state
        .server_history
        .iter()
        .filter(|e| e.ping_ms.map_or(false, |p| p <= 100))
        .take(2)
        .cloned()
        .collect();
    let high_ping_favs: Vec<ServerHistoryEntry> = state
        .server_history
        .iter()
        .filter(|e| e.ping_ms.map_or(false, |p| p > 100))
        .take(2)
        .cloned()
        .collect();
    assert_eq!(low_ping_favs.len(), 2);
    assert_eq!(high_ping_favs.len(), 2);

    for (i, entry) in low_ping_favs
        .iter()
        .chain(high_ping_favs.iter())
        .enumerate()
    {
        state.toggle_server_favorite(entry);
        state.set_server_note(entry, &format!("Fav #{}", i));
    }
    state.save().expect("save favorites and notes");

    let reloaded = AppState::load_raw();
    let all_sorted = sort_and_filter_server_history(
        &reloaded.server_history,
        &reloaded,
        "",
        ServerHistorySort::LowestPing,
        false,
    );
    assert_eq!(all_sorted.len(), 32);

    let fav_under_100: Vec<&ServerHistoryEntry> = sort_and_filter_server_history_with_filters(
        &reloaded.server_history,
        &reloaded,
        "",
        ServerHistorySort::LowestPing,
        false,
        true,
        Some(100),
    );
    assert_eq!(
        fav_under_100.len(),
        2,
        "Favorites-Only + Max-Ping <= 100 ms must keep the 2 low-ping favorites and exclude high-ping favorites and low-ping non-favorites"
    );
    assert!(fav_under_100
        .iter()
        .all(|e| reloaded.is_server_favorite(e) && e.ping_ms.unwrap_or(u32::MAX) <= 100));
    assert!(fav_under_100[0].ping_ms <= fav_under_100[1].ping_ms);

    let fav_under_100_keys: BTreeSet<String> =
        fav_under_100.iter().map(|e| e.entry_key()).collect();
    for hp in &high_ping_favs {
        assert!(reloaded.is_server_favorite(hp));
        assert!(!fav_under_100_keys.contains(&hp.entry_key()));
    }
    let low_ping_non_favs: Vec<&ServerHistoryEntry> = reloaded
        .server_history
        .iter()
        .filter(|e| !reloaded.is_server_favorite(e) && e.ping_ms.map_or(false, |p| p <= 100))
        .collect();
    assert!(low_ping_non_favs.len() >= 8);
    for lpnf in low_ping_non_favs {
        assert!(!fav_under_100_keys.contains(&lpnf.entry_key()));
    }

    // 2. F20: Links + RFC 4180 CSV & JSON exports via server_history_panel APIs
    let first = fav_under_100[0];
    let first_pid = first.place_id.unwrap();
    let deep = TrayCompanion::format_join_uri(first_pid, first.job_id.as_deref());
    let web = format_roblox_web_url(first_pid);
    let pair = format_place_job_pair(first_pid, first.job_id.as_deref());
    assert_eq!(web, format!("https://www.roblox.com/games/{}", first_pid));
    assert_eq!(LaunchParams::parse_quick_join_input(&pair, None).unwrap(), deep);
    assert_eq!(
        escape_csv_field("Alpha, \"Beta\"\nLine2"),
        "\"Alpha, \"\"Beta\"\"\nLine2\""
    );

    let csv_favs = export_server_history_csv(&reloaded, true, false);
    assert!(csv_favs.contains("\r\n"));
    assert!(csv_favs.starts_with("game_name,place_id,"));
    assert_eq!(csv_favs.lines().count(), 5);

    let json_masked_str = export_server_history_json(&reloaded, true, true)
        .expect("export_server_history_json must succeed");
    let json_masked: Value = serde_json::from_str(&json_masked_str).unwrap();
    assert_eq!(json_masked["total_exported"], json!(4));
    assert_eq!(json_masked["privacy_masked"], json!(true));
    assert_eq!(
        json_masked["entries"][0]["server_ip"],
        json!("[Hidden by Privacy Mode]")
    );

    let export_path = sandbox.root().join("favorites_export.json");
    let exported_count =
        export_server_history_to_file(&export_path, &reloaded, true, false, false)
            .expect("export_server_history_to_file JSON");
    assert_eq!(exported_count, 4);
    assert_eq!(
        read_json_file(&export_path).unwrap()["entries"]
            .as_array()
            .unwrap()
            .len(),
        4
    );

    // 3. F8: 2 live multi-instance sessions via BenignChildGuard + ActiveServerState
    let child = BenignChildGuard::spawn_idle();
    let pid_self = std::process::id();
    let pid_child = child.pid();
    let now = now_unix_secs();
    let multi = json!({
        "pid": pid_self,
        "ip": "128.116.40.99",
        "location": "Sydney, AU",
        "ping_ms": 260,
        "job_id": "job-hop-lag",
        "place_id": 1818,
        "status": "InGame",
        "updated_at": now,
        "sessions": {
            pid_self.to_string(): {
                "pid": pid_self, "server_ip": "128.116.40.99", "server_location": "Sydney, AU",
                "ping_ms": 260, "job_id": "job-hop-lag", "place_id": 1818,
                "status": "InGame", "updated_at": now
            },
            pid_child.to_string(): {
                "pid": pid_child, "server_ip": "128.116.40.50", "server_location": "Tokyo, JP",
                "ping_ms": 88, "job_id": "job-hop-alt", "place_id": 286090429u64,
                "status": "InGame", "updated_at": now
            }
        }
    });
    write_json_file(&Paths::server_state_file(), &multi).unwrap();
    set_mock_roblox_pids(Some(vec![pid_self, pid_child]));
    {
        let ctx = create_headless_ctx();
        let mut win = MainWindow::new();
        let tab1 = send_key_frame_sized(
            &ctx,
            &mut win,
            egui::Key::Num1,
            ctrl_modifiers(),
            egui::vec2(1024.0, 1400.0),
        );
        let tab1_txt = extract_egui_texts(&tab1);
        // Dashboard renders pure info-only active server cards with ZERO session buttons
        assert!(!tab1_txt.contains("Focus Window"));
        assert!(!tab1_txt.contains("Copy Server Link"));
        assert!(!tab1_txt.contains("Close This Session"));
        assert!(!tab1_txt.contains("Rejoin Last Server"));
        assert!(!tab1_txt.contains("Not connected (Roblox not running)"));
        assert!(
            count_dashboard_hud_card_images(&tab1) >= 2,
            "Dashboard must render 2 stacked info-only active server HUD card images"
        );
    }
    let active_sessions = ActiveServerState::get_active_sessions();
    assert_eq!(active_sessions.len(), 2);
    assert_eq!(
        TrayCompanion::format_join_uri(286090429, Some("job-hop-alt")),
        "roblox://experiences/start?placeId=286090429&gameInstanceId=job-hop-alt"
    );
    assert!(close_session_by_pid(pid_child));
    assert_eq!(ActiveServerState::get_active_sessions().len(), 1);
    drop(child);

    // 4. F21 & F11: high_ping_alert_threshold_ms persisted in AppConfig + HUD re-show, overlay render & headless MainWindow UI
    let mut cfg_val = default_config_json();
    merge_json_fields(&mut cfg_val, &[("high_ping_alert_threshold_ms", json!(120))]);
    write_json_file(&Paths::config_file(), &cfg_val).unwrap();
    let cfg = AppConfig::load();
    let threshold = serde_json::to_value(&cfg).unwrap()["high_ping_alert_threshold_ms"]
        .as_u64()
        .expect("high_ping_alert_threshold_ms must persist") as u32;
    assert_eq!(threshold, 120);

    let loaded_active = ActiveServerState::load().expect("active server loaded");
    assert!(loaded_active.ping_ms.unwrap() > threshold);
    assert!(is_high_ping_alert(
        loaded_active.ping_ms,
        cfg.high_ping_alert_threshold_ms
    ));
    assert!(!is_high_ping_alert(
        Some(88),
        cfg.high_ping_alert_threshold_ms
    ));
    assert!(!is_high_ping_alert(Some(500), 0));

    assert_ne!(
        TrayCompanion::CMD_SHOW_SERVER_HUD,
        TrayCompanion::CMD_CLEAN_CACHE
    );
    let (hud_title, hud_msg) =
        TrayCompanion::latest_hud_reshow_payload(&cfg).expect("tray HUD reshow payload");
    assert_eq!(
        ActiveServerState::load_hud_reshow_payload(&cfg).as_ref(),
        Some(&(hud_title.clone(), hud_msg.clone()))
    );
    assert!(hud_msg.contains("Sydney, AU") && hud_msg.contains("260 ms"));

    let banner = ParsedOverlayBanner::parse(&hud_title, &hud_msg);
    assert_eq!(banner.ping_ms, Some(260));
    let mut hud = OverlayLifecycle::new(cfg.overlay_duration_secs);
    assert!(hud.step(0.1, false).is_some());

    let alert_img = render_banner_to_rgba_image_with_options(
        &hud_title,
        &hud_msg,
        1.0,
        0.75,
        OverlayOptions {
            high_ping_alert_threshold_ms: 120,
            ..Default::default()
        },
    );
    let normal_img = render_banner_to_rgba_image_with_options(
        &hud_title,
        &hud_msg,
        1.0,
        0.75,
        OverlayOptions {
            high_ping_alert_threshold_ms: 0,
            ..Default::default()
        },
    );
    assert_ne!(
        alert_img.as_raw(),
        normal_img.as_raw(),
        "High-ping alert threshold must change rendered HUD banner pixels"
    );
    assert!(!filter_palette_indices("clean").is_empty());
    assert!(!filter_palette_indices("hud").is_empty());

    // Keep pid_self mocked so MainWindow::new() preserves active_server.json for Ctrl+Shift+H
    {
        let ctx = create_headless_ctx();
        let mut win = MainWindow::new();
        let tab1 = send_key_frame_sized(
            &ctx,
            &mut win,
            egui::Key::Num1,
            ctrl_modifiers(),
            egui::vec2(1024.0, 2600.0),
        );
        let tab1_txt = extract_egui_texts(&tab1);
        assert!(tab1_txt.contains("Recent Game Servers (32)"));
        assert!(tab1_txt.contains("Show All (32)"));
        assert!(tab1_txt.contains("Page 1 / 2"));
        assert!(tab1_txt.contains("Favorites Only"));
        assert!(tab1_txt.contains("Max Ping (ms):"));
        assert!(tab1_txt.contains("Export CSV..."));
        assert!(tab1_txt.contains("Export JSON..."));
        assert!(tab1_txt.contains("Copy Link"));
        assert!(tab1_txt.contains("Copy Web URL"));
        assert!(tab1_txt.contains("Copy placeId:jobId"));
        assert!(tab1_txt.contains("HIGH PING"));

        let _ = send_key_frame_sized(
            &ctx,
            &mut win,
            egui::Key::F,
            ctrl_modifiers(),
            egui::vec2(1024.0, 2600.0),
        );
        let tab1_1818 = run_window_frame_sized(
            &ctx,
            &mut win,
            vec![egui::Event::Text("1818".to_string())],
            egui::Modifiers::NONE,
            egui::vec2(1024.0, 2600.0),
        );
        let tab1_1818_txt = extract_egui_texts(&tab1_1818);
        assert!(tab1_1818_txt.contains("Visits: 4"));
        assert!(tab1_1818_txt.contains("Best: 21 ms"));

        let sz = egui::vec2(1024.0, 2200.0);
        let tab6 = send_key_frame_sized(&ctx, &mut win, egui::Key::Num6, ctrl_modifiers(), sz);
        let hud_tab = click_text_sized(&ctx, &mut win, &tab6, "Server HUD & Alerts", sz);
        let tab6_txt = extract_egui_texts(&hud_tab);
        assert!(tab6_txt.contains("Turn Red for High Ping Above:"));
        assert!(tab6_txt.contains("Show Active Server Now (Ctrl+Shift+H)"));

        let _ = send_key_frame(&ctx, &mut win, egui::Key::K, ctrl_modifiers());
        let _ = run_window_frame(
            &ctx,
            &mut win,
            vec![egui::Event::Text("hud".to_string())],
            egui::Modifiers::NONE,
        );
        let palette_hud = run_window_frame(&ctx, &mut win, Vec::new(), egui::Modifiers::NONE);
        assert!(extract_egui_texts(&palette_hud)
            .contains("HUD: Show Active Server HUD Overlay (Ctrl+Shift+H)"));
        let _ = send_key_frame(&ctx, &mut win, egui::Key::Escape, egui::Modifiers::NONE);

        let hud_reshow =
            send_key_frame(&ctx, &mut win, egui::Key::H, ctrl_shift_modifiers());
        assert!(extract_egui_texts(&hud_reshow)
            .contains("Displayed Active Server HUD overlay (--notify-overlay)."));
    }

    // 5. F6 & F18: TrayCompanion favorite menu + selective config-driven Clean Cache summary
    let tray_model = TrayCompanion::build_dynamic_menu_model(&cfg, &reloaded, &[]);
    assert_eq!(tray_model.favorites.len(), 4);

    let hop_cache = sandbox.roblox_dir().join("http").join("hop.cache");
    fs::create_dir_all(hop_cache.parent().unwrap()).unwrap();
    fs::write(&hop_cache, vec![1; 1024]).unwrap();

    let mut no_http_cfg = cfg.clone();
    no_http_cfg.clean_http_cache = false;
    let (skip_res, _) = TrayCompanion::clean_cache_with_config_and_summary(
        Some(&sandbox.roblox_dir()),
        &no_http_cfg,
    );
    assert_eq!(skip_res.files_deleted, 0);
    assert!(hop_cache.is_file());

    let (tray_clean_res, tray_clean_summary) =
        TrayCompanion::clean_cache_with_config_and_summary(Some(&sandbox.roblox_dir()), &cfg);
    assert!(tray_clean_res.files_deleted >= 1);
    assert!(tray_clean_summary.contains("Freed"));
    assert!(!hop_cache.exists());
}

/// S09 (F18, F22, F23): Luau Developer Debugging Session with Log Channel & Exclude Filters
#[test]
fn t4_s09_luau_dev_debugging_session_channel_and_exclude_filters() {
    let sandbox = QolTestSandbox::with_prefix("t4_s09");
    let _harness = sandbox.enter_in_process_harness();

    let lines = vec![
        format_roblox_log_line(
            "2026-12-02T02:00:00.000Z",
            1.0,
            "3c",
            "Info",
            "FLog::Studio",
            "StudioGameStateType_PlayClient",
        ),
        format_roblox_log_line(
            "2026-12-02T02:00:01.000Z",
            2.0,
            "3c",
            "Warning",
            "FLog::Http",
            "Noisy HTTP warning",
        ),
        format_roblox_log_line(
            "2026-12-02T02:00:02.000Z",
            3.0,
            "3c",
            "Warning",
            "FLog::Network",
            "Replication packet delayed",
        ),
        format_roblox_log_line(
            "2026-12-02T02:00:03.000Z",
            4.0,
            "3c",
            "Error",
            "FLog::Output",
            "ReplicatedStorage.Combat:42: attempt to index nil",
        ),
    ];

    let studio_log = write_roblox_log_file(
        &sandbox.roblox_logs_dir(),
        "0.650.0_20261202T020000Z_Studio_77_last.log",
        &lines,
    )
    .expect("write studio log");
    assert_eq!(classify_log_file(&studio_log), LogSourceType::Studio);
    assert_eq!(
        find_latest_roblox_log_with_filter(&sandbox.roblox_logs_dir(), LogTargetFilter::StudioOnly)
            .as_ref(),
        Some(&studio_log)
    );

    let mirror = LogMirror::with_capacity(64);
    let mut in_game = false;
    for l in &lines {
        if let Some(entry) = process_log_stream_line(l, &mut in_game) {
            mirror.push_entry(entry);
        }
    }

    assert_eq!(mirror.filter_entries("", Some(LogLevel::Error), None).len(), 1);
    assert_eq!(mirror.filter_entries("", Some(LogLevel::Warning), None).len(), 2);

    let non_http = mirror.filter_entries("-FLog::Http", None, None);
    assert_eq!(non_http.len(), 3);
    assert!(non_http.iter().all(|e| e.channel != "[FLog::Http]"));

    let output_errors =
        mirror.filter_entries_with_options("Combat", Some(LogLevel::Error), Some("[Output]"), false, true);
    assert_eq!(output_errors.len(), 1);

    assert_eq!(mirror.error_and_warning_counts(), (1, 2));
    let active_channels = mirror.active_channels();
    for expected in [
        "[FLog::Studio]",
        "[FLog::Http]",
        "[FLog::Network]",
        "[FLog::Output]",
    ] {
        assert!(
            active_channels.iter().any(|(ch, count)| ch == expected && *count == 1),
            "active_channels missing {}: {:?}",
            expected,
            active_channels
        );
    }
    let distinct = mirror.distinct_channels();
    assert!(distinct.contains(&"[FLog::Output]".to_string()));
    assert!(distinct.contains(&"[FLog::Http]".to_string()));

    let adv_non_http = mirror
        .filter_entries_advanced("-FLog::Http", &LogSearchOptions::default())
        .expect("-FLog::Http filter");
    assert_eq!(adv_non_http.len(), 3);
    assert_eq!(
        mirror
            .filter_entries_advanced(
                "combat",
                &LogSearchOptions {
                    case_sensitive: true,
                    ..Default::default()
                },
            )
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        mirror
            .filter_entries_advanced(
                "Combat",
                &LogSearchOptions {
                    case_sensitive: true,
                    ..Default::default()
                },
            )
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        mirror
            .filter_entries_advanced(
                r"^ReplicatedStorage\.Combat:\d+",
                &LogSearchOptions {
                    case_sensitive: true,
                    use_regex: true,
                    ..Default::default()
                },
            )
            .unwrap()
            .len(),
        1
    );
    assert!(
        mirror
            .filter_entries_advanced(
                "[unclosed",
                &LogSearchOptions {
                    use_regex: true,
                    ..Default::default()
                },
            )
            .is_err(),
        "Invalid regex must return Err"
    );

    let all = mirror.get_entries();
    let channels: BTreeSet<String> = all.iter().map(|e| e.channel.clone()).collect();
    assert!(channels.contains("[FLog::Http]"));
    assert!(channels.contains("[FLog::Output]"));
    let err_indices: Vec<usize> = all
        .iter()
        .enumerate()
        .filter(|(_, e)| e.level == LogLevel::Error)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(err_indices, vec![3]);

    // Headless MainWindow renders tab badge [1E 2W] + Dev Console Prev/Next Error, Case/Regex, & channel pills
    {
        set_mock_roblox_pids(Some(vec![]));
        let ctx = create_headless_ctx();
        let mut win = MainWindow::new();
        for entry in mirror.get_entries() {
            win.log_mirror().push_entry(entry);
        }
        let dash = run_window_frame(&ctx, &mut win, Vec::new(), egui::Modifiers::NONE);
        assert!(extract_egui_texts(&dash).contains("Console & Crashes [1E 2W]"));

        let tab3 = send_key_frame_sized(
            &ctx,
            &mut win,
            egui::Key::Num3,
            ctrl_modifiers(),
            egui::vec2(1280.0, 1000.0),
        );
        let tab3_txt = extract_egui_texts(&tab3);
        assert!(tab3_txt.contains("Prev Error"));
        assert!(tab3_txt.contains("Next Error"));
        assert!(tab3_txt.contains("Err 0/1"));
        assert!(tab3_txt.contains("Aa Case"));
        assert!(tab3_txt.contains(".* Regex"));
        assert!(tab3_txt.contains("Channels:"));
        assert!(tab3_txt.contains("[FLog::Output] (1)"));
        assert!(tab3_txt.contains("[FLog::Http] (1)"));
        assert!(tab3_txt.contains("[FLog::Network] (1)"));
    }

    // F18: retention settings persisted via AppConfig::load() + config-driven cleaner
    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("log_retention_days", json!(1)),
            ("clean_logs", json!(true)),
            ("clean_crash_dumps", json!(true)),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).unwrap();
    let cfg = AppConfig::load();
    let cfg_out = serde_json::to_value(&cfg).unwrap();
    assert_json_fields(
        &cfg_out,
        &[
            ("log_retention_days", json!(1)),
            ("clean_logs", json!(true)),
            ("clean_crash_dumps", json!(true)),
        ],
    );

    fs::write(sandbox.roblox_dir().join("studio_crash.dmp"), vec![0u8; 256]).unwrap();
    let res = RobloxCleaner::clean_with_config(Some(&sandbox.roblox_dir()), &cfg);
    assert!(res.files_deleted >= 1);
    assert!(studio_log.is_file());
}

/// S10 (F14, F22, F23, F24): Streamer Privacy Lockdown for Player & Studio Rich Presence
#[test]
fn t4_s10_streamer_privacy_lockdown_player_studio_and_rpc() {
    let sandbox = QolTestSandbox::with_prefix("t4_s10");
    let _harness = sandbox.enter_in_process_harness();

    // 1. Configure Discord privacy controls via Paths::config_file() + AppConfig::load()
    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("hide_server_ip", json!(true)),
            ("discord_hide_experience_name", json!(true)),
            ("discord_hide_join_button", json!(true)),
            ("discord_studio_detail", json!("Private Studio Session")),
            ("discord_enable_studio_rpc", json!(true)),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).unwrap();
    let mut cfg = AppConfig::load();
    let cfg_out = serde_json::to_value(&cfg).unwrap();
    assert_json_fields(
        &cfg_out,
        &[
            ("hide_server_ip", json!(true)),
            ("discord_hide_experience_name", json!(true)),
            ("discord_hide_join_button", json!(true)),
            ("discord_studio_detail", json!("Private Studio Session")),
            ("discord_enable_studio_rpc", json!(true)),
        ],
    );
    assert_eq!(
        ServerTracker::format_server_ip_display("128.116.2.33", cfg.hide_server_ip),
        "[Hidden by Privacy Mode]"
    );
    let _ = DiscordRpc::is_discord_pipe_available();

    assert_eq!(
        DiscordRpc::effective_studio_detail(&cfg),
        "Private Studio Session"
    );
    assert_eq!(
        DiscordRpc::effective_studio_detail(&AppConfig::default()),
        "Editing in Roblox Studio"
    );

    let now_ts = now_unix_secs();
    let studio_payload = DiscordRpc::build_studio_activity_payload(4242, now_ts, &cfg);
    assert_eq!(
        studio_payload["args"]["activity"]["details"],
        json!("Private Studio Session")
    );
    assert_eq!(
        studio_payload["args"]["activity"]["state"],
        json!("Roblox Studio")
    );

    let private_player_payload = DiscordRpc::build_player_activity_payload(
        4243,
        Some(1818),
        Some("Secret Place"),
        now_ts,
        &cfg,
    );
    assert_eq!(
        private_player_payload["args"]["activity"]["details"],
        json!("Playing Roblox")
    );
    assert!(private_player_payload["args"]["activity"]
        .get("buttons")
        .is_none());

    let default_player_payload = DiscordRpc::build_player_activity_payload(
        4243,
        Some(1818),
        Some("Secret Place"),
        now_ts,
        &AppConfig::default(),
    );
    assert_eq!(
        default_player_payload["args"]["activity"]["details"],
        json!("Playing Secret Place")
    );
    assert_eq!(
        default_player_payload["args"]["activity"]["buttons"][0]["url"],
        json!("https://www.roblox.com/games/1818")
    );

    // Headless MainWindow Ctrl+6 renders all Discord Rich Presence privacy & Studio controls
    {
        set_mock_roblox_pids(Some(vec![]));
        let ctx = create_headless_ctx();
        let mut win = MainWindow::new();
        let tab6 = send_key_frame_sized(
            &ctx,
            &mut win,
            egui::Key::Num6,
            ctrl_modifiers(),
            egui::vec2(1024.0, 2200.0),
        );
        let tab6_txt = extract_egui_texts(&tab6);
        assert!(tab6_txt.contains("Privacy: Hide Experience Name (Show 'Playing Roblox' only)"));
        assert!(tab6_txt.contains("Privacy: Hide Discord 'View Place' / Join Button"));
        assert!(tab6_txt.contains("Enable Roblox Studio Rich Presence"));
        assert!(tab6_txt.contains("Studio Presence Detail:"));
    }

    // 2. Sync sanitized Player -> Studio flags
    let mut studio_map: Map<String, Value> = serde_json::from_value(json!({
        "DFIntTaskSchedulerTargetFps": 144,
        "FFlagDebugGraphicsDisableDirect3D11": "True",
        "FFlagHandleAltEnterFullscreenManually": "False"
    }))
    .unwrap();
    FastFlagManager::sanitize_studio_flags_map(&mut studio_map);
    let (_, studio_path) = FastFlagManager::save_studio_from_json(
        &serde_json::to_string(&Value::Object(studio_map)).unwrap(),
        &mut cfg,
        Some(&sandbox.roblox_studio_dir()),
    )
    .expect("save studio flags");
    let disk_studio = read_studio_flags_stripped(&studio_path).unwrap();
    assert!(disk_studio.get("FFlagDebugGraphicsDisableDirect3D11").is_none());
    assert!(disk_studio.get("FFlagHandleAltEnterFullscreenManually").is_none());

    // 3. F22/F23: LogMirror error/exclude/channel isolation during Studio playtest
    let mirror = LogMirror::with_capacity(32);
    let mut in_game = false;
    for l in [
        format_roblox_log_line(
            "2026-12-02T02:00:00.000Z",
            1.0,
            "4d",
            "Info",
            "FLog::Studio",
            "StudioGameStateType_PlayClient",
        ),
        format_roblox_log_line(
            "2026-12-02T02:00:01.000Z",
            2.0,
            "4d",
            "Warning",
            "FLog::Http",
            "Studio telemetry request",
        ),
        format_roblox_log_line(
            "2026-12-02T02:00:02.000Z",
            3.0,
            "4d",
            "Error",
            "FLog::Output",
            "SecretPlaceScript runtime error",
        ),
    ] {
        if let Some(entry) = process_log_stream_line(&l, &mut in_game) {
            mirror.push_entry(entry);
        }
    }
    assert_eq!(mirror.filter_entries("", Some(LogLevel::Error), None).len(), 1);
    let non_http = mirror.filter_entries("-FLog::Http", None, None);
    assert!(non_http.iter().all(|e| e.channel != "[FLog::Http]"));
    assert_eq!(
        mirror
            .filter_entries_with_options(
                "SecretPlaceScript",
                Some(LogLevel::Error),
                Some("[Output]"),
                false,
                true,
            )
            .len(),
        1
    );
    assert_eq!(mirror.error_and_warning_counts(), (1, 1));
    assert!(mirror
        .active_channels()
        .iter()
        .any(|(ch, _)| ch == "[FLog::Output]"));
    assert_eq!(
        mirror
            .filter_entries_advanced(
                "^SecretPlaceScript",
                &LogSearchOptions {
                    case_sensitive: true,
                    use_regex: true,
                    ..Default::default()
                },
            )
            .unwrap()
            .len(),
        1
    );
}

/// S11 (F1, F4, F6, F19, F20, F21, F24): Tournament Squad Night: Favorite Servers, Auto-Profiles & Privacy
#[test]
fn t4_s11_tournament_squad_night_favorites_auto_profile_and_privacy() {
    let sandbox_a = QolTestSandbox::with_prefix("t4_s11_a");
    let sandbox_b = QolTestSandbox::with_prefix("t4_s11_b");
    let backup_zip = sandbox_a.root().join("tournament_backup.zip");
    let join_uri = TrayCompanion::format_join_uri(987654, Some("finals-lobby-01"));

    {
        let _harness_a = sandbox_a.enter_in_process_harness();
        let mut tourney_cfg = AppConfig::default();
        BuiltInPreset::CompetitiveFps.apply_to_config(&mut tourney_cfg);
        ProfileManager::save_profile_in(&sandbox_a.profiles_dir(), "Tournament", &tourney_cfg)
            .unwrap();

        let mut cfg_val = default_config_json();
        merge_json_fields(
            &mut cfg_val,
            &[
                ("place_profile_rules", json!({"987654": "Tournament"})),
                ("high_ping_alert_threshold_ms", json!(80)),
                ("discord_hide_join_button", json!(true)),
                ("discord_hide_experience_name", json!(false)),
            ],
        );
        write_json_file(&Paths::config_file(), &cfg_val).unwrap();
        let raw_cfg_a = read_json_file(&Paths::config_file()).unwrap();
        assert_eq!(raw_cfg_a.get("discord_hide_join_button"), Some(&json!(true)));
        let cfg_a = AppConfig::load();
        let cfg_a_out = serde_json::to_value(&cfg_a).unwrap();
        assert_json_fields(
            &cfg_a_out,
            &[
                ("place_profile_rules", json!({"987654": "Tournament"})),
                ("high_ping_alert_threshold_ms", json!(80)),
            ],
        );

        let rpc_payload_a = DiscordRpc::build_player_activity_payload(
            std::process::id(),
            Some(987654),
            Some("Tournament Finals"),
            now_unix_secs(),
            &cfg_a,
        );
        assert_eq!(
            rpc_payload_a["args"]["activity"]["details"],
            json!("Playing Tournament Finals")
        );
        assert!(rpc_payload_a["args"]["activity"].get("buttons").is_none());

        // F19: Record 3 visits ([45, 29, 95]) via AppState::record_server_history_with_user
        for ping in [45u32, 29, 95] {
            AppState::record_server_history_with_user(
                "128.116.80.10",
                "Amsterdam, NL",
                Some(ping),
                Some(987654),
                Some("finals-lobby-01".to_string()),
                Some("SquadLead".to_string()),
            );
        }
        let mut state_a = AppState::load_raw();
        let finals_entry = state_a.server_history[0].clone();
        assert!(state_a.toggle_server_favorite(&finals_entry));
        state_a.set_server_note(&finals_entry, "Finals Lobby");
        state_a.save().expect("save tournament state");

        let state_a_reloaded = AppState::load_raw();
        let state_a_out = serde_json::to_value(&state_a_reloaded).unwrap();
        assert_eq!(state_a_out["server_history"][0].get("visit_count"), Some(&json!(3)));
        assert_eq!(state_a_out["server_history"][0].get("best_ping_ms"), Some(&json!(29)));
        let sorted = sort_and_filter_server_history(
            &state_a_reloaded.server_history,
            &state_a_reloaded,
            "",
            ServerHistorySort::FavoritesFirst,
            false,
        );
        assert_eq!(sorted.len(), 1);
        let filtered_favs = sort_and_filter_server_history_with_filters(
            &state_a_reloaded.server_history,
            &state_a_reloaded,
            "",
            ServerHistorySort::FavoritesFirst,
            false,
            true,
            Some(100),
        );
        assert_eq!(filtered_favs.len(), 1);

        // F6/F20: Join URI + web URL + placeId:jobId + CSV/JSON exports via server_history_panel APIs
        assert_eq!(LaunchParams::parse(&join_uri).place_id, Some(987654));
        assert_eq!(
            format_roblox_web_url(987654),
            "https://www.roblox.com/games/987654"
        );
        assert_eq!(
            format_place_job_pair(987654, Some("finals-lobby-01")),
            "987654:finals-lobby-01"
        );
        assert_eq!(
            LaunchParams::parse_quick_join_input("987654:finals-lobby-01", None).unwrap(),
            join_uri
        );
        let fav_json = export_server_history_json(&state_a_reloaded, true, false)
            .expect("export tournament favorites JSON");
        let fav_json_val: Value = serde_json::from_str(&fav_json).unwrap();
        assert_eq!(fav_json_val["total_exported"], json!(1));
        assert_eq!(
            fav_json_val["entries"][0]["roblox_web_url"],
            json!("https://www.roblox.com/games/987654")
        );
        let fav_csv = export_server_history_csv(&state_a_reloaded, true, false);
        assert!(fav_csv.contains("Finals Lobby") && fav_csv.contains("987654:finals-lobby-01"));

        let export_path = sandbox_a.root().join("favorites_export.json");
        let exported_n =
            export_server_history_to_file(&export_path, &state_a_reloaded, true, false, false)
                .expect("export tournament favorites to file");
        assert_eq!(exported_n, 1);
        assert!(export_path.is_file());

        // F21: ActiveServerState high-ping alert (95 > 80) + Tray HUD re-show payload & banner render
        let active = active_server_state_json(
            std::process::id(),
            "InGame",
            Some("128.116.80.10"),
            Some("Amsterdam, NL"),
            Some(95),
            Some("finals-lobby-01"),
            Some(987654),
            now_unix_secs(),
        );
        write_json_file(&Paths::server_state_file(), &active).unwrap();
        let loaded_active = ActiveServerState::load().expect("load active server");
        let threshold = cfg_a_out["high_ping_alert_threshold_ms"].as_u64().unwrap() as u32;
        assert!(loaded_active.ping_ms.unwrap() > threshold);
        assert!(is_high_ping_alert(
            loaded_active.ping_ms,
            cfg_a.high_ping_alert_threshold_ms
        ));
        assert_eq!(TrayCompanion::CMD_SHOW_SERVER_HUD, 1014);
        let (hud_title, hud_msg) =
            TrayCompanion::latest_hud_reshow_payload(&cfg_a).expect("tray HUD payload");
        assert_eq!(
            ActiveServerState::load_hud_reshow_payload(&cfg_a).as_ref(),
            Some(&(hud_title.clone(), hud_msg.clone()))
        );
        assert!(hud_msg.contains("95 ms"));
        let banner = ParsedOverlayBanner::parse(&hud_title, &hud_msg);
        assert_eq!(banner.ping_ms, Some(95));
        let alert_img = render_banner_to_rgba_image_with_options(
            &hud_title,
            &hud_msg,
            1.0,
            0.8,
            OverlayOptions {
                high_ping_alert_threshold_ms: 80,
                ..Default::default()
            },
        );
        let normal_img = render_banner_to_rgba_image_with_options(
            &hud_title,
            &hud_msg,
            1.0,
            0.8,
            OverlayOptions {
                high_ping_alert_threshold_ms: 0,
                ..Default::default()
            },
        );
        assert_ne!(alert_img.as_raw(), normal_img.as_raw());

        // F4: Export portable .zip backup via BackupManager
        let export_sum = BackupManager::export_full_backup_in(
            &BackupPaths::from_live_paths(),
            &cfg_a,
            &state_a_reloaded,
            &backup_zip,
        )
        .expect("BackupManager export tournament backup");
        assert!(export_sum.profiles_count >= 1);
        assert!(export_sum.favorite_servers_count >= 1);
        assert!(export_sum.server_notes_count >= 1);
        assert!(export_sum.server_history_count >= 1);
    }

    // Restore via BackupManager in Sandbox B and verify AppConfig::load(), AppState::load_raw(),
    // and TrayCompanion::build_dynamic_menu_model
    {
        let _harness_b = sandbox_b.enter_in_process_harness();
        let (restored_cfg, restored_state, import_sum) = BackupManager::import_full_backup_in(
            &BackupPaths::from_live_paths(),
            &AppConfig::default(),
            &backup_zip,
        )
        .expect("BackupManager import tournament backup");
        assert!(import_sum.profiles_count >= 1);
        assert!(import_sum.favorite_servers_count >= 1);

        let reloaded_cfg = AppConfig::load();
        assert_eq!(reloaded_cfg.place_profile_rules, restored_cfg.place_profile_rules);
        assert!(reloaded_cfg.discord_hide_join_button);
        assert!(!reloaded_cfg.discord_hide_experience_name);
        let restored_rpc = DiscordRpc::build_player_activity_payload(
            std::process::id(),
            Some(987654),
            Some("Tournament Finals"),
            now_unix_secs(),
            &reloaded_cfg,
        );
        assert_eq!(
            restored_rpc["args"]["activity"]["details"],
            json!("Playing Tournament Finals")
        );
        assert!(restored_rpc["args"]["activity"].get("buttons").is_none());
        let restored_cfg_out = serde_json::to_value(&reloaded_cfg).unwrap();
        assert_json_fields(
            &restored_cfg_out,
            &[
                ("place_profile_rules", json!({"987654": "Tournament"})),
                ("high_ping_alert_threshold_ms", json!(80)),
            ],
        );

        let reloaded_state = AppState::load_raw();
        assert!(restored_state.favorite_servers.contains("job:finals-lobby-01"));
        assert!(reloaded_state.favorite_servers.contains("job:finals-lobby-01"));
        assert_eq!(
            reloaded_state
                .server_notes
                .get("job:finals-lobby-01")
                .map(String::as_str),
            Some("Finals Lobby")
        );
        let restored_state_out = serde_json::to_value(&reloaded_state).unwrap();
        assert_eq!(restored_state_out["server_history"][0].get("visit_count"), Some(&json!(3)));
        assert_eq!(restored_state_out["server_history"][0].get("best_ping_ms"), Some(&json!(29)));

        // F6: Tray dynamic menu model lists Favorite Servers & Tournament profile
        let tray_model = TrayCompanion::build_dynamic_menu_model(
            &reloaded_cfg,
            &reloaded_state,
            &["Tournament".into()],
        );
        assert_eq!(tray_model.favorites.len(), 1);
        assert_eq!(tray_model.favorites[0].uri, join_uri);
        assert!(tray_model
            .profiles
            .iter()
            .any(|p| p.label == "Tournament"));
    }
}

/// S12 (F2, F3, F5, F13, F16): Post-Update Regression Recovery Pipeline
#[test]
fn t4_s12_post_update_regression_recovery_pipeline() {
    let sandbox = QolTestSandbox::with_prefix("t4_s12");
    let _harness = sandbox.enter_in_process_harness();

    // 1. Post-update state with previous_player_version + overlapping mod packs + pruner & rollback check
    let prev_ver = sandbox.create_fake_player_version("version-good-0");
    let bad_ver = sandbox.create_fake_player_version("version-regress-1");

    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "PackA",
        &[("textures/ui.png", b"ui_a")],
    );
    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "PackB",
        &[("textures/ui.png", b"ui_b")],
    );

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("auto_pin_on_update", json!(true)),
            ("mod_pack_order", json!(["PackB", "PackA"])),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).unwrap();

    let state_val = default_state_json();
    write_json_file(&Paths::state_file(), &state_val).unwrap();

    let mut cfg1 = AppConfig::load();
    let mut state = AppState::load_raw();
    state.cached_version_guid = Some("version-regress-1".to_string());
    RobloxUpdater::record_previous_player_version_on_update(
        &mut state,
        Some("version-good-0"),
        "version-regress-1",
        cfg1.auto_pin_on_update,
    );
    state.save().expect("save state with previous_player_version");
    assert_eq!(
        serde_json::to_value(&state).unwrap()["previous_player_version"],
        json!("version-good-0")
    );
    let pruned = RobloxUpdater::prune_old_player_versions_preserving_in(
        &sandbox.roblox_versions_dir(),
        Some("version-good-0"),
        Some("version-regress-1"),
        state.previous_player_version.as_deref(),
    )
    .expect("prune player versions preserving previous");
    assert_eq!(pruned, (0, 0));

    let mut rb_cfg = cfg1.clone();
    let mut rb_state = state.clone();
    let outcome = RobloxUpdater::rollback_to_previous_player_version_in(
        &sandbox.roblox_versions_dir(),
        &mut rb_cfg,
        &mut rb_state,
        false,
    )
    .expect("rollback outcome without fake exe");
    assert_eq!(
        outcome,
        PlayerRollbackOutcome::NeedsDownload {
            target_version: "version-good-0".to_string(),
        }
    );

    {
        set_mock_roblox_pids(Some(vec![]));
        let ctx = create_headless_ctx();
        let mut win = MainWindow::new();
        let sz = egui::vec2(1024.0, 1600.0);
        let tab7 = send_key_frame_sized(&ctx, &mut win, egui::Key::Num7, ctrl_modifiers(), sz);
        let ver_tab = click_text_sized(&ctx, &mut win, &tab7, "Versions & Rollback", sz);
        let ver_txt = extract_egui_texts(&ver_tab);
        assert!(
            ver_txt.contains("Rollback to Previous Build") || ver_txt.contains("Re-download & Rollback"),
            "Setup & Maintenance -> Versions & Rollback must expose rollback when previous_player_version is set"
        );
    }

    // 2. Broken imported FastFlags JSON -> preview_import_merge + Crash Doctor repair + FastFlagUndoHistory
    let clean_snapshot =
        serde_json::to_string_pretty(&json!({"DFIntTaskSchedulerTargetFps": 240})).unwrap();
    let broken_import = serde_json::to_string_pretty(&json!({
        "FFlagDebugGraphicsPreferVulkan": "True",
        "FFlagDebugGraphicsPreferD3D11": "True",
        "FFlagDebugGraphicsPreferOpenGL": "True"
    }))
    .unwrap();
    let diff = FastFlagManager::preview_import_merge(&clean_snapshot, &broken_import)
        .expect("preview broken import");
    assert_eq!(diff.added.len(), 3);
    assert!(diff.modified.is_empty());
    assert!(diff.removed.is_empty());

    let mut history = FastFlagUndoHistory::new(clean_snapshot.clone());
    let mut broken_json = diff.merged_json.clone();
    assert!(history.record(&broken_json));

    let mut repair_cfg = AppConfig::default();
    let diag = CrashDoctor::diagnose_with_cached_log_crash(&repair_cfg, Some(&broken_json), None);
    assert!(diag
        .issues
        .iter()
        .any(|i| i.severity == DiagnosticSeverity::CriticalCrashRisk));
    let repair = CrashDoctor::auto_repair(&mut repair_cfg, &mut broken_json);
    assert!(repair.repaired_issues >= 2);
    assert!(history.record(&broken_json));

    assert_eq!(history.undo(), Some(diff.merged_json.as_str()));
    assert_eq!(history.undo(), Some(clean_snapshot.as_str()));
    let with_preset = apply_preset_to_json(&clean_snapshot, PRESET_WIREFRAME).unwrap();
    assert!(history.record(&with_preset));
    assert!(is_preset_applied_to_json(history.current(), PRESET_WIREFRAME));
    assert_eq!(history.undo(), Some(clean_snapshot.as_str()));
    assert!(!is_preset_applied_to_json(history.current(), PRESET_WIREFRAME));
    assert_eq!(history.redo(), Some(with_preset.as_str()));
    assert!(is_preset_applied_to_json(history.current(), PRESET_WIREFRAME));

    // 3. F16: Mod pack conflict detection + move_mod_pack_in changes deployed ui.png
    AssetModManager::sync_mod_pack_order_in(&sandbox.mod_packs_dir(), &mut cfg1);
    let (packs, conflicts) = AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &cfg1);
    assert_eq!(packs.len(), 2);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].rel_path, "textures/ui.png");
    assert_eq!(conflicts[0].winner(), Some("PackB"));

    AssetModManager::apply_mods(&prev_ver, &cfg1).expect("apply order 1");
    let deployed_1 = fs::read(prev_ver.join("content").join("textures").join("ui.png")).unwrap();
    assert_eq!(deployed_1, b"ui_b");

    let mut cfg2 = cfg1.clone();
    assert!(AssetModManager::move_mod_pack_in(
        &sandbox.mod_packs_dir(),
        &mut cfg2,
        "PackA",
        -1
    ));
    let (_, conflicts2) = AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &cfg2);
    assert_eq!(conflicts2[0].winner(), Some("PackA"));
    AssetModManager::apply_mods(&prev_ver, &cfg2).expect("apply order 2");
    let deployed_2 = fs::read(prev_ver.join("content").join("textures").join("ui.png")).unwrap();
    assert_eq!(deployed_2, b"ui_a");
    assert_ne!(deployed_1, deployed_2);

    // 4. F2: Safe Mode strips version flags & deployed mods while config & mod packs stay intact
    let help = run_oxidestrap_cli(&sandbox, &["--help"]).expect("cli --help");
    assert!(help.success && help.stdout.contains("--safe-mode"));

    FastFlagManager::apply_to_version(&prev_ver, &cfg2).expect("apply flags before safe mode");
    FastFlagManager::clear_version_flags_for_safe_mode(&prev_ver, false, &cfg2)
        .expect("safe mode clear version flags");
    AssetModManager::strip_mods_for_safe_mode(&prev_ver).expect("safe mode strip mods");

    assert!(!prev_ver
        .join("ClientSettings")
        .join("ClientAppSettings.json")
        .exists());
    assert!(!prev_ver
        .join("content")
        .join("textures")
        .join("ui.png")
        .exists());
    assert!(prev_ver.join("AppSettings.xml").is_file());
    assert!(bad_ver.join("AppSettings.xml").is_file());
    assert!(!prev_ver.join("RobloxPlayerBeta.exe").exists());
    assert!(sandbox
        .mod_packs_dir()
        .join("PackA")
        .join("content")
        .join("textures")
        .join("ui.png")
        .is_file());
    assert_eq!(AppConfig::load().mod_pack_order, vec!["PackB", "PackA"]);
}
