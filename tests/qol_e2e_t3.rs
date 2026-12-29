//! Tier 3 Cross-Feature Pairwise E2E Tests for OxideStrap 24 QoL Improvements (M7-T3).
//!
//! Covers all 40 unique feature pairs listed in `TEST_INFRA.md` §2 across F1–F24 using
//! sandboxed JSON/ZIP/FS/Log/CLI/UI contracts and genuine M1–M6 public crate APIs.
//!
//! Run with:
//! `cargo test --test qol_e2e_t3`

mod qol_common;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui;
use serde_json::{json, Map, Value};

use oxidestrap::backup::{BackupManager, BackupPaths};
use oxidestrap::config::{
    AppConfig, AppState, OverlayPosition, Paths, ServerHistoryEntry, ServerHistorySort,
    SoundTheme, UNLIMITED_FPS,
};
use oxidestrap::fastflags::catalog::{
    FastFlagFilterState, FlagCatalog, FlagScope, OnlineFlagCatalog,
};
use oxidestrap::fastflags::manager::{FastFlagManager, FastFlagUndoHistory};
use oxidestrap::fastflags::presets::{
    apply_preset_to_json, is_preset_applied_to_json, remove_preset_from_json, ENGINEERING_PRESETS,
    PRESET_MICROPROFILER,
};
use oxidestrap::installer::registry::{
    RegistryManager, TRAY_STARTUP_VALUE_NAME, WINDOWS_RUN_SUBKEY,
};
use oxidestrap::launcher::cleaner::{CleanOptions, RobloxCleaner};
use oxidestrap::launcher::crash_doctor::{CrashDoctor, DiagnosticSeverity};
use oxidestrap::launcher::log_watcher::{
    classify_log_file, find_latest_roblox_log_with_filter, parse_log_line, process_log_stream_line,
    LogLevel, LogMirror, LogSearchOptions, LogSourceType, LogTargetFilter,
};
use oxidestrap::launcher::process::{
    close_session_by_pid, find_roblox_pids, focus_window_by_pid, set_mock_roblox_pids,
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
    compute_overlay_workarea_origin, is_high_ping_alert, render_banner_to_rgba_image_with_options,
    OverlayBannerKind, OverlayLifecycle, OverlayOptions, ParsedOverlayBanner,
};
use oxidestrap::ui::style::StyleManager;
use oxidestrap::ui::tabs::command_palette::filter_palette_indices;
use oxidestrap::ui::tabs::server_history_panel::{
    escape_csv_field, export_server_history_csv, export_server_history_json,
    export_server_history_to_file, format_place_job_pair, format_roblox_web_url,
    sort_and_filter_server_history, sort_and_filter_server_history_with_filters,
};

use qol_common::{
    active_server_state_json, assert_json_fields, create_mod_pack, create_zip_fixture,
    create_zip_slip_fixture, default_config_json, default_state_json, format_roblox_log_line,
    merge_json_fields, read_studio_flags_stripped, run_oxidestrap_cli, server_history_entry_json,
    valid_test_ogg_bytes, write_json_file, write_roblox_log_file, QolTestSandbox,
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

struct IsolatedTrayRegGuard {
    sub_key: String,
}

impl IsolatedTrayRegGuard {
    fn new(test_tag: &str) -> Self {
        let sub_key = format!(r"Software\OxideStrapTest\{}_{}", test_tag, std::process::id());
        let _ = RegistryManager::remove_tray_startup_in_subkey(&sub_key);
        Self { sub_key }
    }
}

impl Drop for IsolatedTrayRegGuard {
    fn drop(&mut self) {
        let _ = RegistryManager::remove_tray_startup_in_subkey(&self.sub_key);
    }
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

fn run_window_frame_tall(
    ctx: &egui::Context,
    win: &mut MainWindow,
    events: Vec<egui::Event>,
    modifiers: egui::Modifiers,
) -> egui::FullOutput {
    run_window_frame_sized(ctx, win, events, modifiers, egui::vec2(1200.0, 2800.0))
}

fn run_window_frames_tall(
    ctx: &egui::Context,
    win: &mut MainWindow,
    passes: usize,
) -> egui::FullOutput {
    let mut out = run_window_frame_tall(ctx, win, Vec::new(), egui::Modifiers::NONE);
    for _ in 1..passes {
        out = run_window_frame_tall(ctx, win, Vec::new(), egui::Modifiers::NONE);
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

fn click_text_tall(
    ctx: &egui::Context,
    win: &mut MainWindow,
    prev_out: &egui::FullOutput,
    needle: &str,
) -> egui::FullOutput {
    let rect = prev_out
        .shapes
        .iter()
        .find_map(|c| find_text_rect_in_shape(&c.shape, needle))
        .unwrap_or_else(|| panic!("Could not find '{}' in frame", needle));
    let pos = rect.center();
    let _ = run_window_frame_tall(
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
    );
    let _ = run_window_frame_tall(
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
    );
    run_window_frame_tall(ctx, win, Vec::new(), egui::Modifiers::NONE)
}

fn send_key_frame(
    ctx: &egui::Context,
    win: &mut MainWindow,
    key: egui::Key,
    modifiers: egui::Modifiers,
) -> egui::FullOutput {
    let ev = egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    };
    let _ = run_window_frame(ctx, win, vec![ev], modifiers);
    run_window_frame(ctx, win, Vec::new(), egui::Modifiers::NONE)
}

fn send_key_frame_tall(
    ctx: &egui::Context,
    win: &mut MainWindow,
    key: egui::Key,
    modifiers: egui::Modifiers,
) -> egui::FullOutput {
    let ev = egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    };
    let _ = run_window_frame_tall(ctx, win, vec![ev], modifiers);
    run_window_frame_tall(ctx, win, Vec::new(), egui::Modifiers::NONE)
}

fn send_text_frame_tall(ctx: &egui::Context, win: &mut MainWindow, text: &str) -> egui::FullOutput {
    let ev = egui::Event::Text(text.to_string());
    let _ = run_window_frame_tall(ctx, win, vec![ev], egui::Modifiers::NONE);
    run_window_frame_tall(ctx, win, Vec::new(), egui::Modifiers::NONE)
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
// 40 Pairwise Tests (Covering 100% of TEST_INFRA.md §2 Pairs)
// ============================================================================

// 1. Pairwise: F1 (PlaceId Auto-Profiles) x F2 (Safe Mode Launch)
#[test]
fn t3_01_f01_f02_auto_profile_bypassed_by_safe_mode_non_destructively() {
    let sandbox = QolTestSandbox::with_prefix("t3_01");
    let _harness = sandbox.enter_in_process_harness();

    let mut comp_cfg = AppConfig::default();
    BuiltInPreset::CompetitiveFps.apply_to_config(&mut comp_cfg);
    ProfileManager::save_profile_in(&sandbox.profiles_dir(), "CompFPS", &comp_cfg)
        .expect("save CompFPS profile");

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("target_fps", json!(144)),
            ("place_profile_rules", json!({"1818": "CompFPS"})),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded_cfg = AppConfig::load();
    let reserialized = serde_json::to_value(&loaded_cfg).expect("serialize AppConfig");
    assert_eq!(loaded_cfg.target_fps, 144);
    assert_eq!(reserialized["place_profile_rules"]["1818"], json!("CompFPS"));

    // Deploy CompFPS flags and a mod pack into fake version_dir prior to Safe Mode
    let ver_dir = sandbox.create_fake_player_version("version-t3-01");
    FastFlagManager::apply_to_version(&ver_dir, &comp_cfg).expect("deploy CompFPS flags");
    let pack_dir = create_mod_pack(
        &sandbox.mod_packs_dir(),
        "CompSky",
        &[("textures/sky.png", b"COMP_SKY")],
    );
    AssetModManager::apply_mods(&ver_dir, &comp_cfg).expect("deploy CompSky mods");
    assert!(ver_dir.join("ClientSettings").join("ClientAppSettings.json").is_file());
    assert!(ver_dir.join("content").join("textures").join("sky.png").is_file());

    // Verify CLI documents --safe-mode and launch pipeline wires Safe Mode + Auto-Profile bypass
    let help = run_oxidestrap_cli(&sandbox, &["--help"]).expect("cli --help");
    assert!(help.success && help.stdout.contains("--safe-mode"));

    let launch_params = LaunchParams::parse("roblox://experiences/start?placeId=1818");
    assert_eq!(launch_params.place_id, Some(1818));

    // Safe mode bypasses PlaceId auto-profiles and strips deployed flags/mods non-destructively
    assert_eq!(
        ProfileManager::resolve_place_profile(&loaded_cfg, launch_params.place_id, false, true),
        None
    );
    let mut safe_launch_cfg = loaded_cfg.clone();
    assert!(!ProfileManager::apply_place_profile_for_launch(
        &mut safe_launch_cfg,
        launch_params.place_id,
        false,
        true
    ));
    assert_eq!(safe_launch_cfg.target_fps, 144);

    FastFlagManager::clear_version_flags_for_safe_mode(&ver_dir, false, &safe_launch_cfg)
        .expect("safe mode clear version flags");
    AssetModManager::strip_mods_for_safe_mode(&ver_dir).expect("safe mode strip version mods");
    assert!(!ver_dir
        .join("ClientSettings")
        .join("ClientAppSettings.json")
        .exists());
    assert!(!ver_dir.join("content").join("textures").join("sky.png").exists());

    // Saved config, PlaceId rule, CompFPS profile, and mod pack remain untouched on disk
    let after_cfg = AppConfig::load();
    let after_val = serde_json::to_value(&after_cfg).expect("serialize AppConfig after");
    assert_eq!(after_cfg.target_fps, 144);
    assert_eq!(after_val["place_profile_rules"]["1818"], json!("CompFPS"));
    assert!(sandbox.profiles_dir().join("CompFPS.json").is_file());
    assert!(pack_dir.join("content").join("textures").join("sky.png").is_file());
}

// 2. Pairwise: F1 (PlaceId Auto-Profiles) x F3 (Pre-Launch Crash Doctor Guard)
#[test]
fn t3_02_f01_f03_auto_profile_conflicting_flags_repaired_by_crash_doctor() {
    let sandbox = QolTestSandbox::with_prefix("t3_02");
    let _harness = sandbox.enter_in_process_harness();

    let mut risky = AppConfig::default();
    risky.target_fps = UNLIMITED_FPS;
    risky
        .custom_flags
        .insert("FFlagDebugGraphicsPreferVulkan".into(), "True".into());
    risky
        .custom_flags
        .insert("FFlagDebugGraphicsPreferD3D11".into(), "True".into());
    risky
        .custom_flags
        .insert("FFlagDebugDisableGpuCrashHandling".into(), "True".into());
    ProfileManager::save_profile_in(&sandbox.profiles_dir(), "RiskyPvP", &risky)
        .expect("save RiskyPvP profile");

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[("place_profile_rules", json!({"286090429": "RiskyPvP"}))],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let cfg = AppConfig::load();
    let cfg_out = serde_json::to_value(&cfg).expect("serialize AppConfig");
    let resolved_name = cfg_out["place_profile_rules"]["286090429"]
        .as_str()
        .expect("PlaceId 286090429 must map to RiskyPvP in AppConfig");
    assert_eq!(resolved_name, "RiskyPvP");

    let mut loaded = ProfileManager::load_profile_from(
        &sandbox.profiles_dir(),
        resolved_name,
        &AppConfig::default(),
    )
    .expect("load bound profile");

    let mut raw_flags = serde_json::to_string_pretty(&json!({
        "DFIntTaskSchedulerTargetFps": loaded.target_fps,
        "FFlagDebugGraphicsPreferVulkan": loaded.custom_flags.get("FFlagDebugGraphicsPreferVulkan"),
        "FFlagDebugGraphicsPreferD3D11": loaded.custom_flags.get("FFlagDebugGraphicsPreferD3D11")
    }))
    .unwrap();
    let diag = CrashDoctor::diagnose_with_cached_log_crash(&loaded, Some(&raw_flags), None);
    assert!(
        diag.issues
            .iter()
            .any(|i| i.severity == DiagnosticSeverity::CriticalCrashRisk),
        "CrashDoctor must flag Vulkan+D3D11 conflict in bound auto-profile"
    );

    let repair = CrashDoctor::auto_repair(&mut loaded, &mut raw_flags);
    assert!(repair.repaired_issues >= 1);
    assert_eq!(loaded.target_fps, UNLIMITED_FPS);

    let post_diag = CrashDoctor::diagnose_with_cached_log_crash(&loaded, Some(&raw_flags), None);
    assert!(
        post_diag
            .issues
            .iter()
            .all(|i| i.severity != DiagnosticSeverity::CriticalCrashRisk),
        "Auto-repair must eliminate critical graphics conflict"
    );

    // Apply PlaceId auto-profile at launch and verify MainWindow Pre-Launch Crash Doctor Guard triggers
    let mut launch_cfg = AppConfig::load();
    assert!(ProfileManager::apply_place_profile_for_launch(
        &mut launch_cfg,
        Some(286090429),
        false,
        false
    ));
    assert_eq!(launch_cfg.target_fps, UNLIMITED_FPS);
    assert!(!CrashDoctor::diagnose_prelaunch_critical_flags(&launch_cfg, None).is_empty());

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let _ = run_window_frames_tall(&ctx, &mut win, 2);
    let guard_frame = send_key_frame_tall(&ctx, &mut win, egui::Key::L, ctrl_shift_modifiers());
    let guard_txt = extract_egui_texts(&guard_frame);
    assert!(
        guard_txt.contains("Pre-Launch Crash Doctor Guard"),
        "Ctrl+Shift+L with conflicting bound auto-profile must open Crash Doctor Guard modal, got:\n{}",
        guard_txt
    );
    assert!(guard_txt.contains("1-Click Auto-Repair & Launch"));

    let restored = ProfileManager::release_auto_profile_pid(None)
        .expect("releasing pending auto-profile PID must restore default config");
    assert_ne!(restored.target_fps, UNLIMITED_FPS);
    assert_eq!(
        restored.place_profile_rules.get(&286090429).map(String::as_str),
        Some("RiskyPvP")
    );
}

// 3. Pairwise: F1 (PlaceId Auto-Profiles) x F4 (Full Portable Backup & Restore)
#[test]
fn t3_03_f01_f04_place_profile_rules_and_profiles_round_trip_backup() {
    let sandbox_a = QolTestSandbox::with_prefix("t3_03_a");
    let sandbox_b = QolTestSandbox::with_prefix("t3_03_b");
    let zip_path = sandbox_a.root().join("backup_f1_f4.zip");

    {
        let _harness_a = sandbox_a.enter_in_process_harness();
        let mut arena_cfg = AppConfig::default();
        arena_cfg.target_fps = 360;
        ProfileManager::save_profile_in(&sandbox_a.profiles_dir(), "Arena", &arena_cfg)
            .expect("save Arena profile");

        let mut cfg_val = default_config_json();
        merge_json_fields(
            &mut cfg_val,
            &[(
                "place_profile_rules",
                json!({"1818": "Arena", "4483381587": "Arena"}),
            )],
        );
        write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

        let cfg_a = AppConfig::load();
        let cfg_a_val = serde_json::to_value(&cfg_a).expect("serialize AppConfig A");
        assert_eq!(cfg_a_val["place_profile_rules"]["1818"], json!("Arena"));

        let export_sum = BackupManager::export_full_backup_in(
            &BackupPaths::from_live_paths(),
            &cfg_a,
            &AppState::default(),
            &zip_path,
        )
        .expect("export backup zip via BackupManager");
        assert_eq!(export_sum.profiles_count, 1);
    }

    {
        let _harness_b = sandbox_b.enter_in_process_harness();
        let (imported_cfg, _imported_state, import_sum) = BackupManager::import_full_backup_in(
            &BackupPaths::from_live_paths(),
            &AppConfig::default(),
            &zip_path,
        )
        .expect("import backup zip via BackupManager");
        assert_eq!(import_sum.profiles_count, 1);
        assert_eq!(
            ProfileManager::resolve_place_profile(&imported_cfg, Some(1818), false, false)
                .as_deref(),
            Some("Arena")
        );

        let restored_cfg = AppConfig::load();
        let restored_val = serde_json::to_value(&restored_cfg).expect("serialize restored AppConfig");
        assert_json_fields(
            &restored_val,
            &[(
                "place_profile_rules",
                json!({"1818": "Arena", "4483381587": "Arena"}),
            )],
        );
        let restored_prof = ProfileManager::load_profile_from(
            &sandbox_b.profiles_dir(),
            "Arena",
            &AppConfig::default(),
        )
        .expect("load restored Arena profile");
        assert_eq!(restored_prof.target_fps, 360);

        let ctx = create_headless_ctx();
        let mut win = MainWindow::new();
        let tab6 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num6, ctrl_modifiers());
        let frame = click_text_tall(&ctx, &mut win, &tab6, "Profiles & Backups");
        let rendered = extract_egui_texts(&frame);
        assert!(rendered.contains("Export Full Backup (.zip)..."));
        assert!(rendered.contains("Import Full Backup (.zip)..."));
    }
}

// 4. Pairwise: F1 (PlaceId Auto-Profiles) x F6 (System Tray Submenus)
#[test]
fn t3_04_f01_f06_tray_profile_switch_preserves_place_rules_and_listing() {
    let sandbox = QolTestSandbox::with_prefix("t3_04");
    let _harness = sandbox.enter_in_process_harness();

    let mut pvp = AppConfig::default();
    pvp.target_fps = UNLIMITED_FPS;
    ProfileManager::save_profile_in(&sandbox.profiles_dir(), "PvP", &pvp).expect("save PvP");

    let mut afk = AppConfig::default();
    BuiltInPreset::AfkLowPower.apply_to_config(&mut afk);
    ProfileManager::save_profile_in(&sandbox.profiles_dir(), "LowPower", &afk)
        .expect("save LowPower");

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[("place_profile_rules", json!({"1818": "PvP"}))],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let profiles = ProfileManager::list_profiles_in(&sandbox.profiles_dir());
    assert_eq!(profiles, vec!["LowPower".to_string(), "PvP".to_string()]);

    let cfg = AppConfig::load();
    let model = TrayCompanion::build_dynamic_menu_model(&cfg, &AppState::default(), &profiles);
    assert!(model.profiles.iter().any(|p| p.label == "LowPower"));
    assert!(model.profiles.iter().any(|p| p.label == "PvP"));
    assert!(model.profiles.iter().any(|p| p.label.starts_with("Preset:")));

    let msg = TrayCompanion::apply_profile_action(&TrayProfileAction::SavedProfile(
        "LowPower".to_string(),
    ))
    .expect("tray profile switch to LowPower");
    assert!(msg.contains("LowPower"));

    let after = AppConfig::load();
    assert_eq!(after.target_fps, 30);
    let out = serde_json::to_value(&after).expect("serialize AppConfig");
    assert_eq!(out["place_profile_rules"]["1818"], json!("PvP"));
}

// 5. Pairwise: F2 (Safe Mode Launch) x F3 (Pre-Launch Crash Doctor Guard)
#[test]
fn t3_05_f02_f03_safe_mode_leaves_conflicting_saved_config_untouched() {
    let sandbox = QolTestSandbox::with_prefix("t3_05");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg_val = default_config_json();
    let conflicting_flags = json!({
        "FFlagDebugGraphicsPreferVulkan": "True",
        "FFlagDebugGraphicsPreferD3D11": "True",
        "FFlagDebugGraphicsPreferOpenGL": "True"
    });
    merge_json_fields(
        &mut cfg_val,
        &[("custom_flags", conflicting_flags.clone())],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write conflicting config");

    let parsed = AppConfig::load();
    let raw_flags = serde_json::to_string_pretty(&parsed.custom_flags).unwrap();
    let diag = CrashDoctor::diagnose_with_cached_log_crash(&parsed, Some(&raw_flags), None);
    assert!(diag
        .issues
        .iter()
        .any(|i| i.severity == DiagnosticSeverity::CriticalCrashRisk));

    // Safe mode deploys clean default flags to version dir without overwriting saved config.json
    let ver_dir = sandbox.create_fake_player_version("version-t3-05");
    let safe_cfg = AppConfig::default();
    FastFlagManager::apply_to_version(&ver_dir, &safe_cfg).expect("apply default safe flags");
    let deployed = fs::read_to_string(ver_dir.join("ClientSettings").join("ClientAppSettings.json"))
        .expect("read deployed flags");
    let deployed_val: Value =
        serde_json::from_str(&FastFlagManager::strip_json_comments(&deployed)).unwrap();
    assert!(deployed_val.get("FFlagDebugGraphicsPreferOpenGL").is_none());
    assert_ne!(deployed_val.get("FFlagDebugGraphicsPreferVulkan"), Some(&json!("True")));

    // Safe mode clears deployed ClientAppSettings.json without touching saved conflicting config.json
    FastFlagManager::apply_to_version(&ver_dir, &parsed).expect("deploy conflicting flags");
    assert!(ver_dir
        .join("ClientSettings")
        .join("ClientAppSettings.json")
        .is_file());
    FastFlagManager::clear_version_flags_for_safe_mode(&ver_dir, false, &parsed)
        .expect("clear flags in safe mode");
    AssetModManager::strip_mods_for_safe_mode(&ver_dir).expect("strip mods in safe mode");
    assert!(!ver_dir
        .join("ClientSettings")
        .join("ClientAppSettings.json")
        .exists());

    let reloaded = AppConfig::load();
    assert_eq!(
        reloaded.custom_flags.get("FFlagDebugGraphicsPreferOpenGL"),
        Some(&json!("True"))
    );
    assert_eq!(
        reloaded.custom_flags.get("FFlagDebugGraphicsPreferVulkan"),
        Some(&json!("True"))
    );
    assert!(
        !CrashDoctor::diagnose_prelaunch_critical_flags(&reloaded, None).is_empty(),
        "Non-safe-mode CrashDoctor check must still report critical risk on untouched config"
    );
}

// 6. Pairwise: F2 (Safe Mode Launch) x F5 (Auto-Pin / 1-Click Rollback)
#[test]
fn t3_06_f02_f05_safe_mode_preserves_pinned_and_previous_player_version() {
    let sandbox = QolTestSandbox::with_prefix("t3_06");
    let _harness = sandbox.enter_in_process_harness();

    let ver_curr = sandbox.create_fake_player_version("version-curr-t306");
    let ver_prev = sandbox.create_fake_player_version("version-prev-t306");
    let ver_pin = sandbox.create_fake_player_version("version-pin-t306");
    let studio_dir = sandbox.roblox_versions_dir().join("RobloxStudio");
    fs::create_dir_all(&studio_dir).unwrap();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("auto_pin_on_update", json!(true)),
            ("pinned_player_version", json!("version-pin-t306")),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let mut state_val = default_state_json();
    merge_json_fields(
        &mut state_val,
        &[
            ("cached_version_guid", json!("version-curr-t306")),
            ("previous_player_version", json!("version-prev-t306")),
        ],
    );
    write_json_file(&Paths::state_file(), &state_val).expect("write state.json");

    let cfg = AppConfig::load();
    let cfg_out = serde_json::to_value(&cfg).unwrap();
    assert_json_fields(
        &cfg_out,
        &[
            ("auto_pin_on_update", json!(true)),
            ("pinned_player_version", json!("version-pin-t306")),
        ],
    );
    let state = AppState::load_raw();
    let state_out = serde_json::to_value(&state).unwrap();
    assert_json_fields(
        &state_out,
        &[
            ("cached_version_guid", json!("version-curr-t306")),
            ("previous_player_version", json!("version-prev-t306")),
        ],
    );

    let pruned = RobloxUpdater::prune_old_player_versions_in(
        &sandbox.roblox_versions_dir(),
        Some("version-pin-t306"),
        Some("version-curr-t306"),
    )
    .expect("prune player versions");
    assert_eq!(pruned, (0, 0));
    assert!(ver_curr.join("AppSettings.xml").is_file());
    assert!(ver_prev.join("AppSettings.xml").is_file());
    assert!(ver_pin.join("AppSettings.xml").is_file());
    assert!(studio_dir.is_dir());
    assert!(!ver_curr.join("RobloxPlayerBeta.exe").exists());
    assert!(!ver_prev.join("RobloxPlayerBeta.exe").exists());

    let help = run_oxidestrap_cli(&sandbox, &["--help"]).expect("cli --help");
    assert!(help.success && help.stdout.contains("--safe-mode"));

    let mut upd_state = state.clone();
    RobloxUpdater::record_previous_player_version_on_update(
        &mut upd_state,
        Some("version-prev-t306"),
        "version-curr-t306",
        true,
    );
    assert_eq!(
        upd_state.previous_player_version.as_deref(),
        Some("version-prev-t306")
    );
    let preserved = RobloxUpdater::prune_old_player_versions_preserving_in(
        &sandbox.roblox_versions_dir(),
        Some("version-pin-t306"),
        Some("version-curr-t306"),
        Some("version-prev-t306"),
    )
    .expect("prune preserving previous build");
    assert_eq!(preserved, (0, 0));

    let mut rb_cfg = cfg.clone();
    let rb_outcome = RobloxUpdater::rollback_to_previous_player_version_in(
        &sandbox.roblox_versions_dir(),
        &mut rb_cfg,
        &mut upd_state,
        false,
    )
    .expect("rollback without exe returns NeedsDownload");
    assert_eq!(
        rb_outcome,
        PlayerRollbackOutcome::NeedsDownload {
            target_version: "version-prev-t306".to_string()
        }
    );

    FastFlagManager::clear_version_flags_for_safe_mode(&ver_curr, false, &cfg)
        .expect("safe mode clear flags");
    AssetModManager::strip_mods_for_safe_mode(&ver_curr).expect("safe mode strip mods");

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab7 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num7, ctrl_modifiers());
    let frame = click_text_tall(&ctx, &mut win, &tab7, "Versions & Rollback");
    assert!(
        extract_egui_texts(&frame).contains("Rollback to Previous Build")
            || extract_egui_texts(&frame).contains("Re-download & Rollback"),
        "Setup & Maintenance -> Versions & Rollback must render 1-click Rollback button"
    );

    // Config and state fields survive untouched
    assert_eq!(
        serde_json::to_value(&AppConfig::load()).unwrap()["pinned_player_version"],
        json!("version-pin-t306")
    );
    assert_eq!(
        serde_json::to_value(&AppState::load_raw()).unwrap()["previous_player_version"],
        json!("version-prev-t306")
    );
}

// 7. Pairwise: F2 (Safe Mode Launch) x F16 (Mod Pack Priority & Conflict Winner)
#[test]
fn t3_07_f02_f16_safe_mode_leaves_prioritized_mod_packs_intact() {
    let sandbox = QolTestSandbox::with_prefix("t3_07");
    let _harness = sandbox.enter_in_process_harness();

    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "PackA",
        &[("textures/sky.png", b"sky_a_bytes")],
    );
    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "PackB",
        &[("textures/sky.png", b"sky_b_bytes")],
    );

    let ver_dir = sandbox.create_fake_player_version("version-t3-07");
    let sky_target = ver_dir.join("content").join("textures").join("sky.png");
    fs::create_dir_all(sky_target.parent().unwrap()).unwrap();
    fs::write(&sky_target, b"vanilla_sky").unwrap();

    // Order 1: ["PackA", "PackB"]
    let mut cfg1_val = default_config_json();
    merge_json_fields(&mut cfg1_val, &[("mod_pack_order", json!(["PackA", "PackB"]))]);
    write_json_file(&Paths::config_file(), &cfg1_val).expect("write config 1");
    let cfg1 = AppConfig::load();
    let (packs, conflicts) = AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &cfg1);
    assert_eq!(packs.len(), 2);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].rel_path, "textures/sky.png");
    AssetModManager::apply_mods(&ver_dir, &cfg1).expect("apply mods order 1");
    let deployed_1 = fs::read(&sky_target).unwrap();

    // Order 2 (swapped): ["PackB", "PackA"]
    let mut cfg2_val = default_config_json();
    merge_json_fields(&mut cfg2_val, &[("mod_pack_order", json!(["PackB", "PackA"]))]);
    write_json_file(&Paths::config_file(), &cfg2_val).expect("write config 2");
    let cfg2 = AppConfig::load();
    AssetModManager::apply_mods(&ver_dir, &cfg2).expect("apply mods order 2");
    let deployed_2 = fs::read(&sky_target).unwrap();

    assert_ne!(
        deployed_1, deployed_2,
        "Swapping mod_pack_order must flip the winning deployed texture"
    );
    assert!(ver_dir
        .join(".oxidestrap_vanilla_backup")
        .join("textures")
        .join("sky.png")
        .is_file());

    // Safe Mode strips deployed mods non-destructively without touching pack sources or mod_pack_order
    AssetModManager::strip_mods_for_safe_mode(&ver_dir).expect("safe mode strip mods");
    assert_eq!(fs::read(&sky_target).unwrap(), b"vanilla_sky");
    assert!(!ver_dir.join(".oxidestrap_vanilla_backup").exists());

    assert_eq!(
        fs::read(
            sandbox
                .mod_packs_dir()
                .join("PackA")
                .join("content")
                .join("textures")
                .join("sky.png")
        )
        .unwrap(),
        b"sky_a_bytes"
    );
    assert_eq!(
        serde_json::to_value(&AppConfig::load()).unwrap()["mod_pack_order"],
        json!(["PackB", "PackA"])
    );
}

// 8. Pairwise: F2 (Safe Mode Launch) x F18 (Auto Cache & Selective Clean)
#[test]
fn t3_08_f02_f18_safe_mode_plus_cleaner_preserves_appsettings_and_config() {
    let sandbox = QolTestSandbox::with_prefix("t3_08");
    let _harness = sandbox.enter_in_process_harness();

    let ver_dir = sandbox.create_fake_player_version("version-t3-08");
    let http_file = sandbox.roblox_dir().join("http").join("asset.bin");
    fs::create_dir_all(http_file.parent().unwrap()).unwrap();
    fs::write(&http_file, vec![0xAA; 2048]).unwrap();
    let dmp_file = sandbox.roblox_dir().join("crash.dmp");
    fs::write(&dmp_file, vec![0xBB; 1024]).unwrap();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("target_fps", json!(144)),
            ("clean_logs", json!(true)),
            ("clean_http_cache", json!(true)),
            ("clean_crash_dumps", json!(true)),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let cfg = AppConfig::load();
    let cfg_out = serde_json::to_value(&cfg).unwrap();
    assert_json_fields(
        &cfg_out,
        &[
            ("clean_logs", json!(true)),
            ("clean_http_cache", json!(true)),
            ("clean_crash_dumps", json!(true)),
        ],
    );

    FastFlagManager::apply_to_version(&ver_dir, &cfg).expect("apply version flags");

    let dmp_only_opts = CleanOptions {
        clean_logs: false,
        clean_http_cache: false,
        clean_crash_dumps: true,
        log_retention_days: 7,
    };
    let selective_report =
        RobloxCleaner::analyze_selective(Some(&sandbox.roblox_dir()), dmp_only_opts);
    assert_eq!(selective_report.crash_dump_count, 1);
    assert_eq!(selective_report.http_cache_count, 0);
    let selective_res =
        RobloxCleaner::clean_selective(Some(&sandbox.roblox_dir()), dmp_only_opts);
    assert_eq!(selective_res.files_deleted, 1);
    assert!(!dmp_file.exists());
    assert!(
        http_file.is_file(),
        "Selective clean with clean_http_cache=false must preserve HTTP cache"
    );

    let mut auto_cfg = cfg.clone();
    auto_cfg.auto_clean_on_launch = true;
    assert!(
        RobloxCleaner::run_auto_clean_on_launch(None, &auto_cfg).is_none(),
        "Auto-clean with base_dir=None must short-circuit under test harness"
    );
    let auto_res = RobloxCleaner::run_auto_clean_on_launch(Some(&sandbox.roblox_dir()), &auto_cfg)
        .expect("auto-clean on launch with explicit sandbox dir");
    assert!(auto_res.files_deleted >= 1);
    assert!(!http_file.exists());

    fs::write(&dmp_file, vec![0xCC; 512]).unwrap();
    let cfg_res = RobloxCleaner::clean_with_config(Some(&sandbox.roblox_dir()), &cfg);
    assert_eq!(cfg_res.files_deleted, 1);
    assert!(!dmp_file.exists());
    assert!(ver_dir.join("AppSettings.xml").is_file());
    assert!(ver_dir
        .join("ClientSettings")
        .join("ClientAppSettings.json")
        .is_file());

    let help = run_oxidestrap_cli(&sandbox, &["--help"]).expect("cli --help");
    assert!(help.success && help.stdout.contains("--safe-mode"));

    FastFlagManager::clear_version_flags_for_safe_mode(&ver_dir, false, &cfg)
        .expect("safe mode clear flags");
    AssetModManager::strip_mods_for_safe_mode(&ver_dir).expect("safe mode strip mods");
    assert!(!ver_dir
        .join("ClientSettings")
        .join("ClientAppSettings.json")
        .exists());
    assert!(ver_dir.join("AppSettings.xml").is_file());
    assert_eq!(AppConfig::load().target_fps, 144);
}

// 9. Pairwise: F3 (Crash Doctor) x F13 (JSON Undo/Redo & Import Diff)
#[test]
fn t3_09_f03_f13_crash_doctor_repair_and_json_import_diff_undo_snapshot() {
    let baseline = json!({"DFIntTaskSchedulerTargetFps": 144, "FFlagDisablePostFx": "True"});
    let base_text = serde_json::to_string_pretty(&baseline).unwrap();

    let imported = json!({
        "FFlagDebugGraphicsPreferOpenGL": "True",
        "FFlagDebugDisableGpuCrashHandling": "True",
        "DFIntTaskSchedulerTargetFps": 240
    });
    let import_text = serde_json::to_string_pretty(&imported).unwrap();

    let mut history = FastFlagUndoHistory::new(base_text.clone());
    let diff = FastFlagManager::preview_import_merge(&base_text, &import_text)
        .expect("preview import diff");
    assert_eq!(diff.imported_count, 3);
    assert_eq!(
        diff.added.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(),
        vec![
            "FFlagDebugDisableGpuCrashHandling".to_string(),
            "FFlagDebugGraphicsPreferOpenGL".to_string(),
        ]
    );
    assert_eq!(diff.modified.len(), 1);
    assert_eq!(diff.modified[0].key, "DFIntTaskSchedulerTargetFps");

    let mut merged_text = diff.merged_json.clone();
    assert!(history.record(&merged_text));

    let mut cfg = AppConfig::default();
    let critical = CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, Some(&merged_text));
    assert!(!critical.is_empty());

    let repair = CrashDoctor::auto_repair(&mut cfg, &mut merged_text);
    assert!(repair.repaired_issues >= 2);
    assert!(!merged_text.contains("FFlagDebugGraphicsPreferOpenGL"));
    assert!(!merged_text.contains("FFlagDebugDisableGpuCrashHandling"));
    assert!(history.record(&merged_text));

    // Undo back through repair and import snapshots restores original 144 FPS
    let pre_repair = history.undo().expect("undo repair").to_string();
    assert!(pre_repair.contains("FFlagDebugGraphicsPreferOpenGL"));
    let pre_import = history.undo().expect("undo import").to_string();
    let restored: Value = serde_json::from_str(&FastFlagManager::strip_json_comments(&pre_import))
        .expect("parse undo snapshot");
    assert_eq!(restored["DFIntTaskSchedulerTargetFps"], json!(144));
    assert!(history.redo().is_some());
}

// 10. Pairwise: F3 (Crash Doctor) x F14 (Studio <-> Player FastFlag Sync)
#[test]
fn t3_10_f03_f14_crash_doctor_clean_flags_sync_safely_to_studio() {
    let sandbox = QolTestSandbox::with_prefix("t3_10");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg = AppConfig::default();
    let mut raw = serde_json::to_string_pretty(&json!({
        "FFlagDebugGraphicsPreferVulkan": "True",
        "FFlagDebugGraphicsDisableVulkan": "True",
        "FFlagDebugGraphicsDisableDirect3D11": "True",
        "FFlagHandleAltEnterFullscreenManually": "False",
        "DFIntTaskSchedulerTargetFps": 165
    }))
    .unwrap();

    let repair = CrashDoctor::auto_repair(&mut cfg, &mut raw);
    assert!(repair.repaired_issues >= 1);

    let stripped = FastFlagManager::strip_json_comments(&raw);
    let player_map: Map<String, Value> = serde_json::from_str(&stripped).unwrap();
    let mut studio_map: Map<String, Value> = Map::new();
    let diff = FastFlagManager::compute_player_studio_diff(&player_map, &studio_map, None);
    assert!(diff.excluded_for_studio_count >= 2);

    let sync_p2s = FastFlagManager::sync_player_to_studio_map(&player_map, &mut studio_map, None);
    assert!(sync_p2s
        .skipped_incompatible
        .iter()
        .any(|(k, _)| k == "FFlagDebugGraphicsDisableDirect3D11"));
    assert!(sync_p2s
        .skipped_incompatible
        .iter()
        .any(|(k, _)| k == "FFlagHandleAltEnterFullscreenManually"));

    let sanitized_json = serde_json::to_string_pretty(&Value::Object(studio_map)).unwrap();
    let (_, studio_path) = FastFlagManager::save_studio_from_json(
        &sanitized_json,
        &mut cfg,
        Some(&sandbox.roblox_studio_dir()),
    )
    .expect("save studio flags");
    assert!(studio_path.is_file());

    let (live_json, _) =
        FastFlagManager::get_live_studio_flags_json(&cfg, Some(&sandbox.roblox_studio_dir()));
    let live_studio: Value = serde_json::from_str(&live_json).unwrap();
    assert!(live_studio.get("FFlagDebugGraphicsDisableDirect3D11").is_none());
    assert!(live_studio.get("FFlagHandleAltEnterFullscreenManually").is_none());
    assert!(live_studio.get("FFlagDebugGraphicsPreferVulkan").is_none());
    assert_eq!(live_studio["DFIntTaskSchedulerTargetFps"], json!(165));

    // Reverse Studio -> Player sync preserves Player-specific flags and excludes Studio-only keys
    let player_dir = sandbox.create_fake_player_version("version-t3-10-player");
    let studio_source: Map<String, Value> = serde_json::from_str(
        r#"{"DFIntTaskSchedulerTargetFps": 165, "FFlagDisablePostFx": "True", "FFlagStudioRibbonV2": "True"}"#,
    )
    .unwrap();
    let mut player_dest: Map<String, Value> = serde_json::from_str(
        r#"{"FFlagPlayerExclusive": "True", "DFIntTaskSchedulerTargetFps": 144}"#,
    )
    .unwrap();
    let sync_s2p =
        FastFlagManager::sync_studio_to_player_map(&studio_source, &mut player_dest, None, None);
    assert!(sync_s2p
        .skipped_incompatible
        .iter()
        .any(|(k, _)| k == "FFlagStudioRibbonV2"));
    let player_merged = serde_json::to_string_pretty(&Value::Object(player_dest)).unwrap();
    let (_, player_path) =
        FastFlagManager::save_from_json(&player_merged, &mut cfg, Some(&player_dir))
            .expect("save player flags");
    let player_disk: Value = serde_json::from_str(&FastFlagManager::strip_json_comments(
        &fs::read_to_string(&player_path).unwrap(),
    ))
    .unwrap();
    assert_eq!(player_disk["FFlagPlayerExclusive"], json!("True"));
    assert_eq!(player_disk["FFlagDisablePostFx"], json!("True"));
    assert_eq!(player_disk["DFIntTaskSchedulerTargetFps"], json!(165));
    assert!(player_disk.get("FFlagStudioRibbonV2").is_none());

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab2 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num2, ctrl_modifiers());
    assert!(extract_egui_texts(&tab2).contains("Studio <-> Player Sync & Diff"));
}

// 11. Pairwise: F4 (Portable Backup) x F16 (Mod Pack Priority & Conflict Winner)
#[test]
fn t3_11_f04_f16_backup_round_trips_mod_packs_order_and_conflicts() {
    let sandbox_a = QolTestSandbox::with_prefix("t3_11_a");
    let sandbox_b = QolTestSandbox::with_prefix("t3_11_b");
    let zip_path = sandbox_a.root().join("backup_f4_f16.zip");

    {
        let _harness_a = sandbox_a.enter_in_process_harness();
        create_mod_pack(
            &sandbox_a.mod_packs_dir(),
            "PackAlpha",
            &[("textures/hud.png", b"alpha_bytes")],
        );
        create_mod_pack(
            &sandbox_a.mod_packs_dir(),
            "PackBeta",
            &[("textures/hud.png", b"beta_bytes")],
        );

        let mut cfg_val = default_config_json();
        merge_json_fields(
            &mut cfg_val,
            &[
                ("mod_pack_order", json!(["PackBeta", "PackAlpha"])),
                ("disabled_mod_packs", json!(["PackAlpha"])),
            ],
        );
        write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

        let cfg_a = AppConfig::load();
        let export_sum = BackupManager::export_full_backup_in(
            &BackupPaths::from_live_paths(),
            &cfg_a,
            &AppState::default(),
            &zip_path,
        )
        .expect("export backup zip via BackupManager");
        assert!(export_sum.mod_files_count >= 2);
    }

    {
        let _harness_b = sandbox_b.enter_in_process_harness();
        let (_, _, import_sum) = BackupManager::import_full_backup_in(
            &BackupPaths::from_live_paths(),
            &AppConfig::default(),
            &zip_path,
        )
        .expect("import backup zip via BackupManager");
        assert!(import_sum.mod_files_count >= 2);

        let mut restored_cfg = AppConfig::load();
        let restored_val = serde_json::to_value(&restored_cfg).unwrap();
        assert_json_fields(
            &restored_val,
            &[
                ("mod_pack_order", json!(["PackBeta", "PackAlpha"])),
                ("disabled_mod_packs", json!(["PackAlpha"])),
            ],
        );

        let (packs, conflicts) =
            AssetModManager::scan_mod_packs_in(&sandbox_b.mod_packs_dir(), &restored_cfg);
        assert_eq!(packs.len(), 2);
        assert!(conflicts.is_empty(), "PackAlpha is disabled so no active conflict");

        // Re-enable PackAlpha, verify conflict winner + Move Up/Down reordering flips deployed winner
        restored_cfg.disabled_mod_packs.clear();
        AssetModManager::sync_mod_pack_order_in(&sandbox_b.mod_packs_dir(), &mut restored_cfg);
        let (_, conflicts_1) =
            AssetModManager::scan_mod_packs_in(&sandbox_b.mod_packs_dir(), &restored_cfg);
        assert_eq!(conflicts_1.len(), 1);
        assert_eq!(conflicts_1[0].winner(), Some("PackBeta"));

        let ver_b = sandbox_b.create_fake_player_version("version-t3-11");
        AssetModManager::apply_mods(&ver_b, &restored_cfg).expect("apply order 1");
        let deployed_1 = fs::read(ver_b.join("content").join("textures").join("hud.png")).unwrap();
        assert_eq!(deployed_1, b"beta_bytes");

        assert!(AssetModManager::move_mod_pack_in(
            &sandbox_b.mod_packs_dir(),
            &mut restored_cfg,
            "PackAlpha",
            -1
        ));
        let (_, conflicts_2) =
            AssetModManager::scan_mod_packs_in(&sandbox_b.mod_packs_dir(), &restored_cfg);
        assert_eq!(conflicts_2[0].winner(), Some("PackAlpha"));
        AssetModManager::apply_mods(&ver_b, &restored_cfg).expect("apply order 2");
        let deployed_2 = fs::read(ver_b.join("content").join("textures").join("hud.png")).unwrap();
        assert_eq!(deployed_2, b"alpha_bytes");
        assert_ne!(deployed_1, deployed_2);
    }
}

// 12. Pairwise: F4 (Portable Backup) x F17 (.zip Mod Pack Import & Zip-Slip Guard)
#[test]
fn t3_12_f04_f17_zip_imported_mod_pack_archived_and_zip_slip_blocked() {
    let sandbox_a = QolTestSandbox::with_prefix("t3_12_a");
    let sandbox_b = QolTestSandbox::with_prefix("t3_12_b");
    let backup_zip = sandbox_a.root().join("full_backup.zip");

    let evil_zip = sandbox_a.root().join("evil_pack.zip");
    create_zip_slip_fixture(
        &evil_zip,
        &[("../outside.txt", b"bad"), ("..\\win_bad.txt", b"bad2")],
        &[("content/textures/ok.png", b"ok")],
    )
    .expect("create evil zip");

    {
        let _harness_a = sandbox_a.enter_in_process_harness();
        assert!(
            AssetModManager::import_mod_pack_from_zip_in(&sandbox_a.mod_packs_dir(), &evil_zip)
                .is_err(),
            "AssetModManager::import_mod_pack_from_zip_in must reject Zip-Slip archive"
        );
        assert!(
            BackupManager::import_full_backup_in(
                &BackupPaths::from_live_paths(),
                &AppConfig::default(),
                &evil_zip,
            )
            .is_err(),
            "BackupManager::import_full_backup_in must reject Zip-Slip archive"
        );

        let clean_zip = sandbox_a.root().join("CleanSkin.zip");
        create_zip_fixture(
            &clean_zip,
            &[("CleanSkin/content/textures/ui.png", b"png_payload")],
        )
        .expect("create clean pack zip");

        let imported_pack =
            AssetModManager::import_mod_pack_from_zip_in(&sandbox_a.mod_packs_dir(), &clean_zip)
                .expect("import CleanSkin.zip via AssetModManager");
        assert_eq!(imported_pack.name, "CleanSkin");

        let (packs_a, _) =
            AssetModManager::scan_mod_packs_in(&sandbox_a.mod_packs_dir(), &AppConfig::default());
        assert_eq!(packs_a.len(), 1);
        assert_eq!(packs_a[0].name, "CleanSkin");

        let mut cfg_val = default_config_json();
        merge_json_fields(&mut cfg_val, &[("target_fps", json!(165))]);
        write_json_file(&Paths::config_file(), &cfg_val).unwrap();
        let cfg_a = AppConfig::load();

        let export_sum = BackupManager::export_full_backup_in(
            &BackupPaths::from_live_paths(),
            &cfg_a,
            &AppState::default(),
            &backup_zip,
        )
        .expect("export backup via BackupManager");
        assert!(export_sum.mod_files_count >= 1);
    }

    {
        let _harness_b = sandbox_b.enter_in_process_harness();
        assert!(
            BackupManager::import_full_backup_in(
                &BackupPaths::from_live_paths(),
                &AppConfig::default(),
                &evil_zip,
            )
            .is_err(),
            "Backup restore in sandbox B must reject Zip-Slip payload"
        );

        let (_, _, import_sum) = BackupManager::import_full_backup_in(
            &BackupPaths::from_live_paths(),
            &AppConfig::default(),
            &backup_zip,
        )
        .expect("import backup via BackupManager");
        assert!(import_sum.mod_files_count >= 1);

        let cfg_b = AppConfig::load();
        assert_eq!(cfg_b.target_fps, 165);
        let (packs_b, _) = AssetModManager::scan_mod_packs_in(&sandbox_b.mod_packs_dir(), &cfg_b);
        assert_eq!(packs_b.len(), 1);
        assert_eq!(packs_b[0].name, "CleanSkin");

        let ver_dir_b = sandbox_b.create_fake_player_version("version-t3-12-b");
        AssetModManager::apply_mods(&ver_dir_b, &cfg_b).expect("apply restored pack");
        assert_eq!(
            fs::read(ver_dir_b.join("content").join("textures").join("ui.png")).unwrap(),
            b"png_payload"
        );

        let ctx = create_headless_ctx();
        let mut win = MainWindow::new();
        let tab4 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num4, ctrl_modifiers());
        let packs = click_text_tall(&ctx, &mut win, &tab4, "Mod Packs");
        assert!(extract_egui_texts(&packs).contains("Import .zip Pack..."));
    }
}

// 13. Pairwise: F4 (Portable Backup) x F19 (Server History >25, Ping & Visit Stats)
#[test]
fn t3_13_f04_f19_backup_preserves_full_server_history_stats_favorites_notes() {
    let sandbox_a = QolTestSandbox::with_prefix("t3_13_a");
    let sandbox_b = QolTestSandbox::with_prefix("t3_13_b");
    let zip_path = sandbox_a.root().join("backup_f4_f19.zip");

    {
        let _harness_a = sandbox_a.enter_in_process_harness();
        write_json_file(&Paths::config_file(), &default_config_json()).expect("write config.json");

        let mut entries = Vec::new();
        for i in 0..32u64 {
            let mut e = server_history_entry_json(
                Some(10_000 + i),
                Some(&format!("job-{:02}", i)),
                &format!("128.116.50.{}", (i % 200) + 1),
                "Ashburn, US",
                Some((20 + i * 4) as u32),
                1_700_000_000 + i,
            );
            merge_json_fields(
                &mut e,
                &[
                    ("visit_count", json!(i + 1)),
                    ("best_ping_ms", json!(18 + i)),
                ],
            );
            entries.push(e);
        }

        let mut state_val = default_state_json();
        merge_json_fields(
            &mut state_val,
            &[
                ("server_history", Value::Array(entries)),
                ("favorite_servers", json!(["job:job-00", "job:job-31"])),
                ("server_notes", json!({"job:job-31": "Tournament host"})),
            ],
        );
        write_json_file(&Paths::state_file(), &state_val).expect("write state.json");

        let state_a = AppState::load_raw();
        let export_sum = BackupManager::export_full_backup_in(
            &BackupPaths::from_live_paths(),
            &AppConfig::load(),
            &state_a,
            &zip_path,
        )
        .expect("export backup zip via BackupManager");
        assert_eq!(export_sum.server_history_count, 32);
        assert_eq!(export_sum.favorite_servers_count, 2);
        assert_eq!(export_sum.server_notes_count, 1);
    }

    {
        let _harness_b = sandbox_b.enter_in_process_harness();
        let (_, _, import_sum) = BackupManager::import_full_backup_in(
            &BackupPaths::from_live_paths(),
            &AppConfig::default(),
            &zip_path,
        )
        .expect("import backup zip via BackupManager");
        assert_eq!(import_sum.server_history_count, 32);

        let state = AppState::load_raw();
        assert_eq!(
            state.server_history.len(),
            32,
            "Restored AppState must retain all 32 server_history entries (>25)"
        );
        assert!(state.favorite_servers.contains("job:job-31"));
        assert_eq!(
            state.server_notes.get("job:job-31").map(String::as_str),
            Some("Tournament host")
        );

        let val = serde_json::to_value(&state).unwrap();
        assert_eq!(val["server_history"][31]["visit_count"], json!(32));
        assert_eq!(val["server_history"][31]["best_ping_ms"], json!(49));
        assert_eq!(state.server_history[31].visit_count, 32);
        assert_eq!(state.server_history[31].best_ping_ms, Some(49));

        let filtered_favs = sort_and_filter_server_history_with_filters(
            &state.server_history,
            &state,
            "",
            ServerHistorySort::LowestPing,
            false,
            true,
            Some(200),
        );
        assert_eq!(filtered_favs.len(), 2);
        assert_eq!(filtered_favs[0].job_id.as_deref(), Some("job-00"));
        assert_eq!(filtered_favs[1].job_id.as_deref(), Some("job-31"));
    }
}

// 14. Pairwise: F4 (Portable Backup) x F20 (Server History Export & Flexible Link Copy)
#[test]
fn t3_14_f04_f20_restored_server_history_exports_links_and_csv() {
    let sandbox_a = QolTestSandbox::with_prefix("t3_14_a");
    let sandbox_b = QolTestSandbox::with_prefix("t3_14_b");
    let zip_path = sandbox_a.root().join("backup_f4_f20.zip");

    {
        let _harness_a = sandbox_a.enter_in_process_harness();
        write_json_file(&Paths::config_file(), &default_config_json()).expect("write config.json");

        let mut e = server_history_entry_json(
            Some(286090429),
            Some("srv-abc-777"),
            "128.116.50.88",
            "Tokyo, JP",
            Some(42),
            1_700_000_500,
        );
        merge_json_fields(&mut e, &[("game_name", json!("Arsenal, \"Ranked\""))]);

        let mut state_val = default_state_json();
        merge_json_fields(
            &mut state_val,
            &[
                ("server_history", json!([e])),
                ("favorite_servers", json!(["job:srv-abc-777"])),
            ],
        );
        write_json_file(&Paths::state_file(), &state_val).expect("write state.json");

        let state_a = AppState::load_raw();
        let export_sum = BackupManager::export_full_backup_in(
            &BackupPaths::from_live_paths(),
            &AppConfig::load(),
            &state_a,
            &zip_path,
        )
        .expect("export backup zip via BackupManager");
        assert_eq!(export_sum.server_history_count, 1);
        assert_eq!(export_sum.favorite_servers_count, 1);
    }

    {
        let _harness_b = sandbox_b.enter_in_process_harness();
        let (_, _, import_sum) = BackupManager::import_full_backup_in(
            &BackupPaths::from_live_paths(),
            &AppConfig::default(),
            &zip_path,
        )
        .expect("import backup zip via BackupManager");
        assert_eq!(import_sum.server_history_count, 1);

        let restored_state = AppState::load_raw();
        assert_eq!(restored_state.server_history.len(), 1);
        let entry = &restored_state.server_history[0];
        let pid = entry.place_id.unwrap();
        let jid = entry.job_id.as_deref().unwrap();

        let deep = TrayCompanion::format_join_uri(pid, Some(jid));
        assert_eq!(
            deep,
            "roblox://experiences/start?placeId=286090429&gameInstanceId=srv-abc-777"
        );
        let pair = format_place_job_pair(pid, Some(jid));
        assert_eq!(pair, "286090429:srv-abc-777");
        assert_eq!(LaunchParams::parse_quick_join_input(&pair, None).unwrap(), deep);
        assert_eq!(entry.display_game_name(), "Arsenal, \"Ranked\"");
        assert_eq!(
            format_roblox_web_url(pid),
            "https://www.roblox.com/games/286090429"
        );
        assert_eq!(
            escape_csv_field("Arsenal, \"Ranked\""),
            "\"Arsenal, \"\"Ranked\"\"\""
        );

        let csv_out = export_server_history_csv(&restored_state, true, false);
        assert!(csv_out.contains("\r\n"));
        assert!(csv_out.contains("\"Arsenal, \"\"Ranked\"\"\""));
        assert!(csv_out.contains("https://www.roblox.com/games/286090429"));
        assert!(csv_out.contains("286090429:srv-abc-777"));

        let json_str = export_server_history_json(&restored_state, true, true)
            .expect("export restored history json");
        let json_val: Value = serde_json::from_str(&json_str).expect("valid exported json");
        assert_eq!(json_val["total_exported"], json!(1));
        assert_eq!(json_val["privacy_masked"], json!(true));
        assert_eq!(
            json_val["entries"][0]["server_ip"],
            json!("[Hidden by Privacy Mode]")
        );
        assert_eq!(
            json_val["entries"][0]["roblox_web_url"],
            json!("https://www.roblox.com/games/286090429")
        );
        assert_eq!(
            json_val["entries"][0]["place_job_pair"],
            json!("286090429:srv-abc-777")
        );

        let export_file = sandbox_b.root().join("export.csv");
        let written_rows =
            export_server_history_to_file(&export_file, &restored_state, false, false, true)
                .expect("write exported csv");
        assert_eq!(written_rows, 1);
        assert!(export_file.is_file());
    }
}

// 15. Pairwise: F5 (Auto-Pin / Rollback) x F18 (Auto Cache & Selective Clean)
#[test]
fn t3_15_f05_f18_cleaner_never_deletes_pinned_or_previous_player_versions() {
    let sandbox = QolTestSandbox::with_prefix("t3_15");
    let _harness = sandbox.enter_in_process_harness();

    let ver_curr = sandbox.create_fake_player_version("version-curr-t315");
    let ver_prev = sandbox.create_fake_player_version("version-prev-t315");
    let ver_pinned = sandbox.create_fake_player_version("version-pin-t315");

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("pinned_player_version", json!("version-pin-t315")),
            ("clean_logs", json!(true)),
            ("clean_http_cache", json!(true)),
            ("clean_crash_dumps", json!(true)),
            ("log_retention_days", json!(7)),
            ("auto_clean_on_launch", json!(true)),
            ("auto_clean_on_exit", json!(false)),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");
    let mut state_val = default_state_json();
    merge_json_fields(
        &mut state_val,
        &[
            ("cached_version_guid", json!("version-curr-t315")),
            ("previous_player_version", json!("version-prev-t315")),
        ],
    );
    write_json_file(&Paths::state_file(), &state_val).expect("write state.json");

    let cfg = AppConfig::load();
    let state = AppState::load_raw();
    let cfg_out = serde_json::to_value(&cfg).unwrap();
    assert_json_fields(
        &cfg_out,
        &[
            ("pinned_player_version", json!("version-pin-t315")),
            ("clean_logs", json!(true)),
            ("clean_http_cache", json!(true)),
            ("clean_crash_dumps", json!(true)),
            ("log_retention_days", json!(7)),
            ("auto_clean_on_launch", json!(true)),
            ("auto_clean_on_exit", json!(false)),
        ],
    );
    assert_eq!(
        serde_json::to_value(&state).unwrap()["previous_player_version"],
        json!("version-prev-t315")
    );

    fs::write(
        ver_prev.join("ClientSettings").join("ClientAppSettings.json"),
        r#"{"DFIntTaskSchedulerTargetFps":144}"#,
    )
    .unwrap();
    fs::create_dir_all(sandbox.roblox_dir().join("http")).unwrap();
    fs::write(sandbox.roblox_dir().join("http").join("old.tmp"), vec![1; 512]).unwrap();
    fs::write(sandbox.roblox_dir().join("crash.dmp"), vec![2; 512]).unwrap();
    let fresh_log = sandbox.roblox_logs_dir().join("fresh_t315.log");
    fs::write(&fresh_log, b"fresh log line\n").unwrap();

    assert!(!RobloxCleaner::is_safe_to_delete(&sandbox.roblox_versions_dir()));
    assert!(!RobloxCleaner::is_safe_to_delete(&ver_prev.join("AppSettings.xml")));
    assert!(!RobloxCleaner::is_safe_to_delete(
        &ver_prev.join("ClientSettings").join("ClientAppSettings.json")
    ));

    let pruned = RobloxUpdater::prune_old_player_versions_in(
        &sandbox.roblox_versions_dir(),
        Some("version-pin-t315"),
        Some("version-curr-t315"),
    )
    .expect("prune player versions");
    assert_eq!(pruned, (0, 0));

    let pre_report = RobloxCleaner::analyze_cache_with_config(Some(&sandbox.roblox_dir()), &cfg);
    assert!(pre_report.http_cache_count >= 1);
    assert!(pre_report.crash_dump_count >= 1);
    assert_eq!(pre_report.stale_log_count, 0);

    let dmp_only = RobloxCleaner::clean_selective(
        Some(&sandbox.roblox_dir()),
        CleanOptions {
            clean_logs: false,
            clean_http_cache: false,
            clean_crash_dumps: true,
            log_retention_days: 7,
        },
    );
    assert_eq!(dmp_only.files_deleted, 1);
    assert!(sandbox.roblox_dir().join("http").join("old.tmp").is_file());

    let res = RobloxCleaner::run_auto_clean_on_launch(Some(&sandbox.roblox_dir()), &cfg)
        .expect("auto_clean_on_launch should run with explicit sandbox dir");
    assert!(res.files_deleted >= 1);
    assert!(!sandbox.roblox_dir().join("http").join("old.tmp").exists());
    assert!(RobloxCleaner::run_auto_clean_on_exit(Some(&sandbox.roblox_dir()), &cfg).is_none());
    assert!(fresh_log.is_file());
    assert!(ver_curr.join("AppSettings.xml").is_file());
    assert!(ver_prev.join("AppSettings.xml").is_file());
    assert!(ver_pinned.join("AppSettings.xml").is_file());
    assert!(ver_prev
        .join("ClientSettings")
        .join("ClientAppSettings.json")
        .is_file());

    let mut upd_state = state.clone();
    RobloxUpdater::record_previous_player_version_on_update(
        &mut upd_state,
        Some("version-prev-t315"),
        "version-curr-t315",
        true,
    );
    assert_eq!(
        upd_state.previous_player_version.as_deref(),
        Some("version-prev-t315")
    );
    let preserved = RobloxUpdater::prune_old_player_versions_preserving_in(
        &sandbox.roblox_versions_dir(),
        Some("version-pin-t315"),
        Some("version-curr-t315"),
        Some("version-prev-t315"),
    )
    .expect("prune preserving previous build");
    assert_eq!(preserved, (0, 0));

    let mut rb_cfg = cfg.clone();
    let rb_outcome = RobloxUpdater::rollback_to_previous_player_version_in(
        &sandbox.roblox_versions_dir(),
        &mut rb_cfg,
        &mut upd_state,
        false,
    )
    .expect("rollback outcome without exe");
    assert_eq!(
        rb_outcome,
        PlayerRollbackOutcome::NeedsDownload {
            target_version: "version-prev-t315".to_string()
        }
    );

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab7 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num7, ctrl_modifiers());
    let ver_frame = click_text_tall(&ctx, &mut win, &tab7, "Versions & Rollback");
    let ver_txt = extract_egui_texts(&ver_frame);
    assert!(ver_txt.contains("Rollback to Previous Build") || ver_txt.contains("Re-download & Rollback"));

    let cache_frame = click_text_tall(&ctx, &mut win, &ver_frame, "Cache & Storage");
    let tab7_txt = extract_egui_texts(&cache_frame);
    assert!(tab7_txt.contains("Logs"));
    assert!(tab7_txt.contains("HTTP / Texture Cache"));
    assert!(tab7_txt.contains("Crash Dumps (.dmp/.mdmp)"));
    assert!(tab7_txt.contains("Auto-clean before Roblox launch"));
    assert!(tab7_txt.contains("Auto-clean after Roblox exit"));
}

// 16. Pairwise: F6 (Tray Submenus) x F7 (Start Tray Companion with Windows)
#[test]
fn t3_16_f06_f07_tray_autostart_config_and_cli_help_contract() {
    let sandbox = QolTestSandbox::with_prefix("t3_16");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg_val = default_config_json();
    merge_json_fields(&mut cfg_val, &[("close_to_tray", json!(true))]);
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded = AppConfig::load();
    assert!(loaded.close_to_tray);
    let out = serde_json::to_value(&loaded).unwrap();
    assert!(
        out.get("start_tray_with_windows").is_none(),
        "F7 single source of truth is HKCU Run registry, not AppConfig JSON"
    );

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

    let cli = run_oxidestrap_cli(&sandbox, &["--help"]).expect("cli --help");
    assert!(cli.success && cli.stdout.contains("--tray"));

    let fake_exe = sandbox.oxidestrap_dir().join("NonExistentTrayProbe.exe");
    assert!(!RegistryManager::is_registered(&fake_exe));
    assert!(!RegistryManager::is_tray_startup_enabled_in_subkey(
        r"Software\OxideStrapNonExistentProbe\Run"
    ));

    // Exercise isolated HKCU test subkey round-trip (cleaned up via RAII Drop)
    let reg_guard = IsolatedTrayRegGuard::new("qol_t3_16");
    let expected_cmd =
        RegistryManager::format_tray_startup_command(&exe_probe).expect("format cmd");
    RegistryManager::set_tray_startup_in_subkey(&reg_guard.sub_key, &exe_probe)
        .expect("enable tray startup in isolated test subkey");
    assert!(RegistryManager::is_tray_startup_enabled_in_subkey(
        &reg_guard.sub_key
    ));
    assert_eq!(
        RegistryManager::query_tray_startup_command_in_subkey(&reg_guard.sub_key).as_deref(),
        Some(expected_cmd.as_str())
    );
    RegistryManager::remove_tray_startup_in_subkey(&reg_guard.sub_key)
        .expect("remove tray startup in isolated test subkey");
    assert!(!RegistryManager::is_tray_startup_enabled_in_subkey(
        &reg_guard.sub_key
    ));

    let menu_model = TrayCompanion::build_dynamic_menu_model(&loaded, &AppState::default(), &[]);
    assert!(!menu_model.profiles.is_empty());
    let (_clean_res, clean_summary) =
        TrayCompanion::clean_cache_with_summary(Some(&sandbox.roblox_dir()));
    assert!(!clean_summary.is_empty());

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab8 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num8, ctrl_modifiers());
    assert!(extract_egui_texts(&tab8)
        .contains("Start Tray Companion automatically with Windows (Sign-in)"));
}

// 17. Pairwise: F6 (Tray Submenus) x F18 (Selective Clean)
#[test]
fn t3_17_f06_f18_tray_clean_cache_targets_sandbox_cache_safely() {
    let sandbox = QolTestSandbox::with_prefix("t3_17");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("clean_logs", json!(true)),
            ("clean_http_cache", json!(true)),
            ("clean_crash_dumps", json!(true)),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let cfg = AppConfig::load();
    let out = serde_json::to_value(&cfg).unwrap();
    assert_json_fields(
        &out,
        &[
            ("clean_logs", json!(true)),
            ("clean_http_cache", json!(true)),
            ("clean_crash_dumps", json!(true)),
        ],
    );

    let cache_dir = sandbox.roblox_dir().join("http");
    fs::create_dir_all(&cache_dir).unwrap();
    fs::write(cache_dir.join("tex1.dat"), vec![9u8; 4096]).unwrap();
    fs::write(sandbox.roblox_dir().join("dump.mdmp"), vec![8u8; 1024]).unwrap();

    let report = RobloxCleaner::analyze_cache_with_config(Some(&sandbox.roblox_dir()), &cfg);
    assert!(report.http_cache_count >= 1);
    assert!(report.crash_dump_count >= 1);

    let mut no_http_cfg = cfg.clone();
    no_http_cfg.clean_http_cache = false;
    no_http_cfg.clean_crash_dumps = true;
    let (sel_res, sel_summary) =
        TrayCompanion::clean_cache_with_config_and_summary(Some(&sandbox.roblox_dir()), &no_http_cfg);
    assert_eq!(sel_res.files_deleted, 1);
    assert!(sel_summary.contains("Freed"));
    assert!(cache_dir.join("tex1.dat").is_file());
    assert!(!sandbox.roblox_dir().join("dump.mdmp").exists());

    let menu_model = TrayCompanion::build_dynamic_menu_model(&cfg, &AppState::default(), &[]);
    assert!(!menu_model.profiles.is_empty());
    let (res, summary) = TrayCompanion::clean_cache_with_summary(Some(&sandbox.roblox_dir()));
    assert!(res.files_deleted >= 1);
    assert!(res.bytes_freed >= 4096);
    assert!(summary.contains("Freed"));
    assert!(!cache_dir.join("tex1.dat").exists());
    assert!(Paths::config_file().is_file());
}

// 18. Pairwise: F6 (Tray Submenus) x F19 (Server History Full View & Favorites)
#[test]
fn t3_18_f06_f19_tray_favorite_servers_submenu_from_full_history() {
    let sandbox = QolTestSandbox::with_prefix("t3_18");
    let _harness = sandbox.enter_in_process_harness();

    for i in 0..30u32 {
        AppState::record_server_history_with_user(
            &format!("128.116.1.{}", i + 1),
            "Dallas, US",
            Some(25 + i * 3),
            Some(5000 + i as u64),
            Some(format!("job-tray-{:02}", i)),
            Some("TrayTester".to_string()),
        );
    }

    let mut state = AppState::load_raw();
    assert_eq!(
        state.server_history.len(),
        30,
        "AppState must persist and load >25 server_history entries"
    );
    let fav_a = state.server_history[2].clone();
    let fav_b = state.server_history[27].clone();
    assert!(state.toggle_server_favorite(&fav_a));
    assert!(state.toggle_server_favorite(&fav_b));
    state.save().expect("save favorites");

    let reloaded = AppState::load_raw();
    let sorted = sort_and_filter_server_history(
        &reloaded.server_history,
        &reloaded,
        "",
        ServerHistorySort::FavoritesFirst,
        false,
    );
    assert!(reloaded.is_server_favorite(sorted[0]));
    assert!(reloaded.is_server_favorite(sorted[1]));

    let fav_low_ping = sort_and_filter_server_history_with_filters(
        &reloaded.server_history,
        &reloaded,
        "",
        ServerHistorySort::FavoritesFirst,
        false,
        true,
        Some(150),
    );
    assert_eq!(fav_low_ping.len(), 2);
    assert!(fav_low_ping.iter().all(|e| e.ping_ms.unwrap_or(999) <= 150));

    let tray_uris: Vec<String> = sorted
        .iter()
        .filter(|e| reloaded.is_server_favorite(e))
        .map(|e| TrayCompanion::format_join_uri(e.place_id.unwrap(), e.job_id.as_deref()))
        .collect();
    assert_eq!(tray_uris.len(), 2);
    assert!(tray_uris
        .iter()
        .all(|u| u.starts_with("roblox://experiences/start?placeId=")));

    let model = TrayCompanion::build_dynamic_menu_model(&AppConfig::default(), &reloaded, &[]);
    assert_eq!(model.favorites.len(), 2);
    let model_uris: BTreeSet<&str> = model.favorites.iter().map(|f| f.uri.as_str()).collect();
    let expected_uris: BTreeSet<&str> = tray_uris.iter().map(String::as_str).collect();
    assert_eq!(model_uris, expected_uris);
}

// 19. Pairwise: F6 (Tray Submenus) x F21 (HUD Re-Show & High-Ping Alert)
#[test]
fn t3_19_f06_f21_tray_hud_reshow_reads_active_server_and_ping_threshold() {
    let sandbox = QolTestSandbox::with_prefix("t3_19");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("high_ping_alert_threshold_ms", json!(120)),
            ("overlay_position", json!("TopRight")),
            ("overlay_duration_secs", json!(4.5)),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let cfg = AppConfig::load();
    let cfg_out = serde_json::to_value(&cfg).unwrap();
    assert_eq!(cfg_out["high_ping_alert_threshold_ms"], json!(120));

    let live_pid = std::process::id();
    let active = active_server_state_json(
        live_pid,
        "InGame",
        Some("128.116.50.10"),
        Some("Frankfurt, DE"),
        Some(195),
        Some("job-hud-1"),
        Some(1818),
        now_unix_secs(),
    );
    write_json_file(&Paths::server_state_file(), &active).expect("write active_server.json");

    let loaded = ActiveServerState::load().expect("load active_server.json");
    let threshold = cfg_out["high_ping_alert_threshold_ms"].as_u64().unwrap() as u32;
    assert!(loaded.ping_ms.unwrap() > threshold);

    let banner = ParsedOverlayBanner::parse(
        "OxideStrap - Connected to Server",
        "Germany, Frankfurt\nServer IP: 128.116.50.10 (195 ms)",
    );
    assert_eq!(banner.kind, OverlayBannerKind::ServerConnected);
    assert_eq!(banner.ping_ms, Some(195));

    let model = TrayCompanion::build_dynamic_menu_model(&cfg, &AppState::default(), &[]);
    assert!(!model.profiles.is_empty());

    let mut lifecycle = OverlayLifecycle::new(cfg.overlay_duration_secs);
    assert!(lifecycle.step(0.2, false).is_some());
    assert!(lifecycle.current_alpha() > 0);

    assert_ne!(TrayCompanion::CMD_SHOW_SERVER_HUD, TrayCompanion::CMD_CLEAN_CACHE);
    let (hud_title, hud_msg) =
        TrayCompanion::latest_hud_reshow_payload(&cfg).expect("tray HUD reshow payload");
    let reshow_banner = ParsedOverlayBanner::parse(&hud_title, &hud_msg);
    assert_eq!(reshow_banner.kind, OverlayBannerKind::ServerConnected);
    assert_eq!(reshow_banner.ping_ms, Some(195));
    assert!(is_high_ping_alert(
        reshow_banner.ping_ms,
        cfg.high_ping_alert_threshold_ms
    ));
    assert!(!is_high_ping_alert(reshow_banner.ping_ms, 0));

    let img_alert = render_banner_to_rgba_image_with_options(
        &hud_title,
        &hud_msg,
        1.0,
        0.8,
        OverlayOptions {
            high_ping_alert_threshold_ms: cfg.high_ping_alert_threshold_ms,
            ..Default::default()
        },
    );
    let img_disabled = render_banner_to_rgba_image_with_options(
        &hud_title,
        &hud_msg,
        1.0,
        0.8,
        OverlayOptions {
            high_ping_alert_threshold_ms: 0,
            ..Default::default()
        },
    );
    assert_ne!(img_alert.as_raw(), img_disabled.as_raw());
}

// 20. Pairwise: F7 (Start Tray with Windows) x F9 (Window Geometry & Startup Tab)
#[test]
fn t3_20_f07_f09_tray_autostart_coexists_with_window_geometry_and_startup_tab() {
    let sandbox = QolTestSandbox::with_prefix("t3_20");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("window_x", json!(120.0)),
            ("window_y", json!(80.0)),
            ("window_width", json!(1180.0)),
            ("window_height", json!(760.0)),
        ],
    );
    assert!(
        configure_startup_tab_json(&mut cfg_val, "FastFlags"),
        "AppConfig must support startup_tab or last_active_tab (M2)"
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded = AppConfig::load();
    let out = serde_json::to_value(&loaded).unwrap();
    assert!(
        out.get("start_tray_with_windows").is_none(),
        "F7 single source of truth is HKCU Run registry, not AppConfig JSON"
    );
    assert_json_fields(
        &out,
        &[
            ("window_x", json!(120.0)),
            ("window_y", json!(80.0)),
            ("window_width", json!(1180.0)),
            ("window_height", json!(760.0)),
        ],
    );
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
    assert!(!RegistryManager::is_tray_startup_enabled_in_subkey(
        r"Software\OxideStrapNonExistentProbe\Run"
    ));
    assert!(
        out.get("startup_tab") == Some(&json!("FastFlags"))
            || out.get("last_active_tab") == Some(&json!("FastFlags")),
        "Expected startup_tab or last_active_tab to persist 'FastFlags', got: {:?}",
        out
    );

    let reg_guard = IsolatedTrayRegGuard::new("qol_t3_20");
    let expected_cmd =
        RegistryManager::format_tray_startup_command(&exe_probe).expect("format cmd");
    RegistryManager::set_tray_startup_in_subkey(&reg_guard.sub_key, &exe_probe)
        .expect("set tray startup in isolated test subkey");
    assert!(RegistryManager::is_tray_startup_enabled_in_subkey(
        &reg_guard.sub_key
    ));
    assert_eq!(
        RegistryManager::query_tray_startup_command_in_subkey(&reg_guard.sub_key).as_deref(),
        Some(expected_cmd.as_str())
    );
    RegistryManager::remove_tray_startup_in_subkey(&reg_guard.sub_key)
        .expect("remove tray startup in isolated test subkey");
    assert!(!RegistryManager::is_tray_startup_enabled_in_subkey(
        &reg_guard.sub_key
    ));

    assert_eq!(
        MainWindow::sanitize_captured_window_geometry(120.0, 80.0, 1180.0, 760.0),
        Some((120.0, 80.0, 1180.0, 760.0))
    );
    assert_eq!(
        MainWindow::sanitize_captured_window_geometry(-32000.0, -32000.0, 160.0, 28.0),
        None
    );
    assert_eq!(
        MainWindow::resolve_restored_window_geometry_in_bounds(
            &loaded,
            1920.0,
            1080.0,
            &[(0.0, 0.0, 1920.0, 1080.0)],
        ),
        (120.0, 80.0, 1180.0, 760.0)
    );

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let frame = run_window_frame(&ctx, &mut win, Vec::new(), egui::Modifiers::NONE);
    let rendered = extract_egui_texts(&frame);
    assert!(
        rendered.contains("Performance & FastFlags"),
        "Startup tab Performance & FastFlags must render on frame 1, got:\n{}",
        rendered
    );
    let tab8 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num8, ctrl_modifiers());
    assert!(extract_egui_texts(&tab8)
        .contains("Start Tray Companion automatically with Windows (Sign-in)"));
}

// 21. Pairwise: F8 (Multi-Instance Controls) x F20 (Flexible Link Copy)
#[test]
fn t3_21_f08_f20_multi_instance_session_formats_deep_web_and_pair_links() {
    let sandbox = QolTestSandbox::with_prefix("t3_21");
    let _harness = sandbox.enter_in_process_harness();

    let child = BenignChildGuard::spawn_idle();
    let pid_a = std::process::id();
    let pid_b = child.pid();
    let now = now_unix_secs();
    let multi = json!({
        "pid": pid_a,
        "ip": "128.116.10.1",
        "location": "Ashburn, US",
        "ping_ms": 28,
        "job_id": "job-inst-a",
        "place_id": 1818,
        "status": "InGame",
        "updated_at": now,
        "username": "AltOne",
        "sessions": {
            pid_a.to_string(): {
                "pid": pid_a, "username": "AltOne", "user_id": 101, "username_verified": true,
                "server_ip": "128.116.10.1", "server_location": "Ashburn, US",
                "ping_ms": 28, "job_id": "job-inst-a", "place_id": 1818,
                "status": "InGame", "updated_at": now, "log_file": null
            },
            pid_b.to_string(): {
                "pid": pid_b, "username": "AltTwo", "user_id": 102, "username_verified": true,
                "server_ip": "128.116.20.2", "server_location": "Tokyo, JP",
                "ping_ms": 74, "job_id": "job-inst-b", "place_id": 286090429u64,
                "status": "InGame", "updated_at": now, "log_file": null
            }
        }
    });
    write_json_file(&Paths::server_state_file(), &multi).expect("write active_server.json");

    set_mock_roblox_pids(Some(vec![pid_a, pid_b]));
    let sessions = ActiveServerState::get_active_sessions();
    assert_eq!(sessions.len(), 2);
    let mut hist_state = AppState::default();
    for sess in &sessions {
        let pid = sess.place_id.unwrap();
        let jid = sess.job_id.as_deref().unwrap();
        let deep = TrayCompanion::format_join_uri(pid, Some(jid));
        let web = format_roblox_web_url(pid);
        let pair = format_place_job_pair(pid, Some(jid));
        assert_eq!(LaunchParams::parse(&deep).place_id, sess.place_id);
        assert_eq!(web, format!("https://www.roblox.com/games/{}", pid));
        assert_eq!(pair, format!("{}:{}", pid, jid));
        assert_eq!(LaunchParams::parse_quick_join_input(&pair, None).unwrap(), deep);

        hist_state.server_history.push(ServerHistoryEntry {
            server_ip: sess.server_ip.clone().unwrap_or_default(),
            location: sess.server_location.clone().unwrap_or_default(),
            ping_ms: sess.ping_ms,
            best_ping_ms: sess.ping_ms,
            visit_count: 1,
            place_id: sess.place_id,
            job_id: sess.job_id.clone(),
            game_name: Some("MultiInstance".to_string()),
            username: sess.username.clone(),
            timestamp: now,
        });
    }

    let json_export =
        export_server_history_json(&hist_state, false, false).expect("export session history json");
    let json_val: Value = serde_json::from_str(&json_export).expect("valid session export json");
    assert_eq!(json_val["total_exported"], json!(2));
    assert_eq!(
        json_val["entries"][0]["roblox_web_url"],
        json!(format_roblox_web_url(sessions[0].place_id.unwrap()))
    );
    assert_eq!(
        json_val["entries"][1]["place_job_pair"],
        json!(format_place_job_pair(
            sessions[1].place_id.unwrap(),
            sessions[1].job_id.as_deref()
        ))
    );
    let csv_export = export_server_history_csv(&hist_state, false, false);
    assert!(csv_export.contains("https://www.roblox.com/games/1818"));
    assert!(csv_export.contains("286090429:job-inst-b"));

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab1 = run_window_frame_tall(&ctx, &mut win, Vec::new(), egui::Modifiers::NONE);
    let tab1_txt = extract_egui_texts(&tab1);
    // Dashboard renders pure info-only active server cards with @username labels and ZERO action buttons
    assert!(tab1_txt.contains("@AltOne"));
    assert!(tab1_txt.contains("@AltTwo"));
    assert!(!tab1_txt.contains("Focus Window"));
    assert!(!tab1_txt.contains("Copy Server Link"));
    assert!(!tab1_txt.contains("Close This Session"));
    assert!(!tab1_txt.contains("Rejoin Last Server"));
    assert!(
        count_dashboard_hud_card_images(&tab1) >= 2,
        "Dashboard must render 2 stacked info-only active server HUD card images"
    );
}

// 22. Pairwise: F8 (Multi-Instance Controls) x F21 (High-Ping HUD Alert)
#[test]
fn t3_22_f08_f21_targeted_session_close_and_high_ping_threshold_alert() {
    let sandbox = QolTestSandbox::with_prefix("t3_22");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg_val = default_config_json();
    merge_json_fields(&mut cfg_val, &[("high_ping_alert_threshold_ms", json!(150))]);
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");
    let cfg = AppConfig::load();
    let threshold = serde_json::to_value(&cfg).unwrap()["high_ping_alert_threshold_ms"]
        .as_u64()
        .expect("high_ping_alert_threshold_ms must persist");
    assert_eq!(threshold, 150);

    let live_pid = std::process::id();
    let target_child = BenignChildGuard::spawn_idle();
    let mock_target_pid = target_child.pid();
    set_mock_roblox_pids(Some(vec![live_pid, mock_target_pid]));
    assert_eq!(find_roblox_pids(), vec![live_pid, mock_target_pid]);

    let now = now_unix_secs();
    let state_json = json!({
        "pid": live_pid,
        "ip": "128.116.10.1",
        "location": "London, UK",
        "ping_ms": 40,
        "job_id": "job-low",
        "place_id": 1818,
        "status": "InGame",
        "updated_at": now,
        "username": null,
        "sessions": {
            live_pid.to_string(): {
                "pid": live_pid, "username": null, "user_id": null, "username_verified": false,
                "server_ip": "128.116.10.1", "server_location": "London, UK",
                "ping_ms": 40, "job_id": "job-low", "place_id": 1818,
                "status": "InGame", "updated_at": now, "log_file": null
            },
            mock_target_pid.to_string(): {
                "pid": mock_target_pid, "username": null, "user_id": null, "username_verified": false,
                "server_ip": "128.116.99.9", "server_location": "Sydney, AU",
                "ping_ms": 265, "job_id": "job-high", "place_id": 1818,
                "status": "InGame", "updated_at": now.saturating_sub(1), "log_file": null
            }
        }
    });
    write_json_file(&Paths::server_state_file(), &state_json).expect("write active_server.json");

    let banner = ParsedOverlayBanner::parse(
        "OxideStrap - Connected to Server",
        "Australia, Sydney\nServer IP: 128.116.99.9 (265 ms)",
    );
    assert_eq!(banner.ping_ms, Some(265));
    assert!(banner.ping_ms.unwrap() as u64 > threshold);
    assert!(is_high_ping_alert(Some(265), cfg.high_ping_alert_threshold_ms));
    assert!(!is_high_ping_alert(Some(40), cfg.high_ping_alert_threshold_ms));

    let (reshow_title, reshow_msg) =
        ActiveServerState::load_hud_reshow_payload(&cfg).expect("hud reshow payload");
    assert!(reshow_msg.contains("128.116.10.1"));
    assert_eq!(reshow_title, "OxideStrap - Connected to Server");

    let img_alert = render_banner_to_rgba_image_with_options(
        "OxideStrap - Connected to Server",
        "Australia, Sydney\nServer IP: 128.116.99.9 (265 ms)",
        1.0,
        0.8,
        OverlayOptions {
            high_ping_alert_threshold_ms: cfg.high_ping_alert_threshold_ms,
            ..Default::default()
        },
    );
    let img_disabled = render_banner_to_rgba_image_with_options(
        "OxideStrap - Connected to Server",
        "Australia, Sydney\nServer IP: 128.116.99.9 (265 ms)",
        1.0,
        0.8,
        OverlayOptions {
            high_ping_alert_threshold_ms: 0,
            ..Default::default()
        },
    );
    assert_ne!(img_alert.as_raw(), img_disabled.as_raw());

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab1 = run_window_frame_tall(&ctx, &mut win, Vec::new(), egui::Modifiers::NONE);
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

    assert!(!focus_window_by_pid(mock_target_pid));
    assert!(close_session_by_pid(mock_target_pid));

    let after = ActiveServerState::load().expect("live_pid session must survive");
    assert_eq!(after.sessions.len(), 1);
    assert!(after.sessions.contains_key(&live_pid));
    assert_eq!(find_roblox_pids(), vec![live_pid]);
}

// 23. Pairwise: F8 (Multi-Instance Controls) x F24 (Discord RPC Privacy Controls)
#[test]
fn t3_23_f08_f24_multi_session_privacy_masks_ip_and_discord_join() {
    let sandbox = QolTestSandbox::with_prefix("t3_23");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("hide_server_ip", json!(true)),
            ("discord_hide_experience_name", json!(true)),
            ("discord_hide_join_button", json!(true)),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let cfg = AppConfig::load();
    assert!(cfg.hide_server_ip);
    let out = serde_json::to_value(&cfg).unwrap();
    assert_json_fields(
        &out,
        &[
            ("discord_hide_experience_name", json!(true)),
            ("discord_hide_join_button", json!(true)),
        ],
    );

    let child = BenignChildGuard::spawn_idle();
    let pid_self = std::process::id();
    let pid_child = child.pid();
    let now = now_unix_secs();
    let state_json = json!({
        "pid": pid_self,
        "ip": "128.116.50.10",
        "location": "Ashburn, US",
        "ping_ms": 28,
        "job_id": "job-priv-a",
        "place_id": 1818,
        "status": "InGame",
        "updated_at": now,
        "sessions": {
            pid_self.to_string(): {
                "pid": pid_self, "server_ip": "128.116.50.10", "server_location": "Ashburn, US",
                "ping_ms": 28, "job_id": "job-priv-a", "place_id": 1818,
                "status": "InGame", "updated_at": now
            },
            pid_child.to_string(): {
                "pid": pid_child, "server_ip": "128.116.60.20", "server_location": "Tokyo, JP",
                "ping_ms": 55, "job_id": "job-priv-b", "place_id": 286090429u64,
                "status": "InGame", "updated_at": now
            }
        }
    });
    write_json_file(&Paths::server_state_file(), &state_json).expect("write active_server.json");

    let sessions = ActiveServerState::get_active_sessions();
    assert_eq!(sessions.len(), 2);
    let unmasked_cfg = AppConfig::default();
    for sess in &sessions {
        assert_eq!(
            ServerTracker::format_server_ip_display(
                sess.server_ip.as_deref().unwrap_or(""),
                cfg.hide_server_ip
            ),
            "[Hidden by Privacy Mode]"
        );

        let masked_payload = DiscordRpc::build_player_activity_payload(
            sess.pid,
            sess.place_id,
            Some("Secret Place"),
            now,
            &cfg,
        );
        assert_eq!(
            masked_payload["args"]["activity"]["details"],
            json!("Playing Roblox")
        );
        assert!(masked_payload["args"]["activity"].get("buttons").is_none());

        let unmasked_payload = DiscordRpc::build_player_activity_payload(
            sess.pid,
            sess.place_id,
            Some("Secret Place"),
            now,
            &unmasked_cfg,
        );
        assert_eq!(
            unmasked_payload["args"]["activity"]["details"],
            json!("Playing Secret Place")
        );
        assert!(unmasked_payload["args"]["activity"]["buttons"][0]["url"]
            .as_str()
            .unwrap()
            .contains(&sess.place_id.unwrap().to_string()));
    }
}

// 24. Pairwise: F9 (Window Geometry) x F10 (UI Scale & Compact Density)
#[test]
fn t3_24_f09_f10_window_geometry_ui_scale_and_compact_density_persist() {
    let sandbox = QolTestSandbox::with_prefix("t3_24");
    let _harness = sandbox.enter_in_process_harness();

    write_json_file(
        &Paths::config_file(),
        &merge_ret(
            default_config_json(),
            &[("ui_scale", json!(1.0)), ("compact_density", json!(false))],
        ),
    )
    .unwrap();
    let ctx_base = create_headless_ctx();
    let mut win_base = MainWindow::new();
    let _ = run_window_frames(&ctx_base, &mut win_base, 2);
    let base_spacing = ctx_base.style().spacing.clone();
    let base_zoom = ctx_base.zoom_factor();
    let base_ppp = ctx_base.pixels_per_point();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("window_x", json!(200.0)),
            ("window_y", json!(140.0)),
            ("window_width", json!(1440.0)),
            ("window_height", json!(900.0)),
            ("ui_scale", json!(1.25)),
            ("compact_density", json!(true)),
        ],
    );
    assert!(
        configure_startup_tab_json(&mut cfg_val, "Themes"),
        "AppConfig must support startup_tab or last_active_tab (M2)"
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded = AppConfig::load();
    let out = serde_json::to_value(&loaded).unwrap();
    assert_json_fields(
        &out,
        &[
            ("window_x", json!(200.0)),
            ("window_y", json!(140.0)),
            ("window_width", json!(1440.0)),
            ("window_height", json!(900.0)),
            ("ui_scale", json!(1.25)),
            ("compact_density", json!(true)),
        ],
    );
    assert!(
        out.get("startup_tab") == Some(&json!("Themes"))
            || out.get("last_active_tab") == Some(&json!("Themes"))
    );

    let ctx_scaled = create_headless_ctx();
    let mut win_scaled = MainWindow::new();
    let frame = run_window_frames(&ctx_scaled, &mut win_scaled, 2);
    let rendered = extract_egui_texts(&frame);
    assert!(rendered.contains("Active Theme:"), "Startup Themes tab must render");

    let scaled_spacing = ctx_scaled.style().spacing.clone();
    let scaled_zoom = ctx_scaled.zoom_factor();
    let scaled_ppp = ctx_scaled.pixels_per_point();

    assert!(scaled_spacing.item_spacing.y < base_spacing.item_spacing.y);
    assert!((base_zoom - 1.0).abs() < 1e-4, "expected base zoom 1.0, got {}", base_zoom);
    assert!((scaled_zoom - 1.25).abs() < 1e-4, "expected scaled zoom 1.25, got {}", scaled_zoom);
    assert!(scaled_zoom > base_zoom);
    assert!(scaled_ppp > base_ppp);

    assert_eq!(
        MainWindow::sanitize_captured_window_geometry(200.0, 140.0, 1440.0, 900.0),
        Some((200.0, 140.0, 1440.0, 900.0))
    );
    assert_eq!(
        MainWindow::sanitize_captured_window_geometry(-32000.0, -32000.0, 160.0, 28.0),
        None
    );
    assert_eq!(
        MainWindow::resolve_restored_window_geometry_in_bounds(
            &loaded,
            1920.0,
            1080.0,
            &[(0.0, 0.0, 1920.0, 1080.0)],
        ),
        (200.0, 140.0, 1440.0, 900.0)
    );
    let mut offscreen = loaded.clone();
    offscreen.window_x = Some(9999.0);
    let (rx, _, _, _) = MainWindow::resolve_restored_window_geometry_in_bounds(
        &offscreen,
        1920.0,
        1080.0,
        &[(0.0, 0.0, 1920.0, 1080.0)],
    );
    assert!(rx >= 0.0 && rx < 1920.0);
}

fn merge_ret(mut base: Value, fields: &[(&str, Value)]) -> Value {
    merge_json_fields(&mut base, fields);
    base
}

// 25. Pairwise: F9 (Startup Tab Persistence) x F11 (Global Tab & Action Hotkeys)
#[test]
fn t3_25_f09_f11_startup_tab_persistence_aligns_with_tab_palette_navigation() {
    let sandbox = QolTestSandbox::with_prefix("t3_25");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg_val = default_config_json();
    assert!(
        configure_startup_tab_json(&mut cfg_val, "DeveloperConsole"),
        "AppConfig must support startup_tab or last_active_tab (M2)"
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded = AppConfig::load();
    let out = serde_json::to_value(&loaded).unwrap();
    assert!(
        out.get("startup_tab") == Some(&json!("DeveloperConsole"))
            || out.get("last_active_tab") == Some(&json!("DeveloperConsole"))
    );

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let f1 = run_window_frame(&ctx, &mut win, Vec::new(), egui::Modifiers::NONE);
    assert!(extract_egui_texts(&f1).contains("Console & Crashes"));

    let f2 = send_key_frame(&ctx, &mut win, egui::Key::Num2, ctrl_modifiers());
    assert!(extract_egui_texts(&f2).contains("Performance & FastFlags"));

    let f4 = send_key_frame(&ctx, &mut win, egui::Key::Num4, ctrl_modifiers());
    assert!(extract_egui_texts(&f4).contains("Mods & Assets"));
}

// 26. Pairwise: F10 (UI Scale & Compact Density) x F11 (Global Hotkeys & Palette)
#[test]
fn t3_26_f10_f11_ui_scale_compact_density_with_palette_launch_actions() {
    let sandbox = QolTestSandbox::with_prefix("t3_26");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[("ui_scale", json!(1.25)), ("compact_density", json!(true))],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded = AppConfig::load();
    let out = serde_json::to_value(&loaded).unwrap();
    assert!((out["ui_scale"].as_f64().unwrap() - 1.25).abs() < 1e-5);
    assert_eq!(out["compact_density"], json!(true));

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();

    let settings_out = send_key_frame(&ctx, &mut win, egui::Key::Num8, ctrl_modifiers());
    assert!(
        (ctx.zoom_factor() - 1.25).abs() < 1e-4,
        "ui_scale 1.25 must be active by frame 2, got {}",
        ctx.zoom_factor()
    );
    let settings_txt = extract_egui_texts(&settings_out);
    for expected in ["90%", "100%", "115%", "125%"] {
        assert!(settings_txt.contains(expected), "Settings tab missing scale '{}'", expected);
    }
    assert!(settings_txt.to_ascii_lowercase().contains("compact"));

    let f1_out = send_key_frame(&ctx, &mut win, egui::Key::F1, egui::Modifiers::NONE);
    let f1_txt = extract_egui_texts(&f1_out);
    assert!(f1_txt.contains("Ctrl + Shift + L") || f1_txt.contains("Ctrl+Shift+L"));
    let _ = send_key_frame(&ctx, &mut win, egui::Key::Escape, egui::Modifiers::NONE);

    let k_out = send_key_frame(&ctx, &mut win, egui::Key::K, ctrl_modifiers());
    assert!(extract_egui_texts(&k_out).contains("Quick Command & Settings Palette"));
    let _ = send_key_frame(&ctx, &mut win, egui::Key::Escape, egui::Modifiers::NONE);

    let l_out = send_key_frame(&ctx, &mut win, egui::Key::L, ctrl_shift_modifiers());
    assert!(
        extract_egui_texts(&l_out).contains("Roblox loader started! (test harness)"),
        "Ctrl+Shift+L must invoke launch_roblox() in headless MainWindow"
    );
}

// 27. Pairwise: F11 (Global Hotkeys) x F12 (Unified FastFlags Search Bar)
#[test]
fn t3_27_f11_f12_ctrl_f_palette_focus_and_unified_fastflags_search() {
    let sandbox = QolTestSandbox::with_prefix("t3_27");
    let _harness = sandbox.enter_in_process_harness();

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();

    let tab2 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num2, ctrl_modifiers());
    assert!(extract_egui_texts(&tab2).contains("Performance & FastFlags"));
    let tab2_ed = click_text_tall(&ctx, &mut win, &tab2, "FastFlags Editor & Sync");

    let _ = send_key_frame_tall(&ctx, &mut win, egui::Key::F, ctrl_modifiers());
    assert!(
        ctx.memory(|m| m.focused()).is_some(),
        "Ctrl+F on FastFlags tab must focus search input"
    );

    let filtered = send_text_frame_tall(&ctx, &mut win, "wireframe");
    let filtered_txt = extract_egui_texts(&filtered);
    assert!(filtered_txt.contains("Unified FastFlags Search:"));
    assert!(
        filtered_txt.contains("Wireframe Rendering"),
        "Typing 'wireframe' after Ctrl+F must filter to Wireframe Rendering, got:\n{}",
        filtered_txt
    );
    let _ = tab2_ed;

    let catalog_hits = FlagCatalog::search("vulkan");
    assert!(!catalog_hits.is_empty());

    let preset_hits: Vec<_> = ENGINEERING_PRESETS
        .iter()
        .filter(|p| {
            p.name.to_ascii_lowercase().contains("wireframe")
                || p.description.to_ascii_lowercase().contains("wireframe")
        })
        .collect();
    assert_eq!(preset_hits.len(), 1);
}

// 28. Pairwise: F11 (Global Hotkeys) x F21 (HUD Re-Show & High-Ping Alert)
#[test]
fn t3_28_f11_f21_hotkey_hud_reshow_reads_active_server_with_overlay_options() {
    let sandbox = QolTestSandbox::with_prefix("t3_28");
    let _harness = sandbox.enter_in_process_harness();

    let pos = OverlayPosition::from_cli_arg("bottom-left");
    assert_eq!(pos, OverlayPosition::BottomLeft);

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("overlay_position", json!("BottomLeft")),
            ("overlay_duration_secs", json!(6.0)),
            ("high_ping_alert_threshold_ms", json!(100)),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let cfg = AppConfig::load();
    let cfg_out = serde_json::to_value(&cfg).unwrap();
    assert_eq!(cfg_out["high_ping_alert_threshold_ms"], json!(100));
    assert_eq!(cfg_out["overlay_position"], json!("BottomLeft"));

    let active = active_server_state_json(
        std::process::id(),
        "InGame",
        Some("128.116.50.2"),
        Some("Singapore, SG"),
        Some(170),
        Some("job-hotkey-hud"),
        Some(1818),
        now_unix_secs(),
    );
    write_json_file(&Paths::server_state_file(), &active).expect("write active_server.json");

    let loaded = ActiveServerState::load().expect("load active_server.json");
    let threshold = cfg_out["high_ping_alert_threshold_ms"].as_u64().unwrap() as u32;
    assert!(loaded.ping_ms.unwrap() > threshold);
    assert!(is_high_ping_alert(loaded.ping_ms, cfg.high_ping_alert_threshold_ms));
    assert!(!filter_palette_indices("hud").is_empty());

    let (hud_title, hud_msg) =
        ActiveServerState::load_hud_reshow_payload(&cfg).expect("load HUD reshow payload");
    let img_alert = render_banner_to_rgba_image_with_options(
        &hud_title,
        &hud_msg,
        1.0,
        0.8,
        OverlayOptions {
            position: cfg.overlay_position,
            duration_secs: cfg.overlay_duration_secs,
            high_ping_alert_threshold_ms: cfg.high_ping_alert_threshold_ms,
            ..Default::default()
        },
    );
    let img_disabled = render_banner_to_rgba_image_with_options(
        &hud_title,
        &hud_msg,
        1.0,
        0.8,
        OverlayOptions {
            position: cfg.overlay_position,
            duration_secs: cfg.overlay_duration_secs,
            high_ping_alert_threshold_ms: 0,
            ..Default::default()
        },
    );
    assert_ne!(img_alert.as_raw(), img_disabled.as_raw());

    let mut lifecycle = OverlayLifecycle::new(cfg.overlay_duration_secs);
    assert!(lifecycle.step(0.15, false).is_some());
    let origin = compute_overlay_workarea_origin(0, 0, 1920, 1080, 432, 128, 1.0, cfg.overlay_position);
    assert!(origin.1 > 500);

    set_mock_roblox_pids(Some(vec![std::process::id()]));
    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();

    let f1_out = send_key_frame(&ctx, &mut win, egui::Key::F1, egui::Modifiers::NONE);
    assert!(extract_egui_texts(&f1_out).contains("Ctrl + Shift + H"));
    let _ = send_key_frame(&ctx, &mut win, egui::Key::Escape, egui::Modifiers::NONE);

    let k_out = send_key_frame(&ctx, &mut win, egui::Key::K, ctrl_modifiers());
    assert!(extract_egui_texts(&k_out).contains("Quick Command & Settings Palette"));
    let k_hud_out = send_text_frame_tall(&ctx, &mut win, "hud");
    assert!(
        extract_egui_texts(&k_hud_out).contains("HUD: Show Active Server HUD Overlay (Ctrl+Shift+H)")
    );
    let _ = send_key_frame(&ctx, &mut win, egui::Key::Escape, egui::Modifiers::NONE);

    let hud_out = send_key_frame_tall(&ctx, &mut win, egui::Key::H, ctrl_shift_modifiers());
    assert!(
        extract_egui_texts(&hud_out)
            .contains("Displayed Active Server HUD overlay (--notify-overlay).")
    );
}

// 29. Pairwise: F12 (Unified Search) x F13 (JSON Undo/Redo & Import Diff)
#[test]
fn t3_29_f12_f13_search_matched_preset_mutation_and_json_undo_restore() {
    let fps_matches = FlagCatalog::search("fps");
    assert!(!fps_matches.is_empty());

    let preset_hit = ENGINEERING_PRESETS
        .iter()
        .find(|p| p.name.to_ascii_lowercase().contains("microprofiler"))
        .expect("microprofiler preset");
    assert_eq!(preset_hit.id, PRESET_MICROPROFILER);

    let v0 = serde_json::to_string_pretty(&json!({"DFIntTaskSchedulerTargetFps": 240})).unwrap();
    let mut history = FastFlagUndoHistory::new(v0.clone());
    let v1 = apply_preset_to_json(&v0, PRESET_MICROPROFILER).expect("apply microprofiler");
    assert!(is_preset_applied_to_json(&v1, PRESET_MICROPROFILER));
    assert!(history.record(&v1));

    let v2 = remove_preset_from_json(&v1, PRESET_MICROPROFILER).expect("remove microprofiler");
    assert!(!is_preset_applied_to_json(&v2, PRESET_MICROPROFILER));
    assert!(history.record(&v2));

    let undone_to_v1 = history.undo().expect("undo remove microprofiler");
    assert!(is_preset_applied_to_json(undone_to_v1, PRESET_MICROPROFILER));
    let undone_to_v0 = history.undo().expect("undo apply microprofiler");
    assert!(!is_preset_applied_to_json(undone_to_v0, PRESET_MICROPROFILER));
    let parsed: Value =
        serde_json::from_str(&FastFlagManager::strip_json_comments(undone_to_v0)).expect("valid json");
    assert_eq!(parsed["DFIntTaskSchedulerTargetFps"], json!(240));
    assert!(history.redo().is_some());

    let sandbox = QolTestSandbox::with_prefix("t3_29");
    let _harness = sandbox.enter_in_process_harness();
    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab2 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num2, ctrl_modifiers());
    let tab2_ed = click_text_tall(&ctx, &mut win, &tab2, "FastFlags Editor & Sync");
    let tab2_txt = extract_egui_texts(&tab2_ed);
    assert!(tab2_txt.contains("Unified FastFlags Search:"));
    assert!(tab2_txt.contains("Undo (Ctrl+Z)"));
    assert!(tab2_txt.contains("Redo (Ctrl+Y)"));
}

// 30. Pairwise: F12 (Unified Search) x F14 (Studio <-> Player FastFlag Sync)
#[test]
fn t3_30_f12_f14_unified_search_scope_filter_and_studio_player_isolation() {
    let sandbox = QolTestSandbox::with_prefix("t3_30");
    let _harness = sandbox.enter_in_process_harness();

    let curated = OnlineFlagCatalog::fallback_curated();
    let mut filter = FastFlagFilterState::default();
    filter.update_if_needed(&curated, "", None, Some(FlagScope::Shared));
    assert!(!filter.matching_indices.is_empty());

    let mut studio_item = curated[0].clone();
    studio_item.name = "FFlagStudioRibbonV2".to_string();
    studio_item.scope = FlagScope::Studio;
    studio_item.description = "Studio Ribbon bar".to_string();

    let mut player_item = curated[0].clone();
    player_item.name = "FFlagPlayerVoiceHud".to_string();
    player_item.scope = FlagScope::Player;
    player_item.description = "Player voice HUD".to_string();

    let scoped_items = vec![studio_item, player_item];
    let mut studio_filter = FastFlagFilterState::default();
    studio_filter.update_if_needed(&scoped_items, "", None, Some(FlagScope::Studio));
    assert_eq!(studio_filter.matching_indices, vec![0]);

    let ver_dir = sandbox.create_fake_player_version("version-t3-30");
    let mut cfg = AppConfig::default();
    let player_json = r#"{"DFIntTaskSchedulerTargetFps": 360}"#;
    let (_, player_path) =
        FastFlagManager::save_from_json(player_json, &mut cfg, Some(&ver_dir))
            .expect("save player flags");

    let studio_json = r#"{"DFIntTaskSchedulerTargetFps": 60}"#;
    let (_, studio_path) =
        FastFlagManager::save_studio_from_json(studio_json, &mut cfg, Some(&sandbox.roblox_studio_dir()))
            .expect("save studio flags");

    assert_ne!(player_path, studio_path);
    assert_eq!(
        read_studio_flags_stripped(&studio_path).unwrap()["DFIntTaskSchedulerTargetFps"],
        json!(60)
    );
    let p_val: Value =
        serde_json::from_str(&FastFlagManager::strip_json_comments(&fs::read_to_string(&player_path).unwrap()))
            .unwrap();
    assert_eq!(p_val["DFIntTaskSchedulerTargetFps"], json!(360));

    let p_map: Map<String, Value> =
        serde_json::from_str(r#"{"DFIntTaskSchedulerTargetFps": 360, "FFlagDebugGraphicsDisableDirect3D11": "True"}"#)
            .unwrap();
    let mut s_map: Map<String, Value> =
        serde_json::from_str(r#"{"DFIntTaskSchedulerTargetFps": 60}"#).unwrap();
    let diff = FastFlagManager::compute_player_studio_diff(&p_map, &s_map, None);
    assert_eq!(diff.different_count, 1);
    assert_eq!(diff.excluded_for_studio_count, 1);
    let sync_res = FastFlagManager::sync_player_to_studio_map(&p_map, &mut s_map, None);
    assert_eq!(sync_res.copied_keys, vec!["DFIntTaskSchedulerTargetFps".to_string()]);
    assert_eq!(sync_res.skipped_incompatible.len(), 1);

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab2 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num2, ctrl_modifiers());
    let tab2_txt = extract_egui_texts(&tab2);
    assert!(tab2_txt.contains("Unified FastFlags Search:"));
    assert!(tab2_txt.contains("Studio <-> Player Sync & Diff"));
}

// 31. Pairwise: F13 (JSON Undo/Redo & Import Diff) x F14 (Studio <-> Player Sync)
#[test]
fn t3_31_f13_f14_json_import_diff_preview_then_studio_sync_strips_incompatible() {
    let sandbox = QolTestSandbox::with_prefix("t3_31");
    let _harness = sandbox.enter_in_process_harness();

    let base_val = json!({"DFIntTaskSchedulerTargetFps": 144});
    let imported_val = json!({
        "DFIntTaskSchedulerTargetFps": 240,
        "FFlagDebugGraphicsDisableDirect3D11": "True",
        "FFlagHandleAltEnterFullscreenManually": "False",
        "FFlagDisablePostFx": "True"
    });
    let base_str = serde_json::to_string(&base_val).unwrap();
    let imp_str = serde_json::to_string(&imported_val).unwrap();

    let diff = FastFlagManager::preview_import_merge(&base_str, &imp_str)
        .expect("preview import diff");
    assert_eq!((diff.added.len(), diff.modified.len()), (3, 1));

    let mut history = FastFlagUndoHistory::new(base_str.clone());
    assert!(history.record(&diff.merged_json));
    assert!(history.undo().is_some());
    let merged = history.redo().expect("redo merged json").to_string();

    let player_map: Map<String, Value> =
        serde_json::from_str(&FastFlagManager::strip_json_comments(&merged)).unwrap();
    let mut studio_map: Map<String, Value> = Map::new();
    let sync_res = FastFlagManager::sync_player_to_studio_map(&player_map, &mut studio_map, None);
    assert_eq!(sync_res.skipped_incompatible.len(), 2);

    let mut cfg = AppConfig::default();
    let studio_json = serde_json::to_string_pretty(&Value::Object(studio_map)).unwrap();
    let (_, studio_path) = FastFlagManager::save_studio_from_json(
        &studio_json,
        &mut cfg,
        Some(&sandbox.roblox_studio_dir()),
    )
    .expect("save sanitized studio flags");

    let disk_studio = read_studio_flags_stripped(&studio_path).unwrap();
    assert!(disk_studio.get("FFlagDebugGraphicsDisableDirect3D11").is_none());
    assert!(disk_studio.get("FFlagHandleAltEnterFullscreenManually").is_none());
    assert_eq!(disk_studio["DFIntTaskSchedulerTargetFps"], json!(240));
    assert_eq!(disk_studio["FFlagDisablePostFx"], json!("True"));
}

// 32. Pairwise: F14 (Studio FastFlags Sync) x F24 (Discord RPC Studio Privacy)
#[test]
fn t3_32_f14_f24_studio_flags_coexist_with_studio_discord_rpc_privacy() {
    let sandbox = QolTestSandbox::with_prefix("t3_32");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("discord_enable_studio_rpc", json!(true)),
            ("discord_studio_detail", json!("Private Sculpting")),
            ("discord_hide_experience_name", json!(true)),
            ("discord_hide_join_button", json!(true)),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let mut loaded_cfg = AppConfig::load();
    let out = serde_json::to_value(&loaded_cfg).unwrap();
    assert_json_fields(
        &out,
        &[
            ("discord_enable_studio_rpc", json!(true)),
            ("discord_studio_detail", json!("Private Sculpting")),
            ("discord_hide_experience_name", json!(true)),
            ("discord_hide_join_button", json!(true)),
        ],
    );

    let player_dir = sandbox.create_fake_player_version("version-t3-32");
    let (_, player_path) = FastFlagManager::save_from_json(
        r#"{"DFIntTaskSchedulerTargetFps": 240, "FFlagDebugGraphicsDisableDirect3D11": "True"}"#,
        &mut loaded_cfg,
        Some(&player_dir),
    )
    .expect("save player flags");

    let mut studio_map: Map<String, Value> = serde_json::from_value(json!({
        "DFIntTaskSchedulerTargetFps": 120,
        "FFlagDebugGraphicsDisableDirect3D11": "True"
    }))
    .unwrap();
    FastFlagManager::sanitize_studio_flags_map(&mut studio_map);
    let (_, studio_path) = FastFlagManager::save_studio_from_json(
        &serde_json::to_string(&Value::Object(studio_map)).unwrap(),
        &mut loaded_cfg,
        Some(&sandbox.roblox_studio_dir()),
    )
    .expect("save studio flags");

    assert_ne!(player_path, studio_path);
    let disk_studio = read_studio_flags_stripped(&studio_path).unwrap();
    assert!(disk_studio.get("FFlagDebugGraphicsDisableDirect3D11").is_none());
    assert_eq!(disk_studio["DFIntTaskSchedulerTargetFps"], json!(120));

    assert_eq!(
        DiscordRpc::effective_studio_detail(&loaded_cfg),
        "Private Sculpting"
    );
    let studio_payload =
        DiscordRpc::build_studio_activity_payload(4321, now_unix_secs(), &loaded_cfg);
    assert_eq!(
        studio_payload["args"]["activity"]["details"],
        json!("Private Sculpting")
    );
    assert_eq!(
        studio_payload["args"]["activity"]["state"],
        json!("Roblox Studio")
    );

    let player_payload = DiscordRpc::build_player_activity_payload(
        4322,
        Some(1818),
        Some("Hidden Place"),
        now_unix_secs(),
        &loaded_cfg,
    );
    assert_eq!(
        player_payload["args"]["activity"]["details"],
        json!("Playing Roblox")
    );
    assert!(player_payload["args"]["activity"].get("buttons").is_none());
}

// 33. Pairwise: F15 (Death Sound Preview) x F16 (Mod Pack Priority & Conflict)
#[test]
fn t3_33_f15_f16_sound_theme_and_conflicting_sound_mod_packs() {
    let sandbox = QolTestSandbox::with_prefix("t3_33");
    let _harness = sandbox.enter_in_process_harness();

    let mut ogg1 = valid_test_ogg_bytes();
    ogg1.extend_from_slice(b"PACK_SOUND_1");
    let mut ogg2 = valid_test_ogg_bytes();
    ogg2.extend_from_slice(b"PACK_SOUND_2");

    let p1 = create_mod_pack(
        &sandbox.mod_packs_dir(),
        "PackSound1",
        &[
            ("sounds/ouch.ogg", &ogg1),
            ("textures/crosshair.png", b"CROSSHAIR_1"),
        ],
    );
    let _p2 = create_mod_pack(
        &sandbox.mod_packs_dir(),
        "PackSound2",
        &[
            ("sounds/ouch.ogg", &ogg2),
            ("textures/crosshair.png", b"CROSSHAIR_2"),
        ],
    );
    assert!(!AssetModManager::is_corrupt_placeholder(
        &p1.join("content").join("sounds").join("ouch.ogg")
    ));

    let ver_dir = sandbox.create_fake_player_version("version-t3-33");

    // Verify mod_pack_order flip changes deployed winner with SoundTheme::Default
    let mut cfg1_val = default_config_json();
    merge_json_fields(
        &mut cfg1_val,
        &[("mod_pack_order", json!(["PackSound1", "PackSound2"]))],
    );
    write_json_file(&Paths::config_file(), &cfg1_val).unwrap();
    let cfg1 = AppConfig::load();
    let (_, conflicts) = AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &cfg1);
    assert_eq!(conflicts.len(), 2);
    AssetModManager::apply_mods(&ver_dir, &cfg1).expect("apply order 1");
    let deployed_1 = fs::read(ver_dir.join("content").join("textures").join("crosshair.png")).unwrap();

    let mut cfg2_val = default_config_json();
    merge_json_fields(
        &mut cfg2_val,
        &[("mod_pack_order", json!(["PackSound2", "PackSound1"]))],
    );
    write_json_file(&Paths::config_file(), &cfg2_val).unwrap();
    let mut cfg2 = AppConfig::load();
    AssetModManager::apply_mods(&ver_dir, &cfg2).expect("apply order 2");
    let deployed_2 = fs::read(ver_dir.join("content").join("textures").join("crosshair.png")).unwrap();
    assert_ne!(deployed_1, deployed_2);

    // Explicit SoundTheme::Minecraft overrides ouch.ogg after pack copying
    cfg2.sound_theme = SoundTheme::Minecraft;
    AssetModManager::apply_mods(&ver_dir, &cfg2).expect("apply mods with Minecraft sound");
    let deployed_ouch = fs::read(ver_dir.join("content").join("sounds").join("ouch.ogg"))
        .expect("read deployed ouch.ogg");
    assert_eq!(deployed_ouch, AssetModManager::SOUND_MINECRAFT_HURT);

    let src = resolve_sound_preview_source(&cfg2).expect("resolve Minecraft preview source");
    let (decoded_bytes, info) =
        load_and_validate_audio_bytes(&src).expect("decode Minecraft preview audio");
    assert_eq!(decoded_bytes, AssetModManager::SOUND_MINECRAFT_HURT);
    assert!(info.channels >= 1 && info.sample_rate > 0);
    let player = AudioPreviewPlayer::default();
    assert!(!player.is_playing());

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab4 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num4, ctrl_modifiers());
    let tab4_fs = click_text_tall(&ctx, &mut win, &tab4, "Fonts & Sounds");
    assert!(extract_egui_texts(&tab4_fs).contains("Play Test Audio"));
    let tab4_packs = click_text_tall(&ctx, &mut win, &tab4_fs, "Mod Packs");
    let tab4_txt = extract_egui_texts(&tab4_packs);
    assert!(tab4_txt.contains("Move Up"));
    assert!(tab4_txt.contains("Move Down"));
    assert!(tab4_txt.contains("Conflict Winner:"));
}

// 34. Pairwise: F15 (Death Sound Preview) x F17 (.zip Mod Pack Importer)
#[test]
fn t3_34_f15_f17_zip_imported_sound_pack_passes_placeholder_validation() {
    let sandbox = QolTestSandbox::with_prefix("t3_34");
    let _harness = sandbox.enter_in_process_harness();

    // Use real embedded Ogg Vorbis bytes so rodio::Decoder validates audio decode end-to-end
    let zip_path = sandbox.root().join("AudioPack.zip");
    create_zip_fixture(
        &zip_path,
        &[("AudioPack/content/sounds/ouch.ogg", AssetModManager::SOUND_CLASSIC_OOF)],
    )
    .expect("create AudioPack.zip");

    let imported =
        AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), &zip_path)
            .expect("import AudioPack.zip via AssetModManager");
    assert_eq!(imported.name, "AudioPack");
    let pack_dir = imported.path.clone();

    let (packs, _) =
        AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &AppConfig::default());
    assert_eq!(packs.len(), 1);
    assert_eq!(packs[0].name, "AudioPack");

    let ouch_path = pack_dir.join("content").join("sounds").join("ouch.ogg");
    assert!(!AssetModManager::is_corrupt_placeholder(&ouch_path));

    let mut preview_cfg = AppConfig::default();
    preview_cfg.sound_theme = SoundTheme::Custom;
    preview_cfg.custom_sound_path = Some(ouch_path.to_string_lossy().into_owned());
    let source = resolve_sound_preview_source(&preview_cfg).expect("resolve custom sound preview");
    let (_bytes, info) =
        load_and_validate_audio_bytes(&source).expect("decode imported custom ogg audio");
    assert!(info.channels >= 1 && info.sample_rate > 0);

    let ver_dir = sandbox.create_fake_player_version("version-t3-34");
    AssetModManager::apply_mods(&ver_dir, &AppConfig::default()).expect("apply mods");
    assert!(ver_dir.join("content").join("sounds").join("ouch.ogg").is_file());

    let bad_path = sandbox.root().join("ouch.ogg");
    fs::write(&bad_path, b"tiny").unwrap();
    assert!(AssetModManager::is_corrupt_placeholder(&bad_path));
    preview_cfg.custom_sound_path = Some(bad_path.to_string_lossy().into_owned());
    assert!(resolve_sound_preview_source(&preview_cfg).is_err());

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab4 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num4, ctrl_modifiers());
    let tab4_fs = click_text_tall(&ctx, &mut win, &tab4, "Fonts & Sounds");
    assert!(extract_egui_texts(&tab4_fs).contains("Play Test Audio"));
    let tab4_packs = click_text_tall(&ctx, &mut win, &tab4_fs, "Mod Packs");
    assert!(extract_egui_texts(&tab4_packs).contains("Import .zip Pack..."));
}

// 35. Pairwise: F16 (Mod Pack Priority & Conflict) x F17 (.zip Mod Pack Importer)
#[test]
fn t3_35_f16_f17_zip_import_adds_pack_and_updates_conflict_and_order() {
    let sandbox = QolTestSandbox::with_prefix("t3_35");
    let _harness = sandbox.enter_in_process_harness();

    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "BasePack",
        &[("textures/crosshair.png", b"base_png")],
    );

    let zip_path = sandbox.root().join("OverlayPack.zip");
    create_zip_fixture(
        &zip_path,
        &[("OverlayPack/content/textures/crosshair.png", b"overlay_png")],
    )
    .expect("create OverlayPack.zip");

    let imported =
        AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), &zip_path)
            .expect("import OverlayPack.zip via AssetModManager");
    assert_eq!(imported.name, "OverlayPack");

    let ver_dir = sandbox.create_fake_player_version("version-t3-35");

    let mut cfg = AppConfig::default();
    cfg.mod_pack_order = vec!["OverlayPack".to_string(), "BasePack".to_string()];
    AssetModManager::sync_mod_pack_order_in(&sandbox.mod_packs_dir(), &mut cfg);
    let (packs, conflicts) = AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &cfg);
    assert_eq!(packs.len(), 2);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].rel_path, "textures/crosshair.png");
    assert_eq!(conflicts[0].winner(), Some("OverlayPack"));

    AssetModManager::apply_mods(&ver_dir, &cfg).expect("apply order 1");
    let deployed_1 = fs::read(ver_dir.join("content").join("textures").join("crosshair.png")).unwrap();
    assert_eq!(deployed_1, b"overlay_png");

    assert!(AssetModManager::move_mod_pack_in(
        &sandbox.mod_packs_dir(),
        &mut cfg,
        "BasePack",
        -1
    ));
    let (_, conflicts_after) =
        AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &cfg);
    assert_eq!(conflicts_after[0].winner(), Some("BasePack"));
    AssetModManager::apply_mods(&ver_dir, &cfg).expect("apply order 2");
    let deployed_2 = fs::read(ver_dir.join("content").join("textures").join("crosshair.png")).unwrap();
    assert_eq!(deployed_2, b"base_png");
    assert_ne!(deployed_1, deployed_2);
}

// 36. Pairwise: F18 (Selective & Auto Clean) x F22 (Dev Console Error Badge & Exclude)
#[test]
fn t3_36_f18_f22_log_clean_preserves_fresh_log_for_dev_console_error_badge() {
    let sandbox = QolTestSandbox::with_prefix("t3_36");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("clean_logs", json!(true)),
            ("clean_http_cache", json!(true)),
            ("clean_crash_dumps", json!(true)),
            ("log_retention_days", json!(1)),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).unwrap();
    let cfg = AppConfig::load();
    let out = serde_json::to_value(&cfg).unwrap();
    assert_json_fields(
        &out,
        &[
            ("clean_logs", json!(true)),
            ("clean_http_cache", json!(true)),
            ("clean_crash_dumps", json!(true)),
            ("log_retention_days", json!(1)),
        ],
    );

    let lines = vec![
        format_roblox_log_line(
            "2026-12-02T02:00:00.000Z",
            1.0,
            "1a",
            "Info",
            "FLog::Network",
            "! Joining game 'xyz' place 1818 at 128.116.50.1",
        ),
        format_roblox_log_line(
            "2026-12-02T02:00:01.000Z",
            2.0,
            "1a",
            "Warning",
            "FLog::Http",
            "Slow response",
        ),
        format_roblox_log_line(
            "2026-12-02T02:00:02.000Z",
            3.0,
            "1a",
            "Error",
            "FLog::Output",
            "Attempt to index nil",
        ),
    ];
    let fresh_log = write_roblox_log_file(
        &sandbox.roblox_logs_dir(),
        "0.650.0_20261202T020000Z_Player_999_last.log",
        &lines,
    )
    .expect("write fresh log");

    fs::write(sandbox.roblox_dir().join("crash.dmp"), vec![0u8; 256]).unwrap();
    let clean_res = RobloxCleaner::clean_with_config(Some(&sandbox.roblox_dir()), &cfg);
    assert!(clean_res.files_deleted >= 1);
    assert!(!sandbox.roblox_dir().join("crash.dmp").exists());
    assert!(fresh_log.is_file());

    let mirror = LogMirror::new();
    let mut parsed_entries = Vec::new();
    let mut in_game = false;
    for l in &lines {
        if let Some(entry) = process_log_stream_line(l, &mut in_game) {
            mirror.push_entry(entry.clone());
            parsed_entries.push(entry);
        }
    }

    assert_eq!(mirror.error_and_warning_counts(), (1, 1));
    assert_eq!(mirror.filter_entries("", Some(LogLevel::Error), None).len(), 1);
    assert_eq!(mirror.filter_entries("", Some(LogLevel::Warning), None).len(), 1);
    let excluded = mirror.filter_entries("-FLog::Http", None, None);
    assert_eq!(excluded.len(), 2);
    assert!(excluded.iter().all(|e| e.channel != "[FLog::Http]"));
    let adv_excluded = mirror
        .filter_entries_advanced("-FLog::Http", &LogSearchOptions::default())
        .expect("advanced exclude filter");
    assert_eq!(adv_excluded.len(), 2);

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    for entry in parsed_entries {
        win.log_mirror().push_entry(entry);
    }
    let dash_frame = run_window_frame_tall(&ctx, &mut win, Vec::new(), egui::Modifiers::NONE);
    assert!(extract_egui_texts(&dash_frame).contains("Console & Crashes [1E 1W]"));

    let tab3 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num3, ctrl_modifiers());
    let tab3_txt = extract_egui_texts(&tab3);
    assert!(tab3_txt.contains("Prev Error"));
    assert!(tab3_txt.contains("Next Error"));
    assert!(tab3_txt.contains("Err 0/1"));
}

// 37. Pairwise: F19 (Server History Filter & Stats) x F20 (Export & Flexible Link Copy)
#[test]
fn t3_37_f19_f20_filtered_server_history_exports_csv_and_links() {
    let sandbox = QolTestSandbox::with_prefix("t3_37");
    let _harness = sandbox.enter_in_process_harness();

    let mut entries = Vec::new();
    for i in 0..28u64 {
        let mut e = server_history_entry_json(
            Some(7000 + i),
            Some(&format!("job-hist-{:02}", i)),
            &format!("128.116.2.{}", i + 1),
            "New York, US",
            Some((20 + i * 10) as u32),
            1_700_000_000 + i,
        );
        merge_json_fields(&mut e, &[("game_name", json!(format!("Game {}", i)))]);
        entries.push(e);
    }

    let mut state_val = default_state_json();
    merge_json_fields(
        &mut state_val,
        &[
            ("server_history", Value::Array(entries)),
            (
                "favorite_servers",
                json!(["job:job-hist-00", "job:job-hist-10", "job:job-hist-20"]),
            ),
        ],
    );
    write_json_file(&Paths::state_file(), &state_val).expect("write state.json");

    let state = AppState::load_raw();
    assert_eq!(state.server_history.len(), 28);

    let fav_low_ping: Vec<&ServerHistoryEntry> = sort_and_filter_server_history_with_filters(
        &state.server_history,
        &state,
        "",
        ServerHistorySort::LowestPing,
        false,
        true,
        Some(150),
    );
    assert_eq!(fav_low_ping.len(), 2);

    for e in &fav_low_ping {
        let pid = e.place_id.unwrap();
        let jid = e.job_id.as_deref().unwrap();
        let deep = TrayCompanion::format_join_uri(pid, Some(jid));
        let web = format_roblox_web_url(pid);
        let pair = format_place_job_pair(pid, Some(jid));
        assert_eq!(web, format!("https://www.roblox.com/games/{}", pid));
        assert_eq!(pair, format!("{}:{}", pid, jid));
        assert_eq!(LaunchParams::parse_quick_join_input(&pair, None).unwrap(), deep);
        assert!(!e.display_game_name().is_empty());
    }

    let csv_favs = export_server_history_csv(&state, true, false);
    assert!(csv_favs.starts_with("game_name,place_id,job_id,"));
    assert!(csv_favs.contains("https://www.roblox.com/games/7000"));
    assert!(csv_favs.contains("7000:job-hist-00"));
    assert!(!csv_favs.contains("7001:job-hist-01"));

    let json_favs_str =
        export_server_history_json(&state, true, true).expect("export favorites json");
    let json_favs: Value = serde_json::from_str(&json_favs_str).expect("valid favs json");
    assert_eq!(json_favs["total_exported"], json!(3));
    assert_eq!(json_favs["favorites_only"], json!(true));
    assert_eq!(json_favs["privacy_masked"], json!(true));
    assert_eq!(
        json_favs["entries"][0]["server_ip"],
        json!("[Hidden by Privacy Mode]")
    );

    let export_path = sandbox.root().join("favs.json");
    let exported_count =
        export_server_history_to_file(&export_path, &state, true, false, false)
            .expect("export favorites json file");
    assert_eq!(exported_count, 3);
    assert!(export_path.is_file());
}

// 38. Pairwise: F19 (Server History Ping & Stats) x F21 (High-Ping HUD Alert)
#[test]
fn t3_38_f19_f21_server_history_best_ping_vs_high_ping_hud_threshold() {
    let sandbox = QolTestSandbox::with_prefix("t3_38");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg_val = default_config_json();
    merge_json_fields(&mut cfg_val, &[("high_ping_alert_threshold_ms", json!(140))]);
    write_json_file(&Paths::config_file(), &cfg_val).unwrap();
    let cfg = AppConfig::load();
    let cfg_out = serde_json::to_value(&cfg).unwrap();
    assert_eq!(cfg_out["high_ping_alert_threshold_ms"], json!(140));

    for ping in [48u32, 185u32] {
        AppState::record_server_history_with_user(
            "128.116.50.10",
            "Tokyo, JP",
            Some(ping),
            Some(1818),
            Some("job-ping-1".to_string()),
            Some("Tester".to_string()),
        );
    }

    let state = AppState::load_raw();
    let state_out = serde_json::to_value(&state).unwrap();
    let hist = state_out["server_history"].as_array().expect("server_history array");
    assert_eq!(hist.len(), 1);
    assert_eq!(hist[0].get("visit_count"), Some(&json!(2)));
    assert_eq!(hist[0].get("best_ping_ms"), Some(&json!(48)));
    assert_eq!(hist[0].get("ping_ms"), Some(&json!(185)));
    assert_eq!(state.server_history[0].visit_count, 2);
    assert_eq!(state.server_history[0].best_ping_ms, Some(48));

    let active = active_server_state_json(
        std::process::id(),
        "InGame",
        Some("128.116.50.10"),
        Some("Tokyo, JP"),
        Some(185),
        Some("job-ping-1"),
        Some(1818),
        now_unix_secs(),
    );
    write_json_file(&Paths::server_state_file(), &active).unwrap();

    let loaded = ActiveServerState::load().expect("active server loaded");
    let threshold = cfg_out["high_ping_alert_threshold_ms"].as_u64().unwrap() as u32;
    assert!(loaded.ping_ms.unwrap() > threshold);
    assert!(!is_high_ping_alert(
        state.server_history[0].best_ping_ms,
        cfg.high_ping_alert_threshold_ms
    ));
    assert!(is_high_ping_alert(
        loaded.ping_ms,
        cfg.high_ping_alert_threshold_ms
    ));

    let banner = ParsedOverlayBanner::parse(
        "OxideStrap - Connected to Server",
        "Japan, Tokyo\nServer IP: 128.116.50.10 (185 ms)",
    );
    assert_eq!(banner.ping_ms, Some(185));

    let (hud_title, hud_msg) =
        ActiveServerState::load_hud_reshow_payload(&cfg).expect("load HUD reshow payload");
    let img_alert = render_banner_to_rgba_image_with_options(
        &hud_title,
        &hud_msg,
        1.0,
        0.8,
        OverlayOptions {
            high_ping_alert_threshold_ms: cfg.high_ping_alert_threshold_ms,
            ..Default::default()
        },
    );
    let img_disabled = render_banner_to_rgba_image_with_options(
        &hud_title,
        &hud_msg,
        1.0,
        0.8,
        OverlayOptions {
            high_ping_alert_threshold_ms: 0,
            ..Default::default()
        },
    );
    assert_ne!(img_alert.as_raw(), img_disabled.as_raw());

    set_mock_roblox_pids(Some(vec![std::process::id()]));
    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let dash = run_window_frame_tall(&ctx, &mut win, Vec::new(), egui::Modifiers::NONE);
    let dash_txt = extract_egui_texts(&dash);
    assert!(dash_txt.contains("HIGH PING"));
    assert!(dash_txt.contains("Visits: 2"));
    assert!(dash_txt.contains("Best: 48 ms"));
}

// 39. Pairwise: F22 (Dev Console Error Badge & Exclude) x F23 (Channel Pills & Case/Regex)
#[test]
fn t3_39_f22_f23_dev_console_error_jump_exclude_and_channel_pills() {
    let sandbox = QolTestSandbox::with_prefix("t3_39");
    let _harness = sandbox.enter_in_process_harness();

    let lines = vec![
        format_roblox_log_line(
            "2026-12-02T02:00:00.000Z",
            1.0,
            "1a",
            "Info",
            "FLog::Network",
            "! Joining game 'abc' place 1818 at 128.116.50.10",
        ),
        format_roblox_log_line(
            "2026-12-02T02:00:01.000Z",
            2.0,
            "1a",
            "Error",
            "FLog::Http",
            "HTTP 503 transient",
        ),
        format_roblox_log_line(
            "2026-12-02T02:00:02.000Z",
            3.0,
            "1a",
            "Error",
            "FLog::Output",
            "CaseSensitiveError in CombatHandler",
        ),
        format_roblox_log_line(
            "2026-12-02T02:00:03.000Z",
            4.0,
            "1a",
            "Warning",
            "FLog::Output",
            "Deprecated Wait() call",
        ),
    ];

    let mirror = LogMirror::with_capacity(64);
    let mut parsed_entries = Vec::new();
    let mut in_game = false;
    for l in &lines {
        if let Some(entry) = process_log_stream_line(l, &mut in_game) {
            mirror.push_entry(entry.clone());
            parsed_entries.push(entry);
        }
    }
    let all = mirror.get_entries();
    let distinct_channels: BTreeSet<String> = all.iter().map(|e| e.channel.clone()).collect();
    assert!(distinct_channels.contains("[FLog::Output]"));
    assert!(distinct_channels.contains("[FLog::Http]"));
    let mirror_distinct = mirror.distinct_channels();
    assert!(mirror_distinct.contains(&"[FLog::Output]".to_string()));
    assert!(mirror_distinct.contains(&"[FLog::Http]".to_string()));

    assert_eq!(mirror.error_and_warning_counts(), (2, 1));
    assert_eq!(mirror.filter_entries("", Some(LogLevel::Error), None).len(), 2);
    assert_eq!(mirror.filter_entries("", Some(LogLevel::Warning), None).len(), 1);

    let non_http = mirror.filter_entries("-FLog::Http", None, None);
    assert!(!non_http.is_empty());
    assert!(non_http.iter().all(|e| e.channel != "[FLog::Http]"));

    let targeted =
        mirror.filter_entries("CaseSensitiveError -FLog::Http", None, Some("[FLog::Output]"));
    assert_eq!(targeted.len(), 1);
    assert_eq!(targeted[0].channel, "[FLog::Output]");

    let case_opts = LogSearchOptions {
        case_sensitive: true,
        ..Default::default()
    };
    assert_eq!(
        mirror
            .filter_entries_advanced("casesensitiveerror", &case_opts)
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        mirror
            .filter_entries_advanced("CaseSensitiveError", &case_opts)
            .unwrap()
            .len(),
        1
    );

    let regex_opts = LogSearchOptions {
        case_sensitive: true,
        use_regex: true,
        ..Default::default()
    };
    assert_eq!(
        mirror
            .filter_entries_advanced("^CaseSensitive.*Handler$", &regex_opts)
            .unwrap()
            .len(),
        1
    );
    assert!(mirror
        .filter_entries_advanced("[unclosed", &regex_opts)
        .is_err());

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    for entry in parsed_entries {
        win.log_mirror().push_entry(entry);
    }
    let dash_frame = run_window_frame_tall(&ctx, &mut win, Vec::new(), egui::Modifiers::NONE);
    assert!(extract_egui_texts(&dash_frame).contains("Console & Crashes [2E 1W]"));

    let tab3 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num3, ctrl_modifiers());
    let tab3_txt = extract_egui_texts(&tab3);
    assert!(tab3_txt.contains("Prev Error"));
    assert!(tab3_txt.contains("Next Error"));
    assert!(tab3_txt.contains("Err 0/2"));
    assert!(tab3_txt.contains("Aa Case"));
    assert!(tab3_txt.contains(".* Regex"));
    assert!(tab3_txt.contains("[FLog::Output] (2)"));
    assert!(tab3_txt.contains("[FLog::Http] (1)"));
}

// 40. Pairwise: F23 (Studio/Channel Filters) x F24 (Discord RPC Privacy Controls)
#[test]
fn t3_40_f23_f24_studio_log_channel_filtering_with_discord_privacy_lockdown() {
    let sandbox = QolTestSandbox::with_prefix("t3_40");
    let _harness = sandbox.enter_in_process_harness();

    let studio_lines = vec![
        format_roblox_log_line(
            "2026-12-02T02:00:00.000Z",
            1.0,
            "2b",
            "Info",
            "FLog::Studio",
            "StudioGameStateType_PlayClient",
        ),
        format_roblox_log_line(
            "2026-12-02T02:00:01.000Z",
            2.0,
            "2b",
            "Error",
            "FLog::Output",
            "Studio playtest script error",
        ),
    ];
    let studio_log = write_roblox_log_file(
        &sandbox.roblox_logs_dir(),
        "0.650.0_20261202T020000Z_Studio_42_last.log",
        &studio_lines,
    )
    .expect("write studio log");
    assert_eq!(classify_log_file(&studio_log), LogSourceType::Studio);

    let found = find_latest_roblox_log_with_filter(
        &sandbox.roblox_logs_dir(),
        LogTargetFilter::StudioOnly,
    )
    .expect("find studio log");
    assert_eq!(found, studio_log);

    let mirror = LogMirror::new();
    for line in &studio_lines {
        mirror.push_entry(parse_log_line(line));
    }
    assert_eq!(
        mirror.filter_entries("", None, Some("[FLog::Output]")).len(),
        1
    );
    assert_eq!(
        mirror.filter_entries("", Some(LogLevel::Error), None).len(),
        1
    );
    assert_eq!(mirror.error_and_warning_counts(), (1, 0));
    let channels = mirror.active_channels();
    assert!(channels.iter().any(|(ch, _)| ch == "[FLog::Output]"));
    assert!(channels.iter().any(|(ch, _)| ch == "[FLog::Studio]"));
    assert_eq!(
        mirror
            .filter_entries_advanced(
                "^Studio playtest",
                &LogSearchOptions {
                    case_sensitive: true,
                    use_regex: true,
                    channel_filter: Some("[FLog::Output]".to_string()),
                    ..Default::default()
                },
            )
            .unwrap()
            .len(),
        1
    );

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("discord_hide_experience_name", json!(true)),
            ("discord_hide_join_button", json!(true)),
            ("discord_studio_detail", json!("Studio Offline Build")),
            ("discord_enable_studio_rpc", json!(true)),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).unwrap();
    let cfg = AppConfig::load();
    let out = serde_json::to_value(&cfg).unwrap();
    assert_json_fields(
        &out,
        &[
            ("discord_hide_experience_name", json!(true)),
            ("discord_hide_join_button", json!(true)),
            ("discord_studio_detail", json!("Studio Offline Build")),
            ("discord_enable_studio_rpc", json!(true)),
        ],
    );

    assert_eq!(
        DiscordRpc::effective_studio_detail(&cfg),
        "Studio Offline Build"
    );
    let studio_payload = DiscordRpc::build_studio_activity_payload(42, now_unix_secs(), &cfg);
    assert_eq!(
        studio_payload["args"]["activity"]["details"],
        json!("Studio Offline Build")
    );
    assert_eq!(
        studio_payload["args"]["activity"]["state"],
        json!("Roblox Studio")
    );
    let player_payload = DiscordRpc::build_player_activity_payload(
        42,
        Some(1818),
        Some("Secret Studio Test"),
        now_unix_secs(),
        &cfg,
    );
    assert_eq!(
        player_payload["args"]["activity"]["details"],
        json!("Playing Roblox")
    );
    assert!(player_payload["args"]["activity"].get("buttons").is_none());
}
